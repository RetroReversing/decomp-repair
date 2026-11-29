//! masked_object_offset.py: stage the masked object index before calculating its live byte offset (`variants(source,
//! name, header='', flags=None)`). Complete; a non-string flag Python's `any` reaches (or `None` source/name) is handed back (`ni`).
use super::csource::blank;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m};
use super::pointer_pair_repairs::qualified_types;
use super::wave21a_util::*;
use super::wave25a_util::*;
use super::cs;

const FAMILY: &str = "masked_object_offset";

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(&'static str, Text)> {
    let clean = blank(source);
    let context = joined(&blank(header), &clean);
    let hclean = blank(header);
    if qualified_types(&context).contains(&cs("u32"))
        || re(r"(?m)^\s*#\s*(?:include|if|ifdef|ifndef|elif|else|endif|undef)\b|\b(?:volatile|_Atomic|asm|__asm__)\b").search(&clean, 0).is_some()
        || re_m(r"^\s*#\s*(?:define\s+(?:u32|__repair_\w+)|include|import)\b").search(&hclean, 0).is_some()
        || re_m(r"^\s*#\s*define\s+(?:u32|__repair_\w+)\b").search(&clean, 0).is_some()
    {
        return vec![];
    }
    let Some(part) = view(source, name) else { return vec![] };
    if word_re(&cs("__repair_masked_index")).search(&context, 0).is_some() {
        return vec![];
    }
    let pattern = re(&format!(
        r"\bu32\s+__repair_object_offset\s*=\s*\(\s*({IDENT})\s*&\s*(?:0[xX]0*FFFF|65535)\s*\)\s*\*\s*sizeof\s*\(\s*({IDENT})\s*\)\s*;"
    ));
    let mut result = vec![];
    for m in finditer(&pattern, &clean, part.opening, part.end) {
        let (arg, record) = (group(&clean, &m, 1), group(&clean, &m, 2));
        if re_m(&format!(r"^\s*#\s*define\s+(?:{}|{})\b", esc(arg), esc(record))).search(&context, 0).is_some() {
            continue;
        }
        let text = format!(
            "u32 __repair_object_offset, __repair_masked_index; __repair_masked_index = {} & 0xFFFF; do {{ __repair_object_offset = __repair_masked_index * sizeof({}); }} while (0);",
            st(arg),
            st(record)
        );
        result.push((FAMILY, edit(source, &[(m[0].unwrap(), m[1].unwrap(), cs(&text))])));
    }
    result.truncate(6);
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    match name {
        "masked_object_offset.variants" => {
            if let Err(answer) = mips_flags(a, 3) {
                return Some(answer);
            }
            let (Some(src), Some(n)) = (text_arg(a, 0), text_arg(a, 1)) else { return Some("ni".into()) };
            let h = if a.len() > 2 { match text_arg(a, 2) { Some(h) => h, None => return Some("ni".into()) } } else { vec![] };
            Some(encode(&variants(&src, &n, &h)))
        }
        _ => None,
    }
}
