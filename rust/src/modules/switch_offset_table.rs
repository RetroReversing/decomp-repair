//! switch_offset_table.py: a sparse `switch` renumbered from zero so gcc emits a jump table.
//! `None` (`ni`) where Python's `int(x, 0)` raises (a decimal label with leading zeros) or a gap list would be absurdly long.
use super::csource::{blank, find, rfind_char, strip};
use super::default_alias_label_reset::int0;
use super::pattern_repairs::{close, finditer, re, re_m, slice, span};
use super::switch_range_repairs::ranges;
use super::cs;

type Text = Vec<char>;

const FAMILY: &str = "switch_offset_table";
const LIMIT: usize = 4;
const NUMBER: &str = r"-?(?:0[xX][0-9a-fA-F]+|\d+)";

fn num(s: i128) -> Text { cs(&s.to_string()) }

/// `variants(source, name, asm)`.
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some(sp) = find(source, name) else { return Some(vec![]) };
    if asm.is_empty() { return Some(vec![]); }
    let clean = blank(source);
    let found = ranges(asm)?;
    let opening = (sp.0..sp.1.min(clean.len())).find(|&i| clean[i] == '{');
    let end = opening.and_then(|o| close(&clean, o, '{', '}')).filter(|&e| e != 0);
    let checks: Vec<(i128, i128)> = found.into_iter().filter(|&(l, c)| l > 0 && c > 2).collect();
    let (Some(opening), Some(end)) = (opening, end) else { return Some(vec![]) };
    if checks.is_empty() { return Some(vec![]); }
    let switch_re = re(r"\bswitch\s*\(");
    let label_re = re(&format!(r"\bcase\s+({NUMBER})\s*:"));
    let alias_re = re(&format!(r"((?:\bcase\s+{NUMBER}\s*:\s*)+)(?=default\s*:)"));
    let default_m = re_m(r"^([ \t]*)default\s*:");
    let default_p = re(r"default\s*:");
    let case_m = re_m(r"^([ \t]*)case\b");
    let nested = re(r"\bswitch\b");
    let minus = re(&format!(r"-\s*(?:0[xX][0-9a-fA-F]+|\d+)\s*$"));
    let word = re(r"\w+\Z");
    let mut result: Vec<(Text, Text)> = vec![];
    for sw in finditer(&switch_re, &clean[opening..end], 0, end - opening) {
        let head = opening + sw[1].unwrap() - 1;
        let head_end = close(&clean, head, '(', ')').filter(|&c| c != 0);
        let from = head_end.unwrap_or(head);
        let block_open = (from..clean.len()).find(|&i| clean[i] == '{');
        let block_end = match (block_open, head_end) {
            (Some(b), Some(_)) => close(&clean, b, '{', '}').filter(|&c| c != 0),
            _ => None,
        };
        let (Some(block_open), Some(head_end), Some(block_end)) = (block_open, head_end, block_end) else { continue };
        let block = &clean[block_open..block_end];
        let expression = strip(slice(source, head + 1, head_end - 1));
        if nested.search(block, 0).is_some() || minus.search(expression, 0).is_some() { continue; }
        let default_start = match default_m.search(block, 0) {
            Some(m) => Some(m[0].unwrap()),
            None => default_p.search(block, 0).map(|m| m[0].unwrap()),
        };
        let Some(default_start) = default_start else { continue };
        if expression.is_empty() { continue; }
        let aliases = alias_re.search(block, 0);
        let alias_span = aliases.as_ref().map_or((0, 0), |a| span(a, 1));
        let labels = finditer(&label_re, block, 0, block.len());
        for &(start, count) in checks.iter().take(2) {
            let top = start + count - 1;
            let mut inside = vec![];
            let mut outside = vec![];
            
            for h in &labels {
                let (s, e) = span(h, 1);
                let v = int0(&block[s..e])?;
                if start <= v && v <= top { inside.push((h, v)); } else { outside.push(h); }
            }
            if outside.iter().any(|h| { let (a, b) = span(h, 0); !(alias_span.0 <= a && b <= alias_span.1) }) { continue; }
            let values: std::collections::BTreeSet<i128> = inside.iter().map(|&(_, v)| v).collect();
            if values.is_empty() || *values.iter().next().unwrap() != start || *values.iter().next_back().unwrap() != top { continue; }
            if top - start > 200000 { return None; }
            let gaps: Vec<i128> = (start..=top).filter(|v| !values.contains(v)).collect();
            let indent: Text = match case_m.search(block, 0) {
                Some(m) => block[span(&m, 1).0..span(&m, 1).1].to_vec(),
                None => cs("    "),
            };
            let mut edits: Vec<(usize, usize, Text)> = vec![];
            let mut new_expr: Text = if word.match_at(expression, 0).is_some() {
                expression.to_vec()
            } else {
                let mut v = cs("("); v.extend_from_slice(expression); v.push(')'); v
            };
            new_expr.extend(cs(" - "));
            new_expr.extend(num(start));
            edits.push((head + 1, head_end - 1, new_expr));
            for h in &outside { let (a, b) = span(h, 0); edits.push((block_open + a, block_open + b, vec![])); }
            for &(h, v) in &inside { let (a, b) = span(h, 1); edits.push((block_open + a, block_open + b, num(v - start))); }
            for where_ in ["end", "default"] {
                if gaps.is_empty() && where_ == "default" { continue; }
                let mut text = edits.clone();
                if !gaps.is_empty() {
                    let mut labels_text: Text = vec![];
                    for &v in &gaps { labels_text.extend_from_slice(&indent); labels_text.extend(cs("case ")); labels_text.extend(num(v - start)); labels_text.extend(cs(":\n")); }
                    if where_ == "end" {
                        let mut at = (rfind_char(source, '\n', block_end - 1) + 1) as usize;
                        if !strip(slice(source, at, block_end - 1)).is_empty() { at = block_end - 1; }
                        labels_text.extend_from_slice(&indent);
                        labels_text.extend(cs("    break;\n"));
                        text.push((at, at, labels_text));
                    } else {
                        let mut at = block_open + default_start;
                        let ls = (rfind_char(source, '\n', at) + 1) as usize;
                        if strip(slice(source, ls, at)).is_empty() { at = ls; }
                        text.push((at, at, labels_text));
                    }
                }
                text.sort_by(|x, y| (std::cmp::Reverse(x.0), std::cmp::Reverse(x.1)).cmp(&(std::cmp::Reverse(y.0), std::cmp::Reverse(y.1))));
                let mut out = source.to_vec();
                for (a, b, new) in &text {
                    let (a, b) = ((*a).min(out.len()), (*b).min(out.len()));
                    let mut o = out[..a].to_vec();
                    o.extend_from_slice(new);
                    o.extend_from_slice(&out[b..]);
                    out = o;
                }
                if out != source && !result.iter().any(|(_, t)| *t == out) { result.push((cs(FAMILY), out)); }
            }
        }
    }
    result.truncate(LIMIT);
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "switch_offset_table.variants" => Some(variants(&text(a[0]), &text(a[1]), &text(a[2])).map_or("ni".into(), |r| list(&r, |(f, t)| tuple(&[s(f), s(t)])))),
        _ => None,
    }
}
