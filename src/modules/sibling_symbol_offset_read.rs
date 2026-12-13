//! sibling_symbol_offset_read.py: a loop bound read through the address of a neighbouring global, at the top of the
//! loop. Complete for every argument, except that an offset Python's `int(s, 0)` rejects (a decimal with a leading
//! zero, which raises) or one beyond 127 bits is handed back with `None`.
use super::integer_repair_support::{edit, locals_for, view, IDENT};
use super::pattern_repairs::{close, close_paren, finditer, re, re_m, slice, Edit};
use super::wave3_m_util::{grp, int0, rfind_ch, sub};
use super::{cs, escape};

const FAMILY: &str = "sibling_symbol_offset_read";
const LIMIT: usize = 6;

fn width(op: &str) -> (&'static str, usize) {
    match op {
        "lw" => ("s32", 4),
        "lh" => ("s16", 2),
        "lhu" => ("u16", 2),
        "lb" => ("s8", 1),
        _ => ("u8", 1),
    }
}

fn type_op(t: &str) -> Option<&'static str> {
    Some(match t {
        "s32" | "u32" | "int" => "lw",
        "s16" | "short" => "lh",
        "u16" => "lhu",
        "s8" | "char" => "lb",
        "u8" => "lbu",
        _ => return None,
    })
}

type Text = Vec<char>;

/// `[(symbol, op, offset)]`; `Err(())` when Python raises or the offset is out of range.
fn evidence(asm: &[char]) -> Result<Vec<(Text, String, i128)>, ()> {
    let negative = re(r"\b(lw|lhu|lh|lbu|lb)\s+\$\w+,\s*-(0x[0-9A-Fa-f]+|\d+)\((\$\w+)\)");
    let mut found: Vec<(Text, String, i128)> = vec![];
    for load in negative.find_all(asm) {
        let reg: String = escape(grp(asm, &load, 3).unwrap()).iter().collect();
        let before = &asm[..load[0].unwrap()];
        let setter_re = re(&format!(r"addiu\s+{reg},\s*{reg},\s*%lo\(({IDENT})\)"));
        let Some(setter) = setter_re.find_all(before).pop() else { continue };
        let between = &before[setter[1].unwrap()..];
        let writes = re_m(&format!(
            r"^\s*(?:lw|lh|lhu|lb|lbu|addiu|addu|move|or|lui|sll|sra|srl|andi|ori|slt|slti|subu|xori|mfhi|mflo)\s+{reg}\b"
        ));
        if writes.search(between, 0).is_some() {
            continue;
        }
        let off = match int0(grp(asm, &load, 2).unwrap()) {
            Ok(Some(v)) if v <= i128::MAX as u128 => v as i128,
            _ => return Err(()),
        };
        let item = (grp(before, &setter, 1).unwrap().to_vec(), grp(asm, &load, 1).unwrap().iter().collect::<String>(), off);
        if !found.contains(&item) {
            found.push(item);
        }
    }
    Ok(found)
}

fn globals(source: &[char]) -> Vec<(Text, String)> {
    let g = re_m(&format!(r"^[ \t]*extern\s+([su](?:8|16|32)|int|short|char)\s+({IDENT})\s*;"));
    let mut out: Vec<(Text, String)> = vec![];
    for m in g.find_all(source) {
        let t: String = grp(source, &m, 1).unwrap().iter().collect();
        let n = grp(source, &m, 2).unwrap().to_vec();
        match out.iter_mut().find(|(k, _)| *k == n) {
            Some(e) => e.1 = t,
            None => out.push((n, t)),
        }
    }
    out
}

fn word_re(w: &[char]) -> crate::pyre::Regex {
    re(&format!(r"(?<![\w.>]){}\b", w.iter().collect::<String>()))
}

/// `_do_loops`: `(body_open, body_close, cond_open, cond_close)` of each braced `do { } while (...);`.
fn do_loops(clean: &[char], start: usize, stop: usize) -> Vec<(usize, usize, usize, usize)> {
    let mut out = vec![];
    let region = slice(clean, start, stop);
    let tail_re = re(r"\s*while\s*\(");
    let semi = re(r"\s*;");
    for hit in finditer(&re(r"\bdo\s*\{"), region, 0, region.len()) {
        let body = start + hit[1].unwrap() - 1;
        let end = match close(clean, body, '{', '}') {
            Some(e) if e != 0 => e,
            _ => continue,
        };
        let Some(tail) = tail_re.match_at(clean, end) else { continue };
        let cond_open = tail[1].unwrap() - 1;
        if let Some(after) = close_paren(clean, cond_open) {
            if after != 0 && semi.match_at(clean, after).is_some() {
                out.push((body, end, cond_open, after));
            }
        }
    }
    out
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    if asm.is_empty() || re_m(r"\b(?:asm|__asm__|setjmp|longjmp)\b|^\s*#").search(part.body(), 0).is_some() {
        return Some(vec![]);
    }
    let Ok(evidence) = evidence(asm) else { return None };
    if evidence.is_empty() {
        return Some(vec![]);
    }
    let externs = globals(source);
    let clean = &part.clean;
    let amp = re(&format!(r"(?&)\s*({IDENT})\b"));
    let body = part.body();
    let mut taken: Vec<Text> = vec![];
    for m in amp.find_all(body) {
        let n = grp(body, &m, 1).unwrap().to_vec();
        if !taken.contains(&n) && externs.iter().any(|(k, _)| *k == n) {
            taken.push(n);
        }
    }
    let declared = locals_for(&part);
    let mut limit = cs("limit");
    while re(&format!(r"\b{}\b", limit.iter().collect::<String>())).search(clean, 0).is_some() {
        limit.push('_');
    }
    let mut pairs: Vec<(Text, String, i128)> = vec![];
    for (symbol, op, offset) in &evidence {
        let bases: Vec<Text> = if taken.contains(symbol) { vec![symbol.clone()] } else { taken.clone() };
        for base in bases {
            let p = (base, op.clone(), *offset);
            if !pairs.contains(&p) {
                pairs.push(p);
            }
        }
    }
    let mut out: Vec<(String, Text)> = vec![];
    for (symbol, op, offset) in &pairs {
        let (kind, size) = width(op);
        if offset % size as i128 != 0 {
            continue;
        }
        for (b, e, cond_open, cond_close) in do_loops(clean, part.opening + 1, part.end.saturating_sub(1)) {
            let cond = slice(clean, cond_open + 1, cond_close - 1);
            for (global_name, type_) in &externs {
                if global_name == symbol || type_op(type_) != Some(op.as_str()) {
                    continue;
                }
                let gw = word_re(global_name);
                if gw.search(cond, 0).is_none() {
                    continue;
                }
                if gw.find_all(cond).len() != 1 || re(r"\+\+|--|(?<![=!<>])=(?!=)").search(cond, 0).is_some() {
                    continue;
                }
                if gw.search(slice(clean, b, e), 0).is_some() {
                    continue;
                }
                let first = re(r"\s*").match_at(clean, b + 1).unwrap()[1].unwrap();
                let indent: Text = if slice(clean, b, first).contains(&'\n') {
                    let ls = rfind_ch(clean, '\n', 0, first).map_or(0, |p| p + 1);
                    let seg = &clean[ls..first];
                    let n = seg.iter().take_while(|&&c| c == ' ' || c == '\t').count();
                    seg[..n].to_vec()
                } else {
                    vec![' ']
                };
                let mut line = limit.clone();
                line.extend(cs(&format!(" = (({kind} *) &")));
                line.extend_from_slice(symbol);
                line.extend(cs(&format!(")[-{}];", *offset as usize / size)));
                let new_cond = sub(&gw, &limit, cond, 1);
                let mut ins = line;
                ins.push('\n');
                ins.extend_from_slice(&indent);
                let mut edits: Vec<Edit> = vec![(cond_open + 1, cond_close - 1, new_cond), (first, first, ins)];
                let mut decl = cs(&format!("\n  {kind} "));
                decl.extend_from_slice(&limit);
                decl.push(';');
                if let Some(last) = declared.last() {
                    let tail = slice(source, last.end, source.len());
                    let where_ = match tail.iter().position(|&c| c == '\n') {
                        Some(p) => last.end + p,
                        None => last.end,
                    };
                    edits.push((where_, where_, decl));
                } else {
                    edits.push((part.opening + 1, part.opening + 1, decl));
                }
                out.push((FAMILY.to_string(), edit(source, &edits)));
            }
        }
    }
    out.truncate(LIMIT);
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "sibling_symbol_offset_read.variants" => {
            let asm = a.get(2).map_or(vec![], |h| text(h));
            Some(match variants(&text(a[0]), &text(a[1]), &asm) {
                Some(r) => list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
                None => "ni".into(),
            })
        }
        _ => None,
    }
}
