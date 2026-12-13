//! coordinate_object_offset.py: retain the byte offset of a real indexed object across drawing calls.
//! Public Python-named function: `variants(source, name, header='', flags=None)`. `flags` may be a list or one string.
use super::cs;
use super::csource::blank;
use super::integer_abi::scalar;
use super::integer_repair_support::{edit, view, IDENT};
use super::paired_coordinate_address::{byte_record_index, definitions, re_ci};
use super::pattern_repairs::{close, finditer, group, lstrip, re, rstrip, slice};
use super::pointer_pair_repairs::qualified_types;
use super::wave21a_util::esc;
use super::wave31a_util::{mget, parse_flags};

type Text = Vec<char>;

const FAMILY: &str = "coordinate_object_offset";

fn idents(t: &[char]) -> Vec<Text> {
    re(IDENT).find_all(t).iter().map(|m| t[m[0].unwrap()..m[1].unwrap()].to_vec()).collect()
}

fn cat(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

/// `variants(source, name, header='', flags=None)`.
pub fn variants(source: &[char], name: &[char], header: &[char], flags: &[Text]) -> Vec<(String, Text)> {
    let fl: Vec<String> = flags.iter().map(|f| f.iter().collect()).collect();
    if !fl.iter().any(|f| f == "-mgp32")
        || fl.iter().any(|x| {
            ["-D", "-include", "-imacros", "-Wp,", "-Xpreprocessor", "@", "-mgp64"].iter().any(|p| x.starts_with(p)) || (x.starts_with("-mabi") && x != "-mabi=32" && x != "-mabi=o32")
        })
    {
        return vec![];
    }
    let clean = blank(source);
    let hclean = blank(header);
    let mut context = clean.clone();
    context.push('\n');
    context.extend_from_slice(&hclean);
    if re(r"(?m)^\s*#\s*(?:include|if|ifdef|ifndef|elif|else|endif|undef)\b|\b(?:volatile|_Atomic|asm|__asm__|setjmp|longjmp)\b").search(&clean, 0).is_some() {
        return vec![];
    }
    if re(r"(?m)^\s*#\s*(?:include|import)\b").search(&hclean, 0).is_some() {
        return vec![];
    }
    let Some(part) = view(source, name) else { return vec![] };
    let macros = definitions(&context);
    let qualified = qualified_types(&context);
    let (u8k, u32k) = (cs("u8"), cs("u32"));
    if mget(&macros, &u8k).is_some() || mget(&macros, &u32k).is_some() || qualified.contains(&u8k) || qualified.contains(&u32k) {
        return vec![];
    }
    if scalar(&u8k, &context, Some(&cs("mips")), &[]) != Some((8, false)) || scalar(&u32k, &context, Some(&cs("mips")), &[]) != Some((32, false)) {
        return vec![];
    }
    let from = clean[..part.opening].iter().rposition(|&c| c == '}').map_or(0, |p| p + 1);
    let active = slice(&clean, from, part.end).to_vec();
    if re(r"\b__repair_object_offset\b").search(&context, 0).is_some() {
        return vec![];
    }
    let pattern = re(r"\{\s*u32\s+__repair_coord_offset(?:_\d+)?\s*,");
    let index_re = re(&format!(r"__repair_coord_offset(?:_\d+)?\s*=\s*\(u32\)\s*({IDENT}\s*\.\s*{IDENT})\s*\*\s*4\s*;"));
    let call_re = re(&format!(r"\s*({IDENT})\s*\("));
    let semi_re = re(r"\s*;");
    let mut out: Vec<(String, Text)> = vec![];
    for hit in finditer(&pattern, &clean, part.opening, part.end) {
        let hs = hit[0].unwrap();
        let Some(end) = close(&clean, hs, '{', '}') else { continue };
        let coord = slice(&clean, hs, end);
        let Some(ih) = index_re.search(coord, 0) else { continue };
        let index = group(coord, &ih, 1).to_vec();
        if !byte_record_index(&index, &clean, &hclean, &macros, &active) {
            continue;
        }
        let ids = idents(&index);
        let (mac, field) = (ids[0].clone(), ids[1].clone());
        let Some(mb) = mget(&macros, &mac) else { return vec![] };
        let mbody = mb.2.clone();
        let Some(obj) = re_ci(&format!(r"\s*({IDENT})\s*\[\s*({IDENT})\s*&\s*(?:0[xX]0*FFFF|65535)\s*\]\s*")).match_at(&mbody, 0) else { continue };
        let (obj1, param) = (group(&mbody, &obj, 1).to_vec(), group(&mbody, &obj, 2).to_vec());
        let Some(ab) = mget(&macros, &obj1) else { return vec![] };
        let array = lstrip(rstrip(&ab.2)).to_vec();
        let decl = re(&format!(r"\bextern\s+({IDENT})\s+{}\s*\[\s*\]\s*;", esc(&array)));
        let Some(d) = decl.search(&clean, 0) else { continue };
        let record = group(&clean, &d, 1).to_vec();
        let hidden = [esc(&record), "u8".to_string(), "u32".to_string()].join("|");
        if re(&format!(r"\b{IDENT}(?:\s+\**\s*|\s*\*+\s*)(?:{hidden})\s*(?=[;=,\[)]|$)")).search(&active, 0).is_some() {
            continue;
        }
        let pw = re(&format!(r"\b{}\b", esc(&param)));
        if macros.iter().any(|(n, _, b)| *n != mac && pw.search(b, 0).is_some()) {
            continue;
        }
        let p = esc(&param);
        if re(&format!(r"(?:(?&)\s*\b{p}\b|\b{p}\s*(?:[+\-*/%&|^]?=(?!=)|\+\+|--)|(?:\+\+|--)\s*\b{p}\b)")).search(&active, 0).is_some() {
            continue;
        }
        let mut cursor = end;
        let mut broke = false;
        for _ in 0..2 {
            let rest = slice(&clean, cursor, part.end);
            let Some(call) = call_re.match_at(rest, 0) else { broke = true; break };
            let callee = group(rest, &call, 1);
            if mget(&macros, callee).is_some() || ["if", "while", "for", "switch"].iter().any(|k| callee == &cs(k)[..]) {
                broke = true;
                break;
            }
            let opening = cursor + call[1].unwrap() - 1;
            let Some(finish) = close(&clean, opening, '(', ')') else { broke = true; break };
            let rest2 = slice(&clean, finish, part.end);
            let Some(semi) = semi_re.match_at(rest2, 0) else { broke = true; break };
            cursor = finish + semi[1].unwrap();
        }
        if broke {
            continue;
        }
        let span = slice(&clean, hs, cursor);
        if idents(span).iter().any(|n| *n != mac && mget(&macros, n).is_some()) {
            continue;
        }
        let access = re(&format!(r"\b{}\s*\.\s*{}\b", esc(&mac), esc(&field)));
        let uses = finditer(&access, span, 0, span.len());
        let rel = end - hs;
        if uses.len() < 3 || uses[0][0].unwrap() >= rel || uses[1..].iter().any(|u| u[0].unwrap() < rel) {
            continue;
        }
        let replacement = cat(&[&cs("(("), &record, &cs(" *)((u8 *)"), &array, &cs(" + __repair_object_offset))->"), &field]);
        let edits: Vec<_> = uses.iter().map(|u| (u[0].unwrap(), u[1].unwrap(), replacement.clone())).collect();
        let body = edit(slice(source, hs, cursor), &edits);
        let code = cat(&[&cs("{ u32 __repair_object_offset = ("), &param, &cs(" & 0xFFFF) * sizeof("), &record, &cs("); "), &body, &cs(" }")]);
        out.push((FAMILY.to_string(), edit(source, &[(hs, cursor, code)])));
    }
    out.truncate(6);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "coordinate_object_offset.variants" => {
            if a.len() != 4 || a[0] == "none" || a[1] == "none" || a[2] == "none" {
                return Some("ni".into());
            }
            let Some(flags) = parse_flags(a[3]) else { return Some("ni".into()) };
            Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2]), &flags), |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])))
        }
        _ => None,
    }
}
