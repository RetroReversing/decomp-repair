//! nested_join_hoist_repairs.py: a join label m2c left inside one arm's nest, moved out to a shared tail after the arms that
//! jump to it. Complete (`max(referencing)` over no arms raises in Python: `ni`).
use super::csource::{blank, find, splitlines};
use super::pattern_repairs::{close, negate, re, re_m, slice, slice_from};
use super::wave13_c_util::*;
use super::wave3_m_util::{lstrip, rfind_ch, rstrip, strip};
use super::{cs, escape};
use crate::pyre::DOTALL;
use crate::scan::py_isspace;

const FAMILY: &str = "nested_join_hoist";
const IDENT: &str = r"[A-Za-z_]\w*";

fn block_end(clean: &[char], open_at: usize) -> Option<usize> {
    close(clean, open_at, '{', '}').filter(|&e| e != 0).map(|e| e - 1)
}

/// `_python_enclosing_block(clean, at, floor)` (the typed kernel gives the same answers).
fn enclosing_block(clean: &[char], at: usize, floor: usize) -> Option<(usize, usize)> {
    let mut depth = 0;
    let mut pos = at as isize - 1;
    while pos >= floor as isize {
        match clean[pos as usize] {
            '}' => depth += 1,
            '{' => {
                if depth == 0 {
                    let end = block_end(clean, pos as usize);
                    return match end { Some(e) if e > at => Some((pos as usize, e)), _ => None };
                }
                depth -= 1;
            }
            _ => {}
        }
        pos -= 1;
    }
    None
}

fn is_switch_body(clean: &[char], open_at: usize, floor: usize) -> bool {
    let before = rstrip(slice(clean, floor, open_at));
    if before.last() != Some(&')') { return false; }
    let mut depth = 0i64;
    for pos in (0..before.len()).rev() {
        depth += (before[pos] == ')') as i64 - (before[pos] == '(') as i64;
        if depth == 0 { return re(r"\bswitch\s*$").search(&before[..pos], 0).is_some(); }
    }
    false
}

fn switch_of(clean: &[char], at: usize, floor: usize) -> Option<(usize, usize)> {
    let mut pos = at;
    loop {
        let block = enclosing_block(clean, pos, floor)?;
        if is_switch_body(clean, block.0, floor) { return Some(block); }
        pos = block.0;
    }
}

fn count(clean: &[char], c: char, a: usize, b: usize) -> usize { slice(clean, a, b).iter().filter(|&&x| x == c).count() }

fn arms(clean: &[char], switch: (usize, usize)) -> Vec<(usize, usize)> {
    let inner = slice(clean, switch.0 + 1, switch.1);
    let mut starts = vec![];
    for hit in re_m(r"^[ \t]*(?:case\b[^:;{}]*|default)\s*:(?!:)").find_all(inner) {
        let at = switch.0 + 1 + hit[0].unwrap();
        if count(clean, '{', switch.0 + 1, at) as i64 - count(clean, '}', switch.0 + 1, at) as i64 == 0 { starts.push(at); }
    }
    let mut ends: Vec<usize> = starts.iter().skip(1).copied().collect();
    ends.push(switch.1);
    starts.into_iter().zip(ends).collect()
}

fn falls_out(clean: &[char], at: usize, arm_end: usize) -> bool {
    let mut pos = at;
    while pos < arm_end {
        let rest = slice(clean, pos, arm_end);
        let stripped = lstrip(rest);
        pos += rest.len() - stripped.len();
        if stripped.is_empty() { return false; }
        if stripped[0] == '}' {
            pos += 1;
        } else if re(r"else\b\s*\{").match_at(stripped, 0).is_some() {
            let start = pos + stripped.iter().position(|&c| c == '{').unwrap();
            match block_end(clean, start) { Some(e) => pos = e + 1, None => return false }
        } else {
            return re(r"break\s*;\s*$").match_at(stripped, 0).is_some();
        }
    }
    false
}

fn fuse(tail: &[char], label_after: &[char], indent: &[char]) -> Option<Text> {
    let hit = fullmatch_s(&format!(r"\s*if\s*\((.+)\)\s*\{{\s*goto\s+({IDENT})\s*;\s*\}}\s*"), DOTALL, tail)?;
    if g(tail, &hit, 2) != label_after { return None; }
    let cond = strip(g(tail, &hit, 1));
    let condition = match negate(cond) { Some(c) if !c.is_empty() => c, _ => { let mut t = cs("!("); t.extend_from_slice(cond); t.push(')'); t } };
    let i = txt(indent);
    Some(cs(&format!("{i}if ({}) {{\n{i}    break;\n{i}}}\n", txt(&condition))))
}

fn fullmatch_s(pat: &str, flags: u32, t: &[char]) -> Option<Caps> { super::wave3_m_util::fullmatch(&[&cs(pat)], flags, t) }

/// `textwrap.dedent(text)`.
fn dedent(text: &[char]) -> Text {
    let mut lines: Vec<Text> = text.split(|&c| c == '\n').map(|l| l.to_vec()).collect();
    for l in &mut lines { if !l.is_empty() && l.iter().all(|&c| c == ' ' || c == '\t') { l.clear(); } }
    let mut margin: Option<Text> = None;
    for l in &lines {
        if !l.iter().any(|&c| c != ' ' && c != '\t') { continue; }
        let indent: Text = l.iter().copied().take_while(|&c| c == ' ' || c == '\t').collect();
        match &margin {
            None => margin = Some(indent),
            Some(m) => {
                if indent.starts_with(m) {
                } else if m.starts_with(&indent) { margin = Some(indent); }
                else {
                    let common = m.iter().zip(indent.iter()).take_while(|(x, y)| x == y).count();
                    margin = Some(m[..common].to_vec());
                }
            }
        }
    }
    if let Some(m) = margin.filter(|m| !m.is_empty()) {
        for l in &mut lines { if l.starts_with(&m) { *l = l[m.len()..].to_vec(); } }
    }
    lines.join(&'\n')
}

fn reindent(tail: &[char], indent: &[char]) -> Text {
    let t: &[char] = {
        let a = tail.iter().position(|&c| c != '\n').unwrap_or(tail.len());
        let b = tail.iter().rposition(|&c| c != '\n').map_or(a, |p| p + 1);
        &tail[a..b]
    };
    let dd = dedent(t);
    let mut out: Text = vec![];
    let mut first = true;
    for line in splitlines(&dd) {
        if strip(line).is_empty() { continue; }
        if !first { out.push('\n'); }
        first = false;
        out.extend_from_slice(indent);
        out.extend_from_slice(line);
    }
    out.push('\n');
    out
}

struct Item { label: Text, hit: Caps, block: (usize, usize), arm: (usize, usize), switch: (usize, usize), gotos: Vec<usize> }

fn leading(t: &[char]) -> Text { t.iter().copied().take_while(|&c| c == ' ' || c == '\t').collect() }

fn hoist(source: &[char], clean: &[char], group: &[&Item], names: &[Text], whr: (usize, usize)) -> Option<Text> {
    let arm_text = rstrip(slice(clean, whr.0, whr.1));
    if re(r"(?:\bbreak|\breturn\b[^;]*|\bgoto\s+\w+)\s*;\s*(?:\})?$").search(arm_text, 0).is_none() && whr.1 != group[0].switch.1 { return None; }
    let mut edits: Vec<(usize, usize, Text)> = vec![];
    let mut tails: Vec<(Text, Text, bool)> = vec![];
    for (index, item) in group.iter().enumerate() {
        let (hs, he) = (item.hit[0].unwrap(), item.hit[1].unwrap());
        let tail = slice(source, he, item.block.1);
        if strip(tail).is_empty() { return None; }
        let after = names.get(index + 1);
        let line = rfind_ch(source, '\n', 0, item.block.1).map_or(0, |p| p + 1);
        let indent = leading(slice_from(source, line));
        let mut arm_indent = leading(slice_from(source, whr.0));
        arm_indent.extend(cs("    "));
        let fused = after.and_then(|a| fuse(tail, a, &arm_indent));
        let fused_flag = fused.is_some();
        tails.push((item.label.clone(), fused.unwrap_or_else(|| reindent(tail, &arm_indent)), fused_flag));
        edits.push((hs, item.block.1, cs(&format!("{}    goto {};\n{}", txt(&indent), txt(&item.label), txt(&indent)))));
    }
    let mut arm_break = leading(slice_from(source, whr.0));
    arm_break.extend(cs("    break;\n"));
    let mut chain: Text = vec![];
    for (label, text, fused) in &tails {
        chain.extend_from_slice(label);
        chain.extend(cs(":\n"));
        chain.extend_from_slice(text);
        if !fused { chain.extend_from_slice(&arm_break); }
    }
    edits.push((whr.1, whr.1, chain));
    edits.sort_by(|a, b| b.0.cmp(&a.0));
    let mut out = source.to_vec();
    for (a, b, text) in edits {
        let mut t = slice(&out, 0, a).to_vec();
        t.extend(text);
        t.extend_from_slice(slice_from(&out, b));
        out = t;
    }
    Some(out)
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> R<Vec<(Text, Text)>> {
    let Some(span) = find(source, name) else { return Ok(vec![]) };
    let clean = blank(source);
    let Some(opening) = clean[span.0.min(clean.len())..].iter().position(|&c| c == '{').map(|p| span.0 + p) else { return Ok(vec![]) };
    let Some(end) = block_end(&clean, opening) else { return Ok(vec![]) };
    let body = slice(&clean, opening, end);
    let not_labels = ["case", "default", "public", "private", "protected"];
    let mut labels: Vec<(Text, Caps)> = vec![];
    let label_re = re_m(&format!(r"^[ \t]*({IDENT})[ \t]*:(?!:)"));
    for hit in super::pattern_repairs::finditer(&label_re, &clean, opening, end) {
        let n = g(&clean, &hit, 1).to_vec();
        if not_labels.contains(&txt(&n).as_str()) { continue; }
        if re(&format!(r"\bgoto\s+{}\s*;", txt(&n))).search(body, 0).is_none() { continue; }
        match labels.iter_mut().find(|(k, _)| *k == n) { Some(e) => e.1 = hit, None => labels.push((n, hit)) }
    }
    let mut found: Vec<Item> = vec![];
    for (label, hit) in labels {
        let hs = hit[0].unwrap();
        let switch = switch_of(&clean, hs, opening);
        let block = enclosing_block(&clean, hs, opening);
        let (Some(switch), Some(block)) = (switch, block) else { continue };
        if block == switch { continue; }
        let Some(arm) = arms(&clean, switch).into_iter().find(|a| a.0 <= hs && hs < a.1) else { continue };
        if !(arm.0 < block.0 && block.1 < arm.1) || !falls_out(&clean, block.1 + 1, arm.1) { continue; }
        let goto = re(&format!(r"\bgoto\s+{}\s*;", txt(&label)));
        let outside: Vec<usize> = goto.find_all(slice(&clean, switch.0, switch.1)).iter().map(|h| switch.0 + h[0].unwrap()).collect();
        if !outside.iter().any(|&at| !(arm.0 <= at && at < arm.1)) { continue; }
        found.push(Item { label, hit, block, arm, switch, gotos: outside });
    }
    if found.is_empty() { return Ok(vec![]); }
    let mut arm_list: Vec<(usize, usize)> = vec![];
    for it in &found { if !arm_list.contains(&it.arm) { arm_list.push(it.arm); } }
    let mut result: Vec<Text> = vec![];
    for arm in arm_list {
        let mut group: Vec<&Item> = found.iter().filter(|i| i.arm == arm).collect();
        group.sort_by_key(|i| i.hit[0].unwrap());
        let names: Vec<Text> = group.iter().map(|i| i.label.clone()).collect();
        let switch = group[0].switch;
        let referencing: Vec<(usize, usize)> = arms(&clean, switch).into_iter()
            .filter(|a| group.iter().any(|i| i.gotos.iter().any(|&g| a.0 <= g && g < a.1))).collect();
        let last = *referencing.iter().max().ok_or(())?;
        for whr in [arm, last] {
            if let Some(text) = hoist(source, &clean, &group, &names, whr) {
                if !text.is_empty() && !result.contains(&text) { result.push(text); }
            }
        }
    }
    Ok(result.into_iter().take(4).map(|t| (cs(FAMILY), t)).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "nested_join_hoist_repairs.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Ok(v) => list(&v, |(f, t)| tuple(&[s(f), s(t)])),
            Err(()) => "ni".into(),
        }),
        _ => None,
    }
}
