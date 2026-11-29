//! array_index_cursor.py: a fill loop's `A[i] = v; i++;` written as the cursor the game stepped.
//! Complete for every `str` argument; `dispatch` answers `ni` for anything else.
use super::integer_repair_support::{edit, view, IDENT};
use super::invariant_shift_local::loops;
use super::lockstep_cursor_index::{depths, steps, writes};
use super::pattern_repairs::{finditer, group, re, slice, span, Edit};
use super::wave3_m_util::sub;
use super::cs;

type Text = Vec<char>;
const FAMILY: &str = "array_index_cursor";

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let mut context: Text = clean.clone();
    context.push('\n');
    context.extend(sub(&super::rx(&[&cs(r"/\*.*?\*/|//[^\n]*")], crate::pyre::DOTALL), &cs(" "), header, 0));
    let hit_re = re(&format!(r"(?<![\w.])(?P<a>{IDENT})\s*\[\s*(?P<i>{IDENT})\s*\]\s*=(?!=)\s*(?P<e>[^;{{}}]+?)\s*;"));
    let mut out = vec![];
    for (start, opening, closing, stop) in loops(clean, part.opening + 1, part.end) {
        let body = slice(clean, opening + 1, closing);
        let d = depths(body);
        for hit in finditer(&hit_re, body, 0, body.len()) {
            if d[hit[0].unwrap()] != 0 { continue; }
            let st = |m: &[Option<usize>], k: usize| -> Text { group(body, m, k).to_vec() };
            let (array, counter, value) = (st(&hit, 1), st(&hit, 2), st(&hit, 3));
            let (a, c): (String, String) = (array.iter().collect(), counter.iter().collect());
            if re(&format!(r"\b{c}\b")).search(&value, 0).is_some() || re(&format!(r"\b{a}\b")).search(&value, 0).is_some() { continue; }
            let declared = re(&format!(r"\bextern\s+(?:const\s+)?((?:unsigned\s+)?\w+)\s+{a}\s*\[")).search(&context, 0);
            let Some(declared) = declared else { continue };
            if re(&format!(r"\b{a}\b")).find_all(slice(clean, start, stop)).len() != 1 { continue; }
            let st_ = steps(clean, opening + 1, closing, &counter);
            if st_.len() != 1 || st_[0].2 != cs("1") || writes(slice(clean, start, stop), &counter) != 1 { continue; }
            let mut word = "cursor".to_string();
            while re(&format!(r"\b{word}\b")).search(&context, 0).is_some() { word.push('_'); }
            let before = slice(clean, part.opening, start);
            let wr = finditer(&re(&format!(r"(?<![\w+*]){c}\s*(?:\+\+|--|(?:[-+*/%&|^]|<<|>>)?=(?!=))")), before, 0, before.len());
            let zero = match wr.last() {
                Some(w) => re(&format!(r"{c}\s*=\s*0\s*;")).match_at(slice(clean, part.opening + w[0].unwrap(), clean.len()), 0).is_some(),
                None => false,
            };
            let origin = if zero { a.clone() } else { format!("{a} + {c}") };
            let at = opening + 1 + hit[0].unwrap();
            let end = opening + 1 + hit[1].unwrap();
            let semicolon = re(r"\s*;").match_at(slice(clean, stop, clean.len()), 0);
            let finish = stop + semicolon.map_or(0, |m| m[1].unwrap());
            let ty: String = slice(&context, declared[2].unwrap(), declared[3].unwrap()).iter().collect();
            let val: String = value.iter().collect();
            let edits: Vec<Edit> = vec![
                (at, end, cs(&format!("*{word}++ = {val};"))),
                (start, start, cs(&format!("{{ {ty} *{word} = {origin}; "))),
                (finish, finish, cs(" }")),
            ];
            out.push((FAMILY.to_string(), edit(source, &edits)));
        }
    }
    let _ = span;
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    use super::wave13a_args::{is_ffi, str_arg};
    match name {
        "array_index_cursor.variants" => {
            let ffi = is_ffi(a);
            if a.len() < 2 || a.len() > 3 { return Some("ni".into()); }
            let (Some(source), Some(fname)) = (str_arg(a[0], ffi), str_arg(a[1], ffi)) else { return Some("ni".into()) };
            let header = match a.get(2) { Some(h) => match str_arg(h, ffi) { Some(h) => h, None => return Some("ni".into()) }, None => vec![] };
            Some(list(&variants(&source, &fname, &header), |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
