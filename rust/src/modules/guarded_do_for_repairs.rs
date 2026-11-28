//! guarded_do_for_repairs.py: m2c's `if (i < n) { do { ... i++; } while (i < n); }` written back as the `for` loop it came from.
use super::csource::{blank, find, strip as strip_ws, sub};
use super::pattern_repairs::{close, close_paren, group, re, rstrip, span};
use super::wave6m_util::*;

const FAMILY: &str = "guarded_do_for";
const IDENT: &str = r"[A-Za-z_]\w*";

fn norm(text: &[char]) -> Text {
    sub(&re(r"\s+"), text, &[])
}

/// `_step(text)`: the counter a trailing `i++;` / `++i;` / `i += 1;` / `i = i + 1;` steps, and where the statement starts.
fn step(text: &[char]) -> Option<(Text, usize)> {
    for p in [format!(r"({IDENT})\s*\+\+\s*;\s*$"), format!(r"\+\+\s*({IDENT})\s*;\s*$"), format!(r"({IDENT})\s*\+=\s*1\s*;\s*$")] {
        if let Some(h) = re(&format!(r"(?<![\w.>]){p}")).search(text, 0) {
            return Some((group(text, &h, 1).to_vec(), h[0].unwrap()));
        }
    }
    let h = re(&format!(r"(?<![\w.>])({IDENT})\s*=\s*\1\s*\+\s*1\s*;\s*$")).search(text, 0)?;
    Some((group(text, &h, 1).to_vec(), h[0].unwrap()))
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(sp) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let mut result = vec![];
    let region = &clean[sp.0..sp.1];
    let head = re(r"\bif\s*\(");
    let open_re = re(r"\s*\{\s*do\s*\{");
    let tail_re = re(r"\s*while\s*\(");
    let after_re = re(r"\s*;\s*\}");
    let flow_re = re(r"\b(?:continue|goto)\b");
    for guard in head.find_all(region) {
        let (g0, g1) = span(&guard, 0);
        let at = sp.0 + g0;
        let Some(end) = close_paren(&clean, sp.0 + g1 - 1) else { continue };
        let condition = &clean[sp.0 + g1..end - 1];
        let Some(opening) = open_re.match_at(&clean[end.min(clean.len())..], 0) else { continue };
        let brace = end + opening[1].unwrap() - 1;
        let body_end = close(&clean, brace, '{', '}').filter(|&e| e != 0);
        let tail = body_end.and_then(|be| tail_re.match_at(&clean[be.min(clean.len())..], 0));
        let (Some(body_end), Some(tail)) = (body_end, tail) else { continue };
        let test_open = body_end + tail[1].unwrap() - 1;
        let test_end = close_paren(&clean, test_open).filter(|&e| e != 0);
        let after = test_end.and_then(|te| after_re.match_at(&clean[te.min(clean.len())..], 0));
        let (Some(test_end), Some(after)) = (test_end, after) else { continue };
        if norm(&clean[test_open + 1..test_end - 1]) != norm(condition) {
            continue;
        }
        let inside = &clean[brace + 1..body_end - 1];
        let Some((counter, step_at)) = step(inside) else { continue };
        let cs: String = counter.iter().collect();
        if re(&format!(r"(?<![\w.>]){cs}\b")).search(condition, 0).is_none() {
            continue;
        }
        if flow_re.search(inside, 0).is_some() {
            continue;
        }
        let body = rstrip(&source[brace + 1..brace + 1 + step_at]);
        let stop = test_end + after[1].unwrap();
        let cond_src = strip_ws(&source[sp.0 + g1..end - 1]);
        let loop_ = cat(&[&chars("for (; "), cond_src, &chars("; "), &counter, &chars("++) {\n"), body, &chars("\n}")]);
        result.push((FAMILY.to_string(), cat(&[&source[..at], &loop_, &source[stop.min(source.len())..]])));
    }
    result.truncate(3);
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::text;
    match name {
        "guarded_do_for_repairs.variants" => Some(encode_variants(Some(variants(&text(a[0]), &text(a[1]))))),
        _ => None,
    }
}
