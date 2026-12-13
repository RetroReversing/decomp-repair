//! Rust twin of `scaffold_strip.py`: a search-made draft written back as plain code (its scaffolding stripped in one child).
//! Public: `strip`, `unfence`, `plain`, `variants`. Every answer is `None` (`ni`) where Python raises: a `(`/`;`
//! the statement parser's `index` cannot find, an unclosed bracket in a statement head, an `int(text, 0)` of a literal
//! with leading zeros, or nesting deeper than 300 statements (a RecursionError). One difference from Python is
//! deliberate: where two reaching definitions have the same canonical expression written with different spacing,
//! Python's `next(iter(frozenset))` depends on string-hash randomisation; here the earliest definition wins.
use super::csource::{blank, strip as pystrip};
use super::escape;
use super::identical_arm_collapse_repairs;
use super::integer_repair_support::{edit, view, IDENT};
use super::loop_invariant_key_copy;
use super::pattern_repairs::{close, close_paren, finditer, group, re, re_m, rstrip, slice, span, Edit};
use super::phase_storage_split_repairs;
use super::wave3_m_util::fullmatch;
use super::cs;
use crate::scan::py_isspace;
use std::collections::{BTreeMap, BTreeSet};

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;

const FAMILY: &str = "scaffold_strip";
const COMBINED: &str = "scaffold_strip_key_copy";
const SHARED_UNFENCE: &str = "unfence_shared_local_assignments";
const ROUNDS: usize = 6;
const TYPE: &str = r"(?:unsigned\s+(?:char|short|int)|signed\s+(?:char|short|int)|long\s+long|[su](?:8|16|32|64)|int|short|char|long)";
const KEYWORD: [&str; 22] = [
    "if", "else", "for", "while", "do", "return", "break", "continue", "goto", "switch", "case", "default", "sizeof", "void", "static", "extern",
    "register", "const", "volatile", "struct", "union", "typedef",
];

fn t(x: &str) -> Text {
    x.chars().collect()
}

fn s(x: &[char]) -> String {
    x.iter().collect()
}

fn esc(x: &str) -> String {
    s(&escape(&t(x)))
}

fn is_keyword(x: &str) -> bool {
    KEYWORD.contains(&x)
}

fn narrow_bits(kind: &str) -> Option<usize> {
    Some(match kind {
        "u8" | "s8" | "char" | "unsigned char" | "signed char" => 8,
        "u16" | "s16" | "short" | "unsigned short" | "signed short" => 16,
        _ => return None,
    })
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Fail {
    Unsupported,
    Ni,
}
type R<T> = Result<T, Fail>;

/// `re.sub(r'\s+', repl, text)`.
fn collapse(x: &[char], repl: &[char]) -> Text {
    let mut out: Text = vec![];
    let mut inside = false;
    for &c in x {
        if py_isspace(c) {
            if !inside {
                out.extend_from_slice(repl);
            }
            inside = true;
        } else {
            out.push(c);
            inside = false;
        }
    }
    out
}

fn lstrip_len(x: &[char]) -> usize {
    x.iter().take_while(|&&c| py_isspace(c)).count()
}

/// `int(text, 0)` for decimal/hex text matched by `\d+|0[xX]hex+`; `Err` where Python raises (leading zeros), saturating when huge.
fn int0(x: &[char]) -> R<u128> {
    if x.len() >= 2 && x[0] == '0' && (x[1] == 'x' || x[1] == 'X') {
        let mut v: u128 = 0;
        for &c in &x[2..] {
            v = v.saturating_mul(16).saturating_add(c.to_digit(16).ok_or(Fail::Ni)? as u128);
        }
        return Ok(v);
    }
    if x.len() > 1 && x[0] == '0' && x.iter().any(|&c| c != '0') {
        return Err(Fail::Ni);
    }
    let mut v: u128 = 0;
    for &c in x {
        v = v.saturating_mul(10).saturating_add(c.to_digit(10).ok_or(Fail::Ni)? as u128);
    }
    Ok(v)
}

// ---------------------------------------------------------------- parsing

#[derive(Clone)]
struct Node {
    kind: &'static str,
    start: usize,
    end: usize,
    parent: Option<usize>,
    kids: Vec<usize>,
    index: usize,
    cond: (usize, usize),
}

struct Arena {
    nodes: Vec<Node>,
}

impl Arena {
    fn add(&mut self, kind: &'static str, start: usize, end: usize, parent: Option<usize>) -> usize {
        self.nodes.push(Node { kind, start, end, parent, kids: vec![], index: 0, cond: (0, 0) });
        self.nodes.len() - 1
    }

    /// `Node.path()`: root first.
    fn path(&self, mut node: usize) -> Vec<usize> {
        let mut out = vec![node];
        while let Some(p) = self.nodes[node].parent {
            out.push(p);
            node = p;
        }
        out.reverse();
        out
    }
}

fn skip(clean: &[char], mut i: usize, end: usize) -> usize {
    while i < end && py_isspace(clean[i]) {
        i += 1;
    }
    i
}

fn word_at(clean: &[char], i: usize) -> Text {
    match re(r"[A-Za-z_]\w*").match_at(clean, i) {
        Some(m) => clean[i..m[1].unwrap()].to_vec(),
        None => vec![],
    }
}

fn index_of(clean: &[char], c: char, from: usize) -> R<usize> {
    clean[from.min(clean.len())..].iter().position(|&x| x == c).map(|p| p + from).ok_or(Fail::Ni)
}

fn statement(arena: &mut Arena, clean: &[char], i: usize, end: usize, parent: Option<usize>, depth: usize) -> R<(usize, usize)> {
    if depth > 300 {
        return Err(Fail::Ni);
    }
    let i = skip(clean, i, end);
    if i >= end {
        return Err(Fail::Unsupported);
    }
    if clean[i] == '{' {
        let stop = match close(clean, i, '{', '}') {
            Some(x) if x != 0 && x <= end => x,
            _ => return Err(Fail::Unsupported),
        };
        let node = arena.add("block", i, stop, parent);
        let mut j = i + 1;
        loop {
            j = skip(clean, j, stop - 1);
            if j >= stop - 1 {
                break;
            }
            let (kid, nj) = statement(arena, clean, j, stop - 1, Some(node), depth + 1)?;
            j = nj;
            arena.nodes[kid].index = arena.nodes[node].kids.len();
            arena.nodes[node].kids.push(kid);
        }
        return Ok((node, stop));
    }
    if clean[i] == ';' {
        return Ok((arena.add("empty", i, i + 1, parent), i + 1));
    }
    let word = s(&word_at(clean, i));
    if ["goto", "switch", "case", "default"].contains(&word.as_str()) {
        return Err(Fail::Unsupported);
    }
    if word == "if" {
        let head = index_of(clean, '(', i)?;
        let after = close_paren(clean, head).ok_or(Fail::Ni)?;
        let node = arena.add("if", i, i, parent);
        arena.nodes[node].cond = (head + 1, after - 1);
        let (then, mut j) = statement(arena, clean, after, end, Some(node), depth + 1)?;
        arena.nodes[node].kids = vec![then];
        let k = skip(clean, j, end);
        if word_at(clean, k) == t("else") {
            let (other, nj) = statement(arena, clean, k + 4, end, Some(node), depth + 1)?;
            j = nj;
            arena.nodes[node].kids.push(other);
        }
        arena.nodes[node].end = j;
        return Ok((node, j));
    }
    if word == "for" || word == "while" {
        let head = index_of(clean, '(', i)?;
        let after = close_paren(clean, head).ok_or(Fail::Ni)?;
        let kind: &'static str = if word == "for" { "for" } else { "while" };
        let node = arena.add(kind, i, i, parent);
        arena.nodes[node].cond = (head + 1, after - 1);
        let (body, j) = statement(arena, clean, after, end, Some(node), depth + 1)?;
        arena.nodes[node].kids = vec![body];
        arena.nodes[node].end = j;
        return Ok((node, j));
    }
    if word == "do" {
        let node = arena.add("do", i, i, parent);
        let (body, j) = statement(arena, clean, i + 2, end, Some(node), depth + 1)?;
        arena.nodes[node].kids = vec![body];
        let Some(tail) = re(r"\s*while\s*\(").match_at(clean, j) else { return Err(Fail::Unsupported) };
        let te = tail[1].unwrap();
        let after = close_paren(clean, te - 1).ok_or(Fail::Ni)?;
        arena.nodes[node].cond = (te, after - 1);
        let semi = index_of(clean, ';', after)?;
        arena.nodes[node].end = semi + 1;
        return Ok((node, semi + 1));
    }
    let mut stop = i;
    let mut depth_p = 0i64;
    while stop < end {
        let c = clean[stop];
        if c == '(' || c == '[' {
            depth_p += 1;
        } else if c == ')' || c == ']' {
            depth_p -= 1;
        } else if c == '{' {
            return Err(Fail::Unsupported);
        } else if c == ';' && depth_p == 0 {
            break;
        }
        stop += 1;
    }
    if stop >= end {
        return Err(Fail::Unsupported);
    }
    let kind: &'static str = match word.as_str() {
        "return" => "return",
        "break" => "break",
        "continue" => "continue",
        _ => "simple",
    };
    Ok((arena.add(kind, i, stop + 1, parent), stop + 1))
}

// ---------------------------------------------------------------- the analysis

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Debug)]
enum Id {
    Entry(String),
    Undef(String),
    Def(usize),
}

type State = BTreeMap<String, BTreeSet<Id>>;

struct Read {
    var: String,
    start: usize,
    end: usize,
    node: usize,
    index: bool,
    cast: Option<String>,
    state: Option<BTreeSet<Id>>,
    ops: State,
}

struct Def {
    ident: usize,
    var: String,
    node: usize,
    expr: Option<Text>,
    span: Option<(usize, usize)>,
    ops: State,
    declared: bool,
}

fn declaration_re() -> crate::pyre::Regex {
    re(&format!(r"(?:(?:register|const)\s+)*({TYPE}|{IDENT})([\s*]+)({IDENT})\s*(=[^;]*|\[[^;]*)?$"))
}


struct Analysis {
    clean: Text,
    opening: usize,
    end: usize,
    arena: Arena,
    root: usize,
    params: Vec<String>,
    /// (name, declaring node) in first-seen order
    locals: Vec<(String, usize)>,
    types: Vec<(String, String)>,
    tracked: BTreeSet<String>,
    escaped: BTreeSet<String>,
    pointer: BTreeSet<String>,
    defs: Vec<Def>,
    reads: Vec<Read>,
    count: usize,
    loops: Vec<(Vec<Option<State>>, Vec<Option<State>>)>,
}

fn set_put<V>(v: &mut Vec<(String, V)>, key: String, val: V) {
    match v.iter_mut().find(|(k, _)| *k == key) {
        Some(e) => e.1 = val,
        None => v.push((key, val)),
    }
}

fn get<'a, V>(v: &'a [(String, V)], key: &str) -> Option<&'a V> {
    v.iter().find(|(k, _)| k == key).map(|(_, x)| x)
}

fn merge(states: Vec<Option<State>>) -> Option<State> {
    let states: Vec<State> = states.into_iter().flatten().collect();
    if states.is_empty() {
        return None;
    }
    let mut out: State = BTreeMap::new();
    for st in states {
        for (k, v) in st {
            out.entry(k).or_default().extend(v);
        }
    }
    Some(out)
}

impl Analysis {
    fn new(source: &[char], name: &[char]) -> R<Analysis> {
        let Some(part) = view(source, name) else { return Err(Fail::Unsupported) };
        if re(r"\b(?:asm|__asm__|goto|setjmp|longjmp|volatile)\b").search(part.body(), 0).is_some() || re_m(r"^\s*#").search(part.body(), 0).is_some() {
            return Err(Fail::Unsupported);
        }
        let head = &part.clean[..part.opening];
        let signature = re(r"\(([^{};]*)\)\s*$").search(head, 0);
        let mut params: Vec<String> = vec![];
        let sig_text: Text = match &signature {
            Some(m) => group(head, m, 1).to_vec(),
            None => vec![],
        };
        for piece in sig_text.split(|&c| c == ',') {
            let p = pystrip(piece);
            if let Some(f) = re(&format!(r"({IDENT})\s*$")).search(p, 0) {
                let ps = s(p);
                if ps != "void" && !ps.is_empty() {
                    params.push(s(group(p, &f, 1)));
                }
            }
        }
        let mut arena = Arena { nodes: vec![] };
        let (root, _) = statement(&mut arena, &part.clean, part.opening, part.end, None, 0)?;
        let mut a = Analysis {
            clean: part.clean.clone(),
            opening: part.opening,
            end: part.end,
            arena,
            root,
            tracked: params.iter().cloned().collect(),
            params,
            locals: vec![],
            types: vec![],
            escaped: BTreeSet::new(),
            pointer: BTreeSet::new(),
            defs: vec![],
            reads: vec![],
            count: 0,
            loops: vec![],
        };
        a.declarations();
        let mut state: State = BTreeMap::new();
        for p in &a.params {
            state.insert(p.clone(), [Id::Entry(p.clone())].into_iter().collect());
        }
        for (v, _) in &a.locals {
            state.insert(v.clone(), [Id::Undef(v.clone())].into_iter().collect());
        }
        a.block_walk(a.root, state)?;
        Ok(a)
    }

    fn declarations(&mut self) {
        let kids = self.arena.nodes[self.root].kids.clone();
        for kid in kids {
            let n = self.arena.nodes[kid].clone();
            if n.kind != "simple" {
                continue;
            }
            let text = pystrip(&self.clean[n.start..n.end - 1]).to_vec();
            let Some(m) = declaration_re().match_at(&text, 0) else { continue };
            let ty = s(group(&text, &m, 1));
            if is_keyword(&ty) || re(r"(?:return)\b").match_at(&text, 0).is_some() {
                continue;
            }
            let name = s(group(&text, &m, 3));
            let before = &text[..m[6].unwrap()];
            let stripped = super::csource::sub(&re(r"^(?:register|const)\s+"), before, &[]);
            let kind = pystrip(&stripped).to_vec();
            let spaced: Text = kind.iter().flat_map(|&c| if c == '*' { vec![' ', '*', ' '] } else { vec![c] }).collect();
            let kind = s(pystrip(&collapse(&spaced, &[' '])));
            set_put(&mut self.locals, name.clone(), kid);
            set_put(&mut self.types, name.clone(), kind);
            self.tracked.insert(name);
        }
        let type_full = cs(TYPE);
        for (v, ty) in &self.types {
            if ty.contains('*') || fullmatch(&[&type_full], 0, &t(ty)).is_none() {
                self.pointer.insert(v.clone());
            }
        }
    }

    /// `_names(text, base)`: (name, start, end) of each tracked identifier that is no member access.
    fn names(&self, text: &[char], base: usize) -> Vec<(String, usize, usize)> {
        let mut out = vec![];
        for m in re(IDENT).find_all(text) {
            let (a, b) = span(&m, 0);
            let name = s(&text[a..b]);
            if !self.tracked.contains(&name) {
                continue;
            }
            let prev1: &[char] = &text[a.saturating_sub(1)..a];
            let prev2: &[char] = &text[a.saturating_sub(2)..a];
            let cond1 = a != 0 && (prev1 == ['.'] || prev1 == ['>']) && (prev2 == ['-', '>'] || prev2 == ['.', ' '] || prev2 == [' ', '.']);
            if !cond1 && prev1 != ['.'] && prev2 != ['-', '>'] {
                out.push((name, base + a, base + b));
            }
        }
        out
    }

    fn tracked_alternation(&self) -> Option<String> {
        if self.tracked.is_empty() {
            return None;
        }
        Some(self.tracked.iter().map(|v| esc(v)).collect::<Vec<_>>().join("|"))
    }

    fn expression(&mut self, start: usize, end: usize, node: usize, state: &State) -> R<()> {
        let text = slice(&self.clean, start, end).to_vec();
        if let Some(alt) = self.tracked_alternation() {
            if re(&format!(r"(?<![\w.>\]])(?:{alt})\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)")).search(&text, 0).is_some() {
                return Err(Fail::Unsupported);
            }
        }
        for (var, a, b) in self.names(&text, start) {
            let before: Text = self.clean[a.saturating_sub(40).max(start)..a].to_vec();
            if re(r"&\s*$").search(&before, 0).is_some() && re(r"&\s*&\s*$").search(&before, 0).is_none() {
                self.escaped.insert(var.clone());
            }
            let after3 = &self.clean[b.min(self.clean.len())..(b + 3).min(self.clean.len())];
            if re(r"\s*(?:\+\+|--)").match_at(after3, 0).is_some() || re(r"(?:\+\+|--)\s*$").search(&before, 0).is_some() {
                return Err(Fail::Unsupported);
            }
            let brackets = re(r"\[\s*((?:\(\s*[^()]*\)\s*)*)$").search(&before, 0).is_some();
            let after5 = &self.clean[b.min(self.clean.len())..(b + 5).min(self.clean.len())];
            let tail = re(r"\s*\]").match_at(after5, 0).is_some();
            let index = brackets && tail;
            let cast = re(&format!(r"\(\s*({TYPE})\s*\)\s*$")).search(&before, 0).map(|c| s(&collapse(group(&before, &c, 1), &[' '])));
            self.reads.push(Read { var: var.clone(), start: a, end: b, node, index, cast, state: state.get(&var).cloned(), ops: state.clone() });
        }
        Ok(())
    }

    fn define(&mut self, node: usize, var: &str, span_: Option<(usize, usize)>, state: &State, declared: bool) -> State {
        self.count += 1;
        let ident = self.count;
        let expr = span_.map(|(a, b)| pystrip(&self.clean[a..b]).to_vec());
        self.defs.push(Def { ident, var: var.to_string(), node, expr, span: span_, ops: state.clone(), declared });
        let mut new = state.clone();
        new.insert(var.to_string(), [Id::Def(ident)].into_iter().collect());
        new
    }

    fn simple(&mut self, node: usize, state: State) -> R<State> {
        let n = self.arena.nodes[node].clone();
        let text: Text = self.clean[n.start..n.end - 1].to_vec();
        let stripped = pystrip(&text).to_vec();
        let lead = n.start + lstrip_len(&text);
        let m = declaration_re().match_at(&stripped, 0);
        if n.kind == "simple" {
            if let Some(m) = &m {
                let nm = s(group(&stripped, m, 3));
                if get(&self.locals, &nm) == Some(&node) {
                    if m[8].is_some() && stripped[m[8].unwrap()] == '=' {
                        let sp = (lead + m[8].unwrap() + 1, n.end - 1);
                        self.expression(sp.0, sp.1, node, &state)?;
                        return Ok(self.define(node, &nm, Some(sp), &state, true));
                    }
                    return Ok(state);
                }
                if !is_keyword(&s(group(&stripped, m, 1))) {
                    return Err(Fail::Unsupported);
                }
            }
        }
        if let Some(a) = re(&format!(r"\s*({IDENT})\s*=(?!=)")).match_at(&text, 0) {
            let var = s(group(&text, &a, 1));
            if self.tracked.contains(&var) {
                let sp = (n.start + a[1].unwrap(), n.end - 1);
                self.expression(sp.0, sp.1, node, &state)?;
                return Ok(self.define(node, &var, Some(sp), &state, false));
            }
        }
        if let Some(c) = re(&format!(r"\s*({IDENT})\s*(?:[-+*/%&|^]|<<|>>)=")).match_at(&text, 0) {
            let var = s(group(&text, &c, 1));
            if self.tracked.contains(&var) {
                self.expression(n.start, n.end - 1, node, &state)?;
                return Ok(self.define(node, &var, None, &state, false));
            }
        }
        if let Some(alt) = self.tracked_alternation() {
            let pat = format!(r"(?<![\w.>])({alt})\s*(?:\+\+|--)|(?:\+\+|--)\s*(?:{alt})\b");
            if re(&pat).search(&text, 0).is_some() {
                return Err(Fail::Unsupported);
            }
        }
        self.expression(n.start, n.end - 1, node, &state)?;
        Ok(state)
    }

    fn block_walk(&mut self, node: usize, state: State) -> R<Option<State>> {
        let n = self.arena.nodes[node].clone();
        match n.kind {
            "block" => {
                let mut st = Some(state);
                for kid in n.kids {
                    let Some(cur) = st else { break };
                    st = self.block_walk(kid, cur)?;
                }
                Ok(st)
            }
            "empty" => Ok(Some(state)),
            "simple" => Ok(Some(self.simple(node, state)?)),
            "return" | "break" | "continue" => {
                if n.kind == "return" {
                    self.expression(n.start + 6, n.end - 1, node, &state)?;
                }
                if let Some(top) = self.loops.last_mut() {
                    if n.kind == "break" {
                        top.0.push(Some(state));
                    } else if n.kind == "continue" {
                        top.1.push(Some(state));
                    }
                }
                Ok(None)
            }
            "if" => {
                self.expression(n.cond.0, n.cond.1, node, &state)?;
                let then = self.block_walk(n.kids[0], state.clone())?;
                let other = if n.kids.len() > 1 { self.block_walk(n.kids[1], state.clone())? } else { Some(state) };
                Ok(merge(vec![then, other]))
            }
            "for" | "while" | "do" => self.run_loop(node, state),
            _ => Err(Fail::Unsupported),
        }
    }

    fn run_loop(&mut self, node: usize, state: State) -> R<Option<State>> {
        let n = self.arena.nodes[node].clone();
        if n.kind == "for" {
            let header = &self.clean[n.cond.0..n.cond.1];
            let parts: Vec<&[char]> = header.split(|&c| c == ';').collect();
            if parts.len() != 3 || parts.iter().any(|p| re(r"=(?!=)|\+\+|--").search(p, 0).is_some()) {
                return Err(Fail::Unsupported);
            }
        }
        let mut head = state.clone();
        let mark = (self.reads.len(), self.defs.len());
        let mut breaks: Vec<Option<State>> = vec![];
        let mut back: Option<State> = None;
        for _ in 0..4 {
            self.reads.truncate(mark.0);
            self.defs.truncate(mark.1);
            self.loops.push((vec![], vec![]));
            if n.kind != "do" {
                self.expression(n.cond.0, n.cond.1, node, &head)?;
            }
            let end = self.block_walk(n.kids[0], head.clone())?;
            let (b, continues) = self.loops.pop().unwrap();
            breaks = b;
            let mut all = vec![end];
            all.extend(continues);
            back = merge(all);
            if n.kind == "do" {
                if let Some(bk) = back.clone() {
                    self.expression(n.cond.0, n.cond.1, node, &bk)?;
                }
            }
            let newhead = merge(vec![Some(state.clone()), back.clone()]).unwrap();
            if newhead == head {
                break;
            }
            head = newhead;
        }
        if n.kind == "do" {
            let mut all = breaks;
            all.push(back);
            return Ok(merge(all));
        }
        let unconditional = n.kind == "for" && pystrip(&self.clean[n.cond.0..n.cond.1].iter().copied().filter(|&c| c != ';').collect::<Vec<_>>()).is_empty();
        let mut all = breaks;
        if !unconditional {
            all.push(Some(head));
        }
        Ok(merge(all))
    }

    fn local_node(&self, var: &str) -> Option<usize> {
        get(&self.locals, var).copied()
    }
    fn type_of(&self, var: &str) -> Option<&String> {
        get(&self.types, var)
    }
}

// ---------------------------------------------------------------- the rules

fn canon_scalar_type(kind: &str) -> String {
    let words = s(&collapse(pystrip(&t(kind)), &[' ']));
    match words.as_str() {
        "unsigned char" | "u8" => "u8",
        "signed char" | "s8" => "s8",
        "unsigned short" | "u16" => "u16",
        "signed short" | "short" | "s16" => "s16",
        "unsigned int" | "unsigned" | "u32" => "u32",
        "signed int" | "int" | "s32" => "s32",
        _ => return words,
    }
    .to_string()
}

fn address_taken_in(body: &[char], var: &str) -> bool {
    for m in re(&format!(r"(?&)\s*{}\b", esc(var))).find_all(body) {
        let before = rstrip(&body[..m[0].unwrap()]);
        if before.last() == Some(&'&') {
            continue;
        }
        if re(r"(?:^|[^\w])return$").search(before, 0).is_some() || re(r"[\w)\]]$").search(before, 0).is_none() {
            return true;
        }
    }
    false
}

/// `_drop(source, start, end)`.
fn drop_edit(source: &[char], start: usize, mut end: usize) -> Edit {
    let left = source[..start].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
    let right = source[end.min(source.len())..].iter().position(|&c| c == '\n').map_or(source.len(), |p| p + end);
    if pystrip(&source[left..start]).is_empty() && pystrip(&source[end..right]).is_empty() {
        return (left, (right + 1).min(source.len()), vec![]);
    }
    while end < source.len() && (source[end] == ' ' || source[end] == '\t') {
        end += 1;
    }
    (start, end, vec![])
}

fn shadow_re() -> crate::pyre::Regex {
    re(&format!(r"^(?:(?:register|const|volatile)\s+)*({TYPE})\s+({IDENT})$"))
}

fn unshadow_and_unqualify(source: &[char], name: &[char]) -> R<Text> {
    let Some(part) = view(source, name) else { return Ok(source.to_vec()) };
    if re(r"\b(?:asm|__asm__|goto|setjmp|longjmp)\b").search(part.body(), 0).is_some() || re_m(r"^\s*#").search(part.body(), 0).is_some() {
        return Ok(source.to_vec());
    }
    let mut arena = Arena { nodes: vec![] };
    let root = match statement(&mut arena, &part.clean, part.opening, part.end, None, 0) {
        Ok((r, _)) => r,
        Err(Fail::Unsupported) => return Ok(source.to_vec()),
        Err(e) => return Err(e),
    };
    let clean = &part.clean;
    let mut outer_types: Vec<(String, String)> = vec![];
    for &kid in &arena.nodes[root].kids {
        let n = &arena.nodes[kid];
        if n.kind != "simple" {
            continue;
        }
        let stmt = pystrip(&clean[n.start..n.end - 1]);
        if let Some(m) = shadow_re().match_at(stmt, 0) {
            let ty = s(group(stmt, &m, 1));
            let nm = s(group(stmt, &m, 2));
            if !is_keyword(&ty) && !address_taken_in(part.body(), &nm) {
                set_put(&mut outer_types, nm, ty);
            }
        }
    }
    let mut edits: Vec<Edit> = vec![];
    let vol = re(&format!(
        r"^((?:(?:register|const)\s+)*)(volatile\s+)((?:(?:register|const)\s+)*(?:{TYPE})\s+{IDENT}\s*(?:=[^;\[]*)?)$"
    ));

    fn walk(
        arena: &Arena,
        node: usize,
        mut in_loop: bool,
        root: usize,
        clean: &[char],
        body: &[char],
        source: &[char],
        outer_types: &[(String, String)],
        vol: &crate::pyre::Regex,
        edits: &mut Vec<Edit>,
    ) -> R<()> {
        let n = &arena.nodes[node];
        if ["for", "while", "do"].contains(&n.kind) {
            in_loop = true;
        }
        if n.kind == "block" {
            for &kid in &n.kids {
                let k = &arena.nodes[kid];
                if k.kind == "simple" {
                    let raw = &clean[k.start..k.end - 1];
                    let lead = k.start + lstrip_len(raw);
                    let stripped = pystrip(raw);
                    if node != root && !in_loop {
                        if let Some(m) = shadow_re().match_at(stripped, 0) {
                            let var = s(group(stripped, &m, 2));
                            if let Some(outer) = get(outer_types, &var) {
                                let mut dead_after = true;
                                'anc: for anc in arena.path(node) {
                                    let an = &arena.nodes[anc];
                                    if let Some(p) = an.parent {
                                        if arena.nodes[p].kind == "block" {
                                            for &later in &arena.nodes[p].kids[an.index + 1..] {
                                                let ln = &arena.nodes[later];
                                                if re(&format!(r"(?<![\w.>]){}\b", esc(&var))).search(&clean[ln.start..ln.end], 0).is_some() {
                                                    dead_after = false;
                                                    break 'anc;
                                                }
                                            }
                                        }
                                    }
                                }
                                if dead_after {
                                    let block_text = &clean[n.start..n.end];
                                    let same_type = canon_scalar_type(&s(group(stripped, &m, 1))) == canon_scalar_type(outer);
                                    let v = esc(&var);
                                    let writes = re(&format!(r"(?<![\w.>]){v}\s*([-+*/%&|^]?=(?!=))\s*([^;]+);")).find_all(block_text);
                                    let inc_dec = re(&format!(r"(?<![\w.>]){v}\s*(?:\+\+|--)|(?:\+\+|--)\s*{v}\b")).search(block_text, 0).is_some();
                                    let mut small_lits = !inc_dec;
                                    if small_lits {
                                        for w in &writes {
                                            let op = group(block_text, w, 1);
                                            let rhs = group(block_text, w, 2);
                                            let lit = fullmatch(&[&cs(r"\s*(?:0[xX][0-9a-fA-F]+|\d+)\s*")], 0, rhs).is_some();
                                            if !(op == ['='] && lit && int0(pystrip(rhs))? <= 127) {
                                                small_lits = false;
                                                break;
                                            }
                                        }
                                    }
                                    if same_type || small_lits {
                                        edits.push(drop_edit(source, k.start, k.end));
                                        continue;
                                    }
                                }
                            }
                        }
                    }
                    if let Some(m) = vol.match_at(stripped, 0) {
                        let post = group(stripped, &m, 3);
                        if let Some(vm) = re(&format!(r"\b({IDENT})\s*(?:=|$)")).search(post, 0) {
                            if !address_taken_in(body, &s(group(post, &vm, 1))) {
                                let (vs, ve) = span(&m, 2);
                                edits.push((lead + vs, lead + ve, vec![]));
                            }
                        }
                    }
                } else {
                    walk(arena, kid, in_loop, root, clean, body, source, outer_types, vol, edits)?;
                }
            }
            return Ok(());
        }
        for &kid in &n.kids {
            walk(arena, kid, in_loop, root, clean, body, source, outer_types, vol, edits)?;
        }
        Ok(())
    }

    walk(&arena, root, false, root, clean, part.body(), source, &outer_types, &vol, &mut edits)?;
    Ok(if edits.is_empty() { source.to_vec() } else { edit(source, &edits) })
}

fn paren(expr: &[char]) -> Text {
    let expr = pystrip(expr);
    let pat = format!(r"(?:\(\s*{TYPE}\s*\)\s*)?(?:{IDENT}|\d+|0[xX][0-9a-fA-F]+)");
    if fullmatch(&[&cs(&pat)], 0, expr).is_some() {
        return expr.to_vec();
    }
    let mut out = t("(");
    out.extend_from_slice(expr);
    out.push(')');
    out
}

fn unwrap_calls(source: &[char], name: &[char], f: &[char]) -> Text {
    let Some(part) = view(source, name) else { return source.to_vec() };
    let mut source = source.to_vec();
    let region = &part.clean[part.opening..part.end];
    let hits = re(&format!(r"(?<![\w.>]){}\s*\(", s(f))).find_all(region);
    for hit in hits.iter().rev() {
        let start = part.opening + hit[0].unwrap();
        let opening = part.opening + hit[1].unwrap() - 1;
        if let Some(stop) = close_paren(&blank(&source), opening).filter(|&x| x != 0) {
            let mut out = source[..start].to_vec();
            out.extend(paren(&source[opening + 1..stop - 1]));
            out.extend_from_slice(&source[stop..]);
            source = out;
        }
    }
    source
}

fn strip_syntax(source: &[char], name: &[char]) -> R<Text> {
    let source = unshadow_and_unqualify(source, name)?;
    let Some(part) = view(&source, name) else { return Ok(source) };
    let clean = &part.clean;
    let mut edits: Vec<Edit> = vec![];
    let sig_start = clean[..(part.opening - 1).min(clean.len())].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
    for m in re(r"\bregister\s+").find_all(&clean[sig_start..part.opening]) {
        edits.push((sig_start + m[0].unwrap(), sig_start + m[1].unwrap(), vec![]));
    }
    for m in re(r"\[\s*\(\s*(?:long long|s64)\s*\)\s*").find_all(&clean[part.opening..part.end]) {
        edits.push((part.opening + m[0].unwrap() + 1, part.opening + m[1].unwrap(), vec![]));
    }
    let mut text = edit(&source, &edits);
    let ident = format!(
        r"(?:static\s+)?(?:(?:__inline__|__inline|inline)\s+)?(?:static\s+)?{TYPE}\s+({IDENT})\s*\(\s*{TYPE}\s+({IDENT})\s*\)\s*\{{\s*return\s+\2\s*;\s*\}}"
    );
    let blanked = blank(&text);
    let found: Vec<Text> = re(&ident).find_all(&blanked).iter().map(|m| group(&blanked, m, 1).to_vec()).collect();
    for f in found {
        text = unwrap_calls(&text, name, &f);
    }
    Ok(text)
}

fn canon(expr: &[char]) -> Text {
    expr.iter().copied().filter(|&c| !py_isspace(c)).collect()
}

fn cast_re() -> crate::pyre::Regex {
    re(&format!(r"\(\s*({TYPE})\s*\)"))
}

fn plain_expr(expr: &[char]) -> bool {
    let stripped = super::csource::sub(&cast_re(), expr, &[]);
    !pystrip(&stripped).is_empty()
        && fullmatch(&[&cs(r"[\w\s()+\-*/%&|^~<>!]+")], 0, &stripped).is_some()
        && re(r"\w\s*\(").search(&stripped, 0).is_none()
}

fn operands(expr: &[char]) -> BTreeSet<String> {
    let stripped = super::csource::sub(&cast_re(), expr, &[]);
    let type_full = cs(&format!("(?:{TYPE})"));
    re(&format!(r"(?<![\w.]){IDENT}"))
        .find_all(&stripped)
        .iter()
        .map(|m| s(group(&stripped, m, 0)))
        .filter(|m| !is_keyword(m) && fullmatch(&[&type_full], 0, &t(m)).is_none())
        .collect()
}

fn value_of(a: &Analysis, read: &Read) -> Option<Text> {
    let reaching = read.state.as_ref()?;
    if reaching.is_empty() {
        return None;
    }
    let mut exprs: BTreeSet<Text> = BTreeSet::new();
    let mut first: Option<(usize, Text)> = None;
    for ident in reaching {
        let Id::Def(n) = ident else { return None };
        let d = a.defs.iter().find(|d| d.ident == *n)?;
        let expr = d.expr.as_ref()?;
        if expr.is_empty() || !plain_expr(expr) {
            return None;
        }
        for op in operands(expr) {
            if !a.tracked.contains(&op) || a.escaped.contains(&op) {
                return None;
            }
            if d.ops.get(&op) != read.ops.get(&op) || d.ops.get(&op).is_none() {
                return None;
            }
            if d.ops[&op].len() != 1 {
                return None;
            }
        }
        exprs.insert(canon(expr));
        if first.as_ref().map_or(true, |(k, _)| *n < *k) {
            first = Some((*n, expr.clone()));
        }
    }
    if exprs.len() != 1 {
        return None;
    }
    first.map(|(_, e)| e)
}

fn narrow_copy(a: &Analysis, read: &Read, value: &[char]) -> R<Option<String>> {
    let Some(bits) = read.cast.as_deref().and_then(narrow_bits) else { return Ok(None) };
    let mut out: Text = vec![];
    let mut last = 0;
    for m in cast_re().find_all(value) {
        let (ms, me) = span(&m, 0);
        out.extend_from_slice(&value[last..ms]);
        if narrow_bits(&s(&collapse(group(value, &m, 1), &[' ']))) != Some(bits) {
            out.extend_from_slice(&value[ms..me]);
        }
        last = me;
    }
    out.extend_from_slice(&value[last..]);
    let text = canon(&out);
    let pat = format!(r"[(\s]*({IDENT})[)\s]*(?:&\s*(0[xX][0-9a-fA-F]+|\d+)[)\s]*)?");
    let Some(hit) = fullmatch(&[&cs(&pat)], 0, &text) else { return Ok(None) };
    let var = s(group(&text, &hit, 1));
    if a.type_of(&var).and_then(|x| narrow_bits(x)) != Some(bits) {
        return Ok(None);
    }
    if hit[4].is_some() && int0(group(&text, &hit, 2))? != (1u128 << bits) - 1 {
        return Ok(None);
    }
    Ok(Some(var))
}

fn substitute(source: &[char], name: &[char]) -> R<Text> {
    let a = match Analysis::new(source, name) {
        Ok(a) => a,
        Err(Fail::Unsupported) => return Ok(source.to_vec()),
        Err(e) => return Err(e),
    };
    let mut reads_of: Vec<(String, Vec<usize>)> = vec![];
    for (i, r) in a.reads.iter().enumerate() {
        match reads_of.iter_mut().find(|(k, _)| *k == r.var) {
            Some(e) => e.1.push(i),
            None => reads_of.push((r.var.clone(), vec![i])),
        }
    }
    let mut edits: Vec<Edit> = vec![];
    let mut gone: BTreeSet<usize> = BTreeSet::new();
    for (var, reads) in &reads_of {
        if a.params.contains(var) || a.escaped.contains(var) || a.pointer.contains(var) || a.local_node(var).is_none() {
            continue;
        }
        let single = reads.len() == 1;
        for &ri in reads {
            let r = &a.reads[ri];
            let Some(mut value) = value_of(&a, r) else { continue };
            if let Some(copied) = narrow_copy(&a, r, &value)? {
                value = t(&copied);
            } else if !(r.index || single) {
                continue;
            }
            if r.start >= r.end || edits.iter().any(|e| e.0 <= r.start && r.start < e.1) {
                continue;
            }
            edits.push((r.start, r.end, paren(&value)));
            gone.insert(ri);
        }
    }
    if edits.is_empty() {
        return Ok(source.to_vec());
    }
    let mut live: BTreeSet<usize> = BTreeSet::new();
    for (i, r) in a.reads.iter().enumerate() {
        if !gone.contains(&i) {
            if let Some(st) = &r.state {
                for id in st {
                    if let Id::Def(n) = id {
                        live.insert(*n);
                    }
                }
            }
        }
    }
    for d in &a.defs {
        if live.contains(&d.ident) || a.params.contains(&d.var) || a.escaped.contains(&d.var) || a.pointer.contains(&d.var) || a.local_node(&d.var).is_none() {
            continue;
        }
        if a.reads.iter().enumerate().any(|(i, r)| r.node == d.node && r.var == d.var && !gone.contains(&i)) {
            continue;
        }
        if d.declared {
            let sp = d.span.unwrap();
            edits.push((sp.0 - 1, sp.1, vec![]));
        } else {
            let n = &a.arena.nodes[d.node];
            edits.push(drop_edit(source, n.start, n.end));
        }
    }
    Ok(edit(source, &edits))
}

struct Globals {
    objects: BTreeMap<String, String>,
    records: BTreeMap<String, BTreeMap<String, String>>,
}

fn global_types(text: &[char]) -> Globals {
    let clean = blank(text);
    let mut objects = BTreeMap::new();
    for m in re(&format!(r"\bextern\s+(?:const\s+)?({IDENT})\s*\*?\s*({IDENT})\s*(?:\[[^\]]*\])?\s*;")).find_all(&clean) {
        objects.insert(s(group(&clean, &m, 2)), s(group(&clean, &m, 1)));
    }
    let mut records = BTreeMap::new();
    for m in re(&format!(r"\btypedef\s+struct\s*(?:{IDENT})?\s*\{{([^{{}}]*)\}}\s*({IDENT})\s*;")).find_all(&clean) {
        let inner = group(&clean, &m, 1);
        let mut fields = BTreeMap::new();
        for f in re(&format!(r"({TYPE}|{IDENT})\s+({IDENT})\s*(?:\[[^\]]*\])?\s*;")).find_all(inner) {
            fields.insert(s(group(inner, &f, 2)), s(&collapse(group(inner, &f, 1), &[' '])));
        }
        records.insert(s(group(&clean, &m, 2)), fields);
    }
    Globals { objects, records }
}

fn typed(expr: &[char], a: &Analysis, narrowed: &[(String, String)], g: &Globals) -> R<usize> {
    let expr = pystrip(expr);
    if let Some(c) = cast_re().match_at(expr, 0) {
        let whole = fullmatch(&[&cs(&format!(r"\(\s*{TYPE}\s*\)\s*[\w\s()]+"))], 0, expr).is_some();
        if whole {
            return Ok(narrow_bits(&s(&collapse(group(expr, &c, 1), &[' ']))).unwrap_or(32));
        }
    }
    let ident = s(expr);
    if fullmatch(&[&cs(IDENT)], 0, expr).is_some() {
        if let Some(ty) = a.type_of(&ident) {
            let eff = get(narrowed, &ident).cloned().filter(|x| !x.is_empty()).unwrap_or_else(|| ty.clone());
            return Ok(narrow_bits(&eff).unwrap_or(32));
        }
        return Ok(g.objects.get(&ident).and_then(|x| narrow_bits(x)).unwrap_or(32));
    }
    if fullmatch(&[&cs(r"\d+|0[xX][0-9a-fA-F]+")], 0, expr).is_some() {
        let value = int0(expr)?;
        return Ok(if value < 256 {
            8
        } else if value < 65536 {
            16
        } else {
            32
        });
    }
    if let Some(m) = fullmatch(&[&cs(&format!(r"({IDENT})\s*(?:\[[^\]]*\])?\s*(?:\.|->)\s*({IDENT})"))], 0, expr) {
        let obj = s(group(expr, &m, 1));
        if let Some(rec) = g.objects.get(&obj).and_then(|o| g.records.get(o)) {
            return Ok(rec.get(&s(group(expr, &m, 2))).and_then(|x| narrow_bits(x)).unwrap_or(32));
        }
    }
    if let Some(m) = fullmatch(&[&cs(&format!(r"({IDENT})\s*\[[^\]]*\]"))], 0, expr) {
        return Ok(g.objects.get(&s(group(expr, &m, 1))).and_then(|x| narrow_bits(x)).unwrap_or(32));
    }
    Ok(32)
}

fn truncating(a: &Analysis, read: &Read, narrowed: &[(String, String)]) -> bool {
    for d in &a.defs {
        if d.node == read.node {
            if let Some(e) = &d.expr {
                if !e.is_empty() && pystrip(e) == &a.clean[read.start..read.end] && a.type_of(&d.var).is_some() {
                    let ty = a.type_of(&d.var).unwrap();
                    let eff = get(narrowed, &d.var).cloned().filter(|x| !x.is_empty()).unwrap_or_else(|| ty.clone());
                    return narrow_bits(&eff).unwrap_or(32) <= 16;
                }
            }
        }
    }
    false
}

fn narrow(source: &[char], name: &[char], header: &[char]) -> R<Text> {
    let a = match Analysis::new(source, name) {
        Ok(a) => a,
        Err(Fail::Unsupported) => return Ok(source.to_vec()),
        Err(e) => return Err(e),
    };
    let mut joined = source.to_vec();
    joined.push('\n');
    joined.extend_from_slice(header);
    let g = global_types(&joined);
    let mut narrowed: Vec<(String, String)> = vec![];
    for _ in 0..3 {
        for (var, kind) in &a.types {
            if !["s32", "u32", "int", "unsigned int"].contains(&kind.as_str()) || get(&narrowed, var).is_some() || a.escaped.contains(var) {
                continue;
            }
            let reads: Vec<&Read> = a.reads.iter().filter(|r| r.var == *var).collect();
            let defs: Vec<&Def> = a.defs.iter().filter(|d| d.var == *var).collect();
            if defs.is_empty() || defs.iter().any(|d| d.expr.is_none()) {
                continue;
            }
            let casts: BTreeSet<String> = reads.iter().filter_map(|r| r.cast.clone()).filter(|c| narrow_bits(c).is_some()).collect();
            let mut wanted: Option<String> = None;
            if casts.len() == 1 {
                let cast = casts.iter().next().unwrap().clone();
                let bits = narrow_bits(&cast).unwrap();
                let trunc = reads.iter().all(|r| r.cast.as_deref().and_then(narrow_bits).is_some() || truncating(&a, r, &narrowed));
                let mut fits = true;
                for d in &defs {
                    if typed(d.expr.as_ref().unwrap(), &a, &narrowed, &g)? > bits {
                        fits = false;
                        break;
                    }
                }
                if trunc || fits {
                    wanted = Some(cast);
                }
            }
            if wanted.is_none() && casts.is_empty() {
                let mut evidence: BTreeSet<String> = BTreeSet::new();
                for d in &defs {
                    if let Some(c) = cast_re().match_at(d.expr.as_ref().unwrap(), 0) {
                        evidence.insert(s(&collapse(group(d.expr.as_ref().unwrap(), &c, 1), &[' '])));
                    }
                }
                if evidence.len() == 1 && narrow_bits(evidence.iter().next().unwrap()).is_some() {
                    let ev = evidence.iter().next().unwrap().clone();
                    let bits = narrow_bits(&ev).unwrap();
                    let mut ok = true;
                    for d in &defs {
                        if typed(d.expr.as_ref().unwrap(), &a, &narrowed, &g)? > bits {
                            ok = false;
                            break;
                        }
                    }
                    if ok {
                        wanted = Some(ev);
                    }
                }
            }
            if let Some(w) = wanted {
                if narrow_bits(&w).unwrap() >= 16 {
                    set_put(&mut narrowed, var.clone(), w);
                }
            }
        }
    }
    let mut edits: Vec<Edit> = vec![];
    for (var, kind) in &narrowed {
        let node = &a.arena.nodes[a.local_node(var).unwrap()];
        let ty = a.type_of(var).unwrap();
        if let Some(m) = re(&format!(r"\b{}\b", esc(ty))).search(&source[node.start..node.end], 0) {
            edits.push((node.start + m[0].unwrap(), node.start + m[1].unwrap(), t(kind)));
        }
    }
    Ok(if edits.is_empty() { source.to_vec() } else { edit(source, &edits) })
}

fn unused(source: &[char], name: &[char]) -> R<Text> {
    let a = match Analysis::new(source, name) {
        Ok(a) => a,
        Err(Fail::Unsupported) => return Ok(source.to_vec()),
        Err(e) => return Err(e),
    };
    let used: BTreeSet<&String> = a.reads.iter().map(|r| &r.var).chain(a.defs.iter().map(|d| &d.var)).collect();
    let mut edits: Vec<Edit> = vec![];
    for (var, node) in &a.locals {
        let n = &a.arena.nodes[*node];
        let text = pystrip(&a.clean[n.start..n.end - 1]);
        if !used.contains(var) && !a.escaped.contains(var) && !text.contains(&'=') && declaration_re().match_at(text, 0).is_some() {
            edits.push(drop_edit(source, n.start, n.end));
        }
    }
    Ok(if edits.is_empty() { source.to_vec() } else { edit(source, &edits) })
}

fn sink_target(a: &Analysis, defs: &[&Def], reads: &[&Read]) -> Option<usize> {
    let chains: Vec<Vec<usize>> = reads.iter().map(|r| a.arena.path(r.node)).collect();
    let mut common = chains[0].clone();
    for chain in &chains[1..] {
        let mut k = 0;
        while k < common.len().min(chain.len()) && common[k] == chain[k] {
            k += 1;
        }
        common.truncate(k);
    }
    let block = common.iter().rev().find(|&&n| a.arena.nodes[n].kind == "block")?;
    let first = a.arena.nodes[*block].kids.iter().find(|&&kid| chains.iter().any(|c| c.contains(&kid)))?;
    let fs = a.arena.nodes[*first].start;
    if defs.iter().any(|d| a.arena.nodes[d.node].start > fs) {
        return None;
    }
    if !defs.iter().any(|d| a.arena.nodes[d.node].start < fs) {
        return None;
    }
    Some(fs)
}

fn sink(source: &[char], name: &[char]) -> R<Text> {
    let a = match Analysis::new(source, name) {
        Ok(a) => a,
        Err(Fail::Unsupported) => return Ok(source.to_vec()),
        Err(e) => return Err(e),
    };
    let mut defs_of: Vec<(String, Vec<&Def>)> = vec![];
    for d in &a.defs {
        match defs_of.iter_mut().find(|(k, _)| *k == d.var) {
            Some(e) => e.1.push(d),
            None => defs_of.push((d.var.clone(), vec![d])),
        }
    }
    let mut edits: Vec<Edit> = vec![];
    for (var, defs) in &defs_of {
        if a.params.contains(var) || a.escaped.contains(var) || a.pointer.contains(var) || a.local_node(var).is_none() || defs.is_empty() {
            continue;
        }
        let reads: Vec<&Read> = a.reads.iter().filter(|r| r.var == *var).collect();
        let exprs: BTreeSet<Text> = defs.iter().filter_map(|d| d.expr.as_ref()).filter(|e| !e.is_empty()).map(|e| canon(e)).collect();
        if reads.is_empty() || exprs.len() != 1 || defs.iter().any(|d| d.expr.as_ref().map_or(true, |e| e.is_empty() || !plain_expr(e)) || d.declared) {
            continue;
        }
        let expr = defs[0].expr.clone().unwrap();
        let ops = operands(&expr);
        if ops.iter().any(|o| !a.params.contains(o)) {
            continue;
        }
        if a.defs.iter().any(|d| ops.contains(&d.var)) {
            continue;
        }
        let Some(where_) = sink_target(&a, defs, &reads) else { continue };
        let mut line = t(var);
        line.extend(t(" = "));
        line.extend_from_slice(&expr);
        line.push(';');
        let ls = source[..where_].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
        let before = &source[ls..where_];
        let indent: Text = before.iter().copied().take_while(|&c| c == ' ' || c == '\t').collect();
        if !pystrip(before).is_empty() {
            line.push(' ');
            edits.push((where_, where_, line));
        } else {
            line.push('\n');
            line.extend(indent);
            edits.push((where_, where_, line));
        }
        for d in defs {
            let n = &a.arena.nodes[d.node];
            edits.push(drop_edit(source, n.start, n.end));
        }
    }
    Ok(if edits.is_empty() { source.to_vec() } else { edit(source, &edits) })
}

/// `strip(source, name, header='')`: the function with the scaffolding written out in one go, or `None` (nothing changed).
/// The outer `Option` is `ni`.
pub fn strip(source: &[char], name: &[char], header: &[char]) -> Option<Option<Text>> {
    strip_r(source, name, header).ok()
}

fn strip_r(source: &[char], name: &[char], header: &[char]) -> R<Option<Text>> {
    let mut text = source.to_vec();
    loop {
        match phase_storage_split_repairs::split(&text, name) {
            Some(p) if !p.is_empty() && p != text => text = p,
            _ => break,
        }
    }
    for _ in 0..ROUNDS {
        let arms = identical_arm_collapse_repairs::variants(&text, name, true);
        match arms.into_iter().next() {
            Some((_, x)) => text = x,
            None => break,
        }
    }
    text = strip_syntax(&text, name)?;
    for _ in 0..ROUNDS {
        let before = text.clone();
        text = substitute(&text, name)?;
        text = sink(&text, name)?;
        text = narrow(&text, name, header)?;
        if text == before {
            break;
        }
    }
    text = unused(&text, name)?;
    Ok(if text != source { Some(text) } else { None })
}

/// `unfence(source, name)`: every `do { S } while (0);` written as the block `{ S }`, or `None` (nothing changed).
pub fn unfence(source: &[char], name: &[char]) -> Option<Text> {
    let key: String = "scaffold_strip.unfence\u{0}".chars().chain(name.iter().copied()).collect();
    crate::index::cached(source, &key, || unfence_uncached(source, name))
}

fn unfence_uncached(source: &[char], name: &[char]) -> Option<Text> {
    let mut text = source.to_vec();
    let mut skip_n = 0usize;
    let fence = re(r"\bdo\s*\{");
    let fence_end = re(r"\s*while\s*\(\s*0\s*\)\s*;");
    let brk = re(r"\b(?:break|continue)\b");
    for _ in 0..64 {
        let Some(part) = view(&text, name) else { return None };
        let clean = &part.clean;
        let mut found: Option<(usize, usize, usize, usize)> = None;
        for (index, hit) in finditer(&fence, clean, part.opening, part.end).iter().enumerate() {
            if index < skip_n {
                continue;
            }
            let brace = hit[1].unwrap() - 1;
            let end = close(clean, brace, '{', '}').filter(|&x| x != 0);
            let tail = end.and_then(|e| fence_end.match_at(clean, e));
            let bad = match (&tail, end) {
                (None, _) => true,
                (Some(_), Some(e)) => brk.search(&clean[brace..e], 0).is_some(),
                _ => true,
            };
            if bad {
                skip_n = index + 1;
                continue;
            }
            found = Some((hit[0].unwrap(), brace + 1, end.unwrap() - 1, tail.unwrap()[1].unwrap()));
            break;
        }
        let Some((start, body, close_at, stop)) = found else { break };
        let mut out = text[..start].to_vec();
        out.push('{');
        out.extend_from_slice(&text[body..close_at]);
        out.push('}');
        out.extend_from_slice(&text[stop..]);
        text = out;
    }
    if text != source {
        Some(text)
    } else {
        None
    }
}

/// `plain(source, name, header='')`; the outer `Option` is `ni`.
pub fn plain(source: &[char], name: &[char], header: &[char]) -> Option<Option<Text>> {
    let key: String = "scaffold_strip.plain\u{0}".chars().chain(name.iter().copied()).chain(std::iter::once('\u{0}')).chain(header.iter().copied()).collect();
    crate::index::cached(source, &key, || plain_uncached(source, name, header))
}

fn plain_uncached(source: &[char], name: &[char], header: &[char]) -> Option<Option<Text>> {
    let text = unfence(source, name).unwrap_or_else(|| source.to_vec());
    let stripped = strip(&text, name, header)?;
    let text = stripped.unwrap_or(text);
    Some(if text != source { Some(text) } else { None })
}

fn shared_assignment_scopes(source: &[char], name: &[char], header: &[char]) -> Vec<Text> {
    let fence = re(r"\bdo\s*\{");
    let fence_end = re(r"\s*while\s*\(\s*0\s*\)\s*;");
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let body = part.body();
    let assignment = re_m(&format!(r"^[ \t]*({IDENT})[ \t]*=(?!=)"));
    let macro_line = re_m(&format!(
        r"^[ \t]*#[ \t]*define[ \t]+({IDENT})\b(?:[^\r\n\\]|\\[^\r\n]|\\\r?\n)*"
    ));
    let context = [header, &['\n'], &clean[..part.opening]].concat();
    let macros: BTreeSet<Text> = finditer(&macro_line, &context, 0, context.len())
        .iter()
        .map(|m| group(&context, m, 1).to_vec())
        .collect();
    let identifiers = re(IDENT);
    let control = re_m(&format!(r"\b(?:break|continue|goto|case|default)\b|^[ \t]*{IDENT}[ \t]*:"));
    let mut groups: BTreeMap<Text, Vec<[Edit; 2]>> = BTreeMap::new();
    for hit in finditer(&fence, clean, part.opening, part.end) {
        let (start, after_open) = span(&hit, 0);
        let brace = after_open - 1;
        let Some(end) = close(clean, brace, '{', '}') else { continue };
        let Some(tail) = fence_end.match_at(clean, end) else { continue };
        let (_, stop) = span(&tail, 0);
        let region = &clean[after_open..end - 1];
        if source[start..after_open] != clean[start..after_open]
            || source[end..stop] != clean[end..stop]
            || control.search(region, 0).is_some()
            || identifiers.find_all(region).iter().any(|m| macros.contains(group(region, m, 0)))
        {
            continue;
        }
        let writes = assignment.find_all(region);
        let [write] = writes.as_slice() else { continue };
        let target = group(region, write, 1);
        let decl = re_m(&format!(
            r"^[ \t]*(?:{TYPE})[ \t]+{}[ \t]*;",
            s(target)
        ));
        let declarations = decl.find_all(body);
        let [definition] = declarations.as_slice() else { continue };
        let declaration = part.opening + 1 + span(definition, 0).0;
        if declaration >= start
            || !super::c_scan::enclosing_block(clean, declaration as isize, part.opening as isize - 1)
                .and_then(|block| close(clean, block as usize, '{', '}'))
                .is_some_and(|block_end| start < block_end)
        {
            continue;
        }
        groups.entry(target.to_vec()).or_default().push([
            (start, brace, vec![]),
            (end, stop, vec![]),
        ]);
    }

    let mut out = vec![];
    for scopes in groups.into_values().filter(|group| group.len() > 1).take(4) {
        let all: Vec<Edit> = scopes.iter().flatten().cloned().collect();
        out.push(edit(source, &all));
        for (i, left) in scopes.iter().take(6).enumerate() {
            out.push(edit(source, left));
            if scopes.len() > 2 {
                for right in scopes.iter().take(6).skip(i + 1) {
                    let pair: Vec<Edit> = left.iter().chain(right).cloned().collect();
                    out.push(edit(source, &pair));
                }
            }
        }
    }
    out
}

/// `variants(source, name, header='')`; `None` is `ni`.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Option<Vec<(String, Text)>> {
    let mut out = vec![];
    if let Some(plain) = strip(source, name, header)? {
        out.push((FAMILY.to_string(), plain.clone()));
        out.extend(loop_invariant_key_copy::variants(&plain, name).into_iter().map(|(_, x)| (COMBINED.to_string(), x)));
    }
    out.extend(shared_assignment_scopes(source, name, header)
        .into_iter().map(|child| (SHARED_UNFENCE.to_string(), child)));
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{list, opt, s as fs, text, tuple};
    let header = |k: usize| a.get(k).map(|x| text(x)).unwrap_or_default();
    match name {
        "scaffold_strip.strip" => Some(opt(strip(&text(a[0]), &text(a[1]), &header(2))?, |x| fs(&x))),
        "scaffold_strip.unfence" => Some(opt(unfence(&text(a[0]), &text(a[1])), |x| fs(&x))),
        "scaffold_strip.plain" => Some(opt(plain(&text(a[0]), &text(a[1]), &header(2))?, |x| fs(&x))),
        "scaffold_strip.variants" => {
            let r = variants(&text(a[0]), &text(a[1]), &header(2))?;
            Some(list(&r, |(f, x)| tuple(&[fs(&t(f)), fs(x)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod shared_unfence_tests {
    use super::*;

    const SAMPLE: &str = "
void f(int mode) {
    int shade;
    int index;
    if (mode == 1) {
        do {
            shade = fog[index];
        } while (0);
    } else if (mode == 2) {
        do {
            {
                int offset = index * 2;
                shade = fog[offset];
            }
        } while (0);
    } else {
        do {
            shade = fog[0];
        } while (0);
    }
    use(shade);
}";

    #[test]
    fn opens_one_scope_or_two_assigning_the_same_local() {
        let child = SAMPLE
            .replacen("do {", "{", 1)
            .replacen("} while (0);", "}", 1)
            .replacen("do {", "{", 1)
            .replacen("} while (0);", "}", 1);
        let output = shared_assignment_scopes(&cs(SAMPLE), &cs("f"), &[]);
        assert!(output.contains(&cs(&child)));
        assert_eq!(output.len(), 7);
        assert!(s(&output[0]).contains("int offset = index * 2;"));
    }

    #[test]
    fn avoids_macro_control_local_shadows_and_real_loops() {
        for source in [
            SAMPLE.replace("shade = fog[index];", "if (index) continue;\nshade = fog[index];"),
            SAMPLE.replace("shade = fog[index];", "RESTART;\nshade = fog[index];"),
            SAMPLE.replacen("} while (0);", "} while (mode);", 1),
            SAMPLE.replace("    int shade;\n", "    {\n        int shade;\n    }\n"),
        ] {
            for child in shared_assignment_scopes(&cs(&source), &cs("f"), &cs("#define RESTART continue")) {
                let child = s(&child);
                if source.contains("if (index) continue;") {
                    assert!(child.contains("do {\n            if (index) continue;"));
                } else if source.contains("RESTART;") {
                    assert!(child.contains("do {\n            RESTART;"));
                } else {
                    assert!(child.contains("} while (mode);"));
                }
            }
        }
        let escaped = SAMPLE.replace("    int shade;\n", "    {\n        int shade;\n    }\n");
        assert!(shared_assignment_scopes(&cs(&escaped), &cs("f"), &[]).is_empty());
    }
}
