//! masked_local_narrow.py: a word local that only ever holds `expr & MASK`, declared as the byte or halfword the mask fits.
//! Complete. `Err(Ni)` where Python's `int(mask, 0)` raises (a decimal mask with a leading zero).
use super::csource::{blank, find, strip};
use super::pattern_repairs::{close, finditer, group, re, re_m, slice, slice_from};
use super::wave3_m_util::{int0, sub};
use super::{cs, escape};

type Text = Vec<char>;
pub struct Ni;

const FAMILY: &str = "masked_local_narrow";
const LIMIT: usize = 8;
const WORD_TYPES: [&str; 8] = ["s32", "int", "u32", "unsigned int", "signed int", "long", "unsigned long", "unsigned"];

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

struct Decl {
    start: usize,
    end: usize,
    indent: Text,
    ty: Text,
}

/// `_narrow_type`: `Ok(None)` is Python's `None`.
fn narrow_type(clean: &[char], var: &[char], opening: usize, end: usize, decl: &Decl) -> Result<Vec<&'static str>, Ni> {
    let kind = sub(&re(r"\b(?:register|signed)\b"), &[], &decl.ty, 0);
    let kind = sub(&re(r"\s+"), &[' '], strip(&kind), 0);
    let kind_s: String = kind.iter().collect();
    let tyfull = &decl.ty;
    if !WORD_TYPES.contains(&kind_s.as_str())
        || re(r"volatile").search(tyfull, 0).is_some()
        || tyfull.contains(&'*')
        || slice(clean, decl.start, decl.end).contains(&'[')
    {
        return Ok(vec![]);
    }
    let mask = re(r"\s*=(?!=)\s*(?P<rhs>[^;{}]*?[^;{}\s])\s*&\s*(?P<mask>0[xX][0-9a-fA-F]+|\d+)[uUlL]*\s*;");
    let reversed = re(r"\s*=(?!=)\s*(?P<mask>0[xX][0-9a-fA-F]+|\d+)[uUlL]*\s*&\s*(?P<rhs>[^;{}]*[^;{}\s])\s*;");
    let pattern = re(&format!(r"(?<![\w.])(?<!->){}\b", esc(var)));
    let (mut widest, mut assigns) = (0u128, 0usize);
    for m in finditer(&pattern, clean, opening + 1, end) {
        let (ms, me) = (m[0].unwrap(), m[1].unwrap());
        if decl.start <= ms && ms < decl.end {
            continue;
        }
        let before = slice(clean, opening.max(ms.saturating_sub(2)), ms);
        let after = slice(clean, me, me + 80);
        if re(r"&\s*$").search(before, 0).is_some() && re(r"&&\s*$").search(before, 0).is_none() {
            return Ok(vec![]);
        }
        if re(r"\s*(?:\+\+|--|[-+*/%|&^]=|<<=|>>=)").match_at(after, 0).is_some() || re(r"(?:\+\+|--)\s*$").search(before, 0).is_some() {
            return Ok(vec![]);
        }
        if re(r"\s*=(?!=)").match_at(after, 0).is_some() {
            // the mask group is number 2 in `MASK` (after rhs) and 1 in `REVERSED` (before rhs)
            let (hit, which) = match mask.match_at(after, 0) {
                Some(h) => (Some(h), 2),
                None => (reversed.match_at(after, 0), 1),
            };
            let Some(hit) = hit else { return Ok(vec![]) };
            if re(r"(?:^|[;{}])\s*$").search(slice(clean, 0, ms), 0).is_none() {
                return Ok(vec![]);
            }
            let digits = group(after, &hit, which);
            if digits.iter().any(|c| !c.is_ascii()) {
                return Err(Ni);
            }
            let value = match int0(digits) {
                Ok(v) => v,
                Err(()) => return Err(Ni),
            };
            match value {
                Some(v) if 0 < v && v <= 0xFFFF => {
                    widest = widest.max(v);
                    assigns += 1;
                }
                _ => return Ok(vec![]),
            }
        }
    }
    if assigns == 0 {
        return Ok(vec![]);
    }
    // the unsigned width first; a signed one the mask also fits makes the truncation a value of its own
    let mut widths = vec![if widest <= 0xFF { "u8" } else { "u16" }];
    if widest <= 0x7F {
        widths.push("s8");
    }
    if widest <= 0x7FFF {
        widths.push("s16");
    }
    Ok(widths)
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Result<Vec<(Text, Text)>, Ni> {
    let Some(span) = find(source, name) else { return Ok(vec![]) };
    let clean = blank(source);
    let Some(opening) = (span.0..span.1.min(clean.len())).find(|&i| clean[i] == '{') else { return Ok(vec![]) };
    let end = match close(&clean, opening, '{', '}') {
        Some(e) if e != 0 => e,
        _ => return Ok(vec![]),
    };
    let declaration = re_m(r"^(?P<indent>[ \t]*)(?P<type>(?!(?:return|goto|else|case|default|break|continue)\b)[A-Za-z_][\w \t]*?[ \t*]+)(?P<name>[A-Za-z_]\w*)[ \t]*;[ \t]*\n");
    let mut names: Vec<(Text, Option<Decl>)> = vec![];
    for m in finditer(&declaration, &clean, opening + 1, end) {
        let before = slice(&clean, opening + 1, m[0].unwrap());
        if before.iter().filter(|&&c| c == '{').count() == before.iter().filter(|&&c| c == '}').count() {
            let n = group(&clean, &m, 3).to_vec();
            let d = Decl { start: m[0].unwrap(), end: m[1].unwrap(), indent: group(&clean, &m, 1).to_vec(), ty: group(&clean, &m, 2).to_vec() };
            match names.iter_mut().find(|e| e.0 == n) {
                Some(e) => e.1 = None,
                None => names.push((n, Some(d))),
            }
        }
    }
    let params: Vec<Text> = {
        let head = slice(&clean, span.0, opening);
        re(r"[A-Za-z_]\w*").find_all(head).iter().map(|m| group(head, m, 0).to_vec()).collect()
    };
    let mut targets: Vec<(&Text, &Decl, &'static str)> = vec![];
    let mut others: Vec<(&Text, &Decl, &'static str)> = vec![];
    for (var, decl) in &names {
        let Some(decl) = decl else { continue };
        if params.contains(var) {
            continue;
        }
        let widths = narrow_type(&clean, var, opening, end, decl)?;
        if let Some((&narrow, signed)) = widths.split_first() {
            targets.push((var, decl, narrow));
            others.extend(signed.iter().map(|&width| (var, decl, width)));
        }
    }
    if targets.is_empty() {
        return Ok(vec![]);
    }
    let build = |chosen: &[(&Text, &Decl, &'static str)]| -> Text {
        let mut sorted: Vec<_> = chosen.to_vec();
        sorted.sort_by_key(|t| std::cmp::Reverse(t.1.start));
        let mut text = source.to_vec();
        for (var, decl, narrow) in sorted {
            let register = if re(r"\bregister\b").search(&decl.ty, 0).is_some() { "register " } else { "" };
            let mut next = slice(&text, 0, decl.start).to_vec();
            next.extend_from_slice(&decl.indent);
            next.extend(cs(&format!("{register}{narrow} ")));
            next.extend_from_slice(var);
            next.extend(cs(";\n"));
            next.extend_from_slice(slice_from(&text, decl.end));
            text = next;
        }
        text
    };
    let mut out: Vec<(Text, Text)> = targets.iter().map(|t| (cs(FAMILY), build(&[*t]))).collect();
    if targets.len() > 1 {
        out.push((cs(FAMILY), build(&targets)));
    }
    out.extend(others.iter().map(|t| (cs(FAMILY), build(&[*t]))));
    Ok(out.into_iter().filter(|(_, t)| t != source).take(LIMIT).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "masked_local_narrow.variants" => match variants(&text(a[0]), &text(a[1])) {
            Ok(r) => Some(list(&r, |(f, t)| tuple(&[s(f), s(t)]))),
            Err(Ni) => Some("ni".to_string()),
        },
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_small_mask_also_offers_the_signed_widths() {
        let source = cs("void f(void) {\n    s32 frame;\n    frame = g & 3;\n    h(frame);\n}\n");
        let out: Vec<String> = variants(&source, &cs("f")).ok().unwrap().iter().map(|(_, t)| t.iter().collect()).collect();
        assert_eq!(out.len(), 3);
        assert!(out[0].contains("u8 frame;") && out[1].contains("s8 frame;") && out[2].contains("s16 frame;"));
    }
}
