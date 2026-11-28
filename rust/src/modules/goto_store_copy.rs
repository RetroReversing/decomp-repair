//! goto_store_copy.py: copy a shared store into one predecessor and jump to the next label.
//!
//! `dispatch` returns `"ni"` when `source`, `name`, or `header` is not a valid wire string, when `flags` is
//! non-string or a list containing non-string items before any forbidden prefix, or when `brace_pairs` returns
//! outer `None`.
use super::arm_block_support::brace_pairs;
use super::csource::blank;
use super::integer_abi::scalar;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, re, re_m, rstrip, slice};
use super::wave10_p_util::{gn, gspan};
use super::wave3_m_util::{find_sub, sub};
use super::{cs, escape, rx};
use crate::pyre::MULTILINE;
use std::collections::{BTreeMap, BTreeSet};

type Text = Vec<char>;
const FAMILY: &str = "goto_store_copy";
const LIMIT: usize = 6;

fn is_valid_wire_str(s: &str) -> bool {
    if super::fmt::s(&[]) == "u:" {
        return s.starts_with("u:");
    }
    if s == "-" || s.starts_with("u:") {
        return true;
    }
    if s == "none" || s.starts_with('[') || s.starts_with('(') {
        return false;
    }
    s.split('.')
        .all(|h| !h.is_empty() && u32::from_str_radix(h, 16).ok().and_then(char::from_u32).is_some())
}

fn has_bad_flags_wire(arg: Option<&str>) -> Option<bool> {
    let Some(raw) = arg else { return Some(false) };
    if raw == "none" {
        return Some(false);
    }
    if raw.starts_with('[') && raw.ends_with(']') {
        let prefixes = [
            cs("-D"),
            cs("-include"),
            cs("-imacros"),
            cs("-Wp,"),
            cs("-Xpreprocessor"),
            cs("@"),
        ];
        for item in super::fmt::items(raw) {
            if !is_valid_wire_str(item) {
                return None;
            }
            let f = super::fmt::text(item);
            if prefixes.iter().any(|p| f.starts_with(p)) {
                return Some(true);
            }
        }
        return Some(false);
    }
    if !is_valid_wire_str(raw) {
        return None;
    }
    Some(super::fmt::text(raw).contains(&'@'))
}

pub fn variants(source: &[char], name: &[char], header: &[char], flags: &[Text]) -> Option<Vec<(String, Text)>> {
    let prefixes = [
        cs("-D"),
        cs("-include"),
        cs("-imacros"),
        cs("-Wp,"),
        cs("-Xpreprocessor"),
        cs("@"),
    ];
    if flags.iter().any(|f| prefixes.iter().any(|p| f.starts_with(p))) {
        return Some(vec![]);
    }
    variants_checked(source, name, header)
}

fn variants_checked(source: &[char], name: &[char], header: &[char]) -> Option<Vec<(String, Text)>> {
    let mut context = Vec::with_capacity(source.len() + 1 + header.len());
    context.extend_from_slice(source);
    context.push('\n');
    context.extend_from_slice(header);

    if re_m(r"^\s*#\s*(?:include(?:_next)?|import)\b|\b(?:volatile|_Atomic)\b")
        .search(&context, 0)
        .is_some()
    {
        return Some(vec![]);
    }

    let Some(part) = view(source, name) else {
        return Some(vec![]);
    };
    let clean = &part.clean;
    let body = slice(clean, part.opening + 1, part.end);
    if re_m(r"^\s*#\s*(?:if|ifdef|ifndef|elif|else|endif)\b").search(body, 0).is_some()
        || re(r"\b(?:asm|__asm__|setjmp|longjmp|__builtin_\w*)\b").search(body, 0).is_some()
    {
        return Some(vec![]);
    }

    let dir_re = re_m(r"^\s*#.*(?:\\\n.*)*");
    let mut directives = Text::new();
    for (idx, m) in dir_re.find_all(&context).iter().enumerate() {
        if idx > 0 {
            directives.push('\n');
        }
        directives.extend_from_slice(&context[m[0].unwrap()..m[1].unwrap()]);
    }
    let def_re = re_m(&format!(r"^\s*#\s*define\s+({IDENT})\b"));
    let macros: BTreeSet<Text> = def_re
        .find_all(&directives)
        .iter()
        .map(|m| directives[m[2].unwrap()..m[3].unwrap()].to_vec())
        .collect();

    if re(IDENT)
        .find_all(body)
        .iter()
        .any(|m| macros.contains(&body[m[0].unwrap()..m[1].unwrap()]))
        || macros.contains(&cs("s32"))
        || macros.contains(name)
    {
        return Some(vec![]);
    }
    if re(&format!(
        r"\b(?!(?:return|else|case|goto)\b){IDENT}(?:\s+|\s*\*+\s*){IDENT}\s*\([^;{{}}]*\)\s*\{{"
    ))
    .search(body, 0)
    .is_some()
    {
        return Some(vec![]);
    }
    if scalar(&cs("s32"), &blank(&context), Some(&cs("mips")), &[]) != Some((32, true)) {
        return Some(vec![]);
    }

    let pairs_opt = brace_pairs(clean, part.opening as isize, part.end as isize)?;
    let sig_re = rx(&[&cs(r"\b"), &escape(name), &cs(r"\s*\(")], 0);
    let signatures = sig_re.find_all(slice(clean, 0, part.opening));
    let (Some(pairs), Some(last_sig)) = (pairs_opt, signatures.last()) else {
        return Some(vec![]);
    };
    let signature = last_sig[0].unwrap();

    let pattern = re_m(&format!(
        r"^[ \t]*(?P<temp>{IDENT})\s*=\s*\*\s*(?P<ptr>{IDENT})\s*\+\s*1\s*;\s*\n[ \t]*goto\s+(?P<label>{IDENT})\s*;"
    ));
    let fn_slice = slice(clean, signature, part.end);
    let mut result = vec![];

    for hit in finditer(&pattern, clean, part.opening + 1, part.end) {
        let temp = gn(clean, &hit, &pattern, "temp");
        let ptr = gn(clean, &hit, &pattern, "ptr");
        let label = gn(clean, &hit, &pattern, "label");
        let hit_start = hit[0].unwrap();
        let hit_end = hit[1].unwrap();
        let prev = rstrip(slice(clean, part.opening + 1, hit_start));
        if matches!(prev.last(), Some(&c) if !matches!(c, ';' | '{' | '}')) {
            continue;
        }
        if temp == ptr || temp == label || ptr == label {
            continue;
        }
        let esc_temp = escape(&temp);
        let esc_ptr = escape(&ptr);
        let esc_label = escape(&label);

        let mut declarations: BTreeMap<Text, usize> = BTreeMap::new();
        for (spelling, variable) in [(r"s32\s+", &temp), (r"s32\s*\*\s*", &ptr)] {
            let decl_re = rx(
                &[
                    &cs(r"^[ \t]*"),
                    &cs(spelling),
                    &cs(r"(?P<name>"),
                    &escape(variable),
                    &cs(r")\s*;"),
                ],
                MULTILINE,
            );
            let found = decl_re.find_all(body);
            if found.len() != 1 {
                break;
            }
            let name_s = gspan(&found[0], &decl_re, "name").unwrap().0;
            declarations.insert(variable.clone(), part.opening + 1 + name_s);
        }
        if declarations.len() != 2
            || declarations
                .values()
                .any(|&at| pairs.iter().any(|&(a, b)| part.opening < a && a < at && at < b))
        {
            continue;
        }

        let shadow_re = rx(
            &[
                &cs(r"\b(?:(?:const|volatile|static|struct|unsigned|signed|long|short)\s+)*"),
                &cs(IDENT),
                &cs(r"\s*(?:\*\s*|\s+)(?P<name>"),
                &esc_temp,
                &cs("|"),
                &esc_ptr,
                &cs(r")\s*(?:[;=,\[)]|$)"),
            ],
            0,
        );
        if shadow_re.find_all(fn_slice).iter().any(|m| {
            let mname = gn(fn_slice, m, &shadow_re, "name");
            let mstart = gspan(m, &shadow_re, "name").unwrap().0;
            declarations.get(&mname).copied() != Some(signature + mstart)
        }) {
            continue;
        }

        let multi_re = rx(
            &[
                &cs(r"\b"),
                &cs(IDENT),
                &cs(r"\s+[^;{}()]*,\s*\**\s*(?:"),
                &esc_temp,
                &cs("|"),
                &esc_ptr,
                &cs(r")\s*(?:[;=,\[])"),
            ],
            0,
        );
        let addr_re = rx(&[&cs(r"(?<!&)\&(?!&)\s*\(*\s*"), &esc_temp, &cs(r"\b")], 0);
        if multi_re.search(fn_slice, 0).is_some() || addr_re.search(body, 0).is_some() {
            continue;
        }

        let dest = rx(
            &[
                &cs(r"\b"),
                &esc_label,
                &cs(r"\s*:(?!:)\s*\*\s*"),
                &esc_ptr,
                &cs(r"\s*=\s*"),
                &esc_temp,
                &cs(r"\s*;\s*(?P<next>"),
                &cs(IDENT),
                &cs(r")\s*:(?!:)"),
            ],
            0,
        );
        let labels = dest.find_all(body);
        let label_re = rx(&[&cs(r"\b"), &esc_label, &cs(r"\s*:(?!:)")], 0);
        if labels.len() != 1 || label_re.find_all(body).len() != 1 {
            continue;
        }
        let target = part.opening + 1 + labels[0][0].unwrap();
        if hit_end >= target {
            continue;
        }
        let next_label = gn(body, &labels[0], &dest, "next");
        let esc_next = escape(&next_label);
        if next_label == cs("case")
            || next_label == cs("default")
            || macros.contains(&next_label)
            || rx(&[&cs(r"\b"), &esc_next, &cs(r"\s*:(?!:)")], 0)
                .find_all(body)
                .len()
                != 1
            || rx(&[&cs(r"&&\s*(?:"), &esc_label, &cs("|"), &esc_next, &cs(r")\b")], 0)
                .search(body, 0)
                .is_some()
        {
            continue;
        }

        let decl_pos = declarations[&temp] - part.opening - 1;
        let lbl_s = labels[0][0].unwrap();
        let lbl_e = labels[0][1].unwrap();
        let store_read = lbl_s + find_sub(&body[lbl_s..lbl_e], &temp, 0).unwrap();
        let occ_re = rx(&[&cs(r"(?<![\w.>])"), &esc_temp, &cs(r"\b")], 0);
        let assign_check = re(r"\s*=(?!=)");
        let mut bad_use = false;
        for occ in occ_re.find_all(body) {
            let os = occ[0].unwrap();
            let oe = occ[1].unwrap();
            if os == decl_pos || os == store_read {
                continue;
            }
            if assign_check.match_at(&body[oe..], 0).is_none() {
                bad_use = true;
                break;
            }
        }
        if bad_use {
            continue;
        }

        let mut statement = source[hit_start..hit_end].to_vec();
        let assign_re = rx(
            &[
                &cs(r"\b"),
                &esc_temp,
                &cs(r"\s*=\s*\*\s*"),
                &esc_ptr,
                &cs(r"\s*\+\s*1\s*;"),
            ],
            0,
        );
        let mut assign_repl = cs("*");
        assign_repl.extend_from_slice(&ptr);
        assign_repl.extend_from_slice(&cs(" = *"));
        assign_repl.extend_from_slice(&ptr);
        assign_repl.extend_from_slice(&cs(" + 1;"));
        statement = sub(&assign_re, &assign_repl, &statement, 1);

        let goto_re = rx(&[&cs(r"\bgoto\s+"), &esc_label, &cs(r"\s*;")], 0);
        let mut goto_repl = cs("goto ");
        goto_repl.extend_from_slice(&next_label);
        goto_repl.push(';');
        statement = sub(&goto_re, &goto_repl, &statement, 1);

        result.push((FAMILY.to_string(), edit(source, &[(hit_start, hit_end, statement)])));
        if result.len() >= LIMIT {
            return Some(result);
        }
    }
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "goto_store_copy.variants" => {
            if a.len() < 2 || !is_valid_wire_str(a[0]) || !is_valid_wire_str(a[1]) {
                return Some("ni".to_string());
            }
            let Some(bad_flags) = has_bad_flags_wire(a.get(3).copied()) else {
                return Some("ni".to_string());
            };
            if bad_flags {
                return Some("[]".to_string());
            }
            if a.len() > 2 && !is_valid_wire_str(a[2]) {
                return Some("ni".to_string());
            }
            let header = if a.len() > 2 { text(a[2]) } else { vec![] };
            let Some(res) = variants_checked(&text(a[0]), &text(a[1]), &header) else {
                return Some("ni".to_string());
            };
            Some(list(&res, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
