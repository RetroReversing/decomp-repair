//! table_sum_subscript.py: a byte table m2c reads through `index + TABLE`, written as the table's own subscript.
//! Texts are `&[char]`, every index a code-point offset.
use super::csource::{blank, find};
use super::integer_repair_support::edit;
use super::pattern_repairs::{finditer, re, re_m, rstrip, lstrip, slice, slice_from, Edit};
use super::volatile_read_inline_repairs::int0;
use super::{cs, escape};
use crate::pyre::Regex;

const FAMILY: &str = "table_sum_subscript";
const LIMIT: usize = 8;
const IDENT: &str = r"[A-Za-z_]\w*";

type Text = Vec<char>;

fn esc(t: &[char]) -> String { escape(t).iter().collect() }

/// `_reads(table)`: the two spellings of a read through the sum (the `M2C_FIELD` one, then the pointer one).
fn reads(table: &str) -> [Regex; 2] {
    let term = format!(r"(?:{IDENT}|\([^()]*\))");
    let total = format!(r"(?:(?P<index>{term})[ \t]*\+[ \t]*{table}|{table}[ \t]*\+[ \t]*(?P<other>{term}))");
    let cast = r"(?:\([ \t]*(?P<cast>u8|s8)[ \t]*\)[ \t]*)?";
    [
        re(&format!(r"{cast}M2C_FIELD[ \t]*\([ \t]*\([ \t]*{total}[ \t]*\)[ \t]*,[ \t]*(?P<type>u8|s8)[ \t]*\*[ \t]*,[ \t]*(?P<offset>0[xX][0-9A-Fa-f]+|\d+)[ \t]*\)")),
        re(&format!(r"{cast}\*[ \t]*\([ \t]*(?P<type>u8|s8)[ \t]*\*[ \t]*\)[ \t]*\([ \t]*{total}[ \t]*\)")),
    ]
}

fn named<'a>(r: &Regex, m: &[Option<usize>], n: &str) -> Option<(usize, usize)> {
    let k = *r.names.get(n)?;
    Some((m[2 * k]?, m[2 * k + 1]?))
}

/// `_table(...)`: the edits for one table. Outer `None`: Python would raise (a decimal offset with a leading zero);
/// inner `None`: no such read, or another use would change.
fn table(clean: &[char], source: &[char], decl: &[Option<usize>], lo: usize, hi: usize) -> Option<Option<Vec<Edit>>> {
    let (ts, te) = (decl[4].unwrap(), decl[5].unwrap());
    let tbl: Text = clean[ts..te].to_vec();
    let declared: Text = clean[decl[2].unwrap()..decl[3].unwrap()].to_vec();
    let t = esc(&tbl);
    let mut edits: Vec<Edit> = vec![];
    let mut types: Vec<Text> = vec![];
    for pattern in reads(&t) {
        for read in finditer(&pattern, clean, lo, hi) {
            let (rs, rend) = (read[0].unwrap(), read[1].unwrap());
            let kind: Text = { let (a, b) = named(&pattern, &read, "type").unwrap(); clean[a..b].to_vec() };
            if let Some((a, b)) = named(&pattern, &read, "cast") {
                if clean[a..b] != kind[..] { return Some(None); }
            }
            let before = rstrip(slice(clean, lo, rs));
            let after = lstrip(slice(clean, rend, hi));
            if (before.last() == Some(&'&') && !before.ends_with(&['&', '&']))
                || re(r"(?:\[|\.|->)").match_at(after, 0).is_some() { return Some(None); }
            let (a, b) = named(&pattern, &read, "index").or_else(|| named(&pattern, &read, "other")).unwrap();
            let mut index = source[a..b].to_vec();
            if let Some((oa, ob)) = named(&pattern, &read, "offset") {
                let offset = &source[oa..ob];
                if int0(offset).ok()? != 0 {
                    index.extend(cs(" + "));
                    index.extend_from_slice(offset);
                }
            }
            if !types.contains(&kind) { types.push(kind); }
            let mut rep = tbl.clone();
            rep.push('[');
            rep.extend(index);
            rep.push(']');
            edits.push((rs, rend, rep));
        }
    }
    if types.len() != 1 { return Some(None); }
    let kind = types.pop().unwrap();
    if kind != declared {
        let covered: Vec<(usize, usize)> = edits.iter().map(|(a, b, _)| (*a, *b)).collect();
        for u in re(&format!(r"\b{t}\b")).find_all(clean) {
            let (at, uend) = (u[0].unwrap(), u[1].unwrap());
            if (decl[0].unwrap() <= at && at < decl[1].unwrap()) || covered.iter().any(|&(a, b)| a <= at && at < b) { continue; }
            if lstrip(slice_from(clean, uend)).first() == Some(&'[') || rstrip(slice(clean, 0, at)).last() == Some(&'*') { return Some(None); }
        }
        edits.push((decl[2].unwrap(), decl[3].unwrap(), kind));
    }
    Some(Some(edits))
}

/// `variants(source, name)`; outer `None`: Python would raise (a decimal offset with a leading zero) or it exceeds 128 bits.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(span) = find(source, name) else { return Some(vec![]) };
    if !source.contains(&'+') { return Some(vec![]); }
    let clean = blank(source);
    let decl_re = re_m(&format!(r"^[ \t]*extern[ \t]+(char|s8|u8)[ \t]+({IDENT})[ \t]*\[[ \t]*\][ \t]*;"));
    let mut tables: Vec<Vec<Edit>> = vec![];
    for declaration in decl_re.find_all(&clean) {
        // groups: 1 = type (2, 3), 2 = table (4, 5)
        if let Some(edits) = table(&clean, source, &declaration, span.0, span.1)? { if !edits.is_empty() { tables.push(edits); } }
    }
    let mut picks: Vec<Vec<&Vec<Edit>>> = vec![];
    if tables.len() > 1 { picks.push(tables.iter().collect()); }
    for one in &tables { picks.push(vec![one]); }
    Some(picks.into_iter().take(LIMIT).map(|pick| {
        let all: Vec<Edit> = pick.into_iter().flatten().cloned().collect();
        (FAMILY.to_string(), edit(source, &all))
    }).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "table_sum_subscript.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Some(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
            None => "ni".to_string(),
        }),
        _ => None,
    }
}
