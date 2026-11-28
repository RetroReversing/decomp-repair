//! store_constant_web.py: the constants a loop stores to one field, written through one local the way the game set them.
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{close, close_paren, finditer, group, py_int, re, re_m, span};

type Text = Vec<char>;

const FAMILY: &str = "store_constant_web";
const LIMIT: usize = 8;

/// `_body`: (start, end) of the braces of the loop whose keyword match is `loop_`.
fn body(clean: &[char], loop_: &[Option<usize>]) -> Option<(usize, usize)> {
    let (ls, le) = (loop_[0].unwrap(), loop_[1].unwrap());
    let opening = if clean[ls..].starts_with(&['d', 'o']) {
        ls + clean[ls..].iter().position(|&c| c == '{')?
    } else {
        let past = close_paren(clean, le - 1)?;
        let rest = past + clean[past..].iter().take_while(|&&c| crate::scan::py_isspace(c)).count();
        if rest >= clean.len() || clean[rest] != '{' {
            return None;
        }
        rest
    };
    let past = close(clean, opening, '{', '}')?;
    Some((opening, past - 1))
}

/// `_free(clean)`: a name the function does not use.
fn free(clean: &[char]) -> String {
    let (mut name, mut k) = ("value".to_string(), 2);
    while re(&format!(r"\b{name}\b")).search(clean, 0).is_some() {
        name = format!("value{k}");
        k += 1;
    }
    name
}

/// `int(text, 0)` for `0x..` or `\d+`; `None` where Python raises (a leading zero, or a value too wide).
fn int0(t: &[char]) -> Option<i128> {
    if t.len() >= 2 && t[0] == '0' && (t[1] == 'x' || t[1] == 'X') {
        return py_int(t, 16);
    }
    if !t.iter().all(|c| c.is_ascii_digit()) {
        return None;
    }
    if t.len() > 1 && t[0] == '0' && t.iter().any(|&c| c != '0') {
        return None;
    }
    py_int(t, 10)
}

/// `variants(source, name, header='')`; `None` where Python raises (`int('010', 0)`) so the Python answers.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    if re(r"\b(?:asm|__asm__)\b").search(part.body(), 0).is_some() {
        return Some(vec![]);
    }
    let clean = &part.clean;
    type Key = ((usize, usize), Text);
    let mut groups: Vec<(Key, Vec<Vec<Option<usize>>>)> = vec![];
    let looper = re(r"\b(?:for|while)\s*\(|\bdo\s*\{");
    let store = re_m(r"(?m)^(?P<indent>[ \t]*)(?P<base>[A-Za-z_]\w*)(?P<field>(?:->|\.)\w+(?:\[\s*\d+\s*\])?)\s*=\s*(?P<value>0[xX][0-9a-fA-F]+|\d+)\s*;");
    for lp in finditer(&looper, clean, part.opening + 1, part.end) {
        let Some(sp) = body(clean, &lp) else { continue };
        for st in finditer(&store, clean, sp.0, sp.1) {
            if st[0].unwrap() < sp.0 {
                continue;
            }
            let field: Text = group(clean, &st, 3).iter().filter(|&&c| !crate::scan::py_isspace(c)).copied().collect();
            let key = (sp, field);
            match groups.iter_mut().find(|g| g.0 == key) {
                Some(g) => g.1.push(st),
                None => groups.push((key, vec![st])),
            }
        }
    }
    let local: Text = free(clean).chars().collect();
    let decls: Vec<_> = re_m(r"(?m)^[ \t]*(?:[A-Za-z_]\w*\s+)+\**\s*[A-Za-z_]\w*\s*;")
        .find_all(&clean[..part.end.min(clean.len())])
        .into_iter()
        .filter(|d| d[0].unwrap() > part.opening)
        .collect();
    let insert = decls.first().map_or(part.opening + 1, |d| d[1].unwrap());
    let mut decl_text: Text = "\n    s32 ".chars().collect();
    decl_text.extend_from_slice(&local);
    decl_text.push(';');
    let declaration = (insert, insert, decl_text);
    let mut children: Vec<Text> = vec![];
    for (_, stores) in &groups {
        let mut values = vec![];
        for s in stores {
            values.push(int0(group(clean, s, 4))?);
        }
        let distinct: std::collections::BTreeSet<_> = values.iter().collect();
        if distinct.len() < 2 || !values.iter().any(|&v| v != 0) || stores.len() < 2 {
            continue;
        }
        let first = values.iter().position(|&v| v != 0).unwrap();
        for (n, chosen) in [&stores[first..], &stores[..]].into_iter().enumerate() {
            // `chosen is not stores`: the slice from `first` is always a new list, so a single store there is skipped.
            if chosen.len() < 2 && n == 0 {
                continue;
            }
            let mut edits = vec![declaration.clone()];
            for s in chosen {
                let indent = group(clean, s, 1);
                let mut r: Text = indent.to_vec();
                r.extend_from_slice(&local);
                r.extend(" = ".chars());
                r.extend_from_slice(group(clean, s, 4));
                r.extend(";\n".chars());
                r.extend_from_slice(indent);
                r.extend_from_slice(group(clean, s, 2));
                r.extend_from_slice(group(clean, s, 3));
                r.extend(" = ".chars());
                r.extend_from_slice(&local);
                r.push(';');
                edits.push((span(s, 0).0, span(s, 0).1, r));
            }
            children.push(edit(source, &edits));
        }
    }
    let mut out: Vec<(String, Text)> = vec![];
    let mut seen: Vec<Text> = vec![];
    for t in children {
        if seen.contains(&t) {
            continue;
        }
        seen.push(t.clone());
        if t != source {
            out.push((FAMILY.to_string(), t));
        }
    }
    out.truncate(LIMIT);
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "store_constant_web.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Some(r) => list(&r, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])),
            None => "ni".to_string(),
        }),
        _ => None,
    }
}
