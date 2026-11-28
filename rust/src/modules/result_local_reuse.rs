//! result_local_reuse.py: a call's result local reused to hold the value computed from it, instead of a new local.
//! A site is `if (C) { V = X; } else { V = Y; }` whose condition reads a local `R` of V's declared type that is assigned
//! earlier; every `V` from the `if` on becomes `R` when `R` is read nowhere after the `else` except as an assignment target.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, slice, span};

const FAMILY: &str = "result_local_reuse";
const LIMIT: usize = 4;

type Text = Vec<char>;

fn esc(t: &[char]) -> String {
    super::escape(t).iter().collect()
}

/// `_type(clean, local)`: the declared type of `local` (`T local;`), `None` when there is no such declaration.
fn type_(clean: &[char], local: &[char]) -> Option<Text> {
    let l: String = local.iter().collect();
    let hit = re(&format!(r"\b((?:unsigned\s+)?\w+)\s+{l}\s*;")).search(clean, 0)?;
    Some(group(clean, &hit, 1).to_vec())
}

/// `str.replace(old, '')`.
fn remove(t: &[char], old: &[char]) -> Text {
    let (mut out, mut i) = (vec![], 0);
    while i < t.len() {
        if t[i..].starts_with(old) {
            i += old.len();
        } else {
            out.push(t[i]);
            i += 1;
        }
    }
    out
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let site_re = re(&format!(
        r"\bif\s*\(([^\{{\}};]*)\)\s*\{{\s*({IDENT})\s*=\s*([^;\{{\}}]+);\s*\}}\s*else\s*\{{\s*\2\s*=\s*([^;\{{\}}]+);\s*\}}"
    ));
    let ident = re(IDENT);
    let mut out: Vec<(String, Text)> = vec![];
    for site in finditer(&site_re, clean, part.opening, part.end) {
        let (ss, se) = span(&site, 0);
        let condition = group(clean, &site, 1);
        let value = group(clean, &site, 2);
        let mut results: Vec<Text> = vec![];
        for m in ident.find_all(condition) {
            let r = condition[m[0].unwrap()..m[1].unwrap()].to_vec();
            if !results.contains(&r) {
                results.push(r);
            }
        }
        for result in results {
            if result == value {
                continue;
            }
            let rt = type_(clean, &result);
            if rt.is_none() || rt != type_(clean, value) {
                continue;
            }
            let before = slice(clean, part.opening, ss);
            let mut pat: Text = vec![' '];
            pat.extend_from_slice(value);
            pat.push(';');
            let (v, r) = (esc(value), esc(&result));
            if re(&format!(r"\b{v}\b")).search(&remove(before, &pat), 0).is_some() || re(&format!(r"\b{r}\s*=[^=]")).search(before, 0).is_none() {
                continue;
            }
            let after = slice(clean, se, part.end);
            let assign = re(r"\s*=[^=]");
            if re(&format!(r"\b{r}\b")).find_all(after).iter().any(|m| assign.match_at(&after[m[1].unwrap()..], 0).is_none()) {
                continue;
            }
            let tail = slice(clean, ss, part.end);
            let edits: Vec<(usize, usize, Text)> =
                re(&format!(r"\b{v}\b")).find_all(tail).iter().map(|m| (ss + m[0].unwrap(), ss + m[1].unwrap(), result.clone())).collect();
            out.push((FAMILY.to_string(), edit(source, &edits)));
            break;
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
        "result_local_reuse.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)]))),
        _ => None,
    }
}
