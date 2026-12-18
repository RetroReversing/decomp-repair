//! join_tail_arm_split_repairs.py: a join's tail copied into each arm that reaches it, and the names split per arm.
//!
//! Public API (Python names kept, `_x` as `x`): the statement outline [`skip`], [`end`] (`_end`), [`items`], [`arms`],
//! [`branches`], [`body`], [`blocks`], [`sub_blocks`], [`plain`], [`label`], [`falls_out`], [`gotos`], [`cut`], [`append`];
//! the rename family [`declarations`], [`fresh`], [`type_text`], [`private_regions`], [`apply_rename`], [`rename_variants`];
//! [`union_variants`], [`unwrap_arms`], [`tail_variants`], [`copy_variants`], [`copyable`], [`chain_parts`], [`chain_variants`],
//! [`web_split`], [`run_label_copies`], [`pointer_names`], [`run_variants`], [`if_falls_out`], [`nested_labels`],
//! [`nested_copy`], [`unwrap_defining`], [`sink_guarded_inits`], [`adjacent_swaps`], [`nested_run_variants`], [`variants`].
//! Where the Python raises (an index past the text, `None` used as a position) the answer is `Err(Ni)` and the dispatch
//! hands back (`ni`); a flow nested beyond `local_flow::MAX_DEPTH` is `Err(Ni)` too.
use super::allocator_call_guards::dominators;
use super::csource::{find_char, rfind_char, sl, strip};
use super::integer_repair_support::{locals_for, refs, view, Decl, View, IDENT};
use super::local_flow::{analyze_checked, permits_flow, TooDeep};
use super::pattern_repairs::{close, close_paren, finditer, group, re, rstrip, slice, slice_from, splice, Edit};
use super::phase_lifetime_repairs::reaching;
use super::{cs, escape, rx};
use crate::pyre::{Regex, DOTALL};
use crate::scan::py_isspace;
use std::collections::{BTreeMap, BTreeSet};

type Text = Vec<char>;
pub type Item = (usize, usize);

/// The Python raised (or would have): hand the case back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ni;
impl From<TooDeep> for Ni {
    fn from(_: TooDeep) -> Ni {
        Ni
    }
}
pub type R<T> = Result<T, Ni>;

pub const RENAME_FAMILY: &str = "arm_private_rename";
pub const TAIL_FAMILY: &str = "join_tail_arm_split";
pub const COPY_FAMILY: &str = "goto_body_copy";
pub const UNION_FAMILY: &str = "phase_union_unshare";
pub const CHAIN_FAMILY: &str = "goto_chain_tail_split";
pub const RUN_FAMILY: &str = "goto_run_copy";
pub const NESTED_FAMILY: &str = "goto_nested_run_copy";
pub const LIMIT: usize = 10;
pub const RUN_LIMIT_ITEMS: usize = 60;
pub const RUN_LABELS: usize = 10;

const KEYWORDS: &[&str] = &[
    "if", "else", "while", "for", "do", "switch", "return", "goto", "break", "continue", "case", "default", "sizeof", "typedef", "struct",
    "union",
];
/// `'|'.join(sorted(_KEYWORDS))`.
const KEYWORD_ALTERNATION: &str = "break|case|continue|default|do|else|for|goto|if|return|sizeof|struct|switch|typedef|union|while";

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn t(s: &str) -> Text {
    cs(s)
}

/// `re.match(pattern, text)` is not `None`.
fn starts(p: &str, text: &[char]) -> bool {
    re(p).match_at(text, 0).is_some()
}

/// `re.fullmatch(pattern, text)`: the captures.
fn full(p: &str, flags: u32, text: &[char]) -> Option<Vec<Option<usize>>> {
    rx(&[&t("(?:"), &t(p), &t(r")\Z")], flags).match_at(text, 0)
}

fn ch(clean: &[char], i: usize) -> R<char> {
    clean.get(i).copied().ok_or(Ni)
}

fn contains(text: &[char], needle: &[char]) -> bool {
    needle.is_empty() || text.windows(needle.len()).any(|w| w == needle)
}

/// `text.find(ch, start)` as an `Option`.
fn find_c(text: &[char], c: char, start: usize) -> Option<usize> {
    let r = find_char(text, c, start);
    if r < 0 {
        None
    } else {
        Some(r as usize)
    }
}

/// `re.match(r'[ \t]*', source[line:])[0]`.
fn indent_at(source: &[char], line: usize) -> Text {
    slice_from(source, line).iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect()
}

/// `source.rfind('\n', 0, end) + 1`.
fn line_start(source: &[char], end: usize) -> usize {
    (rfind_char(source, '\n', end) + 1) as usize
}

/// `str.rstrip()` of a text, last character.
fn last_char(text: &[char]) -> Option<char> {
    text.last().copied()
}

/// `sorted(edits, key=...)` (reverse, stable) and apply one after another.
fn apply(source: &[char], edits: &[Edit], key: u8) -> Text {
    let mut ordered: Vec<Edit> = edits.to_vec();
    match key {
        // key=lambda e: (e[0], e[1]), reverse=True
        0 => ordered.sort_by(|a, b| (b.0, b.1).cmp(&(a.0, a.1))),
        // key=lambda e: e[0], reverse=True
        1 => ordered.sort_by(|a, b| b.0.cmp(&a.0)),
        // sorted(edits, reverse=True)
        2 => ordered.sort_by(|a, b| b.cmp(a)),
        // sorted(set(edits), reverse=True)
        _ => {
            ordered.sort_by(|a, b| b.cmp(a));
            ordered.dedup();
        }
    }
    splice(source.to_vec(), &ordered)
}

// --- a statement outline -----------------------------------------------------------------------------------------------

/// `_skip(clean, pos, hi)`.
pub fn skip(clean: &[char], mut pos: usize, hi: usize) -> R<usize> {
    while pos < hi {
        if !py_isspace(ch(clean, pos)?) {
            break;
        }
        pos += 1;
    }
    Ok(pos)
}

/// `clean.find('(', start)` then `close(clean, opening)`: the end of the parenthesised head, or the Python's exception.
fn head_end(clean: &[char], start: usize) -> R<usize> {
    let opening = find_c(clean, '(', start).ok_or(Ni)?;
    close_paren(clean, opening).ok_or(Ni)
}

/// `_end(clean, pos, hi)`: end of the statement starting at `pos`; `None` when it isn't one this outline understands.
pub fn end(clean: &[char], pos: usize, hi: usize) -> R<Option<usize>> {
    let c = ch(clean, pos)?;
    if c == '{' {
        return Ok(close(clean, pos, '{', '}'));
    }
    if let Some(m) = re(r"(if|while|for|switch|do)\b").match_at(clean, pos) {
        let kind: String = group(clean, &m, 1).iter().collect();
        if kind == "do" {
            let body = skip(clean, pos + 2, hi)?;
            let stop = if body < hi { end(clean, body, hi)? } else { None };
            let stop = stop.filter(|&s| s != 0);
            let tail = match stop {
                Some(s) => re(r"\s*while\s*\(").match_at(clean, s),
                None => None,
            };
            let e = match &tail {
                Some(m) => close_paren(clean, m[1].unwrap() - 1),
                None => None,
            };
            let semi = match e {
                Some(x) if x != 0 => re(r"\s*;").match_at(clean, x),
                _ => None,
            };
            return Ok(semi.map(|m| m[1].unwrap()));
        }
        let opening = find_c(clean, '(', pos);
        let stop = match opening {
            Some(o) => close_paren(clean, o),
            None => None,
        };
        let Some(stop) = stop else { return Ok(None) };
        let body = skip(clean, stop, hi)?;
        let mut e = if body < hi { end(clean, body, hi)? } else { None };
        if e.is_some() && kind == "if" {
            let other = skip(clean, e.unwrap(), hi)?;
            if starts(r"else\b", slice_from(clean, other)) {
                let follow = skip(clean, other + 4, hi)?;
                e = if follow < hi { end(clean, follow, hi)? } else { None };
            }
        }
        return Ok(e);
    }
    if let Some(m) = re(r"(?:case\b[^:;{}?]*|default)\s*:(?!:)").match_at(clean, pos) {
        return Ok(Some(m[1].unwrap()));
    }
    if let Some(m) = re(&format!(r"(?:union|struct)\b(?:\s+{IDENT})?\s*\{{")).match_at(clean, pos) {
        let stop = close(clean, m[1].unwrap() - 1, '{', '}');
        let semi = match stop {
            Some(s) if s != 0 => re(r"[\w\s*,\[\]]*;").match_at(clean, s),
            _ => None,
        };
        return Ok(semi.map(|m| m[1].unwrap()));
    }
    if let Some(m) = re(&format!(r"(?!case\b|default\b)({IDENT})\s*:(?!:)")).match_at(clean, pos) {
        return Ok(Some(m[1].unwrap()));
    }
    let mut cursor = pos;
    while cursor < hi {
        let c = ch(clean, cursor)?;
        if c == '(' || c == '[' {
            let stop = close(clean, cursor, c, if c == '(' { ')' } else { ']' });
            match stop {
                Some(s) if s != 0 => cursor = s,
                _ => return Ok(None),
            }
        } else if c == ';' {
            return Ok(Some(cursor + 1));
        } else if c == '{' || c == '}' {
            return Ok(None);
        } else {
            cursor += 1;
        }
    }
    Ok(None)
}

/// `_items(clean, lo, hi)`: `(start, end)` of each statement between `lo` and `hi`, or `None` when one isn't understood.
pub fn items(clean: &[char], lo: usize, hi: usize) -> R<Option<Vec<Item>>> {
    let mut out = vec![];
    let mut pos = skip(clean, lo, hi)?;
    while pos < hi {
        match end(clean, pos, hi)? {
            Some(e) if e != 0 && e <= hi => {
                out.push((pos, e));
                pos = skip(clean, e, hi)?;
            }
            _ => return Ok(None),
        }
    }
    Ok(Some(out))
}

/// `_arms(clean, lo, hi, found)`: interiors of every braced then/else arm in `[lo, hi)`, nested ones too (`false`: `None`).
pub fn arms(clean: &[char], lo: usize, hi: usize, found: &mut Vec<Item>) -> R<bool> {
    let Some(list) = items(clean, lo, hi)? else { return Ok(false) };
    for (start, e) in list {
        let text = slice(clean, start, e);
        if text.first() == Some(&'{') {
            if !arms(clean, start + 1, e - 1, found)? {
                return Ok(false);
            }
        } else if starts(r"if\b", text) {
            if !branches(clean, start, e, found)? {
                return Ok(false);
            }
        } else if starts(r"(?:while|for|switch)\b", text) {
            let stop = head_end(clean, start)?;
            let body = skip(clean, stop, e)?;
            if ch(clean, body)? == '{' && !arms(clean, body + 1, e - 1, found)? {
                return Ok(false);
            }
        } else if starts(r"do\b", text) {
            let body = skip(clean, start + 2, e)?;
            let stop = end(clean, body, e)?;
            if ch(clean, body)? == '{' {
                let stop = stop.ok_or(Ni)?;
                if !arms(clean, body + 1, stop - 1, found)? {
                    return Ok(false);
                }
            }
        }
    }
    Ok(true)
}

/// `_branches(clean, start, end, found)`.
pub fn branches(clean: &[char], start: usize, e: usize, found: &mut Vec<Item>) -> R<bool> {
    let stop = head_end(clean, start)?;
    let then = skip(clean, stop, e)?;
    let then_end = end(clean, then, e)?.ok_or(Ni)?;
    let mut parts = vec![(then, then_end)];
    let other = skip(clean, then_end, e)?;
    if starts(r"else\b", slice_from(clean, other)) {
        let follow = skip(clean, other + 4, e)?;
        parts.push((follow, e));
    }
    for (first, last) in parts {
        if ch(clean, first)? == '{' {
            found.push((first + 1, last - 1));
            if !arms(clean, first + 1, last - 1, found)? {
                return Ok(false);
            }
        } else if starts(r"if\b", slice_from(clean, first)) {
            if !branches(clean, first, last, found)? {
                return Ok(false);
            }
        } else if !arms(clean, first, last, found)? {
            return Ok(false);
        }
    }
    Ok(true)
}

/// `arms(clean, lo, hi)` at the top: `None` when a statement was not understood.
fn arms_top(clean: &[char], lo: usize, hi: usize) -> R<Option<Vec<Item>>> {
    let mut found = vec![];
    Ok(if arms(clean, lo, hi, &mut found)? { Some(found) } else { None })
}

/// `_body(source, name)`: the view and the end of its body, or `None`.
pub fn body(source: &[char], name: &[char]) -> Option<(View, usize)> {
    let part = view(source, name)?;
    let e = close(&part.clean, part.opening, '{', '}').filter(|&e| e != 0)?;
    Some((part, e))
}

// --- arm_private_rename ------------------------------------------------------------------------------------------------

/// `_declarations(part)`: integer, pointer and float locals declared once, at the top of the body, never address-taken.
pub fn declarations(part: &View) -> Vec<Decl> {
    let clean = &part.clean;
    let body = part.body();
    let mut found = locals_for(part);
    let pointer = re(&format!(r"\b((?:struct\s+)?{IDENT}\s*\*+)\s*({IDENT})\s*;"));
    let float = re(&format!(r"\b(f32|f64|float|double)\s+({IDENT})\s*;"));
    for pattern in [pointer, float] {
        for m in finditer(&pattern, clean, part.opening + 1, part.end) {
            let d = Decl { start: m[0].unwrap(), end: m[1].unwrap(), type_span: (m[2].unwrap(), m[3].unwrap()), name_span: (m[4].unwrap(), m[5].unwrap()) };
            let prefix = rstrip(slice(clean, part.opening + 1, d.start));
            if let Some(&l) = prefix.last() {
                if !";{}".contains(l) {
                    continue;
                }
            }
            let n = esc(d.name(part));
            if re(&format!(r"(?&)\s*\(*\s*{n}\b")).search(body, 0).is_some() {
                continue;
            }
            if !re(&format!(r"\b{n}\b")).find_all(slice(clean, 0, part.opening)).is_empty() {
                continue;
            }
            found.push(d);
        }
    }
    let mut unique: Vec<Decl> = vec![];
    for d in found {
        let n = esc(d.name(part));
        let shadows = re(&format!(r"\b({IDENT})(?:\s+\**\s*|\s*\*+\s*){n}\s*(?=[;=,\[])")).find_all(body);
        let count = shadows
            .iter()
            .filter(|m| {
                let w: String = group(body, m, 1).iter().collect();
                !KEYWORDS.contains(&w.as_str())
            })
            .count();
        if count == 1 && !unique.iter().any(|u| u.name(part) == d.name(part)) {
            unique.push(d);
        }
    }
    unique
}

/// `_fresh(name, clean, taken, tag='a')`.
pub fn fresh(name: &[char], clean: &[char], taken: &mut BTreeSet<Text>, tag: &str) -> Text {
    let mut k = 1;
    loop {
        let mut candidate = name.to_vec();
        candidate.extend(t(&format!("_{tag}{k}")));
        if !taken.contains(&candidate) && re(&format!(r"\b{}\b", esc(&candidate))).search(clean, 0).is_none() {
            taken.insert(candidate.clone());
            return candidate;
        }
        k += 1;
    }
}

/// `re.sub(r'\s*(\*+)$', r' \1', text)` (one trailing run of stars gets one space before it).
fn star_space(text: &[char]) -> Text {
    let mut out = vec![];
    let mut at = 0;
    for m in re(r"\s*(\*+)$").find_all(text) {
        let (a, b) = (m[0].unwrap(), m[1].unwrap());
        out.extend_from_slice(&text[at..a]);
        out.push(' ');
        out.extend_from_slice(group(text, &m, 1));
        at = b;
    }
    out.extend_from_slice(&text[at..]);
    out
}

/// `_type_text(decl)`: the declared type as it is written before a name.
pub fn type_text(ty: &[char]) -> Text {
    let mut kind = star_space(strip(ty));
    if kind.last() != Some(&'*') {
        kind.push(' ');
    }
    kind
}

/// A declaration as the renames need it: its place in the source, its type and its name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dc {
    pub start: usize,
    pub end: usize,
    pub ty: Text,
    pub name: Text,
}

fn dc(part: &View, d: &Decl) -> Dc {
    Dc { start: d.start, end: d.end, ty: d.type_(part).to_vec(), name: d.name(part).to_vec() }
}

/// One entry of `_private_regions`: `variable -> (decl, regions, everything)`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Private {
    pub variable: Text,
    pub decl: Dc,
    pub regions: Vec<Item>,
    pub everything: bool,
}

pub type Found = Vec<Private>;

/// `_private_regions(source, name, only=None)`: `None` when there is nothing to say.
pub fn private_regions(source: &[char], name: &[char], only: Option<&BTreeSet<Text>>) -> R<Option<Found>> {
    let Some((part, e)) = body(source, name) else { return Ok(None) };
    if !permits_flow(&part, None) {
        // The outline still reports malformed bodies when liveness declines the rewrite.
        arms_top(&part.clean, part.opening + 1, e - 1)?;
        return Ok(None);
    }
    let decls = declarations(&part);
    let flow = analyze_checked(source, name, Some(&decls), false)?;
    let arm_list = arms_top(&part.clean, part.opening + 1, e - 1)?;
    let (Some(flow), Some(arm_list)) = (flow, arm_list) else { return Ok(None) };
    if arm_list.is_empty() {
        return Ok(None);
    }
    let reachable: BTreeSet<usize> = dominators(&flow).keys().copied().collect();
    let mut found: Found = vec![];
    for decl in &decls {
        let variable = decl.name(&part).to_vec();
        if let Some(o) = only {
            if !o.is_empty() && !o.contains(&variable) {
                continue;
            }
        }
        let mentions: Vec<usize> = refs(&part, decl).iter().map(|m| m.0).collect();
        if mentions.len() < 2 || !flow.names.contains(&variable) {
            continue;
        }
        let incoming = reaching(&flow, &variable, &reachable);
        let mut ok: Vec<Item> = vec![];
        for &(lo, hi) in &arm_list {
            if !mentions.iter().any(|&m| lo <= m && m < hi) {
                continue;
            }
            let inside: BTreeSet<usize> = reachable
                .iter()
                .copied()
                .filter(|&i| flow.nodes[i].defines.contains(&variable) && lo <= flow.nodes[i].start && flow.nodes[i].start < hi)
                .collect();
            if inside.is_empty() {
                continue;
            }
            let mut good = true;
            for &i in &reachable {
                let node = &flow.nodes[i];
                if !node.uses.contains(&variable) {
                    continue;
                }
                let inc = &incoming[&i];
                if lo <= node.start && node.start < hi {
                    good = !inc.is_empty() && inc.iter().all(|&d| d >= 0 && inside.contains(&(d as usize)));
                } else if inc.iter().any(|&d| d >= 0 && inside.contains(&(d as usize))) {
                    good = false;
                }
                if !good {
                    break;
                }
            }
            if good {
                ok.push((lo, hi));
            }
        }
        let minimal: Vec<Item> = ok.iter().copied().filter(|a| !ok.iter().any(|b| b != a && a.0 <= b.0 && b.1 <= a.1)).collect();
        let covered = mentions.iter().filter(|&&m| minimal.iter().any(|&(lo, hi)| lo <= m && m < hi)).count();
        if !minimal.is_empty() && (minimal.len() > 1 || covered < mentions.len()) {
            found.push(Private { variable, decl: dc(&part, decl), regions: minimal, everything: covered == mentions.len() });
        }
    }
    Ok(Some(found))
}

/// `_apply_rename(source, name, found)`.
pub fn apply_rename(source: &[char], name: &[char], found: &[Private]) -> R<Text> {
    let (part, _) = body(source, name).ok_or(Ni)?;
    let clean = &part.clean;
    let mut edits: Vec<Edit> = vec![];
    let mut taken: BTreeSet<Text> = BTreeSet::new();
    for p in found {
        for &(lo, hi) in &p.regions {
            let f = fresh(&p.variable, clean, &mut taken, "a");
            let word = re(&format!(r"(?<![\w.>]){}\b(?!\s*:(?!:))", esc(&p.variable)));
            for hit in word.find_all(slice(clean, lo, hi)) {
                edits.push((lo + hit[0].unwrap(), lo + hit[1].unwrap(), f.clone()));
            }
            let following = re(r"\s*").match_at(clean, lo).map(|m| m[1].unwrap()).ok_or(Ni)?;
            let indent: Text = vec![' '; following - line_start(clean, following)];
            let mut text = t("\n");
            text.extend(indent);
            text.extend(type_text(&p.decl.ty));
            text.extend(f.iter());
            text.push(';');
            edits.push((lo, lo, text));
        }
        if p.everything {
            let first = line_start(source, p.decl.start);
            let nl = find_char(source, '\n', p.decl.end);
            let stop = (nl + 1) as usize;
            let line = sl(source, first, stop);
            if strip(line) == strip(slice(source, p.decl.start, p.decl.end)) {
                edits.push((first, stop, vec![]));
            }
        }
    }
    Ok(apply(source, &edits, 0))
}

/// `rename_variants(source, name)`: one variant per arm (every local private to it renamed there), then all arms at once.
pub fn rename_variants(source: &[char], name: &[char]) -> R<Vec<(&'static str, Text)>> {
    let Some(found) = private_regions(source, name, None)? else { return Ok(vec![]) };
    if found.is_empty() {
        return Ok(vec![]);
    }
    let mut by_arm: Vec<(Item, Vec<usize>)> = vec![];
    for (index, p) in found.iter().enumerate() {
        for &region in &p.regions {
            match by_arm.iter_mut().find(|(r, _)| *r == region) {
                Some((_, v)) => v.push(index),
                None => by_arm.push((region, vec![index])),
            }
        }
    }
    let mut ordered: Vec<&(Item, Vec<usize>)> = by_arm.iter().collect();
    ordered.sort_by_key(|(r, _)| *r);
    let mut out: Vec<(&'static str, Text)> = vec![];
    for (region, vars) in ordered {
        let pick: Found = vars
            .iter()
            .map(|&i| Private { variable: found[i].variable.clone(), decl: found[i].decl.clone(), regions: vec![*region], everything: false })
            .collect();
        out.push((RENAME_FAMILY, apply_rename(source, name, &pick)?));
        if out.len() >= LIMIT {
            break;
        }
    }
    if by_arm.len() > 1 {
        out.push((RENAME_FAMILY, apply_rename(source, name, &found)?));
    }
    Ok(out.into_iter().filter(|(_, text)| text.as_slice() != source).collect())
}

// --- phase_union_unshare -----------------------------------------------------------------------------------------------

/// `union_variants(source, name)`: a local `union { T *a; U b; } u;` whose uses are all `u.a` / `u.b`, as one local per member.
pub fn union_variants(source: &[char], name: &[char]) -> R<Vec<(&'static str, Text)>> {
    let Some((part, e)) = body(source, name) else { return Ok(vec![]) };
    let clean = &part.clean;
    let mut out = vec![];
    let pattern = rx(&[&t(&format!(r"^([ \t]*)union\s*\{{([^{{}}]*)\}}\s*({IDENT})\s*;[ \t]*\n"))], crate::pyre::MULTILINE);
    for union in pattern.find_all(slice(clean, 0, e)) {
        let (ustart, uend) = (union[0].unwrap(), union[1].unwrap());
        if ustart < part.opening {
            continue;
        }
        let variable = group(clean, &union, 3).to_vec();
        let member_text = group(clean, &union, 2);
        let mut members: Vec<(Text, Text)> = vec![];
        for m in re(&format!(r"([^;{{}}]*?)\b({IDENT})\s*;")).find_all(member_text) {
            members.push((star_space(strip(group(member_text, &m, 1))), group(member_text, &m, 2).to_vec()));
        }
        let rest = slice(clean, uend, e);
        let vword = re(&format!(r"\b{}\b", esc(&variable)));
        if members.is_empty() || vword.search(rest, 0).is_none() {
            continue;
        }
        let dotted = re(r"\s*\.\s*\w+");
        if vword.find_all(rest).iter().any(|m| dotted.match_at(slice_from(rest, m[1].unwrap()), 0).is_none()) {
            continue;
        }
        let indent = group(clean, &union, 1);
        let mut declarations: Text = vec![];
        for (kind, member) in &members {
            declarations.extend(indent);
            declarations.extend(kind);
            if kind.last() != Some(&'*') {
                declarations.push(' ');
            }
            declarations.extend(&variable);
            declarations.push('_');
            declarations.extend(member);
            declarations.extend(t(";\n"));
        }
        let mut text = slice(source, 0, ustart).to_vec();
        text.extend(declarations);
        text.extend_from_slice(slice_from(source, uend));
        let names = members.iter().map(|(_, m)| esc(m)).collect::<Vec<_>>().join("|");
        let sub = re(&format!(r"\b{}\s*\.\s*({names})\b", esc(&variable)));
        let mut done = vec![];
        let mut at = 0;
        for m in sub.find_all(&text) {
            done.extend_from_slice(&text[at..m[0].unwrap()]);
            done.extend(&variable);
            done.push('_');
            done.extend_from_slice(group(&text, &m, 1));
            at = m[1].unwrap();
        }
        done.extend_from_slice(&text[at..]);
        out.push((UNION_FAMILY, done));
    }
    Ok(out)
}

// --- join_tail_arm_split -----------------------------------------------------------------------------------------------

/// A `(lo, hi, items)` block of the function.
pub type Block = (usize, usize, Vec<Item>);

/// `_blocks(clean, lo, hi, found)`: the function body and every braced block inside it (`false`: `None`).
pub fn blocks_into(clean: &[char], lo: usize, hi: usize, found: &mut Vec<Block>) -> R<bool> {
    let Some(list) = items(clean, lo, hi)? else { return Ok(false) };
    found.push((lo, hi, list.clone()));
    for (start, e) in list {
        for (a, b) in sub_blocks(clean, start, e)? {
            if !blocks_into(clean, a + 1, b - 1, found)? {
                return Ok(false);
            }
        }
    }
    Ok(true)
}

/// `_blocks(clean, lo, hi)`.
pub fn blocks(clean: &[char], lo: usize, hi: usize) -> R<Option<Vec<Block>>> {
    let mut found = vec![];
    Ok(if blocks_into(clean, lo, hi, &mut found)? { Some(found) } else { None })
}

/// `_sub_blocks(clean, start, end)`: the braced blocks directly below one statement.
pub fn sub_blocks(clean: &[char], start: usize, e: usize) -> R<Vec<Item>> {
    let text = slice(clean, start, e);
    if text.first() == Some(&'{') {
        return Ok(vec![(start, e)]);
    }
    let mut found = vec![];
    if starts(r"if\b", text) {
        let stop = head_end(clean, start)?;
        let then = skip(clean, stop, e)?;
        let then_end = end(clean, then, e)?.ok_or(Ni)?;
        let mut pieces = vec![(then, then_end)];
        let other = skip(clean, then_end, e)?;
        if starts(r"else\b", slice_from(clean, other)) {
            pieces.push((skip(clean, other + 4, e)?, e));
        }
        for (first, last) in pieces {
            if ch(clean, first)? == '{' {
                found.push((first, last));
            } else if starts(r"if\b", slice_from(clean, first)) {
                found.extend(sub_blocks(clean, first, last)?);
            }
        }
    } else if starts(r"(?:while|for|switch)\b", text) {
        let stop = head_end(clean, start)?;
        let body = skip(clean, stop, e)?;
        if ch(clean, body)? == '{' {
            found.push((body, e));
        }
    } else if starts(r"do\b", text) {
        let body = skip(clean, start + 2, e)?;
        if ch(clean, body)? == '{' {
            // a missing end is `None - 1` for every caller
            found.push((body, end(clean, body, e)?.ok_or(Ni)?));
        }
    }
    Ok(found)
}

/// `_plain(clean, start, end)`: one simple assignment-like statement.
pub fn plain(clean: &[char], start: usize, e: usize) -> bool {
    let text = slice(clean, start, e);
    text.last() == Some(&';')
        && text.first() != Some(&';')
        && !text.contains(&'{')
        && re(&format!(r"\b(?!sizeof\b){IDENT}\s*\(|\+\+|--")).search(text, 0).is_none()
        && !starts(&format!(r"(?:{KEYWORD_ALTERNATION})\b"), text)
        && !starts(&format!(r"{IDENT}\s*:(?!:)"), text)
}

/// `_label(clean, start, end)`: the label name when the statement is a label.
pub fn label(clean: &[char], start: usize, e: usize) -> Option<Text> {
    let text = slice(clean, start, e);
    full(&format!(r"(?!case\b|default\b)({IDENT})\s*:"), 0, text).map(|m| group(text, &m, 1).to_vec())
}

fn jump_start(text: &[char]) -> bool {
    starts(r"(?:goto|return|break|continue)\b", text)
}

/// `_falls_out(clean, lo, hi)`.
pub fn falls_out(clean: &[char], lo: usize, hi: usize) -> R<bool> {
    Ok(match items(clean, lo, hi)? {
        None => false,
        Some(list) => match list.last() {
            Some(&(a, b)) => !jump_start(slice(clean, a, b)),
            None => true,
        },
    })
}

/// A `goto L;` of the function: absolute `(start, end)` and its text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Goto {
    pub start: usize,
    pub end: usize,
    pub text: Text,
}

/// `_gotos(clean, part, label)`.
pub fn gotos(clean: &[char], part: &View, lab: &[char]) -> Vec<Goto> {
    let region = slice_from(clean, part.opening);
    re(&format!(r"\bgoto\s+{}\s*;", esc(lab)))
        .find_all(region)
        .into_iter()
        .map(|m| Goto { start: part.opening + m[0].unwrap(), end: part.opening + m[1].unwrap(), text: slice(region, m[0].unwrap(), m[1].unwrap()).to_vec() })
        .collect()
}

/// `_cut(source, start, stop)`: the edit removing a statement, with its line when it has the line to itself.
pub fn cut(source: &[char], start: usize, stop: usize) -> Edit {
    let first = line_start(source, start);
    let last = find_char(source, '\n', stop);
    if strip(sl(source, first, start)).is_empty() && last >= 0 && strip(sl(source, stop, last as usize)).is_empty() {
        return (first, last as usize + 1, vec![]);
    }
    (start, stop, vec![])
}

/// `_append(source, clean, lo, hi, text)`: the edit adding a statement at the end of the block between `lo` and `hi`.
pub fn append(source: &[char], clean: &[char], lo: usize, hi: usize, text: &[char]) -> R<Edit> {
    let list = items(clean, lo, hi)?.filter(|l| !l.is_empty());
    let at = match &list {
        Some(l) => l.last().unwrap().0,
        None => lo,
    };
    let line = line_start(source, at);
    let indent: Text = if list.is_some() { indent_at(source, line) } else { t("  ") };
    let close_line = line_start(source, hi);
    let mut out = vec![];
    if strip(sl(source, close_line, hi)).is_empty() {
        out.extend(&indent);
        out.extend_from_slice(text);
        out.push('\n');
        return Ok((close_line, close_line, out));
    }
    out.push('\n');
    out.extend(&indent);
    out.extend_from_slice(text);
    out.push('\n');
    Ok((hi, hi, out))
}

/// The `do { X } while (0);` or bare `{ X }` wrapper of a statement: the span of its braces.
fn wrapper_span(text: &[char]) -> Option<(usize, usize)> {
    if let Some(m) = full(r"do\s*(\{.*\})\s*while\s*\(\s*0\s*\)\s*;", DOTALL, text) {
        return Some((m[2].unwrap(), m[3].unwrap()));
    }
    full(r"(\{.*\})", DOTALL, text).map(|m| (m[2].unwrap(), m[3].unwrap()))
}

/// `_unwrap_arms(source, name, mark)`: the one-shot wrappers dropped inside every arm that declares a local named like `mark`.
pub fn unwrap_arms(source: &[char], name: &[char], mark: &str) -> R<Text> {
    let Some((part, e)) = body(source, name) else { return Ok(source.to_vec()) };
    let clean = &part.clean;
    let Some(all) = blocks(clean, part.opening + 1, e - 1)? else { return Ok(source.to_vec()) };
    if all.is_empty() {
        return Ok(source.to_vec());
    }
    let mut edits: Vec<Edit> = vec![];

    fn walk(clean: &[char], source: &[char], lo: usize, hi: usize, edits: &mut Vec<Edit>) -> R<()> {
        for (start, stop) in items(clean, lo, hi)?.unwrap_or_default() {
            let text = slice(clean, start, stop);
            if let Some((ws, we)) = wrapper_span(text) {
                let opening = start + ws;
                let inner = items(clean, opening + 1, start + we - 1)?;
                if let Some(inner) = inner {
                    let bad = inner.iter().any(|&(a, b)| {
                        label(clean, a, b).is_some()
                            || starts(r"(?:break|continue|case|default|return)\b", slice(clean, a, b))
                            || starts(&format!(r"(?:[su]\d+|int|void|f32|{IDENT})\s+\**\s*{IDENT}\s*;"), slice(clean, a, b))
                    });
                    if !bad {
                        edits.push((start, stop, strip(slice(source, opening + 1, start + we - 1)).to_vec()));
                        continue;
                    }
                }
            }
            for (a, b) in sub_blocks(clean, start, stop)? {
                walk(clean, source, a + 1, b - 1, edits)?;
            }
        }
        Ok(())
    }

    let pattern = format!(r"[\w ]+\*?\s*{mark}\d*;");
    for (lo, hi, list) in all.iter().skip(1) {
        if let Some(&(a, b)) = list.first() {
            if starts(&pattern, slice(clean, a, b)) {
                walk(clean, source, *lo, *hi, &mut edits)?;
            }
        }
    }
    Ok(apply(source, &edits, 3))
}

/// `tail_variants(source, name)`.
pub fn tail_variants(source: &[char], name: &[char]) -> R<Vec<(&'static str, Text)>> {
    let Some((part, e)) = body(source, name) else { return Ok(vec![]) };
    let clean = &part.clean;
    let Some(all) = blocks(clean, part.opening + 1, e - 1)? else { return Ok(vec![]) };
    let mut out: Vec<(&'static str, Text)> = vec![];
    for (_lo, hi, list) in &all {
        for k in 0..list.len().saturating_sub(1) {
            let (first, second) = (list[k], list[k + 1]);
            if !plain(clean, second.0, second.1) {
                continue;
            }
            let tail = slice(source, second.0, second.1).to_vec();
            let names: BTreeSet<Text> = re(IDENT).find_all(slice(clean, second.0, second.1)).iter().map(|m| slice(clean, second.0, second.1)[m[0].unwrap()..m[1].unwrap()].to_vec()).collect();
            let mut edits: Option<Vec<Edit>> = None;
            if starts(r"if\b", slice(clean, first.0, first.1)) {
                let arm_blocks = sub_blocks(clean, first.0, first.1)?;
                let stop = head_end(clean, first.0)?;
                let then = skip(clean, stop, first.1)?;
                let after_then = end(clean, then, first.1)?.unwrap_or(0);
                let has_else = re(r"\belse\b").search(slice(clean, after_then, first.1), 0).is_some();
                if arm_blocks.len() != 2 || !has_else {
                    continue;
                }
                let mut any = false;
                for &(a, b) in &arm_blocks {
                    if falls_out(clean, a + 1, b - 1)? {
                        any = true;
                        break;
                    }
                }
                if !any {
                    continue;
                }
                let mut list_edits = vec![cut(source, second.0, second.1)];
                for &(a, b) in &arm_blocks {
                    if falls_out(clean, a + 1, b - 1)? {
                        list_edits.push(append(source, clean, a + 1, b - 1, &tail)?);
                    }
                }
                edits = Some(list_edits);
            } else if let Some(lab) = label(clean, first.0, first.1) {
                let jumps = gotos(clean, &part, &lab);
                if jumps.is_empty() {
                    continue;
                }
                let after = skip(clean, second.1, *hi)?;
                let mut marker = t("\n");
                marker.extend(&lab);
                marker.push(':');
                if after >= *hi {
                    marker.extend(t(" ;"));
                }
                let mut list_edits: Vec<Edit> = vec![(first.0, second.0, vec![]), (second.1, second.1, marker)];
                for jump in &jumps {
                    let before = rstrip(slice(clean, 0, jump.start));
                    let tail_end = before.last();
                    if tail_end.is_none() || "{};:".contains(*tail_end.unwrap()) {
                        let mut r = tail.clone();
                        r.push(' ');
                        list_edits.push((jump.start, jump.start, r));
                    } else {
                        let mut r = t("{ ");
                        r.extend(&tail);
                        r.push(' ');
                        r.extend(&jump.text);
                        r.extend(t(" }"));
                        list_edits.push((jump.start, jump.end, r));
                    }
                }
                edits = Some(list_edits);
            }
            let Some(edits) = edits else { continue };
            if edits.is_empty() {
                continue;
            }
            let text = apply(source, &edits, 0);
            if text.as_slice() == source {
                continue;
            }
            let found = private_regions(&text, name, Some(&names))?;
            let combined = match found {
                Some(f) if !f.is_empty() => Some(apply_rename(&text, name, &f)?),
                _ => None,
            };
            if let Some(combined) = combined {
                if !combined.is_empty() && combined != text {
                    out.push((TAIL_FAMILY, combined.clone()));
                    let bare = unwrap_arms(&combined, name, r"\w+_a")?;
                    if bare != combined {
                        out.push((TAIL_FAMILY, bare));
                    }
                }
            }
        }
    }
    out.truncate(LIMIT);
    Ok(out)
}

// --- goto_body_copy ----------------------------------------------------------------------------------------------------

/// `copy_variants(source, name)`: `if (c) { goto L; }` then siblings holding `L:` in an arm: the arm's body copied there.
pub fn copy_variants(source: &[char], name: &[char]) -> R<Vec<(&'static str, Text)>> {
    let Some((part, e)) = body(source, name) else { return Ok(vec![]) };
    let clean = &part.clean;
    let Some(all) = blocks(clean, part.opening + 1, e - 1)? else { return Ok(vec![]) };
    let mut out: Vec<(&'static str, Text)> = vec![];
    for (_lo, _hi, list) in &all {
        for (k, &(start, stop)) in list.iter().enumerate() {
            let cs_ = slice(clean, start, stop);
            let Some(jump) = full(&format!(r"if\s*\([^;{{}}]*\)\s*\{{\s*goto\s+({IDENT})\s*;\s*\}}"), 0, cs_) else { continue };
            let lab = group(cs_, &jump, 1).to_vec();
            for j in k + 1..list.len() {
                let mut target: Option<(usize, usize, Vec<Item>)> = None;
                if starts(r"if\b", slice(clean, list[j].0, list[j].1)) {
                    for (a, b) in sub_blocks(clean, list[j].0, list[j].1)? {
                        let inner = items(clean, a + 1, b - 1)?;
                        if let Some(inner) = inner {
                            if inner.iter().any(|&(x, y)| label(clean, x, y).as_deref() == Some(lab.as_slice())) {
                                target = Some((a, b, inner));
                                break;
                            }
                        }
                    }
                }
                let Some((a, b, inner)) = target else { continue };
                let labels: Vec<Item> = inner.iter().copied().filter(|&(x, y)| label(clean, x, y).is_some()).collect();
                let blocked = labels.iter().any(|&(x, y)| {
                    let l = label(clean, x, y).unwrap();
                    re(&format!(r"\bgoto\s+{}\b", esc(&l))).search(slice(clean, a, b), 0).is_some()
                });
                if gotos(clean, &part, &lab).len() != 1 || blocked {
                    break;
                }
                let first = *labels.iter().find(|&&(x, y)| label(clean, x, y).as_deref() == Some(lab.as_slice())).ok_or(Ni)?;
                let mut body_text: Text = vec![];
                let mut cursor = a + 1;
                for &(x, y) in &labels {
                    body_text.extend_from_slice(slice(source, cursor, x));
                    cursor = y;
                }
                body_text.extend_from_slice(slice(source, cursor, b - 1));
                let opening = find_c(clean, '{', start).ok_or(Ni)?;
                let mut replaced = slice(source, 0, opening).to_vec();
                replaced.push('{');
                replaced.extend(body_text);
                replaced.push('}');
                replaced.extend_from_slice(slice_from(source, stop));
                let shift = replaced.len() as isize - source.len() as isize;
                let inner_start = (list[k + 1].0 as isize + shift) as usize;
                let inner_stop = (list[j].1 as isize + shift) as usize;
                let mut text = slice(&replaced, 0, inner_start).to_vec();
                text.extend(t("else {\n"));
                text.extend_from_slice(slice(&replaced, inner_start, inner_stop));
                text.extend(t("\n}"));
                text.extend_from_slice(slice_from(&replaced, inner_stop));
                let needle = slice(source, first.0, first.1);
                let found_at: isize = if needle.is_empty() {
                    inner_start as isize
                } else {
                    (inner_start..text.len()).find(|&i| text[i..].starts_with(needle)).map(|i| i as isize).unwrap_or(-1)
                };
                if found_at < 0 {
                    // Python's `text[:-1] + text[-1 + n:]`
                    let l = text.len() as isize;
                    let mut kept = text[..(l - 1).max(0) as usize].to_vec();
                    let from = (l - 1 + (first.1 - first.0) as isize).clamp(0, l) as usize;
                    kept.extend_from_slice(&text[from..]);
                    text = kept;
                } else {
                    let at = found_at as usize;
                    let mut kept = text[..at].to_vec();
                    kept.extend_from_slice(slice_from(&text, at + (first.1 - first.0)));
                    text = kept;
                }
                out.push((COPY_FAMILY, text));
                break;
            }
            if out.len() >= LIMIT {
                return Ok(out);
            }
        }
    }
    Ok(out)
}

// --- goto_chain_tail_split ---------------------------------------------------------------------------------------------

/// `_copyable(clean, start, end)`: a statement that may be written twice.
pub fn copyable(clean: &[char], start: usize, e: usize) -> bool {
    let text = slice(clean, start, e);
    text.last() == Some(&';')
        && !text.contains(&'{')
        && label(clean, start, e).is_none()
        && !starts(r"(?:goto|return|break|continue|case|default|typedef|struct|union)\b", text)
        && !starts(&format!(r"(?:[su]\d+|int|void|f32|f64|char|short|long|unsigned|{IDENT})\s+\**\s*{IDENT}\s*(?:=|;)"), text)
}

/// `_chain_parts(...)`: the parts of two neighbouring ifs joined by a goto.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Chain {
    pub jump: Item,
    pub label: Text,
    pub before: Vec<Item>,
    pub tail: Vec<Item>,
    pub wrapper: Option<Item>,
    pub mark: Item,
}

/// `_chain_parts(clean, part, first, second)`.
pub fn chain_parts(clean: &[char], part: &View, first: Item, second: Item) -> R<Option<Chain>> {
    if !(starts(r"if\b", slice(clean, first.0, first.1)) && starts(r"if\b", slice(clean, second.0, second.1))) {
        return Ok(None);
    }
    let stop = head_end(clean, first.0)?;
    let then = skip(clean, stop, first.1)?;
    let then_end = end(clean, then, first.1)?;
    if ch(clean, then)? != '{' || then_end != Some(first.1) {
        return Ok(None);
    }
    let then_end = then_end.unwrap();
    let arm = items(clean, then + 1, then_end - 1)?;
    let last_arm = arm.as_ref().and_then(|a| a.last().copied());
    let jump = match last_arm {
        Some((a, b)) => {
            let text = slice(clean, a, b);
            full(&format!(r"goto\s+({IDENT})\s*;"), 0, text).map(|m| group(text, &m, 1).to_vec())
        }
        None => None,
    };
    let Some(lab) = jump else { return Ok(None) };
    if gotos(clean, part, &lab).len() != 1 {
        return Ok(None);
    }
    let last_arm = last_arm.unwrap();
    let stop2 = head_end(clean, second.0)?;
    let then2 = skip(clean, stop2, second.1)?;
    let then2_end = end(clean, then2, second.1)?;
    if ch(clean, then2)? != '{' {
        return Ok(None);
    }
    let then2_end = then2_end.ok_or(Ni)?;
    let Some(body_items) = items(clean, then2 + 1, then2_end - 1)? else { return Ok(None) };
    if body_items.is_empty() {
        return Ok(None);
    }
    for (k, &(a, b)) in body_items.iter().enumerate() {
        if label(clean, a, b).as_deref() == Some(lab.as_slice()) {
            return Ok(Some(Chain {
                jump: last_arm,
                label: lab,
                before: body_items[..k].to_vec(),
                tail: body_items[k + 1..].to_vec(),
                wrapper: None,
                mark: (a, b),
            }));
        }
    }
    let last = *body_items.last().unwrap();
    let text = slice(clean, last.0, last.1);
    let Some((ws, we)) = wrapper_span(text) else { return Ok(None) };
    let inner_open = last.0 + ws;
    let inner = items(clean, inner_open + 1, last.0 + we - 1)?;
    for (k, &(a, b)) in inner.clone().unwrap_or_default().iter().enumerate() {
        if label(clean, a, b).as_deref() == Some(lab.as_slice()) {
            let inner = inner.unwrap();
            return Ok(Some(Chain {
                jump: last_arm,
                label: lab,
                before: inner[..k].to_vec(),
                tail: inner[k + 1..].to_vec(),
                wrapper: Some(last),
                mark: (a, b),
            }));
        }
    }
    Ok(None)
}

/// `chain_variants(source, name)`.
pub fn chain_variants(source: &[char], name: &[char]) -> R<Vec<(&'static str, Text)>> {
    let Some((part, e)) = body(source, name) else { return Ok(vec![]) };
    let clean = &part.clean;
    let Some(all) = blocks(clean, part.opening + 1, e - 1)? else { return Ok(vec![]) };
    let mut out: Vec<(&'static str, Text)> = vec![];
    for (_lo, _hi, list) in &all {
        for k in 0..list.len().saturating_sub(1) {
            let (first, second) = (list[k], list[k + 1]);
            let Some(found) = chain_parts(clean, &part, first, second)? else { continue };
            if !strip(slice(clean, first.1, second.0)).is_empty() {
                continue;
            }
            let Chain { jump, before, tail, wrapper, mark, .. } = found;
            if tail.is_empty() || !tail.iter().all(|&(a, b)| copyable(clean, a, b)) {
                continue;
            }
            let unwrapped = if wrapper.is_some() && !before.iter().all(|&(a, b)| copyable(clean, a, b)) { false } else { wrapper.is_some() };
            let line = line_start(source, jump.0);
            let indent = indent_at(source, line);
            let mut sep = t("\n");
            sep.extend(&indent);
            let copy: Text = tail
                .iter()
                .map(|&(a, b)| slice(source, a, b).to_vec())
                .collect::<Vec<_>>()
                .join(sep.as_slice());
            let base: Vec<Edit> = vec![(jump.0, jump.1, copy), (first.1, second.0, t(" else "))];
            let mut first_shape = base.clone();
            first_shape.push(cut(source, mark.0, mark.1));
            let mut shapes = vec![first_shape];
            if unwrapped {
                let mut sep2 = t("\n");
                sep2.extend(&indent);
                let inner: Text = before
                    .iter()
                    .chain(tail.iter())
                    .map(|&(a, b)| slice(source, a, b).to_vec())
                    .collect::<Vec<_>>()
                    .join(sep2.as_slice());
                let w = wrapper.unwrap();
                let mut shape = base.clone();
                shape.push((w.0, w.1, inner));
                shapes.push(shape);
            }
            for edits in shapes {
                let text = apply(source, &edits, 0);
                if text.as_slice() == source {
                    continue;
                }
                let span = (first.0 as isize, second.1 as isize + text.len() as isize - source.len() as isize);
                out.push((CHAIN_FAMILY, text.clone()));
                let found = private_regions(&text, name, None)?.unwrap_or_default();
                let mut inside: Found = vec![];
                for p in &found {
                    let kept: Vec<Item> = p.regions.iter().copied().filter(|r| span.0 <= r.0 as isize && r.1 as isize <= span.1).collect();
                    if !kept.is_empty() {
                        inside.push(Private { variable: p.variable.clone(), decl: p.decl.clone(), regions: kept, everything: false });
                    }
                }
                if inside.is_empty() {
                    continue;
                }
                let mut picks: Vec<Found> = vec![inside.clone()];
                if inside.len() > 1 {
                    for skip_index in 0..inside.len() {
                        picks.push(inside.iter().enumerate().filter(|(i, _)| *i != skip_index).map(|(_, p)| p.clone()).collect());
                    }
                }
                for pick in picks {
                    let renamed = apply_rename(&text, name, &pick)?;
                    if renamed != text {
                        out.push((CHAIN_FAMILY, renamed));
                    }
                }
            }
        }
    }
    out.truncate(LIMIT * 2);
    Ok(out)
}

// --- goto_run_copy -----------------------------------------------------------------------------------------------------

fn run_label_regex() -> Regex {
    re(&format!(r"(?:^|[;{{}}])\s*(?!case\b|default\b)({IDENT})\s*:(?!:)"))
}

fn run_bound(text: &[char]) -> bool {
    re(r"\b(?:break|continue|case|default)\b").search(text, 0).is_some()
}

fn declaration_like(text: &[char]) -> bool {
    re(&format!(
        r"(?!(?:return|goto|else|do)\b)(?:const\s+|volatile\s+|unsigned\s+|signed\s+)*{IDENT}\b(?:\s+{IDENT}\b)?\s*\**\s*\b{IDENT}\b\s*(?:=|;|\[)"
    ))
    .match_at(text, 0)
    .is_some()
}

/// `web_split(source, name, extra=(), only=None)` with the defaults the module uses: `(text, names)` or `None`.
pub fn web_split(source: &[char], name: &[char]) -> R<Option<(Text, Vec<Text>)>> {
    web_split_with(source, name, &[], None)
}

/// `web_split(source, name, *, extra=(), only=None)`: `extra` declarations are appended to the local ones and `only`
/// keeps the declarations of that name.
pub fn web_split_with(source: &[char], name: &[char], extra: &[Decl], only: Option<&[char]>) -> R<Option<(Text, Vec<Text>)>> {
    let Some((part, _)) = body(source, name) else { return Ok(None) };
    if !permits_flow(&part, None) {
        return Ok(None);
    }
    let clean = &part.clean;
    let mut decls = declarations(&part);
    decls.extend_from_slice(extra);
    if let Some(only) = only {
        decls.retain(|d| d.name(&part) == only);
    }
    let Some(flow) = analyze_checked(source, name, Some(&decls), false)? else { return Ok(None) };
    let reachable: BTreeSet<usize> = dominators(&flow).keys().copied().collect();
    let mut edits: Vec<Edit> = vec![];
    let mut taken: BTreeSet<Text> = BTreeSet::new();
    let mut split: Vec<Text> = vec![];
    for decl in &decls {
        let variable = decl.name(&part).to_vec();
        if !flow.names.contains(&variable) {
            continue;
        }
        let defs: Vec<usize> = reachable
            .iter()
            .copied()
            .filter(|&i| flow.nodes[i].defines.contains(&variable) && !(flow.nodes[i].start <= decl.start && decl.start < flow.nodes[i].end))
            .collect();
        if defs.len() < 2 {
            continue;
        }
        let pattern = format!(r"\s*{}\s*=(?!=)[^;]*;\s*", esc(&variable));
        if defs.iter().any(|&i| {
            let n = &flow.nodes[i];
            n.uses.contains(&variable) || full(&pattern, 0, slice(clean, n.start, n.end)).is_none()
        }) {
            continue;
        }
        let incoming = reaching(&flow, &variable, &reachable);
        let mut parent: BTreeMap<usize, usize> = defs.iter().map(|&i| (i, i)).collect();
        fn root(parent: &mut BTreeMap<usize, usize>, mut i: usize) -> usize {
            while parent[&i] != i {
                let up = parent[&parent[&i]];
                parent.insert(i, up);
                i = parent[&i];
            }
            i
        }
        let mut unknown = false;
        for &i in &reachable {
            let node = &flow.nodes[i];
            if !node.uses.contains(&variable) {
                continue;
            }
            let inc = &incoming[&i];
            if inc.is_empty() || inc.contains(&-1) {
                unknown = true;
                break;
            }
            if inc.iter().any(|&d| !parent.contains_key(&(d as usize))) {
                unknown = true;
                break;
            }
            let first = *inc.iter().next().unwrap() as usize;
            for &d in inc {
                let rd = root(&mut parent, d as usize);
                let rf = root(&mut parent, first);
                parent.insert(rd, rf);
            }
        }
        if unknown {
            continue;
        }
        let mut webs: Vec<(usize, Vec<usize>)> = vec![];
        for &i in &defs {
            let r = root(&mut parent, i);
            match webs.iter_mut().find(|(k, _)| *k == r) {
                Some((_, v)) => v.push(i),
                None => webs.push((r, vec![i])),
            }
        }
        if webs.len() < 2 {
            continue;
        }
        let mut ordered: Vec<Vec<usize>> = webs.into_iter().map(|(_, v)| v).collect();
        ordered.sort_by_key(|members| members.iter().map(|&m| flow.nodes[m].start).min().unwrap());
        let mut web_of: BTreeMap<usize, usize> = BTreeMap::new();
        for (k, members) in ordered.iter().enumerate() {
            for &m in members {
                web_of.insert(m, k);
            }
        }
        let mentions = refs(&part, decl);
        let mut rename: BTreeMap<usize, usize> = BTreeMap::new();
        let mut ok = true;
        for hit in &mentions {
            let owner: Vec<usize> = reachable
                .iter()
                .copied()
                .filter(|&i| {
                    let n = &flow.nodes[i];
                    n.start <= hit.0 && hit.0 < n.end && (n.uses.contains(&variable) || web_of.contains_key(&i))
                })
                .collect();
            if owner.len() != 1 {
                ok = false;
                break;
            }
            let i = owner[0];
            let k = match web_of.get(&i) {
                Some(&k) => k,
                None => {
                    let low = *incoming[&i].iter().next().ok_or(Ni)?;
                    let r = root(&mut parent, low as usize);
                    *web_of.get(&r).ok_or(Ni)?
                }
            };
            rename.insert(hit.0, k);
        }
        if !ok {
            continue;
        }
        let mut fresh_names: BTreeMap<usize, Text> = BTreeMap::new();
        for k in 1..ordered.len() {
            fresh_names.insert(k, fresh(&variable, clean, &mut taken, "w"));
        }
        for hit in &mentions {
            let k = rename[&hit.0];
            if k != 0 {
                edits.push((hit.0, hit.1, fresh_names[&k].clone()));
            }
        }
        let line = line_start(clean, decl.start);
        let indent = indent_at(source, line);
        let mut inserted: Text = vec![];
        for f in fresh_names.values() {
            inserted.push('\n');
            inserted.extend(&indent);
            inserted.extend(type_text(decl.type_(&part)));
            inserted.extend(f);
            inserted.push(';');
        }
        edits.push((decl.end, decl.end, inserted));
        split.push(variable);
    }
    if edits.is_empty() {
        return Ok(None);
    }
    Ok(Some((apply(source, &edits, 0), split)))
}

/// `_run_label_copies(source, name, label=None)`: `(label, text, the run copied)` for each top-level label whose run is
/// copied in place of its gotos.
pub fn run_label_copies(source: &[char], name: &[char], only_label: Option<&[char]>) -> R<Vec<(Text, Text, Text)>> {
    let Some((part, e)) = body(source, name) else { return Ok(vec![]) };
    let clean = &part.clean;
    let list = match items(clean, part.opening + 1, e - 1)? {
        Some(l) if !l.is_empty() => l,
        _ => return Ok(vec![]),
    };
    let mut out = vec![];
    for (k, item) in list.iter().enumerate() {
        let Some(found) = label(clean, item.0, item.1) else { continue };
        if let Some(l) = only_label {
            if !l.is_empty() && found.as_slice() != l {
                continue;
            }
        }
        let mut run: Vec<Item> = vec![];
        let mut j = k + 1;
        let mut terminated = false;
        while j < list.len() {
            let text = slice(clean, list[j].0, list[j].1);
            if label(clean, list[j].0, list[j].1).is_some() {
                break;
            }
            run.push(list[j]);
            j += 1;
            if starts(r"(?:return\b|goto\b)", text) {
                terminated = true;
                break;
            }
        }
        let landing = if j < list.len() && !terminated { label(clean, list[j].0, list[j].1) } else { None };
        if run.is_empty() || !(terminated || landing.is_some()) || run.len() > RUN_LIMIT_ITEMS {
            continue;
        }
        let run_text = slice(source, run[0].0, run.last().unwrap().1).to_vec();
        let run_clean = slice(clean, run[0].0, run.last().unwrap().1).to_vec();
        if run_label_regex().search(&run_clean, 0).is_some() || run_bound(&run_clean) || run.iter().any(|&(a, b)| declaration_like(slice(clean, a, b))) {
            continue;
        }
        let jumps = gotos(clean, &part, &found);
        let falls_in = k > 0 && !starts(r"(?:return\b|goto\b)", slice(clean, list[k - 1].0, list[k - 1].1)) && label(clean, list[k - 1].0, list[k - 1].1).is_none();
        let (inside, outside): (Vec<&Goto>, Vec<&Goto>) = jumps.iter().partition(|m| run[0].0 <= m.start && m.start < run.last().unwrap().1);
        let _ = inside;
        if outside.len() + (falls_in as usize) < 2 || outside.is_empty() {
            continue;
        }
        let mut edits: Vec<Edit> = vec![];
        for jump in &outside {
            let (at, stop) = (jump.start, jump.end);
            let line = line_start(source, at);
            let indent = indent_at(source, line);
            let first_line = line_start(source, run[0].0);
            let was = indent_at(source, first_line);
            let stripped = strip(&run_text);
            let rows: Vec<&[char]> = stripped.split(|&c| c == '\n').collect();
            let mut body_text: Text = rows[0].to_vec();
            for row in &rows[1..] {
                body_text.push('\n');
                if row.starts_with(&was) && !strip(row).is_empty() {
                    body_text.extend(&indent);
                    body_text.extend_from_slice(&row[was.len()..]);
                } else {
                    body_text.extend_from_slice(row);
                }
            }
            if let Some(l) = &landing {
                body_text.push('\n');
                body_text.extend(&indent);
                body_text.extend(t("goto "));
                body_text.extend(l);
                body_text.push(';');
            }
            let prefix = rstrip(slice(clean, 0, at));
            let braced = prefix.last() == Some(&')') || prefix.ends_with(&t("else"));
            if braced {
                let mut r = t("{\n");
                r.extend(&indent);
                r.extend(t("  "));
                r.extend(body_text);
                r.push('\n');
                r.extend(&indent);
                r.push('}');
                edits.push((at, stop, r));
            } else {
                edits.push((at, stop, body_text));
            }
        }
        if !falls_in {
            edits.push(cut(source, item.0, run.last().unwrap().1));
        } else {
            edits.push(cut(source, item.0, item.1));
        }
        let text = apply(source, &edits, 1);
        if text.as_slice() != source {
            out.push((found, text, run_clean));
        }
    }
    Ok(out)
}

/// `_pointer_names(source, name)`.
pub fn pointer_names(source: &[char], name: &[char]) -> BTreeSet<Text> {
    match body(source, name) {
        Some((part, _)) => declarations(&part)
            .iter()
            .filter(|d| strip(d.type_(&part)).last() == Some(&'*'))
            .map(|d| d.name(&part).to_vec())
            .collect(),
        None => BTreeSet::new(),
    }
}

/// `run_variants(source, name)`.
pub fn run_variants(source: &[char], name: &[char]) -> R<Vec<(&'static str, Text)>> {
    if body(source, name).is_none() {
        return Ok(vec![]);
    }
    let pointers = pointer_names(source, name);
    let mut labels: Vec<Text> = vec![];
    for (found, _, _) in run_label_copies(source, name, None)? {
        if !labels.contains(&found) {
            labels.push(found);
        }
    }
    labels.truncate(RUN_LABELS);
    let (mut strong, mut weak): (Vec<(Text, Text)>, Vec<(Text, Text)>) = (vec![], vec![]);
    let mut seen: BTreeSet<Text> = BTreeSet::new();
    for found in &labels {
        for (_, text, run) in run_label_copies(source, name, Some(found))?.into_iter().take(1) {
            let Some(split) = web_split(&text, name)? else { continue };
            if seen.contains(&split.0) {
                continue;
            }
            seen.insert(split.0.clone());
            let reads = split.1.iter().any(|v| pointers.contains(v) && re(&format!(r"\b{}\b", esc(v))).search(&run, 0).is_some());
            if reads { &mut strong } else { &mut weak }.push((found.clone(), split.0));
        }
    }
    let mut out: Vec<(&'static str, Text)> = strong.iter().map(|(_, text)| (RUN_FAMILY, text.clone())).collect();
    let mut groups: Vec<Vec<&(Text, Text)>> = vec![];
    for i in 0..strong.len() {
        for j in i + 1..strong.len() {
            groups.push(vec![&strong[i], &strong[j]]);
        }
    }
    if strong.len() > 2 {
        groups.push(strong.iter().collect());
    }
    for group_ in groups {
        let mut combined = source.to_vec();
        for (found, _) in group_ {
            if let Some((_, text, _)) = run_label_copies(&combined, name, Some(found))?.into_iter().next() {
                combined = text;
            }
        }
        let split = if combined.as_slice() != source { web_split(&combined, name)? } else { None };
        if let Some(split) = split {
            if !seen.contains(&split.0) {
                seen.insert(split.0.clone());
                out.push((RUN_FAMILY, split.0));
            }
        }
    }
    out.extend(weak.into_iter().map(|(_, text)| (RUN_FAMILY, text)));
    out.truncate(LIMIT);
    Ok(out)
}

// --- goto_nested_run_copy ----------------------------------------------------------------------------------------------

/// `_if_falls_out(clean, start, end)`: whether control can run off the end of one statement.
pub fn if_falls_out(clean: &[char], start: usize, e: usize) -> R<bool> {
    let text = slice(clean, start, e);
    if jump_start(text) {
        return Ok(false);
    }
    if !starts(r"if\b", text) {
        return Ok(true);
    }
    let stop = head_end(clean, start)?;
    let then = skip(clean, stop, e)?;
    let then_end = end(clean, then, e)?.ok_or(Ni)?;
    let other = skip(clean, then_end, e)?;
    if !starts(r"else\b", slice_from(clean, other)) {
        return Ok(true);
    }
    let parts = [(then, then_end), (skip(clean, other + 4, e)?, e)];
    for (first, last) in parts {
        if ch(clean, first)? == '{' {
            if falls_out(clean, first + 1, last - 1)? {
                return Ok(true);
            }
        } else if starts(r"if\b", slice(clean, first, last)) {
            if if_falls_out(clean, first, last)? {
                return Ok(true);
            }
        } else if !jump_start(slice(clean, first, last)) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// One entry of `_nested_labels`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Nested {
    pub label: Text,
    pub item: Item,
    pub run: Vec<Item>,
    pub landing: Text,
    pub jumps: Vec<Goto>,
}

/// `_nested_labels(source, name)`.
pub fn nested_labels(source: &[char], name: &[char]) -> R<Vec<Nested>> {
    let Some((part, e)) = body(source, name) else { return Ok(vec![]) };
    let clean = &part.clean;
    let all = match blocks(clean, part.opening + 1, e - 1)? {
        Some(b) if b.len() >= 2 => b,
        _ => return Ok(vec![]),
    };
    let top = all[0].2.clone();
    let mut out = vec![];
    for (_lo, _hi, list) in all.iter().skip(1) {
        for (k, &item) in list.iter().enumerate() {
            let Some(found) = label(clean, item.0, item.1) else { continue };
            if k + 1 >= list.len() || k == 0 {
                continue;
            }
            let run: Vec<Item> = list[k + 1..].to_vec();
            let run_end = run.last().unwrap().1;
            let run_clean = slice(clean, run[0].0, run_end);
            if run.len() > RUN_LIMIT_ITEMS
                || run_label_regex().search(run_clean, 0).is_some()
                || run_bound(run_clean)
                || re(r"\b(?:goto|return)\b").search(run_clean, 0).is_some()
                || run.iter().any(|&(a, b)| declaration_like(slice(clean, a, b)))
            {
                continue;
            }
            let enclosing: Vec<usize> = top.iter().enumerate().filter(|(_, s)| s.0 <= item.0 && item.0 < s.1).map(|(i, _)| i).collect();
            if enclosing.len() != 1 || enclosing[0] + 1 >= top.len() {
                continue;
            }
            let (span, follower) = (top[enclosing[0]], top[enclosing[0] + 1]);
            let Some(landing) = label(clean, follower.0, follower.1) else { continue };
            let between: Text = slice(clean, run_end, span.1).iter().copied().filter(|&c| c != '}').collect();
            if !strip(&between).is_empty() {
                continue;
            }
            if !if_falls_out(clean, list[k - 1].0, list[k - 1].1)? && label(clean, list[k - 1].0, list[k - 1].1).is_none() {
                continue;
            }
            let jumps: Vec<Goto> = gotos(clean, &part, &found).into_iter().filter(|m| !(run[0].0 <= m.start && m.start < run_end)).collect();
            if jumps.is_empty() {
                continue;
            }
            out.push(Nested { label: found, item, run, landing, jumps });
        }
    }
    Ok(out)
}

/// `_nested_copy(source, name, label, item, run, landing, jumps)`.
pub fn nested_copy(source: &[char], name: &[char], n: &Nested) -> R<Text> {
    let (part, _) = body(source, name).ok_or(Ni)?;
    let clean = &part.clean;
    let run_text = slice(source, n.run[0].0, n.run.last().unwrap().1).to_vec();
    let first_line = line_start(source, n.run[0].0);
    let was = indent_at(source, first_line);
    let mut edits: Vec<Edit> = vec![];
    for jump in &n.jumps {
        let (at, stop) = (jump.start, jump.end);
        let indent = indent_at(source, line_start(source, at));
        let stripped = strip(&run_text);
        let rows: Vec<&[char]> = stripped.split(|&c| c == '\n').collect();
        let mut body_text: Text = rows[0].to_vec();
        for row in &rows[1..] {
            body_text.push('\n');
            if row.starts_with(&was) && !strip(row).is_empty() {
                body_text.extend(&indent);
                body_text.extend_from_slice(&row[was.len()..]);
            } else {
                body_text.extend_from_slice(row);
            }
        }
        body_text.push('\n');
        body_text.extend(&indent);
        body_text.extend(t("goto "));
        body_text.extend(&n.landing);
        body_text.push(';');
        let prefix = rstrip(slice(clean, 0, at));
        let braced = prefix.last() == Some(&')') || prefix.ends_with(&t("else"));
        if braced {
            let mut r = t("{\n");
            r.extend(&indent);
            r.extend(t("  "));
            r.extend(body_text);
            r.push('\n');
            r.extend(&indent);
            r.push('}');
            edits.push((at, stop, r));
        } else {
            edits.push((at, stop, body_text));
        }
    }
    Ok(apply(source, &edits, 2))
}

/// `_unwrap_defining(source, name, names)`.
pub fn unwrap_defining(source: &[char], name: &[char], names: &[Text]) -> R<Text> {
    let Some((part, e)) = body(source, name) else { return Ok(source.to_vec()) };
    let clean = &part.clean;
    let Some(all) = blocks(clean, part.opening + 1, e - 1)? else { return Ok(source.to_vec()) };
    if all.is_empty() {
        return Ok(source.to_vec());
    }
    let mut edits: Vec<Edit> = vec![];
    for (_lo, _hi, list) in &all {
        for &(start, stop) in list {
            let text = slice(clean, start, stop);
            let Some(m) = full(r"do\s*(\{.*\})\s*while\s*\(\s*0\s*\)\s*;", DOTALL, text) else { continue };
            let (ws, we) = (m[2].unwrap(), m[3].unwrap());
            let opening = start + ws;
            let inner = items(clean, opening + 1, start + we - 1)?;
            let wrapped = slice(clean, opening, start + we);
            let Some(inner) = inner else { continue };
            if inner.iter().any(|&(a, b)| label(clean, a, b).is_some() || declaration_like(slice(clean, a, b)))
                || run_bound(wrapped)
                || re(r"\b(?:goto|return)\b").search(wrapped, 0).is_some()
                || !names.iter().any(|n| re(&format!(r"(?<![\w.>]){}(?:_w\d+)?\s*=(?!=)", esc(n))).search(wrapped, 0).is_some())
            {
                continue;
            }
            edits.push((start, stop, strip(slice(source, opening + 1, start + we - 1)).to_vec()));
        }
    }
    Ok(apply(source, &edits, 3))
}

/// `_sink_guarded_inits(source, name)`.
pub fn sink_guarded_inits(source: &[char], name: &[char]) -> R<Text> {
    let Some((part, e)) = body(source, name) else { return Ok(source.to_vec()) };
    let clean = &part.clean;
    let Some(all) = blocks(clean, part.opening + 1, e - 1)? else { return Ok(source.to_vec()) };
    if all.is_empty() {
        return Ok(source.to_vec());
    }
    let mut edits: Vec<Edit> = vec![];
    for (_lo, _hi, list) in &all {
        for k in 0..list.len().saturating_sub(1) {
            let wtext = slice(clean, list[k].0, list[k].1);
            let write = full(&format!(r"({IDENT})\s*=\s*(-?(?:0[xX][0-9a-fA-F]+|\d+))U?\s*;"), 0, wtext);
            let guard = list[k + 1];
            if write.is_none() || !starts(r"if\b", slice(clean, guard.0, guard.1)) {
                continue;
            }
            let stop = head_end(clean, guard.0)?;
            let then = skip(clean, stop, guard.1)?;
            let then_end = end(clean, then, guard.1)?.ok_or(Ni)?;
            let other = skip(clean, then_end, guard.1)?;
            if ch(clean, then)? != '{' || !starts(r"else\b", slice_from(clean, other)) {
                continue;
            }
            let follow = skip(clean, other + 4, guard.1)?;
            if full(r"(?:\{\s*)?return\s*;\s*(?:\})?", 0, slice(clean, follow, guard.1)).is_none() {
                continue;
            }
            let statement = slice(source, list[k].0, list[k].1).to_vec();
            edits.push((list[k].0, list[k].1, vec![]));
            let mut r = t(" ");
            r.extend(statement);
            edits.push((then + 1, then + 1, r));
        }
    }
    if edits.is_empty() {
        return Ok(source.to_vec());
    }
    Ok(apply(source, &edits, 2))
}

/// `_adjacent_swaps(source, name, run)`.
pub fn adjacent_swaps(source: &[char], name: &[char], run: &[Item]) -> R<Vec<Text>> {
    let (part, _) = body(source, name).ok_or(Ni)?;
    let clean = &part.clean;
    let mut out = vec![];
    let pattern = format!(r"({IDENT})\s*=(?!=)[^;]*;");
    for w in run.windows(2) {
        let ((a, b), (c, d)) = (w[0], w[1]);
        let (ta, tc) = (slice(clean, a, b), slice(clean, c, d));
        let (Some(one), Some(two)) = (full(&pattern, 0, ta), full(&pattern, 0, tc)) else { continue };
        let (n1, n2) = (group(ta, &one, 1), group(tc, &two, 1));
        if n1 == n2 {
            continue;
        }
        let after = |text: &[char]| -> Text { text.iter().position(|&x| x == '=').map(|p| text[p + 1..].to_vec()).unwrap_or_default() };
        if re(&format!(r"\b{}\b", esc(n1))).search(&after(tc), 0).is_some() || re(&format!(r"\b{}\b", esc(n2))).search(&after(ta), 0).is_some() {
            continue;
        }
        let mut s = slice(source, 0, a).to_vec();
        s.extend_from_slice(slice(source, c, d));
        s.extend_from_slice(slice(source, b, c));
        s.extend_from_slice(slice(source, a, b));
        s.extend_from_slice(slice_from(source, d));
        out.push(s);
    }
    Ok(out)
}

/// `nested_run_variants(source, name)`.
pub fn nested_run_variants(source: &[char], name: &[char]) -> R<Vec<(&'static str, Text)>> {
    let mut out: Vec<(&'static str, Text)> = vec![];
    let mut seen: Vec<Text> = vec![source.to_vec()];
    let mut keep = |text: Text, out: &mut Vec<(&'static str, Text)>| {
        if !seen.contains(&text) {
            seen.push(text.clone());
            out.push((NESTED_FAMILY, text));
        }
    };
    for n in nested_labels(source, name)? {
        let mut orders = vec![source.to_vec()];
        orders.extend(adjacent_swaps(source, name, &n.run)?);
        for base in orders {
            let found: Vec<Nested> = nested_labels(&base, name)?.into_iter().filter(|x| x.label == n.label).collect();
            let Some(first) = found.first() else { continue };
            let copied = nested_copy(&base, name, first)?;
            let Some((text, names)) = web_split(&copied, name)? else { continue };
            let unwrapped = unwrap_defining(&text, name, &names)?;
            let unions = union_variants(&unwrapped, name)?;
            let unioned = match unions.first() {
                Some((_, u)) => u.clone(),
                None => unwrapped.clone(),
            };
            let sunk = sink_guarded_inits(&unioned, name)?;
            for step in [sunk, unioned, unwrapped, text] {
                keep(step, &mut out);
            }
        }
    }
    out.truncate(LIMIT * 2);
    Ok(out)
}

/// `variants(source, name)`: every family of this module on one function.
pub fn variants(source: &[char], name: &[char]) -> R<Vec<(&'static str, Text)>> {
    let unions = union_variants(source, name)?;
    let mut combined: Vec<(&'static str, Text)> = vec![];
    for (_, split) in &unions {
        for (_, renamed) in rename_variants(split, name)? {
            combined.push((UNION_FAMILY, renamed));
        }
    }
    let mut out = combined;
    out.extend(unions);
    out.extend(rename_variants(source, name)?);
    out.extend(tail_variants(source, name)?);
    out.extend(copy_variants(source, name)?);
    out.extend(chain_variants(source, name)?);
    out.extend(run_variants(source, name)?);
    out.extend(nested_run_variants(source, name)?);
    Ok(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    if a.iter().any(|x| *x == "none") || a.len() != 2 {
        return Some("ni".into());
    }
    let (source, n) = (text(a[0]), text(a[1]));
    let pairs = |r: R<Vec<(&'static str, Text)>>| match r {
        Ok(v) => list(&v, |(f, x)| tuple(&[s(&cs(f)), s(x)])),
        Err(_) => "ni".into(),
    };
    Some(match name {
        "join_tail_arm_split_repairs.variants" => pairs(variants(&source, &n)),
        "join_tail_arm_split_repairs.rename_variants" => pairs(rename_variants(&source, &n)),
        "join_tail_arm_split_repairs.union_variants" => pairs(union_variants(&source, &n)),
        "join_tail_arm_split_repairs.tail_variants" => pairs(tail_variants(&source, &n)),
        "join_tail_arm_split_repairs.copy_variants" => pairs(copy_variants(&source, &n)),
        "join_tail_arm_split_repairs.chain_variants" => pairs(chain_variants(&source, &n)),
        "join_tail_arm_split_repairs.run_variants" => pairs(run_variants(&source, &n)),
        "join_tail_arm_split_repairs.nested_run_variants" => pairs(nested_run_variants(&source, &n)),
        "join_tail_arm_split_repairs.web_split" => match web_split(&source, &n) {
            Ok(None) => "none".into(),
            Ok(Some((x, names))) => tuple(&[s(&x), list(&names, |v| s(v))]),
            Err(_) => "ni".into(),
        },
        "join_tail_arm_split_repairs._run_label_copies" => match run_label_copies(&source, &n, None) {
            Ok(v) => list(&v, |(l, x, r)| tuple(&[s(l), s(x), s(r)])),
            Err(_) => "ni".into(),
        },
        _ => "ni".into(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opaque_flow_declines_before_checking_private_locals() {
        let name = t("draw");
        let source = t("void draw(int q) {
            int saved;
            if (q) {
                saved = *(const int *volatile *)input;
                sink(saved);
            }
        }");
        let (part, _) = body(&source, &name).unwrap();
        let ordinary = locals_for(&part);
        assert_eq!(ordinary.len(), 1);
        assert!(!permits_flow(&part, None));
        assert!(!permits_flow(&part, Some(&[])));
        assert!(permits_flow(&part, Some(&ordinary)));
        assert!(private_regions(&source, &name, None).unwrap().is_none());
        assert!(web_split(&source, &name).unwrap().is_none());
    }
}
