//! flag_exit_repairs.py: seven rewrites from a collision sweep's last rows (flag type, break/return, call arm scope, step order,
//! index local split, flag read split, loop tail scope). Complete.
use super::csource::strip;
use super::integer_repair_support::{edit, view, View, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, slice, span, Edit};
use super::wave3_m_util::fullmatch;
use super::cs;
use std::collections::BTreeMap;

type Text = Vec<char>;
type Out = Vec<(String, Text)>;

const LIMIT: usize = 4;

fn fam(name: &str, t: Text) -> (String, Text) {
    (name.to_string(), t)
}

fn txt(t: &[char]) -> String {
    t.iter().collect()
}

/// `_python_close`: the brace closing the one at `opening` (every brace counted).
fn close_brace(text: &[char], opening: usize) -> Option<usize> {
    let mut depth = 0i64;
    for (i, &c) in text.iter().enumerate().skip(opening) {
        if c == '{' {
            depth += 1;
        } else if c == '}' {
            depth -= 1;
            if depth == 0 {
                return Some(i);
            }
        }
    }
    None
}

fn signed_flag(source: &[char], part: &View) -> Out {
    let mut out = vec![];
    let body = slice(&part.clean, part.opening, part.end);
    let decl_re = re_m(&format!(r"^([ \t]*)(?:u8|unsigned char)([ \t]+)({IDENT})[ \t]*;"));
    let head = slice(&part.clean, 0, part.end);
    for decl in finditer(&decl_re, head, 0, head.len()) {
        if decl[0].unwrap() < part.opening {
            continue;
        }
        let name = txt(group(head, &decl, 3));
        let set_re = re(&format!(r"(?<![\w.>])\b{name}\s*(=(?!=)|\+=|-=|\|=|&=|\+\+|--)\s*([^;]*);"));
        let sets = set_re.find_all(body);
        if sets.is_empty()
            || sets.iter().any(|m| {
                let op = group(body, m, 1);
                let value = strip(group(body, m, 2));
                op != &['='][..] || !(value == &['0'][..] || value == &['1'][..])
            })
        {
            continue;
        }
        if re(&format!(r"(?&)\s*{name}\b")).search(body, 0).is_some() {
            continue;
        }
        let (s0, e0) = span(&decl, 0);
        let mut text = group(head, &decl, 1).to_vec();
        text.extend(cs("s8"));
        text.extend_from_slice(group(head, &decl, 2));
        text.extend(cs(&name));
        text.push(';');
        out.push(fam("flag_signed_byte", edit(source, &[(s0, e0, text)])));
        if out.len() >= LIMIT {
            break;
        }
    }
    out
}

fn break_return(source: &[char], part: &View) -> Out {
    let clean = &part.clean;
    let region = slice(clean, part.opening, part.end + 1);
    let Some(fin) = re(r"\breturn\b([^;]*);\s*}\s*$").find_all(region).pop() else { return vec![] };
    let value = strip(group(region, &fin, 1)).to_vec();
    if value.is_empty() || fullmatch(&[&cs(&format!(r"(?:\(\s*\w+\s*\)\s*)?{IDENT}"))], 0, &value).is_none() {
        return vec![];
    }
    let mut out = vec![];
    let pattern = re(&format!(r"if\s*\([^;{{}}]*\)\s*{{(\s*)break;(\s*)}}(\s*)goto\s+{IDENT}\s*;"));
    for hit in finditer(&pattern, clean, part.opening, part.end) {
        let start = span(&hit, 1).1;
        let mut text = cs("return ");
        text.extend_from_slice(&value);
        text.push(';');
        out.push(fam("loop_break_return", edit(source, &[(start, start + 6, text)])));
        if out.len() >= LIMIT {
            break;
        }
    }
    out
}

fn arm_scope(source: &[char], part: &View) -> Out {
    let clean = &part.clean;
    let mut out = vec![];
    let pattern = re(&format!(r"}}\s*while\s*\(\s*0\s*\)\s*;\s*if\s*\(\s*\(\s*({IDENT})\s*<<\s*0x18\s*\)\s*!=\s*0\s*\)\s*{{"));
    for hit in finditer(&pattern, clean, part.opening, part.end) {
        let opening = hit[1].unwrap() - 1;
        let Some(end) = close_brace(clean, opening) else { continue };
        let inner = slice(clean, opening + 1, end);
        if strip(inner).is_empty() {
            continue;
        }
        if re(r"\s*do\s*{").match_at(inner, 0).is_some() {
            continue;
        }
        let edits: Vec<Edit> = vec![(end, end, cs(" } while (0); ")), (opening + 1, opening + 1, cs(" do { "))];
        out.push(fam("call_arm_scope", edit(source, &edits)));
        if out.len() >= LIMIT {
            break;
        }
    }
    out
}

fn step_last(source: &[char], part: &View) -> Out {
    let clean = &part.clean;
    let mut out = vec![];
    let step = format!(r"({IDENT})\s*\+=\s*(\w+)\s*;");
    let pattern = re_m(&format!(r"^([ \t]*)({IDENT})\s*\+=\s*1\s*;[ \t]*\n((?:[ \t]*{step}[ \t]*\n)+)(?=[ \t]*}})"));
    for hit in finditer(&pattern, clean, part.opening, part.end) {
        let (s3, e3) = span(&hit, 3);
        let rest = slice(clean, s3, e3);
        if re(&format!(r"\b{}\b", txt(group(clean, &hit, 2)))).search(rest, 0).is_some() {
            continue;
        }
        let s1 = span(&hit, 1).0;
        let mut text = slice(source, s3, e3).to_vec();
        text.extend_from_slice(slice(clean, s1, s3));
        out.push(fam("counter_step_last", edit(source, &[(s1, e3, text)])));
        if out.len() >= LIMIT {
            break;
        }
    }
    out
}

fn index_split(source: &[char], part: &View) -> Out {
    let clean = &part.clean;
    let mut out = vec![];
    let head = slice(clean, 0, part.end);
    let decl_re = re_m(&format!(r"^[ \t]*(s32|u32|int|s16|u16)[ \t]+({IDENT})[ \t]*;"));
    let mut decls: BTreeMap<Text, (usize, usize)> = BTreeMap::new();
    for m in finditer(&decl_re, head, 0, head.len()) {
        if m[0].unwrap() > part.opening {
            decls.insert(group(head, &m, 2).to_vec(), span(&m, 0));
        }
    }
    let region = slice(clean, part.opening, part.end);
    for hit in re(&format!(r"\b({IDENT}) = ({IDENT});")).find_all(region) {
        let name = group(region, &hit, 1).to_vec();
        let Some(&(_, decl_end)) = decls.get(&name) else { continue };
        let n = txt(&name);
        let start = part.opening + hit[0].unwrap();
        let line_end = clean[start..].iter().position(|&c| c == '\n').map(|p| start + p).unwrap_or(part.end);
        let line = slice(clean, start, line_end);
        let uses = re(&format!(r"\b{n}\b")).find_all(line);
        if uses.len() < 3 || re(&format!(r"\(\s*{n}\s*\*\s*\w+\s*\)")).search(line, 0).is_none() {
            continue;
        }
        let mut elsewhere = slice(clean, part.opening, start).to_vec();
        elsewhere.extend_from_slice(slice(clean, line_end, part.end));
        if re(&format!(r"\b{n}\b")).search(&elsewhere, 0).is_none() {
            continue;
        }
        let fresh = format!("{n}_idx");
        if re(&format!(r"\b{fresh}\b")).search(clean, 0).is_some() {
            continue;
        }
        let mut edits: Vec<Edit> = uses.iter().map(|m| (start + m[0].unwrap(), start + m[1].unwrap(), cs(&fresh))).collect();
        edits.push((decl_end, decl_end, cs(&format!("\n  u16 {fresh};"))));
        out.push(fam("index_local_split", edit(source, &edits)));
        if out.len() >= LIMIT {
            break;
        }
    }
    out
}

fn flag_read(source: &[char], part: &View) -> Out {
    let clean = &part.clean;
    let mut out = vec![];
    let pattern = re(&format!(r"\b({IDENT}) = ([^;=]+);(\s*)({IDENT}) = \1 & (\w+);"));
    for hit in finditer(&pattern, clean, part.opening, part.end) {
        let counter = txt(group(clean, &hit, 1));
        let value = strip(group(clean, &hit, 2));
        if re(r"->|\*").search(value, 0).is_none() || re(&format!(r"\b{counter}\b")).search(value, 0).is_some() {
            continue;
        }
        if re(&format!(r"\b{counter}\s*(?:\+=\s*1|\+\+)")).search(slice(clean, part.opening, part.end), 0).is_none() {
            continue;
        }
        let (s2, e2) = span(&hit, 2);
        let mut text = group(clean, &hit, 4).to_vec();
        text.extend(cs(" = "));
        text.extend_from_slice(strip(slice(source, s2, e2)));
        text.extend(cs(" & "));
        text.extend_from_slice(group(clean, &hit, 5));
        text.push(';');
        let (s0, e0) = span(&hit, 0);
        out.push(fam("flag_read_split", edit(source, &[(s0, e0, text)])));
        if out.len() >= LIMIT {
            break;
        }
    }
    out
}

fn tail_scope(source: &[char], part: &View) -> Out {
    let clean = &part.clean;
    let mut out = vec![];
    let step = format!(r"[ \t]*{IDENT}\s*\+=\s*\w+\s*;[ \t]*\n");
    let pattern = re(&format!(r"((?:{step})+)([ \t]*}}\s*)(if\s*\([^{{}};]*\)\s*{{\s*goto\s+({IDENT})\s*;\s*}})"));
    let step_re = re(&step);
    for hit in finditer(&pattern, clean, part.opening, part.end) {
        let label = txt(group(clean, &hit, 4));
        if re(&format!(r"\b{label}\s*:")).search(slice(clean, part.opening, hit[0].unwrap()), 0).is_none() {
            continue;
        }
        let (s1, e1) = span(&hit, 1);
        let (s2, e2) = span(&hit, 2);
        let (s3, e3) = span(&hit, 3);
        let region = slice(source, s1, e1);
        let steps: Vec<Text> = step_re.find_all(region).iter().map(|m| region[m[0].unwrap()..m[1].unwrap()].to_vec()).collect();
        let test = slice(source, s3, e3);
        for keep in (0..steps.len()).rev() {
            let moved: Vec<String> = steps[keep..].iter().map(|s| txt(strip(s))).collect();
            let mut text: Text = steps[..keep].iter().flatten().copied().collect();
            text.extend_from_slice(slice(source, s2, e2));
            text.extend(cs(&format!("do {{ {} {} }} while (0);", moved.join(" "), txt(test))));
            out.push(fam("loop_tail_scope", edit(source, &[(s1.min(hit[0].unwrap()), e3, text)])));
            if out.len() >= LIMIT {
                return out;
            }
        }
    }
    out
}

/// `variants(source, name)`: `[(family, new_source), ...]`.
pub fn variants(source: &[char], name: &[char]) -> Out {
    let Some(part) = view(source, name) else { return vec![] };
    let mut out = vec![];
    for step in [signed_flag, break_return, arm_scope, step_last, index_split, flag_read, tail_scope] {
        out.extend(step(source, &part));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "flag_exit_repairs.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
