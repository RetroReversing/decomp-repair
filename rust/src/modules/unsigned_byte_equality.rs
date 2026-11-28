//! unsigned_byte_equality.py: offer an unsigned byte interpretation for equality to a small constant.
//! Texts are `&[char]` (Python code points), every index a code-point offset.
//! Returns `None` (`"ni"`) when `source`, `name`, `header`, or a visited `flags` entry is `None`.
use super::csource::{blank, rfind_str};
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{group, re, re_m, slice};
use super::wave10_p_util::{gn, gspan};
use super::{cs, escape};
use std::collections::BTreeSet;

type Text = Vec<char>;
const FAMILY: &str = "unsigned_byte_equality";
const LIMIT: usize = 12;
const BLOCKED_FLAGS: [&str; 6] = ["-D", "-include", "-imacros", "-Wp,", "-Xpreprocessor", "@"];


fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn gt_127(val: &[char]) -> bool {
    let (base, digits) = if val.len() >= 2 && val[0] == '0' && (val[1] == 'x' || val[1] == 'X') {
        (16u32, &val[2..])
    } else {
        (10u32, val)
    };
    let mut acc = 0u32;
    for &c in digits {
        let d = c.to_digit(base).unwrap();
        acc = acc.saturating_mul(base).saturating_add(d).min(128);
    }
    acc > 127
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
    let name = name?;
    let header = header?;
    let mut context = source.to_vec();
    context.push('\n');
    context.extend_from_slice(header);
    if re(r"\b(?:class|namespace|template|operator)\b|::")
        .search(&context, 0)
        .is_some()
        || re_m(r"^\s*#\s*(?:include(?:_next)?|import)\b")
            .search(&context, 0)
            .is_some()
    {
        return Some(vec![]);
    }
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let clean = &part.clean;
    let body = slice(clean, part.opening + 1, part.end);
    if re_m(r"^\s*#\s*(?:if|ifdef|ifndef|elif|else|endif)\b")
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
    let pattern = re(&format!(
        r"\bif\s*\(\s*(?P<read>\*\s*\(\s*(?P<table>{IDENT})\s*\+\s*(?:0[xX][0-9a-fA-F]+|[0-9]+)\s*\+\s*(?P<index>{IDENT})\s*\))\s*(?P<op>==|!=)\s*(?P<value>0[xX][0-9a-fA-F]+|[0-9]+)\s*\)"
    ));
    let mut blank_context: Option<Text> = None;
    let signature = if name.is_empty() {
        part.opening as isize
    } else {
        rfind_str(clean, name, part.opening)
    };
    let mut result = vec![];
    for m in pattern.find_all(body) {
        let table = gn(body, &m, &pattern, "table");
        let index = gn(body, &m, &pattern, "index");
        let value = gn(body, &m, &pattern, "value");
        if gt_127(&value)
            || macros.contains(&table)
            || macros.contains(&index)
            || macros.contains(name)
            || macros.contains(&cs("if"))
            || macros.contains(&cs("unsigned"))
            || macros.contains(&cs("char"))
        {
            continue;
        }
        let bc = blank_context.get_or_insert_with(|| blank(&context));
        let te = esc(&table);
        if re(&format!(r"\bextern\s+(?:signed\s+)?char\s+{te}\s*\[\s*\]\s*;"))
            .search(bc, 0)
            .is_none()
        {
            continue;
        }
        if signature < 0
            || re(&format!(
                r"\b(?:{IDENT}\s+)+\**\s*{te}\s*(?:[;=,\[)]|$)"
            ))
            .search(slice(clean, signature as usize, part.end), 0)
            .is_some()
        {
            continue;
        }
        if re(&format!(r"\b{te}\b")).search(&directives, 0).is_some() {
            continue;
        }
        let (read_start, _) = gspan(&m, &pattern, "read").unwrap();
        let start = part.opening + 1 + read_start;
        result.push((
            cs(FAMILY),
            edit(source, &[(start, start, cs("(unsigned char) "))]),
        ));
        if result.len() >= LIMIT {
            break;
        }
    }
    Some(result)
}

/// `variants(source, name, header='', flags=())`.
pub fn variants(source: &[char], name: &[char], header: &[char], flags: &[Text]) -> Vec<(Text, Text)> {
    let wrapped: Vec<Option<Text>> = flags.iter().cloned().map(Some).collect();
    checked_variants(Some(source), Some(name), Some(header), &wrapped).unwrap_or_default()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "unsigned_byte_equality.variants" => {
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
                match checked_variants(source.as_deref(), fn_name.as_deref(), header.as_deref(), &flags) {
                    None => "ni".into(),
                    Some(v) => list(&v, |(f, t)| tuple(&[s(f), s(t)])),
                },
            )
        }
        _ => None,
    }
}
