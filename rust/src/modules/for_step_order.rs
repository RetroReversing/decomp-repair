//! for_step_order.py: the two steps of a `for` header swapped (`i++, p += 3` as `p += 3, i++`).
use super::csource::find;
use super::pattern_repairs::{close_paren, finditer, group, lstrip, re, slice_from};
use super::wave7_i_util::*;
use super::{cs, escape};
use crate::scan::{py_isspace, top_pieces};

type Text = Vec<char>;

/// `FAMILY`.
pub const FAMILY: &str = "for_step_order";

const ID: &str = r"[A-Za-z_]\w*";

fn strip(t: &[char]) -> &[char] {
    super::csource::strip(t)
}

/// `_target(step)`: the counter a plain step changes (`_STEP.fullmatch`).
fn target(step: &[char]) -> Option<Text> {
    // groups: 1 a, 2 b, 3 c, 4 d
    let full = re(&format!(
        r"(?:\s*(?:(?:\+\+|--)\s*({ID})|({ID})\s*(?:\+\+|--)|({ID})\s*(?:[-+|&^]=|<<=|>>=)\s*[\w.\->\[\]]+|({ID})\s*=\s*\4\s*[-+]\s*[\w.\->\[\]]+)\s*)\Z"
    ));
    let m = full.match_at(step, 0)?;
    for k in 1..=4 {
        if m[2 * k].is_some() {
            return Some(group(step, &m, k).to_vec());
        }
    }
    None
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(sp) = find(source, name) else { return vec![] };
    let mut out = vec![];
    for hit in finditer(&re(r"\bfor\s*\("), source, sp.0, sp.1) {
        let hit_end = hit[1].unwrap();
        let Some(end) = close_paren(source, hit_end - 1).filter(|&e| e != 0) else { continue };
        if end > sp.1 {
            continue;
        }
        let header = &source[hit_end..end - 1];
        let parts: Vec<&[char]> = header.split(|&c| c == ';').collect();
        if parts.len() != 3 {
            continue;
        }
        let steps = top_pieces(parts[2], &[','], 3).unwrap();
        if steps.len() != 2 {
            continue;
        }
        let names: Vec<Option<Text>> = steps.iter().map(|s| target(s)).collect();
        if names.iter().any(|n| n.is_none()) || names[0] == names[1] {
            continue;
        }
        let names: Vec<Text> = names.into_iter().map(|n| n.unwrap()).collect();
        // one step reading what the other writes would change meaning when swapped
        let mut clash = false;
        for k in 0..2 {
            // `re.sub(r'^\s*[^\s=+\-|&^<>]*', '', steps[k])`
            let lead = re(r"^\s*[^\s=+\-|&^<>]*").search(&steps[k], 0).map(|m| m[1].unwrap()).unwrap_or(0);
            let rest = slice_from(&steps[k], lead);
            let other = st(&escape(&names[1 - k]));
            if re(&format!(r"(?<![\w.>]){other}\b")).search(rest, 0).is_some() {
                clash = true;
                break;
            }
        }
        if clash {
            continue;
        }
        let mut swapped: Text = strip(&steps[1]).to_vec();
        swapped.extend(cs(", "));
        swapped.extend_from_slice(strip(&steps[0]));
        let lead_len = parts[2].len() - lstrip(parts[2]).len();
        let _ = py_isspace;
        let mut text: Text = source[..hit_end].to_vec();
        text.extend_from_slice(parts[0]);
        text.push(';');
        text.extend_from_slice(parts[1]);
        text.push(';');
        text.extend_from_slice(&parts[2][..lead_len]);
        text.extend(swapped);
        text.extend_from_slice(&source[end - 1..]);
        out.push((FAMILY.to_string(), text));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "for_step_order.variants" => Some(answer(Some(variants(&text(a[0]), &text(a[1]))))),
        _ => None,
    }
}
