//! parallel_byte_cursors.py: fold reads through a fixed-offset byte cursor into its parallel base cursor.
//! Public (Python names): [`variants`]`(source, name, header) -> Result<Vec<(family, text)>, Bail>`, [`FAMILY`].
//! `Err(Bail)` (answered `ni`): a flow nested beyond `local_flow::MAX_DEPTH`, or a number beyond `i128`.
use super::allocator_call_guards::dominators;
use super::csource::blank;
use super::integer_repair_support::{edit, integer, View, IDENT};
use super::local_flow::analyze_checked;
use super::pattern_repairs::{close, close_paren, finditer, group, lstrip, re, re_m, rstrip};
use super::wave21a_util::{encode, esc, Bail, Text};
use super::cs;
use std::collections::BTreeSet;

pub const FAMILY: &str = "parallel_byte_cursor";
const NUMBER: &str = r"(?:0[xX][0-9a-fA-F]+|0|[1-9][0-9]*)";
const BYTE: &str = r"u8|unsigned\s+char";

fn step() -> String {
    format!(r"({IDENT})\s*\+=\s*({NUMBER})\s*;")
}

fn int(t: &[char]) -> Result<i128, Bail> {
    integer(t).ok_or(Bail)
}

fn count(pattern: &str, t: &[char]) -> usize {
    re(pattern).find_all(t).len()
}

fn local(part: &View, name: &[char], types: &str) -> bool {
    let region = &part.clean[part.opening..part.end.min(part.clean.len())];
    let pat = re(&format!(r"(?<=[;{{}}])\s*(?:{types})\s*\*\s*{}\s*;", esc(name)));
    if let Some(d) = pat.search(region, 0) {
        let prefix = &part.clean[part.opening..part.opening + d[0].unwrap()];
        let opens = prefix.iter().filter(|&&c| c == '{').count();
        let closes = prefix.iter().filter(|&&c| c == '}').count();
        return opens == closes + 1;
    }
    false
}

fn loop_edits(part: &View, m: &[Option<usize>], header: &[char]) -> Result<Vec<(usize, usize, Text)>, Bail> {
    let clean = &part.clean;
    let (alias, base) = (group(clean, m, 1).to_vec(), group(clean, m, 2).to_vec());
    let offset_text = group(clean, m, 3);
    let (a, b) = (esc(&alias), esc(&base));
    let mut ctx = header.to_vec();
    ctx.push('\n');
    ctx.extend_from_slice(clean);
    if alias == base
        || !local(part, &alias, &format!(r"void|{BYTE}"))
        || !local(part, &base, BYTE)
        || re_m(&format!(r"^\s*#\s*define\s+(?:{a}|{b})\b")).search(&ctx, 0).is_some()
    {
        return Ok(vec![]);
    }
    let opening = m[1].unwrap() - 1;
    let Some(end) = close(clean, opening, '{', '}').filter(|&e| e != 0) else { return Ok(vec![]) };
    let after = &clean[end..part.end.min(clean.len())];
    let Some(test) = re(r"\s*while\s*\(").match_at(after, 0) else { return Ok(vec![]) };
    let Some(test_end) = close_paren(clean, end + test[1].unwrap() - 1).filter(|&e| e != 0) else { return Ok(vec![]) };
    if re(&format!(r"\b{b}\b")).search(&clean[end..test_end], 0).is_some() {
        return Ok(vec![]);
    }
    let before = &clean[part.opening..m[0].unwrap()];
    let mut outside = before.to_vec();
    outside.push(' ');
    outside.extend_from_slice(&clean[test_end.min(part.end)..part.end]);
    if count(&format!(r"\b{b}\b"), &outside) != 2 || re(&format!(r"(?<=[;{{}}])\s*{b}\s*=(?!=)")).search(before, 0).is_none() {
        return Ok(vec![]);
    }
    let body = &clean[opening + 1..end - 1];
    let Some(tail) = re(&format!(r"(?:\s*{})+\s*$", step())).search(body, 0) else { return Ok(vec![]) };
    let tail_start = tail[0].unwrap();
    let inner = rstrip(&body[..tail_start]);
    let balanced = inner.iter().filter(|&&c| c == '{').count() == inner.iter().filter(|&&c| c == '}').count();
    if (!inner.is_empty() && !matches!(inner.last(), Some(';' | '}')))
        || !balanced
        || re(&format!(r"#|\b(?:goto|case|default|asm|__asm__)\b|\b{IDENT}\s*:(?!:)")).search(inner, 0).is_some()
    {
        return Ok(vec![]);
    }
    let tail_text = &body[tail_start..tail[1].unwrap()];
    let steps = re(&step()).find_all(tail_text);
    let alias_steps: Vec<_> = steps.iter().filter(|s| group(tail_text, s, 1) == alias).collect();
    let base_steps: Vec<_> = steps.iter().filter(|s| group(tail_text, s, 1) == base).collect();
    if alias_steps.len() != 1 || base_steps.len() != 1 {
        return Ok(vec![]);
    }
    let stride = int(group(tail_text, base_steps[0], 2))?;
    let offset = int(offset_text)?;
    if !(0 < offset && offset < stride) || stride != int(group(tail_text, alias_steps[0], 2))? {
        return Ok(vec![]);
    }
    let region = &body[..tail_start];
    let reads = re(&format!(
        r"\*\s*\(\s*(?:{BYTE})\s*\*\s*\)\s*\(\s*\(\s*char\s*\*\s*\)\s*\(\s*{a}\s*\)\s*\+\s*(-?{NUMBER})\s*\)"
    ))
    .find_all(region);
    if reads.is_empty()
        || count(&format!(r"\b{a}\b"), part.body()) != reads.len() + 3
        || count(&format!(r"\b{b}\b"), region) != count(&format!(r"(?<=[(=,])\s*\*\s*{b}\b(?!\s*\[)"), region)
    {
        return Ok(vec![]);
    }
    let mut edits = vec![];
    for read in &reads {
        let number = group(region, read, 1);
        let displacement = if number.first() == Some(&'-') { -int(&number[1..])? } else { int(number)? };
        let index = offset + displacement;
        if !(0 <= index && index < stride) {
            return Ok(vec![]);
        }
        edits.push((opening + 1 + read[0].unwrap(), opening + 1 + read[1].unwrap(), cs(&format!("{}[{index}]", super::wave21a_util::st(&base)))));
    }
    Ok(edits)
}

/// `variants(source, name, header='')`: only loads within the record shared by the two cursors.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Result<Vec<(&'static str, Text)>, Bail> {
    let Some(span) = super::csource::find(source, name) else { return Ok(vec![]) };
    if !source[span.0..span.1].windows(2).any(|w| w == ['d', 'o']) {
        return Ok(vec![]);
    }
    let clean = blank(source);
    let Some(opening) = (span.0..span.1.min(clean.len())).find(|&i| clean[i] == '{') else { return Ok(vec![]) };
    let part = View { source: source.to_vec(), clean, opening, end: span.1 };
    let mut result: Vec<(&'static str, Text)> = vec![];
    let init = re(&format!(
        r"(?<=[;{{}}])\s*({IDENT})\s*=\s*({IDENT})\s*\+\s*({NUMBER})\s*;\s*do\s*{{"
    ));
    for m in finditer(&init, &part.clean, part.opening + 1, part.end) {
        let edits = loop_edits(&part, &m, header)?;
        if !edits.is_empty() {
            result.push((FAMILY, edit(source, &edits)));
        }
    }
    result.extend(indexed_variants(&part, name, header)?);
    result.truncate(4);
    Ok(result)
}

fn indexed_variants(part: &View, name: &[char], header: &[char]) -> Result<Vec<(&'static str, Text)>, Bail> {
    let mut context = blank(header);
    context.push('\n');
    context.extend_from_slice(&part.clean);
    if re(r"\b(?:volatile|asm|__asm__|setjmp|longjmp)\b").search(part.body(), 0).is_some() {
        return Ok(vec![]);
    }
    let clean = &part.clean;
    let mut flow: Option<(super::local_flow::Flow, super::allocator_call_guards::Dominators)> = None;
    let mut out: Vec<(&'static str, Text)> = vec![];
    for lp in re_m(r"\bdo\s*\{").find_all(clean) {
        let opening = lp[1].unwrap() - 1;
        if !(part.opening < opening && opening < part.end) {
            continue;
        }
        let Some(end) = close(clean, opening, '{', '}').filter(|&e| e != 0) else { continue };
        let Some(condition) =
            re(&format!(r"\s*while\s*\(\s*({IDENT})\s*<\s*({IDENT})\s*\)")).match_at(&clean[end..], 0)
        else {
            continue;
        };
        let loop_body = &clean[opening + 1..end - 1];
        if re(r"\b(?:while|for|do)\b").search(loop_body, 0).is_some() {
            continue;
        }
        let tail = &clean[end..];
        let (index, count_name) = (group(tail, &condition, 1).to_vec(), group(tail, &condition, 2).to_vec());
        let (ix, cn) = (esc(&index), esc(&count_name));
        let old = &clean[part.opening..opening];
        if re(&format!(r"\b(?:{BYTE})\s+{cn}\s*;")).search(old, 0).is_none() {
            continue;
        }
        let body = loop_body;
        let Some(pair) = re(&format!(r"\b({IDENT})\s*\+=\s*({NUMBER})\s*;\s*{ix}\s*\+=\s*1\s*;")).search(body, 0) else { continue };
        if re(&format!(r"\b{cn}\b")).search(body, 0).is_some() {
            continue;
        }
        let (base, stride) = (group(body, &pair, 1).to_vec(), int(group(body, &pair, 2))?);
        let b = esc(&base);
        let alias_pat = re(&format!(r"\b({IDENT})\s*=\s*{b}\s*\+\s*({NUMBER})\s*;"));
        let aliases: Vec<_> = alias_pat
            .find_all(old)
            .into_iter()
            .filter(|h| {
                let al = esc(group(old, h, 1));
                re(&format!(r"\b{al}\s*\[\s*(?:\(\(s32\)\s*\(\s*)?{ix}\b")).search(body, 0).is_some()
            })
            .collect();
        let initial = re(&format!(r"\b{ix}\s*=\s*0\s*;")).find_all(old);
        if aliases.len() != 1 || initial.len() != 1 || !(1 < stride && stride <= 32) {
            continue;
        }
        let alias = group(old, &aliases[0], 1).to_vec();
        let al = esc(&alias);
        let offset = int(group(old, &aliases[0], 2))?;
        if [&base, &alias].iter().any(|p| count(&format!(r"\b(?:{BYTE})\s*\*\s*{}\s*(?=[;=])", esc(p)), old) != 1) {
            continue;
        }
        if re(&format!(r"\b(?:u32|s32|int|unsigned\s+int)\s+{ix}\s*;")).search(old, 0).is_none() {
            continue;
        }
        let a_end = aliases[0][1].unwrap();
        if [(&base, a_end), (&alias, a_end), (&index, initial[0][1].unwrap())]
            .iter()
            .any(|(n, after)| re(&format!(r"\b{}\b", esc(n))).search(&old[*after..], 0).is_some())
        {
            continue;
        }
        let distinct: BTreeSet<&Text> = [&alias, &base, &index, &count_name].into_iter().collect();
        if !(0 < offset && offset < stride) || distinct.len() != 4 {
            continue;
        }
        let names = format!("(?:{al}|{b}|{ix}|{cn})");
        if re_m(&format!(r"^\s*#\s*define[^\n]*\b{names}\b|(?<!&)&(?!&)\s*(?:\(\s*)*{names}\b")).search(&context, 0).is_some() {
            continue;
        }
        let reads = re(&format!(
            r"\b{al}\s*\[\s*(?:\(\(s32\)\s*\(\s*{ix}\s*\*\s*{stride}\s*\)\s*\)\s*-\s*({NUMBER})|{ix}\s*\*\s*{stride})\s*\]"
        ))
        .find_all(body);
        if reads.is_empty() || count(&format!(r"\b{al}\b"), body) != reads.len() {
            continue;
        }
        if count(&format!(r"\b{ix}\b"), body) != reads.len() + 1 {
            continue;
        }
        if count(&format!(r"\b{b}\b"), body) != 1 + count(&format!(r"\b{b}\s*\["), body) {
            continue;
        }
        let mut hidden = false;
        for macro_ in re_m(&format!(r"^\s*#\s*define\s+({IDENT})[^\n]*")).find_all(&context) {
            let mname = group(&context, &macro_, 1);
            let whole = lstrip(&context[macro_[0].unwrap()..macro_[1].unwrap()]);
            if re(&format!(r"\b{}\b", esc(mname))).search(body, 0).is_some()
                && re(r"[;{{}}#\\]|\b(?:goto|return|break|continue)\b").search(&whole[1.min(whole.len())..], 0).is_some()
            {
                hidden = true;
                break;
            }
        }
        if hidden {
            continue;
        }
        if flow.is_none() {
            let Some(f) = analyze_checked(&part.source, name, None, false)? else { return Ok(vec![]) };
            let d = dominators(&f);
            flow = Some((f, d));
        }
        let (flow, dom) = flow.as_ref().unwrap();
        let at = |pos: usize| flow.nodes.iter().position(|n| n.start <= pos && pos < n.end);
        let limit = end + condition[1].unwrap();
        let nodes: BTreeSet<usize> =
            flow.nodes.iter().enumerate().filter(|(_, n)| opening < n.start && n.start < limit).map(|(i, _)| i).collect();
        let first = nodes.iter().copied().min_by_key(|&i| (flow.nodes[i].start, i));
        let empty = BTreeSet::new();
        let init_at = [part.opening + aliases[0][0].unwrap(), part.opening + initial[0][0].unwrap()].map(at);
        let Some(first) = first else { continue };
        if init_at.iter().any(|n| match n {
            None => true,
            Some(i) => !dom.get(&first).unwrap_or(&empty).contains(i),
        }) {
            continue;
        }
        let incoming: Vec<(usize, usize)> = flow
            .nodes
            .iter()
            .enumerate()
            .filter(|(j, _)| !nodes.contains(j))
            .flat_map(|(j, n)| n.successors.iter().filter(|s| nodes.contains(s)).map(move |&s| (j, s)))
            .collect();
        if incoming.len() != 1 || incoming[0].1 != first || flow.nodes[incoming[0].0].start >= opening {
            continue;
        }
        let advance = at(opening + 1 + pair[0].unwrap());
        let increment = at(opening + 1 + pair[1].unwrap() - 2);
        let (Some(advance), Some(increment)) = (advance, increment) else { continue };
        if increment == advance {
            continue;
        }
        let preds: Vec<usize> = (0..flow.nodes.len()).filter(|&i| flow.nodes[i].successors.contains(&increment)).collect();
        if preds.len() != 1 || flow.nodes[preds[0]] != flow.nodes[advance] {
            continue;
        }
        if flow.gotos.iter().any(|(i, label)| {
            let target = flow.labels.iter().rev().find(|(l, _)| l == label).map(|x| x.1);
            nodes.contains(i) && target.map_or(false, |t| nodes.contains(&t) && flow.nodes[t].start < flow.nodes[*i].start)
        }) {
            continue;
        }
        let mut changes = vec![];
        let mut ok = true;
        for read in &reads {
            let sub = match read[2] {
                Some(_) => int(group(body, read, 1))?,
                None => 0,
            };
            let field = offset - sub;
            if !(0 <= field && field < stride) {
                ok = false;
                break;
            }
            changes.push((opening + 1 + read[0].unwrap(), opening + 1 + read[1].unwrap(), cs(&format!("{}[{field}]", super::wave21a_util::st(&base)))));
        }
        if ok {
            out.push((FAMILY, edit(&part.source, &changes)));
        }
    }
    Ok(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::text;
    match name {
        "parallel_byte_cursors.variants" => {
            if a.len() < 2 || a.len() > 3 || a.iter().any(|x| *x == "none") {
                return Some("ni".into());
            }
            let header = if a.len() == 3 { text(a[2]) } else { vec![] };
            Some(match variants(&text(a[0]), &text(a[1]), &header) {
                Ok(r) => encode(&r),
                Err(_) => "ni".into(),
            })
        }
        _ => None,
    }
}
