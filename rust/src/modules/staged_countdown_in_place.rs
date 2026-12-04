//! Rust-only repair: a countdown read into locals before its test, written as a test and step of the field itself.
//!
//! m2c, and the searches that grow from its draft, hold a timer in a local: `t = F; if (t != 0) { F = t - 1; return; }
//! G = t;`, sometimes through a chain of copies (`k = F; do { c = k; t = c; ...`). The game's source was
//! `if (F != 0) { F--; return; } G = 0;`: the compiler itself makes the copy of the loaded value it compares and reuses
//! as the known zero afterwards, and it puts that copy in the register a local of ours does not get.
//!
//! The child reads `F` in the test, steps it in place, drops the copy statements and writes every later read of a copy
//! as `0`. That keeps the program: the arm leaves the function, so the code after it runs only with every copy zero.
//! Where the copies opened a block (`do {`, `{`) between the load and the test, the first child puts the test above
//! it: on the measured function that is the exact one (kept inside the `do` it scores 150).
//!
//! Measured with a GBA game's `old_agbcc -mthumb-interwork -O2`: a 20-instruction leaf whose only row was `cmp r1, #0`
//! for the target's `cmp r2, #0` (no library child improved it) went 5 -> 0.

use super::integer_repair_support::view;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "staged_countdown_in_place",
    families: &["staged_countdown_in_place"],
    needs: &["source", "name"],
    order: 97,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "staged_countdown_in_place";
const LIMIT: usize = 4;

type Edit = (usize, usize, String);

fn word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn text(s: &[char]) -> String {
    s.iter().collect()
}

fn squeeze(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// `s` without any whitespace, to compare two spellings of one lvalue.
fn tight(s: &str) -> String {
    s.chars().filter(|c| !c.is_whitespace()).collect()
}

/// The width in bits of an integer type name.
fn width(kind: &str) -> Option<u32> {
    match squeeze(kind).as_str() {
        "s8" | "u8" | "char" | "signed char" | "unsigned char" => Some(8),
        "s16" | "u16" | "short" | "signed short" | "unsigned short" => Some(16),
        "s32" | "u32" | "int" | "signed" | "unsigned" | "signed int" | "unsigned int" | "long" | "unsigned long" => {
            Some(32)
        }
        _ => None,
    }
}

/// The index of the bracket closing the one at `open`.
fn closing(s: &[char], open: usize) -> Option<usize> {
    let (left, right) = match s.get(open)? {
        '(' => ('(', ')'),
        '{' => ('{', '}'),
        _ => return None,
    };
    let mut depth = 0i32;
    for (i, &c) in s.iter().enumerate().skip(open) {
        if c == left {
            depth += 1;
        } else if c == right {
            depth -= 1;
            if depth == 0 {
                return Some(i);
            }
        }
    }
    None
}

fn ident(s: &str) -> bool {
    !s.is_empty() && s.chars().all(word) && !s.starts_with(|c: char| c.is_ascii_digit())
}

/// `s` without leading integer casts of at least `least` bits and without parentheses around all of it; `None` when a
/// cast narrows the value.
fn peel(s: &str, least: u32) -> Option<String> {
    let mut s = s.trim().to_string();
    loop {
        let chars: Vec<char> = s.chars().collect();
        if chars.first() != Some(&'(') {
            return Some(s);
        }
        let end = closing(&chars, 0)?;
        let inner = text(&chars[1..end]);
        if end + 1 == chars.len() {
            s = inner.trim().to_string();
        } else if let Some(bits) = width(&inner) {
            if bits < least {
                return None;
            }
            s = text(&chars[end + 1..]).trim().to_string();
        } else {
            return Some(s);
        }
    }
}

fn occurrences(s: &[char], name: &str) -> Vec<usize> {
    let n: Vec<char> = name.chars().collect();
    (0..s.len())
        .filter(|&i| {
            s[i..].starts_with(&n)
                && (i == 0 || (!word(s[i - 1]) && s[i - 1] != '.' && !(s[i - 1] == '>' && i > 1 && s[i - 2] == '-')))
                && !s.get(i + n.len()).is_some_and(|&c| word(c))
        })
        .collect()
}

fn skip_back(s: &[char], mut at: usize) -> usize {
    while at > 0 && s[at - 1].is_whitespace() {
        at -= 1;
    }
    at
}

fn skip(s: &[char], mut at: usize) -> usize {
    while at < s.len() && s[at].is_whitespace() {
        at += 1;
    }
    at
}

fn word_before(s: &[char], at: usize) -> String {
    let end = skip_back(s, at);
    let mut from = end;
    while from > 0 && word(s[from - 1]) {
        from -= 1;
    }
    text(&s[from..end])
}

/// The one integer type every declaration `T name` (optionally `T *name`, with `star`) in `s` gives, and where the
/// plain local declarations `T name;` are.
fn declarations(s: &[char], name: &str, star: bool) -> Option<(u32, Vec<(usize, usize)>)> {
    let mut found: Option<u32> = None;
    let mut spans = vec![];
    for at in occurrences(s, name) {
        let after = s.get(skip(s, at + name.chars().count())).copied();
        if !matches!(after, Some(';' | ',' | ')' | '[' | '=')) {
            continue;
        }
        let mut end = skip_back(s, at);
        if star {
            if end == 0 || s[end - 1] != '*' {
                continue;
            }
            end = skip_back(s, end - 1);
        }
        let mut from = end;
        while from > 0 && (word(s[from - 1]) || s[from - 1] == ' ' || s[from - 1] == '\t') {
            from -= 1;
        }
        let mut kind = squeeze(&text(&s[from..end]));
        let external = kind.starts_with("extern ");
        if external {
            kind = kind[7..].to_string();
        }
        if kind.is_empty() || kind == "return" {
            continue;
        }
        let bits = width(&kind)?;
        if found.is_some_and(|seen| seen != bits) {
            return None;
        }
        found = Some(bits);
        if !external && !star && after == Some(';') {
            spans.push((skip(s, from), skip(s, at + name.chars().count()) + 1));
        }
    }
    found.map(|bits| (bits, spans))
}

/// The width of the memory an lvalue reads, when it is a side-effect free integer lvalue.
fn memory_width(whole: &[char], lvalue: &str) -> Option<u32> {
    let lvalue = lvalue.trim();
    if lvalue.contains("++") || lvalue.contains("--") || lvalue.contains('=') || lvalue.contains("volatile") {
        return None;
    }
    let chars: Vec<char> = lvalue.chars().collect();
    for i in 0..chars.len() {
        if chars[i] == '(' {
            let name = word_before(&chars, i);
            if !name.is_empty() && name != "M2C_FIELD" {
                return None;
            }
        }
    }
    if let Some(rest) = lvalue.strip_prefix("M2C_FIELD(") {
        let inner: Vec<char> = format!("({rest}").chars().collect();
        if closing(&inner, 0) != Some(inner.len() - 1) {
            return None;
        }
        let mut depth = 0;
        let mut cuts = vec![];
        for (i, &c) in inner.iter().enumerate() {
            match c {
                '(' => depth += 1,
                ')' => depth -= 1,
                ',' if depth == 1 => cuts.push(i),
                _ => {}
            }
        }
        if cuts.len() != 2 {
            return None;
        }
        let kind = squeeze(&text(&inner[cuts[0] + 1..cuts[1]]));
        return width(kind.strip_suffix('*')?.trim());
    }
    if let Some(rest) = lvalue.strip_prefix('*') {
        let rest = rest.trim();
        if ident(rest) {
            return declarations(whole, rest, true).map(|d| d.0);
        }
        let chars: Vec<char> = rest.chars().collect();
        if chars.first() != Some(&'(') {
            return None;
        }
        let end = closing(&chars, 0)?;
        let kind = squeeze(&text(&chars[1..end]));
        // The rest must be one operand: a name or one parenthesised address.
        let operand: Vec<char> = text(&chars[end + 1..]).trim().chars().collect();
        let single = ident(&text(&operand)) || (operand.first() == Some(&'(') && closing(&operand, 0) == Some(operand.len() - 1));
        return if single { width(kind.strip_suffix('*')?.trim()) } else { None };
    }
    if ident(lvalue) {
        return declarations(whole, lvalue, false).map(|d| d.0);
    }
    // `p->member` or `a.member`: every member declared under that name agrees.
    let at = lvalue.rfind("->").map(|i| i + 2).or_else(|| lvalue.rfind('.').map(|i| i + 1))?;
    let member = lvalue[at..].trim();
    if !ident(member) || lvalue.contains(['+', '*', '&', '|', '?']) && !lvalue.starts_with('(') {
        return None;
    }
    declarations(whole, member, false).map(|d| d.0)
}

/// `name = value` as a whole statement.
fn assignment(statement: &str) -> Option<(&str, &str)> {
    let at = statement.find('=')?;
    let (left, right) = (statement[..at].trim(), &statement[at + 1..]);
    (ident(left) && !right.starts_with('=')).then(|| (left, right.trim()))
}

struct Chain {
    locals: Vec<String>,
    lvalue: String,
    bits: u32,
    /// The copy statements.
    spans: Vec<(usize, usize)>,
}

/// Walk back from the `if` at `at` through `x = y;` copies to the memory read the tested local holds.
fn chain(clean: &[char], opening: usize, at: usize, tested: &str) -> Option<Chain> {
    let mut locals = vec![tested.to_string()];
    let mut spans = vec![];
    let mut wanted = tested.to_string();
    let mut end = at;
    loop {
        end = skip_back(clean, end);
        if end <= opening + 1 {
            return None;
        }
        match clean[end - 1] {
            '{' => {
                let before = skip_back(clean, end - 1);
                if word_before(clean, before) == "do" {
                    end = before - 2;
                } else if before > 0 && matches!(clean[before - 1], ';' | '{' | '}') {
                    end = before;
                } else {
                    return None;
                }
                continue;
            }
            ';' => {}
            _ => return None,
        }
        let mut from = end - 1;
        while from > opening + 1 && !matches!(clean[from - 1], ';' | '{' | '}') {
            from -= 1;
        }
        from = skip(clean, from);
        let statement = text(&clean[from..end - 1]);
        let (left, right) = assignment(&statement)?;
        if left != wanted {
            return None;
        }
        spans.push((from, end));
        end = from;
        let plain = peel(right, 8)?;
        let local = ident(&plain) && declarations(&clean[opening..], &plain, false).is_some_and(|d| !d.1.is_empty());
        if local {
            if locals.contains(&plain) {
                return None;
            }
            locals.push(plain.clone());
            wanted = plain;
            continue;
        }
        let bits = memory_width(clean, &plain)?;
        // Every copy is at least as wide as the memory, and no cast on the way narrows it.
        for (from, end) in &spans {
            let statement = text(&clean[*from..*end - 1]);
            let (left, right) = assignment(&statement)?;
            if declarations(&clean[opening..], left, false)?.0 < bits {
                return None;
            }
            peel(right, bits)?;
        }
        if locals.iter().any(|l| !occurrences(&plain.chars().collect::<Vec<_>>(), l).is_empty()) {
            return None;
        }
        return Some(Chain { locals, lvalue: plain, bits, spans });
    }
}

/// The tested local of `v`, `v != 0` or `0 != v`, casts and parentheses allowed.
fn tested(condition: &str) -> Option<String> {
    let c = peel(condition, 8)?;
    let side = if let Some(left) = c.strip_suffix('0').map(str::trim_end).and_then(|l| l.strip_suffix("!=")) {
        left.to_string()
    } else if let Some(right) = c.strip_prefix('0').map(str::trim_start).and_then(|r| r.strip_prefix("!=")) {
        right.to_string()
    } else {
        c
    };
    let name = peel(&side, 8)?;
    ident(&name).then_some(name)
}

/// The in-place step for `lvalue = v - K` (or `+ K`), `v` a copy of it.
fn step(statement: &str, found: &Chain, lvalue_text: &str) -> Option<String> {
    let chars: Vec<char> = statement.chars().collect();
    let mut depth = 0;
    let at = (0..chars.len()).find(|&i| {
        match chars[i] {
            '(' => depth += 1,
            ')' => depth -= 1,
            _ => {}
        }
        depth == 0 && chars[i] == '=' && chars.get(i + 1) != Some(&'=') && i > 0 && !"=!<>+-*/&|^".contains(chars[i - 1])
    })?;
    if tight(&text(&chars[..at])) != tight(&found.lvalue) {
        return None;
    }
    let value = peel(&text(&chars[at + 1..]), found.bits)?;
    let v: Vec<char> = value.chars().collect();
    let mut depth = 0;
    let op = (1..v.len()).rev().find(|&i| {
        match v[i] {
            ')' => depth += 1,
            '(' => depth -= 1,
            _ => {}
        }
        depth == 0 && matches!(v[i], '+' | '-')
    })?;
    let source = peel(&text(&v[..op]), found.bits)?;
    if !found.locals.contains(&source) {
        return None;
    }
    let amount = text(&v[op + 1..]).trim().trim_end_matches(['u', 'U']).to_string();
    let plain = amount.strip_prefix("0x").map_or_else(
        || !amount.is_empty() && amount.bytes().all(|b| b.is_ascii_digit()),
        |hex| !hex.is_empty() && hex.bytes().all(|b| b.is_ascii_hexdigit()),
    );
    if !plain {
        return None;
    }
    let target = if lvalue_text.starts_with('*') { format!("({lvalue_text})") } else { lvalue_text.to_string() };
    Some(if amount == "1" {
        format!("{target}{}{};", v[op], v[op])
    } else {
        format!("{target} {}= {amount};", v[op])
    })
}

/// Every later read of the copies written as `0`; `None` when one of them is not a plain read or reassignment.
fn zeros(clean: &[char], from: usize, end: usize, found: &Chain) -> Option<Vec<Edit>> {
    let mut edits = vec![];
    let region = &clean[from..end];
    for local in &found.locals {
        let n = local.chars().count();
        let mut replaced_until: Option<usize> = None;
        for at in occurrences(region, local) {
            if replaced_until.is_some_and(|stop| at > stop) {
                break;
            }
            let after = skip(region, at + n);
            let next: String = region[after..region.len().min(after + 3)].iter().collect();
            let assigned = next.starts_with('=') && !next.starts_with("==");
            let compound = ["++", "--", "+=", "-=", "*=", "/=", "%=", "&=", "|=", "^=", "<<=", ">>="]
                .iter()
                .any(|op| next.starts_with(op));
            let before = skip_back(region, at);
            let prefix: String = region[before.saturating_sub(2)..before].iter().collect();
            if compound || prefix == "++" || prefix == "--" {
                return None;
            }
            if prefix.ends_with('&') && !prefix.ends_with("&&") {
                let left = skip_back(region, before - 1);
                if left == 0 || !(word(region[left - 1]) || region[left - 1] == ']') {
                    return None;
                }
            }
            if assigned {
                // A reassignment some path can skip would leave later reads unsure of which value they see.
                let head = text(&region[..at]);
                let chars: Vec<char> = head.chars().collect();
                if ["if", "else", "switch", "case"].iter().any(|k| !occurrences(&chars, k).is_empty())
                    || head.contains('?')
                    || head.contains("&&")
                    || head.contains("||")
                {
                    return None;
                }
                let stop = (at..region.len()).find(|&i| region[i] == ';')?;
                replaced_until = Some(stop);
                continue;
            }
            edits.push((from + at, from + at + n, "0".to_string()));
        }
    }
    Some(edits)
}

/// Whether every block around `at` runs exactly when the code before it does: bare blocks and `do ... while (0)`.
fn straight(clean: &[char], opening: usize, end: usize, at: usize) -> bool {
    let mut open = vec![];
    for i in opening + 1..at {
        match clean[i] {
            '{' => open.push(i),
            '}' => {
                open.pop();
            }
            _ => {}
        }
    }
    open.iter().all(|&brace| {
        let before = skip_back(clean, brace);
        if word_before(clean, before) == "do" {
            let Some(close) = closing(clean, brace) else { return false };
            tight(&text(&clean[close + 1..end.min(close + 24)])).starts_with("while(0)")
        } else {
            matches!(clean[before - 1], ';' | '{' | '}')
        }
    })
}

fn looping(clean: &[char], opening: usize, end: usize) -> bool {
    let body = &clean[opening..end];
    if !occurrences(body, "goto").is_empty() || !occurrences(body, "for").is_empty() {
        return true;
    }
    occurrences(body, "while").into_iter().any(|at| !tight(&text(&body[at..body.len().min(at + 16)])).starts_with("while(0)"))
}

fn rewrite(source: &[char], clean: &[char], opening: usize, end: usize, at: usize) -> Option<Vec<Vec<Edit>>> {
    let paren = skip(clean, at + 2);
    if clean.get(paren) != Some(&'(') || word_before(clean, at) == "else" {
        return None;
    }
    let paren_end = closing(clean, paren)?;
    let name = tested(&text(&clean[paren + 1..paren_end]))?;
    let found = chain(clean, opening, at, &name)?;
    let brace = skip(clean, paren_end + 1);
    if clean.get(brace) != Some(&'{') {
        return None;
    }
    let brace_end = closing(clean, brace)?;
    let first = skip(clean, brace + 1);
    let semi = (first..brace_end).find(|&i| clean[i] == ';')?;
    // The lvalue as the source writes it, from the copy that loads it.
    let (load_from, load_end) = *found.spans.last()?;
    let load = text(&source[load_from..load_end - 1]);
    let written = peel(load.split_once('=')?.1, 8)?;
    if tight(&written) != tight(&found.lvalue) || word_before(source, load_from) == "for" {
        return None;
    }
    let stepped = step(&text(&clean[first..semi]), &found, &written)?;
    let rest: Vec<char> = clean[semi + 1..brace_end].to_vec();
    if found.locals.iter().any(|l| !occurrences(&rest, l).is_empty()) {
        return None;
    }
    let guard: Vec<Edit> = vec![(paren + 1, paren_end, format!("{written} != 0")), (first, semi + 1, stepped)];
    let mut edits: Vec<Edit> = vec![];
    let later = found.locals.iter().any(|l| !occurrences(&clean[brace_end..end], l).is_empty());
    if looping(clean, opening, end) {
        // With loops, the copies may be used nowhere else at all.
        let inside = |i: usize| (load_from..=semi).contains(&i);
        let body = &clean[opening..end];
        let stray = found.locals.iter().any(|l| {
            let (_, spans) = declarations(body, l, false).unwrap_or((0, vec![]));
            occurrences(body, l).into_iter().any(|i| !inside(opening + i) && !spans.iter().any(|s| (s.0..s.1).contains(&i)))
        });
        if stray {
            return None;
        }
    } else if later {
        // The arm leaves the function, so what follows runs only when the value was zero.
        let mut depth = 0;
        let mut starts = vec![brace + 1];
        for i in brace + 1..brace_end {
            match clean[i] {
                '{' => depth += 1,
                '}' => depth -= 1,
                ';' if depth == 0 => starts.push(i + 1),
                _ => {}
            }
        }
        starts.pop();
        let last = skip(clean, *starts.last()?);
        if !text(&clean[last..brace_end]).starts_with("return") || !straight(clean, opening, end, at) {
            return None;
        }
        edits.extend(zeros(clean, brace_end + 1, end, &found)?);
    }
    for &(from, to) in &found.spans {
        let mut line = from;
        while line > 0 && matches!(source[line - 1], ' ' | '\t') {
            line -= 1;
        }
        let mut stop = to;
        if (line == 0 || source[line - 1] == '\n') && source.get(stop) == Some(&'\n') {
            stop += 1;
            edits.push((line, stop, String::new()));
        } else {
            edits.push((from, to, String::new()));
        }
    }
    let mut out = vec![];
    // Blocks opened between the load and the test (`do {`, `{`) go below the test: the load was above them.
    let after = skip(clean, brace_end + 1);
    let leaves_block = !occurrences(&rest, "break").is_empty() || !occurrences(&rest, "continue").is_empty();
    if clean[load_from..at].contains(&'{') && !leaves_block && !text(&clean[after..end.min(after + 4)]).starts_with("else") {
        let inside: Vec<Edit> = guard.iter().map(|(a, b, t)| (a - at, b - at, t.clone())).collect();
        let moved = apply(&source[at..brace_end + 1], inside);
        let mut hoisted: Vec<Edit> = edits
            .iter()
            .map(|(a, b, t)| {
                if !(*a..*b).contains(&load_from) {
                    return (*a, *b, t.clone());
                }
                // The moved test takes the load's place, on a line of its own where the load had one.
                let newline = if source.get(b - 1) == Some(&'\n') { "\n" } else { "" };
                (*a, *b, format!("{}{moved}{newline}", text(&source[*a..load_from])))
            })
            .collect();
        let mut stop = brace_end + 1;
        if source.get(stop) == Some(&'\n') {
            stop += 1;
        }
        let mut line = at;
        while line > 0 && matches!(source[line - 1], ' ' | '\t') {
            line -= 1;
        }
        hoisted.push((if line == 0 || source[line - 1] == '\n' { line } else { at }, stop, String::new()));
        out.push(hoisted);
    }
    edits.extend(guard);
    out.push(edits);
    Some(out)
}

fn apply(source: &[char], mut edits: Vec<Edit>) -> String {
    edits.sort_by_key(|e| e.0);
    let mut out = source.to_vec();
    for (start, stop, new) in edits.into_iter().rev() {
        out.splice(start..stop, new.chars());
    }
    text(&out)
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let (clean, opening, end) = (&part.clean, part.opening, part.end);
    occurrences(&clean[opening..end], "if")
        .into_iter()
        .filter_map(|at| rewrite(source, clean, opening, end, opening + at))
        .flatten()
        .map(|edits| (cs(FAMILY), cs(&apply(source, edits))))
        .take(LIMIT)
        .collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "staged_countdown_in_place.variants" => {
            let v = variants(&super::fmt::text(a[0]), &super::fmt::text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn children(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f")).iter().map(|(_, t)| text(t)).collect()
    }

    #[test]
    fn steps_the_field_and_writes_later_copies_as_zero() {
        let out = children(
            "void f(void *a) {\n    u16 key;\n    s32 t;\n    u16 temp;\n\n    key = M2C_FIELD(a, u16 *, 0xDE);\n    do { temp = key;\n    t = temp;\n    if (t != 0) {\n        M2C_FIELD(a, u16 *, 0xDE) = (u16) (t - 1);\n        return;\n    }\n    M2C_FIELD(a, s32 *, 0x68) = (s32) t;\n    { u8 b; b = M2C_FIELD(a, u8 *, 0xDC); t = -2 & b; M2C_FIELD(a, u8 *, 0xDC) = (u8) t; } } while (0);\n}\n",
        );
        assert_eq!(out.len(), 2);
        let tail = "M2C_FIELD(a, s32 *, 0x68) = (s32) 0;\n    { u8 b; b = M2C_FIELD(a, u8 *, 0xDC); t = -2 & b; M2C_FIELD(a, u8 *, 0xDC) = (u8) t; } } while (0);\n}\n";
        // The test moves above the block the copies opened, where the load was.
        assert_eq!(
            out[0],
            format!("void f(void *a) {{\n    u16 key;\n    s32 t;\n    u16 temp;\n\n    if (M2C_FIELD(a, u16 *, 0xDE) != 0) {{\n        M2C_FIELD(a, u16 *, 0xDE)--;\n        return;\n    }}\n    do {{ \n    {tail}")
        );
        // And stays where it was.
        assert_eq!(
            out[1],
            format!("void f(void *a) {{\n    u16 key;\n    s32 t;\n    u16 temp;\n\n    do {{ \n    if (M2C_FIELD(a, u16 *, 0xDE) != 0) {{\n        M2C_FIELD(a, u16 *, 0xDE)--;\n        return;\n    }}\n    {tail}")
        );
    }

    #[test]
    fn members_pointers_globals_and_other_steps() {
        let out = children(
            "struct R { s16 wait; };\nvoid f(struct R *r) {\n    s32 t;\n    t = r->wait;\n    if (t) {\n        r->wait = t - 4;\n        g();\n    }\n}\n",
        );
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("if (r->wait != 0) {\n        r->wait -= 4;\n        g();"));
        let out = children("void f(u8 *p) {\n    u8 t;\n    t = *p;\n    if (t != 0) {\n        *p = t + 1;\n    }\n}\n");
        assert!(out[0].contains("if (*p != 0) {\n        (*p)++;"));
        let out = children("extern u32 gWait;\nvoid f(void) {\n    u32 t;\n    t = gWait;\n    if (0 != t) {\n        gWait = t - 1;\n    }\n}\n");
        assert!(out[0].contains("gWait--;"));
    }

    #[test]
    fn leaves_values_it_cannot_follow() {
        // The copy is narrower than the memory.
        assert!(children("void f(s32 *p) {\n    u8 t;\n    t = *p;\n    if (t != 0) {\n        *p = t - 1;\n    }\n}\n").is_empty());
        // Later reads, but the arm falls through.
        assert!(children("void f(u8 *p) {\n    s32 t;\n    t = *p;\n    if (t != 0) {\n        *p = t - 1;\n    }\n    g(t);\n}\n").is_empty());
        // The chain sits inside a conditional block the later read escapes.
        assert!(children("void f(u8 *p, s32 c) {\n    s32 t;\n    t = 1;\n    if (c) {\n        t = *p;\n        if (t != 0) {\n            *p = t - 1;\n            return;\n        }\n    }\n    g(t);\n}\n").is_empty());
        // Another statement between the load and the test.
        assert!(children("void f(u8 *p) {\n    s32 t;\n    t = *p;\n    g();\n    if (t != 0) {\n        *p = t - 1;\n    }\n}\n").is_empty());
        // The arm reads the old value again.
        assert!(children("void f(u8 *p) {\n    s32 t;\n    t = *p;\n    if (t != 0) {\n        *p = t - 1;\n        g(t);\n    }\n}\n").is_empty());
    }
}
