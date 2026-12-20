//! walked_matrix_product.py: m2c's walked 4x4 float matrix product, written back as the two indexed loops it came from.
//! `variants` answers `Err(())` (`ni`) where the Python raises (a load index out of range of the loads found, a number
//! beyond 128 bits) or `arm_block_support` hands back.
use super::pattern_repairs::blank_tail;
use super::arm_block_support::{brace_pairs, statements};
use super::csource::{rfind_char, strip, sub, sub_with};
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, py_int, re, slice, slice_from, Edit};
use super::{cs, escape, rx};
use crate::pyre::Regex;
use crate::scan::py_isspace;
use std::collections::BTreeSet;

type Text = Vec<char>;
type R<T> = Result<T, ()>;
const FAMILY: &str = "walked_matrix_product";
const NUM: &str = r"(?:0[xX][0-9A-Fa-f]+|\d+)";
const FLOAT: &str = r"(?:f32|float)\*";
const BYTE: &str = r"(?:char|s8|u8)\*";

fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

/// A match with its pattern, to read named groups.
struct Hit {
    caps: Vec<Option<usize>>,
    re: Regex,
}

impl Hit {
    fn start(&self) -> usize {
        self.caps[0].unwrap()
    }
    fn end(&self) -> usize {
        self.caps[1].unwrap()
    }
    fn span(&self, name: &str) -> Option<(usize, usize)> {
        let i = *self.re.names.get(name)?;
        Some((self.caps[2 * i]?, self.caps[2 * i + 1]?))
    }
    fn g<'a>(&self, t: &'a [char], name: &str) -> Option<&'a [char]> {
        self.span(name).map(|(a, b)| &t[a..b])
    }
}

fn hits(p: &str, t: &[char]) -> Vec<Hit> {
    let r = rx(&[&cs(p)], 0);
    finditer(&r, t, 0, t.len()).into_iter().map(|caps| Hit { caps, re: r.clone() }).collect()
}

fn fullm(p: &str, t: &[char]) -> Option<Hit> {
    let r = rx(&[&cs(&format!(r"(?:{p})\Z"))], 0);
    r.match_at(t, 0).map(|caps| Hit { caps, re: r })
}

fn number(text: &[char]) -> R<i128> {
    let hex = text.len() >= 2 && text[0] == '0' && (text[1] == 'x' || text[1] == 'X');
    py_int(text, if hex { 16 } else { 10 }).ok_or(())
}

#[derive(Clone)]
enum Node {
    Load((Text, i128)),
    Mul((Text, i128), (Text, i128)),
    Sum(Vec<((Text, i128), (Text, i128))>),
}

type Term = ((Text, i128), (Text, i128));

struct Parser<'a> {
    tokens: &'a [Text],
    at: usize,
    loads: &'a [(Text, i128)],
}

enum Fail {
    Value,
    Raise,
}

impl Parser<'_> {
    fn factor(&mut self) -> Result<Node, Fail> {
        if self.at >= self.tokens.len() {
            return Err(Fail::Value);
        }
        let word = self.tokens[self.at].clone();
        self.at += 1;
        if word[0] == '@' {
            let n = py_int(&word[1..word.len() - 1], 10).ok_or(Fail::Raise)?;
            return self.loads.get(n as usize).filter(|_| n >= 0).cloned().map(Node::Load).ok_or(Fail::Raise);
        }
        if word != ['('] {
            return Err(Fail::Value);
        }
        let inner = self.total()?;
        if self.at >= self.tokens.len() || self.tokens[self.at] != [')'] {
            return Err(Fail::Value);
        }
        self.at += 1;
        Ok(inner)
    }
    fn product(&mut self) -> Result<Node, Fail> {
        let mut left = self.factor()?;
        while self.at < self.tokens.len() && self.tokens[self.at] == ['*'] {
            self.at += 1;
            let right = self.factor()?;
            match (&left, &right) {
                (Node::Load(l), Node::Load(r)) => left = Node::Mul(l.clone(), r.clone()),
                _ => return Err(Fail::Value),
            }
        }
        Ok(left)
    }
    fn total(&mut self) -> Result<Node, Fail> {
        let mut left = self.product()?;
        while self.at < self.tokens.len() && self.tokens[self.at] == ['+'] {
            self.at += 1;
            let right = self.product()?;
            let Node::Mul(rl, rr) = right else { return Err(Fail::Value) };
            let mut terms = match left {
                Node::Mul(l, r) => vec![(l, r)],
                Node::Sum(t) => t,
                Node::Load(_) => return Err(Fail::Value),
            };
            terms.push((rl, rr));
            left = Node::Sum(terms);
        }
        Ok(left)
    }
}

/// `_sum_terms(text)`: `Ok(None)` when it is not a sum of four two-load products.
fn sum_terms(text: &[char]) -> R<Option<Vec<Term>>> {
    let mut loads: Vec<(Text, i128)> = vec![];
    let mut failed = false;
    let mut compact: Text = text.iter().copied().filter(|&c| !py_isspace(c)).collect();
    let patterns = [
        format!(r"\*\(\({FLOAT}\)\(\(\({BYTE}\)(?P<v>{IDENT})\)(?:\+(?P<k>{NUM}))?\)\)"),
        format!(r"\*\({FLOAT}\)\(\(\({BYTE}\)(?P<v>{IDENT})\)(?:\+(?P<k>{NUM}))?\)"),
        format!(r"\*\({FLOAT}\)\(\({BYTE}\)(?P<v>{IDENT})(?:\+(?P<k>{NUM}))?\)"),
        format!(r"\*\({FLOAT}\)\((?P<v>{IDENT})\+(?P<k>{NUM})\)"),
        format!(r"M2C_FIELD\((?P<v>{IDENT}),{FLOAT},(?P<k>{NUM})\)"),
        format!(r"\((?P<v>{IDENT})\)->unk(?P<h>[0-9A-F]+)"),
        format!(r"(?<![\w.])(?P<v>{IDENT})->unk(?P<h>[0-9A-F]+)"),
        format!(r"\*\({FLOAT}\)(?P<v>{IDENT})(?![\w(\[])"),
    ];
    for p in &patterns {
        let r = rx(&[&cs(p)], 0);
        let g = |t: &[char], m: &[Option<usize>], n: &str| -> Option<Text> {
            let i = *r.names.get(n)?;
            Some(slice(t, m[2 * i]?, m[2 * i + 1]?).to_vec())
        };
        compact = sub_with(&r, &compact, |t, m| {
            let offset = match g(t, m, "h") {
                Some(h) => py_int(&h, 16),
                None => match g(t, m, "k") {
                    Some(k) => number(&k).ok(),
                    None => Some(0),
                },
            };
            let Some(offset) = offset else {
                failed = true;
                return vec![];
            };
            loads.push((g(t, m, "v").unwrap(), offset));
            cs(&format!("@{};", loads.len() - 1))
        });
        if failed {
            return Err(());
        }
    }
    let tokens: Vec<Text> = re(r"@\d+;|[()+*]").find_all(&compact).iter().map(|m| slice(&compact, m[0].unwrap(), m[1].unwrap()).to_vec()).collect();
    let joined: Text = tokens.iter().flatten().copied().collect();
    if joined != compact {
        return Ok(None);
    }
    let mut parser = Parser { tokens: &tokens, at: 0, loads: &loads };
    let tree = match parser.total() {
        Ok(t) => t,
        Err(Fail::Value) => return Ok(None),
        Err(Fail::Raise) => return Err(()),
    };
    Ok(match tree {
        Node::Sum(t) if parser.at == tokens.len() && t.len() == 4 => Some(t),
        _ => None,
    })
}

/// `_operands(terms)`: `(row cursor, column cursor, [row written first, per term])`.
fn operands(terms: &[Term]) -> Option<(Text, Text, Vec<bool>)> {
    for (row, column) in [(terms[0].0 .0.clone(), terms[0].1 .0.clone()), (terms[0].1 .0.clone(), terms[0].0 .0.clone())] {
        if row == column {
            return None;
        }
        let mut order = vec![];
        let mut complete = true;
        for (k, (left, right)) in terms.iter().enumerate() {
            let k = k as i128;
            if *left == (row.clone(), 4 * k) && *right == (column.clone(), 16 * k) {
                order.push(true);
            } else if *left == (column.clone(), 16 * k) && *right == (row.clone(), 4 * k) {
                order.push(false);
            } else {
                complete = false;
                break;
            }
        }
        if complete {
            return Some((row, column, order));
        }
    }
    None
}

fn step_by(body: &[char], name: &[char], size: i128) -> R<Option<Hit>> {
    let n = esc(name);
    let mut found = hits(&format!(r"(?<![\w.>]){n}\s*(?:\+=\s*(?P<k>{NUM})|(?P<inc>\+\+)|=\s*{n}\s*\+\s*(?P<l>{NUM}))\s*;"), body);
    if found.len() != 1 {
        return Ok(None);
    }
    let one = found.pop().unwrap();
    let amount = if one.span("inc").is_some() {
        1
    } else {
        number(one.g(body, "k").or_else(|| one.g(body, "l")).unwrap())?
    };
    Ok(if amount == size { Some(one) } else { None })
}

fn assignments(body: &[char], name: &[char]) -> Vec<Hit> {
    let n = esc(name);
    hits(&format!(r"(?<![\w.>*]){n}\s*=(?!=)\s*(?!{n}\s*\+)(?P<value>[^;]*);"), body)
}

fn invalid_before(before: &[char]) -> bool {
    matches!(before.last(), Some(c) if *c != '(' && *c != ',')
}
fn invalid_after(after: &[char]) -> bool {
    matches!(after.first(), Some(c) if *c != ',' && *c != ')')
}
fn rstrip_ws(t: &[char]) -> &[char] {
    let mut e = t.len();
    while e > 0 && py_isspace(t[e - 1]) {
        e -= 1;
    }
    &t[..e]
}
fn lstrip_ws(t: &[char]) -> &[char] {
    let mut s = 0;
    while s < t.len() && py_isspace(t[s]) {
        s += 1;
    }
    &t[s..]
}
fn contains_word(t: &[char], p: &str) -> bool {
    re(p).search(t, 0).is_some()
}
fn replace_all(text: &[char], from: &[char], to: &[char]) -> Text {
    if from.is_empty() {
        return text.to_vec();
    }
    let mut out = vec![];
    let mut i = 0;
    while i < text.len() {
        if text[i..].starts_with(from) {
            out.extend(to);
            i += from.len();
        } else {
            out.push(text[i]);
            i += 1;
        }
    }
    out
}
fn lit(t: &[char], p: &str, to: &str) -> Text {
    sub(&re(p), t, &cs(to))
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> R<Vec<(String, Text)>> {
    let none: R<Vec<(String, Text)>> = Ok(vec![]);
    let Some(part) = view(source, name) else { return none };
    if contains_word(slice(&part.clean, part.opening, part.end), r"\b(?:volatile|asm|__asm__|switch|return)\b") {
        return none;
    }
    let (clean, lo) = (&part.clean, part.opening + 1);
    let hi_found = rfind_char_from(clean, '}', lo, part.end);
    let Some(hi) = hi_found else { return none };
    let Some(top) = statements(clean, lo as isize, hi as isize) else { return Err(()) };
    let mut buffers: Vec<(Text, (usize, usize))> = vec![];
    let mut scalars: Vec<(Text, (usize, usize))> = vec![];
    fn put(v: &mut Vec<(Text, (usize, usize))>, k: Text, span: (usize, usize)) {
        match v.iter_mut().find(|(n, _)| *n == k) {
            Some(slot) => slot.1 = span,
            None => v.push((k, span)),
        }
    }
    let buffer_p = format!(
        r"(?:(?:char|s8|u8)\s+(?P<a>{IDENT})\s*\[\s*(?:0x40|64)\s*\]|(?:f32|float|s32|u32)\s+(?P<b>{IDENT})\s*\[\s*(?:0x10|16)\s*\]|(?:f32|float)\s+(?P<c>{IDENT})\s*\[\s*4\s*\]\s*\[\s*4\s*\])\s*;"
    );
    let scalar_p = format!(r"(?:char|s8|u8|f32|float|s32|u32|int|void)\s*\**\s*(?P<name>{IDENT})\s*;");
    for &(start, end) in &top {
        let text = slice(clean, start, end);
        if let Some(f) = fullm(&buffer_p, text) {
            let key = f.g(text, "a").or_else(|| f.g(text, "b")).or_else(|| f.g(text, "c")).unwrap().to_vec();
            put(&mut buffers, key, (start, end));
        } else if let Some(f) = fullm(&scalar_p, text) {
            put(&mut scalars, f.g(text, "name").unwrap().to_vec(), (start, end));
        }
    }
    if buffers.len() < 3 {
        return none;
    }
    let bget = |k: &[char]| buffers.iter().find(|(n, _)| n == k).map(|x| x.1);
    let sget = |k: &[char]| scalars.iter().find(|(n, _)| n == k).map(|x| x.1);

    let window = slice(clean, lo - 1, hi);
    let mut stores: Vec<(Hit, (Text, Text, Vec<bool>))> = vec![];
    for found in hits(r"(?<=[;{}:])\s*(?P<lhs>\*[^;{}=]*?)\s*=(?!=)\s*(?P<rhs>[^;]*);", window) {
        let terms = sum_terms(found.g(window, "rhs").unwrap())?;
        if let Some(terms) = terms {
            if let Some(ops) = operands(&terms) {
                stores.push((found, ops));
            }
        }
    }
    if stores.len() != 1 {
        return none;
    }
    let (store, (row, column, order)) = stores.pop().unwrap();
    let store_lhs = store.g(window, "lhs").unwrap().to_vec();
    let at = lo - 1 + store.span("lhs").unwrap().0;

    let Some(first) = top.iter().position(|&(s, e)| s <= at && at < e) else { return none };
    let start = top[first].0;
    let labels: Vec<Text> = re(&format!(r"(?<![\w?:])({IDENT})\s*:(?!:)"))
        .find_all(slice(clean, start, top[first].1))
        .iter()
        .map(|m| slice(slice(clean, start, top[first].1), m[2].unwrap(), m[3].unwrap()).to_vec())
        .collect();
    let goto = |label: &[char], t: &[char]| contains_word(t, &format!(r"\bgoto\s+{}\s*;", st(label)));
    let mut last = first;
    for i in first + 1..top.len() {
        if labels.iter().any(|l| goto(l, slice(clean, top[i].0, top[i].1))) {
            last = i;
        }
    }
    let end = top[last].1;
    let region = slice(clean, start, end).to_vec();
    let mut outside = slice(clean, lo, start).to_vec();
    outside.extend(slice(clean, end, hi));
    if labels.iter().any(|l| goto(l, &outside)) {
        return none;
    }

    let Some(target) = fullm(&format!(r"\*\s*(?P<dst>{IDENT})"), &store_lhs) else { return none };
    let dst = target.g(&store_lhs, "dst").unwrap().to_vec();
    let points = assignments(&region, &dst);
    if points.len() != 1 {
        return none;
    }
    let value: Text = points[0].g(&region, "value").unwrap().iter().copied().filter(|&c| !py_isspace(c)).collect();
    let Some(place) = fullm(&format!(r"(?:\((?:{FLOAT}|{BYTE})\))?(?:\((?:{BYTE})\))?\(?(?P<buf>{IDENT})\)?\+(?P<off>{IDENT})"), &value) else { return none };
    let (out, offset) = (place.g(&value, "buf").unwrap().to_vec(), place.g(&value, "off").unwrap().to_vec());
    if bget(&out).is_none() {
        return none;
    }
    let inits = assignments(&region, &offset);
    if inits.len() != 1 {
        return none;
    }
    let init_value = strip(inits[0].g(&region, "value").unwrap());
    let Some(scaled) = fullm(&format!(r"({IDENT})\s*(?:\*\s*(?:0x10|16)|<<\s*4)"), init_value) else { return none };
    let outer = slice(init_value, scaled.caps[2].unwrap(), scaled.caps[3].unwrap()).to_vec();
    let conditions: Vec<Text> = re(&format!(r"\b(?:if|while)\s*\(\s*({IDENT})\s*(?:<|!=)\s*(?:4|0x4)\s*\)"))
        .find_all(&region)
        .iter()
        .map(|m| slice(&region, m[2].unwrap(), m[3].unwrap()).to_vec())
        .collect();
    let inner_list: Vec<&Text> = conditions.iter().filter(|c| **c != outer).collect();
    if conditions.len() != 2 || inner_list.len() != 1 || !conditions.contains(&outer) {
        return none;
    }
    let inner = inner_list[0].clone();
    let walked: Vec<Text> = vec![row.clone(), column.clone(), offset.clone(), outer.clone(), inner.clone(), dst.clone()];
    let distinct: BTreeSet<&Text> = walked.iter().collect();
    if distinct.len() != 6 || !walked.iter().all(|v| sget(v).is_some()) {
        return none;
    }
    for cursor in [&row, &column] {
        let (s, e) = sget(cursor).unwrap();
        if re(r"(?:char|s8|u8|void)\s*\*").match_at(slice(clean, s, e), 0).is_none() {
            return none;
        }
    }

    let Some(braces) = brace_pairs(clean, start as isize, end as isize) else { return Err(()) };
    let Some(braces) = braces else { return none };
    let mut blocks: Vec<(usize, usize, usize)> = braces.iter().filter(|&&(o, c)| o < at && at < c).map(|&(o, c)| (c - o, o, c)).collect();
    blocks.sort();
    let Some(&(_, inner_open, inner_close)) = blocks.first() else { return none };
    let within = |pos: usize| inner_open < start + pos && start + pos < inner_close;

    let body_lo_end = slice(clean, lo, end).to_vec();
    let mut sources: Vec<(Text, usize)> = vec![];
    for cursor in [&row, &column] {
        let starts = assignments(&body_lo_end, cursor);
        if starts.len() != 1 {
            return none;
        }
        let v = strip(starts[0].g(&body_lo_end, "value").unwrap());
        let Some(buf) = fullm(&format!(r"(?:\(\s*(?:{IDENT})\s*\*\s*\)\s*)?(?&)?({IDENT})"), v) else { return none };
        let b = slice(v, buf.caps[2].unwrap(), buf.caps[3].unwrap()).to_vec();
        if bget(&b).is_none() {
            return none;
        }
        sources.push((b, lo + starts[0].start()));
    }
    let (a, b) = (sources[0].0.clone(), sources[1].0.clone());
    let mut three: Vec<&Text> = vec![&a, &b, &out];
    three.sort();
    three.dedup();
    if three.len() != 3 || !(start <= sources[1].1 && sources[1].1 < inner_open) {
        return none;
    }
    let mut counts: Vec<usize> = vec![];
    for counter in [&outer, &inner] {
        let starts = assignments(&body_lo_end, counter);
        if starts.len() != 1 || strip(starts[0].g(&body_lo_end, "value").unwrap()) != ['0'] {
            return none;
        }
        counts.push(lo + starts[0].start());
    }
    let (count_outer, count_inner) = (counts[0], counts[1]);
    let row_step = step_by(&region, &row, 0x10)?;
    let column_step = step_by(&region, &column, 4)?;
    let offset_step = step_by(&region, &offset, 4)?;
    let outer_step = step_by(&region, &outer, 1)?;
    let inner_step = step_by(&region, &inner, 1)?;
    let (Some(row_step), Some(column_step), Some(offset_step), Some(outer_step), Some(inner_step)) = (row_step, column_step, offset_step, outer_step, inner_step) else { return none };
    if within(row_step.start())
        || within(outer_step.start())
        || within(inits[0].start())
        || ![column_step.start(), offset_step.start(), inner_step.start(), points[0].start()].iter().all(|&p| within(p))
        || points[0].start() >= offset_step.start()
        || start + column_step.start() < at
        || !(start <= count_inner && count_inner < inner_open)
        || count_outer > inner_open
        || sources[0].1 > inner_open
    {
        return none;
    }

    // nothing else happens in the loops
    let (o, i_) = (st(&outer), st(&inner));
    let mut rest = lit(&region, &format!(r"\b(?:if|while)\s*\(\s*(?:{o}|{i_})\s*(?:<|!=)\s*(?:4|0x4)\s*\)"), " ");
    rest = lit(&rest, r"\bwhile\s*\(\s*0\s*\)|\bdo\b", " ");
    let lhs_start = store.span("lhs").unwrap().0 - store.start();
    let store_text = slice(window, store.start(), store.end());
    rest = replace_all(&rest, slice_from(store_text, lhs_start), &cs(" "));
    let alt = labels.iter().map(|l| st(l)).collect::<Vec<_>>().join("|");
    rest = lit(&rest, &format!(r"\bgoto\s+(?:{})\s*;", if alt.is_empty() { "_" } else { &alt }), " ");
    for label in &labels {
        rest = lit(&rest, &format!(r"(?<![\w]){}\s*:", st(label)), " ");
    }
    let loop_locals = walked.iter().map(|w| st(w)).collect::<Vec<_>>().join("|");
    rest = lit(&rest, &format!(r"(?<![\w.>*])(?:{loop_locals})\s*(?:\+\+|\+?=(?!=)[^;{{}}]*)\s*;"), " ");
    if rest.iter().any(|&c| !(py_isspace(c) || c == '{' || c == '}' || c == ';')) {
        return none;
    }

    // before the loops the cursors only start, or are passed on as their buffer
    let mut edits: Vec<Edit> = vec![];
    for (i, &(s, e)) in top.iter().enumerate() {
        if (first <= i && i <= last) || scalars.iter().any(|(_, sp)| *sp == (s, e)) {
            continue;
        }
        let text = slice(clean, s, e);
        let used: Vec<&Text> = walked.iter().filter(|v| contains_word(text, &format!(r"(?<![\w.>]){}\b", st(v)))).collect();
        if used.is_empty() {
            continue;
        }
        if i > last {
            return none;
        }
        if let Some(lone) = fullm(&format!(r"({IDENT})\s*=(?!=)[^;]*;"), text) {
            let l = slice(text, lone.caps[2].unwrap(), lone.caps[3].unwrap());
            if l == row.as_slice() || l == outer.as_slice() {
                edits.push((s, e, vec![]));
                continue;
            }
        }
        if used.iter().any(|u| **u != row) || re(&format!(r"{IDENT}\s*\(")).match_at(text, 0).is_none() {
            return none;
        }
        for u in re(&format!(r"(?<![\w.>]){}\b", st(&row))).find_all(text) {
            let (us, ue) = (u[0].unwrap(), u[1].unwrap());
            if invalid_before(rstrip_ws(slice(text, 0, us))) || invalid_after(lstrip_ws(slice_from(text, ue))) {
                return none;
            }
            edits.push((s + us, s + ue, a.clone()));
        }
    }
    let mut masked = slice(clean, lo, start).to_vec();
    masked.extend(std::iter::repeat(' ').take(end - start));
    masked.extend(slice(clean, end, hi));
    for buf in [&a, &b, &out] {
        for u in re(&format!(r"(?<![\w.>]){}\b", st(buf))).find_all(&masked) {
            let s = lo + u[0].unwrap();
            let (bs, be) = bget(buf).unwrap();
            if bs <= s && s < be {
                continue;
            }
            if let Some(&(x, _)) = top.iter().find(|&&(x, y)| x <= s && s < y) {
                if edits.iter().any(|e| e.0 == x) {
                    continue;
                }
            }
            if invalid_before(rstrip_ws(slice(clean, lo, s))) || invalid_after(lstrip_ws(slice(clean, s + buf.len(), hi))) {
                return none;
            }
        }
    }

    let mut all_text = part.clean.clone();
    all_text.push(' ');
    all_text.extend(header);
    let taken: BTreeSet<Text> = re(IDENT).find_all(&all_text).iter().map(|m| slice(&all_text, m[0].unwrap(), m[1].unwrap()).to_vec()).filter(|w| !walked.contains(w)).collect();
    let pair = [("i", "j"), ("row", "col"), ("r", "c")].into_iter().find(|(x, y)| !taken.contains(&cs(x)) && !taken.contains(&cs(y)));
    let Some((i_name, j_name)) = pair else { return none };
    for local in &walked {
        let (s, e) = sget(local).unwrap();
        edits.push((s, e, vec![]));
    }
    for buf in [&a, &b, &out] {
        let (s, e) = bget(buf).unwrap();
        edits.push((s, e, cs(&format!("f32 {}[4][4];", st(buf)))));
    }
    let gap = slice(source, lo, top[0].0);
    let trailing = blank_tail(gap);
    let mut indent = slice(gap, trailing[0].unwrap(), trailing[1].unwrap()).to_vec();
    if indent.is_empty() {
        indent = cs("    ");
    }
    let ind = st(&indent);
    let counters_after = buffers.iter().chain(scalars.iter()).map(|(_, sp)| sp.1).max().unwrap();
    edits.push((counters_after, counters_after, cs(&format!("\n{ind}s32 {i_name};\n{ind}s32 {j_name};"))));

    let child = |firsts: &[bool]| -> Text {
        let (an, bn, on) = (st(&a), st(&b), st(&out));
        let products: Vec<String> = firsts
            .iter()
            .enumerate()
            .map(|(k, &row_first)| {
                let (left, right) = (format!("{an}[{i_name}][{k}]"), format!("{bn}[{k}][{j_name}]"));
                if row_first { format!("{left} * {right}") } else { format!("{right} * {left}") }
            })
            .collect();
        let loops = format!(
            "for ({i_name} = 0; {i_name} < 4; {i_name}++) {{\n{ind}{ind}for ({j_name} = 0; {j_name} < 4; {j_name}++) {{\n{ind}{ind}{ind}{on}[{i_name}][{j_name}] = {};\n{ind}{ind}}}\n{ind}}}",
            products.join(" + ")
        );
        let mut all = edits.clone();
        all.push((start, end, cs(&loops)));
        edit(source, &all)
    };
    let mut result: Vec<(String, Text)> = vec![];
    for firsts in [vec![true; 4], order, vec![false; 4]] {
        let text = lit(&child(&firsts), r"\n(?:[ \t]*\n)+", "\n");
        let item = (FAMILY.to_string(), text);
        if !result.contains(&item) {
            result.push(item);
        }
    }
    Ok(result)
}

/// `clean.rfind(ch, lo, end)`.
fn rfind_char_from(clean: &[char], ch: char, lo: usize, end: usize) -> Option<usize> {
    let p = rfind_char(clean, ch, end);
    (p >= lo as isize).then_some(p as usize)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "walked_matrix_product.variants" => {
            let header = if a.len() > 2 { text(a[2]) } else { vec![] };
            Some(match variants(&text(a[0]), &text(a[1]), &header) {
                Err(()) => "ni".to_string(),
                Ok(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
            })
        }
        _ => None,
    }
}
