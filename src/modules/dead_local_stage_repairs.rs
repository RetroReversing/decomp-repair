//! dead_local_stage_repairs.py: an operand staged in a local that is dead at the statement. Complete.
use super::csource::{blank, find, strip};
use super::global_pointer_run_repairs::{blocks as blocks_of, statements};
use super::pattern_repairs::{close, close_paren, group, lstrip, re, re_m, rstrip, slice, slice_from, span};
use super::product_operand_reuse_repairs::{binary_operators, compound, strip_side};
use super::{cs, rx};
use crate::scan::{py_isalnum, py_isspace};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

type Text = Vec<char>;
type Out = Vec<(String, Text)>;

const FAMILY: &str = "dead_local_stage";
// Answers carry the whole source through the registry and callers' proposal caches.
const MAX_SOURCE_BYTES: usize = 16_000_000;
const IDENT: &str = r"[A-Za-z_]\w*";

fn txt(t: &[char]) -> String {
    t.iter().collect()
}

/// `[m.start() for m in finditer(r'(?<![\w.>])name\b', text) if lo <= m.start() < hi]`.
fn mentions(text: &[char], name: &str, lo: usize, hi: usize) -> Vec<usize> {
    re(&format!(r"(?<![\w.>]){name}\b")).find_all(text).iter().map(|m| m[0].unwrap()).filter(|&s| lo <= s && s < hi).collect()
}

fn index_mentions<'a>(clean: &[char], locals: impl Iterator<Item = &'a Text>) -> HashMap<Text, Vec<usize>> {
    let mut names: HashMap<_, _> = locals.map(|name| (name.clone(), Vec::new())).collect();
    let word = |c| c == '_' || py_isalnum(c);
    let mut start = 0;
    while start < clean.len() {
        if !word(clean[start]) {
            start += 1;
            continue;
        }
        let end = clean[start..].iter().position(|&c| !word(c)).map_or(clean.len(), |len| start + len);
        if start == 0 || !matches!(clean[start - 1], '.' | '>') {
            if let Some(positions) = names.get_mut(&clean[start..end]) {
                positions.push(start);
            }
        }
        start = end;
    }
    names
}

fn is_write(text: &[char], start: usize, end: usize) -> bool {
    let after = slice(text, end, end + 400);
    let assigned = re(r"\s*=(?!=)\s*([^;]*);").match_at(after, 0);
    let before = strip(slice(text, start.saturating_sub(2), start));
    let Some(assigned) = assigned else { return false };
    let name = txt(slice(text, start, end));
    let inner = group(after, &assigned, 1);
    let last = before.last().copied();
    re(&format!(r"(?<![\w.>]){}\b", txt(&super::escape(&cs(&name))))).search(inner, 0).is_none()
        && !matches!(last, Some(c) if "-+*&|^<>".contains(c))
}

fn block_of(blocks: &[(usize, usize)], position: usize) -> Option<(usize, usize)> {
    let mut best: Option<(usize, usize)> = None;
    for &(a, b) in blocks {
        if a <= position && position < b && best.map_or(true, |x| b - a < x.1 - x.0) {
            best = Some((a, b));
        }
    }
    best
}

fn covered(clean: &[char], blocks: &[(usize, usize)], name: &str, sequence: &[usize]) -> bool {
    let word = re(&format!(r"(?<![\w.>]){name}\b"));
    let mut writes = vec![];
    for &position in sequence {
        let Some(hit) = word.match_at(clean, position) else { return false };
        if is_write(clean, hit[0].unwrap(), hit[1].unwrap()) {
            writes.push(position);
            continue;
        }
        if !writes.iter().any(|&w| matches!(block_of(blocks, w), Some(b) if b.0 <= position && position < b.1)) {
            return false;
        }
    }
    true
}

pub fn loops_of(clean: &[char], opening: usize, end: usize) -> Vec<(usize, usize)> {
    let mut result = vec![];
    let region = slice(clean, opening, end);
    for lp in re(r"\b(?:do|while|for)\b").find_all(region) {
        let mut at = opening + lp[1].unwrap();
        let word = slice(region, lp[0].unwrap(), lp[1].unwrap());
        if word != &cs("do")[..] {
            while at < end && py_isspace(clean[at]) {
                at += 1;
            }
            if at >= end || clean[at] != '(' {
                continue;
            }
            let Some(stop) = close_paren(clean, at).filter(|&s| s != 0) else { continue };
            at = stop;
        }
        while at < end && py_isspace(clean[at]) {
            at += 1;
        }
        if at < end && clean[at] == '{' {
            if let Some(last) = close(clean, at, '{', '}').filter(|&s| s != 0) {
                result.push((at + 1, last - 1));
            }
        }
    }
    result
}

#[allow(clippy::too_many_arguments)]
pub fn dead(clean: &[char], end: usize, blocks: &[(usize, usize)], loops: &[(usize, usize)], name: &str, stop: usize, start: usize) -> bool {
    dead_at(clean, blocks, loops, name, &mentions(clean, name, 0, end), stop, start)
}

fn dead_at(clean: &[char], blocks: &[(usize, usize)], loops: &[(usize, usize)], name: &str, occurrences: &[usize], stop: usize, start: usize) -> bool {
    let later = &occurrences[occurrences.partition_point(|&p| p < stop)..];
    let inner = loops.iter().filter(|lp| lp.0 <= start && start < lp.1).min_by_key(|lp| lp.1 - lp.0);
    if let Some(lp) = inner {
        let within = &later[..later.partition_point(|&p| p < lp.1)];
        let wrap = &occurrences[occurrences.partition_point(|&p| p < lp.0)..occurrences.partition_point(|&p| p < start)];
        covered(clean, blocks, name, &[within, wrap].concat()) && covered(clean, blocks, name, later)
    } else {
        covered(clean, blocks, name, later)
    }
}

fn spans_of(clean: &[char], hit: &[Option<usize>]) -> Vec<(usize, usize)> {
    let (v0, v1) = span(hit, 3);
    let text = slice(clean, v0, v1);
    let lead = text.len() - lstrip(text).len();
    let trimmed = (v0 + lead, v1 - (text.len() - rstrip(text).len()));
    let mut spans = vec![];
    if hit[4].is_some() {
        spans.push(trimmed);
    }
    let stripped = strip(text);
    let found = binary_operators(stripped);
    if found.len() == 1 {
        let (position, operator) = &found[0];
        let oplen = operator.chars().count();
        let base = trimmed.0;
        let left = slice(stripped, 0, *position);
        let right = slice_from(stripped, position + oplen);
        spans.push((base, base + rstrip(left).len()));
        spans.push((base + position + oplen + (right.len() - lstrip(right).len()), trimmed.1));
    }
    spans
}

fn spread(count: usize, limit: usize) -> Vec<usize> {
    let take = count.min(limit);
    if count <= 8 || take == 0 {
        return (0..take).collect();
    }
    let mut ordered = vec![0];
    let mut seen = HashSet::from([0]);
    let mut divisions = 2;
    while ordered.len() < take {
        for boundary in (1..divisions).step_by(2) {
            let index = boundary * count / divisions;
            if seen.insert(index) {
                ordered.push(index);
                if ordered.len() == take {
                    break;
                }
            }
        }
        divisions *= 2;
    }
    ordered
}

#[derive(Clone, Copy, Eq, Hash, PartialEq)]
struct Stage<'a> {
    start: usize,
    operand_start: usize,
    operand_end: usize,
    local: &'a str,
    pointer: bool,
}

impl Stage<'_> {
    fn render(self, source: &[char], clean: &[char]) -> Text {
        let Self { start, operand_start, operand_end, local, pointer } = self;
        let operand = txt(&clean[operand_start..operand_end]);
        let stage = if pointer { format!("{local} = (void *) {operand};") } else { format!("{local} = {operand};") };
        let read = if pointer { format!("(u32) {local}") } else { local.to_string() };
        let mut text = Vec::with_capacity(source.len() + stage.len() + read.len() + 1);
        text.extend_from_slice(&source[..start]);
        text.extend(stage.chars());
        text.push(' ');
        text.extend_from_slice(&source[start..operand_start]);
        text.extend(read.chars());
        text.extend_from_slice(&source[operand_end..]);
        text
    }
}

fn replace_first(t: &[char], old: &[char], new: &[char]) -> Text {
    if old.is_empty() {
        return [new, t].concat();
    }
    match (0..t.len().saturating_sub(old.len() - 1)).find(|&i| t[i..].starts_with(old)) {
        Some(i) => [&t[..i], new, &t[i + old.len()..]].concat(),
        None => t.to_vec(),
    }
}

fn find_all_names(re_: &crate::pyre::Regex, t: &[char], g: usize) -> Vec<Text> {
    re_.find_all(t).iter().map(|m| group(t, m, g).to_vec()).collect()
}

#[allow(clippy::too_many_arguments)]
fn reuse_initialized_load(source: &[char], clean: &[char], opening: usize, end: usize, blocks: &[(usize, usize)], integers: &[Text]) -> Out {
    let body = slice(clean, opening, end);
    if re(r"\b(?:volatile|asm|__asm__|goto)\b").search(clean, 0).is_some() || re_m(r"^\s*#").search(source, 0).is_some() {
        return vec![];
    }
    let mut results = vec![];
    let head_re = re(&format!(
        r"\s*(s32|int)\s+({IDENT})\s*=\s*(\*\s*\(\s*u16\s*\*\s*\)\s*\(\s*{IDENT}\s*\+\s*(?:0[xX][0-9a-fA-F]+|[0-9]+)\s*\))\s*;"));
    let declaration = re(&format!(r"\s*(?:s32|u32|int)\s+{IDENT}\s*=\s*(?:{IDENT}|(?:0[xX][0-9a-fA-F]+|[0-9]+))\s*;"));
    for &(begin, stop) in blocks {
        if begin == opening || stop >= end {
            continue;
        }
        let region = slice(clean, begin + 1, stop);
        let Some(head) = head_re.match_at(region, 0) else { continue };
        let old = group(region, &head, 2).to_vec();
        let (h0, h1) = span(&head, 0);
        let (h3s, h3e) = span(&head, 3);
        let start = begin + 1 + h0;
        let declaration_end = begin + 1 + h1;
        let mut insertion = declaration_end;
        loop {
            let cut = &clean[..stop.min(clean.len())];
            match declaration.match_at(cut, insertion) {
                Some(m) => insertion = m[1].unwrap(),
                None => break,
            }
        }
        let init_region = slice(clean, declaration_end, insertion);
        let mut missing = false;
        for m in re(&format!(r"=\s*({IDENT})\s*;")).find_all(init_region) {
            let name = txt(group(init_region, &m, 1));
            if re(&format!(r"\b(?:s8|u8|s16|u16|s32|u32|int)\s+{name}\b")).search(slice(clean, opening, start), 0).is_none() {
                missing = true;
                break;
            }
        }
        if missing {
            continue;
        }
        let old_s = txt(&old);
        for local in integers {
            let local_s = txt(local);
            let pattern = re_m(&format!(r"^\s*(?:register\s+)?(?:s32|int)\s+{local_s}\s*;"));
            let prefix = slice(clean, opening + 1, start);
            let declarations = pattern.find_all(prefix);
            if local == &old || declarations.len() != 1 {
                continue;
            }
            let declared_at = opening + 1 + declarations[0][0].unwrap();
            let scope = block_of(blocks, declared_at);
            let ok_scope = matches!(scope, Some(s) if s.0 <= start && start < s.1);
            if !ok_scope || re(&format!(r"\b(?:s8|u8|s16|u16|s32|u32|int|char)\s+{local_s}\b")).find_all(body).len() != 1 {
                continue;
            }
            let prefix = super::wave3_m_util::sub(&pattern, &[], prefix, 0);
            let word = re(&format!(r"(?<![\w.>]){local_s}\b"));
            if word.search(&prefix, 0).is_some()
                || re(&format!(r"(?<![\w.>])(?:{old_s}|{local_s})\b")).search(slice(clean, declaration_end, insertion), 0).is_some()
                || word.search(slice(region, h3s, h3e), 0).is_some()
            {
                continue;
            }
            if re(&format!(r"(?&)\s*{local_s}\b|(?&)\s*{old_s}\b")).search(body, 0).is_some() {
                continue;
            }
            let after = slice(clean, insertion, stop);
            let Some(overwrite) = re(&format!(r"(?<![\w.>]){local_s}\s*=\s*[^;{{}}]*;")).search(after, 0) else { continue };
            let (os, oe) = span(&overwrite, 0);
            let before = &after[..os];
            let tail = &after[oe..];
            let old_word = re(&format!(r"(?<![\w.>]){old_s}\b"));
            if word.search(before, 0).is_some() || old_word.search(tail, 0).is_some() || old_word.search(before, 0).is_none() {
                continue;
            }
            let ow = &after[os..oe];
            let eq = ow.iter().position(|c| *c == '=').unwrap();
            if word.search(&ow[eq + 1..], 0).is_some() {
                continue;
            }
            if re(&format!(r"\b(?:s32|int|u32)\s+{old_s}\b")).find_all(body).len() != 1 {
                continue;
            }
            let rewritten = super::wave3_m_util::sub(&old_word, local, slice(source, insertion, insertion + oe), 0);
            let seg_region = slice(source, start, declaration_end);
            let seg = slice(seg_region, h3s - h0, h3e - h0);
            let replacement0 = replace_first(seg_region, seg, &[]);
            let replacement = super::wave3_m_util::sub(&re(r"\s*=\s*;"), &cs(";"), &replacement0, 0);
            let mut candidate = slice(source, 0, start).to_vec();
            candidate.extend(replacement);
            candidate.extend_from_slice(slice(source, declaration_end, insertion));
            candidate.extend(cs("\n        "));
            candidate.extend_from_slice(local);
            candidate.extend(cs(" = "));
            candidate.extend_from_slice(slice(source, start + h3s - h0, start + h3e - h0));
            candidate.push(';');
            candidate.extend(rewritten);
            candidate.extend_from_slice(slice_from(source, insertion + oe));
            results.push((FAMILY.to_string(), candidate));
            if results.len() >= 4 {
                return results;
            }
        }
    }
    results
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Out {
    let Some(span_) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(opening) = (span_.0..span_.1.min(clean.len())).find(|&i| clean[i] == '{') else { return vec![] };
    let Some(end) = close(&clean, opening, '{', '}').filter(|&e| e != 0) else { return vec![] };
    let body = slice(&clean, opening, end);
    let integer_re = re_m(&format!(r"^[ \t]*(?:register\s+)?(?:(?:unsigned|signed)\s+)?(?:long|int|u32|s32)\s+({IDENT})\s*;"));
    let pointer_re = re_m(&format!(r"^[ \t]*(?:register\s+)?[A-Za-z_][\w ]*\*+[ \t]*({IDENT})\s*;"));
    let integers = find_all_names(&integer_re, body, 1);
    let pointers = find_all_names(&pointer_re, body, 1);
    let blocks = blocks_of(&clean, opening, end);
    let loops = loops_of(&clean, opening, end);
    let mut out = reuse_initialized_load(source, &clean, opening, end, &blocks, &integers);
    let index_key = format!("dead_local_stage.mentions\u{0}{}", txt(name));
    let mentions = crate::index::cached(source, &index_key, || {
        Rc::new(index_mentions(&clean[..end], integers.iter().chain(&pointers)))
    });
    let locals: Vec<_> = integers.iter().map(|name| (name, false)).chain(pointers.iter().map(|name| (name, true)))
        .map(|(name, pointer)| (txt(name), &mentions[name.as_slice()], pointer)).collect();
    let mut stages = Vec::new();
    let mut seen = HashSet::new();
    let assign = rx(&[&cs(&format!(r"([^=;{{}}]+?)\s*([-+*&|^]|<<|>>)?=(?!=)\s*([^;{{}}]+);\Z"))], 0);
    let leading = re(r"\s*(?:return|goto|case)\b");
    let loaded_re = re(r"\*\s*\(");
    let number = re(r"\(?\s*[-+]?\d[\w.]*\s*\)?\Z");
    for &(first, last) in &blocks {
        for (start, stop) in statements(&clean, first, last) {
            let cut = &clean[..stop.min(clean.len())];
            let Some(hit) = assign.match_at(cut, start) else { continue };
            if leading.match_at(slice(&clean, start, stop), 0).is_some() {
                continue;
            }
            let mut availability = vec![None; locals.len()];
            for (a, b) in spans_of(&clean, &hit) {
                let operand = slice(&clean, a, b);
                let stripped = strip_side(operand);
                let loaded = loaded_re.match_at(&stripped, 0).is_some() && binary_operators(&stripped).is_empty();
                if !(loaded || compound(operand)) || number.match_at(operand, 0).is_some() {
                    continue;
                }
                for (idx, (name, occurrences, pointer)) in locals.iter().enumerate() {
                    if *pointer && !loaded {
                        continue;
                    }
                    let available = *availability[idx].get_or_insert_with(|| {
                        let at = occurrences.partition_point(|&p| p < start);
                        occurrences.get(at).is_none_or(|&p| p >= stop)
                            && dead_at(&clean, &blocks, &loops, name, occurrences, stop, start)
                    });
                    if available {
                        let stage = Stage { start, operand_start: a, operand_end: b, local: name, pointer: *pointer };
                        if seen.insert(stage) {
                            stages.push(stage);
                        }
                    }
                }
            }
        }
    }

    let source_bytes: usize = source.iter().map(|c| c.len_utf8()).sum();
    let limit = (MAX_SOURCE_BYTES / source_bytes.max(1)).max(1).saturating_sub(out.len());
    let mut seen: HashSet<Text> = out.iter().map(|(_, text)| text.clone()).collect();
    for index in spread(stages.len(), limit) {
        let text = stages[index].render(source, &clean);
        if seen.insert(text.clone()) {
            out.push((FAMILY.to_string(), text));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "dead_local_stage_repairs.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn indexed_mentions_agree_with_the_liveness_pattern() {
        let source = cs("old = snow_old + input.old + input->old + old + old\u{96ea}; \u{96ea}old old;");
        let local = cs("old");
        let indexed = index_mentions(&source, [&local].into_iter());
        assert_eq!(indexed[local.as_slice()], mentions(&source, "old", 0, source.len()));
    }

    #[test]
    fn capped_spread_keeps_the_original_order_prefix() {
        assert_eq!(spread(7, 4), vec![0, 1, 2, 3]);
        assert_eq!(spread(20, 8), vec![0, 10, 5, 15, 2, 7, 12, 17]);
        for count in 0..100 {
            let all = spread(count, count);
            let half = count / 2;
            assert_eq!(spread(count, half), all[..half]);
            assert_eq!(all.iter().collect::<HashSet<_>>().len(), count);
        }
    }

    #[test]
    fn long_function_emits_only_the_sources_that_fit_the_budget() {
        let mut source = String::from("void fn(s32 n) {\n");
        for i in 0..48 {
            source.push_str(&format!("s32 staged_{i};\n"));
        }
        for i in 0..150 {
            source.push_str(&format!("result[{i}] |= n & 0xFF;\n"));
        }
        source.push_str(&"/* pad */\n".repeat(4_500));
        source.push_str("}\n");
        let out = variants(&cs(&source), &cs("fn"));
        assert_eq!(out.len(), MAX_SOURCE_BYTES / source.len());
        assert!(txt(&out[0].1).contains("staged_0 = "));
        let mut positions = HashSet::new();
        for (family, text) in out {
            assert_eq!(family, FAMILY);
            let child = txt(&text);
            positions.insert(child.find(" = n & 0xFF; result").expect("whole operand staged"));
        }
        assert!(positions.len() > 30, "sample candidate sites throughout the body");
    }
}
