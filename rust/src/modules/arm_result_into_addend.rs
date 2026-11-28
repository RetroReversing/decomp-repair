//! arm_result_into_addend.py: a two-arm sum m2c put in a result local of its own, added into the value both arms start from.
use super::csource::{blank, find};
use super::pattern_repairs::{close, finditer, group, re, slice, splice, Edit};
use super::wave3_m_util::{fullmatch, grp};
use super::cs;

type Text = Vec<char>;

pub const FAMILY: &str = "arm_result_into_addend";
const LIMIT: usize = 8;
const WORD: &str = r"(?:s32|u32|int|unsigned(?:\s+int)?)";
const INTEGER: &str = r"(?:s8|u8|s16|u16|s32|u32|int|short|char|unsigned(?:\s+(?:int|short|char))?)";

fn arm() -> String {
    r"\{\s*([A-Za-z_]\w*)\s*=\s*([A-Za-z_]\w*)\s*\+\s*([A-Za-z_]\w*)\s*;\s*\}".to_string()
}

/// `SHAPE`; groups 1-3 first arm (result, a, b), 4-6 second arm, 7 place, 8 cast, 9 used.
fn shape() -> crate::pyre::Regex {
    re(&format!(
        r"(?<![\w])if\s*\((?:[^(){{}}]|\((?:[^(){{}}]|\([^(){{}}]*\))*\))*\)\s*{}\s*else\s*{}\s*([^;{{}}=]+?)\s*=\s*(\(\s*[su](?:8|16|32)\s*\)\s*)?([A-Za-z_]\w*)\s*;",
        arm(), arm()
    ))
}

/// `_local(body, var)`: the declared type of a plain local (declared once, no initialiser), else `None`.
fn local(body: &[char], var: &[char]) -> Option<Text> {
    let v: String = var.iter().collect();
    let found = re(&format!(r"(?:^|[;{{}}])\s*({INTEGER})\s+{v}\s*;")).find_all(body);
    let bad = found.len() != 1
        || (re(&format!(r"(?<!&)&\s*{v}\b")).search(body, 0).is_some() && re(&format!(r"[(,=]\s*&\s*{v}\b")).search(body, 0).is_some());
    if bad {
        return None;
    }
    Some(group(body, &found[0], 1).to_vec())
}

fn word(t: &[char]) -> bool {
    fullmatch(&[&cs(WORD)], 0, t).is_some()
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(sp) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(opening) = (sp.0..sp.1.min(clean.len())).find(|&i| clean[i] == '{') else { return vec![] };
    let Some(end) = close(&clean, opening, '{', '}').filter(|&e| e != 0) else { return vec![] };
    let body = slice(&clean, opening + 1, end - 1);
    let mut sites: Vec<Vec<Edit>> = vec![];
    for m in finditer(&shape(), &clean, opening + 1, end) {
        let g = |k: usize| grp(&clean, &m, k).unwrap();
        let result = g(1);
        if g(4) != result || g(9) != result {
            continue;
        }
        let (a1, b1, a2, b2) = (g(2), g(3), g(5), g(6));
        let shared: Vec<&[char]> = [a1, b1].into_iter().filter(|v| *v == a2 || *v == b2).collect();
        if shared.len() != 1 {
            continue;
        }
        let held = shared[0];
        let first = if a1 == held { b1 } else { a1 };
        let second = if a2 == held { b2 } else { a2 };
        let (Some(kind), Some(carried)) = (local(body, result), local(body, held)) else { continue };
        if held == result || !word(&carried) {
            continue;
        }
        let rt: String = result.iter().collect();
        if re(&format!(r"(?<![\w.>]){rt}\b")).find_all(body).len() != 4 {
            continue;
        }
        let cast: Text = grp(&clean, &m, 8).unwrap_or(&[]).iter().copied().filter(|c| !(*c == '(' || *c == ')' || crate::scan::py_isspace(*c))).collect();
        if !word(&kind) {
            let kt: String = kind.iter().collect();
            if !(cast == kind || re(&format!(r"\b{kt}\s*\*")).search(g(7), 0).is_some()) {
                continue;
            }
        }
        let ht: String = held.iter().collect();
        let tail = slice(&clean, m[1].unwrap(), end);
        if let Some(later) = re(&format!(r"(?<![\w.>]){ht}\b")).search(tail, 0) {
            if re(r"\s*=(?!=)").match_at(slice(&clean, m[1].unwrap() + later[1].unwrap(), end), 0).is_none() {
                continue;
            }
        }
        let mut edits: Vec<Edit> = vec![];
        for (gi, other) in [(1usize, first), (4usize, second)] {
            let start = m[2 * gi].unwrap();
            let semi = start + clean[start..].iter().position(|&c| c == ';').unwrap();
            let mut new = held.to_vec();
            new.extend(cs(" += "));
            new.extend_from_slice(other);
            new.push(';');
            edits.push((start, semi + 1, new));
        }
        edits.push((m[18].unwrap(), m[19].unwrap(), held.to_vec()));
        sites.push(edits);
    }
    if sites.is_empty() {
        return vec![];
    }
    let apply = |edits: &[Edit]| -> Text {
        let mut sorted = edits.to_vec();
        sorted.sort();
        sorted.reverse();
        splice(source.to_vec(), &sorted)
    };
    let mut groups: Vec<Vec<Edit>> = sites.iter().take(LIMIT - 1).cloned().collect();
    if sites.len() > 1 {
        groups.push(sites.iter().flatten().cloned().collect());
    }
    groups.iter().map(|e| (FAMILY.to_string(), apply(e))).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    use super::wave7_i_util::answer;
    match name {
        "arm_result_into_addend.variants" => Some(answer(Some(variants(&text(a[0]), &text(a[1]))))),
        _ => None,
    }
}
