//! goto_increment_store_inline.py: inline a shared `label: *ptr = value; next:` store into both of its
//! `value` increment + `goto label;` arms.
//!
//! `dispatch` returns `"ni"` when `header` is explicitly `None` (`"none"`, Python raises `TypeError` on
//! `source + '\n' + None`), when a list `flags` contains non-string items, or when `brace_pairs` returns outer
//! `None`. When `flags` is a `str`, Python iterates character by character so only `'@'` matches forbidden prefixes.
use super::arm_block_support::brace_pairs;
use super::csource::blank;
use super::integer_abi::scalar;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{re, re_m, Edit};
use super::wave10_p_util::{gn, gspan};
use super::{cs, escape, rx};
use std::collections::BTreeSet;

type Text = Vec<char>;
const FAMILY: &str = "goto_increment_store_inline";

pub fn is_valid_wire_str(s: &str) -> bool {
    if super::fmt::s(&[]) == "u:" {
        return s.starts_with("u:");
    }
    if s == "-" || s.starts_with("u:") {
        return true;
    }
    if s == "none" || s.starts_with('[') || s.starts_with('(') {
        return false;
    }
    s.split('.').all(|h| !h.is_empty() && u32::from_str_radix(h, 16).ok().and_then(char::from_u32).is_some())
}

pub fn has_bad_flags_wire(arg: Option<&str>) -> Option<bool> {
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
    let mut raw_context = Vec::with_capacity(source.len() + 1 + header.len());
    raw_context.extend_from_slice(source);
    raw_context.push('\n');
    raw_context.extend_from_slice(header);
    let context = blank(&raw_context);

    if re_m(
        r"^\s*#\s*(?:include(?:_next)?|import)\b|\b(?:asm|__asm__|setjmp|longjmp|__LINE__|__COUNTER__|__builtin_\w*|class|namespace|template|operator)\b|::",
    )
    .search(&context, 0)
    .is_some()
    {
        return Some(vec![]);
    }

    let Some(part) = view(source, name) else { return Some(vec![]) };
    if scalar(&cs("s32"), &context, Some(&cs("mips")), &[]) != Some((32, true)) {
        return Some(vec![]);
    }

    let body = part.body();
    let pairs_opt = brace_pairs(&part.clean, part.opening as isize, part.end as isize)?;
    let Some(pairs) = pairs_opt else { return Some(vec![]) };

    let def_re = re_m(&format!(r"^\s*#\s*define\s+({IDENT})\b"));
    let macros: BTreeSet<Text> = def_re
        .find_all(&context)
        .iter()
        .map(|m| context[m[2].unwrap()..m[3].unwrap()].to_vec())
        .collect();

    let ident_re = re(IDENT);
    if ident_re.find_all(body).iter().any(|m| macros.contains(&body[m[0].unwrap()..m[1].unwrap()]))
        || re(&format!(r"&&\s*{IDENT}\b|\b(?:volatile|_Atomic)\b")).search(body, 0).is_some()
    {
        return Some(vec![]);
    }

    let store = re(&format!(
        r"\b(?P<label>{IDENT})\s*:(?!:)\s*\*\s*(?P<ptr>{IDENT})\s*=\s*(?P<value>{IDENT})\s*;\s*(?P<next>{IDENT})\s*:(?!:)"
    ));
    let mut out = vec![];
    for dest in store.find_all(body) {
        let label = gn(body, &dest, &store, "label");
        let ptr = gn(body, &dest, &store, "ptr");
        let value = gn(body, &dest, &store, "value");
        let next_label = gn(body, &dest, &store, "next");
        if [&label, &ptr, &value, &next_label].into_iter().collect::<BTreeSet<_>>().len() != 4 {
            continue;
        }
        let label_count = rx(&[&cs(r"\b"), &escape(&label), &cs(r"\s*:(?!:)")], 0).find_all(body).len();
        let next_count = rx(&[&cs(r"\b"), &escape(&next_label), &cs(r"\s*:(?!:)")], 0).find_all(body).len();
        if label_count != 1 || next_count != 1 {
            continue;
        }

        let mut valid_locals = true;
        for (var, star) in [(&ptr, r"\*"), (&value, "")] {
            let esc_var = escape(var);
            let decl_re = rx(
                &[&cs(r"(?m)^[ \t]*s32\s*"), &cs(star), &cs(r"\s*(?P<name>"), &esc_var, &cs(r")\s*;")],
                0,
            );
            let decls = decl_re.find_all(body);
            if decls.len() != 1 {
                valid_locals = false;
                break;
            }
            let (name_s, _) = gspan(&decls[0], &decl_re, "name").unwrap();
            let position = part.opening + 1 + name_s;
            let shadow = rx(
                &[
                    &cs(r"\b"),
                    &cs(IDENT),
                    &cs(r"(?:\s+\**\s*|\s*\*+\s*)"),
                    &esc_var,
                    &cs(r"\s*(?=[;=,\[])"),
                ],
                0,
            );
            let typeof_shadow = rx(
                &[
                    &cs(r"\b(?:__typeof__|typeof)\s*\([^;{}]*\)\s*\**\s*"),
                    &esc_var,
                    &cs(r"\s*(?=[;=,\[])"),
                ],
                0,
            );
            let addr_re = rx(&[&cs(r"(?<!&)\&(?!&)\s*\(*\s*"), &esc_var, &cs(r"\b")], 0);
            if pairs.iter().any(|&(a, b)| part.opening < a && a < position && position < b)
                || shadow.find_all(body).len() != 1
                || typeof_shadow.search(body, 0).is_some()
                || addr_re.search(body, 0).is_some()
            {
                valid_locals = false;
                break;
            }
        }
        let esc_ptr = escape(&ptr);
        let esc_val = escape(&value);
        let multi = rx(
            &[
                &cs(r"\b"),
                &cs(IDENT),
                &cs(r"\s+[^;{}()]*,\s*\**\s*(?:"),
                &esc_ptr,
                &cs("|"),
                &esc_val,
                &cs(r")\s*(?:[;=,\[])"),
            ],
            0,
        );
        if !valid_locals || multi.search(body, 0).is_some() {
            continue;
        }

        let jump = rx(&[&cs(r"\b(?P<jump>goto\s+"), &escape(&label), &cs(r"\s*;)")], 0);
        let inc_re = rx(
            &[
                &cs(r"\b"),
                &esc_val,
                &cs(r"\s*(?:\+=\s*1|=\s*"),
                &cs(IDENT),
                &cs(r")\s*;\s*$"),
            ],
            0,
        );
        let mut arms = vec![];
        for hit in jump.find_all(body) {
            let hit_start = hit[0].unwrap();
            let before = &body[hit_start.saturating_sub(300)..hit_start];
            if inc_re.search(before, 0).is_some() {
                arms.push(hit);
            }
        }
        if arms.len() != 2 {
            continue;
        }

        let mut replacement = cs("{ *");
        replacement.extend_from_slice(&ptr);
        replacement.extend_from_slice(&cs(" = "));
        replacement.extend_from_slice(&value);
        replacement.extend_from_slice(&cs("; goto "));
        replacement.extend_from_slice(&next_label);
        replacement.extend_from_slice(&cs("; }"));

        let offset = part.opening + 1;
        let edits: Vec<Edit> = arms
            .iter()
            .map(|h| {
                let (js, je) = gspan(h, &jump, "jump").unwrap();
                (offset + js, offset + je, replacement.clone())
            })
            .collect();
        out.push((FAMILY.to_string(), edit(source, &edits)));
        return Some(out);
    }
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "goto_increment_store_inline.variants" => {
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
            Some(match variants_checked(&text(a[0]), &text(a[1]), &header) {
                None => "ni".to_string(),
                Some(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
            })
        }
        _ => None,
    }
}
