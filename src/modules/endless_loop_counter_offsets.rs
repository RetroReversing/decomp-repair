//! endless_loop_counter_offsets: byte offsets stepped beside the counter of an endless loop, written as the counter
//! times the stride, composed with the loop forms that only pay together with it.
//!
//! ```text
//! i = 0;                                   i = 0;
//! off = 0x4C;                              while (1) {
//! for (;;) {                                   if (!(i < 4)) {
//!     j = 0;                                       break;
//!     if (i < 4) {                             }
//!         use(base + off + j);        ->       j = 0;
//!         off += 4;                            use(base + 0x4C + i * 4 + j);
//!         i += 1;                              i += 1;
//!         continue;                        }
//!     }
//!     break;
//! }
//! ```
//!
//! m2c and the clean rewrite spell a counted loop whose test stands at its head as `for (;;) { if (C) { ..; continue; }
//! break; }`, with each strength-reduced address as a local of its own stepped at the tail. The source indexed by the
//! counter. `counter_companion_repairs` writes that for `do { } while` loops only, and gives nothing here.
//!
//! The offsets alone scored worse on both cases (SN GCC 2.8.1 `-O2`): they pay with the other spellings the same draft
//! carries, which are each worse alone too, so the children come composed, each step optional:
//! - a local that only copies another (`key = i;`, `p = &gTable;`, `t = off;`) and is read in the loop, read as what it copies;
//! - the offsets (this module's own step), then a pointer set from one and stepped in an inner loop
//!   (`counter_companion_repairs`, on the result);
//! - a guarded do-while in the loop, `j = 0; .. if (n != 0) { do { ..; j += 1; } while (j < n); }`, as
//!   `for (j = 0; j < n; j++)`;
//! - the loop with its test at the head and no `continue` (what `rules/endless_if_continue_break_head_test.json` writes).
//!
//! Cases: a 144-instruction save-stream serialiser, 25 -> 0 with copies, offsets, the inner pointer and the head test
//! (the offsets alone 95); a two-level record walk, 145 -> 0 with copies, offsets and the `for` (the offsets alone 848).
//!
//! A JSON rule cannot say it: the starts stand before the loop (some inside `do { } while (0)` fences), every use in
//! the body is rewritten by its context, and the steps must compose in one child, where a rule's sites cannot take text
//! another site took. Proposals; the byte judge decides.
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::Edit;
use super::{cs, RustRepairMeta};
use std::collections::BTreeSet;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY, COMPOSED],
    needs: &["source", "name"],
    order: 96,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "endless_loop_counter_offsets";
const COMPOSED: &str = "endless_loop_counter_offsets_composed";
/// The endless loops of one function that are tried, each with children of its own.
const LOOPS: usize = 4;
const MAX_SOURCE: usize = 120_000;
const WORD_TYPES: [&str; 6] = ["s32", "u32", "int", "unsigned int", "long", "unsigned long"];
const JUMPS: [&str; 11] = ["goto", "else", "for", "while", "do", "switch", "case", "default", "return", "break", "continue"];

type Text = Vec<char>;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn skip(t: &[char], mut i: usize) -> usize {
    while i < t.len() && t[i].is_whitespace() {
        i += 1;
    }
    i
}

/// The last character before `i` that is no blank.
fn before(t: &[char], i: usize) -> Option<usize> {
    (0..i.min(t.len())).rev().find(|&k| !t[k].is_whitespace())
}

fn word_at(t: &[char], i: usize, w: &str) -> bool {
    let w: Vec<char> = w.chars().collect();
    i + w.len() <= t.len() && t[i..i + w.len()] == w[..] && (i == 0 || !word(t[i - 1])) && (i + w.len() == t.len() || !word(t[i + w.len()]))
}

/// The word that ends just before `i` (blanks skipped), as its start.
fn word_before(t: &[char], i: usize) -> Option<(usize, usize)> {
    let end = before(t, i)? + 1;
    if !word(t[end - 1]) {
        return None;
    }
    let mut a = end;
    while a > 0 && word(t[a - 1]) {
        a -= 1;
    }
    Some((a, end))
}

/// Just past the bracket that closes the one at `open`.
fn closing(t: &[char], open: usize, limit: usize) -> Option<usize> {
    let (l, r) = (t[open], match t[open] { '(' => ')', '{' => '}', _ => return None });
    let mut depth = 0usize;
    for (i, &c) in t.iter().enumerate().take(limit.min(t.len())).skip(open) {
        if c == l {
            depth += 1;
        } else if c == r {
            depth -= 1;
            if depth == 0 {
                return Some(i + 1);
            }
        }
    }
    None
}

/// The `{` of the block that holds `at`, within `[lo, ..)`.
fn block_of(t: &[char], at: usize, lo: usize) -> Option<usize> {
    let mut depth = 0usize;
    for i in (lo..at).rev() {
        match t[i] {
            '}' => depth += 1,
            '{' if depth == 0 => return Some(i),
            '{' => depth -= 1,
            _ => {}
        }
    }
    None
}

/// The statements of `[a, b)` at its own level, each without the blanks around it.
fn statements(t: &[char], a: usize, b: usize) -> Option<Vec<(usize, usize)>> {
    let mut out = vec![];
    let mut i = skip(t, a);
    while i < b {
        let start = i;
        let (mut round, mut curly) = (0i32, 0i32);
        let mut end = None;
        while i < b {
            match t[i] {
                '(' => round += 1,
                ')' => round -= 1,
                '{' => curly += 1,
                '}' => {
                    curly -= 1;
                    if curly == 0 && round == 0 {
                        let next = skip(t, i + 1);
                        if !(word_at(t, next, "else") || word_at(t, start, "do")) {
                            end = Some(i + 1);
                        }
                    }
                }
                ';' if round == 0 && curly == 0 => end = Some(i + 1),
                _ => {}
            }
            if round < 0 || curly < 0 {
                return None;
            }
            i += 1;
            if end.is_some() {
                break;
            }
        }
        out.push((start, end?));
        i = skip(t, i);
    }
    Some(out)
}

/// A non-negative integer literal.
fn literal(t: &[char]) -> Option<i128> {
    let s = st(t);
    let s = s.trim().trim_end_matches(['u', 'U']);
    if let Some(h) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        return i128::from_str_radix(h, 16).ok();
    }
    if s.is_empty() || !s.chars().all(|c| c.is_ascii_digit()) || (s.len() > 1 && s.starts_with('0')) {
        return None;
    }
    s.parse().ok()
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Decl,
    /// `x = ..;`
    Set,
    /// Any other write, or its address taken.
    Changed,
    Read,
}

/// Every whole-word mention of `name` in `[a, b)` that is no member.
fn mentions(t: &[char], name: &[char], a: usize, b: usize) -> Vec<usize> {
    let mut out = vec![];
    if name.is_empty() {
        return out;
    }
    let mut i = a;
    while i + name.len() <= b.min(t.len()) {
        if t[i..i + name.len()] == *name && (i == 0 || !word(t[i - 1])) && (i + name.len() >= t.len() || !word(t[i + name.len()])) {
            let member = before(t, i).is_some_and(|p| t[p] == '.' || (t[p] == '>' && p > 0 && t[p - 1] == '-'));
            if !member {
                out.push(i);
            }
            i += name.len();
        } else {
            i += 1;
        }
    }
    out
}

fn kind(t: &[char], at: usize, len: usize) -> Kind {
    let next = skip(t, at + len);
    let c = |k: usize| t.get(next + k).copied().unwrap_or(' ');
    if (c(0) == '+' && c(1) == '+') || (c(0) == '-' && c(1) == '-') {
        return Kind::Changed;
    }
    let prev = before(t, at);
    if let Some(p) = prev {
        if p > 0 && ((t[p] == '+' && t[p - 1] == '+') || (t[p] == '-' && t[p - 1] == '-')) {
            return Kind::Changed;
        }
        if t[p] == '&' && !(p > 0 && t[p - 1] == '&') {
            let unary = before(t, p).map_or(true, |q| !(word(t[q]) || t[q] == ')' || t[q] == ']'));
            if unary {
                return Kind::Changed;
            }
        }
    }
    // a declaration: only a type's words and stars from the statement's start to the name
    let start = (0..at).rev().find(|&k| matches!(t[k], ';' | '{' | '}')).map_or(0, |k| k + 1);
    let lead = &t[start..at];
    let first = skip(t, start);
    let typed = lead.iter().all(|&ch| word(ch) || ch == '*' || ch.is_whitespace())
        && lead.iter().any(|&ch| word(ch))
        && !["return", "else", "do", "case", "goto", "sizeof"].iter().any(|w| word_at(t, first, w));
    if typed {
        return if c(0) == '=' { Kind::Changed } else { Kind::Decl };
    }
    if c(0) == '=' && c(1) != '=' {
        return Kind::Set;
    }
    if (matches!(c(0), '+' | '-' | '*' | '/' | '%' | '|' | '&' | '^') && c(1) == '=') || ((c(0) == '<' || c(0) == '>') && c(1) == c(0) && c(2) == '=') {
        return Kind::Changed;
    }
    Kind::Read
}

/// The type a local is declared with in `[a, b)`, and its declaration when that is a line of its own.
fn declared(t: &[char], name: &[char], a: usize, b: usize) -> Option<(String, Option<(usize, usize)>)> {
    let at = mentions(t, name, a, b).into_iter().find(|&m| kind(t, m, name.len()) == Kind::Decl)?;
    let start = (0..at).rev().find(|&k| matches!(t[k], ';' | '{' | '}')).map_or(0, |k| k + 1);
    let kind_text = st(&t[start..at]).split_whitespace().collect::<Vec<_>>().join(" ");
    let semi = skip(t, at + name.len());
    let line = (t.get(semi) == Some(&';')).then(|| whole_line(t, skip(t, start), semi + 1));
    Some((kind_text, line))
}

/// `[a, b)` widened to its line, when nothing else stands on it.
fn whole_line(t: &[char], a: usize, b: usize) -> (usize, usize) {
    let mut lo = a;
    while lo > 0 && (t[lo - 1] == ' ' || t[lo - 1] == '\t') {
        lo -= 1;
    }
    let mut hi = b;
    while hi < t.len() && (t[hi] == ' ' || t[hi] == '\t') {
        hi += 1;
    }
    if (lo == 0 || t[lo - 1] == '\n') && hi < t.len() && t[hi] == '\n' {
        (lo, hi + 1)
    } else {
        (a, b)
    }
}

/// Nothing but straight-line code between `a` and `b`: assignments, `if (..) {` openings and `do { } while (0)` fences.
fn straight(t: &[char], a: usize, b: usize) -> bool {
    let mut tokens: Vec<String> = vec![];
    let mut i = a;
    while i < b {
        if t[i].is_whitespace() {
            i += 1;
        } else if word(t[i]) {
            let s = i;
            while i < b && word(t[i]) {
                i += 1;
            }
            tokens.push(st(&t[s..i]));
        } else {
            tokens.push(t[i].to_string());
            i += 1;
        }
    }
    let fence = ["}", "while", "(", "0", ")", ";"];
    let mut rest: Vec<&str> = vec![];
    let mut k = 0;
    while k < tokens.len() {
        if tokens[k..].iter().map(String::as_str).take(fence.len()).eq(fence) {
            k += fence.len();
        } else if tokens[k] == "do" && tokens.get(k + 1).map(String::as_str) == Some("{") {
            k += 2;
        } else {
            rest.push(&tokens[k]);
            k += 1;
        }
    }
    !rest.iter().any(|w| JUMPS.contains(w) || matches!(*w, "}" | ":" | "?"))
}

/// The statement `name = LITERAL;` that gives `name` its value on every way into `at`: (statement, literal).
fn start_of(t: &[char], name: &[char], lo: usize, at: usize) -> Option<((usize, usize), (usize, usize))> {
    let m = *mentions(t, name, lo, at).last()?;
    if kind(t, m, name.len()) != Kind::Set {
        return None;
    }
    let eq = skip(t, m + name.len());
    let semi = (eq..at).find(|&k| t[k] == ';')?;
    let value = (skip(t, eq + 1), semi);
    literal(&t[value.0..value.1])?;
    let lead = before(t, m).map_or(lo, |p| p + 1);
    if !matches!(t.get(lead.wrapping_sub(1)), Some(';' | '{' | '}')) || !straight(t, semi + 1, at) {
        return None;
    }
    Some(((m, semi + 1), value))
}

/// After `from`, `name` is set before it is read, or never named.
fn dead_after(t: &[char], name: &[char], from: usize, end: usize) -> bool {
    mentions(t, name, from, end).into_iter().map(|m| kind(t, m, name.len())).find(|k| *k != Kind::Decl).map_or(true, |k| k == Kind::Set)
}

/// `i += 1;`, `i++;`, `++i;` or `i = i + 1;` (stride `1`), `x += K;` or `x = x + K;`: (name, stride).
fn step(t: &[char], a: usize, b: usize) -> Option<(Text, Text)> {
    let s = st(&t[a..b]);
    let s = s.trim().strip_suffix(';')?.trim();
    let ident = |w: &str| !w.is_empty() && w.chars().all(word) && !w.starts_with(|c: char| c.is_ascii_digit());
    let one = || cs("1");
    if let Some(n) = s.strip_suffix("++").or_else(|| s.strip_prefix("++")) {
        return ident(n.trim()).then(|| (cs(n.trim()), one()));
    }
    if let Some((n, k)) = s.split_once("+=") {
        let (n, k) = (n.trim(), k.trim());
        return (ident(n) && literal(&cs(k)).is_some_and(|v| v > 0)).then(|| (cs(n), cs(k)));
    }
    let (n, rest) = s.split_once('=')?;
    let (again, k) = rest.split_once('+')?;
    let (n, k) = (n.trim(), k.trim());
    (ident(n) && again.trim() == n && literal(&cs(k)).is_some_and(|v| v > 0)).then(|| (cs(n), cs(k)))
}

struct Loop {
    /// The `for` and just past the loop's `}`.
    span: (usize, usize),
    open: usize,
    resets: Vec<(usize, usize)>,
    test: usize,
    cond: (usize, usize),
    /// The `{` and `}` of the `if`.
    arm: (usize, usize),
    body: Vec<(usize, usize)>,
}

/// The `for (;;) {` loops of `[a, b)`, in order: the `for` and its `{`.
fn endless(t: &[char], a: usize, b: usize) -> Vec<(usize, usize)> {
    let mut out = vec![];
    for i in a..b {
        if !word_at(t, i, "for") {
            continue;
        }
        let mut k = skip(t, i + 3);
        let mut fits = true;
        for want in ['(', ';', ';', ')', '{'] {
            if t.get(k) != Some(&want) {
                fits = false;
                break;
            }
            if want != '{' {
                k = skip(t, k + 1);
            }
        }
        if fits {
            out.push((i, k));
        }
    }
    out
}

/// `for (;;) { RESETS if (C) { BODY continue; } break; }`
fn parse(t: &[char], at: usize, open: usize, end: usize) -> Option<Loop> {
    let close = closing(t, open, end)?;
    let all = statements(t, open + 1, close - 1)?;
    if all.len() < 2 {
        return None;
    }
    let (brk, test) = (all[all.len() - 1], all[all.len() - 2]);
    if st(&t[brk.0..brk.1]).split_whitespace().collect::<String>() != "break;" || !word_at(t, test.0, "if") {
        return None;
    }
    let round = skip(t, test.0 + 2);
    if t.get(round) != Some(&'(') {
        return None;
    }
    let cond_end = closing(t, round, test.1)?;
    let arm = skip(t, cond_end);
    if t.get(arm) != Some(&'{') || closing(t, arm, test.1 + 1)? != test.1 {
        return None;
    }
    let body = statements(t, arm + 1, test.1 - 1)?;
    let last = *body.last()?;
    if st(&t[last.0..last.1]).split_whitespace().collect::<String>() != "continue;" {
        return None;
    }
    Some(Loop { span: (at, close), open, resets: all[..all.len() - 2].to_vec(), test: test.0, cond: (round + 1, cond_end - 1), arm: (arm, test.1 - 1), body })
}

struct Function {
    clean: Text,
    lo: usize,
    hi: usize,
}

fn function(source: &[char], name: &[char]) -> Option<Function> {
    if source.len() > MAX_SOURCE {
        return None;
    }
    let part = view(source, name)?;
    Some(Function { lo: part.opening + 1, hi: part.end.saturating_sub(1), clean: part.clean })
}

fn nth(f: &Function, ordinal: usize) -> Option<Loop> {
    let &(at, open) = endless(&f.clean, f.lo, f.hi).get(ordinal)?;
    parse(&f.clean, at, open, f.hi)
}

/// `do { } while (0);` fences that an edit emptied, and the declarations of locals nothing names any more.
fn tidy(source: Text, name: &[char], gone: &[Text]) -> Text {
    let mut text = source;
    loop {
        let Some(f) = function(&text, name) else { return text };
        let t = &f.clean;
        let mut cut = None;
        for i in f.lo..f.hi {
            if !word_at(t, i, "do") {
                continue;
            }
            let mut k = skip(t, i + 2);
            let mut fits = true;
            for want in ["{", "}", "while", "(", "0", ")", ";"] {
                let w: Vec<char> = want.chars().collect();
                if k + w.len() > t.len() || t[k..k + w.len()] != w[..] {
                    fits = false;
                    break;
                }
                k += w.len();
                if want != ";" {
                    k = skip(t, k);
                }
            }
            if fits {
                cut = Some(whole_line(t, i, k));
                break;
            }
        }
        if cut.is_none() {
            for local in gone {
                let all = mentions(t, local, f.lo, f.hi);
                if !all.is_empty() && all.iter().all(|&m| kind(t, m, local.len()) == Kind::Decl) {
                    if let Some((_, Some(line))) = declared(t, local, f.lo, f.hi) {
                        cut = Some(line);
                        break;
                    }
                }
            }
        }
        match cut {
            Some((a, b)) => text = edit(&text, &[(a, b, vec![])]),
            None => return text,
        }
    }
}

/// The offsets of the loop as the counter times their stride.
fn offsets(source: &[char], name: &[char], ordinal: usize) -> Option<Text> {
    let f = function(source, name)?;
    let t = &f.clean;
    let lp = nth(&f, ordinal)?;
    let cond = &t[lp.cond.0..lp.cond.1];
    // the steps at the tail, before the `continue`
    let mut steps: Vec<((usize, usize), Text, Text)> = vec![];
    for &(a, b) in lp.body[..lp.body.len() - 1].iter().rev() {
        match step(t, a, b) {
            Some((n, k)) => steps.push(((a, b), n, k)),
            None => break,
        }
    }
    let written_once = |n: &[char]| {
        mentions(t, n, lp.span.0, lp.span.1).into_iter().filter(|&m| kind(t, m, n.len()) != Kind::Read).count() == 1
    };
    let word_local = |n: &[char]| declared(t, n, f.lo, f.hi).is_some_and(|(k, _)| WORD_TYPES.contains(&k.as_str()));
    let counters: Vec<&Text> =
        steps.iter().filter(|(_, n, k)| literal(k) == Some(1) && !mentions(cond, n, 0, cond.len()).is_empty()).map(|(_, n, _)| n).collect();
    if counters.len() != 1 {
        return None;
    }
    let counter = counters[0];
    if !written_once(counter) || !word_local(counter) {
        return None;
    }
    let (_, zero) = start_of(t, counter, f.lo, lp.span.0)?;
    if literal(&t[zero.0..zero.1]) != Some(0) {
        return None;
    }
    let mut edits: Vec<Edit> = vec![];
    let mut gone: Vec<Text> = vec![];
    for (at, n, k) in &steps {
        if n == counter || !written_once(n) || !word_local(n) || !dead_after(t, n, lp.span.1, f.hi) {
            continue;
        }
        let Some((set, value)) = start_of(t, n, f.lo, lp.span.0) else { continue };
        // nothing else of the function reads it: its other webs would lose their start
        if mentions(t, n, f.lo, set.0).into_iter().any(|m| kind(t, m, n.len()) != Kind::Decl) {
            continue;
        }
        let (start, stride) = (literal(&t[value.0..value.1])?, literal(k)?);
        let product = if stride == 1 { st(counter) } else { format!("{} * {}", st(counter), st(k)) };
        for m in mentions(t, n, lp.span.0, lp.span.1) {
            if m >= at.0 && m < at.1 {
                continue;
            }
            let (p, q) = (before(t, m), skip(t, m + n.len()));
            let plus = |i: usize| t.get(i) == Some(&'+') && !(i > 0 && t[i - 1] == '+') && t.get(i + 1) != Some(&'+') && t.get(i + 1) != Some(&'=');
            // `a + off + b` reads `a + S + i * K + b`
            let added = p.is_some_and(plus) && (t.get(q).is_some_and(|&c| matches!(c, ')' | ',' | ';' | ']')) || plus(q));
            let text = match (start, stride, added) {
                (0, 1, _) => product.clone(),
                (0, _, _) => format!("({product})"),
                (_, _, true) => format!("{} + {product}", st(&t[value.0..value.1])),
                _ => format!("({} + {product})", st(&t[value.0..value.1])),
            };
            edits.push((m, m + n.len(), cs(&text)));
        }
        let line = whole_line(t, at.0, at.1);
        edits.push((line.0, line.1, vec![]));
        let line = whole_line(t, set.0, set.1);
        edits.push((line.0, line.1, vec![]));
        gone.push(n.clone());
    }
    if gone.is_empty() {
        return None;
    }
    Some(tidy(edit(source, &edits), name, &gone))
}

/// Locals that only copy another local or a symbol's address and are read in the loop, read as what they copy.
fn copies(source: &[char], name: &[char], ordinal: usize) -> Option<Text> {
    let f = function(source, name)?;
    let t = &f.clean;
    let lp = nth(&f, ordinal)?;
    let mut names: BTreeSet<Text> = BTreeSet::new();
    let mut i = lp.span.0;
    while i < lp.span.1 {
        if word(t[i]) && (i == 0 || !word(t[i - 1])) {
            let s = i;
            while i < lp.span.1 && word(t[i]) {
                i += 1;
            }
            if !t[s].is_ascii_digit() {
                names.insert(t[s..i].to_vec());
            }
        } else {
            i += 1;
        }
    }
    let mut edits: Vec<Edit> = vec![];
    let mut gone: Vec<Text> = vec![];
    for local in &names {
        if declared(t, local, f.lo, f.hi).is_none() {
            continue;
        }
        for set in mentions(t, local, f.lo, f.hi) {
            if kind(t, set, local.len()) != Kind::Set || !before(t, set).is_some_and(|p| matches!(t[p], ';' | '{' | '}')) {
                continue;
            }
            let eq = skip(t, set + local.len());
            let Some(semi) = (eq..f.hi).find(|&k| t[k] == ';') else { continue };
            let value = st(&t[eq + 1..semi]);
            let value = value.trim();
            let (address, held) = match value.strip_prefix('&') {
                Some(rest) => (true, rest.trim()),
                None => (false, value),
            };
            if held.is_empty() || !held.chars().all(word) || held.starts_with(|c: char| c.is_ascii_digit()) || cs(held) == *local {
                continue;
            }
            let Some(block) = block_of(t, set, f.lo - 1) else { continue };
            let Some(end) = closing(t, block, f.hi + 1) else { continue };
            let reads = mentions(t, local, semi + 1, end - 1);
            let Some(&last) = reads.last() else { continue };
            if reads.iter().any(|&m| kind(t, m, local.len()) != Kind::Read) || !reads.iter().any(|&m| m >= lp.span.0 && m < lp.span.1) || !dead_after(t, local, end - 1, f.hi) {
                continue;
            }
            // no block around the copy reads it before setting it: a loop would read the last pass's copy
            let mut around = Some(block);
            let mut first_set = true;
            while let Some(b) = around {
                let Some(e) = closing(t, b, f.hi + 1) else { break };
                first_set &= dead_after(t, local, b + 1, e);
                around = if b >= f.lo { block_of(t, b, f.lo - 1) } else { None };
            }
            let held_text = cs(held);
            if !first_set || (!address && mentions(t, &held_text, semi + 1, last).into_iter().any(|m| kind(t, m, held_text.len()) != Kind::Read)) {
                continue;
            }
            for &m in &reads {
                let (p, q) = (before(t, m), skip(t, m + local.len()));
                let bare = !address || (p.is_some_and(|p| matches!(t[p], '(' | ',' | '=')) && t.get(q).is_some_and(|&c| matches!(c, ')' | ',' | ';')));
                edits.push((m, m + local.len(), cs(&if bare { value.to_string() } else { format!("({value})") })));
            }
            let line = whole_line(t, set, semi + 1);
            edits.push((line.0, line.1, vec![]));
            gone.push(local.clone());
        }
    }
    if gone.is_empty() {
        return None;
    }
    edits.sort();
    if edits.windows(2).any(|w| w[0].1 > w[1].0) {
        return None;
    }
    Some(tidy(edit(source, &edits), name, &gone))
}

/// `j = 0; .. if (n != 0) { do { BODY j += 1; } while (j < n); }` in the loop as `for (j = 0; j < n; j++) { BODY }`.
fn guarded_for(source: &[char], name: &[char], ordinal: usize) -> Option<Text> {
    let f = function(source, name)?;
    let t = &f.clean;
    let lp = nth(&f, ordinal)?;
    let mut edits: Vec<Edit> = vec![];
    let mut done = lp.span.0;
    for at in lp.span.0..lp.span.1 {
        if at < done || !word_at(t, at, "do") {
            continue;
        }
        let open = skip(t, at + 2);
        if t.get(open) != Some(&'{') {
            continue;
        }
        let Some(close) = closing(t, open, lp.span.1) else { continue };
        let test = skip(t, close);
        let round = skip(t, test + 5);
        if !word_at(t, test, "while") || t.get(round) != Some(&'(') {
            continue;
        }
        let Some(bound_end) = closing(t, round, lp.span.1) else { continue };
        let semi = skip(t, bound_end);
        let arm_close = skip(t, semi + 1);
        // the do-while is all of an `if` without an `else`
        let Some(arm) = before(t, at).filter(|&p| t[p] == '{') else { continue };
        let Some(guard_end) = before(t, arm).filter(|&p| t[p] == ')') else { continue };
        let mut depth = 0usize;
        let Some(guard) = (0..=guard_end).rev().find(|&k| {
            match t[k] {
                ')' => depth += 1,
                '(' => depth -= 1,
                _ => {}
            }
            depth == 0
        }) else {
            continue;
        };
        let Some((test_at, test_end)) = word_before(t, guard) else { continue };
        if t.get(semi) != Some(&';') || t.get(arm_close) != Some(&'}') || word_at(t, skip(t, arm_close + 1), "else") || st(&t[test_at..test_end]) != "if" {
            continue;
        }
        let asked = st(&t[guard + 1..guard_end]).split_whitespace().collect::<Vec<_>>().join(" ");
        if !(asked.ends_with("!= 0") || asked.ends_with("> 0") || asked.starts_with("0 <")) {
            continue;
        }
        let Some(body) = statements(t, open + 1, close - 1) else { continue };
        let Some(&(sa, sb)) = body.last() else { continue };
        let Some((counter, stride)) = step(t, sa, sb) else { continue };
        let bound = &t[round + 1..bound_end - 1];
        let inside = &t[open + 1..sa];
        let writes = mentions(t, &counter, at, semi).into_iter().filter(|&m| kind(t, m, counter.len()) != Kind::Read).count();
        if literal(&stride) != Some(1) || writes != 1 || mentions(bound, &counter, 0, bound.len()).is_empty() || !mentions(inside, &cs("continue"), 0, inside.len()).is_empty() {
            continue;
        }
        let Some((set, value)) = start_of(t, &counter, f.lo, test_at) else { continue };
        let lead: Text = {
            let mut a = test_at;
            while a > 0 && (t[a - 1] == ' ' || t[a - 1] == '\t') {
                a -= 1;
            }
            t[a..test_at].to_vec()
        };
        let body_end = whole_line(t, sa, sb).0;
        let mut text = cs(&format!("for ({c} = {}; {}; {c}++) {{", st(&t[value.0..value.1]), st(&source[round + 1..bound_end - 1]).trim(), c = st(&counter)));
        text.extend_from_slice(&source[open + 1..body_end]);
        if body_end == sa {
            text.push(' ');
        } else {
            text.extend_from_slice(&lead);
        }
        text.push('}');
        edits.push((test_at, arm_close + 1, text));
        let line = whole_line(t, set.0, set.1);
        edits.push((line.0, line.1, vec![]));
        done = arm_close + 1;
    }
    if edits.is_empty() {
        return None;
    }
    edits.sort();
    if edits.windows(2).any(|w| w[0].1 > w[1].0) {
        return None;
    }
    Some(edit(source, &edits))
}

/// The loop with its test at the head: `while (1) { if (!(C)) { break; } RESETS BODY }`.
fn head_test(source: &[char], name: &[char], ordinal: usize) -> Option<Text> {
    let f = function(source, name)?;
    let t = &f.clean;
    let lp = nth(&f, ordinal)?;
    let cond = &t[lp.cond.0..lp.cond.1];
    for &(a, b) in &lp.resets {
        let eq = (a..b).find(|&k| t[k] == '=')?;
        let target = st(&t[a..eq]);
        let target = cs(target.trim());
        if target.is_empty() || !target.iter().all(|&c| word(c)) || kind(t, a, target.len()) != Kind::Set {
            return None;
        }
        literal(&t[eq + 1..b - 1])?;
        if !mentions(cond, &target, 0, cond.len()).is_empty() || !dead_after(t, &target, lp.span.1, f.hi) {
            return None;
        }
    }
    let &(ca, cb) = lp.body.last()?;
    let inside = &t[lp.arm.0 + 1..ca];
    let jumps = ["continue", "break", "goto", "case", "default"];
    if jumps.iter().any(|w| !mentions(inside, &cs(w), 0, inside.len()).is_empty()) {
        return None;
    }
    // every part on lines of its own, so the pieces can be moved whole
    let line_start = |at: usize| {
        let mut a = at;
        while a > 0 && (t[a - 1] == ' ' || t[a - 1] == '\t') {
            a -= 1;
        }
        (a == 0 || t[a - 1] == '\n').then_some(a)
    };
    let after_brace = |open: usize| {
        let mut k = open + 1;
        while k < t.len() && (t[k] == ' ' || t[k] == '\t') {
            k += 1;
        }
        (t.get(k) == Some(&'\n')).then_some(k + 1)
    };
    let (for_line, if_line, continue_line) = (line_start(lp.span.0)?, line_start(lp.test)?, line_start(ca)?);
    let (resets_from, body_from) = (after_brace(lp.open)?, after_brace(lp.arm.0)?);
    if resets_from > if_line || body_from > continue_line || skip(t, cb) != lp.arm.1 {
        return None;
    }
    let (lead, ind) = (st(&t[for_line..lp.span.0]), st(&t[if_line..lp.test]));
    let mut text = cs(&format!("while (1) {{\n{ind}if (!({})) {{\n{ind}    break;\n{ind}}}\n", st(&source[lp.cond.0..lp.cond.1])));
    text.extend_from_slice(&source[resets_from..if_line]);
    text.extend_from_slice(&source[body_from..continue_line]);
    text.extend(cs(&format!("{lead}}}")));
    Some(edit(source, &[(lp.span.0, lp.span.1, text)]))
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(f) = function(source, name) else { return vec![] };
    let count = endless(&f.clean, f.lo, f.hi).len().min(LOOPS);
    let mut out: Vec<(Text, Text)> = vec![];
    let mut push = |family: &str, text: Option<Text>| {
        if let Some(text) = text {
            if text != source && !out.iter().any(|(_, t)| *t == text) {
                out.push((cs(family), text));
            }
        }
    };
    for ordinal in 0..count {
        let Some(plain) = offsets(source, name, ordinal) else { continue };
        // a pointer set from an offset and stepped in an inner loop is the companion module's
        let inner = |text: Text| super::counter_companion_repairs::variants(&text, name).and_then(|k| k.into_iter().next()).map_or(text, |(_, t)| t);
        let whole = |with_copies: bool, with_for: bool, with_head: bool| -> Option<Text> {
            let mut text = if with_copies { copies(source, name, ordinal)? } else { source.to_vec() };
            text = inner(offsets(&text, name, ordinal)?);
            if with_for {
                text = guarded_for(&text, name, ordinal)?;
            }
            if with_head {
                text = head_test(&text, name, ordinal)?;
            }
            Some(text)
        };
        push(FAMILY, Some(plain));
        push(FAMILY, whole(false, false, false));
        for (c, g, h) in [(true, false, false), (true, true, false), (false, true, false), (true, false, true), (false, false, true), (true, true, true), (false, true, true)] {
            push(COMPOSED, whole(c, g, h));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "endless_loop_counter_offsets.variants" => {
            let get = |i: usize| text(a.get(i).copied().unwrap_or("\"\""));
            Some(list(&variants(&get(0), &get(1)), |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kids(source: &str) -> Vec<(String, String)> {
        variants(&cs(source), &cs("f")).into_iter().map(|(f, t)| (st(&f), st(&t))).collect()
    }

    const NEST: &str = "void f(void *base) {\n    void *ref;\n    s32 i;\n    s32 j;\n    s32 off;\n    s32 row;\n    void *p;\n\n    ref = &gStream;\n    i = 0;\n    do { off = 0x4C; } while (0);\n    row = 0x5C;\n    for (;;) {\n        j = 0;\n        if (i < 4) {\n            p = base + off;\n            do {\n                put(ref, base + row + j, 7);\n                put(ref, p, 9);\n                j += 1;\n                p += 2;\n            } while (j < 2);\n            off += 4;\n            row += 2;\n            i += 1;\n            continue;\n        }\n        break;\n    }\n}\n";

    #[test]
    fn offsets_with_literal_starts_become_counter_products() {
        let k = kids(NEST);
        assert_eq!(k[0].0, FAMILY);
        let plain = &k[0].1;
        assert!(plain.contains("put(ref, base + 0x5C + i * 2 + j, 7);") && plain.contains("p = base + 0x4C + i * 4;"), "{plain}");
        assert!(!plain.contains("off") && !plain.contains("row") && !plain.contains("while (0)"), "{plain}");
        assert!(plain.contains("            i += 1;\n            continue;\n"), "{plain}");
    }

    #[test]
    fn the_composed_child_reads_copies_and_tests_at_the_head() {
        let k = kids(NEST);
        let all = k.iter().find(|(f, t)| f == COMPOSED && t.contains("while (1)") && !t.contains("ref")).map(|(_, t)| t.clone());
        let all = all.unwrap_or_else(|| panic!("{k:?}"));
        assert!(all.contains("    while (1) {\n        if (!(i < 4)) {\n            break;\n        }\n        j = 0;\n"), "{all}");
        assert!(all.contains("put(&gStream, base + 0x5C + i * 2 + j, 7);"), "{all}");
        // the inner pointer is the companion module's step
        assert!(all.contains("(base + 0x4C + i * 4) + j * 2") && !all.contains("p += 2"), "{all}");
        assert!(all.contains("            i += 1;\n    }\n}\n") && !all.contains("continue"), "{all}");
    }

    const WALK: &str = "void f(Rec *rec, s32 pass) {\n    s32 i;\n    s32 j;\n    s32 key;\n    s32 off;\n    s32 at;\n    s32 held;\n    u16 *list;\n\n    i = 0;\n    off = 0;\n    at = 0;\n    for (;;) {\n        list = rec->list;\n        if (i < rec->count) {\n            held = read(off + rec->rows);\n            if (held < rec->limit) {\n                j = 0;\n                held = off;\n                if (count(at + rec->rows) != 0) {\n                    key = pass;\n                    do {\n                        mark(list[j], key == 0);\n                        j += 1;\n                    } while (j < count(held + rec->rows));\n                }\n            }\n            off += 0xC;\n            at += 2;\n            i += 1;\n            continue;\n        }\n        break;\n    }\n}\n";

    #[test]
    fn copies_offsets_and_the_guarded_do_while_compose() {
        let k = kids(WALK);
        assert!(k[0].1.contains("held = read((i * 0xC) + rec->rows);") && k[0].1.contains("held = (i * 0xC);"), "{}", k[0].1);
        let want = "                for (j = 0; j < count((i * 0xC) + rec->rows); j++) {\n                        mark(list[j], pass == 0);\n                }\n";
        let all = k.iter().find(|(f, t)| f == COMPOSED && t.contains(want)).unwrap_or_else(|| panic!("{k:?}"));
        assert!(!all.1.contains("key") && !all.1.contains("off") && !all.1.contains("held = (i") && all.1.contains("    s32 held;\n"), "{}", all.1);
        assert!(all.1.contains("            held = read((i * 0xC) + rec->rows);\n            if (held < rec->limit) {\n                for ("), "{}", all.1);
    }

    #[test]
    fn other_loops_are_left_alone() {
        // a do-while is counter_companion's
        assert!(kids("void f(void) {\n    s32 i;\n    s32 off;\n\n    i = 0;\n    off = 0;\n    do {\n        use(off);\n        off += 4;\n        i += 1;\n    } while (i < 4);\n}\n").is_empty());
        let lp = |head: &str, body: &str, tail: &str| format!("void f(void) {{\n    s32 i;\n    s32 off;\n\n{head}    for (;;) {{\n        if (i < 4) {{\n{body}            off += 4;\n            i += 1;\n            continue;\n        }}\n        break;\n    }}\n{tail}}}\n");
        assert_eq!(kids(&lp("    i = 0;\n    off = 0;\n", "            use(off);\n", "")).len(), 2);
        // the offset is read after the loop, starts at no literal, is written in the body, or the counter starts elsewhere
        assert!(kids(&lp("    i = 0;\n    off = 0;\n", "            use(off);\n", "    use(off);\n")).is_empty());
        assert!(kids(&lp("    i = 0;\n    off = first();\n", "            use(off);\n", "")).is_empty());
        assert!(kids(&lp("    i = 0;\n    off = 0;\n", "            off = use(off);\n", "")).is_empty());
        assert!(kids(&lp("    i = 1;\n    off = 0;\n", "            use(off);\n", "")).is_empty());
        assert!(kids(&lp("    off = 0;\n    i = 0;\n    if (a) {\n        i = 2;\n    }\n", "            use(off);\n", "")).is_empty());
        // its address is taken
        assert!(kids(&lp("    i = 0;\n    off = 0;\n", "            use(&off);\n", "")).is_empty());
    }
}
