//! late_param_copy_drop.py: a parameter copied into a local only after the local was already read: the reads use the parameter.
//! Complete.
use super::integer_repair_support::{address_taken, edit, view, IDENT};
use super::parameter_copy_drop_repairs::{norm, parameters, TYPE};
use super::pattern_repairs::{finditer, group, re, re_m, Edit};
use super::staged_store_first;
use super::wave3_m_util::strip;
use super::cs;

type Text = Vec<char>;
const FAMILY: &str = "late_param_copy_drop";
const LIMIT: usize = 8;

fn g(t: &[char]) -> String {
    t.iter().collect()
}

fn name_re(word: &[char]) -> crate::pyre::Regex {
    re(&format!(r"(?<![\w.])(?<!->){}\b", g(word)))
}

/// `_drop(source, name)`.
fn drop_copy(source: &[char], name: &[char]) -> Option<Text> {
    let part = view(source, name)?;
    let body = part.body();
    if re_m(r"\b(?:asm|__asm__|setjmp|longjmp)\b|^\s*#").search(body, 0).is_some() {
        return None;
    }
    let base = part.opening + 1;
    let params = parameters(&part);
    let copy_re = re_m(&format!(r"(?:(?<=[;{{}}])|^)[ \t]*({IDENT})[ \t]*=[ \t]*({IDENT})[ \t]*;"));
    for copy in finditer(&copy_re, body, 0, body.len()) {
        let (local, param) = (group(body, &copy, 1), group(body, &copy, 2));
        let (cst, cen) = (copy[0].unwrap(), copy[1].unwrap());
        let Some(ptype) = params.iter().find(|(k, _)| k == param).map(|(_, v)| v) else { continue };
        if params.iter().any(|(k, _)| k == local) || local == param {
            continue;
        }
        let before = &body[..cst];
        if before.iter().filter(|&&c| c == '{').count() != before.iter().filter(|&&c| c == '}').count() {
            continue;
        }
        let rest: Text = [before, &body[cen..]].concat();
        if name_re(param).search(&rest, 0).is_some() || address_taken(&rest, local) {
            continue;
        }
        let decl_re = re_m(&format!(r"^[ \t]*(?:register\s+)?({TYPE})((?:\s*\*)*)\s*\b{}\s*;[ \t]*\n", g(local)));
        let Some(declaration) = decl_re.search(before, 0) else { continue };
        let stars = group(before, &declaration, 2);
        let mut kind = norm(group(before, &declaration, 1));
        if !strip(stars).is_empty() {
            kind.push(' ');
        }
        let st: Text = stars.iter().copied().filter(|&c| c != ' ').collect();
        kind.extend_from_slice(strip(&st));
        if kind != *ptype {
            continue;
        }
        let (ds, de) = (declaration[0].unwrap(), declaration[1].unwrap());
        let uses: Vec<Vec<Option<usize>>> = finditer(&name_re(local), body, 0, body.len())
            .into_iter()
            .filter(|m| {
                let s = m[0].unwrap();
                !(ds <= s && s < de) && !(cst <= s && s < cen)
            })
            .collect();
        if !uses.iter().any(|m| m[0].unwrap() < cst) {
            continue;
        }
        let write = re(r"\s*(?:(?:[-+*/%&|^]|<<|>>)?=(?!=)|\+\+|--)");
        if uses.iter().any(|m| {
            let (s, e) = (m[0].unwrap(), m[1].unwrap());
            let b = strip_end(&body[..s]);
            write.match_at(&body[e..], 0).is_some() || b.ends_with(&['+', '+']) || b.ends_with(&['-', '-'])
        }) {
            continue;
        }
        let line_start = body[..cst].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
        let line_end = body[cen..].iter().position(|&c| c == '\n').map_or(0, |p| cen + p + 1);
        let whole = strip(&body[line_start..cst]).is_empty() && line_end != 0 && strip(&body[cen..line_end]).is_empty();
        let mut edits: Vec<Edit> = vec![
            if whole { (base + line_start, base + line_end, vec![]) } else { (base + cst, base + cen, vec![]) },
            (base + ds, base + de, vec![]),
        ];
        for m in &uses {
            edits.push((base + m[0].unwrap(), base + m[1].unwrap(), param.to_vec()));
        }
        return Some(edit(source, &edits));
    }
    None
}

fn strip_end(t: &[char]) -> &[char] {
    let mut e = t.len();
    while e > 0 && crate::scan::py_isspace(t[e - 1]) {
        e -= 1;
    }
    &t[..e]
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(String, Text)> {
    let Some(dropped) = drop_copy(source, name) else { return vec![] };
    let mut out = vec![(FAMILY.to_string(), dropped.clone())];
    for (_, child) in staged_store_first::variants(&dropped, name, header) {
        out.push((FAMILY.to_string(), child));
    }
    out.truncate(LIMIT);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "late_param_copy_drop.variants" => {
            let r = variants(&text(a[0]), &text(a[1]), &text(a[2]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
