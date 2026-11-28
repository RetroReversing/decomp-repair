//! inline_narrow_param_copy.py: inline an unchanged word parameter copied to a narrow unsigned local.
//!
//! `variants(source, name, header='', flags=None)` mirrors the Python module over `&[char]` code-point slices.
//! Returns `None` (`"ni"`) when required wire args are missing/`"none"`, `header` is `"none"`, `flags` contains `"none"`,
//! or `arm_block_support::brace_pairs` returns outer `None`.
use super::arm_block_support::brace_pairs;
use super::csource::blank;
use super::integer_abi;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{group, re, re_m, slice, Edit};
use super::wave10_p_util::{gn, gspan};
use super::{cs, escape};
use crate::pyre::Regex;
use std::collections::BTreeSet;
use std::sync::OnceLock;

type Text = Vec<char>;

const FAMILY: &str = "inline_narrow_param_copy";
const LIMIT: usize = 8;

fn ident_rx() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(IDENT))
}

fn include_rx() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re_m(r"^\s*#\s*(?:include(?:_next)?|import)\b"))
}

fn if_dir_rx() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re_m(r"^\s*#\s*(?:if|ifdef|ifndef|elif|else|endif)\b"))
}

fn unsafe_kw_rx() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\b(?:asm|__asm__|volatile|_Atomic|setjmp|longjmp|__builtin_\w*)\b"))
}

fn directives_rx() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re_m(r"^\s*#.*(?:\\\n.*)*"))
}

fn define_rx() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re_m(&format!(r"^\s*#\s*define\s+({IDENT})\b")))
}

fn nested_fn_rx() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| {
        re(&format!(
            r"\b(?!(?:return|else|case|goto)\b){IDENT}(?:\s+|\s*\*+\s*){IDENT}\s*\([^;{{}}]*\)\s*\{{"
        ))
    })
}

fn params_rx() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(&format!(r"\b(s32|int)\s+({IDENT})(?=\s*[,)]\s*)")))
}

pub fn variants(
    source: &[char],
    name: &[char],
    header: &[char],
    flags: &[Text],
) -> Option<Vec<(String, Text)>> {
    let bad_prefixes = ["-D", "-include", "-imacros", "-Wp,", "-Xpreprocessor", "@"];
    if flags
        .iter()
        .any(|f| bad_prefixes.iter().any(|p| f.starts_with(&cs(p))))
    {
        return Some(vec![]);
    }
    let mut context = Vec::with_capacity(source.len() + 1 + header.len());
    context.extend_from_slice(source);
    context.push('\n');
    context.extend_from_slice(header);
    if include_rx().search(&context, 0).is_some() {
        return Some(vec![]);
    }
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let clean = &part.clean;
    let body = slice(clean, part.opening + 1, part.end);
    if if_dir_rx().search(body, 0).is_some() || unsafe_kw_rx().search(body, 0).is_some() {
        return Some(vec![]);
    }

    let mut directives = Vec::new();
    for (k, m) in directives_rx().find_all(&context).into_iter().enumerate() {
        if k > 0 {
            directives.push('\n');
        }
        directives.extend_from_slice(&context[m[0].unwrap()..m[1].unwrap()]);
    }
    let macros: BTreeSet<Text> = define_rx()
        .find_all(&directives)
        .into_iter()
        .map(|m| group(&directives, &m, 1).to_vec())
        .collect();
    if ident_rx()
        .find_all(body)
        .into_iter()
        .any(|m| macros.contains(&body[m[0].unwrap()..m[1].unwrap()]))
        || macros.contains(name)
    {
        return Some(vec![]);
    }
    if nested_fn_rx().search(body, 0).is_some() {
        return Some(vec![]);
    }

    let pairs_opt = brace_pairs(clean, part.opening as isize, part.end as isize)?;
    let esc_name: String = escape(name).into_iter().collect();
    let signatures = re(&format!(r"\b{esc_name}\s*\(")).find_all(slice(clean, 0, part.opening));
    let Some(pairs) = pairs_opt else { return Some(vec![]) };
    if signatures.is_empty() {
        return Some(vec![]);
    }
    let signature = signatures.last().unwrap()[0].unwrap();
    let sig_slice = slice(clean, signature, part.opening);
    let params = params_rx().find_all(sig_slice);

    let blank_context = blank(&context);
    let mips = cs("mips");
    let mut result: Vec<(String, Text)> = vec![];
    for pm in &params {
        let kind = group(sig_slice, pm, 1);
        let param = group(sig_slice, pm, 2);
        if integer_abi::scalar(kind, &blank_context, Some(&mips), &[]) != Some((32, true)) {
            continue;
        }
        let esc_param: String = escape(param).into_iter().collect();
        let param_mod = re(&format!(
            r"(?<![\w.>]){esc_param}\s*\)*\s*(?:\+\+|--|(?:<<|>>|[+\-*/%&|^])?=(?!=))|(?:\+\+|--)\s*\(*\s*\b{esc_param}\b|(?<!&)\&(?!&)\s*\(*\s*{esc_param}\b"
        ));
        if param_mod.search(body, 0).is_some() {
            continue;
        }
        let decl_re = re_m(&format!(
            r"^[ \t]*(?P<type>u8|u16)\s+(?P<local>{IDENT})\s*;[ \t]*$"
        ));
        for decl in decl_re.find_all(body) {
            let narrow = gn(body, &decl, &decl_re, "type");
            let local = gn(body, &decl, &decl_re, "local");
            let narrow_scalar = integer_abi::scalar(&narrow, &blank_context, Some(&mips), &[]);
            if local.as_slice() == param
                || macros.contains(&narrow)
                || !matches!(narrow_scalar, Some((8, false)) | Some((16, false)))
            {
                continue;
            }
            let decl_pos = gspan(&decl, &decl_re, "local").unwrap().0;
            let decl_at = part.opening + 1 + decl_pos;
            if pairs
                .iter()
                .any(|&(a, b)| part.opening < a && a < decl_at && decl_at < b)
            {
                continue;
            }
            let esc_local: String = escape(&local).into_iter().collect();
            let shadow_re = re(&format!(
                r"\b(?:(?:const|volatile|static|struct|unsigned|signed|long|short)\s+)*{IDENT}\s*(?:\*\s*|\s+)(?P<name>{esc_local}|{esc_param})\s*(?:[;=,\[)]|$)"
            ));
            let shadows = shadow_re.find_all(slice(clean, signature, part.end));
            let multi_re = re(&format!(
                r"\b{IDENT}\s+[^;{{}}()]*,\s*\**\s*(?:{esc_local}|{esc_param})\s*(?:[;=,\[])"
            ));
            if shadows.len() != 2
                || !shadows
                    .iter()
                    .any(|m| signature + gspan(m, &shadow_re, "name").unwrap().0 == decl_at)
                || multi_re.search(slice(clean, part.opening, part.end), 0).is_some()
            {
                continue;
            }
            if re(&format!(r"(?<!&)\&(?!&)\s*\(*\s*{esc_local}\b"))
                .search(body, 0)
                .is_some()
            {
                continue;
            }
            let assign_re = re_m(&format!(
                r"^[ \t]*(?P<stmt>{esc_local}\s*=\s*{esc_param}\s*;)"
            ));
            let assigned = assign_re.find_all(body);
            let writes = re(&format!(
                r"(?<![\w.>]){esc_local}\s*\)*\s*(?:\+\+|--|(?:<<|>>|[+\-*/%&|^])?=(?!=))|(?:\+\+|--)\s*\(*\s*\b{esc_local}\b"
            ))
            .find_all(body);
            if assigned.is_empty() || assigned.len() != writes.len() {
                continue;
            }
            let inside: Vec<(usize, usize)> = assigned
                .iter()
                .map(|m| gspan(m, &assign_re, "stmt").unwrap())
                .collect();
            let reads: Vec<(usize, usize)> = re(&format!(r"(?<![\w.>]){esc_local}\b"))
                .find_all(body)
                .into_iter()
                .map(|m| (m[0].unwrap(), m[1].unwrap()))
                .filter(|&(s, _)| s != decl_pos && !inside.iter().any(|&(a, b)| a <= s && s < b))
                .collect();
            if reads.is_empty() {
                continue;
            }
            let mut edits: Vec<Edit> = inside
                .iter()
                .map(|&(a, b)| (part.opening + 1 + a, part.opening + 1 + b, cs("(void) 0;")))
                .collect();
            let mut cast_text = cs("((");
            cast_text.extend_from_slice(&narrow);
            cast_text.extend_from_slice(&cs(") "));
            cast_text.extend_from_slice(param);
            cast_text.push(')');
            for (a, b) in reads {
                edits.push((part.opening + 1 + a, part.opening + 1 + b, cast_text.clone()));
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
        "inline_narrow_param_copy.variants" => {
            if a.len() < 2 || a[0] == "none" || a[1] == "none" {
                return Some("ni".to_string());
            }
            if a.len() > 2 && a[2] == "none" {
                return Some("ni".to_string());
            }
            let header = if a.len() > 2 { text(a[2]) } else { vec![] };
            let mut flags = vec![];
            if a.len() > 3 && a[3] != "none" {
                for item in items(a[3]) {
                    if item == "none" {
                        return Some("ni".to_string());
                    }
                    flags.push(text(item));
                }
            }
            Some(match variants(&text(a[0]), &text(a[1]), &header, &flags) {
                None => "ni".to_string(),
                Some(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
            })
        }
        _ => None,
    }
}
