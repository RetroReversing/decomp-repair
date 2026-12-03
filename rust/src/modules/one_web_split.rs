//! Rust twin of `one_web_split.py`: ONE assignment web of a shared local given a name of its own.
use super::local_web_split::{apply, identifiers, plans_of, Plan};

type Text = Vec<char>;

const FAMILY: &str = "one_web_split";
const LIMIT: usize = 16;
const PER_LOCAL: usize = 8;

/// `variants(source, name)`: `[(family, source)]`, one web of one local renamed.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let (_clean, plans) = plans_of(source, name, false);
    let mut found: Vec<(String, Text)> = vec![];
    for plan in &plans {
        if plan.webs.len() < 3 {
            continue;
        }
        let ks: Vec<usize> = plan.webs.iter().enumerate().filter(|(_, w)| w.2).map(|(k, _)| k).rev().take(PER_LOCAL).collect();
        for k in ks {
            let alone = plan.webs.iter().enumerate().map(|(i, (m, s, _, f))| (m.clone(), s.clone(), i == k, *f)).collect();
            let p = Plan { decl: plan.decl.clone(), var: plan.var.clone(), webs: alone };
            let child = apply(source, &[&p], false, &mut identifiers(source));
            if child != source {
                found.push((FAMILY.to_string(), child));
            }
        }
    }
    found.truncate(LIMIT);
    found
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{list, s as fs, text, tuple};
    match name {
        "one_web_split.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, x)| tuple(&[fs(&f.chars().collect::<Vec<_>>()), fs(x)]))),
        _ => None,
    }
}
