//! Rust-only repairs: lengthen a large loop as loop.c counts it, with no change to the code it ends as, by writing each
//! signed halfword factor of a multiplication as an explicit shift-pair sign extension.
//!
//! GCC 2.7.2's loop.c (`move_movables`) moves an invariant only while `threshold * savings * lifetime >= insn_count`,
//! where `insn_count` is every insn between the loop's notes *at loop time*, before combine. A signed halfword read is
//! already three insns there (the `HImode` load and the `ashift`/`ashiftrt` pair `expand` makes of the extension);
//! `((x << 16) >> 16)` on it adds a second shift pair, and `(((int)(unsigned short)x << 16) >> 16)` turns the load
//! into a zero-extending one plus the pair. combine folds both back into the one `lh` the plain read gives, so the
//! final instructions are the same, but the loop is longer while loop.c decides what to move.
//!
//! In a 1,069-instruction N64 draw-list walker (SN GCC 2.7.2 build 0001, `-G0 -mips3 -O2`) the game builds a list
//! lane `list + 0x800` in `$v0` before each store, never hoisted (4 matched sets, lifetime 6, threshold 50 after four
//! moved registers: `50 * 4 * 6 = 1200 >= 1156` real insns, so a plain spelling moves it into a saved register). The
//! 63 camera-matrix factors of its transform macro written this way make the loop 1219 insns and the lane stays,
//! with the table address `&gTable[k]` read in place (the game's `lui $v0`): 150 -> 0 together with undoing a
//! block-local table pointer (`{ FMtx *tbl = gTable; f(&tbl[k]); }` back to `f(&gTable[k])`), which an earlier search
//! had added only to lower the threshold by one more moved register (`loop_body_table_base_local`). Each edit alone
//! leaves 150 (the table pointer still moves) or 5281 (the lane moves), so the pair is one child here.
//!
//! Families:
//! - `halfword_factor_shift_extend`: every `s16`/`short` factor of a `*` in the function and in the file's macros,
//!   both spellings (one child each, all sites at once: the threshold needs the whole count).
//! - `halfword_shift_table_inline`: the same, with every block-local constant-table pointer read in place.
//!
//! Every child is the same program: the factor's type is resolved from the file's declarations (struct members,
//! globals, parameters, locals in scope) and only a value whose type is a signed halfword is rewritten, where both
//! spellings give back exactly that value; an inlined table pointer only ever held the table's address.
use super::csource::blank;
use super::integer_repair_support::view;
use super::{cs, RustRepairMeta};
use std::collections::HashMap;

const FAMILY: &str = "halfword_factor_shift_extend";
const COMBO: &str = "halfword_shift_table_inline";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY, COMBO],
    needs: &["source", "name", "header"],
    order: 97,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;

/// A declared type: the base type's name, pointer depth and array dimensions.
#[derive(Clone, Debug, PartialEq)]
struct Ty {
    base: String,
    ptr: usize,
    dims: usize,
}

const QUALIFIERS: &[&str] = &["const", "volatile", "static", "extern", "register", "auto", "inline"];
const INT_WORDS: &[&str] = &["signed", "unsigned", "short", "int", "long", "char", "float", "double", "void"];
const KEYWORDS: &[&str] = &[
    "return", "goto", "case", "default", "else", "do", "if", "while", "for", "switch", "sizeof", "break", "continue",
    "typedef", "struct", "union", "enum",
];
const HALF: &[&str] = &["s16", "short", "signed short", "short int", "signed short int"];

fn w(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn skip_ws(t: &[char], mut i: usize, hi: usize) -> usize {
    while i < hi && t[i].is_whitespace() {
        i += 1;
    }
    i
}

fn ident_at(t: &[char], i: usize, hi: usize) -> Option<(usize, String)> {
    if i >= hi || !(t[i].is_ascii_alphabetic() || t[i] == '_') {
        return None;
    }
    let mut j = i;
    while j < hi && w(t[j]) {
        j += 1;
    }
    Some((j, st(&t[i..j])))
}

/// The index of the bracket closing the one at `open`.
fn close_of(t: &[char], open: usize, hi: usize) -> Option<usize> {
    let (o, c) = match t[open] {
        '(' => ('(', ')'),
        '[' => ('[', ']'),
        '{' => ('{', '}'),
        _ => return None,
    };
    let mut depth = 0usize;
    for (k, &ch) in t.iter().enumerate().take(hi).skip(open) {
        if ch == o {
            depth += 1;
        } else if ch == c {
            depth -= 1;
            if depth == 0 {
                return Some(k);
            }
        }
    }
    None
}

/// The index of the bracket opening the one that closes at `close`.
fn open_of(t: &[char], close: usize, lo: usize) -> Option<usize> {
    let (o, c) = match t[close] {
        ')' => ('(', ')'),
        ']' => ('[', ']'),
        _ => return None,
    };
    let mut depth = 0usize;
    let mut k = close + 1;
    while k > lo {
        k -= 1;
        if t[k] == c {
            depth += 1;
        } else if t[k] == o {
            depth -= 1;
            if depth == 0 {
                return Some(k);
            }
        }
    }
    None
}

/// Split `t[lo..hi]` at top-level occurrences of `sep` (outside every bracket).
fn split_top(t: &[char], lo: usize, hi: usize, sep: char) -> Vec<(usize, usize)> {
    let mut out = vec![];
    let (mut depth, mut start) = (0i32, lo);
    for (k, &ch) in t.iter().enumerate().take(hi).skip(lo) {
        match ch {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            _ if ch == sep && depth == 0 => {
                out.push((start, k));
                start = k + 1;
            }
            _ => {}
        }
    }
    out.push((start, hi));
    out
}

/// The words of a type prefix, qualifiers dropped: `const unsigned short` -> `unsigned short`.
fn type_words(t: &[char], lo: usize, hi: usize) -> Option<(String, usize)> {
    let mut words: Vec<String> = vec![];
    let mut i = skip_ws(t, lo, hi);
    let mut last = i;
    while let Some((j, word)) = ident_at(t, i, hi) {
        if QUALIFIERS.contains(&word.as_str()) {
            i = skip_ws(t, j, hi);
            last = i;
            continue;
        }
        if word == "struct" || word == "union" || word == "enum" {
            let k = skip_ws(t, j, hi);
            let (j2, tag) = ident_at(t, k, hi)?;
            words.push(format!("{word} {tag}"));
            i = skip_ws(t, j2, hi);
            last = i;
            break;
        }
        let int_word = INT_WORDS.contains(&word.as_str());
        if !words.is_empty() && !(int_word && words.iter().all(|x| INT_WORDS.contains(&x.as_str()))) {
            break;
        }
        words.push(word);
        i = skip_ws(t, j, hi);
        last = i;
        if !int_word {
            break;
        }
    }
    if words.is_empty() {
        return None;
    }
    Some((words.join(" "), last))
}

/// One declarator `**name[a][b]` (initialiser and bit-field width dropped): `(name, Ty)`.
fn declarator(t: &[char], lo: usize, hi: usize, base: &str) -> Option<(String, Ty)> {
    let end = split_top(t, lo, hi, '=')[0].1;
    let end = split_top(t, lo, end, ':')[0].1;
    let mut i = skip_ws(t, lo, end);
    let mut ptr = 0;
    while i < end && (t[i] == '*' || t[i].is_whitespace()) {
        if t[i] == '*' {
            ptr += 1;
        }
        i += 1;
    }
    while let Some((j, word)) = ident_at(t, i, end) {
        if !QUALIFIERS.contains(&word.as_str()) {
            break;
        }
        i = skip_ws(t, j, end);
    }
    let (j, name) = ident_at(t, i, end)?;
    let mut k = skip_ws(t, j, end);
    let mut dims = 0;
    while k < end && t[k] == '[' {
        k = close_of(t, k, end)? + 1;
        dims += 1;
        k = skip_ws(t, k, end);
    }
    if k != end {
        return None; // a function pointer or something else not handled
    }
    Some((name, Ty { base: base.to_string(), ptr, dims }))
}

/// Every aggregate in `t` (`typedef struct {..} Name;`, `struct Tag {..}`), members by name, anonymous members' types
/// named `#anonN`.
fn aggregates(t: &[char]) -> HashMap<String, HashMap<String, Ty>> {
    let mut out: HashMap<String, HashMap<String, Ty>> = HashMap::new();
    let mut anon = 0usize;
    let n = t.len();
    let mut i = 0;
    while i < n {
        let Some((j, word)) = ident_at(t, i, n) else {
            i += 1;
            continue;
        };
        if (i > 0 && w(t[i - 1])) || !(word == "struct" || word == "union") {
            i = j;
            continue;
        }
        let k = skip_ws(t, j, n);
        let (k, tag) = match ident_at(t, k, n) {
            Some((k2, tag)) => (skip_ws(t, k2, n), Some(tag)),
            None => (k, None),
        };
        if k >= n || t[k] != '{' {
            i = j;
            continue;
        }
        let Some(close) = close_of(t, k, n) else { return out };
        // the typedef names after the closing brace, when this is a typedef at the top
        let before: String = st(&t[i.saturating_sub(16)..i]);
        let semi = (close..n).find(|&p| t[p] == ';').unwrap_or(n);
        let mut names: Vec<String> = vec![];
        if let Some(tag) = &tag {
            names.push(format!("{word} {tag}"));
        }
        if before.trim_end().ends_with("typedef") {
            for (a, b) in split_top(t, close + 1, semi, ',') {
                let mut p = skip_ws(t, a, b);
                while p < b && t[p] == '*' {
                    p = skip_ws(t, p + 1, b);
                }
                if let Some((_, name)) = ident_at(t, p, b) {
                    names.push(name);
                }
            }
        }
        let members = members_of(t, k + 1, close, &mut out, &mut anon);
        for name in names {
            out.insert(name, members.clone());
        }
        i = close + 1;
    }
    out
}

fn members_of(
    t: &[char],
    lo: usize,
    hi: usize,
    out: &mut HashMap<String, HashMap<String, Ty>>,
    anon: &mut usize,
) -> HashMap<String, Ty> {
    let mut members = HashMap::new();
    for (a, b) in split_top(t, lo, hi, ';') {
        let a = skip_ws(t, a, b);
        if a >= b {
            continue;
        }
        // a nested aggregate: `struct { ... } name;`
        if let Some((j, word)) = ident_at(t, a, b) {
            if word == "struct" || word == "union" {
                let mut k = skip_ws(t, j, b);
                if let Some((k2, _tag)) = ident_at(t, k, b) {
                    k = skip_ws(t, k2, b);
                }
                if k < b && t[k] == '{' {
                    let Some(close) = close_of(t, k, b) else { continue };
                    *anon += 1;
                    let name = format!("#anon{anon}");
                    let inner = members_of(t, k + 1, close, out, anon);
                    out.insert(name.clone(), inner);
                    for (x, y) in split_top(t, close + 1, b, ',') {
                        if let Some((m, ty)) = declarator(t, x, y, &name) {
                            members.insert(m, ty);
                        }
                    }
                    continue;
                }
            }
        }
        let Some((base, after)) = type_words(t, a, b) else { continue };
        for (x, y) in split_top(t, after, b, ',') {
            if let Some((m, ty)) = declarator(t, x, y, &base) {
                members.insert(m, ty);
            }
        }
    }
    members
}

/// Declarations of variables in `t[lo..hi]` at statement starts: `[(position, name, Ty)]`.
fn declarations(t: &[char], lo: usize, hi: usize, types: &HashMap<String, HashMap<String, Ty>>) -> Vec<(usize, String, Ty)> {
    let mut out = vec![];
    let mut starts = vec![lo];
    for k in lo..hi {
        if matches!(t[k], ';' | '{' | '}') {
            starts.push(k + 1);
        }
    }
    for s in starts {
        let s = skip_ws(t, s, hi);
        let Some((base, after)) = type_words(t, s, hi) else { continue };
        let known = types.contains_key(&base)
            || base.split(' ').all(|x| INT_WORDS.contains(&x))
            || HALF.contains(&base.as_str())
            || is_typedef_int(&base);
        if !known || KEYWORDS.contains(&base.as_str()) {
            continue;
        }
        let Some(semi) = (after..hi).find(|&p| t[p] == ';') else { continue };
        if t[after..semi].iter().any(|&c| c == '(' || c == '{') && !t[after..semi].contains(&'=') {
            continue; // a prototype
        }
        for (x, y) in split_top(t, after, semi, ',') {
            if let Some((name, ty)) = declarator(t, x, y, &base) {
                out.push((s, name, ty));
            }
        }
    }
    out
}

/// The project's fixed-width integer typedef names (`s32`, `u16`, ...).
fn is_typedef_int(base: &str) -> bool {
    let b = base.as_bytes();
    b.len() >= 2 && (b[0] == b's' || b[0] == b'u' || b[0] == b'f') && base[1..].bytes().all(|c| c.is_ascii_digit())
}

/// Parameters of the function whose `(` is at `open`.
fn parameters(t: &[char], open: usize, hi: usize) -> Vec<(String, Ty)> {
    let Some(close) = close_of(t, open, hi) else { return vec![] };
    let mut out = vec![];
    for (a, b) in split_top(t, open + 1, close, ',') {
        if let Some((base, after)) = type_words(t, a, b) {
            if let Some((name, ty)) = declarator(t, after, b, &base) {
                out.push((name, ty));
            }
        }
    }
    out
}

/// The type of the postfix expression `t[a..b]` (an identifier followed by `->m`, `.m` and `[i]`), or `None`.
fn postfix_type(t: &[char], a: usize, b: usize, lookup: &dyn Fn(&str) -> Option<Ty>, types: &HashMap<String, HashMap<String, Ty>>) -> Option<Ty> {
    let (mut i, name) = ident_at(t, a, b)?;
    let mut ty = lookup(&name)?;
    loop {
        i = skip_ws(t, i, b);
        if i >= b {
            return Some(ty);
        }
        if t[i] == '[' {
            let c = close_of(t, i, b)?;
            if ty.dims > 0 {
                ty.dims -= 1;
            } else if ty.ptr > 0 {
                ty.ptr -= 1;
            } else {
                return None;
            }
            i = c + 1;
        } else if t[i] == '.' || (t[i] == '-' && i + 1 < b && t[i + 1] == '>') {
            if t[i] == '.' {
                if ty.ptr != 0 || ty.dims != 0 {
                    return None;
                }
                i += 1;
            } else {
                if ty.ptr + ty.dims != 1 {
                    return None;
                }
                i += 2;
            }
            let k = skip_ws(t, i, b);
            let (j, member) = ident_at(t, k, b)?;
            ty = types.get(&ty.base)?.get(&member)?.clone();
            i = j;
        } else {
            return None;
        }
    }
}

/// The end of the postfix expression starting at the identifier at `a` (`x`, `p->a.b[i][j]`).
fn postfix_end(t: &[char], a: usize, hi: usize) -> Option<usize> {
    let (mut i, _) = ident_at(t, a, hi)?;
    loop {
        let k = skip_ws(t, i, hi);
        if k < hi && t[k] == '[' {
            i = close_of(t, k, hi)? + 1;
        } else if k < hi && t[k] == '.' {
            let m = skip_ws(t, k + 1, hi);
            i = ident_at(t, m, hi)?.0;
        } else if k + 1 < hi && t[k] == '-' && t[k + 1] == '>' {
            let m = skip_ws(t, k + 2, hi);
            i = ident_at(t, m, hi)?.0;
        } else if k < hi && t[k] == '(' {
            return None; // a call
        } else {
            return Some(i);
        }
    }
}

/// The start of the postfix expression ending just before `end` (walking back over `[..]`, `.m`, `->m`).
fn postfix_start(t: &[char], end: usize, lo: usize) -> Option<usize> {
    let mut e = end;
    loop {
        while e > lo && t[e - 1].is_whitespace() {
            e -= 1;
        }
        if e > lo && t[e - 1] == ']' {
            e = open_of(t, e - 1, lo)?;
            continue;
        }
        if e > lo && w(t[e - 1]) {
            let mut s = e;
            while s > lo && w(t[s - 1]) {
                s -= 1;
            }
            if !(t[s].is_ascii_alphabetic() || t[s] == '_') {
                return None;
            }
            let mut p = s;
            while p > lo && t[p - 1].is_whitespace() {
                p -= 1;
            }
            if p > lo && t[p - 1] == '.' {
                e = p - 1;
                continue;
            }
            if p > lo + 1 && t[p - 1] == '>' && t[p - 2] == '-' {
                e = p - 2;
                continue;
            }
            return Some(s);
        }
        return None;
    }
}

/// Whether the `*` at `k` is a binary multiplication (an operand ends right before it).
fn binary_star(t: &[char], k: usize, lo: usize) -> bool {
    let mut p = k;
    while p > lo && t[p - 1].is_whitespace() {
        p -= 1;
    }
    if p == lo {
        return false;
    }
    let c = t[p - 1];
    if c == ')' || c == ']' {
        // `(u32 *)` is a cast, not a product
        if c == ')' {
            if let Some(o) = open_of(t, p - 1, lo) {
                let inner = st(&t[o + 1..p - 1]);
                if type_like(&inner) {
                    return false;
                }
            }
        }
        return true;
    }
    if !w(c) {
        return false;
    }
    let mut s = p;
    while s > lo && w(t[s - 1]) {
        s -= 1;
    }
    let word = st(&t[s..p]);
    if word.chars().next().is_some_and(|x| x.is_ascii_digit()) {
        return true;
    }
    !(KEYWORDS.contains(&word.as_str()) || INT_WORDS.contains(&word.as_str()) || QUALIFIERS.contains(&word.as_str()) || is_type_name(t, s, lo, &word))
}

/// A word that heads a declaration (`FMat *p`): the first word of a statement.
fn is_type_name(t: &[char], s: usize, lo: usize, word: &str) -> bool {
    let mut p = s;
    while p > lo && t[p - 1].is_whitespace() {
        p -= 1;
    }
    (p == lo || matches!(t[p - 1], ';' | '{' | '}' | '(' | ',')) && (is_typedef_int(word) || word.chars().next().is_some_and(|c| c.is_ascii_uppercase()) && !word.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_'))
}

fn type_like(inner: &str) -> bool {
    let words: Vec<&str> = inner.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).filter(|x| !x.is_empty()).collect();
    !words.is_empty()
        && inner.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '*' || c.is_whitespace())
        && words.iter().all(|x| INT_WORDS.contains(x) || QUALIFIERS.contains(x) || is_typedef_int(x) || *x == "struct" || *x == "union" || x.chars().next().is_some_and(|c| c.is_ascii_uppercase()))
}

/// Skip the casts `(T)(T *)` starting at `i`; the position of the operand after them.
fn skip_casts(t: &[char], mut i: usize, hi: usize) -> usize {
    loop {
        i = skip_ws(t, i, hi);
        if i < hi && t[i] == '(' {
            if let Some(c) = close_of(t, i, hi) {
                if type_like(&st(&t[i + 1..c])) {
                    i = c + 1;
                    continue;
                }
            }
        }
        return i;
    }
}

/// The regions the rewrite reads: the function's body and the bodies of the file's `#define`s, `(lo, hi)`.
fn regions(clean: &[char], body: (usize, usize)) -> Vec<(usize, usize, bool)> {
    let mut out = vec![(body.0, body.1, true)];
    let n = clean.len();
    let mut i = 0;
    while i < n {
        let line_end = (i..n).find(|&p| clean[p] == '\n').unwrap_or(n);
        let s = skip_ws(clean, i, line_end);
        if s < line_end && clean[s] == '#' {
            let k = skip_ws(clean, s + 1, line_end);
            if let Some((j, word)) = ident_at(clean, k, line_end) {
                if word == "define" {
                    // the macro runs to the first line not ending in a backslash
                    let mut e = line_end;
                    loop {
                        let mut p = e;
                        while p > s && clean[p - 1].is_whitespace() && clean[p - 1] != '\n' {
                            p -= 1;
                        }
                        if e >= n || p == s || clean[p - 1] != '\\' {
                            break;
                        }
                        e = (e + 1..n).find(|&q| clean[q] == '\n').unwrap_or(n);
                    }
                    let k2 = skip_ws(clean, j, e);
                    if let Some((after_name, _)) = ident_at(clean, k2, e) {
                        let start = if after_name < e && clean[after_name] == '(' { close_of(clean, after_name, e).map_or(e, |c| c + 1) } else { after_name };
                        out.push((start, e, false));
                    }
                    i = e + 1;
                    continue;
                }
            }
        }
        i = line_end + 1;
    }
    out
}

/// The signed halfword factors of products in the function and its file's macros, as source spans.
fn sites(source: &[char], name: &[char], header: &[char]) -> Vec<(usize, usize)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = blank(source);
    let mut context = blank(header);
    context.push('\n');
    context.extend_from_slice(&clean);
    let types = aggregates(&context);
    let body = (part.opening + 1, part.end.saturating_sub(1));
    let body_text = st(&clean[body.0..body.1]);
    if !["do", "while", "for"].iter().any(|k| {
        body_text.match_indices(k).any(|(p, _)| {
            let bytes = body_text.as_bytes();
            (p == 0 || !w(bytes[p - 1] as char)) && bytes.get(p + k.len()).is_none_or(|c| !w(*c as char))
        })
    }) {
        return vec![];
    }
    // globals: declarations outside every function body (depth 0)
    let mut globals: HashMap<String, Ty> = HashMap::new();
    {
        let mut depth = 0i32;
        let mut starts = vec![0usize];
        for (k, &c) in context.iter().enumerate() {
            match c {
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        starts.push(k + 1);
                    }
                }
                ';' if depth == 0 => starts.push(k + 1),
                '\n' if depth == 0 => starts.push(k + 1),
                _ => {}
            }
        }
        for s in starts {
            let end = (s..context.len()).find(|&p| context[p] == ';').unwrap_or(context.len());
            if context[s..end].contains(&'{') || context[s..end].contains(&'#') {
                continue;
            }
            for (_, n, ty) in declarations(&context, s, (end + 1).min(context.len()), &types) {
                globals.entry(n).or_insert(ty);
            }
        }
    }
    let open = (0..part.opening).rev().find(|&p| clean[p] == ')').and_then(|c| open_of(&clean, c, 0));
    let params: HashMap<String, Ty> = open.map(|o| parameters(&clean, o, part.opening).into_iter().collect()).unwrap_or_default();
    let locals = declarations(&clean, body.0, body.1, &types);
    let mut out: Vec<(usize, usize)> = vec![];
    for (lo, hi, in_body) in regions(&clean, body) {
        let lookup = |name: &str, at: usize| -> Option<Ty> {
            if in_body {
                // the nearest declaration before `at` whose block still encloses `at`
                let mut best: Option<Ty> = None;
                for (pos, n, ty) in &locals {
                    if n != name || *pos > at {
                        continue;
                    }
                    let mut depth = 0i32;
                    let mut closed = false;
                    for &c in &clean[*pos..at] {
                        if c == '{' {
                            depth += 1;
                        } else if c == '}' {
                            depth -= 1;
                            if depth < 0 {
                                closed = true;
                                break;
                            }
                        }
                    }
                    if !closed {
                        best = Some(ty.clone());
                    }
                }
                if best.is_some() {
                    return best;
                }
                if let Some(ty) = params.get(name) {
                    return Some(ty.clone());
                }
            }
            globals.get(name).cloned()
        };
        for k in lo..hi {
            if clean[k] != '*' || !binary_star(&clean, k, lo) {
                continue;
            }
            // right operand
            let r = skip_casts(&clean, k + 1, hi);
            if let Some(e) = postfix_end(&clean, r, hi) {
                if postfix_type(&clean, r, e, &|n| lookup(n, k), &types).is_some_and(|ty| ty.ptr == 0 && ty.dims == 0 && HALF.contains(&ty.base.as_str())) {
                    out.push((r, e));
                }
            }
            // left operand
            if let Some(s) = postfix_start(&clean, k, lo) {
                let mut e = k;
                while e > s && clean[e - 1].is_whitespace() {
                    e -= 1;
                }
                if postfix_type(&clean, s, e, &|n| lookup(n, k), &types).is_some_and(|ty| ty.ptr == 0 && ty.dims == 0 && HALF.contains(&ty.base.as_str())) {
                    out.push((s, e));
                }
            }
        }
    }
    out.sort();
    out.dedup();
    out
}

/// Block-local table pointers `{ T *p = TABLE; STATEMENT }` whose only statement reads `p[...]`: the spans to
/// replace and the statement with the table read in place.
fn table_blocks(source: &[char], name: &[char]) -> Vec<(usize, usize, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let (lo, hi) = (part.opening + 1, part.end.saturating_sub(1));
    let mut out = vec![];
    for k in lo..hi {
        if clean[k] != '{' {
            continue;
        }
        let Some(close) = close_of(clean, k, hi) else { continue };
        let parts = split_top(clean, k + 1, close, ';');
        if parts.len() != 3 || !clean[parts[2].0..parts[2].1].iter().all(|c| c.is_whitespace()) {
            continue;
        }
        let (da, db) = parts[0];
        let Some((_, after)) = type_words(clean, da, db) else { continue };
        let eq = split_top(clean, after, db, '=');
        if eq.len() != 2 {
            continue;
        }
        let Some((local, ty)) = declarator(clean, after, eq[0].1, "?") else { continue };
        if ty.ptr != 1 || ty.dims != 0 {
            continue;
        }
        let vs = skip_ws(clean, eq[1].0, eq[1].1);
        let Some((ve, table)) = ident_at(clean, vs, eq[1].1) else { continue };
        if skip_ws(clean, ve, eq[1].1) != eq[1].1 || KEYWORDS.contains(&table.as_str()) {
            continue;
        }
        let (sa, sb) = (skip_ws(clean, parts[1].0, parts[1].1), parts[1].1 + 1);
        let stmt = &clean[sa..sb];
        let mut text: Text = vec![];
        let mut ok = true;
        let mut uses = 0;
        let mut i = 0;
        while i < stmt.len() {
            if let Some((j, word)) = ident_at(stmt, i, stmt.len()) {
                if (i == 0 || !w(stmt[i - 1])) && word == local {
                    let n = skip_ws(stmt, j, stmt.len());
                    if n >= stmt.len() || stmt[n] != '[' || (i > 0 && (stmt[i - 1] == '.' || stmt[i - 1] == '>')) {
                        ok = false;
                        break;
                    }
                    text.extend(table.chars());
                    uses += 1;
                } else {
                    text.extend_from_slice(&source[sa + i..sa + j]);
                }
                i = j;
            } else {
                text.push(source[sa + i]);
                i += 1;
            }
        }
        if ok && uses > 0 {
            out.push((k, close + 1, text));
        }
    }
    out
}

fn apply(source: &[char], edits: &[(usize, usize, Text)]) -> Text {
    let mut e: Vec<&(usize, usize, Text)> = edits.iter().collect();
    e.sort_by(|a, b| b.0.cmp(&a.0));
    let mut text = source.to_vec();
    let mut last = usize::MAX;
    for (a, b, new) in e {
        if *b > last {
            continue; // overlapping: keep the later one
        }
        text.splice(*a..*b, new.iter().copied());
        last = *a;
    }
    text
}

/// `[(family, child)]`.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let found = sites(source, name, header);
    if found.is_empty() {
        return vec![];
    }
    let spellings: [fn(&str) -> String; 2] = [|x| format!("(({x} << 16) >> 16)"), |x| format!("(((int)(unsigned short){x} << 16) >> 16)")];
    let tables = table_blocks(source, name);
    let mut out: Vec<(Text, Text)> = vec![];
    for spell in spellings {
        let edits: Vec<(usize, usize, Text)> = found.iter().map(|&(a, b)| (a, b, cs(&spell(&st(&source[a..b]))))).collect();
        out.push((cs(FAMILY), apply(source, &edits)));
        if !tables.is_empty() {
            // tables inlined first (they hold no factor), then the factors in the rewritten text
            let inlined = apply(source, &tables);
            let again = sites(&inlined, name, header);
            let edits: Vec<(usize, usize, Text)> = again.iter().map(|&(a, b)| (a, b, cs(&spell(&st(&inlined[a..b]))))).collect();
            out.push((cs(COMBO), apply(&inlined, &edits)));
        }
    }
    out.dedup_by(|a, b| a.1 == b.1);
    out.retain(|(_, t)| t.as_slice() != source);
    out
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "halfword_factor_shift_extend.variants" if args.len() == 3 => {
            let header = if args[2] == "none" { vec![] } else { text(args[2]) };
            let children = variants(&text(args[0]), &text(args[1]), &header);
            Some(list(&children, |(family, child)| tuple(&[s(family), s(child)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "typedef struct { s16 m[3][3]; s32 t[3]; } Mat;
typedef union { long m[4][4]; } Big;
typedef struct { s32 pos[3]; Mat view; } Cam;
typedef struct { s32 x, y, z; s16 rx; } Obj;
extern Cam *gCam;
extern Big gTable[];
void use(void *, void *);
#define ROW(o, r) (((o)->x - gCam->pos[0]) * gCam->view.m[r][0] + ((o)->y - gCam->pos[1]) * (s32)gCam->view.m[r][1])
void f(Obj **list, s32 n, Big *out) {
    s32 i;
    s32 sum;
    i = 0;
    do {
        Obj *o = list[i];
        sum = ROW(o, 0) + o->rx * 3 + o->x * 2;
        {
            Big *tbl = gTable;
            use(&tbl[o->z >> 2], out);
        }
    } while (++i < n);
}\n";

    fn run(src: &str) -> Vec<(String, String)> {
        variants(&cs(src), &cs("f"), &[]).into_iter().map(|(f, t)| (st(&f), st(&t))).collect()
    }

    #[test]
    fn extends_every_signed_halfword_factor_and_inlines_the_table() {
        let out = run(SOURCE);
        assert_eq!(out.len(), 4, "{out:#?}");
        let plain = &out[0];
        assert_eq!(plain.0, FAMILY);
        assert!(plain.1.contains("* ((gCam->view.m[r][0] << 16) >> 16)"), "{}", plain.1);
        assert!(plain.1.contains("* (s32)((gCam->view.m[r][1] << 16) >> 16)"), "{}", plain.1);
        assert!(plain.1.contains("((o->rx << 16) >> 16) * 3"), "{}", plain.1);
        // a word member is no halfword, and the table pointer stays in the plain child
        assert!(plain.1.contains("o->x * 2") && plain.1.contains("Big *tbl = gTable;"), "{}", plain.1);
        let combo = &out[1];
        assert_eq!(combo.0, COMBO);
        assert!(combo.1.contains("        use(&gTable[o->z >> 2], out);\n    } while"), "{}", combo.1);
        assert!(combo.1.contains("* ((gCam->view.m[r][0] << 16) >> 16)"), "{}", combo.1);
        assert!(out[2].1.contains("* (((int)(unsigned short)gCam->view.m[r][0] << 16) >> 16)"), "{}", out[2].1);
        assert_eq!(out[3].0, COMBO);
    }

    #[test]
    fn leaves_word_factors_scoped_shadows_and_loopless_functions_alone() {
        // the same member name in a word-sized aggregate is no halfword
        let words = SOURCE.replace("gCam->view.m[r][0]", "gTable[0].m[r][0]").replace(" * (s32)gCam->view.m[r][1]", " * 2").replace("o->rx * 3", "o->y * 3");
        assert!(run(&words).is_empty(), "{:#?}", run(&words));
        // no loop: nothing to lengthen
        let flat = SOURCE.replace("    do {\n", "    {\n").replace("    } while (++i < n);\n", "    }\n");
        assert!(run(&flat).is_empty());
        // a local of another type shadowing a halfword global is resolved in its own scope
        let shadow = "typedef struct { s16 a; } H;\ntypedef struct { s32 a; } W;\nextern H *p;\nvoid f(s32 n) {\n    s32 i, v;\n    for (i = 0; i < n; i++) {\n        W *p = 0;\n        v = p->a * 3;\n    }\n}\n";
        assert!(run(shadow).is_empty(), "{:#?}", run(shadow));
    }
}
