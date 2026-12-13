//! guarded_offset_index.py: m2c's guarded counter loops indexed by their counter (`off + x` -> `(i * stride) + x`), with counter guards and a shared counter.
use super::csource::{blank, find, sl};
use super::wave3_m_util::*;
use super::{cs, rx};
use crate::pyre::{Regex, DOTALL};

const FAMILY: &str = "guarded_offset_index";
const GUARD_FAMILY: &str = "guarded_offset_index_counter_guard";
const SHARED_FAMILY: &str = "guarded_offset_index_shared_counter";
const FRESH: &str = "i";
const ID: &str = r"[A-Za-z_]\w*";
const NUM: &str = r"(?:0[xX][\da-fA-F]+|[1-9]\d*)";

fn close_brace(t: &[char], start: usize) -> Option<usize> {
    let mut depth = 0i64;
    for i in start..t.len() {
        if t[i] == '{' { depth += 1; } else if t[i] == '}' { depth -= 1; if depth == 0 { return Some(i); } }
    }
    None
}
fn close_paren(t: &[char], start: usize) -> Option<usize> {
    let mut depth = 0i64;
    for i in start..t.len() {
        depth += match t[i] { '(' => 1, ')' => -1, _ => 0 };
        if depth == 0 { return Some(i); }
    }
    None
}

fn norm(t: &[char]) -> Vec<char> { sub(&rx(&[&cs(r"\s+|[()]")], 0), &[], t, 0) }

fn guard_condition(cond: &[char], bound: &[char]) -> bool {
    let mut inner = strip(cond);
    while inner.first() == Some(&'(') && close_paren(inner, 0) == Some(inner.len() - 1) {
        inner = strip(&inner[1..inner.len() - 1]);
    }
    let Some(hit) = fullmatch(&[&cs(r"(.+?)\s*>\s*0")], DOTALL, inner) else { return false };
    norm(grp(inner, &hit, 1).unwrap()) == norm(bound)
}

fn re_of(pre: &str, name: &[char], post: &str) -> Regex { rx(&[&cs(pre), name, &cs(post)], 0) }

fn repl(t: &[char], a: usize, b: usize, x: &[char]) -> Vec<char> { join(&[&t[..a.min(t.len())], x, &t[b.min(t.len())..]]) }

fn indexed(src_block: &[char], count: &[char], offset: Option<&[char]>, body: &[char]) -> Option<Vec<char>> {
    let offset = offset.filter(|o| !o.is_empty())?;
    let steps = re_of(r"\b", offset, &format!(r"\s*\+=\s*({NUM})\s*;")).find_all(body);
    let bumps = re_of(r"\b", count, r"\s*\+=\s*1\s*;").find_all(body);
    if steps.len() != 1 || bumps.len() != 1 { return None; }
    let (sspan, bspan) = (span(&steps[0], 0), span(&bumps[0], 0));
    let mut ordered = [sspan, bspan];
    ordered.sort();
    let mut rest_count = body.to_vec();
    for (a, b) in ordered.iter().rev() { rest_count = join(&[&rest_count[..*a], &rest_count[*b..]]); }
    if re_of(r"\b", count, r"\b").search(&rest_count, 0).is_some() || rx(&[&cs(r"\b(?:goto|continue|break)\b")], 0).search(body, 0).is_some() { return None; }
    let reads = re_of(r"\b", offset, r"\b").find_all(&rest_count);
    let before_re = rx(&[&cs(r"(?:\+\+|--|(?&))\s*$")], 0);
    let after_re = rx(&[&cs(r"\s*(?:\+\+|--|[-+*/%&|^]?=(?!=)|<<=|>>=)")], 0);
    if reads.is_empty() || reads.iter().any(|r| {
        let (rs, re_) = span(r, 0);
        before_re.search(&rest_count[..rs], 0).is_some() || after_re.match_at(&rest_count[re_..], 0).is_some()
    }) { return None; }
    let stride = grp(body, &steps[0], 1).unwrap();
    let o: Vec<char> = offset.to_vec();
    let sh = fullmatch(&[&cs(r"(\s*)"), &o, &cs(r"\s*=\s*0\s*;(\s*do\s*\{)(.*)(\}\s*while\s*\(.*)")], DOTALL, src_block)?;
    let sb = grp(src_block, &sh, 3).unwrap();
    let mut lines = sb.to_vec();
    let mut order = [sspan, bspan];
    order.sort();
    for (mut a, mut b) in order.iter().rev().copied() {
        let line_start = rfind_ch(&lines, '\n', 0, a).map_or(0, |x| x + 1);
        if strip(sl(&lines, line_start, a)).is_empty() {
            a = line_start;
            if b < lines.len() && lines[b] == '\n' { b += 1; }
        }
        lines = join(&[&lines[..a.min(lines.len())], &lines[b.min(lines.len())..]]);
    }
    let rep = join(&[&cs("("), count, &cs(" * "), stride, &cs(")")]);
    lines = sub(&re_of(r"\b", offset, r"\b"), &rep, &lines, 0);
    let ind = rx(&[&cs(r"\n([ \t]*)\S")], 0);
    let probe = join(&[&cs("\n"), lstrip_nl(&lines)]);
    let pad: Vec<char> = match ind.search(&probe, 0) { Some(c) => grp(&probe, &c, 1).unwrap().to_vec(), None => cs("    ") };
    let tail_ws = rx(&[&cs(r"\n?([ \t]*)$")], 0).search(sb, 0).unwrap();
    let tail_ws = grp(sb, &tail_ws, 1).unwrap();
    let new_lines = join(&[rstrip(&lines), &cs("\n"), &pad, count, &cs(" += 1;\n"), tail_ws]);
    Some(join(&[grp(src_block, &sh, 1).unwrap(), lstrip(grp(src_block, &sh, 2).unwrap()), &new_lines, grp(src_block, &sh, 4).unwrap()]))
}

fn lstrip_nl(t: &[char]) -> &[char] { &t[t.iter().position(|&c| c != '\n').unwrap_or(t.len())..] }

struct Loop { start: usize, end: usize, plain: Vec<char>, guarded: Option<Vec<char>>, count: Vec<char>, indexed: bool }

fn loops(source: &[char], sp: (usize, usize)) -> Vec<Loop> {
    let clean = blank(source);
    let head = rx(&[&cs(&format!(r"\b({ID})\s*=\s*0\s*;\s*if\s*\("))], 0);
    let mut found = vec![];
    for hit in head.find_all(&clean[..sp.1.min(clean.len())]) {
        let (hs, he) = span(&hit, 0);
        if hs < sp.0 { continue; }
        let count = grp(&clean, &hit, 1).unwrap().to_vec();
        let open_paren = he - 1;
        let Some(cp) = close_paren(&clean, open_paren) else { continue };
        let Some(brace) = rx(&[&cs(r"\s*\{")], 0).match_at(&clean[cp + 1..], 0) else { continue };
        let block_open = cp + brace[1].unwrap();
        let Some(block_close) = close_brace(&clean, block_open) else { continue };
        let block = &clean[block_open + 1..block_close];
        let shape = fullmatch(&[&cs(&format!(r"\s*(?:({ID})\s*=\s*0\s*;\s*)?do\s*\{{(.*)\}}\s*while\s*\(\s*")), &count, &cs(r"\s*<\s*(.+?)\s*\)\s*;\s*")], DOTALL, block);
        let Some(shape) = shape else { continue };
        let offset = grp(block, &shape, 1);
        if offset == Some(count.as_slice()) { continue; }
        let bound = grp(block, &shape, 3).unwrap();
        let wrapped = join(&[&cs("("), bound, &cs(")")]);
        if close_paren(&wrapped, 0) != Some(bound.len() + 1) { continue; }
        let body = grp(block, &shape, 2).unwrap();
        let src_block = &source[block_open + 1..block_close];
        let new_block = indexed(src_block, &count, offset, body);
        let is_indexed = new_block.is_some();
        let new_block = new_block.unwrap_or_else(|| src_block.to_vec());
        let plain = join(&[sl(source, hs, block_open + 1), &new_block, sl(source, block_close, block_close + 1)]);
        let cond = sl(source, open_paren + 1, cp);
        let guarded = if guard_condition(cond, bound) {
            Some(join(&[sl(source, hs, open_paren + 1), &count, &cs(" < "), strip(bound), sl(source, cp, block_open + 1), &new_block, sl(source, block_close, block_close + 1)]))
        } else { None };
        found.push(Loop { start: hs, end: block_close + 1, plain, guarded, count, indexed: is_indexed });
    }
    found
}

fn escapes(clean: &[char], sp: (usize, usize), start: usize, end: usize, count: &[char]) -> bool {
    let (before, after) = (sl(clean, sp.0, start), sl(clean, end, sp.1));
    if re_of(r"(?:s32|int|u32)\s+", count, r"\s*;").search(before, 0).is_none() { return true; }
    let word = re_of(r"\b", count, r"\b");
    let assign = rx(&[&cs(r"\s*=(?!=)")], 0);
    let uses = word.find_all(before);
    if uses.iter().skip(1).any(|m| assign.match_at(&before[m[1].unwrap()..], 0).is_none()) { return true; }
    match word.search(after, 0) { Some(l) => assign.match_at(&after[l[1].unwrap()..], 0).is_none(), None => false }
}

fn shared(source: &[char], sp: (usize, usize), lps: &[Loop], pick: &dyn Fn(&Loop) -> Vec<char>) -> Option<Vec<char>> {
    let clean = blank(source);
    if rx(&[&cs(&format!(r"\b{FRESH}\b"))], 0).search(sl(&clean, sp.0, sp.1), 0).is_some() { return None; }
    let sharing: Vec<usize> = (0..lps.len()).filter(|&k| !escapes(&clean, sp, lps[k].start, lps[k].end, &lps[k].count)).collect();
    if sharing.len() < 2 { return None; }
    let mut text = source.to_vec();
    let mut order: Vec<usize> = (0..lps.len()).collect();
    order.sort_by_key(|&k| std::cmp::Reverse(lps[k].start));
    for k in order {
        let mut body = pick(&lps[k]);
        if sharing.contains(&k) { body = sub(&re_of(r"\b", &lps[k].count, r"\b"), &cs(FRESH), &body, 0); }
        text = repl(&text, lps[k].start, lps[k].end, &body);
    }
    let opening = find_ch(&blank(&text), '{', sp.0, text.len())?;
    Some(join(&[&text[..opening + 1], &cs(&format!("\n    s32 {FRESH};")), &text[opening + 1..]]))
}

/// `variants(source, name, arch='mips', asm='')` (arch and asm are unused by the Python too).
pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(sp) = find(source, name) else { return vec![] };
    let lps = loops(source, sp);
    if lps.is_empty() { return vec![]; }
    let mut out: Vec<(&str, Vec<char>)> = vec![];
    let mut order: Vec<usize> = (0..lps.len()).collect();
    order.sort_by_key(|&k| std::cmp::Reverse(lps[k].start));
    let pick_idx = |l: &Loop| l.plain.clone();
    let pick_guard = |l: &Loop| l.guarded.clone().unwrap_or_else(|| l.plain.clone());
    for (family, pick) in [(FAMILY, &pick_idx as &dyn Fn(&Loop) -> Vec<char>), (GUARD_FAMILY, &pick_guard)] {
        if family == FAMILY && !lps.iter().any(|l| l.indexed) { continue; }
        let mut text = source.to_vec();
        for &k in &order { text = repl(&text, lps[k].start, lps[k].end, &pick(&lps[k])); }
        if text != source && out.iter().all(|(_, o)| *o != text) { out.push((family, text)); }
    }
    if lps.len() > 1 {
        if let Some(sh) = shared(source, sp, &lps, &pick_guard) {
            if out.iter().all(|(_, o)| *o != sh) { out.push((SHARED_FAMILY, sh)); }
        }
    }
    out.into_iter().map(|(f, t)| (cs(f), t)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "guarded_offset_index.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
