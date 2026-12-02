//! ramp_loop_shapes.py: five spellings of one clamped colour-ramp loop that GCC 2.7.2 allocates differently, and the combination that pays off.
//! `variants` answers `None` (ni) where Python raises (an `AttributeError` for a declaration that vanished from the edited body).
use super::csource::{sub, strip};
use super::integer_repair_support::view;
use super::pattern_repairs::{slice, slice_from};
use super::{cs, escape, rx};
use crate::pyre::{Regex, MULTILINE};

const PRODUCT: &str = "product_inline";
const UNMASKED: &str = "product_unmasked_inline";
const MASK_DROP: &str = "product_mask_drop";
const NARROW: &str = "narrow_masked_local";
const ADDRESS: &str = "global_address_inline";
const CONSTANT: &str = "constant_local_before_copy";
const RMW: &str = "rmw_after_load";
const COMBINED: &str = "ramp_loop_combined";
const LIMIT: usize = 14;
const IDENT: &str = r"[A-Za-z_]\w*";

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;

fn pat(p: &str, flags: u32) -> Regex { rx(&[&cs(&p.replace("@I", IDENT))], flags) }
fn st(x: &[char]) -> String { x.iter().collect() }
fn t(s: &str) -> Text { cs(s) }
fn cap<'a>(text: &'a [char], m: &[Option<usize>], n: usize) -> Option<&'a [char]> {
    match (m.get(2 * n).copied().flatten(), m.get(2 * n + 1).copied().flatten()) { (Some(a), Some(b)) => Some(&text[a..b]), _ => None }
}
fn cat(parts: &[&[char]]) -> Text { parts.iter().flat_map(|p| p.iter().copied()).collect() }
fn esc(x: &str) -> String { st(&escape(&t(x))) }
fn word(name: &str) -> Regex { pat(&format!(r"(?<![\w.>]){}(?![\w])", esc(name)), 0) }
fn uses(text: &[char], name: &str) -> Vec<Caps> { word(name).find_all(text) }
fn assigned(text: &[char], name: &str) -> bool {
    let n = esc(name);
    pat(&format!(r"(?<![\w.>]){n}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)|\+\+\s*{n}\b|\b{n}\s*\+\+"), 0).search(text, 0).is_some()
}
fn declaration(body: &[char], local: &str) -> Option<Caps> {
    pat(&format!(r"^[ \t]*(?:s32|u32|int|unsigned int)\s+{}\s*;[ \t]*\n", esc(local)), MULTILINE).search(body, 0)
}

type Out = Vec<(String, Text)>;

/// `product(body)`; `None`: Python raises.
fn product(body: &[char]) -> Option<Out> {
    let mut out: Out = vec![];
    let masked_re = pat(r"(?:\(?(?P<inner>.*?)\)?\s*&\s*0xFFFF[uU]?)\Z", 0);
    for hit in pat(r"^(?P<indent>[ \t]*)(?P<v>@I)\s*=\s*(?P<e>[^;\n{}]*\*[^;\n{}]*);[ \t]*\n", MULTILINE).find_all(body) {
        let local = st(cap(body, &hit, 2).unwrap());
        let expr = strip(cap(body, &hit, 3).unwrap()).to_vec();
        if declaration(body, &local).is_none() { continue; }
        let rest = slice_from(body, hit[1].unwrap());
        if uses(slice(body, 0, hit[0].unwrap()), &local).len() != 1 || assigned(rest, &local) || uses(rest, &local).len() < 2 { continue; }
        let names: Vec<String> = pat("@I", 0).find_all(&expr).iter().map(|m| st(&expr[m[0].unwrap()..m[1].unwrap()])).collect();
        if names.iter().any(|n| assigned(rest, n)) { continue; }
        let masked = masked_re.match_at(&expr, 0);
        let plain: Option<Text> = masked.as_ref().map(|m| cat(&[&t("("), strip(cap(&expr, m, 1).unwrap()), &t(")")]));
        if let Some(pl) = &plain {
            let (es, ee) = (cap(body, &hit, 3).map(|_| hit[6].unwrap()).unwrap(), hit[7].unwrap());
            out.push((MASK_DROP.into(), cat(&[slice(body, 0, es), pl, slice_from(body, ee)])));
        }
        let product_text = cat(&[&t("("), &expr, &t(")")]);
        for (family, text) in [(PRODUCT, Some(product_text)), (UNMASKED, plain)] {
            let Some(text) = text else { continue };
            let edited = cat(&[slice(body, 0, hit[0].unwrap()), &sub(&word(&local), rest, &text)]);
            let decl = declaration(&edited, &local)?;
            out.push((family.into(), cat(&[slice(&edited, 0, decl[0].unwrap()), slice_from(&edited, decl[1].unwrap())])));
        }
    }
    Some(out)
}

fn narrow_local(body: &[char]) -> Vec<Text> {
    let mut out = vec![];
    let mask1 = pat(r"\s*\)?\s*&\s*(0xFFFF|0xFF)\b", 0);
    let mask2 = pat(r"\s*\)?\s*&\s*(0xFFFF|0xFF)", 0);
    let write = pat(r"\s*=(?!=)", 0);
    for hit in pat(r"^(?P<indent>[ \t]*)(?:s32|int|u32)\s+(?P<v>@I)\s*;", MULTILINE).find_all(body) {
        let local = st(cap(body, &hit, 2).unwrap());
        let vstart = hit[4].unwrap();
        let us: Vec<Caps> = uses(body, &local).into_iter().filter(|m| m[0].unwrap() != vstart).collect();
        let masked: Vec<&Caps> = us.iter().filter(|m| mask1.match_at(slice_from(body, m[1].unwrap()), 0).is_some()).collect();
        let writes = us.iter().filter(|m| write.match_at(slice_from(body, m[1].unwrap()), 0).is_some()).count();
        if masked.is_empty() || masked.len() + writes != us.len() { continue; }
        let mut kinds: Vec<String> = vec![];
        for m in &masked {
            let rest = slice_from(body, m[1].unwrap());
            let k = st(cap(rest, &mask2.match_at(rest, 0).unwrap(), 1).unwrap());
            if !kinds.contains(&k) { kinds.push(k); }
        }
        if kinds.len() != 1 { continue; }
        let narrow = if kinds[0] == "0xFFFF" { "u16" } else { "u8" };
        out.push(cat(&[slice(body, 0, hit[0].unwrap()), &t(&format!("{}{narrow} {local};", st(cap(body, &hit, 1).unwrap()))), slice_from(body, hit[1].unwrap())]));
    }
    out
}

fn address_local(body: &[char]) -> Vec<Text> {
    let mut out = vec![];
    let star_end = pat(r"\*\s*$", 0);
    for hit in pat(r"^[ \t]*(?P<t>@I(?:\s+@I)?)\s*\*\s*(?P<v>@I)\s*=\s*&\s*(?P<sym>@I)\s*;[ \t]*\n", MULTILINE).find_all(body) {
        let kind = st(cap(body, &hit, 1).unwrap());
        let local = st(cap(body, &hit, 2).unwrap());
        let symbol = st(cap(body, &hit, 3).unwrap());
        let rest = slice_from(body, hit[1].unwrap());
        let us = uses(rest, &local);
        if us.is_empty() || assigned(rest, &local) || assigned(rest, &symbol) || !uses(slice(body, 0, hit[0].unwrap()), &local).is_empty() { continue; }
        if us.iter().any(|m| { let s = m[0].unwrap(); star_end.search(slice(rest, s.saturating_sub(4), s), 0).is_none() }) { continue; }
        let text = sub(&pat(&format!(r"\*\s*{}\b", esc(&local)), 0), rest, &t(&format!("*({kind} *)((char *)&{symbol})")));
        out.push(cat(&[slice(body, 0, hit[0].unwrap()), &text]));
    }
    out
}

fn find_from(body: &[char], needle: &str, from: usize) -> Option<usize> {
    let n = t(needle);
    (from..body.len()).find(|&i| body[i..].starts_with(&n))
}

fn constant_local(body: &[char]) -> Vec<Text> {
    let mut out = vec![];
    let line_re = pat(r"\s*@I(?:\s+@I)?\s*\**\s*@I\s*=\s*[^;]*;\s*$", 0);
    for lp in pat(r"^(?P<indent>[ \t]*)do\s*\n?[ \t]*\{", MULTILINE).find_all(body) {
        let Some(end) = find_from(body, "while", lp[1].unwrap()) else { continue };
        let region = slice(body, lp[1].unwrap(), end);
        for u in pat(r"(?<![\w.>])(?P<c>0x[0-9A-Fa-f]{2,4}|[1-9][0-9]{2,4})\s*-\s*(?=[\w(])", 0).find_all(region) {
            let pre = slice(body, 0, lp[0].unwrap());
            let trimmed = &pre[..pre.iter().rposition(|&c| c != '\n').map_or(0, |p| p + 1)];
            let lines: Vec<&[char]> = trimmed.split(|&c| c == '\n').collect();
            let mut first = lines.len();
            while first > 0 && line_re.match_at(lines[first - 1], 0).is_some() { first -= 1; }
            if first == lines.len() { continue; }
            let constant = cap(region, &u, 1).unwrap().to_vec();
            let name = format!("k{}", st(&constant.iter().copied().filter(|c| c.is_alphanumeric() || *c == '_').collect::<Vec<_>>()));
            let at = lines[..first].iter().map(|l| l.len()).sum::<usize>() + first.saturating_sub(1) + if first > 0 { 1 } else { 0 };
            let at = if first == 0 { 0 } else { at };
            let wh = lp[1].unwrap() + u[0].unwrap();
            if word(&name).search(body, 0).is_some() { continue; }
            let indent: Text = lines[first].iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect();
            let text = cat(&[slice(body, 0, at), &indent, &t(&format!("s32 {name} = {};\n", st(&constant))), slice(body, at, wh), &t(&name), slice_from(body, wh + constant.len())]);
            out.push(text);
            break;
        }
    }
    out
}

fn rmw_after_load(body: &[char]) -> Vec<Text> {
    let mut out = vec![];
    let r = pat(r"^(?P<indent>[ \t]*)(?P<lhs>\*\(\((?P<t>u8|s8|u16|s16|u32|s32) \*\)[^;\n]*?\))\s*\+=\s*(?P<k>[^;\n]+);[ \t]*\n(?P<fence>[ \t]*do\s*\n?[ \t]*\{\s*(?P<load>@I\s*=\s*@I\s*;)\s*(?P<rest>[^{}]*?)\}\s*while\s*\(\s*0\s*\)\s*;[ \t]*\n)", MULTILINE);
    for hit in r.find_all(body) {
        let g = |n: usize| st(cap(body, &hit, n).unwrap());
        let (indent, lhs, kind, k, load) = (g(1), g(2), g(3), g(4), g(6));
        let tname = "rmwOld";
        if word(tname).search(body, 0).is_some() { continue; }
        let rest = st(strip(cap(body, &hit, 7).unwrap()));
        let fence = if rest.is_empty() { String::new() } else { format!("{indent}do {{ {rest} }} while (0);\n") };
        let block = format!("{indent}{{ {kind} {tname} = {lhs};\n{indent}{load}\n{indent}{lhs} = {tname} + {k};\n{fence}{indent}}}\n");
        out.push(cat(&[slice(body, 0, hit[0].unwrap()), &t(&block), slice_from(body, hit[1].unwrap())]));
    }
    out
}

/// `variants(source, name)`; `None`: Python raises.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let head = slice(source, 0, part.opening + 1);
    let body = slice(source, part.opening + 1, part.end - 1);
    let tail = slice_from(source, part.end - 1);
    let wrap = |x: &[char]| cat(&[head, x, tail]);
    let mut out: Vec<(Text, Text)> = vec![];
    let prod = product(body)?;
    for (f, x) in &prod { out.push((t(f), wrap(x))); }
    for x in narrow_local(body) { out.push((t(NARROW), wrap(&x))); }
    for x in address_local(body) { out.push((t(ADDRESS), wrap(&x))); }
    for x in constant_local(body) { out.push((t(CONSTANT), wrap(&x))); }
    for x in rmw_after_load(body) { out.push((t(RMW), wrap(&x))); }
    let (mut current, mut applied) = (body.to_vec(), 0);
    for step in 0..5 {
        let found: Vec<Text> = match step {
            0 => product(&current)?.into_iter().filter(|(f, _)| f == UNMASKED).map(|(_, x)| x).take(1).collect(),
            1 => narrow_local(&current).into_iter().take(1).collect(),
            2 => address_local(&current).into_iter().take(1).collect(),
            3 => rmw_after_load(&current).into_iter().take(1).collect(),
            _ => constant_local(&current).into_iter().take(1).collect(),
        };
        if let Some(f) = found.into_iter().next() {
            current = f;
            applied += 1;
            if applied > 1 { out.push((t(COMBINED), wrap(&current))); }
        }
    }
    out.truncate(LIMIT + 6);
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "ramp_loop_shapes.variants" => Some(variants(&text(a[0]), &text(a[1])).map_or("ni".into(), |r| list(&r, |(f, x)| tuple(&[s(f), s(x)])))),
        _ => None,
    }
}
