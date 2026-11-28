//! combined_store_repairs.py: fold a staged signed half-offset and base load back into their consuming store.
//! `variants(source, name)`.
use super::csource::splitlines;
use super::integer_repair_support::{locals_for, view, IDENT};
use super::pattern_repairs::{group, re, re_m, rstrip, lstrip, slice, slice_from, span};
use super::wave3_m_util::{fullmatch, grp};
use super::cs;

const FAMILY: &str = "combined_half_offset_store";
const LINE: &str = r"[ \t]*\n[ \t]*";
const ASSIGN: &str = r"[ \t]*=[ \t]*";
const EXPR: &str = r"[^;{}\n]+";

/// `_ordinary(expression)`: m2c's integer arithmetic and explicit indirections only.
fn ordinary(expression: &[char]) -> bool {
    fullmatch(&[&cs(r"[\w ()\t*+\-]+")], 0, expression).is_some()
        && re(r"\+\+|--|\b\w+\s*\(|\bvolatile\b").search(expression, 0).is_none()
}

/// `_private_uses(body, name)`: every other read needs a new definition in its own straight-line block.
fn private_uses(body: &[char], name: &[char]) -> bool {
    let n: String = name.iter().collect();
    let breaker = re(r"[{}:#?]|\b(?:if|else|while|for|do|switch|goto|continue|break|return)\b");
    let word = re(&format!(r"\b{n}\b"));
    let decl = format!(r"\s*(?:s32|u32)\s+{n}\s*;\s*");
    let write = format!(r"\s*{n}\s*=\s*([^;]+);\s*");
    let mut assigned = false;
    for line in splitlines(body) {
        if breaker.search(line, 0).is_some() {
            assigned = false;
        }
        if word.search(line, 0).is_none() {
            continue;
        }
        if fullmatch(&[&cs(&decl)], 0, line).is_some() {
            continue;
        }
        let w = fullmatch(&[&cs(&write)], 0, line);
        match w {
            Some(m) if word.search(grp(line, &m, 1).unwrap(), 0).is_none() => assigned = true,
            _ => {
                if !assigned {
                    return false;
                }
            }
        }
    }
    true
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    if !source.windows(2).any(|w| w == ['>', '>']) {
        return vec![];
    }
    let Some(part) = view(source, name) else { return vec![] };
    let pattern = re_m(&format!(
        r"^(?P<indent>[ \t]*)(?P<bits>{IDENT}){ASSIGN}(?P<product>{EXPR});{LINE}(?P<base>{IDENT}){ASSIGN}(?P<load>{EXPR});{LINE}(?P<half>{IDENT}){ASSIGN}\(s32\) *\( *(?P=bits) *\+ *\( *(?P=bits) *>> *(?:31|0x1[fF]) *\) *\) *>> *1 *;{LINE}(?P<dst>[^=;{{}}\n]+?){ASSIGN}(?:\(s32\) *)?\( *(?P=base) *\+ *(?P=half) *\) *;"
    ));
    let g = |k: &str| pattern.names[k];
    let body = part.body().to_vec();
    let mut result = vec![];
    for hit in pattern.find_all(&body) {
        let temporaries: Vec<Vec<char>> = ["bits", "base", "half"].iter().map(|k| group(&body, &hit, g(k)).to_vec()).collect();
        if temporaries[0] == temporaries[1] || temporaries[0] == temporaries[2] || temporaries[1] == temporaries[2] {
            continue;
        }
        let mut declarations: Vec<(Vec<char>, Vec<char>)> = vec![];
        for d in locals_for(&part) {
            let (n, t) = (d.name(&part).to_vec(), d.type_(&part).to_vec());
            match declarations.iter_mut().find(|(k, _)| *k == n) {
                Some(e) => e.1 = t,
                None => declarations.push((n, t)),
            }
        }
        let expected = ["u32", "s32", "s32"];
        let ok = temporaries.iter().zip(expected).all(|(v, e)| declarations.iter().find(|(k, _)| k == v).map(|(_, t)| t.iter().collect::<String>()).as_deref() == Some(e));
        if !ok {
            continue;
        }
        let expressions: Vec<Vec<char>> = ["product", "load", "dst"].iter().map(|k| rstrip(lstrip(group(&body, &hit, g(k)))).to_vec()).collect();
        if !expressions.iter().all(|e| ordinary(e)) {
            continue;
        }
        let (product, load, dst) = (&expressions[0], &expressions[1], &expressions[2]);
        if [product, load, dst].iter().any(|e| !e.contains(&'*')) {
            continue;
        }
        let mut joined = vec![];
        for (i, e) in expressions.iter().enumerate() {
            if i > 0 {
                joined.push(' ');
            }
            joined.extend_from_slice(e);
        }
        let mut operands: Vec<Vec<char>> = vec![];
        for m in re(&format!(r"\b{IDENT}")).find_all(&joined) {
            let w = joined[m[0].unwrap()..m[1].unwrap()].to_vec();
            if !operands.contains(&w) {
                operands.push(w);
            }
        }
        if operands.iter().any(|o| temporaries.contains(o)) {
            continue;
        }
        let skip = ["char", "void", "s32", "s16", "u16", "s8", "u8", "u32"];
        let mut fine = true;
        for operand in &operands {
            if skip.contains(&operand.iter().collect::<String>().as_str()) {
                continue;
            }
            let o: String = operand.iter().collect();
            if re(&format!(r"(?:^|[;{{}}])\s*(?:void|char|[us](?:8|16|32))\s*\**\s*{o}\s*;")).search(&body, 0).is_none() {
                fine = false;
                break;
            }
        }
        if !fine {
            continue;
        }
        let (hs, he) = span(&hit, 0);
        if temporaries.iter().all(|v| private_uses(slice(&body, 0, hs), v) && private_uses(slice_from(&body, he), v)) {
            let start = part.opening + 1;
            let mut out = slice(source, 0, start + hs).to_vec();
            out.extend_from_slice(group(&body, &hit, g("indent")));
            out.extend_from_slice(dst);
            out.extend(cs(" = "));
            out.extend_from_slice(load);
            out.extend(cs(" + ((s32)("));
            out.extend_from_slice(product);
            out.extend(cs(") / 2);"));
            out.extend_from_slice(slice_from(source, start + he));
            result.push((cs(FAMILY), out));
        }
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "combined_store_repairs.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
