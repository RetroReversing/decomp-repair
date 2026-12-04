//! single_local_copy_inline.py: inline one unescaped local copied from another when neither can change before its only use.
//! Returns `"ni"` in `dispatch` if `header=None` when `view` succeeds (`TypeError`) or `brace_pairs` returns outer `None`.
use super::arm_block_support::brace_pairs;
use super::integer_repair_support::{edit, locals_for, view, IDENT};
use super::pattern_repairs::{group, re, re_m, rstrip, slice};
use super::{cs, escape};

type Text = Vec<char>;
const FAMILY: &str = "single_local_copy_inline";
const LIMIT: usize = 12;

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let mut context = Vec::with_capacity(source.len() + 1 + header.len());
    context.extend_from_slice(source);
    context.push('\n');
    context.extend_from_slice(header);
    let macros: Vec<&[char]> = re_m(r"^\s*#\s*define\b(?:[^\n\\]|\\\n)*")
        .find_all(&context)
        .into_iter()
        .map(|m| &context[m[0].unwrap()..m[1].unwrap()])
        .collect();
    let declarations = locals_for(&part);
    let pairs = match brace_pairs(&part.clean, part.opening as isize, part.end as isize)? {
        Some(p) if !p.is_empty() => p,
        _ => return Some(vec![]),
    };
    let mut result = vec![];
    let region = slice(&part.clean, part.opening, part.end);
    let trailing_incdec = re(r"(?:\+\+|--)\s*$");
    let after_mut = re(r"\s*(?:\+\+|--|(?:<<|>>|[+\-*/%&|^])?=(?!=))");

    for decl in &declarations {
        let target = decl.name(&part);
        let t_esc: String = escape(target).iter().collect();
        let hits = re(&format!(r"\b{t_esc}\b")).find_all(region);
        if hits.len() != 3 {
            continue;
        }
        let Some(assign) = re(&format!(r"\b{t_esc}\s*=\s*({IDENT})\s*;")).search(part.body(), 0) else {
            continue;
        };
        let origin = group(part.body(), &assign, 1);
        if origin == target {
            continue;
        }
        let Some(origin_decl) = declarations.iter().find(|d| d.name(&part) == origin) else {
            continue;
        };
        if origin_decl.type_(&part) != decl.type_(&part) {
            continue;
        }
        let o_esc: String = escape(origin).iter().collect();
        let macro_hit = re(&format!(r"\b(?:{t_esc}|{o_esc})\b"));
        if macros.iter().any(|m| macro_hit.search(m, 0).is_some()) {
            continue;
        }
        let start = part.opening + 1 + assign[0].unwrap();
        let end = part.opening + 1 + assign[1].unwrap();
        let use_pos = part.opening + hits[2][0].unwrap();
        if !(decl.end <= start && start < end && end <= use_pos) {
            continue;
        }
        let before = rstrip(slice(&part.clean, part.opening + 1, start));
        if let Some(&last) = before.last() {
            if !";{}".contains(last) {
                continue;
            }
        }
        if pairs.iter().any(|&(opening, closing)| opening < start && start < closing && closing < use_pos) {
            continue;
        }
        let between = slice(&part.clean, end, use_pos);
        if re(&format!(r"\b{o_esc}\s*(?:\+\+|--|(?:<<|>>|[+\-*/%&|^])?=(?!=))|(?:\+\+|--)\s*{o_esc}\b"))
            .search(between, 0)
            .is_some()
            || re(&format!(r"\b(?:goto|case|default|asm|__asm__|volatile)\b|(?<![\w?:]){IDENT}\s*:(?!:)"))
                .search(between, 0)
                .is_some()
        {
            continue;
        }
        let after_use = slice(&part.clean, use_pos + target.len(), part.end);
        if trailing_incdec.search(between, 0).is_some() || after_mut.match_at(after_use, 0).is_some() {
            continue;
        }
        result.push((
            cs(FAMILY),
            edit(
                source,
                &[
                    (decl.start, decl.end, vec![]),
                    (start, end, vec![]),
                    (use_pos, use_pos + target.len(), origin.to_vec()),
                ],
            ),
        ));
        if result.len() >= LIMIT {
            break;
        }
    }
    Some(result)
}

fn is_ffi(a: &[&str]) -> bool {
    a.iter().any(|s| s.starts_with("u:") || s.contains("[u:") || s.contains(",u:"))
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "single_local_copy_inline.variants" => {
            let ffi = is_ffi(a);
            if a.len() < 2 || a[0] == "none" || a[1] == "none" || (ffi && (!a[0].starts_with("u:") || !a[1].starts_with("u:"))) {
                return Some("ni".into());
            }
            let source = text(a[0]);
            let fname = text(a[1]);
            if view(&source, &fname).is_none() {
                return Some("[]".into());
            }
            if a.len() > 2 && (a[2] == "none" || (ffi && !a[2].starts_with("u:"))) {
                return Some("ni".into());
            }
            let header = if a.len() > 2 { text(a[2]) } else { vec![] };
            Some(
                variants(&source, &fname, &header)
                    .map_or("ni".into(), |v| list(&v, |(f, t)| tuple(&[s(f), s(t)]))),
            )
        }
        _ => None,
    }
}
