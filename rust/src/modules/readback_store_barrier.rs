//! readback_store_barrier.py: a store put between a member's store and the statement that reads that member back.
use super::csource::{blank, find, strip};
use super::{cs, rx};

type Text = Vec<char>;

const LIMIT: usize = 6;

fn contains(t: &[char], sub: &[char]) -> bool {
    sub.is_empty() || t.windows(sub.len()).any(|w| w == sub)
}

struct Store {
    indent: Text,
    lhs: Text,
    rhs: Text,
}

fn store(line: &[char]) -> Option<Store> {
    let re = rx(
        &[&cs(r"^([ \t]*)([^;{}=\n]*?[^;{}=!<>\s][^;{}=\n]*?)\s*=(?!=)\s*([^;{}\n]+);[ \t]*$")],
        0,
    );
    let m = re.match_at(line, 0)?;
    let lhs = &line[m[4].unwrap()..m[5].unwrap()];
    let mut end = lhs.len();
    while end > 0 && crate::scan::py_isspace(lhs[end - 1]) {
        end -= 1;
    }
    let last = if end > 0 { Some(lhs[end - 1]) } else { None };
    if let Some(c) = last {
        if "-+*/%&|^<>!".contains(c) {
            return None;
        }
    }
    if rx(&[&cs(r"\s*(?:return|if|while|for|else)\b")], 0).match_at(line, 0).is_some() {
        return None;
    }
    Some(Store {
        indent: line[m[2].unwrap()..m[3].unwrap()].to_vec(),
        lhs: lhs.to_vec(),
        rhs: line[m[6].unwrap()..m[7].unwrap()].to_vec(),
    })
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(span) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let split = |t: &[char]| -> Vec<Text> { t.split(|&c| c == '\n').map(|x| x.to_vec()).collect() };
    let lines = split(&source[span.0..span.1]);
    let cleans = split(&clean[span.0..span.1]);
    let call = rx(&[&cs(r"\b(?!M2C_(?:FIELD|BITWISE)\b)[A-Za-z_]\w*\s*\(")], 0);
    let mut out: Vec<Text> = vec![];
    if lines.len() >= 3 {
        for i in 0..lines.len() - 2 {
            let (Some(a), Some(b), Some(c)) = (store(&cleans[i]), store(&cleans[i + 1]), store(&cleans[i + 2])) else {
                continue;
            };
            if call.search(&a.rhs, 0).is_some() || call.search(&b.rhs, 0).is_some() {
                continue;
            }
            if a.indent != b.indent || b.indent != c.indent {
                continue;
            }
            let (lhs0, lhs1) = (strip(&a.lhs), strip(&b.lhs));
            if lhs0 == lhs1 || !contains(&c.rhs, lhs1) || contains(&a.rhs, lhs1) || contains(lhs0, lhs1) || contains(lhs1, lhs0) {
                continue;
            }
            if contains(&b.rhs, lhs0) || contains(&c.rhs, lhs0) || contains(&c.lhs, lhs0) || contains(&b.lhs, lhs0) {
                continue;
            }
            let mut moved: Vec<&Text> = lines[..i].iter().collect();
            moved.push(&lines[i + 1]);
            moved.push(&lines[i]);
            moved.push(&lines[i + 2]);
            moved.extend(lines[i + 3..].iter());
            let mut t: Text = source[..span.0].to_vec();
            for (k, l) in moved.iter().enumerate() {
                if k > 0 {
                    t.push('\n');
                }
                t.extend_from_slice(l);
            }
            t.extend_from_slice(&source[span.1..]);
            out.push(t);
        }
    }
    let mut uniq: Vec<Text> = vec![];
    for t in out {
        if !uniq.contains(&t) {
            uniq.push(t);
        }
    }
    uniq.into_iter().take(LIMIT).map(|t| (cs("readback_store_barrier"), t)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "readback_store_barrier.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
