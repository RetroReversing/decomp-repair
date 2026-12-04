//! narrow_result_unify.py: a clamped result kept in one narrow local, and a comparison read with its sides swapped.
//! `variants(source, name)` answers `(family, new_source)` pairs, at most `LIMIT * 2`.
use super::csource::strip;
use super::integer_repair_support::{edit, view, View, IDENT, INTEGER, NUMBER};
use super::pattern_repairs::{close, finditer, re};
use super::wave3_m_util::{fullmatch, sub};
use super::{cs, escape};

type Text = Vec<char>;
type Edit = (usize, usize, Text);
type Caps = Vec<Option<usize>>;
const FAMILY_UNIFY: &str = "narrow_result_unify";
const FAMILY_SWAP: &str = "compare_sides_locals";
const FAMILY_INLINE: &str = "compare_sides_inline";
const FAMILY_BOTH: &str = "narrow_result_unify_compare";
const LIMIT: usize = 6;
const NARROW: [&str; 10] = ["s8", "u8", "s16", "u16", "char", "short", "signed char", "unsigned char", "signed short", "unsigned short"];
const WIDE: [&str; 6] = ["s32", "u32", "int", "unsigned", "unsigned int", "signed int"];
const WRITE: &str = r"(?:=(?!=)|\+\+|--|[-+*/%&|^]=|<<=|>>=)";

fn sl(t: &[char], a: usize, b: usize) -> &[char] {
    let (a, b) = (a.min(t.len()), b.min(t.len()));
    if a >= b { &t[0..0] } else { &t[a..b] }
}
fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn esc(t: &str) -> String {
    st(&escape(&cs(t)))
}
fn full(p: &str, t: &[char]) -> bool {
    fullmatch(&[&cs(p)], 0, t).is_some()
}
fn g<'a>(t: &'a [char], m: &[Option<usize>], k: usize) -> &'a [char] {
    &t[m[2 * k].unwrap()..m[2 * k + 1].unwrap()]
}
fn norm(t: &[char]) -> String {
    t.split(|&c| crate::scan::py_isspace(c)).filter(|w| !w.is_empty()).map(st).collect::<Vec<_>>().join(" ")
}
fn word_in(n: &str, t: &[char]) -> bool {
    re(&format!(r"\b{n}\b")).search(t, 0).is_some()
}

struct Declared {
    name: String,
    hit: Caps,
    kind: String,
}

fn declared(part: &View) -> Vec<Declared> {
    let rx = re(&format!(r"\b({INTEGER})\s+({IDENT}(?:\s*,\s*{IDENT})*)\s*;"));
    let mut out: Vec<Declared> = vec![];
    for hit in finditer(&rx, &part.clean, part.opening + 1, part.end) {
        let before = {
            let b = sl(&part.clean, part.opening + 1, hit[0].unwrap());
            let mut e = b.len();
            while e > 0 && crate::scan::py_isspace(b[e - 1]) {
                e -= 1;
            }
            &b[..e]
        };
        if let Some(&l) = before.last() {
            if !";{}".contains(l) {
                continue;
            }
        }
        for name in g(&part.clean, &hit, 2).split(|&c| c == ',') {
            let name = st(strip(name));
            let entry = Declared { name: name.clone(), hit: hit.clone(), kind: norm(g(&part.clean, &hit, 1)) };
            match out.iter().position(|d| d.name == name) {
                Some(p) => out[p] = entry,
                None => out.push(entry),
            }
        }
    }
    out
}

fn drop_declaration(part: &View, name: &str) -> Option<Edit> {
    let d = declared(part).into_iter().find(|d| d.name == name)?;
    let hit = &d.hit;
    let names: Vec<String> = g(&part.clean, hit, 2).split(|&c| c == ',').map(|n| st(strip(n))).filter(|n| n != name).collect();
    let text = if names.is_empty() { String::new() } else { format!("{} {};", st(g(&part.clean, hit, 1)), names.join(", ")) };
    Some((hit[0].unwrap(), hit[1].unwrap(), cs(&text)))
}

fn in_any(spans: &[(usize, usize)], at: usize) -> bool {
    spans.iter().any(|&(a, b)| a <= at && at < b)
}

#[allow(clippy::too_many_arguments)]
fn unify_pair(source: &[char], part: &View, narrow: &str, wide: &str, body_start: usize, body_end: usize) -> Option<Text> {
    let clean = &part.clean;
    let (n, w) = (esc(narrow), esc(wide));
    let span = sl(clean, body_start, body_end);
    let back = re(&format!(r"\b{n}\s*=\s*{w}\s*;")).find_all(span);
    let forward = re(&format!(r"\b{w}\s*=\s*{n}\s*;")).find_all(span);
    if back.len() != 1 || forward.len() != 1 {
        return None;
    }
    let (back, forward) = (&back[0], &forward[0]);
    let (b0, b1, f0, f1) = (back[0].unwrap(), back[1].unwrap(), forward[0].unwrap(), forward[1].unwrap());
    if f1 > b0 {
        return None;
    }
    let steps = re(&format!(r"\b{n}\s*=\s*{w}\s*([-+])\s*([^;=]*);")).find_all(span);
    for m in &steps {
        let operand = g(span, m, 2);
        if word_in(&w, operand) || re(&format!(r"{IDENT}\s*\(")).search(operand, 0).is_some() {
            return None;
        }
    }
    let mut allowed: Vec<(usize, usize)> = steps.iter().map(|m| (m[0].unwrap(), m[1].unwrap())).collect();
    allowed.push((b0, b1));
    for m in re(&format!(r"\b{n}\s*{WRITE}")).find_all(span) {
        if !in_any(&allowed, m[0].unwrap()) {
            return None;
        }
    }
    let wide_writes = re(&format!(r"\b{w}\s*{WRITE}")).find_all(span);
    let covered: Vec<usize> = wide_writes.iter().map(|m| m[0].unwrap()).collect();
    let decl = declared(part).into_iter().find(|d| d.name == wide)?.hit;
    for m in re(&format!(r"\b{w}\b")).find_all(span) {
        let s = m[0].unwrap();
        if covered.contains(&s) || (decl[0].unwrap() <= body_start + s && body_start + s < decl[1].unwrap()) {
            continue;
        }
        if !in_any(&allowed, s) {
            return None;
        }
    }
    let arms = wide_writes.iter().filter(|m| f1 <= m[0].unwrap() && m[0].unwrap() < b0).count();
    let earlier = wide_writes.iter().filter(|m| m[0].unwrap() < f0).count();
    if arms + earlier + 1 != wide_writes.len() || arms == 0 {
        return None;
    }
    let stretch = sl(span, f1, b0);
    let mut blanked: Text = vec![];
    let mut at = 0usize;
    for head in re(r"\bif\s*\(").find_all(stretch) {
        if head[0].unwrap() < at {
            continue;
        }
        let end = close(stretch, head[1].unwrap() - 1, '(', ')')?;
        blanked.extend_from_slice(sl(stretch, at, head[0].unwrap()));
        blanked.extend(std::iter::repeat(' ').take(end - head[0].unwrap()));
        at = end;
    }
    blanked.extend_from_slice(sl(stretch, at, stretch.len()));
    if !full(&format!(r"(?:\s|\{{|\}}|\belse\b|{IDENT}\s*=(?!=)[^;]*;)*"), &blanked) {
        return None;
    }
    for m in re(&format!(r"({IDENT})\s*=(?!=)([^;]*);")).find_all(&blanked) {
        let (target, value) = (st(g(&blanked, &m, 1)), g(&blanked, &m, 2));
        if target == narrow || word_in(&n, value) || (target != wide && word_in(&w, value)) {
            return None;
        }
    }
    for later in sl(span, b1, span.len()).split(|&c| c == ';') {
        if word_in(&w, later) {
            return None;
        }
    }
    let drop = drop_declaration(part, wide)?;
    let mut edits: Vec<Edit> = vec![drop, (body_start + f0, body_start + f1, vec![]), (body_start + b0, body_start + b1, vec![])];
    for m in &wide_writes {
        if m[0].unwrap() != f0 {
            edits.push((body_start + m[0].unwrap(), body_start + m[0].unwrap() + wide.chars().count(), cs(narrow)));
        }
    }
    let rep = re(&format!(r"=\s*{w}\b"));
    for m in &steps {
        let at = body_start + m[0].unwrap();
        let end = body_start + m[1].unwrap();
        edits.push((at, end, sub(&rep, &cs(&format!("= {narrow}")), sl(&part.source, at, end), 1)));
    }
    Some(edit(source, &edits))
}

fn unify(source: &[char], name: &[char]) -> Vec<Text> {
    let Some(part) = view(source, name) else { return vec![] };
    let (bs, be) = (part.opening + 1, part.end - 1);
    let decl = declared(&part);
    let mut result = vec![];
    for narrow in decl.iter().filter(|d| NARROW.contains(&d.kind.as_str())) {
        for wide in decl.iter().filter(|d| WIDE.contains(&d.kind.as_str())) {
            if let Some(t) = unify_pair(source, &part, &narrow.name, &wide.name, bs, be) {
                if !t.is_empty() {
                    result.push(t);
                }
            }
        }
    }
    result
}

fn depth_ok(clean: &[char], start: usize, stop: usize) -> bool {
    let mut depth = 0i64;
    for &c in sl(clean, start, stop) {
        depth += (c == '{') as i64 - (c == '}') as i64;
        if depth < 0 {
            return false;
        }
    }
    true
}

fn inline_side(source: &[char], part: &View, side: &[char], if_start: usize) -> Option<(Text, Vec<Edit>)> {
    if !full(IDENT, side) {
        return None;
    }
    let s = st(side);
    let clean = &part.clean;
    let span = sl(clean, part.opening + 1, part.end - 1);
    if re(&format!(r"\b{}\b", esc(&s))).find_all(span).len() != 3 {
        return None;
    }
    let region = sl(clean, part.opening + 1, if_start);
    let assign = re(&format!(r"\b{}\s*=(?!=)\s*([^;]+);", esc(&s))).search(region, 0)?;
    let expr = strip(g(region, &assign, 1)).to_vec();
    if !full(r"[\w\s&|^+\-*()]+", &expr) || re(&format!(r"(?<![\w)]){IDENT}\s*\(")).search(&expr, 0).is_some() {
        return None;
    }
    let start = part.opening + 1 + assign[0].unwrap();
    let stop = part.opening + 1 + assign[1].unwrap();
    if !depth_ok(clean, stop, if_start) {
        return None;
    }
    let tail = sl(clean, stop, if_start);
    for i in re(IDENT).find_all(&expr) {
        let id = st(&expr[i[0].unwrap()..i[1].unwrap()]);
        if re(&format!(r"\b{}\s*{WRITE}", esc(&id))).search(tail, 0).is_some() {
            return None;
        }
    }
    let drop = drop_declaration(part, &s)?;
    let mut text = cs("(");
    text.extend_from_slice(&expr);
    text.push(')');
    Some((text, vec![(start, stop, vec![]), drop]))
}

struct Compare {
    cond_start: usize,
    cond_end: usize,
    left: Text,
    op: String,
    right: Text,
    if_start: usize,
}

fn compares(source: &[char], name: &[char]) -> Vec<Compare> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let side = format!(r"(?:\(\s*{INTEGER}\s*\)\s*)?(?:{IDENT}|\(\s*{IDENT}\s*&\s*{NUMBER}\s*\))");
    let mut found = vec![];
    for head in re(r"\bif\s*\(").find_all(sl(clean, part.opening, part.end)) {
        let open_at = part.opening + head[1].unwrap() - 1;
        let Some(end) = close(clean, open_at, '(', ')') else { continue };
        let (cond_start, cond_end) = (open_at + 1, end - 1);
        let cond = sl(clean, cond_start, cond_end);
        let (mut depth, mut ops): (i64, Vec<(usize, String)>) = (0, vec![]);
        let two = |i: usize| -> String { cond[i..(i + 2).min(cond.len())].iter().collect() };
        for (i, &c) in cond.iter().enumerate() {
            depth += (c == '(') as i64 - (c == ')') as i64;
            if depth != 0 {
                continue;
            }
            let t = two(i);
            let prev: String = if i == 0 { String::new() } else { cond[i - 1..=i].iter().collect() };
            if (c == '<' || c == '>') && !["<<", ">>", "<=", ">="].contains(&t.as_str()) && !["<<", ">>", "->"].contains(&prev.as_str()) {
                ops.push((i, c.to_string()));
            } else if t == "<=" || t == ">=" {
                ops.push((i, t));
            } else if ["&&", "||", "==", "!="].contains(&t.as_str()) || c == '?' || c == '!' {
                ops.push((i, "bad".to_string()));
            }
        }
        if ops.len() != 1 || ops[0].1 == "bad" {
            continue;
        }
        let (at, op) = (ops[0].0, ops[0].1.clone());
        let left = strip(&cond[..at]).to_vec();
        let right = strip(&cond[at + op.len()..]).to_vec();
        if !(full(&side, &left) && full(&side, &right)) {
            continue;
        }
        found.push(Compare { cond_start, cond_end, left, op, right, if_start: part.opening + head[0].unwrap() });
    }
    found
}

fn flip(op: &str) -> &'static str {
    match op {
        "<" => ">",
        ">" => "<",
        "<=" => ">=",
        _ => "<=",
    }
}

fn swap_children(source: &[char], name: &[char]) -> Vec<(&'static str, Text)> {
    let mut result = vec![];
    for c in compares(source, name) {
        let part = view(source, name).unwrap();
        let join = |a: &[char], op: &str, b: &[char]| -> Text {
            let mut t = a.to_vec();
            t.push(' ');
            t.extend(cs(op));
            t.push(' ');
            t.extend_from_slice(b);
            t
        };
        result.push((FAMILY_SWAP, edit(source, &[(c.cond_start, c.cond_end, join(&c.right, flip(&c.op), &c.left))])));
        for (side, other) in [(&c.left, &c.right), (&c.right, &c.left)] {
            if let Some((text, mut edits)) = inline_side(source, &part, side, c.if_start) {
                let new = if *side == c.left { join(other, flip(&c.op), &text) } else { join(&text, flip(&c.op), other) };
                edits.push((c.cond_start, c.cond_end, new));
                result.push((FAMILY_INLINE, edit(source, &edits)));
            }
        }
    }
    result
}

pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let mut result: Vec<(String, Text)> = unify(source, name).into_iter().map(|t| (FAMILY_UNIFY.to_string(), t)).collect();
    for (_, merged) in result.clone() {
        for (family, text) in swap_children(&merged, name) {
            if family == FAMILY_INLINE {
                result.push((FAMILY_BOTH.to_string(), text));
            }
        }
    }
    result.extend(swap_children(source, name).into_iter().map(|(f, t)| (f.to_string(), t)));
    result.truncate(LIMIT * 2);
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "narrow_result_unify.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            None => "ni".to_string(),
            Some(v) => list(&v, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])),
        }),
        _ => None,
    }
}
