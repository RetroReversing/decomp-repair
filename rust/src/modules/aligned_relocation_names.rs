//! aligned_relocation_names.py: recover candidate-owned external names from unambiguous MIPS relocations.
use super::csource::{blank, code_only};
use super::{cs, escape, rx};
use std::collections::{BTreeMap, BTreeSet};

type S = Vec<char>;

/// `reference(instruction)`: `(kind, missing, name, offset, shape)`; `None` when the text is neither a `%hi/%lo`
/// relocation nor a `jal` to a name.
pub fn reference(ins: &[char]) -> Option<(S, bool, S, Option<S>, S)> {
    let data = rx(&[&cs(r"%((?:hi|lo))\((\??)([A-Za-z_]\w*)(\+0x[0-9a-f]+)?\)")], 0);
    if let Some(m) = data.search(ins, 0) {
        let g = |n: usize| -> Option<S> { m[2 * n].map(|a| ins[a..m[2 * n + 1].unwrap()].to_vec()) };
        let (start, end) = (m[6].unwrap(), m[7].unwrap());
        let mut head = ins[..start].to_vec();
        if head.last() == Some(&'?') {
            head.pop();
        }
        head.extend_from_slice(&ins[end..]);
        return Some((g(1).unwrap(), !g(2).unwrap().is_empty(), g(3).unwrap(), g(4), head));
    }
    let call = rx(&[&cs(r"jal\s+(\??)([A-Za-z_]\w*)$")], 0);
    if let Some(m) = call.match_at(ins, 0) {
        if m[1] == Some(ins.len()) {
            let missing = m[3].unwrap() > m[2].unwrap();
            return Some((cs("call"), missing, ins[m[4].unwrap()..m[5].unwrap()].to_vec(), None, cs("jal ")));
        }
    }
    None
}

/// `replacement(source, rows, unresolved, header='')`: `rows` are `(marker, target, candidate)` triples.
pub fn replacement(source: &[char], rows: &[(S, S, S)], unresolved: &[S], header: &[char]) -> Option<S> {
    let names: BTreeSet<S> = unresolved.iter().cloned().collect();
    let mut evidence: BTreeMap<S, BTreeSet<S>> = names.iter().map(|n| (n.clone(), BTreeSet::new())).collect();
    let mut kinds: BTreeMap<S, BTreeSet<S>> = names.iter().map(|n| (n.clone(), BTreeSet::new())).collect();
    for (marker, target, candidate) in rows {
        let Some(r) = reference(candidate) else { continue };
        if !r.1 || !names.contains(&r.2) {
            continue;
        }
        let (kind, name, offset, shape) = (r.0, r.2, r.3, r.4);
        let other = reference(target);
        match other {
            Some(o) if *marker == cs("i") && !o.1 && o.0 == kind && o.3 == offset && o.4 == shape => {
                evidence.get_mut(&name).unwrap().insert(o.2);
                kinds.get_mut(&name).unwrap().insert(kind);
            }
            _ => return None,
        }
    }
    let hl: BTreeSet<S> = [cs("hi"), cs("lo")].into_iter().collect();
    let call: BTreeSet<S> = [cs("call")].into_iter().collect();
    if names.is_empty() || names.iter().any(|n| evidence[n].len() != 1 || (kinds[n] != hl && kinds[n] != call)) {
        return None;
    }
    let aliases: BTreeMap<S, S> = names.iter().map(|n| (n.clone(), evidence[n].iter().next().unwrap().clone())).collect();
    let targets: BTreeSet<S> = aliases.values().cloned().collect();
    if targets.len() != names.len() || names.iter().any(|n| targets.contains(n)) {
        return None;
    }
    let alt: Vec<S> = names.iter().map(|n| escape(n)).collect();
    let mut pat = cs(r"\b(?:");
    for (i, a) in alt.iter().enumerate() {
        if i > 0 {
            pat.push('|');
        }
        pat.extend_from_slice(a);
    }
    pat.extend_from_slice(&cs(r")\b"));
    let tokens = rx(&[&pat], 0);
    if tokens.search(&blank(header), 0).is_some() {
        return None;
    }
    let clean = code_only(source);
    let matches = tokens.find_all(&clean);
    let found: BTreeSet<S> = matches.iter().map(|m| clean[m[0].unwrap()..m[1].unwrap()].to_vec()).collect();
    if found != names {
        return None;
    }
    let mut out = source.to_vec();
    for m in matches.iter().rev() {
        let (a, b) = (m[0].unwrap(), m[1].unwrap());
        let alias = aliases[&clean[a..b].to_vec()].clone();
        out.splice(a..b, alias);
    }
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "aligned_relocation_names.reference" => Some(opt(reference(&text(a[0])), |(k, m, n, o, sh)| {
            tuple(&[s(&k), b(m), s(&n), opt(o, |x| s(&x)), s(&sh)])
        })),
        "aligned_relocation_names.replacement" => {
            let rows: Vec<(S, S, S)> = items(a[1])
                .iter()
                .map(|r| {
                    let p = items(r);
                    (text(p[0]), text(p[1]), text(p[2]))
                })
                .collect();
            let unresolved: Vec<S> = items(a[2]).iter().map(|x| text(x)).collect();
            let header = a.get(3).map_or(vec![], |h| text(h));
            Some(opt(replacement(&text(a[0]), &rows, &unresolved, &header), |t| s(&t)))
        }
        _ => None,
    }
}
