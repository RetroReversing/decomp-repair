//! decoded_byte_repairs.py: normalize a real packed-byte decode before widening into existing scalar carriers.
//! Public Python-named functions: `address_escape`, `variants`. Complete; a shift literal that overflows 128 bits is handed back.
use super::cs;
use super::csource::strip;
use super::integer_abi::scalar;
use super::integer_repair_support::{decl_regex, edit, integer, IDENT};
use super::pattern_repairs::{close_paren, finditer, group, re, rstrip, slice};
use super::pointer_pair_repairs::context;
use super::wave24a_util::{esc, st};
use std::collections::{BTreeSet, HashMap};

type Text = Vec<char>;

const FAMILY: &str = "decoded_byte_normalization";
const NUMBER: &str = r"(?:0[xX][0-9a-fA-F]+|[0-9]+)[uUlL]*";

/// `address_escape(body, name, known)`: `known(token)` is `token in known`.
pub fn address_escape(body: &[char], name: &[char], known: &dyn Fn(&[char]) -> bool) -> bool {
    let n = esc(name);
    for hit in finditer(&re(&format!(r"(?<!&)&(?!&)\s*\(*\s*{n}\b")), body, 0, body.len()) {
        let prefix = rstrip(&body[..hit[0].unwrap()]);
        let Some(token) = re(r"([A-Za-z_]\w*|[0-9][A-Za-z0-9_.]*)$").search(prefix, 0) else { return true };
        let t = group(prefix, &token, 1);
        if !known(t) && !t[0].is_ascii_digit() {
            return true;
        }
    }
    false
}

/// `variants(source, name, header='', arch=None, *, language=None, int_bits=None)`; `None`: a literal Python's `int` rejects or that overflows.
pub fn variants(source: &[char], name: &[char], header: &[char], arch: Option<&[char]>, language: Option<&[char]>, int_bits: Option<i128>) -> Option<Vec<(Text, Text)>> {
    if language != Some(&['c'][..]) || int_bits != Some(32) {
        return Some(vec![]);
    }
    let Some((part, _, macros)) = context(source, name, header, false) else { return Some(vec![]) };
    let clean = &part.clean;
    let body = part.body();
    let ident = re(IDENT);
    if ident.find_all(body).iter().any(|m| macros.iter().any(|d| d.0 == body[m[0].unwrap()..m[1].unwrap()])) {
        return Some(vec![]);
    }
    if re(&format!(r"\b(?!(?:if|for|while|switch)\b){IDENT}\s*\([^;{{}}]*\)\s*\{{")).search(body, 0).is_some() {
        return Some(vec![]);
    }
    if re(r"\b(?:throw|co_await|co_return|new|delete)\b").search(body, 0).is_some()
        || re(r"\[[^\[\];{}]*\]\s*(?:\([^;{}]*\)\s*)?(?:mutable\s*)?(?:->[^;{]+)?\{").search(body, 0).is_some()
    {
        return Some(vec![]);
    }
    let mut ctx = source.to_vec();
    ctx.push('\n');
    ctx.extend_from_slice(header);
    // declarations: name -> (start, type); a later declaration of a name replaces the earlier one
    let mut declarations: HashMap<Text, (usize, Text)> = HashMap::new();
    let decl = decl_regex();
    for d in finditer(&decl, clean, part.opening + 1, part.end) {
        let before = rstrip(&clean[part.opening + 1..d[0].unwrap()]);
        if before.is_empty() || matches!(before.last(), Some(';') | Some('{') | Some('}')) {
            declarations.insert(group(clean, &d, 2).to_vec(), (d[0].unwrap(), group(clean, &d, 1).to_vec()));
        }
    }
    let types: HashMap<Text, Option<(u32, bool)>> = declarations.iter().map(|(k, (_, ty))| (k.clone(), scalar(ty, &ctx, arch, &[]))).collect();
    let known = |t: &[char]| declarations.contains_key(t);
    let chain = re(&format!(r"(?<=[;{{}}])\s*({IDENT})\s*=\s*\(\s*({IDENT})\s*=\s*(?P<value>{IDENT})\s*>>\s*({NUMBER})\s*\)\s*;"));
    let mut result: Vec<(Text, Text)> = vec![];
    for hit in finditer(&chain, clean, part.opening + 1, part.end) {
        let names: BTreeSet<Text> = [group(clean, &hit, 1), group(clean, &hit, 2), group(clean, &hit, 3)].iter().map(|x| x.to_vec()).collect();
        if !names.iter().all(|n| declarations.contains_key(n)) || names.iter().any(|n| types[n].is_none()) {
            continue;
        }
        if names.iter().any(|n| address_escape(body, n, &known)) {
            continue;
        }
        let mut ambiguous = false;
        for n in &names {
            let binding = re(&format!(r"\b({IDENT})(?:\s+\**\s*|\s*\*+\s*){}\s*(?=[;=,\[])", esc(n)));
            let count = finditer(&binding, body, 0, body.len())
                .iter()
                .filter(|m| {
                    let w = st(group(body, m, 1));
                    !matches!(w.as_str(), "return" | "goto" | "case" | "else")
                })
                .count();
            if count != 1 {
                ambiguous = true;
            }
        }
        if ambiguous {
            continue;
        }
        let value = group(clean, &hit, 3).to_vec();
        let (bits, signed) = types[&value].unwrap();
        if bits < 8 || (signed && bits == 8) {
            continue;
        }
        let shift = integer(group(clean, &hit, 4))?;
        if !(1..=7).contains(&shift) {
            continue;
        }
        let loads = finditer(
            &re(&format!(r"(?<=[;{{}}])\s*{}\s*=(?!=)\s*([^;{{}}]+);", esc(&value))),
            clean,
            part.opening + 1,
            hit[0].unwrap(),
        );
        let Some(load) = loads.last() else { continue };
        let rhs = strip(group(clean, load, 1));
        let Some(byte) = re(r"\*\s*\(\s*\(\s*(u8|unsigned\s+char)\s*\*\s*\)").match_at(rhs, 0) else { continue };
        let open = rhs.iter().position(|&c| c == '(').unwrap();
        if close_paren(rhs, open) != Some(rhs.len()) || scalar(group(rhs, &byte, 1), &ctx, arch, &[]) != Some((8, false)) {
            continue;
        }
        let operand = strip(slice(rhs, byte[1].unwrap(), rhs.len() - 1));
        let direct = re(&format!(r"(?:{IDENT})\Z")).match_at(operand, 0).is_some();
        if !(direct || (operand.first() == Some(&'(') && close_paren(operand, 0) == Some(operand.len()))) {
            continue;
        }
        let gap = slice(clean, load[1].unwrap(), hit[0].unwrap());
        if re(r"[{}]|\b(?:if|else|switch|for|while|do|goto|return|break|continue)\b").search(gap, 0).is_some() {
            continue;
        }
        let v = esc(&value);
        if re(&format!(r"\b{v}\s*(?:\+\+|--|(?:<<|>>|[+*/%&|^\-])?=(?!=))|(?:\+\+|--)\s*\b{v}\b")).search(gap, 0).is_some() {
            continue;
        }
        if names.iter().any(|n| {
            let seg = &clean[part.opening + 1..declarations[n].0];
            seg.iter().filter(|&&c| c == '{').count() != seg.iter().filter(|&&c| c == '}').count()
        }) {
            continue;
        }
        let (start, end) = (hit[6].unwrap(), hit[9].unwrap());
        let mut replacement = cs("(");
        replacement.extend_from_slice(group(rhs, &byte, 1));
        replacement.extend(cs(")("));
        replacement.extend_from_slice(&source[start..end]);
        replacement.push(')');
        result.push((cs(FAMILY), edit(source, &[(start, end, replacement)])));
        if result.len() >= 4 {
            break;
        }
    }
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "decoded_byte_repairs.variants" => {
            if a.len() != 6 || a[0] == "none" || a[1] == "none" || a[2] == "none" {
                return Some("ni".into());
            }
            let arch = if a[3] == "none" { None } else { Some(text(a[3])) };
            let language = if a[4] == "none" { None } else { Some(text(a[4])) };
            let Ok(bits) = (if a[5] == "none" { Ok(None) } else { a[5].parse::<i128>().map(Some) }) else { return Some("ni".into()) };
            let Some(v) = variants(&text(a[0]), &text(a[1]), &text(a[2]), arch.as_deref(), language.as_deref(), bits) else { return Some("ni".into()) };
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
