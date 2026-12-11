//! A signed halfword global masked in place, tested and halved as the global itself, where m2c (and a search) keep a
//! word copy and its `<< 16 >> 16` pair.
//!
//! The saved best of an N64 menu tick (SN GCC 2.7.2, `-G0 -mips3 -O2`) read:
//!
//! ```c
//! G = x = G & 0x3F;
//! x <<= 16;
//! t = x >> 16;
//! if (t < 0x20) { ... }
//! t = (u32)t >> 1;
//! ```
//!
//! and stayed 10 points off: the target's `sll $a0, $v0, 16; sra $v1, $a0, 16` keeps the shifted copy in a register
//! of its own, and every spelling with a fresh pseudo for the shift (a cast, a copy, `(x << 16) >> 16`, s16/u16
//! locals) was folded by combine into a `move` (300), since it knows the masked value's nonzero bits. The original is
//! `G &= 0x3F; if (G < 0x20) { ... } t = G / 2;` (10 -> 0). Hypothesis from the `-da` dumps, not checked against
//! every pass: the signed division expands to `(t + ((u32)t >> 31)) >> 1`, and cse, following the branch into the join,
//! writes `(u32)t >> 31` as `(u32)P >> 31` on the shifted copy P. P is then still live at the `sra`, so combine
//! cannot fold the pair; global.c gives P a register that conflicts with the masked value and the result (`$a0`); in
//! the join combine drops the `>> 31` term (P's sign bit is known clear) and turns the arithmetic shift logical (`srl`).
//!
//! Faithful: `t` equals the global's value (the global is `s16`, `t` its sign extension), and the mask is at most
//! 0x7FFF, so the value is never negative and `G / 2^k` equals `(u32)t >> k`. Only when nothing between the pair and
//! the halving calls a function or assigns the global or `t`, and the word copy is not read again.
//!
//! One child: the whole rewrite (each part alone is worse: the global test with the shift kept is 300, the division of
//! the local 200), with the word copy's declaration dropped once it is unused.

use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "masked_halfword_global_halve",
    families: &["masked_halfword_global_halve"],
    needs: &["source", "name", "header"],
    order: 1507,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "masked_halfword_global_halve";

fn is_ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn ident(s: &str) -> bool {
    let mut it = s.chars();
    matches!(it.next(), Some(c) if c.is_ascii_alphabetic() || c == '_') && it.all(is_ident)
}

/// Char offsets of whole-word occurrences of `word` in `text`.
fn words(text: &str, word: &str) -> Vec<usize> {
    let b: Vec<char> = text.chars().collect();
    let w: Vec<char> = word.chars().collect();
    let mut out = vec![];
    let mut i = 0;
    while i + w.len() <= b.len() {
        if b[i..i + w.len()] == w[..]
            && (i == 0 || !is_ident(b[i - 1]))
            && (i + w.len() == b.len() || !is_ident(b[i + w.len()]))
        {
            out.push(i);
            i += w.len();
        } else {
            i += 1;
        }
    }
    out
}

fn replace_word(text: &str, word: &str, by: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::new();
    let mut last = 0;
    for at in words(text, word) {
        out.extend(&chars[last..at]);
        out.push_str(by);
        last = at + word.chars().count();
    }
    out.extend(&chars[last..]);
    out
}

/// A call (`f(`), not a cast, keyword or `sizeof`.
fn calls(text: &str) -> bool {
    let c: Vec<char> = text.chars().collect();
    for i in 0..c.len() {
        if c[i] != '(' {
            continue;
        }
        let mut j = i;
        while j > 0 && c[j - 1] == ' ' {
            j -= 1;
        }
        let end = j;
        while j > 0 && is_ident(c[j - 1]) {
            j -= 1;
        }
        let name: String = c[j..end].iter().collect();
        if !name.is_empty() && !["if", "while", "for", "switch", "return", "sizeof"].contains(&name.as_str()) {
            return true;
        }
    }
    false
}

/// Whether `name` is assigned (not compared), incremented, or has its address taken anywhere in `text`.
fn written(text: &str, name: &str) -> bool {
    let chars: Vec<char> = text.chars().collect();
    let n = name.chars().count();
    words(text, name).into_iter().any(|at| {
        let mut k = at + n;
        while k < chars.len() && chars[k] == ' ' {
            k += 1;
        }
        let mut p = at;
        while p > 0 && chars[p - 1] == ' ' {
            p -= 1;
        }
        let prev = if p > 0 { Some(chars[p - 1]) } else { None };
        let prev2 = if p > 1 { Some(chars[p - 2]) } else { None };
        let next = chars.get(k).copied();
        let after = chars.get(k + 1).copied();
        (prev == Some('&') && prev2 != Some('&'))
            || (matches!(prev, Some('+' | '-')) && prev2 == prev)
            || (next == Some('=') && after != Some('='))
            || (matches!(next, Some('+' | '-' | '*' | '/' | '|' | '&' | '^' | '%')) && after == Some('='))
            || (matches!(next, Some('+' | '-')) && after == next)
            || (matches!(next, Some('<' | '>')) && after == next && chars.get(k + 2) == Some(&'='))
    })
}

/// A one-line statement `body;` with its indent: (indent, body).
fn statement(line: &str) -> Option<(&str, &str)> {
    let indent = &line[..line.len() - line.trim_start().len()];
    let body = line.trim().strip_suffix(';')?.trim();
    if body.contains(';') || body.contains('{') || body.contains('}') {
        return None;
    }
    Some((indent, body))
}

fn number(text: &str) -> Option<u64> {
    let t = text.trim().trim_end_matches(['u', 'U', 'l', 'L']);
    if let Some(h) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        u64::from_str_radix(h, 16).ok()
    } else {
        t.parse().ok()
    }
}

/// `G = x = RHS` with RHS `E & M` (M a constant of at most 0x7FFF, E an identifier or a parenthesised expression):
/// (G, x, E, M text).
fn masked_chain(body: &str) -> Option<(String, String, String, String)> {
    let parts: Vec<&str> = body.splitn(3, '=').collect();
    if parts.len() != 3 {
        return None;
    }
    let (global, copy, rhs) = (parts[0].trim(), parts[1].trim(), parts[2].trim());
    if !ident(global) || !ident(copy) || global == copy || rhs.starts_with('=') {
        return None;
    }
    let amp = rhs.rfind('&')?;
    let (left, mask) = (rhs[..amp].trim(), rhs[amp + 1..].trim());
    if left.ends_with('&') || mask.is_empty() {
        return None;
    }
    let m = number(mask)?;
    if m > 0x7FFF {
        return None;
    }
    let paren = left.starts_with('(') && left.ends_with(')') && balanced(&left[1..left.len() - 1]);
    if !(ident(left) || paren) || !words(left, copy).is_empty() {
        return None;
    }
    Some((global.into(), copy.into(), left.into(), mask.into()))
}

fn balanced(text: &str) -> bool {
    let mut depth = 0i32;
    for c in text.chars() {
        match c {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth < 0 {
                    return false;
                }
            }
            _ => {}
        }
    }
    depth == 0
}

fn is_sixteen(text: &str) -> bool {
    matches!(number(text), Some(16))
}

/// `x <<= 16`
fn shift_left(body: &str, copy: &str) -> bool {
    body.strip_prefix(copy)
        .and_then(|r| r.trim_start().strip_prefix("<<="))
        .is_some_and(is_sixteen)
}

/// `t = x >> 16`: t.
fn shift_right(body: &str, copy: &str) -> Option<String> {
    let (lhs, rhs) = body.split_once('=')?;
    let (lhs, rhs) = (lhs.trim(), rhs.trim());
    let amount = rhs.strip_prefix(copy)?.trim_start().strip_prefix(">>")?;
    if !ident(lhs) || lhs == copy || amount.starts_with('=') || !is_sixteen(amount) {
        return None;
    }
    Some(lhs.into())
}

/// `t = (u32)t >> k` (or `(u32) t`, `(unsigned int)`, `(unsigned)`): k.
fn halving(body: &str, value: &str) -> Option<u32> {
    let (lhs, rhs) = body.split_once('=')?;
    if lhs.trim() != value || rhs.starts_with('=') {
        return None;
    }
    let rhs = rhs.trim();
    let cast_end = rhs.strip_prefix('(')?.find(')')? + 1;
    let cast = rhs[1..cast_end].trim();
    if !["u32", "unsigned", "unsigned int", "uint"].contains(&cast) {
        return None;
    }
    let rest = rhs[cast_end + 1..].trim_start().strip_prefix(value)?.trim_start().strip_prefix(">>")?;
    let k = number(rest)?;
    (1..=14).contains(&k).then_some(k as u32)
}

/// Whether `global` is declared a signed halfword in the source or the header.
fn signed_halfword(source: &str, header: &str, global: &str) -> bool {
    source.lines().chain(header.lines()).any(|line| {
        let t = line.trim();
        let decl = t.trim_start_matches("extern ").trim_start_matches("static ").trim_start_matches("volatile ");
        let ty = ["s16 ", "short ", "signed short ", "short int ", "signed short int "]
            .iter()
            .find(|p| decl.starts_with(*p));
        let Some(ty) = ty else { return false };
        let names = decl[ty.len()..].trim_end().trim_end_matches(';');
        names.split(',').any(|n| n.trim() == global)
    })
}

pub fn variants(source: &[char], _name: &[char], header: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let src: String = source.iter().collect();
    let header: String = header.iter().collect();
    let lines: Vec<&str> = src.split_inclusive('\n').collect();
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    for i in 0..lines.len().saturating_sub(3) {
        let Some((indent, body)) = statement(lines[i]) else { continue };
        let Some((global, copy, left, mask)) = masked_chain(body) else { continue };
        let Some((_, second)) = statement(lines[i + 1]) else { continue };
        if !shift_left(second, &copy) {
            continue;
        }
        let Some((_, third)) = statement(lines[i + 2]) else { continue };
        let Some(value) = shift_right(third, &copy) else { continue };
        if value == global || !signed_halfword(&src, &header, &global) {
            continue;
        }
        // The halving: the first statement after the pair that names `value` on its left.
        let Some(j) = (i + 3..lines.len()).find(|&j| {
            statement(lines[j]).and_then(|(_, b)| halving(b, &value)).is_some()
        }) else {
            continue;
        };
        let k = halving(statement(lines[j]).unwrap().1, &value).unwrap();
        let between: String = lines[i + 3..j].concat();
        if calls(&between) || written(&between, &value) || written(&between, &global) || calls(&left) {
            continue;
        }
        // The word copy must not be read again anywhere after the pair (its declaration aside).
        let rest: String = lines[j..].concat();
        if !words(&between, &copy).is_empty() || !words(&rest, &copy).is_empty() {
            continue;
        }
        let newline = if lines[i].ends_with('\n') { "\n" } else { "" };
        let store = if left == global {
            format!("{indent}{global} &= {mask};{newline}")
        } else {
            format!("{indent}{global} = {left} & {mask};{newline}")
        };
        let (half_indent, _) = statement(lines[j]).unwrap();
        let half_newline = if lines[j].ends_with('\n') { "\n" } else { "" };
        let halved = format!("{half_indent}{value} = {global} / {};{half_newline}", 1u32 << k);
        let joined = format!(
            "{}{store}{}{halved}{}",
            lines[..i].concat(),
            replace_word(&between, &value, &global),
            lines[j + 1..].concat()
        );
        // The copy's declaration (`s32 x;` alone on its line), now unused, taken out.
        let joined = if words(&joined, &copy).len() == 1 {
            joined
                .split_inclusive('\n')
                .filter(|l| {
                    let t = l.trim();
                    !(t.ends_with(';') && !t.contains('=') && words(t, &copy).len() == 1 && t.split_whitespace().count() == 2)
                })
                .collect()
        } else {
            joined
        };
        if !out.iter().any(|(_, t)| t.iter().collect::<String>() == joined) {
            out.push((cs(FAMILY), cs(&joined)));
        }
        if out.len() >= 4 {
            break;
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "masked_halfword_global_halve.variants" => {
            let v = variants(&text(a[0]), &text(a[1]), &text(a[2]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TICK: &str = "extern s16 D_800996BC;\nextern s32 D_8009916C;\nextern s32 D_801E0634;\nvoid f(void)\n{\n    if (D_800996BC < 100) {\n        s32 t;\n        s32 x;\n\n        D_800996BC += D_8009916C;\n        D_800996BC = x = D_800996BC & 0x3F;\n        x <<= 16;\n        t = x >> 16;\n        if (t < 0x20) {\n            D_801E0634 |= 2;\n        }\n        t = (u32)t >> 1;\n        if (t >= 0x10) {\n            t = 0x1F - t;\n        }\n        g(t);\n    }\n}\n";

    fn texts(src: &str, header: &str) -> Vec<String> {
        variants(&cs(src), &cs("f"), &cs(header)).iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn masks_tests_and_halves_the_global() {
        let want = "extern s16 D_800996BC;\nextern s32 D_8009916C;\nextern s32 D_801E0634;\nvoid f(void)\n{\n    if (D_800996BC < 100) {\n        s32 t;\n\n        D_800996BC += D_8009916C;\n        D_800996BC &= 0x3F;\n        if (D_800996BC < 0x20) {\n            D_801E0634 |= 2;\n        }\n        t = D_800996BC / 2;\n        if (t >= 0x10) {\n            t = 0x1F - t;\n        }\n        g(t);\n    }\n}\n";
        assert_eq!(texts(TICK, ""), vec![want.to_string()]);
    }

    #[test]
    fn reads_the_type_from_the_header() {
        let src = TICK.replace("extern s16 D_800996BC;\n", "");
        let out = texts(&src, "extern s16 D_800996BC;\n");
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("t = D_800996BC / 2;"), "{out:?}");
    }

    #[test]
    fn an_expression_masked_is_stored_whole() {
        let src = TICK.replace("        D_800996BC += D_8009916C;\n        D_800996BC = x = D_800996BC & 0x3F;\n", "        D_800996BC = x = (D_800996BC + D_8009916C) & 0x3F;\n");
        let out = texts(&src, "");
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("        D_800996BC = (D_800996BC + D_8009916C) & 0x3F;\n"), "{out:?}");
    }

    #[test]
    fn leaves_a_word_global_alone() {
        assert!(texts(&TICK.replace("extern s16 D_800996BC;", "extern s32 D_800996BC;"), "").is_empty());
    }

    #[test]
    fn leaves_a_mask_that_can_be_negative_alone() {
        assert!(texts(&TICK.replace("& 0x3F;", "& 0xFFFF;"), "").is_empty());
    }

    #[test]
    fn leaves_a_call_between_alone() {
        assert!(texts(&TICK.replace("D_801E0634 |= 2;", "h();"), "").is_empty());
    }

    #[test]
    fn leaves_a_store_to_the_global_between_alone() {
        assert!(texts(&TICK.replace("D_801E0634 |= 2;", "D_800996BC = 1;"), "").is_empty());
    }

    #[test]
    fn leaves_a_later_read_of_the_copy_alone() {
        assert!(texts(&TICK.replace("g(t);", "g(x);"), "").is_empty());
    }
}
