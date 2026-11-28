//! nested_byte_base_swap.py: swap two equivalent byte-table address spellings in nested reads.
use super::arm_block_support::brace_pairs;
use super::csource::blank;
use super::integer_abi;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close, finditer, group, re, re_m};
use super::wave10_p_util::{gn, gspan};
use super::{cs, escape};
use std::collections::BTreeSet;

type Text = Vec<char>;
const FAMILY: &str = "nested_byte_base_swap";
const LIMIT: usize = 6;
const BAD_FLAGS: [&str; 6] = ["-D", "-include", "-imacros", "-Wp,", "-Xpreprocessor", "@"];

fn esc(t: &[char]) -> String {
    escape(t).into_iter().collect()
}

pub fn variants(source: &[char], name: &[char], header: Option<&[char]>, flags: &[Text]) -> Option<Vec<(String, Text)>> {
    if flags.iter().any(|f| BAD_FLAGS.iter().any(|p| f.starts_with(&cs(p)))) {
        return Some(vec![]);
    }
    let header = header?;
    let mut context = Vec::with_capacity(source.len() + 1 + header.len());
    context.extend_from_slice(source);
    context.push('\n');
    context.extend_from_slice(header);
    if re(r"\b(?:class|namespace|template|operator)\b|::").search(&context, 0).is_some() {
        return Some(vec![]);
    }
    if re_m(r"^\s*#\s*(?:include(?:_next)?|import)\b").search(&context, 0).is_some() {
        return Some(vec![]);
    }
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let clean = &part.clean;
    let body = &clean[part.opening + 1..part.end];
    if re_m(r"^\s*#\s*(?:if|ifdef|ifndef|elif|else|endif)\b").search(body, 0).is_some()
        || re(r"\b(?:asm|__asm__|volatile|_Atomic|setjmp|longjmp|_Generic|typeof|__typeof__)\b").search(body, 0).is_some()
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
    if re(IDENT).find_all(body).iter().any(|m| macros.contains(group(body, m, 0)))
        || macros.contains(&cs("s8"))
        || macros.contains(&cs("u8"))
        || macros.contains(name)
    {
        return Some(vec![]);
    }
    if re(&format!(r"\b(?!(?:return|else|case|goto)\b){IDENT}(?:\s+|\s*\*+\s*){IDENT}\s*\([^;{{}}]*\)\s*\{{"))
        .search(body, 0)
        .is_some()
    {
        return Some(vec![]);
    }
    let blank_ctx = blank(&context);
    if integer_abi::scalar(&cs("u8"), &blank_ctx, Some(&cs("mips")), &[]) != Some((8, false)) {
        return Some(vec![]);
    }
    let Some(pairs) = brace_pairs(clean, part.opening as isize, part.end as isize)? else {
        return Some(vec![]);
    };
    let pattern = re(&format!(
        r"\b{IDENT}\s*\+\s*\(\s*{IDENT}\s*\+\s*(?P<symbol>{IDENT})\s*\)\s*\+\s*\*\s*\(\s*s8\s*\*\s*\)\s*\(\s*(?P<base>{IDENT})\s*\+\s*{IDENT}\s*\)"
    ));
    let mut result: Vec<(String, Text)> = Vec::new();
    let en = esc(name);
    let sig_re = re(&format!(r"\b{en}\s*\("));
    let inner_label_re = re(&format!(r"(?<![\w?:]){IDENT}\s*:(?!:)"));
    for m in finditer(&pattern, clean, part.opening + 1, part.end) {
        let base = gn(clean, &m, &pattern, "base");
        let symbol = gn(clean, &m, &pattern, "symbol");
        let (bs, be) = gspan(&m, &pattern, "base").unwrap();
        let (ss, se) = gspan(&m, &pattern, "symbol").unwrap();
        if base == symbol || macros.contains(&base) || macros.contains(&symbol) {
            continue;
        }
        let eb = esc(&base);
        let es = esc(&symbol);
        if re(&format!(r"\bextern\s+char\s+{es}\s*\[\s*\]\s*;")).search(&blank_ctx, 0).is_none() {
            continue;
        }
        let decl_re = re_m(&format!(r"^[ \t]*u8\s*\*\s*(?P<base>{eb})\s*;[ \t]*$"));
        let declarations = decl_re.find_all(body);
        if declarations.len() != 1 {
            continue;
        }
        let decl_at = part.opening + 1 + gspan(&declarations[0], &decl_re, "base").unwrap().0;
        if pairs.iter().any(|&(a, b)| part.opening < a && a < decl_at && decl_at < b) {
            continue;
        }
        let signatures = sig_re.find_all(&clean[..part.opening]);
        let Some(last_sig) = signatures.last() else { continue };
        let signature = last_sig[0].unwrap();
        let shadow_re = re(&format!(
            r"\b(?:(?:const|volatile|static|struct|unsigned|signed|long|short)\s+)*{IDENT}\s*(?:\*\s*|\s+)(?P<name>{eb}|{es})\s*(?:[;=,\[)]|$)"
        ));
        if shadow_re
            .find_all(&clean[signature..part.end])
            .iter()
            .any(|sm| signature + gspan(sm, &shadow_re, "name").unwrap().0 != decl_at)
        {
            continue;
        }
        let multi = re(&format!(r"\b{IDENT}\s+[^;{{}}()]*,\s*\**\s*(?:{eb}|{es})\s*(?:[;=,\[])"));
        if multi.search(&clean[signature..part.end], 0).is_some()
            || re(&format!(r"\b(?:{eb}|{es})\b")).search(&directives, 0).is_some()
        {
            continue;
        }
        if re(&format!(r"(?<!&)\&(?!&)\s*\(*\s*{eb}\b")).search(body, 0).is_some() {
            continue;
        }
        let writes = re(&format!(
            r"(?<![\w.>]){eb}\s*\)*\s*(?:\+\+|--|(?:<<|>>|[+\-*/%&|^])?=(?!=))|(?:\+\+|--)\s*\(*\s*\b{eb}\b"
        ))
        .find_all(body);
        let assign_re = re_m(&format!(r"^[ \t]*{eb}\s*=\s*{es}\s*;\s*\n[ \t]*(?P<label>{IDENT})\s*:\s*\{{"));
        let assignment = assign_re.find_all(body);
        if writes.len() != 1 || assignment.len() != 1 {
            continue;
        }
        let a = &assignment[0];
        let (a_start, a_end) = (a[0].unwrap(), a[1].unwrap());
        let w_start = writes[0][0].unwrap();
        if !(a_start <= w_start && w_start < a_end) {
            continue;
        }
        let opening = part.opening + 1 + a_end - 1;
        let Some(end) = close(clean, opening, '{', '}').filter(|&e| e != 0) else { continue };
        let label = gn(body, a, &assign_re, "label");
        let el = esc(&label);
        if inner_label_re.search(&clean[opening + 1..end - 1], 0).is_some() {
            continue;
        }
        let (ms, me) = (m[0].unwrap(), m[1].unwrap());
        if !(opening < ms && me < end) {
            continue;
        }
        let jumps = re(&format!(r"\bgoto\s+{el}\s*;")).find_all(body);
        if jumps.len() != 1
            || part.opening + 1 + jumps[0][0].unwrap() < end
            || re(&format!(r"\b{el}\s*:(?!:)")).find_all(body).len() != 1
            || re(&format!(r"&&\s*{el}\b")).search(body, 0).is_some()
        {
            continue;
        }
        result.push((FAMILY.to_string(), edit(source, &[(ss, se, base), (bs, be, symbol)])));
        if result.len() >= LIMIT {
            return Some(result);
        }
    }
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "nested_byte_base_swap.variants" => {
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
