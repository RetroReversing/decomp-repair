//! narrowed_call_argument_repairs.py: an argument m2c narrowed to fit a guessed prototype, passed whole to the `int`
//! parameter the callee has.
use super::csource::{blank, find, find_char};
use super::m2cfix::split_top_level;
use super::pattern_repairs::{close, close_paren, group, lstrip, re, re_m, rstrip, span, splice};
use super::{cs, escape};

type Text = Vec<char>;

/// `FAMILY`.
pub const FAMILY: &str = "narrowed_call_argument";
/// `IDENT`.
pub const IDENT: &str = r"[A-Za-z_]\w*";
/// `NARROW`.
pub const NARROW: &str = r"(?:u8|s8|u16|s16)";

/// `variants(source, name)`: `(family, new_source)` pairs, at most 4.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(sp) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let o = find_char(&clean[..sp.1.min(clean.len())], '{', sp.0);
    if o < 0 {
        return vec![];
    }
    let opening = o as usize;
    let Some(end) = close(&clean, opening, '{', '}') else { return vec![] };
    let mut protos_text: Text = clean[..sp.0.min(clean.len())].to_vec();
    protos_text.extend(std::iter::repeat(' ').take(sp.1.saturating_sub(sp.0)));
    protos_text.extend_from_slice(&clean[sp.1.min(clean.len())..]);
    let proto_re = re_m(&format!(r"^[^\n;{{}}()]*?\b({IDENT})\s*\(([^()]*)\)\s*;"));
    let narrow_param = re(&format!(r"(?:\s*{NARROW}\s*)\Z"));
    let cast_re = re(&format!(r"(\s*)\(\s*{NARROW}\s*\)\s*"));
    let region = &clean[opening..end.min(clean.len())];
    let mut result: Vec<(String, Text)> = vec![];
    for proto in proto_re.find_all(&protos_text) {
        let callee = group(&protos_text, &proto, 1).to_vec();
        let params = split_top_level(group(&protos_text, &proto, 2));
        if callee == name {
            continue;
        }
        let c: String = escape(&callee).iter().collect();
        for call in re(&format!(r"\b{c}\s*\(")).find_all(region) {
            let paren = opening + call[1].unwrap() - 1;
            let Some(closing) = close_paren(&clean, paren) else { continue };
            let mut args: Vec<(usize, usize)> = vec![];
            let mut at = paren + 1;
            for arg in split_top_level(&clean[(paren + 1).min(clean.len())..(closing - 1).min(clean.len())]) {
                args.push((at, at + arg.len()));
                at += arg.len() + 1;
            }
            for (k, &(a, b)) in args.iter().enumerate() {
                if k >= params.len() || narrow_param.match_at(&params[k], 0).is_none() {
                    continue;
                }
                let Some(cast) = cast_re.match_at(&clean[a.min(clean.len())..b.min(clean.len())], 0) else { continue };
                let (cast_end1, cast_end) = (cast[3].unwrap(), cast[1].unwrap());
                let param_at = span(&proto, 2).0 + params[..k].iter().map(|p| p.len() + 1).sum::<usize>();
                let param_text = &params[k];
                let lead = param_text.len() - lstrip(param_text).len();
                let stripped = rstrip(lstrip(param_text)).len();
                let mut edits = vec![
                    (a + cast_end1, a + cast_end, vec![]),
                    (param_at + lead, param_at + lead + stripped, cs("s32")),
                ];
                edits.sort();
                edits.reverse();
                let text = splice(source.to_vec(), &edits);
                if !result.iter().any(|(_, t)| *t == text) {
                    result.push((FAMILY.to_string(), text));
                }
            }
        }
    }
    result.truncate(4);
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "narrowed_call_argument_repairs.variants" => {
            Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
