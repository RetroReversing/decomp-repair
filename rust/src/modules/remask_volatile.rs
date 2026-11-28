//! remask_volatile.py: a narrow global read that the target masks again: the game declared it `volatile`.
use super::csource::{blank, find, splitlines, starts_at, strip};
use super::{cs, rx};

type Text = Vec<char>;

const FAMILY: &str = "remask_volatile";

fn join(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

/// `int(text, 0)` as the Python reads the mask: `None` when Python would raise (a decimal with a leading zero and a non-zero
/// digit); a value too big for 64 bits is `Some(u64::MAX)` (never equal to a mask).
fn int0(t: &[char]) -> Option<u64> {
    let s: String = t.iter().collect();
    if let Some(h) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        return Some(u64::from_str_radix(h, 16).unwrap_or(u64::MAX));
    }
    if s.len() > 1 && s.starts_with('0') && s.chars().any(|c| c != '0') {
        return None;
    }
    Some(s.parse().unwrap_or(u64::MAX))
}

/// `_masked(asm)`: the globals whose narrow load the next instruction masks to its own width. `None`: the Python would raise
/// (`ValueError` from `int(..., 0)`), or a digit outside ASCII.
fn masked(asm: &[char]) -> Option<Vec<Text>> {
    let lines: Vec<&[char]> = splitlines(asm)
        .into_iter()
        .filter(|l| {
            let st = strip(l);
            !st.is_empty() && !(starts_at(st, 0, ".") || starts_at(st, 0, "glabel"))
        })
        .collect();
    let load = rx(&[&cs(r"\b(lhu|lbu)\s+\$(\w+)\s*,\s*%lo\(\s*([A-Za-z_]\w*)\s*\)\(\$\w+\)")], 0);
    let mut found: Vec<Text> = vec![];
    for w in lines.windows(2) {
        let (line, after) = (w[0], w[1]);
        let Some(m) = load.search(line, 0) else { continue };
        let g = |n: usize| &line[m[2 * n].unwrap()..m[2 * n + 1].unwrap()];
        let pat = rx(&[&cs(r"\bandi\s+\$\w+\s*,\s*\$"), g(2), &cs(r"\s*,\s*(0[xX][0-9A-Fa-f]+|\d+)")], 0);
        let Some(k) = pat.search(after, 0) else { continue };
        let digits = &after[k[2].unwrap()..k[3].unwrap()];
        if !digits.iter().all(|c| c.is_ascii_alphanumeric()) {
            return None;
        }
        let want: u64 = if g(1) == cs("lhu") { 0xFFFF } else { 0xFF };
        let v = int0(digits)?;
        if v == want && !found.iter().any(|f| f == g(3)) {
            found.push(g(3).to_vec());
        }
    }
    Some(found)
}

/// `variants(source, name, asm='')`: `[(family, child)]`; `None` where the Python raises or reads non-ASCII digits.
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some(span) = find(source, name) else { return Some(vec![]) };
    if asm.is_empty() {
        return Some(vec![]);
    }
    let clean = blank(source);
    let mut places = vec![];
    for symbol in masked(asm)?.into_iter().take(4) {
        let re = rx(
            &[
                &cs(r"(?m)^[ \t]*extern\s+(?=(?:(?:unsigned|signed)\s+)?(?:u8|u16|s8|s16|char|short)\s+"),
                &symbol,
                &cs(r"\s*;)"),
            ],
            0,
        );
        if let Some(d) = re.search(&clean[..span.0], 0) {
            places.push(d[1].unwrap());
        }
    }
    let apply = |offsets: &[usize]| {
        let mut text = source.to_vec();
        let mut o = offsets.to_vec();
        o.sort();
        for &at in o.iter().rev() {
            text = join(&[&text[..at], &cs("volatile "), &text[at..]]);
        }
        text
    };
    let mut result: Vec<(Text, Text)> = places.iter().map(|&at| (cs(FAMILY), apply(&[at]))).collect();
    if places.len() > 1 {
        result.push((cs(FAMILY), apply(&places)));
    }
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "remask_volatile.variants" => {
            Some(variants(&text(a[0]), &text(a[1]), &text(a[2])).map_or("ni".into(), |r| list(&r, |(f, t)| tuple(&[s(f), s(t)]))))
        }
        _ => None,
    }
}
