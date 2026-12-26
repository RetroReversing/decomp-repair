//! stripped_call_arguments.py: the arguments of a call m2c wrote empty because the callee's own definition takes none.
//! Complete; `None` ("keep the Python") only where the Python raises (an `asm` with no instruction, a missing function).
use super::argument_passthrough_to_callees::{program, NO_WRITE_EXTRA, NO_WRITE_EXTRA2, STORES};
use super::cs;
use super::csource::{blank, strip};
use super::escape;
use super::integer_repair_support::{calls, edit, view, View};
use super::pattern_repairs::{finditer, group, re, re_m, rstrip, slice, Edit};
use std::collections::{BTreeMap, BTreeSet};

type Text = Vec<char>;
type R<T> = Result<T, ()>;

const FAMILY: &str = "stripped_call_arguments";
const LIMIT: usize = 6;
const ARGUMENTS: [&str; 4] = ["$a0", "$a1", "$a2", "$a3"];
const IDENT: &str = r"[A-Za-z_]\w*";

type Value = (&'static str, String);
type Ins = (String, String);

fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn esc(t: &str) -> String {
    st(&escape(&cs(t)))
}

fn no_write(op: &str) -> bool {
    STORES.contains(&op) || NO_WRITE_EXTRA.contains(&op) || NO_WRITE_EXTRA2.contains(&op)
}

fn control(op: &str) -> bool {
    re(r"(?:j|jr|jal|jalr|b|b(?:eq|ne|lez|gtz|ltz|gez|eqz|nez|c1t|c1f)l?|b(?:lt|ge)zall?)\Z").match_at(&cs(op), 0).is_some()
}

fn pieces_of(operands: &str) -> Vec<String> {
    operands.split(',').map(|p| p.trim_matches(crate::scan::py_isspace).to_string()).collect()
}

fn copy_source(op: &str, pieces: &[String]) -> Option<String> {
    if op == "move" && pieces.len() == 2 {
        return Some(pieces[1].clone());
    }
    if ["addu", "or", "daddu"].contains(&op) && pieces.len() == 3 && pieces[2] == "$zero" {
        return Some(pieces[1].clone());
    }
    None
}

fn saved_parameters(instructions: &[Ins]) -> BTreeMap<String, usize> {
    let (mut copies, mut written): (BTreeMap<String, usize>, BTreeMap<String, usize>) = (BTreeMap::new(), BTreeMap::new());
    let mut called = false;
    let saved = re(r"\$s[0-7]\Z");
    for (op, operands) in instructions {
        let pieces = pieces_of(operands);
        if !no_write(op) && saved.match_at(&cs(&pieces[0]), 0).is_some() {
            if (op == "lw" || op == "ld") && pieces.last().unwrap().ends_with("($sp)") {
                continue;
            }
            *written.entry(pieces[0].clone()).or_insert(0) += 1;
            if let Some(source) = copy_source(op, &pieces) {
                if !called {
                    if let Some(i) = ARGUMENTS.iter().position(|a| *a == source) {
                        copies.insert(pieces[0].clone(), i);
                    }
                }
            }
        }
        called = called || op == "jal" || op == "jalr";
    }
    copies.into_iter().filter(|(r, _)| written[r] == 1).collect()
}

/// Saved registers that hold one symbol's address for the whole function: written only by its `lui`/`addiu` pair.
fn saved_symbols(instructions: &[Ins]) -> BTreeMap<String, String> {
    let mut writes: BTreeMap<String, Vec<Option<(String, String)>>> = BTreeMap::new();
    let saved = re(r"\$s[0-7]\Z");
    for (op, operands) in instructions {
        let pieces = pieces_of(operands);
        let restore = (op == "lw" || op == "ld") && pieces.last().is_some_and(|p| p.ends_with("($sp)"));
        if no_write(op) || restore || saved.match_at(&cs(&pieces[0]), 0).is_none() {
            continue;
        }
        let half = pieces.last().and_then(|p| symbol_of(p)).filter(|s| match s.0.as_str() {
            "hi" => op == "lui",
            _ => (op == "addiu" || op == "daddiu") && pieces.len() == 3 && pieces[1] == pieces[0],
        });
        writes.entry(pieces[0].clone()).or_default().push(half);
    }
    let pair = |w: &[Option<(String, String)>]| match w {
        [Some((h, a)), Some((l, b))] if h == "hi" && l == "lo" && a == b => Some(a.clone()),
        _ => None,
    };
    writes.iter().filter_map(|(r, w)| Some((r.clone(), pair(w)?))).collect()
}

fn is_number(t: &str) -> bool {
    re(r"-?(?:0[xX][0-9a-fA-F]+|\d+)$").match_at(&cs(t), 0).is_some()
}

fn symbol_of(t: &str) -> Option<(String, String)> {
    let c = cs(t);
    let m = re(&format!(r"%(hi|lo)\(({IDENT})\)$")).match_at(&c, 0)?;
    Some((st(group(&c, &m, 1)), st(group(&c, &m, 2))))
}

fn values(window: &[Ins], saved: &BTreeMap<String, usize>, symbols: &BTreeMap<String, String>, parameters: &[String]) -> BTreeMap<String, Value> {
    let (mut values, mut high): (BTreeMap<String, Value>, BTreeMap<String, String>) = (BTreeMap::new(), BTreeMap::new());
    for (op, operands) in window {
        let pieces = pieces_of(operands);
        if !pieces[0].starts_with('$') {
            continue;
        }
        let register = pieces[0].clone();
        let mut value: Option<Value> = None;
        let symbol = symbol_of(pieces.last().unwrap());
        if op == "lui" && symbol.as_ref().is_some_and(|s| s.0 == "hi") {
            high.insert(register.clone(), symbol.unwrap().1);
            values.remove(&register);
            continue;
        }
        if (op == "addiu" || op == "daddiu") && pieces.len() == 3 && symbol.as_ref().is_some_and(|s| s.0 == "lo") {
            let name = symbol.unwrap().1;
            if high.get(&pieces[1]) == Some(&name) {
                value = Some(("symbol", name));
            }
        } else if (op == "addiu" || op == "ori") && pieces.len() == 3 && pieces[1] == "$zero" && is_number(&pieces[2]) {
            value = Some(("constant", pieces[2].clone()));
        } else if op == "li" && pieces.len() == 2 && is_number(&pieces[1]) {
            value = Some(("constant", pieces[1].clone()));
        } else {
            let source = copy_source(op, &pieces);
            if source.as_deref() == Some("$zero") {
                value = Some(("constant", "0".to_string()));
            } else if let Some(i) = source.as_ref().and_then(|s| saved.get(s)).filter(|&&i| i < parameters.len()) {
                value = Some(("parameter", parameters[*i].clone()));
            } else if let Some(name) = source.as_ref().and_then(|s| symbols.get(s)) {
                value = Some(("symbol", name.clone()));
            }
        }
        match value {
            Some(v) => {
                values.insert(register.clone(), v);
            }
            None => {
                values.remove(&register);
            }
        }
        high.remove(&register);
    }
    values
}

/// `_sites(asm, parameters)`: callees in first-seen order.
fn sites(asm: &[char], parameters: &[String]) -> Vec<(String, Vec<Value>)> {
    let (instructions, labels) = program(asm);
    let starts: BTreeSet<usize> = labels.values().copied().collect();
    let saved = saved_parameters(&instructions);
    let symbols = saved_symbols(&instructions);
    let mut found: Vec<(String, Vec<Value>)> = vec![];
    for (index, (op, operands)) in instructions.iter().enumerate() {
        if op != "jal" {
            continue;
        }
        let mut begin = index;
        while begin > 0 && !starts.contains(&begin) {
            let before = &instructions[begin - 1].0;
            if control(before) || (begin >= 2 && control(&instructions[begin - 2].0)) {
                break;
            }
            begin -= 1;
        }
        let mut window: Vec<Ins> = instructions[begin..index].to_vec();
        window.extend(instructions[(index + 1).min(instructions.len())..(index + 2).min(instructions.len())].iter().cloned());
        let vals = values(&window, &saved, &symbols, parameters);
        let mut leading: Vec<Value> = vec![];
        for r in ARGUMENTS {
            match vals.get(r) {
                Some(v) => leading.push(v.clone()),
                None => break,
            }
        }
        let callee = operands.trim_matches(crate::scan::py_isspace).to_string();
        match found.iter_mut().find(|(c, _)| *c == callee) {
            Some(e) => {
                if e.1 != leading {
                    e.1 = vec![];
                }
            }
            None => found.push((callee, leading)),
        }
    }
    found.into_iter().filter(|(_, l)| !l.is_empty()).collect()
}

fn parameter_names(part: &View) -> Vec<String> {
    let head = rstrip(&part.clean[..part.opening]);
    let open = head.iter().rposition(|&c| c == '(').map_or(0, |p| p + 1);
    let inside = if open < head.len() { &head[open..head.len() - 1] } else { &head[0..0] };
    let pieces: Vec<&[char]> = inside.split(|&c| c == ',').collect();
    let last = re(&format!(r"({IDENT})\s*$"));
    let names: Vec<Option<Text>> = pieces.iter().map(|p| last.search(p, 0).map(|m| group(p, &m, 1).to_vec())).collect();
    let few = pieces.iter().any(|p| p.split(|&c| crate::scan::py_isspace(c)).filter(|w| !w.is_empty()).count() < 2 && !p.contains(&'*'));
    if names.iter().any(|n| n.is_none()) || strip(inside) == &cs("void")[..] || few {
        return vec![];
    }
    names.into_iter().map(|n| st(&n.unwrap())).collect()
}

fn argument(kind: &str, value: &str, source: &[char], header: &[char]) -> (String, String) {
    if kind != "symbol" {
        return (value.to_string(), String::new());
    }
    let mut all = source.to_vec();
    all.push('\n');
    all.extend_from_slice(header);
    let all = blank(&all);
    let pat = re_m(&format!(r"^[ \t]*extern\b[^;()]*?\b{}\b\s*(\[)?[^;()]*;", esc(value)));
    if let Some(m) = pat.search(&all, 0) {
        return (if m[2].is_some() { value.to_string() } else { format!("&{value}") }, String::new());
    }
    (value.to_string(), format!("extern u8 {value}[];\n"))
}

fn unprototyped(text: &[char], callee: &str) -> Text {
    let pat = re_m(&format!(r"^([ \t]*(?:extern[ \t]+)?[\w ]+?[ \t*]+{}[ \t]*)\([ \t]*void[ \t]*\)([ \t]*;)", esc(callee)));
    let mut out = vec![];
    let mut at = 0;
    for m in finditer(&pat, text, 0, text.len()) {
        out.extend_from_slice(&text[at..m[0].unwrap()]);
        out.extend_from_slice(group(text, &m, 1));
        out.extend(cs("()"));
        out.extend_from_slice(group(text, &m, 2));
        at = m[1].unwrap();
    }
    out.extend_from_slice(&text[at..]);
    out
}

fn apply(source: &[char], name: &[char], header: &[char], callees: &[(String, Vec<Value>)]) -> R<Text> {
    let part = view(source, name).ok_or(())?;
    let mut changes: Vec<Edit> = vec![];
    let mut declarations: Vec<String> = vec![];
    for (callee, vals) in callees {
        let written: Vec<(String, String)> = vals.iter().map(|(k, v)| argument(k, v, source, header)).collect();
        let fresh: Vec<String> = written.iter().filter(|(_, t)| !t.is_empty() && !declarations.contains(t)).map(|(_, t)| t.clone()).collect();
        declarations.extend(fresh);
        let spelled = written.iter().map(|(t, _)| t.as_str()).collect::<Vec<_>>().join(", ");
        for (start, end) in calls(&part, &cs(callee)) {
            changes.push((start, end, cs(&spelled)));
        }
    }
    let mut text = edit(source, &changes);
    for (callee, _) in callees {
        text = unprototyped(&text, callee);
    }
    if !declarations.is_empty() {
        let start = view(&text, name).ok_or(())?;
        let upto = &text[..start.opening.min(text.len())];
        let n = name.len();
        let hit = (0..=upto.len().saturating_sub(n)).rev().find(|&i| i + n <= upto.len() && upto[i..i + n] == *name).ok_or(())?;
        let head = text[..hit].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
        let mut out = text[..head].to_vec();
        out.extend(cs(&declarations.concat()));
        out.extend_from_slice(&text[head..]);
        text = out;
    }
    Ok(text)
}

/// `variants(source, name, asm=None, arch=None, header='')`; `Err` where the Python raises.
pub fn variants(source: &[char], name: &[char], asm: Option<&[char]>, arch: Option<&[char]>, header: &[char]) -> R<Vec<(String, Text)>> {
    if let Some(a) = arch {
        if a != &cs("mips")[..] {
            return Ok(vec![]);
        }
    }
    let asm = match asm {
        Some(a) if !a.is_empty() => a,
        _ => return Ok(vec![]),
    };
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    let mut usable: Vec<(String, Vec<Value>)> = vec![];
    for (callee, vals) in sites(asm, &parameter_names(&part)) {
        let found = calls(&part, &cs(&callee));
        if !found.is_empty() && found.iter().all(|&(s, e)| strip(slice(&part.clean, s, e)).is_empty()) {
            usable.push((callee, vals));
        }
    }
    let mut sorted = usable.clone();
    sorted.sort_by(|a, b| a.0.cmp(&b.0));
    let mut choices: Vec<Vec<(String, Vec<Value>)>> = sorted.into_iter().map(|x| vec![x]).collect();
    if usable.len() > 1 {
        choices.insert(0, usable);
    }
    let mut out = vec![];
    for choice in choices.iter().take(LIMIT) {
        out.push((FAMILY.to_string(), apply(source, name, header, choice)?));
    }
    Ok(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "stripped_call_arguments.variants" => {
            let asm = if a.len() > 2 && a[2] != "none" { Some(text(a[2])) } else { None };
            let arch = if a.len() > 3 && a[3] != "none" { Some(text(a[3])) } else { None };
            let header = if a.len() > 4 && a[4] != "none" { text(a[4]) } else { vec![] };
            let r = variants(&text(a[0]), &text(a[1]), asm.as_deref(), arch.as_deref(), &header).ok()?;
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod saved_symbol_tests {
    use super::*;

    const SOURCE: &str = "extern u8 D_80008000[];\nvoid other(void);\n\nvoid f(void) {\n    first(D_80008000);\n    other();\n}\n";

    fn child(asm: &str) -> Option<String> {
        variants(&cs(SOURCE), &cs("f"), Some(&cs(asm)), None, &[]).ok()?.first().map(|c| c.1.iter().collect())
    }

    #[test]
    fn a_symbol_address_kept_in_a_saved_register() {
        let asm = "lui $s1, %hi(D_80008000)\naddiu $s1, $s1, %lo(D_80008000)\njal first\naddu $a0, $s1, $zero\njal other\naddu $a0, $s1, $zero\nlw $s1, 0x14($sp)\njr $ra\nnop\n";
        let out = child(asm).unwrap();
        assert!(out.contains("    other(D_80008000);") && out.contains("void other();"), "{out}");
        // Stepped later: no longer the symbol's address.
        assert!(child(&asm.replace("lw $s1, 0x14($sp)\n", "addiu $s1, $s1, 4\n")).is_none());
    }
}
