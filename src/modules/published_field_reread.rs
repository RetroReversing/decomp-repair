//! published_field_reread.py: a pointer loaded into a local only to store it elsewhere, read from its field a second time.
//! Complete for every argument (the Python never raises).
use super::arm_block_support::{brace_pairs, indentation, local_declaration, mentions, statements};
use super::integer_repair_support::{edit, view, IDENT, NUMBER};
use super::pattern_repairs::{lstrip, re, rstrip, Edit};
use super::wave3_m_util::fullmatch;
use super::cs;
use crate::pyre::Regex;

type Text = Vec<char>;
const FAMILY: &str = "published_field_reread";
const LIMIT: usize = 8;
const GLOBAL: &str = r"D_[0-9A-Fa-f]{6,8}\w*";
const TYPE: &str = r"[\w \t]+\*+";

fn g(t: &[char]) -> String { t.iter().collect() }
fn strip(t: &[char]) -> &[char] { rstrip(lstrip(t)) }

fn load_pat() -> Text {
    cs(&format!(
        r"M2C_FIELD\(\s*{IDENT}\s*,\s*{TYPE}\s*,\s*-?{NUMBER}\s*\)|{IDENT}\s*->\s*{IDENT}|\*\s*\(\s*{TYPE}\s*\)\s*\(\s*(?:\(\s*{TYPE}\s*\)\s*)?{IDENT}\s*\+\s*{NUMBER}\s*\)|{GLOBAL}"))
}
fn memory() -> Regex { re(&format!(r"M2C_FIELD\(|->|^\*|\[|^{GLOBAL}$")) }
fn impure() -> Regex { re(&format!(r"\+\+|--|\bvolatile\b|=|(?<![\w.>])(?!M2C_FIELD\b|sizeof\b){IDENT}(?<![A-Z0-9_])\s*\(")) }

/// `_assignment(text)`.
fn assignment(text: &[char]) -> Option<(Text, Text)> {
    let pat = cs(r"([^;{}=]*[^;{}=!<>+\-*/%&|^\s])\s*=(?!=)\s*([^;{}]+?)\s*;");
    let m = fullmatch(&[&pat], 0, text)?;
    Some((strip(&text[m[2].unwrap()..m[3].unwrap()]).to_vec(), strip(&text[m[4].unwrap()..m[5].unwrap()]).to_vec()))
}

fn site(first: &[char], second: Option<&[char]>, pointer: &dyn Fn(&[char]) -> bool) -> Option<(Text, Text, Text)> {
    let (left, right) = assignment(first)?;
    let (local, load, lvalue);
    match second {
        None => {
            let (middle, ld) = assignment(&[&right[..], &cs(";")[..]].concat())?;
            load = ld;
            if pointer(&left) { local = left; lvalue = middle; } else { local = middle; lvalue = left; }
        }
        Some(sec) => {
            let two = assignment(sec)?;
            if pointer(&left) && two.1 == left { local = left; load = right; lvalue = two.0; }
            else if pointer(&two.0) && two.1 == left { local = two.0; load = right; lvalue = left; }
            else { return None; }
        }
    }
    if !(pointer(&local) && fullmatch(&[&load_pat()], 0, &load).is_some() && memory().search(&lvalue, 0).is_some()) || lvalue == load { return None; }
    if impure().search(&lvalue, 0).is_some() || !mentions(&lvalue, &local).is_empty() || !mentions(&load, &local).is_empty() { return None; }
    Some((local, load, lvalue))
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let pairs = match brace_pairs(clean, part.opening as isize, part.end as isize) { Some(Some(p)) if !p.is_empty() => p, _ => return vec![] };
    let ident = cs(IDENT);
    let pointer = |t: &[char]| -> bool {
        if fullmatch(&[&ident], 0, t).is_none() { return false; }
        match local_declaration(clean, part.opening, t) {
            Some((ty, stars)) => !stars.is_empty() && !g(&ty).contains("volatile"),
            None => false,
        }
    };
    let mut sorted = pairs.clone();
    sorted.sort();
    let mut spans: Vec<(usize, usize, (Text, Text, Text))> = vec![];
    for (block_open, block_close) in sorted {
        let units = statements(clean, block_open as isize + 1, block_close as isize).unwrap_or_default();
        let mut index = 0;
        while index < units.len() {
            let a = units[index];
            let first = strip(&clean[a.0..a.1]);
            let (mut found, mut end, mut width) = (site(first, None, &pointer), a.1, 1);
            if found.is_none() && index + 1 < units.len() {
                let b = units[index + 1];
                found = site(first, Some(strip(&clean[b.0..b.1])), &pointer);
                end = b.1;
                width = 2;
            }
            match found {
                Some(f) if !mentions(&clean[end.min(part.end)..part.end], &f.0).is_empty() => { spans.push((a.0, end, f)); index += width; }
                _ => index += 1,
            }
        }
    }
    spans.truncate(LIMIT);
    let rewrite = |s: &(usize, usize, (Text, Text, Text))| -> Edit {
        let (local, load, lvalue) = &s.2;
        let ind = indentation(source, s.0 as isize).unwrap_or_default();
        (s.0, s.1, cs(&format!("{} = {};\n{}{} = {};", g(lvalue), g(load), g(&ind), g(local), g(load))))
    };
    let mut groups: Vec<Vec<usize>> = (0..spans.len()).map(|i| vec![i]).collect();
    if spans.len() > 1 { groups.push((0..spans.len()).collect()); }
    let mut out: Vec<(Text, Text)> = vec![];
    for chosen in groups {
        let edits: Vec<Edit> = chosen.iter().map(|&i| rewrite(&spans[i])).collect();
        let text = edit(source, &edits);
        let item = (cs(FAMILY), text);
        if item.1 != source && !out.contains(&item) { out.push(item); }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "published_field_reread.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::super::cs;
    use super::*;

    // here, not beside the helper it checks: that one is in the engine crate, which does not know this module
    #[test]
    fn published_field_reread_sees_past_a_callback_local() {
        let src = cs("void f(s32 x) {\n    void (*fn)(void);\n    s32 *s2;\n\n    s2 = 0;\n    if (x) {\n        s2 = D_8007AFF8->m114;\n        D_8007AFDC = s2;\n        s2[0x18] = 3;\n    }\n    g(*s2);\n}\n");
        let kids = variants(&src, &cs("f"));
        assert_eq!(kids.len(), 1, "{kids:?}");
        let text: String = kids[0].1.iter().collect();
        assert!(text.contains("        D_8007AFDC = D_8007AFF8->m114;\n        s2 = D_8007AFF8->m114;\n"), "{text}");
    }
}
