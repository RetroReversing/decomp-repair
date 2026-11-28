//! tail_statement_into_arms.py: a statement after an if/else, copied into both arms.
use super::csource::{blank, find};
use super::pattern_repairs::{close, re, rstrip};
use super::cs;

type Text = Vec<char>;
const FAMILY: &str = "tail_statement_into_arms";
const LIMIT: usize = 8;

fn find_from(t: &[char], ch: char, from: usize) -> Option<usize> {
    (from..t.len()).find(|&i| t[i] == ch)
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(span) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let opening: isize = (span.0..span.1.min(clean.len())).find(|&i| clean[i] == '{').map_or(-1, |i| i as isize);
    let (else_end, other_re, tail_re, keyword) = (
        re(r"\belse\s*$"),
        re(r"\s*else\s*\{"),
        re(r"(?P<space>\s*)(?P<statement>[^;{}]+;)\s*\}"),
        re(r"(?:return|break|continue|goto|if|else|for|while|do|switch|case|default)\b"),
    );
    let mut result = vec![];
    for found in re(r"(?<![\w.])if\s*\(").find_all(&clean[..span.1.min(clean.len())]) {
        let (fs, fe) = (found[0].unwrap(), found[1].unwrap());
        if (fs as isize) < opening {
            continue;
        }
        let Some(condition) = close(&clean, fe - 1, '(', ')') else { continue };
        let Some(first) = find_from(&clean, '{', condition) else { continue };
        if !super::csource::strip(&clean[condition..first]).is_empty() || else_end.search(&clean[..fs], 0).is_some() {
            continue;
        }
        let Some(first_end) = close(&clean, first, '{', '}') else { continue };
        let Some(other) = other_re.match_at(&clean[first_end..], 0) else { continue };
        let second = first_end + other[1].unwrap() - 1;
        let Some(second_end) = close(&clean, second, '{', '}') else { continue };
        let rest = &clean[second_end..];
        let Some(tail) = tail_re.match_at(rest, 0) else { continue };
        let (sa, sb) = (tail[4].unwrap(), tail[5].unwrap());
        if keyword.match_at(&rest[sa..sb], 0).is_some() {
            continue;
        }
        let (a, b) = (second_end + sa, second_end + sb);
        let statement = &source[a..b];
        let mut text = rstrip(&source[..first_end - 1]).to_vec();
        text.extend(cs("\n    "));
        text.extend_from_slice(statement);
        text.extend(cs("\n    "));
        text.extend_from_slice(rstrip(&source[first_end - 1..second_end - 1]));
        text.extend(cs("\n    "));
        text.extend_from_slice(statement);
        text.extend(cs("\n    "));
        text.extend_from_slice(&source[second_end - 1..second_end]);
        text.extend_from_slice(&source[b..]);
        result.push((cs(FAMILY), text));
        if result.len() >= LIMIT {
            break;
        }
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    match name {
        "tail_statement_into_arms.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
