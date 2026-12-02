//! byte_swap_helpers.py: byte swaps m2c spelled out, written as small inline helpers, and a shared dividend word.
//! `variants(source, name, header)` is complete.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, slice, slice_from};
use super::wave3_m_util::fullmatch;
use super::{cs, escape};
use crate::pyre::Regex;

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;

const PLAIN: &str = "byte_swap_inline_helpers";
const STAGED: &str = "byte_swap_inline_helpers_staged";
const QUOTIENT: &str = "shared_quotient_word";
const BOTH: &str = "byte_swap_helpers_quotient";
const SWAP16: &str = "repair_swap16";
const SWAP32: &str = "repair_swap32";
const WORD: &str = "repair_word";
const TYPE: &str = r"(?:u32|s32|u16|s16|unsigned\s+int|unsigned\s+short|unsigned|int)";

fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn esc(t: &[char]) -> String {
    st(&escape(t))
}

fn words_patterns() -> [Regex; 2] {
    let cast = r"(?:\(u32\)\s*)?";
    let low = format!(r"\(\(\((?P<x>{IDENT}) & 0xFF\) << 8\) \+ {cast}\({cast}\((?P=x) & 0xFF00\) >> 8\)\)");
    let high = format!(r"\({low} << (?:0x10|16)\) \+ ");
    [
        re(&format!(r"{high}\(\(\((?P<t>{IDENT}) & 0xFF\) << 8\) \+ \((?P=t) >> 8\)\)")),
        re(&format!(
            r"{high}\(\(\(\((?P=x) >> (?:0x10|16)\) & 0xFF\) << 8\) \+ \(\(\((?P=x) >> (?:0x10|16)\) & 0xFF00\) >> 8\)\)"
        )),
    ]
}

fn count(text: &[char], name: &[char]) -> usize {
    re(&format!(r"(?<![\w.>]){}\b", esc(name))).find_all(text).len()
}

/// `_declared`: the single declaration line of `name` (match, type group 1) or `None`.
fn declared(body: &[char], name: &[char]) -> Option<Caps> {
    let found = re(&format!(r"(?m)^[ \t]*({TYPE})\s+{};[ \t]*\n", esc(name))).find_all(body);
    if found.len() == 1 {
        Some(found.into_iter().next().unwrap())
    } else {
        None
    }
}

fn drop_declaration(body: &[char], name: &[char]) -> Text {
    if let Some(f) = declared(body, name) {
        if count(body, name) == 1 {
            let mut out = body[..f[0].unwrap()].to_vec();
            out.extend_from_slice(&body[f[1].unwrap()..]);
            return out;
        }
    }
    body.to_vec()
}

fn words(mut body: Text) -> Option<Text> {
    let pats = words_patterns();
    for _ in 0..64 {
        let mut hit: Option<(usize, Caps)> = None; // (pattern, caps)
        for (i, p) in pats.iter().enumerate() {
            if let Some(m) = p.search(&body, 0) {
                if hit.as_ref().map_or(true, |h| m[0].unwrap() < h.1[0].unwrap()) {
                    hit = Some((i, m));
                }
            }
        }
        let Some((which, hit)) = hit else { break };
        let x = group(&body, &hit, 1).to_vec();
        let temp: Option<Text> = if which == 0 { Some(group(&body, &hit, 2).to_vec()) } else { None };
        let word = declared(&body, &x);
        let call = cs(&format!("{SWAP32}({})", st(&x)));
        if let Some(temp) = temp {
            let setter_re = re(&format!(r"(?m)^[ \t]*{} = (?:\(u32\) )?({IDENT}) >> (?:0x10|16);[ \t]*\n", esc(&temp)));
            let setters: Vec<Caps> = setter_re.find_all(&body).into_iter().filter(|m| m[1].unwrap() <= hit[0].unwrap()).collect();
            let decl = declared(&body, &temp);
            let Some(setter) = setters.last() else { return None };
            let (Some(decl), Some(word)) = (decl, word) else { return None };
            let ty = |d: &Caps| group(&body, d, 1).to_vec();
            if group(&body, setter, 1) != x.as_slice()
                || ty(&decl) != cs("u32")
                || ty(&word) != cs("u32")
                || count(slice_from(&body, setter[1].unwrap()), &temp) != 2
                || re(&format!(r"(?<![\w.>]){}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)", esc(&x)))
                    .search(slice(&body, setter[1].unwrap(), hit[0].unwrap()), 0)
                    .is_some()
            {
                return None;
            }
            let mut nb = body[..setter[0].unwrap()].to_vec();
            nb.extend_from_slice(slice(&body, setter[1].unwrap(), hit[0].unwrap()));
            nb.extend_from_slice(&call);
            nb.extend_from_slice(slice_from(&body, hit[1].unwrap()));
            body = drop_declaration(&nb, &temp);
        } else {
            let mut nb = body[..hit[0].unwrap()].to_vec();
            nb.extend_from_slice(&call);
            nb.extend_from_slice(slice_from(&body, hit[1].unwrap()));
            body = nb;
        }
    }
    Some(body)
}

fn halves(mut body: Text) -> Text {
    let half = re(&format!(r"\(\(\((?P<v>{IDENT}) & 0xFF\) << 8\) \+ \((?P=v) >> 8\)\)"));
    let mut start = 0;
    for _ in 0..64 {
        let Some(hit) = half.search(&body, start) else { break };
        let v = group(&body, &hit, 1).to_vec();
        let decl = declared(&body, &v);
        let before = &body[..hit[0].unwrap()];
        let whole = re(r"(?<![=!<>+\-*/%&|^])= (?:\((?:u16|s16)\) )?$").search(before, 0).is_some() && body.get(hit[1].unwrap()) == Some(&';');
        let ok_decl = decl.as_ref().map_or(false, |d| {
            let t = st(group(&body, d, 1));
            t == "u16" || t == "unsigned short"
        });
        if !whole || !ok_decl {
            start = hit[1].unwrap();
            continue;
        }
        let call = cs(&format!("{SWAP16}({})", st(&v)));
        let cut = body[..hit[0].unwrap()].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
        let setter = re(&format!(r"(?m)^[ \t]*{} = ([^;\n]+);[ \t]*\n(?=[^\n]*$)", esc(&v))).search(&body[..cut], 0);
        if let Some(setter) = setter.filter(|_| count(&body, &v) == 4) {
            let line = slice(&body, setter[1].unwrap(), hit[0].unwrap()).to_vec();
            let mut nb = body[..setter[0].unwrap()].to_vec();
            nb.extend_from_slice(&line);
            nb.extend_from_slice(&cs(&format!("{SWAP16}(")));
            nb.extend_from_slice(group(&body, &setter, 1));
            nb.push(')');
            nb.extend_from_slice(slice_from(&body, hit[1].unwrap()));
            body = drop_declaration(&nb, &v);
        } else {
            let mut nb = body[..hit[0].unwrap()].to_vec();
            nb.extend_from_slice(&call);
            nb.extend_from_slice(slice_from(&body, hit[1].unwrap()));
            body = nb;
        }
    }
    body
}

fn helper16() -> String {
    format!("static __inline__ u32 {SWAP16}(u16 v) {{\n    return ((v & 0xFF) << 8) + ((v & 0xFF00) >> 8);\n}}\n")
}
fn helper32(staged: bool) -> String {
    if staged {
        format!("static __inline__ u32 {SWAP32}(u32 v) {{\n    u32 high;\n\n    high = {SWAP16}(v) << 16;\n    return high + {SWAP16}(v >> 16);\n}}\n")
    } else {
        format!("static __inline__ u32 {SWAP32}(u32 v) {{\n    return ({SWAP16}(v) << 16) + {SWAP16}(v >> 16);\n}}\n")
    }
}

fn helpers(source: &[char], name: &[char], staged: bool) -> Option<Text> {
    let part = view(source, name)?;
    if re(&format!(r"\b(?:{SWAP16}|{SWAP32}|asm|__asm__|volatile)\b")).search(&part.clean, 0).is_some() {
        return None;
    }
    let (low, high) = (part.opening + 1, part.end - 1);
    let original = slice(source, low, high).to_vec();
    let body = words(original.clone())?;
    let body = halves(body);
    if body == original {
        return None;
    }
    let word = contains(&body, &format!("{SWAP32}("));
    let mut definitions = helper16();
    if word {
        definitions.push_str(&helper32(staged));
    }
    let head = finditer(&re(&format!(r"(?m)^(?=[^\n#]*\b{}\s*\()", esc(name))), source, 0, low);
    if head.is_empty() || (staged && !word) {
        return None;
    }
    let at = head.last().unwrap()[0].unwrap();
    Some(edit(source, &[(at, at, cs(&definitions)), (low, high, body)]))
}

fn contains(t: &[char], needle: &str) -> bool {
    super::pattern_repairs::contains(t, needle)
}

fn one_term(text: &[char]) -> bool {
    let Some(opening) = text.iter().position(|&c| c == '(') else { return false };
    fullmatch(&[&cs(&format!(r"(?:{IDENT})?"))], 0, &text[..opening]).is_some()
        && super::c_scan::close(text, opening as isize, &['('], &[')']) == Some(text.len() as isize - 1)
}

fn quotient(source: &[char], name: &[char]) -> Option<Text> {
    let part = view(source, name)?;
    if re(&format!(r"\b(?:{WORD}|asm|__asm__|volatile)\b")).search(&part.clean, 0).is_some() {
        return None;
    }
    let (low, high) = (part.opening + 1, part.end - 1);
    let body = slice(source, low, high);
    let lines = re(&format!(
        r"(?m)^([ \t]*)([^=;\n{{}}]+?) = (\(s32\) \()?\(s32\) ([^;\n]+?) / (2|4|8|16|32)(?(3)\));[ \t]*$"
    ))
    .find_all(body);
    let signed: Vec<&Caps> = lines.iter().filter(|h| one_term(group(body, h, 4))).collect();
    if signed.len() < 2 {
        return None;
    }
    let first_k = group(body, signed[0], 5);
    if signed.iter().any(|h| group(body, h, 5) != first_k) {
        return None;
    }
    let mut edits: Vec<(usize, usize, Text)> = vec![(low, low, cs(&format!("\n    s32 {WORD};")))];
    for h in &signed {
        let (indent, left, value, k) = (st(group(body, h, 1)), st(group(body, h, 2)), st(group(body, h, 4)), st(group(body, h, 5)));
        edits.push((low + h[0].unwrap(), low + h[1].unwrap(), cs(&format!("{indent}{WORD} = {value};\n{indent}{left} = {WORD} / {k};"))));
    }
    Some(edit(source, &edits))
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    if source.len() > 128000 {
        return vec![];
    }
    let mut out: Vec<(String, Text)> = vec![];
    let mut seen: Vec<Text> = vec![source.to_vec()];
    let mut offer = |family: &str, text: Option<Text>, out: &mut Vec<(String, Text)>| {
        if let Some(t) = text {
            if !seen.contains(&t) {
                seen.push(t.clone());
                out.push((family.to_string(), t));
            }
        }
    };
    if contains(source, "0xFF00") || contains(source, "& 0xFF) << 8") {
        let staged = helpers(source, name, true);
        let combined = staged.as_ref().and_then(|s| quotient(s, name));
        offer(BOTH, combined, &mut out);
        offer(STAGED, staged, &mut out);
        offer(PLAIN, helpers(source, name, false), &mut out);
    }
    offer(QUOTIENT, quotient(source, name), &mut out);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "byte_swap_helpers.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
        _ => None,
    }
}
