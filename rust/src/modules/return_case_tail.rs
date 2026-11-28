//! return_case_tail.py: outline an early-return switch case at a void function's tail.
use super::arm_block_support::{brace_pairs, statements};
use super::csource::{blank, find, strip};
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close_paren, finditer, group, re, re_m};
use super::wave10_p_util::gn;
use super::wave3_m_util::{find_ch, fullmatch};
use super::{cs, escape};
use crate::scan::py_isalnum;
use std::collections::BTreeSet;

type Text = Vec<char>;
const FAMILY: &str = "return_case_tail";
const LIMIT: usize = 4;
const TYPE_PAT: &str = r"(?:[su](?:8|16|32|64)|int|short|long|char|unsigned\s+(?:char|short|int)|signed\s+(?:char|short|int))";
const KEYWORDS: [&str; 19] = [
    "if", "else", "return", "sizeof", "u8", "s8", "u16", "s16", "u32", "s32", "u64", "s64", "int", "short", "long",
    "char", "unsigned", "signed", "void",
];
const BAD_FLAGS: [&str; 6] = ["-D", "-include", "-imacros", "-Wp,", "-Xpreprocessor", "@"];

fn esc(t: &[char]) -> String {
    escape(t).into_iter().collect()
}

fn match_brace(clean: &[char], opening: usize) -> Option<usize> {
    let mut depth = 0i64;
    for index in opening..clean.len() {
        if clean[index] == '{' {
            depth += 1;
        } else if clean[index] == '}' {
            depth -= 1;
            if depth == 0 {
                return Some(index);
            }
        }
    }
    None
}

fn labels(clean: &[char], start: usize, end: usize) -> Vec<(usize, usize)> {
    let label = re(r"(?:case\b[^:;{}]*|default\s*):");
    let lead = re(r"\b(?:case|default)\b");
    let (mut found, mut depth, mut index) = (vec![], 0i64, start);
    while index < end {
        let c = clean[index];
        if matches!(c, '(' | '{' | '[') {
            depth += 1;
        } else if matches!(c, ')' | '}' | ']') {
            depth -= 1;
        } else if depth == 0
            && lead.match_at(&clean[index..(index + 8).min(clean.len())], 0).is_some()
            && (index == 0 || !(py_isalnum(clean[index - 1]) || clean[index - 1] == '_'))
        {
            if let Some(m) = label.match_at(clean, index) {
                let e = m[1].unwrap();
                found.push((index, e));
                index = e;
                continue;
            }
        }
        index += 1;
    }
    found
}

fn segments(clean: &[char], start: usize, end: usize) -> Vec<(usize, usize)> {
    let ls = labels(clean, start, end);
    let mut out = vec![];
    for (number, &(_, label_end)) in ls.iter().enumerate() {
        let stop = if number + 1 < ls.len() { ls[number + 1].0 } else { end };
        if !strip(&clean[label_end.min(stop)..stop]).is_empty() {
            out.push((label_end, stop));
        }
    }
    out
}

pub fn variants(source: &[char], name: &[char], header: Option<&[char]>, flags: &[Text]) -> Option<Vec<(String, Text)>> {
    if flags.iter().any(|f| BAD_FLAGS.iter().any(|p| f.starts_with(&cs(p)))) {
        return Some(vec![]);
    }
    let part = view(source, name);
    let span = find(source, name);
    let (Some(part), Some(span)) = (part, span) else { return Some(vec![]) };
    let clean = &part.clean;
    let signature = &clean[span.0..part.opening];
    let en = esc(name);
    if re(&format!(r"\bvoid\s+{en}\s*\(")).search(signature, 0).is_none() {
        return Some(vec![]);
    }
    let header = header?;
    let mut context = Vec::with_capacity(source.len() + 1 + header.len());
    context.extend_from_slice(source);
    context.push('\n');
    context.extend_from_slice(header);
    let fn_region = &clean[part.opening..part.end];
    if re_m(r"^\s*#\s*(?:include(?:_next)?|import)\b").search(&context, 0).is_some()
        || re_m(r"^\s*#\s*(?:if|ifdef|ifndef|elif|else|endif)\b").search(fn_region, 0).is_some()
        || re(r"\b(?:typedef|struct|union|enum|__attribute__|asm|__asm__)\b").search(fn_region, 0).is_some()
        || re(&format!(r"\(\s*\*+\s*{IDENT}\s*\)")).search(fn_region, 0).is_some()
    {
        return Some(vec![]);
    }
    let body = &clean[part.opening + 1..part.end];
    if re(&format!(
        r"(?:^|[;{{}}])\s*(?:(?:const|volatile|static|unsigned|signed|long|short)\s+)*{IDENT}\s*(?:\*\s*|\s+){IDENT}\s*(?:\[[^\]]*\])?[^;{{}}]*,[^;{{}}]*;"
    ))
    .search(body, 0)
    .is_some()
    {
        return Some(vec![]);
    }
    if re(&format!(r"\b(?!(?:return|else|case|goto)\b){IDENT}(?:\s+|\s*\*+\s*){IDENT}\s*\([^;{{}}]*\)\s*\{{"))
        .search(body, 0)
        .is_some()
    {
        return Some(vec![]);
    }
    let macros: BTreeSet<Text> = re_m(&format!(r"^\s*#\s*define\s+({IDENT})\b"))
        .find_all(&context)
        .into_iter()
        .map(|m| group(&context, &m, 1).to_vec())
        .collect();
    let mut kw_set: BTreeSet<Text> = KEYWORDS.iter().map(|k| cs(k)).collect();
    let mut forbidden = kw_set.clone();
    forbidden.insert(name.to_vec());
    if !macros.is_disjoint(&forbidden) {
        return Some(vec![]);
    }
    let Some(braces) = brace_pairs(clean, part.opening as isize, part.end as isize)? else {
        return Some(vec![]);
    };
    let Some(&(_, function_close)) = braces.iter().find(|&&(a, _)| a == part.opening) else {
        return Some(vec![]);
    };
    let mut pre_ctx = Vec::with_capacity(span.0 + 1 + header.len());
    pre_ctx.extend_from_slice(&source[..span.0]);
    pre_ctx.push('\n');
    pre_ctx.extend_from_slice(header);
    let blank_pre = blank(&pre_ctx);
    let globals: BTreeSet<Text> = re(&format!(
        r"\bextern\s+(?:(?:const|volatile)\s+)*{TYPE_PAT}\s*\**\s*({IDENT})\s*(?:\[|;)"
    ))
    .find_all(&blank_pre)
    .into_iter()
    .map(|m| group(&blank_pre, &m, 1).to_vec())
    .collect();
    let params: BTreeSet<Text> = re(&format!(r"\b{TYPE_PAT}\s*\**\s*({IDENT})\s*(?=,|\))"))
        .find_all(signature)
        .into_iter()
        .map(|m| group(signature, &m, 1).to_vec())
        .collect();
    let local_re = re_m(&format!(r"^[ \t]*{TYPE_PAT}\s*\**\s*(?P<name>{IDENT})\s*;"));
    let locals: Vec<(usize, Text)> = finditer(&local_re, clean, part.opening + 1, part.end)
        .into_iter()
        .map(|m| (m[0].unwrap(), gn(clean, &m, &local_re, "name")))
        .collect();

    let mut allowed_base = globals;
    allowed_base.append(&mut kw_set);
    for p in params {
        allowed_base.insert(p);
    }

    let switch_re = re(r"\bswitch\s*\(");
    let brace_re = re(r"\s*\{");
    let bad_kw_re = re(&format!(
        r"\b(?:goto|break|continue|case|default|typedef|struct|union|enum|volatile)\b|(?<![\w?:]){IDENT}\s*:(?!:)"
    ));
    let member_re = re(r"->|\.");
    let decl_in_arm_re = re(&format!(
        r"(?:^|[;{{}}])\s*(?:(?:const|volatile|static|unsigned|signed|long|short)\s+)*{IDENT}\s*(?:\*\s*|\s+){IDENT}\s*(?:[;=,\[])"
    ));
    let call_in_arm_re = re(&format!(r"\b(?!(?:if|sizeof)\b){IDENT}\s*\("));
    let id_re = re(&format!(r"(?<![\w.>]){IDENT}\b"));
    let shadow_re = re(&format!(
        r"\b(?:(?:const|volatile|static|struct|unsigned|signed|long|short)\s+)*(?P<type>{IDENT})\s*(?:\*\s*|\s+)(?P<name>{IDENT})\s*(?:[;=,\[)]|$)"
    ));
    let spacing_re = re(r"\n[ \t]*$");
    let skip_types: BTreeSet<Text> = ["if", "else", "return", "goto", "break", "continue", "case"]
        .iter()
        .map(|s| cs(s))
        .collect();

    let mut result: Vec<(String, Text)> = Vec::new();
    for found in switch_re.find_all(body) {
        let head = part.opening + 1 + found[0].unwrap();
        let Some(cond_open) = find_ch(clean, '(', head, part.end) else { continue };
        let Some(cond_end) = close_paren(clean, cond_open).filter(|&e| e != 0) else { continue };
        let Some(brace) = brace_re.match_at(&clean[cond_end..part.end], 0) else { continue };
        let opening = cond_end + brace[1].unwrap() - 1;
        let Some(closing) = match_brace(clean, opening).filter(|&c| c < part.end) else { continue };
        let mut allowed = allowed_base.clone();
        for (d_start, d_name) in &locals {
            if *d_start < head && !braces.iter().any(|&(a, b)| part.opening < a && a < *d_start && *d_start < b) {
                allowed.insert(d_name.clone());
            }
        }
        for (start, end) in segments(clean, opening + 1, closing) {
            let text = &clean[start..end];
            let Some(parts) = statements(clean, start as isize, end as isize) else { return None };
            if parts.is_empty() {
                continue;
            }
            let last_stmt = strip(&clean[parts.last().unwrap().0..parts.last().unwrap().1]);
            if fullmatch(&[&cs(r"return\s*;")], 0, last_stmt).is_none() || !strip(&clean[parts.last().unwrap().1..end]).is_empty() {
                continue;
            }
            if bad_kw_re.search(text, 0).is_some()
                || member_re.search(text, 0).is_some()
                || decl_in_arm_re.search(text, 0).is_some()
                || call_in_arm_re.search(text, 0).is_some()
            {
                continue;
            }
            let ids: BTreeSet<Text> = id_re.find_all(text).into_iter().map(|m| group(text, &m, 0).to_vec()).collect();
            if !macros.is_disjoint(&ids) || !ids.is_subset(&allowed) {
                continue;
            }
            let mut unsafe_arm = false;
            for decl in finditer(&shadow_re, clean, part.opening + 1, part.end) {
                let d_type = gn(clean, &decl, &shadow_re, "type");
                if skip_types.contains(&d_type) {
                    continue;
                }
                let d_start = decl[0].unwrap();
                let nested = braces.iter().any(|&(a, b)| part.opening < a && a < d_start && d_start < b);
                if d_start > head && !nested {
                    unsafe_arm = true;
                    break;
                }
                let d_name = gn(clean, &decl, &shadow_re, "name");
                if !ids.contains(&d_name) {
                    continue;
                }
                if braces
                    .iter()
                    .any(|&(a, b)| part.opening < a && a < d_start && d_start < b && a < start && start < b)
                {
                    unsafe_arm = true;
                    break;
                }
            }
            if unsafe_arm {
                continue;
            }
            let mut label = "__repair_return_case".to_string();
            while re(&format!(r"\b{label}\b")).search(clean, 0).is_some() {
                label.push('_');
            }
            let block: String = strip(&source[start..end]).iter().collect();
            let tail = cs(&format!("\n    return;\n{label}:\n    {block}\n"));
            let spacing: String = match spacing_re.search(&source[start..end], 0) {
                Some(m) => source[start + m[0].unwrap()..start + m[1].unwrap()].iter().collect(),
                None => "\n".to_string(),
            };
            let arm_repl = cs(&format!(" goto {label};{spacing}"));
            let child = edit(source, &[(start, end, arm_repl), (function_close, function_close, tail)]);
            result.push((FAMILY.to_string(), child));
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
        "return_case_tail.variants" => {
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
