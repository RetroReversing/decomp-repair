//! zero_guard_while.py: a guard on a register known to hold zero before a counted `do`, written as a `while` with the counter zeroed
//! first (and, as a second child, without the guard). Complete for every argument.
use super::csource::{blank, find};
use super::pattern_repairs::{close, close_paren, re, re_m, slice, slice_from};
use super::wave3_m_util::{grp, strip};
use super::cs;

type Text = Vec<char>;

const FAMILY: &str = "zero_guard_while";
const UNGUARDED: &str = "zero_guard_while_unguarded";
const IDENT: &str = r"[A-Za-z_]\w*";

fn norm(t: &[char]) -> Text { t.iter().copied().filter(|&c| !crate::scan::py_isspace(c)).collect() }

/// `_split_less(condition)`: `a < b` at the top level, `(a, b)` stripped.
fn split_less(c: &[char]) -> Option<(Text, Text)> {
    let mut depth = 0i64;
    for (i, &ch) in c.iter().enumerate() {
        depth += (ch == '(' || ch == '[') as i64 - (ch == ')' || ch == ']') as i64;
        let next = c.get(i + 1).copied();
        let prev = if i > 0 { Some(c[i - 1]) } else { None };
        if depth == 0 && ch == '<' && next != Some('<') && next != Some('=') && prev != Some('<') {
            return Some((strip(&c[..i]).to_vec(), strip(&c[i + 1..]).to_vec()));
        }
    }
    None
}

fn cat(parts: &[&[char]]) -> Text { parts.iter().flat_map(|p| p.iter().copied()).collect() }

/// `variants(source, name)`. Complete.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(span) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let mut result: Vec<(Text, Text)> = vec![];
    let region = slice(&clean, span.0, span.1);
    let (do_re, tail_re, after_re, block_re) = (re_m(r"^[ \t]*do\s*\{"), re(r"\s*while\s*\("), re(r"\s*;\s*\}"), re(r"\s*\{"));
    let zero_re = re_m(&format!(r"^[ \t]*({IDENT})\s*=\s*0\s*;[ \t]*\n"));
    let jump = re(r"\b(?:continue|goto)\b");
    for guard in re_m(r"^([ \t]*)if\s*\(").find_all(region) {
        let at = span.0 + guard[0].unwrap();
        let ind = grp(region, &guard, 1).unwrap().to_vec();
        let open_paren = span.0 + guard[1].unwrap() - 1;
        let Some(end) = close_paren(&clean, open_paren) else { continue };
        let Some(parts) = split_less(slice(&clean, open_paren + 1, end - 1)) else { continue };
        let Some(block) = block_re.match_at(slice_from(&clean, end), 0) else { continue };
        let brace = end + block[1].unwrap() - 1;
        let Some(block_end) = close(&clean, brace, '{', '}') else { continue };
        let inner = slice(&clean, brace + 1, block_end);
        let Some(d) = do_re.search(inner, 0) else { continue };
        let prelude_end = brace + 1 + d[0].unwrap();
        let prelude = slice(source, brace + 1, prelude_end);
        let do_brace = brace + 1 + d[1].unwrap() - 1;
        let body_end = close(&clean, do_brace, '{', '}');
        let tail = match body_end { Some(b) if b != 0 => tail_re.match_at(slice_from(&clean, b), 0), _ => None };
        let (Some(tail), Some(body_end)) = (tail, body_end) else { continue };
        let test_open = body_end + tail[1].unwrap() - 1;
        let test_end = close_paren(&clean, test_open);
        let after = match test_end { Some(t) if t != 0 => after_re.match_at(slice_from(&clean, t), 0), _ => None };
        let (Some(after), Some(test_end)) = (after, test_end) else { continue };
        if test_end + after[1].unwrap() != block_end { continue; }
        let test = slice(&clean, test_open + 1, test_end - 1);
        let Some(test_parts) = split_less(test) else { continue };
        if norm(&test_parts.1) != norm(&parts.1) { continue; }
        let Some(zero) = zero_re.search(prelude, 0) else { continue };
        let counter = grp(prelude, &zero, 1).unwrap().to_vec();
        let word = |t: &[char]| re(&format!(r"(?<![\w.>]){}\b", counter.iter().collect::<String>())).search(t, 0).is_some();
        if !word(&test_parts.0) || word(&parts.0) { continue; }
        let inside = slice(&clean, do_brace + 1, body_end - 1);
        if jump.search(inside, 0).is_some() { continue; }
        let rest = cat(&[&prelude[..zero[0].unwrap()], &prelude[zero[1].unwrap()..]]);
        let body = slice(source, do_brace + 1, body_end - 1);
        let test_text = strip(slice(source, test_open + 1, test_end - 1)).to_vec();
        let counter_zero = cat(&[&counter, &cs(" = 0;")]);
        let guarded = cat(&[&counter_zero, &cs("\n"), &ind, slice(source, at + ind.len(), end), &cs("\n"), &ind, &cs("{"), &rest, &ind, &cs("  while ("), &test_text,
            &cs(")\n"), &ind, &cs("  {"), body, &cs("}\n"), &ind, &cs("}")]);
        let mut rest_stripped = rest.clone();
        while rest_stripped.last().map_or(false, |&c| crate::scan::py_isspace(c)) { rest_stripped.pop(); }
        let unguarded = cat(&[&counter_zero, &rest_stripped, &cs("\n"), &ind, &cs("while ("), &test_text, &cs(")\n"), &ind, &cs("{"), body, &cs("}")]);
        let head = &source[..at + ind.len()];
        let stop = slice_from(source, block_end);
        result.push((cs(FAMILY), cat(&[head, &guarded, stop])));
        result.push((cs(UNGUARDED), cat(&[head, &unguarded, stop])));
    }
    result.truncate(6);
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "zero_guard_while.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
