//! inline_param_byte_copy.py: a masked byte parameter of a `static inline` function copied once into a local `slot`.
use super::integer_repair_support::IDENT;
use super::pattern_repairs::{close, close_paren, finditer, group, re, re_m, span};
use super::{cs, escape};

type Text = Vec<char>;
const FAMILY: &str = "inline_param_byte_copy";
const LIMIT: usize = 4;

fn leading_blanks(t: &[char]) -> Text {
    t.iter().take_while(|c| **c == ' ' || **c == '\t').copied().collect()
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let head_re = re_m(&format!(r"^[ \t]*(?:static\s+inline|inline\s+static)\s+[^;{{()]*?\b(?P<fn>{IDENT})\s*\((?P<params>[^)]*)\)\s*\{{"));
    let mut out: Vec<(Text, Text)> = vec![];
    for head in head_re.find_all(source) {
        if group(source, &head, 1) == name {
            continue;
        }
        let opening = head[1].unwrap() - 1;
        let Some(end) = close(source, opening, '{', '}') else { continue };
        let body = &source[opening..end];
        if re(r"\bslot\b").search(body, 0).is_some() {
            continue;
        }
        let params = group(source, &head, 2);
        for param in re(&format!(r"(?:u8|u16|s16|u32|s32|int)\s+({IDENT})\s*(?:,|$)")).find_all(params) {
            let var = group(params, &param, 1);
            let mask = format!(r"(?<![\w.>]){}\s*&\s*0[xX][fF][fF]\b(?!\w)", escape(var).iter().collect::<String>());
            let mask_re = re(&mask);
            let masked: Vec<usize> = mask_re.find_all(body).iter().map(|m| m[0].unwrap()).collect();
            if masked.len() < 2 {
                continue;
            }
            for guard in re(r"\bif\s*\(").find_all(body) {
                let Some(cond_end) = close_paren(body, guard[1].unwrap() - 1) else { continue };
                let Some(arm) = re(r"\s*\{").match_at(body, cond_end) else { continue };
                let a = arm[1].unwrap() - 1;
                let Some(b) = close(body, a, '{', '}') else { continue };
                let Some(other) = re(r"\s*else\s*\{").match_at(body, b) else { continue };
                let Some(d) = close(body, other[1].unwrap() - 1, '{', '}') else { continue };
                if !masked.iter().all(|&m| a < m && m < d) {
                    continue;
                }
                if !masked.iter().any(|&m| m < b) || !masked.iter().any(|&m| m > b) {
                    continue; // one arm only
                }
                let line = (0..guard[0].unwrap()).rev().find(|&i| body[i] == '\n').map_or(0, |p| p + 1);
                let indent = leading_blanks(&body[line..]);
                let first = body.iter().position(|&c| c == '\n').map_or(0, |p| p + 1);
                let mut new: Text = body[..line].to_vec();
                new.extend_from_slice(&indent);
                new.extend(cs("slot = "));
                new.extend_from_slice(var);
                new.extend(cs(";\n"));
                // re.sub(mask, 'slot', body[line:])
                let tail = &body[line..];
                let mut last = 0;
                for m in mask_re.find_all(tail) {
                    let (s, e) = span(&m, 0);
                    new.extend_from_slice(&tail[last..s]);
                    new.extend(cs("slot"));
                    last = e;
                }
                new.extend_from_slice(&tail[last..]);
                let mut lead = leading_blanks(&body[first..]);
                if lead.is_empty() {
                    lead = cs("  ");
                }
                let mut with_slot: Text = new[..first.min(new.len())].to_vec();
                with_slot.extend_from_slice(&lead);
                with_slot.extend(cs("u8 slot;\n"));
                with_slot.extend_from_slice(&new[first.min(new.len())..]);
                let mut child = source[..opening].to_vec();
                child.extend(with_slot);
                child.extend_from_slice(&source[end..]);
                out.push((cs(FAMILY), child));
                break;
            }
            if out.len() >= LIMIT {
                return out;
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    match name {
        "inline_param_byte_copy.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
