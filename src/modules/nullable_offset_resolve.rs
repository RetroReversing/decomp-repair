//! Rust-only repair: a pointer that is rebased only when it is not null (`p = table; if (p != NULL) { p = *p + base; }`,
//! also with the sum staged in two casts, or in a second integer local m2c seeded with the base), written as a small
//! `static inline` helper called with the table and the base: `p = resolve_entry(table, base);`.
//!
//! The game had the helper. Its arguments are copied into pseudos in order (the table, then the base) before the
//! test, and the result is a pseudo of its own that is copied out at the join. m2c can only write the one variable
//! left after inlining, which loads the base inside the guarded arm or gives the join no copy, and moves the registers
//! of the test around.
//!
//! The loads move down to the call only past assignments of constants, locals and addresses to locals, never past a
//! call or a store. Where m2c seeded the result with the base (`v = base; if (p) { v = *p + v; }`) the child keeps the
//! pointer when it is null, which is what a target that branches over the whole sum does.
//!
//! Children: the helper as a conditional expression, and as an `if` that reassigns its parameter; for each site and,
//! with several sites, for all of them. An address m2c staged in a local beside the guard and read once is also written
//! at its read, and a table read through a work-RAM address also named (`ram_address_symbol_inline`), in the same child.
//!
//! A third helper takes the addresses of the table and the base and reads the base inside `do { } while (0)`: the loop
//! weight makes local-alloc give the base's address the first register, and both addresses are loaded before either is
//! read. The conditional and `if` forms leave the two reads in the other order. Seeded with `v = 0;` first for a result
//! that is not live across another call.
//!
//! The address helper also comes with the offset's load parted from the add (`fenced`): under `-O2` that is what leaves
//! the halfword in the pointer's own register. The test that parts them is a fence, not the game's C. One caller needed
//! the base read plainly and the fence clearing the base instead.
//!
//! An address helper already written (a saved best stepped from this family) whose result is not seeded gets the seed,
//! alone and with the fence: a caller that keeps the rebased pointer across a run of field copies took the seed to put
//! it in a register before the copies' address temporaries (55 to 0 with the fence).
//!
//! The table and the base may both be m2c's fixed-address reads (`p = *(u16 **)0x03000010; if (p) p = *p + *(s32 *)0x03000000;`):
//! the guard is then read in the source with those addresses named. A pointer loaded just before the block that holds the
//! guard (`p = o->m78; if (p != K) { if (p) { p = *p + D; } g(p); }`) is followed to that load, so the helper takes the
//! member's address and the block's test reads the member: `&p` put the local on the stack (a 22-instruction caller: 435 -> 15).
//! A rebased pointer read once, by one load, also comes with that load volatile (`volatile_read`).
//!
//! Measured with a GBA game's `old_agbcc -mthumb-interwork -O2`: a family of small callers went from 100-605 to 20-270 with the value
//! helpers; the address helper took the 20s and a 225 on to 10, and the fence took the 10s to exact.

use super::csource::{blank, find};
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, group, re, Edit};
use super::{cs, ram_address_symbol_inline, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "nullable_offset_resolve",
    families: &["nullable_offset_resolve"],
    needs: &["source", "name"],
    order: 96,
    lanes: &["draft", "beam", "local"],
    archs: &["arm", "thumb"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "nullable_offset_resolve";
const LIMIT: usize = 40;

/// How the helper is written.
#[derive(Clone, Copy, PartialEq)]
enum Form {
    /// Takes the addresses of the table and the base, with the base read weighted as a loop's: seeded or not.
    Weighted(bool),
    /// The address helper with the offset's load parted from the add.
    Fenced(bool),
    /// The address helper with a plain read of the base, and the fence clearing the base instead of the pointer.
    Cleared,
    /// A conditional expression.
    Conditional,
    /// An `if` that reassigns the parameter.
    Guarded,
}
const ELEMENTS: &[&str] = &["u8", "s8", "u16", "s16", "u32", "s32", "char", "short", "int", "unsigned short", "unsigned char", "unsigned int"];

fn text(s: &[char]) -> String {
    s.iter().collect()
}

fn word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn tight(s: &str) -> String {
    s.chars().filter(|c| !c.is_whitespace()).collect()
}

fn ident(s: &str) -> bool {
    !s.is_empty() && s.chars().all(word) && !s.starts_with(|c: char| c.is_ascii_digit())
}

/// The offset of the bracket closing the one that opens `s`.
fn closing(s: &str) -> Option<usize> {
    let mut depth = 0i32;
    for (i, c) in s.char_indices() {
        match c {
            '(' | '{' | '[' => depth += 1,
            ')' | '}' | ']' => {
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

/// `s` without redundant outer parentheses.
fn unwrapped(s: &str) -> &str {
    let mut s = s.trim();
    while s.starts_with('(') && closing(s) == Some(s.len() - 1) {
        s = s[1..s.len() - 1].trim();
    }
    s
}

/// Whether `s` (the inside of a pair of parentheses) names a type.
fn type_name(s: &str) -> bool {
    let s = s.trim();
    let base = s.trim_end_matches(['*', ' ']);
    ELEMENTS.contains(&base) || base == "void" || (base.len() < s.len() && !base.is_empty() && base.split_whitespace().all(ident) && s.ends_with('*'))
}

/// `s` without its outer casts and parentheses.
fn uncast(s: &str) -> &str {
    let mut s = unwrapped(s);
    while s.starts_with('(') {
        let Some(close) = closing(s) else { break };
        if !type_name(&s[1..close]) {
            break;
        }
        s = unwrapped(&s[close + 1..]);
    }
    s
}

/// The two terms of the one top-level `+` in `s`.
fn terms(s: &str) -> Option<(&str, &str)> {
    let mut depth = 0i32;
    let mut at = None;
    let b = s.as_bytes();
    for (i, c) in s.char_indices() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            '+' if depth == 0 => {
                if at.is_some() || b.get(i + 1) == Some(&b'+') {
                    return None;
                }
                at = Some(i);
            }
            _ => {}
        }
    }
    let at = at?;
    Some((s[..at].trim(), s[at + 1..].trim()))
}

/// `lhs = rhs` for a plain identifier `lhs`.
fn assignment(s: &str) -> Option<(&str, &str)> {
    let (l, r) = s.split_once('=')?;
    let l = l.trim();
    (ident(l) && !r.starts_with('=')).then(|| (l, r.trim()))
}

fn mentions(s: &str, name: &str) -> usize {
    s.split(|c: char| !word(c)).filter(|w| *w == name).count()
}

/// An expression a load may move as: no call other than the field macro, no assignment or step.
fn pure(s: &str) -> bool {
    if s.contains("++") || s.contains("--") || s.contains('=') {
        return false;
    }
    let chars: Vec<char> = s.chars().collect();
    let calls = re(r"\b([A-Za-z_]\w*)\s*\(");
    finditer(&calls, &chars, 0, chars.len()).iter().all(|m| text(group(&chars, m, 1)) == "M2C_FIELD")
}

struct Function {
    /// The comment-blanked source of the function, from its name's line to its closing brace.
    own: String,
    /// The comment-blanked source of the whole file.
    whole: String,
}

impl Function {
    /// The declared type of a parameter or local, spaces normalised (`u16 *`).
    fn declared(&self, name: &str) -> Option<String> {
        let chars: Vec<char> = self.own.chars().collect();
        let pattern = re(&format!(
            r"[;{{(,]\s*((?:(?:const|volatile|unsigned|signed|struct|union)\s+)*[A-Za-z_]\w*)((?:\s*\*)+\s*|\s+){name}\s*(?=[;,)=])"
        ));
        finditer(&pattern, &chars, 0, chars.len()).iter().find_map(|m| {
            let base = text(group(&chars, m, 1));
            (!matches!(base.as_str(), "return" | "goto" | "else")).then(|| kind(&base, &text(group(&chars, m, 2))))
        })
    }

    /// The declared type of a file-scope pointer.
    fn external(&self, name: &str) -> Option<String> {
        let chars: Vec<char> = self.whole.chars().collect();
        let pattern = re(&format!(r"\bextern\s+((?:(?:const|volatile|unsigned|signed|struct|union)\s+)*[A-Za-z_]\w*)((?:\s*\*)+\s*|\s+){name}\s*;"));
        finditer(&pattern, &chars, 0, chars.len()).first().map(|m| kind(&text(group(&chars, m, 1)), &text(group(&chars, m, 2))))
    }

    /// The element a pointer expression points at, when it is an integer.
    fn element(&self, expression: &str) -> Option<String> {
        let e = unwrapped(expression);
        let declared = if ident(e) {
            self.declared(e).or_else(|| self.external(e))
        } else {
            let rest = e.strip_prefix('*')?.trim_start();
            let close = closing(rest)?;
            let cast = tight(&rest[1..close]);
            ELEMENTS.iter().find(|t| cast == format!("{}**", tight(t))).map(|t| format!("{t} *"))
        }?;
        let base = declared.strip_suffix('*')?.trim();
        ELEMENTS.contains(&base).then(|| base.to_string())
    }
}

fn kind(base: &str, stars: &str) -> String {
    let base = base.split_whitespace().collect::<Vec<_>>().join(" ");
    let stars = tight(stars);
    if stars.is_empty() { base } else { format!("{base} {stars}") }
}

/// A statement before the guard: its span in the source (with its `;`), and the local it assigns.
struct Before {
    from: usize,
    to: usize,
    lhs: String,
    rhs: String,
}

struct Site {
    /// The span of the whole `if`.
    from: usize,
    to: usize,
    removed: Vec<(usize, usize)>,
    element: String,
    target: String,
    cast: String,
    pointer: String,
    base: String,
    /// Addresses staged in a local beside the guard and read once: the assignment, the read and the address.
    addresses: Vec<((usize, usize), usize, String, String)>,
    /// Reads of the pointer in the test of the block around the guard, written as the load it came from.
    reread: Vec<(usize, usize, String)>,
}

/// The run of plain assignments to locals that ends where the guard starts, nearest first.
fn preceding(f: &Function, clean: &[char], opening: usize, mut at: usize) -> Vec<Before> {
    let mut out = vec![];
    while out.len() < 8 {
        let mut stop = at;
        while stop > opening + 1 && clean[stop - 1].is_whitespace() {
            stop -= 1;
        }
        if stop <= opening + 1 || clean[stop - 1] != ';' {
            break;
        }
        let mut from = stop - 1;
        while from > opening + 1 && !matches!(clean[from - 1], ';' | '{' | '}') {
            from -= 1;
        }
        while clean[from].is_whitespace() {
            from += 1;
        }
        let statement = text(&clean[from..stop - 1]);
        let Some((lhs, rhs)) = assignment(&statement) else { break };
        if f.declared(lhs).is_none() || !pure(rhs) {
            break;
        }
        out.push(Before { from, to: stop, lhs: lhs.to_string(), rhs: rhs.to_string() });
        at = from;
    }
    out
}

/// `(target, base)` of a guarded body that rebases the value `condition` points at.
fn rebased(body: &str, condition: &str) -> Option<(String, String)> {
    let statements: Vec<&str> = body.split(';').map(str::trim).filter(|s| !s.is_empty()).collect();
    match statements.as_slice() {
        [one] => {
            let (target, value) = assignment(one)?;
            let (left, right) = terms(uncast(value))?;
            let read = |t: &str| uncast(t).strip_prefix('*').is_some_and(|p| tight(unwrapped(p)) == tight(condition));
            let base = if read(left) { right } else if read(right) { left } else { return None };
            Some((target.to_string(), uncast(base).to_string()))
        }
        [load, sum] => {
            let (target, value) = assignment(load)?;
            if target != condition || uncast(value).strip_prefix('*').is_none_or(|p| unwrapped(p) != target) {
                return None;
            }
            let (again, value) = assignment(sum)?;
            let (left, right) = terms(uncast(value))?;
            (again == target && uncast(left) == target).then(|| (target.to_string(), uncast(right).to_string()))
        }
        _ => None,
    }
}

/// What `chain[i]` assigns, written without the locals whose own assignments go.
fn standing(chain: &[Before], removed: &[usize], i: usize) -> String {
    let mut value = chain[i].rhs.clone();
    for &j in removed.iter().filter(|&&j| j > i && mentions(&chain[i].rhs, &chain[j].lhs) > 0) {
        let to = standing(chain, removed, j);
        let chars = cs(&value);
        let edits: Vec<Edit> = re(&format!(r"\b{}\b", chain[j].lhs)).find_all(&chars).iter().map(|m| (m[0].unwrap(), m[1].unwrap(), cs(&to))).collect();
        value = text(&edit(&chars, &edits));
    }
    if ident(&value) || value.starts_with('(') && closing(&value) == Some(value.len() - 1) { value } else { format!("({value})") }
}

/// A load just before the block whose first statements are `chain` and the guard at `at`: `target = E; if (.. target ..) {`.
/// Its span, `E`, and the places the block's test reads `target`. Only when nothing outside that block reads the local.
fn outer_load(f: &Function, clean: &[char], opening: usize, end: usize, at: usize, target: &str) -> Option<((usize, usize), String, Vec<(usize, usize, String)>)> {
    let back = |mut i: usize| {
        while i > opening && clean[i - 1].is_whitespace() {
            i -= 1;
        }
        i
    };
    let brace = back(at).checked_sub(1).filter(|&i| i > opening && clean[i] == '{')?;
    let after = text(&clean[brace..end]);
    let stop = brace + after[..closing(&after)?].chars().count() + 1;
    let test_end = back(brace).checked_sub(1).filter(|&i| clean[i] == ')')?;
    let mut depth = 0i32;
    let test = (opening..=test_end).rev().find(|&i| {
        depth += i32::from(clean[i] == ')') - i32::from(clean[i] == '(');
        depth == 0
    })?;
    let word_end = back(test);
    let head = word_end.checked_sub(2).filter(|&i| i > opening && clean[i..word_end] == ['i', 'f'] && !word(clean[i - 1]))?;
    let condition = text(&clean[test..=test_end]);
    if !pure(&["==", "!=", "<=", ">="].iter().fold(condition, |c, op| c.replace(op, "  "))) {
        return None;
    }
    let load = preceding(f, clean, opening, head).into_iter().next().filter(|b| b.lhs == target && mentions(&b.rhs, target) == 0)?;
    let value = uncast(&load.rhs).to_string();
    // Storage that has an address: a member, a field or a dereference.
    let last = value.rfind("->").is_some_and(|i| ident(value[i + 2..].trim()));
    let field = value.strip_prefix("M2C_FIELD").is_some_and(|r| closing(r.trim_start()) == Some(r.trim_start().len() - 1));
    if !(last || field || value.starts_with('*')) {
        return None;
    }
    let inside = mentions(&text(&clean[load.from..stop]), target);
    if mentions(&text(&clean[opening..end]), target) != inside + 1 {
        return None;
    }
    let reads = re(&format!(r"(?<![\w.>]){target}\b"));
    let reread = finditer(&reads, clean, test, test_end).iter().map(|m| (m[0].unwrap(), m[1].unwrap(), format!("({value})"))).collect();
    Some(((load.from, load.to), value, reread))
}

fn site(f: &Function, clean: &[char], opening: usize, end: usize, from: usize) -> Option<Site> {
    let rest = text(&clean[from + 2..end]);
    let skipped = rest.len() - rest.trim_start().len();
    let head = &rest[skipped..];
    if !head.starts_with('(') {
        return None;
    }
    let close = closing(head)?;
    let after = head[close + 1..].trim_start();
    if !after.starts_with('{') {
        return None;
    }
    let brace = closing(after)?;
    if after[brace + 1..].trim_start().starts_with("else") {
        return None;
    }
    let consumed = rest.len() - after.len() + brace + 1;
    let to = from + 2 + rest[..consumed].chars().count();
    let mut condition = unwrapped(&head[1..close]);
    for tail in ["NULL", "0"] {
        if let Some(left) = condition.strip_suffix(tail).map(str::trim_end).and_then(|l| l.strip_suffix("!=")) {
            condition = unwrapped(left);
            break;
        }
    }
    if !pure(condition) {
        return None;
    }
    let (target, mut base) = rebased(&after[1..brace], condition)?;
    if !(ident(base.trim_start_matches('&'))) {
        return None;
    }
    let target_type = f.declared(&target)?;
    let element = f.element(condition)?;
    let chain = preceding(f, clean, opening, from);
    let body = text(&clean[opening..end]);
    let guard: String = text(&clean[from..to]);
    // The nearest assignment of a local in the run, if nothing between it and the guard changes what it read.
    let latest = |name: &str| -> Option<usize> {
        let i = chain.iter().position(|b| b.lhs == name)?;
        chain[..i].iter().all(|later| mentions(&chain[i].rhs, &later.lhs) == 0 && later.lhs != chain[i].lhs).then_some(i)
    };
    // Read nowhere but its declaration, that assignment and the guard.
    let spent = |name: &str, i: usize| -> bool {
        let inside = mentions(&guard, name) + mentions(&text(&clean[chain[i].from..chain[i].to]), name);
        let declarations = usize::from(f.declared(name).is_some());
        mentions(&body, name) <= inside + declarations
    };
    let mut removed = vec![];
    let mut seeded = false;
    // The base: the result itself, seeded with it; a local of its own; or a name that stays.
    if base == target {
        let i = latest(&target)?;
        base = uncast(&chain[i].rhs).to_string();
        if !ident(base.trim_start_matches('&')) || condition == target {
            return None;
        }
        removed.push(i);
        seeded = true;
    } else if let Some(i) = latest(&base) {
        let value = uncast(&chain[i].rhs).to_string();
        if ident(value.trim_start_matches('&')) && spent(&base, i) {
            removed.push(i);
            base = value;
        }
    }
    let mut pointer = condition.to_string();
    let mut outer = None;
    if ident(condition) {
        if condition == target {
            if let Some(i) = latest(&target) {
                let value = chain[i].rhs.clone();
                removed.push(i);
                pointer = value;
            } else if chain.iter().all(|b| b.rhs.strip_prefix('&').unwrap_or(&b.rhs).chars().all(word)) {
                outer = outer_load(f, clean, opening, end, chain.last().map_or(from, |b| b.from), &target);
                if let Some((_, value, _)) = &outer {
                    pointer = value.clone();
                }
            }
        } else if !seeded {
            let i = latest(&target)?;
            if chain[i].rhs != condition {
                return None;
            }
            removed.push(i);
        }
        // A copy the guard tests: follow it to the load, when the copy is all it was for.
        let source = if condition == target { pointer.clone() } else { condition.to_string() };
        if ident(&source) {
            if let Some(i) = latest(&source) {
                let uses = mentions(&body, &source);
                let own: usize = removed.iter().map(|&k: &usize| mentions(&text(&clean[chain[k].from..chain[k].to]), &source)).sum::<usize>()
                    + mentions(&guard, &source)
                    + mentions(&text(&clean[chain[i].from..chain[i].to]), &source)
                    + usize::from(f.declared(&source).is_some());
                if uses <= own && !removed.contains(&i) {
                    removed.push(i);
                    pointer = chain[i].rhs.clone();
                }
            }
        }
    } else {
        // The guard reads the table itself; a local that also took it and is read nowhere else goes.
        for (i, b) in chain.iter().enumerate() {
            if tight(unwrapped(&b.rhs)) == tight(condition) && !removed.contains(&i) && spent(&b.lhs, i) {
                removed.push(i);
            }
        }
    }
    let pointer = unwrapped(&pointer).to_string();
    let typed = f.element(&pointer).is_some_and(|e| e == element);
    let pointer = if typed { pointer } else { format!("({element} *)({pointer})") };
    let result = format!("{element} *");
    let cast = if target_type == result || target_type == "void *" {
        String::new()
    } else {
        format!("({target_type})")
    };
    let mut addresses = vec![];
    for (i, b) in chain.iter().enumerate() {
        let address = b.rhs.strip_prefix('&').is_some_and(ident);
        let declarations = usize::from(f.declared(&b.lhs).is_some());
        if !address || removed.contains(&i) || b.lhs == target || mentions(&body, &b.lhs) != declarations + 2 {
            continue;
        }
        let reads = re(&format!(r"\b{}\b", b.lhs));
        if let Some(read) = finditer(&reads, clean, to, end).first() {
            addresses.push(((b.from, b.to), read[0].unwrap(), b.lhs.clone(), b.rhs.clone()));
        }
    }
    // `x = p; y = x; if (x) ..`: with the first gone, what stays reads the value it had, `y = p`
    let mut reread = vec![];
    for (k, b) in chain.iter().enumerate().filter(|(k, _)| !removed.contains(k)) {
        let begin = b.from + text(&clean[b.from..b.to]).find('=').map_or(0, |i| i + 1);
        for &i in removed.iter().filter(|&&i| i > k) {
            for m in finditer(&re(&format!(r"\b{}\b", chain[i].lhs)), clean, begin, b.to) {
                reread.push((m[0].unwrap(), m[1].unwrap(), standing(&chain, &removed, i)));
            }
        }
    }
    let mut removed: Vec<(usize, usize)> = removed.into_iter().map(|i| (chain[i].from, chain[i].to)).collect();
    if let Some((load, _, reads)) = outer {
        removed.push(load);
        reread.extend(reads);
    }
    Some(Site { from, to, removed, element, target, cast, pointer, base, addresses, reread })
}

/// A statement's span widened to its whole line when it stands alone on it.
fn line(source: &[char], from: usize, to: usize) -> (usize, usize) {
    let mut a = from;
    while a > 0 && matches!(source[a - 1], ' ' | '\t') {
        a -= 1;
    }
    let mut b = to;
    while b < source.len() && matches!(source[b], ' ' | '\t') {
        b += 1;
    }
    if (a == 0 || source[a - 1] == '\n') && source.get(b) == Some(&'\n') {
        return (a, b + 1);
    }
    // It shares its line: what follows moves up to where it stood.
    let mut b = to;
    while b < source.len() && source[b].is_whitespace() {
        b += 1;
    }
    (from, b)
}

/// A value helper already in the source (an earlier child of this family, or one written by hand), rewritten to take
/// the addresses: `(helper span and text, call edits)`.
fn upgraded(source: &[char], clean: &[char], seed: bool) -> Option<Vec<char>> {
    let helper = re(concat!(
        r"static\s+inline\s+(\w+)\s*\*\s*(\w+)\s*\(\s*\1\s*\*\s*(\w+)\s*,\s*[us]32\s+(\w+)\s*\)\s*\{\s*",
        r"(?:return\s+\3\s*\?\s*\(\s*\1\s*\*\s*\)\s*\(\s*(?:\*\3\s*\+\s*\4|\4\s*\+\s*\*\3)\s*\)\s*:\s*\3\s*;",
        r"|if\s*\(\s*\3\s*\)\s*\3\s*=\s*\(\s*\1\s*\*\s*\)\s*\(\s*\*\3\s*\+\s*\4\s*\)\s*;\s*return\s+\3\s*;)\s*\}",
    ));
    let found = finditer(&helper, clean, 0, clean.len()).into_iter().next()?;
    let element = text(group(clean, &found, 1));
    let name = text(group(clean, &found, 2));
    let mut edits: Vec<Edit> = vec![(found[0].unwrap(), found[1].unwrap(), cs(weighted(&element, &name).trim_end()))];
    let calls = re(&format!(r"(?:\b([A-Za-z_]\w*)\s*=\s*)?(?:\(\s*[A-Za-z_]\w*\s*\**\s*\)\s*)?\b{name}\s*\("));
    let mut count = 0;
    for m in finditer(&calls, clean, found[1].unwrap(), clean.len()) {
        let open = m[1].unwrap() - 1;
        let rest = text(&clean[open..]);
        let close = closing(&rest)?;
        let inside = &rest[1..close];
        let (table, base) = split_arguments(inside)?;
        if !ident(base) || !pure(table) {
            return None;
        }
        let from = open + 1;
        let to = open + rest[..close].chars().count();
        edits.push((from, to, cs(&format!("{}, {}", addressed(table, &format!("{element} **")), addressed(base, "u32 *")))));
        if seed {
            let target = m[2].map(|a| text(&clean[a..m[3].unwrap()]))?;
            edits.push((m[0].unwrap(), m[0].unwrap(), cs(&format!("{target} = 0;\n    "))));
        }
        count += 1;
    }
    (count > 0).then(|| edit(source, &edits))
}

/// The guarded sum with the offset read into the pointer first, parted from the add by a test no offset can pass:
/// combine folds the load into the add within a block (`ldrh r1, [r4]` for the target's `ldrh r4, [r4]`), and it only
/// removes the test, by the bits it knows are clear, after the blocks were drawn.
fn fenced(element: &str, pointer: &str, base: &str) -> String {
    format!("if ({pointer}) {{\n        {pointer} = ({element} *)(u32)*{pointer};\n        if ((u32){pointer} & 0x10000) {pointer} = 0;\n        {pointer} = ({element} *)((u32){pointer} + {base});\n    }}")
}

/// Only an unsigned element of at most 16 bits keeps the fence's bit clear.
fn narrow(element: &str) -> bool {
    matches!(element, "u8" | "u16" | "unsigned char" | "unsigned short")
}

/// A guarded sum already in a helper, with the fence.
fn parted(source: &[char], clean: &[char]) -> Option<Vec<char>> {
    let guard = re(r"if\s*\(\s*(\w+)\s*\)\s*(\w+)\s*=\s*\(\s*(\w+)\s*\*\s*\)\s*\(\s*\*(\w+)\s*\+\s*(\w+)\s*\)\s*;");
    let found = finditer(&guard, clean, 0, clean.len()).into_iter().find(|m| {
        let pointer = group(clean, m, 1);
        group(clean, m, 2) == pointer && group(clean, m, 4) == pointer && narrow(&text(group(clean, m, 3)))
    })?;
    let [pointer, element, base] = [1, 3, 5].map(|i| text(group(clean, &found, i)));
    Some(edit(source, &[(found[0].unwrap(), found[1].unwrap(), cs(&fenced(&element, &pointer, &base)))]))
}

/// An address helper already in the source (an earlier child, or a saved best) whose result is assigned to a local
/// that nothing seeds: the same calls with `v = 0;` first. The local is then referenced before the block that holds
/// the call's join, so cse keeps it as the canonical copy of the helper's result (cse.c `make_regs_eqv`), and once flow
/// drops the dead seed it lives in that block alone: local-alloc gives it a register before the block's address
/// temporaries, where the unseeded result is a global pseudo coloured after them. Measured on a GBA game's
/// `old_agbcc -mthumb-interwork -O2` caller that copies twelve words after the rebase: 55 to 10 seeded, and 0 with the
/// fence (`parted`) as well. With `open`, the caller's one-statement `do { } while (0);` fences (an earlier search's
/// weights for the unseeded allocation) are opened in the same child: with the seed and the fence the one around the first copy cost the match (95, 0 opened).
fn reseeded(source: &[char], clean: &[char], open: bool) -> Option<Vec<char>> {
    let helper = re(r"static\s+inline\s+(\w+)\s*\*\s*(\w+)\s*\(\s*\1\s*\*\s*\*\s*\w+\s*,\s*u32\s*\*\s*\w+\s*\)\s*\{");
    let found = finditer(&helper, clean, 0, clean.len()).into_iter().next()?;
    let name = text(group(clean, &found, 2));
    let calls = re(&format!(r"\b([A-Za-z_]\w*)\s*=\s*(?:\(\s*[A-Za-z_]\w*\s*\**\s*\)\s*)?\b{name}\s*\("));
    let mut edits: Vec<Edit> = vec![];
    for m in finditer(&calls, clean, found[1].unwrap(), clean.len()) {
        let target = text(group(clean, &m, 1));
        let at = m[0].unwrap();
        // Only a call that starts its statement, and whose local is not seeded on the statement before.
        let before = tight(&text(&clean[..at]));
        if !(before.ends_with(';') || before.ends_with('{') || before.ends_with('}')) {
            continue;
        }
        if before.ends_with(&format!(";{target}=0;")) || before.ends_with(&format!("{{{target}=0;")) {
            continue;
        }
        edits.push((at, at, cs(&format!("{target} = 0;\n    "))));
    }
    if edits.is_empty() {
        return None;
    }
    if open {
        // After the helper's body: its own weighted read of the base stays.
        let mut depth = 0i32;
        let mut body_end = None;
        for (i, c) in clean.iter().enumerate().skip(found[1].unwrap() - 1) {
            match c {
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        body_end = Some(i + 1);
                        break;
                    }
                }
                _ => {}
            }
        }
        let fences = re(r"do\s*\{\s*([^{};]*;)\s*\}\s*while\s*\(\s*0\s*\)\s*;");
        let opened: Vec<Edit> = finditer(&fences, clean, body_end?, clean.len())
            .iter()
            .filter(|m| edits.iter().all(|(at, _, _)| *at < m[0].unwrap() || *at >= m[1].unwrap()))
            .map(|m| (m[0].unwrap(), m[1].unwrap(), source[m[2].unwrap()..m[3].unwrap()].to_vec()))
            .collect();
        if opened.is_empty() {
            return None;
        }
        edits.extend(opened);
    }
    Some(edit(source, &edits))
}

/// A child whose rebased pointer is read once, by one load, with that load volatile: combine doesn't fold the copy of the
/// helper's result into a volatile load, so the target's extra copy stays. With the fence, 1155 -> 10 in one child for a
/// 32-instruction caller (900 with the fence alone, which a greedy search left for a 755 that leads nowhere).
fn volatile_read(child: &[char], name: &[char], target: &str) -> Option<Vec<char>> {
    let part = view(child, name)?;
    let call = re(&format!(r"\b{target}\s*=\s*(?:\([\w\s]+\**\s*\)\s*)?resolve_entry\d*\s*\("));
    let after = finditer(&call, &part.clean, part.opening, part.end).last()?[1].unwrap();
    if mentions(&text(&part.clean[after..part.end]), target) != 1 {
        return None;
    }
    let cast = re(&format!(r"\*\s*\(\s*([us](?:8|16|32)\s*\*\s*\)\s*\(\s*\(\s*[us]8\s*\*\s*\)\s*{target}\s*\+\s*(?:0[xX][0-9A-Fa-f]+|\d+)\s*\))"));
    let member = re(&format!(r"\b{target}(?=\s*->)"));
    if let Some(m) = finditer(&cast, &part.clean, after, part.end).first() {
        let at = m[2].unwrap();
        return Some(edit(child, &[(at, at, cs("volatile "))]));
    }
    let m = finditer(&member, &part.clean, after, part.end).into_iter().next()?;
    Some(edit(child, &[(m[0].unwrap(), m[1].unwrap(), cs(&format!("((volatile __typeof__(*{target}) *) {target})")))]))
}

/// The two arguments of a call, split at the top-level comma.
fn split_arguments(s: &str) -> Option<(&str, &str)> {
    let mut depth = 0i32;
    let mut at = None;
    for (i, c) in s.char_indices() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            ',' if depth == 0 => {
                if at.is_some() {
                    return None;
                }
                at = Some(i);
            }
            _ => {}
        }
    }
    let at = at?;
    Some((s[..at].trim(), s[at + 1..].trim()))
}

/// The helper that takes the addresses.
fn weighted(element: &str, helper: &str) -> String {
    format!("static inline {element} *{helper}({element} **slot, u32 *anchor) {{\n    {element} *entry;\n    u32 base;\n    entry = *slot;\n    do {{ base = *anchor; }} while (0);\n    if (entry) entry = ({element} *)(*entry + base);\n    return entry;\n}}\n\n")
}

/// The address of `expression`, read through `kind`. A converted pointer is addressed before its conversion.
fn addressed(expression: &str, kind: &str) -> String {
    let inner = uncast(expression);
    if let Some(symbol) = inner.strip_prefix('&') {
        return format!("({kind})&{symbol}");
    }
    let plain = if ident(inner) { inner.to_string() } else { format!("({inner})") };
    format!("({kind})&{plain}")
}

fn rewrite(source: &[char], start: usize, sites: &[&Site], form: Form, unstaged: bool) -> Vec<char> {
    let whole = text(source);
    let mut elements: Vec<&str> = sites.iter().map(|s| s.element.as_str()).collect();
    elements.sort();
    elements.dedup();
    let mut names = vec![];
    let mut helpers = String::new();
    for element in &elements {
        let mut helper = String::from("resolve_entry");
        let mut n = 1;
        while mentions(&whole, &helper) > 0 || names.iter().any(|(_, h)| *h == helper) {
            n += 1;
            helper = format!("resolve_entry{n}");
        }
        let (parameters, body) = match form {
            Form::Weighted(_) | Form::Fenced(_) | Form::Cleared => {
                let written = weighted(element, &helper);
                helpers.push_str(&match form {
                    Form::Fenced(_) => written.replace(&format!("if (entry) entry = ({element} *)(*entry + base);"), &fenced(element, "entry", "base")),
                    Form::Cleared => written
                        .replace("do { base = *anchor; } while (0);", "base = *anchor;")
                        .replace(&format!("if (entry) entry = ({element} *)(*entry + base);"), &fenced(element, "entry", "base").replace("entry = 0;", "base = 0;")),
                    _ => written,
                });
                names.push((*element, helper));
                continue;
            }
            Form::Conditional => (format!("{element} *entry, u32 base"), format!("    return entry ? ({element} *)(*entry + base) : entry;\n")),
            Form::Guarded => (format!("{element} *entry, u32 base"), format!("    if (entry) entry = ({element} *)(*entry + base);\n    return entry;\n")),
        };
        helpers.push_str(&format!("static inline {element} *{helper}({parameters}) {{\n{body}}}\n\n"));
        names.push((*element, helper));
    }
    let mut edits: Vec<Edit> = vec![(start, start, cs(&helpers))];
    for s in sites {
        let helper = &names.iter().find(|(e, _)| *e == s.element).unwrap().1;
        let (table, base) = match form {
            Form::Weighted(_) | Form::Fenced(_) | Form::Cleared => (addressed(&s.pointer, &format!("{} **", s.element)), addressed(&s.base, "u32 *")),
            _ => (s.pointer.clone(), s.base.clone()),
        };
        // A result that dies at the next call keeps the helper's register only when it was set before.
        let seed = if matches!(form, Form::Weighted(true) | Form::Fenced(true)) { format!("{} = 0;\n    ", s.target) } else { String::new() };
        edits.push((s.from, s.to, cs(&format!("{seed}{} = {}{helper}({table}, {base});", s.target, s.cast))));
        for &(a, b) in &s.removed {
            let (a, b) = line(source, a, b);
            edits.push((a, b, vec![]));
        }
        edits.extend(s.reread.iter().map(|(a, b, value)| (*a, *b, cs(value))));
        for ((a, b), read, local, address) in s.addresses.iter().filter(|_| unstaged) {
            let (a, b) = line(source, *a, *b);
            if edits.iter().all(|e| e.0 != a) {
                edits.push((a, b, vec![]));
                edits.push((*read, read + local.len(), cs(address)));
            }
        }
    }
    edit(source, &edits)
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let Some((start, _)) = find(source, name) else {
        return vec![];
    };
    let mut start = start;
    while start > 0 && source[start - 1] != '\n' {
        start -= 1;
    }
    let clean = &part.clean;
    let function = Function { own: format!(";{}", text(&clean[start..part.end])), whole: text(clean) };
    let guards = re(r"\bif\b");
    let sites: Vec<Site> = finditer(&guards, clean, part.opening, part.end)
        .iter()
        .filter_map(|m| site(&function, clean, part.opening, part.end, m[0].unwrap()))
        .collect();
    if sites.is_empty() {
        // Both words read at fixed addresses: the base is storage only once it is named.
        if let Some((_, named)) = ram_address_symbol_inline::variants(source, name).into_iter().next() {
            let found = variants(&named, name);
            if !found.is_empty() {
                return found;
            }
        }
    }
    let mut chosen: Vec<Vec<&Site>> = vec![];
    if sites.len() > 1 {
        // Statements two sites both consumed cannot be removed twice.
        let mut seen = vec![];
        chosen.push(
            sites
                .iter()
                .filter(|s| {
                    let fresh = s.removed.iter().all(|r| !seen.contains(r));
                    if fresh {
                        seen.extend(s.removed.iter().copied());
                    }
                    fresh
                })
                .collect(),
        );
    }
    chosen.extend(sites.iter().map(|s| vec![s]));
    let mut out: Vec<Vec<char>> = vec![];
    let mut loads: Vec<Vec<char>> = vec![];
    for set in &chosen {
        // The address written where it is read comes first: a local staged for it keeps its own register.
        for unstaged in [true, false] {
            if unstaged && set.iter().all(|s| s.addresses.is_empty()) {
                continue;
            }
            // The addresses are only of storage: a base held in a local, or an address itself, stays a value.
            let stored = set.iter().all(|s| !s.base.starts_with('&') && function.declared(&s.base).is_none());
            let short = set.iter().all(|s| narrow(&s.element));
            for form in [Form::Weighted(false), Form::Weighted(true), Form::Fenced(false), Form::Fenced(true), Form::Cleared, Form::Conditional, Form::Guarded] {
                if matches!(form, Form::Weighted(_) | Form::Fenced(_) | Form::Cleared) && !stored || matches!(form, Form::Fenced(_) | Form::Cleared) && !short {
                    continue;
                }
                let child = rewrite(source, start, set, form, unstaged);
                if let (Form::Fenced(true), [site]) = (form, &set[..]) {
                    loads.extend(volatile_read(&child, name, &site.target));
                }
                // A table read through a work-RAM address pays off only once it is named, so both come as one child.
                if let Some((_, named)) = ram_address_symbol_inline::variants(&child, name).into_iter().next() {
                    out.push(named);
                }
                out.push(child);
            }
        }
    }
    out.extend(loads);
    out.extend(parted(source, clean));
    for seed in [false, true] {
        if let Some(child) = upgraded(source, clean, seed) {
            out.extend(parted(&child, &blank(&child)));
            out.push(child);
        }
    }
    for open in [false, true] {
        if let Some(child) = reseeded(source, clean, open) {
            out.extend(parted(&child, &blank(&child)));
            out.push(child);
        }
    }
    out.truncate(LIMIT);
    out.into_iter().map(|child| (cs(FAMILY), child)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "nullable_offset_resolve.variants" => {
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

    const HELPER: &str = "static inline u16 *resolve_entry(u16 *entry, u32 base) {\n    return entry ? (u16 *)(*entry + base) : entry;\n}\n\n";

    #[test]
    fn a_copy_taken_before_the_test_keeps_its_value() {
        let out = children("extern s32 D_BASE;\nvoid f(u16 *a) {\n    u16 *p;\n    u16 *q;\n\n    p = a;\n    q = p;\n    if (p != NULL) {\n        p = D_BASE + (*p);\n    }\n    g(q);\n    h(p);\n}\n");
        assert!(!out.is_empty());
        assert!(out.iter().all(|t| t.contains("    q = a;\n    p = ") && !t.contains("p = a;")), "{}", out[0]);
    }

    #[test]
    fn rebases_a_result_seeded_with_the_base() {
        let out = children("extern s32 D_BASE;\nvoid f(s32 a) {\n    u16 *p;\n    s32 v;\n\n    p = *(u16 **)0x03000010;\n    v = D_BASE;\n    if ((*(u16 **)0x03000010) != NULL) {\n        v = *(*(u16 **)0x03000010) + v;\n    }\n    g((u16 *)v);\n    h(a);\n}\n");
        assert_eq!(out.len(), 14);
        assert!(out[8].contains("    base = *anchor;\n") && out[8].contains("if ((u32)entry & 0x10000) base = 0;"), "{}", out[8]);
        assert!(out[4].contains("        if ((u32)entry & 0x10000) entry = 0;\n"), "{}", out[4]);
        assert!(out[0].contains("v = (s32)resolve_entry((u16 **)&(D_03000010), (u32 *)&D_BASE);") && out[0].contains("extern u16 *D_03000010;"), "{}", out[0]);
        assert!(out[0].contains("    do { base = *anchor; } while (0);\n"), "{}", out[0]);
        assert!(out[2].contains("    v = 0;\n    v = (s32)resolve_entry("), "{}", out[2]);
        assert!(out[10].contains("v = (s32)resolve_entry(D_03000010, D_BASE);"), "{}", out[10]);
        assert_eq!(
            out[11],
            format!("extern s32 D_BASE;\n{HELPER}void f(s32 a) {{\n    u16 *p;\n    s32 v;\n\n    v = (s32)resolve_entry(*(u16 **)0x03000010, D_BASE);\n    g((u16 *)v);\n    h(a);\n}}\n")
        );
        assert!(out[13].contains("    if (entry) entry = (u16 *)(*entry + base);\n    return entry;\n"));
    }

    #[test]
    fn follows_a_copy_past_an_address_stage() {
        let out = children("void f(void) {\n    u16 *q;\n    s32 *s;\n    u16 *t;\n\n    t = D_TABLE;\n    s = &D_OTHER;\n\n    q = t;\n    if (q != NULL) {\n        q = (void *)(*q); q = (void *)((char *)q + (s32)(D_BASE));\n    }\n    g(q, s);\n}\n");
        assert!(out[0].contains("    g(q, &D_OTHER);\n"), "{}", out[0]);
        assert!(out[0].contains("q = resolve_entry((u16 **)&D_TABLE, (u32 *)&D_BASE);"), "{}", out[0]);
        assert_eq!(
            out[12],
            format!("{HELPER}void f(void) {{\n    u16 *q;\n    s32 *s;\n    u16 *t;\n\n    s = &D_OTHER;\n\n    q = resolve_entry((u16 *)(D_TABLE), D_BASE);\n    g(q, s);\n}}\n")
        );
    }

    #[test]
    fn keeps_a_base_read_twice_and_takes_every_site() {
        let out = children("extern u16 *D_TABLE;\nvoid f(Rec *r) {\n    s32 b;\n    u16 *p;\n    u16 *q;\n    p = D_TABLE;\n    b = D_BASE;\n    if (p != NULL) {\n        p = *p + b;\n    }\n    do { q = r->m80;\n    if (q != NULL) {\n        q = *q + b;\n    } } while (0);\n    g(p, q);\n}\n");
        // A base kept in a local has no address to pass.
        assert_eq!(out.len(), 6);
        assert!(out[0].contains("    b = D_BASE;\n    p = resolve_entry(D_TABLE, b);\n    do { q = resolve_entry((u16 *)(r->m80), b); } while (0);\n"), "{}", out[0]);
    }

    #[test]
    fn writes_a_staged_address_at_its_read_and_names_the_table() {
        let out = children("void f(Rec *r) {\n    u16 *p;\n    s32 *cb;\n    u16 *t;\n    t = *(u16 **)0x03000010;\n    cb = &D_CALLBACK;\n    p = t;\n    if (p != NULL) {\n        p = *p + D_BASE;\n    }\n    g(r, p);\n    r->m20 = cb;\n}\n");
        assert_eq!(out.len(), 28);
        assert_eq!(
            out[10],
            format!("{HELPER}extern u16 *D_03000010;\n\nvoid f(Rec *r) {{\n    u16 *p;\n    s32 *cb;\n    u16 *t;\n    p = resolve_entry(D_03000010, D_BASE);\n    g(r, p);\n    r->m20 = &D_CALLBACK;\n}}\n")
        );
    }

    #[test]
    fn rewrites_a_value_helper_to_take_the_addresses() {
        let out = children(&format!("{HELPER}void f(void) {{\n    u16 *x;\n    x = resolve_entry(D_TABLE, D_BASE);\n    g(x);\n}}\n"));
        assert_eq!(out.len(), 4);
        assert!(out[0].contains("        entry = (u16 *)(u32)*entry;\n"), "{}", out[0]);
        assert!(out[1].contains("static inline u16 *resolve_entry(u16 **slot, u32 *anchor) {\n"), "{}", out[1]);
        assert!(out[1].contains("    x = resolve_entry((u16 **)&D_TABLE, (u32 *)&D_BASE);\n"), "{}", out[1]);
        assert!(out[3].contains("    x = 0;\n    x = resolve_entry("), "{}", out[3]);
    }

    #[test]
    fn seeds_an_address_helper_already_written() {
        let helper = weighted("u16", "resolve_entry");
        let body = "void f(Rec *r) {\n    u16 *e;\n\n    e = resolve_entry((u16 **)&D_TABLE, (u32 *)&D_BASE);\n    r->m0 = e->m5C;\n}\n";
        let out = children(&format!("{helper}{body}"));
        assert_eq!(out.len(), 3, "{out:?}");
        // The fence alone, then the seed with the fence, then the seed alone.
        assert!(out[0].contains("if ((u32)entry & 0x10000) entry = 0;") && !out[0].contains("e = 0;"), "{}", out[0]);
        assert!(out[1].contains("if ((u32)entry & 0x10000) entry = 0;") && out[1].contains("    e = 0;\n    e = resolve_entry("), "{}", out[1]);
        assert_eq!(out[2], format!("{helper}{}", body.replace("    e = resolve", "    e = 0;\n    e = resolve")));
        // Already seeded: nothing to add.
        let seeded = body.replace("    e = resolve", "    e = 0;\n    e = resolve");
        assert_eq!(children(&format!("{helper}{seeded}")).len(), 1);
        // A search's one-statement fence in the caller is opened in a child of its own; the helper's weight stays.
        let fenced = body.replace("    r->m0 = e->m5C;\n", "    do { r->m4 = r->m8; } while (0);\n    r->m0 = e->m5C;\n");
        let out = children(&format!("{helper}{fenced}"));
        assert_eq!(out.len(), 5, "{out:?}");
        assert!(out[3].contains("    e = 0;\n") && out[3].contains("    r->m4 = r->m8;\n") && !out[3].contains("do { r->m4"), "{}", out[3]);
        assert!(out[3].contains("if ((u32)entry & 0x10000) entry = 0;") && out[3].contains("do { base = *anchor; } while (0);"), "{}", out[3]);
        assert!(out[4].contains("    e = 0;\n") && !out[4].contains("do { r->m4") && !out[4].contains("0x10000"), "{}", out[4]);
    }

    #[test]
    fn names_a_table_and_a_base_read_at_fixed_addresses() {
        let out = children("void f(Rec *r) {\n    u16 *p;\n\n    p = *(u16 **)0x03000010;\n    if (p != NULL) {\n        p = *p + *(s32 *)0x03000000;\n    }\n    g(r, p);\n}\n");
        assert_eq!(out.len(), 7);
        assert!(out[0].contains("extern s32 D_03000000;\nextern u16 *D_03000010;\n"), "{}", out[0]);
        assert!(out[0].contains("    p = resolve_entry((u16 **)&D_03000010, (u32 *)&D_03000000);\n    g(r, p);\n"), "{}", out[0]);
        // Read once, by one load: that load volatile, with the seed and the fence.
        let out = children("void f(Rec *r) {\n    u16 *p;\n\n    p = *(u16 **)0x03000010;\n    if (p != NULL) {\n        p = *p + *(s32 *)0x03000000;\n    }\n    r->m0 = *(u32 *)((s8 *)p + 0x5C);\n}\n");
        assert_eq!(out.len(), 8);
        assert!(out[7].contains("    p = 0;\n") && out[7].contains("0x10000") && out[7].contains("r->m0 = *(volatile u32 *)((s8 *)p + 0x5C);"), "{}", out[7]);
        // Addresses alone, with no guard, are the other family's.
        assert!(children("void f(void) {\n    g(*(s32 *)0x03000000);\n}\n").is_empty());
    }

    #[test]
    fn follows_a_member_loaded_before_the_block_around_the_guard() {
        let source = "extern u8 D_BASE;\nvoid f(Rec *r) {\n    u16 *p;\n    p = r->m78;\n    if (p != *(s32 *)0x08000640) {\n        if (p != NULL) {\n            p = D_BASE + *p;\n        }\n        g(r, p);\n    }\n}\n";
        let out = children(source);
        assert!(out[0].ends_with("    u16 *p;\n    if ((r->m78) != *(s32 *)0x08000640) {\n        p = resolve_entry((u16 **)&(r->m78), (u32 *)&D_BASE);\n        g(r, p);\n    }\n}\n"), "{}", out[0]);
        assert!(out.iter().all(|t| !t.contains("&p")), "{out:?}");
        // Read after the block, or loaded by a call: the local stays.
        let after = source.replace("        g(r, p);\n    }\n", "    }\n    g(r, p);\n");
        assert!(children(&after)[0].contains("    p = r->m78;\n"));
        assert!(children(&source.replace("r->m78", "h(r)"))[0].contains("    p = h(r);\n"));
    }

    #[test]
    fn fences_no_signed_offset() {
        assert!(children("void f(u32 x) {\n    if (p) p = (s16 *)(*p + D_BASE);\n}\n").is_empty());
        assert_eq!(children("void f(u32 x) {\n    if (p) p = (u16 *)(*p + base);\n}\n").len(), 1);
    }

    #[test]
    fn declines_other_guards() {
        // The load cannot move past a call.
        let out = children("void f(void) {\n    u16 *p;\n    p = D_TABLE;\n    g();\n    if (p != NULL) {\n        p = *p + D_BASE;\n    }\n    g(p);\n}\n");
        assert!(out[5].contains("    p = D_TABLE;\n    g();\n    p = resolve_entry(p, D_BASE);\n"), "{}", out[5]);
        // Another variable takes the sum and keeps its old value when the pointer is null.
        assert!(children("void f(u16 *p, s32 v) {\n    if (p) {\n        v = *p + D_BASE;\n    }\n    g(v);\n}\n").is_empty());
        // An else arm, or no read of the tested pointer.
        assert!(children("void f(u16 *p) {\n    if (p) {\n        p = *p + D_BASE;\n    } else {\n        g(0);\n    }\n}\n").is_empty());
        assert!(children("void f(u16 *p, u16 *q) {\n    if (p) {\n        p = *q + D_BASE;\n    }\n}\n").is_empty());
    }
}
