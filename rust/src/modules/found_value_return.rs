//! found_value_return.py: a search's result variable, written as the returns it stands for.
//! Public: [`variants`]`(source, name)`. Python raises `TypeError` for a body whose braces never close (`close` is `None`):
//! that is handed back (`Err`, answered `ni`); everything else is answered.
use super::csource::strip;
use super::goto_structure_repairs::Arena;
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{close, finditer, group, re, re_m, rstrip, slice, span};
use super::wave21a_util::{encode, st};
use super::wave24a_util::fullmatch;
use super::{cs, escape};

type Text = Vec<char>;

pub const FAMILY: &str = "found_value_return";
const IDENT: &str = r"[A-Za-z_]\w*";
const EMPTY: &str = r"(?:NULL|0|\(\(void\s*\*\)\s*0\))";

#[derive(Debug)]
pub struct Bail;

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

pub fn variants(source: &[char], name: &[char]) -> Result<Vec<(&'static str, Text)>, Bail> {
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    let clean = &part.clean;
    let body = part.body();
    let shift = part.opening + 1;
    let Some(end_close) = close(clean, part.opening, '{', '}') else { return Err(Bail) };
    let mut arena = Arena { sts: vec![], lists: vec![] };
    let Ok(top) = arena.parse(clean, part.opening + 1, end_close - 1) else { return Ok(vec![]) };
    let mut block_lists = vec![];
    arena.blocks(top, &mut block_lists);
    let mut result = vec![];
    let decl_re = re(&format!(r"(?:^|(?<=[;{{}}]))\s*{IDENT}\s*\**\s*({IDENT})\s*;"));
    for declaration in finditer(&decl_re, body, 0, body.len()) {
        let var = group(body, &declaration, 1).to_vec();
        let v = esc(&var);
        let writes = finditer(&re(&format!(r"(?<![\w.>]){v}\s*=(?!=)\s*([^;]+);")), body, 0, body.len());
        let is_empty: Vec<bool> = writes.iter().map(|w| fullmatch(EMPTY, strip(group(body, w, 1))).is_some()).collect();
        let found: Vec<usize> = (0..writes.len()).filter(|&i| !is_empty[i]).collect();
        if found.len() != 1 || !is_empty.iter().any(|&e| e) {
            continue;
        }
        let f = &writes[found[0]];
        let fvalue = strip(group(body, f, 1)).to_vec();
        let Some(value) = fullmatch(&format!(r"(?:\(\s*void\s*\*\s*\)\s*)?({IDENT})"), &fvalue) else { continue };
        let value = group(&fvalue, &value, 1).to_vec();
        let returns = finditer(&re(&format!(r"\breturn\s+{v}\s*;")), body, 0, body.len());
        let mut known: Vec<(usize, usize)> = vec![(span(&declaration, 1).0, declaration[1].unwrap())];
        known.extend(writes.iter().map(|w| (w[0].unwrap(), w[1].unwrap())));
        known.extend(returns.iter().map(|r| (r[0].unwrap(), r[1].unwrap())));
        if returns.is_empty() {
            continue;
        }
        let mentions = finditer(&re(&format!(r"(?<![\w.>]){v}\b")), body, 0, body.len());
        if mentions.iter().any(|m| !known.iter().any(|&(a, b)| a <= m[0].unwrap() && m[0].unwrap() < b)) {
            continue;
        }
        let at = shift + f[0].unwrap();
        let mut holder: Option<(usize, usize)> = None; // (list, index)
        for &l in &block_lists {
            let stmts = &arena.lists[l];
            if let Some(i) = stmts.iter().position(|&s| {
                let s = &arena.sts[s];
                s.start <= at && at < s.end && s.kind == "simple"
            }) {
                holder = Some((l, i));
            }
        }
        let Some((hl, hi)) = holder else { continue };
        let last = &arena.sts[*arena.lists[hl][hi..].last().unwrap()];
        let end = last.end;
        let rest = slice(clean, at, end);
        let head = &clean[..part.opening];
        let from = match head.len() {
            0 => 0,
            n => (0..=n.saturating_sub(name.len())).rev().find(|&i| head[i..].starts_with(name)).unwrap_or(n - 1),
        };
        let vv = esc(&value);
        let local = re(&format!(r"[\w*]\s*\b{vv}\s*[,)]")).search(&head[from..], 0).is_some()
            || re(&format!(r"(?:^|(?<=[;{{}}]))\s*{IDENT}\s*\**\s*{vv}\s*;")).search(body, 0).is_some();
        let starts_return = slice(clean, last.start, end).starts_with(&cs("return"));
        let empty_inside = (0..writes.len()).any(|i| is_empty[i] && at <= shift + writes[i][0].unwrap() && shift + writes[i][0].unwrap() < end);
        if !local
            || empty_inside
            || !starts_return
            || re_m(r"\b(?:goto|break|continue|case|default)\b|^\s*\w+\s*:(?!:)").search(rest, 0).is_some()
            || re(&format!(r"(?<![\w.>]){vv}\s*(?:[+\-*/&|^]?=(?!=)|\+\+|--)")).search(rest, 0).is_some()
        {
            continue;
        }
        let mut edits: Vec<(usize, usize, Text)> = vec![];
        let mut spans: Vec<(usize, usize, bool)> = writes.iter().map(|w| (w[0].unwrap(), w[1].unwrap(), false)).collect();
        spans.push((declaration[0].unwrap(), declaration[1].unwrap(), true));
        for (s0, e0, is_decl) in spans {
            let (mut start, mut stop) = (s0, e0);
            if is_decl {
                let g1 = span(&declaration, 1).0;
                let seg = &body[s0..g1];
                let lead = seg.iter().take_while(|&&c| crate::scan::py_isspace(c)).count();
                start = s0 + lead;
                stop = declaration[1].unwrap();
            }
            let line = body[..start].iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1);
            let newline = body[stop..].iter().position(|&c| c == '\n').map(|i| i + stop);
            if let Some(nl) = newline {
                if rstrip(&body[line..start]).is_empty() && rstrip(&body[stop..nl]).is_empty() && strip(&body[line..start]).is_empty() && strip(&body[stop..nl]).is_empty() {
                    start = line;
                    stop = nl + 1;
                }
            }
            edits.push((shift + start, shift + stop, vec![]));
        }
        let fresh_found = cs(&format!("return {};", st(&fvalue)));
        for r in &returns {
            let rs = shift + r[0].unwrap();
            let inside = at <= rs && rs < end;
            let text = if inside {
                fresh_found.clone()
            } else if source.windows(4).any(|w| w == cs("NULL").as_slice()) {
                cs("return NULL;")
            } else {
                cs("return 0;")
            };
            edits.push((rs, shift + r[1].unwrap(), text));
        }
        result.push((FAMILY, edit(source, &edits)));
    }
    Ok(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::text;
    match name {
        "found_value_return.variants" => {
            if a.len() != 2 || a.iter().any(|x| *x == "none") {
                return Some("ni".into());
            }
            Some(match variants(&text(a[0]), &text(a[1])) {
                Ok(r) => encode(&r),
                Err(_) => "ni".into(),
            })
        }
        _ => None,
    }
}
