//! shift_pair_sign_cast.py: m2c's sign-extracting shift pair `((s32) (x << L)) >> R` written as the signed cast it was.
use super::{cs, rx};
use std::collections::HashSet;

const FAMILY: &str = "shift_pair_sign_cast";
const LIMIT: usize = 8;

fn grp<'a>(t: &'a [char], c: &[Option<usize>], n: usize) -> Option<&'a [char]> {
    match (c[2 * n], c[2 * n + 1]) {
        (Some(a), Some(b)) => Some(&t[a..b]),
        _ => None,
    }
}

fn join(parts: &[&[char]]) -> Vec<char> {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

fn unsigned_words(text: &[char]) -> HashSet<Vec<char>> {
    let re = rx(&[&cs(r"\bu32\s+\**\s*([A-Za-z_]\w*)\s*[;\[=,)]")], 0);
    re.find_all(text).iter().map(|m| grp(text, m, 1).unwrap().to_vec()).collect()
}

/// `int(s, 0)` for the `0x[0-9A-Fa-f]+|\d+` the pattern admits, saturating at u128::MAX (only compared against 16 and
/// 24). `None`: Python raises (a decimal with a leading zero and a nonzero value).
fn int0(s: &[char]) -> Option<u128> {
    let st: String = s.iter().collect();
    if let Some(h) = st.strip_prefix("0x") {
        return Some(u128::from_str_radix(h, 16).unwrap_or(u128::MAX));
    }
    let v = st.parse::<u128>().unwrap_or(u128::MAX);
    if st.len() > 1 && st.starts_with('0') && st.chars().any(|c| c != '0') {
        return None;
    }
    Some(v)
}

/// `variants(source, name=None, header=None)`. `None`: Python raises (`int('010', 0)`).
pub fn variants(source: &[char], header: Option<&[char]>) -> Option<Vec<(Vec<char>, Vec<char>)>> {
    let both = join(&[header.unwrap_or(&[]), &cs("\n"), source]);
    let words = unsigned_words(&both);
    let num = r"(0x[0-9A-Fa-f]+|\d+)";
    let pair = rx(&[&cs(r"\(\(\(s32\) \((\(u32\) [A-Za-z_]\w*|[A-Za-z_]\w*) << "), &cs(num), &cs(r"\)\) >> "), &cs(num), &cs(r"\)")], 0);
    let mut sites: Vec<(usize, usize, Vec<char>)> = vec![];
    for m in pair.find_all(source) {
        let x = grp(source, &m, 1).unwrap();
        let left = int0(grp(source, &m, 2).unwrap())?;
        let right = int0(grp(source, &m, 3).unwrap())?;
        let cast = match right {
            24 => "s8",
            16 => "s16",
            _ => continue,
        };
        if !(0 < left && left < right) {
            continue;
        }
        if !x.starts_with(&cs("(u32) ")) && !words.contains(x) {
            continue;
        }
        let down = (right - left).to_string();
        let inner = join(&[x, &cs(" >> "), &cs(&down)]);
        sites.push((m[0].unwrap(), m[1].unwrap(), join(&[&cs("(("), &cs(cast), &cs(") ("), &inner, &cs("))")])));
    }
    if sites.is_empty() {
        return Some(vec![]);
    }
    let apply = |chosen: &[&(usize, usize, Vec<char>)]| -> Vec<char> {
        let mut text = source.to_vec();
        let mut c: Vec<_> = chosen.to_vec();
        c.sort_by(|x, y| y.cmp(x));
        for (a, b, new) in c {
            text = join(&[&text[..*a], new, &text[*b..]]);
        }
        text
    };
    let mut out: Vec<Vec<char>> = sites.iter().map(|s| apply(&[s])).collect();
    if sites.len() > 1 {
        out.push(apply(&sites.iter().collect::<Vec<_>>()));
    }
    Some(out.into_iter().take(LIMIT).map(|t| (cs(FAMILY), t)).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "shift_pair_sign_cast.variants" => {
            let header = if a[2] == "none" { None } else { Some(text(a[2])) };
            Some(variants(&text(a[0]), header.as_deref()).map_or("ni".into(), |r| list(&r, |(f, t)| tuple(&[s(f), s(t)]))))
        }
        _ => None,
    }
}
