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

/// Whether the cast of `argument` gives the value it was cast from: a field or a local declared with the cast's own
/// type. Any other cast cuts the value, and only the target says whether it does: `narrowed_call_arguments` reads that.
fn redundant(clean: &[char], argument: &[char]) -> bool {
    let text: String = argument.iter().collect();
    let Some((kind, value)) = text.trim().strip_prefix('(').and_then(|t| t.split_once(')')) else { return false };
    let (kind, value) = (kind.trim(), value.trim());
    let squeezed: String = value.chars().filter(|c| !c.is_whitespace()).collect();
    if let Some(rest) = squeezed.strip_prefix("M2C_FIELD(") {
        return rest.ends_with(')') && !rest.contains('(') && rest.split(',').nth(1) == Some(format!("{kind}*").as_str());
    }
    let name: String = escape(&cs(value)).iter().collect();
    !value.is_empty()
        && value.chars().all(|c| c.is_alphanumeric() || c == '_')
        && re(&format!(r"(?<![\w.>]){kind}\s+{name}\s*[;,)=]")).search(clean, 0).is_some()
}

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
                if !redundant(&clean, &clean[a.min(clean.len())..b.min(clean.len())]) {
                    continue;
                }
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

#[cfg(test)]
mod tests {
    use super::*;

    fn kids(argument: &str) -> usize {
        let source = format!("void g(u8);\nvoid f(u8 b, s32 w) {{\n    g({argument});\n}}\n");
        variants(&cs(&source), &cs("f")).len()
    }

    #[test]
    fn a_cast_that_cuts_nothing_goes_and_one_that_cuts_stays() {
        assert_eq!(kids("(u8) b"), 1);
        assert_eq!(kids("(u8) M2C_FIELD(w, u8 *, 2)"), 1);
        for argument in ["(u8) w", "(u8) (b + 1)", "(u8) M2C_FIELD(w, s32 *, 2)", "(s8) b"] {
            assert_eq!(kids(argument), 0, "{argument}");
        }
    }
}
