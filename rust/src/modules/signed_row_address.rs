//! signed_row_address.py: commute a bounded signed row offset with its 32-bit MIPS address.
//! Returns `None`/`"ni"` when Python raises (`AttributeError` on non-string flag, `TypeError` on `header=None`,
//! `ValueError` on >4300-digit width `w`, or `brace_pairs` outer `None`).
use super::arm_block_support::brace_pairs;
use super::csource::blank;
use super::integer_abi::scalar;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, rstrip, slice};
use super::{cs, escape};
use crate::scan::py_isspace;
use std::collections::BTreeSet;

type Text = Vec<char>;
const FAMILY: &str = "commute_signed_row_address";
const LIMIT: usize = 4;

fn split_ws(t: &[char]) -> Vec<Text> {
    let mut out = vec![];
    let mut cur = vec![];
    for &c in t {
        if py_isspace(c) {
            if !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
        } else {
            cur.push(c);
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

fn bad_flag(f: &[char]) -> bool {
    let bad_prefixes = ["-D", "-include", "-imacros", "-Wp,", "-Xpreprocessor", "@", "-mgp64"];
    if bad_prefixes.iter().any(|p| {
        let pc = cs(p);
        f.len() >= pc.len() && f[..pc.len()] == pc[..]
    }) {
        return true;
    }
    let mabi = cs("-mabi");
    f.len() >= mabi.len() && f[..mabi.len()] == mabi[..] && *f != cs("-mabi=32") && *f != cs("-mabi=o32")
}

pub fn variants(source: &[char], name: &[char], header: &[char], flags: &[Text]) -> Option<Vec<(Text, Text)>> {
    variants_inner(source, Some(name), header, flags)
}

fn variants_inner(source: &[char], name: Option<&[char]>, header: &[char], flags: &[Text]) -> Option<Vec<(Text, Text)>> {
    if !flags.iter().any(|f| *f == cs("-mgp32")) || flags.iter().any(|f| bad_flag(f)) {
        return Some(vec![]);
    }
    let mut combined = Vec::with_capacity(source.len() + 1 + header.len());
    combined.extend_from_slice(source);
    combined.push('\n');
    combined.extend_from_slice(header);
    let context = blank(&combined);
    if re_m(r"^\s*#\s*(?:include(?:_next)?|import)\b|\b(?:asm|__asm__|setjmp|longjmp|__LINE__|__COUNTER__|__builtin_\w*|class|namespace|template|operator)\b|::")
        .search(&context, 0)
        .is_some()
    {
        return Some(vec![]);
    }
    let mips = cs("mips");
    if scalar(&cs("s8"), &context, Some(&mips), &[]) != Some((8, true))
        || scalar(&cs("u16"), &context, Some(&mips), &[]) != Some((16, false))
        || scalar(&cs("u32"), &context, Some(&mips), &[]) != Some((32, false))
    {
        return Some(vec![]);
    }
    let name = name?;
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let clean = &part.clean;
    let body = part.body();
    if re(r"\b(?:volatile|_Atomic|typedef)\b|\bgoto\s*\*").search(body, 0).is_some() {
        return Some(vec![]);
    }
    let Some(pairs) = brace_pairs(clean, part.opening as isize, part.end as isize)? else {
        return Some(vec![]);
    };
    let macros: BTreeSet<Text> = re_m(&format!(r"^\s*#\s*define\s+({IDENT})\b"))
        .find_all(&context)
        .into_iter()
        .map(|m| group(&context, &m, 1).to_vec())
        .collect();
    let type_shadow = format!(r"\b{IDENT}(?:\s+\**\s*|\s*\*+\s*)(?:s8|u16|u32)\s*(?=[;=,\[])");
    let type_typeof = r"\b(?:__typeof__|typeof)\s*\([^;{}]*\)\s*\**\s*(?:s8|u16|u32)\s*(?=[;=,\[])";
    if macros.contains(&cs("s8"))
        || macros.contains(&cs("u16"))
        || macros.contains(&cs("u32"))
        || re(&type_shadow).search(body, 0).is_some()
        || re(type_typeof).search(body, 0).is_some()
    {
        return Some(vec![]);
    }

    let pattern = re_m(&format!(r"^[ \t]*(({IDENT})\s*=\s*({IDENT})\s*\[\s*({IDENT})\s*\]\s*;)"));
    let mut result = vec![];
    for hit in finditer(&pattern, clean, part.opening + 1, part.end) {
        let dst = group(clean, &hit, 2);
        let row = group(clean, &hit, 3);
        let idx = group(clean, &hit, 4);
        if dst == row || dst == idx || row == idx || macros.contains(dst) || macros.contains(row) || macros.contains(idx) {
            continue;
        }
        let stmt_start = hit[2].unwrap();
        let stmt_end = hit[3].unwrap();
        let before = rstrip(slice(clean, part.opening + 1, stmt_start));
        if let Some(&last) = before.last() {
            if !";{}".contains(last) {
                continue;
            }
        }

        let dst_esc: String = escape(dst).iter().collect();
        let row_esc: String = escape(row).iter().collect();
        let idx_esc: String = escape(idx).iter().collect();
        let specs = [
            (dst, dst_esc.as_str(), format!(r"^[ \t]*u16\s*\*\s*({dst_esc})\s*;"), 1usize),
            (row, row_esc.as_str(), format!(r"^[ \t]*u16\s*\(\s*\*\s*({row_esc})\s*\)\s*\[\s*([1-9][0-9]*)\s*\]\s*;"), 0usize),
            (idx, idx_esc.as_str(), format!(r"^[ \t]*s8\s+({idx_esc})\s*;"), 1usize),
        ];

        let mut ok = true;
        let mut w_slice: &[char] = &[];
        for (k, &(_, var_esc, ref pat, expected)) in specs.iter().enumerate() {
            let found = re_m(pat).find_all(body);
            if found.len() != 1 {
                ok = false;
                break;
            }
            let pos = part.opening + 1 + found[0][2].unwrap();
            let shadow = format!(r"\b{IDENT}(?:\s+\**\s*|\s*\*+\s*){var_esc}\s*(?=[;=,\[])");
            let typeof_shadow = format!(r"\b(?:__typeof__|typeof)\s*\([^;{{}}]*\)\s*\**\s*{var_esc}\s*(?=[;=,\[])");
            let multi = format!(r"\b{IDENT}\s+[^;{{}}()]*,\s*\**\s*{var_esc}\s*(?:[;=,\[])");
            if re(&multi).search(body, 0).is_some()
                || pairs.iter().any(|&(a, b)| part.opening < a && a < pos && pos < b)
                || re(&shadow).find_all(body).len() != expected
                || re(&typeof_shadow).search(body, 0).is_some()
            {
                ok = false;
                break;
            }
            if k == 1 {
                w_slice = group(body, &found[0], 2);
            }
        }
        if !ok {
            continue;
        }
        if w_slice.len() > 4300 {
            return None;
        }
        if w_slice.len() > 8 {
            continue;
        }
        let w_val: u64 = w_slice.iter().collect::<String>().parse().ok()?;
        let stride = w_val * 2;
        if stride > (0x7fff_ffffu64 / 128) {
            continue;
        }
        let dst_s: String = dst.iter().collect();
        let row_s: String = row.iter().collect();
        let idx_s: String = idx.iter().collect();
        let replacement = cs(&format!("{dst_s} = (u16 *)(({idx_s} * {stride}) + (u32){row_s});"));
        result.push((cs(FAMILY), edit(source, &[(stmt_start, stmt_end, replacement)])));
        if result.len() >= LIMIT {
            break;
        }
    }
    Some(result)
}

fn is_ffi(a: &[&str]) -> bool {
    a.iter().any(|s| s.starts_with("u:") || s.contains("[u:") || s.contains(",u:"))
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "signed_row_address.variants" => {
            let ffi = is_ffi(a);
            let mgp32 = cs("-mgp32");
            let flags: Vec<Text> = if a.len() <= 3 || a[3] == "none" || (ffi && a[3] == "0") {
                return Some("[]".into());
            } else if a[3].starts_with('[') {
                let raw_items: Vec<Option<Text>> = items(a[3])
                    .into_iter()
                    .map(|item| {
                        if item == "none" || item.starts_with('[') || (ffi && !item.starts_with("u:")) {
                            None
                        } else {
                            Some(text(item))
                        }
                    })
                    .collect();
                if !raw_items.iter().any(|x| x.as_ref() == Some(&mgp32)) {
                    return Some("[]".into());
                }
                let mut out = Vec::with_capacity(raw_items.len());
                for item in raw_items {
                    let Some(t) = item else { return Some("ni".into()) };
                    if bad_flag(&t) {
                        return Some("[]".into());
                    }
                    out.push(t);
                }
                out
            } else if ffi && !a[3].starts_with("u:") {
                return Some("ni".into());
            } else {
                split_ws(&text(a[3]))
            };
            if !flags.iter().any(|f| *f == mgp32) || flags.iter().any(|f| bad_flag(f)) {
                return Some("[]".into());
            }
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
