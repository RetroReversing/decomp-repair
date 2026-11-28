//! masked_comma_copy.py: inline unescaped `s32`/`int` local copies of masked immutable parameters when at least one
//! assignment occurs inside a comma expression.
//! Returns `None` (`"ni"`) when `header` is `None` (`"none"`) and `flags` did not reject first (Python raises `TypeError`).
use super::arm_block_support::brace_pairs;
use super::cs;
use super::csource::{blank, rfind_str};
use super::integer_abi::scalar;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, slice, Edit};
use super::wave10_p_util::{gn, gspan};
use crate::pyre::Regex;
use std::collections::BTreeSet;
use std::sync::OnceLock;

type Text = Vec<char>;
const FAMILY: &str = "masked_comma_copy";
const LIMIT: usize = 8;

fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn esc(t: &[char]) -> String {
    super::escape(t).iter().collect()
}

fn include_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re_m(r"^\s*#\s*(?:include(?:_next)?|import)\b"))
}
fn body_if_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re_m(r"^\s*#\s*(?:if|ifdef|ifndef|elif|else|endif)\b"))
}
fn body_kw_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\b(?:asm|__asm__|volatile|_Atomic|typeof|__typeof__|_Generic|setjmp|longjmp)\b"))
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
fn params_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(&format!(r"\b(s32|int)\s+({IDENT})(?=\s*[,)]\s*)")))
}
fn decls_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re_m(&format!(r"^[ \t]*(?P<type>s32|int)\s+(?P<local>{IDENT})\s*;[ \t]*$")))
}
fn comma_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\s*,"))
}

pub fn variants(source: &[char], name: &[char], header: Option<&[char]>, flags: &[Text]) -> Option<Vec<(String, Text)>> {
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
    if include_re().search(&context, 0).is_some() {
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
    if macros.contains(name)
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
    let signature_at = rfind_str(clean, name, part.opening).max(0) as usize;
    let signature = slice(clean, signature_at, part.opening);
    let params: Vec<(Text, Text)> = params_re()
        .find_all(signature)
        .into_iter()
        .map(|m| (group(signature, &m, 1).to_vec(), group(signature, &m, 2).to_vec()))
        .collect();
    let blank_context = blank(&context);
    let mips = cs("mips");
    let d_re = decls_re();
    let mut result = vec![];
    for (kind, param) in params {
        if scalar(&kind, &blank_context, Some(&mips), &[]) != Some((32, true)) {
            continue;
        }
        let esc_p = esc(&param);
        let p_bad = re(&format!(
            r"(?<![\w.>]){esc_p}\s*\)*\s*(?:\+\+|--|(?:<<|>>|[+\-*/%&|^])?=(?!=))|(?:\+\+|--)\s*\(*\s*\b{esc_p}\b|(?<!&)\&(?!&)\s*\(*\s*{esc_p}\b"
        ));
        if p_bad.search(body, 0).is_some() {
            continue;
        }
        for decl in finditer(d_re, clean, part.opening + 1, part.end) {
            let local = gn(clean, &decl, d_re, "local");
            let decl_type = gn(clean, &decl, d_re, "type");
            if local == param || scalar(&decl_type, &blank_context, Some(&mips), &[]) != Some((32, true)) {
                continue;
            }
            let decl_start = decl[0].unwrap();
            if pairs.iter().any(|&(a, b)| part.opening < a && a < decl_start && decl_start < b) {
                continue;
            }
            let esc_l = esc(&local);
            let shadow_re = re(&format!(
                r"\b(?:(?:const|volatile|static|struct|unsigned|signed|long|short)\s+)*{IDENT}\s*(?:\*\s*|\s+)(?P<name>{esc_l}|{esc_p})\s*(?:[;=,\[)]|$)"
            ));
            let shadows = shadow_re.find_all(slice(clean, signature_at, part.end));
            let decl_local_start = gspan(&decl, d_re, "local").unwrap().0;
            if shadows.len() != 2
                || !shadows
                    .iter()
                    .any(|m| signature_at + gspan(m, &shadow_re, "name").unwrap().0 == decl_local_start)
            {
                continue;
            }
            if re(&format!(r"(?<!&)\&(?!&)\s*\(*\s*{esc_l}\b")).search(body, 0).is_some() {
                continue;
            }
            let assign_re = re(&format!(
                r"(?<![\w.>]){esc_l}\s*=\s*{esc_p}\s*&\s*(?P<mask>0[xX](?:[fF]{{2}}|[fF]{{4}})|255|65535)(?=\s*[,;)])"
            ));
            let assigned = assign_re.find_all(body);
            let writes_re = re(&format!(
                r"(?<![\w.>]){esc_l}\s*\)*\s*(?:\+\+|--|(?:<<|>>|[+\-*/%&|^])?=(?!=))|(?:\+\+|--)\s*\(*\s*\b{esc_l}\b"
            ));
            let writes = writes_re.find_all(body);
            if assigned.is_empty() || writes.len() != assigned.len() {
                continue;
            }
            let first_mask = gn(body, &assigned[0], &assign_re, "mask");
            let first_mask_lower = st(&first_mask).to_ascii_lowercase();
            if !assigned
                .iter()
                .all(|m| st(&gn(body, m, &assign_re, "mask")).to_ascii_lowercase() == first_mask_lower)
            {
                continue;
            }
            if !assigned
                .iter()
                .any(|m| comma_re().match_at(&body[m[1].unwrap()..], 0).is_some())
            {
                continue;
            }
            let inside: Vec<(usize, usize)> = assigned.iter().map(|m| (m[0].unwrap(), m[1].unwrap())).collect();
            let local_decl = decl_local_start - (part.opening + 1);
            let reads: Vec<Vec<Option<usize>>> = re(&format!(r"(?<![\w.>]){esc_l}\b"))
                .find_all(body)
                .into_iter()
                .filter(|m| {
                    let ms = m[0].unwrap();
                    ms != local_decl && !inside.iter().any(|&(a, b)| a <= ms && ms < b)
                })
                .collect();
            if reads.is_empty() {
                continue;
            }
            let expr = cs(&format!("({} & {})", st(&param), st(&first_mask)));
            let mut edits: Vec<Edit> = Vec::with_capacity(assigned.len() + reads.len());
            for m in assigned.into_iter().chain(reads.into_iter()) {
                edits.push((part.opening + 1 + m[0].unwrap(), part.opening + 1 + m[1].unwrap(), expr.clone()));
            }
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
        "masked_comma_copy.variants" => {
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
