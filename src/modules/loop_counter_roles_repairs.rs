//! loop_counter_roles_repairs.py: which loops share a counter variable, varied (fresh, reassign, merge, swap), and the guarded reuse.
//! Complete for every `str` argument; `dispatch` answers `ni` for `None`/non-string `source`, `name` or rows.
use super::call_lifetime_repairs::block_path;
use super::csource::{blank, find};
use super::integer_repair_support::{locals_for, view};
use super::loop_address_hoist_repairs::{bracket, loops_of};
use super::pattern_repairs::{finditer, group, lstrip, re, re_m, rstrip, slice, slice_from, span};
use super::{cs, escape};
use crate::scan::py_isspace;
use std::collections::BTreeSet;

type Text = Vec<char>;
type Span = (usize, usize);
type Edit = (usize, usize, Text);
const LIMIT: usize = 24;
const INTEGER: &str = r"(?:(?:unsigned|signed)\s+)?(?:char|short|int|long)|[su](?:8|16|32)|u?int(?:8|16|32)_t";
const IDENT: &str = r"[A-Za-z_]\w*";
const BETWEEN: usize = 4;
const FRESH: &str = "loop_counter_fresh";
const REASSIGN: &str = "loop_counter_reassign";
const MERGE: &str = "loop_counter_merge";
const SWAP: &str = "loop_counter_swap";
const GUARDED_REUSE: &str = "guarded_loop_counter_reuse";

fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn esc(t: &[char]) -> String {
    st(&escape(t))
}
fn strip(t: &[char]) -> &[char] {
    super::csource::strip(t)
}

/// `_mentions(clean, var, start, end)`.
fn mentions(clean: &[char], var: &[char], start: usize, end: usize) -> Vec<Span> {
    re(&format!(r"(?<![\w.>]){}\b", esc(var))).find_all(slice(clean, start, end)).iter().map(|m| (start + m[0].unwrap(), start + m[1].unwrap())).collect()
}

/// `_condition(clean, loop)`.
fn condition(clean: &[char], lp: Span) -> Option<Text> {
    let text = lstrip(slice(clean, lp.0, lp.1));
    if re(r"(?:for|while)\b").match_at(text, 0).is_some() {
        let paren = text.iter().position(|&c| c == '(')?;
        let close = bracket(text, paren, '(', ')');
        return if close > 0 { Some(text[paren..close as usize + 1].to_vec()) } else { None };
    }
    if re(r"do\b").match_at(text, 0).is_some() {
        let hit = re(r"while\s*(\([^;{}]*\))\s*;\s*$").search(text, 0)?;
        return Some(group(text, &hit, 1).to_vec());
    }
    if let Some(label) = re(&format!(r"({IDENT})\s*:")).match_at(text, 0) {
        let l = st(group(text, &label, 1));
        let hit = re(&format!(r"if\s*(\([^;{{}}]*\))\s*\{{?\s*goto\s+{l}\s*;\s*\}}?\s*$")).search(text, 0)?;
        return Some(group(text, &hit, 1).to_vec());
    }
    None
}

/// `_stepped(clean, var, loop)`.
pub fn stepped(clean: &[char], var: &[char], lp: Span) -> bool {
    let v = esc(var);
    re(&format!(r"(?<![\w.>]){v}\s*(?:\+\+|--|[+-]=\s*\w+)|(?:\+\+|--)\s*{v}\b|(?<![\w.>]){v}\s*=\s*{v}\s*[+-]"))
        .search(slice(clean, lp.0, lp.1), 0)
        .is_some()
}

/// `_set_before(clean, var, loop, floor)`.
fn set_before(clean: &[char], var: &[char], lp: Span, floor: usize) -> Option<usize> {
    let base = floor.max(lp.0.saturating_sub(600));
    let window = slice(clean, base, lp.0);
    let v = esc(var);
    let best = re(&format!(r"(?<![\w.>]){v}\s*=\s*(?:-?\d+|0x[0-9A-Fa-f]+)\s*;")).find_all(window).into_iter().last()?;
    let between = slice_from(window, best[1].unwrap());
    if re(&format!(r"(?<![\w.>]){v}\b")).search(between, 0).is_some() || between.iter().filter(|&&c| c == ';').count() > BETWEEN {
        return None;
    }
    if re_m(r"\b(?:goto|return|break|continue|case|default|do|for|while|if|else|switch)\b|^[ \t]*[A-Za-z_]\w*[ \t]*:(?!:)").search(between, 0).is_some() {
        return None;
    }
    Some(base + best[0].unwrap())
}

struct Info {
    kind: Text,
    decl: Span,
    regions: Vec<(usize, usize, Vec<Span>)>,
    later: Vec<Span>,
}

fn normalize_ws(t: &[char]) -> Text {
    let mut out = vec![];
    for (k, w) in t.split(|&c| py_isspace(c)).filter(|w| !w.is_empty()).enumerate() {
        if k > 0 {
            out.push(' ');
        }
        out.extend_from_slice(w);
    }
    out
}

/// `_counters(source, name)`: `(found in insertion order, clean)`, or `None`.
fn counters(source: &[char], name: &[char]) -> Option<(Vec<(Text, Info)>, Text)> {
    let span_ = find(source, name)?;
    let clean = blank(source);
    let (start, end) = span_;
    let opening = clean[start.min(clean.len())..end.min(clean.len())].iter().position(|&c| c == '{').map(|p| start + p)?;
    if re(r"\b(?:asm|__asm__)\b").search(slice(&clean, start, end), 0).is_some() {
        return None;
    }
    let lps = loops_of(&clean, opening, end);
    let mut found: Vec<(Text, Info)> = vec![];
    let region_text = slice(&clean, opening, end);
    for decl in re_m(&format!(r"^[ \t]*({INTEGER})[ \t]+({IDENT})[ \t]*;[ \t]*\n")).find_all(region_text) {
        let var = group(region_text, &decl, 2).to_vec();
        if found.iter().any(|(v, _)| *v == var) || re(&format!(r"(?<![\w.>])&\s*{}\b", st(&var))).search(region_text, 0).is_some() {
            continue;
        }
        let spans = (opening + decl[0].unwrap(), opening + decl[1].unwrap());
        let mut regions: Vec<Span> = vec![];
        for &lp in &lps {
            let Some(cond) = condition(&clean, lp) else { continue };
            if re(&format!(r"(?<![\w.>]){}\b", esc(&var))).search(&cond, 0).is_none() || !stepped(&clean, &var, lp) {
                continue;
            }
            let mut first = set_before(&clean, &var, lp, spans.1);
            if first.is_none()
                && re(&format!(r"for\s*\(\s*{}\s*=\s*(?:-?\d+|0x[0-9A-Fa-f]+)\s*;", esc(&var))).match_at(slice(&clean, lp.0, lp.1), 0).is_some()
            {
                first = Some(lp.0);
            }
            if let Some(f) = first {
                regions.push((f, lp.1));
            }
        }
        regions.sort();
        if regions.is_empty() || regions.windows(2).any(|w| w[0].1 > w[1].0) {
            continue;
        }
        let every: Vec<Span> = mentions(&clean, &var, opening, end).into_iter().filter(|m| !(spans.0 <= m.0 && m.0 < spans.1)).collect();
        let owned: Vec<Vec<Span>> = regions.iter().map(|r| every.iter().copied().filter(|m| r.0 <= m.0 && m.0 < r.1).collect()).collect();
        let outside: Vec<Span> = every.iter().copied().filter(|m| !regions.iter().any(|r| r.0 <= m.0 && m.0 < r.1)).collect();
        if outside.iter().any(|m| m.0 < regions[regions.len() - 1].1) {
            continue;
        }
        let kind = normalize_ws(group(region_text, &decl, 1));
        let regs = regions.iter().zip(owned).map(|(r, o)| (r.0, r.1, o)).collect();
        found.push((var, Info { kind, decl: spans, regions: regs, later: outside }));
    }
    Some((found, clean))
}

fn fresh_name(clean: &[char], var: &[char]) -> Option<Text> {
    for letter in "bcdefghijklmnopqrstuvwxyz".chars() {
        let mut c = var.to_vec();
        c.push('_');
        c.push(letter);
        if re(&format!(r"\b{}\b", st(&c))).search(clean, 0).is_none() {
            return Some(c);
        }
    }
    None
}

/// `_apply(source, edits)`: last edit first, equal keys in the order given.
pub fn apply(source: &[char], edits: &[Edit]) -> Text {
    let mut sorted: Vec<&Edit> = edits.iter().collect();
    sorted.sort_by(|a, b| (b.0, b.1).cmp(&(a.0, a.1)));
    let mut source = source.to_vec();
    for (start, stop, text) in sorted {
        let mut out = source[..(*start).min(source.len())].to_vec();
        out.extend_from_slice(text);
        out.extend_from_slice(slice_from(&source, *stop));
        source = out;
    }
    source
}

pub fn rename(region: &(usize, usize, Vec<Span>), new: &[char]) -> Vec<Edit> {
    region.2.iter().map(|&(a, b)| (a, b, new.to_vec())).collect()
}

pub fn overlap(a: &(usize, usize, Vec<Span>), b: &(usize, usize, Vec<Span>)) -> bool {
    a.0 < b.1 && b.0 < a.1
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some((found, clean)) = counters(source, name) else { return vec![] };
    if found.is_empty() {
        return vec![];
    }
    let info = |v: &Text| &found.iter().find(|(n, _)| n == v).unwrap().1;
    let mut result: Vec<(String, Text)> = vec![];
    let mut add = |label: &str, edits: Vec<Edit>| {
        let text = apply(source, &edits);
        if text != source && !result.iter().any(|(l, t)| l == label && *t == text) {
            result.push((label.to_string(), text));
        }
    };
    for (var, i) in &found {
        let spans = &i.regions;
        if spans.len() < 2 {
            continue;
        }
        for index in 0..spans.len() {
            if !i.later.is_empty() && index == spans.len() - 1 {
                continue;
            }
            let Some(new) = fresh_name(&clean, var) else { continue };
            let line: Text = clean[i.decl.0..].iter().copied().take_while(|&c| c == ' ' || c == '\t').collect();
            let mut text = line;
            text.extend_from_slice(&i.kind);
            text.push(' ');
            text.extend_from_slice(&new);
            text.extend(cs(";\n"));
            let mut edits = vec![(i.decl.1, i.decl.1, text)];
            edits.extend(rename(&spans[index], &new));
            add(FRESH, edits);
        }
    }
    let mut same: Vec<(Text, Text)> = vec![];
    for (u, iu) in &found {
        for (w, iw) in &found {
            if u != w && iu.kind == iw.kind {
                same.push((u.clone(), w.clone()));
            }
        }
    }
    for (u, w) in &same {
        let (iu, iw) = (info(u), info(w));
        for (k, region) in iu.regions.iter().enumerate() {
            if !iu.later.is_empty() && k == iu.regions.len() - 1 {
                continue;
            }
            if !iw.later.is_empty()
                && region.1 > iw.regions[iw.regions.len() - 1].0
                && !iw.later.iter().all(|m| m.0 < region.0)
            {
                continue;
            }
            if !iw.regions.iter().any(|other| overlap(region, other)) {
                add(REASSIGN, rename(region, w));
            }
        }
    }
    for (u, w) in &same {
        let (iu, iw) = (info(u), info(w));
        if u < w && iu.later.is_empty() && iw.later.is_empty() && !iu.regions.iter().any(|a| iw.regions.iter().any(|b| overlap(a, b))) {
            let mut edits: Vec<Edit> = iw.regions.iter().flat_map(|r| rename(r, u)).collect();
            edits.push((iw.decl.0, iw.decl.1, vec![]));
            add(MERGE, edits);
        }
    }
    for (u, w) in &same {
        let (iu, iw) = (info(u), info(w));
        if u < w && iu.later.is_empty() && iw.later.is_empty() {
            for (ai, a) in iu.regions.iter().enumerate() {
                for (bi, b) in iw.regions.iter().enumerate() {
                    let a_clear = !iw.regions.iter().enumerate().any(|(oi, o)| oi != bi && overlap(a, o));
                    let b_clear = !iu.regions.iter().enumerate().any(|(oi, o)| oi != ai && overlap(b, o));
                    if a_clear && b_clear {
                        let mut edits = rename(a, w);
                        edits.extend(rename(b, u));
                        add(SWAP, edits);
                    }
                }
            }
        }
    }
    let order = |l: &str| match l {
        REASSIGN => 0,
        FRESH => 1,
        MERGE => 2,
        _ => 3,
    };
    result.sort_by_key(|(l, _)| order(l));
    result.truncate(LIMIT);
    result
}

/// `_guarded_register_evidence(rows)`.
fn guarded_register_evidence(rows: &[(Text, Text, Text)]) -> bool {
    let saved = r"\$s[0-7]";
    let caller = r"\$(?:a[0-3]|t[0-9]|v[01])";
    let zero = re(&format!(r"move ({saved}), \$zero\Z"));
    let step = re(&format!(r"addiu ({saved}), \1, 1\Z"));
    let step_actual = re(&format!(r"addiu ({caller}), \1, 1\Z"));
    for (i, (_, target, expected)) in rows.iter().enumerate() {
        let (Some(want), Some(actual)) = (step.match_at(target, 0), step_actual.match_at(expected, 0)) else { continue };
        if i + 1 >= rows.len() {
            continue;
        }
        let (want1, actual1) = (group(target, &want, 1), group(expected, &actual, 1));
        let (_, limit_wanted, limit_actual) = &rows[i + 1];
        if re(&format!(r"sltu \$\w+, {}, \$\w+\Z", esc(want1))).match_at(limit_wanted, 0).is_none() {
            continue;
        }
        let from = cs(&format!(", {},", st(want1)));
        let to = cs(&format!(", {},", st(actual1)));
        let replaced = match limit_wanted.windows(from.len()).position(|w| w == from.as_slice()) {
            Some(p) => {
                let mut t = limit_wanted[..p].to_vec();
                t.extend_from_slice(&to);
                t.extend_from_slice(&limit_wanted[p + from.len()..]);
                t
            }
            None => limit_wanted.clone(),
        };
        if *limit_actual != replaced {
            continue;
        }
        let want_move = cs(&format!("move {}, $zero", st(actual1)));
        for (_, reset, reset_actual) in &rows[i.saturating_sub(24)..i] {
            if let Some(m) = zero.match_at(reset, 0) {
                if group(reset, &m, 1) == want1 && *reset_actual == want_move {
                    return true;
                }
            }
        }
    }
    false
}

/// `guarded_reuse_variants(source, name, rows)`.
pub fn guarded_reuse_variants(source: &[char], name: &[char], rows: &[(Text, Text, Text)]) -> Vec<(String, Text)> {
    if !guarded_register_evidence(rows) {
        return vec![];
    }
    let Some(part) = view(source, name) else { return vec![] };
    let mut declarations: Vec<(Text, super::integer_repair_support::Decl)> = vec![];
    for d in locals_for(&part) {
        let n = d.name(&part).to_vec();
        match declarations.iter_mut().find(|(k, _)| *k == n) {
            Some(slot) => slot.1 = d,
            None => declarations.push((n, d)),
        }
    }
    let decl_of = |n: &Text| declarations.iter().find(|(k, _)| k == n).map(|x| &x.1);
    let clean = &part.clean;
    let preamble = re(&format!(
        r"(?<=[;{{}}])\s*(?P<var>{IDENT})\s*=\s*0\s*;(?P<setup>(?:\s*[^;{{}}]+;){{0,{BETWEEN}}})\s*if\s*\([^;{{}}]+\)\s*\{{(?P<inside>(?:\s*{IDENT}\s*=[^;{{}}]+;){{0,{BETWEEN}}})\s*$"
    ));
    let control = re(r"\b(?:goto|return|break|continue|case|default|do|for|while|if|else|switch)\b");
    let body_words = re(r"\b(?:goto|break|continue|case|default|asm|__asm__)\b|(?<=[;{}])\s*\w+\s*:");
    let mut regions: Vec<(Text, (usize, usize, Vec<Span>))> = vec![];
    for lp in loops_of(clean, part.opening, part.end) {
        if !clean[lp.0..].starts_with(&cs("do")) {
            continue;
        }
        let earliest = (part.opening + 1).max(lp.0.saturating_sub(800));
        let truncated = &clean[..lp.0.min(clean.len())];
        let Some(before) = preamble.search(truncated, earliest) else { continue };
        let var = group(clean, &before, 1).to_vec();
        let Some(d) = decl_of(&var) else { continue };
        if d.end > before[0].unwrap() {
            continue;
        }
        let Some(cond) = condition(clean, lp) else { continue };
        if cond.is_empty() || re(&format!(r"\(\s*{}\s*<", st(&var))).match_at(&cond, 0).is_none() || !stepped(clean, &var, lp) {
            continue;
        }
        let (setup_s, _) = span(&before, 2);
        let mut sw = group(clean, &before, 2).to_vec();
        sw.extend_from_slice(group(clean, &before, 3));
        if !mentions(clean, &var, setup_s, lp.0).is_empty() || control.search(&sw, 0).is_some() || body_words.search(slice(clean, lp.0, lp.1), 0).is_some() {
            continue;
        }
        if let Some(close) = re(r"\s*\}").match_at(slice(clean, lp.1, part.end), 0) {
            let start = span(&before, 1).0;
            let end = lp.1 + close[1].unwrap();
            regions.push((var.clone(), (start, end, mentions(clean, &var, start, end))));
        }
    }
    let mut result = vec![];
    for pair in regions.windows(2) {
        let ((old, first), (new, second)) = (&pair[0], &pair[1]);
        if old == new || first.1 > second.0 || !strip(slice(clean, first.1, second.0)).is_empty() {
            continue;
        }
        let (do_, dn) = (decl_of(old).unwrap(), decl_of(new).unwrap());
        if do_.type_(&part) != dn.type_(&part) || dn.end > first.0 {
            continue;
        }
        let scope = block_path(&part, dn.start);
        let here = block_path(&part, first.0);
        if here.len() < scope.len() || here[..scope.len()] != scope[..] {
            continue;
        }
        if !mentions(clean, new, first.0, first.1).is_empty()
            || !mentions(clean, old, first.1, part.end).is_empty()
            || re(&format!(r"(?&)\s*\(*\s*(?:{}|{})\b", st(old), st(new))).search(part.body(), 0).is_some()
        {
            continue;
        }
        result.push((GUARDED_REUSE.to_string(), apply(source, &rename(first, new))));
    }
    result.truncate(4);
    let _ = (finditer, rstrip, BTreeSet::<u8>::new);
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    use super::wave13a_args::{is_ffi, str_arg};
    match name {
        "loop_counter_roles_repairs.variants" => {
            let ffi = is_ffi(a);
            if a.len() != 2 {
                return Some("ni".into());
            }
            let (Some(source), Some(fname)) = (str_arg(a[0], ffi), str_arg(a[1], ffi)) else { return Some("ni".into()) };
            let v = variants(&source, &fname);
            Some(list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        "loop_counter_roles_repairs.guarded_reuse_variants" => {
            let ffi = is_ffi(a);
            if a.len() != 3 || !a[2].starts_with('[') {
                return Some("ni".into());
            }
            let (Some(source), Some(fname)) = (str_arg(a[0], ffi), str_arg(a[1], ffi)) else { return Some("ni".into()) };
            let mut rows = vec![];
            for row in items(a[2]) {
                if !row.starts_with('[') {
                    return Some("ni".into());
                }
                let parts = items(row);
                if parts.len() != 3 {
                    return Some("ni".into());
                }
                let (Some(m), Some(l), Some(r)) = (str_arg(parts[0], ffi), str_arg(parts[1], ffi), str_arg(parts[2], ffi)) else {
                    return Some("ni".into());
                };
                rows.push((m, l, r));
            }
            let v = guarded_reuse_variants(&source, &fname, &rows);
            Some(list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
