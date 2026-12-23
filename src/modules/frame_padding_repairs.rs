//! frame_padding_repairs.py: stack the target reserves that no local of the draft explains.
//! `forwarded_variants` composes `passthrough_argument_repairs.shifted_call_variants`, which is not ported: it answers
//! `ni` (keep the Python). `padding` answers `ni` when a saved offset is a decimal with leading zeros (`int(x, 0)` raises).
use super::integer_repair_support::{edit, view, View};
use super::pattern_repairs::{finditer, re, slice};
use super::{cs, escape};

type Text = Vec<char>;

pub const FAMILY: &str = "unused_frame_padding";
pub const DROP_FAMILY: &str = "unused_frame_padding_drop";
pub const POSITIONED_FAMILY: &str = "inferred_frame_reservation";
pub const SHRINK_FAMILY: &str = "unused_frame_padding_shrink";

/// `int(text, 0)` for the `0x[0-9a-fA-F]+|\d+` spellings the patterns allow; `None` where Python raises.
fn int0(t: &[char]) -> Option<i128> {
    let s: String = t.iter().collect();
    if let Some(h) = s.strip_prefix("0x") {
        return i128::from_str_radix(h, 16).ok();
    }
    if s.len() > 1 && s.starts_with('0') && s.chars().any(|c| c != '0') {
        return None;
    }
    s.parse::<i128>().ok()
}

/// `padding(asm)`: bytes of local storage between the target's argument area and its saved registers, or 0.
/// `None`: Python would raise.
pub fn padding(asm: &[char]) -> Option<i128> {
    let frame = re(r"\baddiu\s+\$sp\s*,\s*\$sp\s*,\s*-(0x[0-9a-fA-F]+|\d+)").search(asm, 0);
    let mut saves = vec![];
    let save = re(r"\b(?:sw|sd|swc1|sdc1)\s+\$(?:s[0-8]|ra|fp|f2[0-9]|f3[01]|fs\d)\s*,\s*(0x[0-9a-fA-F]+|\d+)\(\$sp\)");
    for m in save.find_all(asm) {
        saves.push(int0(&asm[m[2].unwrap()..m[3].unwrap()])?);
    }
    if frame.is_none() || saves.is_empty() {
        return Some(0);
    }
    let lowest = *saves.iter().min().unwrap();
    let mut arguments: i128 = if re(r"\bjalr?\b").search(asm, 0).is_some() { 16 } else { 0 };
    let arg = re(r"\b(?:sw|sd|swc1|sdc1|sh|sb)\s+\$\w+\s*,\s*(0x[0-9a-fA-F]+|\d+)\(\$sp\)");
    for m in arg.find_all(asm) {
        let offset = int0(&asm[m[2].unwrap()..m[3].unwrap()])?;
        if offset < lowest && offset + 4 > arguments {
            arguments = (offset + 4 + 7).div_euclid(8) * 8;
        }
    }
    Some(if lowest - arguments >= 4 { lowest - arguments } else { 0 })
}

fn declarations(size: i128) -> Vec<String> {
    if size % 8 == 0 {
        return if size == 8 { vec!["volatile u64 scratch;".into()] } else { vec![format!("volatile u64 scratch[{}];", size / 8)] };
    }
    if size > 8 {
        let mut v = vec!["volatile u64 scratch;".to_string(); (size / 8) as usize];
        v.push("volatile s32 scratch_word;".into());
        v
    } else {
        vec!["volatile s32 scratch;".into()]
    }
}

/// `variants(source, name, asm)`. `None`: `padding` would raise.
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Option<Vec<(Text, Text)>> {
    let part = view(source, name);
    let size = padding(asm)?;
    let Some(part) = part else { return Some(vec![]) };
    if size == 0 || size > 64 {
        return Some(vec![]);
    }
    if re(r"\bsp[0-9A-Fa-f]+\b|\bvolatile\b|\bscratch\b").search(slice(&part.clean, part.opening, part.end), 0).is_some() {
        return Some(vec![]);
    }
    let mut lines = vec![];
    for d in declarations(size) {
        lines.extend(cs(&format!("\n    {d}")));
    }
    Some(vec![(cs(FAMILY), edit(source, &[(part.opening + 1, part.opening + 1, lines)]))])
}

const SCALAR: &str = r"(?:unsigned[ \t]+|signed[ \t]+)?(?:char|short|int|long|[su](?:8|16|32|64))";

fn count_word(text: &[char], n: &[char]) -> usize {
    re(&format!(r"\b{}\b", escape(n).iter().collect::<String>())).find_all(text).len()
}

/// `drop_variants(source, name)`.
pub fn drop_variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let text = slice(&part.clean, part.opening, part.end);
    let pat = super::pattern_repairs::re_m(&format!(r"^[ \t]*volatile[ \t]+{SCALAR}[ \t]+([A-Za-z_]\w*)(?:\[[^\];]*\])?[ \t]*;[ \t]*\n"));
    let mut out = vec![];
    for m in pat.find_all(text) {
        if count_word(text, &text[m[2].unwrap()..m[3].unwrap()]) == 1 {
            let start = part.opening + m[0].unwrap();
            out.push((cs(DROP_FAMILY), edit(source, &[(start, part.opening + m[1].unwrap(), vec![])])));
        }
    }
    out.truncate(2);
    out
}

/// `shrink_variants(source, name)`. `None`: an array size too large for `i128` (keep the Python).
pub fn shrink_variants(source: &[char], name: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let text = slice(&part.clean, part.opening, part.end);
    let pat = super::pattern_repairs::re_m(&format!(r"^([ \t]*volatile[ \t]+{SCALAR}[ \t]+([A-Za-z_]\w*)\[)(\d+)(\][ \t]*;)"));
    let mut out = vec![];
    for m in pat.find_all(text) {
        let size: i128 = text[m[6].unwrap()..m[7].unwrap()].iter().collect::<String>().parse().ok()?;
        if count_word(text, &text[m[4].unwrap()..m[5].unwrap()]) != 1 || size < 2 {
            continue;
        }
        let start = part.opening + m[6].unwrap();
        let end = start + (m[7].unwrap() - m[6].unwrap());
        let mut s = size - 1;
        while s > 0 {
            out.push((cs(SHRINK_FAMILY), edit(source, &[(start, end, cs(&s.to_string()))])));
            if out.len() >= 4 {
                return Some(out);
            }
            s -= 1;
        }
    }
    out.truncate(4);
    Some(out)
}

/// `declaration_ends(part)`.
pub fn declaration_ends(part: &View) -> Vec<usize> {
    let decl = re(r"[ \t]*(?:(?:unsigned|signed|const|register|static|struct|union)\s+)*[A-Za-z_]\w*(?:[ \t]+[A-Za-z_]\w*)*[ \t]+\**[ \t]*[A-Za-z_]\w*(?:\[[^\]\n;]*\])*[ \t]*(?:=[^;\n]*)?;");
    let not = re(r"\s*(?:return|goto|break|continue|else|case|default|do|if|for|while|switch|typedef)\b");
    let mut ends = vec![];
    let mut pos = part.opening + 1;
    while pos < part.end.saturating_sub(1) {
        while pos < part.end.saturating_sub(1) && crate::scan::py_isspace(part.clean[pos]) {
            pos += 1;
        }
        if not.match_at(&part.clean, pos).is_some() {
            break;
        }
        let Some(hit) = decl.match_at(&part.clean, pos) else { break };
        ends.push(hit[1].unwrap());
        pos = hit[1].unwrap();
    }
    ends
}

/// `positioned_variants(source, name, frame_delta)`: the frame's growth as unused words, one word or all of them, at each
/// place in the declarations. A function that declares nothing gets them as its only locals (Rust only: the Python made no
/// child there): a 45-instruction N64 snapshot copy (IDO 7.1 `-g3 -O1 -mips1`) whose C was exact but for a frame 32 bytes
/// smaller than the target's, 7 -> 0.
pub fn positioned_variants(source: &[char], name: &[char], frame_delta: isize) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if !(4..=32).contains(&frame_delta) || frame_delta % 4 != 0 {
        return vec![];
    }
    let fresh = "__repair_unused_frame";
    if re(r"\b(?:volatile|__repair_unused_frame)\w*\b").search(slice(&part.clean, part.opening, part.end), 0).is_some() {
        return vec![];
    }
    let ends = declaration_ends(&part);
    let mut gaps = ends.clone();
    if !gaps.contains(&(part.opening + 1)) {
        gaps.push(part.opening + 1);
    }
    let tail = re(r"\]\s*;$");
    let mut arrays: Vec<usize> = ends.iter().copied().filter(|&e| tail.search(slice(&part.clean, 0, e), 0).is_some()).collect();
    arrays.reverse();
    let mut order = arrays.clone();
    order.extend(gaps.iter().copied().filter(|g| !arrays.contains(g)));
    // IDO -O1 gives the last declaration the lowest address, so words missing below it go after it: offered even when
    // the function declares more than the eight places tried
    if let Some(&last) = ends.last() {
        if !order.iter().take(8).any(|&g| g == last) {
            order.insert(0, last);
        }
    }
    // GCC gives an unused scalar no slot but an unused array one, and its frame grows upward: an array after the last
    // declaration takes the slack without moving the arrays whose addresses already match (an N64 menu handler with a
    // frame 0x18 short, KMC GCC 2.7.2: 1837 -> 1810, every saved register in place).
    let mut result = vec![];
    if let Some(&last) = ends.last().filter(|_| !arrays.is_empty()) {
        let pad = cs(&format!("\n    char {fresh}[{frame_delta}];"));
        result.push((cs(POSITIONED_FAMILY), edit(source, &[(last, last, pad)])));
    }
    let words = (frame_delta / 4) as usize;
    let mut counts = vec![1usize];
    if words != 1 {
        counts.push(words);
    }
    for count in counts {
        for &gap in order.iter().take(8) {
            let mut lines = vec![];
            for i in 0..count {
                lines.extend(cs(&format!("\n    s32 {fresh}_{i};")));
            }
            result.push((cs(POSITIONED_FAMILY), edit(source, &[(gap, gap, lines)])));
        }
    }
    result.truncate(13);
    result
}

/// `forwarded_variants(source, name, header, rows, asm, frame_delta)`: compose one measured reservation and one missing incoming call argument.
pub fn forwarded_variants(
    source: &str,
    name: &str,
    header: &str,
    rows: &[[String; 3]],
    asm: &str,
    frame_delta: i128,
) -> Option<Vec<(String, Text)>> {
    if frame_delta <= 0 || rows.iter().filter(|r| r[0] != " " && r[0] != "s").count() != 1 {
        return Some(vec![]);
    }
    let frame_rows: Vec<[Text; 3]> = rows
        .iter()
        .map(|r| {
            if r[0] == "s" {
                [cs(&r[0]), cs(&r[1]), cs(&r[2])]
            } else {
                [cs(" "), cs(&r[1]), cs(&r[1])]
            }
        })
        .collect();
    let frame = super::mips_stack::repair_layout(&frame_rows, true)?;
    let Some(frame) = frame else { return Some(vec![]) };
    let asm_c = cs(asm);
    if frame.inferred_growth != Some(frame_delta)
        || !frame.layout.local_deltas.is_empty()
        || padding(&asm_c)? != frame_delta
    {
        return Some(vec![]);
    }
    let call_rows: Vec<[String; 3]> = rows
        .iter()
        .map(|r| {
            if r[0] != "s" {
                r.clone()
            } else {
                [" ".to_string(), r[1].clone(), r[1].clone()]
            }
        })
        .collect();
    let forwarded = super::passthrough_argument_repairs::shifted_call_variants(source, name, header, asm, &call_rows).ok()?;
    let nm_c = cs(name);
    let mut out = vec![];
    for (_, candidate) in forwarded {
        for (_, padded) in variants(&candidate, &nm_c, &asm_c)? {
            out.push(("frame_reservation_with_forwarded_argument".to_string(), padded));
        }
    }
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let pairs = |v: Vec<(Text, Text)>| list(&v, |(f, t)| tuple(&[s(f), s(t)]));
    let t = |x: &str| if x == "none" { vec![] } else { text(x) };
    let _ = finditer;
    match name {
        "frame_padding_repairs.padding" => Some(padding(&t(a[0])).map_or("ni".into(), i)),
        "frame_padding_repairs.variants" => Some(variants(&text(a[0]), &text(a[1]), &t(a[2])).map_or("ni".into(), pairs)),
        "frame_padding_repairs.drop_variants" => Some(pairs(drop_variants(&text(a[0]), &text(a[1])))),
        "frame_padding_repairs.shrink_variants" => Some(shrink_variants(&text(a[0]), &text(a[1])).map_or("ni".into(), pairs)),
        "frame_padding_repairs.positioned_variants" => Some(pairs(positioned_variants(&text(a[0]), &text(a[1]), int(a[2])))),
        "frame_padding_repairs.forwarded_variants" => Some("ni".into()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn positioned(source: &str, delta: isize) -> Vec<String> {
        positioned_variants(&cs(source), &cs("f"), delta).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn a_function_without_locals_gets_the_whole_growth_as_its_only_ones() {
        let source = "s32 f(void *p, s32 q) {\n    if (g(p, q) != 0) {\n        return 1;\n    }\n    return 0;\n}\n";
        let found = positioned(source, 32);
        assert_eq!(found.len(), 2, "{found:#?}");
        let words: String = (0..8).map(|i| format!("\n    s32 __repair_unused_frame_{i};")).collect();
        assert!(found[1].starts_with(&format!("s32 f(void *p, s32 q) {{{words}\n    if (g(p, q) != 0)")), "{}", found[1]);
        // No growth, or one no small set of words explains: nothing.
        assert!(positioned(source, 0).is_empty() && positioned(source, 36).is_empty() && positioned(source, 6).is_empty());
        // A child is not padded again.
        assert!(positioned(&found[1], 32).is_empty());
    }

    #[test]
    fn declared_locals_keep_their_places() {
        let found = positioned("void f(void) {\n    s32 a;\n    g(&a);\n}\n", 4);
        assert_eq!(found.len(), 2, "{found:#?}");
        assert!(found[0].contains("s32 a;\n    s32 __repair_unused_frame_0;"), "{}", found[0]);
        assert!(found[1].contains("{\n    s32 __repair_unused_frame_0;\n    s32 a;"), "{}", found[1]);
    }

    #[test]
    fn the_gap_after_the_last_of_many_declarations_is_offered() {
        let declarations: String = (0..12).map(|i| format!("    s32 v{i};\n")).collect();
        let source = format!("void f(void) {{\n{declarations}\n    g();\n}}\n");
        let children: Vec<String> = positioned_variants(&cs(&source), &cs("f"), 8).into_iter().map(|(_, t)| t.iter().collect()).collect();
        assert!(children.iter().any(|c| c.contains("s32 v11;\n    s32 __repair_unused_frame_0;\n    s32 __repair_unused_frame_1;")), "{children:?}");
    }
}
