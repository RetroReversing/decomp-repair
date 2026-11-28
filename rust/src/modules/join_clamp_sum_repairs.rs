//! join_clamp_sum_repairs.py: plus_one_clamp_compare, copy_across_join and wide_sum_temp.
//! `None` (hand back to Python): a clamp limit that Python's `int` reads differently (leading zeros, over 128 bits).
use super::integer_repair_support::{edit, integer, view, IDENT, NUMBER};
use super::pattern_repairs::{close, finditer, group, re, re_m, slice, slice_from};
use super::wave3_m_util::sub;
use super::cs;

type Text = Vec<char>;

const FAMILY_CLAMP: &str = "plus_one_clamp_compare";
const FAMILY_COPY: &str = "copy_across_join";
const FAMILY_SUM: &str = "wide_sum_temp";
const LIMIT: usize = 6;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn clamp(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let mut result = vec![];
    let pat = re(&format!(r"\(\s*({IDENT})\s*\+\s*1\s*\)\s*<\s*\(\s*({NUMBER})\s*\+\s*1\s*\)"));
    let ws = re(r"\s+");
    for hit in finditer(&pat, &part.clean, part.opening + 1, part.end) {
        let var = st(group(&part.clean, &hit, 1));
        let Some(d) = re(&format!(r"\b(u8|u16|unsigned\s+char|unsigned\s+short)\s+{var}\s*;")).search(&part.clean, 0) else { continue };
        let ty = st(&sub(&ws, &[' '], group(&part.clean, &d, 1), 0));
        let bits = match ty.as_str() {
            "u8" | "unsigned char" => 8,
            _ => 16,
        };
        let limit = integer(group(&part.clean, &hit, 2))?;
        if limit + 1 > 1i128 << bits {
            continue;
        }
        let number = slice(source, hit[4].unwrap(), hit[5].unwrap());
        let mut r = cs(&format!("{var} < "));
        r.extend_from_slice(number);
        result.push((FAMILY_CLAMP.to_string(), edit(source, &[(hit[0].unwrap(), hit[1].unwrap(), r)])));
    }
    result.truncate(LIMIT);
    Some(result)
}

fn copy(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let mut pointers: Vec<(Text, Vec<Text>)> = vec![];
    let ws = re(r"\s+");
    let pd = re_m(&format!(r"^[ \t]*((?:struct\s+)?{IDENT})[ \t]*(?:volatile[ \t]*)?\*[ \t]*({IDENT})[ \t]*;"));
    for decl in finditer(&pd, clean, part.opening + 1, part.end) {
        let kind = sub(&ws, &[' '], group(clean, &decl, 1), 0);
        let n = group(clean, &decl, 2).to_vec();
        match pointers.iter_mut().find(|(k, _)| *k == kind) {
            Some((_, v)) => v.push(n),
            None => pointers.push((kind, vec![n])),
        }
    }
    let mut result = vec![];
    let nested_re = re(r"\bif\b[^;{}]*\)[ \t]*\n?[ \t]*\{");
    let follow_re = re(r"\s*else\b[^{;]*\{");
    let after_re = re(r"\s*(?:=[^=]|\+\+|--)");
    for (_, names) in &pointers {
        for origin in names {
            let o = st(origin);
            let set_origin = re_m(&format!(
                r"^[ \t]*{o}[ \t]*=[^=;][^;]*;[ \t]*\n[ \t]*if[ \t]*\([ \t]*{o}[ \t]*(?:!=[ \t]*NULL[ \t]*)?\)[ \t]*\n?[ \t]*\{{[ \t]*\n"
            ));
            for guard in finditer(&set_origin, clean, part.opening + 1, part.end) {
                let (gs, ge) = (guard[0].unwrap(), guard[1].unwrap());
                let block_open = (gs..ge).rev().find(|&i| clean[i] == '{').unwrap();
                let Some(block_close) = close(clean, block_open, '{', '}') else { continue };
                let inside = slice(clean, ge, block_close - 1);
                let Some(nested) = nested_re.search(inside, 0) else { continue };
                let nested_open = ge + nested[1].unwrap() - 1;
                let Some(nested_close) = close(clean, nested_open, '{', '}') else { continue };
                let mut tail = nested_close;
                loop {
                    let Some(follow) = follow_re.match_at(slice(clean, tail, block_close), 0) else { break };
                    let Some(after) = close(clean, tail + follow[1].unwrap() - 1, '{', '}') else { break };
                    tail = after;
                }
                let upat = re(&format!(r"(?<![\w.>]){o}\b"));
                let cut = &clean[..block_close.min(clean.len())];
                let Some(u) = upat.search_from(cut, tail, false) else { continue };
                let (us, ue) = (u[0].unwrap(), u[1].unwrap());
                if after_re.match_at(slice_from(clean, ue), 0).is_some() {
                    continue;
                }
                for cp in names {
                    if cp == origin {
                        continue;
                    }
                    let c = st(cp);
                    let sets = re_m(&format!(r"(?<![\w.>]){c}[ \t]*=[^=]")).find_all(slice(clean, part.opening + 1, part.end));
                    let mentioned = re(&format!(r"\b{c}\b")).search(slice(clean, ge, us), 0);
                    if sets.is_empty() || mentioned.is_some() {
                        continue;
                    }
                    let rest = slice_from(clean, ge);
                    let n = rest.iter().take_while(|&&ch| ch == ' ' || ch == '\t').count();
                    let mut ins = rest[..n].to_vec();
                    ins.extend(cs(&format!("{c} = {o};\n")));
                    result.push((FAMILY_COPY.to_string(), edit(source, &[(ge, ge, ins), (us, ue, cp.clone())])));
                }
            }
        }
    }
    result.truncate(LIMIT);
    result
}

fn top_level_plus(text: &[char]) -> Vec<usize> {
    let (mut depth, mut found) = (0i64, vec![]);
    for (pos, &c) in text.iter().enumerate() {
        depth += "([".contains(c) as i64 - ")]".contains(c) as i64;
        if depth == 0 && c == '+' && pos > 0 && text.get(pos - 1) == Some(&' ') && text.get(pos + 1) == Some(&' ') {
            found.push(pos);
        }
    }
    found
}

fn sum(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let mut result = vec![];
    let store = re_m(
        r"^([ \t]*)([^;=\n]*\*[^;=\n]+?)[ \t]*=[ \t]*\((s16|u16|s8|u8)\)[ \t]*\(([^;]+)\)[ \t]*;[ \t]*$",
    );
    let calls = re(&format!(
        r"\b(?!s8|u8|s16|u16|s32|u32|f32|void|char|short|int|volatile|M2C_FIELD|sizeof)({IDENT})\s*\("
    ));
    for hit in finditer(&store, clean, part.opening + 1, part.end) {
        let sum_text = group(clean, &hit, 4);
        let has = |p: &str| sum_text.windows(2).any(|w| *w == p.chars().collect::<Vec<_>>()[..]);
        if top_level_plus(sum_text).len() != 1 || has("++") || has("--") {
            continue;
        }
        if calls.search(sum_text, 0).is_some() {
            continue;
        }
        let mut temp = "wide_sum".to_string();
        let mut suffix = 2;
        while re(&format!(r"\b{temp}\b")).search(slice(clean, part.opening, part.end), 0).is_some() {
            temp = format!("wide_sum_{suffix}");
            suffix += 1;
        }
        let indent = group(clean, &hit, 1);
        let mut statement = indent.to_vec();
        statement.extend(cs(&format!("{temp} = ")));
        statement.extend_from_slice(slice(source, hit[8].unwrap(), hit[9].unwrap()));
        statement.extend(cs(";\n"));
        statement.extend_from_slice(indent);
        statement.extend_from_slice(slice(source, hit[4].unwrap(), hit[5].unwrap()));
        statement.extend(cs(&format!(" = ({}) {temp};", st(group(clean, &hit, 3)))));
        let top = part.opening + 1;
        result.push((FAMILY_SUM.to_string(), edit(source, &[(top, top, cs(&format!("\n  s32 {temp};"))), (hit[0].unwrap(), hit[1].unwrap(), statement)])));
    }
    result.truncate(LIMIT);
    result
}

/// `variants(source, name)`; `None`: hand back to Python.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let mut r = clamp(source, name)?;
    r.extend(copy(source, name));
    r.extend(sum(source, name));
    Some(r)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "join_clamp_sum_repairs.variants" => match variants(&text(a[0]), &text(a[1])) {
            Some(r) => Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
            None => Some("ni".to_string()),
        },
        _ => Some("ni".to_string()),
    }
}
