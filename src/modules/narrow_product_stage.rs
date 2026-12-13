//! narrow_product_stage.py: stage a narrow local's constant product after the local is loaded.
//! Returns `None` (`"ni"`) when `header` is `None` (`"none"`) and `flags` did not reject first (Python `TypeError`),
//! or when a base-10 product factor exceeds CPython's 4300-digit limit (`ValueError`).
use super::arm_block_support::brace_pairs;
use super::cs;
use super::csource::{blank, find_char, rfind_char};
use super::integer_abi::scalar;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, rstrip, slice, slice_from, Edit};
use super::wave10_p_util::{gn, gspan};
use crate::pyre::Regex;
use std::collections::BTreeSet;
use std::sync::OnceLock;

type Text = Vec<char>;
const FAMILY: &str = "narrow_product_stage";
const LIMIT: usize = 8;

fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn esc(t: &[char]) -> String {
    super::escape(t).iter().collect()
}

fn context_bad_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re_m(r"^\s*#\s*(?:include(?:_next)?|import)\b|\b__LINE__\b"))
}
fn body_if_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re_m(r"^\s*#\s*(?:if|ifdef|ifndef|elif|else|endif)\b"))
}
fn body_kw_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\b(?:asm|__asm__|setjmp|longjmp)\b"))
}
fn directives_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re_m(r"^\s*#.*(?:\\\n.*)*"))
}
fn define_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re_m(&format!(r"^\s*#\s*define\s+({IDENT})\b")))
}
fn ident_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(IDENT))
}
fn nested_fn_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| {
        re(&format!(
            r"\b(?!(?:return|else|case|goto)\b){IDENT}(?:\s+|\s*\*+\s*){IDENT}\s*\([^;{{}}]*\)\s*\{{"
        ))
    })
}
fn decls_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re_m(&format!(r"^[ \t]*(?P<type>u8|unsigned\s+char)\s+(?P<var>{IDENT})\s*;[ \t]*$")))
}
fn run_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(&format!(r"(?:\s*{IDENT}\s*=(?!=)\s*[^;{{}}()]*;)+")))
}
fn call_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(&format!(r"\s*{IDENT}\s*=(?!=)[^;{{}}]*\([^;{{}}]*;")))
}
fn repair_product_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\b__repair_product\b"))
}
fn indent_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"[ \t]*"))
}

pub fn variants(
    source: &[char],
    name: &[char],
    header: Option<&[char]>,
    flags: &[Text],
) -> Option<Vec<(String, Text)>> {
    let bad_prefixes = ["-D", "-include", "-imacros", "-Wp,", "-Xpreprocessor", "@"];
    if flags.iter().any(|f| {
        let fs = st(f);
        bad_prefixes.iter().any(|p| fs.starts_with(p))
    }) {
        return Some(vec![]);
    }
    let header = header?;
    let mut context = Vec::with_capacity(source.len() + 1 + header.len());
    context.extend_from_slice(source);
    context.push('\n');
    context.extend_from_slice(header);
    if context_bad_re().search(&context, 0).is_some() {
        return Some(vec![]);
    }
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let clean = &part.clean;
    let body = slice(clean, part.opening + 1, part.end);
    if body_if_re().search(body, 0).is_some() || body_kw_re().search(body, 0).is_some() {
        return Some(vec![]);
    }
    let mut directives = Text::new();
    for (idx, m) in directives_re().find_all(&context).iter().enumerate() {
        if idx > 0 {
            directives.push('\n');
        }
        directives.extend_from_slice(&context[m[0].unwrap()..m[1].unwrap()]);
    }
    let macros: BTreeSet<Text> = define_re()
        .find_all(&directives)
        .into_iter()
        .map(|m| group(&directives, &m, 1).to_vec())
        .collect();
    if macros.contains(&cs("int"))
        || macros.contains(name)
        || macros.contains(&cs("__repair_product"))
        || ident_re()
            .find_all(body)
            .into_iter()
            .any(|m| macros.contains(&body[m[0].unwrap()..m[1].unwrap()]))
    {
        return Some(vec![]);
    }
    if nested_fn_re().search(body, 0).is_some() {
        return Some(vec![]);
    }
    let Some(Some(pairs)) = brace_pairs(clean, part.opening as isize, part.end as isize) else {
        return Some(vec![]);
    };
    let blank_context = blank(&context);
    let mips = cs("mips");
    let d_re = decls_re();
    let mut result = vec![];
    for decl in finditer(d_re, clean, part.opening + 1, part.end) {
        let var = gn(clean, &decl, d_re, "var");
        let decl_type = gn(clean, &decl, d_re, "type");
        let decl_start = decl[0].unwrap();
        if pairs.iter().any(|&(a, b)| part.opening < a && a < decl_start && decl_start < b) {
            continue;
        }
        if scalar(&decl_type, &blank_context, Some(&mips), &[]) != Some((8, false)) {
            continue;
        }
        let esc_var = esc(&var);
        let shadow_re = re(&format!(
            r"\b(?:(?:const|volatile|static|struct|unsigned|signed|long|short)\s+)*{IDENT}\s*(?:\*\s*|\s+)(?P<name>{esc_var})\s*(?:[;=,\[)]|$)"
        ));
        let var_start = gspan(&decl, d_re, "var").unwrap().0;
        if shadow_re
            .find_all(slice(clean, part.opening, part.end))
            .iter()
            .any(|m| part.opening + gspan(m, &shadow_re, "name").unwrap().0 != var_start)
        {
            continue;
        }
        if re(&format!(r"(?&)\s*\(*\s*{esc_var}\b")).search(body, 0).is_some() {
            continue;
        }
        let writes = re(&format!(
            r"(?<![\w.>]){esc_var}\s*\)*\s*(?:\+\+|--|(?:<<|>>|[+\-*/%&|^])?=(?!=))|(?:\+\+|--)\s*\(*\s*\b{esc_var}\b"
        ))
        .find_all(body);
        if writes.len() != 1 {
            continue;
        }
        let assignments = re_m(&format!(r"^[ \t]*{esc_var}\s*=(?!=)[^;{{}}]*;")).find_all(body);
        if assignments.len() != 1 || assignments[0][0].unwrap() > writes[0][0].unwrap() {
            continue;
        }
        let assignment_start = part.opening + 1 + assignments[0][0].unwrap();
        let prefix = rstrip(slice(clean, part.opening + 1, assignment_start));
        if !prefix.is_empty() && !matches!(prefix.last(), Some(&';' | &'{' | &'}')) {
            continue;
        }
        let anchor = part.opening + 1 + assignments[0][1].unwrap();
        let Some(run) = run_re().match_at(slice(clean, anchor, part.end), 0) else {
            continue;
        };
        let call_start = anchor + run[1].unwrap();
        let Some(call) = call_re().match_at(slice(clean, call_start, part.end), 0) else {
            continue;
        };
        let prod_re = re(&format!(
            r"\(\s*{esc_var}\s*\*\s*(?P<factor>0[xX][0-9a-fA-F]+|[0-9]+)\s*\)"
        ));
        for hit in finditer(&prod_re, clean, call_start, call_start + call[1].unwrap()) {
            let factor_chars = gn(clean, &hit, &prod_re, "factor");
            let factor_str = st(&factor_chars);
            let factor: Option<u64> = if let Some(h) = factor_str
                .strip_prefix("0x")
                .or_else(|| factor_str.strip_prefix("0X"))
            {
                u64::from_str_radix(h, 16).ok()
            } else {
                if factor_chars.len() > 4300 {
                    return None;
                }
                factor_str.parse::<u64>().ok()
            };
            let Some(f) = factor else { continue };
            if !(1 < f && f <= 8_388_607) {
                continue;
            }
            if repair_product_re().search(clean, 0).is_some() {
                continue;
            }
            let line = (rfind_char(clean, '\n', part.opening + 1) + 1) as usize;
            let decl_at_raw = find_char(clean, '\n', part.opening) + 1;
            if decl_at_raw <= 0 || line > decl_at_raw as usize {
                continue;
            }
            let decl_at = decl_at_raw as usize;
            let indent_m = indent_re().match_at(slice_from(source, assignment_start), 0).unwrap();
            let indent = st(group(slice_from(source, assignment_start), &indent_m, 0));
            let local = "__repair_product";
            let edits: Vec<Edit> = vec![
                (decl_at, decl_at, cs(&format!("    int {local};\n"))),
                (
                    anchor,
                    anchor,
                    cs(&format!("\n{indent}{local} = {} * {factor_str};", st(&var))),
                ),
                (hit[0].unwrap(), hit[1].unwrap(), cs(local)),
            ];
            result.push((FAMILY.to_string(), edit(source, &edits)));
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
        "narrow_product_stage.variants" => {
            let header = if a.len() <= 2 {
                Some(vec![])
            } else if a[2] == "none" {
                None
            } else {
                Some(text(a[2]))
            };
            let flags: Vec<Text> = if a.len() > 3 && a[3] != "none" {
                items(a[3]).into_iter().map(text).collect()
            } else {
                vec![]
            };
            Some(match variants(&text(a[0]), &text(a[1]), header.as_deref(), &flags) {
                Some(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
                None => "ni".to_string(),
            })
        }
        _ => None,
    }
}
