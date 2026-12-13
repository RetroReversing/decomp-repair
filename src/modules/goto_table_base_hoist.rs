//! goto_table_base_hoist.py: hoist a stable table-address copy from a one-entry backward-goto loop.
use super::arm_block_support::brace_pairs;
use super::csource::{blank, rfind_str, strip};
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close, close_paren, find_text, finditer, group, re, re_m, rstrip};
use super::wave10_p_util::{gn, gspan};
use super::{cs, escape};
use std::collections::BTreeSet;

type Text = Vec<char>;
const FAMILY: &str = "goto_table_base_hoist";
const LIMIT: usize = 4;
const BAD_FLAGS: [&str; 6] = ["-D", "-include", "-imacros", "-Wp,", "-Xpreprocessor", "@"];

fn esc(t: &[char]) -> String {
    escape(t).into_iter().collect()
}

pub fn variants(source: &[char], name: &[char], header: Option<&[char]>, flags: &[Text]) -> Option<Vec<(String, Text)>> {
    if flags.iter().any(|f| BAD_FLAGS.iter().any(|p| f.starts_with(&cs(p)))) {
        return Some(vec![]);
    }
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let header = header?;
    let clean = &part.clean;
    let body = &clean[part.opening + 1..part.end];
    let mut context = Vec::with_capacity(source.len() + 1 + header.len());
    context.extend_from_slice(source);
    context.push('\n');
    context.extend_from_slice(header);
    if re_m(r"^\s*#\s*(?:include(?:_next)?|import)\b").search(&context, 0).is_some() {
        return Some(vec![]);
    }
    if re_m(r"^\s*#\s*(?:if|ifdef|ifndef|elif|else|endif)\b").search(body, 0).is_some()
        || re(r"\b(?:asm|__asm__|volatile|_Atomic)\b").search(body, 0).is_some()
    {
        return Some(vec![]);
    }
    if re(&format!(r"\b(?!(?:return|else|case|goto)\b){IDENT}(?:\s+|\s*\*+\s*){IDENT}\s*\([^;{{}}]*\)\s*\{{"))
        .search(body, 0)
        .is_some()
    {
        return Some(vec![]);
    }
    let mut directives = Text::new();
    for (k, m) in re_m(r"^\s*#.*(?:\\\n.*)*").find_all(&context).into_iter().enumerate() {
        if k > 0 {
            directives.push('\n');
        }
        directives.extend_from_slice(group(&context, &m, 0));
    }
    let macros: BTreeSet<Text> = re_m(&format!(r"^\s*#\s*define\s+({IDENT})\b"))
        .find_all(&directives)
        .into_iter()
        .map(|m| group(&directives, &m, 1).to_vec())
        .collect();
    let body_idents: BTreeSet<Text> = re(IDENT).find_all(body).into_iter().map(|m| group(body, &m, 0).to_vec()).collect();
    let used_macros: BTreeSet<Text> = macros.intersection(&body_idents).cloned().collect();
    let Some(braces) = brace_pairs(clean, part.opening as isize, part.end as isize)? else {
        return Some(vec![]);
    };
    let blank_ctx = blank(&context);
    let mut result: Vec<(String, Text)> = Vec::new();
    let labels_re = re_m(&format!(r"^[ \t]*(?P<label>{IDENT})\s*:\s*\{{"));
    let tail_re = re(r"\s*if\s*\(");
    let else_re = re(r"\s*else\b");
    let inner_label_re = re(&format!(r"(?<![\w?:]){IDENT}\s*:(?!:)"));
    let assign_re = re_m(&format!(r"^[ \t]*(?P<base>{IDENT})\s*=\s*(?P<symbol>{IDENT})\s*;[ \t]*\n?"));
    let call_re = re(&format!(r"\b{IDENT}\s*\("));
    let indent_re = re(r"[ \t]*");
    let ident_re = re(IDENT);
    let kw_re = re(&format!(
        r"\b(?:if|for|while|switch|case|default|goto|return|break|continue|asm|__asm__|volatile)\b|(?<![\w?:]){IDENT}\s*:(?!:)"
    ));

    for label in finditer(&labels_re, clean, part.opening + 1, part.end) {
        let label_name = gn(clean, &label, &labels_re, "label");
        if label_name == cs("case") || label_name == cs("default") || macros.contains(&label_name) {
            continue;
        }
        let label_start = label[0].unwrap();
        let before_label = rstrip(&clean[part.opening + 1..label_start]);
        if !before_label.is_empty() && !matches!(before_label.last(), Some(';' | '{' | '}')) {
            continue;
        }
        let opening = label[1].unwrap() - 1;
        let Some(end) = close(clean, opening, '{', '}').filter(|&e| e != 0) else { continue };
        let Some(tail) = tail_re.match_at(&clean[end..part.end], 0) else { continue };
        let cond_open = end + tail[1].unwrap() - 1;
        let Some(cond_end) = close_paren(clean, cond_open).filter(|&e| e != 0) else { continue };
        let el = esc(&label_name);
        let Some(jump) = re(&format!(r"\s*goto\s+{el}\s*;")).match_at(&clean[cond_end..part.end], 0) else {
            continue;
        };
        if else_re.match_at(&clean[cond_end + jump[1].unwrap()..part.end], 0).is_some() {
            continue;
        }
        if re(&format!(r"\bgoto\s+{el}\s*;")).find_all(body).len() != 1
            || re(&format!(r"\b{el}\s*:(?!:)")).find_all(body).len() != 1
            || re(&format!(r"&&\s*{el}\b")).search(body, 0).is_some()
            || inner_label_re.search(&clean[opening + 1..end - 1], 0).is_some()
        {
            continue;
        }
        let loop_inner = &clean[opening + 1..end - 1];
        for assignment in assign_re.find_all(loop_inner) {
            let start = opening + 1 + assignment[0].unwrap();
            let stop = opening + 1 + assignment[1].unwrap();
            let base = gn(loop_inner, &assignment, &assign_re, "base");
            let symbol = gn(loop_inner, &assignment, &assign_re, "symbol");
            if base == symbol || macros.contains(&base) || macros.contains(&symbol) || macros.contains(name) {
                continue;
            }
            let eb = esc(&base);
            let es = esc(&symbol);
            let decl_re = re_m(&format!(r"^[ \t]*(?:char|s8|u8|void)\s*\*\s*(?P<name>{eb})\s*;"));
            let declaration = decl_re.find_all(body);
            if declaration.len() != 1
                || braces.iter().any(|&(a, b)| {
                    part.opening < a && a < part.opening + 1 + declaration[0][0].unwrap() && part.opening + 1 + declaration[0][0].unwrap() < b
                })
            {
                continue;
            }
            if re(&format!(r"\bextern\s+(?:char|s8|u8|unsigned\s+char|signed\s+char)\s+{es}\s*\[\s*\]\s*;"))
                .search(&blank_ctx, 0)
                .is_none()
            {
                continue;
            }
            let shadows_re = re(&format!(
                r"\b(?:(?:const|volatile|static|struct|unsigned|signed|long|short)\s+)*{IDENT}\s*(?:\*\s*|\s+)(?P<name>{eb}|{es})\s*(?:[;=,\[)]|$)"
            ));
            let decl_name = part.opening + 1 + gspan(&declaration[0], &decl_re, "name").unwrap().0;
            let signature = rfind_str(clean, name, part.opening);
            if signature < 0
                || shadows_re
                    .find_all(&clean[signature as usize..part.end])
                    .iter()
                    .any(|sm| signature as usize + gspan(sm, &shadows_re, "name").unwrap().0 != decl_name)
            {
                continue;
            }
            if re(&format!(r"\b(?:{eb}|{es})\b")).search(&directives, 0).is_some() {
                continue;
            }
            if used_macros.iter().any(|m| {
                let em = esc(m);
                re(&format!(r"\b{em}\s*\([^;{{}}]*\b{eb}\b")).search(body, 0).is_some()
            }) {
                continue;
            }
            if re(&format!(r"(?&)\s*\(*\s*{eb}\b")).search(body, 0).is_some() {
                continue;
            }
            if braces.iter().any(|&(a, b)| opening < a && a < start && start < b && b < end) {
                continue;
            }
            let prefix = &clean[opening + 1..start];
            if re(&format!(r"\b{eb}\b")).search(prefix, 0).is_some()
                || kw_re.search(prefix, 0).is_some()
                || call_re.search(prefix, 0).is_some()
                || ident_re.find_all(prefix).iter().any(|m| used_macros.contains(group(prefix, m, 0)))
            {
                continue;
            }
            let writes = re(&format!(
                r"(?<![\w.>]){eb}\s*\)*\s*(?:\+\+|--|(?:<<|>>|[+\-*/%&|^])?=(?!=))|(?:\+\+|--)\s*\(*\s*\b{eb}\b"
            ))
            .find_all(body);
            let assign_whole = group(loop_inner, &assignment, 0);
            let base_in_assign = find_text(assign_whole, &base, 0).unwrap();
            if writes.len() != 1 || part.opening + 1 + writes[0][0].unwrap() != start + base_in_assign {
                continue;
            }
            let ind_m = indent_re.match_at(&source[label_start..], 0).unwrap();
            let indent = &source[label_start..label_start + ind_m[1].unwrap()];
            let mut insertion = indent.to_vec();
            insertion.extend_from_slice(strip(&source[start..stop]));
            insertion.push('\n');
            result.push((
                FAMILY.to_string(),
                edit(source, &[(label_start, label_start, insertion), (start, stop, vec![])]),
            ));
            if result.len() >= LIMIT {
                return Some(result);
            }
        }
    }
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "goto_table_base_hoist.variants" => {
            let flags: Vec<Text> = if a.len() > 3 && a[3] != "none" {
                items(a[3]).into_iter().map(text).collect()
            } else {
                vec![]
            };
            let header = if a.len() <= 2 {
                Some(vec![])
            } else if a[2] == "none" {
                None
            } else {
                Some(text(a[2]))
            };
            Some(variants(&text(a[0]), &text(a[1]), header.as_deref(), &flags).map_or("ni".into(), |v| {
                list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)]))
            }))
        }
        _ => None,
    }
}
