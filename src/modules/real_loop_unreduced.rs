//! real_loop_unreduced.py: a table loop the target compiled without strength reduction, written as the real loop it was.
//! Public Python-named functions: `loop_variants`, `store_variants`, `strip_weight_ladders`, `variants`; `Err(Ni)` where Python
//! raises (`strip_weight_ladders` on a function that stops being found after an edit).
//! `probes(proj, fn, own, header)` stays in Python: it reads the project's profile and the loop-guard sibling.
use super::integer_repair_support::{edit, view, IDENT};
use super::join_tail_arm_split_repairs::Ni;
use super::pattern_repairs::{close, finditer, group, lstrip, re, rstrip, slice, slice_from, span};
use super::{cs, escape};

type Text = Vec<char>;

pub const LOOP: &str = "goto_label_do_while";
pub const STORE: &str = "symbol_store_pointer_local";
const TYPE: &str = r"(?:(?:unsigned|signed)\s+)?(?:char|short|int|long)|[su](?:8|16|32|64)|f32";

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn strip(t: &[char]) -> &[char] {
    lstrip(rstrip(t))
}

/// `_loops(source, name)`: `(start, end, replacement)` for each `L: {body} if (c) goto L;` (or `L: body if (c) goto L;`).
fn loops(source: &[char], name: &[char]) -> Vec<(usize, usize, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let region = slice(clean, part.opening, part.end);
    let mut edits = vec![];
    let goto_re = re(&format!(r"\bgoto\s+({IDENT})\s*;"));
    for found in goto_re.find_all(region) {
        let label = group(region, &found, 1);
        let gstart = part.opening + found[0].unwrap();
        if re(&format!(r"\bgoto\s+{}\s*;", esc(label))).find_all(region).len() != 1 {
            continue;
        }
        let head = rstrip(slice(clean, part.opening, gstart));
        if head.last() != Some(&')') {
            continue;
        }
        let (mut depth, mut i) = (0i64, head.len() as isize - 1);
        while i >= 0 {
            depth += (head[i as usize] == ')') as i64 - (head[i as usize] == '(') as i64;
            if depth == 0 {
                break;
            }
            i -= 1;
        }
        if i < 0 {
            continue;
        }
        let i = i as usize;
        let Some(guard) = re(r"\bif\s*$").search(&head[..i], 0) else { continue };
        let if_at = part.opening + guard[0].unwrap();
        let before = slice(clean, part.opening, if_at);
        let Some(definition) = re(&format!(r"(?<![\w?:])\b{}\s*:(?!:)", esc(label))).search(before, 0) else { continue };
        let lstart = part.opening + definition[0].unwrap();
        let body_start = part.opening + definition[1].unwrap();
        let body = slice(clean, body_start, if_at);
        let opens = body.iter().filter(|&&c| c == '{').count();
        let closes = body.iter().filter(|&&c| c == '}').count();
        if re(r"\b(?:continue|break|switch|case|default)\b").search(body, 0).is_some() || opens != closes {
            continue;
        }
        let mut original: Text = strip(slice(source, body_start, if_at)).to_vec();
        let braced = strip(body);
        if braced.first() == Some(&'{') && close(braced, 0, '{', '}') == Some(braced.len()) {
            original = if original.len() >= 2 { original[1..original.len() - 1].to_vec() } else { vec![] };
        }
        let written = strip(slice(source, part.opening + i + 1, part.opening + head.len() - 1)).to_vec();
        let mut text = cs("do {");
        text.extend(original);
        text.extend(cs("} while ("));
        text.extend(written);
        text.extend(cs(");"));
        edits.push((lstart, part.opening + found[1].unwrap(), text));
    }
    edits
}

pub fn loop_variants(source: &[char], name: &[char]) -> Vec<Text> {
    let mut result: Vec<Text> = vec![];
    if view(source, name).is_none() {
        return result;
    }
    for (start, end, text) in loops(source, name) {
        let child = edit(source, &[(start, end, text)]);
        if child != source && !result.contains(&child) {
            result.push(child);
        }
    }
    result
}

pub fn store_variants(source: &[char], name: &[char]) -> Vec<Text> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let head = slice(clean, 0, part.opening);
    let extern_re = re(&format!(r"\bextern\s+[\w\s\*]*?\b({IDENT})\s*\[\s*\]\s*;"));
    let arrays: Vec<Text> = extern_re.find_all(head).iter().map(|m| group(head, m, 1).to_vec()).collect();
    let store = re(&format!(
        r"([;{{}}]\s*)\*\s*\(\s*({TYPE})\s*\*\s*\)\s*\(\s*({IDENT})\s*\+\s*([^;=]+?)\s*\)\s*=\s*([^;]+);"
    ));
    let mut result: Vec<Text> = vec![];
    for found in finditer(&store, clean, part.opening, part.end) {
        if !arrays.iter().any(|a| a == group(clean, &found, 3)) {
            continue;
        }
        let (lead_start, lead_end) = span(&found, 1);
        let (s, e) = (found[0].unwrap() + (lead_end - lead_start), found[1].unwrap());
        if re(r"\bstore_ptr\b").search(clean, 0).is_some() {
            continue;
        }
        let ty = group(clean, &found, 2);
        let (is, ie) = span(&found, 4);
        let (vs, ve) = span(&found, 5);
        let mut text = cs("{ ");
        text.extend_from_slice(ty);
        text.extend(cs(" *store_ptr; store_ptr = ("));
        text.extend_from_slice(ty);
        text.extend(cs(" *)("));
        text.extend_from_slice(group(clean, &found, 3));
        text.extend(cs(" + "));
        text.extend_from_slice(slice(source, is, ie));
        text.extend(cs("); *store_ptr = "));
        text.extend_from_slice(slice(source, vs, ve));
        text.extend(cs("; }"));
        let child = edit(source, &[(s, e, text)]);
        if !result.contains(&child) {
            result.push(child);
        }
        if result.len() >= 4 {
            break;
        }
    }
    result
}

/// `strip_weight_ladders(source, name)`: every `do { S } while (0);` scope written as `S`.
pub fn strip_weight_ladders(source: &[char], name: &[char]) -> Result<Text, Ni> {
    if view(source, name).is_none() {
        return Ok(source.to_vec());
    }
    let mut text = source.to_vec();
    for _ in 0..12 {
        let part = view(&text, name).ok_or(Ni)?;
        let clean = &part.clean;
        let region = slice(clean, part.opening, part.end);
        let mut found: Option<(usize, usize, Text)> = None;
        for m in re(r"\bdo\s*\{").find_all(region) {
            let at = part.opening + m[0].unwrap();
            let brace = clean[at..].iter().position(|&c| c == '{').map(|k| k + at).ok_or(Ni)?;
            let stop = close(clean, brace, '{', '}').filter(|&s| s != 0);
            let tail = stop.and_then(|st| re(r"\s*while\s*\(\s*0\s*\)\s*;").match_at(slice(clean, st, part.end), 0).map(|t| (st, t[1].unwrap())));
            if let Some((st, tend)) = tail {
                found = Some((at, st + tend, strip(slice(&text, brace + 1, st - 1)).to_vec()));
                break;
            }
        }
        let Some(found) = found else { break };
        text = edit(&text, &[found]);
    }
    Ok(text)
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(&'static str, Text)> {
    let mut out: Vec<(&'static str, Text)> = loop_variants(source, name).into_iter().map(|t| (LOOP, t)).collect();
    out.extend(store_variants(source, name).into_iter().map(|t| (STORE, t)));
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    if !(2..=3).contains(&a.len()) || a.iter().any(|x| *x == "none") {
        return Some("ni".into());
    }
    let (source, n) = (text(a[0]), text(a[1]));
    match name {
        "real_loop_unreduced.variants" => Some(list(&variants(&source, &n), |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
        "real_loop_unreduced.loop_variants" if a.len() == 2 => Some(list(&loop_variants(&source, &n), |t| s(t))),
        "real_loop_unreduced.store_variants" if a.len() == 2 => Some(list(&store_variants(&source, &n), |t| s(t))),
        "real_loop_unreduced.strip_weight_ladders" if a.len() == 2 => Some(match strip_weight_ladders(&source, &n) {
            Ok(t) => s(&t),
            Err(_) => "ni".into(),
        }),
        _ => Some("ni".into()),
    }
}
