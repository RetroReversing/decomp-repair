//! last_use_shift_in_place.py: `t[(x >> 10) & m]` written `t[(x >>= 10) & m]` when the shift is the local's last use.
//! Complete for every argument.
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, group, re, re_m, slice, slice_from, Edit};
use super::cs;

type Text = Vec<char>;
const FAMILY: &str = "last_use_shift_in_place";
const LIMIT: usize = 6;
const IDENT: &str = r"[A-Za-z_]\w*";

/// `_python_close`: the index of the bracket that brings the depth back to zero, counted from `at` (`at` itself when it
/// is no bracket).
pub fn py_close(clean: &[char], at: usize, left: char, right: char) -> Option<usize> {
    let mut depth = 0i64;
    for i in at..clean.len() {
        depth += (clean[i] == left) as i64 - (clean[i] == right) as i64;
        if depth == 0 {
            return Some(i);
        }
    }
    None
}

pub fn loops(clean: &[char], lo: usize, hi: usize) -> Vec<(usize, usize)> {
    let mut out = vec![];
    let brace = re(r"\s*\{");
    for l in finditer(&re(r"\b(?:for|while)\s*\(|\bdo\s*\{"), clean, lo, hi) {
        let mut at = l[1].unwrap() - 1;
        if clean[at] == '(' {
            let Some(shut) = py_close(clean, at, '(', ')') else { continue };
            let Some(b) = brace.match_at(clean, shut + 1) else { continue };
            at = b[1].unwrap() - 1;
        }
        if let Some(end) = py_close(clean, at, '{', '}') {
            out.push((at, end));
        }
    }
    out
}

pub fn first_mention_is_assignment(text: &[char], var: &str) -> bool {
    let Some(m) = re(&format!(r"\b{var}\b")).search(text, 0) else { return false };
    re(&format!(r"{var}\s*=[^=]")).match_at(slice_from(text, m[0].unwrap()), 0).is_some()
}

fn word(var: &str, t: &[char]) -> bool {
    re(&format!(r"\b{var}\b")).search(t, 0).is_some()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let (lo, hi) = (part.opening + 1, part.end.saturating_sub(1));
    let region = slice(clean, lo, hi);
    if word("volatile", region) {
        return vec![];
    }
    let mut macro_names: Vec<Text> = vec![];
    let ident = re(&format!(r"{IDENT}"));
    for m in finditer(&re_m(r"^\s*#\s*define\s+\w+\(([^\n]*(?:\\\n[^\n]*)*)"), source, 0, source.len()) {
        let body = group(source, &m, 1);
        for i in ident.find_all(body) {
            macro_names.push(body[i[0].unwrap()..i[1].unwrap()].to_vec());
        }
    }
    let lps = loops(clean, lo, hi);
    let mut sites: Vec<Edit> = vec![];
    let shift_re = re(r"\(\s*([A-Za-z_]\w*)\s*(>>|<<)\s*(\d+|0[xX][0-9a-fA-F]+)\s*\)");
    for st in finditer(&re_m(r"^([ \t]*)([^;{}\n][^;{}]*;)"), clean, lo, hi) {
        let text = group(clean, &st, 2);
        let (s_start, s_end) = (st[0].unwrap(), st[1].unwrap());
        for sh in shift_re.find_all(text) {
            let var_t = group(text, &sh, 1);
            let var: String = var_t.iter().collect();
            if macro_names.iter().any(|n| n == var_t) || re(&format!(r"(?&)\s*{var}\b")).search(region, 0).is_some() {
                continue;
            }
            if re_m(&format!(r"^[ \t]*(?:unsigned\s+\w+|s32|u32|int|long|u16|s16|u8|s8)\s+{var}\s*;")).search(region, 0).is_none() {
                continue;
            }
            let rest = slice_from(text, sh[1].unwrap());
            if word(&var, rest) || word(&var, slice(text, 0, sh[0].unwrap())) {
                continue;
            }
            let later = slice(clean, s_end, hi);
            if word(&var, later) && !first_mention_is_assignment(later, &var) {
                continue;
            }
            let st_start = st[0].unwrap();
            if lps.iter().filter(|b| b.0 < st_start && st_start < b.1).any(|b| !first_mention_is_assignment(slice(clean, b.0, b.1), &var)) {
                continue;
            }
            let at = st[4].unwrap() + sh[0].unwrap();
            let op: String = group(text, &sh, 2).iter().collect();
            let amount: String = group(text, &sh, 3).iter().collect();
            sites.push((at, at + (sh[1].unwrap() - sh[0].unwrap()), cs(&format!("({var} {op}= {amount})"))));
        }
    }
    let mut out: Vec<(Text, Text)> = sites.iter().take(LIMIT).map(|s| (cs(FAMILY), edit(source, std::slice::from_ref(s)))).collect();
    if sites.len() > 1 && sites.len() <= LIMIT {
        out.push((cs(FAMILY), edit(source, &sites)));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    match name {
        "last_use_shift_in_place.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
