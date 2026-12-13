//! negative_offset_base.py: a pointer that is only read or written below itself, given a second pointer at the lowest of
//! those places. Domain: a decimal offset with a leading zero (`[-010]`: Python's `int(..., 0)` raises) makes `variants`
//! answer `None` (keep the Python), when that pointer is reached.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, re, slice_from, Edit};
use super::wave3_m_util::{find_ch, grp, int0, rfind_ch, span, strip};
use super::cs;

type Text = Vec<char>;

const FAMILY: &str = "negative_offset_base";
const SCALAR: &str = r"(?:unsigned\s+(?:char|short|int)|signed\s+(?:char|short|int)|[su](?:8|16|32)|char|short|int|f32|float)";
const MAXIMUM: u128 = 0x400;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// `variants(source, name)`; `None`: see the domain note at the top.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let body = part.body();
    if re(r"\b(?:asm|__asm__)\b").search(body, 0).is_some() {
        return Some(vec![]);
    }
    let mut result = vec![];
    let mut text: Text = vec!['{'];
    text.extend_from_slice(body);
    let base = part.opening;
    let declared = re(&format!(
        r"(?<=[;{{}}])(\s*)({SCALAR})\s*\*\s*({IDENT})\s*(=\s*&?\s*{IDENT}\s*)?;"
    ))
    .find_all(&text);
    for decl in declared {
        let g = |n: usize| grp(&text, &decl, n).map(|x| x.to_vec());
        let (indent0, kind, pointer, init) = (g(1).unwrap(), g(2).unwrap(), g(3).unwrap(), g(4));
        let decl_end = decl[1].unwrap();
        let p = st(&pointer);
        let below = finditer(
            &re(&format!(r"(?<![\w.>]){p}\s*\[\s*-\s*(\d+|0[xX][0-9a-fA-F]+)\s*\]")),
            &text,
            0,
            text.len(),
        );
        if below.is_empty() {
            continue;
        }
        let tail = slice_from(&text, decl_end);
        let assigned = re(&format!(r"(?<![\w.>]){p}\s*(?:=(?!=)|\+=|-=|\+\+|--)|(?:\+\+|--|(?&))\s*{p}\b(?!\s*\[)")).find_all(tail);
        let mut values: Vec<u128> = vec![];
        for h in &below {
            match int0(grp(&text, h, 1).unwrap()) {
                Err(()) => return None,
                Ok(None) => values.push(u128::MAX),
                Ok(Some(v)) => values.push(v),
            }
        }
        let distance = *values.iter().max().unwrap();
        if !(0 < distance && distance <= MAXIMUM) {
            continue;
        }
        let head = format!("{p}_head");
        if re(&format!(r"\b{head}\b")).search(&part.clean, 0).is_some() {
            continue;
        }
        let mut spans: Vec<Edit> = below
            .iter()
            .zip(&values)
            .map(|(h, v)| (base + h[0].unwrap(), base + h[1].unwrap(), cs(&format!("{head}[{}]", distance - v))))
            .collect();
        let indent_text = if indent0.contains(&'\n') { indent0.clone() } else { cs("\n    ") };
        let last = indent_text.rsplit(|&c| c == '\n').next().unwrap_or(&[]).to_vec();
        let indent = format!("\n{}", st(&last));
        let k = st(&kind);
        if init.is_some() {
            if !assigned.is_empty() {
                continue;
            }
            let at = base + decl_end;
            spans.push((at, at, cs(&format!("{indent}{k} *{head} = {p} - {distance};"))));
        } else {
            if assigned.len() != 1 {
                continue;
            }
            let start = decl_end + assigned[0][0].unwrap();
            let stop = find_ch(&text, ';', start, text.len());
            let previous = [';', '{', '}'].iter().filter_map(|&c| rfind_ch(&text, c, 0, start)).max();
            let Some(stop) = stop else { continue };
            let previous = previous.map_or(-1, |x| x as isize);
            let between = &text[((previous + 1) as usize).min(start)..start];
            if !strip(between).is_empty()
                || re(&format!(r"{p}\s*=(?!=)")).match_at(slice_from(&text, start), 0).is_none()
                || text[..start].iter().filter(|&&c| c == '{').count() as isize - text[..start].iter().filter(|&&c| c == '}').count() as isize != 1
                || below.iter().any(|h| h[0].unwrap() < stop)
            {
                continue;
            }
            let at = base + decl_end;
            spans.push((at, at, cs(&format!("{indent}{k} *{head};"))));
            spans.push((base + stop + 1, base + stop + 1, cs(&format!("{indent}{head} = {p} - {distance};"))));
        }
        let _ = span;
        result.push((cs(FAMILY), edit(source, &spans)));
    }
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "negative_offset_base.variants" => {
            let Some(r) = variants(&text(a[0]), &text(a[1])) else { return Some("ni".into()) };
            Some(list(&r, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
