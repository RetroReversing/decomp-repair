//! mask_local_retype.py: a local set only from `E & 0xFF` retyped narrow with the mask dropped, or the reverse.
//! Complete; `ni` where the Python raises (`int(text, 0)` of a decimal with a leading zero).
use super::csource::{blank, find};
use super::pattern_repairs::{close, finditer, group, re, re_m, slice, splice, Edit};
use super::wave3_m_util::{int0, strip};
use super::{cs, escape};
use std::collections::BTreeSet;

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;

const FAMILY: &str = "mask_local_retype";
const REVERSE: &str = "narrow_unmask";
const LIMIT: usize = 8;
const INTEGER: [&str; 16] = [
    "s8", "u8", "s16", "u16", "s32", "u32", "int", "unsigned int", "signed int", "unsigned", "short", "unsigned short", "char",
    "unsigned char", "signed char", "signed short",
];
const NUMBER: &str = r"0[xX][0-9a-fA-F]+|\d+";

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn narrow_of(mask: u128) -> Option<&'static str> {
    match mask {
        0xFF => Some("u8"),
        0xFFFF => Some("u16"),
        _ => None,
    }
}

/// `int(text, 0)` as a `NARROW` key: `Err` where Python raises, `None` for a value that is no key.
fn mask_value(t: &[char]) -> Result<Option<u128>, ()> {
    int0(t)
}

struct Item {
    decl: (usize, usize),
    line: Text,
    rewrites: Vec<Edit>,
    var: Text,
}

type Found = (usize, usize, Text, Option<u128>);

/// `_scan(clean, var, opening, end, decl)`: every assignment of `var`, `Ok(None)` when it isn't a plain local.
fn scan(clean: &[char], var: &[char], opening: usize, end: usize, decl: &Caps) -> Result<Option<(Text, Vec<Found>)>, ()> {
    let kind_raw = group(clean, decl, 2);
    let kind = re(r"\b(?:register)\b").find_all(kind_raw).iter().rev().fold(kind_raw.to_vec(), |mut acc, m| {
        acc.drain(m[0].unwrap()..m[1].unwrap());
        acc
    });
    let kind = super::csource::sub(&re(r"\s+"), &kind, &[' ']);
    let kind: Text = strip(&kind).to_vec();
    let ks = st(&kind);
    if !INTEGER.contains(&ks.as_str()) || st(kind_raw).contains("volatile") || kind_raw.contains(&'*') {
        return Ok(None);
    }
    let pattern = re(&format!(r"(?<![\w.])(?<!->){}\b", st(&escape(var))));
    let mask_re = re(&format!(r"\s*=(?!=)\s*([^;{{}}]*?[^;{{}}\s])\s*&\s*({NUMBER})[uUlL]*\s*;"));
    let rev_re = re(&format!(r"\s*=(?!=)\s*({NUMBER})[uUlL]*\s*&\s*([^;{{}}]*[^;{{}}\s])\s*;"));
    let plain_re = re(r"\s*=(?!=)\s*([^;{}]*?[^;{}\s])\s*;");
    let (and_end, and_and) = (re(r"&\s*$"), re(r"&&\s*$"));
    let compound = re(r"\s*(?:\+\+|--|[-+*/%|&^]=|<<=|>>=|\[)");
    let incr = re(r"(?:\+\+|--)\s*$");
    let assign = re(r"\s*=(?!=)");
    let stmt_start = re(r"(?:^|[;{}])\s*$");
    let mut found: Vec<Found> = vec![];
    for m in finditer(&pattern, clean, opening + 1, end) {
        let (ms, me) = (m[0].unwrap(), m[1].unwrap());
        if decl[0].unwrap() <= ms && ms < decl[1].unwrap() {
            continue;
        }
        let before = slice(clean, opening.max(ms.saturating_sub(2)), ms);
        let after = slice(clean, me, me + 400);
        if and_end.search(before, 0).is_some() && and_and.search(before, 0).is_none() {
            return Ok(None);
        }
        if compound.match_at(after, 0).is_some() || incr.search(before, 0).is_some() {
            return Ok(None);
        }
        if assign.match_at(after, 0).is_some() {
            if stmt_start.search(&clean[..ms], 0).is_none() {
                return Ok(None);
            }
            let mut hit: Option<(Caps, usize, usize)> = None; // caps, rhs group, mask group
            if let Some(h) = mask_re.match_at(after, 0) {
                hit = Some((h, 1, 2));
            } else if let Some(h) = rev_re.match_at(after, 0) {
                hit = Some((h, 2, 1));
            }
            if let Some((h, rg, mg)) = &hit {
                let value = mask_value(group(after, h, *mg))?;
                if value.is_some_and(|v| narrow_of(v).is_some()) {
                    found.push((me, me + h[1].unwrap(), group(after, h, *rg).to_vec(), value));
                    continue;
                }
            }
            let Some(p) = plain_re.match_at(after, 0) else { return Ok(None) };
            found.push((me, me + p[1].unwrap(), group(after, &p, 1).to_vec(), None));
        }
    }
    Ok(Some((kind, found)))
}

fn register_prefix(kind_raw: &[char]) -> &'static str {
    if re(r"\bregister\b").search(kind_raw, 0).is_some() { "register " } else { "" }
}

/// `variants(source, name, asm='')`; `Err` where the Python raises.
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Result<Vec<(String, Text)>, ()> {
    let Some(span) = find(source, name) else { return Ok(vec![]) };
    let clean = blank(source);
    let Some(opening) = (span.0..span.1.min(clean.len())).find(|&i| clean[i] == '{') else { return Ok(vec![]) };
    let end = match close(&clean, opening, '{', '}') {
        Some(e) if e != 0 => e,
        _ => return Ok(vec![]),
    };
    let params: BTreeSet<Text> = re(r"[A-Za-z_]\w*").find_all(slice(&clean, span.0, opening)).iter().map(|m| clean[span.0 + m[0].unwrap()..span.0 + m[1].unwrap()].to_vec()).collect();
    let decl_re = re_m(r"^([ \t]*)((?!(?:return|goto|else|case|default|break|continue)\b)[A-Za-z_][\w \t]*?[ \t*]+)([A-Za-z_]\w*)[ \t]*;[ \t]*\n");
    let mut seen: Vec<(Text, Option<Caps>)> = vec![];
    for m in finditer(&decl_re, &clean, opening + 1, end) {
        let before = slice(&clean, opening + 1, m[0].unwrap());
        if before.iter().filter(|&&c| c == '{').count() == before.iter().filter(|&&c| c == '}').count() {
            let n = group(&clean, &m, 3).to_vec();
            match seen.iter_mut().find(|(k, _)| *k == n) {
                Some(entry) => entry.1 = None,
                None => seen.push((n, Some(m))),
            }
        }
    }
    let mut masks: BTreeSet<u128> = BTreeSet::new();
    for m in re(r"\bandi\s+\$\w+\s*,\s*\$\w+\s*,\s*(0x[0-9a-fA-F]+|\d+)").find_all(asm) {
        if let Some(v) = int0(group(asm, &m, 1))? {
            masks.insert(v);
        }
    }
    let mut out: Vec<(&str, Item)> = vec![];
    for (var, decl) in &seen {
        let Some(decl) = decl else { continue };
        if params.contains(var) {
            continue;
        }
        let Some((kind, found)) = scan(&clean, var, opening, end, decl)? else { continue };
        if found.is_empty() {
            continue;
        }
        let kind_raw = group(&clean, decl, 2);
        let indent = st(group(&clean, decl, 1));
        let dspan = (decl[0].unwrap(), decl[1].unwrap());
        let widths: Vec<Option<u128>> = {
            let mut w: Vec<Option<u128>> = vec![];
            for f in &found {
                if !w.contains(&f.3) {
                    w.push(f.3);
                }
            }
            w
        };
        let ks = st(&kind);
        if !widths.contains(&None) && widths.len() == 1 {
            let width = widths[0].unwrap();
            if !asm.is_empty() && !masks.contains(&width) {
                continue;
            }
            let narrow = narrow_of(width).unwrap();
            let line = cs(&format!("{indent}{}{narrow} {};\n", register_prefix(kind_raw), st(var)));
            let drop: Vec<Edit> = found.iter().map(|(s, e, r, _)| (*s, *e, cs(&format!(" = {};", st(r))))).collect();
            out.push((FAMILY, Item { decl: dspan, line: line.clone(), rewrites: drop, var: var.clone() }));
            if ks != narrow {
                out.push((FAMILY, Item { decl: dspan, line, rewrites: vec![], var: var.clone() }));
            }
        } else if widths == [None] && ["u8", "u16", "unsigned char", "unsigned short"].contains(&ks.as_str()) && !asm.is_empty() {
            let width: u128 = if ks == "u8" || ks == "unsigned char" { 0xFF } else { 0xFFFF };
            let hexw = format!("{width:X}");
            if !masks.contains(&width) || re(&format!(r"(?i)&\s*(?:0[xX]0*{hexw}|{width})\b")).search(slice(&clean, opening, end), 0).is_some() {
                continue;
            }
            let number = re(&format!(r"(?:{NUMBER})\Z"));
            if found.iter().any(|(_, _, r, _)| {
                number.match_at(strip(r), 0).is_some() || (!r.contains(&'(') && !r.contains(&'[') && !strip(r).contains(&' '))
            }) {
                continue;
            }
            let line = cs(&format!("{indent}{}s32 {};\n", register_prefix(kind_raw), st(var)));
            let wide: Vec<Edit> = found.iter().map(|(s, e, r, _)| (*s, *e, cs(&format!(" = ({}) & 0x{hexw};", st(r))))).collect();
            out.push((REVERSE, Item { decl: dspan, line, rewrites: wide, var: var.clone() }));
        }
    }
    if out.is_empty() {
        return Ok(vec![]);
    }
    let build = |items: &[&Item]| -> Text {
        let mut edits: Vec<Edit> = vec![];
        for item in items {
            edits.push((item.decl.0, item.decl.1, item.line.clone()));
            edits.extend(item.rewrites.iter().cloned());
        }
        edits.sort_by(|a, b| b.cmp(a));
        splice(source.to_vec(), &edits)
    };
    let mut children: Vec<(String, Text)> = out.iter().map(|(f, item)| (f.to_string(), build(&[item]))).collect();
    for family in [FAMILY, REVERSE] {
        let grp: Vec<&Item> = out.iter().filter(|(f, i)| *f == family && !i.rewrites.is_empty()).map(|(_, i)| i).collect();
        let vars: BTreeSet<&Text> = grp.iter().map(|i| &i.var).collect();
        if vars.len() > 1 {
            let mut first: Vec<&Item> = vec![];
            for item in &grp {
                if !first.iter().any(|f| f.var == item.var) {
                    first.push(item);
                }
            }
            children.push((family.to_string(), build(&first)));
        }
    }
    Ok(children.into_iter().filter(|(_, t)| t[..] != *source).take(LIMIT).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "mask_local_retype.variants" => {
            let asm = if a.len() > 2 { text(a[2]) } else { vec![] };
            let r = variants(&text(a[0]), &text(a[1]), &asm).ok()?;
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
