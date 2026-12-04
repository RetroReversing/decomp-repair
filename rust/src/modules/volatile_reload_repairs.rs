//! volatile_reload_repairs.py: a global pointer the game reloads after each store through it, declared `volatile`
//! (`variants`), and consecutive volatile snapshots given separate local lifetimes (`split_reloads`). Complete for every argument.
use super::call_lifetime_repairs::block_path;
use super::csource::{blank, find};
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close, re, re_m, rstrip, slice, slice_from};
use super::wave3_m_util::{finditer, fullmatch, grp};
use super::{cs, escape};

type Text = Vec<char>;

const FAMILY: &str = "volatile_reload";
const SPLIT_FAMILY: &str = "split_volatile_pointer_reloads";

fn e(t: &[char]) -> String {
    escape(t).iter().collect()
}

/// `str.replace(old, new)` on code points.
fn replace(t: &[char], old: &[char], new: &[char]) -> Text {
    let mut out = vec![];
    let mut i = 0;
    while i < t.len() {
        if t[i..].starts_with(old) {
            out.extend_from_slice(new);
            i += old.len();
        } else {
            out.push(t[i]);
            i += 1;
        }
    }
    out
}

fn contains(t: &[char], needle: &str) -> bool {
    let n = cs(needle);
    t.windows(n.len()).any(|w| w == &n[..])
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(span) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let body = slice(&clean, span.0, span.1);
    let mut result: Vec<(String, Text)> = vec![];
    let extern_pointer = re_m(r"^([ \t]*extern\s+[\w\s]*?\w[\s*]*?)\*\s*([A-Za-z_]\w*)\s*;");
    for m in finditer(&extern_pointer, &clean, 0, span.0) {
        let glob = grp(&clean, &m, 2).unwrap();
        if contains(grp(&clean, &m, 0).unwrap_or(&clean[m[0].unwrap()..m[1].unwrap()]), "volatile") {
            continue;
        }
        let g = e(glob);
        // (a store through the pointer: `*(T *)((char *)(D) + off) =`, `D->f =`, `((T *)D)[i] =`)
        let stores = re(&format!(r"(?:\(\s*{g}\s*\)|\b{g}\b)[^;=]*?[\]\)]\s*=(?!=)|\b{g}\s*->\s*\w+\s*=(?!=)")).find_all(body).len();
        if stores < 2 {
            continue;
        }
        let (ms, me) = (m[0].unwrap(), m[1].unwrap());
        let gs: String = glob.iter().collect();
        let mut decl = replace(&source[ms..me], &cs(&format!("*{gs}")), &cs(&format!("*volatile {gs}")));
        decl = replace(&decl, &cs(&format!("* {gs}")), &cs(&format!("*volatile {gs}")));
        let mut text: Text = source[..ms].to_vec();
        text.extend_from_slice(&decl);
        text.extend_from_slice(&source[me..]);
        let offset = text.len() as isize - source.len() as isize;
        let (start, end) = ((span.0 as isize + offset) as usize, (span.1 as isize + offset) as usize);
        let region = slice(&text, start, end).to_vec();
        let base = re(&format!(r"(\bvoid\s*)\*\s*\*\s*(__base_{g}\b)"));
        let mut local: Text = vec![];
        let mut last = 0;
        for h in base.find_all(&region) {
            local.extend_from_slice(&region[last..h[0].unwrap()]);
            local.extend_from_slice(grp(&region, &h, 1).unwrap());
            local.extend_from_slice(&cs("*volatile *"));
            local.extend_from_slice(grp(&region, &h, 2).unwrap());
            last = h[1].unwrap();
        }
        local.extend_from_slice(&region[last..]);
        let mut out = slice(&text, 0, start).to_vec();
        out.extend_from_slice(&local);
        out.extend_from_slice(slice_from(&text, end));
        if out != source {
            result.push((FAMILY.to_string(), out));
        }
        if result.len() >= 4 {
            break;
        }
    }
    let mut all = split_reloads(source, name);
    all.extend(result);
    all
}

/// `split_reloads(source, name)`: consecutive volatile snapshots get separate local lifetimes without moving any access.
pub fn split_reloads(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let head = slice(&part.clean, 0, part.opening);
    if re(r"\*\s*volatile\b").search(head, 0).is_none() || re(r"\bgoto\b").search(part.body(), 0).is_some() {
        return vec![];
    }
    let clean = &part.clean;
    let mut result: Vec<(String, Text)> = vec![];
    let declared: Vec<(Text, Text)> = re(&format!(r"\bextern\s+({IDENT})\s*\*\s*volatile\s+({IDENT})\s*;"))
        .find_all(head)
        .iter()
        .map(|m| (grp(head, m, 1).unwrap().to_vec(), grp(head, m, 2).unwrap().to_vec()))
        .collect();
    let if_head = re(r"\bif\s*\([^;{}]*\)\s*$");
    for (kind, symbol) in &declared {
        let assignment = re(&format!(r"({IDENT})\s*=\s*{}\s*;", e(symbol)));
        let mut blocks: Vec<(usize, Vec<Vec<Option<usize>>>)> = vec![];
        for hit in finditer(&assignment, clean, part.opening + 1, part.end.wrapping_sub(1)) {
            let scope = block_path(&part, hit[0].unwrap());
            if scope.len() != 2 {
                continue;
            }
            let before = rstrip(slice(clean, scope[1] + 1, hit[0].unwrap()));
            if !(before.is_empty() || before.last() == Some(&';')) || if_head.search(slice(clean, part.opening + 1, scope[1]), 0).is_none() {
                continue;
            }
            match blocks.iter_mut().find(|(k, _)| *k == scope[1]) {
                Some((_, v)) => v.push(hit),
                None => blocks.push((scope[1], vec![hit])),
            }
        }
        for (opening, loads) in &blocks {
            if !(2..=8).contains(&loads.len()) {
                continue;
            }
            let Some(end) = close(clean, *opening, '{', '}') else { continue };
            let block = slice(clean, opening + 1, end - 1);
            if re(r"[{}#:]|\b(?:return|break|continue|goto|asm|__asm__)\b").search(block, 0).is_some() {
                continue;
            }
            let mut changes: Vec<(String, Vec<(usize, usize, Text)>)> = vec![];
            let mut broke = false;
            for (i, load) in loads.iter().enumerate() {
                let local = grp(clean, load, 1).unwrap();
                let l = e(local);
                let definitions = re(&format!(r"\b{IDENT}\s*\*+\s*{l}\s*(?=[;=,\[])")).find_all(part.body());
                if definitions.len() != 1 {
                    broke = true;
                    break;
                }
                let dtext = &part.body()[definitions[0][0].unwrap()..definitions[0][1].unwrap()];
                if fullmatch(&[&cs(&format!(r"{}\s*\*\s*{l}\s*", kind.iter().collect::<String>()))], 0, dtext).is_none() {
                    broke = true;
                    break;
                }
                if block_path(&part, part.opening + 1 + definitions[0][0].unwrap()) != vec![part.opening] {
                    broke = true;
                    break;
                }
                let s = e(symbol);
                if re_m(&format!(r"^\s*#\s*define[^\n]*\b(?:{l}|{s})\b|(?<!&)&(?!&)\s*(?:\(\s*)*{l}\b")).search(clean, 0).is_some() {
                    broke = true;
                    break;
                }
                if re(&format!(r"\b{l}\b")).search(slice(clean, end, part.end), 0).is_some() {
                    broke = true;
                    break;
                }
                let stop = loads[i + 1..].iter().find(|later| grp(clean, later, 1).unwrap() == local).map_or(end - 1, |later| later[0].unwrap());
                let uses = slice(clean, load[1].unwrap(), stop);
                if re(&format!(r"\b{l}\s*(?:[+*/%&|^\-]?=(?!=)|\+\+|--)|(?:\+\+|--|\.|->)\s*{l}\b")).search(uses, 0).is_some() {
                    broke = true;
                    break;
                }
                let mut fresh = format!("__repair_pointer_reload_{i}");
                while re(&format!(r"\b{fresh}\b")).search(clean, 0).is_some() {
                    fresh.push('_');
                }
                let (ls, le) = (load[2].unwrap(), load[3].unwrap());
                let mut edits = vec![(ls, le, cs(&fresh))];
                for hit in re(&format!(r"\b{l}\b")).find_all(uses) {
                    edits.push((load[1].unwrap() + hit[0].unwrap(), load[1].unwrap() + hit[1].unwrap(), cs(&fresh)));
                }
                changes.push((format!("{} *{fresh};", kind.iter().collect::<String>()), edits));
            }
            if broke {
                continue;
            }
            let mut selected_sets: Vec<Vec<&(String, Vec<(usize, usize, Text)>)>> = vec![changes.iter().collect()];
            selected_sets.extend(changes.iter().map(|c| vec![c]));
            for selected in selected_sets {
                let declarations = format!("\n{}\n", selected.iter().map(|(t, _)| t.as_str()).collect::<Vec<_>>().join("\n"));
                let mut edits: Vec<(usize, usize, Text)> = selected.iter().flat_map(|(_, items)| items.iter().cloned()).collect();
                edits.push((part.opening + 1, part.opening + 1, cs(&declarations)));
                result.push((SPLIT_FAMILY.to_string(), edit(source, &edits)));
            }
            if result.len() >= 8 {
                result.truncate(8);
                return result;
            }
        }
    }
    result.truncate(8);
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "volatile_reload_repairs.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
        "volatile_reload_repairs.split_reloads" => Some(list(&split_reloads(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
        _ => None,
    }
}
