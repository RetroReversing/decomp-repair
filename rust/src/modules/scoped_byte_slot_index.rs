//! scoped_byte_slot_index.py: stage a byte index and slot-table base within one assignment's scope.
//! Texts are `&[char]` (Python code points), every index a code-point offset.
//! Returns `None` (`"ni"`) when `source`, `name`, `header`, or a visited `flags` entry is `None`.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, slice, Edit};
use super::wave10_p_util::{gn, gspan};
use super::cs;
use std::collections::BTreeSet;

type Text = Vec<char>;
const FAMILY: &str = "scoped_byte_slot_index";
const LIMIT: usize = 8;
const BLOCKED_FLAGS: [&str; 6] = ["-D", "-include", "-imacros", "-Wp,", "-Xpreprocessor", "@"];

fn st(t: &[char]) -> String {
    t.iter().collect()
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
    if re_m(r"^\s*#\s*(?:include(?:_next)?|import)\b|\b(?:volatile|_Atomic|class|namespace|template|operator)\b|::")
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
        || re(r"\b(?:asm|__asm__|setjmp|longjmp)\b")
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
    let index = "__repair_scoped_index";
    let base = "__repair_scoped_base";
    if (!macros.is_empty()
        && re(IDENT)
            .find_all(body)
            .into_iter()
            .any(|m| macros.contains(&body[m[0].unwrap()..m[1].unwrap()])))
        || macros.contains(&cs("__typeof__"))
        || macros.contains(name)
        || macros.contains(&cs(index))
        || macros.contains(&cs(base))
        || re(&format!(r"\b(?:{index}|{base})\b")).search(clean, 0).is_some()
    {
        return Some(vec![]);
    }
    let read_pat = format!(
        r"(?P<read>\*\s*\(\s*(?P<table>{IDENT})\s*\+\s*\(\s*\(\s*{IDENT}\s*&\s*0[xX][fF]{{4}}\s*\)\s*\*\s*(?:0[xX]64|100)\s*\)\s*\))"
    );
    let pattern = re_m(&format!(
        r"^[ \t]*(?P<stmt>(?P<dest>{IDENT})\s*=\s*\(\s*{read_pat}\s*\*\s*4\s*\)\s*\+\s*(?P<slots>{IDENT})\s*;)"
    ));
    let mut sites: Vec<((Text, Text), Edit)> = vec![];
    for hit in finditer(&pattern, clean, part.opening + 1, part.end) {
        let table = gn(clean, &hit, &pattern, "table");
        let slots = gn(clean, &hit, &pattern, "slots");
        if table == slots {
            continue;
        }
        let dest = gn(clean, &hit, &pattern, "dest");
        let (r_start, r_end) = gspan(&hit, &pattern, "read").unwrap();
        let lookup = slice(source, r_start, r_end);
        let (s_start, s_end) = gspan(&hit, &pattern, "stmt").unwrap();
        let replacement = format!(
            "{{ __typeof__(*{} + 0) {index}; __typeof__({} + 0) {base}; {index} = {}; {base} = {}; {} = ({index} * 4) + {base}; }}",
            st(&table),
            st(&slots),
            st(lookup),
            st(&slots),
            st(&dest)
        );
        sites.push(((dest, slots), (s_start, s_end, cs(&replacement))));
        if sites.len() >= LIMIT {
            break;
        }
    }
    let mut result: Vec<(Text, Text)> = sites
        .iter()
        .map(|(_, site)| (cs(FAMILY), edit(source, std::slice::from_ref(site))))
        .collect();
    let mut keys: Vec<(Text, Text)> = vec![];
    for (key, _) in &sites {
        if !keys.contains(key) {
            keys.push(key.clone());
        }
    }
    for key in &keys {
        let group_edits: Vec<Edit> = sites
            .iter()
            .filter(|(target, _)| target == key)
            .map(|(_, site)| site.clone())
            .collect();
        if group_edits.len() > 1 {
            result.push((cs(FAMILY), edit(source, &group_edits)));
        }
    }
    if sites.len() > 1 {
        let all_edits: Vec<Edit> = sites.iter().map(|(_, site)| site.clone()).collect();
        result.push((cs(FAMILY), edit(source, &all_edits)));
    }
    let mut dedup: Vec<(Text, Text)> = vec![];
    for item in result {
        if !dedup.contains(&item) {
            dedup.push(item);
        }
    }
    Some(dedup)
}

/// `variants(source, name, header='', flags=())`.
pub fn variants(source: &[char], name: &[char], header: &[char], flags: &[Text]) -> Vec<(Text, Text)> {
    let wrapped: Vec<Option<Text>> = flags.iter().cloned().map(Some).collect();
    checked_variants(Some(source), Some(name), Some(header), &wrapped).unwrap_or_default()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "scoped_byte_slot_index.variants" => {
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
