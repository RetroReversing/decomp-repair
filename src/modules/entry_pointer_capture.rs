//! entry_pointer_capture.py: stage a frame pointer around the intervening signed-byte entry load. Complete for every argument.
use super::cs;
use super::csource::strip;
use super::goto_structure_repairs::Arena;
use super::integer_repair_support::{edit, view, IDENT};
use super::mips_returns::instructions;
use super::pattern_repairs::{group, re};
use super::wave24a_util::{esc, fullmatch, st};

type Text = Vec<char>;

const FAMILY: &str = "entry_pointer_capture";
const NUMBER: &str = r"(?:0[xX][0-9a-fA-F]+|0|[1-9]\d*)";

/// `_short(text)`: whitespace and parentheses removed.
fn short(t: &[char]) -> Text {
    t.iter().copied().filter(|&c| !crate::scan::py_isspace(c) && c != '(' && c != ')').collect()
}

fn target(asm: &[char], early: &str, late: &str, offset: &str, mode: &str) -> bool {
    let rows: Vec<Text> = instructions(asm).into_iter().take(42).collect();
    if rows.len() < 6 {
        return false;
    }
    let load = |reg: &str| format!(r"lw\s+(\$\w+),\s*{reg}\((\$\w+)\)");
    for index in 0..rows.len() - 5 {
        let (a, b, mode_high, mode_low, spill, slot) = (&rows[index], &rows[index + 1], &rows[index + 2], &rows[index + 3], &rows[index + 4], &rows[index + 5]);
        let (Some(first), Some(second), Some(high)) = (fullmatch(&load(early), a), fullmatch(&load(late), b), fullmatch(&format!(r"lui\s+(\$\w+),\s*%hi\({mode}\)"), mode_high)) else { continue };
        if group(a, &first, 2) != group(b, &second, 2) {
            continue;
        }
        let (mode_reg, pointer_reg, actor_reg) = (esc(group(mode_high, &high, 1)), esc(group(a, &first, 1)), esc(group(b, &second, 1)));
        if fullmatch(&format!(r"lb\s+{mode_reg},\s*%lo\({mode}\)\({mode_reg}\)"), mode_low).is_some()
            && fullmatch(&format!(r"sw\s+{pointer_reg},\s*{NUMBER}\(\$sp\)"), spill).is_some()
            && fullmatch(&format!(r"lb\s+\$\w+,\s*{offset}\({actor_reg}\)"), slot).is_some()
        {
            return true;
        }
    }
    false
}

fn lower(t: &[char]) -> String {
    st(t).to_lowercase()
}

/// `variants(source, name, asm)`.
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let has = |n: &str| asm.windows(n.len()).any(|w| w.iter().copied().eq(n.chars()));
    let part = if !asm.is_empty() && has("%hi") && has("lb") { view(source, name) } else { None };
    let Some(part) = part else { return vec![] };
    let clean = &part.clean[..part.end.min(part.clean.len())];
    let block_re = re(&format!(r"\bdo\s*\{{(?P<body>[^;{{}}]+;\s*[^;{{}}]+;\s*[^;{{}}]+;)\s*\}}\s*while\s*\(\s*0\s*\)\s*;"));
    let Some(block) = block_re.search(clean, part.opening) else { return vec![] };
    let (bs, be) = (block[0].unwrap(), block[1].unwrap());
    let guard_re = re(&format!(r"\s*if\s*\(\s*(?P<mode>{IDENT})\s*==\s*0\s*\)"));
    let Some(guard) = guard_re.match_at(clean, be) else { return vec![] };
    let mut arena = Arena::empty();
    let Ok(root) = arena.parse(&part.clean, part.opening + 1, bs) else { return vec![] };
    for &s in &arena.lists[root] {
        let stmt = &arena.sts[s];
        if stmt.kind != "simple" || re(r"[=(]").search(&part.clean[stmt.start..stmt.end], 0).is_some() {
            return vec![];
        }
    }
    let body = &part.clean[block[2].unwrap()..block[3].unwrap()];
    let pieces: Vec<&[char]> = body.split(|&c| c == ';').collect();
    let (first, second, slot) = (pieces[0], pieces[1], pieces[2]);
    let pointer_p = format!(r"({IDENT}(?:\.{IDENT})?)=\*void\*\*char\*({IDENT})\+({NUMBER})");
    let byte_p = format!(r"({IDENT})=({IDENT})char\*({IDENT}),({NUMBER})");
    let (sf, ss, sl) = (short(first), short(second), short(slot));
    let (Some(pointer), Some(actor), Some(byte)) = (fullmatch(&pointer_p, &sf), fullmatch(&pointer_p, &ss), fullmatch(&byte_p, &sl)) else { return vec![] };
    let (p1, p2, p3) = (group(&sf, &pointer, 1), group(&sf, &pointer, 2), group(&sf, &pointer, 3));
    let (a1, a2, a3) = (group(&ss, &actor, 1), group(&ss, &actor, 2), group(&ss, &actor, 3));
    let (b2, b3, b4) = (group(&sl, &byte, 2), group(&sl, &byte, 3), group(&sl, &byte, 4));
    if !p1.contains(&'.') {
        return vec![];
    }
    if p2 != a2 || a1 != b3 {
        return vec![];
    }
    let dot = p1.iter().position(|&c| c == '.').unwrap();
    let (frame, member) = (&p1[..dot], &p1[dot + 1..]);
    if member.contains(&'.') {
        return vec![]; // Python's two-name unpacking raises only with several dots, which the pattern forbids
    }
    let declarations = &part.clean[part.opening + 1..bs];
    let Some(aggregate) = re(&format!(r"\bstruct\s*\{{([^{{}}]+)\}}\s*{}\s*;", st(frame))).search(declarations, 0) else { return vec![] };
    if re(&format!(r"\bvoid\s*\*\s*{}\s*;", st(member))).search(group(declarations, &aggregate, 1), 0).is_none() {
        return vec![];
    }
    let mode = group(clean, &guard, 1).to_vec();
    let mode_s = st(&mode);
    let prelude = &part.clean[..part.opening];
    if re(&format!(r"\bextern\s+(?:s8|signed\s+char)\s+{mode_s}\s*;")).search(prelude, 0).is_none() {
        return vec![];
    }
    let helper_p = format!(
        r"\b(?:s8|signed\s+char)\s+{}\s*\(\s*char\s*\*\s*({IDENT})\s*,\s*(?:s32|int)\s+({IDENT})\s*\)\s*\{{\s*return\s+([^;]+);\s*\}}",
        st(b2)
    );
    let Some(helper) = re(&helper_p).search(prelude, 0) else { return vec![] };
    let ret = short(group(prelude, &helper, 3));
    let (h1, h2) = (st(group(prelude, &helper, 1)), st(group(prelude, &helper, 2)));
    if st(&ret) != format!("*s8*{h1}+{h2}") && st(&ret) != format!("*signedchar*{h1}+{h2}") {
        return vec![];
    }
    if !target(asm, &lower(p3), &lower(a3), &lower(b4), &mode_s) {
        return vec![];
    }
    let mut names = vec!["entry_road".to_string(), "entry_mode".to_string()];
    for n in names.iter_mut() {
        while re(&format!(r"\b{n}\b")).search(&part.clean, 0).is_some() {
            n.push('_');
        }
    }
    let (capture, selected) = (names[0].clone(), names[1].clone());
    let line = source[..bs].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
    let indent = &source[line..bs];
    if !strip(indent).is_empty() {
        return vec![];
    }
    let eq = first.iter().position(|&c| c == '=').unwrap();
    let first_assignment = &first[eq..];
    let mut replacement = cs(&format!("{capture} "));
    replacement.extend_from_slice(strip(first_assignment));
    replacement.extend(cs(";\n"));
    replacement.extend_from_slice(indent);
    replacement.extend_from_slice(strip(second));
    replacement.extend(cs(";\n"));
    replacement.extend_from_slice(indent);
    replacement.extend(cs(&format!("{selected} = {mode_s};\n")));
    replacement.extend_from_slice(indent);
    replacement.extend_from_slice(p1);
    replacement.extend(cs(&format!(" = {capture};\n")));
    replacement.extend_from_slice(indent);
    replacement.extend_from_slice(strip(slot));
    replacement.push(';');
    let mut decl = cs("\n");
    decl.extend_from_slice(indent);
    decl.extend(cs(&format!("void *{capture};\n")));
    decl.extend_from_slice(indent);
    decl.extend(cs(&format!("s32 {selected};")));
    let at = part.opening + 1;
    let mode_span = (guard[2].unwrap(), guard[3].unwrap());
    vec![(cs(FAMILY), edit(source, &[(at, at, decl), (bs, be, replacement), (mode_span.0, mode_span.1, cs(&selected))]))]
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "entry_pointer_capture.variants" => {
            if a.len() != 3 || a[0] == "none" || a[1] == "none" {
                return Some("ni".into());
            }
            let asm = if a[2] == "none" { vec![] } else { text(a[2]) };
            Some(list(&variants(&text(a[0]), &text(a[1]), &asm), |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
