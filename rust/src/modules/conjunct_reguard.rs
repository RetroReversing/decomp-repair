//! conjunct_reguard.py: `if (a && v < 0) { switch (v) ...` with the last test of the condition written again before the switch.
use super::csource::strip;
use super::integer_repair_support::{view, IDENT};
use super::pattern_repairs::{close, close_paren, finditer, group, re, slice};
use super::cs;

type Text = Vec<char>;
const FAMILY: &str = "conjunct_reguard";
const LIMIT: usize = 8;

/// `_last_conjunct(condition)`: the span after the last top-level `&&`, `None` (also for a top-level `||` or `?`).
fn last_conjunct(condition: &[char]) -> Option<(usize, usize)> {
    let (mut depth, mut last) = (0i64, None);
    for hit in finditer(&re(r"[()\[\]]|&&|\|\||\?"), condition, 0, condition.len()) {
        let token = slice(condition, hit[0].unwrap(), hit[1].unwrap());
        if token == ['('] || token == ['['] {
            depth += 1;
        }
        if token == [')'] || token == [']'] {
            depth -= 1;
        }
        if depth != 0 {
            continue;
        }
        if token == ['|', '|'] || token == ['?'] {
            return None;
        }
        if token == ['&', '&'] {
            last = hit[1];
        }
    }
    last.map(|l| (l, condition.len()))
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let mut out = vec![];
    let ifre = re(r"\bif\s*\(");
    let region = slice(clean, part.opening, part.end);
    let (block_re, switch_re, body_re, stop_re) = (re(r"\s*\{\s*"), re(&format!(r"switch\s*\(\s*({IDENT})\s*\)")), re(r"\s*\{"), re(r"\s*\}"));
    let (bad_guard, ) = (re(&format!(r"\+\+|--|(?<![=!<>])=(?!=)|\b{IDENT}\s*\(")), );
    for hit in finditer(&ifre, region, 0, region.len()) {
        let paren = part.opening + hit[1].unwrap() - 1;
        let Some(cond_end) = close_paren(clean, paren) else { continue };
        let Some(block) = block_re.match_at(clean, cond_end) else { continue };
        let block_end = block[1].unwrap();
        let Some(switch) = switch_re.match_at(clean, block_end) else { continue };
        let Some(span) = last_conjunct(slice(clean, paren + 1, cond_end - 1)) else { continue };
        let guard = strip(slice(source, paren + 1 + span.0, paren + 1 + span.1)).to_vec();
        let sname = group(clean, &switch, 1);
        let reads = re(&format!(r"(?<![\w.>]){}\b", sname.iter().collect::<String>()));
        if bad_guard.search(&guard, 0).is_some() || reads.search(&guard, 0).is_none() {
            continue;
        }
        let switch_start = switch[0].unwrap();
        let Some(open) = clean[switch_start..].iter().position(|&c| c == '(').map(|p| p + switch_start) else { continue };
        let Some(after) = close_paren(clean, open) else { continue };
        let Some(body) = body_re.match_at(clean, after) else { continue };
        let Some(stop) = close(clean, body[1].unwrap() - 1, '{', '}') else { continue };
        if stop_re.match_at(clean, stop).is_none() {
            continue;
        }
        let mut text = source[..block_end].to_vec();
        text.extend(cs("if ("));
        text.extend(guard);
        text.extend(cs(") "));
        text.extend_from_slice(&source[block_end..]);
        out.push((cs(FAMILY), text));
    }
    out.truncate(LIMIT);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    match name {
        "conjunct_reguard.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
