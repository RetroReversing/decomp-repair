//! write_only_local_drop: a local the function only ever assigns (never reads), its declaration and every plain
//! `name = expr;` taken out. A search's scaffolding often leaves such a write-only local behind (`dlp = &gfxCursor;`
//! re-stated after each command of a display-list builder); the statements are dead, but they still steer GCC 2.7.2's
//! allocation (the address build gets its own pseudo whose preference spreads to the cursor's register), so a source
//! that keeps them allocates the cursor in another register than the target. Removed, the 552-instruction sprite
//! builder this was found on went from 150 to 70 under SN GCC 2.7.2 `-O1` (docs/learnings in decompdecomp).
//! Only a local whose every assignment is pure (no call, no `++`/`--`, no nested assignment) is dropped, so the
//! program's behaviour is unchanged.
//!
//! `local_drop_pair` takes two locals out at once, or writes a local that only names a value at each use: under IDO 5.3
//! the frame shrinks by eight bytes, so one local fewer scores the same or worse and two score 0.

use super::body_line_support::{body, delta, find_ident, has_ident, is_ident, plain_assignment, Body};
use super::pattern_repairs::{finditer, group, re, re_m, span};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "write_only_local_drop",
    families: &["write_only_local_drop", "local_drop_pair"],
    needs: &["source", "name"],
    order: 158,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "write_only_local_drop";
const LIMIT: usize = 6;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// The function's body (between its outermost braces) as a char range, or `None`.
fn function_range(source: &[char], name: &[char]) -> Option<(usize, usize)> {
    let n = st(name);
    let head = re(&format!(r"\b{}\s*\([^;{{}}]*\)\s*\{{", regex_escape(&n)));
    let m = finditer(&head, source, 0, source.len()).into_iter().next()?;
    let open = m[1].unwrap() - 1;
    let mut depth = 0i32;
    for (i, &c) in source.iter().enumerate().skip(open) {
        if c == '{' {
            depth += 1;
        } else if c == '}' {
            depth -= 1;
            if depth == 0 {
                return Some((open + 1, i));
            }
        }
    }
    None
}

fn regex_escape(s: &str) -> String {
    s.chars().map(|c| if c.is_alphanumeric() || c == '_' { c.to_string() } else { format!("\\{c}") }).collect()
}

/// A right-hand side with no side effect: no call, no increment, no nested assignment.
fn pure(expr: &str) -> bool {
    if expr.contains("++") || expr.contains("--") {
        return false;
    }
    let cleaned = expr.replace("==", "").replace("!=", "").replace("<=", "").replace(">=", "");
    if cleaned.contains('=') {
        return false;
    }
    // A call: a name or `)` followed by `(` that does not open a cast (casts are `(type)` before an operand).
    let call = re(r"[A-Za-z_]\w*\s*\(");
    let chars = cs(&cleaned);
    for m in finditer(&call, &chars, 0, chars.len()) {
        let word: String = st(&chars[m[0].unwrap()..m[1].unwrap()]).trim_end_matches('(').trim().to_string();
        if !matches!(word.as_str(), "sizeof") {
            return false;
        }
    }
    true
}

/// Line spans (start, end-including-newline) of the lines to remove for local `local`, or `None` when it is read.
fn removable(source: &[char], lo: usize, hi: usize, local: &str) -> Option<Vec<(usize, usize)>> {
    let word = re(&format!(r"\b{}\b", regex_escape(local)));
    let mut lines: Vec<(usize, usize)> = vec![];
    for m in finditer(&word, source, lo, hi) {
        let at = m[0].unwrap();
        let ls = source[..at].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
        let le = source[at..].iter().position(|&c| c == '\n').map_or(source.len(), |p| at + p + 1);
        let line = st(&source[ls..le]);
        let t = line.trim();
        let decl = re(&format!(r"^(?:[A-Za-z_]\w*\s+)+\**\s*{}\s*;$", regex_escape(local)));
        let assign = re(&format!(r"^{}\s*=\s*([^;]*);$", regex_escape(local)));
        let tc = cs(t);
        if !finditer(&decl, &tc, 0, tc.len()).is_empty() {
            // `void **dlp;` but not a statement such as `return dlp;`.
            if t.starts_with("return") {
                return None;
            }
        } else if let Some(a) = finditer(&assign, &tc, 0, tc.len()).into_iter().next() {
            if !pure(&st(group(&tc, &a, 1))) {
                return None;
            }
        } else {
            return None;
        }
        if lines.last() != Some(&(ls, le)) {
            lines.push((ls, le));
        }
    }
    if lines.len() < 2 {
        return None;
    }
    Some(lines)
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some((lo, hi)) = function_range(source, name) else { return vec![] };
    // Candidate locals: names declared on their own line at block scope, `TYPE [*]name;`.
    let decl = re_m(r"^[ \t]*(?:[A-Za-z_]\w*[ \t]+)+\**[ \t]*([A-Za-z_]\w*)[ \t]*;[ \t]*$");
    let mut found: Vec<(String, Vec<(usize, usize)>)> = vec![];
    for m in finditer(&decl, source, lo, hi) {
        let local = st(group(source, &m, 1));
        let (s, _) = span(&m, 0);
        let line = st(&source[s..m[1].unwrap()]);
        if line.trim_start().starts_with("return") || found.iter().any(|(n, _)| *n == local) {
            continue;
        }
        if let Some(lines) = removable(source, lo, hi, &local) {
            found.push((local, lines));
        }
    }
    let apply = |sets: &[&Vec<(usize, usize)>]| -> Vec<char> {
        let mut all: Vec<(usize, usize)> = sets.iter().flat_map(|v| v.iter().copied()).collect();
        all.sort();
        all.dedup();
        let mut out = source.to_vec();
        for (a, b) in all.into_iter().rev() {
            out.drain(a..b);
        }
        out
    };
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    if found.len() > 1 {
        out.push((cs(FAMILY), apply(&found.iter().map(|(_, l)| l).collect::<Vec<_>>())));
    }
    for (_, lines) in &found {
        out.push((cs(FAMILY), apply(&[lines])));
    }
    out.truncate(LIMIT);
    let seen: Vec<Vec<char>> = out.iter().map(|(_, t)| t.clone()).collect();
    out.extend(pairs(source, name, &found.iter().map(|(n, _)| n.clone()).collect::<Vec<_>>()).into_iter().filter(|t| !seen.contains(t)).map(|t| (cs(PAIR), t)));
    out
}

const PAIR: &str = "local_drop_pair";
const PAIRS: usize = 24;

/// A local to take out: one only written, or one that only names a value it can be read by (`p = agg.m;`,
/// `c = G->child;`, `h = (s16)i;`), written at each use instead.
#[derive(Clone)]
enum Edit {
    Drop(String),
    Inline(String),
}

/// Two locals gone at once, or one local written at its uses (and the statement before an `if` that only the `if`
/// needs moved into it). Under IDO a stack frame shrinks by eight bytes, so one local fewer often scores worse than
/// none and two score 0; a greedy search never takes the first step.
fn pairs(source: &[char], name: &[char], write_only: &[String]) -> Vec<Vec<char>> {
    let Some(b) = body(source, name) else { return vec![] };
    let mut edits: Vec<Edit> = vec![];
    for line in &b.lines[b.first..b.last] {
        let t = line.trim().trim_end_matches(';');
        let local = t.rsplit(|c: char| c == ' ' || c == '*').next().unwrap_or("");
        if is_ident(local) && declares(line, local) && !write_only.iter().any(|w| w == local) && inlined(source, name, local).is_some() {
            edits.push(Edit::Inline(local.to_string()));
        }
    }
    let inlines = edits.len();
    edits.extend(write_only.iter().map(|w| Edit::Drop(w.clone())));
    let apply = |text: &[char], edit: &Edit| match edit {
        Edit::Inline(local) => inlined(text, name, local),
        Edit::Drop(local) => {
            let open = text.iter().position(|&c| c == '{')?;
            let (lo, hi) = function_range(text, name).unwrap_or((open, text.len()));
            let lines = removable(text, lo, hi, local)?;
            let mut out = text.to_vec();
            for (a, z) in lines.into_iter().rev() {
                out.drain(a..z);
            }
            Some(out)
        }
    };
    let mut out: Vec<Vec<char>> = vec![];
    let push = |t: Vec<char>, out: &mut Vec<Vec<char>>| {
        if out.len() < PAIRS && !out.contains(&t) {
            out.push(t);
        }
    };
    // Pairs with at least one inline, then each inline alone, each with the statement it leaves sunk into its `if`.
    for i in 0..inlines {
        let Some(one) = apply(source, &edits[i]) else { continue };
        for edit in &edits[i + 1..] {
            if let Some(two) = apply(&one, edit) {
                push(two, &mut out);
            }
        }
        for (_, sunk) in super::statement_into_next_block::variants(&one, name).into_iter().filter(|(_, t)| sinks_at_head(&one, t)).take(3) {
            push(sunk, &mut out);
        }
        push(one, &mut out);
    }
    // Two write-only locals of three or more (all at once and each alone are the other family's).
    if write_only.len() > 2 {
        for i in inlines..edits.len() {
            let Some(one) = apply(source, &edits[i]) else { continue };
            for edit in &edits[i + 1..] {
                if let Some(two) = apply(&one, edit) {
                    push(two, &mut out);
                }
            }
        }
    }
    out
}

/// The move put the statement first in the block (the line after an `if`'s opening).
fn sinks_at_head(before: &[char], after: &[char]) -> bool {
    let (a, b) = (st(before), st(after));
    let (a, b): (Vec<&str>, Vec<&str>) = (a.lines().collect(), b.lines().collect());
    let Some(first) = (0..a.len().min(b.len())).find(|&i| a[i] != b[i]) else { return false };
    b.get(first).is_some_and(|l| l.trim().starts_with("if (")) && b.get(first + 1).is_some_and(|l| a.get(first).is_some_and(|m| l.trim() == m.trim()))
}

fn declares(line: &str, v: &str) -> bool {
    let t = line.trim();
    t.ends_with(';') && !t.contains('=') && !t.contains('(') && !t.starts_with("return") && !t.starts_with("goto") && t.split_whitespace().count() >= 2 && {
        let last = t.trim_end_matches(';').rsplit(|c: char| c == ' ' || c == '*').next().unwrap_or("");
        last == v
    }
}

/// Where `v` stands as a variable in `line`: not as a member's name (`p->child` is not the local `child`).
fn mentions(line: &str, v: &str) -> Vec<usize> {
    find_ident(line, v)
        .into_iter()
        .filter(|&at| {
            let before = line[..at].trim_end();
            !before.ends_with('.') && !before.ends_with("->")
        })
        .collect()
}

fn named_in(line: &str, v: &str) -> bool {
    !mentions(line, v).is_empty()
}

/// `E` of a line `v = E;`; `E` may name a member of the same name (`child = p->child;`).
fn assigned_value<'a>(line: &'a str, v: &str) -> Option<&'a str> {
    let value = line.trim().strip_prefix(v)?.trim_start().strip_prefix('=')?;
    (!value.starts_with('=') && value.ends_with(';') && value.matches(';').count() == 1).then(|| value.trim_end_matches(';').trim())
}

/// Whether `v` is read, and only read, at each place in `line`.
fn only_read(line: &str, v: &str) -> bool {
    mentions(line, v).into_iter().all(|at| {
        let before = line[..at].trim_end();
        let after = line[at + v.len()..].trim_start();
        let assigned = (after.starts_with('=') && !after.starts_with("=="))
            || ["++", "--", "+=", "-=", "*=", "/=", "|=", "&=", "^=", "<<=", ">>=", "%="].iter().any(|op| after.starts_with(op));
        // `&v`, not `a & v`: the address lets something else write it.
        let taken = before.strip_suffix('&').filter(|b| !b.ends_with('&')).is_some_and(|b| {
            let b = b.trim_end();
            b.ends_with("return") || !b.ends_with(|c: char| c.is_alphanumeric() || c == '_')
        });
        !assigned && !taken && !before.ends_with("++") && !before.ends_with("--")
    })
}

/// Identifiers of an expression that name values: not member names, not type names in casts.
fn values(expr: &str) -> Vec<String> {
    let ident = re(r"[A-Za-z_]\w*");
    let chars = cs(expr);
    let mut out = vec![];
    for m in finditer(&ident, &chars, 0, chars.len()) {
        let (a, z) = (m[0].unwrap(), m[1].unwrap());
        let before = st(&chars[..a]);
        let after = st(&chars[z..]);
        let before = before.trim_end();
        if a > 0 && chars[a - 1].is_alphanumeric() {
            continue; // the tail of a number such as 0x1F
        }
        if before.ends_with('.') || before.ends_with("->") {
            continue;
        }
        let cast = before.ends_with('(') && after.trim_start().trim_start_matches(['*', ' ']).starts_with(')');
        if !cast {
            out.push(st(&chars[a..z]));
        }
    }
    out
}

/// The line changes memory or one of `watched`: a call, or an assignment to anything but another local.
fn writes(line: &str, locals: &[String], watched: &[String]) -> bool {
    let t = line.trim();
    let call = re(r"[A-Za-z_]\w*\s*\(|\)\s*\(");
    let chars = cs(t);
    for m in finditer(&call, &chars, 0, chars.len()) {
        let word = st(&chars[m[0].unwrap()..m[1].unwrap()]).trim_end_matches('(').trim().to_string();
        if !matches!(word.as_str(), "if" | "switch" | "while" | "for" | "return" | "sizeof") {
            // `)(` is a call through a pointer, or a cast before a parenthesised operand.
            if word != ")" || t.contains("(*") {
                return true;
            }
        }
    }
    let bare = t.replace("==", "").replace("!=", "").replace("<=", "").replace(">=", "");
    if !bare.contains('=') && !bare.contains("++") && !bare.contains("--") {
        return false;
    }
    let target = bare.split('=').next().unwrap_or("").trim_end_matches(['+', '-', '*', '/', '|', '&', '^', '<', '>', '%']).trim();
    !(is_ident(target) && locals.iter().any(|l| l == target) && !watched.iter().any(|w| w == target))
}

/// The declared type of `value`, spaces removed: a local's, a parameter's, or a global's the file declares (one only a
/// header declares answers None).
fn declared_kind(b: &Body, source: &[char], name: &[char], value: &str) -> Option<String> {
    let squeeze = |t: &str| t.split_whitespace().collect::<String>();
    let kind_of = |line: &str| line.trim().strip_suffix(';').and_then(|l| l.strip_suffix(value)).map(squeeze);
    let text = st(source);
    let parameter = re(&format!(r"\b{}\s*\(([^;{{}}()]*)\)\s*\{{", st(name)));
    let chars = cs(&text);
    b.lines[b.first..b.last]
        .iter()
        .find(|l| declares(l, value) || l.trim().ends_with(&format!(" {value}[];")))
        .and_then(|l| kind_of(l))
        .or_else(|| {
            let m = finditer(&parameter, &chars, 0, chars.len()).into_iter().next()?;
            let list = st(group(&chars, &m, 1));
            list.split(',').map(str::trim).find(|p| p.ends_with(value)).and_then(|p| p.strip_suffix(value)).map(squeeze)
        })
        .or_else(|| {
            let external = re_m(&format!(r"^[ \t]*extern[ \t]+([^;\n()]*[ \t*])(?<=[ \t*]){value}[ \t]*;"));
            finditer(&external, &chars, 0, chars.len()).into_iter().next().map(|m| squeeze(&st(group(&chars, &m, 1))))
        })
}

/// Whether reading `value` where `local` was read converts nothing: a narrow, unsigned or float local holds its value
/// converted (`u8 h; h = x;`), so the value needs that very cast or that very type.
/// `reads`: the lines that read the local.
fn converts_nothing(b: &Body, source: &[char], name: &[char], declaration: &str, local: &str, value: &str, reads: &[usize]) -> bool {
    let squeeze = |t: &str| t.split_whitespace().collect::<String>();
    let kind_of = |line: &str, v: &str| line.trim().strip_suffix(';').and_then(|l| l.strip_suffix(v)).map(squeeze);
    let Some(kind) = kind_of(declaration, local) else { return false };
    // a cast to that type, or a load of it
    if squeeze(value).starts_with(&format!("({kind})")) || squeeze(value).starts_with(&format!("*({kind}*)")) {
        return true;
    }
    let pointer = kind.ends_with('*');
    // a pointer that is only handed on, cast or used as a field's base: its pointee type says nothing there
    let by_address = pointer
        && reads.iter().all(|&k| {
            mentions(&b.lines[k], local).into_iter().all(|at| {
                let before: String = b.lines[k][..at].trim_end().to_string();
                let after = b.lines[k][at + local.len()..].trim_start();
                before.ends_with("M2C_FIELD(") && after.starts_with(',')
                    || before.ends_with("*)")
                        && !after.starts_with(['[', '-', '.'])
                    || (before.ends_with('(') || before.ends_with(',')) && (after.starts_with(',') || after.starts_with(')'))
                        && !before.trim_end_matches('(').trim_end().ends_with("sizeof")
            })
        });
    // `s16 *p; v = *p;` into an `s16` local
    if let Some(through) = value.strip_prefix('*').map(str::trim).filter(|v| is_ident(v)) {
        if declared_kind(b, source, name, through).is_some_and(|k| k == format!("{kind}*")) {
            return true;
        }
    }
    // `float` arithmetic on `float`s stays `float`
    if kind == "f32" && !is_ident(value) {
        let chars = cs(value);
        let names = re(r"(?<![\w.>])[A-Za-z_]\w*|(?<![\w.])\d[\w.]*");
        let shape = re(r"\A[\w.\s()+\-*/]+\Z");
        if shape.search(&chars, 0).is_some()
            && !value.contains("->")
            && finditer(&names, &chars, 0, chars.len()).iter().all(|m| {
                let word = st(&chars[m[0].unwrap()..m[1].unwrap()]);
                if word.starts_with(|c: char| c.is_ascii_digit()) {
                    word.ends_with('f') && !word.starts_with("0x")
                } else {
                    word == "f32" || declared_kind(b, source, name, &word).is_some_and(|k| k == "f32")
                }
            })
        {
            return true;
        }
    }
    if is_ident(value) {
        // an array's own address
        let array = !finditer(&re(&format!(r"\b{value}\s*\[[0-9xXa-fA-F]*\]\s*;")), source, 0, source.len()).is_empty();
        let held = declared_kind(b, source, name, value);
        let word = |k: &str| k.ends_with('*') || matches!(k, "s32" | "u32" | "int" | "M2C_UNK");
        return array && pointer || held.map_or(pointer, |held| held == kind || by_address && word(&held));
    }
    pointer || matches!(kind.as_str(), "s32" | "int" | "M2C_UNK")
}

/// `local` written at each use instead, when it is set once and the value stays the same up to its last read.
fn inlined(source: &[char], name: &[char], local: &str) -> Option<Vec<char>> {
    let b = body(source, name)?;
    let range = b.first..b.last;
    let mut decl = None;
    let mut def = None;
    let mut uses = vec![];
    for k in range.clone() {
        let line = &b.lines[k];
        if !named_in(line, local) {
            continue;
        }
        if declares(line, local) && decl.is_none() {
            decl = Some(k);
        } else if assigned_value(line, local).is_some() && def.is_none() {
            def = Some(k);
        } else if def.is_some() && only_read(line, local) {
            uses.push(k);
        } else {
            return None;
        }
    }
    let (decl, def, last) = (decl?, def?, *uses.last()?);
    let value = assigned_value(&b.lines[def], local)?.to_string();
    if value.is_empty() || named_in(&value, local) || !pure(&value) || value.contains('"') {
        return None;
    }
    // the body of an unbraced `if` can't be taken out, and doesn't run on every path to the reads
    let above = b.lines[..def].iter().rev().map(|l| l.trim()).find(|l| !l.is_empty()).unwrap_or("{");
    if !above.ends_with([';', '{', '}', ':']) || !converts_nothing(&b, source, name, &b.lines[decl], local, &value, &uses) {
        return None;
    }
    // Every read is inside the block that sets it.
    let mut depth = 0;
    for k in def + 1..=last {
        depth += delta(&b.lines[k]);
        if depth < 0 || (b.lines[k].trim().starts_with('}') && depth - delta(&b.lines[k]) <= 0) {
            return None;
        }
    }
    let locals: Vec<String> = range
        .clone()
        .filter_map(|k| {
            // `s32 index = G->i;` declares `index` too.
            let t = b.lines[k].trim().trim_end_matches(';').split(" = ").next().unwrap_or("");
            let t = t.split('[').next().unwrap_or(t);
            let n = t.rsplit(|c: char| c == ' ' || c == '*').next().unwrap_or("");
            (is_ident(n) && declares(&format!("{t};"), n)).then(|| n.to_string())
        })
        .collect();
    let named = values(&value);
    // The address of a local array, or of an array member of a local, never changes.
    let pointer = b.lines[decl].contains('*');
    let fixed = pointer && {
        let member = value.split_once('.').filter(|(o, m)| is_ident(o) && is_ident(m));
        let array = |n: &str| {
            let at = re(&format!(r"\b{}\s*\[[0-9xXa-fA-F]*\]\s*;", n));
            !finditer(&at, source, 0, source.len()).is_empty()
        };
        match member {
            Some((object, field)) => locals.iter().any(|l| l == object) && array(field),
            None => is_ident(&value) && locals.iter().any(|l| *l == value) && array(&value),
        }
    };
    if !fixed {
        // a local whose address is taken is written through the pointer, like memory
        let body_text: String = b.lines[range.clone()].join("\n");
        let aliased = named.iter().any(|n| super::integer_repair_support::address_taken(&cs(&body_text), &cs(n)));
        // a loop between the value and a read, or a `goto`, runs writes that stand after the last read
        // (a `goto` elsewhere only comes back here through a label between the value and the read, or past it through `def`)
        let entry = re(r"\A\s*(?!(?:case|default)\b)[A-Za-z_]\w*\s*:(?!:)");
        let entered = b.lines[def + 1..=last].iter().any(|l| entry.search(&cs(l), 0).is_some());
        let looped = b.lines[def..=last].iter().any(|l| ["for", "while", "do"].iter().any(|w| has_ident(l, w)));
        let around = entered || looped;
        if around && named.iter().any(|n| (def + 1..b.last).any(|k| !only_read(&b.lines[k], n))) {
            return None;
        }
        let memory = aliased || value.contains("->") || value.contains('[') || value.contains('.') || value.starts_with('*') || value.contains("(*") || named.iter().any(|n| !locals.contains(n));
        // A value of locals and parameters alone only changes when one of them is assigned.
        if named.iter().any(|n| (def + 1..=last).any(|k| !only_read(&b.lines[k], n))) {
            return None;
        }
        if memory {
            if around {
                return None;
            }
            // Path by path: what one arm of an `if` writes does not reach its `else`.
            let mut dirty = false;
            let mut open: Vec<(bool, bool)> = vec![];
            for k in def + 1..=last {
                let line = &b.lines[k];
                let t = line.trim();
                if t.starts_with('}') {
                    let (entry, other) = open.pop()?;
                    if has_ident(t, "else") {
                        open.push((entry, other || dirty));
                        dirty = entry;
                    } else {
                        dirty = dirty || other;
                    }
                }
                let changes = writes(t.trim_start_matches('}'), &locals, &named);
                if uses.contains(&k) {
                    let call = re(r"\b(func_\w+|[a-z]\w*)\s*\(");
                    let chars = cs(t);
                    let calls: Vec<_> = finditer(&call, &chars, 0, chars.len()).into_iter().filter(|m| !matches!(st(&chars[m[0].unwrap()..m[1].unwrap()]).trim_end_matches('(').trim(), "if" | "else" | "switch" | "while" | "for" | "return" | "sizeof")).collect();
                    // A read beside a call may be read after it; a call's own argument is read before, unless another
                    // call on the line can run first.
                    if dirty || calls.len() > 1 || calls.first().is_some_and(|m| mentions(t, local).into_iter().any(|at| at < m[0].unwrap())) {
                        return None;
                    }
                }
                dirty = dirty || changes;
                if t.ends_with('{') {
                    if t.starts_with('}') {
                        // The arm's entry is already on the stack.
                    } else {
                        open.push((dirty, false));
                    }
                }
            }
        }
    }
    let plain = re(r"^[A-Za-z_]\w*(?:(?:\.|->)[A-Za-z_]\w*)*$");
    let chars = cs(&value);
    let text = if finditer(&plain, &chars, 0, chars.len()).is_empty() { format!("({value})") } else { value };
    let mut lines = b.lines.clone();
    for k in uses {
        for at in mentions(&lines[k], local).into_iter().rev() {
            lines[k].replace_range(at..at + local.len(), &text);
        }
    }
    lines.remove(def.max(decl));
    lines.remove(def.min(decl));
    Some(Body::join(&lines))
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "write_only_local_drop.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drops_a_local_that_is_only_assigned() {
        let src = cs("extern void *gfxCursor;\nvoid f(s32 a) {\n    void **dlp;\n    s32 x;\n    dlp = &gfxCursor;\n    x = a + 1;\n    g(x);\n    dlp = &gfxCursor;\n}\n");
        let res = only(&src);
        assert_eq!(res.len(), 1);
        let t: String = res[0].1.iter().collect();
        assert!(!t.contains("dlp"));
        assert!(t.contains("x = a + 1;"));
    }

    fn only(src: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
        variants(src, &cs("f")).into_iter().filter(|(f, _)| st(f) == FAMILY).collect()
    }

    fn pair(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).iter().filter(|(f, _)| st(f) == PAIR).map(|(_, t)| st(t)).collect()
    }

    #[test]
    fn drops_a_write_only_local_with_an_array_alias() {
        let res = pair("void f(void) {\n    s32 a;\n    s32 *p;\n    Blk d;\n    a = 4;\n    p = d.w;\n    d = G;\n    H = p[1];\n}\ntypedef struct { s32 w[9]; } Blk;\n");
        assert!(res.iter().any(|t| t.contains("H = d.w[1];") && !t.contains("a = 4") && !t.contains("s32 *p")), "{res:?}");
    }

    #[test]
    fn reads_a_pointer_again_only_while_nothing_can_change_it() {
        let res = pair("void f(void) {\n    S *c;\n    c = G->child;\n    if (c->t != 0) {\n        D = 1;\n    } else if (E >= 2) {\n        c->done |= 1;\n    }\n}\n");
        assert!(res.iter().any(|t| t.contains("G->child->done |= 1;")), "{res:?}");
        assert!(pair("void f(void) {\n    S *c;\n    c = G->child;\n    g();\n    c->done = 1;\n}\n").is_empty());
        assert!(pair("void f(void) {\n    S *c;\n    c = G;\n    H->x = 0;\n    c->done = 1;\n}\n").is_empty());
        assert!(pair("void f(s32 a) {\n    s32 c;\n    c = a + 1;\n    a = 2;\n    g(c);\n}\n").is_empty());
    }

    #[test]
    fn a_member_of_the_locals_name_is_not_the_local() {
        let res = pair("void f(void) {\n    S *child;\n    child = D->child;\n    if (child->t != 0) {\n        child->c = 1;\n    }\n}\n");
        assert!(res.iter().any(|t| t.contains("D->child->c = 1;")), "{res:?}");
    }

    #[test]
    fn sinks_what_an_inline_leaves_before_an_if() {
        let res = pair("void f(void) {\n    u8 *v;\n    u8 *w;\n    v = G;\n    w = v + 4;\n    if (*v != 0) {\n        *w = 0;\n    }\n}\n");
        assert!(res.iter().any(|t| t.contains("if (*G != 0) {\n        w = (G + 4);") || t.contains("if (*G != 0) {\n        w = G + 4;")), "{res:?}");
    }

    #[test]
    fn keeps_a_local_that_is_read_or_assigned_from_a_call() {
        let read = cs("void f(void) {\n    s32 x;\n    x = 1;\n    g(x);\n}\n");
        assert!(only(&read).is_empty());
        let call = cs("void f(void) {\n    s32 x;\n    x = g();\n    x = 2;\n}\n");
        assert!(only(&call).is_empty());
    }
}

#[cfg(test)]
mod audit_tests {
    use super::*;

    #[test]
    fn a_value_that_converts_moves_or_is_guarded_is_not_written_at_its_reads() {
        let inline = |src: &str, local: &str| inlined(&cs(src), &cs("f"), &cs(local).iter().collect::<String>()).is_some();
        let plain = "void f(s32 x) {\n    s32 v;\n    v = x + 1;\n    g(v);\n}\n";
        assert!(inline(plain, "v"));
        assert!(inline(&plain.replace("s32 v", "u8 v").replace("x + 1", "(u8) (x + 1)"), "v"));
        for kind in ["u8 v", "u32 v", "f32 v"] {
            assert!(!inline(&plain.replace("s32 v", kind), "v"), "{kind}");
        }
        assert!(!inline(&plain.replace("    v = x", "    if (x)\n        v = x"), "v"));
        let looped = "void f(s32 x) {\n    s32 i;\n    s32 v;\n    i = x;\n    v = i + 1;\n    while (i < 9) {\n        g(v);\n        i++;\n    }\n}\n";
        assert!(!inline(looped, "v"));
        // a `goto` loop before the value is set is no way round it; one into the middle is
        let jumped = "void f(s32 x) {\n    s32 i;\n    s32 v;\n    i = x;\nloop_1:\n    i++;\n    if (i < 9) {\n        goto loop_1;\n    }\n    v = i + 1;\n    g(v);\n}\n";
        assert!(inline(jumped, "v"));
        assert!(!inline(&jumped.replace("    g(v);\n", "loop_2:\n    g(v);\n    i++;\n    goto loop_2;\n"), "v"));
        let based = "void f(u8 *a) {\n    void *v;\n    u8 *p;\n    p = a + 4;\n    v = p;\n    g(M2C_FIELD(v, s32 *, 0), v);\n}\n";
        assert!(inline(based, "v"));
        assert!(!inline(&based.replace("g(M2C_FIELD(v, s32 *, 0), v)", "g(v + 1)"), "v"));
        assert!(!inline("void f(u8 *a) {\n    u8 v;\n    v = *a;\n    g(h(), v);\n}\n", "v"));
        let loaded = "void f(s16 *p) {\n    s16 v;\n    v = *p;\n    g(v);\n}\n";
        assert!(inline(loaded, "v"));
        assert!(!inline(&loaded.replace("s16 v", "u8 v"), "v"));
        let floats = "void f(f32 a) {\n    f32 v;\n    v = a * 2.0f;\n    g(v);\n}\n";
        assert!(inline(floats, "v"));
        assert!(!inline(&floats.replace("2.0f", "2.0"), "v"));
        let aliased = "void f(s32 x) {\n    s32 i;\n    s32 v;\n    s32 *q;\n    q = &i;\n    i = x;\n    v = i + 1;\n    *q = 5;\n    g(v, q);\n}\n";
        assert!(!inline(aliased, "v"));
    }
}
