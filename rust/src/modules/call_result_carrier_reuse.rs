//! call_result_carrier_reuse.py: a call's result written back into the variable its argument was computed from.
//! `roots` (a Python `set` iterated in hash order) is walked in sorted order here; two qualifying roots in one call
//! are the only case where Python's own order varies from run to run. A declaration on the very last line with no
//! newline after it (`clean.find('\n')` is -1, which makes Python slice oddly) is handed back (`None` from `variants`).
use super::csource::{find_char, rfind_char, strip};
use super::integer_repair_support::{edit, locals_for, refs, view, Decl, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, slice, slice_from, span, Edit};
use super::{cs, escape};
use std::collections::BTreeSet;

const FAMILY: &str = "call_result_carrier_reuse";
const LIMIT: usize = 4;

type Text = Vec<char>;

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn s(t: &str) -> Text {
    t.chars().collect()
}

/// `INTEGER.match(text)`: `^(?:s|u)(?:8|16|32)$`.
fn integer(t: &[char]) -> bool {
    let w: String = t.iter().collect();
    matches!(w.as_str(), "s8" | "s16" | "s32" | "u8" | "u16" | "u32")
}

fn idents(t: &[char]) -> BTreeSet<Text> {
    re(&format!(r"\b({IDENT})\b")).find_all(t).iter().map(|m| group(t, m, 1).to_vec()).collect()
}

/// `variants(source, name)`; `None` for the hand-back case described above.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let mut out: Vec<(String, Text)> = vec![];
    let Some(part) = view(source, name) else { return Some(out) };
    if re(r"\b(?:volatile|asm|__asm__)\b").search(part.body(), 0).is_some() {
        return Some(out);
    }
    let clean = &part.clean;
    let decl_list = locals_for(&part);
    let decl_of = |n: &[char]| -> Option<&Decl> { decl_list.iter().rev().find(|d| d.name(&part) == n) };
    let names: BTreeSet<Text> = decl_list.iter().map(|d| d.name(&part).to_vec()).collect();
    let call_re = re_m(&format!(r"^[ \t]*({IDENT})[ \t]*=[ \t]*({IDENT})[ \t]*\(([^;{{}}]*)\)[ \t]*;"));
    let after = re(r"\s*(?:=(?!=)|\+\+|--|[-+*/%&|^]=)");
    for call in finditer(&call_re, clean, part.opening + 1, part.end) {
        let (result, callee) = (group(clean, &call, 1), group(clean, &call, 2));
        let Some(rd) = decl_of(result) else { continue };
        if decl_of(callee).is_some() || !integer(strip(rd.type_(&part))) {
            continue;
        }
        let mentions = refs(&part, rd);
        if mentions.is_empty()
            || mentions[0].0 != span(&call, 1).0
            || mentions[1..].iter().any(|&(_, e)| after.match_at(slice_from(clean, e), 0).is_some())
        {
            continue;
        }
        let args = group(clean, &call, 3);
        let carriers: Vec<Text> = idents(args).into_iter().filter(|c| names.contains(c) && c != result).collect();
        for carrier in carriers {
            let assign = re_m(&format!(r"^[ \t]*{}[ \t]*=[ \t]*([^;{{}}]+);", esc(&carrier)));
            let head = slice(clean, 0, call[0].unwrap());
            let sets: Vec<Vec<Option<usize>>> = assign.find_all(head).into_iter().filter(|m| m[0].unwrap() > part.opening).collect();
            let cd = decl_of(&carrier).unwrap();
            let later = refs(&part, cd).iter().any(|&(st, _)| st > call[1].unwrap());
            if sets.len() != 1 || later {
                continue;
            }
            let define = &sets[0];
            let expr = group(head, define, 1);
            let roots: Vec<Text> = idents(expr).into_iter().filter(|r| names.contains(r) && *r != carrier && r != result).collect();
            for root in roots {
                let rootd = decl_of(&root).unwrap();
                if !integer(strip(rootd.type_(&part))) {
                    continue;
                }
                let root_refs = refs(&part, rootd);
                if root_refs.iter().any(|&(st, _)| st > define[1].unwrap()) {
                    continue;
                }
                let assigned = re(r"\s*=(?!=)");
                if !root_refs.iter().any(|&(st, e)| st < define[0].unwrap() && assigned.match_at(slice_from(clean, e), 0).is_some()) {
                    continue;
                }
                let mut edits: Vec<Edit> = mentions.iter().map(|&(a, b)| (a, b, root.clone())).collect();
                let d = rd;
                let start = (rfind_char(clean, '\n', d.start) + 1) as usize;
                let stop = find_char(clean, '\n', d.end);
                if stop < 0 {
                    return None;
                }
                let stop = stop as usize;
                if strip(slice(clean, start, d.start)).is_empty() && strip(slice(clean, d.end, stop)).is_empty() {
                    edits.push((start, stop + 1, vec![]));
                } else {
                    edits.push((d.start, d.end, vec![]));
                }
                if strip(rootd.type_(&part)) != &s("s32")[..] {
                    edits.push((rootd.type_span.0, rootd.type_span.1, s("s32")));
                }
                let (ea, eb) = span(define, 1);
                let bias = re(&format!(
                    r"^\(?\s*(?:\(s32\)\s*)?\(?\s*{a}\s*\+\s*\(\s*{a}\s*>>\s*(?:0x1F|31)\s*\)\s*\)?\s*\)?$",
                    a = esc(&root)
                ));
                if bias.match_at(strip(group(head, define, 1)), 0).is_some() {
                    if let Some(shift) = re(&format!(r"\b{}\s*>>\s*1\b", esc(&carrier))).search(args, 0) {
                        let mut half = root.clone();
                        half.extend(s(" / 2"));
                        edits.push((ea, eb, half));
                        let at = span(&call, 3).0 + shift[0].unwrap();
                        edits.push((at, at + shift[1].unwrap() - shift[0].unwrap(), carrier.clone()));
                    }
                }
                let child = edit(source, &edits);
                out.push((FAMILY.into(), child.clone()));
                let proto = re_m(&format!(r"^(?:extern\s+)?(s16|u16|s8|u8|short)\s+{}\s*\(", esc(callee))).search(&child, 0);
                if let Some(p) = proto {
                    let (ta, tb) = span(&p, 1);
                    let mut t = child[..ta].to_vec();
                    t.extend(s("s32"));
                    t.extend_from_slice(&child[tb..]);
                    out.push((FAMILY.into(), t));
                }
                if out.len() >= LIMIT {
                    out.truncate(LIMIT);
                    return Some(out);
                }
            }
        }
    }
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "call_result_carrier_reuse.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Some(r) => list(&r, |(f, t)| tuple(&[s_(&cs(f)), s_(t)])),
            None => "ni".into(),
        }),
        n if n.starts_with("call_result_carrier_reuse.") => Some("ni".into()),
        _ => None,
    }
}

fn s_(t: &[char]) -> String {
    super::fmt::s(t)
}
