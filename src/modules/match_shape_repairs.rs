//! match_shape_repairs.py: bounded lifetime experiments from exact matches (`arithmetic_before_call`,
//! `typed_element_store`, `narrow_value_reuse`). `variants(source, name, header)` returns `[(family, new_source)]`;
//! complete for every argument.
use super::call_lifetime_repairs::block_path;
use super::csource::rfind_char;
use super::integer_repair_support::{edit, locals_for, view, Decl, View, IDENT, NUMBER};
use super::pattern_repairs::{finditer, group, lstrip, re, re_m, rstrip, slice, slice_from, span};
use super::{cs, escape};
use crate::pyre::DOTALL;
use crate::scan::py_isspace;

type Text = Vec<char>;
const FAMILIES: [&str; 3] = ["arithmetic_before_call", "typed_element_store", "narrow_value_reuse"];
const WORD: [&str; 5] = ["int", "signed int", "unsigned int", "s32", "u32"];

fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}
fn contains_text(hay: &[char], needle: &str) -> bool {
    let n: Text = needle.chars().collect();
    n.is_empty() || hay.windows(n.len()).any(|w| w == n.as_slice())
}
fn identifiers(t: &[char]) -> Vec<Text> {
    re(IDENT).find_all(t).iter().map(|m| group(t, m, 0).to_vec()).collect()
}
fn count_sub(hay: &[char], needle: &[char]) -> usize {
    let (mut i, mut n) = (0, 0);
    while i + needle.len() <= hay.len() {
        if hay[i..i + needle.len()] == *needle {
            n += 1;
            i += needle.len();
        } else {
            i += 1;
        }
    }
    n
}
fn replace_sub(hay: &[char], needle: &[char], with: &[char]) -> Text {
    let (mut out, mut i) = (vec![], 0);
    while i < hay.len() {
        if i + needle.len() <= hay.len() && hay[i..i + needle.len()] == *needle {
            out.extend_from_slice(with);
            i += needle.len();
        } else {
            out.push(hay[i]);
            i += 1;
        }
    }
    out
}
/// `max(clean.rfind(ch, opening, start))`: -1 when the character is not found at or after `opening`.
fn rfind_from(clean: &[char], ch: char, opening: usize, start: usize) -> isize {
    let p = rfind_char(clean, ch, start);
    if p >= opening as isize { p } else { -1 }
}
fn origin_of<'a>(part: &View, declarations: &'a [Decl], var: &[char]) -> Option<&'a Decl> {
    declarations.iter().find(|d| d.name(part) == var && WORD.iter().any(|w| w.chars().eq(d.type_(part).iter().copied())))
}
/// `re.search(r'(?:\.|->)\s*$', text)`.
fn ends_member(text: &[char]) -> bool {
    let t = rstrip(text);
    t.last() == Some(&'.') || (t.len() >= 2 && t[t.len() - 2..] == ['-', '>'])
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if re(r"\b(?:volatile|asm|__asm__|goto)\b").search(source, 0).is_some() {
        return vec![];
    }
    let mut result: Vec<(String, Text)> = vec![];
    let declarations = locals_for(&part);
    let mut both = source.to_vec();
    both.push('\n');
    both.extend_from_slice(header);
    let mut macros: Vec<Text> = vec![];
    for m in re_m(&format!(r"^\s*#\s*define\s+({IDENT})")).find_all(&both) {
        macros.push(group(&both, &m, 1).to_vec());
    }
    let body = part.body();
    let clean = &part.clean;
    let opening = part.opening;
    let arith = re(&format!(r"\(\s*({IDENT})\s*([+-])\s*({NUMBER})\s*\)\s*\+\s*({IDENT})\s*\(\s*\)"));
    let lhs_re = re(&format!(r"(?:\s*{IDENT}(?:\s*\[\s*{NUMBER}\s*\])?\s*=\s*)\Z"));
    for hit in finditer(&arith, body, 0, body.len()).into_iter().take(3) {
        let origin = origin_of(&part, &declarations, group(body, &hit, 1));
        let start = opening + 1 + hit[0].unwrap();
        let callee = group(body, &hit, 4);
        let Some(origin) = origin else { continue };
        if macros.iter().any(|m| m == callee) {
            continue;
        }
        let prefix = slice(clean, 0, start);
        let boundary = ['{', '}', ';'].iter().map(|&c| rfind_char(clean, c, start)).max().unwrap() + 1;
        let boundary = boundary as usize;
        if lhs_re.match_at(slice_from(prefix, boundary), 0).is_none() {
            continue;
        }
        let (path, origin_path) = (block_path(&part, start), block_path(&part, origin.start));
        if path.len() < origin_path.len() || path[..origin_path.len()] != origin_path[..] {
            continue;
        }
        let fresh = "__repair_call_arithmetic";
        if contains_text(source, fresh) {
            continue;
        }
        let expression = format!("{} {} {}", st(group(body, &hit, 1)), st(group(body, &hit, 2)), st(group(body, &hit, 3)));
        let len = hit[1].unwrap() - hit[0].unwrap();
        result.push((
            FAMILIES[0].to_string(),
            edit(
                source,
                &[
                    (opening + 1, opening + 1, cs(&format!("\n{} {fresh};", st(origin.type_(&part))))),
                    (boundary, boundary, cs(&format!("\n{fresh} = {expression};\n"))),
                    (start, start + len, cs(&format!("{fresh} + {}()", st(callee)))),
                ],
            ),
        ));
    }
    // Stage an element address only when the original typedef states its type.
    let mut context = source.to_vec();
    context.push('\n');
    context.extend_from_slice(header);
    let mut structs: Vec<(Text, Text)> = vec![];
    let td = crate::pyre::Regex::new(&cs(&format!(r"\btypedef\s+struct(?:\s+{IDENT})?\s*\{{([^{{}}]*)\}}\s*({IDENT})\s*;")), DOTALL).unwrap();
    for m in finditer(&td, &context, 0, context.len()) {
        let (n, b) = (group(&context, &m, 2).to_vec(), group(&context, &m, 1).to_vec());
        match structs.iter_mut().find(|e| e.0 == n) {
            Some(e) => e.1 = b,
            None => structs.push((n, b)),
        }
    }
    let struct_of = |n: &[char]| structs.iter().find(|e| e.0 == n).map(|e| e.1.clone());
    let store = re(&format!(r"({IDENT})->({IDENT})\[({IDENT}|{NUMBER})\]\.({IDENT})\s*=\s*([^;{{}}]+);"));
    let loop_head = re(r"\b(?:for|while)\s*\([^{}]*\)\s*$|\bdo\s*$");
    for hit in finditer(&store, body, 0, body.len()).into_iter().take(3) {
        let start = opening + 1 + hit[0].unwrap();
        let prefix = rstrip(slice(clean, 0, start));
        let (base, array, index, field, rhs) = (group(body, &hit, 1), group(body, &hit, 2), group(body, &hit, 3), group(body, &hit, 4), group(body, &hit, 5));
        let whole = group(body, &hit, 0);
        if let Some(l) = prefix.last() {
            if !";{}".contains(*l) {
                continue;
            }
        }
        if identifiers(whole).iter().any(|w| macros.contains(w)) || re(r"\+\+|--|(?<![=!<>])=(?!=)|\b[A-Za-z_]\w*\s*\(").search(rhs, 0).is_some() {
            continue;
        }
        let types: Vec<Text> = re(&format!(r"\b({IDENT})\s*\*\s*{}\b", esc(base))).find_all(&context).iter().map(|m| group(&context, m, 1).to_vec()).collect();
        let mut distinct: Vec<&Text> = vec![];
        for t in &types {
            if !distinct.contains(&t) {
                distinct.push(t);
            }
        }
        if distinct.len() != 1 {
            continue;
        }
        let Some(record) = struct_of(&types[0]) else { continue };
        let Some(member) = re(&format!(r"\b({IDENT})\s+{}\s*\[[^\]]+\]\s*;", esc(array))).search(&record, 0) else { continue };
        let member_type = group(&record, &member, 1).to_vec();
        let Some(member_record) = struct_of(&member_type) else { continue };
        let mut pair = record.clone();
        pair.push(' ');
        pair.extend_from_slice(&member_record);
        if re(r"\bvolatile\b").search(&pair, 0).is_some() || re(&format!(r"\bvolatile\b[^;{{}}\n]*\b{}\b", esc(base))).search(&context, 0).is_some() {
            continue;
        }
        let fresh = "__repair_element";
        if contains_text(source, fresh) {
            continue;
        }
        let (mt, b, a, i, f, r) = (st(&member_type), st(base), st(array), st(index), st(field), st(rhs));
        let replacement = format!("{{{mt} *{fresh}; {fresh} = &{b}->{a}[{i}]; {fresh}->{f} = {r};}}");
        let stop = opening + 1 + hit[1].unwrap();
        result.push((FAMILIES[1].to_string(), edit(source, &[(start, stop, cs(&replacement))])));
        let path_here = block_path(&part, start);
        let enclosing_loop = path_here.iter().skip(1).any(|&brace| loop_head.search(slice(clean, 0, brace), 0).is_some());
        if !enclosing_loop {
            let region = slice(clean, opening, start);
            let ptr_re = re(&format!(r"(?<=[;{{}}])\s*{}\s*\*\s*({IDENT})\s*;", esc(&member_type)));
            for pointer in finditer(&ptr_re, region, 0, region.len()) {
                let variable = group(region, &pointer, 1).to_vec();
                let v = esc(&variable);
                let declaration = opening + pointer[0].unwrap();
                let path = block_path(&part, declaration);
                let ids = identifiers(whole);
                if re(&format!(r"\b{IDENT}\s+\**\s*{v}\s*[;=,)]")).find_all(body).len() != 1
                    || ids.contains(&variable)
                    || path_here.len() < path.len()
                    || path_here[..path.len()] != path[..]
                    || finditer(&re(&format!(r"\b{v}\b")), clean, 0, clean.len()).iter().any(|m| {
                        let s0 = m[0].unwrap();
                        stop <= s0 && s0 < part.end && !ends_member(slice(clean, 0, s0))
                    })
                    || re(&format!(r"(?&)\s*{v}\b")).search(body, 0).is_some()
                {
                    continue;
                }
                let vs = st(&variable);
                let replacement = format!("{vs} = &{b}->{a}[{i}]; {vs}->{f} = {r};");
                result.push((FAMILIES[1].to_string(), edit(source, &[(start, stop, cs(&replacement))])));
                break;
            }
        }
    }
    // Reuse explicit narrowing only for unescaped locals in straight-line code.
    let narrow = re(&format!(r"\(\s*(u16|unsigned short)\s*\)\s*\(\s*({IDENT})\s*\+\s*({NUMBER})\s*\)"));
    for hit in finditer(&narrow, body, 0, body.len()).into_iter().take(2) {
        let variable = group(body, &hit, 2).to_vec();
        if origin_of(&part, &declarations, &variable).is_none() {
            continue;
        }
        let start = opening + 1 + hit[0].unwrap();
        let boundary = (rfind_from(clean, ';', opening, start).max(rfind_from(clean, '{', opening, start)) + 1) as usize;
        let tail = slice(clean, boundary, part.end - 1);
        let v = esc(&variable);
        let assign = re(&format!(r"\b{v}\s*(?:[+*/%&|^-]?=(?!=)|\+\+|--)|(?:\+\+|--)\s*\b{v}\b"));
        let stop_re = re(r"[{}?:]|\b(?:if|while|for|switch|return|break|continue)\b");
        let whole = group(body, &hit, 0);
        let mut end = 0usize;
        for _ in 0..4 {
            let Some(rel) = tail[end.min(tail.len())..].iter().position(|&c| c == ';') else { break };
            let stop = end + rel;
            let candidate = &tail[..stop + 1];
            if identifiers(candidate).iter().any(|w| macros.contains(w)) || stop_re.search(candidate, 0).is_some() || assign.search(candidate, 0).is_some() {
                break;
            }
            end = stop + 1;
            if count_sub(candidate, whole) >= 2 {
                let fresh = "__repair_narrow";
                let mut sh = source.to_vec();
                sh.extend_from_slice(header);
                if contains_text(&sh, fresh) {
                    break;
                }
                let replaced = replace_sub(slice(source, boundary, boundary + end), whole, &cs(fresh));
                let replacement = format!("\n{{unsigned int {fresh}; {fresh} = {}; {}}}", st(whole), st(&replaced));
                result.push((FAMILIES[2].to_string(), edit(source, &[(boundary, boundary + end, cs(&replacement))])));
                break;
            }
        }
    }
    let mut out: Vec<(String, Text)> = vec![];
    for r in result {
        if !out.contains(&r) {
            out.push(r);
        }
    }
    out.truncate(8);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "match_shape_repairs.variants" => {
            let header = a.get(2).map_or(vec![], |h| if *h == "none" { vec![] } else { text(h) });
            Some(list(&variants(&text(a[0]), &text(a[1]), &header), |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
