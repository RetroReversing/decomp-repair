//! array_index_from_one.py: a local array declared one element larger and indexed from 1. `None` (keep the Python): an
//! array subscript literal beyond 128 bits (Python's big integers). Index texts are matched as ASCII digits/words like the
//! engine's `\d`/`\w`.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, re, re_m, slice, slice_from, Edit};
use super::wave3_m_util::{fullmatch, grp, span};
use super::{cs, escape};

type Text = Vec<char>;

const FAMILY: &str = "array_index_from_one";
const LIMIT: usize = 4;
const NOT_TYPE: [&str; 6] = ["return", "goto", "else", "case", "extern", "typedef"];

fn strip(t: &[char]) -> &[char] { super::csource::strip(t) }

/// `_python_index_end(clean, at)`.
fn index_end(clean: &[char], mut at: usize) -> isize {
    let mut depth = 1i64;
    while at < clean.len() && depth != 0 {
        depth += match clean[at] { '[' => 1, ']' => -1, _ => 0 };
        at += 1;
    }
    if depth == 0 { at as isize - 1 } else { -1 }
}

fn lstrip_len(t: &[char]) -> usize { t.len() - super::pattern_repairs::lstrip(t).len() }

/// `variants(source, name, asm='')`.
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let clean = &part.clean;
    let body = slice(clean, part.opening, part.end);
    if re_m(r"\b(?:volatile|asm|__asm__)\b|^\s*#").search(body, 0).is_some() { return Some(vec![]); }
    if !asm.is_empty() && re(r"\(\s*\$sp\s*\)|\$sp\s*,").search(asm, 0).is_none() { return Some(vec![]); }
    let decl_re = re_m(&format!(r"^([ \t]*)((?:(?:unsigned|signed|struct|const)\s+)*{IDENT})\s+({IDENT})\s*\[\s*(\d+)\s*\]\s*;"));
    let mut out = vec![];
    for decl in finditer(&decl_re, clean, part.opening + 1, part.end) {
        let kind = grp(clean, &decl, 2).unwrap();
        let array = grp(clean, &decl, 3).unwrap();
        let count_s: String = grp(clean, &decl, 4).unwrap().iter().collect();
        let last = kind.split(|&c| crate::scan::py_isspace(c)).filter(|w| !w.is_empty()).last().unwrap_or(&[]).iter().collect::<String>();
        let count: u128 = match count_s.parse() { Ok(v) => v, Err(_) => { if NOT_TYPE.contains(&last.as_str()) { continue; } return None; } };
        if NOT_TYPE.contains(&last.as_str()) || count < 1 || count > 64 { continue; }
        let dend = decl[1].unwrap();
        let a: String = escape(array).iter().collect();
        let uses = finditer(&re(&format!(r"(?<![\w.>]){a}\b")), slice(clean, dend, part.end), 0, part.end);
        let (c4s, c4e) = span(&decl, 4);
        let mut edits: Vec<Edit> = vec![(c4s, c4e, cs(&(count + 1).to_string()))];
        let mut ok = !uses.is_empty();
        for u in &uses {
            let start = dend + u[0].unwrap();
            let rest = slice_from(clean, dend + u[1].unwrap());
            let after = super::pattern_repairs::lstrip(rest);
            let before = super::pattern_repairs::rstrip(slice(clean, 0, start));
            let ends = |p: &str| before.len() >= p.chars().count() && before[before.len() - p.chars().count()..].iter().copied().eq(p.chars());
            if after.first() != Some(&'[') || ends("sizeof(") || ends("sizeof") { ok = false; break; }
            let open_at = dend + u[1].unwrap() + lstrip_len(rest);
            let close = index_end(clean, open_at + 1);
            if close < 0 { ok = false; break; }
            let close = close as usize;
            let index = strip(slice(clean, open_at + 1, close));
            let digits = fullmatch(&[&cs(r"\d+")], 0, index).is_some();
            let hex = fullmatch(&[&cs(r"0[xX][0-9a-fA-F]+")], 0, index).is_some();
            let repl: Text = if digits {
                let v: u128 = index.iter().collect::<String>().parse().ok()?;
                cs(&(v + 1).to_string())
            } else if hex {
                let v = u128::from_str_radix(&index[2..].iter().collect::<String>(), 16).ok()?;
                cs(&(v + 1).to_string())
            } else if fullmatch(&[&cs(r"\w+")], 0, index).is_some() {
                let mut t = index.to_vec();
                t.extend(cs(" + 1"));
                t
            } else {
                let mut t = cs("(");
                t.extend_from_slice(index);
                t.extend(cs(") + 1"));
                t
            };
            edits.push((open_at + 1, close, repl));
        }
        if ok { out.push((cs(FAMILY), edit(source, &edits))); }
    }
    out.truncate(LIMIT);
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "array_index_from_one.variants" => Some(variants(&text(a[0]), &text(a[1]), &text(a[2])).map_or("ni".into(), |r| list(&r, |(f, t)| tuple(&[s(f), s(t)])))),
        _ => None,
    }
}
