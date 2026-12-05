//! guarded_range_switch.py: m2c's range tree over `0..N` of a value tested `>= 0`, written as the `switch` with grouped cases.
use super::csource::{blank, find, strip};
use super::pattern_repairs::{close, finditer, group, lstrip, re, re_m};

type Text = Vec<char>;

const FAMILY: &str = "guarded_range_switch";
const LIMIT: usize = 6;

/// `_block`: (text start, text stop, index after the brace) of the block opening at `opening`.
fn block(clean: &[char], opening: usize) -> Option<(usize, usize, usize)> {
    let end = close(clean, opening, '{', '}')?;
    Some((opening + 1, end - 1, end))
}

fn number(t: &[char]) -> i64 {
    t.iter().fold(0i64, |v, c| v.saturating_mul(10).saturating_add(c.to_digit(10).unwrap_or(0) as i64))
}

/// `_tree(source, clean, head)`: (start, stop, replacement) of one tree.
fn tree(source: &[char], clean: &[char], head: &[Option<usize>]) -> Option<(usize, usize, Text)> {
    let var: Text = match head[6] {
        Some(_) => group(clean, head, 3).to_vec(),
        None => group(clean, head, 4).to_vec(),
    };
    let v: String = super::escape(&var).iter().collect();
    let outer = block(clean, head[1].unwrap() - 1)?;
    let low_re = re(&format!(r"\s*if \({v} < (\d+)\) \{{"));
    let low = low_re.match_at(clean, outer.0)?;
    let first = block(clean, low[1].unwrap() - 1)?;
    let other = re(r"\s*else\s*(\{)?").match_at(clean, first.2)?;
    let high = low_re.match_at(clean, other[1].unwrap())?;
    let second = block(clean, high[1].unwrap() - 1)?;
    let mut rest = second.2;
    if other[2].is_some() {
        let closing = re(r"\s*\}").match_at(clean, rest)?;
        rest = closing[1].unwrap();
    }
    if rest < outer.1 && !strip(&clean[rest..outer.1]).is_empty() {
        return None;
    }
    let (a, b) = (number(group(clean, &low, 1)), number(group(clean, &high, 1)));
    let arms = [&source[first.0..first.1], &source[second.0..second.1]];
    if !(0 < a && a < b && b <= 16) || arms.iter().any(|arm| re(r"\bbreak\b").search(&blank(arm), 0).is_some()) {
        return None;
    }
    let pad: String = group(clean, head, 1).iter().collect();
    let guard = head[4].map(|_| group(clean, head, 2).iter().collect::<String>());
    let inner = format!("{pad}{}", if guard.is_some() { "    " } else { "" });
    let body = |arm: &[char]| -> Vec<String> {
        let lines: Vec<&[char]> = arm.split(|&c| c == '\n').filter(|l| !strip(l).is_empty()).collect();
        let cut = lines.iter().map(|l| l.len() - lstrip(l).len()).min().unwrap_or(0);
        lines.iter().map(|l| format!("{inner}        {}", l[cut..].iter().collect::<String>())).collect()
    };
    let vs: String = var.iter().collect();
    let mut lines = vec![format!("{inner}switch ({vs}) {{")];
    for (arm, range) in arms.iter().zip([0..a, a..b]) {
        for value in range {
            lines.push(format!("{inner}    case {value}:"));
        }
        lines.extend(body(arm));
        lines.push(format!("{inner}        break;"));
    }
    lines.push(format!("{inner}}}"));
    if let Some(g) = guard {
        let mut wrapped = vec![format!("{pad}if ({g}) {{")];
        wrapped.extend(lines);
        wrapped.push(format!("{pad}}}"));
        lines = wrapped;
    }
    Some((head[0].unwrap(), outer.2, lines.join("\n").chars().collect()))
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(sp) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(opening) = clean[sp.0..sp.1.min(clean.len())].iter().position(|&c| c == '{').map(|p| p + sp.0) else { return vec![] };
    let Some(end) = close(&clean, opening, '{', '}') else { return vec![] };
    let head_re = re_m(r"(?m)^(?P<indent>[ \t]*)if \((?:\((?P<guard>[^\n{};]+?)\) && \((?P<v1>\w+) >= 0\)|(?P<v2>\w+) >= 0)\) \{");
    let mut edits: Vec<(usize, usize, Text)> = vec![];
    for head in finditer(&head_re, &clean, opening + 1, end) {
        if let Some(e) = tree(source, &clean, &head) {
            if edits.is_empty() || e.0 >= edits.last().unwrap().1 {
                edits.push(e);
            }
        }
    }
    if edits.is_empty() {
        return vec![];
    }
    let apply = |chosen: &[(usize, usize, Text)]| -> Text {
        let mut text = source.to_vec();
        for (start, stop, new) in chosen.iter().rev() {
            let mut t = text[..(*start).min(text.len())].to_vec();
            t.extend_from_slice(new);
            t.extend_from_slice(&text[(*stop).min(text.len())..]);
            text = t;
        }
        text
    };
    let mut groups: Vec<Vec<(usize, usize, Text)>> = edits.iter().take(LIMIT - 1).map(|e| vec![e.clone()]).collect();
    if edits.len() > 1 {
        groups.push(edits.clone());
    }
    groups.iter().map(|g| (FAMILY.to_string(), apply(g))).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "guarded_range_switch.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])))
        }
        _ => None,
    }
}
