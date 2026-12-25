//! Rust-only repair: every offset and pointer cursor stepped beside a loop counter, written off that counter, all of
//! them in one child:
//!
//! ```c
//! i = 0; off = 0x74; p = arg0; q = p;                 i = 0;
//! do {                                                do {
//!     f(base + off, M2C_FIELD(p, s32 *, 0x10));           f(base + 0x74 + i * 0xC, M2C_FIELD(arg0, s32 *, 0x10 + i * 4));
//!     M2C_FIELD(q, s16 *, 0x20) = 1;           ->         M2C_FIELD(arg0, s16 *, 0x20 + i * 2) = 1;
//!     off += 0xC; i += 1; p += 4; q += 2;                 i += 1;
//! } while (i < 4);                                    } while (i < 4);
//! ```
//!
//! GCC's loop pass makes such cursors itself from indexed source; written as locals they are further pseudos that
//! change the allocation and the order of the steps, and replacing them one at a time gets worse. A cursor started at
//! a parameter (or at another such cursor) reads through the parameter; one started at a literal is the sum itself;
//! one started at any other value keeps that local and only loses its step. The second child also writes a pointer
//! local that only holds `parameter + K` as that sum at every use and a vector's words as one array. Loops written with `goto` count too: what matters
//! is that the counter and the cursor are set together, stepped once in one block, and read before the step.

use super::{cs, RustRepairMeta};

const FAMILY: &str = "cursor_counter_offsets";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 166,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

fn is_ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn text(t: &[char]) -> String {
    t.iter().collect()
}

/// The source with comments and literals' contents as blanks, positions unchanged.
fn blanked(t: &[char]) -> Vec<char> {
    let mut out = t.to_vec();
    let mut i = 0;
    while i < t.len() {
        let next = t.get(i + 1).copied();
        let end = if t[i] == '/' && next == Some('*') {
            let mut j = i + 2;
            while j + 1 < t.len() && !(t[j] == '*' && t[j + 1] == '/') {
                j += 1;
            }
            (j + 2).min(t.len())
        } else if t[i] == '/' && next == Some('/') {
            (i..t.len()).find(|&j| t[j] == '\n').unwrap_or(t.len())
        } else if t[i] == '"' || t[i] == '\'' {
            let mut j = i + 1;
            while j < t.len() && t[j] != t[i] {
                j += if t[j] == '\\' { 2 } else { 1 };
            }
            (j + 1).min(t.len())
        } else {
            i += 1;
            continue;
        };
        for c in &mut out[i..end] {
            if *c != '\n' {
                *c = ' ';
            }
        }
        i = end;
    }
    out
}

/// One simple statement: from its first character to past its `;`, and the braces it sits in.
struct Statement {
    start: usize,
    end: usize,
    block: usize,
    /// Every `{` around it, outermost first.
    around: Vec<usize>,
    text: String,
}

/// The `;`-ended statements of the body, each with the position of its innermost `{`.
fn statements(t: &[char], open: usize, close: usize) -> Vec<Statement> {
    let (mut out, mut blocks, mut start, mut parens) = (vec![], vec![open], open + 1, 0i32);
    for i in open + 1..close.min(t.len()) {
        match t[i] {
            '(' => parens += 1,
            ')' => parens -= 1,
            '{' => {
                blocks.push(i);
                start = i + 1;
            }
            '}' => {
                blocks.pop();
                start = i + 1;
            }
            ';' if parens == 0 => {
                let first = (start..i).find(|&k| !t[k].is_whitespace()).unwrap_or(i);
                out.push(Statement { start: first, end: i + 1, block: *blocks.last().unwrap_or(&open), around: blocks.clone(), text: text(&t[first..i]) });
                start = i + 1;
            }
            _ => {}
        }
    }
    out
}

fn words(t: &[char], word: &str, from: usize, to: usize) -> Vec<usize> {
    let w: Vec<char> = word.chars().collect();
    (from..to.saturating_sub(w.len() - 1))
        .filter(|&i| {
            t[i..i + w.len()] == w[..]
                && (i == 0 || !(is_ident(t[i - 1]) || t[i - 1] == '.' || (i > 1 && t[i - 1] == '>' && t[i - 2] == '-')))
                && (i + w.len() >= t.len() || !is_ident(t[i + w.len()]))
        })
        .collect()
}

fn ident(s: &str) -> bool {
    !s.is_empty() && s.chars().all(is_ident) && !s.starts_with(|c: char| c.is_ascii_digit())
}

fn number(s: &str) -> Option<i64> {
    let s = s.trim().trim_end_matches(['U', 'u', 'L', 'l']);
    match s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        Some(h) => i64::from_str_radix(h, 16).ok(),
        None if s.len() > 1 && s.starts_with('0') => None,
        None => s.parse().ok(),
    }
}

fn hex(v: i64) -> String {
    if v < 10 {
        v.to_string()
    } else {
        format!("0x{v:X}")
    }
}

/// `name = value` as a whole statement.
fn assigned(s: &str) -> Option<(&str, &str)> {
    let (name, value) = s.split_once('=')?;
    (ident(name.trim()) && !value.starts_with('=')).then(|| (name.trim(), value.trim()))
}

/// `name += K`, `name -= K`, `name++` or `name = name + K` as a whole statement: the name and signed step.
fn stepped(s: &str) -> Option<(&str, i64)> {
    if let Some(name) = s.strip_suffix("++").or_else(|| s.strip_prefix("++")) {
        return ident(name.trim()).then(|| (name.trim(), 1));
    }
    for (op, sign) in [("+=", 1), ("-=", -1)] {
        if let Some((name, k)) = s.split_once(op) {
            return (ident(name.trim())).then_some(())?.pipe_number(k).map(|k| (name.trim(), sign * k));
        }
    }
    let (name, value) = assigned(s)?;
    let (lhs, k) = value.split_once('+')?;
    (lhs.trim() == name).then_some(())?.pipe_number(k).map(|k| (name, k))
}

trait PipeNumber {
    fn pipe_number(self, k: &str) -> Option<i64>;
}

impl PipeNumber for () {
    fn pipe_number(self, k: &str) -> Option<i64> {
        number(k).filter(|k| *k != 0)
    }
}

/// Is `name` changed, or its address taken, anywhere but in the statements listed in `allowed`?
fn written_elsewhere(t: &[char], name: &str, open: usize, close: usize, allowed: &[(usize, usize)]) -> bool {
    words(t, name, open, close).into_iter().any(|at| {
        if allowed.iter().any(|&(s, e)| at >= s && at < e) {
            return false;
        }
        let before: String = text(&t[at.saturating_sub(12)..at]);
        let before = before.trim_end();
        let after: String = text(&t[at + name.chars().count()..(at + name.chars().count() + 6).min(t.len())]);
        let after = after.trim_start();
        let address = before.ends_with('&') && {
            let head = before[..before.len() - 1].trim_end();
            !head.ends_with(|c: char| is_ident(c) || c == ')' || c == ']' || c == '&')
        };
        address
            || before.ends_with("++")
            || before.ends_with("--")
            || after.starts_with("++")
            || after.starts_with("--")
            || (after.starts_with('=') && !after.starts_with("=="))
            || ["+=", "-=", "*=", "/=", "|=", "&=", "^=", "<<=", ">>="].iter().any(|op| after.starts_with(op))
    })
}

/// The declaration of the local `name`: its type words with stars, and the statement when it declares nothing else.
fn declaration(all: &[Statement], name: &str) -> Option<(String, Option<usize>)> {
    for (i, s) in all.iter().enumerate() {
        let Some(head) = s.text.strip_suffix(name) else { continue };
        if head.ends_with(is_ident) {
            continue;
        }
        let ty = head.trim();
        let base = ty.trim_end_matches(['*', ' ']);
        if !base.is_empty() && base.chars().all(|c| is_ident(c) || c == ' ') && !["return", "goto", "else", "case"].contains(&base) {
            return Some((ty.split_whitespace().collect::<Vec<_>>().join(""), Some(i)));
        }
    }
    None
}

/// A cursor of one of these types steps in bytes.
fn steps_in_bytes(ty: &str) -> bool {
    if ty.ends_with('*') {
        ["void*", "s8*", "u8*", "char*", "M2C_UNK*", "M2C_UNK8*"].contains(&ty) && ty != "M2C_UNK*"
    } else {
        ["s32", "u32", "int", "s16", "u16", "unsignedint"].contains(&ty)
    }
}

struct Cursor {
    name: String,
    /// What it starts from: a parameter or the cursor's own unchanged local, and a literal.
    base: Option<String>,
    start: i64,
    stride: i64,
    counter: String,
    keeps_init: bool,
    init: usize,
    step: usize,
    reads: Vec<usize>,
}

impl Cursor {
    fn offset(&self, plus: i64) -> String {
        let at = self.start + plus;
        let scaled = if self.stride.abs() == 1 { self.counter.clone() } else { format!("{} * {}", self.counter, hex(self.stride.abs())) };
        match (at, self.stride < 0) {
            (0, false) => scaled,
            (_, false) => format!("{} + {scaled}", hex(at)),
            (_, true) => format!("{} - {scaled}", hex(at)),
        }
    }

    fn value(&self) -> String {
        match &self.base {
            Some(base) if self.start == 0 && self.stride > 0 => format!("{base} + {}", self.offset(0)),
            Some(base) if self.stride > 0 => format!("{base} + {}", self.offset(0)),
            Some(base) => format!("{base} + ({})", self.offset(0)),
            None => self.offset(0),
        }
    }
}

/// `sum` written where `name` stood at `at`: bare where the surrounding text keeps it one operand.
fn operand(t: &[char], at: usize, len: usize, sum: &str) -> String {
    let before = t[..at].iter().rev().find(|c| !c.is_whitespace()).copied().unwrap_or(';');
    let after = t[at + len..].iter().find(|c| !c.is_whitespace()).copied().unwrap_or(';');
    if !sum.contains(' ') || (matches!(before, '=' | '(' | ',' | '+' | '{' | ';') && matches!(after, ';' | ')' | ',' | '+')) {
        sum.to_string()
    } else {
        format!("({sum})")
    }
}

/// The edits for one read of a cursor: inside `M2C_FIELD(cursor, T, K)` the offset moves into `K`.
fn read_edit(t: &[char], at: usize, cursor: &Cursor) -> (usize, usize, String) {
    let len = cursor.name.chars().count();
    let head = text(&t[at.saturating_sub(10)..at]);
    let mut i = at + len;
    if head.ends_with("M2C_FIELD(") && t.get(i) == Some(&',') {
        let (mut depth, mut commas) = (0i32, vec![]);
        while i < t.len() {
            match t[i] {
                '(' => depth += 1,
                ')' if depth == 0 => break,
                ')' => depth -= 1,
                ',' if depth == 0 => commas.push(i),
                _ => {}
            }
            i += 1;
        }
        if commas.len() == 2 {
            if let Some(k) = number(&text(&t[commas[1] + 1..i])) {
                let base = cursor.base.clone().unwrap_or_else(|| cursor.name.clone());
                if cursor.base.is_some() {
                    let ty = text(&t[commas[0] + 1..commas[1]]);
                    return (at, i, format!("{base}, {}, {}", ty.trim(), cursor.offset(k)));
                }
            }
        }
    }
    (at, at + len, operand(t, at, len, &cursor.value()))
}

fn parameters(t: &[char], start: usize, open: usize) -> Vec<String> {
    let head = text(&t[start..open]);
    let (Some(a), Some(b)) = (head.find('('), head.rfind(')')) else { return vec![] };
    head[a + 1..b]
        .split(',')
        .filter_map(|p| p.trim().rsplit(|c: char| !is_ident(c)).next())
        .filter(|n| !n.is_empty() && *n != "void")
        .map(str::to_string)
        .collect()
}

/// Nothing between two places leaves the block or enters it.
fn straight(t: &[char], from: usize, to: usize) -> bool {
    !t[from..to].iter().any(|&c| c == '{' || c == '}' || c == ':')
        && ["continue", "break", "goto", "return", "case"].iter().all(|w| words(t, w, from, to).is_empty())
}

fn cursors<'a>(t: &[char], open: usize, close: usize, all: &'a [Statement], params: &[String]) -> (Vec<Cursor>, Vec<(usize, usize, String)>) {
    let span = |i: usize| (all[i].start, all[i].end);
    let (mut found, mut moves): (Vec<Cursor>, Vec<(usize, usize, String)>) = (vec![], vec![]);
    let mut inits: Vec<(usize, &str, &str)> = all.iter().enumerate().filter_map(|(i, s)| assigned(&s.text).map(|(n, v)| (i, n, v))).filter(|(i, ..)| stepped(&all[*i].text).is_none()).collect();
    // `old = c; ... c = old + K;` is a step of `c` too.
    let staged = |s: &'a str| -> Option<(&'a str, i64)> {
        let (name, value) = assigned(s)?;
        let (old, k) = value.split_once('+')?;
        let from: Vec<_> = inits.iter().filter(|(_, n, _)| *n == old.trim()).collect();
        (from.len() == 1 && from[0].2 == name).then_some(())?.pipe_number(k).map(|k| (name, k))
    };
    let steps: Vec<(usize, &str, i64)> = all.iter().enumerate().filter_map(|(i, s)| stepped(&s.text).or_else(|| staged(&s.text)).map(|(n, k)| (i, n, k))).collect();
    let stage_at: Vec<usize> = steps.iter().map(|s| s.0).collect();
    inits.retain(|(i, ..)| !stage_at.contains(i));
    let once = |name: &str| {
        let i: Vec<_> = inits.iter().filter(|(_, n, _)| *n == name).collect();
        let s: Vec<_> = steps.iter().filter(|(_, n, _)| *n == name).collect();
        (i.len() == 1 && s.len() == 1 && !params.iter().any(|p| p == name) && !written_elsewhere(t, name, open, close, &[span(i[0].0), span(s[0].0)]))
            .then(|| (i[0].0, i[0].2, s[0].0, s[0].2))
    };
    let unchanged = |name: &str| params.iter().any(|p| p == name) && !written_elsewhere(t, name, open, close, &[]);
    let mut counters: Vec<&str> = vec![];
    for &(_, counter, k) in &steps {
        let Some((init, value, step, _)) = once(counter) else { continue };
        if k != 1 || value != "0" || counters.contains(&counter) {
            continue;
        }
        counters.push(counter);
        let mut mine: Vec<Cursor> = vec![];
        for &(_, name, _) in &steps {
            if name == counter || found.iter().chain(&mine).any(|c| c.name == name) {
                continue;
            }
            let Some((at, value, to, stride)) = once(name) else { continue };
            // Both starts run before the steps: each in the steps' block or one around it.
            if !all[to].around.contains(&all[at].block) || !all[step].around.contains(&all[init].block) || all[to].block != all[step].block || at >= to {
                continue;
            }
            let Some((ty, _)) = declaration(all, name) else { continue };
            if !steps_in_bytes(&ty) {
                continue;
            }
            // A copy of another cursor starts where that one did.
            let mut from = value;
            for _ in 0..4 {
                match once(from) {
                    Some((i, v, ..)) if i < at => from = v,
                    _ => break,
                }
            }
            let (base, start, keeps_init) = if let Some(k) = number(from) {
                (None, k, false)
            } else if ident(from) && unchanged(from) {
                (Some(from.to_string()), 0, false)
            } else {
                (Some(name.to_string()), 0, true)
            };
            // Reads lie between the start and the step, none of them past a counter that steps first.
            let name_len = name.chars().count();
            let reads: Vec<usize> = words(t, name, open, close)
                .into_iter()
                .filter(|&r| !(r >= all[at].start && r < all[at].end) && !(r >= all[to].start && r < all[to].end))
                .filter(|&r| !all.iter().any(|s| r >= s.start && r + name_len < s.end && declaration(std::slice::from_ref(s), name).is_some()))
                .collect();
            let copies: Vec<usize> = inits.iter().filter(|(_, _, v)| *v == name).map(|(i, ..)| *i).collect();
            let copied = |r: usize| copies.iter().any(|&c| r >= all[c].start && r < all[c].end);
            if reads.iter().any(|&r| r < all[at].end && !copied(r)) {
                continue;
            }
            let reads = reads.into_iter().filter(|&r| !copied(r)).collect();
            mine.push(Cursor { name: name.to_string(), base, start, stride, counter: counter.to_string(), keeps_init, init: at, step: to, reads });
        }
        // Cursor and counter agree everywhere but between their steps. The counter's step moves past the last cursor's
        // when nothing in between reads it; a read where one of the two has stepped and the other not is refused.
        let Some(last) = mine.iter().map(|c| c.step).max() else { continue };
        let movable = last > step && straight(t, all[step].end, all[last].start) && words(t, counter, all[step].end, all[last].start).is_empty();
        if last > step && !movable {
            mine.retain(|c| c.step < step);
        }
        let place = if movable { all[last].end } else { all[step].end };
        mine.retain(|c| {
            !c.reads.iter().any(|&r| (r >= all[c.step].end && r < place) || (!movable && r >= all[step].end && r < all[c.step].start))
        });
        if movable && !mine.is_empty() {
            moves.push((all[step].start, all[step].end, String::new()));
            moves.push((all[last].end, all[last].end, format!(" {};", all[step].text)));
        }
        found.extend(mine);
    }
    (found, moves)
}

/// Pointer locals that only hold `parameter + K`, and each one's sum.
fn invariants(t: &[char], open: usize, close: usize, all: &[Statement], params: &[String]) -> Vec<(String, String, usize)> {
    let mut out: Vec<(String, String, usize)> = vec![];
    for (i, s) in all.iter().enumerate() {
        let Some((name, value)) = assigned(&s.text) else { continue };
        if params.iter().any(|p| p == name) || written_elsewhere(t, name, open, close, &[(s.start, s.end)]) {
            continue;
        }
        if !declaration(all, name).is_some_and(|(ty, _)| steps_in_bytes(&ty) && ty.ends_with('*')) {
            continue;
        }
        let sum = match value.split_once('+') {
            Some((p, k)) if number(k).is_some() => params.iter().any(|x| x == p.trim()) && !written_elsewhere(t, p.trim(), open, close, &[]),
            _ => false,
        };
        let copy = out.iter().find(|(n, ..)| n == value).map(|(_, v, _)| v.clone());
        let Some(sum) = copy.or_else(|| sum.then(|| value.to_string())) else { continue };
        if words(t, name, open, s.start).iter().any(|&r| !all.iter().any(|d| r >= d.start && r < d.end && declaration(std::slice::from_ref(d), name).is_some())) {
            continue;
        }
        out.push((name.to_string(), sum, i));
    }
    out
}

/// The edits that make `f32 sp10;` with the unset `sp14`, `sp18` read after `f(&sp10)` one `f32 sp10[3]`: a call fills
/// the whole vector, and m2c declares its later words as locals of their own.
fn stack_vectors(t: &[char], open: usize, close: usize, all: &[Statement]) -> Vec<(usize, usize, String)> {
    let mut edits = vec![];
    for s in all {
        let Some(name) = s.text.strip_prefix("f32 ").map(str::trim) else { continue };
        let Some(at) = name.strip_prefix("sp").and_then(|h| i64::from_str_radix(h, 16).ok()) else { continue };
        let taken: Vec<usize> = words(t, name, open, close).into_iter().filter(|&r| t[r - 1] == '&' && !(s.start..s.end).contains(&r)).collect();
        if taken.is_empty() {
            continue;
        }
        let mut rest = vec![];
        for k in 1..4 {
            let next = format!("sp{:X}", at + 4 * k);
            let Some(decl) = declaration(all, &next).and_then(|d| d.1).map(|d| &all[d]) else { break };
            let reads: Vec<usize> = words(t, &next, open, close).into_iter().filter(|&r| !(decl.start..decl.end).contains(&r)).collect();
            if reads.is_empty() || written_elsewhere(t, &next, open, close, &[(decl.start, decl.end)]) {
                break;
            }
            rest.push((next, decl, reads));
        }
        if rest.is_empty() {
            continue;
        }
        edits.push((s.start, s.end, format!("f32 {name}[{}];", rest.len() + 1)));
        let len = name.chars().count();
        for r in words(t, name, open, close).into_iter().filter(|r| !(s.start..s.end).contains(r)) {
            if t[r - 1] == '&' {
                edits.push((r - 1, r + len, name.to_string()));
            } else {
                edits.push((r, r + len, format!("{name}[0]")));
            }
        }
        for (k, (next, decl, reads)) in rest.into_iter().enumerate() {
            edits.push(removal(t, decl.start, decl.end));
            let element = format!("{name}[{}]", k + 1);
            let len = next.chars().count();
            for r in reads {
                // m2c puts the word it took for an integer first; as a float it is the second operand.
                let tail = text(&t[r + len..(r + len + 80).min(t.len())]);
                let field = tail.strip_prefix(" + M2C_FIELD(").and_then(|a| {
                    let end = a.find(')')?;
                    (t[r - 1] == '(' && a[end + 1..].starts_with(')') && a[..end].contains("f32 *")).then(|| format!("M2C_FIELD({})", &a[..end]))
                });
                match field {
                    Some(field) => edits.push((r, r + len + 3 + field.chars().count(), format!("{field} + {element}"))),
                    None => edits.push((r, r + len, element.clone())),
                }
            }
        }
    }
    edits
}

/// `[s, e)` removed with the blanks before it.
fn removal(t: &[char], s: usize, e: usize) -> (usize, usize, String) {
    let mut s = s;
    while s > 0 && t[s - 1].is_whitespace() {
        s -= 1;
    }
    (s, e, String::new())
}

fn rewrite(source: &[char], name: &[char], inline: bool) -> Option<Vec<char>> {
    let (start, end) = super::csource::find(source, name)?;
    let t = blanked(source);
    let open = (start..end).find(|&i| t[i] == '{')?;
    let close = end.min(t.len());
    let params = parameters(&t, start, open);
    let all = statements(&t, open, close);
    let (found, mut edits) = cursors(&t, open, close, &all, &params);
    if found.is_empty() {
        return None;
    }
    let locals = if inline { invariants(&t, open, close, &all, &params) } else { vec![] };
    if inline && locals.is_empty() && stack_vectors(&t, open, close, &all).is_empty() {
        return None;
    }
    let dropped: Vec<usize> = found
        .iter()
        .flat_map(|c| [Some(c.step), (!c.keeps_init).then_some(c.init)])
        .flatten()
        .chain(locals.iter().map(|l| l.2))
        .collect();
    for &i in &dropped {
        edits.push(removal(&t, all[i].start, all[i].end));
    }
    let gone = |at: usize| dropped.iter().any(|&i| at >= all[i].start && at < all[i].end);
    let declared = |n: &str| declaration(&all, n).and_then(|d| d.1);
    for c in &found {
        let decl = declared(&c.name);
        for at in words(&t, &c.name, open, close) {
            if gone(at) || decl.is_some_and(|d| at >= all[d].start && at < all[d].end) || (c.keeps_init && at >= all[c.init].start && at < all[c.init].end) {
                continue;
            }
            edits.push(read_edit(&t, at, c));
        }
        if !c.keeps_init {
            if let Some(d) = decl {
                edits.push(removal(&t, all[d].start, all[d].end));
            }
        }
    }
    for (local, sum, _) in &locals {
        let decl = declared(local);
        for at in words(&t, local, open, close) {
            if gone(at) || decl.is_some_and(|d| at >= all[d].start && at < all[d].end) {
                continue;
            }
            let len = local.chars().count();
            edits.push((at, at + len, operand(&t, at, len, sum)));
        }
        if let Some(d) = decl {
            edits.push(removal(&t, all[d].start, all[d].end));
        }
    }
    if inline {
        edits.extend(stack_vectors(&t, open, close, &all));
    }
    edits.sort_by_key(|e| (e.0, e.1));
    if edits.windows(2).any(|w| w[1].0 < w[0].1) {
        return None;
    }
    let mut out = source.to_vec();
    for (s, e, r) in edits.iter().rev() {
        out.splice(*s..*e, r.chars());
    }
    Some(out)
}

/// At most two children: the cursors, and the cursors with the invariant pointer locals.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    [false, true].iter().filter_map(|&inline| rewrite(source, name, inline)).filter(|v| v != source).map(|v| (cs(FAMILY), v)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "cursor_counter_offsets.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOOP: &str = "void f(void *arg0) {\n    s32 i;\n    s32 off;\n    void *p;\n    void *q;\n    void *m;\n\n    m = arg0 + 0x40;\n    i = 0;\n    off = 0x74;\n    p = arg0;\n    q = p;\n    do {\n        g(M2C_FIELD(arg0, s32 *, 0) + off, m);\n        M2C_FIELD(p, s32 *, 0x10) = 0;\n        off += 0xC;\n        i += 1;\n        M2C_FIELD(q, s16 *, 0x20) = 1;\n        p += 4;\n        q += 2;\n    } while (i < 4);\n}\n";

    fn texts(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.iter().collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ")).collect()
    }

    #[test]
    fn writes_every_cursor_off_the_counter() {
        let v = texts(LOOP);
        assert_eq!(v.len(), 2, "{v:?}");
        assert_eq!(v[1], "void f(void *arg0) { s32 i; i = 0; do { g(M2C_FIELD(arg0, s32 *, 0) + 0x74 + i * 0xC, arg0 + 0x40); M2C_FIELD(arg0, s32 *, 0x10 + i * 4) = 0; M2C_FIELD(arg0, s16 *, 0x20 + i * 2) = 1; i += 1; } while (i < 4); }");
        assert!(v[0].contains("m = arg0 + 0x40;"), "{}", v[0]);
    }

    #[test]
    fn joins_the_words_of_a_vector_a_call_fills() {
        let src = LOOP.replace("s32 i;", "s32 sp14; f32 sp10; s32 i;").replace("i = 0;", "g(arg0, &sp10); h(M2C_FIELD(arg0, f32 *, 4) + sp10, (sp14 + M2C_FIELD(arg0, f32 *, 8))); i = 0;");
        let v = texts(&src);
        assert!(v[1].contains("f32 sp10[2]; s32 i;") && v[1].contains("g(arg0, sp10); h(M2C_FIELD(arg0, f32 *, 4) + sp10[0], (M2C_FIELD(arg0, f32 *, 8) + sp10[1]));"), "{v:?}");
    }

    #[test]
    fn keeps_the_local_of_a_loaded_base_and_refuses_a_cursor_read_after_its_step() {
        let src = "void f(void *arg0) {\n    s32 i;\n    void *p;\n    p = M2C_FIELD(arg0, void **, 8);\n    i = 0;\n    do {\n        g(M2C_FIELD(p, s32 *, 4), p);\n        p += 0x34;\n        i++;\n    } while (i < 4);\n}\n";
        let v = texts(src);
        assert!(v[0].contains("p = M2C_FIELD(arg0, void **, 8);") && v[0].contains("g(M2C_FIELD(p, s32 *, 4 + i * 0x34), p + i * 0x34);"), "{v:?}");
        assert!(texts(&src.replace("i++;", "h(p); i++;")).iter().all(|c| c.contains("h(p + i * 0x34);")));
        assert!(texts(&src.replace("p += 0x34;\n        i++;", "p += 0x34;\n        h(p);\n        i++;")).is_empty());
        assert!(texts(&src.replace("} while (i < 4);", "} while (M2C_FIELD(p, s32 *, 0) != 0);"))[0].contains("M2C_FIELD(p, s32 *, i * 0x34)"));
        assert!(texts(&src.replace("void *p;", "s32 *p;")).is_empty());
    }
}
