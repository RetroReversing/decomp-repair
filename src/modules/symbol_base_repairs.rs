//! symbol_base_repairs.py: a symbol's address held in a local pointer, as the game's C read it. Complete; `None` ("keep the
//! Python") where Python would raise (`int('010', 0)`, an offset that does not fit an i128).
use super::cs;
use super::csource::{blank, find, sub_with};
use super::else_if_guard_thread::statement_end as else_statement_end;
use super::mips_returns::instructions;
use super::pattern_repairs::{close, finditer, group, py_int, re, re_m, rstrip, slice, slice_from};
use super::escape;
use super::wave24a_util::fullmatch;
use crate::scan::py_isspace;

type Text = Vec<char>;
type R<T> = Result<T, ()>;

const FAMILY: &str = "symbol_address_local";
const BYTE_UPDATE_FAMILY: &str = "symbol_byte_update_address";
const IDENT: &str = r"[A-Za-z_]\w*";
const NUMBER: &str = r"(?:0[xX][0-9a-fA-F]+|\d+)";

fn ch(s: &str) -> Text {
    s.chars().collect()
}
fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn esc(t: &[char]) -> String {
    st(&escape(t))
}
fn cat(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

fn size_of(kind: &str) -> i128 {
    match kind {
        "char" | "s8" | "u8" => 1,
        "s16" | "u16" | "short" => 2,
        "s32" | "u32" | "int" | "f32" | "float" | "long" => 4,
        _ => 1,
    }
}

/// `int(text, 0)`: `0x..` hex or decimal digits (a leading zero before other digits raises in Python).
fn int0(t: &[char]) -> R<i128> {
    if t.len() > 2 && t[0] == '0' && (t[1] == 'x' || t[1] == 'X') {
        return py_int(&t[2..], 16).ok_or(());
    }
    if t.len() > 1 && t[0] == '0' && t.iter().any(|&c| c != '0') {
        return Err(());
    }
    py_int(t, 10).ok_or(())
}

fn statement_start(body: &[char], at: usize) -> usize {
    let (mut depth, mut start) = (0i64, 1usize);
    for (i, &c) in body[..at.min(body.len())].iter().enumerate() {
        depth += (c == '(') as i64 - (c == ')') as i64;
        if depth == 0 && (c == ';' || c == '{' || c == '}') {
            start = i + 1;
        }
    }
    start
}

fn leading_ws(t: &[char]) -> usize {
    t.iter().take_while(|&&c| py_isspace(c)).count()
}

/// An initializer inserted inside a branch cannot serve uses after that
/// branch. A later case or statement label can also bypass a use-site set.
fn covers_uses(body: &[char], at: usize, last_use: usize) -> bool {
    let mut blocks = Vec::new();
    for (i, &c) in body[..at].iter().enumerate() {
        match c {
            '{' => blocks.push(i),
            '}' => { blocks.pop(); }
            _ => {}
        }
    }
    let Some(open) = blocks.last().copied() else { return false };
    if !close(body, open, '{', '}').is_some_and(|end| last_use < end) {
        return false;
    }
    !super::arm_flow_kit::has_label(body, at, last_use)
}

fn use_site(body: &[char], first: usize, last_use: usize) -> Option<(usize, Option<usize>)> {
    let mut at = first + leading_ws(slice_from(body, first));
    let labels = re(r"(?:(?:case\b[^:;{}?]*|default|[A-Za-z_]\w*)\s*:\s*)+").match_at(body, at);
    if let Some(l) = labels {
        at = l[1].unwrap();
    }
    if re(r"else\b").match_at(slice_from(body, at), 0).is_none() {
        return covers_uses(body, at, last_use).then_some((at, None));
    }
    at += 4;
    at += leading_ws(slice_from(body, at));
    let end = else_statement_end(body, at)?;
    (last_use < end && covers_uses(body, at, last_use)).then_some((at, Some(end)))
}

struct Use {
    start: usize,
    end: usize,
    amp: bool,
}

fn reads_through(body: &[char], u: &Use) -> bool {
    if u.amp {
        return false;
    }
    let (before, after) = (&body[..u.start], &body[u.end..]);
    re(r"\bM2C_FIELD\s*\(\s*$").search(before, 0).is_some()
        || re(r"\s*(?:->|\[)").match_at(after, 0).is_some()
        || re(r"(?<![\w)\]])\*\s*$").search(before, 0).is_some()
}

/// Each byte the target updates through its formed address, `(symbol, "|=" or "+=", value)`. The scheduler may put other
/// instructions between the load, the update and the store (`lui $at; sw $zero`), so long as they leave both registers.
fn byte_update_targets(asm: &[char]) -> R<Vec<(Text, &'static str, i128)>> {
    let rows = instructions(asm);
    let mut out: Vec<(Text, &'static str, i128)> = vec![];
    let hi = format!(r"lui\s+(\$\w+),\s*%hi\(({IDENT})\)");
    let ori = format!(r"ori\s+(\$\w+),\s*\1,\s*({NUMBER})");
    let add = format!(r"addiu\s+(\$\w+),\s*\1,\s*({NUMBER})");
    const REACH: usize = 4;
    for at in 0..rows.len() {
        let Some(address) = fullmatch(&hi, &rows[at]) else { continue };
        let reg = esc(group(&rows[at], &address, 1));
        let symbol_raw = group(&rows[at], &address, 2);
        let symbol = esc(symbol_raw);
        if rows.get(at + 1).map_or(true, |low| fullmatch(&format!(r"addiu\s+{reg},\s*{reg},\s*%lo\({symbol}\)"), low).is_none()) {
            continue;
        }
        let access = format!(r"(?:0|0x0)?\({reg}\)");
        let load = format!(r"lbu\s+(\$\w+),\s*{access}");
        let written = |row: &[char], r: &str| fullmatch(&format!(r"(?!s[bhwd]\b|b|j)\w+\s+{r}\b.*"), row).is_some();
        let Some((l, value)) = (at + 2..rows.len().min(at + 2 + REACH)).find_map(|i| fullmatch(&load, &rows[i]).map(|m| (i, esc(group(&rows[i], &m, 1))))) else { continue };
        let Some((u, operator, by)) = (l + 1..rows.len().min(l + 1 + REACH)).find_map(|i| {
            [(&ori, "|="), (&add, "+=")].iter().find_map(|(pattern, operator)| {
                let m = fullmatch(pattern, &rows[i]).filter(|m| esc(group(&rows[i], m, 1)) == value)?;
                Some((i, *operator, group(&rows[i], &m, 2).to_vec()))
            })
        }) else {
            continue;
        };
        let store = format!(r"sb\s+{value},\s*{access}");
        let Some(s) = (u + 1..rows.len().min(u + 1 + REACH)).find(|&i| fullmatch(&store, &rows[i]).is_some()) else { continue };
        if (at + 2..s).any(|i| i != l && i != u && (written(&rows[i], &reg) || written(&rows[i], &value))) {
            continue;
        }
        let found = (symbol_raw.to_vec(), operator, int0(&by)?);
        if !out.contains(&found) {
            out.push(found);
        }
    }
    Ok(out)
}

fn byte_update_variants(source: &[char], clean: &[char], opening: usize, end: usize, asm: &[char], symbols: &[(Text, Text, bool)]) -> R<Vec<(String, Text)>> {
    let mut candidates = vec![];
    for (symbol, operator, mask) in byte_update_targets(asm)? {
        let kind = symbols
            .iter()
            .find(|(name, kind, array)| *name == symbol && !array && (*kind == ch("u8") || *kind == ch("unsigned char")))
            .map(|x| x.1.clone());
        let Some(kind) = kind else { continue };
        if !(0..=255).contains(&mask) {
            continue;
        }
        let spelt = if operator == "|=" { r"\|=" } else { r"\+=" };
        let expression = re_m(&format!(r"^([ \t]*){}\s*{spelt}\s*({NUMBER})\s*;", st(&symbol)));
        let mut sites = vec![];
        for m in finditer(&expression, clean, opening + 1, end) {
            if int0(group(clean, &m, 2))? == mask {
                sites.push(m);
            }
        }
        // `G++;` adds one
        if sites.is_empty() && operator == "+=" && mask == 1 {
            for m in finditer(&re_m(&format!(r"^([ \t]*){}\+\+()\s*;", st(&symbol))), clean, opening + 1, end) {
                sites.push(m);
            }
        }
        if sites.len() != 1 || re(&format!(r"\b{}\b", st(&symbol))).find_all(slice(clean, opening, end)).len() != 1 {
            continue;
        }
        let hit = &sites[0];
        let before = rstrip(slice(clean, opening, hit[0].unwrap()));
        if !matches!(before.last(), Some(';') | Some('{') | Some('}')) {
            continue;
        }
        let local = cat(&[&ch("__base_"), &symbol]);
        if re(&format!(r"\b{}\b", st(&local))).search(clean, 0).is_some() {
            continue;
        }
        let indent = group(clean, hit, 1).to_vec();
        let number = if group(clean, hit, 2).is_empty() { ch("1") } else { group(clean, hit, 2).to_vec() };
        let code = cat(&[&indent, &local, &ch(" = &"), &symbol, &ch(";\n"), &indent, &ch("(*"), &local, &ch(") "), &ch(operator), &ch(" "), &number, &ch(";")]);
        let body = cat(&[slice(source, opening + 1, hit[0].unwrap()), &code, slice_from(source, hit[1].unwrap())]);
        let candidate = cat(&[slice(source, 0, opening + 1), &ch("\n    "), &kind, &ch(" *"), &local, &ch(";"), &body]);
        candidates.push((BYTE_UPDATE_FAMILY.to_string(), candidate));
    }
    candidates.truncate(3);
    Ok(candidates)
}

fn normal_kind(kind: &[char]) -> Text {
    let spaced: Text = kind.iter().flat_map(|&c| if c == '*' { vec![' ', '*', ' '] } else { vec![c] }).collect();
    let mut joined: Text = vec![];
    for w in spaced.split(|&c| py_isspace(c)).filter(|w| !w.is_empty()) {
        if !joined.is_empty() {
            joined.push(' ');
        }
        joined.extend_from_slice(w);
    }
    // `.replace('* *', '**')`
    let mut out = vec![];
    let mut i = 0;
    while i < joined.len() {
        if i + 2 < joined.len() && joined[i] == '*' && joined[i + 1] == ' ' && joined[i + 2] == '*' {
            out.extend(['*', '*']);
            i += 3;
        } else {
            out.push(joined[i]);
            i += 1;
        }
    }
    out
}

/// `variants(source, name, asm='')`; `Err`: keep the Python.
/// One symbol's children, and whether the function takes its address.
type Group = (Text, bool, Vec<(String, Text)>);

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> R<Vec<(String, Text)>> {
    let Some((clean, opening, end, symbols, mut groups)) = read(source, name)? else { return Ok(vec![]) };
    // eight children are offered; where that cuts, the symbols the function takes the address of come first, since a
    // local pointer is what keeps `&FLAG` in a saved register (a loader's flags, all declared after twenty others)
    if groups.iter().map(|g| g.2.len()).sum::<usize>() > 8 {
        groups.sort_by_key(|g| !g.1);
    }
    let together = addressed_together(source, name, &groups)?;
    let mut result: Vec<(String, Text)> = vec![];
    for (_, _, children) in groups {
        for child in children {
            if !result.iter().any(|(_, t)| *t == child.1) {
                result.push(child);
            }
        }
        if result.len() >= 8 {
            break;
        }
    }
    if let Some(text) = together {
        if !result.iter().any(|(_, t)| *t == text) {
            result.push((FAMILY.to_string(), text));
        }
    }
    let updates = if asm.is_empty() { vec![] } else { byte_update_variants(source, &clean, opening, end, asm, &symbols)? };
    let mut all = updates;
    all.extend(result);
    all.extend(kept_reads(source, &clean, opening, end));
    Ok(all)
}

/// Every address-taken symbol given its local at once (each one's first placement): flags read through pointers often
/// only pay off together. `None` unless two or more are.
fn addressed_together(source: &[char], name: &[char], groups: &[Group]) -> R<Option<Text>> {
    let addressed: Vec<&Text> = groups.iter().filter(|g| g.1 && !g.2.is_empty()).map(|g| &g.0).take(8).collect();
    if addressed.len() < 2 {
        return Ok(None);
    }
    let (mut text, mut done) = (source.to_vec(), 0);
    for symbol in addressed {
        let Some((.., groups)) = read(&text, name)? else { break };
        if let Some(child) = groups.into_iter().find(|g| &g.0 == symbol).and_then(|g| g.2.into_iter().next()) {
            text = child.1;
            done += 1;
        }
    }
    Ok((done >= 2).then_some(text))
}

/// The blanked source, the function's braces, its file's scalar and unsized-array externs, and each one's children.
type Read = (Text, usize, usize, Vec<(Text, Text, bool)>, Vec<Group>);

fn read(source: &[char], name: &[char]) -> R<Option<Read>> {
    let Some(span) = find(source, name) else { return Ok(None) };
    let clean = blank(source);
    let Some(opening) = (span.0..span.1.min(clean.len())).find(|&i| clean[i] == '{') else { return Ok(None) };
    let end = match close(&clean, opening, '{', '}') {
        Some(e) if e != 0 => e,
        _ => return Ok(None),
    };
    let outside = cat(&[slice(&clean, 0, span.0), slice_from(&clean, span.1)]);
    let body = slice(&clean, opening, end).to_vec();
    let mut symbols: Vec<(Text, Text, bool)> = vec![];
    for m in re_m(&format!(r"^[ \t]*extern\s+((?:unsigned\s+|signed\s+)?{IDENT})\s+({IDENT})\s*\[\s*\]\s*;")).find_all(&outside) {
        symbols.push((group(&outside, &m, 2).to_vec(), group(&outside, &m, 1).to_vec(), true));
    }
    for m in re_m(&format!(r"^[ \t]*extern\s+((?:unsigned\s+|signed\s+)?{IDENT}(?:\s*\*)*)\s*(?<![\w])({IDENT})\s*;")).find_all(&outside) {
        let kind = group(&outside, &m, 1);
        if ["struct", "union", "enum"].iter().any(|k| kind == &ch(k)[..]) {
            continue;
        }
        symbols.push((group(&outside, &m, 2).to_vec(), kind.to_vec(), false));
    }
    let mut groups: Vec<Group> = vec![];
    let byte_cast = re(r"\(\s*(?:s8|u8|char|(?:signed|unsigned)\s+char|void)\s*\*\s*\)\s*$");
    for (symbol, kind, array) in &symbols {
        let array = *array;
        let use_re = re(&format!(r"(?<![\w.>])((?&)\s*)?{}\b(?!\s*\()", esc(symbol)));
        let uses: Vec<Use> = use_re.find_all(&body).iter().map(|m| Use { start: m[0].unwrap(), end: m[1].unwrap(), amp: m[2].is_some() }).collect();
        if uses.is_empty() {
            continue;
        }
        let addressed = uses.iter().any(|m| m.amp);
        let mut result: Vec<(String, Text)> = vec![];
        if array {
            if uses.iter().any(|m| re(r"\s*\[").match_at(&body[m.end..], 0).is_some()) {
                continue;
            }
            let op_before = re(r"[+-]\s*$");
            let op_after = re(r"\s*[+-]");
            if !uses.iter().any(|m| op_before.search(&body[..m.start], 0).is_some() || op_after.match_at(&body[m.end..], 0).is_some()) {
                continue;
            }
        } else if !uses.iter().any(|m| m.amp) && uses.len() < 2 {
            continue;
        }
        let local = cat(&[&ch("__base_"), symbol]);
        if re(&format!(r"\b{}\b", st(&local))).search(&body, 0).is_some() {
            continue;
        }
        let kind = normal_kind(kind);
        let pointer = if kind.last() != Some(&'*') { cat(&[&kind, &ch(" *")]) } else { cat(&[&kind, &ch("*")]) };
        let address = if array { symbol.clone() } else { cat(&[&ch("&"), symbol]) };
        let first = statement_start(&body, uses[0].start);
        let lead: Text = slice_from(&body, first).iter().copied().take_while(|&c| py_isspace(c)).collect();
        let last_line: Text = lead.rsplit(|&c| c == '\n').next().unwrap().to_vec();
        let indent = if last_line.is_empty() { ch("    ") } else { last_line };
        let last_word = kind.split(|&c| py_isspace(c)).filter(|w| !w.is_empty()).last().map(|w| st(w)).unwrap_or_default();
        let size = size_of(&last_word);
        let mut steps: Vec<Option<i128>> = vec![None];
        if size > 1 {
            steps.push(Some(size));
        }
        let site = use_site(&body, first, uses.last().unwrap().start);
        let through: Vec<bool> = uses.iter().map(|m| reads_through(&body, m)).collect();
        let keeps: Vec<bool> = if !array && through.iter().any(|&t| t) && !through.iter().all(|&t| t) { vec![false, true] } else { vec![false] };
        for placement in ["use", "top"] {
            for scale in &steps {
                for &keep in &keeps {
                    if placement == "use" && site.is_none() {
                        continue;
                    }
                    let mut text = source.to_vec();
                    for (m, &inner) in uses.iter().zip(&through).rev() {
                        if keep && inner {
                            continue;
                        }
                        let at = opening + m.start;
                        let array_address = array && m.amp;
                        let mut new = if array_address {
                            // The local holds the array's first-element pointer. An explicit address
                            // use has pointer-to-array type, including at a call without a prototype.
                            ch(&format!("(({} (*)[]){})", st(&kind), st(&local)))
                        } else if array || m.amp {
                            local.clone()
                        } else {
                            cat(&[&ch("(*"), &local, &ch(")")])
                        };
                        let mut stop = opening + m.end;
                        // A byte-pointer cast already establishes the arithmetic unit.
                        let step = match scale {
                            Some(_) if !array_address && byte_cast.search(&body[..m.start], 0).is_none() => {
                                re(r"\s*([+-])\s*(0[xX][0-9a-fA-F]+|\d+)\b").match_at(slice_from(&clean, stop), 0)
                            }
                            _ => None,
                        };
                        if let (Some(step), Some(scale)) = (&step, scale) {
                            let number = int0(group(slice_from(&clean, stop), step, 2))?;
                            if number % scale == 0 {
                                let rest = slice_from(&clean, stop);
                                new = cat(&[&new, &ch(" "), group(rest, step, 1), &ch(&format!(" 0x{:X}", number / scale))]);
                                stop += step[1].unwrap();
                            }
                        }
                        text = cat(&[slice(&text, 0, at), &new, slice_from(&text, stop)]);
                    }
                    let set_line = cat(&[&local, &ch(" = "), &address, &ch(";\n")]);
                    if placement == "use" {
                        let (s0, braced) = site.unwrap();
                        let at = opening + s0;
                        match braced {
                            None => {
                                text = cat(&[slice(&text, 0, at), &set_line, &indent, slice_from(&text, at)]);
                            }
                            Some(b) => {
                                let stop = text.len() as i64 - (source.len() as i64 - opening as i64 - b as i64);
                                if stop < 0 {
                                    return Err(());
                                }
                                let stop = stop as usize;
                                text = cat(&[slice(&text, 0, at), &ch("{\n"), &indent, &set_line, &indent, slice(&text, at, stop), &ch("\n"), &indent, &ch("}"), slice_from(&text, stop)]);
                            }
                        }
                        text = cat(&[slice(&text, 0, opening + 1), &ch("\n    "), &pointer, &local, &ch(";"), slice_from(&text, opening + 1)]);
                    } else {
                        let decls = re(&format!(r"\{{(?:\s*(?:register\s+)?[\w ]+?[\s*]+{IDENT}(?:\s*\[[^]]*\])?\s*;)*")).match_at(&body, 0).unwrap();
                        let at = opening + decls[1].unwrap();
                        let line: Text = rstrip(&set_line).to_vec();
                        text = cat(&[slice(&text, 0, at), &ch("\n    "), &pointer, &local, &ch(";\n\n    "), &line, slice_from(&text, at)]);
                    }
                    if text != source && !result.iter().any(|(_, t)| *t == text) {
                        result.push((FAMILY.to_string(), text));
                    }
                }
            }
        }
        groups.push((symbol.clone(), addressed, result));
    }
    Ok(Some((clean, opening, end, symbols.clone(), groups)))
}

fn kept_reads(source: &[char], clean: &[char], opening: usize, end: usize) -> Vec<(String, Text)> {
    let mut result: Vec<(String, Text)> = vec![];
    for m in re(&format!(r"\b__base_({IDENT})\b")).find_all(slice(clean, opening, end)) {
        let window = slice(clean, opening, end);
        let symbol = group(window, &m, 1).to_vec();
        let through = re(&format!(r"(\bM2C_FIELD\s*\(\s*)\(\*__base_{}\)", esc(&symbol)));
        let replaced = sub_with(&through, slice(source, opening, end), |t, c| cat(&[group(t, c, 1), &symbol]));
        let text = cat(&[slice(source, 0, opening), &replaced, slice_from(source, end)]);
        if text != source && !result.iter().any(|(_, t)| *t == text) {
            result.push((FAMILY.to_string(), text));
        }
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "symbol_base_repairs.variants" => {
            let asm = if a.len() > 2 && a[2] != "none" { text(a[2]) } else { vec![] };
            let r = variants(&text(a[0]), &text(a[1]), &asm).ok()?;
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn children(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f"), &[]).unwrap().into_iter().map(|(_, t)| st(&t)).collect()
    }

    #[test]
    fn logical_and_bitwise_and_are_not_the_symbols_address() {
        let src = "extern s32 D_800025FC;\nvoid f(s32 a) {\n    if (a && D_800025FC) {\n        g(a & D_800025FC);\n    }\n}\n";
        let out = children(src);
        assert!(!out.is_empty());
        for child in out {
            assert!(!child.contains("&__base_") && !child.contains("& __base_"), "{child}");
            assert!(child.contains("a && (*__base_D_800025FC)") && child.contains("a & (*__base_D_800025FC)"), "{child}");
        }
    }

    #[test]
    fn only_hoists_before_both_branches() {
        let src = "extern char records[];\nvoid f(s32 flag, s32 slot) {\n    if (flag) {\n        read(records + slot);\n    } else {\n        write(records + slot);\n    }\n}\n";
        let out = children(src);
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("__base_records = records;\n    if (flag)"));
        assert!(out[0].contains("write(__base_records + slot);"));
    }

    #[test]
    fn uses_the_original_pointer_to_array_type_for_an_explicit_address() {
        let src = "extern char records[];\nvoid f(void) {\n    read((s8 *)records + 4);\n    send(&records);\n}\n";
        let out = children(src);
        assert!(!out.is_empty());
        assert!(out.iter().all(|c| c.contains("send(((char (*)[])__base_records));")));
    }

    #[test]
    fn hoisting_an_explicit_byte_pointer_cast_preserves_its_displacement() {
        let src = "extern s32 state;\nvoid f(void) {\n    read((s8 *)state + 0x18);\n    send(&state);\n}\n";
        let out = children(src);
        assert!(!out.is_empty());
        assert!(out.iter().all(|c| c.contains("+ 0x18);")));
        assert!(out.iter().all(|c| !c.contains("+ 0x6);")));
    }

    #[test]
    fn permits_a_shared_branch_but_rejects_a_later_entry_label() {
        let src = "extern char records[];\nvoid f(s32 flag, s32 slot) {\n    if (flag) {\n        read(records + slot);\n        write(records + slot);\n    }\n}\n";
        assert!(children(src).iter().any(|c| c.contains("if (flag) {\n        __base_records = records;")));
        let labelled = src.replace("        write", "    entry:\n        write").replace("    if (flag)", "    if (slot) goto entry;\n    if (flag)");
        let out = children(&labelled);
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("__base_records = records;\n    if (slot) goto entry;"));
    }
}

#[cfg(test)]
mod cap_tests {
    use super::*;

    #[test]
    fn address_taken_symbols_survive_the_cap_and_are_also_placed_together() {
        let externs: String = (0..10).map(|i| format!("extern u8 P{i};\n")).collect();
        let plain: String = (0..10).map(|i| format!("    g(P{i});\n    g(P{i});\n")).collect();
        let source = format!("{externs}extern u8 A;\nextern u8 B;\nvoid f(void) {{\n{plain}    g(&A + 1, A);\n    g(&B + 1, B);\n}}\n");
        let out: Vec<String> = variants(&ch(&source), &ch("f"), &[]).unwrap().into_iter().map(|(_, t)| st(&t)).collect();
        assert!(out.iter().any(|c| c.contains("__base_A = &A;") && c.contains("__base_B = &B;")), "{out:?}");
    }
}

#[cfg(test)]
mod byte_update_tests {
    use super::*;

    #[test]
    fn an_increment_with_a_store_between_is_found() {
        let asm = "/* 100 80000100 3C038001 */ lui $v1, %hi(G)\n/* 100 80000100 3C038001 */ addiu $v1, $v1, %lo(G)\n/* 100 80000100 3C038001 */ lbu $v0, 0x0($v1)\n/* 100 80000100 3C038001 */ lui $at, %hi(H)\n/* 100 80000100 3C038001 */ sw $zero, %lo(H)($at)\n/* 100 80000100 3C038001 */ addiu $v0, $v0, 1\n/* 100 80000100 3C038001 */ sb $v0, 0x0($v1)\n";
        assert_eq!(byte_update_targets(&ch(asm)).ok(), Some(vec![(ch("G"), "+=", 1)]));
        // the address register is used for something else in between
        let moved = asm.replace("lui $at, %hi(H)", "lui $v1, %hi(H)");
        assert_eq!(byte_update_targets(&ch(&moved)).ok(), Some(vec![]));
    }
}
