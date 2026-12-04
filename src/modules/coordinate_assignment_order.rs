//! coordinate_assignment_order.py: try the independent coordinate pointer assignments in the opposite order
//! (`variants(source, name, header='', flags=None)`). Complete; a non-string flag Python's `any` reaches (or `None`
//! source/name/header) is handed back (`ni`).
use super::csource::blank;
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, group, re, re_m};
use super::pointer_pair_repairs::qualified_types;
use super::wave21a_util::*;
use super::wave25a_util::*;
use super::cs;

const FAMILY: &str = "coordinate_assignment_order";

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(&'static str, Text)> {
    let clean = blank(source);
    let context = joined(&blank(header), &clean);
    let hclean = blank(header);
    let q = qualified_types(&context);
    if q.contains(&cs("u16"))
        || q.contains(&cs("u32"))
        || re(r"(?m)^\s*#\s*(?:include|if|ifdef|ifndef|elif|else|endif|undef)\b|\b(?:volatile|_Atomic|asm|__asm__)\b").search(&clean, 0).is_some()
        || re_m(r"^\s*#\s*(?:define\s+(?:u16|u32|__repair_coord_\w+)|include|import)\b").search(&hclean, 0).is_some()
        || re_m(r"^\s*#\s*define\s+(?:u16|u32|__repair_coord_\w+)\b").search(&clean, 0).is_some()
    {
        return vec![];
    }
    let Some(part) = view(source, name) else { return vec![] };
    let pattern = re(concat!(
        r"\{\s*u32\s+(?P<off>__repair_coord_offset(?P<suffix>_\d+|))\s*,\s*",
        r"(?P<base>__repair_coord_base(?P=suffix))\s*;\s*u16\s*\*\s*",
        r"(?P<x>__repair_coord_x(?P=suffix))\s*,\s*\*\s*(?P<y>__repair_coord_y(?P=suffix))\s*;",
        r"\s*(?P=off)\s*=\s*\(u32\)[^;{}]+;\s*(?P=base)\s*=\s*\(u32\)\w+\s*;\s*",
        r"(?P<start>do\s*\{\s*(?P=x)\s*=\s*\(u16\s*\*\)\s*\(\s*(?P=off)\s*\+\s*(?P=base)\s*\)\s*;\s*\}",
        r"\s*while\s*\(\s*0\s*\)\s*;\s*(?P=y)\s*=\s*\(u16\s*\*\)\s*\(\s*(?P=base)\s*\+\s*(?P=off)\s*\)\s*;)"
    ));
    let mut result = vec![];
    for m in finditer(&pattern, &clean, part.opening, part.end) {
        let g = |k| st(group(&clean, &m, k));
        let text = format!(
            "do {{ {y} = (u16 *)({base} + {off}); }} while (0); {x} = (u16 *)({off} + {base});",
            y = g(5), base = g(3), off = g(1), x = g(4)
        );
        result.push((FAMILY, edit(source, &[(m[12].unwrap(), m[13].unwrap(), cs(&text))])));
    }
    result.truncate(6);
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    match name {
        "coordinate_assignment_order.variants" => {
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
