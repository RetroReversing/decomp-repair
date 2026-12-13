//! byte_selector_merge.py: one byte held in several integer locals (`raw = *p; ... opcode = raw & 255;`), merged into a
//! single `u8` local. Only `variants` is public in Python; `_pointers` and `_merge` are ported as helpers.
use super::csource::sub;
use super::identical_arm_collapse_repairs;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, span, Edit};
use super::cs;
use std::collections::{BTreeSet, HashMap};

type Text = Vec<char>;
const FAMILY: &str = "byte_selector_merge";
const COLLAPSES: usize = 3;
const TYPE: &str = r"(?:(?:unsigned|signed)\s+)?(?:int|long|short|char)|[su](?:8|16|32)|(?:unsigned|signed)";

fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// `_pointers(clean, name)`: the names declared as `u8 *` / `unsigned char *` from the function's first `name(` on.
fn pointers(clean: &[char], name: &[char]) -> BTreeSet<String> {
    let mut needle = name.to_vec();
    needle.push('(');
    let mut start = 0;
    if clean.len() >= needle.len() {
        for i in (0..=clean.len() - needle.len()).rev() {
            if clean[i..i + needle.len()] == needle[..] {
                start = i;
                break;
            }
        }
    }
    let tail = &clean[start..];
    re(&format!(r"(?:\bu8|unsigned\s+char)\s*\*\s*({IDENT})")).find_all(tail).iter().map(|m| st(group(tail, m, 1))).collect()
}

fn find(parent: &mut Vec<(String, String)>, a: &str) -> String {
    let mut a = a.to_string();
    loop {
        let at = match parent.iter().position(|(k, _)| *k == a) {
            Some(i) => i,
            None => {
                parent.push((a.clone(), a.clone()));
                parent.len() - 1
            }
        };
        if parent[at].1 == a {
            return a;
        }
        a = parent[at].1.clone();
    }
}

fn merge(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let (lo, hi) = (part.opening + 1, part.end.saturating_sub(1));
    let decl_re = re(&format!(r"(?:^|(?<=[;{{}}]))(\s*)({TYPE})\s+({IDENT})\s*;"));
    let mut declared: HashMap<String, (usize, usize, usize, usize)> = HashMap::new();
    for m in finditer(&decl_re, clean, lo, hi) {
        let (t0, t1) = span(&m, 2);
        declared.insert(st(group(clean, &m, 3)), (m[0].unwrap(), m[1].unwrap(), t0, t1));
    }
    let body = part.body();
    declared.retain(|n, _| re(&format!(r"(?&)\s*{n}\b")).search(body, 0).is_none());
    let ptrs = pointers(clean, name);
    let load = re(&format!(r"(?<![\w.>])({IDENT})\s*=\s*(?:\*\s*({IDENT})|({IDENT})\s*\[[^\[\]]*\])\s*;"));
    // loads keyed by the start of z, in order
    let mut loads: Vec<(usize, String)> = vec![];
    for h in finditer(&load, clean, lo, hi) {
        let z = st(group(clean, &h, 1));
        let ptr = if h[4].is_some() { st(group(clean, &h, 2)) } else { st(group(clean, &h, 3)) };
        if declared.contains_key(&z) && ptrs.contains(&ptr) {
            loads.push((h[2].unwrap(), z));
        }
    }
    let mask_re = re(&format!(r"(?<![\w.>])({IDENT})\s*=\s*({IDENT})\s*&\s*(?:255|0[xX][fF]{{2}})[uU]?\s*;"));
    let mut masks: Vec<(usize, String, String)> = vec![];
    for h in finditer(&mask_re, clean, lo, hi) {
        let (x, y) = (st(group(clean, &h, 1)), st(group(clean, &h, 2)));
        if declared.contains_key(&x) && declared.contains_key(&y) && x != y {
            masks.push((h[2].unwrap(), x, y));
        }
    }
    if masks.is_empty() {
        return vec![];
    }
    let mut parent: Vec<(String, String)> = vec![];
    for (_, x, y) in &masks {
        // Python evaluates the right-hand `find(y)` before the key `find(x)`
        let ry = find(&mut parent, y);
        let rx = find(&mut parent, x);
        let at = parent.iter().position(|(k, _)| *k == rx).unwrap();
        parent[at].1 = ry;
    }
    let keys: Vec<String> = parent.iter().map(|(k, _)| k.clone()).collect();
    let mut chains: Vec<(String, BTreeSet<String>)> = vec![];
    for member in keys {
        let root = find(&mut parent, &member);
        match chains.iter_mut().find(|(r, _)| *r == root) {
            Some((_, s)) => {
                s.insert(member);
            }
            None => chains.push((root, BTreeSet::from([member]))),
        }
    }
    let write_re = re(&format!(r"(?<![\w.>])({IDENT})\s*(?:=(?!=)|[-+*/%&|^]=|<<=|>>=|\+\+|--)|(?:\+\+|--)\s*({IDENT})"));
    let all_writes: Vec<(usize, String)> = finditer(&write_re, clean, lo, hi)
        .iter()
        .map(|h| (h[0].unwrap(), if h[2].is_some() { st(group(clean, h, 1)) } else { st(group(clean, h, 2)) }))
        .collect();
    let region = slice_(clean, lo, hi);
    let mut out: Vec<(Text, Text)> = vec![];
    for (_, members) in &chains {
        let writes: Vec<&(usize, String)> = all_writes.iter().filter(|(_, v)| members.contains(v)).collect();
        let mut owned: BTreeSet<usize> = masks.iter().filter(|(_, x, _)| members.contains(x)).map(|(s, _, _)| *s).collect();
        owned.extend(loads.iter().filter(|(_, z)| members.contains(z)).map(|(s, _)| *s));
        if members.len() < 2 || writes.iter().any(|(at, _)| !owned.contains(at)) {
            continue;
        }
        let survivor = masks.iter().filter(|(_, x, _)| members.contains(x)).map(|(_, x, _)| x.clone()).min().unwrap();
        let mut reads: Vec<(usize, String)> = vec![];
        for m in members {
            for r in re(&format!(r"(?<![\w.>])\b{m}\b")).find_all(region) {
                reads.push((lo + r[0].unwrap(), m.clone()));
            }
        }
        let written: BTreeSet<usize> = writes.iter().map(|(a, _)| *a).collect();
        let mut load_at: Vec<usize> = loads.iter().filter(|(_, z)| members.contains(z)).map(|(s, _)| *s).collect();
        load_at.sort();
        let mut events: Vec<(usize, char, String)> = writes.iter().map(|(a, v)| (*a, 'w', v.clone())).collect();
        events.extend(reads.iter().filter(|(a, _)| !written.contains(a)).map(|(a, v)| (*a, 'r', v.clone())));
        events.sort();
        let mut last: HashMap<String, usize> = HashMap::new();
        let mut ok = true;
        for (at, kind, v) in &events {
            if *kind == 'w' {
                last.insert(v.clone(), *at);
            } else if let Some(&l) = last.get(v) {
                if load_at.iter().any(|&p| l < p && p < *at) {
                    ok = false;
                }
            }
        }
        if !ok {
            continue;
        }
        let mut spans: Vec<Edit> = vec![];
        for m in members {
            let d = declared[m];
            if *m == survivor {
                spans.push((d.2, d.3, cs("u8")));
            } else {
                spans.push((d.0, d.1, vec![]));
            }
        }
        for m in members {
            if *m == survivor {
                continue;
            }
            for r in re(&format!(r"(?<![\w.>])\b{m}\b")).find_all(region) {
                let at = lo + r[0].unwrap();
                if !spans.iter().any(|(s, e, _)| *s <= at && at < *e) {
                    spans.push((at, at + m.chars().count(), cs(&survivor)));
                }
            }
        }
        let text = edit(source, &spans);
        let drop = re(&format!(r"[ \t]*(?<![\w.>]){survivor}\s*=\s*{survivor}\s*&\s*(?:255|0[xX][fF]{{2}})[uU]?\s*;[ \t]*\n?"));
        let text = sub(&drop, &text, &[]);
        if text != source {
            out.push((cs(FAMILY), text));
        }
    }
    out
}

fn slice_(t: &[char], a: usize, b: usize) -> &[char] {
    super::pattern_repairs::slice(t, a, b)
}

/// `variants(source, name, header='')`: the merge on the source and on its first three identical-arm collapses.
/// The header is unused by the Python as well.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let mut out: Vec<(Text, Text)> = vec![];
    let mut inputs = vec![source.to_vec()];
    inputs.extend(identical_arm_collapse_repairs::variants(source, name, true).into_iter().take(COLLAPSES).map(|(_, t)| t));
    for text in &inputs {
        out.extend(merge(text, name));
    }
    out.retain(|(_, t)| t != source);
    let mut seen: Vec<(Text, Text)> = vec![];
    for item in out {
        if !seen.contains(&item) {
            seen.push(item);
        }
    }
    seen.reverse();
    seen
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    match name {
        "byte_selector_merge.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
