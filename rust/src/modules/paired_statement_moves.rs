//! paired_statement_moves.py: two statement moves at once (the order a near-match needs when neither move helps alone).
//! Public Python-named functions: `split_declarations`, `single_moves`, `variants`, `wrapped_call_splits`
//! (`conflict` takes `Stmt` objects: Rust-private here). `random.Random(seed)` is `py_random::Random::from_int`; a `seed`
//! that is not an int, or a literal `int(text, 0)` rejects (`0123`), hands the case back.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close, finditer, group, py_int, re, re_m, rstrip, slice};
use super::py_random::Random;
use super::wave24a_util::{fullmatch, st};
use crate::pyre::{Regex, DOTALL};
use crate::scan::py_isspace;
use std::collections::{BTreeSet, HashSet};

type Text = Vec<char>;
pub type E = (usize, usize, Text);
pub type Names = BTreeSet<String>;

const FAMILIES: [&str; 2] = ["paired_statement_moves", "wrapped_call_split"];
const LIMIT: i128 = 64;
const MAX_STATEMENTS: i64 = 400;
const EXHAUSTIVE_MOVES: usize = 24;

const TYPES: [&str; 30] = [
    "char", "short", "int", "long", "float", "double", "void", "unsigned", "signed", "struct", "union", "enum", "register", "static",
    "extern", "const", "typedef", "u8", "u16", "u32", "u64", "s8", "s16", "s32", "s64", "f32", "f64", "volatile", "", "",
];
const KEYWORDS: [&str; 11] = ["if", "else", "for", "while", "do", "switch", "case", "default", "goto", "return", "break"];
// (`continue` and `sizeof` follow)

fn is_type(w: &str) -> bool {
    !w.is_empty() && TYPES.contains(&w)
}
fn is_keyword(w: &str) -> bool {
    KEYWORDS.contains(&w) || w == "continue" || w == "sizeof"
}
/// `KEYWORDS - {'sizeof'}`
fn is_keyword_ns(w: &str) -> bool {
    w != "sizeof" && is_keyword(w)
}

fn ch(s: &str) -> Text {
    s.chars().collect()
}

#[derive(Clone, Default)]
pub struct Stmt {
    pub start: usize,
    pub end: usize,
    pub names: Names,
    pub writes: Names,
    pub calls: bool,
    pub indirect_write: bool,
    pub indirect_read: bool,
    pub global_names: Names,
    pub global_writes: Names,
    pub writes_local: bool,
    pub unknown: bool,
    pub slot: Option<(String, i128)>,
}

fn skip_space(text: &[char], mut at: usize, stop: usize) -> usize {
    while at < stop && py_isspace(text[at]) {
        at += 1;
    }
    at
}

fn statement_end(text: &[char], at: usize, stop: usize) -> Option<usize> {
    let mut depth = 0i64;
    for pos in at..stop {
        match text[pos] {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            ';' if depth == 0 => return Some(pos + 1),
            _ => {}
        }
    }
    None
}

fn ident_word(t: &[char]) -> String {
    re(IDENT).match_at(t, 0).map_or(String::new(), |m| st(&t[..m[1].unwrap()]))
}

fn barrier_end(text: &[char], at: usize, stop: usize, blocks: &mut Vec<(usize, usize)>) -> Option<usize> {
    if text[at] == '{' {
        let end = close(text, at, '{', '}')?;
        if end > stop {
            return None;
        }
        blocks.push((at + 1, end - 1));
        return Some(end);
    }
    let word = ident_word(slice(text, at, stop));
    if ["if", "while", "for", "switch"].contains(&word.as_str()) {
        let mut pos = skip_space(text, at + word.len(), stop);
        if pos >= stop || text[pos] != '(' {
            return None;
        }
        pos = close(text, pos, '(', ')')?;
        pos = skip_space(text, pos, stop);
        if pos >= stop {
            return None;
        }
        let tail_word = ident_word(&text[pos..]);
        let nested = text[pos] == '{' || (!tail_word.is_empty() && is_keyword_ns(&tail_word));
        let end = if nested { barrier_end(text, pos, stop, blocks) } else { statement_end(text, pos, stop) }?;
        if word == "if" {
            let after = skip_space(text, end, stop);
            if re(r"else\b").match_at(slice(text, after, stop), 0).is_some() {
                let after = skip_space(text, after + 4, stop);
                let tail = slice(text, after, stop);
                let nest = (after < text.len() && text[after] == '{') || re(r"(?:if|for|while|do|switch)\b").match_at(tail, 0).is_some();
                return if nest { barrier_end(text, after, stop, blocks) } else { statement_end(text, after, stop) };
            }
        }
        return Some(end);
    }
    if word == "do" {
        let pos = skip_space(text, at + 2, stop);
        let end = if pos < text.len() && text[pos] == '{' { barrier_end(text, pos, stop, blocks) } else { statement_end(text, pos, stop) }?;
        let pos = skip_space(text, end, stop);
        re(r"while\b").match_at(slice(text, pos, stop), 0)?;
        return statement_end(text, pos, stop);
    }
    if word == "case" || word == "default" {
        let colon = (at..stop.min(text.len())).find(|&i| text[i] == ':')?;
        return Some(colon + 1);
    }
    if re(&format!(r"{IDENT}\s*:(?!:)")).match_at(slice(text, at, stop), 0).is_some() && !is_keyword(&word) {
        let colon = (at..text.len()).find(|&i| text[i] == ':')?;
        return Some(colon + 1);
    }
    statement_end(text, at, stop)
}

fn is_declaration(statement: &[char]) -> bool {
    let first = ident_word(statement);
    if !first.is_empty() && is_type(&first) {
        return true;
    }
    re(&format!(r"{IDENT}\s+\**\s*{IDENT}\s*[;,=\[]")).match_at(statement, 0).is_some()
}

fn runs_of(clean: &[char], start: usize, stop: usize, runs: &mut Vec<Vec<Stmt>>, limit: &mut i64) -> bool {
    let mut current: Vec<Stmt> = vec![];
    let mut blocks: Vec<(usize, usize)> = vec![];
    let mut at = start;
    let label = re(&format!(r"{IDENT}\s*:(?!:)"));
    loop {
        at = skip_space(clean, at, stop);
        if at >= stop {
            break;
        }
        let tail = slice(clean, at, stop);
        let word = ident_word(tail);
        let compound = clean[at] == '{' || (!word.is_empty() && is_keyword_ns(&word)) || (label.match_at(tail, 0).is_some() && !is_keyword(&word));
        let end = if compound { barrier_end(clean, at, stop, &mut blocks) } else { statement_end(clean, at, stop) };
        let Some(end) = end else { return false };
        if compound || is_declaration(&clean[at..end]) {
            if !current.is_empty() {
                runs.push(std::mem::take(&mut current));
            }
        } else {
            current.push(Stmt { start: at, end, ..Default::default() });
            *limit -= 1;
            if *limit < 0 {
                return false;
            }
        }
        at = end;
    }
    if !current.is_empty() {
        runs.push(current);
    }
    for (a, b) in blocks {
        if !runs_of(clean, a, b, runs, limit) {
            return false;
        }
    }
    true
}

fn py_sub_eq(t: &[char]) -> Text {
    // `re.sub(r'=.*', '', t)`: from each `=` to the end of its line
    super::csource::sub(&re(r"=.*"), t, &[])
}

pub fn declared(clean: &[char], opening: usize, end: usize) -> Names {
    let mut names = Names::new();
    let head = &clean[..opening];
    let signature: &[char] = match head.iter().rposition(|&c| c == '(') {
        Some(i) => &head[i + 1..],
        None => &[],
    };
    let ident = re(IDENT);
    for piece in signature.split(|&c| c == ',') {
        let found = ident.find_all(piece);
        if let Some(last) = found.last() {
            let w = st(&piece[last[0].unwrap()..last[1].unwrap()]);
            if !is_type(&w) {
                names.insert(w);
            }
        }
    }
    let body = slice(clean, opening + 1, end);
    let first = re(
        r"(?:^|(?<=[;{}]))\s*((?:register\s+|unsigned\s+|signed\s+|static\s+|const\s+)*(?:char|short|int|long|float|double|[su](?:8|16|32|64)|f32|f64|struct\s+\w+)\b[^;(){}]*);",
    );
    for hit in finditer(&first, body, 0, usize::MAX) {
        for piece in group(body, &hit, 1).split(|&c| c == ',') {
            let piece = py_sub_eq(piece);
            if let Some(last) = ident.find_all(&piece).last() {
                names.insert(st(&piece[last[0].unwrap()..last[1].unwrap()]));
            }
        }
    }
    let second = re(&format!(
        r"(?:^|(?<=[;{{}}]))\s*(?:register\s+|unsigned\s+|signed\s+|static\s+|const\s+)*(?:char|short|int|long|float|double|[su](?:8|16|32|64)|f32|f64|struct\s+\w+)\s*\**\s*({IDENT})\s*="
    ));
    for hit in finditer(&second, body, 0, usize::MAX) {
        names.insert(st(group(body, &hit, 1)));
    }
    names
}

fn number_literal() -> Regex {
    re(r"\b(?:0[xX][0-9a-fA-F]+|\d+(?:\.\d*)?)[uUlLfF]*\b")
}
fn assign_re() -> Regex {
    re(r"(?<![=!<>+\-*/%&|^])(?:[+\-*/%&|^]|<<|>>)?=(?!=)")
}
fn unary_memory() -> Regex {
    re(r"(?:^|[=(,+\-*/&|<>!?:;~]\s*)(?:\*|&(?!&))")
}

fn idents(t: &[char]) -> Vec<String> {
    re(IDENT).find_all(t).iter().map(|m| st(&t[m[0].unwrap()..m[1].unwrap()])).collect()
}

fn strip_ws(t: &[char]) -> &[char] {
    super::csource::strip(t)
}

/// `int(text, 0)`: `None` when Python raises (`0123`) or the value does not fit.
fn int_base0(t: &[char]) -> Option<i128> {
    if t.len() >= 2 && t[0] == '0' && (t[1] == 'x' || t[1] == 'X') {
        return py_int(t, 16);
    }
    if t.len() > 1 && t[0] == '0' {
        return if t.iter().all(|&c| c == '0') { Some(0) } else { None };
    }
    py_int(t, 10)
}

/// `_facts`: `Err(())` when Python raises (the case is handed back).
fn facts(clean: &[char], stmt: &mut Stmt, locals: &Names, macros: &Names) -> Result<(), ()> {
    let text = &clean[stmt.start..stmt.end - 1];
    let words = super::csource::sub(&number_literal(), text, &[' ']);
    let names: Names = idents(&words).into_iter().filter(|n| !is_keyword(n) && !is_type(n)).collect();
    stmt.names = names.clone();
    if names.iter().any(|n| macros.contains(n)) || re(r"\b(?:asm|__asm__)\b|\?|,(?![^(\[]*[)\]])").search(text, 0).is_some() {
        stmt.unknown = true;
        return Ok(());
    }
    let fnre = re(&format!(r"({IDENT})\s*\("));
    let function_names: Names =
        fnre.find_all(&words).iter().map(|m| st(group(&words, m, 1))).filter(|n| !is_keyword(n)).collect();
    stmt.calls = !function_names.is_empty();
    stmt.global_names = names.iter().filter(|n| !function_names.contains(*n) && !locals.contains(*n)).cloned().collect();
    let mut assignment: Option<(usize, usize)> = None;
    for hit in finditer(&assign_re(), text, 0, usize::MAX) {
        let a = hit[0].unwrap();
        let pre = &text[..a];
        let cnt = |c: char| pre.iter().filter(|&&x| x == c).count() as i64;
        let depth = cnt('(') - cnt(')') + cnt('[') - cnt(']');
        if depth == 0 {
            assignment = Some((a, hit[1].unwrap()));
            break;
        }
    }
    let inc = re(&format!(r"(?:\+\+|--)\s*({IDENT})|({IDENT})\s*(?:\+\+|--)")).search(text, 0);
    let um = unary_memory();
    if let Some((a, b)) = assignment {
        let left = strip_ws(&text[..a]).to_vec();
        if fullmatch(IDENT, &left).is_some() {
            stmt.writes = [st(&left)].into_iter().collect();
            stmt.writes_local = locals.contains(&st(&left));
        } else {
            let l = super::csource::sub(&number_literal(), &left, &[' ']);
            stmt.writes = idents(&l).into_iter().filter(|n| !is_keyword(n) && !is_type(n)).collect();
            stmt.indirect_write = true;
        }
        let right = &text[b..];
        stmt.indirect_read = um.search(right, 0).is_some() || right.contains(&'[') || right.windows(2).any(|w| w == ['-', '>']);
        let cell = fullmatch(&format!(r"({IDENT})\s*\[\s*(0[xX][0-9a-fA-F]+|\d+)\s*\]"), &left);
        if let Some(cell) = cell {
            if st(strip_ws(&text[a..b])) == "=" && !stmt.indirect_read {
                let v = int_base0(group(&left, &cell, 2)).ok_or(())?;
                stmt.slot = Some((st(group(&left, &cell, 1)), v));
            }
        }
    } else if let Some(inc) = inc {
        let target = if inc[2].is_some() { group(text, &inc, 1) } else { group(text, &inc, 2) };
        stmt.writes = [st(target)].into_iter().collect();
        stmt.writes_local = locals.contains(&st(target));
    } else if !stmt.calls {
        stmt.unknown = true;
    }
    if stmt.calls || assignment.is_none() {
        stmt.indirect_read =
            stmt.indirect_read || um.search(text, 0).is_some() || text.contains(&'[') || text.windows(2).any(|w| w == ['-', '>']);
    }
    stmt.global_writes = stmt.writes.iter().filter(|w| !locals.contains(*w)).cloned().collect();
    Ok(())
}

fn touches_memory(s: &Stmt) -> bool {
    !s.global_names.is_empty() || s.indirect_read || s.indirect_write || s.calls
}
fn writes_memory(s: &Stmt) -> bool {
    !s.global_writes.is_empty() || s.indirect_write || s.calls
}
fn meets(a: &Names, b: &Names) -> bool {
    a.iter().any(|x| b.contains(x))
}

fn conflict(a: &Stmt, b: &Stmt) -> bool {
    if a.unknown || b.unknown {
        return true;
    }
    if let (Some(sa), Some(sb)) = (&a.slot, &b.slot) {
        let union_other: bool = a.global_names.union(&b.global_names).any(|n| *n != sa.0);
        if sa.0 == sb.0 && sa.1 != sb.1 && !(a.calls || b.calls) && !union_other {
            let wa: Names = a.writes.iter().filter(|n| **n != sa.0).cloned().collect();
            let wb: Names = b.writes.iter().filter(|n| **n != sb.0).cloned().collect();
            return meets(&wa, &b.names) || meets(&wb, &a.names);
        }
    }
    if meets(&a.writes, &b.names) || meets(&b.writes, &a.names) {
        return true;
    }
    if (a.calls && touches_memory(b)) || (b.calls && touches_memory(a)) {
        return true;
    }
    if (a.indirect_write && touches_memory(b)) || (b.indirect_write && touches_memory(a)) {
        return true;
    }
    (a.indirect_read && writes_memory(b)) || (b.indirect_read && writes_memory(a))
}

fn valid_moves(order: &[usize], stmts: &[Stmt]) -> Vec<(usize, usize)> {
    let mut moves = vec![];
    for i in 0..order.len() {
        for j in 0..order.len() {
            if j == i {
                continue;
            }
            let ok = if j > i {
                (i + 1..=j).all(|k| !conflict(&stmts[order[i]], &stmts[order[k]]))
            } else if i == 0 {
                true
            } else {
                (j..i).all(|k| !conflict(&stmts[order[i]], &stmts[order[k]]))
            };
            if ok {
                moves.push((i, j));
            }
        }
    }
    moves
}

fn apply_move(order: &[usize], (i, j): (usize, usize)) -> Vec<usize> {
    let mut new = order.to_vec();
    let x = new.remove(i);
    new.insert(j, x);
    new
}

pub fn analysis(source: &[char], name: &[char], header: &[char]) -> Result<Option<Vec<Vec<Stmt>>>, ()> {
    let Some(part) = view(source, name) else { return Ok(None) };
    let mut joined = part.clean.clone();
    joined.push('\n');
    joined.extend_from_slice(header);
    if re(r"\b(?:volatile|asm|__asm__)\b").search(&joined, 0).is_some() {
        return Ok(None);
    }
    let mut hs = header.to_vec();
    hs.push('\n');
    hs.extend_from_slice(source);
    let macros: Names = re_m(&format!(r"^\s*#\s*define\s+({IDENT})")).find_all(&hs).iter().map(|m| st(group(&hs, m, 1))).collect();
    let mut runs = vec![];
    let Some(finish) = close(&part.clean, part.opening, '{', '}') else { return Ok(None) };
    let mut limit = MAX_STATEMENTS;
    if !runs_of(&part.clean, part.opening + 1, finish - 1, &mut runs, &mut limit) {
        return Ok(None);
    }
    let locals = declared(&part.clean, part.opening, part.end);
    let mut runs: Vec<Vec<Stmt>> = runs.into_iter().filter(|r| r.len() > 1).collect();
    for run in runs.iter_mut() {
        for stmt in run.iter_mut() {
            facts(&part.clean, stmt, &locals, &macros)?;
        }
    }
    Ok(Some(runs))
}

pub fn render(source: &[char], run: &[Stmt], order: &[usize]) -> E {
    let texts: Vec<&[char]> = run.iter().map(|s| &source[s.start..s.end]).collect();
    let seps: Vec<&[char]> = (0..run.len() - 1).map(|k| &source[run[k].end..run[k + 1].start]).collect();
    let mut out = texts[order[0]].to_vec();
    for k in 1..order.len() {
        out.extend_from_slice(seps[k - 1]);
        out.extend_from_slice(texts[order[k]]);
    }
    (run[0].start, run[run.len() - 1].end, out)
}

fn declarator() -> Regex {
    re_dotall(&format!(
        r"((?:(?:register|unsigned|signed)\s+)*{IDENT}\b(?:\s+{IDENT}\b)?\s*\**\s*)\b({IDENT})\s*=(?!=)\s*(.*)"
    ))
}

fn re_dotall(p: &str) -> Regex {
    super::rx(&[&ch(p)], DOTALL)
}

/// `split_declarations(source, name)`
pub fn split_declarations(source: &[char], name: &[char]) -> Option<Text> {
    let part = view(source, name)?;
    let clean = &part.clean;
    let finish = close(clean, part.opening, '{', '}')?;
    let mut edits: Vec<E> = vec![];
    let mut braces: Vec<usize> = vec![part.opening];
    for m in finditer(&re(r"\{"), &clean[part.opening + 1..finish], 0, usize::MAX) {
        braces.push(m[0].unwrap());
    }
    let dec = declarator();
    for (n, rel) in braces.iter().enumerate() {
        let brace = if n == 0 || *rel == part.opening { *rel } else { rel + part.opening + 1 };
        let stop = close(clean, brace, '{', '}')?;
        let mut at = brace + 1;
        let mut decls: Vec<(usize, usize, Text)> = vec![];
        loop {
            at = skip_space(clean, at, stop - 1);
            let end = if at < stop - 1 { statement_end(clean, at, stop - 1) } else { None };
            let text: Text = match end {
                Some(e) if e > 0 => clean[at..e - 1].to_vec(),
                _ => vec![],
            };
            let word = ident_word(&text);
            if end.is_none() || end == Some(0) || word.is_empty() || is_keyword(&word) || !is_declaration(&text) {
                break;
            }
            decls.push((at, end.unwrap(), text));
            at = end.unwrap();
        }
        let names: Vec<Vec<String>> = decls
            .iter()
            .map(|(_, _, t)| {
                let cut = re_dotall(r"=.*");
                let stripped = super::csource::sub(&cut, t, &[]);
                idents(&stripped).into_iter().rev().take(1).collect()
            })
            .collect();
        let mut pieces: Vec<Text> = vec![];
        for (k, (start, end, text)) in decls.iter().enumerate() {
            let tr = rstrip(text);
            let Some(hit) = dec.match_at(tr, 0).filter(|m| m[1] == Some(tr.len())) else { continue };
            let mut h13 = group(tr, &hit, 1).to_vec();
            h13.extend_from_slice(group(tr, &hit, 3));
            if re(r"\b(?:static|const|extern)\b|[{\[,]").search(&h13, 0).is_some() {
                continue;
            }
            if re(r"[{]|,(?![^(]*\))").search(group(tr, &hit, 3), 0).is_some() {
                continue;
            }
            let later: BTreeSet<&String> = names[k + 1..].iter().flatten().collect();
            let h3: BTreeSet<String> = idents(group(tr, &hit, 3)).into_iter().collect();
            if later.iter().any(|n| h3.contains(*n)) {
                continue;
            }
            let value = strip_ws(&source[start + hit[6].unwrap()..end - 1]);
            let mut piece = group(tr, &hit, 2).to_vec();
            piece.extend(ch(" = "));
            piece.extend_from_slice(value);
            piece.push(';');
            pieces.push(piece);
            let mut decl_text = rstrip(group(tr, &hit, 1)).to_vec();
            decl_text.push(' ');
            decl_text.extend_from_slice(group(tr, &hit, 2));
            decl_text.push(';');
            let replaced = st(&decl_text).replace("* ", "*");
            edits.push((*start, *end, ch(&replaced)));
        }
        if !pieces.is_empty() {
            let last = decls.last().unwrap().1;
            let prefix = &source[..decls.last().unwrap().0];
            let indent = re(r"[ \t]*$").search(prefix, 0).map(|m| prefix[m[0].unwrap()..m[1].unwrap()].to_vec()).unwrap_or_default();
            let mut ins: Text = vec![];
            for p in pieces {
                ins.push('\n');
                ins.extend_from_slice(&indent);
                ins.extend(p);
            }
            edits.push((last, last, ins));
        }
    }
    if edits.is_empty() {
        return None;
    }
    edits.sort_by(|a, b| (a.0, a.1).cmp(&(b.0, b.1)));
    Some(edit(source, &edits))
}

fn sources(source: &[char], name: &[char]) -> Vec<Text> {
    match split_declarations(source, name) {
        None => vec![source.to_vec()],
        Some(s) => vec![source.to_vec(), s],
    }
}

fn single_moves_inner(source: &[char], name: &[char], header: &[char], limit: i128) -> Result<Vec<Text>, ()> {
    let runs = analysis(source, name, header)?;
    let mut found: Vec<Text> = vec![];
    for run in runs.iter().flatten() {
        let base: Vec<usize> = (0..run.len()).collect();
        for mv in valid_moves(&base, run) {
            let (start, end, text) = render(source, run, &apply_move(&base, mv));
            found.push(edit(source, &[(start, end, text)]));
            if found.len() as i128 >= limit {
                return Ok(found);
            }
        }
    }
    Ok(found)
}

/// `single_moves(source, name, header='', limit=10**6)`; `Err(())`: Python raises (hand back).
pub fn single_moves(source: &[char], name: &[char], header: &[char], limit: i128) -> Result<Vec<Text>, ()> {
    let mut found: Vec<Text> = vec![];
    for (at, origin) in sources(source, name).into_iter().enumerate() {
        if at > 0 {
            found.push(origin.clone());
        }
        for candidate in single_moves_inner(&origin, name, header, limit - found.len() as i128)? {
            if candidate != source && !found.contains(&candidate) {
                found.push(candidate);
            }
        }
        if found.len() as i128 >= limit {
            found.truncate(limit.max(0) as usize);
            return Ok(found);
        }
    }
    Ok(found)
}

fn cum_bisect(cum: &[i64], x: f64, hi: usize) -> usize {
    let (mut lo, mut hi) = (0usize, hi);
    while lo < hi {
        let mid = (lo + hi) / 2;
        if x < cum[mid] as f64 {
            hi = mid;
        } else {
            lo = mid + 1;
        }
    }
    lo
}

fn variants_inner(
    source: &[char],
    name: &[char],
    header: &[char],
    limit: i128,
    seed: i128,
    seen: &mut HashSet<Text>,
) -> Result<Vec<(Text, Text)>, ()> {
    let runs = analysis(source, name, header)?;
    let runs = match runs {
        Some(r) if !r.is_empty() && limit > 0 => r,
        _ => return Ok(vec![]),
    };
    let mut rng = Random::from_int(seed);
    let mut pool: Vec<(usize, (usize, usize))> = vec![];
    for (index, run) in runs.iter().enumerate() {
        let base: Vec<usize> = (0..run.len()).collect();
        for m in valid_moves(&base, run) {
            pool.push((index, m));
        }
    }
    if pool.is_empty() {
        return Ok(vec![]);
    }
    let mut found: Vec<(Text, Text)> = vec![];
    let mut emit = |index: usize, order: &[usize], found: &mut Vec<(Text, Text)>, seen: &mut HashSet<Text>| {
        let (start, end, text) = render(source, &runs[index], order);
        let candidate = edit(source, &[(start, end, text)]);
        if !seen.contains(&candidate) {
            seen.insert(candidate.clone());
            found.push((ch(FAMILIES[0]), candidate));
        }
    };
    if pool.len() <= EXHAUSTIVE_MOVES {
        for (index, first) in &pool {
            let run = &runs[*index];
            let base: Vec<usize> = (0..run.len()).collect();
            let once = apply_move(&base, *first);
            for second in valid_moves(&once, run) {
                emit(*index, &apply_move(&once, second), &mut found, seen);
                if found.len() as i128 >= limit {
                    return Ok(found);
                }
            }
        }
        return Ok(found);
    }
    let weights: Vec<i64> = pool.iter().map(|(i, m)| if runs[*i][m.0].writes_local { 3 } else { 1 }).collect();
    let mut cum = vec![];
    let mut total = 0i64;
    for w in &weights {
        total += w;
        cum.push(total);
    }
    let mut attempts: i128 = 0;
    while (found.len() as i128) < limit && attempts < limit * 20 {
        attempts += 1;
        let pick = cum_bisect(&cum, rng.random() * (total as f64 + 0.0), pool.len() - 1);
        let (index, first) = pool[pick];
        let run = &runs[index];
        let base: Vec<usize> = (0..run.len()).collect();
        let once = apply_move(&base, first);
        let options: Vec<(usize, usize)> = valid_moves(&once, run).into_iter().filter(|m| m.0 != first.1).collect();
        if options.is_empty() {
            continue;
        }
        let choice = options[rng.randbelow(options.len())];
        emit(index, &apply_move(&once, choice), &mut found, seen);
    }
    Ok(found)
}

/// `variants(source, name, header='', limit=64, seed=0, exclude=())`; `Err(())`: hand back.
pub fn variants(source: &[char], name: &[char], header: &[char], limit: i128, seed: i128, exclude: &[Text]) -> Result<Vec<(Text, Text)>, ()> {
    let mut seen: HashSet<Text> = HashSet::new();
    seen.insert(source.to_vec());
    for e in exclude {
        seen.insert(e.clone());
    }
    for s in single_moves(source, name, header, 1_000_000)? {
        seen.insert(s);
    }
    let mut found: Vec<(Text, Text)> = vec![];
    for origin in sources(source, name) {
        let more = variants_inner(&origin, name, header, limit - found.len() as i128, seed, &mut seen)?;
        found.extend(more);
        if found.len() as i128 >= limit {
            break;
        }
    }
    Ok(found)
}

fn is_plain_call(text: &[char]) -> bool {
    let body = strip_ws(text);
    if re_dotall(&format!(r"(?:{IDENT}\s*\(.*\)\s*;)\Z")).match_at(body, 0).is_none() {
        return false;
    }
    re(r"(?:if|while|for|switch|return|sizeof)\b").match_at(body, 0).is_none()
}

fn is_local_literal(stmt: &Stmt, text: &[char]) -> bool {
    fullmatch(&format!(r"\s*({IDENT})\s*=\s*([-+]?(?:0[xX][0-9a-fA-F]+|\d+)[uUlL]*)\s*;"), text).is_some() && stmt.writes_local
}

fn subsets(items: &[usize], size: usize) -> Vec<Vec<usize>> {
    if size == 0 {
        return vec![vec![]];
    }
    let mut out = vec![];
    for k in 0..items.len() {
        for rest in subsets(&items[k + 1..], size - 1) {
            let mut v = vec![items[k]];
            v.extend(rest);
            out.push(v);
        }
    }
    out
}

/// `wrapped_call_splits(source, name, header='', limit=64, exclude=())`; `Err(())`: hand back.
pub fn wrapped_call_splits(source: &[char], name: &[char], header: &[char], limit: i128, exclude: &[Text]) -> Result<Vec<(Text, Text)>, ()> {
    let runs = analysis(source, name, header)?;
    let mut seen: HashSet<Text> = HashSet::new();
    seen.insert(source.to_vec());
    for e in exclude {
        seen.insert(e.clone());
    }
    let mut found: Vec<(Text, Text)> = vec![];
    for run in runs.iter().flatten() {
        let texts: Vec<&[char]> = run.iter().map(|s| &source[s.start..s.end]).collect();
        let base: Vec<usize> = (0..run.len()).collect();
        for (j, call) in run.iter().enumerate() {
            if !is_plain_call(texts[j]) || call.unknown {
                continue;
            }
            let held: Vec<usize> = (0..j).filter(|&i| is_local_literal(&run[i], texts[i])).collect();
            for size in 0..=held.len().min(6) {
                for chosen in subsets(&held, size) {
                    if chosen.iter().any(|&i| (i + 1..=j).any(|k| !chosen.contains(&k) && conflict(&run[i], &run[k]))) {
                        continue;
                    }
                    let rest: Vec<usize> = held.iter().copied().filter(|i| !chosen.contains(i)).collect();
                    let mut sunk_options: Vec<Vec<usize>> = vec![vec![]];
                    sunk_options.extend(rest.iter().map(|&i| vec![i]));
                    if rest.len() > 1 {
                        sunk_options.push(rest.clone());
                    }
                    for sunk in sunk_options {
                        if sunk.iter().any(|&i| (i + 1..j).any(|k| !sunk.contains(&k) && !chosen.contains(&k) && conflict(&run[i], &run[k]))) {
                            continue;
                        }
                        let keep: Vec<usize> = base[..j].iter().copied().filter(|i| !chosen.contains(i) && !sunk.contains(i)).collect();
                        let mut order = keep;
                        order.extend(&sunk);
                        order.push(j);
                        order.extend(&chosen);
                        order.extend(&base[j + 1..]);
                        let mut wrapped: Vec<Text> = texts.iter().map(|t| t.to_vec()).collect();
                        let mut w = ch("do { ");
                        w.extend_from_slice(strip_ws(texts[j]));
                        w.extend(ch(" } while (0);"));
                        wrapped[j] = w;
                        let mut out = wrapped[order[0]].clone();
                        for k in 1..order.len() {
                            let sep_k = k - 1;
                            out.extend_from_slice(&source[run[sep_k].end..run[sep_k + 1].start]);
                            out.extend(wrapped[order[k]].iter());
                        }
                        let candidate = edit(source, &[(run[0].start, run[run.len() - 1].end, out)]);
                        if !seen.contains(&candidate) {
                            seen.insert(candidate.clone());
                            found.push((ch(FAMILIES[1]), candidate));
                            if found.len() as i128 >= limit {
                                return Ok(found);
                            }
                        }
                    }
                }
            }
        }
    }
    Ok(found)
}

fn parse_exclude(a: &str) -> Vec<Text> {
    super::fmt::items(a).iter().map(|x| super::fmt::text(x)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let ni = || Some("ni".to_string());
    let pairs = |v: Vec<(Text, Text)>| list(&v, |(f, t)| tuple(&[s(f), s(t)]));
    let get_header = |i: usize| -> Text { if a.len() > i { text(a[i]) } else { vec![] } };
    match name {
        "paired_statement_moves.split_declarations" => {
            if a.len() != 2 || a.iter().any(|x| *x == "none") {
                return ni();
            }
            Some(opt(split_declarations(&text(a[0]), &text(a[1])), |t| s(&t)))
        }
        "paired_statement_moves.single_moves" => {
            if !(2..=4).contains(&a.len()) || a.iter().any(|x| *x == "none") {
                return ni();
            }
            let limit = if a.len() == 4 { int(a[3]) as i128 } else { 1_000_000 };
            match single_moves(&text(a[0]), &text(a[1]), &get_header(2), limit) {
                Ok(v) => Some(list(&v, |t| s(t))),
                Err(()) => ni(),
            }
        }
        "paired_statement_moves.variants" => {
            if !(2..=6).contains(&a.len()) || a.iter().any(|x| *x == "none") {
                return ni();
            }
            let limit = if a.len() > 3 { int(a[3]) as i128 } else { LIMIT };
            let seed = if a.len() > 4 { int(a[4]) as i128 } else { 0 };
            let exclude = if a.len() > 5 { parse_exclude(a[5]) } else { vec![] };
            match variants(&text(a[0]), &text(a[1]), &get_header(2), limit, seed, &exclude) {
                Ok(v) => Some(pairs(v)),
                Err(()) => ni(),
            }
        }
        "paired_statement_moves.wrapped_call_splits" => {
            if !(2..=5).contains(&a.len()) || a.iter().any(|x| *x == "none") {
                return ni();
            }
            let limit = if a.len() > 3 { int(a[3]) as i128 } else { LIMIT };
            let exclude = if a.len() > 4 { parse_exclude(a[4]) } else { vec![] };
            match wrapped_call_splits(&text(a[0]), &text(a[1]), &get_header(2), limit, &exclude) {
                Ok(v) => Some(pairs(v)),
                Err(()) => ni(),
            }
        }
        _ => None,
    }
}
