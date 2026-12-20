//! Rust-only repair: a sum `v + K` that a block repeats after a call, held in a local the block declares first, so its
//! value is computed before the call and lives across it.
//!
//! ```text
//! if (border != 0) {                          if (border != 0) {
//!     s32 alpha = a0 * 7 / 8;                     s32 y_plus_14 = y + 0xE;
//!                                                 s32 alpha = a0 * 7 / 8;
//!     load(0x65, 4);                    ->
//!     vtx(x - 0x22, y + 0xE, alpha);              load(0x65, 4);
//!     vtx(x + w, y + 0xE, alpha);                 vtx(x - 0x22, y_plus_14, alpha);
//!     load(page, tile);                           vtx(x + w, y_plus_14, alpha);
//!     vtx(x - 0x20, y + 0xE, a0);                 load(page, tile);
//! }                                               vtx(x - 0x20, y + 0xE, a0);
//!                                             }
//! ```
//!
//! Why: GCC 2.7.2 (`flow.c`) counts the calls a pseudo crosses before the first scheduler runs, and `global.c` gives a
//! pseudo that crosses a call a callee-saved register. `sched.c` may still sink the local's `addiu` below the call
//! (a pure set that crosses a call moves freely), so the target shows the sum computed after the call, in a saved
//! register, and reused by every store, where the candidate recomputes it into `$v0`/`$a1` at each use. The local only
//! crosses the call when it is set above it, and declaring it first makes it the block's first pseudo, which decides
//! the order of the saved registers and of the spill slots. On a 1,071-instruction N64 text renderer (SN GCC 2.7.2
//! build 0001, `-G0 -mips3 -O2 -mgas`) two such locals for a border's top and bottom rows, declared after the block's
//! other local, took the rebuilt function from 38258 to 38043; declared before it, to 30063: the target's saved
//! registers `$s5`/`$s6` hold the two rows. The uses after the block's next call stay as written: the target
//! recomputes the sum there.
//!
//! Safe by construction: the local is set where the block opens, from a local integer variable that the block does not
//! change before the last use it replaces and whose address is never taken; only uses in the straight run of simple
//! statements after one call and before the next call are replaced, and only where the sum is a whole operand (after
//! `(`, `,` or `=`, before `)`, `,` or `;`). A sum that is an argument of a function-like macro is replaced only when
//! the macro's body parenthesises that parameter at every use. Functions with `goto` are declined.
use super::csource::{blank, find};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "call_crossing_sum_local",
    families: &["call_crossing_sum_local"],
    needs: &["source", "name"],
    order: 1004,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "call_crossing_sum_local";
const LIMIT: usize = 8;
const KEYWORDS: &[&str] = &[
    "if", "for", "while", "switch", "return", "sizeof", "do", "else", "case", "goto", "break", "continue", "default",
];
const TYPE_WORDS: &[&str] = &[
    "const", "volatile", "unsigned", "signed", "struct", "union", "enum", "static", "register", "char", "short", "int",
    "long", "float", "double", "void",
];
const INT_TYPES: &[&str] = &[
    "s8", "u8", "s16", "u16", "s32", "u32", "int", "short", "long", "char", "unsigned", "signed", "register", "const",
];
type S = Vec<char>;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// Identifier tokens of `text` (numbers excluded) with their offsets.
fn idents(text: &[char]) -> Vec<(usize, String)> {
    let mut out = vec![];
    let mut i = 0;
    while i < text.len() {
        if ident_char(text[i]) && (i == 0 || !ident_char(text[i - 1])) {
            let n = text[i..].iter().take_while(|&&c| ident_char(c)).count();
            let w = st(&text[i..i + n]);
            if !w.starts_with(|c: char| c.is_ascii_digit()) {
                out.push((i, w));
            }
            i += n;
        } else {
            i += 1;
        }
    }
    out
}

fn matching(text: &[char], open: usize) -> Option<usize> {
    let (o, c) = match text[open] {
        '{' => ('{', '}'),
        '(' => ('(', ')'),
        _ => return None,
    };
    let mut depth = 0i64;
    for (i, &ch) in text.iter().enumerate().skip(open) {
        if ch == o {
            depth += 1;
        } else if ch == c {
            depth -= 1;
            if depth == 0 {
                return Some(i);
            }
        }
    }
    None
}

fn skip_space(text: &[char], mut at: usize) -> usize {
    while at < text.len() && text[at].is_whitespace() {
        at += 1;
    }
    at
}

fn prev_non_space(text: &[char], at: usize) -> Option<(usize, char)> {
    (0..at).rev().find(|&i| !text[i].is_whitespace()).map(|i| (i, text[i]))
}

/// Function-like macros: name → for each parameter, whether every use in the body is written `(param)`.
fn macros(clean: &[char]) -> Vec<(String, Vec<bool>)> {
    let mut out = vec![];
    let lines: Vec<(usize, usize)> = {
        let mut v = vec![];
        let mut start = 0;
        for (i, &c) in clean.iter().enumerate() {
            if c == '\n' {
                v.push((start, i));
                start = i + 1;
            }
        }
        v.push((start, clean.len()));
        v
    };
    let mut k = 0;
    while k < lines.len() {
        let (a, mut b) = lines[k];
        // a `\`-continued definition is one text
        while b > a && clean[..b].iter().rev().find(|c| !c.is_whitespace()) == Some(&'\\') && k + 1 < lines.len() {
            k += 1;
            b = lines[k].1;
        }
        k += 1;
        let line = &clean[a..b];
        let at = skip_space(line, 0);
        if at >= line.len() || line[at] != '#' {
            continue;
        }
        let at = skip_space(line, at + 1);
        if !line[at..].starts_with(&cs("define")) {
            continue;
        }
        let at = skip_space(line, at + 6);
        let n = line[at..].iter().take_while(|&&c| ident_char(c)).count();
        if n == 0 || at + n >= line.len() || line[at + n] != '(' {
            continue;
        }
        let name = st(&line[at..at + n]);
        let Some(close) = matching(line, at + n) else { continue };
        let params: Vec<String> = st(&line[at + n + 1..close]).split(',').map(|p| p.trim().to_string()).collect();
        let body = &line[close + 1..];
        let wrapped = params
            .iter()
            .map(|p| {
                idents(body).into_iter().filter(|(_, w)| w == p).all(|(i, _)| {
                    prev_non_space(body, i).map(|x| x.1) == Some('(')
                        && body.get(skip_space(body, i + p.len())) == Some(&')')
                })
            })
            .collect();
        out.push((name, wrapped));
    }
    out
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Declaration,
    Call,
    Simple,
    Compound,
}

/// The block's top-level statements `(start, end, kind)`, `end` just past the `;` or the closing `}`.
fn statements(clean: &[char], open: usize, close: usize, macros: &[(String, Vec<bool>)]) -> Vec<(usize, usize, Kind)> {
    let mut out = vec![];
    let mut at = skip_space(clean, open + 1);
    while at < close {
        let start = at;
        let mut compound = false;
        let mut end = close;
        let mut i = at;
        while i < close {
            match clean[i] {
                '(' => i = matching(clean, i).unwrap_or(close),
                '{' => {
                    compound = true;
                    let shut = matching(clean, i).unwrap_or(close);
                    let next = skip_space(clean, shut + 1);
                    if clean[next..close].starts_with(&cs("else")) && !clean.get(next + 4).copied().map_or(false, ident_char) {
                        i = next + 4;
                        continue;
                    }
                    end = shut + 1;
                    break;
                }
                ';' => {
                    end = i + 1;
                    break;
                }
                _ => {}
            }
            i += 1;
        }
        let text = &clean[start..end.min(close)];
        let words = idents(text);
        let first = words.first().map(|w| w.1.clone()).unwrap_or_default();
        let kind = if compound || KEYWORDS.contains(&first.as_str()) {
            Kind::Compound
        } else if declaration(text) {
            Kind::Declaration
        } else if calls(text, macros) {
            Kind::Call
        } else {
            Kind::Simple
        };
        out.push((start, end.min(close), kind));
        at = skip_space(clean, end);
    }
    out
}

/// `T name ...;` at the statement's start (a type word or a typedef name followed by a declarator).
fn declaration(text: &[char]) -> bool {
    let words = idents(text);
    if words.len() < 2 {
        return false;
    }
    let (a, w0) = &words[0];
    if KEYWORDS.contains(&w0.as_str()) {
        return false;
    }
    if TYPE_WORDS.contains(&w0.as_str()) {
        return true;
    }
    // `Type name` or `Type *name`: only spaces and `*` between the first two words, and nothing before the first
    let (b, _) = &words[1];
    text[..*a].iter().all(|c| c.is_whitespace())
        && text[a + w0.len()..*b].iter().all(|&c| c.is_whitespace() || c == '*')
        && text[a + w0.len()..*b].iter().any(|&c| c.is_whitespace() || c == '*')
}

/// Whether the statement calls a function (a function-like macro is not a call).
fn calls(text: &[char], macros: &[(String, Vec<bool>)]) -> bool {
    idents(text).into_iter().any(|(at, w)| {
        let j = skip_space(text, at + w.len());
        j < text.len()
            && text[j] == '('
            && !KEYWORDS.contains(&w.as_str())
            && !TYPE_WORDS.contains(&w.as_str())
            && !macros.iter().any(|m| m.0 == w)
    })
}

/// The integer type a local or parameter of the function is declared with (`T v`, `T a, v = ...`), from its text.
fn local_type(body: &[char], v: &str) -> Option<(usize, String)> {
    let int_type = |words: &[&str]| -> Option<String> {
        let ty: Vec<&str> = words.iter().copied().filter(|w| *w != "register" && *w != "const").collect();
        (!words.is_empty() && words.iter().all(|w| INT_TYPES.contains(w)) && !ty.is_empty()).then(|| ty.join(" "))
    };
    for (at, w) in idents(body) {
        if w != v {
            continue;
        }
        let start = (0..at).rev().find(|&i| matches!(body[i], ';' | '{' | '}' | '(' | ',')).map_or(0, |i| i + 1);
        let own = st(&body[start..at]);
        let words: Vec<&str> = own.split_whitespace().collect();
        if !words.is_empty() {
            // `T v` (a declaration or a parameter)
            if let Some(ty) = int_type(&words) {
                return Some((at, ty));
            }
            continue;
        }
        if start == 0 || body[start - 1] != ',' {
            continue;
        }
        // `T a, v` or `T a = e, v`: the words before the first declarator
        let head_start = (0..start).rev().find(|&i| matches!(body[i], ';' | '{' | '}' | '(')).map_or(0, |i| i + 1);
        if body[head_start.saturating_sub(1)] == '(' {
            continue; // a parameter list: each parameter names its own type
        }
        let head = st(&body[head_start..start]);
        let first = head.split(',').next().unwrap_or("").split('=').next().unwrap_or("").to_string();
        if first.contains('*') || first.contains('[') {
            continue;
        }
        let words: Vec<&str> = first.split_whitespace().collect();
        if words.len() >= 2 {
            if let Some(ty) = int_type(&words[..words.len() - 1]) {
                return Some((at, ty));
            }
        }
    }
    None
}

/// Whether `text` assigns or steps `v`, or takes its address.
fn changes(text: &[char], v: &str) -> bool {
    for (at, w) in idents(text) {
        if w != v {
            continue;
        }
        if at > 0 && matches!(text[at - 1], '.' | '>') {
            continue;
        }
        let before = prev_non_space(text, at);
        if let Some((i, c)) = before {
            if c == '&' && !(i > 0 && text[i - 1] == '&') {
                return true;
            }
            if (c == '+' || c == '-') && i > 0 && text[i - 1] == c {
                return true;
            }
        }
        let j = skip_space(text, at + w.len());
        let rest: String = text[j..(j + 3).min(text.len())].iter().collect();
        if rest.starts_with("++") || rest.starts_with("--") {
            return true;
        }
        if rest.starts_with('=') && !rest.starts_with("==") {
            return true;
        }
        for op in ["+=", "-=", "*=", "/=", "%=", "&=", "|=", "^=", "<<=", ">>="] {
            if rest.starts_with(op) || (op.len() == 3 && st(&text[j..(j + 3).min(text.len())]) == op) {
                return true;
            }
        }
    }
    false
}

/// A literal `K` at `at`: `(end, value)`.
fn number(text: &[char], at: usize) -> Option<(usize, u64)> {
    let n = text[at..].iter().take_while(|&&c| c.is_ascii_alphanumeric()).count();
    if n == 0 || !text[at].is_ascii_digit() {
        return None;
    }
    let raw = st(&text[at..at + n]).to_ascii_lowercase();
    let digits = raw.trim_end_matches(|c| c == 'u' || c == 'l');
    let value = if let Some(h) = digits.strip_prefix("0x") {
        u64::from_str_radix(h, 16).ok()?
    } else if digits.len() > 1 && digits.starts_with('0') {
        u64::from_str_radix(&digits[1..], 8).ok()?
    } else {
        digits.parse().ok()?
    };
    Some((at + n, value))
}

struct Sum {
    var: String,
    minus: bool,
    value: u64,
    literal: String,
    uses: Vec<(usize, usize)>,
}

/// The macro argument a position sits in, if the innermost enclosing parenthesis belongs to a function-like macro:
/// `Some(wrapped)` says whether the macro parenthesises that parameter everywhere.
fn macro_argument(clean: &[char], from: usize, at: usize, macros: &[(String, Vec<bool>)]) -> Option<bool> {
    let mut depth = 0i64;
    let mut commas = 0usize;
    for i in (from..at).rev() {
        match clean[i] {
            ')' => depth += 1,
            '(' if depth > 0 => depth -= 1,
            ',' if depth == 0 => commas += 1,
            '(' => {
                let end = (0..i).rev().find(|&k| !clean[k].is_whitespace())? + 1;
                let start = (0..end).rev().find(|&k| !ident_char(clean[k])).map_or(0, |k| k + 1);
                let name = st(&clean[start..end]);
                return macros.iter().find(|m| m.0 == name).map(|m| m.1.get(commas).copied().unwrap_or(false));
            }
            _ => {}
        }
    }
    None
}

/// The whole-operand sums `v + K` / `v - K` of a run.
fn sums(clean: &[char], run: (usize, usize), macros: &[(String, Vec<bool>)]) -> Vec<Sum> {
    let mut out: Vec<Sum> = vec![];
    for (rel, w) in idents(&clean[run.0..run.1]) {
        let at = run.0 + rel;
        if KEYWORDS.contains(&w.as_str()) || TYPE_WORDS.contains(&w.as_str()) {
            continue;
        }
        let Some((p, c)) = prev_non_space(clean, at) else { continue };
        let whole_before = match c {
            '(' | ',' => true,
            '=' => p > 0 && !matches!(clean[p - 1], '=' | '!' | '<' | '>'),
            _ => false,
        };
        if !whole_before || p < run.0 {
            continue;
        }
        let o = skip_space(clean, at + w.len());
        if o + 1 >= run.1 || !matches!(clean[o], '+' | '-') || matches!(clean[o + 1], '+' | '-' | '=') {
            continue;
        }
        let k = skip_space(clean, o + 1);
        let Some((end, value)) = number(clean, k) else { continue };
        let after = skip_space(clean, end);
        if after >= run.1 || !matches!(clean[after], ')' | ',' | ';') {
            continue;
        }
        if macro_argument(clean, run.0, at, macros) == Some(false) {
            continue;
        }
        let minus = clean[o] == '-';
        let literal = st(&clean[k..end]);
        match out.iter_mut().find(|s| s.var == w && s.minus == minus && s.value == value) {
            Some(s) => s.uses.push((at, end)),
            None => out.push(Sum { var: w, minus, value, literal, uses: vec![(at, end)] }),
        }
    }
    out.retain(|s| s.uses.len() >= 2);
    out
}

fn line_start(text: &[char], at: usize) -> Option<usize> {
    let ls = (0..at).rev().find(|&i| text[i] == '\n').map_or(0, |i| i + 1);
    text[ls..at].iter().all(|c| c.is_whitespace()).then_some(ls)
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(S, S)> {
    let Some((lo, hi)) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let hi = hi.min(clean.len());
    let Some(opening) = (lo..hi).find(|&i| clean[i] == '{') else { return vec![] };
    let Some(close) = matching(&clean, opening) else { return vec![] };
    if idents(&clean[opening..close]).iter().any(|w| w.1 == "goto") {
        return vec![];
    }
    let macros = macros(&clean);
    let taken: Vec<String> = idents(&clean).into_iter().map(|x| x.1).collect();
    let function = &clean[lo..close];
    let mut out: Vec<(S, S)> = vec![];
    for p in opening..close {
        if clean[p] != '{' || out.len() >= LIMIT {
            continue;
        }
        let Some(q) = matching(&clean, p) else { continue };
        let stmts = statements(&clean, p, q, &macros);
        let front = match stmts.first() {
            Some(s) => s.0,
            None => continue,
        };
        // just after the block's last leading declaration, on a line of its own
        let leading = stmts.iter().take_while(|s| s.2 == Kind::Declaration).count();
        let after_decls = (leading > 0 && leading < stmts.len())
            .then(|| (stmts[leading - 1].1..q).find(|&i| clean[i] == '\n').map(|i| (i + 1, stmts[leading - 1].0)))
            .flatten();
        let mut chosen: Vec<Sum> = vec![];
        for (c, call) in stmts.iter().enumerate() {
            if call.2 != Kind::Call {
                continue;
            }
            let run: Vec<&(usize, usize, Kind)> = stmts[c + 1..].iter().take_while(|s| s.2 == Kind::Simple).collect();
            let (Some(first), Some(last)) = (run.first(), run.last()) else { continue };
            for sum in sums(&clean, (first.0, last.1), &macros) {
                if chosen.iter().any(|s| s.var == sum.var && s.minus == sum.minus && s.value == sum.value) {
                    continue;
                }
                // a local integer of the function, declared outside this block, unchanged in the block up to its last use
                let Some((decl_at, _)) = local_type(function, &sum.var) else { continue };
                let decl_at = lo + decl_at;
                if (p..q).contains(&decl_at) {
                    continue;
                }
                let last_use = sum.uses.last().unwrap().1;
                if changes(&clean[p..last_use], &sum.var) || idents(function).iter().any(|(i, w)| {
                    *w == sum.var && prev_non_space(function, *i).map_or(false, |(k, c)| c == '&' && !(k > 0 && function[k - 1] == '&'))
                }) {
                    continue;
                }
                chosen.push(sum);
            }
        }
        if chosen.is_empty() {
            continue;
        }
        let names: Vec<String> = chosen
            .iter()
            .map(|s| {
                let base = format!("{}_{}_{}", s.var, if s.minus { "minus" } else { "plus" }, s.value);
                let mut n = base.clone();
                let mut k = 2;
                while taken.contains(&n) {
                    n = format!("{base}_{k}");
                    k += 1;
                }
                n
            })
            .collect();
        let mut sets: Vec<Vec<usize>> = (0..chosen.len()).map(|i| vec![i]).collect();
        if chosen.len() > 1 {
            sets.insert(0, (0..chosen.len()).collect());
        }
        // (where the declarations go, the statement whose indentation they take)
        let mut places: Vec<(usize, usize)> = vec![];
        if let Some(ls) = line_start(&clean, front) {
            places.push((ls, front));
        }
        if let Some((at, like)) = after_decls {
            places.push((at, like));
        }
        for set in &sets {
            for &(ls, like) in &places {
                if out.len() >= LIMIT {
                    break;
                }
                let Some(like_ls) = line_start(&clean, like) else { continue };
                let indent = st(&source[like_ls..like]);
                let mut edits: Vec<(usize, usize, String)> = vec![];
                let mut decls = String::new();
                for &i in set {
                    let s = &chosen[i];
                    let ty = local_type(function, &s.var).map(|x| x.1).unwrap_or_else(|| "s32".into());
                    decls.push_str(&format!(
                        "{indent}{ty} {} = {} {} {};\n",
                        names[i],
                        s.var,
                        if s.minus { '-' } else { '+' },
                        s.literal
                    ));
                    for &(a, b) in &s.uses {
                        edits.push((a, b, names[i].clone()));
                    }
                }
                edits.push((ls, ls, decls));
                edits.sort_by(|x, y| y.0.cmp(&x.0).then(y.1.cmp(&x.1)));
                let mut text = source.to_vec();
                for (a, b, t) in edits {
                    text.splice(a..b, t.chars());
                }
                if text != source && !out.iter().any(|o| o.1 == text) {
                    out.push((cs(FAMILY), text));
                }
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "call_crossing_sum_local.variants" => {
            Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kids(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| st(&t)).collect()
    }

    const SRC: &str = "#define VTX(X, Y) v->x = (X); v->y = (Y); v++\nvoid load(s32 a, s32 b);\nvoid f(Vtx *v, s32 x, s32 y) {\n    s32 border;\n\n    border = x & 3;\n    if (border != 0) {\n        s32 alpha = x * 7 / 8;\n\n        load(0x65, 4);\n        VTX(x - 0x22, y + 0xE);\n        VTX(x + 6, y + 0xE);\n        VTX(x + 9, y + 0x32);\n        v->z = y + 0x32;\n        load(alpha, border);\n        VTX(x - 0x20, y + 0xE);\n        VTX(x, y + 0xE);\n    }\n}\n";

    #[test]
    fn stages_the_sums_after_the_call_at_the_block_head() {
        let k = kids(SRC);
        let want = "#define VTX(X, Y) v->x = (X); v->y = (Y); v++\nvoid load(s32 a, s32 b);\nvoid f(Vtx *v, s32 x, s32 y) {\n    s32 border;\n\n    border = x & 3;\n    if (border != 0) {\n        s32 y_plus_14 = y + 0xE;\n        s32 y_plus_50 = y + 0x32;\n        s32 alpha = x * 7 / 8;\n\n        load(0x65, 4);\n        VTX(x - 0x22, y_plus_14);\n        VTX(x + 6, y_plus_14);\n        VTX(x + 9, y_plus_50);\n        v->z = y_plus_50;\n        load(alpha, border);\n        VTX(x - 0x20, y + 0xE);\n        VTX(x, y + 0xE);\n    }\n}\n";
        assert_eq!(k.first().map(String::as_str), Some(want), "{k:#?}");
        // after the block's declarations too, and each sum alone
        assert!(k.iter().any(|t| t.contains("s32 alpha = x * 7 / 8;\n        s32 y_plus_14 = y + 0xE;\n        s32 y_plus_50")), "{k:#?}");
        assert!(k.iter().any(|t| t.contains("y_plus_14") && !t.contains("y_plus_50")), "{k:#?}");
        // the run after the second call is left as written
        assert!(k.iter().all(|t| t.contains("VTX(x - 0x20, y + 0xE);\n        VTX(x, y + 0xE);")), "{k:#?}");
    }

    #[test]
    fn declines_unsafe_sums() {
        // the variable changes in the block before the uses
        let stepped = SRC.replace("        load(0x65, 4);\n", "        load(0x65, 4);\n        y++;\n");
        assert!(kids(&stepped).iter().all(|t| !t.contains("y_plus")), "{:#?}", kids(&stepped));
        // its address is taken
        let address = SRC.replace("    border = x & 3;\n", "    border = x & 3;\n    take(&y);\n");
        assert!(kids(&address).iter().all(|t| !t.contains("y_plus")), "{:#?}", kids(&address));
        // a macro that does not parenthesise its parameter
        let bare = SRC.replace("v->y = (Y);", "v->y = Y * 2;").replace("v->z = y + 0x32;", "v->z = 0;");
        assert!(kids(&bare).iter().all(|t| !t.contains("y_plus_14")), "{:#?}", kids(&bare));
        // a goto anywhere
        let jump = SRC.replace("    }\n}\n", "    }\n    goto end;\nend:\n    return;\n}\n");
        assert!(kids(&jump).is_empty(), "{:#?}", kids(&jump));
        // part of a larger term
        let term = SRC.replace("v->z = y + 0x32;", "v->z = 2 * y + 0x32;").replace("VTX(x + 9, y + 0x32);", "VTX(x + 9, y + 0x32 * 2);");
        assert!(kids(&term).iter().all(|t| !t.contains("y_plus_50")), "{:#?}", kids(&term));
    }

    #[test]
    fn needs_two_uses_after_a_call() {
        let once = SRC.replace("        VTX(x + 6, y + 0xE);\n", "").replace("        v->z = y + 0x32;\n", "").replace("        VTX(x, y + 0xE);\n", "");
        assert!(kids(&once).is_empty(), "{:#?}", kids(&once));
        let no_call = SRC.replace("        load(0x65, 4);\n", "");
        assert!(kids(&no_call).iter().all(|t| !t.contains("y_plus_50")), "{:#?}", kids(&no_call));
    }
}
