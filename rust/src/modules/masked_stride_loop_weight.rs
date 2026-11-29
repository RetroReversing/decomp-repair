//! masked_stride_loop_weight.py: stage a masked stride and weight its real post-call loop reload.
//! `dispatch` answers `ni` for a `None`/non-string `source`, `name`, `header` or a non-list `flags` (Python raises or iterates characters).
use super::arm_block_support::brace_pairs;
use super::byte_slot_index_stage::entry;
use super::csource::blank;
use super::goto_load_weight;
use super::integer_abi;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, slice, span};
use super::{cs, escape};
use std::collections::BTreeSet;

type Text = Vec<char>;
const FAMILY: &str = "masked_stride_loop_weight";
const LIMIT: usize = 32;

fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn esc(t: &[char]) -> String {
    st(&escape(t))
}

/// `variants(source, name, header='', flags=None)`. `None`: Python's `brace_pairs` raises.
pub fn variants(source: &[char], name: &[char], header: &[char], flags: &[Text]) -> Option<Vec<(String, Text)>> {
    let bad = ["-D", "-include", "-imacros", "-Wp,", "-Xpreprocessor", "@"];
    if flags.iter().any(|f| bad.iter().any(|p| f.starts_with(&cs(p)))) {
        return Some(vec![]);
    }
    let mut context = source.to_vec();
    context.push('\n');
    context.extend_from_slice(header);
    if re_m(r"^\s*#\s*(?:include(?:_next)?|import)\b|\b(?:volatile|_Atomic|__LINE__|class|namespace|template|operator)\b|::").search(&context, 0).is_some() {
        return Some(vec![]);
    }
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let clean = &part.clean;
    let body = slice(clean, part.opening + 1, part.end);
    if re_m(r"^\s*#\s*(?:if|ifdef|ifndef|elif|else|endif)\b").search(body, 0).is_some()
        || re(r"\b(?:asm|__asm__|setjmp|longjmp|__builtin_\w*)\b").search(body, 0).is_some()
    {
        return Some(vec![]);
    }
    let mut directives: Text = vec![];
    for (k, m) in re_m(r"^\s*#.*(?:\\\n.*)*").find_all(&context).iter().enumerate() {
        if k > 0 {
            directives.push('\n');
        }
        directives.extend_from_slice(slice(&context, m[0].unwrap(), m[1].unwrap()));
    }
    let macros: BTreeSet<Text> = re_m(&format!(r"^\s*#\s*define\s+({IDENT})\b"))
        .find_all(&directives)
        .iter()
        .map(|m| group(&directives, m, 1).to_vec())
        .collect();
    let local = cs("__repair_stride_mask");
    let in_body = re(IDENT).find_all(body).iter().any(|m| macros.contains(group(body, m, 0)));
    if in_body
        || macros.contains(&cs("int"))
        || macros.contains(name)
        || macros.contains(&local)
        || re(&format!(r"\b{}\b", st(&local))).search(clean, 0).is_some()
    {
        return Some(vec![]);
    }
    if re(&format!(r"\b(?!(?:return|else|case|goto)\b){IDENT}(?:\s+|\s*\*+\s*){IDENT}\s*\([^;{{}}]*\)\s*\{{")).search(body, 0).is_some() {
        return Some(vec![]);
    }
    let signatures = finditer(&re(&format!(r"\b{}\s*\(", esc(name))), clean, 0, part.opening);
    let pairs = brace_pairs(clean, part.opening as isize, part.end as isize)?;
    let (Some(last), Some(pairs)) = (signatures.last(), pairs) else { return Some(vec![]) };
    let signature = last[0].unwrap();
    let head = slice(clean, signature, part.opening);
    let mut params: Vec<(Text, Text)> = vec![];
    for m in finditer(&re(&format!(r"\b(s32|int)\s+({IDENT})(?=\s*[,)]\s*)")), head, 0, head.len()) {
        let (kind, var) = (group(head, &m, 1).to_vec(), group(head, &m, 2).to_vec());
        match params.iter_mut().find(|(v, _)| *v == var) {
            Some(slot) => slot.1 = kind,
            None => params.push((var, kind)),
        }
    }
    let pattern = re_m(&format!(
        r"^[ \t]*(?P<stmt>(?P<stride>{IDENT})\s*=\s*\(\s*(?P<arg>{IDENT})\s*&\s*0[xX][fF]{{4}}\s*\)\s*\*\s*(?:0[xX]64|100)\s*;)"
    ));
    let context_blank = blank(&context);
    let mut result: Vec<(String, Text)> = vec![];
    for hit in finditer(&pattern, clean, part.opening + 1, part.end) {
        let (stmt_s, stmt_e) = span(&hit, 1);
        let (stride, arg) = (group(clean, &hit, 2), group(clean, &hit, 3));
        let Some(kind) = params.iter().find(|(v, _)| v == arg).map(|(_, k)| k) else { continue };
        if arg == stride
            || !entry(clean, part.opening + 1, stmt_s)
            || integer_abi::scalar(kind, &context_blank, Some(&cs("mips")), &[]) != Some((32, true))
        {
            continue;
        }
        let (ea, es) = (esc(arg), esc(stride));
        if re(&format!(
            r"(?<![\w.>]){ea}\s*\)*\s*(?:\+\+|--|(?:<<|>>|[+\-*/%&|^])?=(?!=))|(?:\+\+|--)\s*\(*\s*\b{ea}\b|(?<!&)\&(?!&)\s*\(*\s*{ea}\b"
        ))
        .search(body, 0)
        .is_some()
        {
            continue;
        }
        let declarations = finditer(&re_m(&format!(r"^[ \t]*s32\s+(?P<name>{es})\s*;")), body, 0, body.len());
        if declarations.len() != 1 || integer_abi::scalar(&cs("s32"), &context_blank, Some(&cs("mips")), &[]) != Some((32, true)) {
            continue;
        }
        let decl_pos = part.opening + 1 + span(&declarations[0], 1).0;
        if pairs.iter().any(|&(a, b)| part.opening < a && a < decl_pos && decl_pos < b) {
            continue;
        }
        let shadow = format!(
            r"\b(?:(?:const|volatile|static|struct|unsigned|signed|long|short)\s+)*{IDENT}\s*(?:\*\s*|\s+)(?P<name>{es}|{ea})\s*(?:[;=,\[)]|$)"
        );
        let region = slice(clean, signature, part.end);
        let shadows = finditer(&re(&shadow), region, 0, region.len());
        if shadows.len() != 2 || !shadows.iter().any(|m| signature + span(m, 1).0 == decl_pos) {
            continue;
        }
        let multi = format!(r"\b{IDENT}\s+[^;{{}}()]*,\s*\**\s*(?:{es}|{ea})\s*(?:[;=,\[])");
        if re(&multi).search(region, 0).is_some() {
            continue;
        }
        let decl_at = match clean[part.opening.min(clean.len())..].iter().position(|&c| c == '\n') {
            Some(p) => part.opening + p + 1,
            None => continue,
        };
        let lead = slice(source, hit[0].unwrap(), stmt_s);
        let indent: Text = lead.iter().copied().take_while(|&c| c == ' ' || c == '\t').collect();
        let original = slice(source, stmt_s, stmt_e);
        let masked = re(&format!(r"\(\s*{ea}\s*&\s*0[xX][fF]{{4}}\s*\)")).search(original, 0);
        let mut replacement = original.to_vec();
        if let Some(m) = masked {
            replacement.splice(m[0].unwrap()..m[1].unwrap(), local.iter().copied());
        }
        let mut stmt_text = local.clone();
        stmt_text.extend(cs(" = "));
        stmt_text.extend_from_slice(arg);
        stmt_text.extend(cs(" & 0xFFFF;\n"));
        stmt_text.extend(indent);
        stmt_text.extend(replacement);
        let mut decl_text = cs("    int ");
        decl_text.extend_from_slice(&local);
        decl_text.extend(cs(";\n"));
        let staged = edit(source, &[(decl_at, decl_at, decl_text), (stmt_s, stmt_e, stmt_text)]);
        result.push((FAMILY.to_string(), staged.clone()));
        if result.len() >= LIMIT {
            return Some(result);
        }
        let reload = re(&format!(r"do\s*\{{\s*do\s*\{{[^;{{}}]*=\s*\*\s*\(\s*{IDENT}\s*\+\s*{es}\s*\)"));
        for (_, child) in goto_load_weight::variants(&staged, name, header, flags) {
            if reload.search(&child, 0).is_some() {
                result.push((FAMILY.to_string(), child));
                if result.len() >= LIMIT {
                    return Some(result);
                }
            }
        }
    }
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    use super::wave13a_args::{is_ffi, str_arg, str_list};
    match name {
        "masked_stride_loop_weight.variants" => {
            let ffi = is_ffi(a);
            if a.len() < 2 {
                return Some("ni".into());
            }
            let (Some(source), Some(fname)) = (str_arg(a[0], ffi), str_arg(a[1], ffi)) else { return Some("ni".into()) };
            let header = match a.get(2) {
                None => vec![],
                Some(h) => match str_arg(h, ffi) {
                    Some(h) => h,
                    None => return Some("ni".into()),
                },
            };
            let Some(flags) = str_list(a.get(3).copied(), ffi) else { return Some("ni".into()) };
            Some(match variants(&source, &fname, &header, &flags) {
                None => "ni".into(),
                Some(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
            })
        }
        _ => None,
    }
}
