//! array_pointer_local_inline.py: a pointer local set once to a global array, written as the array at each use.
use super::csource::{blank, find};
use super::{cs, escape, rx};
use crate::pyre::{Regex, MULTILINE};
use crate::scan::py_isspace;

type Text = Vec<char>;

fn grp<'a>(t: &'a [char], c: &[Option<usize>], n: usize) -> Option<&'a [char]> {
    match (c[2 * n], c[2 * n + 1]) {
        (Some(a), Some(b)) => Some(&t[a..b]),
        _ => None,
    }
}

/// `pattern.finditer(text, pos, endpos)`.
fn finditer(re: &Regex, t: &[char], pos: usize, end: usize) -> Vec<Vec<Option<usize>>> {
    let t = &t[..end.min(t.len())];
    let (mut out, mut pos, mut adv) = (vec![], pos, false);
    while let Some(c) = re.search_from(t, pos, adv) {
        let (s, e) = (c[0].unwrap(), c[1].unwrap());
        adv = e == s;
        pos = e;
        out.push(c);
    }
    out
}

fn cat(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

/// `variants(source, name)`: `[(family, source)]`, at most 8.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some((s0, s1)) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(opening) = clean[s0..s1.min(clean.len())].iter().position(|&c| c == '{').map(|i| s0 + i) else { return vec![] };
    let ident = r"[A-Za-z_]\w*";
    let setting = rx(
        &[&cs(r"^[ \t]*("), &cs(ident), &cs(r")[ \t]*=(?!=)[ \t]*(?:\([ \t]*("), &cs(ident), &cs(r")[ \t]*\*[ \t]*\)[ \t]*)?(?:&[ \t]*("),
          &cs(ident), &cs(r")[ \t]*\[[ \t]*0[ \t]*\]|("), &cs(ident), &cs(r"))[ \t]*;[ \t]*\n")],
        MULTILINE,
    );
    // groups: 1 p, 2 cast, 3 first, 4 symbol
    let mut result = vec![];
    for st in finditer(&setting, &clean, opening, s1) {
        let local = grp(&clean, &st, 1).unwrap();
        let symbol = grp(&clean, &st, 4).or_else(|| grp(&clean, &st, 3)).unwrap();
        let (st0, st1) = (st[0].unwrap(), st[1].unwrap());
        let arr_re = rx(
            &[&cs(r"^[ \t]*extern[ \t]+(?:const[ \t]+)?("), &cs(ident), &cs(r")[ \t]+"), symbol, &cs(r"[ \t]*\[[^\]]*\][ \t]*;")],
            MULTILINE,
        );
        let array = arr_re.search(&clean[..s0], 0);
        let dec_re = rx(&[&cs(r"^[ \t]*("), &cs(ident), &cs(r")[ \t]*\*[ \t]*"), local, &cs(r"[ \t]*;[ \t]*\n")], MULTILINE);
        let body = &clean[opening..s1];
        let declared = dec_re.search(body, 0);
        let (Some(array), Some(declared)) = (array, declared) else { continue };
        if local == symbol {
            continue;
        }
        let element = grp(&clean[..s0], &array, 1).unwrap();
        let own = grp(body, &declared, 1).unwrap();
        let decl = (opening + declared[0].unwrap(), opening + declared[1].unwrap());
        let mention = rx(&[&cs(r"(?<![\w.])(?<!->)"), &escape(local), &cs(r"\b")], 0);
        let uses: Vec<(usize, usize)> = mention
            .find_all(body)
            .iter()
            .map(|m| (opening + m[0].unwrap(), opening + m[1].unwrap()))
            .filter(|&(a, _)| !(decl.0 <= a && a < decl.1 || st0 <= a && a < st1))
            .collect();
        if uses.is_empty() || uses.iter().any(|&(a, _)| a < st1) {
            continue;
        }
        let l = escape(local);
        let forbid = rx(
            &[
                &cs(r"(?:(?<!&)&|\+\+|--)[ \t]*"), &l, &cs(r"\b(?![ \t]*(?:->|\[))|(?<![\w.])(?<!->)"), &l,
                &cs(r"[ \t]*(?:\+\+|--|(?:<<|>>|[-+*/%&|^])?=(?!=))"),
            ],
            0,
        );
        if forbid.search(&clean[st1..s1], 0).is_some() {
            continue;
        }
        let mut edits: Vec<(usize, usize, Text)> = vec![(decl.0, decl.1, vec![]), (st0, st1, vec![])];
        let cast_re = rx(&[&cs(r"\([ \t]*\([ \t]*("), &cs(ident), &cs(r")[ \t]*\*[ \t]*\)[ \t]*$")], 0);
        for &(a, b) in &uses {
            let pre = &clean[opening..a];
            let cast = cast_re.search(pre, 0);
            let rest_starts_paren = {
                let r = &clean[b..];
                let i = r.iter().position(|&c| !py_isspace(c)).unwrap_or(r.len());
                r.get(i) == Some(&')')
            };
            match cast {
                Some(c) if rest_starts_paren => {
                    let start = opening + c[0].unwrap();
                    let stop = b + clean[b..].iter().position(|&c| c == ')').unwrap() + 1;
                    let kind = grp(pre, &c, 1).unwrap();
                    edits.push((start, stop, if kind == element { symbol.to_vec() } else { cat(&[&cs("(("), kind, &cs(" *) "), symbol, &cs(")")]) }));
                }
                _ => edits.push((a, b, if own == element { symbol.to_vec() } else { cat(&[&cs("(("), own, &cs(" *) "), symbol, &cs(")")]) })),
            }
        }
        edits.sort();
        let mut text = source.to_vec();
        for (a, b, new) in edits.iter().rev() {
            let (a, b) = ((*a).min(text.len()), (*b).min(text.len()));
            let mut t2 = text[..a].to_vec();
            t2.extend_from_slice(new);
            t2.extend_from_slice(&text[b..]);
            text = t2;
        }
        result.push((cs("array_pointer_local_inline"), text));
    }
    result.truncate(8);
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "array_pointer_local_inline.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
