//! default_alias_label_reset.py: a switch's run of empty `case N:` labels in front of `default:` removed, with and
//! without the label just below the lowest remaining case.
use super::csource::{blank, find};
use super::pattern_repairs::{close, finditer, group, py_int, re, slice, span};

type Text = Vec<char>;

const FAMILY: &str = "default_alias_label_reset";
const LIMIT: usize = 8;
const NUMBER: &str = r"(?:0[xX][0-9a-fA-F]+|\d+)";

fn chars(s: &str) -> Text {
    s.chars().collect()
}

/// `int(text, 0)` (optional sign): `None` where Python raises (a decimal with leading zeros) or the value is out of range: keep Python.
pub fn int0(t: &[char]) -> Option<i128> {
    let (neg, d) = match t.first() {
        Some('-') => (true, &t[1..]),
        Some('+') => (false, &t[1..]),
        _ => (false, t),
    };
    let v = if d.len() > 1 && d[0] == '0' && (d[1] == 'x' || d[1] == 'X') {
        py_int(d, 16)?
    } else if d.len() > 1 && d[0] == '0' && d.iter().any(|&c| c != '0') {
        return None;
    } else {
        py_int(d, 10)?
    };
    Some(if neg { -v } else { v })
}

/// `variants(source, name)`; `None` when a case label is a decimal with leading zeros (`int(x, 0)` raises in Python).
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(sp) = find(source, name) else { return Some(vec![]) };
    let clean = blank(source);
    let run_re = re(&format!(
        r"(?P<run>(?:[ \t]*(?<![\w.])case[ \t]+{NUMBER}[ \t]*:[ \t]*\n(?:[ \t]*\n)*)+)(?P<indent>[ \t]*)(?<![\w.])default[ \t]*:"
    ));
    let switch_re = re(r"\bswitch\s*\([^{};]*\)\s*\{");
    let case_re = re(&format!(r"(?<![\w.])case\s+({NUMBER})\s*:"));
    let word = re(r"\bswitch\b");
    let mut out: Vec<Text> = vec![];
    for hit in finditer(&switch_re, &clean, sp.0, sp.1) {
        let open_at = hit[1].unwrap() - 1;
        let Some(stop) = close(&clean, open_at, '{', '}') else { continue };
        if stop == 0 {
            continue;
        }
        let block = slice(&clean, open_at + 1, stop - 1);
        if word.search(block, 0).is_some() {
            continue;
        }
        let Some(found) = run_re.search(block, 0) else { continue };
        let (rs, _) = span(&found, 1);
        let (is, _) = span(&found, 2);
        let run_at = open_at + 1 + rs;
        let default_at = open_at + 1 + is;
        let mut joined: Text = block[..rs].to_vec();
        joined.extend_from_slice(&block[found[1].unwrap()..]);
        let mut kept: Vec<i128> = vec![];
        for m in finditer(&case_re, &joined, 0, joined.len()) {
            kept.push(int0(group(&joined, &m, 1))?);
        }
        if kept.is_empty() {
            continue;
        }
        let mut a = source[..run_at.min(source.len())].to_vec();
        a.extend_from_slice(&source[default_at.min(source.len())..]);
        out.push(a);
        let low = *kept.iter().min().unwrap();
        if kept.len() >= 2 && low >= 1 && !kept.contains(&(low - 1)) {
            let mut b = source[..run_at.min(source.len())].to_vec();
            b.extend_from_slice(group(&clean, &found_abs(&found, open_at + 1), 2));
            b.extend_from_slice(&chars(&format!("case {}:\n\n", low - 1)));
            b.extend_from_slice(&source[default_at.min(source.len())..]);
            out.push(b);
        }
    }
    let mut uniq: Vec<Text> = vec![];
    for t in out {
        if !uniq.contains(&t) {
            uniq.push(t);
        }
    }
    uniq.truncate(LIMIT);
    Some(uniq.into_iter().map(|t| (FAMILY.to_string(), t)).collect())
}

/// A match found in a block, shifted to the whole text's positions.
fn found_abs(m: &[Option<usize>], off: usize) -> Vec<Option<usize>> {
    m.iter().map(|x| x.map(|v| v + off)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "default_alias_label_reset.variants" => {
            Some(variants(&text(a[0]), &text(a[1])).map_or("ni".into(), |r| list(&r, |(f, t)| tuple(&[s(&chars(f)), s(t)]))))
        }
        _ => None,
    }
}
