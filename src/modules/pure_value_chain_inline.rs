//! Rust-only repair: a local that only holds a side-effect-free value (its assignment plus in-place steps such as
//! `r = r / 16;`), written as that expression at every place it is read: the shape a square macro over expressions
//! (`SQ((a->x - cam->x) / 512)`) leaves.
//!
//! ```text
//! dx = e->x - cam->x;                         dist = ((e->x - cam->x) / 512) * ((e->x - cam->x) / 512);
//! dist = (dx / 512) * (dx / 512);       ->    ...
//! r = e->radius;                              if (dist - (e->radius / 16) * (e->radius / 16) < lim) {
//! r = r / 16;                                     v = ((e->x - cam->x) * m[0] + ...) / 0x20000;
//! if (dist - r * r < lim) {
//!     v = (dx * m[0] + ...) / 0x20000;
//! ```
//!
//! Why it matters (a 1043-instruction N64 ribbon renderer, SN GCC 2.7.2 `-G0 -mips3 -O2`): a user
//! variable is one pseudo with its own life, so a signed division of it (`dx / 512`) copies it into the rounding
//! temporary and its quotient is a fresh block-local pseudo that local-alloc puts in `$v0` ahead of the loads after
//! the branch; `r = r / 16` keeps the quotient in the dividend's register. Written as the expression, the
//! difference is a cse temporary, the quotient no longer outranks the loads and the target's `sra $a0, $v0, 9` /
//! `sra $v0, $a0, 4` registers follow (allocation reading of the dumps; not checked line by line in local-alloc.c).
//! Its first child took that function from 240 straight to 0 (and from 220, 230, or the 20 that every other family
//! together reached, to 0), while each local inlined alone left it at 50 to 290: the combined child comes first.
//!
//! Offered only when it is the same program: a signed 32-bit scalar local whose address is never taken, every
//! assignment an unconditional statement of its own, every read inside the block of the assignment that reaches it,
//! no read in a loop the assignment is outside of when the loop assigns it, and between the assignment and its last
//! read no call, no store to memory, no assignment to anything the expression reads, no label or jump.

use super::integer_repair_support::{edit, view};
use super::pattern_repairs::Edit;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "pure_value_chain_inline",
    families: &["pure_value_chain_inline"],
    needs: &["source", "name"],
    order: 64,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: true,
    sdk: false,
};

const FAMILY: &str = "pure_value_chain_inline";
const LIMIT: usize = 16;
const MAX_EXPR: usize = 200;
const MAX_READS: usize = 8;

type Text = Vec<char>;

fn s(t: &[char]) -> String {
    t.iter().collect()
}

fn word_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn keyword(w: &str) -> bool {
    matches!(
        w,
        "if" | "else" | "for" | "while" | "do" | "switch" | "case" | "default" | "return" | "goto" | "break"
            | "continue" | "sizeof" | "struct" | "union" | "enum"
    )
}

/// The previous character that is not white space, with its index.
fn prev_char(t: &[char], pos: usize, lo: usize) -> Option<(usize, char)> {
    let mut i = pos;
    while i > lo {
        i -= 1;
        if !t[i].is_whitespace() {
            return Some((i, t[i]));
        }
    }
    None
}

fn next_index(t: &[char], pos: usize, hi: usize) -> usize {
    let mut i = pos;
    while i < hi && t[i].is_whitespace() {
        i += 1;
    }
    i
}

/// The word ending at `end` (exclusive), as (start, text).
fn word_before(t: &[char], end: usize, lo: usize) -> Option<(usize, String)> {
    let mut a = end;
    while a > lo && word_char(t[a - 1]) {
        a -= 1;
    }
    (a < end).then(|| (a, s(&t[a..end])))
}

fn identifiers(t: &[char]) -> Vec<String> {
    let mut out = vec![];
    let mut i = 0;
    while i < t.len() {
        if word_char(t[i]) && (i == 0 || !word_char(t[i - 1])) {
            let mut j = i;
            while j < t.len() && word_char(t[j]) {
                j += 1;
            }
            if !t[i].is_ascii_digit() {
                out.push(s(&t[i..j]));
            }
            i = j;
        } else {
            i += 1;
        }
    }
    out
}

/// Where the statement holding `pos` starts (after the last `;`, `{` or `}` outside parentheses), or `None` inside a
/// `for` header (its clauses are not statements of their own).
fn statement_start(t: &[char], pos: usize, lo: usize) -> Option<usize> {
    let mut depth = 0i64;
    let mut found = None;
    let mut i = pos;
    while i > lo {
        i -= 1;
        match t[i] {
            ')' | ']' => depth += 1,
            '(' | '[' if depth > 0 => depth -= 1,
            '(' => {
                let before = prev_char(t, i, lo);
                if let Some((j, c)) = before {
                    if word_char(c) && word_before(t, j + 1, lo).map_or(false, |(_, w)| w == "for") {
                        return None;
                    }
                }
            }
            ';' if depth == 0 => {
                found.get_or_insert(i + 1);
            }
            '{' | '}' if depth == 0 => {
                return Some(next_index(t, found.unwrap_or(i + 1), pos));
            }
            _ => {}
        }
    }
    Some(next_index(t, found.unwrap_or(lo), pos))
}

/// The end (after `;`) of the expression statement starting at or containing `pos`.
fn statement_end(t: &[char], pos: usize, hi: usize) -> Option<usize> {
    let mut depth = 0i64;
    for (i, &c) in t.iter().enumerate().take(hi).skip(pos) {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            ';' if depth == 0 => return Some(i + 1),
            '{' | '}' => return None,
            _ => {}
        }
        if depth < 0 {
            return None;
        }
    }
    None
}

/// A primary that needs no parentheses where it is substituted.
fn simple(t: &[char]) -> bool {
    let t: Text = t.iter().copied().filter(|c| !c.is_whitespace()).collect();
    if t.is_empty() {
        return false;
    }
    if t.iter().all(|&c| word_char(c)) {
        return true;
    }
    // a.b, a->b, a[i] chains
    let mut i = 0;
    let mut first = true;
    while i < t.len() {
        if first || t[i] == '.' || (t[i] == '-' && t.get(i + 1) == Some(&'>')) {
            if !first {
                i += if t[i] == '.' { 1 } else { 2 };
            }
            first = false;
            let a = i;
            while i < t.len() && word_char(t[i]) {
                i += 1;
            }
            if a == i || t[a].is_ascii_digit() {
                return false;
            }
        } else if t[i] == '[' {
            let mut depth = 0;
            while i < t.len() {
                if t[i] == '[' {
                    depth += 1;
                } else if t[i] == ']' {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                } else if !(word_char(t[i]) || "+-*".contains(t[i])) {
                    return false;
                }
                i += 1;
            }
            i += 1;
        } else {
            return false;
        }
    }
    true
}

fn wrap(t: &str) -> String {
    if simple(&cs(t)) {
        t.to_string()
    } else {
        format!("({t})")
    }
}

/// A one-operand step's operand: a literal, a name or one parenthesised group.
fn operand(t: &[char]) -> bool {
    let t: Text = t.iter().copied().filter(|c| !c.is_whitespace()).collect();
    if t.is_empty() {
        return false;
    }
    if t.iter().all(|&c| word_char(c)) {
        return true;
    }
    if t[0] == '(' && t[t.len() - 1] == ')' {
        let mut depth = 0;
        for (i, &c) in t.iter().enumerate() {
            depth += (c == '(') as i32 - (c == ')') as i32;
            if depth == 0 && i != t.len() - 1 {
                return false;
            }
        }
        return true;
    }
    false
}

/// The expression has no call, assignment, step or top-level comma.
fn pure(t: &[char]) -> bool {
    let mut depth = 0i64;
    for (i, &c) in t.iter().enumerate() {
        match c {
            '(' => {
                let before = prev_char(t, i, 0);
                if let Some((j, pc)) = before {
                    if pc == ')' || pc == ']' {
                        return false;
                    }
                    if word_char(pc) {
                        let (_, w) = word_before(t, j + 1, 0).unwrap();
                        if w != "sizeof" {
                            return false;
                        }
                    }
                }
                depth += 1;
            }
            ')' => depth -= 1,
            ',' if depth == 0 => return false,
            '=' => {
                let prev = if i > 0 { t[i - 1] } else { ' ' };
                let next = t.get(i + 1).copied().unwrap_or(' ');
                let compare = next == '=' || prev == '=' || prev == '!'
                    || ((prev == '<' || prev == '>') && !(i >= 2 && t[i - 2] == prev));
                if !compare {
                    return false;
                }
            }
            '+' | '-' if t.get(i + 1) == Some(&c) => return false,
            _ => {}
        }
    }
    true
}

#[derive(Clone)]
enum Kind {
    Def { end: usize, value: (usize, usize) },
    Update { end: usize, op: String, operand: (usize, usize) },
    Read,
}

#[derive(Clone)]
struct Chain {
    var: String,
    def: usize,
    def_end: usize,
    value: (usize, usize),
    updates: Vec<(usize, usize, String, (usize, usize))>,
    reads: Vec<usize>,
}

struct Body {
    lo: usize,
    hi: usize,
    /// innermost open brace enclosing each index (the function's own brace at top level)
    inner: Vec<usize>,
    close: std::collections::HashMap<usize, usize>,
    parent: std::collections::HashMap<usize, usize>,
}

impl Body {
    fn new(clean: &[char], opening: usize, closing: usize) -> Option<Body> {
        let mut inner = vec![opening; clean.len()];
        let mut close = std::collections::HashMap::new();
        let mut parent = std::collections::HashMap::new();
        let mut stack = vec![opening];
        for i in opening + 1..closing {
            match clean[i] {
                '{' => {
                    parent.insert(i, *stack.last()?);
                    stack.push(i);
                    inner[i] = i;
                    continue;
                }
                '}' => {
                    let b = stack.pop()?;
                    if stack.is_empty() {
                        return None;
                    }
                    close.insert(b, i);
                }
                _ => {}
            }
            inner[i] = *stack.last()?;
        }
        if stack.len() != 1 {
            return None;
        }
        close.insert(opening, closing);
        Some(Body { lo: opening + 1, hi: closing, inner, close, parent })
    }

    fn encloses(&self, brace: usize, pos: usize) -> bool {
        brace < pos && pos < self.close[&brace]
    }

    /// Braces enclosing `pos`, innermost first, up to (not including) `stop`.
    fn braces_between(&self, pos: usize, stop: usize) -> Vec<usize> {
        let mut out = vec![];
        let mut b = self.inner[pos];
        while b != stop {
            out.push(b);
            match self.parent.get(&b) {
                Some(&p) => b = p,
                None => break,
            }
        }
        out
    }
}

/// The brace opens a loop body (`for (...) {`, `while (...) {`, `do {`).
fn loop_brace(t: &[char], brace: usize, lo: usize) -> bool {
    let Some((i, c)) = prev_char(t, brace, lo) else { return false };
    if c == ')' {
        let mut depth = 0;
        let mut j = i + 1;
        while j > lo {
            j -= 1;
            depth += (t[j] == ')') as i32 - (t[j] == '(') as i32;
            if depth == 0 {
                break;
            }
        }
        if let Some((k, _)) = prev_char(t, j, lo) {
            if let Some((_, w)) = word_before(t, k + 1, lo) {
                return w == "for" || w == "while";
            }
        }
        return false;
    }
    matches!(word_before(t, i + 1, lo), Some((_, w)) if w == "do")
}

/// Nothing in `t[a..b]` can change memory or the names in `names`, and nothing jumps.
fn quiet(t: &[char], a: usize, b: usize, names: &[String], skip_top_assignment: bool) -> bool {
    let region = &t[a..b];
    for w in identifiers(region) {
        if matches!(w.as_str(), "goto" | "return" | "break" | "continue" | "case" | "default" | "asm" | "__asm__") {
            return false;
        }
    }
    let mut depth = 0i64;
    let mut top_seen = !skip_top_assignment;
    for i in a..b {
        let c = t[i];
        match c {
            '(' => {
                if let Some((j, pc)) = prev_char(t, i, a) {
                    if pc == ')' {
                        return false;
                    }
                    if word_char(pc) {
                        let (_, w) = word_before(t, j + 1, a).unwrap();
                        if !keyword(&w) {
                            return false;
                        }
                    }
                }
                depth += 1;
            }
            ')' => depth -= 1,
            ':' => {
                // a label: `name:` at a statement start
                if t.get(i + 1) != Some(&':') {
                    if let Some((j, pc)) = prev_char(t, i, a) {
                        if word_char(pc) {
                            let (ws, _) = word_before(t, j + 1, a).unwrap();
                            if matches!(prev_char(t, ws, a), None | Some((_, ';' | '{' | '}'))) {
                                return false;
                            }
                        }
                    }
                }
            }
            '+' | '-' if t.get(i + 1) == Some(&c) => {
                // a step changes what it names
                let after = next_index(t, i + 2, b);
                let target = word_before(t, i, a).map(|x| x.1).or_else(|| {
                    let mut j = after;
                    while j < b && word_char(t[j]) {
                        j += 1;
                    }
                    (j > after).then(|| s(&t[after..j]))
                });
                match target {
                    Some(w) if !names.contains(&w) => {
                        let before = prev_char(t, i, a).map(|x| x.1);
                        if matches!(before, Some(']' | ')')) {
                            return false;
                        }
                    }
                    _ => return false,
                }
            }
            '=' => {
                let prev = if i > a { t[i - 1] } else { ' ' };
                let next = t.get(i + 1).copied().unwrap_or(' ');
                if next == '=' || prev == '=' || prev == '!' {
                    continue;
                }
                if (prev == '<' || prev == '>') && !(i >= a + 2 && t[i - 2] == prev) {
                    continue;
                }
                if !top_seen && depth == 0 {
                    top_seen = true;
                    continue;
                }
                let mut k = i;
                while k > a && "+-*/%&|^<>".contains(t[k - 1]) {
                    k -= 1;
                }
                let Some((j, lc)) = prev_char(t, k, a) else { return false };
                if !word_char(lc) {
                    return false;
                }
                let (ws, w) = word_before(t, j + 1, a).unwrap();
                if names.contains(&w) {
                    return false;
                }
                match prev_char(t, ws, a) {
                    Some((_, '.' | '>' | '*' | ']' | ')')) => return false,
                    _ => {}
                }
            }
            _ => {}
        }
    }
    true
}

fn decl_type(t: &str) -> bool {
    let t: Vec<&str> = t.split_whitespace().collect();
    matches!(t.as_slice(), ["s32"] | ["int"] | ["long"] | ["signed"] | ["signed", "int"] | ["long", "int"] | ["signed", "long"])
}

/// Every chain of `var` that can be written inline, or `None` when the local cannot be touched; with its
/// declaration statement (start, end).
/// The stretches of `clean[lo..hi]` that run again: each loop's braces, and from a label to a `goto` below it that
/// goes back there. A read inside one, textually above an assignment inside it, sees that assignment the next time round.
pub(crate) fn repeated(clean: &[char], lo: usize, hi: usize) -> Vec<(usize, usize)> {
    let mut out = vec![];
    for m in crate::modules::pattern_repairs::finditer(&crate::modules::pattern_repairs::re(r"\bgoto\s+([A-Za-z_]\w*)\s*;"), clean, lo, hi) {
        let label: String = s(&clean[m[2].unwrap()..m[3].unwrap()]);
        let at = m[0].unwrap();
        let labelled = crate::modules::pattern_repairs::re(&format!(r"(?<![\w.>]){label}\s*:(?!:)"));
        if let Some(l) = labelled.search(&clean[..at], lo) {
            out.push((l[0].unwrap(), at));
        }
    }
    for i in lo..hi {
        if clean[i] == '{' && loop_brace(clean, i, lo) {
            let mut depth = 0i64;
            let close = (i..hi).find(|&k| {
                depth += (clean[k] == '{') as i64 - (clean[k] == '}') as i64;
                depth == 0
            });
            out.push((i, close.unwrap_or(hi)));
        }
    }
    out
}

fn chains(clean: &[char], body: &Body, var: &str) -> Option<(Vec<(Chain, bool)>, (usize, usize))> {
    let v = cs(var);
    let (lo, hi) = (body.lo, body.hi);
    let mut occurrences: Vec<(usize, Kind)> = vec![];
    let mut decl: Option<(usize, usize)> = None;
    let mut i = lo;
    while i + v.len() <= hi {
        if clean[i..i + v.len()] == v[..]
            && (i == 0 || !word_char(clean[i - 1]))
            && clean.get(i + v.len()).map_or(true, |&c| !word_char(c))
        {
            let p = i;
            i += v.len();
            let before = prev_char(clean, p, lo);
            if matches!(before, Some((_, '.'))) || (matches!(before, Some((_, '>'))) && clean[before.unwrap().0 - 1] == '-') {
                continue;
            }
            let start = statement_start(clean, p, lo)?;
            let head = s(&clean[start..p]);
            let listed = {
                let h = head.trim();
                let first = h.split(',').next().unwrap_or("");
                let mut words: Vec<&str> = first.split_whitespace().collect();
                h.contains(',') && words.len() >= 2 && {
                    words.pop();
                    decl_type(&words.join(" "))
                        && h.trim_end_matches(',').split(',').skip(1).all(|w| !w.trim().is_empty() && w.trim().chars().all(word_char))
                }
            };
            if decl.is_none() && start < p && (decl_type(head.trim()) || listed) {
                let end = statement_end(clean, p, hi)?;
                let text = s(&clean[start..end]);
                if text.contains('=') || text.contains('[') || text.contains('(') || text.contains('*') {
                    return None;
                }
                decl = Some((start, end));
                continue;
            }
            if decl.map_or(false, |(a, b)| a <= p && p < b) {
                continue;
            }
            let n = next_index(clean, i, hi);
            let next: Text = clean[n..(n + 3).min(hi)].to_vec();
            if next.first() == Some(&'(') || next.starts_with(&['+', '+']) || next.starts_with(&['-', '-']) {
                return None;
            }
            if let Some((j, '&' | '+' | '-')) = before {
                let c = clean[j];
                let pp = prev_char(clean, j, lo).map(|x| x.1);
                if c == '&' && !matches!(pp, Some(ch) if word_char(ch) || ch == ')' || ch == ']') {
                    return None;
                }
                if c != '&' && pp == Some(c) {
                    return None;
                }
            }
            let ops = ["<<=", ">>=", "+=", "-=", "*=", "/=", "%=", "&=", "|=", "^="];
            let compound = ops.iter().find(|op| s(&clean[n..(n + op.len()).min(hi)]) == **op);
            let assign = next.first() == Some(&'=') && next.get(1) != Some(&'=');
            if assign || compound.is_some() {
                if start != p {
                    return None;
                }
                let end = statement_end(clean, p, hi)?;
                let width = compound.map_or(1, |op| op.len());
                let (va, vb) = (n + width, end - 1);
                if let Some(op) = compound {
                    if !operand(&clean[va..vb]) {
                        return None;
                    }
                    occurrences.push((p, Kind::Update { end, op: op[..op.len() - 1].to_string(), operand: (va, vb) }));
                } else {
                    let value = &clean[va..vb];
                    if identifiers(value).iter().any(|w| w == var) {
                        // only `v = v OP operand`
                        let a = next_index(clean, va, vb);
                        if clean[a..].starts_with(&v) && !word_char(clean[a + v.len()]) {
                            let o = next_index(clean, a + v.len(), vb);
                            let op = ["<<", ">>", "+", "-", "*", "/", "%", "&", "|", "^"]
                                .iter()
                                .find(|op| s(&clean[o..(o + op.len()).min(vb)]) == **op)?;
                            let rest = (o + op.len(), vb);
                            if !operand(&clean[rest.0..rest.1]) || identifiers(&clean[rest.0..rest.1]).iter().any(|w| w == var) {
                                return None;
                            }
                            occurrences.push((p, Kind::Update { end, op: op.to_string(), operand: rest }));
                        } else {
                            return None;
                        }
                    } else {
                        occurrences.push((p, Kind::Def { end, value: (va, vb) }));
                    }
                }
                i = end;
                continue;
            }
            occurrences.push((p, Kind::Read));
        } else {
            i += 1;
        }
    }
    let decl = decl?;
    let mut list: Vec<Chain> = vec![];
    for (p, kind) in occurrences {
        match kind {
            Kind::Def { end, value } => list.push(Chain { var: var.to_string(), def: p, def_end: end, value, updates: vec![], reads: vec![] }),
            Kind::Update { end, op, operand } => {
                let c = list.last_mut()?;
                if !c.reads.is_empty() {
                    return None;
                }
                c.updates.push((p, end, op, operand));
            }
            Kind::Read => list.last_mut()?.reads.push(p),
        }
    }
    // a read above an assignment in code that runs again takes that assignment's value too
    let again = repeated(clean, lo, hi);
    for c in &list {
        let carried = |r: usize| again.iter().any(|&(a, b)| a < r && r < c.def && c.def < b && a < c.def);
        if list.iter().flat_map(|o| o.reads.iter()).any(|&r| carried(r)) {
            return None;
        }
    }
    // Every chain must be well formed for any of them to be rewritten: then each read sees the assignment of its own
    // chain, whatever path reached it.
    let mut out = vec![];
    for c in &list {
        let block = body.inner[c.def];
        for &(u, ..) in &c.updates {
            if body.inner[u] != block {
                return None;
            }
        }
        for &r in &c.reads {
            if !body.encloses(block, r) {
                return None;
            }
            let start = statement_start(clean, r, lo)?;
            let head = identifiers(&clean[start..r]);
            if head.first().map_or(false, |w| w == "for" || w == "while" || w == "do") {
                return None;
            }
            for b in body.braces_between(r, block) {
                if loop_brace(clean, b, lo) {
                    let end = body.close[&b];
                    if list.iter().any(|o| (o.def > b && o.def < end) || o.updates.iter().any(|u| u.0 > b && u.0 < end)) {
                        return None;
                    }
                }
            }
        }
    }
    for c in list {
        if c.reads.is_empty() || c.reads.len() > MAX_READS {
            out.push((c, false));
            continue;
        }
        let value = &clean[c.value.0..c.value.1];
        let mut names = identifiers(value);
        for u in &c.updates {
            names.extend(identifiers(&clean[u.3 .0..u.3 .1]));
        }
        names.push(var.to_string());
        let ok = pure(value)
            && c.value.1 - c.value.0 <= MAX_EXPR
            && !s(value).trim().is_empty()
            && {
                let last = *c.reads.last().unwrap();
                let block = body.inner[c.def];
                let mut end_full = statement_start(clean, last, lo).unwrap_or(last);
                let mut ok = true;
                let from = c.updates.last().map_or(c.def_end, |u| u.1);
                for &r in &c.reads {
                    for b in body.braces_between(r, block) {
                        if loop_brace(clean, b, lo) {
                            end_full = end_full.max(body.close[&b]);
                        }
                    }
                }
                let stmt = statement_start(clean, last, lo).unwrap_or(last);
                if end_full > stmt {
                    ok &= quiet(clean, from, end_full, &names, false);
                } else {
                    ok &= quiet(clean, from, stmt, &names, false);
                    let keyword_led = identifiers(&clean[stmt..last]).first().map_or(false, |w| keyword(w));
                    ok &= quiet(clean, stmt, last, &names, !keyword_led);
                }
                ok
            };
        out.push((c, ok));
    }
    Some((out, decl))
}

/// Remove the statement `[a, b)`, with its line when it is alone there.
fn removal(source: &[char], a: usize, b: usize) -> Edit {
    let mut ls = a;
    while ls > 0 && (source[ls - 1] == ' ' || source[ls - 1] == '\t') {
        ls -= 1;
    }
    let mut le = b;
    while le < source.len() && (source[le] == ' ' || source[le] == '\t') {
        le += 1;
    }
    if (ls == 0 || source[ls - 1] == '\n') && le < source.len() && source[le] == '\n' {
        (ls, le + 1, vec![])
    } else {
        (a, b, vec![])
    }
}

fn chain_edits(source: &[char], c: &Chain, full: bool) -> Vec<Edit> {
    let mut edits = vec![];
    let mut value = if full {
        s(&source[c.value.0..c.value.1]).trim().to_string()
    } else {
        c.var.clone()
    };
    for (_, _, op, (a, b)) in &c.updates {
        value = format!("{} {} {}", wrap(&value), op, s(&source[*a..*b]).trim());
    }
    if full {
        edits.push(removal(source, c.def, c.def_end));
    }
    for (u, end, ..) in &c.updates {
        edits.push(removal(source, *u, *end));
    }
    let text = cs(&wrap(&value));
    for &r in &c.reads {
        edits.push((r, r + c.var.len(), text.clone()));
    }
    edits
}

fn overlaps(a: &[Edit], b: &[Edit]) -> bool {
    a.iter().any(|x| b.iter().any(|y| x.0 < y.1.max(y.0 + 1) && y.0 < x.1.max(x.0 + 1)))
}

/// Drop the names a child no longer uses from their declarations.
fn declaration_edits(source: &[char], clean: &[char], decls: &[((usize, usize), Vec<String>)]) -> Vec<Edit> {
    let mut grouped: Vec<((usize, usize), Vec<String>)> = vec![];
    for (d, names) in decls {
        match grouped.iter_mut().find(|g| g.0 == *d) {
            Some(g) => g.1.extend(names.iter().cloned()),
            None => grouped.push((*d, names.clone())),
        }
    }
    let mut out = vec![];
    for ((a, b), gone) in grouped {
        let text = s(&clean[a..b - 1]);
        let mut words = text.split(',');
        let first = words.next().unwrap_or("").trim().to_string();
        let mut parts: Vec<&str> = first.split_whitespace().collect();
        let Some(name0) = parts.pop() else { continue };
        let kind = parts.join(" ");
        let mut names = vec![name0.to_string()];
        names.extend(words.map(|w| w.trim().to_string()));
        let kept: Vec<String> = names.into_iter().filter(|n| !gone.contains(n)).collect();
        if kept.is_empty() {
            out.push(removal(source, a, b));
        } else {
            out.push((a, b, cs(&format!("{kind} {};", kept.join(", ")))));
        }
    }
    out
}

/// A statement that declares (its first word a type, or a name followed by a name or `*`).
fn declaration_statement(t: &[char]) -> bool {
    let ids = identifiers(t);
    let Some(first) = ids.first() else { return false };
    if keyword(first) && !matches!(first.as_str(), "struct" | "union" | "enum") {
        return false;
    }
    if matches!(
        first.as_str(),
        "struct" | "union" | "enum" | "const" | "volatile" | "static" | "register" | "unsigned" | "signed" | "int" | "char"
            | "short" | "long" | "float" | "double" | "s8" | "u8" | "s16" | "u16" | "s32" | "u32" | "s64" | "u64" | "f32"
            | "f64"
    ) {
        return true;
    }
    let a = next_index(t, 0, t.len());
    let mut i = a;
    while i < t.len() && word_char(t[i]) {
        i += 1;
    }
    let n = next_index(t, i, t.len());
    n < t.len() && (word_char(t[n]) || t[n] == '*')
}

/// The source with every block's leading `s32 v = value;` declarations split into `s32 v;` and `v = value;` after
/// the block's last declaration: an initialized declaration hid a pure local from this family (a 1064-instruction N64
/// HUD routine's `s32 d = a - b; s32 tens = d / 10;` in a nested block, whose target computes `a - b` twice). Only when it is the same program: every
/// initialized declaration of the run is a lone signed 32-bit scalar (so the values are still computed in their
/// order, now after the declarations, which compute nothing) and no initializer names a local the run declares at
/// or after its own declaration.
fn split_initialized(source: &[char], name: &[char]) -> Option<Text> {
    let part = view(source, name)?;
    let clean = &part.clean;
    let hi = part.end.min(clean.len());
    let mut edits: Vec<Edit> = vec![];
    for b in part.opening..hi {
        if clean[b] != '{' {
            continue;
        }
        // the block's leading declarations: (start, end after `;`)
        let mut run: Vec<(usize, usize)> = vec![];
        let mut i = b + 1;
        loop {
            let a = next_index(clean, i, hi);
            if a >= hi || clean[a] == '}' {
                break;
            }
            let mut depth = 0i64;
            let mut end = None;
            for (k, &c) in clean.iter().enumerate().take(hi).skip(a) {
                match c {
                    '(' | '[' => depth += 1,
                    ')' | ']' => depth -= 1,
                    ';' if depth == 0 => {
                        end = Some(k + 1);
                        break;
                    }
                    '{' | '}' => break,
                    _ => {}
                }
            }
            let Some(e) = end else { break };
            if !declaration_statement(&clean[a..e - 1]) {
                break;
            }
            run.push((a, e));
            i = e;
        }
        let names: Vec<Vec<String>> = run
            .iter()
            .map(|&(a, e)| {
                let t = s(&clean[a..e - 1]);
                let head = t.split('=').next().unwrap_or("").to_string();
                head.split(',').filter_map(|d| identifiers(&cs(d)).last().cloned()).collect()
            })
            .collect();
        let mut split: Vec<(usize, usize, String, String)> = vec![]; // start, end, name, value
        let mut ok = true;
        for (k, &(a, e)) in run.iter().enumerate() {
            let t = &clean[a..e - 1];
            let mut depth = 0i64;
            let mut eq = None;
            let mut comma = false;
            for (j, &c) in t.iter().enumerate() {
                match c {
                    '(' | '[' => depth += 1,
                    ')' | ']' => depth -= 1,
                    ',' if depth == 0 => comma = true,
                    '=' if depth == 0 && eq.is_none() => {
                        let prev = if j > 0 { t[j - 1] } else { ' ' };
                        let next = t.get(j + 1).copied().unwrap_or(' ');
                        if next != '=' && !"=!<>".contains(prev) {
                            eq = Some(j);
                        }
                    }
                    _ => {}
                }
            }
            let Some(q) = eq else { continue };
            let head: Vec<String> = s(&t[..q]).split_whitespace().map(str::to_string).collect();
            if comma || head.len() < 2 || !head.last().unwrap().chars().all(word_char) || !decl_type(&head[..head.len() - 1].join(" ")) {
                ok = false;
                break;
            }
            let value = s(&source[a + q + 1..e - 1]).trim().to_string();
            let later: Vec<&String> = names[k..].iter().flatten().collect();
            if value.is_empty() || identifiers(&cs(&value)).iter().any(|w| later.contains(&w)) {
                ok = false;
                break;
            }
            split.push((a, e, head.last().unwrap().clone(), value));
        }
        if !ok || split.is_empty() {
            continue;
        }
        let (first, last) = (run[0].0, run[run.len() - 1].1);
        let mut ls = first;
        while ls > 0 && (source[ls - 1] == ' ' || source[ls - 1] == '\t') {
            ls -= 1;
        }
        let indent = s(&source[ls..first]);
        let mut after = String::new();
        for (a, e, var, value) in &split {
            let kind = s(&clean[*a..*e]);
            let kind = kind.split('=').next().unwrap_or("").trim_end();
            edits.push((*a, *e, cs(&format!("{kind};"))));
            after.push_str(&format!("\n{indent}{var} = {value};"));
        }
        edits.push((last, last, cs(&after)));
    }
    if edits.is_empty() {
        return None;
    }
    edits.sort_by_key(|e| (e.0, e.1));
    Some(edit(source, &edits))
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let mut out = core(source, name);
    if let Some(split) = split_initialized(source, name) {
        for kid in core(&split, name) {
            if out.len() < LIMIT && !out.iter().any(|o| o.1 == kid.1) {
                out.push(kid);
            }
        }
    }
    out
}

fn core(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let Some(closing) = clean[..part.end.min(clean.len())].iter().rposition(|&c| c == '}') else { return vec![] };
    if closing <= part.opening {
        return vec![];
    }
    let bodytext = &clean[part.opening + 1..closing];
    if identifiers(bodytext).iter().any(|w| matches!(w.as_str(), "volatile" | "asm" | "__asm__" | "__asm")) {
        return vec![];
    }
    let Some(body) = Body::new(clean, part.opening, closing) else { return vec![] };
    // candidate locals: declared in the body with a signed 32-bit scalar type
    let mut names: Vec<String> = vec![];
    for w in identifiers(bodytext) {
        if !names.contains(&w) && !keyword(&w) {
            names.push(w);
        }
    }
    let mut found: Vec<(Chain, (usize, usize))> = vec![];
    let mut whole: Vec<(String, usize)> = vec![]; // var -> number of chains
    for var in names {
        let Some((list, decl)) = chains(clean, &body, &var) else { continue };
        let total = list.len();
        for (c, ok) in list {
            if ok {
                found.push((c, decl));
            }
        }
        whole.push((var, total));
    }
    if found.is_empty() {
        return vec![];
    }
    let mut kids: Vec<Text> = vec![];
    let build = |picked: &[(usize, bool)]| -> Option<Text> {
        let mut edits: Vec<Edit> = vec![];
        let mut inlined: Vec<String> = vec![];
        let mut full_count: Vec<(String, usize)> = vec![];
        let mut used: Vec<usize> = vec![];
        for &(k, full) in picked {
            let (c, _) = &found[k];
            let mut text_names = identifiers(&clean[c.value.0..c.value.1]);
            for u in &c.updates {
                text_names.extend(identifiers(&clean[u.3 .0..u.3 .1]));
            }
            // a value that names another local written inline here would read a name no longer assigned
            if full && inlined.iter().any(|n| text_names.contains(n)) {
                continue;
            }
            if used.iter().any(|&o| {
                let (oc, _) = &found[o];
                let mut on = identifiers(&clean[oc.value.0..oc.value.1]);
                for u in &oc.updates {
                    on.extend(identifiers(&clean[u.3 .0..u.3 .1]));
                }
                on.contains(&c.var) && full
            }) {
                continue;
            }
            let e = chain_edits(source, c, full);
            if overlaps(&edits, &e) {
                continue;
            }
            edits.extend(e);
            used.push(k);
            if full {
                inlined.push(c.var.clone());
                match full_count.iter_mut().find(|x| x.0 == c.var) {
                    Some(x) => x.1 += 1,
                    None => full_count.push((c.var.clone(), 1)),
                }
            }
        }
        if edits.is_empty() {
            return None;
        }
        let mut decls = vec![];
        for (var, n) in &full_count {
            if whole.iter().any(|(w, total)| w == var && total == n) {
                let d = found.iter().find(|(c, _)| &c.var == var).unwrap().1;
                decls.push((d, vec![var.clone()]));
            }
        }
        let extra = declaration_edits(source, clean, &decls);
        if !overlaps(&edits, &extra) {
            edits.extend(extra);
        }
        let out = edit(source, &edits);
        (out.as_slice() != source).then_some(out)
    };
    let n = found.len();
    let stepped: Vec<usize> = (0..n).filter(|&k| !found[k].0.updates.is_empty()).collect();
    if n > 1 {
        let all: Vec<(usize, bool)> = (0..n).map(|k| (k, true)).collect();
        kids.extend(build(&all));
        if !stepped.is_empty() {
            let mixed: Vec<(usize, bool)> = (0..n).map(|k| (k, found[k].0.updates.is_empty())).collect();
            kids.extend(build(&mixed));
        }
    }
    for k in 0..n {
        kids.extend(build(&[(k, true)]));
        if !found[k].0.updates.is_empty() {
            kids.extend(build(&[(k, false)]));
        }
    }
    let mut seen: Vec<Text> = vec![];
    kids.into_iter()
        .filter(|t| !seen.contains(t) && {
            seen.push(t.clone());
            true
        })
        .take(LIMIT)
        .map(|t| (cs(FAMILY), t))
        .collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "pure_value_chain_inline.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kids(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| s(&t)).collect()
    }

    const SRC: &str = "void f(Rec *p, s32 k, s32 lim) {
    s32 dx, dz;
    s32 dist;
    s32 r;
    s32 v0;

    r = k * 5;
    r = r / 16;
    lim = r * r;
    if (p->on != 0) {
        dx = p->x - D_80001000->x;
        dist = (dx / 512) * (dx / 512);
        dz = p->z - D_80001000->z;
        dist += (dz / 512) * (dz / 512);
        r = p->radius;
        r = r / 16;
        if (dist - r * r < lim) {
            v0 = (dx * D_80001000->m[0] + dz * D_80001000->m[2]) / 0x20000;
            p->out = v0;
            g(p);
        }
    }
}
";

    #[test]
    fn writes_every_value_inline_at_once_first() {
        let k = kids(SRC);
        let first = &k[0];
        assert!(first.contains("    lim = ((k * 5) / 16) * ((k * 5) / 16);\n"), "{first}");
        assert!(first.contains("        dist = ((p->x - D_80001000->x) / 512) * ((p->x - D_80001000->x) / 512);\n"), "{first}");
        assert!(first.contains("        dist += ((p->z - D_80001000->z) / 512) * ((p->z - D_80001000->z) / 512);\n"), "{first}");
        assert!(first.contains("        if (dist - (p->radius / 16) * (p->radius / 16) < lim) {\n"), "{first}");
        assert!(first.contains("((p->x - D_80001000->x) * D_80001000->m[0] + (p->z - D_80001000->z) * D_80001000->m[2]) / 0x20000"), "{first}");
        assert!(!first.contains("s32 dx"), "{first}");
        assert!(!first.contains("    s32 r;\n"), "{first}");
        assert!(!first.contains("r = r / 16;"), "{first}");
    }

    #[test]
    fn offers_the_steps_folded_into_the_reads_alone() {
        let k = kids(SRC);
        assert!(k.iter().any(|t| t.contains("        r = p->radius;\n        if (dist - (r / 16) * (r / 16) < lim) {\n")), "{k:#?}");
        assert!(k.iter().any(|t| t.contains("    s32 dz;\n") && t.contains("dist = ((p->x - D_80001000->x) / 512)") && t.contains("dz = p->z")), "{k:#?}");
    }

    #[test]
    fn declines_a_store_or_call_between() {
        let store = "void f(Rec *p) {\n    s32 dx;\n\n    dx = p->x - q;\n    p->x = 0;\n    g(dx);\n}\n";
        assert!(kids(store).is_empty(), "{:#?}", kids(store));
        let call = "void f(Rec *p) {\n    s32 dx;\n\n    dx = p->x - q;\n    h();\n    p->y = dx;\n}\n";
        assert!(kids(call).is_empty());
        let reassigned = "void f(Rec *p, s32 q) {\n    s32 dx;\n\n    dx = p->x - q;\n    q = 3;\n    p->y = dx;\n}\n";
        assert!(kids(reassigned).is_empty());
    }

    #[test]
    fn declines_conditional_assignments_loops_and_narrow_locals() {
        let cond = "void f(Rec *p, s32 c) {\n    s32 dx;\n\n    dx = 0;\n    if (c) dx = p->x - 1;\n    p->y = dx;\n}\n";
        assert!(kids(cond).iter().all(|t| !t.contains("p->y = (p->x - 1)")), "{:#?}", kids(cond));
        let looped = "void f(Rec *p, s32 n) {\n    s32 r;\n    s32 i;\n\n    r = p->x;\n    for (i = 0; i < n; i++) {\n        p->y = r;\n        r = p->z;\n    }\n}\n";
        assert!(kids(looped).iter().all(|t| !t.contains("p->y = p->x;")), "{:#?}", kids(looped));
        let carried = "void f(Rec *p, s32 n) {\n    s32 r;\n    s32 i;\n\n    r = p->x;\n    for (i = 0; i < n; i++) {\n        p->y += r;\n    }\n}\n";
        assert!(kids(carried).is_empty(), "{:#?}", kids(carried));
        let narrow = "void f(Rec *p) {\n    s16 dx;\n\n    dx = p->x - 1;\n    p->y = dx * dx;\n}\n";
        assert!(kids(narrow).is_empty());
        let address = "void f(Rec *p) {\n    s32 dx;\n\n    dx = p->x - 1;\n    g(&dx);\n}\n";
        assert!(kids(address).is_empty());
    }
    #[test]
    fn splits_initialized_declarations_in_a_nested_block_first() {
        let src = "void f(s32 k) {\n    if (k == 4) {\n        s32 d = X - Y;\n        s32 tens = d / 10;\n        Z = tens + ((d - tens * 10) << 8);\n    }\n}\n";
        let k = kids(src);
        assert!(
            k.iter().any(|t| t.contains("        s32 tens;\n        tens = (X - Y) / 10;\n        Z = tens + (((X - Y) - tens * 10) << 8);\n")),
            "{k:#?}"
        );
    }

    #[test]
    fn leaves_initializers_it_cannot_reorder() {
        // a pointer initializer in the same run, a later local named by an initializer, a list
        let pointer = "void f(s32 k) {\n    {\n        s32 d = X - Y;\n        u8 *p = g();\n        Z = d;\n    }\n}\n";
        assert!(kids(pointer).is_empty(), "{:#?}", kids(pointer));
        let later = "void f(s32 k) {\n    s32 e;\n    {\n        s32 d = e;\n        s32 e = 3;\n        Z = d + e;\n    }\n}\n";
        assert!(kids(later).iter().all(|t| !t.contains("Z = e + e")), "{:#?}", kids(later));
        let list = "void f(s32 k) {\n    s32 d = X - Y, e = 2;\n    Z = d + e;\n}\n";
        assert!(kids(list).is_empty(), "{:#?}", kids(list));
    }
    #[test]
    fn leaves_a_value_a_goto_back_reads_above_its_assignment() {
        let src = "void f(s32 n) {\n    s32 a;\n    s32 t;\n\n    a = n;\nloop:\n    t = a - 1;\n    a = t;\n    g(a);\n    if (t > 0) {\n        goto loop;\n    }\n}\n";
        let out = variants(&super::super::cs(src), &super::super::cs("f"));
        assert!(out.iter().all(|(_, c)| c.iter().collect::<String>().contains("a = t;")), "{out:?}");
    }

}
