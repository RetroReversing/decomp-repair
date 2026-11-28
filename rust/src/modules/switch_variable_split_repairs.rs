//! switch_variable_split_repairs.py: a variable set before a `switch` and set again inside it gets a fresh name for the
//! switch body. Complete for every argument.
use super::csource::{blank, find};
use super::pattern_repairs::{close, re, re_m, slice, slice_from};
use super::wave3_m_util::{grp, span, strip, sub};
use super::{cs, escape};

type Text = Vec<char>;

const FAMILY: &str = "switch_variable_split";
const KEYWORDS: [&str; 8] = ["return", "goto", "break", "continue", "else", "case", "default", "register"];
const LIMIT: usize = 6;

fn mentions(text: &[char], name: &[char]) -> Vec<(usize, usize)> {
    let e: String = escape(name).iter().collect();
    re(&format!(r"(?<![\w.>]){e}\b")).find_all(text).into_iter().map(|m| (m[0].unwrap(), m[1].unwrap())).collect()
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(sp) = find(source, name) else { return vec![] };
    let text = slice(source, sp.0, sp.1);
    let clean = blank(text);
    let decl_re = re_m(r"^([ \t]*)([A-Za-z_][\w \t*]*?[ \t*])([A-Za-z_]\w*)[ \t]*;[ \t]*$");
    let mut result = vec![];
    for sw in re(r"\bswitch\s*\(").find_all(&clean) {
        let paren = close(&clean, sw[1].unwrap() - 1, '(', ')');
        let brace = paren.and_then(|p| clean[p..].iter().position(|&c| c == '{').map(|i| p + i));
        let (Some(paren), Some(brace)) = (paren, brace) else { continue };
        if !strip(slice(&clean, paren, brace)).is_empty() {
            continue;
        }
        let Some(end) = close(&clean, brace, '{', '}') else { continue };
        let (head, body, after) = (slice(&clean, 0, sw[0].unwrap()), slice(&clean, brace, end), slice_from(&clean, end));
        for decl in decl_re.find_all(head) {
            let (var, kind) = (grp(head, &decl, 3).unwrap(), strip(grp(head, &decl, 2).unwrap()));
            let first: Text = kind.iter().copied().take_while(|&c| !crate::scan::py_isspace(c)).collect();
            let fs: String = first.iter().collect();
            let vs: String = var.iter().collect();
            if KEYWORDS.contains(&vs.as_str()) || KEYWORDS.contains(&fs.as_str()) || kind.starts_with(&cs("register")) {
                continue;
            }
            let inside = mentions(body, var);
            let before: Vec<_> = mentions(head, var).into_iter().filter(|m| m.0 != span(&decl, 3).0).collect();
            if inside.is_empty() || before.is_empty() || !mentions(after, var).is_empty() {
                continue;
            }
            let eq = re(r"\s*=(?!=)");
            let writes: Vec<bool> = inside.iter().map(|m| eq.match_at(slice_from(body, m.1), 0).is_some()).collect();
            if !writes[0] {
                continue;
            }
            let first_write = writes.iter().position(|&w| w).unwrap();
            if writes[..first_write].iter().any(|w| !w) {
                continue;
            }
            let mut fresh = var.to_vec();
            fresh.extend(cs("_arm"));
            while crate::modules::wave3_m_util::find_sub(&clean, &fresh, 0).is_some() {
                fresh.push('_');
            }
            let e: String = escape(var).iter().collect();
            let renamed = sub(&re(&format!(r"(?<![\w.>]){e}\b")), &fresh, slice(text, brace, end), 0);
            let de = decl[1].unwrap();
            let mut r: Text = slice(text, 0, de).to_vec();
            r.push('\n');
            r.extend_from_slice(grp(head, &decl, 1).unwrap());
            r.extend_from_slice(kind);
            r.push(' ');
            r.extend_from_slice(&fresh);
            r.push(';');
            r.extend_from_slice(slice(text, de, brace));
            r.extend(renamed);
            r.extend_from_slice(slice_from(text, end));
            let mut full: Text = source[..sp.0].to_vec();
            full.extend(r);
            full.extend_from_slice(&source[sp.1..]);
            result.push((cs(FAMILY), full));
            if result.len() >= LIMIT {
                return result;
            }
        }
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "switch_variable_split_repairs.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
