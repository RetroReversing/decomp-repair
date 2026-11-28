//! signed_switch.py: a switch on an unsigned value written on its signed form, `switch ((s32) p->state)`.
//! Domain: a decimal case label with a leading zero (`010`: Python's `int(..., 0)` raises) makes `variants` answer `None`
//! (keep the Python), when that switch is reached.
use super::csource::{blank, find};
use super::pattern_repairs::{close, close_paren, finditer, re, slice};
use super::wave3_m_util::{fullmatch, grp, int0, strip};
use super::cs;

type Text = Vec<char>;

const FAMILY: &str = "signed_switch";
const LIMIT: usize = 4;

/// `variants(source, name, asm='')`.
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Option<Vec<(Text, Text)>> {
    if !asm.is_empty() && re(r"\bslti\b").search(asm, 0).is_none() {
        return Some(vec![]);
    }
    let Some(span_) = find(source, name) else { return Some(vec![]) };
    let clean = blank(source);
    let case_re = re(r"\bcase\s+([^:]+?)\s*:");
    let signed = re(r"^\(\s*(?:s8|s16|s32|int|signed\b[^)]*)\s*\)");
    let mut out: Vec<(Text, Text)> = vec![];
    for sw in finditer(&re(r"\bswitch\s*\("), &clean, span_.0, span_.1) {
        let sw_end = sw[1].unwrap();
        let Some(paren_end) = close_paren(&clean, sw_end - 1) else { continue };
        let operand = strip(slice(source, sw_end, paren_end - 1)).to_vec();
        if operand.is_empty() || signed.match_at(&operand, 0).is_some() {
            continue;
        }
        let Some(opening) = (paren_end..span_.1.min(clean.len())).find(|&i| clean[i] == '{') else { continue };
        if !strip(slice(&clean, paren_end, opening)).is_empty() {
            continue;
        }
        let Some(end) = close(&clean, opening, '{', '}') else { continue };
        let mut values: Vec<Option<u128>> = vec![];
        for m in finditer(&case_re, &clean, opening, end) {
            let label = strip(grp(&clean, &m, 1).unwrap()).to_vec();
            let v = match fullmatch(&[&cs(r"(0[xX][0-9a-fA-F]+|\d+)[uUlL]*")], 0, &label) {
                None => None,
                Some(n) => match int0(grp(&label, &n, 1).unwrap()) {
                    Err(()) => return None,
                    Ok(None) => Some(u128::MAX),
                    Ok(Some(v)) => Some(v),
                },
            };
            values.push(v);
        }
        if values.is_empty() || values.iter().any(|v| v.map_or(true, |v| v >= 1u128 << 31)) {
            continue;
        }
        let plain = fullmatch(&[&cs(r"[A-Za-z_]\w*(?:\s*(?:->|\.)\s*[A-Za-z_]\w*)*")], 0, &operand).is_some();
        let mut text: Text = source[..sw_end].to_vec();
        text.extend(cs("(s32) "));
        if !plain {
            text.push('(');
        }
        text.extend_from_slice(&operand);
        if !plain {
            text.push(')');
        }
        text.extend_from_slice(&source[paren_end - 1..]);
        out.push((cs(FAMILY), text));
        if out.len() >= LIMIT {
            break;
        }
    }
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "signed_switch.variants" => {
            let Some(r) = variants(&text(a[0]), &text(a[1]), &text(a[2])) else { return Some("ni".into()) };
            Some(list(&r, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
