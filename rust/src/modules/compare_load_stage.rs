//! compare_load_stage.py: the value a result is compared with read into a local before the store of that result. Complete.
use super::integer_repair_support::{edit, view, View, IDENT};
use super::pattern_repairs::{finditer, re, re_m, slice};
use super::wave3_m_util::strip;
use super::cs;

type Text = Vec<char>;

const FAMILY: &str = "compare_load_stage";
const LIMIT: usize = 8;
const NAME: &str = "__compare_load";
const PLAIN: &str = r"[\w.\[\]]+(?:->[\w.\[\]]+)*";

fn local_types(clean: &[char], part: &View) -> Vec<(Text, Text)> {
    let pat = re_m(&format!(
        r"^\s*((?:unsigned\s+)?(?:f32|f64|float|double|s32|u32|s16|u16|s8|u8|int|short|char))\s+({IDENT}(?:\s*,\s*{IDENT})*)\s*;"
    ));
    let mut found: Vec<(Text, Text)> = vec![];
    for m in pat.find_all(slice(clean, part.opening, part.end)) {
        let base = part.opening;
        let kind = clean[base + m[2].unwrap()..base + m[3].unwrap()].to_vec();
        let names = &clean[base + m[4].unwrap()..base + m[5].unwrap()];
        for item in names.split(|&c| c == ',') {
            let item = strip(item).to_vec();
            match found.iter_mut().find(|(k, _)| *k == item) {
                Some(e) => e.1 = kind.clone(),
                None => found.push((item, kind.clone())),
            }
        }
    }
    found
}

fn after_declarations(clean: &[char], part: &View) -> usize {
    let decl = re(&format!(r"\s*((?:(?:unsigned|signed|const|register)\s+)*{IDENT}(?:\s+{IDENT})?[\s*]*?)\b({IDENT})\s*;"));
    let mut end = part.opening + 1;
    for hit in finditer(&decl, clean, part.opening + 1, part.end) {
        if !strip(slice(clean, end, hit[2].unwrap())).is_empty() {
            break;
        }
        end = hit[1].unwrap();
    }
    (end..clean.len()).find(|&i| clean[i] == '\n').map_or(0, |i| i + 1)
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if re_m(r"\b(?:volatile|asm|__asm__)\b|^\s*#").search(part.body(), 0).is_some() || re(NAME).search(source, 0).is_some() {
        return vec![];
    }
    let clean = &part.clean;
    let kinds = local_types(clean, &part);
    let store = re(&format!(
        r"([ \t]*)({PLAIN}|\*\s*{IDENT})\s*=\s*({IDENT})\s*;[ \t]*\n([ \t]*)if\s*\(\s*\3\s*(<=|>=|<|>)\s*(M2C_FIELD\([^;{{}}]*\)|{IDENT}\s*->\s*{IDENT}|\*\s*{IDENT}|{IDENT}\s*\[[^\];{{}}]*\])\s*\)"
    ));
    let calls = re(r"\(\s*\w*\s*\)\s*\(|\b\w+\s*\(");
    // (match start, indent span, load span, kind)
    let mut sites: Vec<(usize, (usize, usize), (usize, usize), Text)> = vec![];
    for hit in finditer(&store, clean, part.opening, part.end) {
        let x = &clean[hit[6].unwrap()..hit[7].unwrap()];
        let Some((_, kind)) = kinds.iter().find(|(k, _)| k == x) else { continue };
        let lhs = &clean[hit[4].unwrap()..hit[5].unwrap()];
        if kinds.iter().any(|(k, _)| k == lhs) {
            continue;
        }
        let load = &clean[hit[12].unwrap()..hit[13].unwrap()];
        let stripped = replace_all(load, &cs("M2C_FIELD("), &[]);
        if calls.search(&stripped, 0).is_some() {
            continue;
        }
        sites.push((hit[0].unwrap(), (hit[2].unwrap(), hit[3].unwrap()), (hit[12].unwrap(), hit[13].unwrap()), kind.clone()));
    }
    if sites.is_empty() {
        return vec![];
    }
    let mut groups: Vec<&[_]> = sites.iter().take(LIMIT).map(std::slice::from_ref).collect();
    if sites.len() >= 2 {
        groups.push(&sites[..]);
    }
    let mut result = vec![];
    for group in groups {
        let mut edits: Vec<(usize, usize, Text)> = vec![];
        let mut declarations: Text = vec![];
        for (number, (start, indent, load, kind)) in group.iter().enumerate() {
            let local = cs(&format!("{NAME}{number}"));
            declarations.extend(cs("    "));
            declarations.extend_from_slice(kind);
            declarations.push(' ');
            declarations.extend_from_slice(&local);
            declarations.extend(cs(";\n"));
            edits.push((load.0, load.1, local.clone()));
            let mut line = source[indent.0..indent.1].to_vec();
            line.extend_from_slice(&local);
            line.extend(cs(" = "));
            line.extend_from_slice(&source[load.0..load.1]);
            line.extend(cs(";\n"));
            edits.push((*start, *start, line));
        }
        let at = after_declarations(clean, &part);
        edits.push((at, at, declarations));
        result.push((FAMILY.to_string(), edit(source, &edits)));
    }
    result
}

fn replace_all(t: &[char], from: &[char], to: &[char]) -> Text {
    let mut out = vec![];
    let mut i = 0;
    while i < t.len() {
        if t[i..].starts_with(from) {
            out.extend_from_slice(to);
            i += from.len();
        } else {
            out.push(t[i]);
            i += 1;
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "compare_load_stage.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
