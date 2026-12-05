//! typed_run_slide.py: one statement of a run moved, where it or one it passes is on a typed pointer's member or steps a
//! local. `variants(source, name, header)` answers `Err(())` (`ni`) where the Python raises or the struct layouts, the
//! slides' statement readers hand back.
use super::csource::strip;
use super::field_offsets::{Layouts, PointerMember};
use super::integer_repair_support::{view, IDENT};
use super::pattern_repairs::{finditer, group, lstrip, re, rstrip, slice, slice_from};
use super::statement_slide::{call_re, effects, locals_of, record_cells, runs_min, Key};
use super::table_read_statement_slide::{statement_effects, tables};
use super::wave3_m_util::fullmatch;
use super::cs;
use std::collections::{BTreeMap, BTreeSet};

type Text = Vec<char>;
type R<T> = Result<T, ()>;
const FAMILY: &str = "typed_member_slide";
const LIMIT: usize = 60;
const REACH: usize = 4;

fn st(t: &[char]) -> String {
    t.iter().collect()
}
type Eff = Option<(BTreeSet<Key>, BTreeSet<Key>)>;

fn member_re() -> crate::pyre::Regex {
    re(&format!(r"(?<![\w.>)\]&])(?P<base>{IDENT})\s*->\s*(?P<member>{IDENT})(?!\w)(?!\s*(?:\.|\[|->|\())"))
}
fn step_pat() -> String {
    format!(r"\s*(?:(?:\+\+|--)\s*(?P<before>{IDENT})|(?P<after>{IDENT})\s*(?:\+\+|--))\s*;?\s*")
}
fn assign_re() -> crate::pyre::Regex {
    re(r"(?<![=!<>+\-*/&|^%])=(?!=)")
}
/// `_STEP.fullmatch(text)`: the stepped local.
fn step_of(text: &[char]) -> Option<Text> {
    let r = super::rx(&[&cs("(?:"), &cs(&step_pat()), &cs(r")\Z")], 0);
    let h = r.match_at(text, 0)?;
    let (b, a) = (r.names["before"], r.names["after"]);
    let pick = |i: usize| h[2 * i].map(|s| text[s..h[2 * i + 1].unwrap()].to_vec());
    Some(pick(b).or_else(|| pick(a)).unwrap())
}

fn typed(text: &[char], pointers: &BTreeMap<Text, Vec<PointerMember>>) -> Text {
    let r = member_re();
    let (bi, mi) = (r.names["base"], r.names["member"]);
    let mut out = vec![];
    let mut at = 0;
    for m in r.find_all(text) {
        let (s, e) = (m[0].unwrap(), m[1].unwrap());
        out.extend_from_slice(&text[at..s]);
        let base = &text[m[2 * bi].unwrap()..m[2 * bi + 1].unwrap()];
        let member = &text[m[2 * mi].unwrap()..m[2 * mi + 1].unwrap()];
        let found = pointers.get(base).and_then(|rec| rec.iter().find(|x| x.name == member));
        let kind = |size: i128| match size {
            1 => Some("u8"),
            2 => Some("u16"),
            4 => Some("u32"),
            _ => None,
        };
        match found {
            Some(f) if !f.has_dims && kind(f.size).is_some() => {
                out.extend(cs(&format!("M2C_FIELD({}, {} *, {})", st(base), kind(f.size).unwrap(), f.offset)));
            }
            _ => out.extend_from_slice(&text[s..e]),
        }
        at = e;
    }
    out.extend_from_slice(&text[at..]);
    out
}

fn rstrip_semi(text: &[char]) -> &[char] {
    let t = rstrip(text);
    let mut e = t.len();
    while e > 0 && t[e - 1] == ';' {
        e -= 1;
    }
    &t[..e]
}

fn read(text: &[char], tab: &BTreeSet<Text>) -> R<Eff> {
    if let Some(name) = step_of(text) {
        let key: BTreeSet<Key> = [Key::V(name)].into_iter().collect();
        return Ok(Some((key.clone(), key)));
    }
    let trimmed = rstrip_semi(text);
    let signs: Vec<usize> = assign_re().find_all(trimmed).iter().map(|m| m[0].unwrap()).collect();
    if signs.len() < 2 {
        let found = if !tab.is_empty() { statement_effects(text, tab)?.map(|f| (f.0, f.1)) } else { effects(text)? };
        return Ok(found);
    }
    let mut starts = vec![0usize];
    starts.extend(signs[..signs.len() - 1].iter().map(|s| s + 1));
    let value = slice_from(trimmed, signs[signs.len() - 1] + 1);
    let (mut writes, mut reads) = (BTreeSet::new(), BTreeSet::new());
    for (start, sign) in starts.iter().zip(&signs) {
        let piece = format!("{} = {};", st(strip(slice(text, *start, *sign))), st(strip(value)));
        let Some(one) = read(&cs(&piece), tab)? else { return Ok(None) };
        writes.extend(one.0);
        reads.extend(one.1);
    }
    Ok(Some((writes, reads)))
}

fn meet(first: &BTreeSet<Key>, second: &BTreeSet<Key>) -> bool {
    for x in first {
        for y in second {
            match (x, y) {
                (Key::V(a), Key::V(b)) if a == b => return true,
                (Key::F(_, xl, xh), Key::F(_, yl, yh)) if xl < yh && yl < xh => return true,
                (Key::F(base, _, _), Key::V(plain)) | (Key::V(plain), Key::F(base, _, _)) => {
                    let mut g = cs("__global_");
                    g.extend_from_slice(plain);
                    if base.starts_with(&cs("__global_")) && *base == g {
                        return true;
                    }
                }
                _ => {}
            }
        }
    }
    false
}

fn alone(eff: &Eff, text: &[char], safe: &BTreeSet<Text>) -> BTreeSet<Text> {
    let Some((w, r)) = eff else { return BTreeSet::new() };
    let mut names = BTreeSet::new();
    for k in w.iter().chain(r.iter()) {
        match k {
            Key::V(n) => {
                names.insert(n.clone());
            }
            _ => return BTreeSet::new(),
        }
    }
    if names.is_subset(safe) && call_re().search(text, 0).is_none() { names } else { BTreeSet::new() }
}

fn commute(moved: &Eff, other: &Eff, moved_text: &[char], other_text: &[char], safe: &BTreeSet<Text>) -> bool {
    if let (Some(m), Some(o)) = (moved, other) {
        let all_o: BTreeSet<Key> = o.0.union(&o.1).cloned().collect();
        let all_m = &m.1;
        return !(meet(&m.0, &all_o) || meet(&o.0, all_m));
    }
    let jump = re(r"\s*(?:return|break|continue|goto)\b");
    let word = re(&format!(r"\b{IDENT}\b"));
    for (eff, text, rest) in [(moved, moved_text, other_text), (other, other_text, moved_text)] {
        let names = alone(eff, text, safe);
        if !names.is_empty() && jump.match_at(rest, 0).is_none() {
            let in_rest: BTreeSet<Text> = word.find_all(rest).iter().map(|m| group(rest, m, 0).to_vec()).collect();
            if names.is_disjoint(&in_rest) {
                return true;
            }
        }
    }
    false
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> R<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    let mut layouts = Layouts::new(source, header);
    let mut both = header.to_vec();
    both.push('\n');
    both.extend_from_slice(source);
    let mut pointers: BTreeMap<Text, Vec<PointerMember>> = BTreeMap::new();
    for (n, rec) in layouts.pointer_records(&both).ok_or(())? {
        pointers.insert(n, rec);
    }
    let clean = &part.clean;
    let cut = if part.opening >= 1 { part.opening - 1 } else { clean.len().saturating_sub(1) };
    let from = clean[..cut.min(clean.len())].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
    let own_text = slice(source, from, part.end);
    for (n, rec) in layouts.pointer_records(own_text).ok_or(())? {
        pointers.insert(n, rec);
    }
    let tab = tables(source, header, slice(clean, part.opening, part.end));
    let safe = locals_of(&part);
    let last = clean[part.opening..part.end].iter().rposition(|&c| c == '}').map(|p| p + part.opening).ok_or(())?;
    let mut found: Vec<(usize, Text)> = vec![];
    let assign = assign_re();
    for run in runs_min(clean, part.opening + 1, last, 2)? {
        let texts: Vec<Text> = run.iter().map(|&(s, e)| slice(clean, s, e).to_vec()).collect();
        let mut typed_t: Vec<Text> = vec![];
        let mut plain_t: Vec<Text> = vec![];
        for t in &texts {
            let cells = record_cells(t, &mut layouts)?;
            typed_t.push(typed(&cells, &pointers));
            plain_t.push(cells);
        }
        let mut effs: Vec<Eff> = vec![];
        for t in &typed_t {
            effs.push(read(t, &tab)?);
        }
        let mut new: Vec<bool> = vec![];
        for (k, t) in texts.iter().enumerate() {
            let multi = assign.find_all(rstrip_semi_only(t)).len() > 1;
            new.push(typed_t[k] != plain_t[k] || step_of(t).is_some() || multi);
        }
        for index in 0..texts.len() {
            for step in 1..=REACH {
                for sign in [1isize, -1] {
                    let target = index as isize + sign * step as isize;
                    if target < 0 || target >= texts.len() as isize {
                        continue;
                    }
                    let target = target as usize;
                    let (low, high) = (index.min(target), index.max(target));
                    let passed: Vec<usize> = (low..=high).filter(|&k| k != index).collect();
                    if !(new[index] || passed.iter().any(|&k| new[k])) {
                        continue;
                    }
                    if !passed.iter().all(|&k| commute(&effs[index], &effs[k], &texts[index], &texts[k], &safe)) {
                        continue;
                    }
                    let mut order: Vec<usize> = (0..texts.len()).collect();
                    let moved = order.remove(index);
                    order.insert(target, moved);
                    let mut child = slice(source, 0, run[0].0).to_vec();
                    for (k, &was) in order.iter().enumerate() {
                        let gap = if k > 0 { slice(source, run[k - 1].1, run[k].0).to_vec() } else { vec![] };
                        child.extend(gap);
                        child.extend_from_slice(slice(source, run[was].0, run[was].1));
                    }
                    child.extend_from_slice(slice_from(source, run[run.len() - 1].1));
                    found.push((step, child));
                }
            }
        }
    }
    found.sort_by_key(|f| f.0);
    let mut result: Vec<Text> = vec![];
    for (_, child) in found {
        if child != source && !result.contains(&child) {
            result.push(child);
        }
    }
    result.truncate(LIMIT);
    let _ = (finditer, lstrip, fullmatch);
    Ok(result.into_iter().map(|c| (FAMILY.to_string(), c)).collect())
}

/// `text.rstrip(';')`.
fn rstrip_semi_only(t: &[char]) -> &[char] {
    let mut e = t.len();
    while e > 0 && t[e - 1] == ';' {
        e -= 1;
    }
    &t[..e]
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "typed_run_slide.variants" => {
            let header = if a.len() > 2 { text(a[2]) } else { vec![] };
            Some(match variants(&text(a[0]), &text(a[1]), &header) {
                Err(()) => "ni".to_string(),
                Ok(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
            })
        }
        _ => None,
    }
}
