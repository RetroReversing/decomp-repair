//! slot_row_index.py: a loop's slot offset and slot pointer written back as the slot's index into the tables. `None`
//! where Python raises (`int(text, 0)` of a literal with leading zeros, or a zero scale reaching `width % scale`).
use super::csource::{blank, find};
use super::pattern_repairs::{close, finditer, group, py_int, re, re_m, span};
use super::wave3_m_util::strip;
use super::{cs, escape};

type Text = Vec<char>;
const FAMILY: &str = "slot_row_index";
const IDENT: &str = r"[A-Za-z_]\w*";
const NUM: &str = r"(?:0[xX][0-9a-fA-F]+|\d+)";

fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn esc(t: &[char]) -> String {
    st(&escape(t))
}

/// `int(text, 0)`; `None` when Python raises or the number is huge.
fn int0(t: &[char]) -> Option<i128> {
    match super::wave3_m_util::int0(t) {
        Ok(Some(v)) => i128::try_from(v).ok(),
        _ => None,
    }
}

fn statement_line(source: &[char], start: usize, end: usize) -> (usize, usize) {
    let left = super::csource::rfind_char(source, '\n', start) + 1;
    let right = match source[end.min(source.len())..].iter().position(|&c| c == '\n') {
        Some(p) => end + p + 1,
        None => source.len(),
    };
    let left = left as usize;
    if strip(&source[left..start]).is_empty() && strip(&source[end..right]).is_empty() {
        (left, right)
    } else {
        (start, end)
    }
}

/// `_names(body, name)`: the match spans of `name` in the body that are not its declaration.
fn names(body: &[char], name: &[char]) -> Vec<(usize, usize)> {
    let e = esc(name);
    let declared = re_m(&format!(r"^[ \t]*[\w ]+?[ \t]+\**[ \t]*{e}[ \t]*;"));
    finditer(&re(&format!(r"(?<![\w.>]){e}\b")), body, 0, body.len())
        .into_iter()
        .map(|m| (m[0].unwrap(), m[1].unwrap()))
        .filter(|&(s, _)| {
            let line = super::csource::rfind_char(body, '\n', s) + 1;
            declared.match_at(body, line as usize).is_none()
        })
        .collect()
}

fn squash(t: &[char]) -> Text {
    t.iter().copied().filter(|&c| !crate::scan::py_isspace(c)).collect()
}

fn apply(source: &[char], edits: &[(usize, usize, Text)]) -> Text {
    let mut sorted = edits.to_vec();
    sorted.sort();
    let mut text = source.to_vec();
    for (a, b, new) in sorted.iter().rev() {
        let mut o = text[..(*a).min(text.len())].to_vec();
        o.extend_from_slice(new);
        if *b < text.len() {
            o.extend_from_slice(&text[*b..]);
        }
        text = o;
    }
    text
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(sp) = find(source, name) else { return Some(vec![]) };
    let clean = blank(source);
    let Some(opening) = (sp.0..sp.1.min(clean.len())).find(|&i| clean[i] == '{') else { return Some(vec![]) };
    let Some(end) = close(&clean, opening, '{', '}') else { return Some(vec![]) };
    if clean[opening..end].contains(&'#') {
        return Some(vec![]);
    }
    let body = &clean[opening..end];
    let mut out: Vec<(String, Text)> = vec![];
    let offset_re = re(&format!(r"(?<![\w.>])({IDENT})\s*=(?!=)\s*({IDENT})\s*\*\s*({NUM})\s*;"));
    let loop_re = re(r"\b(?:for|while|do)\b");
    for offset in finditer(&offset_re, body, 0, body.len()) {
        let (off, x) = (group(body, &offset, 1).to_vec(), group(body, &offset, 2).to_vec());
        let scale = int0(group(body, &offset, 3))?;
        let o = esc(&off);
        let assigned = re(&format!(r"(?<![\w.>]){o}\s*=(?!=)")).find_all(body).len();
        let after = &body[offset[1].unwrap()..];
        if assigned != 1 || loop_re.search(after, 0).is_none() {
            continue;
        }
        let mut edits = vec![statement_line(source, opening + offset[0].unwrap(), opening + offset[1].unwrap())];
        let mut replacements: Vec<(usize, usize, Text)> = vec![];
        let pointer_re = re(&format!(
            r"(?<![\w.>])({IDENT})\s*=(?!=)\s*(?:\(\s*[\w ]+?\s*\*+\s*\)\s*\(\s*\(\s*char\s*\*\s*\)\s*({IDENT})\s*\+\s*{o}\s*\)|{o}\s*\+\s*&\s*({IDENT}))\s*;"
        ));
        let pointer = pointer_re.search(after, 0);
        let mut tab: Text = vec![];
        if let Some(p) = &pointer {
            let ps = group(after, p, 1).to_vec();
            tab = if p[4].is_some() { group(after, p, 2).to_vec() } else { group(after, p, 3).to_vec() };
            let start = opening + offset[1].unwrap() + p[0].unwrap();
            let uses = names(body, &ps);
            let pe = esc(&ps);
            let deref: Vec<(usize, usize)> = finditer(&re(&format!(r"(?<![*\w)])\*\s*{pe}\b")), body, 0, body.len())
                .into_iter()
                .map(|m| (m[0].unwrap(), m[1].unwrap()))
                .filter(|&(_, e)| uses.iter().any(|u| u.0 + ps.len() == e))
                .collect();
            let assigns = re(&format!(r"(?<![\w.>]){pe}\s*=(?!=)")).find_all(body).len();
            if uses.len() != deref.len() + 1 || assigns != 1 {
                continue;
            }
            edits.push(statement_line(source, start, start + p[1].unwrap() - p[0].unwrap()));
            for (a, b) in deref {
                let mut t = tab.clone();
                t.push('[');
                t.extend_from_slice(&x);
                t.push(']');
                replacements.push((opening + a, opening + b, t));
            }
        }
        let row_re = re(&format!(
            r"\*\s*\(\s*([\w ]+?\s*\*+)\s*\)\s*\(\s*\(\s*char\s*\*\s*\)\s*({IDENT})\s*\+\s*({IDENT})\s*\*\s*({NUM})\s*\+\s*{o}\s*\)"
        ));
        let mut rows: Vec<(Vec<Option<usize>>, Vec<Option<usize>>, i128)> = vec![];
        let clean_before = &clean[..opening];
        for row in finditer(&row_re, body, 0, body.len()) {
            let arr = group(body, &row, 2);
            let decl_re = re_m(&format!(r"^[ \t]*extern\s+([^;()\[\]]*?)\s*(?<![\w])({})\s*\[\s*\]\s*;", esc(arr)));
            let declared = decl_re.search(clean_before, 0);
            let width = int0(group(body, &row, 4))?;
            let Some(declared) = declared else { continue };
            if scale == 0 {
                return None;
            }
            if width % scale != 0 {
                continue;
            }
            let mut ty = squash(group(clean_before, &declared, 1));
            ty.push('*');
            if squash(group(body, &row, 1)) != ty {
                continue;
            }
            rows.push((row, declared, width / scale));
        }
        let mentions = names(body, &off).len();
        let covered = 1
            + match &pointer {
                Some(p) => {
                    let seg = &body[p[0].unwrap() + offset[1].unwrap()..p[1].unwrap() + offset[1].unwrap()];
                    re(&format!(r"(?<![\w.>]){o}\b")).find_all(seg).len()
                }
                None => 0,
            }
            + rows.len();
        if pointer.is_none() && rows.is_empty() {
            continue;
        }
        if mentions != covered {
            continue;
        }
        let mut arrays: Vec<Text> = vec![];
        for (row, _, _) in &rows {
            let a = group(body, row, 2).to_vec();
            if !arrays.contains(&a) {
                arrays.push(a);
            }
        }
        if arrays.iter().any(|arr| {
            re(&format!(r"(?<![\w.>]){}\b", esc(arr))).find_all(body).len() != rows.iter().filter(|r| group(body, &r.0, 2) == &arr[..]).count()
        }) {
            continue;
        }
        for (row, _, _) in &rows {
            let mut t = group(body, row, 2).to_vec();
            t.push('[');
            t.extend_from_slice(group(body, row, 3));
            t.extend(cs("]["));
            t.extend_from_slice(&x);
            t.push(']');
            replacements.push((opening + row[0].unwrap(), opening + row[1].unwrap(), t));
        }
        let mut shapes: Vec<(Text, usize)> = vec![]; // (array, index into rows of the last row naming it)
        for (i, (row, _, _)) in rows.iter().enumerate() {
            let a = group(body, row, 2).to_vec();
            match shapes.iter().position(|s| s.0 == a) {
                Some(k) => shapes[k].1 = i,
                None => shapes.push((a, i)),
            }
        }
        for (_, i) in shapes {
            let (_, declared, length) = &rows[i];
            let whole = &clean_before[declared[0].unwrap()..declared[1].unwrap()];
            let sq = re(r"\[\s*\]\s*;");
            let new = super::csource::sub(&sq, whole, &cs(&format!("[][{length}];")));
            replacements.push((declared[0].unwrap(), declared[1].unwrap(), new));
        }
        let mut all: Vec<(usize, usize, Text)> = edits.iter().map(|&(a, b)| (a, b, vec![])).collect();
        all.extend(replacements);
        let text = apply(source, &all);
        let item = (FAMILY.to_string(), text);
        if item.1 != source && !out.contains(&item) {
            out.push(item);
        }
    }
    let _ = span;
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "slot_row_index.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Some(v) => list(&v, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])),
            None => "ni".into(),
        }),
        _ => None,
    }
}
