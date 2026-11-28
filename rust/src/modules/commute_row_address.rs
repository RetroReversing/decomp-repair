//! commute_row_address.py: commute a bounded row offset (or scoped slot base) with a 32-bit MIPS table address.
//! Returns `None`/`"ni"` when Python raises (`AttributeError` on non-string flag, `TypeError` on `source`/`header=None`,
//! `ValueError` on >4300-digit decimal stride, or `brace_pairs` outer `None`).
use super::arm_block_support::brace_pairs;
use super::csource::{blank, splitlines};
use super::integer_abi::scalar;
use super::integer_repair_support::{edit, view, View, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, rstrip, slice};
use super::{cs, escape};
use crate::scan::py_isspace;
use std::collections::BTreeSet;

type Text = Vec<char>;
const FAMILY: &str = "commute_row_address";
const SLOT_FAMILY: &str = "commute_scoped_slot_address";
const PAIRED_FAMILY: &str = "commute_weighted_slot_address";
const LIMIT: usize = 6;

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

fn unconditional_extern(clean: &[char], name: &[char], byte_type: &str) -> bool {
    let name_esc: String = escape(name).iter().collect();
    let pat = re(&format!(r"^\s*extern\s+{byte_type}\s+{name_esc}\s*\[\s*\]\s*;\s*$"));
    let dir_re = re(r"^\s*#\s*(if|ifdef|ifndef|endif)\b");
    let endif_cs = cs("endif");
    let mut depth: i64 = 0;
    for line in splitlines(clean) {
        if let Some(d) = dir_re.match_at(line, 0) {
            if group(line, &d, 1) == endif_cs.as_slice() {
                depth -= 1;
            } else {
                depth += 1;
            }
            if depth < 0 {
                return false;
            }
        } else if depth == 0 && pat.match_at(line, 0).is_some() {
            return true;
        }
    }
    false
}

fn scoped_slots(source: &[char], part: &View, pairs: &[(usize, usize)]) -> Vec<(Text, Text)> {
    let clean = &part.clean;
    let body = part.body();
    let indices_re = re_m(&format!(
        r"^[ \t]*__typeof__\s*\(\s*\*\s*(?P<input>{IDENT})\s*\+\s*0\s*\)\s+(?P<index>{IDENT})\s*;"
    ));
    let mut sorted_pairs = pairs.to_vec();
    sorted_pairs.sort_by_key(|&(a, b)| b - a);
    let mut out = vec![];
    for decl in indices_re.find_all(slice(clean, part.opening + 1, part.end)) {
        let table = group(slice(clean, part.opening + 1, part.end), &decl, 1);
        let index = group(slice(clean, part.opening + 1, part.end), &decl, 2);
        let pos = part.opening + 1 + decl[4].unwrap();
        if pairs.iter().any(|&(a, b)| part.opening < a && a < pos && pos < b) {
            continue;
        }
        let table_esc: String = escape(table).iter().collect();
        let index_esc: String = escape(index).iter().collect();
        if !unconditional_extern(clean, table, r"unsigned\s+char")
            || re(&format!(r"\b{table_esc}\b")).find_all(&clean[..part.opening]).len() != 1
        {
            continue;
        }
        if re(&format!(r"\b{index_esc}\b")).find_all(body).len() != 3 {
            continue;
        }
        if re(&format!(r"\b{index_esc}\s*=\s*\*\s*\(\s*{table_esc}\s*\+[^;]*\)\s*;"))
            .search(body, 0)
            .is_none()
        {
            continue;
        }
        let t_shadow = format!(r"\b{IDENT}(?:\s+\**\s*|\s*\*+\s*){table_esc}\s*(?=[;=,\[])");
        let t_typeof = format!(r"\b(?:__typeof__|typeof)\s*\([^;{{}}]*\)\s*\**\s*{table_esc}\s*(?=[;=,\[])");
        if re(&t_shadow).search(body, 0).is_some() || re(&t_typeof).search(body, 0).is_some() {
            continue;
        }
        let assign_re = re(&format!(
            r"(?P<row>{IDENT})\s*=\s*(?P<base>{IDENT})\s*\+\s*\(\s*{index_esc}\s*\*\s*4\s*\)\s*;"
        ));
        let index_s: String = index.iter().collect();
        for hit in finditer(&assign_re, clean, part.opening + 1, part.end) {
            let row = group(clean, &hit, 1);
            let base = group(clean, &hit, 2);
            if row == base || row == index || row == table || base == index || base == table {
                continue;
            }
            let row_esc: String = escape(row).iter().collect();
            let base_esc: String = escape(base).iter().collect();
            let rows = re_m(&format!(r"^[ \t]*s32\s*\*\s*(?P<name>{row_esc})\s*;")).find_all(body);
            if rows.len() != 1 {
                continue;
            }
            let row_pos = part.opening + 1 + rows[0][2].unwrap();
            let row_shadow = format!(r"\b{IDENT}(?:\s+\**\s*|\s*\*+\s*){row_esc}\s*(?=[;=,\[])");
            let row_typeof = format!(r"\b(?:__typeof__|typeof)\s*\([^;{{}}]*\)\s*\**\s*{row_esc}\s*(?=[;=,\[])");
            if pairs.iter().any(|&(a, b)| part.opening < a && a < row_pos && row_pos < b)
                || re(&row_shadow).find_all(body).len() != 1
                || re(&row_typeof).search(body, 0).is_some()
            {
                continue;
            }
            let hit_start = hit[0].unwrap();
            let hit_end = hit[1].unwrap();
            let row_s: String = row.iter().collect();
            let base_s: String = base.iter().collect();
            for &(a, b) in &sorted_pairs {
                if !(a < hit_start && hit_end <= b) {
                    continue;
                }
                let block = &clean[a + 1..b];
                let base_decl_re = re(&format!(
                    r"__typeof__\s*\(\s*(?P<array>{IDENT})\s*\+\s*0\s*\)\s+{base_esc}\s*;"
                ));
                let Some(base_decl) = base_decl_re.search(block, 0) else { continue };
                if a + 1 + base_decl[0].unwrap() >= hit_start {
                    continue;
                }
                let array = group(block, &base_decl, 1);
                let array_esc: String = escape(array).iter().collect();
                let array_shadow = format!(r"\b{IDENT}(?:\s+\**\s*|\s*\*+\s*){array_esc}\s*(?=[;=,\[])");
                let array_typeof = format!(r"\b(?:__typeof__|typeof)\s*\([^;{{}}]*\)\s*\**\s*{array_esc}\s*(?=[;=,\[])");
                if re(&array_shadow).search(body, 0).is_some()
                    || re(&array_typeof).search(body, 0).is_some()
                    || re(&format!(r"\b{base_esc}\b")).find_all(block).len() != 3
                    || re(&format!(r"\b{base_esc}\s*=\s*{array_esc}\s*;")).search(block, 0).is_none()
                    || !unconditional_extern(clean, array, r"(?:(?:unsigned|signed)\s+)?char")
                    || re(&format!(r"\b{array_esc}\b")).find_all(&clean[..part.opening]).len() != 1
                {
                    break;
                }
                let replacement = cs(&format!("{row_s} = (s32 *)(({index_s} * 4) + (u32){base_s});"));
                out.push((
                    cs(SLOT_FAMILY),
                    edit(source, &[(hit_start, hit_end, replacement.clone())]),
                ));
                let scope_re = re(&format!(
                    r"do\s*\{{\s*{base_esc}\s*=\s*{array_esc}\s*;\s*\}}\s*while\s*\(\s*0\s*\)\s*;"
                ));
                let scopes = scope_re.find_all(block);
                if scopes.len() == 1 && out.len() < LIMIT {
                    let start = a + 1 + scopes[0][0].unwrap();
                    let end = a + 1 + scopes[0][1].unwrap();
                    let array_s: String = array.iter().collect();
                    let weighted = cs(&format!("do {{ do {{ {base_s} = {array_s}; }} while (0); }} while (0);"));
                    out.push((
                        cs(PAIRED_FAMILY),
                        edit(source, &[(start, end, weighted), (hit_start, hit_end, replacement)]),
                    ));
                }
                if out.len() >= LIMIT {
                    return out;
                }
                break;
            }
        }
    }
    out
}

pub fn variants(source: &[char], name: &[char], header: &[char], flags: &[Text]) -> Option<Vec<(Text, Text)>> {
    variants_inner(source, Some(name), header, flags)
}

fn variants_inner(
    source: &[char],
    name: Option<&[char]>,
    header: &[char],
    flags: &[Text],
) -> Option<Vec<(Text, Text)>> {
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
    if scalar(&cs("u8"), &context, Some(&mips), &[]) != Some((8, false))
        || scalar(&cs("u32"), &context, Some(&mips), &[]) != Some((32, false))
        || scalar(&cs("s32"), &context, Some(&mips), &[]) != Some((32, true))
    {
        return Some(vec![]);
    }
    let name = name?;
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let clean = &part.clean;
    let body = part.body();
    if re(r"\b(?:volatile|_Atomic)\b").search(body, 0).is_some() {
        return Some(vec![]);
    }
    let name_esc: String = escape(name).iter().collect();
    let signatures = re(&format!(r"\b{name_esc}\s*\(")).find_all(&clean[..part.opening]);
    let Some(last_sig) = signatures.last() else { return Some(vec![]) };
    let signature = &clean[last_sig[0].unwrap()..part.opening];
    if re(&format!(r"\b{IDENT}(?:\s+\**\s*|\s*\*+\s*)(?:u8|u32|s32)\s*(?=[,)\[])"))
        .search(signature, 0)
        .is_some()
    {
        return Some(vec![]);
    }
    let macros: BTreeSet<Text> = re_m(&format!(r"^\s*#\s*define\s+({IDENT})\b"))
        .find_all(&context)
        .into_iter()
        .map(|m| group(&context, &m, 1).to_vec())
        .collect();
    if re(r"\btypedef\b").search(body, 0).is_some()
        || re(IDENT).find_all(body).into_iter().any(|m| macros.contains(group(body, &m, 0)))
        || macros.contains(&cs("u8"))
        || macros.contains(&cs("u32"))
        || macros.contains(&cs("s32"))
        || re(&format!(r"\b{IDENT}(?:\s+\**\s*|\s*\*+\s*)(?:u8|u32|s32)\s*(?=[;=,\[])"))
            .search(body, 0)
            .is_some()
        || re(r"\b(?:__typeof__|typeof)\s*\([^;{}]*\)\s*\**\s*(?:u8|u32|s32)\s*(?=[;=,\[])")
            .search(body, 0)
            .is_some()
    {
        return Some(vec![]);
    }
    let Some(pairs) = brace_pairs(clean, part.opening as isize, part.end as isize)? else {
        return Some(vec![]);
    };
    let pattern = re_m(&format!(
        r"^[ \t]*(?P<offset>{IDENT})\s*=\s*(?P<index>{IDENT})\s*\*\s*(?P<stride>0[xX][0-9A-Fa-f]+|[0-9]+)\s*;\s*\n[ \t]*(?P<statement>(?P<row>{IDENT})\s*=\s*(?P<base>{IDENT})\s*\+\s*(?P=offset)\s*;)"
    ));
    let max_stride = (0x7fff_ffffu64) / 255;
    let mut out = vec![];
    for hit in finditer(&pattern, clean, part.opening + 1, part.end) {
        let offset = group(clean, &hit, 1);
        let index = group(clean, &hit, 2);
        let literal = group(clean, &hit, 3);
        let row = group(clean, &hit, 5);
        let base = group(clean, &hit, 6);
        let is_hex = literal.len() >= 2 && literal[0] == '0' && (literal[1] == 'x' || literal[1] == 'X');
        if literal.len() > 1 && literal[0] == '0' && !is_hex {
            continue;
        }
        if offset == index || offset == row || offset == base || index == row || index == base || row == base {
            continue;
        }
        let stride_ok = if is_hex {
            let trimmed: Vec<char> = literal[2..].iter().copied().skip_while(|&c| c == '0').collect();
            if trimmed.len() > 8 {
                false
            } else if trimmed.is_empty() {
                true
            } else {
                let s_val: String = trimmed.into_iter().collect();
                u64::from_str_radix(&s_val, 16).is_ok_and(|v| v <= max_stride)
            }
        } else {
            if literal.len() > 4300 {
                return None;
            }
            if literal.len() > 10 {
                false
            } else {
                let s_val: String = literal.iter().collect();
                s_val.parse::<u64>().is_ok_and(|v| v <= max_stride)
            }
        };
        if !stride_ok {
            continue;
        }
        let before = rstrip(slice(clean, part.opening + 1, hit[0].unwrap()));
        if before.last().is_some_and(|&c| !";{}".contains(c)) {
            continue;
        }
        let index_esc: String = escape(index).iter().collect();
        let index_type = if re_m(&format!(r"^[ \t]*u8\s+{index_esc}\s*;")).search(body, 0).is_some() {
            "u8"
        } else {
            "u32"
        };
        let specs = [(offset, "s32", ""), (index, index_type, ""), (row, "u8", r"\*"), (base, "u8", r"\*")];
        let mut ok = true;
        for (var, typ, star) in specs {
            let v_esc: String = escape(var).iter().collect();
            let decls = re_m(&format!(r"^[ \t]*{typ}\s*{star}\s*(?P<name>{v_esc})\s*;")).find_all(body);
            if decls.len() != 1 {
                ok = false;
                break;
            }
            let position = part.opening + 1 + decls[0][2].unwrap();
            let shadow = format!(r"\b{IDENT}(?:\s+\**\s*|\s*\*+\s*){v_esc}\s*(?=[;=,\[])");
            let typeof_shadow = format!(r"\b(?:__typeof__|typeof)\s*\([^;{{}}]*\)\s*\**\s*{v_esc}\s*(?=[;=,\[])");
            if pairs.iter().any(|&(a, b)| part.opening < a && a < position && position < b)
                || re(&shadow).find_all(body).len() != 1
                || re(&typeof_shadow).search(body, 0).is_some()
            {
                ok = false;
                break;
            }
        }
        if !ok {
            continue;
        }
        let row_s: String = row.iter().collect();
        let offset_s: String = offset.iter().collect();
        let base_s: String = base.iter().collect();
        let replacement = cs(&format!("{row_s} = (u8 *)({offset_s} + (u32){base_s});"));
        out.push((cs(FAMILY), edit(source, &[(hit[8].unwrap(), hit[9].unwrap(), replacement)])));
        if out.len() >= LIMIT {
            break;
        }
    }
    if out.len() < LIMIT {
        let slots = scoped_slots(source, &part, &pairs);
        let take_n = LIMIT - out.len();
        out.extend(slots.into_iter().take(take_n));
    }
    Some(out)
}

fn is_ffi(a: &[&str]) -> bool {
    a.iter().any(|s| s.starts_with("u:") || s.contains("[u:") || s.contains(",u:"))
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "commute_row_address.variants" => {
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
