//! Rust-only repair: `A + K - B` written `A + (K - B)`.
//!
//! GCC 2.7.2 keeps the source's grouping of a constant with a subtracted term, which orders the loads. Also from a
//! temporary holding `A + K` that the chain starts with. An N64 function on SN GCC 2.7.2: 910 -> 790.
use super::integer_repair_support::view;
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "constant_minus_regroup",
    families: &["constant_minus_regroup"],
    needs: &["source", "name"],
    order: 187,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "constant_minus_regroup";

/// An expression's top-level additive terms: (operator before it, start, end) in `text`.
fn terms(text: &[char]) -> Vec<(char, usize, usize)> {
    let mut out = vec![];
    let (mut depth, mut start, mut operator, mut i) = (0i32, 0, '+', 0);
    while i < text.len() {
        match text[i] {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            ' ' if depth == 0 && i + 2 < text.len() && matches!(text[i + 1], '+' | '-') && text[i + 2] == ' ' => {
                out.push((operator, start, i));
                operator = text[i + 1];
                start = i + 3;
                i += 2;
            }
            // a looser operator: not a plain additive chain
            '?' | '<' | '&' | '|' | '^' | '=' if depth == 0 => return vec![],
            _ => {}
        }
        i += 1;
    }
    out.push((operator, start, text.len()));
    out
}

fn constant(text: &[char]) -> bool {
    let t: String = text.iter().collect();
    let t = t.trim_start_matches('-');
    t.parse::<u64>().is_ok() || t.strip_prefix("0x").is_some_and(|h| u64::from_str_radix(h, 16).is_ok())
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let end = part.end.min(part.clean.len());
    // (start, end) of each line of the body
    let mut lines = vec![];
    let mut from = part.opening;
    for i in part.opening..end {
        if part.clean[i] == '\n' {
            lines.push((from, i));
            from = i + 1;
        }
    }
    // where a line's right side lies, and the name it stores to
    let sides = |&(a, b): &(usize, usize)| {
        let line = &part.clean[a..b];
        let equals = line.windows(3).position(|w| w == [' ', '=', ' '])?;
        if line.last() != Some(&';') {
            return None;
        }
        let target: String = line[..equals].iter().collect();
        Some((target.trim().to_string(), a + equals + 3, b - 1))
    };
    let mut out: Vec<(Text, Text)> = vec![];
    for (i, line) in lines.iter().enumerate() {
        let Some((_, a, b)) = sides(line) else { continue };
        let right = &part.clean[a..b];
        let chain = terms(right);
        for pair in chain.windows(2) {
            let ((first, s1, e1), (second, _, e2)) = (pair[0], pair[1]);
            if first == '+' && second == '-' && s1 > 0 && constant(&right[s1..e1]) {
                let mut child = source.to_vec();
                child.insert(a + e2, ')');
                child.insert(a + s1, '(');
                out.push((cs(FAMILY), child));
            }
        }
        // `x = E + K;` then `T = x - B + ...;`
        let Some((held, c, d)) = i.checked_sub(1).and_then(|p| sides(&lines[p])) else { continue };
        let before = &part.clean[c..d];
        let previous = terms(before);
        if chain.len() < 2 || chain[1].0 != '-' || previous.len() < 2 || right[chain[0].1..chain[0].2].iter().collect::<String>() != held {
            continue;
        }
        let (operator, start, stop) = previous[previous.len() - 1];
        if operator != '+' || !constant(&before[start..stop]) {
            continue;
        }
        let text = |s: &[char]| s.iter().collect::<String>();
        let joined = format!("{}({} - {}){}", text(&before[..start]), text(&before[start..stop]), text(&right[chain[1].1..chain[1].2]), text(&right[chain[1].2..]));
        let mut child = source.to_vec();
        child.splice(a..b, joined.chars());
        child.drain(lines[i - 1].0..lines[i - 1].1 + 1);
        out.push((cs(FAMILY), child));
    }
    out.truncate(12);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "constant_minus_regroup.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_constant_joins_the_subtracted_term() {
        let out = variants(&cs("void f(void) {\n    x = (a & 1) * 8 + 8;\n    p->v = x - p->w / 17 * 72 + i * 16;\n}\n"), &cs("f"));
        assert!(out.iter().any(|(_, t)| t.iter().collect::<String>().contains("p->v = (a & 1) * 8 + (8 - p->w / 17 * 72) + i * 16;")), "{}", out.len());
    }
}
