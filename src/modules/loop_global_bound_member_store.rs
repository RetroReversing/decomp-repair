//! loop_global_bound_member_store.py: a loop bound m2c copied out of a global read from the global again, with the
//! loop's byte-offset stores written as members of a one-word record and an unsigned counter of the loop's own.
//! `variants(source, name, header='')` (`header` is unused by the Python too).
use super::csource::{find_char, sub};
use super::integer_repair_support::{view, IDENT};
use super::pattern_repairs::{close, finditer, group, re, re_m, slice, slice_from, span, splice, Edit};
use super::cs;
use std::collections::BTreeSet;

type Text = Vec<char>;
const FAMILY: &str = "loop_global_bound_member_store";
const LIMIT: usize = 4;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let (clean, lo, hi) = (&part.clean, part.opening + 1, part.end.saturating_sub(1));
    let region = slice(clean, lo, hi);
    let store_re = re(&format!(
        r"\*\s*\(\s*\(\s*(s32|u32|s16|u16|int)\s*\*\s*\)\s*\(\s*\(\s*\(\s*char\s*\*\s*\)\s*\(\s*&\s*({IDENT})\s*\)\s*\)\s*\+\s*({IDENT})\s*\)\s*\)\s*([|&^+-]?=)(?!=)"
    ));
    let for_re = re(&format!(r"\bfor\s*\(\s*({IDENT})\s*=\s*0\s*;\s*\1\s*<\s*({IDENT})\s*;\s*\1\s*\+\+\s*\)"));
    let mut out = vec![];
    for lp in finditer(&for_re, region, 0, region.len()) {
        let at = lo + lp[0].unwrap();
        let (counter, bound) = (group(region, &lp, 1).to_vec(), group(region, &lp, 2).to_vec());
        let pre = slice(clean, lo, at);
        let decl_re = re_m(&format!(
            r"^[ \t]*(?:u8|u16|u32|s32|int|unsigned int)\s+{}\s*=\s*({IDENT})\s*;[ \t]*\n",
            st(&bound)
        ));
        let Some(decl) = finditer(&decl_re, pre, 0, pre.len()).pop() else { continue };
        let glob = group(pre, &decl, 1).to_vec();
        let (start, stop) = (lo + decl[0].unwrap(), lo + decl[1].unwrap());
        if re_m(&format!(r"^[ \t]*[\w \t*]*\b{}\s*[;=\[]", st(&glob))).search(region, 0).is_some() || glob == counter || glob == bound {
            continue;
        }
        let Some(bo) = re(r"\s*\{").match_at(clean, lo + lp[1].unwrap()) else { continue };
        let body_start = bo[1].unwrap();
        let Some(body_end) = close(clean, body_start - 1, '{', '}') else { continue };
        let mentions = finditer(&re(&format!(r"(?<![\w.>]){}\b", st(&bound))), region, 0, region.len()).len();
        if mentions != 2 {
            continue;
        }
        let body = slice(clean, body_start, body_end - 1);
        let stores = finditer(&store_re, clean, body_start, body_end - 1);
        if stores.is_empty() || re(r"\bvolatile\b").search(body, 0).is_some() {
            continue;
        }
        let calls = sub(&re(r"\(\s*(?:\w+\s*)+\**\s*\)"), body, &[' ']);
        let g = st(&glob);
        if re(&format!(r"\b(?!(?:if|while|for|switch|sizeof)\b){IDENT}\s*\(")).search(&calls, 0).is_some()
            || re(&format!(r"\b{g}\s*(?:[-+*/|&^]?=(?!=)|\+\+|--)|(?&)\s*{g}\b")).search(body, 0).is_some()
        {
            continue;
        }
        let (ns, ne) = span(&lp, 2);
        let mut edits: Vec<Edit> = vec![(start, stop, vec![]), (lo + ns, lo + ne, glob.clone())];
        let mut kinds: BTreeSet<(String, String)> = BTreeSet::new();
        for store in &stores {
            let ty = st(group(clean, store, 1));
            let mut cap: Vec<char> = ty.chars().collect();
            // `str.capitalize()` of an ASCII word: first upper, rest lower
            cap[0] = cap[0].to_ascii_uppercase();
            let word = format!("RepairWord{}", cap.iter().collect::<String>());
            kinds.insert((word.clone(), ty));
            let (sym, off) = (st(group(clean, store, 2)), st(group(clean, store, 3)));
            edits.push((store[0].unwrap(), store[8].unwrap(), cs(&format!("(({word} *) (((char *) (&{sym})) + {off}))->w "))));
        }
        let cdecl = re_m(&format!(r"^[ \t]*(?:long|s32|int|signed int)\s+{}\s*;", st(&counter))).search(region, 0);
        let block_open = (lo..start.min(clean.len())).rev().find(|&i| clean[i] == '{');
        if let (Some(cd), Some(bopen)) = (&cdecl, block_open) {
            if lo + cd[0].unwrap() < bopen {
                let tail = slice(clean, body_end, hi);
                if let Some(later) = re(&format!(r"(?<![\w.>]){}\b", st(&counter))).search(tail, 0) {
                    let pos = body_end + later[0].unwrap();
                    if re(&format!(r"{}\s*=(?!=)", st(&counter))).match_at(slice_from(clean, pos), 0).is_none() {
                        continue;
                    }
                }
                let line = (find_char(clean, '\n', bopen) + 1) as usize;
                let rest = slice_from(clean, line);
                let n = rest.iter().take_while(|&&c| c == ' ' || c == '\t').count();
                let mut ins = rest[..n].to_vec();
                ins.extend(cs(&format!("u32 {};\n", st(&counter))));
                edits.push((line, line, ins));
            }
        }
        edits.sort_by(|a, b| b.0.cmp(&a.0));
        let mut text = splice(source.to_vec(), &edits);
        let mut typedefs = String::new();
        for (word, kind) in &kinds {
            if re(&format!(r"\b{word}\b")).search(source, 0).is_none() {
                typedefs.push_str(&format!("typedef struct {{ {kind} w; }} {word};\n"));
            }
        }
        // `source.rfind(name, 0, part.opening)`
        let nm = name.len();
        let found = (0..=part.opening.saturating_sub(nm)).rev().find(|&i| i + nm <= part.opening && source[i..i + nm] == *name)?;
        let head = text[..found.min(text.len())].iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1);
        let mut t2 = text[..head].to_vec();
        t2.extend(cs(&typedefs));
        t2.extend_from_slice(&text[head..]);
        text = t2;
        out.push((cs(FAMILY), text));
        if out.len() >= LIMIT {
            break;
        }
    }
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    match name {
        "loop_global_bound_member_store.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Some(v) => list(&v, |(f, t)| tuple(&[s(f), s(t)])),
            None => "ni".into(),
        }),
        _ => None,
    }
}
