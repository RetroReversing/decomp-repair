//! loop_role_rename.py: a loop's own variable written as one of the function's long-lived locals that is free there.
//! Complete for every argument (the typed `close_every` kernel answers as the pure-Python loop ported here).
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, group, re, re_m, slice};
use super::wave3_m_util::sub;
use super::cs;

type Text = Vec<char>;

const FAMILY: &str = "loop_role_rename";
const LIMIT: usize = 24;
const TYPE: &str = r"(?:unsigned\s+(?:int|short|char|long)|signed\s+(?:int|short|char)|s32|u32|s16|u16|s8|u8|int|long|short)";

fn word(v: &[char]) -> crate::pyre::Regex {
    re(&format!(r"\b{}\b", v.iter().collect::<String>()))
}

fn first_mention_is_assignment(text: &[char], var: &[char]) -> bool {
    let Some(m) = word(var).search(text, 0) else { return false };
    let v: String = var.iter().collect();
    match re(&format!(r"{v}\s*=(?!=)([^;]*)[;)]")).match_at(text, m[0].unwrap()) {
        Some(a) => word(var).search(group(text, &a, 1), 0).is_none(),
        None => false,
    }
}

fn py_close(text: &[char], at: usize, left: char, right: char) -> Option<usize> {
    let mut depth = 0i64;
    for i in at..text.len() {
        depth += (text[i] == left) as i64 - (text[i] == right) as i64;
        if depth == 0 {
            return Some(i);
        }
    }
    None
}

pub fn loops(clean: &[char], lo: usize, hi: usize) -> Vec<(usize, usize, usize)> {
    let mut out = vec![];
    let keyword = re(r"\b(for|while)\s*\(|\bdo\s*\{");
    let brace = re(r"\s*\{");
    let tail_re = re(r"\s*while\s*\(");
    let rbrace = re(r"}\s*$");
    for key in finditer(&keyword, clean, lo, hi) {
        let ks = key[0].unwrap();
        if key[2].is_some() && group(clean, &key, 1) == &cs("while")[..] && rbrace.search(slice(clean, lo, ks), 0).is_some() {
            continue;
        }
        let at = key[1].unwrap() - 1;
        if clean[at] == '(' {
            let Some(shut) = py_close(clean, at, '(', ')') else { continue };
            let Some(b) = brace.match_at(clean, shut + 1) else { continue };
            let body = b[1].unwrap() - 1;
            let Some(end) = py_close(clean, body, '{', '}') else { continue };
            out.push((ks, body, end + 1));
        } else {
            let tail = py_close(clean, at, '{', '}').and_then(|end| tail_re.match_at(clean, end + 1));
            let Some(tail) = tail else { continue };
            let Some(shut) = py_close(clean, tail[1].unwrap() - 1, '(', ')') else { continue };
            out.push((ks, at, shut + 1));
        }
    }
    out
}

fn dead_after(clean: &[char], var: &[char], start: usize, end: usize, hi: usize, loops: &[(usize, usize, usize)]) -> bool {
    let later = slice(clean, end, hi);
    if word(var).search(later, 0).is_some() && !first_mention_is_assignment(later, var) {
        return false;
    }
    for &(s, body, e) in loops {
        if s < start && end <= e && !first_mention_is_assignment(slice(clean, body + 1, e), var) {
            return false;
        }
    }
    true
}

fn put<V>(map: &mut Vec<(Text, V)>, k: Text, v: V) {
    match map.iter_mut().find(|(n, _)| *n == k) {
        Some(e) => e.1 = v,
        None => map.push((k, v)),
    }
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let (clean, lo, hi) = (&part.clean, part.opening + 1, part.end.saturating_sub(1));
    let body = slice(clean, lo, hi);
    if re(r"\bvolatile\b").search(body, 0).is_some() {
        return vec![];
    }
    let mut macro_names: Vec<Text> = vec![];
    let ident = re(r"[A-Za-z_]\w*");
    for m in re_m(r"^\s*#\s*define\s+\w+\(([^\n]*(?:\\\n[^\n]*)*)").find_all(source) {
        for w in ident.find_all(group(source, &m, 1)) {
            macro_names.push(group(group(source, &m, 1), &w, 0).to_vec());
        }
    }
    let mut depth_zero: Vec<(Text, Text)> = vec![];
    let decl = re_m(&format!(r"^[ \t]*({TYPE})[ \t]+([A-Za-z_]\w*)[ \t]*;"));
    let ws = re(r"\s+");
    for d in finditer(&decl, clean, lo, hi) {
        let before = slice(clean, lo, d[0].unwrap());
        let balance = before.iter().filter(|&&c| c == '{').count() as i64 - before.iter().filter(|&&c| c == '}').count() as i64;
        if balance == 0 {
            let t = sub(&ws, &[' '], group(clean, &d, 1), 0);
            put(&mut depth_zero, group(clean, &d, 2).to_vec(), t);
        }
    }
    let names: Vec<Text> = depth_zero
        .iter()
        .map(|(n, _)| n.clone())
        .filter(|v| {
            let s: String = v.iter().collect();
            !macro_names.contains(v) && re(&format!(r"(?&)\s*{s}\b")).search(body, 0).is_none()
        })
        .collect();
    if re(r"\bgoto\b").search(body, 0).is_some() {
        return vec![];
    }
    let lps = loops(clean, lo, hi);
    let uses: Vec<usize> = names.iter().map(|v| word(v).find_all(body).len()).collect();
    let uses_of = |n: &Text| uses[names.iter().position(|x| x == n).unwrap()];
    let kind = |n: &Text| depth_zero.iter().find(|(k, _)| k == n).unwrap().1.clone();
    let mut sites: Vec<(usize, (usize, usize, Text))> = vec![];
    for &(start, _, end) in &lps {
        let text = slice(clean, start, end);
        for v in &names {
            if word(v).search(text, 0).is_none() || !first_mention_is_assignment(text, v) {
                continue;
            }
            if !dead_after(clean, v, start, end, hi, &lps) {
                continue;
            }
            let mut ordered: Vec<&Text> = names.iter().collect();
            ordered.sort_by(|a, b| uses_of(b).cmp(&uses_of(a)));
            for w in ordered {
                if w == v || kind(w) != kind(v) || word(w).search(text, 0).is_some() {
                    continue;
                }
                if !dead_after(clean, w, start, end, hi, &lps) {
                    continue;
                }
                if word(w).search(slice(clean, lo, start), 0).is_none() {
                    continue;
                }
                let renamed = sub(&word(v), w, slice(source, start, end), 0);
                sites.push((uses_of(w), (start, end, renamed)));
            }
        }
    }
    sites.sort_by(|a, b| b.0.cmp(&a.0));
    let mut seen: Vec<Text> = vec![];
    let mut out = vec![];
    for (_, site) in sites {
        let t = edit(source, &[site]);
        if t != source && !seen.contains(&t) {
            seen.push(t.clone());
            out.push((FAMILY.to_string(), t));
        }
        if out.len() >= LIMIT {
            break;
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "loop_role_rename.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => Some("ni".to_string()),
    }
}
