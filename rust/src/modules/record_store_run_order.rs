//! record_store_run_order.py: a run of independent stores into local records, regrouped one record at a time.
//! Complete; `variants` answers `None` (ni) only if a literal index does not fit 128 bits.
use super::integer_repair_support::view;
use super::pattern_repairs::{finditer, py_int, re, re_m, slice};
use super::wave3_m_util::grp;
use super::{cs, escape};
use std::collections::HashMap;

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;

const FAMILY: &str = "record_store_run_order";
const LIMIT: usize = 8;
const IDENT: &str = r"[A-Za-z_]\w*";

fn ws(c: char) -> bool {
    crate::scan::py_isspace(c)
}

fn strip(t: &[char]) -> &[char] {
    let (mut a, mut b) = (0, t.len());
    while a < b && ws(t[a]) { a += 1; }
    while b > a && ws(t[b - 1]) { b -= 1; }
    &t[a..b]
}

/// `_struct_members(text)`: `{type name: {member: position}}`.
fn struct_members(text: &[char]) -> HashMap<Text, HashMap<Text, usize>> {
    let typedef = re(&format!(r"typedef\s+struct\s*(?:{IDENT}\s*)?\{{([^{{}}]*)\}}\s*({IDENT})\s*;"));
    let bracket = re(r"\[[^\]]*\]");
    let ident = re(&format!(r"\A(?:{IDENT})\Z"));
    let mut found = HashMap::new();
    for hit in typedef.find_all(text) {
        let body = grp(text, &hit, 1).unwrap();
        let mut members: Vec<Text> = vec![];
        for field in body.split(|&c| c == ';') {
            // re.sub(r'\[[^\]]*\]', '', field)
            let mut cleaned: Text = vec![];
            let mut last = 0;
            for m in bracket.find_all(field) {
                cleaned.extend_from_slice(&field[last..m[0].unwrap()]);
                last = m[1].unwrap();
            }
            cleaned.extend_from_slice(&field[last..]);
            let field = strip(&cleaned);
            if field.is_empty() {
                continue;
            }
            let Some(sp) = field.iter().position(|&c| ws(c)) else { continue };
            let mut rest = sp;
            while rest < field.len() && ws(field[rest]) { rest += 1; }
            for part in field[rest..].split(|&c| c == ',') {
                let p = strip(part);
                let mut a = 0;
                while a < p.len() && p[a] == '*' { a += 1; }
                members.push(strip(&p[a..]).to_vec());
            }
        }
        let mut map = HashMap::new();
        for (place, member) in members.iter().enumerate() {
            if ident.match_at(member, 0).is_some() {
                map.insert(member.clone(), place);
            }
        }
        found.insert(grp(text, &hit, 2).unwrap().to_vec(), map);
    }
    found
}

/// `_locals(clean, lo, hi)`: `{name: (type, declaration position)}`.
fn locals(clean: &[char], lo: usize, hi: usize) -> HashMap<Text, (Text, usize)> {
    let local = re_m(&format!(r"^[ \t]*({IDENT})[ \t]+([^;=(){{}}]*);"));
    let first = re(&format!(r"\s*\**\s*({IDENT})"));
    let mut found: HashMap<Text, (Text, usize)> = HashMap::new();
    for hit in finditer(&local, clean, lo, hi) {
        let start = hit[0].unwrap();
        let region = slice(clean, lo, start);
        let depth = region.iter().filter(|&&c| c == '{').count() as i64 - region.iter().filter(|&&c| c == '}').count() as i64;
        let ty = grp(clean, &hit, 1).unwrap();
        if depth != 0 || ["return", "goto", "else", "case", "do"].iter().any(|k| ty == &cs(k)[..]) {
            continue;
        }
        for part in grp(clean, &hit, 2).unwrap().split(|&c| c == ',') {
            if let Some(m) = first.match_at(part, 0) {
                if !part.contains(&'*') {
                    found.entry(grp(part, &m, 1).unwrap().to_vec()).or_insert((ty.to_vec(), start));
                }
            }
        }
    }
    found
}

fn runs(clean: &[char], lo: usize, hi: usize) -> Vec<Vec<Caps>> {
    let statement = re_m(&format!(
        r"^([ \t]*)(({IDENT})(?:\[(\d+)\])?(?:\.({IDENT}))?)[ \t]*=(?!=)[ \t]*([^;\n]*);[ \t]*$"
    ));
    let mut out = vec![];
    let (mut run, mut last_end): (Vec<Caps>, Option<usize>) = (vec![], None);
    for hit in finditer(&statement, clean, lo, hi) {
        let adjacent = last_end.map_or(false, |e| strip(slice(clean, e, hit[0].unwrap())).is_empty());
        if adjacent {
            run.push(hit.clone());
        } else {
            if run.len() >= 2 {
                out.push(std::mem::take(&mut run));
            }
            run = vec![hit.clone()];
        }
        last_end = hit[1];
    }
    if run.len() >= 2 {
        out.push(run);
    }
    out
}

fn independent(clean: &[char], run: &[Caps]) -> bool {
    let lhs: Vec<Text> = run.iter().map(|h| grp(clean, h, 2).unwrap().iter().copied().filter(|&c| c != ' ').collect()).collect();
    let mut seen: Vec<&Text> = vec![];
    for l in &lhs {
        if seen.contains(&l) { return false; }
        seen.push(l);
    }
    let mut written: Vec<Text> = vec![];
    for h in run {
        let b = grp(clean, h, 3).unwrap().to_vec();
        if !written.contains(&b) { written.push(b); }
    }
    let call = re(&format!(r"{IDENT}\s*\("));
    let assign = re(r"(?<![=!<>])=(?!=)|\+\+|--");
    for h in run {
        let rhs = grp(clean, h, 6).unwrap();
        if (rhs.contains(&'(') && call.search(rhs, 0).is_some()) || assign.search(rhs, 0).is_some() {
            return false;
        }
        for n in &written {
            let mut p = cs(r"(?<![\w.>])");
            p.extend(escape(n));
            p.extend(cs(r"\b"));
            if super::rx(&[&p], 0).search(rhs, 0).is_some() {
                return false;
            }
        }
    }
    true
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let clean = &part.clean;
    let (lo, hi) = (part.opening + 1, part.end.saturating_sub(1));
    let mut all = header.to_vec();
    all.push('\n');
    all.extend_from_slice(source);
    let members = struct_members(&all);
    let local = locals(clean, lo, hi);
    let mut out: Vec<(String, Text)> = vec![];
    for run in runs(clean, lo, hi) {
        if !independent(clean, &run) {
            continue;
        }
        let mut keys: Vec<(usize, (Text, i128, usize))> = vec![];
        for (at, hit) in run.iter().enumerate() {
            let (Some(base), member) = (grp(clean, hit, 3), grp(clean, hit, 5)) else { continue };
            let Some(member) = member else { continue };
            let Some((ty, _)) = local.get(base) else { continue };
            let Some(m) = members.get(ty) else { continue };
            let Some(&place) = m.get(member) else { continue };
            let index = match grp(clean, hit, 4) {
                Some(d) => match py_int(d, 10) { Some(v) => v, None => return None },
                None => 0,
            };
            keys.push((at, (base.to_vec(), index, place)));
        }
        if keys.len() < 3 {
            continue;
        }
        let key_of = |at: usize| &keys.iter().find(|(a, _)| *a == at).unwrap().1;
        let mut first: Vec<(Text, usize)> = vec![];
        for (at, k) in &keys {
            if !first.iter().any(|(b, _)| *b == k.0) {
                first.push((k.0.clone(), *at));
            }
        }
        let slots: Vec<usize> = keys.iter().map(|(a, _)| *a).collect();
        let by_decl: Vec<(Text, usize)> = first.iter().map(|(b, _)| (b.clone(), local[b].1)).collect();
        for rank in [&by_decl, &first] {
            let r = |b: &Text| rank.iter().find(|(x, _)| x == b).unwrap().1;
            let mut order = slots.clone();
            order.sort_by_key(|&at| {
                let k = key_of(at);
                (r(&k.0), k.1, k.2, at)
            });
            if order == slots {
                continue;
            }
            let placed: HashMap<usize, &Caps> = slots.iter().zip(&order).map(|(&s, &a)| (s, &run[a])).collect();
            let mut pieces: Text = vec![];
            let mut cursor = run[0][0].unwrap();
            for (at, hit) in run.iter().enumerate() {
                let chosen = placed.get(&at).copied().unwrap_or(hit);
                pieces.extend_from_slice(slice(source, cursor, hit[0].unwrap()));
                pieces.extend_from_slice(grp(clean, hit, 1).unwrap());
                pieces.extend_from_slice(slice(source, chosen[4].unwrap(), chosen[1].unwrap()));
                cursor = hit[1].unwrap();
            }
            let mut child = slice(source, 0, run[0][0].unwrap()).to_vec();
            child.extend(pieces);
            child.extend_from_slice(&source[cursor.min(source.len())..]);
            let item = (FAMILY.to_string(), child);
            if !out.contains(&item) {
                out.push(item);
            }
        }
    }
    out.truncate(LIMIT);
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "record_store_run_order.variants" => {
            let r = match variants(&text(a[0]), &text(a[1]), &text(a[2])) {
                Some(r) => r,
                None => return Some("ni".to_string()),
            };
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
