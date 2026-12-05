//! A store's value staged in a temporary so a local's last use, a shift, happens in place between the staging and the
//! store (`t = (a >> 16) | (b << 16); a <<= 16; *p = t;`), with the later expression's other half staged in the same
//! temporary and its result written back into an operand it no longer needs (`t = X; b = t | a; G = b; return b;`).
//!
//! Why: a 19-instruction random-number step in an N64 game (KMC GCC 2.7.2 at `-O1`, where no first scheduler moves
//! insns, so the source order is the instruction order) kept `sll $v0,$v0,16` of the old seed between the first word's
//! `or` and its `sw`, and returned through `move $v0,$a2`: the result lived in the operand's register. A draft that
//! writes `r = X | (a << 16);` puts the shift after the store and the result straight into `$v0`. Each of the edits
//! alone scored the same or worse (435, 285, 420, 240, 225); only the combination was exact (60 -> 0 for the last one,
//! 435 -> 0 for all of them), so every subset is offered as one child, the full set first.
use super::integer_repair_support::view;
use super::{cs, RustRepairMeta};

type Text = Vec<char>;
const FAMILY: &str = "staged_shift_result_reuse";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "staged_shift_result_reuse",
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 167,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const SCALARS: &[&str] = &["u32", "s32", "u16", "s16", "u8", "s8", "int", "unsigned int", "unsigned", "long"];

fn ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// Byte offsets of `w` in `s` as a whole word.
fn words(s: &str, w: &str) -> Vec<usize> {
    let b = s.as_bytes();
    let mut out = vec![];
    let mut from = 0;
    while let Some(i) = s[from..].find(w) {
        let at = from + i;
        let before = at == 0 || !ident_char(b[at - 1] as char);
        let after = at + w.len() >= b.len() || !ident_char(b[at + w.len()] as char);
        if before && after {
            out.push(at);
        }
        from = at + w.len();
    }
    out
}

fn has_word(s: &str, w: &str) -> bool {
    !words(s, w).is_empty()
}

fn rename(s: &str, from: &str, to: &str) -> String {
    let mut out = String::new();
    let mut last = 0;
    for at in words(s, from) {
        out.push_str(&s[last..at]);
        out.push_str(to);
        last = at + from.len();
    }
    out.push_str(&s[last..]);
    out
}

fn is_ident(s: &str) -> bool {
    !s.is_empty() && s.chars().all(ident_char) && !s.chars().next().unwrap().is_ascii_digit()
}

/// `TYPE a [= init], b;` declarations of plain scalars: (name, type).
fn declared(line: &str) -> Option<Vec<(String, String)>> {
    let t = line.trim();
    let t = t.strip_suffix(';')?;
    let ty = SCALARS.iter().filter(|ty| t.starts_with(&format!("{ty} "))).max_by_key(|ty| ty.len())?;
    let rest = &t[ty.len()..];
    let mut out = vec![];
    for part in rest.split(',') {
        let name = part.split('=').next()?.trim();
        if name.starts_with('*') {
            continue;
        }
        if !is_ident(name) {
            return None;
        }
        out.push((name.to_string(), ty.to_string()));
    }
    Some(out)
}

fn is_declaration(line: &str) -> bool {
    let t = line.trim_start();
    let starts = ["u32 ", "s32 ", "u16 ", "s16 ", "u8 ", "s8 ", "int ", "unsigned ", "long ", "f32 ", "f64 ", "void ", "struct ", "const "];
    starts.iter().any(|s| t.starts_with(s)) && t.ends_with(';')
}

/// A simple assignment `lhs = rhs;` on one line: (indent, lhs, rhs).
fn assignment(line: &str) -> Option<(String, String, String)> {
    let indent: String = line.chars().take_while(|c| c.is_whitespace()).collect();
    let t = line.trim().strip_suffix(';')?;
    if t.contains('{') || t.contains('}') || t.starts_with("return") || t.starts_with("if") {
        return None;
    }
    let eq = t.find('=')?;
    let before = t[..eq].chars().last()?;
    if "=!<>+-*/%&|^".contains(before) || t[eq + 1..].starts_with('=') {
        return None;
    }
    Some((indent, t[..eq].trim().to_string(), t[eq + 1..].trim().to_string()))
}

/// The rhs split at a top-level `op` around the shift text: (other half, op, shift first).
fn split_around(rhs: &str, shift: &str) -> Option<(String, String, bool)> {
    for op in ["|", "^", "+", "&"] {
        if let Some(other) = rhs.strip_suffix(shift).and_then(|r| r.trim_end().strip_suffix(op)) {
            return Some((other.trim().to_string(), op.to_string(), false));
        }
        if let Some(other) = rhs.strip_prefix(shift).and_then(|r| r.trim_start().strip_prefix(op)) {
            return Some((other.trim().to_string(), op.to_string(), true));
        }
    }
    None
}

/// The local's shift `(a << K)` / `(a >> K)` as written in `s`, when it is `a`'s only mention there.
fn only_shift(s: &str, a: &str) -> Option<(String, String, String)> {
    if words(s, a).len() != 1 {
        return None;
    }
    let at = words(s, a)[0];
    let open = s[..at].trim_end();
    if !open.ends_with('(') {
        return None;
    }
    let open_at = open.len() - 1;
    let close = s[at..].find(')')? + at;
    let inner = s[at + a.len()..close].trim();
    let op = if inner.starts_with("<<") { "<<" } else if inner.starts_with(">>") { ">>" } else { return None };
    let amount = inner[2..].trim();
    if amount.is_empty() || !amount.chars().all(|c| c.is_ascii_alphanumeric()) {
        return None;
    }
    Some((s[open_at..=close].to_string(), op.to_string(), amount.to_string()))
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean: String = part.clean.iter().collect();
    let src: String = source.iter().collect();
    // Work on char offsets converted to byte offsets of the String forms (identical when ASCII).
    if !src.is_ascii() {
        return vec![];
    }
    let (lo, hi) = (part.opening + 1, part.end.saturating_sub(1));
    let body = &clean[lo..hi];
    if body.contains("volatile") || body.contains("goto") {
        return vec![];
    }
    let lines: Vec<&str> = src[lo..hi].split('\n').collect();
    let clean_lines: Vec<&str> = body.split('\n').collect();
    if lines.len() != clean_lines.len() || lines.iter().zip(&clean_lines).any(|(a, b)| a != b) {
        return vec![]; // comments in the body: keep it simple.
    }
    let mut types: Vec<(String, String)> = vec![];
    let mut last_decl = None;
    for (i, l) in lines.iter().enumerate() {
        if is_declaration(l) {
            last_decl = Some(i);
            if let Some(d) = declared(l) {
                types.extend(d);
            }
        }
    }
    let Some(last_decl) = last_decl else { return vec![] };
    let type_of = |n: &str| types.iter().find(|(v, _)| v == n).map(|(_, t)| t.clone());
    let mut out: Vec<(Text, Text)> = vec![];
    for i in last_decl + 1..lines.len() {
        let Some((ind1, lhs1, e1)) = assignment(lines[i]) else { continue };
        if is_ident(&lhs1) && type_of(&lhs1).is_some() {
            continue; // the first statement is a store, not a local's assignment
        }
        for j in i + 1..lines.len() {
            let Some((ind2, r, e2)) = assignment(lines[j]) else { continue };
            for (a, aty) in types.iter() {
                if !has_word(&e1, a) || has_word(&lhs1, a) {
                    continue;
                }
                let Some((shift, op, amount)) = only_shift(&e2, a) else { continue };
                if has_word(&r, a) || lines[i + 1..j].iter().any(|l| has_word(l, a)) || lines[j + 1..].iter().any(|l| has_word(l, a)) {
                    continue;
                }
                let Some((other, bop, shift_first)) = split_around(&e2, &shift) else { continue };
                let temp = ["t", "temp", "tmp", "staged"].into_iter().find(|t| !has_word(&src, t)).unwrap_or("staged");
                // The operand the result can be written back into: a local of the result's type read in the other
                // half and never after this statement.
                let reuse = if is_ident(&r) && type_of(&r).is_some() && !lines[last_decl + 1..j].iter().any(|l| has_word(l, &r)) {
                    types
                        .iter()
                        .find(|(b, bt)| Some(bt.clone()) == type_of(&r) && b != a && b != &r && has_word(&other, b) && !lines[j + 1..].iter().any(|l| has_word(l, b)))
                        .map(|(b, _)| b.clone())
                } else {
                    None
                };
                let combos: &[(bool, bool, bool)] = &[
                    (true, true, true),
                    (true, true, false),
                    (true, false, true),
                    (true, false, false),
                    (false, true, true),
                    (false, true, false),
                    (false, false, true),
                ];
                for &(stage, stage_other, write_back) in combos {
                    if write_back && reuse.is_none() {
                        continue;
                    }
                    let mut new: Vec<String> = lines.iter().map(|l| l.to_string()).collect();
                    let mut uses_temp = false;
                    let a_term = if stage { a.clone() } else { shift.clone() };
                    if stage {
                        new[i] = format!("{ind1}{temp} = {e1};\n{ind1}{a} {op}= {amount};\n{ind1}{lhs1} = {temp};");
                        uses_temp = true;
                    }
                    let dest = if write_back { reuse.clone().unwrap() } else { r.clone() };
                    let half = if stage_other {
                        uses_temp = true;
                        temp.to_string()
                    } else {
                        other.clone()
                    };
                    let rhs = if shift_first { format!("{a_term} {bop} {half}") } else { format!("{half} {bop} {a_term}") };
                    new[j] = if stage_other { format!("{ind2}{temp} = {other};\n{ind2}{dest} = {rhs};") } else { format!("{ind2}{dest} = {rhs};") };
                    if write_back {
                        for l in new.iter_mut().skip(j + 1) {
                            *l = rename(l, &r, &dest);
                        }
                    }
                    if uses_temp {
                        new[last_decl] = format!("{}\n{}{} {};", new[last_decl], lines[last_decl].chars().take_while(|c| c.is_whitespace()).collect::<String>(), aty, temp);
                    }
                    let text = format!("{}{}{}", &src[..lo], new.join("\n"), &src[hi..]);
                    if text != src && !out.iter().any(|(_, t)| t.iter().collect::<String>() == text) {
                        out.push((cs(FAMILY), cs(&text)));
                    }
                }
                if out.len() >= 14 {
                    return out;
                }
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    match name {
        "staged_shift_result_reuse.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DRAFT: &str = "s32 step(void) {
    u32 a = D_800C0120;
    u32 *p = &D_800C0124;
    u32 b = *p;
    u32 r;
    *p = (a >> 16) | (b << 16);
    r = (((b >> 3) ^ b) >> 4 & 0xFFFF) | (a << 16);
    D_800C0120 = r;
    return r;
}
";

    fn texts(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("step")).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    #[test]
    fn offers_the_whole_combination_first() {
        let got = texts(DRAFT);
        assert!(!got.is_empty());
        let first = &got[0];
        assert!(first.contains("    t = (a >> 16) | (b << 16);\n    a <<= 16;\n    *p = t;\n"), "{first}");
        assert!(first.contains("    t = (((b >> 3) ^ b) >> 4 & 0xFFFF);\n    b = t | a;\n    D_800C0120 = b;\n    return b;\n"), "{first}");
        assert!(first.contains("    u32 t;\n"), "{first}");
    }

    #[test]
    fn offers_each_subset() {
        let got = texts(DRAFT);
        assert_eq!(got.len(), 7);
        assert!(got.iter().any(|t| t.contains("    b = (((b >> 3) ^ b) >> 4 & 0xFFFF) | (a << 16);\n    D_800C0120 = b;")));
        assert!(got.iter().any(|t| t.contains("a <<= 16;") && t.contains("r = (((b >> 3) ^ b) >> 4 & 0xFFFF) | a;")));
    }

    #[test]
    fn declines_when_the_local_is_read_again() {
        let src = DRAFT.replace("return r;", "return r + a;");
        assert!(texts(&src).is_empty());
    }

    #[test]
    fn keeps_the_result_when_the_operand_lives_on() {
        let src = DRAFT.replace("return r;", "return r + b;");
        let got = texts(&src);
        assert!(!got.is_empty());
        assert!(got.iter().all(|t| !t.contains("    b = t | a;")));
    }
}
