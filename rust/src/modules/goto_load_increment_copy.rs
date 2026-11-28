//! goto_load_increment_copy.py: compute a shared increment through its destination across a pointer copy.
//! Returns `None`/`"ni"` when Python raises (`AttributeError` on non-string flag, `TypeError` on `header=None`,
//! or `brace_pairs` outer `None`).
use super::arm_block_support::brace_pairs;
use super::csource::blank;
use super::integer_abi::scalar;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, rstrip, slice};
use super::{cs, escape};
use std::collections::BTreeSet;

type Text = Vec<char>;
const FAMILY: &str = "goto_load_increment_copy";
const LIMIT: usize = 6;

fn bad_flag(flag: &[char]) -> bool {
    ["-D", "-include", "-imacros", "-Wp,", "-Xpreprocessor", "@"]
        .iter()
        .any(|p| {
            let pc = cs(p);
            flag.len() >= pc.len() && flag[..pc.len()] == pc[..]
        })
}

pub fn variants(source: &[char], name: &[char], header: &[char], flags: &[Text]) -> Option<Vec<(Text, Text)>> {
    variants_inner(source, Some(name), header, flags)
}

fn variants_inner(source: &[char], name: Option<&[char]>, header: &[char], flags: &[Text]) -> Option<Vec<(Text, Text)>> {
    if flags.iter().any(|f| bad_flag(f)) {
        return Some(vec![]);
    }
    let mut combined = Vec::with_capacity(source.len() + 1 + header.len());
    combined.extend_from_slice(source);
    combined.push('\n');
    combined.extend_from_slice(header);
    let context = blank(&combined);
    if re_m(r"^\s*#\s*(?:include(?:_next)?|import)\b|\b(?:volatile|_Atomic|asm|__asm__|setjmp|longjmp|__LINE__|__COUNTER__|__builtin_\w*|class|namespace|template|operator)\b|::")
        .search(&context, 0)
        .is_some()
    {
        return Some(vec![]);
    }
    let name = name?;
    let Some(part) = view(source, name) else { return Some(vec![]) };
    if scalar(&cs("s32"), &context, Some(&cs("mips")), &[]) != Some((32, true)) {
        return Some(vec![]);
    }
    let clean = &part.clean;
    let body = part.body();
    let macros: BTreeSet<Text> = re_m(&format!(r"^\s*#\s*define\s+({IDENT})\b"))
        .find_all(&context)
        .into_iter()
        .map(|m| group(&context, &m, 1).to_vec())
        .collect();
    if re(IDENT).find_all(body).iter().any(|m| macros.contains(group(body, m, 0)))
        || re(&format!(r"&&\s*{IDENT}\b")).search(body, 0).is_some()
    {
        return Some(vec![]);
    }
    let Some(pairs) = brace_pairs(clean, part.opening as isize, part.end as isize)? else {
        return Some(vec![]);
    };
    let pattern = re_m(&format!(
        r"^[ \t]*(?P<statement>(?P<tmp>{IDENT})\s*=\s*\*\s*(?P<src>{IDENT})\s*\+\s*1\s*;\s*\n[ \t]*(?P<ptr>{IDENT})\s*=\s*(?P=src)\s*;\s*\n[ \t]*(?P<value>{IDENT})\s*=\s*(?P=tmp)\s*;\s*\n[ \t]*goto\s+(?P<label>{IDENT})\s*;)"
    ));
    let body_all = slice(clean, part.opening + 1, part.end);
    let mut out = vec![];
    for hit in finditer(&pattern, clean, part.opening + 1, part.end) {
        let stmt_start = hit[2].unwrap();
        let stmt_end = hit[3].unwrap();
        let tmp = group(clean, &hit, 2);
        let src = group(clean, &hit, 3);
        let ptr = group(clean, &hit, 4);
        let value = group(clean, &hit, 5);
        let label = group(clean, &hit, 6);
        let names = [tmp, src, ptr, value, label];
        if (0..5).any(|i| ((i + 1)..5).any(|j| names[i] == names[j])) {
            continue;
        }
        let prefix = rstrip(slice(clean, part.opening + 1, stmt_start));
        if let Some(&last) = prefix.last() {
            if !";{}".contains(last) {
                continue;
            }
        }
        let mut tmp_decl_span: Option<(usize, usize)> = None;
        let mut ok = true;
        for (k, (var, star)) in [(tmp, ""), (value, ""), (src, r"\*"), (ptr, r"\*")].iter().enumerate() {
            let v_esc: String = escape(var).iter().collect();
            let decls = re_m(&format!(r"^[ \t]*s32\s*{star}\s*({v_esc})\s*;[ \t]*(?:\n|$)")).find_all(body_all);
            if decls.len() != 1 {
                ok = false;
                break;
            }
            let decl = &decls[0];
            let position = part.opening + 1 + decl[2].unwrap();
            if pairs.iter().any(|&(a, b)| part.opening < a && a < position && position < b) {
                ok = false;
                break;
            }
            let shadow = format!(r"\b{IDENT}(?:\s+\**\s*|\s*\*+\s*){v_esc}\s*(?=[;=,\[])");
            let typeof_shadow = format!(r"\b(?:__typeof__|typeof)\s*\([^;{{}}]*\)\s*\**\s*{v_esc}\s*(?=[;=,\[])");
            let addr_of = format!(r"(?<!&)\&(?!&)\s*\(*\s*{v_esc}\b");
            if re(&shadow).find_all(body).len() != 1
                || re(&typeof_shadow).search(body, 0).is_some()
                || re(&addr_of).search(body, 0).is_some()
            {
                ok = false;
                break;
            }
            if k == 0 {
                tmp_decl_span = Some((decl[0].unwrap(), decl[1].unwrap()));
            }
        }
        if !ok {
            continue;
        }
        let tmp_esc: String = escape(tmp).iter().collect();
        let label_esc: String = escape(label).iter().collect();
        let ptr_esc: String = escape(ptr).iter().collect();
        let val_esc: String = escape(value).iter().collect();
        if re(&format!(r"\b{tmp_esc}\b")).find_all(body).len() != 3 {
            continue;
        }
        if re(&format!(r"\b{label_esc}\s*:(?!:)")).find_all(body).len() != 1 {
            continue;
        }
        if re(&format!(r"\b{label_esc}\s*:(?!:)\s*\*\s*{ptr_esc}\s*=\s*{val_esc}\s*;"))
            .search(body, 0)
            .is_none()
        {
            continue;
        }
        let indent: String = slice(source, hit[0].unwrap(), stmt_start)
            .iter()
            .take_while(|&&c| c == ' ' || c == '\t')
            .collect();
        let tmp_s: String = tmp.iter().collect();
        let src_s: String = src.iter().collect();
        let ptr_s: String = ptr.iter().collect();
        let val_s: String = value.iter().collect();
        let label_s: String = label.iter().collect();
        let replacement = cs(&format!(
            "{val_s} = *{src_s};\n{indent}{ptr_s} = {src_s};\n{indent}{val_s} += 1;\n{indent}goto {label_s};"
        ));
        let (decl_start, decl_end) = tmp_decl_span.unwrap();
        let offset = part.opening + 1;
        out.push((
            cs(FAMILY),
            edit(source, &[(offset + decl_start, offset + decl_end, vec![]), (stmt_start, stmt_end, replacement)]),
        ));
        let staged = cs(&format!(
            "{tmp_s} = *{src_s};\n{indent}{ptr_s} = {src_s};\n{indent}{val_s} = {tmp_s};\n{indent}{val_s} += 1;\n{indent}goto {label_s};"
        ));
        out.push((cs(FAMILY), edit(source, &[(stmt_start, stmt_end, staged)])));
        if out.len() >= LIMIT {
            break;
        }
    }
    Some(out)
}

fn is_ffi(a: &[&str]) -> bool {
    a.iter().any(|s| s.starts_with("u:") || s.contains("[u:") || s.contains(",u:"))
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "goto_load_increment_copy.variants" => {
            let ffi = is_ffi(a);
            let flags: Vec<Text> = if a.len() <= 3 || a[3] == "none" || (ffi && a[3] == "0") {
                vec![]
            } else if a[3].starts_with('[') {
                let mut out = vec![];
                for item in items(a[3]) {
                    if item == "none" || item.starts_with('[') || (ffi && !item.starts_with("u:")) {
                        return Some("ni".into());
                    }
                    let t = text(item);
                    if bad_flag(&t) {
                        return Some("[]".into());
                    }
                    out.push(t);
                }
                out
            } else if ffi && !a[3].starts_with("u:") {
                return Some("ni".into());
            } else {
                let chars = text(a[3]);
                for &c in &chars {
                    if bad_flag(&[c]) {
                        return Some("[]".into());
                    }
                }
                chars.into_iter().map(|c| vec![c]).collect()
            };
            if a.len() < 2 || a[0] == "none" || (ffi && !a[0].starts_with("u:")) {
                return Some("ni".into());
            }
            if a.len() > 2 && (a[2] == "none" || (ffi && !a[2].starts_with("u:"))) {
                return Some("ni".into());
            }
            let header = if a.len() > 2 { text(a[2]) } else { vec![] };
            let fname = if a[1] == "none" || (ffi && !a[1].starts_with("u:")) {
                None
            } else {
                Some(text(a[1]))
            };
            Some(
                variants_inner(&text(a[0]), fname.as_deref(), &header, &flags)
                    .map_or("ni".into(), |v| list(&v, |(f, t)| tuple(&[s(f), s(t)]))),
            )
        }
        _ => None,
    }
}
