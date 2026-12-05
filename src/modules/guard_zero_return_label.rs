//! guard_zero_return_label.py: a whole-body null guard written as an early jump to the function's final `return 0`.
//! Complete for every argument.
use super::integer_repair_support::view;
use super::pattern_repairs::{close, finditer, re, slice, slice_from};
use super::wave3_m_util::{find_sub, grp, rfind_ch, span};
use super::cs;

type Text = Vec<char>;

const FAMILY: &str = "guard_zero_return_label";
const LABEL: &str = "__guard_zero";
const IDENT: &str = r"[A-Za-z_]\w*";

/// `_depth(clean, base, at)`: net `{` over `}` in `clean[base:at]`.
fn depth(clean: &[char], base: usize, at: usize) -> i64 {
    slice(clean, base, at).iter().map(|&c| (c == '{') as i64 - (c == '}') as i64).sum()
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if find_sub(source, &cs(LABEL), 0).is_some() {
        return vec![];
    }
    let clean = &part.clean;
    let (base, end) = (part.opening + 1, part.end - 1);
    let guard_re = re(&format!(r"\bif\s*\(\s*(?:({IDENT})\s*!=\s*(?:NULL|0)|({IDENT}))\s*\)\s*\{{"));
    let zero_re = re(&format!(
        r"(?:\s*{IDENT}\s*:(?!:))*\s*if\s*\(\s*(?:{IDENT}\s*==\s*(?:NULL|0)|!\s*{IDENT})\s*\)\s*\{{\s*(return\s+0\s*;)\s*\}}"
    ));
    let tail = re(r"[;{}:]\s*$");
    let else_re = re(r"\s*else\b");
    let indent_re = re(r"[ \t]*");
    let mut out: Vec<(Text, Text)> = vec![];
    for guard in finditer(&guard_re, clean, base, end) {
        let (gs, ge) = span(&guard, 0);
        if depth(clean, base, gs) != 0 || tail.search(slice(clean, base - 1, gs), 0).is_none() {
            continue;
        }
        let opening = ge - 1;
        let Some(stop) = close(clean, opening, '{', '}') else { continue };
        if stop > end || else_re.match_at(slice(clean, stop, end), 0).is_some() {
            continue;
        }
        let Some(zero) = zero_re.match_at(slice(clean, 0, end), stop) else { continue };
        let tested: Text = grp(clean, &guard, 1).or_else(|| grp(clean, &guard, 2)).unwrap().to_vec();
        let test: Text = if grp(clean, &guard, 1).is_some() {
            [tested.clone(), cs(" == NULL")].concat()
        } else {
            [cs("!"), tested.clone()].concat()
        };
        let line = rfind_ch(clean, '\n', 0, gs).map_or(0, |p| p + 1);
        let seg = slice(clean, line, gs);
        let m = indent_re.match_at(seg, 0).unwrap();
        let indent: Text = seg[..m[1].unwrap()].to_vec();
        let ind: String = indent.iter().collect();
        let t: String = test.iter().collect();
        let head = cs(&format!("if ({t})\n{ind}{{\n{ind}  goto {LABEL};\n{ind}}}\n{ind}{{"));
        let ret = zero[2].unwrap();
        let mut text: Text = source[..gs].to_vec();
        text.extend(head);
        text.extend_from_slice(slice(source, ge, ret));
        text.extend(cs(&format!("{LABEL}:\n{ind}    ")));
        text.extend_from_slice(slice_from(source, ret));
        if text != source {
            out.push((cs(FAMILY), text));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "guard_zero_return_label.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
