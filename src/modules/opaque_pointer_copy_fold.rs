//! opaque_pointer_copy_fold.py: fold stable copies of an opaque local `void *` pointer back into their shared source.
//! Returns `None` (`"ni"`) when `header` is `None` (`"none"`) and execution reaches `source + '\n' + header` (line 40).
use super::arm_block_support::brace_pairs;
use super::cs;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, rstrip, slice, slice_from, Edit};
use super::wave10_p_util::{gn, gspan};
use crate::pyre::Regex;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;

type Text = Vec<char>;
const FAMILY: &str = "opaque_pointer_copy_fold";
const LIMIT: usize = 4;

fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn esc(t: &[char]) -> String {
    super::escape(t).iter().collect()
}

fn decl_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re_m(&format!(r"^[ \t]*void\s*\*\s*(?P<name>{IDENT})\s*;[ \t]*\n")))
}
fn nested_fn_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(&format!(r"\b(?!(?:if|for|while|switch)\b){IDENT}\s*\([^;{{}}]*\)\s*\{{")))
}
fn directives_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re_m(r"^\s*#.*(?:\\\n.*)*"))
}
fn include_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re_m(r"^\s*#\s*(?:include(?:_next)?|import)\b"))
}
fn define_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re_m(&format!(r"^\s*#\s*define\s+({IDENT})\b")))
}
fn ident_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(IDENT))
}
fn do_wrapper_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\bdo\s*\{\s*$"))
}
fn do_tail_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\s*\}\s*while\s*\(\s*0\s*\)\s*;"))
}
fn between_bad_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| {
        re(&format!(
            r"\b(?:goto|case|default|asm|__asm__|volatile)\b|(?<![\w?:]){IDENT}\s*:(?!:)"
        ))
    })
}
fn alias_mut_after_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\s*\)*\s*(?:\+\+|--|(?:<<|>>|[+\-*/%&|^])?=(?!=))"))
}
fn alias_mut_before_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"(?:\+\+|--)\s*\(*\s*$"))
}

struct DeclInfo {
    name: Text,
    span: (usize, usize),
    name_start: usize,
}

pub fn variants(
    source: &[char],
    name: &[char],
    header: Option<&[char]>,
    flags: &[Text],
) -> Option<Vec<(String, Text)>> {
    let bad_prefixes = ["-D", "-include", "-imacros", "-Wp,", "-Xpreprocessor", "@"];
    if flags.iter().any(|f| {
        let fs = st(f);
        bad_prefixes.iter().any(|p| fs.starts_with(p))
    }) {
        return Some(vec![]);
    }
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let clean = &part.clean;
    let Some(Some(braces)) = brace_pairs(clean, part.opening as isize, part.end as isize) else {
        return Some(vec![]);
    };
    let body = slice(clean, part.opening + 1, part.end);
    if nested_fn_re().search(body, 0).is_some() {
        return Some(vec![]);
    }
    let d_re = decl_re();
    let declarations = finditer(d_re, clean, part.opening + 1, part.end);
    let mut counts: BTreeMap<Text, usize> = BTreeMap::new();
    let mut parsed_decls: Vec<DeclInfo> = Vec::with_capacity(declarations.len());
    for d in &declarations {
        let nm = gn(clean, d, d_re, "name");
        *counts.entry(nm.clone()).or_insert(0) += 1;
        parsed_decls.push(DeclInfo {
            name: nm,
            span: (d[0].unwrap(), d[1].unwrap()),
            name_start: gspan(d, d_re, "name").unwrap().0,
        });
    }
    let mut decls: Vec<DeclInfo> = vec![];
    let mut decl_index: BTreeMap<Text, usize> = BTreeMap::new();
    for info in parsed_decls {
        if counts.get(&info.name).copied().unwrap_or(0) == 1
            && !braces
                .iter()
                .any(|&(opening, closing)| part.opening < opening && opening < info.span.0 && info.span.0 < closing)
        {
            decl_index.insert(info.name.clone(), decls.len());
            decls.push(info);
        }
    }

    let header = header?;
    let mut context = Vec::with_capacity(source.len() + 1 + header.len());
    context.extend_from_slice(source);
    context.push('\n');
    context.extend_from_slice(header);
    let mut macros = Text::new();
    for (idx, m) in directives_re().find_all(&context).iter().enumerate() {
        if idx > 0 {
            macros.push('\n');
        }
        macros.extend_from_slice(&context[m[0].unwrap()..m[1].unwrap()]);
    }
    if include_re().search(&macros, 0).is_some() {
        return Some(vec![]);
    }
    let macro_names: BTreeSet<Text> = define_re()
        .find_all(&macros)
        .into_iter()
        .map(|m| group(&macros, &m, 1).to_vec())
        .collect();
    let used_macros: BTreeSet<Text> = ident_re()
        .find_all(body)
        .into_iter()
        .map(|m| body[m[0].unwrap()..m[1].unwrap()].to_vec())
        .filter(|id| macro_names.contains(id))
        .collect();

    let mut groups: Vec<(Text, Text, Vec<Edit>)> = vec![];
    for declaration in &decls {
        let alias = &declaration.name;
        let esc_alias = esc(alias);
        let mention_re = re(&format!(r"(?<![\w.>]){esc_alias}\b"));
        let hits = mention_re.find_all(slice(clean, declaration.span.1, part.end));
        if hits.len() < 2 {
            continue;
        }
        let first = declaration.span.1 + hits[0][0].unwrap();
        let copy_re = re(&format!(r"{esc_alias}\s*=\s*(?P<origin>{IDENT})\s*;"));
        let Some(copy_m) = copy_re.match_at(slice_from(clean, first), 0) else {
            continue;
        };
        let origin = gn(slice_from(clean, first), &copy_m, &copy_re, "origin");
        if &origin == alias || !decl_index.contains_key(&origin) {
            continue;
        }
        let origin_info = &decls[decl_index[&origin]];
        let esc_origin = esc(&origin);
        let shadow_re = re(&format!(
            r"\b(?:const\s+|volatile\s+|struct\s+)*{IDENT}\s*(?:\*\s*|\s+)(?P<name>{esc_alias}|{esc_origin})\s*(?:[;=,\[])"
        ));
        if shadow_re.find_all(body).iter().any(|m| {
            let pos = part.opening + 1 + gspan(m, &shadow_re, "name").unwrap().0;
            pos != declaration.name_start && pos != origin_info.name_start
        }) {
            continue;
        }
        if re(&format!(r"\b(?:{esc_alias}|{esc_origin})\b"))
            .search(&macros, 0)
            .is_some()
        {
            continue;
        }
        if used_macros.iter().any(|m_name| {
            re(&format!(
                r"\b{}\s*\([^;{{}}]*\b(?:{esc_alias}|{esc_origin})\b",
                esc(m_name)
            ))
            .search(body, 0)
            .is_some()
        }) {
            continue;
        }
        let mut start = first;
        let mut end = first + copy_m[1].unwrap();
        if let Some(wrapper) = do_wrapper_re().search(slice(clean, part.opening + 1, start), 0) {
            if let Some(tail) = do_tail_re().match_at(slice_from(clean, end), 0) {
                start = part.opening + 1 + wrapper[0].unwrap();
                end += tail[1].unwrap();
            }
        }
        let before = rstrip(slice(clean, part.opening + 1, start));
        if !before.is_empty() && !matches!(before.last(), Some(&';' | &'{' | &'}')) {
            continue;
        }
        let uses: Vec<(usize, usize)> = hits[1..]
            .iter()
            .map(|h| (declaration.span.1 + h[0].unwrap(), declaration.span.1 + h[1].unwrap()))
            .collect();
        if uses.is_empty() || uses[0].0 < end {
            continue;
        }
        let last = uses.last().unwrap().1;
        if braces
            .iter()
            .any(|&(opening, closing)| opening < start && start < closing && closing < last)
        {
            continue;
        }
        let between = slice(clean, end, last);
        if between_bad_re().search(between, 0).is_some() {
            continue;
        }
        let fn_region = slice(clean, part.opening, part.end);
        if re(&format!(r"(?&)\s*\(*\s*\b(?:{esc_alias}|{esc_origin})\b"))
            .search(fn_region, 0)
            .is_some()
        {
            continue;
        }
        if re(&format!(
            r"(?<![\w.>]){esc_origin}\s*\)*\s*(?:\+\+|--|(?:<<|>>|[+\-*/%&|^])?=(?!=))|(?:\+\+|--)\s*\(*\s*\b{esc_origin}\b"
        ))
        .search(slice(clean, end, part.end), 0)
        .is_some()
        {
            continue;
        }
        if uses.iter().any(|&(a, b)| {
            alias_mut_after_re().match_at(slice_from(clean, b), 0).is_some()
                || alias_mut_before_re()
                    .search(slice(clean, part.opening, a), 0)
                    .is_some()
        }) {
            continue;
        }
        let mut group_edits: Vec<Edit> = vec![
            (declaration.span.0, declaration.span.1, vec![]),
            (start, end, vec![]),
        ];
        for &(a, b) in &uses {
            group_edits.push((a, b, origin.clone()));
        }
        groups.push((alias.clone(), origin, group_edits));
        if groups.len() >= LIMIT {
            break;
        }
    }
    if groups.is_empty() {
        return Some(vec![]);
    }
    let aliases: BTreeSet<&Text> = groups.iter().map(|(a, _, _)| a).collect();
    let independent = groups.iter().all(|(_, o, _)| !aliases.contains(o));
    let mut children: Vec<Text> = vec![];
    if groups.len() > 1 && independent {
        let all_edits: Vec<Edit> = groups.iter().flat_map(|(_, _, g)| g.iter().cloned()).collect();
        children.push(edit(source, &all_edits));
    }
    for (_, _, g) in &groups {
        children.push(edit(source, g));
    }
    let mut out: Vec<(String, Text)> = vec![];
    for child in children {
        if !out.iter().any(|(_, prev)| prev == &child) {
            out.push((FAMILY.to_string(), child));
        }
    }
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "opaque_pointer_copy_fold.variants" => {
            let header = if a.len() <= 2 {
                Some(vec![])
            } else if a[2] == "none" {
                None
            } else {
                Some(text(a[2]))
            };
            let flags: Vec<Text> = if a.len() > 3 && a[3] != "none" {
                items(a[3]).into_iter().map(text).collect()
            } else {
                vec![]
            };
            Some(match variants(&text(a[0]), &text(a[1]), header.as_deref(), &flags) {
                Some(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
                None => "ni".to_string(),
            })
        }
        _ => None,
    }
}
