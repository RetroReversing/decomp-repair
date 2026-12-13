//! flag_counter_split.py: a guard flag m2c reused as the loop counter under it, given the counter of a sibling loop; and
//! the address locals set before each loop written once before the loop around them. Complete; `None` ("keep the Python")
//! where Python raises (a `\n` missing after a use in the hoist).
use super::cs;
use super::csource::{strip, sub};
use super::integer_repair_support::{view, View};
use super::pattern_repairs::{close, close_paren, finditer, group, re, re_m, slice, slice_from, splice, Edit};
use super::escape;
use crate::pyre::Regex;
use crate::scan::py_isspace;
use std::collections::BTreeMap;

type Text = Vec<char>;
type R<T> = Result<T, ()>;

const FAMILY: &str = "flag_counter_split";
const FAMILY_HOIST: &str = "flag_counter_split_hoist";
const LIMIT: usize = 12;
const COUNTERS: usize = 3;
const IDENT: &str = r"[A-Za-z_]\w*";
const INT: &str = r"(?:register\s+)?(?:u8|s8|u16|s16|u32|s32|int|short|long|unsigned(?:\s+(?:int|short|long))?|signed(?:\s+int)?)";

fn ch(s: &str) -> Text {
    s.chars().collect()
}
fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}
fn cat(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}
fn rfind_nl(t: &[char], end: usize) -> isize {
    t[..end.min(t.len())].iter().rposition(|&c| c == '\n').map_or(-1, |i| i as isize)
}
fn do_re() -> Regex {
    re(r"\bdo\b\s*\{")
}
fn word(name: &[char]) -> Regex {
    re(&format!(r"(?<![\w.>]){}\b", esc(name)))
}
/// `pattern.search(text, pos, endpos)`.
fn search(r: &Regex, t: &[char], pos: usize, endpos: usize) -> Option<Vec<Option<usize>>> {
    r.search(&t[..endpos.min(t.len())], pos)
}

fn loop_end(clean: &[char], start: usize, stop: usize) -> Option<usize> {
    let brace = (start..clean.len()).find(|&i| clean[i] == '{')?;
    let body_end = close(clean, brace, '{', '}').filter(|&b| b != 0)?;
    let tail = re(r"\s*while\s*\(").match_at(slice(clean, body_end, stop), 0)?;
    let test_end = close_paren(clean, body_end + tail[1].unwrap() - 1).filter(|&t| t != 0)?;
    let semi = re(r"\s*;").match_at(slice(clean, test_end, stop), 0)?;
    Some(test_end + semi[1].unwrap())
}

fn declared_int(clean: &[char], name: &[char]) -> bool {
    re_m(&format!(r"^\s*{INT}\s+{}\s*;", esc(name))).search(clean, 0).is_some()
}

fn counters(clean: &[char], opening: usize, end: usize, region: (usize, usize), flag: &[char]) -> Vec<Text> {
    let mut found: BTreeMap<Text, i64> = BTreeMap::new();
    let step_re = re(&format!(r"(?:\+\+\s*({IDENT})|({IDENT})\s*(?:\+\+|\+=\s*1\b))"));
    for lp in finditer(&do_re(), clean, opening, end) {
        let ls = lp[0].unwrap();
        if region.0 <= ls && ls < region.1 {
            continue;
        }
        let Some(stop) = loop_end(clean, ls, end) else { continue };
        if ls < region.0 && stop >= region.1 {
            continue;
        }
        let text = &clean[ls..stop];
        for st in step_re.find_all(text) {
            let name = if st[2].is_some() { group(text, &st, 1) } else { group(text, &st, 2) };
            if name == flag || !declared_int(clean, name) {
                continue;
            }
            if search(&word(name), clean, region.0, region.1).is_some() {
                continue;
            }
            if re(&format!(r"(?<![\w.>]){}\s*=\s*0\s*;", esc(name))).search(slice(clean, opening, end), 0).is_none() {
                continue;
            }
            let distance = if ls >= region.1 { (ls - region.1) as i64 } else { end as i64 + region.0 as i64 - ls as i64 };
            let e = found.entry(name.to_vec()).or_insert(distance);
            *e = (*e).min(distance);
        }
    }
    let mut items: Vec<(Text, i64)> = found.into_iter().collect();
    items.sort_by(|a, b| (a.1, &a.0).cmp(&(b.1, &b.0)));
    items.into_iter().take(COUNTERS).map(|x| x.0).collect()
}

fn read_later(clean: &[char], after: usize, end: usize, name: &[char]) -> bool {
    let Some(hit) = search(&word(name), clean, after, end) else { return false };
    re(r"\s*=(?!=)").match_at(slice(clean, hit[1].unwrap(), end), 0).is_none()
}

fn splits(part: &View) -> Vec<Text> {
    let (clean, source) = (&part.clean, &part.source);
    let mut out = vec![];
    let guard_re = re(&format!(r"\bif\s*\(\s*({IDENT})\s*<"));
    for guard in finditer(&guard_re, clean, part.opening, part.end) {
        let flag = group(clean, &guard, 1).to_vec();
        let gs = guard[0].unwrap();
        let open = gs + clean[gs..guard[1].unwrap()].iter().position(|&c| c == '(').unwrap();
        let Some(cond_end) = close_paren(clean, open).filter(|&c| c != 0) else { continue };
        let Some(brace) = re(r"\s*\{").match_at(slice(clean, cond_end, part.end), 0) else { continue };
        let inside = cond_end + brace[1].unwrap();
        let zero_re = re(&format!(r"\s*{}\s*=\s*0\s*;", esc(&flag)));
        let Some(zero) = zero_re.match_at(slice(clean, inside, part.end), 0) else { continue };
        let zero_end = inside + zero[1].unwrap();
        let Some(lp) = search(&do_re(), clean, zero_end, part.end) else { continue };
        if search(&word(&flag), clean, zero_end, lp[0].unwrap()).is_some() {
            continue;
        }
        let Some(stop) = loop_end(clean, lp[0].unwrap(), part.end) else { continue };
        if search(&word(&flag), clean, lp[0].unwrap(), stop).is_none() || read_later(clean, stop, part.end, &flag) {
            continue;
        }
        let lead = clean[inside..zero_end].iter().take_while(|&&c| py_isspace(c)).count();
        let region = (inside + lead, stop);
        let line = (rfind_nl(source, gs) + 1) as usize;
        let indent: Text = source[line..].iter().copied().take_while(|&c| c == ' ' || c == '\t').collect();
        for counter in counters(clean, part.opening, part.end, region, &flag) {
            let text = sub(&word(&flag), slice(source, region.0, region.1), &counter);
            out.push(cat(&[slice(source, 0, region.0), &text, slice_from(source, region.1)]));
            let init = re(&format!(r"{}\s*=\s*0\s*;[ \t]*\n", esc(&counter))).match_at(&text, 0);
            if let Some(init) = init {
                let zero_line = (rfind_nl(source, region.0) + 1) as usize;
                let head = cat(&[slice(source, 0, line), &indent, &counter, &ch(" = 0;\n"), slice(source, line, zero_line)]);
                out.push(cat(&[&head, &text[init[1].unwrap()..], slice_from(source, region.1)]));
            }
        }
    }
    out
}

fn address_hoist(source: &[char], name: &[char]) -> R<Option<Text>> {
    let Some(part) = view(source, name) else { return Ok(None) };
    let clean = &part.clean;
    let mut sets: Vec<(Text, Vec<Vec<Option<usize>>>)> = vec![];
    let set_re = re_m(&format!(r"^[ \t]*({IDENT})\s*=\s*(&\s*[^;=]+?)\s*;[ \t]*\n"));
    for found in finditer(&set_re, clean, 0, part.end) {
        if found[0].unwrap() < part.opening {
            continue;
        }
        let fe = found[1].unwrap();
        let after = re(r"(?:\s*\n)*\s*").match_at(slice(clean, fe, part.end), 0).unwrap();
        if do_re().match_at(clean, fe + after[1].unwrap()).is_none() {
            continue;
        }
        let key = group(clean, &found, 1).to_vec();
        match sets.iter_mut().find(|s| s.0 == key) {
            Some(s) => s.1.push(found),
            None => sets.push((key, vec![found])),
        }
    }
    let mut groups: Vec<(Text, Vec<(Text, Vec<Option<usize>>)>)> = vec![];
    for (local, hits) in &sets {
        let total = re(&format!(r"(?<![\w.>]){}\s*=(?!=)", esc(local))).find_all(slice(clean, part.opening, part.end)).len();
        if hits.len() != 1 || total != 1 {
            continue;
        }
        let address: Text = group(clean, &hits[0], 2).iter().copied().filter(|&c| !py_isspace(c)).collect();
        if super::wave24a_util::fullmatch(&format!(r"(?&){IDENT}(?:\[\d+\])?"), &address).is_none() {
            continue;
        }
        match groups.iter_mut().find(|g| g.0 == address) {
            Some(g) => g.1.push((local.clone(), hits[0].clone())),
            None => groups.push((address, vec![(local.clone(), hits[0].clone())])),
        }
    }
    groups.retain(|g| g.1.len() > 1);
    if groups.is_empty() {
        return Ok(None);
    }
    let every: Vec<&Vec<Option<usize>>> = groups.iter().flat_map(|g| g.1.iter().map(|x| &x.1)).collect();
    let first = every.iter().map(|h| h[0].unwrap()).min().unwrap();
    let last = every.iter().map(|h| h[1].unwrap()).max().unwrap();
    let mut outer = None;
    for lp in finditer(&do_re(), clean, part.opening, first) {
        if let Some(stop) = loop_end(clean, lp[0].unwrap(), part.end) {
            if stop >= last {
                outer = Some(lp);
            }
        }
    }
    let Some(outer) = outer else { return Ok(None) };
    let mut edits: Vec<Edit> = vec![];
    let prefix = re_m(&format!(r"^\s*(?:{IDENT}\s*)+\*\s*$"));
    for (_, grp) in &groups {
        let keep = &grp[0].0;
        for (_, hit) in grp {
            edits.push((hit[0].unwrap(), hit[1].unwrap(), vec![]));
        }
        let removed: Vec<(usize, usize)> = grp.iter().map(|(_, h)| (h[0].unwrap(), h[1].unwrap())).collect();
        for (local, _) in &grp[1..] {
            for usage in finditer(&word(local), clean, 0, part.end) {
                let (us, ue) = (usage[0].unwrap(), usage[1].unwrap());
                if removed.iter().any(|&(a, b)| a <= us && us < b) {
                    continue;
                }
                let ls = (rfind_nl(clean, us) + 1) as usize;
                if prefix.match_at(slice(clean, ls, us), 0).is_none() {
                    edits.push((us, ue, keep.clone()));
                } else {
                    let line_end = (ue..clean.len()).find(|&i| clean[i] == '\n').ok_or(())?;
                    edits.push((ls, line_end + 1, vec![]));
                }
            }
        }
    }
    let line = (rfind_nl(source, outer[0].unwrap()) + 1) as usize;
    let indent: Text = source[line..].iter().copied().take_while(|&c| c == ' ' || c == '\t').collect();
    let mut lines: Text = vec![];
    for (_, grp) in &groups {
        lines.extend_from_slice(&indent);
        lines.extend_from_slice(&grp[0].0);
        lines.extend(ch(" = "));
        lines.extend_from_slice(strip(group(clean, &grp[0].1, 2)));
        lines.extend(ch(";\n"));
    }
    edits.push((line, line, lines));
    edits.sort_by(|a, b| (b.0, b.1).cmp(&(a.0, a.1)));
    Ok(Some(splice(source.to_vec(), &edits)))
}

/// `variants(source, name)`; `Err`: the Python raises, keep it.
pub fn variants(source: &[char], name: &[char]) -> R<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    if re(r"\b(?:asm|__asm__)\b").search(part.body(), 0).is_some() {
        return Ok(vec![]);
    }
    let mut out: Vec<(&str, Text)> = vec![];
    for child in splits(&part) {
        out.push((FAMILY, child.clone()));
        if let Some(h) = address_hoist(&child, name)? {
            if !h.is_empty() && h != child {
                out.push((FAMILY_HOIST, h));
            }
        }
    }
    let mut result: Vec<(String, Text)> = vec![];
    for (family, text) in out {
        if text != source && !result.iter().any(|(_, t)| *t == text) {
            result.push((family.to_string(), text));
        }
    }
    result.truncate(LIMIT);
    Ok(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "flag_counter_split.variants" => {
            let r = variants(&text(a[0]), &text(a[1])).ok()?;
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
