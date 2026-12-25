//! initialized_local_merge.py: initialised declarations split so the disjoint-local merge families can see them. Complete.
use super::integer_repair_support::{view, IDENT};
use super::pattern_repairs::re;
use super::wave3_m_util::{grp, span};
use super::{disjoint_local_merge_repairs, disjoint_scalar_merge};
use super::cs;

type Text = Vec<char>;

const FAMILY: &str = "initialized_local_merge";
const LIMIT: usize = 16;
const NOT_TYPES: [&str; 12] = ["return", "goto", "case", "else", "do", "break", "continue", "sizeof", "static", "const", "extern", "register"];

fn top_level_comma(text: &[char]) -> bool {
    let mut depth: i64 = 0;
    for &c in text {
        if c == '(' || c == '[' { depth += 1; }
        if c == ')' || c == ']' { depth -= 1; }
        if c == ',' && depth == 0 { return true; }
    }
    false
}

/// `split(source, name)`: the source with each block's initialised declarations split, `None` when there is none to split.
pub fn split(source: &[char], name: &[char]) -> Option<Text> {
    let part = view(source, name)?;
    let clean = &part.clean;
    let decl = re(&format!(
        r"(\s*)((?:(?:unsigned|signed|struct|union|enum)\s+)?{IDENT})((?:\s|\*)+)({IDENT})(\s*(?:=\s*([^;{{}}]+))?;)"
    ));
    let mut edits: Vec<(usize, usize, Text)> = vec![];
    let openings: Vec<usize> = (part.opening..part.end).filter(|&at| clean[at] == '{').collect();
    for opening in openings {
        let mut at = opening + 1;
        let mut run = vec![];
        loop {
            let Some(hit) = decl.match_at(clean, at) else { break };
            let ty = grp(clean, &hit, 2).unwrap();
            let first: String = ty.iter().take_while(|c| !crate::scan::py_isspace(**c)).collect();
            let init = grp(clean, &hit, 6);
            if NOT_TYPES.contains(&first.as_str()) || first == "volatile" || first == "typedef"
                || init.is_some_and(top_level_comma)
            {
                break;
            }
            at = hit[1].unwrap();
            run.push(hit);
        }
        let initialised: Vec<_> = run.iter().filter(|h| h[12].is_some()).collect();
        if initialised.is_empty() { continue; }
        let lead = grp(clean, &run[0], 1).unwrap();
        let indent: Text = match lead.iter().rposition(|&c| c == '\n') { Some(i) => lead[i + 1..].to_vec(), None => lead.to_vec() };
        let mut assignments: Text = vec![];
        for hit in initialised {
            edits.push((span(hit, 4).1, span(hit, 5).1, vec![';']));
            let (a, b) = span(hit, 6);
            let value = super::wave3_m_util::strip(&source[a..b]);
            assignments.push('\n');
            assignments.extend_from_slice(&indent);
            assignments.extend_from_slice(grp(clean, hit, 4).unwrap());
            assignments.extend(cs(" = "));
            assignments.extend_from_slice(value);
            assignments.push(';');
        }
        let end = run.last().unwrap()[1].unwrap();
        edits.push((end, end, assignments));
    }
    if edits.is_empty() { return None; }
    edits.sort_by(|x, y| (y.0, y.1).cmp(&(x.0, x.1)));
    let mut source = source.to_vec();
    for (start, end, text) in edits {
        let mut out = source[..start].to_vec();
        out.extend_from_slice(&text);
        out.extend_from_slice(&source[end..]);
        source = out;
    }
    Some(source)
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(plain) = split(source, name) else { return vec![] };
    let mut children: Vec<Text> = disjoint_local_merge_repairs::text_order(&plain, name).into_iter().map(|(_, c)| c).collect();
    children.extend(disjoint_scalar_merge::variants(&plain, name).into_iter().map(|(_, c)| c));
    let mut seen: Vec<Text> = vec![];
    for c in children {
        if !seen.contains(&c) { seen.push(c); }
    }
    seen.into_iter().filter(|c| *c != plain).take(LIMIT).map(|c| (FAMILY.to_string(), c)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "initialized_local_merge.split" => Some(opt(split(&text(a[0]), &text(a[1])), |t| s(&t))),
        "initialized_local_merge.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
