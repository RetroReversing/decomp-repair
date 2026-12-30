//! asm_symbol_access_type.py: accesses of a table symbol written at the type the target loads and stores it with.
//! `ni` when the sibling `_without_nested_reads` raises in Python.
use super::asm_symbol_read_width::{apply, closing, without_nested_reads};
use super::csource::{blank, find};
use super::pattern_repairs::{finditer, re, Edit};
use super::wave3_m_util::grp;
use super::{cs, escape, rx};
use std::collections::BTreeMap;

type Text = Vec<char>;

const FAMILY: &str = "asm_symbol_access_type";
const LIMIT: usize = 8;
const SCALAR: &str = r"(?:[su](?:8|16|32)|f32|int|short|char|float|M2C_UNK(?:8|16|32)?|unsigned\s+(?:int|short|char))";

fn st(t: &[char]) -> String { t.iter().collect() }

fn class(op: &str) -> &'static str {
    match op { "lwc1" | "swc1" => "float", "lw" | "sw" => "word", "lh" | "lhu" | "sh" => "half", _ => "byte" }
}

/// `_types(asm)`: `{symbol: type}` for the symbols every `%lo` access treats alike, in first-seen order.
fn types(asm: &[char]) -> Vec<(Text, &'static str)> {
    let mut ops: Vec<(Text, Vec<String>)> = vec![];
    for m in re(r"\b(lwc1|swc1|lbu|lb|lhu|lh|lw|sb|sh|sw)\s+\$\w+\s*,\s*%lo\(\s*([A-Za-z_]\w*)\s*\)").find_all(asm) {
        let (op, sym) = (st(grp(asm, &m, 1).unwrap()), grp(asm, &m, 2).unwrap().to_vec());
        match ops.iter_mut().find(|(s, _)| *s == sym) {
            Some((_, o)) => { if !o.contains(&op) { o.push(op); } }
            None => ops.push((sym, vec![op])),
        }
    }
    let mut found = vec![];
    for (sym, seen) in ops {
        let mut classes: Vec<&str> = seen.iter().map(|o| class(o)).collect();
        classes.sort();
        classes.dedup();
        let has = |x: &str| seen.iter().any(|o| o == x);
        if classes.len() != 1 || (has("lb") && has("lbu")) || (has("lh") && has("lhu")) { continue; }
        let t = match classes[0] {
            "float" => "f32",
            "word" => "s32",
            "half" => if has("lhu") { "u16" } else { "s16" },
            _ => if has("lb") { "s8" } else { "u8" },
        };
        found.push((sym, t));
    }
    found
}

/// `_subscript(text, start)`: the index just past the `]` closing the subscript opening at `start`.
fn subscript(text: &[char], start: usize) -> Option<usize> {
    let mut depth = 0i64;
    for i in start..text.len() {
        depth += (text[i] == '[') as i64 - (text[i] == ']') as i64;
        if depth == 0 { return Some(i + 1); }
    }
    None
}

fn push(found: &mut BTreeMap<Text, Vec<Edit>>, sym: &Text, e: Edit) {
    found.entry(sym.clone()).or_default().push(e);
}

/// `_edits(source, name, types)`; `Err`: Python raises.
fn edits(source: &[char], name: &[char], types: &[(Text, &'static str)]) -> Result<BTreeMap<Text, Vec<Edit>>, ()> {
    let mut found: BTreeMap<Text, Vec<Edit>> = BTreeMap::new();
    let Some(span) = find(source, name) else { return Ok(found) };
    let clean = blank(source);
    for (sym, wanted) in types {
        if !["f32", "s32", "s16", "u16"].contains(wanted) { continue; }
        let e = st(&escape(sym));
        let decl = re(&format!(r"\bextern\s+(?:volatile\s+)?(?:(?:signed|unsigned)\s+char|char|[su]8|M2C_UNK8)\s+{e}\s*\[\s*\]\s*;"));
        if decl.search(&clean, 0).is_none() { continue; }
        let prefix = &clean[..span.1.min(clean.len())];
        let at_re = re(&format!(r"(?<![\w.>]){e}\s*(?=\[)"));
        let amp = re(r"(?&)\s*$");
        let follow = re(r"\s*(?:\+\+|--|\[|\.|->)");
        for hit in at_re.find_all(prefix) {
            let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
            if hs < span.0 { continue; }
            let Some(end) = subscript(&clean, he) else { continue };
            if amp.search(&clean[..hs], 0).is_some() { continue; }
            if follow.match_at(&clean[end..], 0).is_some() { continue; }
            push(&mut found, sym, (hs, hs, format!("*({wanted} *)&").chars().collect()));
        }
    }
    let access = rx(&[&cs(&format!(r"\*\s*(?:\(\s*)?\(\s*({SCALAR})\s*\*\s*\)\s*(?=\()"))], 0);
    for hit in finditer(&access, &clean, span.0, span.1) {
        let Some(end) = closing(&clean, hit[1].unwrap()) else { continue };
        let address = without_nested_reads(&clean[hit[1].unwrap()..end])?;
        // the table itself, not a value that only picks the element (scaled, an index, or added to another's address)
        let based = |sym: &Text| {
            let e = st(&escape(sym));
            re(&format!(r"(?<![\w.>]){e}\b")).search(&address, 0).is_some()
                && (re(&format!(r"(?&)\s*{e}\b")).search(&address, 0).is_some()
                    || !re(&format!(r"(?&)\s*[A-Za-z_]|\[[^\]]*\b{e}\b|\b{e}\s*(?:\*|<<|>>)|[\w)\]]\s*(?:\*|<<|>>)\s*{e}\b")).search(&address, 0).is_some())
        };
        let named: Vec<&(Text, &str)> = types.iter().filter(|(sym, _)| based(sym)).collect();
        if named.len() != 1 { continue; }
        let written = st(grp(&clean, &hit, 1).unwrap());
        let wanted = named[0].1;
        if written == wanted || (wanted == "s32" && ["u32", "int", "M2C_UNK", "M2C_UNK32"].contains(&written.as_str())) { continue; }
        push(&mut found, &named[0].0, (hit[2].unwrap(), hit[3].unwrap(), wanted.chars().collect()));
    }
    Ok(found)
}

/// `variants(source, name, asm='')`; `None`: Python raises (see the module doc).
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Option<Vec<(Text, Text)>> {
    let found = edits(source, name, &types(asm)).ok()?;
    let mut out: Vec<Text> = vec![];
    if found.len() > 1 {
        let all: Vec<Edit> = found.values().flatten().cloned().collect();
        out.push(apply(source, &all));
    }
    for e in found.values() { out.push(apply(source, e)); }
    let mut unique: Vec<Text> = vec![];
    for c in out { if c != source && !unique.contains(&c) { unique.push(c); } }
    Some(unique.into_iter().take(LIMIT).map(|c| (cs(FAMILY), c)).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "asm_symbol_access_type.variants" => Some(match variants(&text(a[0]), &text(a[1]), &text(a[2])) {
            Some(v) => list(&v, |(f, t)| tuple(&[s(f), s(t)])),
            None => "ni".into(),
        }),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_index_symbol_does_not_retype_the_table_it_indexes() {
        let asm = cs("lhu $a0, %lo(D_2)($a0)\n");
        let src = |base: &str| format!("extern M2C_UNK D_1;\nextern u16 D_2;\nvoid f(void) {{\n    g(*(s32 *)({base} + D_2 * 4));\n}}\n");
        let made = |base: &str| variants(&cs(&src(base)), &cs("f"), &asm).unwrap().len();
        assert_eq!((made("(char *)&D_1"), made("(char *)&D_2")), (0, 1));
        assert_eq!(made("D_1"), 0);
    }
}
