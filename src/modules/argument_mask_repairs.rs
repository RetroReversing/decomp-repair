//! argument_mask_repairs.py: capture a stable scalar parameter's mask before a single backward label (`variants(source,
//! name, header='')`). Complete; `ni` only for a mask literal of more than 4300 digits (Python's `int` raises).
use super::integer_repair_support::{edit, integer, view, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, rstrip, Edit};
use super::pointer_pair_repairs::qualified_types;
use super::wave21a_util::*;
use super::wave3_m_util::{fullmatch, strip, sub};
use super::cs;
use std::collections::BTreeSet;

const FAMILY: &str = "loop_argument_mask";

fn split_type(t: &[char]) -> Vec<Text> {
    t.split(|&c| crate::scan::py_isspace(c)).filter(|w| !w.is_empty()).map(|w| w.to_vec()).collect()
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Result<Vec<(&'static str, Text)>, Bail> {
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    let clean = &part.clean;
    if re_m(r"\b(?:volatile|const|restrict|asm|__asm__|setjmp|longjmp)\b|^\s*#").search(clean, 0).is_some() {
        return Ok(vec![]);
    }
    let head = &clean[..part.opening];
    let Some(signature) = re(&format!(r"\b{}\s*\(([^()]*)\)\s*$", esc(name))).search(head, 0) else { return Ok(vec![]) };
    let params_text = group(head, &signature, 1);
    let parameter = cs(&format!(r"\s*(int|signed int|unsigned int|s32|u32)\s+({IDENT})\s*"));
    let mut parameters: Vec<(Text, Text)> = vec![];
    for p in params_text.split(|&c| c == ',') {
        let Some(m) = fullmatch(&[&parameter], 0, p) else { return Ok(vec![]) };
        parameters.push((group(p, &m, 1).to_vec(), group(p, &m, 2).to_vec()));
    }
    let body = part.body();
    let labels = finditer(&re(&format!(r"\b({IDENT})\s*:(?!:)")), body, 0, body.len());
    let jumps = finditer(&re(&format!(r"\bgoto\s+({IDENT})\s*;")), body, 0, body.len());
    if labels.len() != 1 || jumps.len() != 1 || group(body, &labels[0], 1) != group(body, &jumps[0], 1) || labels[0][1].unwrap() >= jumps[0][0].unwrap() {
        return Ok(vec![]);
    }
    let (label, jump) = (&labels[0], &jumps[0]);
    let label_name = group(body, label, 1);
    if label_name == cs("case").as_slice() || label_name == cs("default").as_slice() || re(r"\b(?:case|default)\b").search(body, 0).is_some() {
        return Ok(vec![]);
    }
    let prefix = rstrip(&body[..label[0].unwrap()]);
    if let Some(&l) = prefix.last() {
        if !";{}".contains(l) {
            return Ok(vec![]);
        }
    }
    let fresh = "__repair_argument_mask";
    if word_re(&cs(fresh)).search(clean, 0).is_some() {
        return Ok(vec![]);
    }
    let context = sub(&re(r"\\\r?\n"), &cs(" "), header, 0);
    let ident = re(IDENT);
    let idents_of = |t: &[char]| -> BTreeSet<Text> { ident.find_all(t).iter().map(|m| t[m[0].unwrap()..m[1].unwrap()].to_vec()).collect() };
    let define = re_m(&format!(r"^[ \t]*#[ \t]*define[ \t]+({IDENT})(\([^\n)]*\))?[ \t]*([^\n]*)"));
    let literal_macro = cs(r"\s*\(*\s*(?:\(\s*void\s*\*\s*\)\s*)?(?:0[xX][0-9a-fA-F]+|[0-9]+)[uUlL]*\s*\)*\s*");
    let body_idents = idents_of(body);
    let mut out: Vec<(&'static str, Text)> = vec![];
    for (typ, arg) in &parameters {
        let a = esc(arg);
        if typ == &cs("s32") || typ == &cs("u32") {
            let expected = cs(if typ == &cs("s32") { r"(?:signed\s+)?int" } else { r"unsigned\s+int" });
            let mut scan = context.clone();
            scan.extend_from_slice(&source[..part.opening]);
            let aliases = re(&format!(r"\btypedef\s+([^;{{}}]+)\s+{}\s*;", st(typ))).find_all(&scan);
            if aliases.len() != 1 || fullmatch(&[&expected], 0, strip(group(&scan, &aliases[0], 1))).is_none() {
                continue;
            }
        }
        let volatile_ctx = sub(&re(r"\bconst\b"), &cs("volatile"), &context, 0);
        let type_words = split_type(typ);
        if type_words.iter().any(|w| qualified_types(&volatile_ctx).contains(w)) {
            continue;
        }
        let mut used = body_idents.clone();
        used.extend(type_words.iter().cloned());
        used.insert(arg.clone());
        let mut skip = false;
        for m in finditer(&define, &context, 0, context.len()) {
            if used.contains(group(&context, &m, 1)) && (m[4].is_some() || fullmatch(&[&literal_macro], 0, group(&context, &m, 3)).is_none()) {
                skip = true;
                break;
            }
        }
        if skip {
            continue;
        }
        if re(&format!(r"(?&)\s*(?:\(\s*)*{a}\b")).search(body, 0).is_some() {
            continue;
        }
        if re(&format!(r"\b{a}\s*(?:\)\s*)*(?:=(?!=)|[+*/%&|^-]=|<<=|>>=|\+\+|--)|(?:\+\+|--)\s*(?:\(\s*)*\b{a}\b")).search(body, 0).is_some() {
            continue;
        }
        if re(&format!(r"\b{IDENT}\s+(?:\*\s*|\(\s*)*{a}\s*(?:\)\s*)*(?=[;=,\[])")).search(body, 0).is_some() {
            continue;
        }
        let mask = re(&format!(r"\(\s*{a}\s*&\s*(0[xX][0-9a-fA-F]+|[0-9]+)\s*\)"));
        let hits = finditer(&mask, body, label[1].unwrap(), jump[0].unwrap());
        let mut literals: Vec<Text> = vec![];
        for h in &hits {
            let l = group(body, h, 1).to_vec();
            if !literals.contains(&l) {
                literals.push(l);
            }
        }
        for literal in literals {
            let lower_hex = literal.len() >= 2 && literal[0] == '0' && (literal[1] == 'x' || literal[1] == 'X');
            if literal[0] == '0' && literal.len() > 1 && !lower_hex {
                continue;
            }
            match integer(&literal) {
                Some(v) if 0 < v && v <= 0x7fff_ffff => {}
                Some(_) => continue,
                None if literal.len() > 4300 => return Err(Bail),
                None => continue,
            }
            let selected: Vec<&Vec<Option<usize>>> = hits.iter().filter(|h| group(body, h, 1) == literal.as_slice()).collect();
            let offset = part.opening + 1;
            let declaration = if typ == &cs("unsigned int") || typ == &cs("u32") { "unsigned int" } else { "int" };
            let lit = st(&literal);
            let mut changes: Vec<Edit> = vec![
                (offset, offset, cs(&format!("\n{declaration} {fresh};\n"))),
                (offset + label[0].unwrap(), offset + label[0].unwrap(), cs(&format!("{fresh} = {} & {lit};\n", st(arg)))),
            ];
            changes.extend(selected.iter().map(|h| (offset + h[0].unwrap(), offset + h[1].unwrap(), cs(fresh))));
            out.push((FAMILY, edit(source, &changes)));
            if out.len() == 4 {
                return Ok(out);
            }
        }
    }
    Ok(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::text;
    match name {
        "argument_mask_repairs.variants" => {
            let h = text(a.get(2).copied().unwrap_or("-"));
            Some(variants(&text(a[0]), &text(a[1]), &h).map_or("ni".to_string(), |r| encode(&r)))
        }
        _ => None,
    }
}
