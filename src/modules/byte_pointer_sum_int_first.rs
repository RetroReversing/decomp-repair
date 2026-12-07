//! byte_pointer_sum_int_first.py: a byte pointer plus a byte index under a pointer cast, written as an integer sum with the index first.
use super::integer_repair_support::{edit, view, View, IDENT};
use super::wave3_m_util::{finditer, grp, rstrip, strip};
use super::{cs, escape, rx};

const FAMILY: &str = "byte_pointer_sum_int_first";
const LIMIT: usize = 8;
const TERM: &str = r"(?:[^;=(){}+]|\([^;=(){}]*\))+?";
const BYTE_TYPES: [&str; 9] = ["char", "u8", "s8", "void", "M2C_UNK8", "int8_t", "uint8_t", "Byte", "u_char"];
const QUALIFIERS: [&str; 10] = ["extern", "static", "const", "register", "volatile", "struct", "union", "enum", "signed", "unsigned"];
type Text = Vec<char>;

fn st(t: &[char]) -> String { t.iter().collect() }

/// `_byte_pointer(clean, name)`: whether `name` is declared as a pointer or array of one-byte elements.
pub fn byte_pointer(clean: &[char], name: &[char]) -> bool {
    let e = escape(name);
    let first = rx(&[&cs(&format!(r"\b(?P<type>{IDENT})\s*(?P<stars>\*+)\s*")), &e, &cs(r"\b(?!\s*\()")], 0);
    let tail = rx(&[&cs(&format!(r"({IDENT})$"))], 0);
    for hit in first.find_all(clean) {
        let before = rstrip(&clean[..hit[0].unwrap()]);
        let word = tail.search(before, 0).map(|m| st(grp(before, &m, 1).unwrap())).unwrap_or_default();
        if before.is_empty() || ";{}(,".contains(*before.last().unwrap()) || QUALIFIERS.contains(&word.as_str()) {
            return grp(clean, &hit, 2).unwrap().len() == 1 && BYTE_TYPES.contains(&st(grp(clean, &hit, 1).unwrap()).as_str());
        }
    }
    let second = rx(&[&cs(&format!(r"\b(?P<type>{IDENT})\s+")), &e, &cs(r"\s*\[")], 0);
    for hit in second.find_all(clean) {
        let ty = st(grp(clean, &hit, 1).unwrap());
        if !QUALIFIERS.contains(&ty.as_str()) { return BYTE_TYPES.contains(&ty.as_str()); }
    }
    false
}

/// `_close(text, start)`: the index of the `)`/`]` that closes the opener before `start`, or -1.
pub fn close(text: &[char], start: usize) -> isize {
    let mut depth = 1;
    for i in start..text.len() {
        if text[i] == '(' || text[i] == '[' { depth += 1; } else if text[i] == ')' || text[i] == ']' {
            depth -= 1;
            if depth == 0 { return i as isize; }
        }
    }
    -1
}

fn any_of(set: &str, t: &[char]) -> bool { t.iter().any(|c| set.contains(*c)) }

fn whole(t: &[char]) -> bool { t.first() == Some(&'(') && close(t, 1) == t.len() as isize - 1 }

fn join(parts: &[&[char]]) -> Text { parts.iter().flat_map(|p| p.iter().copied()).collect() }

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    // A word-sized integer cast too: `a3 = (s32) (p + i * 0x1C);` (an IDO-built N64 game, an element address held in
    // a `u8 *` local) only gave the target's `addu a3,base,off` as `(s32) p + i * 0x1C` (10 -> 0).
    let site = rx(&[&cs(&format!(r"\(\s*(?:[A-Za-z_][\w \t]*\*|s32|u32|int|unsigned int|unsigned|uintptr_t|intptr_t)\s*\)\s*\(\s*(?P<p>{IDENT})\s*\+\s*(?!\+)"))], 0);
    let reject = rx(&[&cs(&format!(r"(?<![=!<>])=(?!=)|\+\+|--|\(\s*\)|\b{IDENT}\s*\("))], 0);
    let mut found: Vec<(usize, usize, Text, Text)> = vec![];
    for hit in finditer(&site, clean, part.opening, part.end) {
        let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
        let end = close(clean, he);
        if end < 0 || clean[end as usize] != ')' { continue; }
        let end = end as usize;
        let index = strip(&clean[he..end]);
        let p = grp(clean, &hit, 1).unwrap();
        let _ = hs;
        if index.is_empty() || reject.search(index, 0).is_some()
            || rx(&[&cs(r"\b"), &escape(p), &cs(r"\b")], 0).search(index, 0).is_some()
            || !byte_pointer(clean, p) || "*&".contains(index[0]) { continue; }
        let wrapped: Text = if any_of("<>&|^?:=!", index) && !whole(index) { join(&[&cs("("), index, &cs(")")]) } else { index.to_vec() };
        found.push((hit[2].unwrap(), end, p.to_vec(), wrapped));
    }
    found.truncate(LIMIT);
    let mut out: Vec<(Text, Text)> = vec![];
    for order in 0..2 {
        let edits: Vec<(usize, usize, Text)> = found.iter().map(|(s0, e0, p, w)| {
            let r = if order == 0 { join(&[w, &cs(" + (s32) "), p]) } else { join(&[&cs("(s32) "), p, &cs(" + "), w]) };
            (*s0, *e0, r)
        }).collect();
        for one in &edits { out.push((cs(FAMILY), edit(source, std::slice::from_ref(one)))); }
        if edits.len() > 1 { out.push((cs(FAMILY), edit(source, &edits))); }
    }
    out.extend(nested(source, &part));
    out
}

/// `_nested(source, part)`: `v = X + (P + I);` with P a byte pointer.
pub fn nested(source: &[char], part: &View) -> Vec<(Text, Text)> {
    let clean = &part.clean;
    let re = rx(&[&cs(&format!(r"(?<![\w.>])(?P<v>{IDENT})\s*=\s*(?P<x>{TERM})\s*\+\s*\(\s*(?P<p>{IDENT})\s*\+\s*(?P<i>{TERM})\s*\)\s*;"))], 0);
    let mut out = vec![];
    for hit in finditer(&re, clean, part.opening, part.end) {
        let (x, i, p) = (strip(grp(clean, &hit, 2).unwrap()), strip(grp(clean, &hit, 4).unwrap()), grp(clean, &hit, 3).unwrap());
        if x.is_empty() || i.is_empty() || !byte_pointer(clean, p) || "*&".contains(x[0]) || "*&".contains(i[0]) { continue; }
        let word = rx(&[&cs(r"\b"), &escape(p), &cs(r"\b")], 0);
        if word.search(x, 0).is_some() || word.search(i, 0).is_some() { continue; }
        if rx(&[&cs(r"\+\+|--|[<>&|^?:!]")], 0).search(x, 0).is_some() { continue; }
        let inner: Text = if any_of("<>&|^?:!", i) && !whole(i) { join(&[&cs("("), i, &cs(")")]) } else { i.to_vec() };
        let forms = [join(&[&inner, &cs(" + (s32) "), p]), join(&[&cs("(s32) "), p, &cs(" + "), &inner])];
        for form in forms {
            let (start, end) = (hit[4].unwrap(), hit[1].unwrap() - 1);
            let rep = join(&[&cs("(void *) ("), x, &cs(" + ("), &form, &cs("))")]);
            out.push((cs(FAMILY), edit(source, &[(start, end, rep)])));
            if out.len() >= LIMIT { return out; }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "byte_pointer_sum_int_first.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    #[test]
    fn integer_cast_sum_is_rewritten_base_first() {
        let src = "void f(u8 *arg0, s32 i) {\n    u8 *a3;\n    a3 = (s32) (arg0 + i * 0x1C);\n    g(a3);\n}\n";
        let out = run(src);
        assert!(out.iter().any(|t| t.contains("a3 = (s32) ((s32) arg0 + i * 0x1C);")), "{out:?}");
        assert!(out.iter().any(|t| t.contains("a3 = (s32) (i * 0x1C + (s32) arg0);")), "{out:?}");
    }

    #[test]
    fn integer_cast_of_word_pointer_is_left_alone() {
        let src = "void f(s32 *arg0, s32 i) {\n    s32 a3;\n    a3 = (s32) (arg0 + i);\n    g(a3);\n}\n";
        assert!(run(src).is_empty());
    }
}
