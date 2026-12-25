//! guard_tail_return_hoist.py: `if (C) { BODY } return V;` written as the early return `if (!C) { return V; } BODY return V;`,
//! and the join copy unified. `None` (keep the Python) only where a c_scan walker would raise in Python.
use super::c_scan::{close, header_before};
use super::csource::{rfind_char, rfind_str, strip};
use super::early_return_guard_block::negate;
use super::escape;
use super::integer_repair_support::{edit, view, View, IDENT};
use super::pattern_repairs::{group, re, re_m, rstrip, slice, Edit};
use crate::pyre::DOTALL;

type Text = Vec<char>;

const HOIST: &str = "guard_tail_return_hoist";
const UNIFY: &str = "guard_join_local_unify";
const BOTH: &str = "guard_join_unify_hoist";
const VALUE: &str = r"(?:[A-Za-z_]\w*|-?\s*\d+|0[xX][0-9A-Fa-f]+)";

const LEVELS: usize = 8; // nesting levels the all-levels child hoists at most

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn cs(s: &str) -> Text {
    s.chars().collect()
}

struct Tail {
    start: usize,
    block_start: usize,
    block_end: usize,
    condition_span: (usize, usize),
    value: Text,
    return_end: usize,
    body_clean: Text,
    ok: bool,
}

/// `_Tail(part)`: outer `None`: a walker raises (keep the Python).
fn tail_of(part: &View) -> Option<Tail> {
    let clean = &part.clean;
    let low = part.opening + 1;
    let none = |ok| Tail { start: 0, block_start: 0, block_end: 0, condition_span: (0, 0), value: vec![], return_end: 0, body_clean: vec![], ok };
    let high = close(clean, part.opening as isize, &['{'], &['}'])?;
    if high < 0 {
        return Some(none(false));
    }
    let high = high as usize;
    let region = slice(clean, 0, high);
    let Some(final_) = re(&format!(r"\breturn\s+({VALUE})\s*;(?=\s*$)")).search(region, low) else { return Some(none(false)) };
    if !strip(slice(clean, final_[1].unwrap(), high)).is_empty() {
        return Some(none(false));
    }
    let before = rstrip(slice(clean, low, final_[0].unwrap()));
    if before.last() != Some(&'}') {
        return Some(none(false));
    }
    let block_end = low + before.len() - 1;
    let (mut depth, mut i) = (0i64, block_end as isize);
    while i >= low as isize {
        let c = clean[i as usize];
        if c == '}' {
            depth += 1;
        } else if c == '{' {
            depth -= 1;
            if depth == 0 {
                break;
            }
        }
        i -= 1;
    }
    if i < low as isize || close(clean, i, &['{'], &['}'])? != block_end as isize {
        return Some(none(false));
    }
    let i = i as usize;
    let header = header_before(clean, i as isize)?;
    let fullmatch = crate::pyre::Regex::new(&cs(r"\A(?:if\s*\((.*)\))\Z"), DOTALL).unwrap();
    if fullmatch.match_at(&header, 0).is_none() {
        return Some(none(false));
    }
    let start = rfind_str(clean, &header, i);
    let paren = rfind_char(clean, ')', i);
    let open_at = header.iter().position(|&c| c == '(').unwrap();
    let body_clean = slice(clean, i + 1, block_end).to_vec();
    let value: Text = group(clean, &final_, 1).iter().copied().filter(|&c| !crate::scan::py_isspace(c)).collect();
    Some(Tail {
        start: start as usize,
        block_start: i,
        block_end,
        condition_span: ((start + open_at as isize + 1) as usize, paren as usize),
        value,
        return_end: final_[1].unwrap(),
        ok: !strip(&body_clean).is_empty(),
        body_clean,
    })
}

fn plain(tail: &Tail) -> bool {
    let decl = re(&format!(
        r"(?:^|[;{{}}])\s*(?!return\b|if\b|else\b)(?:{IDENT}\s+)+(?:[&*]\s*)*{IDENT}\s*(?:[=;,\[])"
    ));
    let label = re(&format!(r"(?:^|[;{{}}])\s*{IDENT}\s*:(?!:)"));
    decl.search(&tail.body_clean, 0).is_none() && label.search(&tail.body_clean, 0).is_none()
}

/// `_hoist(source, name)`.
pub fn hoist(source: &[char], name: &[char]) -> Option<Option<Text>> {
    let Some(part) = view(source, name) else { return Some(None) };
    let tail = tail_of(&part)?;
    if !tail.ok || !plain(&tail) {
        return Some(None);
    }
    let (c0, c1) = tail.condition_span;
    let line = (rfind_char(source, '\n', tail.start) + 1) as usize;
    let indent: Text = source[line..tail.start].iter().copied().take_while(|&c| c == ' ' || c == '\t').collect();
    let body_raw = &source[tail.block_start + 1..tail.block_end];
    let trimmed: &[char] = {
        let mut a = 0;
        let mut b = body_raw.len();
        while a < b && body_raw[a] == '\n' {
            a += 1;
        }
        while b > a && body_raw[b - 1] == '\n' {
            b -= 1;
        }
        &body_raw[a..b]
    };
    let body = rstrip(trimmed);
    let mut prefix = indent.clone();
    prefix.extend(cs("    "));
    let rows: Vec<Text> = body
        .split(|&c| c == '\n')
        .map(|row| if row.starts_with(&prefix) { row[4..].to_vec() } else { row.to_vec() })
        .collect();
    let body = rows.join(&'\n');
    let mut text = cs("if (");
    text.extend(negate(slice(source, c0, c1)));
    text.extend(cs(") {\n"));
    text.extend_from_slice(&indent);
    text.extend(cs("    return "));
    text.extend_from_slice(&tail.value);
    text.extend(cs(";\n"));
    text.extend_from_slice(&indent);
    text.extend(cs("}\n"));
    text.extend_from_slice(&body);
    text.push('\n');
    text.extend_from_slice(&indent);
    text.extend(cs("return "));
    text.extend_from_slice(&tail.value);
    text.push(';');
    Some(Some(edit(source, &[(tail.start, tail.return_end, text)])))
}

/// `_unify(source, name)`.
fn unify(source: &[char], name: &[char]) -> Option<Option<Text>> {
    let Some(part) = view(source, name) else { return Some(None) };
    let tail = tail_of(&part)?;
    if !tail.ok || !plain(&tail) {
        return Some(None);
    }
    let clean = &part.clean;
    let copy = re(&format!(r"(?:^|[;{{}}])\s*({IDENT})\s*=\s*({IDENT})\s*;\s*$")).search(&tail.body_clean, 0);
    let Some(copy) = copy else { return Some(None) };
    let tb = &tail.body_clean;
    let (kept, moved) = (group(tb, &copy, 1).to_vec(), group(tb, &copy, 2).to_vec());
    if kept != tail.value || kept == moved {
        return Some(None);
    }
    let (low, stop) = (part.opening + 1, tail.start);
    let region = slice(clean, low, stop);
    let mut kinds: Vec<(usize, usize, Text)> = vec![];
    for var in [&kept, &moved] {
        let found = re_m(&format!(r"^[ \t]*({IDENT}(?:[ \t]+{IDENT})*[ \t]*\**)[ \t]*\b{}[ \t]*;[ \t]*\n", esc(var))).find_all(region);
        if found.len() != 1 || slice(clean, low, low + found[0][0].unwrap()).iter().any(|&c| c == '{' || c == '}') {
            return Some(None);
        }
        let f = &found[0];
        kinds.push((f[0].unwrap(), f[1].unwrap(), group(region, f, 1).to_vec()));
    }
    let squash = |t: &[char]| -> Text { t.iter().copied().filter(|&c| !crate::scan::py_isspace(c)).collect() };
    // The same type, or two words that differ only in sign: m2c types a call's result by the callee it guessed, so the
    // result of the entry call is `s32` and the loop's own `u32` (an N64 inflate block loop, SN GCC 2.8.1 -O2: the two
    // result locals as one with the early return, 145 -> 40). A narrower local is another pseudo with its own extension.
    let word = |t: &[char]| ["s32", "u32", "int", "unsignedint", "unsigned"].contains(&squash(t).iter().collect::<String>().as_str());
    if squash(&kinds[0].2) != squash(&kinds[1].2) && !(word(&kinds[0].2) && word(&kinds[1].2)) {
        return Some(None);
    }
    let close_at = close(clean, part.opening as isize, &['{'], &['}'])? as usize;
    let whole = slice(clean, low, close_at);
    if re(&format!(r"(?&)\s*(?:{}|{})\b", esc(&kept), esc(&moved))).search(whole, 0).is_some() {
        return Some(None);
    }
    let inside = (tail.block_start + 1, tail.block_end);
    let moved_re = re(&format!(r"\b{}\b", esc(&moved)));
    let md = &kinds[1];
    for hit in moved_re.find_all(whole) {
        let at = low + hit[0].unwrap();
        let declared = md.0 + low <= at && at < md.1 + low;
        if !declared && !(inside.0 <= at && at < inside.1) {
            return Some(None);
        }
    }
    let body = slice(clean, inside.0, inside.1);
    let Some(first) = moved_re.search(body, 0) else { return Some(None) };
    if re(r"\s*=(?!=)").match_at(slice(clean, inside.0 + first[1].unwrap(), inside.1), 0).is_none() {
        return Some(None);
    }
    let uses = re(&format!(r"\b{}\b", esc(&kept))).find_all(body);
    if uses.len() != 1 || uses[0][0].unwrap() != copy[2].unwrap() {
        return Some(None);
    }
    let mut cut = inside.0 + copy[2].unwrap();
    while cut > inside.0 && " \t\n".contains(clean[cut - 1]) {
        cut -= 1;
    }
    let bound = cut;
    let end = inside.0 + copy[1].unwrap();
    let mut edits: Vec<Edit> = vec![];
    for hit in moved_re.find_all(body) {
        if inside.0 + hit[1].unwrap() <= bound {
            edits.push((inside.0 + hit[0].unwrap(), inside.0 + hit[1].unwrap(), kept.clone()));
        }
    }
    edits.push((cut, end, vec![]));
    edits.push((low + md.0, low + md.1, vec![]));
    Some(Some(edit(source, &edits)))
}

/// `variants(source, name, header='')`: `None` to keep the Python.
pub fn variants(source: &[char], name: &[char], _header: &[char]) -> Option<Vec<(String, Text)>> {
    if source.len() > 128000 {
        return Some(vec![]);
    }
    let mut out = vec![];
    let unified = unify(source, name)?.filter(|t| !t.is_empty());
    if let Some(u) = &unified {
        out.push((UNIFY.to_string(), u.clone()));
    }
    if let Some(h) = hoist(source, name)?.filter(|t| !t.is_empty()) {
        // and hoisted again at every level it still fires: the inner levels' early returns only pay together (an N64
        // game's 148-instruction updater, KMC GCC 2.7.2 -g: once 1160, twice 1160, three times 100), so a chain that
        // keeps what scores better never took the first two
        let mut deepest = h.clone();
        for _ in 0..LEVELS {
            match hoist(&deepest, name) {
                Some(Some(next)) if !next.is_empty() && next != deepest => deepest = next,
                _ => break,
            }
        }
        out.push((HOIST.to_string(), h.clone()));
        if deepest != h {
            out.push((HOIST.to_string(), deepest));
        }
    }
    if let Some(u) = &unified {
        if let Some(b) = hoist(u, name)?.filter(|t| !t.is_empty()) {
            out.push((BOTH.to_string(), b));
        }
    }
    // the guarded block ends in its own copy of the final `return v;` (m2c's duplicated return node): the same program
    // without it has the shapes above (a 45-instruction N64 state step, 105 -> 0)
    if let Some(without) = without_duplicate_return(source, name) {
        for (family, text) in variants(&without, name, _header)? {
            if !out.iter().any(|(_, t)| t == &text) {
                out.push((family, text));
            }
        }
    }
    Some(out)
}

/// `source` without the `return v;` that ends the block just before the function's own `return v;`.
fn without_duplicate_return(source: &[char], name: &[char]) -> Option<Text> {
    let part = view(source, name)?;
    let tail = re(r"(return\s+([A-Za-z_]\w*)\s*;)\s*\}\s*return\s+([A-Za-z_]\w*)\s*;\s*\}\s*$");
    let m = tail.search(slice(&part.clean, 0, part.end), part.opening)?;
    if part.clean[m[4]?..m[5]?] != part.clean[m[6]?..m[7]?] {
        return None;
    }
    let mut text = source[..m[2]?].to_vec();
    text.extend_from_slice(&source[m[3]?..]);
    Some(text)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "guard_tail_return_hoist.variants" => {
            Some(variants(&text(a[0]), &text(a[1]), &text(a[2])).map_or("ni".into(), |r| list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)]))))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hoists_every_level_in_one_child_too() {
        let src = "s32 f(s32 a, s32 t) {\n    if (a) {\n        g();\n        if (t != 0xFF) {\n            h();\n            if (t) {\n                k();\n            }\n        }\n    }\n    return 0;\n}\n";
        let out: Vec<String> = variants(&cs(src), &cs("f"), &cs("")).unwrap().iter().map(|(_, t)| t.iter().collect()).collect();
        assert_eq!(out.len(), 2, "{out:?}");
        assert!(out[0].contains("return 0;\n    }\n    g();\n    if (t != 0xFF) {"), "{}", out[0]);
        let all = &out[1];
        assert_eq!(all.matches("return 0;").count(), 4, "{all}");
        assert!(all.contains("    h();\n    if (") && all.contains("        return 0;\n    }\n    k();\n    return 0;\n}"), "{all}");
    }

    fn families(src: &str) -> Vec<(String, String)> {
        variants(&cs(src), &cs("f"), &cs("")).unwrap().into_iter().map(|(f, t)| (f, t.iter().collect())).collect()
    }

    #[test]
    fn unifies_two_words_of_either_sign() {
        let src = "s32 f(s32 a) {\n    s32 r;\n    u32 q;\n\n    r = g(a);\n    if (r == 0) {\n        k();\n        q = h();\n        m(q);\n        r = q;\n    }\n    return r;\n}\n";
        let out = families(src);
        let both = out.iter().find(|(f, _)| f == BOTH).map(|(_, t)| t.clone()).unwrap_or_default();
        assert!(both.contains("r = h();") && both.contains("m(r);") && !both.contains("q"), "{out:?}");
        assert!(both.contains("if (r != 0) {\n        return r;\n    }"), "{both}");
        assert!(out.iter().any(|(f, _)| f == UNIFY), "{out:?}");
    }

    #[test]
    fn leaves_a_narrower_copy_apart() {
        let src = "s32 f(s32 a) {\n    s32 r;\n    s16 q;\n\n    r = g(a);\n    if (r == 0) {\n        k();\n        q = h();\n        m(q);\n        r = q;\n    }\n    return r;\n}\n";
        let out = families(src);
        assert!(!out.iter().any(|(f, _)| f == UNIFY || f == BOTH), "{out:?}");
    }
}
