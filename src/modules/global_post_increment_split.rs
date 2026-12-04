//! global_post_increment_split.py: split `A[G++] = E;` / `A[G--] = E;` (where `G` is a global or member path not
//! mentioned in `A` or `E`) into `A[G] = E; G++;`, one site at a time (up to 8) then all together, deduplicated.
//! `variants(source, name)` is infallible.
use super::cs;
use super::csource::{rfind_char, rfind_str, strip};
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, re, slice, Edit};
use super::wave10_p_util::{gn, gspan};
use crate::pyre::Regex;
use std::sync::OnceLock;

type Text = Vec<char>;
const FAMILY: &str = "global_post_increment_split";
const LIMIT: usize = 8;

fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn esc(t: &[char]) -> String {
    super::escape(t).iter().collect()
}

fn store_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| {
        let path = format!(r"{IDENT}(?:(?:\.|->){IDENT})*");
        re(&format!(
            r"(?<=[;{{}}])(?P<gap>\s*)(?P<array>{path})\s*\[\s*(?P<index>{path})\s*(?P<step>\+\+|--)\s*\]\s*=(?!=)\s*(?P<value>[^;{{}}]+);"
        ))
    })
}
fn ident_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(IDENT))
}
fn disqualifier_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\b(?:asm|__asm__|volatile)\b"))
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if disqualifier_re().search(part.body(), 0).is_some() {
        return vec![];
    }
    let signature = rfind_str(&part.clean, name, part.opening).max(0) as usize;
    let local = slice(&part.clean, signature, part.end);
    let s_re = store_re();
    let i_re = ident_re();
    let mut sites = vec![];
    for hit in finditer(s_re, &part.clean, part.opening, part.end) {
        let index = gn(&part.clean, &hit, s_re, "index");
        let root_m = i_re.match_at(&index, 0).unwrap();
        let root = &index[root_m[0].unwrap()..root_m[1].unwrap()];
        let esc_idx = esc(&index);
        if root == index.as_slice()
            && re(&format!(r"\b(?!return\b){IDENT}[\s*]+{esc_idx}\s*(?=[;=,)\[])"))
                .search(local, 0)
                .is_some()
        {
            continue;
        }
        let whole = re(&format!(r"(?<![\w.>]){esc_idx}(?!\w)"));
        let val_clean = gn(&part.clean, &hit, s_re, "value");
        let arr = gn(&part.clean, &hit, s_re, "array");
        if whole.search(&val_clean, 0).is_some() || whole.search(&arr, 0).is_some() {
            continue;
        }
        sites.push(hit);
    }

    let build = |chosen: &[Vec<Option<usize>>]| -> Text {
        let mut edits: Vec<Edit> = Vec::with_capacity(chosen.len());
        for hit in chosen {
            let start = gspan(hit, s_re, "array").unwrap().0;
            let line = (rfind_char(source, '\n', start) + 1) as usize;
            let sep = if strip(&source[line..start]).is_empty() {
                format!("\n{}", st(&source[line..start]))
            } else {
                " ".to_string()
            };
            let (vs, ve) = gspan(hit, s_re, "value").unwrap();
            let value = slice(source, vs, ve);
            let arr = gn(&part.clean, hit, s_re, "array");
            let idx = gn(&part.clean, hit, s_re, "index");
            let step = gn(&part.clean, hit, s_re, "step");
            let rep = format!(
                "{}[{}] = {};{}{}{};",
                st(&arr),
                st(&idx),
                st(value),
                sep,
                st(&idx),
                st(&step)
            );
            edits.push((start, hit[1].unwrap(), cs(&rep)));
        }
        edit(source, &edits)
    };

    let mut out: Vec<Text> = sites
        .iter()
        .take(LIMIT)
        .map(|site| build(std::slice::from_ref(site)))
        .collect();
    if sites.len() > 1 {
        out.push(build(&sites));
    }
    let mut seen: Vec<Text> = vec![];
    for t in out {
        if !seen.contains(&t) {
            seen.push(t);
        }
    }
    seen.into_iter().map(|t| (FAMILY.to_string(), t)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "global_post_increment_split.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| {
            tuple(&[s(&cs(f)), s(t)])
        })),
        _ => None,
    }
}
