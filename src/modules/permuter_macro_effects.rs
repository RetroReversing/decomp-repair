//! permuter_macro_effects.py: the narrow macro forms (pure dereference aliases and exact self-cast forwarders) that
//! cannot change scalar initialization flow. `transparent_macros` returns the safe macro names (the Python set).
use super::csource::{blank, strip};
use super::wave3_m_util::{fullmatch, grp, sub};
use super::{cs, rx};
use crate::pyre::MULTILINE;
use crate::scan::py_isspace;
use std::collections::BTreeSet;

type Text = Vec<char>;
const IDENT: &str = r"[A-Za-z_]\w*";

fn re(p: &str) -> crate::pyre::Regex {
    rx(&[&cs(p)], 0)
}
fn is_ident(t: &[char]) -> bool {
    fullmatch(&[&cs(IDENT)], 0, t).is_some()
}
fn idents(t: &[char]) -> BTreeSet<Text> {
    re(IDENT).find_all(t).iter().map(|m| t[m[0].unwrap()..m[1].unwrap()].to_vec()).collect()
}

/// `_groups(text)`: a bare identifier or one or two adjacent balanced parenthesis groups.
fn groups_ok(text: &[char]) -> bool {
    if is_ident(text) {
        return true;
    }
    let (mut depth, mut groups) = (0i64, 0i64);
    for &c in text {
        if c == '(' {
            if depth == 0 {
                groups += 1;
            }
            depth += 1;
        } else if c == ')' {
            depth -= 1;
            if depth < 0 {
                return false;
            }
        } else if depth == 0 && !py_isspace(c) {
            return false;
        }
    }
    depth == 0 && (1..=2).contains(&groups)
}

/// m2c's own field access, `(*(type_ptr)((s8 *)(expr) + (offset)))`, and its value cast, `((type)(expr))`: each parameter
/// once, evaluated exactly once, with no write and no branch of the macro's own. Every m2c draft that reads a field says
/// `M2C_FIELD`; while it was unknown the guard had no verdict on any of them, and a child that had lost a local's only
/// assignment (`temp = *slot; if (temp != NULL) { v = *v + base; }`, `v` never set) was kept and built on.
fn field_or_cast(compact: &[char], params: &[Text]) -> bool {
    let forms = [
        format!(r"\(\*\(({IDENT})\)\(\((?:s8|u8|char|void)\*\)\(({IDENT})\)\+\(({IDENT})\)\)\)"),
        format!(r"\(\(({IDENT})\)\(({IDENT})\)\)"),
    ];
    forms.iter().zip([3usize, 2]).any(|(form, count)| {
        fullmatch(&[&cs(form)], 0, compact).is_some_and(|m| {
            let named: BTreeSet<Text> = (1..=count).filter_map(|k| grp(compact, &m, k).map(|t| t.to_vec())).collect();
            params.len() == count && named.len() == count && params.iter().all(|p| named.contains(p))
        })
    })
}

/// `transparent_macros(text, tracked)`: the names of the macros that are pure dereference aliases, exact self-cast
/// forwarders or m2c's field access and cast; everything else is unknown.
pub fn transparent_macros(text: &[char], tracked: &[Text]) -> BTreeSet<Text> {
    let define = rx(&[&cs(&format!(r"^[ \t]*#[ \t]*define[ \t]+({IDENT})(\([^\n)]*\))?[ \t]*([^\n]*)"))], MULTILINE);
    let joined = sub(&re(r"\\\r?\n"), &[' '], text, 0);
    let mut definitions: Vec<(Text, Vec<(Option<Text>, Text)>)> = vec![];
    for m in define.find_all(&joined) {
        let name = grp(&joined, &m, 1).unwrap().to_vec();
        let item = (grp(&joined, &m, 2).map(|x| x.to_vec()), grp(&joined, &m, 3).unwrap().to_vec());
        match definitions.iter_mut().find(|(n, _)| *n == name) {
            Some((_, v)) => v.push(item),
            None => definitions.push((name, vec![item])),
        }
    }
    let tracked: BTreeSet<Text> = tracked.iter().cloned().collect();
    let bad_body = re(r"[;{}=,?:]|\+\+|--|&&|\|\||\b(?:sizeof|typeof|__typeof__|_Alignof)\b");
    let call = re(&format!(r"\b{IDENT}\s*\("));
    let ws = re(r"\s+");
    let mut safe: BTreeSet<Text> = BTreeSet::new();
    for _ in 0..16 {
        let before = safe.clone();
        for (name, versions) in &definitions {
            if safe.contains(name) {
                continue;
            }
            let mut ok = true;
            for (parameters, raw) in versions {
                if raw.iter().any(|c| "\"'\\#".contains(*c)) {
                    ok = false;
                    break;
                }
                let blanked = blank(raw);
                let body = strip(&blanked).to_vec();
                let mut dependencies = idents(&body);
                match parameters {
                    None => {
                        if !(body.starts_with(&['(', '*']) && body.ends_with(&[')']))
                            || bad_body.search(&body, 0).is_some()
                            || call.search(&body, 0).is_some()
                            || !groups_ok(strip(&body[2..body.len() - 1]))
                        {
                            ok = false;
                            break;
                        }
                    }
                    Some(p) => {
                        let inner = &p[1..p.len() - 1];
                        let params: Vec<Text> = inner.split(|&c| c == ',').map(|x| strip(x).to_vec()).collect();
                        let distinct: BTreeSet<&Text> = params.iter().collect();
                        if params.is_empty() || params.iter().any(|x| !is_ident(x)) || distinct.len() != params.len() {
                            ok = false;
                            break;
                        }
                        let compact = sub(&ws, &[], &body, 0);
                        let joined_params = params.join(&',');
                        let pattern = format!(
                            r"\(\({IDENT}\**\){}\({}\)\)",
                            super::escape(name).iter().collect::<String>(),
                            super::escape(&joined_params).iter().collect::<String>()
                        );
                        if fullmatch(&[&cs(&pattern)], 0, &compact).is_none() && !field_or_cast(&compact, &params) {
                            ok = false;
                            break;
                        }
                        for x in &params {
                            dependencies.remove(x);
                        }
                        dependencies.remove(name);
                    }
                }
                let pending = definitions.iter().map(|(n, _)| n).filter(|n| !safe.contains(*n));
                let mut blockers: BTreeSet<&Text> = tracked.iter().collect();
                blockers.extend(pending);
                if dependencies.iter().any(|d| blockers.contains(d)) {
                    ok = false;
                    break;
                }
            }
            if ok {
                safe.insert(name.clone());
            }
        }
        if safe == before {
            break;
        }
    }
    safe
}

/// The object-like macros that only name a constant, in every definition of theirs: `NULL` as `((void *)0)`, `TRUE` as `1`.
/// The app's shared header defines them, and while they were unknown a guard on `p != NULL` left the flow without a verdict.
pub fn constant_macros(text: &[char]) -> BTreeSet<Text> {
    let define = rx(&[&cs(&format!(r"^[ \t]*#[ \t]*define[ \t]+({IDENT})(\()?([^\n]*)"))], MULTILINE);
    let joined = sub(&re(r"\\\r?\n"), &[' '], text, 0);
    let ws = re(r"\s+");
    let (mut constant, mut other) = (BTreeSet::new(), BTreeSet::new());
    for m in define.find_all(&joined) {
        let body = sub(&ws, &[], &blank(grp(&joined, &m, 3).unwrap()), 0);
        let value = r"(?:\(void\*\))?\(?-?(?:0[xX][0-9a-fA-F]+|\d+)[uUlL]*\)?";
        let plain = grp(&joined, &m, 2).is_none() && fullmatch(&[&cs(&format!(r"(?:{value}|\({value}\))"))], 0, &body).is_some();
        if plain { &mut constant } else { &mut other }.insert(grp(&joined, &m, 1).unwrap().to_vec());
    }
    constant.difference(&other).cloned().collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "permuter_macro_effects.transparent_macros" => {
            let tracked: Vec<Text> = items(a[1]).iter().map(|x| text(x)).collect();
            let out = transparent_macros(&text(a[0]), &tracked);
            Some(list(&out.into_iter().collect::<Vec<_>>(), |x| s(x)))
        }
        _ => None,
    }
}
