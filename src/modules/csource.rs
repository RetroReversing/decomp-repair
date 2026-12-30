//! csource.py: find and replace one function in a C or C++ source file (the hub module ~800 others import).
//! Texts are `&[char]` (Python code points); every index is a code-point offset, as in Python.
//! Python's `lru_cache`s on `_blank`, `_code_only` and `find` are the shared parse index's entries (`crate::index`).
//! `ni`/`None` conventions: a function returning `Option<..>` whose doc says "outer `None`" hands over to the Python
//! for arguments Python reads in its own way (negative slice indexes, a condition nested deeper than 100).
use super::{cs, escape, rx};
use crate::pyre::{Regex, MULTILINE};
use crate::scan::{py_isalnum, py_isspace};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::OnceLock;

// ------------------------------------------------------------------------------------------ str helpers (shared)

/// Python `str.strip()` on a slice (a sub-slice, no copy).
pub fn strip(t: &[char]) -> &[char] {
    let mut a = 0;
    let mut b = t.len();
    while a < b && py_isspace(t[a]) { a += 1; }
    while b > a && py_isspace(t[b - 1]) { b -= 1; }
    &t[a..b]
}

/// Positions of unqualified scalar mentions, with the same word boundaries as the repair patterns.
pub fn index_mentions<'a>(clean: &[char], locals: impl Iterator<Item = &'a Vec<char>>) -> HashMap<Vec<char>, Vec<usize>> {
    let mut names: HashMap<_, _> = locals.map(|name| (name.clone(), Vec::new())).collect();
    let word = |c| c == '_' || py_isalnum(c);
    let mut start = 0;
    while start < clean.len() {
        if !word(clean[start]) {
            start += 1;
            continue;
        }
        let end = clean[start..].iter().position(|&c| !word(c)).map_or(clean.len(), |len| start + len);
        if start == 0 || !matches!(clean[start - 1], '.' | '>') {
            if let Some(positions) = names.get_mut(&clean[start..end]) {
                positions.push(start);
            }
        }
        start = end;
    }
    names
}

/// Keep proposal sites distributed when only a prefix can be materialized.
pub fn spread_candidate_indices(count: usize, limit: usize) -> Vec<usize> {
    let take = count.min(limit);
    if count <= 8 || take == 0 {
        return (0..take).collect();
    }
    let mut ordered = vec![0];
    let mut seen = HashSet::from([0]);
    let mut divisions = 2;
    while ordered.len() < take {
        for boundary in (1..divisions).step_by(2) {
            let index = boundary * count / divisions;
            if seen.insert(index) {
                ordered.push(index);
                if ordered.len() == take {
                    break;
                }
            }
        }
        divisions *= 2;
    }
    ordered
}

/// Bound source copies carried through the registry and proposal caches.
pub fn source_output_limit(source: &[char]) -> usize {
    const MAX_SOURCE_BYTES: usize = 16_000_000;
    let source_bytes: usize = source.iter().map(|c| c.len_utf8()).sum();
    (MAX_SOURCE_BYTES / source_bytes.max(1)).max(1)
}

/// `text.rfind(ch, 0, end)` (`end` clipped to the text, as Python clips); -1 when absent.
pub fn rfind_char(t: &[char], ch: char, end: usize) -> isize {
    let end = end.min(t.len());
    for i in (0..end).rev() {
        if t[i] == ch { return i as isize; }
    }
    -1
}

/// `text.rfind(sub, 0, end)` for a non-empty `sub`; -1 when absent.
pub fn rfind_str(t: &[char], sub: &[char], end: usize) -> isize {
    let end = end.min(t.len());
    if sub.len() > end { return -1; }
    for i in (0..=end - sub.len()).rev() {
        if &t[i..i + sub.len()] == sub { return i as isize; }
    }
    -1
}

/// `text.find(ch, start)` (start clipped); -1 when absent.
pub fn find_char(t: &[char], ch: char, start: usize) -> isize {
    for i in start..t.len() {
        if t[i] == ch { return i as isize; }
    }
    -1
}

/// `str.splitlines(True)`: lines keeping their ends; breaks at \n \r \r\n \x0b \x0c \x1c-\x1e \x85    .
pub fn splitlines_keep(t: &[char]) -> Vec<&[char]> {
    let mut out = vec![];
    let (mut start, mut i) = (0, 0);
    while i < t.len() {
        let c = t[i];
        let brk = matches!(c, '\n' | '\r' | '\x0b' | '\x0c' | '\x1c' | '\x1d' | '\x1e' | '\u{85}' | '\u{2028}' | '\u{2029}');
        if brk {
            let mut e = i + 1;
            if c == '\r' && e < t.len() && t[e] == '\n' { e += 1; }
            out.push(&t[start..e]);
            start = e;
            i = e;
        } else {
            i += 1;
        }
    }
    if start < t.len() { out.push(&t[start..]); }
    out
}

/// `str.splitlines()`: the lines without their ends.
pub fn splitlines(t: &[char]) -> Vec<&[char]> {
    splitlines_keep(t).into_iter().map(|l| {
        let mut e = l.len();
        if e > 0 && matches!(l[e - 1], '\n' | '\r' | '\x0b' | '\x0c' | '\x1c' | '\x1d' | '\x1e' | '\u{85}' | '\u{2028}' | '\u{2029}') {
            e -= 1;
            if e > 0 && l[e - 1] == '\r' && l[e] == '\n' { e -= 1; }
        }
        &l[..e]
    }).collect()
}

pub fn starts_at(t: &[char], at: usize, p: &str) -> bool {
    let p = cs(p);
    t.len() >= at + p.len() && t[at..at + p.len()] == p[..]
}

pub fn grp<'a>(t: &'a [char], c: &[Option<usize>], n: usize) -> Option<&'a [char]> {
    match (c[2 * n], c[2 * n + 1]) {
        (Some(a), Some(b)) => Some(&t[a..b]),
        _ => None,
    }
}

/// `re.sub(pattern, repl, text)` for a pattern that never matches empty.
pub fn sub(re: &Regex, t: &[char], repl: &[char]) -> Vec<char> {
    let mut out = vec![];
    let mut at = 0;
    for m in re.find_all(t) {
        let (a, b) = (m[0].unwrap(), m[1].unwrap());
        out.extend_from_slice(&t[at..a]);
        out.extend_from_slice(repl);
        at = b;
    }
    out.extend_from_slice(&t[at..]);
    out
}

// ------------------------------------------------------------------------------------------------------ _blank

/// `_blank(text)`: the same length, comments and string/char literals replaced by spaces (newlines kept), so braces
/// inside them don't count. Mirrors `_COMMENT_OR_STRING.sub(...)`, scanned by hand (alternatives are exclusive on the
/// first character, so the scan is deterministic).
pub fn blank(t: &[char]) -> Vec<char> {
    crate::index::cached(t, "csource.blank", || blank_uncached(t))
}

fn blank_uncached(t: &[char]) -> Vec<char> {
    let mut out = t.to_vec();
    for h in hidden(t) {
        for k in h.start..h.end {
            if t[k] != '\n' { out[k] = ' '; }
        }
    }
    out
}

/// A comment or a string or character literal of the text: what `blank` writes as spaces.
#[derive(Clone, Copy, Debug)]
pub struct Hidden {
    pub start: usize,
    pub end: usize,
    pub comment: bool,
}

/// The comments and literals of `t`, in order. An unterminated one is plain text, as `blank` leaves it.
pub fn hidden(t: &[char]) -> Vec<Hidden> {
    let n = t.len();
    let mut out = vec![];
    let mut i = 0;
    while i < n {
        let c = t[i];
        let mut end: Option<usize> = None;
        if c == '/' && i + 1 < n && t[i + 1] == '/' {
            let mut j = i + 2;
            while j < n && t[j] != '\n' { j += 1; }
            end = Some(j);
        } else if c == '/' && i + 1 < n && t[i + 1] == '*' {
            let mut j = i + 2;
            while j + 1 < n {
                if t[j] == '*' && t[j + 1] == '/' { end = Some(j + 2); break; }
                j += 1;
            }
        } else if c == '"' || c == '\'' {
            let mut j = i + 1;
            while j < n {
                if t[j] == c { end = Some(j + 1); break; }
                if t[j] == '\\' {
                    if j + 1 < n { j += 2; } else { break; }
                } else {
                    j += 1;
                }
            }
        }
        match end {
            Some(e) => {
                out.push(Hidden { start: i, end: e, comment: c == '/' });
                i = e;
            }
            None => i += 1,
        }
    }
    out
}

// -------------------------------------------------------------------------------------------------- stubs

/// `_stub(text, name)`: span of the `INCLUDE_ASM(...)` / `GLOBAL_ASM(...)` / `INCLUDE_RODATA_FN(...)` line for `name`.
pub fn stub(text: &[char], name: &[char]) -> Option<(usize, usize)> {
    let mut p = cs(r#"^[ \t]*(?:#\s*pragma\s+)?(?:INCLUDE_ASM|GLOBAL_ASM|INCLUDE_RODATA_FN)\s*\((?:[^;\n]*["/,\s])"#);
    p.extend(escape(name));
    p.extend(cs(r#"(?:\.s)?["\s]*\)\s*;?[ \t]*\n?"#));
    let re = rx(&[&p], MULTILINE);
    re.search(text, 0).map(|m| (m[0].unwrap(), m[1].unwrap()))
}

/// `is_stub(code)`: True for an asm stub (INCLUDE_ASM / GLOBAL_ASM line) rather than a C definition.
pub fn is_stub(code: &[char]) -> bool {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| rx(&[&cs(r"\s*(?:#\s*pragma\s+)?(?:INCLUDE_ASM|GLOBAL_ASM|INCLUDE_RODATA_FN)\s*\(")], 0));
    re.match_at(code, 0).is_some()
}

/// `_code_only(text)`: `blank(text)` with preprocessor directive lines (and their `\` continuations) blanked too.
pub fn code_only(text: &[char]) -> Vec<char> {
    crate::index::cached(text, "csource.code_only", || code_only_uncached(text))
}

fn code_only_uncached(text: &[char]) -> Vec<char> {
    let clean = blank(text);
    if !clean.contains(&'#') { return clean; }
    let lines = splitlines_keep(&clean);
    let mut continuation = false;
    let mut out: Vec<char> = Vec::with_capacity(clean.len());
    for line in lines {
        if !continuation && !line.contains(&'#') {
            out.extend_from_slice(line);
            continue;
        }
        let mut k = 0;
        while k < line.len() && (line[k] == ' ' || line[k] == '\t') { k += 1; }
        let directive = continuation || (k < line.len() && line[k] == '#');
        continuation = false;
        if directive {
            let mut e = line.len();
            while e > 0 && (line[e - 1] == '\r' || line[e - 1] == '\n') { e -= 1; }
            continuation = e > 0 && line[e - 1] == '\\';
            out.extend(line.iter().map(|&c| if c == '\n' { '\n' } else { ' ' }));
        } else {
            out.extend_from_slice(line);
        }
    }
    out
}

// ------------------------------------------------------------------------------------------ NONMATCH wrappers
// pret and SAT-R style projects write an unmatched function as `NONMATCH("asm/x.inc", void Foo(args)) { draft }
// END_NONMATCH`. No definition was found in it, so a match was appended as a second one and never compiled (a GBA
// game with about 190 such functions). `find` returns the whole wrapper and `get` the draft as plain C.

/// `name.ljust(len(m))` for each `X_LABEL(y)` that means `name` (`sa2__x` or `x` for `SA2_LABEL(x)`): same length.
fn spelled(text: &[char], name: &[char]) -> Vec<char> {
    static RE: OnceLock<Regex> = OnceLock::new();
    if !text.windows(6).any(|w| w.iter().collect::<String>() == "_LABEL") { return text.to_vec(); }
    let re = RE.get_or_init(|| rx(&[&cs(r"\b([A-Za-z0-9]+)_LABEL\s*\(\s*(\w+)\s*\)")], 0));
    sub_with(re, text, |t, m| {
        let whole = &t[m[0].unwrap()..m[1].unwrap()];
        let arg = grp(t, m, 2).unwrap();
        let mut long: Vec<char> = grp(t, m, 1).unwrap().iter().map(|c| c.to_ascii_lowercase()).collect();
        long.extend(cs("__"));
        long.extend_from_slice(arg);
        if (name == arg || name == &long[..]) && name.len() <= whole.len() {
            let mut out = name.to_vec();
            out.resize(whole.len(), ' ');
            out
        } else {
            whole.to_vec()
        }
    })
}

/// One wrapper: its bounds, where its declaration is, the ranges that are the wrapper's and not the function's, and
/// how many `#if`s above it what replaces it must close first.
#[derive(Clone, Debug)]
pub struct Wrapper {
    pub start: usize,
    pub end: usize,
    decl: (usize, usize),
    dropped: Vec<(usize, usize)>,
    pub held: usize,
}

fn conditional_line_rx() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| rx(&[&cs(r"^[ \t]*#[ \t]*(if|ifdef|ifndef|elif|else|endif)\b.*$")], MULTILINE))
}

/// The directives of each `#if ... #endif` of `clean`: (start, end, opens a group, closes it).
fn groups(clean: &[char]) -> Vec<Vec<(usize, usize)>> {
    let (mut stack, mut out): (Vec<Vec<(usize, usize)>>, Vec<Vec<(usize, usize)>>) = (vec![], vec![]);
    for m in conditional_line_rx().find_all(clean) {
        let at = (m[0].unwrap(), m[1].unwrap());
        let kind: String = grp(clean, &m, 1).unwrap().iter().collect();
        if matches!(kind.as_str(), "if" | "ifdef" | "ifndef") {
            stack.push(vec![at]);
        } else if let Some(top) = stack.last_mut() {
            top.push(at);
            if kind == "endif" { out.push(stack.pop().unwrap()); }
        }
    }
    out
}

fn has_code(t: &[char]) -> bool {
    t.iter().any(|c| matches!(c, ';' | '{' | '}'))
}

/// Grow a wrapper over the conditionals it cuts through: a header split between two branches, or an END_NONMATCH
/// inside its own `#if`. Only directives and headers are taken in, never other code; an `#if` above that also holds
/// declarations stays (`held`).
fn cut(clean: &[char], mut start: usize, mut end: usize) -> (usize, usize, Vec<Vec<(usize, usize)>>, usize) {
    let (mut taken, mut held): (Vec<Vec<(usize, usize)>>, usize) = (vec![], 0);
    if conditional_line_rx().search(sl(clean, start, end), 0).is_none() { return (start, end, taken, held); }
    let all = groups(clean);
    let mut grew = true;
    while grew {
        grew = false;
        for group in &all {
            let inside = group.iter().filter(|d| start <= d.0 && d.0 < end).count();
            if inside == 0 || inside == group.len() || taken.contains(group) { continue; }
            let opens = group[0].0;
            let closes = group[group.len() - 1].1;
            let after = find_char(clean, '\n', closes);
            let high = end.max(if after < 0 { clean.len() } else { after as usize + 1 });
            if has_code(sl(clean, end, high)) { continue; }
            if opens < start && has_code(sl(clean, opens, start)) {
                held += 1;
            } else {
                start = start.min(opens);
            }
            end = high;
            grew = true;
            taken.push(group.clone());
        }
    }
    (start, end, taken, held)
}

/// Each NONMATCH wrapper of `text`, in order.
pub fn wrappers(text: &[char]) -> Vec<Wrapper> {
    crate::index::cached(text, "csource.wrappers", || wrappers_uncached(text))
}

fn wrappers_uncached(text: &[char]) -> Vec<Wrapper> {
    static OPEN: OnceLock<Regex> = OnceLock::new();
    static END: OnceLock<Regex> = OnceLock::new();
    static NEXT: OnceLock<Regex> = OnceLock::new();
    let needle = cs("END_NONMATCH");
    if !text.windows(needle.len()).any(|w| w == &needle[..]) { return vec![]; }
    let open = OPEN.get_or_init(|| rx(&[&cs(r"^[ \t]*NONMATCH\s*\(")], MULTILINE));
    let ending = END.get_or_init(|| rx(&[&cs(r"\bEND_NONMATCH\b")], 0));
    let next = NEXT.get_or_init(|| rx(&[&cs(r"\bNONMATCH\s*\(")], 0));
    let (clean, code) = (blank(text), code_only(text));
    let mut out = vec![];
    for m in open.find_all(&code) {
        let (m0, m1) = (m[0].unwrap(), m[1].unwrap());
        let (mut depth, mut comma, mut close) = (0i64, None, None);
        for i in m1 - 1..code.len() {
            let c = code[i];
            depth += (c == '(') as i64 - (c == ')') as i64;
            if depth == 0 { close = Some(i); break; }
            if depth == 1 && c == ',' && comma.is_none() { comma = Some(i); }
        }
        let (Some(comma), Some(close)) = (comma, close) else { continue };
        let Some(finish) = ending.search(&code, close) else { continue };
        let (e0, e1) = (finish[0].unwrap(), finish[1].unwrap());
        if next.search(&code, close).map_or(false, |n| n[0].unwrap() < e0) { continue; }
        let mut keyword = m0;
        while keyword < m1 && py_isspace(code[keyword]) { keyword += 1; }
        let newline = find_char(text, '\n', e1);
        let end = if newline < 0 { text.len() } else { newline as usize + 1 };
        let mut dropped = vec![(keyword, comma + 1), (close, close + 1), (e0, e1)];
        let (start, end, taken, held) = cut(&clean, m0, end);
        for group in &taken {
            dropped.extend(group.iter().copied());
            for pair in group.windows(2) {
                let (a, b) = (pair[0].1, pair[1].0);
                if !(a <= keyword && keyword < b) && !has_code(sl(&clean, a, b)) { dropped.push((a, b)); }
            }
        }
        out.push(Wrapper { start, end, decl: (comma + 1, close), dropped, held });
    }
    out
}

/// `text` with its wrappers written as spaces, leaving plain definitions at the same offsets and lines.
pub fn unwrap(text: &[char]) -> Vec<char> {
    let mut out = text.to_vec();
    for w in wrappers(text) {
        for (a, b) in w.dropped {
            for c in &mut out[a..b.min(text.len())] {
                if *c != '\n' && *c != '\r' { *c = ' '; }
            }
        }
    }
    out
}

/// The definition at `(a, b)` by itself: exactly the text's, or for a wrapper its draft as plain C.
pub fn plain(text: &[char], a: usize, b: usize) -> Vec<char> {
    if wrappers(text).is_empty() { return sl(text, a, b).to_vec(); }
    let un = unwrap(text);
    if sl(&un, a, b) == sl(text, a, b) { return sl(text, a, b).to_vec(); }
    let lines: Vec<&[char]> = sl(&un, a, b).split(|&c| c == '\n').map(|l| {
        let mut e = l.len();
        while e > 0 && py_isspace(l[e - 1]) { e -= 1; }
        &l[..e]
    }).collect();
    let mut out = strip(&lines.join(&'\n')).to_vec();
    out.push('\n');
    out
}

/// What must be written before code that replaces the span `(a, b)`.
pub fn closing(text: &[char], a: usize, b: usize) -> Vec<char> {
    let held = wrappers(text).iter().find(|w| (w.start, w.end) == (a, b)).map_or(0, |w| w.held);
    cs(&"#endif\n".repeat(held))
}

// ---------------------------------------------------------------------------------------------------- find

fn attribute_rx() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| rx(&[&cs(r"\b(?:__attribute__\s*\(\([^()]*(?:\([^()]*\)[^()]*)*\)\)|__declspec\s*\([^()]*(?:\([^()]*\)[^()]*)*\))")], 0))
}

/// `find(text, name)`: `(start, end)` of the definition of `name` (or of its asm stub), `None` when absent. Kept in the text's
/// shared index (`crate::index`): a draft pass asks it about the same function from hundreds of repairs, as Python's `lru_cache` did.
pub fn find(text: &[char], name: &[char]) -> Option<(usize, usize)> {
    let key: String = std::iter::once("csource.find\u{0}").flat_map(|s| s.chars()).chain(name.iter().copied()).collect();
    crate::index::cached(text, &key, || find_wrapped(text, name))
}

/// `find_uncached`, taking a NONMATCH wrapper and a `X_LABEL(y)` spelling of the name into account.
fn find_wrapped(text: &[char], name: &[char]) -> Option<(usize, usize)> {
    let written = spelled(text, name);
    let found = find_uncached(&written, name);
    let found_wrappers = wrappers(text);
    if found_wrappers.is_empty() { return found; }
    let mut last = 0;
    for i in 0..name.len().saturating_sub(1) {
        if name[i] == ':' && name[i + 1] == ':' { last = i + 2; }
    }
    let mut p = cs(r"(?<![\w:~])");
    p.extend(escape(&name[last..]));
    p.extend(cs(r"\s*\("));
    let named = rx(&[&p], 0);
    let code = code_only(&written);
    for w in found_wrappers {
        if named.search(sl(&code, w.decl.0, w.decl.1 + 1), 0).is_some() {
            // a definition of its own before the wrapper wins; one inside it is the wrapper's other header
            return match found {
                Some((a, b)) if b <= w.start => Some((a, b)),
                _ => Some((w.start, w.end)),
            };
        }
    }
    found
}

fn find_uncached(text: &[char], name: &[char]) -> Option<(usize, usize)> {
    static HASHDIR: OnceLock<Regex> = OnceLock::new();
    static KW: OnceLock<Regex> = OnceLock::new();
    static PREV: OnceLock<Regex> = OnceLock::new();
    let hashdir = HASHDIR.get_or_init(|| rx(&[&cs(r"^[ \t]*#[^\n]*")], MULTILINE));
    let kw = KW.get_or_init(|| rx(&[&cs(r"\b(?:for|while|return|if|switch)\b")], 0));
    let prev_ok = PREV.get_or_init(|| rx(&[&cs(r"[\w\s\*&:<>,]+")], 0));
    let clean = code_only(text);
    let n = clean.len();
    let colons = cs("::");
    let simple: Vec<char> = {
        // name.split("::")[-1]
        let mut last = 0;
        let mut i = 0;
        while i + 1 < name.len() {
            if name[i] == ':' && name[i + 1] == ':' { last = i + 2; i += 2; } else { i += 1; }
        }
        name[last..].to_vec()
    };
    let has_colons = name.windows(2).any(|w| w == &colons[..]);
    // Without a `::` anywhere the qualifying group can only match nothing, and trying it at every identifier cost 85,000
    // backtracks a call on a 246,000-character source.
    let pat: Vec<char> = if has_colons || !clean.windows(2).any(|w| w == &colons[..]) {
        let mut p = cs(r"(?<![\w:~])");
        p.extend(escape(name));
        p.extend(cs(r"\s*\("));
        p
    } else {
        let mut p = cs(r"(?<![\w:~])(?:[\w~<>]+::)*");
        p.extend(escape(name));
        p.extend(cs(r"\s*\("));
        p
    };
    let re = rx(&[&pat], 0);
    for m in re.find_all(&clean) {
        let (m0, m1) = (m[0].unwrap(), m[1].unwrap());
        let boundary = (rfind_char(&clean, ';', m0).max(rfind_char(&clean, '{', m0)).max(rfind_char(&clean, '}', m0)) + 1) as usize;
        let prefix = sub(hashdir, &clean[boundary..m0], &[]);
        let prefix = strip(&prefix).to_vec();
        let prefix = sub(attribute_rx(), &prefix, &[' ']);
        if prefix.iter().any(|c| "=()+/!|%".contains(*c)) || kw.search(&prefix, 0).is_some() {
            continue;
        }
        let (mut depth, mut i) = (0i64, m1 - 1);
        while i < n {
            let c = clean[i];
            depth += (c == '(') as i64 - (c == ')') as i64;
            i += 1;
            if depth == 0 { break; }
        }
        let mut j = i;
        while j < n && py_isspace(clean[j]) { j += 1; }
        if j < n && clean[j] == ';' { continue; }
        while j < n && clean[j] != '{' {
            let nxt = find_char(&clean, ';', j);
            let brace = find_char(&clean, '{', j);
            if brace == -1 { j = n; break; }
            if nxt == -1 || brace < nxt { j = brace as usize; break; }
            if clean[j..nxt as usize].iter().any(|c| "(){}=".contains(*c)) { j = n; break; }
            j = nxt as usize + 1;
        }
        if j >= n || clean[j] != '{' { continue; }
        let line_start = (rfind_char(&clean, '\n', m0) + 1) as usize;
        let mut start = line_start.max(boundary);
        let head = strip(&clean[start..m0]);
        if ["#", "return", "if", "else"].iter().any(|p| starts_at(head, 0, p)) { continue; }
        let mut prev_end: isize = if start == line_start { start as isize - 1 } else { -1 };
        while prev_end > 0 {
            let prev_start = (rfind_char(&clean, '\n', prev_end as usize) + 1) as usize;
            let prev = strip(&clean[prev_start..prev_end as usize]);
            let ends_bad = matches!(prev.last(), Some(';' | '}' | '{' | ')'));
            let full = prev_ok.match_at(prev, 0).map_or(false, |c| c[1] == Some(prev.len()));
            if !prev.is_empty() && !ends_bad && prev[0] != '#' && full {
                start = prev_start;
                prev_end = prev_start as isize - 1;
            } else {
                break;
            }
        }
        let (mut depth, mut k) = (0i64, n);
        for idx in j..n {
            match clean[idx] {
                '{' => depth += 1,
                '}' => depth -= 1,
                _ => continue,
            }
            if depth == 0 { k = idx + 1; break; }
        }
        if k < text.len() && text[k] == '\n' { k += 1; }
        return Some((start, k));
    }
    stub(text, &simple)
}

fn structor_rx() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| rx(&[&cs(r"(?<![\w:~])((?:\w+::)*?(\w+))::(~?)\2\s*\(")], 0))
}

/// `structor(text)`: the C++ constructor or destructor `text` defines (`CFoo::CFoo`, `CFoo::~CFoo`) when exactly one.
pub fn structor(text: &[char]) -> Option<Vec<char>> {
    let clean = blank(text);
    let mut found: BTreeSet<Vec<char>> = BTreeSet::new();
    for m in structor_rx().find_all(&clean) {
        let mut name = grp(&clean, &m, 1).unwrap().to_vec();
        name.extend(cs("::"));
        name.extend_from_slice(grp(&clean, &m, 3).unwrap());
        name.extend_from_slice(grp(&clean, &m, 2).unwrap());
        found.insert(name);
    }
    let defined: Vec<&Vec<char>> = found.iter().filter(|n| find(text, n).is_some() && !is_stub(&get(text, n).unwrap_or_default())).collect();
    if defined.len() == 1 { Some(defined[0].clone()) } else { None }
}

fn marker_rx() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| rx(&[&cs(r"//\s*(?:FUNCTION|STUB|TEMPLATE|SYNTHETIC|LIBRARY|GLOBAL|VTABLE|STRING|LINE):")], 0))
}

pub fn ends_with(t: &[char], p: &str) -> bool {
    let p = cs(p);
    t.len() >= p.len() && t[t.len() - p.len()..] == p[..]
}

/// `comment_above(text, start)`: where the comment right above the definition (at `start`, a line's start) begins.
/// Python slicing is mirrored for `start` past the end; `start < 0` simply returns `start` (the loop never runs).
pub fn comment_above(text: &[char], start: isize) -> isize {
    let mut at = start;
    let n = text.len() as isize;
    while at > 0 {
        let atc = at.min(n) as usize;
        let prev = (rfind_char(text, '\n', (at - 1) as usize) + 1) as usize;
        let line = if prev <= atc { strip(&text[prev..atc]) } else { &text[0..0] };
        if starts_at(line, 0, "//") && marker_rx().match_at(line, 0).is_none() {
            at = prev as isize;
        } else if ends_with(line, "*/") {
            let opens = rfind_str(text, &cs("/*"), at as usize);
            if opens >= 0 {
                let ls = (rfind_char(text, '\n', opens as usize) + 1) as usize;
                if strip(&text[ls..opens as usize]).is_empty() {
                    at = ls as isize;
                    continue;
                }
            }
            break;
        } else {
            break;
        }
    }
    at
}

/// `marker_above(text, at)`: where the reccmp annotation on the line right above `at` begins, or `at` without one.
pub fn marker_above(text: &[char], at: isize) -> isize {
    if at <= 0 { return at; }
    let atc = (at as usize).min(text.len());
    let prev = (rfind_char(text, '\n', (at - 1) as usize) + 1) as usize;
    let line = if prev <= atc { strip(&text[prev..atc]) } else { &text[0..0] };
    if marker_rx().match_at(line, 0).is_some() { prev as isize } else { at }
}

/// `get(text, name)`: the source of the function (or its stub), `None` when absent.
pub fn get(text: &[char], name: &[char]) -> Option<Vec<char>> {
    find(text, name).map(|(a, b)| plain(text, a, b))
}

/// `replace(text, name, code)`: `code` in place of the function (or stub); appended when the function is absent.
pub fn replace(text: &[char], name: &[char], code: &[char]) -> Vec<char> {
    let mut c = if wrappers(code).is_empty() { code.to_vec() } else { plain(code, 0, code.len()) };
    while c.first() == Some(&'\n') { c.remove(0); }
    while c.last() == Some(&'\n') { c.pop(); }
    c.push('\n');
    match find(text, name) {
        None => {
            let mut e = text.len();
            while e > 0 && text[e - 1] == '\n' { e -= 1; }
            let mut out = text[..e].to_vec();
            out.extend(cs("\n\n"));
            out.extend(c);
            out
        }
        Some((a, b)) => {
            let mut out = text[..a].to_vec();
            out.extend(closing(text, a, b));
            out.extend(c);
            out.extend_from_slice(&text[b..]);
            out
        }
    }
}

// ------------------------------------------------------------------------- which `#if` branch the build leaves out

/// `at_file_scope(text, at)`: True when `at` isn't inside a block of code (only `namespace` / `extern "C"` blocks open).
/// Outer `None`: `at < 0` (Python slices from the end).
pub fn at_file_scope(text: &[char], at: isize) -> Option<bool> {
    if at < 0 { return None; }
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| rx(&[&cs(r"(?<![\w:])(?:extern|namespace(?:\s+[\w:]+)?)\s*$")], 0));
    let clean = blank(&text[..(at as usize).min(text.len())]);
    let (mut opened, mut last): (Vec<bool>, usize) = (vec![], 0);
    for (i, &c) in clean.iter().enumerate() {
        match c {
            '{' => opened.push(re.search(&clean[last..i], 0).is_some()),
            '}' => { opened.pop(); }
            ';' => {}
            _ => continue,
        }
        last = i + 1;
    }
    Some(opened.iter().all(|&b| b))
}

/// `opens_body(text, span, name)` (= `_python_opens_body`): True when what `find()` found at `span` is `name`'s own
/// definition. Outer `None`: a span that is not `0 <= a <= b <= len(text)`.
pub fn opens_body(text: &[char], span: (isize, isize), name: &[char]) -> Option<bool> {
    let (a, b) = span;
    if a < 0 || b < a || b as usize > text.len() { return None; }
    let clean = blank(&spelled(text, name)[a as usize..b as usize]);
    let mut simple_start = 0;
    let mut i = 0;
    while i + 1 < name.len() {
        if name[i] == ':' && name[i + 1] == ':' { simple_start = i + 2; i += 2; } else { i += 1; }
    }
    let mut p = cs(r"(?<![\w~])");
    p.extend(escape(&name[simple_start..]));
    p.extend(cs(r"\s*\("));
    let re = rx(&[&p], 0);
    let Some(m) = re.search(&clean, 0) else { return Some(false) };
    let n = clean.len();
    let (mut depth, mut i) = (0i64, m[1].unwrap() - 1);
    while i < n {
        depth += (clean[i] == '(') as i64 - (clean[i] == ')') as i64;
        i += 1;
        if depth == 0 { break; }
    }
    let brace = find_char(&clean, '{', i);
    Some(brace >= 0 && !clean[i..brace as usize].contains(&';'))
}

fn conditional_rx() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| rx(&[&cs(r"^[ \t]*#[ \t]*(if|ifdef|ifndef|elif|else|endif)\b(.*)$")], MULTILINE))
}

/// `_conditionals(text, pos)`: `(line number, directive, condition)` of each conditional line above `pos` (`pos >= 0`).
pub fn conditionals(text: &[char], pos: usize) -> Vec<(usize, String, Vec<char>)> {
    let clean = blank(&text[..pos.min(text.len())]);
    let mut out = vec![];
    for m in conditional_rx().find_all(&clean) {
        let s = m[0].unwrap();
        let line = clean[..s].iter().filter(|&&c| c == '\n').count() + 1;
        out.push((line, grp(&clean, &m, 1).unwrap().iter().collect(), strip(grp(&clean, &m, 2).unwrap()).to_vec()));
    }
    out
}

/// `condition_names(text, pos)`: the macros the conditional lines above `pos` test, sorted. Outer `None`: `pos < 0`.
pub fn condition_names(text: &[char], pos: isize) -> Option<BTreeSet<Vec<char>>> {
    if pos < 0 { return None; }
    static RE: OnceLock<Regex> = OnceLock::new();
    let ident = RE.get_or_init(|| rx(&[&cs(r"[A-Za-z_]\w*")], 0));
    let mut out = BTreeSet::new();
    for (_, kind, cond) in conditionals(text, pos as usize) {
        if kind == "else" || kind == "endif" { continue; }
        for m in ident.find_all(&cond) {
            let w = &cond[m[0].unwrap()..m[1].unwrap()];
            if w != cs("defined").as_slice() { out.insert(w.to_vec()); }
        }
    }
    Some(out)
}

/// A three-valued condition: `Some(true)`, `Some(false)`, `None` (can't be told).
pub type Tri = Option<bool>;

pub fn either(a: Tri, b: Tri) -> Tri {
    if a == Some(true) || b == Some(true) { Some(true) } else if a.is_none() || b.is_none() { None } else { Some(false) }
}
pub fn both(a: Tri, b: Tri) -> Tri {
    if a == Some(false) || b == Some(false) { Some(false) } else if a.is_none() || b.is_none() { None } else { Some(true) }
}
pub fn negated(a: Tri) -> Tri { a.map(|x| !x) }

pub fn decimal_value(c: char) -> u32 {
    if c.is_ascii() { return c as u32 - '0' as u32; }
    let cp = c as u32;
    for &(lo, hi) in crate::unicode_tables::DECIMAL.iter() {
        if cp >= lo && cp <= hi { return (cp - lo) % 10; }
    }
    0
}

const MAX_NEST: usize = 100;

/// `_condition(cond, undefined)`: an `#if`'s condition as True / False / None. Outer `None`: out of domain (nesting
/// deeper than 100, where Python may hit its recursion limit).
pub fn condition(cond: &[char], undefined: &BTreeSet<Vec<char>>) -> Option<Tri> {
    static TOK: OnceLock<Regex> = OnceLock::new();
    let re = TOK.get_or_init(|| rx(&[&cs(r"\s*(defined\b|[A-Za-z_]\w*|\d+[uUlL]*|&&|\|\||!|\(|\))")], 0));
    let mut tokens: Vec<Vec<char>> = vec![];
    let mut at = 0;
    while at < cond.len() {
        match re.match_at(cond, at) {
            None => {
                return if !strip(&cond[at..]).is_empty() { Some(None) } else { parse(&tokens, undefined) };
            }
            Some(m) => {
                tokens.push(grp(cond, &m, 1).unwrap().to_vec());
                at = m[1].unwrap();
            }
        }
    }
    parse(&tokens, undefined)
}

fn is_ident(t: &[char]) -> bool {
    !t.is_empty() && (t[0].is_ascii_alphabetic() || t[0] == '_') && t.iter().all(|&c| crate::unicode::isword(c))
}

struct Parser<'a> {
    tokens: &'a [Vec<char>],
    pos: usize,
    undefined: &'a BTreeSet<Vec<char>>,
    depth: usize,
    overflow: bool,
}

impl Parser<'_> {
    fn take(&mut self, t: &str) -> bool {
        if self.pos < self.tokens.len() && self.tokens[self.pos] == cs(t) {
            self.pos += 1;
            true
        } else {
            false
        }
    }
    fn atom(&mut self) -> Tri {
        if self.take("!") {
            self.depth += 1;
            if self.depth > MAX_NEST { self.overflow = true; return None; }
            let v = self.atom();
            self.depth -= 1;
            return negated(v);
        }
        if self.take("(") {
            self.depth += 1;
            if self.depth > MAX_NEST { self.overflow = true; return None; }
            let v = self.either();
            self.depth -= 1;
            return if self.take(")") { v } else { None };
        }
        if self.pos >= self.tokens.len() { return None; }
        let tok = self.tokens[self.pos].clone();
        self.pos += 1;
        if tok == cs("defined") {
            let paren = self.take("(");
            if self.pos >= self.tokens.len() || !is_ident(&self.tokens[self.pos]) { return None; }
            let name = self.tokens[self.pos].clone();
            self.pos += 1;
            if paren && !self.take(")") { return None; }
            return if self.undefined.contains(&name) { Some(false) } else { None };
        }
        if crate::unicode::isdecimal(tok[0]) {
            let digits: Vec<char> = tok.iter().copied().filter(|&c| crate::unicode::isdecimal(c)).collect();
            return Some(digits.iter().any(|&c| decimal_value(c) != 0));
        }
        if self.undefined.contains(&tok) { Some(false) } else { None }
    }
    fn both(&mut self) -> Tri {
        let mut v = self.atom();
        while self.take("&&") {
            let b = self.atom();
            v = both(v, b);
        }
        v
    }
    fn either(&mut self) -> Tri {
        let mut v = self.both();
        while self.take("||") {
            let b = self.both();
            v = either(v, b);
        }
        v
    }
}

/// `_parse(tokens, undefined)`. Outer `None`: nesting too deep.
fn parse(tokens: &[Vec<char>], undefined: &BTreeSet<Vec<char>>) -> Option<Tri> {
    let mut p = Parser { tokens, pos: 0, undefined, depth: 0, overflow: false };
    let v = p.either();
    if p.overflow { return None; }
    Some(if p.pos == tokens.len() { v } else { None })
}

/// One open conditional branch: `(line, whether it's taken, whether a branch of its #if was taken before)`.
pub type Branch = (usize, Tri, Tri);

/// `_branches(text, pos, undefined)`: the conditional branches open at `pos`. Outer `None`: out of domain.
pub fn branches(text: &[char], pos: usize, undefined: &BTreeSet<Vec<char>>) -> Option<Vec<Branch>> {
    let mut stack: Vec<Branch> = vec![];
    for (n, kind, cond) in conditionals(text, pos) {
        match kind.as_str() {
            "if" | "ifdef" | "ifndef" => {
                let v = match kind.as_str() {
                    "if" => condition(&cond, undefined)?,
                    "ifdef" => if undefined.contains(&cond) { Some(false) } else { None },
                    _ => if undefined.contains(&cond) { Some(true) } else { None },
                };
                stack.push((n, v, v));
            }
            "elif" if !stack.is_empty() => {
                let taken = stack.last().unwrap().2;
                let v = both(negated(taken), condition(&cond, undefined)?);
                *stack.last_mut().unwrap() = (n, v, either(taken, v));
            }
            "else" if !stack.is_empty() => {
                let top = stack.last().unwrap().2;
                *stack.last_mut().unwrap() = (n, negated(top), Some(true));
            }
            "endif" => { stack.pop(); }
            _ => {}
        }
    }
    Some(stack)
}

/// `hidden_by(text, pos, undefined)`: `(line number, the directive)` of the branch that leaves the code at `pos` out of
/// the build. Outer `None`: out of domain (`pos < 0`, a condition nested too deep).
pub fn hidden_by(text: &[char], pos: isize, undefined: &BTreeSet<Vec<char>>) -> Option<Option<(usize, Vec<char>)>> {
    if pos < 0 { return None; }
    let lines = splitlines(text);
    for (n, value, _) in branches(text, pos as usize, undefined)? {
        if value == Some(false) {
            return Some(Some((n, strip(lines[n - 1]).to_vec())));
        }
    }
    Some(None)
}

/// `surely_compiled(text, pos, undefined)`. Outer `None`: out of domain.
pub fn surely_compiled(text: &[char], pos: isize, undefined: &BTreeSet<Vec<char>>) -> Option<bool> {
    if pos < 0 { return None; }
    Some(branches(text, pos as usize, undefined)?.iter().all(|b| b.1 == Some(true)))
}

/// True when the statement that starts at `at` is the unbraced body of an `if (..)`, `for (..)`, `while (..)`, `switch (..)`,
/// `else` or `do`: only that one statement is controlled, so a rewrite may neither join the next statement to it, nor move it,
/// nor put a second one beside it without braces. `clean` is blanked text (`blank`).
pub fn unbraced_body(clean: &[char], at: usize) -> bool {
    let Some(last) = clean[..at].iter().rposition(|&c| !py_isspace(c)) else { return false };
    let mut end = last + 1;
    if clean[last] == ')' {
        let mut depth = 0i64;
        let Some(open) = (0..=last).rev().find(|&i| {
            depth += (clean[i] == ')') as i64 - (clean[i] == '(') as i64;
            depth == 0
        }) else {
            return false;
        };
        end = open;
        while end > 0 && py_isspace(clean[end - 1]) {
            end -= 1;
        }
    }
    let start = clean[..end].iter().rposition(|&c| !(py_isalnum(c) || c == '_')).map_or(0, |i| i + 1);
    let word: String = clean[start..end].iter().collect();
    match clean[last] {
        ')' => matches!(word.as_str(), "if" | "for" | "while" | "switch"),
        _ => matches!(word.as_str(), "else" | "do"),
    }
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let set = |x: &str| -> BTreeSet<Vec<char>> { items(x).into_iter().map(text).collect() };
    let span = |r: Option<(usize, usize)>| opt(r, |(x, y)| tuple(&[x.to_string(), y.to_string()]));
    Some(match name {
        "csource._blank" => s(&blank(&text(a[0]))),
        "csource._code_only" => s(&code_only(&text(a[0]))),
        "csource._stub" => span(stub(&text(a[0]), &text(a[1]))),
        "csource.is_stub" => b(is_stub(&text(a[0]))),
        "csource.find" => span(find(&text(a[0]), &text(a[1]))),
        "csource.structor" => opt(structor(&text(a[0])), |v| s(&v)),
        "csource.comment_above" => i(comment_above(&text(a[0]), int(a[1]))),
        "csource.marker_above" => i(marker_above(&text(a[0]), int(a[1]))),
        "csource.get" => opt(get(&text(a[0]), &text(a[1])), |v| s(&v)),
        "csource.replace" => s(&replace(&text(a[0]), &text(a[1]), &text(a[2]))),
        "csource.at_file_scope" => match at_file_scope(&text(a[0]), int(a[1])) { Some(v) => b(v), None => "ni".into() },
        "csource.opens_body" => {
            let sp = items(a[1]);
            match opens_body(&text(a[0]), (int(sp[0]), int(sp[1])), &text(a[2])) { Some(v) => b(v), None => "ni".into() }
        }
        "csource.condition_names" => match condition_names(&text(a[0]), int(a[1])) {
            Some(v) => wire_set(&v.into_iter().collect::<Vec<_>>(), |x| s(x)),
            None => "ni".into(),
        },
        "csource._condition" => match condition(&text(a[0]), &set(a[1])) {
            Some(v) => opt(v, b),
            None => "ni".into(),
        },
        "csource.hidden_by" => match hidden_by(&text(a[0]), int(a[1]), &set(a[2])) {
            Some(v) => opt(v, |(n, d)| tuple(&[n.to_string(), s(&d)])),
            None => "ni".into(),
        },
        "csource.surely_compiled" => match surely_compiled(&text(a[0]), int(a[1]), &set(a[2])) { Some(v) => b(v), None => "ni".into() },
        _ => return None,
    })
}

/// `re.sub(pattern, f, text)` with a function replacement: `f(text, captures)` gives each match's replacement.
pub fn sub_with(re: &Regex, t: &[char], mut f: impl FnMut(&[char], &[Option<usize>]) -> Vec<char>) -> Vec<char> {
    let mut out = vec![];
    let mut at = 0;
    for m in re.find_all(t) {
        let (a, b) = (m[0].unwrap(), m[1].unwrap());
        out.extend_from_slice(&t[at..a]);
        out.extend(f(t, &m));
        at = b;
    }
    out.extend_from_slice(&t[at..]);
    out
}

/// Python slice `t[a:b]` for non-negative `a`, `b` (clipped; empty when `a >= b`).
pub fn sl(t: &[char], a: usize, b: usize) -> &[char] {
    let (a, b) = (a.min(t.len()), b.min(t.len()));
    if a >= b { &t[0..0] } else { &t[a..b] }
}

#[cfg(test)]
mod find_cache_tests {
    use super::*;

    /// The remembered answers are per text: the same name in another text (a candidate with a line added) is looked up again.
    #[test]
    fn find_answers_each_text_on_its_own() {
        let a = cs("int f(void) {\n    return 1;\n}\n");
        let b = cs("int g;\nint f(void) {\n    return 1;\n}\n");
        let first = find(&a, &cs("f"));
        assert_eq!(first, find_uncached(&a, &cs("f")));
        assert_eq!(find(&b, &cs("f")), find_uncached(&b, &cs("f")));
        assert_ne!(find(&a, &cs("f")), find(&b, &cs("f")));
        assert_eq!(find(&a, &cs("f")), first);
        assert_eq!(find(&a, &cs("h")), None);
    }
}

#[cfg(test)]
mod nonmatch_tests {
    use super::*;

    fn found(text: &str, name: &str) -> Option<String> {
        find(&cs(text), &cs(name)).map(|(a, b)| cs(text)[a..b].iter().collect())
    }
    fn got(text: &str, name: &str) -> String {
        get(&cs(text), &cs(name)).unwrap().iter().collect()
    }
    fn placed(text: &str, name: &str, code: &str) -> String {
        replace(&cs(text), &cs(name), &cs(code)).iter().collect()
    }

    const WRAPPED: &str = "int before(void) { return 1; }\n\nNONMATCH(\"asm/a.inc\", void sub_1(int *p))\n{\n    if (*p) {\n        *p = 0;\n    }\n}\nEND_NONMATCH\n\nint after(void) { return 2; }\n";

    #[test]
    fn a_wrapper_is_found_whole_read_as_plain_c_and_replaced_whole() {
        let span = found(WRAPPED, "sub_1").unwrap();
        assert!(span.starts_with("NONMATCH(") && span.ends_with("END_NONMATCH\n"), "{span}");
        let code = got(WRAPPED, "sub_1");
        assert!(code.starts_with("void sub_1(int *p)\n{") && !code.contains("NONMATCH"), "{code}");
        let out = placed(WRAPPED, "sub_1", "void sub_1(int *p)\n{\n    *p = 0;\n}");
        assert_eq!(out, "int before(void) { return 1; }\n\nvoid sub_1(int *p)\n{\n    *p = 0;\n}\n\nint after(void) { return 2; }\n");
        // the wrapper sent back is written as plain C
        assert!(!placed(WRAPPED, "sub_1", &span).contains("asm/a.inc"));
        assert_eq!(found(WRAPPED, "nothing"), None);
    }

    #[test]
    fn a_header_split_between_branches_and_a_label_macro() {
        let text = "#if (GAME == 1)\nNONMATCH(\"asm/c.inc\",\n         u32 SA2_LABEL(sub_2)(int a))\n#else\nu32 SA2_LABEL(sub_2)(int a)\n#endif\n{\n    return a;\n}\nEND_NONMATCH\nint keep;\n";
        for name in ["sa2__sub_2", "sub_2"] {
            let code = got(text, name);
            assert!(!code.contains('#') && !code.contains("NONMATCH") && code.matches("sub_2").count() == 1, "{code}");
            assert_eq!(placed(text, name, "u32 f(int a) { return a; }"), "u32 f(int a) { return a; }\nint keep;\n");
        }
        assert!(found("u32 SA2_LABEL(sub_3)(void)\n{\n}\n", "sa2__sub_3").is_some());
    }

    #[test]
    fn an_if_that_also_holds_declarations_stays_and_is_closed_first() {
        let text = "#if (GAME == 1)\nextern int x;\nNONMATCH(\"asm/a.inc\", void a(void))\n#else\nvoid a(void)\n#endif\n{\n    b();\n}\n#if (GAME == 1)\nEND_NONMATCH\n#endif\nint keep;\n";
        assert_eq!(placed(text, "a", "void a(void) {}"), "#if (GAME == 1)\nextern int x;\n#endif\nvoid a(void) {}\nint keep;\n");
    }
}

#[cfg(test)]
mod find_tests {
    use super::*;

    /// A source with no `::` is searched with a plainer pattern; one with it still finds the qualified definition.
    #[test]
    fn a_definition_is_found_with_and_without_a_qualifier() {
        let text = |s: &str| s.chars().collect::<Vec<char>>();
        let plain = text("int g(int);\n\nint f(int a) {\n    return g(a);\n}\n");
        let definition = |t: &[char]| find_uncached(t, &text("f")).map(|(a, b)| t[a..b].iter().collect::<String>().trim_end().to_string());
        assert_eq!(definition(&plain).as_deref(), Some("int f(int a) {\n    return g(a);\n}"));
        let qualified = text("int g(int);\n\nint Obj::f(int a) {\n    return g(a);\n}\n");
        assert_eq!(definition(&qualified).as_deref(), Some("int Obj::f(int a) {\n    return g(a);\n}"));
    }
}
