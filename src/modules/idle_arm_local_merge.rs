//! idle_arm_local_merge.py: merge a local used only in one `if`/`else` arm into an earlier same-typed local idle there.
use super::csource::{find_char, rfind_char, strip, sub};
use super::integer_repair_support::{edit, locals_for, split_plain_declarations, view, IDENT};
use super::pattern_repairs::{close, group, re, rstrip, slice, Edit};
use super::{cs, escape};
use crate::pyre::Regex;
use std::collections::BTreeSet;
use std::sync::OnceLock;

type Text = Vec<char>;
const FAMILY: &str = "idle_arm_local_merge";
const LIMIT: usize = 8;

fn re_if() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\bif\s*\("))
}

fn re_then_brace() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\s*\{"))
}

fn re_else_brace() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\s*else\s*\{"))
}

fn re_goto() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(&format!(r"\bgoto\s+({IDENT})")))
}

fn re_loop() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\b(?:for|while)\s*\(|\bdo\s*\{"))
}

fn re_return_end() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\breturn\b[^;{}]*;\s*\Z"))
}

fn re_suffix_num() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"_\d+$"))
}

fn re_var_temp() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"(?:var|temp)_"))
}

fn arms(clean: &[char], opening: usize, end: usize) -> Vec<(usize, usize, usize)> {
    let mut out = vec![];
    for hit in re_if().find_all(&clean[opening..end]) {
        let at = opening + hit[0].unwrap();
        let shut = close(clean, opening + hit[1].unwrap() - 1, '(', ')');
        let then = shut.and_then(|s| if s <= clean.len() { re_then_brace().match_at(clean, s) } else { None });
        let stop = then.as_ref().and_then(|t| close(clean, t[1].unwrap() - 1, '{', '}'));
        let Some(stop) = stop else { continue };
        out.push((then.unwrap()[1].unwrap() - 1, stop, at));
        let other = if stop <= clean.len() {
            re_else_brace().match_at(clean, stop)
        } else {
            None
        };
        let last = other.as_ref().and_then(|o| close(clean, o[1].unwrap() - 1, '{', '}'));
        if let Some(last) = last {
            out.push((other.unwrap()[1].unwrap() - 1, last, at));
        }
    }
    out
}

fn in_loop(clean: &[char], opening: usize, at: usize) -> bool {
    let tail = &clean[opening..];
    for jump in re_goto().find_all(tail) {
        let lbl_esc: String = escape(group(tail, &jump, 1)).iter().collect();
        let label = re(&format!(r"(?<![\w.>?]){lbl_esc}\s*:(?!:)")).search(tail, 0);
        match label {
            None => return true,
            Some(l) if l[0].unwrap() < at - opening && (at - opening) < jump[0].unwrap() => return true,
            _ => {}
        }
    }
    for hit in re_loop().find_all(&clean[opening..at]) {
        let start = opening + hit[0].unwrap();
        let stop = if tail[hit[0].unwrap()..].starts_with(&['d', 'o']) {
            close(clean, opening + hit[1].unwrap() - 1, '{', '}')
        } else {
            let shut = close(clean, opening + hit[1].unwrap() - 1, '(', ')');
            let body = shut.and_then(|s| if s <= clean.len() { re_then_brace().match_at(clean, s) } else { None });
            body.and_then(|b| close(clean, b[1].unwrap() - 1, '{', '}'))
        };
        if let Some(stop) = stop {
            if start < at && at < stop {
                return true;
            }
        }
    }
    false
}

fn unread_after(clean: &[char], arm: (usize, usize, usize), mentions: &[usize]) -> bool {
    let later: Vec<usize> = mentions.iter().copied().filter(|&at| at >= arm.1).collect();
    if later.is_empty() {
        return true;
    }
    if re_return_end().search(slice(clean, arm.0 + 1, arm.1.saturating_sub(1)), 0).is_some() {
        return true;
    }
    let other = if arm.1 <= clean.len() {
        re_else_brace().match_at(clean, arm.1)
    } else {
        None
    };
    let stop = other.and_then(|o| close(clean, o[1].unwrap() - 1, '{', '}'));
    stop.is_some_and(|s| later.iter().all(|&at| at < s))
}

/// `variants(source, name)`: a function whose locals share declarations (`u32 hi, lo;`) and that has no such pair as it stands is
/// read with a declaration each. In a GBA random-walk routine (old_agbcc -mthumb-interwork -O2) a resolved handle's local,
/// dead by then, held the low bound of the ranges in a later arm: 65 -> 35.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let out = merges(source, name);
    if !out.is_empty() {
        return out;
    }
    let split = split_plain_declarations(source, name, &[]);
    if split == source { out } else { merges(&split, name) }
}

fn merges(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let decls = locals_for(&part);
    if decls.len() < 2 {
        return vec![];
    }
    let uses: Vec<Vec<usize>> = decls
        .iter()
        .map(|d| {
            let d_esc: String = escape(d.name(&part)).iter().collect();
            re(&format!(r"(?<![\w.>]){d_esc}\b"))
                .find_all(&clean[..part.end])
                .into_iter()
                .map(|m| m[0].unwrap())
                .filter(|&pos| pos > part.opening && !(d.start <= pos && pos < d.end))
                .collect()
        })
        .collect();
    let arm_list = arms(clean, part.opening, part.end);
    struct Cand {
        not_numbered: bool,
        early_gt_late: bool,
        dist: usize,
        a: Text,
        b: Text,
        late_idx: usize,
    }
    let mut found: Vec<Cand> = vec![];
    for (late_idx, late) in decls.iter().enumerate() {
        let b = late.name(&part);
        let b_uses = &uses[late_idx];
        if b_uses.is_empty() {
            continue;
        }
        let holding: Vec<(usize, usize, usize)> = arm_list
            .iter()
            .copied()
            .filter(|arm| b_uses.iter().all(|&at| arm.0 < at && at < arm.1))
            .collect();
        let Some(arm) = holding.into_iter().min_by_key(|item| item.1 - item.0) else { continue };
        let first = b_uses[0];
        let before = rstrip(&clean[..first]);
        let b_esc: String = escape(b).iter().collect();
        if !before.last().is_some_and(|&c| ";{}".contains(c))
            || re(&format!(r"{b_esc}\s*=(?!=)")).match_at(&clean[first..], 0).is_none()
        {
            continue;
        }
        let semi = find_char(clean, ';', first);
        let semi_end = if semi < 0 {
            clean.len().saturating_sub(1)
        } else {
            semi as usize
        };
        if re(&format!(r"\b{b_esc}\b"))
            .search(slice(clean, first + b.len(), semi_end), 0)
            .is_some()
            || in_loop(clean, part.opening, arm.0)
        {
            continue;
        }
        let b_base = sub(re_suffix_num(), b, &[]);
        for (early_idx, early) in decls.iter().enumerate() {
            let a = early.name(&part);
            if a == b || early.type_(&part) != late.type_(&part) || uses[early_idx].is_empty() {
                continue;
            }
            if uses[early_idx].iter().any(|&at| arm.0 < at && at < arm.1)
                || !unread_after(clean, arm, &uses[early_idx])
            {
                continue;
            }
            let base = sub(re_suffix_num(), a, &[]);
            let numbered = base == b_base && re_var_temp().match_at(&base, 0).is_some();
            found.push(Cand {
                not_numbered: !numbered,
                early_gt_late: early.start > late.start,
                dist: uses[early_idx][0].abs_diff(first),
                a: a.to_vec(),
                b: b.to_vec(),
                late_idx,
            });
        }
    }
    found.sort_by(|x, y| {
        (x.not_numbered, x.early_gt_late, x.dist, &x.a, &x.b)
            .cmp(&(y.not_numbered, y.early_gt_late, y.dist, &y.a, &y.b))
    });
    let fam = cs(FAMILY);
    let mut out: Vec<(Text, Text)> = vec![];
    let mut done: BTreeSet<(Text, Text)> = BTreeSet::new();
    for item in found {
        let pair = if item.a < item.b {
            (item.a.clone(), item.b.clone())
        } else {
            (item.b.clone(), item.a.clone())
        };
        if !done.insert(pair) {
            continue;
        }
        let late = &decls[item.late_idx];
        let line = (rfind_char(source, '\n', late.start) + 1) as usize;
        let mut start = late.start;
        let mut stop = late.end;
        if strip(&source[line..start]).is_empty() && source.get(stop) == Some(&'\n') {
            start = line;
            stop += 1;
        }
        let mut edits: Vec<Edit> = vec![(start, stop, vec![])];
        for &at in &uses[item.late_idx] {
            edits.push((at, at + item.b.len(), item.a.clone()));
        }
        out.push((fam.clone(), edit(source, &edits)));
        if out.len() >= LIMIT {
            break;
        }
    }
    out
}

fn is_ffi(a: &[&str]) -> bool {
    a.iter().any(|s| s.starts_with("u:") || s.contains("[u:") || s.contains(",u:"))
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "idle_arm_local_merge.variants" => {
            let ffi = is_ffi(a);
            if a.len() < 2 || a[0] == "none" || a[1] == "none" || (ffi && (!a[0].starts_with("u:") || !a[1].starts_with("u:"))) {
                return Some("ni".into());
            }
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
