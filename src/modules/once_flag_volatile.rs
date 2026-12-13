//! once_flag_volatile.py: a set-once init flag the game declared `volatile`.
use super::cs;
use super::csource::{blank, find};
use super::escape;
use super::halfword_sign_repairs::find_in;
use super::pattern_repairs::{close, finditer, group, re, re_m, slice, slice_from};

const FAMILY: &str = "once_flag_volatile";
const LIMIT: usize = 4;

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

/// `_once_flag(body, glob)`.
fn once_flag(body: &[char], glob: &[char]) -> bool {
    let g = esc(glob);
    let Some(test) = re(&format!(r"\bif\s*\(\s*(?:!\s*{g}|{g}\s*(?:==|!=)\s*0)\s*\)")).search(body, 0) else { return false };
    if re(&format!(r"(?&)\s*{g}\b(?!\s*&)|\b{g}\s*\[")).search(body, 0).is_some() {
        return false;
    }
    re(&format!(r"(?<![\w.>*])\b{g}\s*=\s*(?:0[xX][0-9a-fA-F]+|\d+|TRUE)[uU]?\s*;")).search(slice_from(body, test[1].unwrap()), 0).is_some()
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(span) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(opening) = find_in(&clean, '{', span.0, span.1) else { return vec![] };
    let Some(end) = close(&clean, opening, '{', '}') else { return vec![] };
    let body = slice(&clean, opening, end);
    let extern_ = re_m(
        r"^[ \t]*extern\s+((?:(?:unsigned|signed)\s+)?(?:u8|s8|u16|s16|u32|s32|int|short|char|long))\s+([A-Za-z_]\w*)\s*;",
    );
    let mut out = vec![];
    for decl in finditer(&extern_, &clean, 0, span.0) {
        let g = group(&clean, &decl, 2);
        // `\b{g}\b` in the define pattern is unescaped in Python: an identifier needs no escaping
        let defined = re_m(&format!(r"^[ \t]*#\s*define[^\n]*\b{}\b", g.iter().collect::<String>())).search(&clean, 0).is_some();
        if defined || !once_flag(body, g) {
            continue;
        }
        if out.len() >= LIMIT {
            break;
        }
        let at = decl[2].unwrap();
        let mut text = source[..at].to_vec();
        text.extend(cs("volatile "));
        text.extend_from_slice(&source[at..]);
        out.push((cs(FAMILY), text));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "once_flag_volatile.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
