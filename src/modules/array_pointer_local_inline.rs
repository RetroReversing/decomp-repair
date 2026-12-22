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
                &cs(r"(?:(?&)|\+\+|--)[ \t]*"), &l, &cs(r"\b(?![ \t]*(?:->|\[))|(?<![\w.])(?<!->)"), &l,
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
    result.extend(element_pointers(source, &clean, s0, opening, s1));
    result.truncate(8);
    result
}

/// `p = SYM + i;` or `p = &SYM[i];`, `p` only read through: each `*p` is `SYM[i]` and `p[k]` is `SYM[i + k]`. cse
/// then makes the element's address itself, which takes the index's register where a user pointer took another (three
/// in-place matrix column scales, KMC GCC 2.7.2: 45 -> 0).
fn element_pointers(source: &[char], clean: &[char], s0: usize, opening: usize, s1: usize) -> Vec<(Text, Text)> {
    let id = r"[A-Za-z_]\w*";
    let text = |t: &[char]| -> String { t.iter().collect() };
    let setting = rx(&[&cs(&format!(r"^[ \t]*({id})[ \t]*=[ \t]*(?:({id})[ \t]*\+[ \t]*({id})|&[ \t]*({id})[ \t]*\[[ \t]*({id})[ \t]*\])[ \t]*;[ \t]*\n"))], MULTILINE);
    let mut out = vec![];
    for st in finditer(&setting, clean, opening, s1) {
        let local = text(grp(clean, &st, 1).unwrap());
        let symbol = text(grp(clean, &st, 2).or_else(|| grp(clean, &st, 4)).unwrap());
        let index = text(grp(clean, &st, 3).or_else(|| grp(clean, &st, 5)).unwrap());
        let (st0, st1) = (st[0].unwrap(), st[1].unwrap());
        let e = |n: &str| -> String { escape(&cs(n)).iter().collect() };
        let has = |p: String, hay: &[char]| rx(&[&cs(&p)], MULTILINE).search(hay, 0).is_some();
        // the base is an array of the pointer's own element type, the index no array
        let array = format!(r"^[ \t]*extern[ \t]+(?:const[ \t]+)?({id})[ \t]+{}[ \t]*\[[^\]]*\][ \t]*;", e(&symbol));
        let Some(array) = rx(&[&cs(&array)], MULTILINE).search(&clean[..s0], 0) else { continue };
        let element = text(grp(&clean[..s0], &array, 1).unwrap());
        let declaration = format!(r"^[ \t]*({id})[ \t]*\*[ \t]*{}[ \t]*;[ \t]*\n", e(&local));
        let body = &clean[opening..s1];
        let Some(declared) = rx(&[&cs(&declaration)], MULTILINE).search(body, 0) else { continue };
        if text(grp(body, &declared, 1).unwrap()) != element || local == index {
            continue;
        }
        let decl = (opening + declared[0].unwrap(), opening + declared[1].unwrap());
        let mention = rx(&[&cs(&format!(r"(?<![\w.>]){}(?!\w)", e(&local)))], 0);
        let uses: Vec<usize> = mention.find_all(body).iter().map(|m| opening + m[0].unwrap()).filter(|&a| !(decl.0 <= a && a < decl.1 || st0 <= a && a < st1)).collect();
        if uses.is_empty() || uses.iter().any(|&a| a < st1) {
            continue;
        }
        let last = *uses.last().unwrap();
        // the index keeps its value while the pointer is in use
        let written = format!(r"(?<![\w.>]){i}\s*(?:\+\+|--|(?:<<|>>|[-+*/%&|^])?=(?!=))|(?:\+\+|--|(?<!&)&)\s*{i}(?!\w)", i = e(&index));
        if has(written, &clean[st1..(last + local.len()).min(s1)]) {
            continue;
        }
        let mut edits: Vec<(usize, usize, Text)> = vec![(decl.0, decl.1, vec![]), (st0, st1, vec![])];
        let through = rx(&[&cs(r"\*[ \t]*$")], 0);
        let subscript = rx(&[&cs(r"^\[[ \t]*(\d+)[ \t]*\]")], 0);
        let readable = uses.iter().all(|&a| {
            let b = a + local.len();
            if let Some(k) = subscript.match_at(&clean[b..s1], 0) {
                let at = text(&clean[b..s1][k[2].unwrap()..k[3].unwrap()]);
                let new = if at == "0" { format!("{symbol}[{index}]") } else { format!("{symbol}[{index} + {at}]") };
                edits.push((a, b + k[1].unwrap(), cs(&new)));
                return true;
            }
            let before = &clean[opening..a];
            let Some(star) = through.search(before, 0) else { return false };
            let from = opening + star[0].unwrap();
            // `x * p` multiplies, `**p` reads through what the element holds
            let lead = clean[opening..from].iter().rev().find(|c| !c.is_whitespace()).copied().unwrap_or(';');
            if lead.is_alphanumeric() && !has(r"\breturn\s*$".to_string(), &clean[opening..from]) || matches!(lead, '_' | ']' | '*') {
                return false;
            }
            edits.push((from, b, cs(&format!("{symbol}[{index}]"))));
            true
        });
        if !readable {
            continue;
        }
        // `)` before the star is a cast's or a condition's; the judge rejects the rare product `(a) *p`
        edits.sort();
        let mut child = source.to_vec();
        for (a, b, new) in edits.iter().rev() {
            child.splice(*a..*b, new.iter().copied());
        }
        out.push((cs("array_pointer_local_inline"), child));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "array_pointer_local_inline.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_element_pointer_becomes_the_subscript() {
        let src = "extern f32 D[];\nvoid f(f32 *o, s32 i) {\n    f32 *tv;\n    tv = D + i;\n    o[1] *= *tv;\n    o[4] *= tv[1];\n}\n";
        let out = variants(&cs(src), &cs("f"));
        assert_eq!(out.len(), 1);
        let t: String = out[0].1.iter().collect();
        assert!(t.contains("o[1] *= D[i];") && t.contains("o[4] *= D[i + 1];") && !t.contains("tv"), "{t}");
        for bad in [src.replace("o[4] *= tv[1];", "i++;\n    o[4] *= *tv;"), src.replace("o[4] *= tv[1];", "g(tv);"), src.replace("*= *tv;", "*= 2 * tv[0] * *tv;").replace("2 * tv[0] * *tv", "o[0] * *tv + x * tv")] {
            assert!(variants(&cs(&bad), &cs("f")).is_empty(), "{bad}");
        }
    }
}
