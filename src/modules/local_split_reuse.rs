//! local_split_reuse.py: a local's live ranges given their own variables, or a value given a local it did not have.
//! Public: [`variants`]`(source, name, header)`. Complete (the typed `_scan` kernels the Python may use answer as its loops do).
//! `None` (`ni`) only where the Python raises (an unclosed block opening in `_defining_chains`, a function whose text has no
//! indented line for `_insert_declaration`).
use super::integer_repair_support::{address_taken, edit, view, View, IDENT};
use super::local_weight_ladder::declaration;
use super::pattern_repairs::{finditer, group, lstrip, re, re_m, rstrip, slice, slice_from, Edit};
use super::wave3_m_util::strip;
use super::{cs, escape};
use crate::scan::py_isspace;
use std::collections::BTreeSet;

type Text = Vec<char>;
type Out = Vec<(String, Text)>;
type R<T> = Option<T>;
/// `{opening: closing}` in the order the closings were met.
type Blocks = Vec<(usize, usize)>;
type Declared = Vec<(Text, (Text, Text))>;

const FAMILY_SPLIT: &str = "local_split_new";
const FAMILY_CURSOR: &str = "loop_cursor_own_temp";
const FAMILY_BASE: &str = "call_result_base_local";
const FAMILY_TEST: &str = "call_assigned_in_test";
const LIMIT: usize = 8;
const PLAIN: [&str; 12] = ["if", "else", "while", "for", "do", "switch", "return", "goto", "break", "continue", "case", "default"];

fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn esc(t: &[char]) -> String {
    st(&escape(t))
}
fn has(p: &str, t: &[char]) -> bool {
    re(p).search(t, 0).is_some()
}
fn is_plain(w: &[char]) -> bool {
    PLAIN.contains(&st(w).as_str())
}
fn split_ws(t: &[char]) -> Vec<&[char]> {
    t.split(|c| py_isspace(*c)).filter(|w| !w.is_empty()).collect()
}
fn rfind(clean: &[char], c: char, lo: usize, hi: usize) -> isize {
    let hi = hi.min(clean.len());
    if lo >= hi {
        return -1;
    }
    clean[lo..hi].iter().rposition(|x| *x == c).map_or(-1, |p| (lo + p) as isize)
}
fn find_char(clean: &[char], c: char, from: usize) -> isize {
    if from > clean.len() {
        return -1;
    }
    clean[from..].iter().position(|x| *x == c).map_or(-1, |p| (from + p) as isize)
}

/// `_matches(clean, lo, hi)`.
fn matches(clean: &[char], lo: usize, hi: usize) -> Blocks {
    let mut stack: Vec<usize> = vec![];
    let mut out: Blocks = vec![];
    for at in lo..hi.min(clean.len()) {
        if clean[at] == '{' {
            stack.push(at);
        } else if clean[at] == '}' {
            if let Some(o) = stack.pop() {
                match out.iter_mut().find(|(k, _)| *k == o) {
                    Some(e) => e.1 = at,
                    None => out.push((o, at)),
                }
            }
        }
    }
    out
}

fn block_of(blocks: &Blocks, o: usize) -> Option<usize> {
    blocks.iter().find(|(k, _)| *k == o).map(|(_, v)| *v)
}

/// `_enclosing(blocks, at)` and `_innermost`.
fn enclosing(blocks: &Blocks, at: usize) -> Option<(usize, usize)> {
    blocks.iter().copied().filter(|(o, c)| *o < at && at < *c).min_by_key(|(o, c)| c - o)
}

/// `_balanced(clean, start)` (`start` may be -1 as `str.find` leaves it).
pub fn balanced(clean: &[char], start: isize) -> isize {
    let mut depth: i64 = 0;
    let n = clean.len() as isize;
    let mut at = start;
    while at < n {
        let idx = if at < 0 { (n + at) as usize } else { at as usize };
        if n == 0 {
            break;
        }
        match clean[idx] {
            '(' => depth += 1,
            ')' => depth -= 1,
            _ => {}
        }
        if depth == 0 {
            return at + 1;
        }
        at += 1;
    }
    -1
}

/// `_locals(part)`.
fn locals_of(part: &View) -> Declared {
    let mut out: Declared = vec![];
    let pos = part.opening + 1;
    for line in slice(&part.clean, pos, part.end).split(|c| *c == '\n') {
        let stripped = strip(line);
        if stripped.is_empty() {
            continue;
        }
        match declaration(line) {
            None => {
                if super::wave3_m_util::fullmatch(&[&cs(r"[\w\s*\[\]]+;")], 0, stripped).is_some() && !is_plain(split_ws(stripped)[0]) {
                    continue;
                }
                break;
            }
            Some(m) => {
                let name = group(line, &m, 4).to_vec();
                let mut kind = group(line, &m, 2).to_vec();
                kind.extend_from_slice(rstrip(group(line, &m, 3)));
                match out.iter_mut().find(|(k, _)| *k == name) {
                    Some(e) => e.1 = (kind, line.to_vec()),
                    None => out.push((name, (kind, line.to_vec()))),
                }
            }
        }
    }
    out
}

fn decl_type(line: &[char]) -> Option<Text> {
    let m = declaration(line)?;
    let mut kind = group(line, &m, 2).to_vec();
    kind.extend_from_slice(rstrip(group(line, &m, 3)));
    Some(kind)
}

/// `_insert_declaration(source, part, declaration, after=None)`.
pub fn insert_declaration(source: &[char], part: &View, decl: &str, after: Option<&[char]>) -> R<Text> {
    let clean = &part.clean;
    let at = part.opening + 1;
    let mut end = at;
    let mut chosen: Option<usize> = None;
    let region = slice(clean, at, part.end);
    for line in region.split(|c| *c == '\n').skip(1) {
        let stripped = strip(line);
        let at_line: isize = if line.is_empty() {
            end as isize
        } else {
            super::pattern_repairs::find_text(clean, line, end).map_or(-1, |p| p as isize)
        };
        if stripped.is_empty() {
            continue;
        }
        let ok = declaration(line).is_some()
            || (super::wave3_m_util::fullmatch(&[&cs(r"[\w\s*\[\]]+;")], 0, stripped).is_some() && !is_plain(split_ws(stripped)[0]));
        if !ok {
            break;
        }
        end = (at_line + line.len() as isize).max(0) as usize;
        if let (Some(a), Some(kind)) = (after, decl_type(line)) {
            if kind == a {
                chosen = Some(end);
            }
        }
    }
    if after.is_some() {
        if let Some(c) = chosen {
            end = c;
        }
    }
    let tail = slice_from(source, part.opening);
    let m = re(r"\n([ \t]*)\S").search(tail, 0)?;
    let ind = group(tail, &m, 1);
    let indent = if ind.is_empty() { "    ".to_string() } else { st(ind) };
    Some(edit(source, &[(end, end, cs(&format!("\n{indent}{decl}")))]))
}

fn decl_text(kind: &[char], name: &str) -> String {
    if kind.last() == Some(&'*') {
        format!("{}{name};", st(kind))
    } else {
        format!("{} {name};", st(kind))
    }
}

/// `_uses(clean, name, lo, hi)`.
fn uses(clean: &[char], name: &[char], lo: usize, hi: usize) -> Vec<usize> {
    let region = slice(clean, lo, hi);
    re(&format!(r"(?<![\w.])(?<!->){}\b", esc(name))).find_all(region).iter().map(|m| lo + m[0].unwrap()).collect()
}

fn paren_depth(clean: &[char], lo: usize, at: usize) -> i64 {
    let r = slice(clean, lo, at);
    r.iter().filter(|c| **c == '(').count() as i64 - r.iter().filter(|c| **c == ')').count() as i64
}

type Def = (usize, usize, usize);

/// `_definitions(clean, name, lo, hi)`.
fn definitions(clean: &[char], name: &[char], lo: usize, hi: usize) -> Vec<Def> {
    let mut out = vec![];
    let region = slice(clean, lo, hi);
    for hit in re(&format!(r"(?<![\w.])(?<!->){}\s*=(?!=)", esc(name))).find_all(region) {
        let start = lo + hit[0].unwrap();
        let before = rstrip(slice(clean, lo, start)).last().copied();
        if !matches!(before, Some(';') | Some('{') | Some('}')) || paren_depth(clean, lo, start) != 0 {
            continue;
        }
        let e = find_char(clean, ';', lo + hit[1].unwrap());
        if e < 0 || e as usize >= hi {
            continue;
        }
        out.push((start, lo + hit[1].unwrap(), e as usize));
    }
    out
}

fn loops_of(clean: &[char], blocks: &Blocks, opening: usize) -> Vec<(usize, usize)> {
    let mut out = vec![];
    for (start, end) in blocks {
        let head = rstrip(slice(clean, opening, *start));
        if head.ends_with(&cs("do")) {
            out.push((opening + head.len() - 2, *end));
        } else if head.last() == Some(&')') {
            let (mut depth, mut at) = (0i64, head.len());
            while at > 0 {
                at -= 1;
                depth += (head[at] == ')') as i64 - (head[at] == '(') as i64;
                if depth == 0 {
                    break;
                }
            }
            let pre = &head[..at];
            if has(r"\b(?:for|while)\s*$", pre) {
                let m = re(r"(?:for|while)\s*$").search(pre, 0).unwrap();
                out.push((opening + m[0].unwrap(), *end));
            }
        }
    }
    out
}

fn read_before_in_loop(clean: &[char], loops: &[(usize, usize)], local: &[char], at: usize) -> bool {
    loops.iter().any(|(s, e)| *s < at && at < *e && !uses(clean, local, *s, at).is_empty())
}

fn comes_round(loops: &[(usize, usize)], definition: usize, use_: &[usize], defs: &[Def]) -> bool {
    loops.iter().filter(|(s, e)| !(*s < definition && definition < *e)).any(|(s, e)| {
        use_.iter().any(|u| *s < *u && *u < *e) && defs.iter().any(|d| d.0 != definition && *s < d.0 && d.0 < *e)
    })
}

fn fresh(used: &BTreeSet<Text>, local: &[char]) -> String {
    let l = st(local);
    let trimmed = l.trim_end_matches(|c: char| c.is_ascii_digit());
    let base = if trimmed.is_empty() { "v".to_string() } else { trimmed.to_string() };
    let mut number = if base == "p" && !used.contains(&cs("p")) { 1 } else { 2 };
    while used.contains(&cs(&format!("{base}{number}"))) {
        number += 1;
    }
    format!("{base}{number}")
}

fn holds(blocks: &Blocks, definition: usize, use_: usize) -> bool {
    match enclosing(blocks, definition) {
        None => true,
        Some((o, c)) => o < use_ && use_ < c,
    }
}

fn defining_chains(clean: &[char], blocks: &Blocks, defs: &[Def]) -> R<Vec<(usize, usize)>> {
    let mut out = vec![];
    let mut starts: Vec<(usize, usize)> = vec![];
    let mut openings: Vec<usize> = blocks.iter().map(|b| b.0).collect();
    openings.sort();
    for opening in openings {
        let head = rstrip(slice(clean, 0, opening));
        if head.last() != Some(&')') {
            continue;
        }
        let (mut depth, mut at) = (0i64, head.len());
        while at > 0 {
            at -= 1;
            depth += (head[at] == ')') as i64 - (head[at] == '(') as i64;
            if depth == 0 {
                break;
            }
        }
        let lead = rstrip(slice(clean, 0, at));
        if lead.ends_with(&cs("if")) && !rstrip(slice(clean, 0, lead.len() - 2)).ends_with(&cs("else")) {
            starts.push((lead.len() - 2, opening));
        }
    }
    for (begin, opening) in starts {
        let mut arms: Vec<(usize, usize)> = vec![];
        let mut fin = false;
        let mut at = opening;
        loop {
            let close = block_of(blocks, at)?;
            arms.push((at, close));
            let rest = slice_from(clean, close + 1);
            let stripped = lstrip(rest);
            if !stripped.starts_with(&cs("else")) {
                break;
            }
            let after = lstrip(&stripped[4..]);
            let offset = clean.len() - after.len();
            if after.first() == Some(&'{') {
                arms.push((offset, block_of(blocks, offset)?));
                fin = true;
                break;
            }
            if !after.starts_with(&cs("if")) {
                break;
            }
            let paren = find_char(clean, '(', offset);
            let stop = balanced(clean, paren);
            let nxt = if stop > 0 { find_char(clean, '{', stop as usize) } else { -1 };
            if nxt < 0 || block_of(blocks, nxt as usize).is_none() {
                break;
            }
            at = nxt as usize;
        }
        if fin && arms.iter().all(|arm| defs.iter().any(|d| enclosing(blocks, d.0) == Some(*arm))) {
            out.push((begin, arms.last().unwrap().1));
        }
    }
    Some(out)
}

fn exposed(clean: &[char], blocks: &Blocks, defs: &[Def], local: &[char], lo: usize, hi: usize) -> R<bool> {
    let chains = defining_chains(clean, blocks, defs)?;
    let written: BTreeSet<usize> = defs.iter().map(|d| d.0).collect();
    for u in uses(clean, local, lo, hi) {
        if written.contains(&u) {
            continue;
        }
        if defs.iter().any(|d| lo <= d.0 && d.0 < u && holds(blocks, d.0, u)) {
            continue;
        }
        if chains.iter().any(|(s, e)| *e >= lo && *e < u && holds(blocks, *s, u)) {
            continue;
        }
        return Some(true);
    }
    Some(false)
}

fn rename_edits(span: &[usize], local: &[char], new: &str) -> Vec<Edit> {
    span.iter().map(|at| (*at, *at + local.len(), cs(new))).collect()
}

fn split_children(source: &[char], part: &View, name: &[char], declared: &Declared) -> R<Out> {
    let mut out: Out = vec![];
    let clean = &part.clean;
    let (lo, hi) = (part.opening + 1, part.end);
    let blocks = matches(clean, part.opening, part.end);
    let loops = loops_of(clean, &blocks, part.opening);
    let body = slice(clean, lo, hi);
    let mut used: BTreeSet<Text> = re(IDENT).find_all(body).iter().map(|m| body[m[0].unwrap()..m[1].unwrap()].to_vec()).collect();
    let whole = (part.opening, part.end);
    for (local, (kind, _line)) in declared {
        if address_taken(body, local) {
            continue;
        }
        let defs = definitions(clean, local, lo, hi);
        for index in 0..defs.len().saturating_sub(1) {
            let (first, second) = (defs[index], defs[index + 1]);
            if !uses(clean, local, second.1, second.2).is_empty() {
                continue;
            }
            let block = enclosing(&blocks, first.0).unwrap_or(whole);
            let other = enclosing(&blocks, second.0).unwrap_or(whole);
            if !(block.0 <= other.0 && other.1 <= block.1) {
                continue;
            }
            let new = fresh(&used, local);
            let exp = other != block && exposed(clean, &blocks, &defs, local, other.1, hi)?;
            let mut span = vec![first.0];
            span.extend(uses(clean, local, first.1, second.0));
            if !read_before_in_loop(clean, &loops, local, first.0) && !exp && !comes_round(&loops, first.0, &span[1..], &defs) {
                let child = edit(source, &rename_edits(&span, local, &new));
                if let Some(moved) = view(&child, name) {
                    out.push((FAMILY_SPLIT.to_string(), insert_declaration(&child, &moved, &decl_text(kind, &new), None)?));
                }
            }
            let following: Vec<Def> = defs[index + 2..].iter().copied().filter(|d| enclosing(&blocks, d.0).unwrap_or(whole) == other).collect();
            let stop = following.first().map_or(other.1, |f| f.0);
            if other != whole && exp {
                continue;
            }
            // A definition inside an arm that a join still reads (an `s * 2` in the `then` arm and in the `else`, read
            // after both) must keep its name: renamed, the join reads an older value on that path. It is the arm's last
            // word, so with the arm's definitions left out, a later use nothing else covers is one it reaches.
            if other != whole && following.is_empty() {
                let rest: Vec<Def> = defs.iter().copied().filter(|d| !(other.0 < d.0 && d.0 < other.1)).collect();
                if exposed(clean, &blocks, &rest, local, other.1, hi)? {
                    continue;
                }
            }
            let mut span = vec![second.0];
            span.extend(uses(clean, local, second.1, stop));
            if !read_before_in_loop(clean, &loops, local, second.0) && !comes_round(&loops, second.0, &span[1..], &defs) {
                if let Some(f) = following.first() {
                    span.extend(uses(clean, local, f.1, f.2));
                }
                let child = edit(source, &rename_edits(&span, local, &new));
                if let Some(moved) = view(&child, name) {
                    out.push((FAMILY_SPLIT.to_string(), insert_declaration(&child, &moved, &decl_text(kind, &new), None)?));
                }
            }
            used.insert(cs(&new));
        }
    }
    Some(out)
}

fn cursor_children(source: &[char], part: &View, name: &[char], declared: &Declared) -> R<Out> {
    let mut out: Out = vec![];
    let clean = &part.clean;
    let region = slice(clean, part.opening, part.end);
    let mut used: BTreeSet<Text> = re(IDENT).find_all(region).iter().map(|m| region[m[0].unwrap()..m[1].unwrap()].to_vec()).collect();
    for hit in re(r"(?<![\w.])for\s*\(\s*;").find_all(region) {
        let lp = part.opening + hit[0].unwrap();
        let open_at = find_char(clean, '(', lp);
        let close = balanced(clean, open_at);
        if close < 0 {
            continue;
        }
        let (open_at, close) = (open_at as usize, close as usize);
        let inner = slice(clean, open_at + 1, close.saturating_sub(1));
        let pieces: Vec<&[char]> = inner.split(|c| *c == ';').collect();
        if pieces.len() != 3 {
            continue;
        }
        for (local, (kind, _line)) in declared {
            if uses(pieces[1], local, 0, pieces[1].len()).is_empty() {
                continue;
            }
            let mut at = lp;
            for _ in 0..4 {
                let ended = rstrip(slice(clean, 0, at));
                if ended.last() != Some(&';') {
                    break;
                }
                let stop = ended.len() - 1;
                let begin = rfind(clean, ';', part.opening, stop).max(rfind(clean, '{', part.opening, stop)).max(rfind(clean, '}', part.opening, stop));
                let begin_u = (begin + 1) as usize;
                let previous = slice(clean, begin_u, stop);
                let found = super::wave3_m_util::fullmatch(&[&cs(&format!(r"(\s*){}\s*=(?!=)\s*[^;{{}}]+", esc(local)))], 0, previous);
                if let Some(f) = found {
                    let new = fresh(&used, &cs("p"));
                    let first = begin_u + f[3].unwrap() - f[2].unwrap();
                    let wh = open_at + 1;
                    let child = edit(source, &[(first, first + local.len(), cs(&new)), (wh, wh, cs(&format!("{} = {new}", st(local))))]);
                    if let Some(moved) = view(&child, name) {
                        out.push((FAMILY_CURSOR.to_string(), insert_declaration(&child, &moved, &decl_text(kind, &new), None)?));
                        let beside = insert_declaration(&child, &moved, &decl_text(kind, &new), Some(kind))?;
                        let item = (FAMILY_CURSOR.to_string(), beside);
                        if !out.contains(&item) {
                            out.push(item);
                        }
                        used.insert(cs(&new));
                    }
                    break;
                }
                if !uses(previous, local, 0, previous.len()).is_empty() || has(r"[{}]", previous) {
                    break;
                }
                at = begin_u;
            }
        }
    }
    Some(out)
}

pub fn return_type(header: &[char], callee: &[char]) -> Text {
    let pattern = format!(
        r"^\s*(?:extern\s+)?((?:(?:const|struct|unsigned)\s+)*{IDENT}[\s*]*?)\s*\b{}\s*\(",
        esc(callee)
    );
    match re_m(&pattern).search(header, 0) {
        Some(m) => {
            let t = group(header, &m, 1);
            let mut out: Text = vec![];
            let mut pending_space = false;
            for c in t {
                if py_isspace(*c) {
                    pending_space = true;
                } else {
                    if pending_space {
                        out.push(' ');
                    }
                    pending_space = false;
                    out.push(*c);
                }
            }
            if pending_space {
                out.push(' ');
            }
            strip(&out).to_vec()
        }
        None => vec![],
    }
}

fn base_children(source: &[char], part: &View, name: &[char], declared: &Declared, header: &[char]) -> R<Out> {
    let mut out: Out = vec![];
    let clean = &part.clean;
    let region = slice(clean, part.opening, part.end);
    let used: BTreeSet<Text> = re(IDENT).find_all(region).iter().map(|m| region[m[0].unwrap()..m[1].unwrap()].to_vec()).collect();
    let starts = re(r"(?:M2C_FIELD\s*\(\s*|\*\s*\(\s*[^()]*\*\s*\)\s*\(\s*\(\s*[su]8\s*\*\s*\)\s*)(?=[A-Za-z_])");
    let call_re = re(&format!(r"(?<![\w.>])({IDENT})\s*\("));
    let shape = format!(
        r"\s*(?:\*\s*\(\s*[^()]*\*\s*\)\s*\(\s*\(\s*[su]8\s*\*\s*\)\s*|\(\s*\*\s*\(\s*[^()]*\*\s*\)\s*\(\s*\(\s*[su]8\s*\*\s*\)\s*|M2C_FIELD\s*\(\s*)"
    );
    for hit in starts.find_all(region) {
        let call_at = part.opening + hit[1].unwrap();
        let Some(call) = call_re.match_at(clean, call_at) else { continue };
        let callee = group(clean, &call, 1).to_vec();
        if is_plain(&callee) {
            continue;
        }
        let stop = balanced(clean, call[1].unwrap() as isize - 1);
        if stop < 0 {
            continue;
        }
        let stop = stop as usize;
        let text = slice(clean, call_at, stop).to_vec();
        let begin = rfind(clean, ';', part.opening, call_at).max(rfind(clean, '{', part.opening, call_at)).max(rfind(clean, '}', part.opening, call_at));
        let begin_u = (begin + 1) as usize;
        let statement = slice(clean, begin_u, call_at);
        if super::wave3_m_util::fullmatch(&[&cs(&shape)], 0, statement).is_none() {
            continue;
        }
        let mut kind = return_type(header, &callee);
        if kind.is_empty() {
            kind = cs("void *");
        }
        if kind.last() != Some(&'*') {
            continue;
        }
        let lead = statement.len() - lstrip(statement).len();
        let first = begin_u + lead;
        let line = source[..first.min(source.len())].iter().rposition(|c| *c == '\n').map_or(0, |p| p + 1);
        let tail = slice_from(source, line);
        let indent: Text = tail.iter().copied().take_while(|c| *c == ' ' || *c == '\t').collect();
        let norm = |k: &[char]| -> Text {
            let mut v: Text = k.iter().copied().filter(|c| *c != ' ').collect();
            while v.last() == Some(&'*') {
                v.pop();
            }
            v
        };
        let old: Vec<Text> =
            declared.iter().filter(|(_, (k, _))| norm(k) == norm(&kind) && k.last() == Some(&'*')).map(|(l, _)| l.clone()).take(2).collect();
        let mut choices: Vec<(Text, Option<String>)> = old.into_iter().map(|l| (l, None)).collect();
        let fresh_name = format!("temp_{}", used.len());
        let dk: Text = if kind.last() == Some(&'*') { kind.clone() } else { let mut k = kind.clone(); k.push(' '); k };
        choices.push((cs(&fresh_name), Some(decl_text(&dk, &fresh_name))));
        for (local, declaration) in choices {
            let mut ins = local.clone();
            ins.extend(cs(" = "));
            ins.extend_from_slice(&text);
            ins.extend(cs(";\n"));
            ins.extend_from_slice(&indent);
            let mut child = edit(source, &[(call_at, stop, local.clone()), (first, first, ins)]);
            if let Some(d) = declaration {
                let Some(moved) = view(&child, name) else { continue };
                child = insert_declaration(&child, &moved, &d, None)?;
            }
            out.push((FAMILY_BASE.to_string(), child));
        }
    }
    Some(out)
}

fn test_children(source: &[char], part: &View, declared: &Declared) -> R<Out> {
    let mut out: Out = vec![];
    let clean = &part.clean;
    let region = slice(clean, part.opening, part.end);
    for (local, _) in declared {
        let ls = esc(local);
        for hit in re(&format!(r"(?<![\w.])(?<!->){ls}\s*=(?!=)\s*({IDENT}\s*\()")).find_all(region) {
            let start = part.opening + hit[0].unwrap();
            if !matches!(rstrip(slice(clean, part.opening, start)).last(), Some(';') | Some('{') | Some('}')) {
                continue;
            }
            let open_at = part.opening + hit[3].unwrap() - 1;
            let stop = balanced(clean, open_at as isize);
            if stop < 0 {
                continue;
            }
            let stop = stop as usize;
            let after: Text = slice(clean, stop, stop + 1).iter().copied().filter(|c| *c != ' ' && *c != '\t').collect();
            if after != cs(";") {
                continue;
            }
            let call_text = slice(clean, part.opening + hit[2].unwrap(), stop).to_vec();
            for test in re(r"\b(?:if|while)\s*\(").find_all(region) {
                let head = part.opening + test[1].unwrap() - 1;
                let close = balanced(clean, head as isize);
                if close < 0 || (head <= start && start as isize <= close) {
                    continue;
                }
                let close = close as usize;
                let span = slice(clean, head, close);
                let Some(rel) = super::pattern_repairs::find_text(span, &call_text, 0) else { continue };
                let at = head + rel;
                let prev: Text = slice(clean, head.max(at.saturating_sub(1)), at).iter().copied().filter(|c| *c != ' ' && *c != '\t').collect();
                // `strip(' \t')` only trims the ends: with one character the filter is the same
                if prev == cs("=") || has(&format!(r"{ls}\s*=\s*$"), slice(clean, head, at)) {
                    continue;
                }
                out.push((FAMILY_TEST.to_string(), edit(source, &[(at, at + call_text.len(), cs(&format!("({} = {})", st(local), st(&call_text))))])));
                break;
            }
        }
    }
    Some(out)
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> R<Out> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let body = slice(&part.clean, part.opening, part.end);
    if has(r"\b(?:volatile|asm|__asm__|goto)\b", body) || has_m_hash(body) {
        return Some(vec![]);
    }
    let declared = locals_of(&part);
    let mut out: Out = vec![];
    out.extend(split_children(source, &part, name, &declared)?);
    out.extend(cursor_children(source, &part, name, &declared)?);
    out.extend(base_children(source, &part, name, &declared, header)?);
    out.extend(test_children(source, &part, &declared)?);
    let mut seen: Out = vec![];
    for item in out {
        if item.1 != source && !seen.contains(&item) {
            seen.push(item);
        }
    }
    seen.truncate(LIMIT);
    Some(seen)
}

fn has_m_hash(body: &[char]) -> bool {
    re_m(r"^\s*#").search(body, 0).is_some()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "local_split_reuse.variants" => {
            if a.len() != 3 || a.iter().any(|x| *x == "none") {
                return Some("ni".into());
            }
            Some(match variants(&text(a[0]), &text(a[1]), &text(a[2])) {
                Some(r) => list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
                None => "ni".into(),
            })
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEADER: &str = "typedef int s32;\n";

    fn splits(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f"), &cs(HEADER)).unwrap_or_default().into_iter().filter(|(k, _)| k == FAMILY_SPLIT).map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn keeps_an_arm_definition_the_join_reads() {
        let src = "void f(s32 a) {\n    s32 v;\n    if (a == -1) {\n        v = a * 6;\n        g(v);\n        v = a * 2;\n        h();\n    } else {\n        v = a * 2;\n    }\n    g(v);\n}\n";
        let out = splits(src);
        assert!(out.iter().any(|t| t.contains("= a * 6;") && !t.contains("    v = a * 6;")), "{out:?}");
        assert!(out.iter().all(|t| t.contains("        v = a * 2;\n        h();")), "{out:?}");
    }
}
