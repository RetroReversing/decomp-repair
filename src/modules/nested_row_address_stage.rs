//! nested_row_address_stage.py: stage a byte-row address used inside a nested call.
//! Texts are `&[char]` (Python code points), every index a code-point offset.
//! Returns `None` (`"ni"`) when wire args are missing/null (`source`, `name`, `header`, or a visited `flags` entry is `None`).
use super::arm_block_support::brace_pairs;
use super::csource::find_char;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close, finditer, group, re, re_m, rstrip, slice};
use super::wave10_p_util::{gn, gspan};
use super::{cs, escape, rx};
use std::collections::BTreeSet;

type Text = Vec<char>;
const FAMILY: &str = "nested_row_address_stage";
const LIMIT: usize = 6;
const BLOCKED_FLAGS: [&str; 6] = ["-D", "-include", "-imacros", "-Wp,", "-Xpreprocessor", "@"];

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn checked_variants(
    source: Option<&[char]>,
    name: Option<&[char]>,
    header: Option<&[char]>,
    flags: &[Option<Text>],
) -> Option<Vec<(Text, Text)>> {
    for item in flags {
        let flag = item.as_ref()?;
        if BLOCKED_FLAGS.iter().any(|p| flag.starts_with(&cs(p))) {
            return Some(vec![]);
        }
    }
    let source = source?;
    let header = header?;
    let mut context = source.to_vec();
    context.push('\n');
    context.extend_from_slice(header);
    if re(r"\b(?:class|namespace|template|operator)\b|::")
        .search(&context, 0)
        .is_some()
        || re_m(r"^\s*#\s*(?:include(?:_next)?|import)\b|\b(?:volatile|_Atomic|__LINE__)\b")
            .search(&context, 0)
            .is_some()
    {
        return Some(vec![]);
    }
    let name = name?;
    let Some(part) = view(source, name) else {
        return Some(vec![]);
    };
    let clean = &part.clean;
    let body = slice(clean, part.opening + 1, part.end);
    if re_m(r"^\s*#\s*(?:if|ifdef|ifndef|elif|else|endif)\b")
        .search(body, 0)
        .is_some()
        || re(r"\b(?:asm|__asm__|_Atomic|setjmp|longjmp)\b")
            .search(body, 0)
            .is_some()
    {
        return Some(vec![]);
    }
    let mut directives = Text::new();
    for (idx, m) in re_m(r"^\s*#.*(?:\\\n.*)*")
        .find_all(&context)
        .iter()
        .enumerate()
    {
        if idx > 0 {
            directives.push('\n');
        }
        directives.extend_from_slice(&context[m[0].unwrap()..m[1].unwrap()]);
    }
    let def_re = re_m(&format!(r"^\s*#\s*define\s+({IDENT})\b"));
    let macros: BTreeSet<Text> = def_re
        .find_all(&directives)
        .into_iter()
        .map(|m| group(&directives, &m, 1).to_vec())
        .collect();
    if (!macros.is_empty()
        && re(IDENT)
            .find_all(body)
            .into_iter()
            .any(|m| macros.contains(&body[m[0].unwrap()..m[1].unwrap()])))
        || macros.contains(&cs("u8"))
        || macros.contains(name)
    {
        return Some(vec![]);
    }
    let row = ["__repair_row_address", "__repair_row_address2"]
        .into_iter()
        .find(|&candidate| {
            !macros.contains(&cs(candidate))
                && re(&format!(r"\b{candidate}\b")).search(clean, 0).is_none()
        });
    let Some(row) = row else { return Some(vec![]) };
    let Some(Some(pairs)) = brace_pairs(clean, part.opening as isize, part.end as isize) else {
        return Some(vec![]);
    };
    let esc_name = escape(name);
    let signatures =
        rx(&[&cs(r"\b"), &esc_name, &cs(r"\s*\(")], 0).find_all(&clean[..part.opening]);
    if signatures.is_empty() {
        return Some(vec![]);
    }
    let signature = signatures.last().unwrap()[0].unwrap();
    let row_pattern = re(&format!(
        r"(?P<column>{IDENT})\s*\+\s*\(\s*(?P<offset>{IDENT})\s*\+\s*(?P<base>{IDENT})\s*\)"
    ));
    let column_pattern = re(&format!(
        r"(?P<offset>{IDENT})\s*\+\s*\(\s*(?P<base>{IDENT})\s*\)"
    ));
    let line_pattern = re_m(&format!(
        r"^[ \t]*(?P<statement>{IDENT}\s*=(?!=)[^;{{}}\n]*;)"
    ));
    let bad_kw_re = re(r"\b(?:sizeof|_Generic|typeof|__typeof__|__alignof__|_Alignof)\b");
    let bad_rhs_re = re(r"\+\+|--|\?|&&|\|\||(?<![=!<>])=(?!=)");
    let fn_ptr_re = re(&format!(
        r"\(\s*\*[^()]*\)\s*\(|\]\s*\(|(?:\(\s*\*\s*){{2,}}\(*\s*{IDENT}\s*\)+\s*\("
    ));
    let call_re = re(&format!(r"\b{IDENT}\s*\("));
    let indent_re = re(r"[ \t]*");

    let mut result: Vec<(Text, Text)> = vec![];
    for line in finditer(&line_pattern, clean, part.opening + 1, part.end) {
        let (start, end) = gspan(&line, &line_pattern, "statement").unwrap();
        let statement = &clean[start..end];
        let prev = rstrip(&clean[part.opening + 1..start]);
        if !prev.last().map_or(true, |&c| matches!(c, ';' | '{' | '}')) {
            continue;
        }
        let eq_pos = find_char(statement, '=', 0) as usize;
        if bad_kw_re.search(statement, 0).is_some()
            || bad_rhs_re.search(&statement[eq_pos + 1..], 0).is_some()
            || fn_ptr_re.search(statement, 0).is_some()
        {
            continue;
        }
        let calls = call_re.find_all(statement);
        if calls.len() != 2 {
            continue;
        }
        let outer = close(statement, calls[0][1].unwrap() - 1, '(', ')');
        let inner = close(statement, calls[1][1].unwrap() - 1, '(', ')');
        let (Some(outer), Some(inner)) = (outer, inner) else {
            continue;
        };
        if !(calls[0][1].unwrap() <= calls[1][0].unwrap()
            && calls[1][0].unwrap() < inner
            && inner <= outer)
        {
            continue;
        }
        let inner_arg_start = calls[1][1].unwrap();
        let mut matches: Vec<(Vec<Option<usize>>, bool)> =
            finditer(&row_pattern, statement, inner_arg_start, inner)
                .into_iter()
                .map(|m| (m, false))
                .collect();
        matches.extend(
            finditer(&column_pattern, statement, inner_arg_start, inner)
                .into_iter()
                .map(|m| (m, true)),
        );
        for (m, whole) in matches {
            let pat = if whole { &column_pattern } else { &row_pattern };
            let base = gn(statement, &m, pat, "base");
            let offset = gn(statement, &m, pat, "offset");
            let esc_base = st(&escape(&base));
            let esc_offset = st(&escape(&offset));
            let ptr_re = re_m(&format!(r"^[ \t]*u8\s*\*\s*(?P<name>{esc_base})\s*;"));
            let idx_re = re_m(&format!(r"^[ \t]*s32\s+(?P<name>{esc_offset})\s*;"));
            let pointer = ptr_re.find_all(body);
            let index = idx_re.find_all(body);
            if pointer.len() != 1 || index.len() != 1 || base == offset {
                continue;
            }
            let decl_base = part.opening + 1 + gspan(&pointer[0], &ptr_re, "name").unwrap().0;
            let decl_offset = part.opening + 1 + gspan(&index[0], &idx_re, "name").unwrap().0;
            if pairs.iter().any(|&(a, b)| {
                part.opening < a
                    && ((a < decl_base && decl_base < b) || (a < decl_offset && decl_offset < b))
            }) {
                continue;
            }
            let region = &clean[signature..part.end];
            let shadow_re = re(&format!(
                r"\b(?:(?:const|volatile|static|struct|unsigned|signed|long|short)\s+)*{IDENT}\s*(?:\*\s*|\s+)(?P<name>{esc_base}|{esc_offset})\s*(?:[;=,\[)]|$)"
            ));
            let mut shadowed = false;
            for sm in shadow_re.find_all(region) {
                let sname = gn(region, &sm, &shadow_re, "name");
                let expected = if sname == base {
                    decl_base
                } else {
                    decl_offset
                };
                if signature + gspan(&sm, &shadow_re, "name").unwrap().0 != expected {
                    shadowed = true;
                    break;
                }
            }
            if shadowed {
                continue;
            }
            let multi_re = re(&format!(
                r"\b{IDENT}\s+[^;{{}}()]*,\s*\**\s*(?:{esc_base}|{esc_offset})\s*(?:[;=,\[])"
            ));
            if multi_re.search(region, 0).is_some() {
                continue;
            }
            let nl = find_char(clean, '\n', part.opening);
            if nl < 0 {
                continue;
            }
            let decl_at = nl as usize + 1;
            let line_slice = slice(source, line[0].unwrap(), start);
            let indent_m = indent_re.match_at(line_slice, 0).unwrap();
            let indent = st(&line_slice[indent_m[0].unwrap()..indent_m[1].unwrap()]);
            let expression_start = start
                + if whole {
                    m[0].unwrap()
                } else {
                    gspan(&m, &row_pattern, "offset").unwrap().0
                };
            let expression_end = start
                + if whole {
                    m[1].unwrap()
                } else {
                    gspan(&m, &row_pattern, "base").unwrap().1
                };
            result.push((
                cs(FAMILY),
                edit(
                    source,
                    &[
                        (decl_at, decl_at, cs(&format!("    u8 *{row};\n"))),
                        (
                            start,
                            start,
                            cs(&format!(
                                "{row} = {} + {};\n{indent}",
                                st(&base),
                                st(&offset)
                            )),
                        ),
                        (expression_start, expression_end, cs(row)),
                    ],
                ),
            ));
            if result.len() >= LIMIT {
                return Some(result);
            }
        }
    }
    Some(result)
}

/// `variants(source, name, header='', flags=())`.
pub fn variants(
    source: &[char],
    name: &[char],
    header: &[char],
    flags: &[Text],
) -> Vec<(Text, Text)> {
    let wrapped: Vec<Option<Text>> = flags.iter().cloned().map(Some).collect();
    checked_variants(Some(source), Some(name), Some(header), &wrapped).unwrap_or_default()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "nested_row_address_stage.variants" => {
            if a.len() < 2 {
                return Some("ni".into());
            }
            let source = (a[0] != "none").then(|| text(a[0]));
            let fn_name = (a[1] != "none").then(|| text(a[1]));
            let header = if a.len() <= 2 {
                Some(vec![])
            } else if a[2] == "none" {
                None
            } else {
                Some(text(a[2]))
            };
            let flags: Vec<Option<Text>> = if a.len() <= 3 || a[3] == "none" {
                vec![]
            } else {
                items(a[3])
                    .into_iter()
                    .map(|x| (x != "none").then(|| text(x)))
                    .collect()
            };
            Some(
                match checked_variants(
                    source.as_deref(),
                    fn_name.as_deref(),
                    header.as_deref(),
                    &flags,
                ) {
                    None => "ni".into(),
                    Some(v) => list(&v, |(f, t)| tuple(&[s(f), s(t)])),
                },
            )
        }
        _ => None,
    }
}
