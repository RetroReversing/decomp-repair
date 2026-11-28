//! byte_update_copy.py: a byte local updated by one `if` and stored, updated through a second byte local of its own.
use super::csource::{rfind_char, strip};
use super::integer_repair_support::{edit, view, IDENT, INTEGER, View};
use super::pattern_repairs::{close_paren, finditer, group, re, re_m, slice, slice_from, span, Edit};
use super::{cs, escape};
use std::collections::BTreeSet;

const FAMILY: &str = "byte_update_copy";
const LIMIT: usize = 6;

type Text = Vec<char>;

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn s(t: &str) -> Text {
    t.chars().collect()
}

/// `_names(text, name)`: the `(start, end)` of each occurrence of the local, not members called that.
fn names(text: &[char], name: &[char]) -> Vec<(usize, usize)> {
    let member = re(r"(?:->|\.)\s*$");
    re(&format!(r"\b{}\b", esc(name)))
        .find_all(text)
        .into_iter()
        .map(|m| (m[0].unwrap(), m[1].unwrap()))
        .filter(|&(a, _)| member.search(&text[..a], 0).is_none())
        .collect()
}

/// `_fresh(part, v)`.
fn fresh(part: &View, v: &[char]) -> Option<Text> {
    let taken: BTreeSet<Text> =
        re(IDENT).find_all(slice(&part.clean, part.opening, part.end)).iter().map(|m| group(slice(&part.clean, part.opening, part.end), m, 0).to_vec()).collect();
    let v_s: String = v.iter().collect();
    [format!("{v_s}_copy"), format!("{v_s}_update"), "copy".to_string()].into_iter().map(|c| s(&c)).find(|c| !taken.contains(c))
}

fn narrow(kind: &[char]) -> bool {
    let k: String = kind.iter().collect();
    matches!(
        k.as_str(),
        "u8" | "s8" | "u16" | "s16" | "char" | "short" | "unsigned char" | "unsigned short" | "signed char"
    )
}

/// `_narrow_local(part, v)`: `(end of the declaration, its type, its start)`.
fn narrow_local(part: &View, v: &[char]) -> Option<(usize, Text, usize)> {
    let base = part.opening + 1;
    let region = slice(&part.clean, base, part.end);
    let decl = re_m(&format!(r"^[ \t]*({INTEGER})\s+({IDENT}(?:\s*,\s*{IDENT})*)\s*;"));
    for hit in decl.find_all(region) {
        let listed = group(region, &hit, 2);
        if !listed.split(|&c| c == ',').any(|n| strip(n) == v) {
            continue;
        }
        let kind = crate::modules::csource::sub(&re(r"\s+"), group(region, &hit, 1), &s(" "));
        if narrow(&kind) {
            return Some((base + hit[1].unwrap(), kind, base + hit[0].unwrap()));
        }
    }
    None
}

fn indent_at(source: &[char], position: usize) -> Text {
    let from = (rfind_char(source, '\n', position) + 1) as usize;
    source[from..position].iter().copied().take_while(|&c| c == ' ' || c == '\t').collect()
}

fn swap(condition: &[char], v: &[char], fresh: &[char]) -> Text {
    let (mut out, mut last): (Text, usize) = (vec![], 0);
    for (a, b) in names(condition, v) {
        out.extend_from_slice(&condition[last..a]);
        out.extend_from_slice(fresh);
        last = b;
    }
    out.extend_from_slice(&condition[last..]);
    out
}

/// `variants(source, name)`: `(family, text)` pairs.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let mut result: Vec<(String, Text)> = vec![];
    let Some(part) = view(source, name) else { return result };
    if re(r"\b(?:volatile|goto|asm|__asm__)\b").search(part.body(), 0).is_some() {
        return result;
    }
    let clean = &part.clean;
    let head_re = re(r"\bif\s*\(");
    let else_before = re(r"\belse\b\s*$");
    let update_re = re(&format!(r"\s*(?:\{{\s*)?({IDENT})\s*=(?!=)\s*([^;{{}}]+?)\s*;\s*(?:\}}\s*)?"));
    let else_after = re(r"\s*else\b");
    let cond_bad = re(&format!(r"{IDENT}\s*\(|\+\+|--|[^=!<>]=[^=]"));
    let region = slice(clean, part.opening + 1, part.end);
    for head in head_re.find_all(region) {
        let start = part.opening + 1 + head[0].unwrap();
        let paren = part.opening + 1 + head[1].unwrap() - 1;
        let Some(stop) = close_paren(clean, paren) else { continue };
        if else_before.search(&clean[..start], 0).is_some() {
            continue;
        }
        let condition = slice(clean, paren + 1, stop - 1);
        let Some(update) = update_re.match_at(clean, stop) else { continue };
        let v = group(clean, &update, 1);
        let e = strip(group(clean, &update, 2));
        if else_after.match_at(clean, update[1].unwrap()).is_some() {
            continue;
        }
        let store_re = re(&format!(r"\s*([^;={{}}\n]+?)\s*=\s*{}\s*;", esc(v)));
        let store = store_re.match_at(clean, update[1].unwrap());
        let local = narrow_local(&part, v);
        let fresh = fresh(&part, v);
        let (Some(store), Some(local), Some(fresh)) = (store, local, fresh) else { continue };
        let dst = group(clean, &store, 1);
        let dst_plain: Text = {
            let d: String = dst.iter().collect();
            s(&d.replace("->", ""))
        };
        if !names(e, v).is_empty()
            || names(condition, v).is_empty()
            || dst.windows(2).any(|w| w == ['=', '='])
            || re(r"[<>!]").search(&dst_plain, 0).is_some()
            || cond_bad.search(condition, 0).is_some()
        {
            continue;
        }
        let indent = indent_at(source, start);
        let braced = slice(clean, stop, span(&update, 1).0).iter().filter(|&&c| c == '{').count();
        let (close_brace, open_brace) = if braced > 0 { (s(" }"), s("{ ")) } else { (vec![], vec![]) };
        let end = store[1].unwrap();
        for rewritten in [swap(condition, v, &fresh), condition.to_vec()] {
            let mut text: Text = vec![];
            let mut put = |x: &[char]| text.extend_from_slice(x);
            put(&fresh);
            put(&s(" = "));
            put(v);
            put(&s(";\n"));
            put(&indent);
            put(&s("if ("));
            put(&rewritten);
            put(&s(") "));
            put(&open_brace);
            put(&fresh);
            put(&s(" = "));
            put(e);
            put(&s(";"));
            put(&close_brace);
            put(&s("\n"));
            put(&indent);
            put(strip(dst));
            put(&s(" = "));
            put(&fresh);
            put(&s(";"));
            let (end_of_decl, kind, decl_start) = &local;
            let mut ins = s("\n");
            ins.extend(indent_at(source, *decl_start));
            ins.extend_from_slice(kind);
            ins.push(' ');
            ins.extend_from_slice(&fresh);
            ins.push(';');
            let edits: Vec<Edit> = vec![(start, end, text), (*end_of_decl, *end_of_decl, ins)];
            result.push((FAMILY.into(), edit(source, &edits)));
        }
    }
    result.truncate(LIMIT);
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "byte_update_copy.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s_(&cs(f)), s_(t)])))
        }
        n if n.starts_with("byte_update_copy.") => Some("ni".into()),
        _ => None,
    }
}

fn s_(t: &[char]) -> String {
    super::fmt::s(t)
}
