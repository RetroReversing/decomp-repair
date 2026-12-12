//! Shared by the line-based families (`chain_local_absorb`, `offset_term_slide`, `member_rmw_steps`, `else_arm_web`,
//! `dead_load_guard`): a function body read as lines with their brace depth, the simple
//! statements on them (`x = e;`), whole-word mentions of a local, its declarations, a straight-line liveness test, and a
//! small reader of the source's `typedef struct`/`union` layouts (MIPS o32 sizes and alignment).
//!
//! Everything here is text on lines. A body with a comment, a loop, a `goto`, a label or a `switch` is not read at all
//! (`Body::new` answers `None`): without back edges and jumps, "the next mention of a name in the text" is the next
//! thing that can happen to it, which is what the liveness test relies on.
use super::integer_repair_support::view;
use super::cs;
use std::collections::HashMap;

pub fn is_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

pub fn is_ident(t: &str) -> bool {
    let mut chars = t.chars();
    matches!(chars.next(), Some(c) if c.is_ascii_alphabetic() || c == '_') && chars.all(is_word)
}

const KEYWORDS: &[&str] = &[
    "if", "else", "return", "goto", "break", "continue", "for", "while", "do", "switch", "case", "default", "sizeof",
    "struct", "union", "enum", "typedef", "extern", "static", "const", "volatile", "register", "void",
];

pub fn is_keyword(t: &str) -> bool {
    KEYWORDS.contains(&t)
}

/// The leading whitespace of `line`.
pub fn indent(line: &str) -> String {
    line.chars().take_while(|c| c.is_whitespace()).collect()
}

/// Byte offsets of whole-word occurrences of `name` in `text` that are not member names (after `.` or `->`).
pub fn mentions(text: &str, name: &str) -> Vec<usize> {
    let b = text.as_bytes();
    let n = name.len();
    let mut out = vec![];
    if n == 0 || text.len() < n {
        return out;
    }
    let mut i = 0;
    while i + n <= b.len() {
        if &b[i..i + n] == name.as_bytes()
            && (i == 0 || !is_word(b[i - 1] as char))
            && (i + n == b.len() || !is_word(b[i + n] as char))
        {
            let before = text[..i].trim_end();
            let member = before.ends_with('.') || before.ends_with("->");
            if !member {
                out.push(i);
            }
            i += n;
        } else {
            i += 1;
        }
    }
    out
}

pub fn mentions_any(text: &str, name: &str) -> bool {
    !mentions(text, name).is_empty()
}

/// The variable names an expression reads: identifiers that are not members, calls, keywords or numbers, in order of
/// first appearance.
pub fn names(e: &str) -> Vec<String> {
    let b: Vec<char> = e.chars().collect();
    let mut out: Vec<String> = vec![];
    let mut i = 0;
    while i < b.len() {
        if is_word(b[i]) && (i == 0 || !is_word(b[i - 1])) {
            let mut j = i;
            while j < b.len() && is_word(b[j]) {
                j += 1;
            }
            let w: String = b[i..j].iter().collect();
            let before: String = b[..i].iter().collect();
            let before = before.trim_end();
            let mut k = j;
            while k < b.len() && b[k].is_whitespace() {
                k += 1;
            }
            let call = b.get(k) == Some(&'(');
            let member = before.ends_with('.') || before.ends_with("->");
            if is_ident(&w) && !is_keyword(&w) && !call && !member && !out.contains(&w) {
                out.push(w);
            }
            i = j;
        } else {
            i += 1;
        }
    }
    out
}

/// Whether `line` may change `name` (an assignment, compound assignment, increment or its address taken).
pub fn writes(line: &str, name: &str) -> bool {
    let b: Vec<char> = line.chars().collect();
    for p in mentions(line, name) {
        let start = line[..p].chars().count();
        let end = start + name.chars().count();
        let mut k = end;
        while k < b.len() && b[k].is_whitespace() {
            k += 1;
        }
        let rest: String = b[k..].iter().take(3).collect();
        if (rest.starts_with('=') && !rest.starts_with("=="))
            || rest.starts_with("++")
            || rest.starts_with("--")
            || ["+=", "-=", "*=", "/=", "%=", "&=", "|=", "^="].iter().any(|op| rest.starts_with(op))
            || rest.starts_with("<<=")
            || rest.starts_with(">>=")
        {
            return true;
        }
        let mut q = start;
        while q > 0 && b[q - 1].is_whitespace() {
            q -= 1;
        }
        let before: String = b[q.saturating_sub(2)..q].iter().collect();
        if before.ends_with("++") || before.ends_with("--") || (before.ends_with('&') && !before.ends_with("&&")) {
            return true;
        }
    }
    false
}

/// `name = e;` (or `name = e` ending a line) with `e` not reading `name`: a set that reads nothing of the old value,
/// calls allowed.
pub fn fresh_set(line: &str, name: &str) -> bool {
    let t = line.trim();
    let Some(rest) = t.strip_prefix(name) else { return false };
    let rest = rest.trim_start();
    let Some(rhs) = rest.strip_prefix('=') else { return false };
    !rhs.starts_with('=') && t.ends_with(';') && !mentions_any(rhs, name) && !t.contains('{') && !t.contains('}')
}

/// A marker for a line a family took out; `finish` drops them. Keeping the line count fixed while a family edits lets
/// line numbers found before an edit stay right after it.
pub const GONE: &str = "\u{1}";

/// The source with the removed lines dropped.
pub fn finish(lines: &[String]) -> String {
    lines.iter().filter(|l| l.as_str() != GONE).cloned().collect::<Vec<_>>().join("\n")
}

/// Maximal runs `[a, e)` of body lines at one depth that hold statements and no braces (blank and removed lines are
/// passed over), with at least two statements.
pub fn regions(b: &Body) -> Vec<(usize, usize)> {
    let mut out = vec![];
    let mut l = b.first;
    while l < b.last {
        let ok = |l: usize| !b.decl_lines[l] && !b.lines[l].contains('{') && !b.lines[l].contains('}');
        if !ok(l) || b.lines[l].trim().is_empty() || b.lines[l] == GONE {
            l += 1;
            continue;
        }
        let d = b.depth[l];
        let a = l;
        let mut count = 0;
        while l < b.last && ok(l) && b.depth[l] == d {
            if !b.lines[l].trim().is_empty() && b.lines[l] != GONE {
                count += 1;
            }
            l += 1;
        }
        if count >= 2 {
            out.push((a, l));
        }
    }
    out
}

/// `text` with every whole-word, non-member `from` written `to`.
pub fn rename(text: &str, from: &str, to: &str) -> String {
    let at = mentions(text, from);
    let mut out = String::new();
    let mut last = 0;
    for p in at {
        out.push_str(&text[last..p]);
        out.push_str(to);
        last = p + from.len();
    }
    out.push_str(&text[last..]);
    out
}

/// Whether `rhs` holds an assignment, an increment or a call (anything with a side effect, or a value this text
/// cannot see the inputs of).
pub fn has_effect(rhs: &str) -> bool {
    let b: Vec<char> = rhs.chars().collect();
    for i in 0..b.len() {
        let c = b[i];
        if c == '=' {
            let prev = if i > 0 { b[i - 1] } else { ' ' };
            let next = b.get(i + 1).copied().unwrap_or(' ');
            if next == '=' || prev == '=' || prev == '!' || prev == '<' || prev == '>' {
                continue;
            }
            return true;
        }
        if (c == '+' || c == '-') && b.get(i + 1) == Some(&c) {
            return true;
        }
        if c == '(' {
            let mut p = i;
            while p > 0 && b[p - 1].is_whitespace() {
                p -= 1;
            }
            let mut q = p;
            while q > 0 && is_word(b[q - 1]) {
                q -= 1;
            }
            let word: String = b[q..p].iter().collect();
            if !word.is_empty() && !word.chars().next().unwrap().is_ascii_digit() && word != "sizeof" {
                return true;
            }
        }
    }
    false
}

/// A statement line `x = e;` (an identifier assigned a plain expression): `(x, e)`, `e` trimmed.
pub fn simple_assign(line: &str) -> Option<(String, String)> {
    let t = line.trim();
    if t.contains('{') || t.contains('}') || !t.ends_with(';') {
        return None;
    }
    let body = &t[..t.len() - 1];
    let lhs_end = body.find(|c: char| !is_word(c))?;
    let lhs = &body[..lhs_end];
    if !is_ident(lhs) || is_keyword(lhs) {
        return None;
    }
    let rest = body[lhs_end..].trim_start();
    let rhs = rest.strip_prefix('=')?;
    if rhs.starts_with('=') {
        return None;
    }
    let rhs = rhs.trim();
    if rhs.is_empty() || rhs.contains(';') || has_effect(rhs) {
        return None;
    }
    Some((lhs.to_string(), rhs.to_string()))
}

/// Whether `t` is wrapped whole in one pair of parentheses.
pub fn wrapped(t: &str) -> bool {
    let b: Vec<char> = t.chars().collect();
    if b.first() != Some(&'(') || b.last() != Some(&')') {
        return false;
    }
    let mut depth = 0;
    for (i, &c) in b.iter().enumerate() {
        match c {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 && i + 1 != b.len() {
                    return false;
                }
            }
            _ => {}
        }
    }
    true
}

/// `e` ready to stand in for a name inside another expression.
pub fn operand(e: &str) -> String {
    let e = e.trim();
    if is_ident(e) || wrapped(e) || e.chars().all(|c| is_word(c)) {
        e.to_string()
    } else {
        format!("({e})")
    }
}

/// A local's declaration: its type as written (`s32`, `u16 *`), its name and the line it is on.
#[derive(Clone, Debug)]
pub struct Local {
    pub name: String,
    pub ty: String,
    pub line: usize,
}

/// A declaration line `T a, b, *c;` (no initialisers, no arrays): `[(type, name)]`.
pub fn declaration(line: &str) -> Option<Vec<(String, String)>> {
    let t = line.trim();
    let t = t.strip_suffix(';')?;
    if t.contains(|c: char| "=()[]{}".contains(c)) {
        return None;
    }
    let mut pieces = t.split(',');
    let first = pieces.next()?.trim();
    // the first declarator is the last word of the first piece, with its stars
    let words: Vec<&str> = first.split_whitespace().collect();
    if words.len() < 2 && !first.contains('*') {
        return None;
    }
    let (base, first_decl) = match first.rfind(|c: char| c.is_whitespace() || c == '*') {
        Some(p) => (&first[..p + 1], &first[p + 1..]),
        None => return None,
    };
    let stars_first = base.matches('*').count();
    let base = base.replace('*', " ");
    let base: Vec<&str> = base.split_whitespace().collect();
    if base.is_empty() || base.iter().any(|w| !is_ident(w) || (is_keyword(w) && !matches!(*w, "struct" | "union" | "volatile" | "const"))) {
        return None;
    }
    if base.iter().any(|w| matches!(*w, "return" | "goto" | "else" | "extern" | "static" | "typedef")) {
        return None;
    }
    let base = base.join(" ");
    let mut out = vec![];
    let ty = |stars: usize| if stars == 0 { base.clone() } else { format!("{base} {}", "*".repeat(stars)) };
    if !is_ident(first_decl) {
        return None;
    }
    out.push((ty(stars_first), first_decl.to_string()));
    for p in pieces {
        let p = p.trim();
        let stars = p.chars().take_while(|&c| c == '*' || c.is_whitespace()).filter(|&c| c == '*').count();
        let name = p.trim_start_matches(|c: char| c == '*' || c.is_whitespace());
        if !is_ident(name) {
            return None;
        }
        out.push((ty(stars), name.to_string()));
    }
    Some(out)
}

/// The function's body as lines.
pub struct Body {
    /// Every line of the source (the source's own text).
    pub lines: Vec<String>,
    /// The first body line (the one after the line ending in the body's `{`).
    pub first: usize,
    /// The line holding only the body's closing `}`.
    pub last: usize,
    /// The brace depth at the start of each line (the body's top level is 0); lines outside the body are 0.
    pub depth: Vec<i32>,
    /// The lowest depth each line reaches (a `} else {` line dips below its start).
    pub low: Vec<i32>,
    pub params: Vec<(String, String)>,
    pub locals: Vec<Local>,
    /// The lines that are declarations.
    pub decl_lines: Vec<bool>,
}

impl Body {
    /// `None` for a body this scan does not read: no plain `{`-ended header line or lone closing `}`, a comment or a
    /// string in the body, or any loop, `goto`, label or `switch`.
    pub fn new(source: &str, name: &str) -> Option<Body> {
        let chars = cs(source);
        let part = view(&chars, &cs(name))?;
        if part.clean[part.opening..part.end] != part.source[part.opening..part.end] {
            return None;
        }
        let lines: Vec<String> = source.split('\n').map(|s| s.to_string()).collect();
        let line_of = |pos: usize| chars[..pos].iter().filter(|&&c| c == '\n').count();
        let open_line = line_of(part.opening);
        let close_line = line_of(part.end - 1);
        if lines[open_line].trim_end().chars().last() != Some('{') || lines[close_line].trim() != "}" || close_line <= open_line {
            return None;
        }
        let (first, last) = (open_line + 1, close_line);
        let body: String = lines[first..last].join("\n");
        for word in ["for", "while", "do", "goto", "switch", "case", "default", "asm", "__asm__", "volatile"] {
            if mentions_any(&body, word) {
                return None;
            }
        }
        let mut depth = vec![0; lines.len()];
        let mut low = vec![0; lines.len()];
        let mut d = 0i32;
        for l in first..last {
            depth[l] = d;
            let mut lo = d;
            for c in lines[l].chars() {
                match c {
                    '{' => d += 1,
                    '}' => {
                        d -= 1;
                        lo = lo.min(d);
                    }
                    _ => {}
                }
            }
            low[l] = lo;
            if d < 0 {
                return None;
            }
            let t = lines[l].trim();
            // a label: `name:` at the start of a statement
            if let Some(p) = t.find(':') {
                if is_ident(t[..p].trim()) && !t[p..].starts_with("::") && !t.contains('?') {
                    return None;
                }
            }
        }
        if d != 0 {
            return None;
        }
        // parameters
        let header_start = part.source[..part.opening].iter().rposition(|&c| c == ')')?;
        let open_paren = {
            let mut depth = 0;
            let mut found = None;
            for i in (0..=header_start).rev() {
                match part.source[i] {
                    ')' => depth += 1,
                    '(' => {
                        depth -= 1;
                        if depth == 0 {
                            found = Some(i);
                            break;
                        }
                    }
                    _ => {}
                }
            }
            found?
        };
        let plist: String = part.source[open_paren + 1..header_start].iter().collect();
        let mut params = vec![];
        if plist.trim() != "void" && !plist.trim().is_empty() {
            for p in plist.split(',') {
                if let Some(mut d) = declaration(&format!("{};", p.trim())) {
                    params.push(d.remove(0));
                }
            }
        }
        let mut locals = vec![];
        let mut decl_lines = vec![false; lines.len()];
        for l in first..last {
            if let Some(ds) = declaration(&lines[l]) {
                decl_lines[l] = true;
                for (ty, name) in ds {
                    locals.push(Local { name, ty, line: l });
                }
            }
        }
        Some(Body { lines, first, last, depth, low, params, locals, decl_lines })
    }

    pub fn local(&self, name: &str) -> Option<&Local> {
        // the innermost (last) declaration of the name; a name declared twice is not ours to move
        let all: Vec<&Local> = self.locals.iter().filter(|l| l.name == name).collect();
        if all.len() == 1 {
            Some(all[0])
        } else {
            None
        }
    }

    pub fn is_param(&self, name: &str) -> bool {
        self.params.iter().any(|(_, n)| n == name)
    }

    /// The type of a local or parameter.
    pub fn type_of(&self, name: &str) -> Option<String> {
        if let Some(l) = self.local(name) {
            return Some(l.ty.clone());
        }
        self.params.iter().find(|(_, n)| n == name).map(|(t, _)| t.clone())
    }

    /// Body lines (not declarations) that mention `name`.
    pub fn uses(&self, name: &str) -> Vec<usize> {
        (self.first..self.last).filter(|&l| !self.decl_lines[l] && mentions_any(&self.lines[l], name)).collect()
    }

    /// Whether `name`'s value after line `after` is never read: the next line that mentions it assigns it afresh
    /// (`name = e;` with `e` not reading it) at a depth no deeper than any the text passed through since, or nothing
    /// mentions it again. Fresh sets in deeper blocks on the way are passed over (they read nothing).
    pub fn dead_after(&self, name: &str, after: usize) -> bool {
        self.next_def(name, after).is_some()
    }

    /// `Some(None)`: no later mention; `Some(Some(l))`: the next mention is a fresh assignment on line `l`; `None`: the
    /// next mention reads the value (or may).
    pub fn next_def(&self, name: &str, after: usize) -> Option<Option<usize>> {
        let mut floor = self.depth[after].min(self.low[after]);
        // after a fresh set in a deeper block, the rest of that block reads the new value: `Some(depth)` skips it
        let mut shadowed: Option<i32> = None;
        for l in after + 1..self.last {
            floor = floor.min(self.depth[l]).min(self.low[l]);
            if let Some(d) = shadowed {
                if self.depth[l] >= d && self.low[l] >= d {
                    continue;
                }
                shadowed = None;
            }
            if self.depth[l] <= floor && self.arms_all_set(l, name) {
                return Some(Some(l));
            }
            if self.decl_lines[l] || !mentions_any(&self.lines[l], name) {
                continue;
            }
            if !fresh_set(&self.lines[l], name) {
                return None;
            }
            if self.depth[l] <= floor {
                return Some(Some(l));
            }
            // a fresh set on some paths only: it reads nothing, its block reads only what it set, and the other paths
            // go on to later mentions
            shadowed = Some(self.depth[l]);
        }
        Some(None)
    }

    /// Whether line `l` opens an `if` whose every arm, `else` included, sets `name` afresh at its own top level before
    /// anything in it reads `name`, and whose tests don't read it.
    fn arms_all_set(&self, l: usize, name: &str) -> bool {
        let t = self.lines[l].trim();
        if !t.starts_with("if") || !t.ends_with('{') || mentions_any(t, name) {
            return false;
        }
        let d = self.depth[l] + 1;
        let mut k = l + 1;
        let mut in_else = false;
        loop {
            // one arm: lines from k to the line that closes it
            let mut set = false;
            while k < self.last && self.low[k] >= d {
                if !set && mentions_any(&self.lines[k], name) {
                    if self.depth[k] != d || !fresh_set(&self.lines[k], name) {
                        return false;
                    }
                    set = true;
                }
                k += 1;
            }
            if !set || k >= self.last {
                return false;
            }
            let close = self.lines[k].trim();
            if close == "} else {" {
                in_else = true;
                k += 1;
                continue;
            }
            if close.starts_with("} else if") && close.ends_with('{') && !mentions_any(close, name) && !in_else {
                k += 1;
                continue;
            }
            // `}` after the last arm: a full set only when that arm was an `else`
            return close == "}" && in_else;
        }
    }

    /// Whether lines `a..b` (exclusive) are plain straight-line text at depth `d`: no braces.
    pub fn straight(&self, a: usize, b: usize, d: i32) -> bool {
        (a..b).all(|l| self.depth[l] == d && !self.lines[l].contains('{') && !self.lines[l].contains('}'))
    }

    /// A fresh name like `base` that the source does not use yet.
    pub fn fresh(&self, base: &str) -> String {
        let all = self.lines.join("\n");
        if !mentions_any(&all, base) && !all.contains(&format!(" {base};")) {
            return base.to_string();
        }
        for n in 2.. {
            let c = format!("{base}{n}");
            if !mentions_any(&all, &c) {
                return c;
            }
        }
        unreachable!()
    }

    /// The index of the last declaration line at the top of the block that starts after line `open` (the line ending
    /// in `{`), or `open` when the block starts with a statement.
    pub fn block_decl_end(&self, open: usize) -> usize {
        let mut l = open + 1;
        let mut last = open;
        while l < self.last && (self.decl_lines[l] || self.lines[l].trim().is_empty()) {
            if self.decl_lines[l] {
                last = l;
            }
            l += 1;
        }
        last
    }
}

/// Line edits several families combine: a line replaced (by none, one or several lines), and names renamed on a line.
#[derive(Clone, Debug, Default)]
pub struct Edits {
    pub replace: HashMap<usize, Vec<String>>,
    pub renames: Vec<(usize, String, String)>,
    /// Names removed from their declaration line.
    pub undeclare: Vec<(usize, String)>,
    /// Lines inserted after a line (in order).
    pub insert_after: Vec<(usize, String)>,
}

impl Edits {
    /// Both edits at once, or `None` when they replace the same line.
    pub fn merge(&self, other: &Edits) -> Option<Edits> {
        if self.replace.keys().any(|k| other.replace.contains_key(k)) {
            return None;
        }
        let mut out = self.clone();
        out.replace.extend(other.replace.clone());
        out.renames.extend(other.renames.iter().cloned());
        out.undeclare.extend(other.undeclare.iter().cloned());
        out.insert_after.extend(other.insert_after.iter().cloned());
        Some(out)
    }

    pub fn apply(&self, body: &Body) -> String {
        let mut lines = body.lines.clone();
        for (l, from, to) in &self.renames {
            lines[*l] = rename(&lines[*l], from, to);
        }
        for (l, name) in &self.undeclare {
            lines[*l] = undeclare(&lines[*l], name);
        }
        let mut out: Vec<String> = vec![];
        for (i, line) in lines.iter().enumerate() {
            match self.replace.get(&i) {
                Some(new) => out.extend(new.iter().cloned()),
                None => {
                    // a declaration line left with no names goes
                    if !(body.decl_lines[i] && line.trim().is_empty()) {
                        out.push(line.clone());
                    }
                }
            }
            for (after, text) in &self.insert_after {
                if *after == i {
                    out.push(text.clone());
                }
            }
        }
        out.join("\n")
    }
}

/// `line` (a declaration) without `name`; an empty string when it was the only one.
pub fn undeclare(line: &str, name: &str) -> String {
    let Some(ds) = declaration(line) else { return line.to_string() };
    let rest: Vec<&(String, String)> = ds.iter().filter(|(_, n)| n != name).collect();
    if rest.len() == ds.len() {
        return line.to_string();
    }
    if rest.is_empty() {
        return String::new();
    }
    // keep the declaration's spelling: `T a, b;` with the name and its comma gone
    let ind = indent(line);
    let base = &ds[0].0;
    let plain = base.trim_end_matches(|c: char| c == '*' || c.is_whitespace()).to_string();
    let names: Vec<String> = rest
        .iter()
        .map(|(t, n)| format!("{}{}", "*".repeat(t.matches('*').count()), n))
        .collect();
    format!("{ind}{plain} {};", names.join(", "))
}

// ---- layouts -------------------------------------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct Member {
    pub name: String,
    pub offset: u64,
    /// The member's type, for a scalar or a pointer (`u16`, `s32 *`); empty for an aggregate.
    pub ty: String,
}

#[derive(Clone, Debug)]
struct Layout {
    size: u64,
    align: u64,
    members: Vec<Member>,
}

fn scalar(t: &str) -> Option<u64> {
    Some(match t {
        "char" | "signed char" | "unsigned char" | "u8" | "s8" => 1,
        "short" | "signed short" | "unsigned short" | "short int" | "unsigned short int" | "u16" | "s16" => 2,
        "int" | "signed int" | "unsigned int" | "unsigned" | "signed" | "long" | "unsigned long" | "u32" | "s32"
        | "f32" | "float" => 4,
        "long long" | "unsigned long long" | "u64" | "s64" | "f64" | "double" => 8,
        _ => return None,
    })
}

fn matching_brace(b: &[char], open: usize) -> Option<usize> {
    let mut depth = 0;
    for (i, &c) in b.iter().enumerate().skip(open) {
        match c {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
    }
    None
}

/// The source's `typedef struct`/`typedef union` definitions: name -> (is a union, body text).
fn typedefs(clean: &[char]) -> HashMap<String, (bool, String)> {
    let mut out = HashMap::new();
    let text: String = clean.iter().collect();
    let mut at = 0;
    while let Some(p) = text[at..].find("typedef") {
        let start = at + p;
        at = start + 7;
        let rest = text[at..].trim_start();
        let union = rest.starts_with("union");
        if !(rest.starts_with("struct") || union) {
            continue;
        }
        let Some(brace) = text[at..].find('{').map(|q| at + q) else { break };
        if text[at..brace].contains(';') {
            continue;
        }
        let chars: Vec<char> = text.chars().collect();
        // byte and char offsets agree only for ASCII sources
        if !text.is_ascii() {
            return out;
        }
        let Some(close) = matching_brace(&chars, brace) else { break };
        let Some(semi) = text[close..].find(';').map(|q| close + q) else { break };
        let name = text[close + 1..semi].trim().to_string();
        if is_ident(&name) {
            out.insert(name, (union, text[brace + 1..close].to_string()));
        }
        at = semi;
    }
    out
}

fn type_layout(t: &str, defs: &HashMap<String, (bool, String)>, seen: &mut Vec<String>) -> Option<(u64, u64)> {
    let t = t.split_whitespace().filter(|w| !matches!(*w, "volatile" | "const")).collect::<Vec<_>>().join(" ");
    if t.ends_with('*') {
        return Some((4, 4));
    }
    if let Some(s) = scalar(&t) {
        return Some((s, s));
    }
    let l = aggregate(&t, defs, seen)?;
    Some((l.size, l.align))
}

fn aggregate(name: &str, defs: &HashMap<String, (bool, String)>, seen: &mut Vec<String>) -> Option<Layout> {
    if seen.iter().any(|s| s == name) {
        return None;
    }
    let (union, body) = defs.get(name)?.clone();
    seen.push(name.to_string());
    let l = lay_out(&body, union, defs, seen);
    seen.pop();
    l
}

fn dims(decl: &str) -> Option<(String, u64)> {
    // `name[2][3]` -> ("name", 6)
    let Some(p) = decl.find('[') else { return Some((decl.trim().to_string(), 1)) };
    let name = decl[..p].trim().to_string();
    let mut n = 1u64;
    for part in decl[p..].split('[').skip(1) {
        let v = part.trim_end().strip_suffix(']')?.trim();
        let v = if let Some(h) = v.strip_prefix("0x").or_else(|| v.strip_prefix("0X")) {
            u64::from_str_radix(h, 16).ok()?
        } else {
            v.parse().ok()?
        };
        n = n.checked_mul(v)?;
    }
    Some((name, n))
}

fn lay_out(body: &str, union: bool, defs: &HashMap<String, (bool, String)>, seen: &mut Vec<String>) -> Option<Layout> {
    let b: Vec<char> = body.chars().collect();
    let mut pieces = vec![];
    let (mut depth, mut start) = (0, 0);
    for (i, &c) in b.iter().enumerate() {
        match c {
            '{' => depth += 1,
            '}' => depth -= 1,
            ';' if depth == 0 => {
                pieces.push(b[start..i].iter().collect::<String>());
                start = i + 1;
            }
            _ => {}
        }
    }
    if !b[start..].iter().all(|c| c.is_whitespace()) {
        return None;
    }
    let (mut offset, mut size, mut align) = (0u64, 0u64, 1u64);
    let mut members = vec![];
    for piece in pieces {
        let piece = piece.trim();
        if piece.is_empty() {
            continue;
        }
        let mut place = |name: &str, ty: String, sz: u64, al: u64, count: u64, members: &mut Vec<Member>| {
            let at = if union { 0 } else { (offset + al - 1) / al * al };
            if !name.is_empty() {
                members.push(Member { name: name.to_string(), offset: at, ty });
            }
            let total = sz * count;
            if union {
                size = size.max(total);
            } else {
                offset = at + total;
                size = offset;
            }
            align = align.max(al);
        };
        if let Some(open) = piece.find('{') {
            let kind = piece[..open].trim();
            let inner_union = kind.starts_with("union");
            if !(kind.starts_with("struct") || inner_union) {
                return None;
            }
            let chars: Vec<char> = piece.chars().collect();
            if !piece.is_ascii() {
                return None;
            }
            let close = matching_brace(&chars, open)?;
            let inner = lay_out(&piece[open + 1..close], inner_union, defs, seen)?;
            let decls = piece[close + 1..].trim();
            if decls.is_empty() {
                place("", String::new(), inner.size, inner.align, 1, &mut members);
                continue;
            }
            for d in decls.split(',') {
                let (name, count) = dims(d)?;
                if !is_ident(&name) {
                    return None;
                }
                place(&name, String::new(), inner.size, inner.align, count, &mut members);
            }
            continue;
        }
        let mut parts = piece.split(',');
        let first = parts.next()?.trim();
        let cut = first.rfind(|c: char| c.is_whitespace() || c == '*')?;
        let base_raw = &first[..cut + 1];
        let base: String = base_raw.replace('*', " ").split_whitespace().collect::<Vec<_>>().join(" ");
        let first_stars = base_raw.matches('*').count();
        let mut decls = vec![(first_stars, first[cut + 1..].to_string())];
        for p in parts {
            let p = p.trim();
            let stars = p.chars().take_while(|&c| c == '*' || c.is_whitespace()).filter(|&c| c == '*').count();
            decls.push((stars, p.trim_start_matches(|c: char| c == '*' || c.is_whitespace()).to_string()));
        }
        for (stars, d) in decls {
            let (name, count) = dims(&d)?;
            if !is_ident(&name) {
                return None;
            }
            let ty = if stars > 0 { format!("{base} {}", "*".repeat(stars)) } else { base.clone() };
            let (sz, al) = type_layout(&ty, defs, seen)?;
            let shown = if stars > 0 || scalar(&base).is_some() { ty.clone() } else { String::new() };
            place(&name, shown, sz, al, count, &mut members);
        }
    }
    let size = (size + align - 1) / align * align;
    Some(Layout { size, align, members })
}

/// The offset and type of `member` at the top level of the typedef'd record `record` (a scalar or pointer member).
pub fn member_of(clean: &[char], record: &str, member: &str) -> Option<(u64, String)> {
    let defs = typedefs(clean);
    let layout = aggregate(record, &defs, &mut vec![])?;
    let m = layout.members.iter().find(|m| m.name == member)?;
    (!m.ty.is_empty()).then(|| (m.offset, m.ty.clone()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lays_out_nested_unions_and_typedefs() {
        let src = "typedef struct { s32 x, y, z, w; } P;\n\
                   typedef struct {\n s32 x, y, z;\n union { P position; struct { s32 x, y, z; s16 a, b; } c; } t;\n s16 r;\n s16 d;\n s16 an;\n u16 flags;\n s16 lead;\n s16 pad[2];\n s16 pitch;\n} C;\n";
        let clean = cs(src);
        assert_eq!(member_of(&clean, "C", "flags"), Some((0x22, "u16".to_string())));
        assert_eq!(member_of(&clean, "C", "pitch"), Some((0x2A, "s16".to_string())));
        assert_eq!(member_of(&clean, "C", "t"), None);
    }

    #[test]
    fn reads_declarations_and_removes_one_name() {
        assert_eq!(declaration("    s32 a, b, *c;").unwrap(), vec![("s32".into(), "a".into()), ("s32".into(), "b".into()), ("s32 *".into(), "c".into())]);
        assert!(declaration("    return x;").is_none());
        assert!(declaration("    a = b;").is_none());
        assert_eq!(undeclare("        s32 lookZDelta, lookX, lookZ;", "lookZ"), "        s32 lookZDelta, lookX;");
        assert_eq!(undeclare("    s32 v;", "v"), "");
    }

    #[test]
    fn liveness_follows_fresh_assignments_only_where_every_path_reaches_them() {
        let src = "void f(void) {\n    s32 a;\n    a = g0;\n    h0 = a;\n    if (c) {\n        a = 1;\n    }\n    h1 = a;\n    a = 2;\n    h2 = a;\n}\n";
        let b = Body::new(src, "f").unwrap();
        // after `h0 = a;` (line 3) the next mention is `a = 1;` inside an `if`: the value may still be read by `h1 = a;`
        assert!(!b.dead_after("a", 3));
        // after `h1 = a;` the next mention is `a = 2;` at the same depth
        assert!(b.dead_after("a", 7));
        assert!(b.dead_after("a", 9));
        // a set inside the `if` reads nothing: after `h0 = a;` with `h1 = a;` gone, the next read-or-set is `a = 2;`
        let src2 = src.replace("    h1 = a;\n", "");
        let b2 = Body::new(&src2, "f").unwrap();
        assert!(b2.dead_after("a", 3));
        // and what the `if` reads after its own set is that set's value
        let src3 = src2.replace("        a = 1;\n", "        a = 1;\n        h3 = a;\n");
        let b3 = Body::new(&src3, "f").unwrap();
        assert!(b3.dead_after("a", 3));
        // but a read after the block is the old value on the path that skipped it
        let b4 = Body::new(&src3.replace("    a = 2;\n", "    h4 = a;\n"), "f").unwrap();
        assert!(!b4.dead_after("a", 3));
        // set in both arms of an `if`/`else` (once through a call): dead before it
        let both = "void f(void) {\n    s32 a;\n    a = g0;\n    h0 = a;\n    if (c) {\n        a = 1;\n        h1 = a;\n    } else {\n        a = g(2);\n    }\n    h2 = a;\n}\n";
        let b5 = Body::new(both, "f").unwrap();
        assert!(b5.dead_after("a", 3));
        let b6 = Body::new(&both.replace("    } else {\n        a = g(2);\n", ""), "f").unwrap();
        assert!(!b6.dead_after("a", 3));
        assert!(Body::new("void f(void) {\n    s32 i;\n    for (i = 0; i < 3; i++) {\n    }\n}\n", "f").is_none());
    }
}
