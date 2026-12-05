//! global_field_load_stage.py: a field of a global pointer read at the start of its block. Complete for every argument.
use super::integer_repair_support::{edit, view, IDENT};
use super::line_scan::lines;
use super::pattern_repairs::{find_text, re, slice, slice_from, Edit};
use super::wave3_m_util::strip;
use super::{cs, escape, rx};

type Text = Vec<char>;

const FAMILY: &str = "global_field_load_stage";
const LIMIT: usize = 6;
const NAME: &str = "__repair_field_base";

fn cat(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let temp = cs(NAME);
    if find_text(&part.clean, &temp, 0).is_some() {
        return vec![];
    }
    let body = lines(&part, source);
    let mut declared: Vec<Text> = vec![];
    let locals = re(&format!(r"\b(?:[su](?:8|16|32)|f32|char|short|int|float|void)\s*\**\s*({IDENT})\s*(?:\[[^\]]*\])?\s*[;,]"));
    for m in locals.find_all(slice(&part.clean, part.opening, part.end)) {
        declared.push(slice(&part.clean, part.opening, part.end)[m[2].unwrap()..m[3].unwrap()].to_vec());
    }
    let paren = part.clean[..part.opening.min(part.clean.len())].iter().rposition(|&c| c == '(');
    let head = match paren {
        Some(p) => slice(&part.clean, p, part.opening),
        None => slice(&part.clean, part.clean.len().saturating_sub(1), part.opening),
    };
    for m in re(&format!(r"(?:\w+\s*\*?\s*)({IDENT})\s*[,)]")).find_all(head) {
        declared.push(head[m[2].unwrap()..m[3].unwrap()].to_vec());
    }
    let assign = re(&format!(r"^([ \t]*)({IDENT})\s*=(?!=)\s*([^;{{}}]*);$"));
    let field = re(&format!(r"M2C_FIELD\(\s*({IDENT})\s*,\s*([^,()]+?)\s*,\s*((?:0[xX][0-9A-Fa-f]+|\d+))\s*\)"));
    let call = re(&format!(r"\b{IDENT}\s*\("));
    let stmt_start = re(r"(?:^|;)\s*(?:\*|M2C_FIELD)");
    let mut result = vec![];
    for (index, line) in body.iter().enumerate() {
        let Some(hit) = assign.match_at(&line.text, 0) else { continue };
        let lhs = &line.text[hit[4].unwrap()..hit[5].unwrap()];
        let rhs = &line.text[hit[6].unwrap()..hit[7].unwrap()];
        let Some(f) = field.search(rhs, 0) else { continue };
        let fbase = &rhs[f[2].unwrap()..f[3].unwrap()];
        if declared.iter().any(|d| d == fbase) || !declared.iter().any(|d| d == lhs) {
            continue;
        }
        let (fs, fe) = (f[0].unwrap(), f[1].unwrap());
        let plain = |t: &[char]| -> Text {
            let mut out = vec![];
            let m2c = cs("M2C_FIELD(");
            let mut i = 0;
            while i < t.len() {
                if t[i..].starts_with(&m2c) {
                    i += m2c.len();
                } else {
                    out.push(t[i]);
                    i += 1;
                }
            }
            out
        };
        if !strip(&rhs[..fs]).is_empty() || call.search(&plain(rhs), 0).is_some() {
            continue;
        }
        let ends = |t: &[char], c: char| t.last() == Some(&c);
        let mut first = index;
        while first > 0 {
            let prev = &body[first - 1];
            let st = prev.stripped();
            if prev.indent() == line.indent() && !st.is_empty() && !ends(st, '{') && st[0] != '}' && ends(st, ';') && st.contains(&'=') {
                first -= 1;
            } else {
                break;
            }
        }
        if index - first < 3 {
            continue;
        }
        let between: Text = body[first..index].iter().map(|b| b.text.clone()).collect::<Vec<_>>().join(&' ');
        let base_re = rx(&[&cs(r"\b"), &escape(fbase), &cs(r"\b")], 0);
        if call.search(&plain(&between), 0).is_some() || base_re.search(&between, 0).is_some() || stmt_start.search(&between, 0).is_some() {
            continue;
        }
        let indent = line.indent();
        let read = cat(&[indent, &temp, &cs(" = "), &rhs[fs..fe], &cs(";\n")]);
        let edits: Vec<Edit> = vec![
            (body[first].start, body[first].start, read),
            (line.start, line.end, cat(&[indent, lhs, &cs(" = "), &temp, slice_from(rhs, fe), &cs(";\n")])),
        ];
        let mut text = edit(source, &edits);
        let pattern = rx(&[&cs(r"(\n[ \t]*\w[\w ]*\*?\s*"), &escape(lhs), &cs(r"\s*;\n)")], 0);
        if let Some(m) = pattern.search(&text, 0) {
            let at = m[1].unwrap();
            let add = cat(&[&cs("    s32 "), &temp, &cs(";\n")]);
            text = cat(&[&text[..at], &add, &text[at..]]);
        }
        if find_text(&text, &cat(&[&cs("s32 "), &temp, &cs(";")]), 0).is_none() {
            continue;
        }
        result.push((FAMILY.to_string(), text));
        if result.len() >= LIMIT {
            break;
        }
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "global_field_load_stage.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
