//! goto_load_weight.py: offer extra allocation weight for a real indexed load in a backward-goto loop.
//! Returns `"ni"` in `dispatch` if Python raises (`AttributeError` on non-string flag or `TypeError` on `header=None`).
use super::csource::strip;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close, finditer, group, re, re_m, rstrip, slice};
use super::{cs, escape};
use std::collections::BTreeSet;

type Text = Vec<char>;
const FAMILY: &str = "goto_load_weight";
const LIMIT: usize = 120;

fn bad_flag(flag: &[char]) -> bool {
    ["-D", "-include", "-imacros", "-Wp,", "-Xpreprocessor", "@"]
        .iter()
        .any(|p| {
            let pc = cs(p);
            flag.len() >= pc.len() && flag[..pc.len()] == pc[..]
        })
}

pub fn variants(source: &[char], name: &[char], header: &[char], flags: &[Text]) -> Vec<(Text, Text)> {
    if flags.iter().any(|f| bad_flag(f)) {
        return vec![];
    }
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let body = slice(clean, part.opening + 1, part.end);
    let mut combined = Vec::with_capacity(source.len() + 1 + header.len());
    combined.extend_from_slice(source);
    combined.push('\n');
    combined.extend_from_slice(header);
    if re_m(r"^\s*#\s*(?:include(?:_next)?|import)\b").search(&combined, 0).is_some() {
        return vec![];
    }
    if re_m(r"^\s*#\s*(?:if|ifdef|ifndef|elif|else|endif)\b").search(body, 0).is_some() {
        return vec![];
    }
    let dir_matches = re_m(r"^\s*#.*(?:\\\n.*)*").find_all(&combined);
    let mut directives = vec![];
    for (idx, m) in dir_matches.iter().enumerate() {
        if idx > 0 {
            directives.push('\n');
        }
        directives.extend_from_slice(&combined[m[0].unwrap()..m[1].unwrap()]);
    }
    let macros: BTreeSet<Text> = re_m(&format!(r"^\s*#\s*define\s+({IDENT})\b"))
        .find_all(&directives)
        .into_iter()
        .map(|m| group(&directives, &m, 1).to_vec())
        .collect();
    if macros.contains(&cs("do")) || macros.contains(&cs("while")) {
        return vec![];
    }
    let mut result = vec![];
    let labels = re_m(&format!(r"^[ \t]*({IDENT})\s*:\s*\{{"));
    let load_re = re_m(&format!(r"^[ \t]*({IDENT})\s*=\s*\*\s*\(\s*({IDENT})\s*\+\s*({IDENT})\s*\)\s*;"));
    let case_kw = cs("case");
    let default_kw = cs("default");
    for label in finditer(&labels, clean, part.opening + 1, part.end) {
        let lname = group(clean, &label, 1);
        if lname == case_kw.as_slice() || lname == default_kw.as_slice() {
            continue;
        }
        let opening = label[1].unwrap() - 1;
        let Some(end) = close(clean, opening, '{', '}') else { continue };
        let l_esc: String = escape(lname).iter().collect();
        if re(&format!(r"\bgoto\s+{l_esc}\s*;")).search(slice(clean, end, part.end), 0).is_none() {
            continue;
        }
        let inner = slice(clean, opening + 1, end - 1);
        for m in load_re.find_all(inner) {
            let start = opening + 1 + m[0].unwrap();
            let stop = opening + 1 + m[1].unwrap();
            let lhs = group(inner, &m, 1);
            let base = group(inner, &m, 2);
            let index = group(inner, &m, 3);
            if macros.contains(lhs) || macros.contains(base) || macros.contains(index) {
                continue;
            }
            let prefix = rstrip(slice(clean, opening + 1, start));
            if let Some(&ch) = prefix.last() {
                if !";{}".contains(ch) {
                    continue;
                }
            }
            let stmt_src = slice(source, start, stop);
            let text_trimmed = strip(stmt_src);
            let indent: Text = stmt_src.iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect();
            for depth in [2usize, 3, 4] {
                let mut replacement = indent.clone();
                for _ in 0..depth {
                    replacement.extend("do { ".chars());
                }
                replacement.extend_from_slice(text_trimmed);
                for _ in 0..depth {
                    replacement.extend(" } while (0);".chars());
                }
                result.push((cs(FAMILY), edit(source, &[(start, stop, replacement)])));
                if result.len() >= LIMIT {
                    return result;
                }
            }
        }
    }
    result
}

fn is_ffi(a: &[&str]) -> bool {
    a.iter().any(|s| s.starts_with("u:") || s.contains("[u:") || s.contains(",u:"))
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "goto_load_weight.variants" => {
            let ffi = is_ffi(a);
            let flags: Vec<Text> = if a.len() <= 3 || a[3] == "none" || (ffi && a[3] == "0") {
                vec![]
            } else if a[3].starts_with('[') {
                let mut out = vec![];
                for item in items(a[3]) {
                    if item == "none" || item.starts_with('[') || (ffi && !item.starts_with("u:")) {
                        return Some("ni".into());
                    }
                    let t = text(item);
                    if bad_flag(&t) {
                        return Some("[]".into());
                    }
                    out.push(t);
                }
                out
            } else if ffi && !a[3].starts_with("u:") {
                return Some("ni".into());
            } else {
                let chars = text(a[3]);
                for &c in &chars {
                    if bad_flag(&[c]) {
                        return Some("[]".into());
                    }
                }
                chars.into_iter().map(|c| vec![c]).collect()
            };
            if a.len() < 2 || a[0] == "none" || a[1] == "none" || (ffi && (!a[0].starts_with("u:") || !a[1].starts_with("u:"))) {
                return Some("ni".into());
            }
            let source = text(a[0]);
            let fname = text(a[1]);
            if view(&source, &fname).is_none() {
                return Some("[]".into());
            }
            if a.len() > 2 && (a[2] == "none" || (ffi && !a[2].starts_with("u:"))) {
                return Some("ni".into());
            }
            let header = if a.len() > 2 { text(a[2]) } else { vec![] };
            let v = variants(&source, &fname, &header, &flags);
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
