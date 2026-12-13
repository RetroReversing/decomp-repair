//! cursor_deref_index.py: a `*q` cursor stepped beside a loop counter, written as a base indexed by the counter, with the loop's
//! invariant address locals written where the loop reads them. Complete.
use super::csource::strip;
use super::integer_repair_support::{edit, view, View, IDENT};
use super::pattern_repairs::{close, close_paren, finditer, group, re, re_m, rstrip, slice, slice_from, span, Edit};
use super::wave3_m_util::fullmatch;
use super::{cs, escape};
use crate::scan::py_isspace;
use std::collections::BTreeSet;

type Text = Vec<char>;

const FAMILY: &str = "cursor_deref_index";
const MAX_CHILDREN: usize = 3;
const TYPES: [&str; 23] = ["void", "char", "short", "int", "long", "unsigned", "signed", "const", "volatile", "struct", "union",
    "s8", "u8", "s16", "u16", "s32", "u32", "s64", "u64", "f32", "f64", "float", "double"];

fn txt(t: &[char]) -> String {
    t.iter().collect()
}

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn is_type(s: &str) -> bool {
    TYPES.contains(&s)
}

fn level(body: &[char], at: usize) -> bool {
    let head = slice(body, 0, at);
    head.iter().filter(|c| **c == '{').count() == head.iter().filter(|c| **c == '}').count()
}

fn steps(body: &[char], name: &[char]) -> Vec<Vec<Option<usize>>> {
    let n = esc(name);
    re(&format!(r"(?:\+\+\s*{n}|(?<![\w.>]){n}\s*\+\+|(?<![\w.>]){n}\s*\+=\s*1)\s*;")).find_all(body)
}

fn writes(text: &[char], name: &[char]) -> usize {
    let n = esc(name);
    re(&format!(
        r"(?<![\w.>]){n}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)|(?<![\w.>])(?:\+\+|--)\s*{n}\b|(?<![\w.>]){n}\s*(?:\+\+|--)"
    ))
    .find_all(text)
    .len()
}

fn line(source: &[char], start: usize, end: usize) -> (usize, usize) {
    let line = source[..start.min(source.len())].iter().rposition(|c| *c == '\n').map_or(0, |p| p + 1);
    let stop = source.iter().skip(end).position(|c| *c == '\n').map_or(source.len(), |p| end + p);
    if strip(slice(source, line, start)).is_empty() && strip(slice(source, end, stop)).is_empty() {
        return (line, (stop + 1).min(source.len()));
    }
    (start, end)
}

struct Loop {
    do_: usize,
    open: usize,
    end: usize,
    counter: Text,
    after: usize,
}

fn loops(part: &View) -> Vec<Loop> {
    let clean = &part.clean;
    let mut out = vec![];
    let forward = format!(r"({IDENT})\s*<\s*([^<>]+)");
    let backward = format!(r"([^<>]+?)\s*>\s*({IDENT})");
    for m in finditer(&re(r"\bdo\s*\{"), clean, part.opening + 1, part.end) {
        let body_open = m[1].unwrap() - 1;
        let Some(body_end) = close(clean, body_open, '{', '}').filter(|&e| e != 0) else { continue };
        let Some(tail) = re(r"\s*while\s*\(").match_at(slice(clean, body_end, part.end), 0) else { continue };
        let cond_open = body_end + tail[1].unwrap() - 1;
        let Some(cond_end) = close_paren(clean, cond_open).filter(|&e| e != 0) else { continue };
        let Some(semi) = re(r"\s*;").match_at(slice_from(clean, cond_end), 0) else { continue };
        let test = strip(slice(clean, cond_open + 1, cond_end - 1)).to_vec();
        let (counter, expr) = if let Some(f) = fullmatch(&[&cs(&forward)], 0, &test) {
            (group(&test, &f, 1).to_vec(), group(&test, &f, 2).to_vec())
        } else if let Some(b) = fullmatch(&[&cs(&backward)], 0, &test) {
            (group(&test, &b, 2).to_vec(), group(&test, &b, 1).to_vec())
        } else {
            continue;
        };
        if counter == strip(&expr) {
            continue;
        }
        out.push(Loop { do_: m[0].unwrap(), open: body_open, end: body_end, counter, after: cond_end + semi[1].unwrap() });
    }
    out
}

fn index(part: &View, lp: &Loop) -> Option<(Vec<Edit>, Text)> {
    let clean = &part.clean;
    let base = lp.open + 1;
    let body = slice(clean, base, lp.end - 1);
    let counter = &lp.counter;
    if re(r"\b(?:continue|break|goto|return|switch|case|default)\b").search(body, 0).is_some() {
        return None;
    }
    let counted = steps(body, counter);
    if counted.len() != 1 || !level(body, counted[0][0].unwrap()) || writes(body, counter) != 1 {
        return None;
    }
    let cursor_re = re(&format!(r"(?:\+\+\s*({IDENT})|(?<![\w.>])({IDENT})\s*(?:\+\+|\+=\s*1))\s*;"));
    let mut cursors = vec![];
    for s in cursor_re.find_all(body) {
        let name = if s[2].is_some() { group(body, &s, 1) } else { group(body, &s, 2) };
        if name != &counter[..] && level(body, s[0].unwrap()) {
            cursors.push((s.clone(), name.to_vec()));
        }
    }
    if cursors.len() != 1 {
        return None;
    }
    let (step, q) = cursors.pop().unwrap();
    let (step_s, step_e) = span(&step, 0);
    if writes(body, &q) != 1 || re(&format!(r"(?&)\s*{}\b", esc(&q))).search(body, 0).is_some() {
        return None;
    }
    let (qs, cs_) = (txt(&q), txt(counter));
    let mut edits: Vec<Edit> = vec![];
    let mut deref = false;
    let cast_re = re(&format!(r"\(\s*((?:{IDENT}\s+)*{IDENT})([\s*]*)\)\s*\*$"));
    let arith = re(r"[\w)\]]\s*\*$");
    for u in re(&format!(r"(?<![\w.>]){}\b", esc(&q))).find_all(body) {
        let (us, ue) = span(&u, 0);
        if step_s <= us && us < step_e {
            continue;
        }
        if us > step_s {
            return None;
        }
        let before = rstrip(slice(body, 0, us));
        let cast = cast_re.search(before, 0).map(|c| {
            group(before, &c, 2).contains(&'*')
                || group(before, &c, 1).split(|ch| py_isspace(*ch)).filter(|w| !w.is_empty()).all(|w| is_type(&txt(w)))
        });
        let cast = cast.unwrap_or(false);
        let star = before.last() == Some(&'*') && (cast || arith.search(before, 0).is_none());
        let indexed = re(r"\s*\[").match_at(slice_from(body, ue), 0);
        if star {
            let at = before.len() - 1;
            edits.push((base + at, base + ue, cs(&format!("{qs}[{cs_}]"))));
            deref = true;
        } else if let Some(ix) = indexed {
            let at = ue + ix[1].unwrap() - 1;
            let Some(shut) = close(body, at, '[', ']').filter(|&e| e != 0) else { return None };
            let inner = strip(slice(body, at + 1, shut - 1)).to_vec();
            if re(&format!(r"(?<![\w.>]){}\b", esc(&q))).search(&inner, 0).is_some() {
                return None;
            }
            let text = if inner == ['0'] { format!("{qs}[{cs_}]") } else { format!("{qs}[{cs_} + {}]", txt(&inner)) };
            edits.push((base + us, base + shut, cs(&text)));
        } else {
            return None;
        }
    }
    if !deref {
        return None;
    }
    let before = slice(clean, part.opening + 1, lp.do_);
    if re(&format!(r"(?<![\w.>]){}\s*=(?!=)[^;]*;", esc(&q))).search(before, 0).is_none() {
        return None;
    }
    let zero = re(&format!(r"(?<![\w.>]){}\s*=(?!=)\s*([^;]*);", esc(counter))).find_all(before);
    let last = zero.last()?;
    if strip(group(before, last, 1)) != ['0'] || writes(slice_from(before, last[1].unwrap()), counter) != 0 {
        return None;
    }
    let after = slice(clean, lp.after, part.end);
    if let Some(later) = re(&format!(r"(?<![\w.>]){}\b", esc(&q))).search(after, 0) {
        if re(r"\s*=(?!=)").match_at(slice_from(after, later[1].unwrap()), 0).is_none() {
            return None;
        }
    }
    let (a, b) = line(&part.source, base + step_s, base + step_e);
    edits.push((a, b, vec![]));
    Some((edits, q))
}

type Address = (Text, ((usize, usize), Text, Vec<usize>));

fn address_locals(part: &View, lp: &Loop) -> Vec<Address> {
    let clean = &part.clean;
    let body = slice(clean, part.opening + 1, part.end - 1);
    let declared: BTreeSet<Text> = re(&format!(r"(?:\b{IDENT}\b|\*)\s*\**\s*({IDENT})\s*(?:[;=,\[])"))
        .find_all(body)
        .iter()
        .map(|m| group(body, m, 1).to_vec())
        .collect();
    let mut found: Vec<Address> = vec![];
    let head = slice(clean, part.opening + 1, lp.do_);
    let ident = re(IDENT);
    for hit in re(&format!(r"(?<![\w.>])({IDENT})\s*=(?!=)\s*([^;]+);")).find_all(head) {
        let name = group(head, &hit, 1).to_vec();
        let value = strip(group(head, &hit, 2)).to_vec();
        let (h0, h1) = span(&hit, 0);
        let start = part.opening + 1 + h0;
        let hit_len = h1 - h0;
        match rstrip(slice(clean, 0, start)).last() {
            Some(c) if ";{}".contains(*c) => {}
            _ => continue,
        }
        if !declared.contains(&name) || writes(body, &name) != 1 || re(&format!(r"(?&)\s*{}\b", esc(&name))).search(body, 0).is_some() {
            continue;
        }
        if fullmatch(&[&cs(r"[\w\s()*&+\-]+")], 0, &value).is_none() || !value.contains(&'&') {
            continue;
        }
        let globals_: BTreeSet<Text> = re(&format!(r"(?&)\s*({IDENT})")).find_all(&value).iter().map(|m| group(&value, m, 1).to_vec()).collect();
        let stripped = super::wave3_m_util::sub(&re(&format!(r"(?&)\s*{IDENT}")), &[], &value, 0);
        let others: BTreeSet<Text> = ident.find_all(&stripped).iter().map(|m| stripped[m[0].unwrap()..m[1].unwrap()].to_vec()).filter(|o| !is_type(&txt(o))).collect();
        if others.iter().any(|o| fullmatch(&[&cs(r"0[xX][0-9a-fA-F]+|\d+")], 0, o).is_none()) || globals_.iter().any(|g| declared.contains(g)) {
            continue;
        }
        let no_cast = super::wave3_m_util::sub(&re(r"\([^()]*\*\s*\)"), &[], &value, 0);
        if re(r"[\w)]\s*\*\s*[\w(]").search(&no_cast, 0).is_some() {
            continue;
        }
        let tail = slice(clean, start + hit_len, part.end);
        let reads: Vec<usize> = re(&format!(r"(?<![\w.>]){}\b", esc(&name))).find_all(tail).iter().map(|r| start + hit_len + r[0].unwrap()).collect();
        if reads.is_empty() || reads.iter().any(|&r| !(lp.open < r && r < lp.end)) {
            continue;
        }
        let entry = ((start, start + hit_len), value, reads);
        match found.iter().position(|(n, _)| n == &name) {
            Some(i) => found[i].1 = entry,
            None => found.push((name, entry)),
        }
    }
    found
}

fn inline(part: &View, chosen: &[&Address]) -> Vec<Edit> {
    let mut edits: Vec<Edit> = vec![];
    let (source, clean) = (&part.source, &part.clean);
    for (name, ((start, end), value, reads)) in chosen.iter().map(|a| (&a.0, &a.1)) {
        for &r in reads {
            edits.push((r, r + name.len(), cs(&format!("({})", txt(value)))));
        }
        let (mut a, mut b) = line(source, *start, *end);
        let before = rstrip(slice(clean, 0, a));
        let after = slice_from(clean, b);
        if before.last() == Some(&'{') {
            if let Some(shut) = re(r"\s*\}").match_at(after, 0) {
                let prior = rstrip(slice(clean, 0, before.len() - 1));
                if matches!(prior.last(), Some(c) if ";{}".contains(*c)) {
                    let a2 = source[..(before.len() - 1).min(source.len())].iter().rposition(|c| *c == '\n').map_or(0, |p| p + 1);
                    let b2 = b + shut[1].unwrap();
                    let stop = source.iter().skip(b2).position(|c| *c == '\n').map(|p| b2 + p);
                    let stop_at = stop.unwrap_or(source.len());
                    if strip(slice(source, a2, before.len() - 1)).is_empty() && strip(slice(source, b2, stop_at)).is_empty() {
                        a = a2;
                        b = stop.map_or(source.len(), |s| s + 1);
                    }
                }
            }
        }
        edits.push((a, b, vec![]));
        let decl = re_m(&format!(r"^[ \t]*(?:{IDENT}\s+)+\**\s*{}\s*;[ \t]*\n", esc(name)));
        for d in decl.find_all(slice(source, part.opening, part.end)) {
            edits.push((part.opening + d[0].unwrap(), part.opening + d[1].unwrap(), vec![]));
        }
    }
    edits
}

fn overlap(edits: &[Edit]) -> bool {
    let mut spans: Vec<(usize, usize)> = edits.iter().map(|(s, e, _)| (*s, *e)).collect();
    spans.sort();
    spans.windows(2).any(|w| w[1].0 < w[0].1)
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char], _header: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if re(r"\b(?:asm|goto)\b").search(slice(&part.clean, part.opening, part.end), 0).is_some() {
        return vec![];
    }
    let mut out: Vec<(String, Text)> = vec![];
    for lp in loops(&part) {
        let Some((edits, q)) = index(&part, &lp) else { continue };
        let addresses = address_locals(&part, &lp);
        let without: Vec<&Address> = addresses.iter().filter(|a| a.0 != q).collect();
        let mut children: Vec<Vec<Edit>> = vec![];
        if !without.is_empty() {
            let mut c = edits.clone();
            c.extend(inline(&part, &without));
            children.push(c);
        }
        if let Some(own) = addresses.iter().find(|a| a.0 == q) {
            if addresses.len() > without.len() {
                let prefix = cs(&format!("{}[", txt(&q)));
                let mut inner: Vec<Edit> = vec![];
                for (s, e, r) in &edits {
                    let mut r = r.clone();
                    if r.starts_with(&prefix) {
                        let mut t = cs(&format!("({})", txt(&own.1 .1)));
                        t.extend_from_slice(&r[q.len()..]);
                        r = t;
                    }
                    inner.push((*s, *e, r));
                }
                let (a, b) = line(source, own.1 .0 .0, own.1 .0 .1);
                let decl = re_m(&format!(r"^[ \t]*(?:{IDENT}\s+)+\**\s*{}\s*;[ \t]*\n", esc(&q)));
                let decls: Vec<Edit> = decl
                    .find_all(slice(source, part.opening, part.end))
                    .iter()
                    .map(|d| (part.opening + d[0].unwrap(), part.opening + d[1].unwrap(), vec![]))
                    .collect();
                let mut c = inner;
                c.extend(inline(&part, &without));
                c.push((a, b, vec![]));
                c.extend(decls);
                children.push(c);
            }
        }
        children.push(edits.clone());
        for group in children {
            if overlap(&group) {
                continue;
            }
            let text = edit(source, &group);
            if text != source && !out.iter().any(|(_, t)| t == &text) {
                out.push((FAMILY.to_string(), text));
            }
        }
    }
    out.truncate(MAX_CHILDREN);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "cursor_deref_index.variants" => {
            let r = variants(&text(a[0]), &text(a[1]), &text(a[2]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
