//! loop_weight_set_repairs.py: every step and start of the loop locals wrapped in a one-shot scope at once. Complete;
//! `variants` returns `None` ("ni") only where `reused_temp_split_repairs.variants` gives up (`TooDeep`, Python's RecursionError).
use super::integer_repair_support::{edit, view, View};
use super::pattern_repairs::{contains, finditer, group, re, re_m, slice, Edit};
use super::{cs, phase_storage_split_repairs, reused_temp_split_repairs};
use crate::scan::py_isspace;

type Text = Vec<char>;
pub const FAMILY: &str = "loop_weight_set";
pub const LIMIT: usize = 16;
pub const MARK: &str = "/*__repair_loop_weight*/";
const IDENT: &str = r"[A-Za-z_]\w*";
const NUMBER: &str = r"(?:0[xX][0-9a-fA-F]+|[0-9]+)[uUlL]*";

/// A site: (variable, kind `"step"`/`"start"`, start, end).
pub type Site = (Text, &'static str, usize, usize);

fn step() -> String {
    format!(r"(?P<v>{IDENT})\s*(?:\+\+|--|[-+]=\s*(?:{IDENT}|{NUMBER})|=\s*(?P=v)\s*[-+]\s*(?:{IDENT}|{NUMBER}))\s*;")
}

pub fn strip(t: &[char]) -> &[char] {
    let mut a = 0;
    let mut b = t.len();
    while a < b && py_isspace(t[a]) {
        a += 1;
    }
    while b > a && py_isspace(t[b - 1]) {
        b -= 1;
    }
    &t[a..b]
}

/// `_wrap(text, depth)`.
pub fn wrap(text: &[char], depth: usize) -> Text {
    let mut words: Vec<&[char]> = vec![];
    let mut i = 0;
    while i < text.len() {
        while i < text.len() && py_isspace(text[i]) {
            i += 1;
        }
        let a = i;
        while i < text.len() && !py_isspace(text[i]) {
            i += 1;
        }
        if i > a {
            words.push(&text[a..i]);
        }
    }
    let mut joined: Text = vec![];
    for (k, w) in words.iter().enumerate() {
        if k > 0 {
            joined.push(' ');
        }
        joined.extend_from_slice(w);
    }
    let mut out: String = "do { ".repeat(depth);
    out.extend(joined.iter());
    out.push(' ');
    out.push_str(&"} while (0); ".repeat(depth));
    let t = cs(&out);
    let mut end = t.len();
    while end > 0 && py_isspace(t[end - 1]) {
        end -= 1;
    }
    t[..end].to_vec()
}

/// `sites(source, name)`: [(variable, kind, start, end)] of the starts and steps of the declared locals, in source order.
pub fn sites(source: &[char], name: &[char]) -> Vec<Site> {
    let Some(part) = view(source, name) else { return vec![] };
    if re_m(r"\b(?:volatile|asm|__asm__|setjmp)\b").search(part.body(), 0).is_some() || contains(source, MARK) {
        return vec![];
    }
    let clean = &part.clean;
    let dend = declarations_end(clean, &part);
    let decl_text = slice(clean, part.opening + 1, part.opening + 1 + dend);
    let declared_re = re(&format!(
        r"(?<=[;{{}}])\s*(?:unsigned\s+|signed\s+|const\s+)*(?:{IDENT})\s*\**\s*(?P<n>{IDENT})\s*(?:;|=)"
    ));
    let declared: Vec<Text> = finditer(&declared_re, decl_text, 0, decl_text.len()).iter().map(|m| group(decl_text, m, 1).to_vec()).collect();
    let steps_re = re(&format!(
        r"(?<=[;{{}}])(?P<lead>\s*)(?:(?P<copy>{IDENT})\s*=\s*(?P<src>{IDENT})\s*;\s*)?{}",
        step()
    ));
    let start_re = re(&format!(r"(?<=[;{{}}])(?P<lead>\s*)(?P<v>{IDENT})\s*=\s*{NUMBER}\s*;"));
    let mut found: Vec<Site> = vec![];
    for m in finditer(&steps_re, clean, part.opening, part.end - 1) {
        let v = group(clean, &m, 4);
        let copy = if m[4].is_some() { Some(group(clean, &m, 2)) } else { None };
        let copy_ok = match copy {
            None => true,
            Some(c) => group(clean, &m, 3) == v && declared.iter().any(|d| d == c),
        };
        // `not m['copy']`: an empty-or-absent group
        let no_copy = m[4].is_none();
        if declared.iter().any(|d| d == v) && (no_copy || copy_ok) {
            found.push((v.to_vec(), "step", m[0].unwrap() + (m[3].unwrap() - m[2].unwrap()), m[1].unwrap()));
        }
    }
    for m in finditer(&start_re, clean, part.opening, part.end - 1) {
        let v = group(clean, &m, 2);
        if declared.iter().any(|d| d == v) {
            found.push((v.to_vec(), "start", m[0].unwrap() + (m[3].unwrap() - m[2].unwrap()), m[1].unwrap()));
        }
    }
    let stepped: Vec<&Text> = found.iter().filter(|s| s.1 == "step").map(|s| &s.0).collect();
    let mut found: Vec<Site> = found.iter().filter(|s| stepped.contains(&&s.0)).cloned().collect();
    found.sort_by_key(|s| s.2);
    let mut out = vec![];
    for (i, site) in found.iter().enumerate() {
        if !(i > 0 && site.2 < found[i - 1].3) {
            out.push(site.clone());
        }
    }
    out
}

/// `_declarations_end(clean, part)`: characters of the body that hold its leading declarations.
pub fn declarations_end(clean: &[char], part: &View) -> usize {
    let body = slice(clean, part.opening + 1, part.end);
    let mut end = 0;
    let first = re(&format!(r"(?:unsigned\s+|signed\s+|const\s+)*(?:{IDENT})\s*\**\s*{IDENT}\s*;$"));
    let union_ = re(r"union\s*\w*\s*\{");
    let words = re(r"(?:\w+\s+)+\w+;$");
    let second = re(&format!(r"(?:{IDENT}\s+)+\**\s*{IDENT}\s*;"));
    for line in finditer(&re(r"[^;{}]*[;{}]"), body, 0, body.len()) {
        let t = strip(group(body, &line, 0));
        let is_one = t == ['{'] || t == ['}'] || t == [';'];
        if first.match_at(t, 0).is_some() || is_one || union_.match_at(t, 0).is_some() || words.match_at(t, 0).is_some() {
            end = line[1].unwrap();
            continue;
        }
        if second.match_at(t, 0).is_some() {
            end = line[1].unwrap();
            continue;
        }
        break;
    }
    end
}

/// `_build(source, found, deep=None, depth=1)`.
pub fn build(source: &[char], found: &[Site], deep: Option<&[char]>, depth: usize) -> Text {
    let mut changes: Vec<Edit> = vec![];
    for (variable, _kind, start, end) in found {
        let d = if deep == Some(variable.as_slice()) { 3 } else { depth };
        let mut text = wrap(slice(source, *start, *end), d);
        if changes.is_empty() {
            let mut t = cs(MARK);
            t.append(&mut text);
            text = t;
        }
        changes.push((*start, *end, text));
    }
    edit(source, &changes)
}

fn dedupe(items: Vec<Text>) -> Vec<Text> {
    let mut seen = std::collections::HashSet::new();
    items.into_iter().filter(|t| seen.insert(t.clone())).collect()
}

/// `variants(source, name, header='')`; `None` where a sibling reached its recursion limit.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Text, Text)>> {
    let mut bases: Vec<Text> = vec![source.to_vec()];
    for (family, t) in phase_storage_split_repairs::variants(source, name) {
        if family == cs("phase_storage_split") {
            bases.insert(0, t);
            break;
        }
    }
    let mut split: Vec<Text> = vec![];
    for family_text in reused_temp_split_repairs::variants(&bases[0], name).ok()? {
        if family_text.0 == reused_temp_split_repairs::FAMILY {
            split.push(family_text.1);
        }
    }
    let mut out: Vec<Text> = vec![];
    let mut all = split;
    all.extend(bases);
    for base in dedupe(all) {
        let found = sites(&base, name);
        let distinct: std::collections::HashSet<&Text> = found.iter().map(|s| &s.0).collect();
        if distinct.len() < 2 || found.len() < 3 {
            continue;
        }
        let (mut stepped, mut late): (Vec<&Text>, Option<usize>) = (vec![], None);
        for (index, (variable, kind, _, _)) in found.iter().enumerate() {
            if *kind == "start" && stepped.contains(&variable) {
                late = Some(index);
                break;
            }
            if *kind == "step" {
                stepped.push(variable);
            }
        }
        let mut parts: Vec<Vec<Site>> = vec![found.clone()];
        if let Some(late) = late.filter(|&l| l != 0) {
            let shared: Vec<&Text> = found[late..].iter().map(|s| &s.0).collect();
            let a: Vec<Site> = found.iter().enumerate().filter(|(i, s)| *i >= late || (s.1 == "step" && shared.contains(&&s.0))).map(|(_, s)| s.clone()).collect();
            parts.insert(0, a);
            parts.insert(1, found[late..].to_vec());
        }
        for part in &parts {
            let mut steppers: Vec<&Text> = vec![];
            for (v, kind, _, _) in part {
                if *kind == "step" && !steppers.contains(&v) {
                    steppers.push(v);
                }
            }
            out.push(build(&base, part, None, 1));
            for deep in steppers.iter().rev() {
                out.push(build(&base, part, Some(deep), 1));
            }
            out.push(build(&base, part, None, 2));
        }
    }
    Some(dedupe(out).into_iter().take(LIMIT).map(|t| (cs(FAMILY), t)).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    if a.len() < 2 || a.iter().any(|x| *x == "none") {
        return Some("ni".into());
    }
    match name {
        "loop_weight_set_repairs.sites" => Some(list(&sites(&text(a[0]), &text(a[1])), |(v, k, st, en)| {
            tuple(&[s(v), s(&cs(k)), st.to_string(), en.to_string()])
        })),
        "loop_weight_set_repairs.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Some(v) => list(&v, |(f, t)| tuple(&[s(f), s(t)])),
            None => "ni".into(),
        }),
        _ => Some("ni".into()),
    }
}
