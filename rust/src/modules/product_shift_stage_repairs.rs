//! product_shift_stage_repairs.py: a shifted value feeding a product, staged in a scope of its own, plus the masked
//! product written in place. Complete for every argument; a source the Python's `line.source.index` would raise on is `ni`.
use super::integer_repair_support::{edit, view, View, IDENT};
use super::line_scan::{apply, lines, with_local, Line};
use super::loaded_byte_repairs::declarators;
use super::pattern_repairs::{finditer, find_text, re, re_m, slice, slice_from, Edit};
use super::wave3_m_util::strip;
use super::{cs, escape, rx};

type Text = Vec<char>;

const FAMILY: &str = "product_shift_stage";
const MASKED_PRODUCT: &str = "masked_product_stage";
const HOIST: &str = "product_shift_hoist";

fn cat(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

/// `_masked_products(source, part)`.
fn masked_products(source: &[char], part: &View) -> Vec<(String, Text)> {
    let body = part.body();
    if re_m(r"^\s*#").search(body, 0).is_some() || re(r"\b(?:asm|__asm__)\b").search(body, 0).is_some() {
        return vec![];
    }
    let masked = re_m(&format!(r"^[ \t]*({IDENT})\s*=\s*\(({IDENT})\s*&\s*(0[xX][0-9a-fA-F]{{1,8}})\)\s*\*\s*([1-9][0-9]{{0,9}})\s*;"));
    let mut result = vec![];
    for m in finditer(&masked, &part.clean, part.opening + 1, part.end) {
        let g = |k: usize| &part.clean[m[2 * k].unwrap()..m[2 * k + 1].unwrap()];
        let (name, src, mask_t, scale_t) = (g(1), g(2), g(3), g(4));
        let mask = u128::from_str_radix(&mask_t[2..].iter().collect::<String>(), 16).unwrap();
        let scale: u128 = scale_t.iter().collect::<String>().parse().unwrap();
        if !(0 < mask * scale && mask * scale <= 0x7fffffff) || scale == 1 {
            continue;
        }
        let nm: String = name.iter().collect();
        let declarations = declarations_text(body, name);
        let decl = re_m(&format!(r"^[ \t]*(?:u32|unsigned(?:\s+int)?)\s+{nm}\s*;")).search(body, 0);
        let complex = re_m(&format!(r"^\s*(?:{IDENT}\s+)+[^;\n=()]*[, (]\s*\**\s*{nm}\s*[;=,)\[]")).search(body, 0);
        let address = re(&format!(r"(?<!&)\&\s*\(?\s*{nm}\b")).search(body, 0);
        if decl.is_none() || declarations != 1 || complex.is_some() || address.is_some() {
            continue;
        }
        let (ms, me) = (m[0].unwrap(), m[1].unwrap());
        if slice(source, ms, me) != &part.clean[ms..me] {
            continue;
        }
        let whole = &part.clean[ms..me];
        let lead = whole.iter().take_while(|&&c| crate::scan::py_isspace(c)).count();
        let indent = &whole[..lead];
        let replacement = cat(&[indent, &cs("{ "), name, &cs(" = ("), src, &cs(" & "), mask_t, &cs("); "), name, &cs(" *= "), scale_t, &cs("; }")]);
        result.push((MASKED_PRODUCT.to_string(), edit(source, &[(ms, me, replacement)])));
    }
    result
}

/// `len([d for d in declarators(body, name) if not d[0].startswith('return ')])`.
fn declarations_text(body: &[char], name: &[char]) -> usize {
    let n: String = escape(name).iter().collect();
    let pattern = re(&format!(r"\b{IDENT}(?:\s+\**\s*|\s*\*+\s*)({n})\s*(?=[;=,)\[])"));
    let _ = declarators;
    pattern.find_all(body).iter().filter(|m| !body[m[0].unwrap()..].starts_with(&cs("return "))).count()
}

/// `_last_write(body, index, var)`.
fn last_write(body: &[Line], index: usize, var: &[char]) -> Option<usize> {
    let indent = body[index].indent();
    let mention = rx(&[&cs(r"(?<![\w.>])"), &escape(var), &cs(r"\b")], 0);
    let write = rx(&[&cs(r"^"), &escape(var), &cs(r"\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)")], 0);
    for i in (0..index).rev() {
        let line = &body[i];
        if line.indent().len() < indent.len() {
            return None;
        }
        if mention.search(&line.text, 0).is_none() {
            continue;
        }
        if line.indent() != indent || line.stripped().last() != Some(&';') {
            return None;
        }
        if write.match_at(line.stripped(), 0).is_some() {
            return Some(i);
        }
    }
    None
}

/// `variants(source, name)`; `None` where Python raises.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let body = lines(&part, source);
    let mut out = masked_products(source, &part);
    let head = re(r"[A-Za-z_]\w* = ");
    let shift = re(&format!(r"\(({IDENT}) >> (\d+)\)"));
    let star_end = re(r"\*\s*$");
    let star_start = re(r"\s*\*");
    let local = cs("shift_stage");
    for (li, line) in body.iter().enumerate() {
        let text = line.stripped();
        if head.match_at(text, 0).is_none() || text.last() != Some(&';') {
            continue;
        }
        for hit in shift.find_all(text) {
            let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
            if star_end.search(&text[..hs], 0).is_none() && star_start.match_at(slice_from(text, he), 0).is_none() {
                continue;
            }
            if rx(&[&cs(r"\b"), &local, &cs(r"\b")], 0).search(&part.clean, 0).is_some() {
                continue;
            }
            let Some(declaration) = with_local(source, &part, &cs("s32 shift_stage;")) else { continue };
            let (v, n) = (&text[hit[2].unwrap()..hit[3].unwrap()], &text[hit[4].unwrap()..hit[5].unwrap()]);
            let indent = line.indent();
            let scope = cat(&[indent, &cs("do\n"), indent, &cs("{\n"), indent, &cs("  "), &local, &cs(" = "), v, &cs(" >> "), n, &cs(";\n"),
                indent, &cs("}\n"), indent, &cs("while (0);\n")]);
            let whole = &text[hs..he];
            let p = find_text(&line.source, whole, 0)?;
            let replaced = cat(&[&line.source[..p], &local, &line.source[p + whole.len()..]]);
            let tail: Edit = (line.start, line.start + line.source.len(), replaced.clone());
            out.push((FAMILY.to_string(), apply(source, &[declaration.clone(), (line.start, line.start, scope), tail.clone()])));
            if let Some(after) = last_write(&body, li, v) {
                let stage = cat(&[body[after].indent(), &local, &cs(" = "), v, &cs(" >> "), n, &cs(";\n")]);
                out.push((HOIST.to_string(), apply(source, &[declaration, (body[after].end, body[after].end, stage), tail])));
            }
            break;
        }
    }
    let _ = strip;
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "product_shift_stage_repairs.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Some(r) => list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
            None => "ni".into(),
        }),
        _ => None,
    }
}
