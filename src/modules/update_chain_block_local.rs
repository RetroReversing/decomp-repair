//! Rust-only repair: a value built by an assignment and the in-place updates right after it, written as one expression,
//! and, where the variable is a function-wide local that a block borrows, as that block's own local.
//!
//! ```text
//! s32 k;                                     s32 k;
//! ...                                        ...
//! if (frame & 1) {                           if (frame & 1) {
//!     k = frame / 2;                             s32 kk = (frame / 2 + 2) & 3;
//!     k += 2;                     ->             f(0x44, kk, a & 0xF);
//!     k &= 3;                                    f(0x45, kk, (a + 4) & 0xF);
//!     f(0x44, k, a & 0xF);                   }
//!     f(0x45, k, (a + 4) & 0xF);
//! }
//! ```
//!
//! The case (SN GCC 2.7.2, `-O2`, a 1,016-instruction N64 menu-drawing function, 657 -> 582): the loop counter of an icon
//! loop was reused by a later block for a short value that crosses three calls. As the function-wide local it is one
//! long pseudo whose register the division temporaries never share; as a block-local initialised in one expression it
//! is a fresh pseudo that local-alloc gives a callee-saved register, and the dying `frame / 2` temporaries tie to it,
//! which is what the target's registers show. The block-local alone (keeping `kk = frame / 2; kk += 2; kk &= 3;`)
//! scored worse (702): the single initialiser matters as much as the scope. On the same function the fold alone, on an
//! icon loop's `y = load; y += 0x34;`, took a later step from 347 to 337 (`update_chain_fold`).
//!
//! Families:
//! - `update_chain_block_local`: a chain `v = E; v op= c; ...` that starts a block (not the function body), where `v` is
//!   a function-scope `T v;` whose value is dead after the block (the next mention after it, or, inside a loop, the first
//!   mention in the loop body, is a plain write at statement start in a block enclosing ours). The chain becomes
//!   `T vv = <folded>;` and the rest of the block reads `vv`.
//! - `update_chain_fold`: any such chain at statement start, folded in place (`v = <folded>;`).
//!
//! The helpers that find statement starts, enclosing blocks and loops and decide whether a local is dead are shared
//! with `offset_cursor_counter_index` and `guard_load_free_local`.

use super::integer_repair_support::{edit, view};
use super::pattern_repairs::Edit;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "update_chain_block_local",
    families: &["update_chain_block_local", "update_chain_fold"],
    needs: &["source", "name"],
    order: 64,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const LIMIT: usize = 6;

type Text = Vec<char>;

pub fn s(t: &[char]) -> String {
    t.iter().collect()
}

pub fn is_ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// Brace and paren depth at every index of `clean` (depth before the character).
pub struct Depths {
    pub brace: Vec<i32>,
    pub paren: Vec<i32>,
}

pub fn depths(clean: &[char]) -> Depths {
    let (mut b, mut p) = (0, 0);
    let mut brace = Vec::with_capacity(clean.len() + 1);
    let mut paren = Vec::with_capacity(clean.len() + 1);
    for &c in clean {
        brace.push(b);
        paren.push(p);
        match c {
            '{' => b += 1,
            '}' => b -= 1,
            '(' => p += 1,
            ')' => p -= 1,
            _ => {}
        }
    }
    brace.push(b);
    paren.push(p);
    Depths { brace, paren }
}

/// The previous non-space character before `at`.
pub fn prev_char(clean: &[char], at: usize) -> Option<char> {
    clean[..at].iter().rev().find(|c| !c.is_whitespace()).copied()
}

/// Whether `at` starts a statement of its own block: outside parentheses, after `;`, `{`, `}` or a label's `:`.
pub fn statement_start(clean: &[char], d: &Depths, at: usize) -> bool {
    if d.paren[at] != 0 {
        return false;
    }
    match prev_char(clean, at) {
        Some(';') | Some('{') | Some('}') => true,
        Some(':') => {
            let colon = clean[..at].iter().rposition(|c| !c.is_whitespace()).unwrap();
            colon > 0 && clean[colon - 1] != ':' && label_before(clean, colon)
        }
        _ => false,
    }
}

/// Whether the `:` at `colon` ends a label or `case`/`default` (an identifier or `case ...` at a statement start).
fn label_before(clean: &[char], colon: usize) -> bool {
    let line_start = clean[..colon].iter().rposition(|&c| c == '\n').map_or(0, |x| x + 1);
    let t: String = clean[line_start..colon].iter().collect();
    let t = t.trim();
    t.starts_with("case ") || t == "default" || (!t.is_empty() && t.chars().all(is_ident))
}

/// Every mention of the identifier `v` in `clean[lo..hi]` (not a member after `.` or `->`).
pub fn mentions(clean: &[char], v: &[char], lo: usize, hi: usize) -> Vec<usize> {
    let mut out = vec![];
    let n = v.len();
    let mut k = lo;
    while k + n <= hi {
        if &clean[k..k + n] == v
            && (k == 0 || !is_ident(clean[k - 1]))
            && (k + n >= clean.len() || !is_ident(clean[k + n]))
        {
            let before = &clean[..k];
            let member = before.ends_with(&['.']) || before.ends_with(&['-', '>']);
            if !member {
                out.push(k);
            }
            k += n;
        } else {
            k += 1;
        }
    }
    out
}

/// The matching close of the bracket at `open` (index of the close).
pub fn matching(clean: &[char], open: usize) -> Option<usize> {
    let (l, r) = (clean[open], match clean[open] {
        '(' => ')',
        '[' => ']',
        '{' => '}',
        _ => return None,
    });
    let mut depth = 0;
    for (k, &c) in clean.iter().enumerate().skip(open) {
        if c == l {
            depth += 1;
        } else if c == r {
            depth -= 1;
            if depth == 0 {
                return Some(k);
            }
        }
    }
    None
}

/// The opening braces of every block containing `at`, innermost first, inside `[lo, hi)`.
pub fn enclosing(clean: &[char], lo: usize, at: usize) -> Vec<usize> {
    let mut out = vec![];
    let mut depth = 0;
    for k in (lo..at).rev() {
        match clean[k] {
            '}' => depth += 1,
            '{' => {
                if depth == 0 {
                    out.push(k);
                } else {
                    depth -= 1;
                }
            }
            _ => {}
        }
    }
    out
}

/// Whether the block opened at `open` is a loop body (`for (...) {`, `while (...) {`, `do {`).
pub fn loop_body(clean: &[char], open: usize) -> bool {
    let before: String = s(&clean[..open]).trim_end().to_string();
    if before.ends_with("do") && !before[..before.len() - 2].ends_with(|c: char| is_ident(c)) {
        return true;
    }
    if !before.ends_with(')') {
        return false;
    }
    // find the `(` matching the `)` before the brace
    let chars: Vec<char> = before.chars().collect();
    let mut depth = 0;
    let mut k = chars.len();
    while k > 0 {
        k -= 1;
        match chars[k] {
            ')' => depth += 1,
            '(' => {
                depth -= 1;
                if depth == 0 {
                    break;
                }
            }
            _ => {}
        }
    }
    let head: String = chars[..k].iter().collect::<String>().trim_end().to_string();
    for kw in ["for", "while"] {
        if head.ends_with(kw) && !head[..head.len() - kw.len()].ends_with(|c: char| is_ident(c)) {
            return true;
        }
    }
    false
}

/// Whether `clean[at..]` is a plain write `v =` (not `==`).
pub fn plain_write(clean: &[char], v: &[char], at: usize) -> bool {
    let mut k = at + v.len();
    while k < clean.len() && clean[k].is_whitespace() {
        k += 1;
    }
    k + 1 < clean.len() && clean[k] == '=' && clean[k + 1] != '='
}

/// Whether the function-scope local `v` holds no value needed after `end` (the end of the statement or block that last
/// used it), given that `end` sits in the blocks `opens` (innermost first, the function body last). Every read of `v`
/// after `end`, and, when `end` is inside loops, every read in the outermost loop's body before it (the back edge),
/// must be covered by a plain write at statement start that comes before the read (after `end`, or after that loop's
/// start) and whose block encloses the read, or sits in both arms of an `if`/`else` before it; after a label that a
/// `goto` names, every read needs such a write after the label.
pub fn dead_after(clean: &[char], d: &Depths, v: &[char], end: usize, opens: &[usize], lo: usize, hi: usize) -> bool {
    let all = mentions(clean, v, lo, hi);
    let is_write = |p: usize| plain_write(clean, v, p) && statement_start(clean, d, p);
    // a write at the top level of a block, or of both arms of an `if (...) { } else { }`, whose statement's block encloses `r`
    let arm_writes = |open: usize| -> bool {
        let Some(close) = matching(clean, open) else { return false };
        all.iter().any(|&w| w > open && w < close && is_write(w) && enclosing(clean, lo - 1, w).first() == Some(&open))
    };
    let covered = |r: usize, from: usize| -> bool {
        let around = enclosing(clean, lo - 1, r);
        all.iter().any(|&w| {
            if !(w > from && w < r && is_write(w)) {
                return false;
            }
            let own = enclosing(clean, lo - 1, w);
            let Some(&blk) = own.first() else { return false };
            if around.contains(&blk) {
                return true;
            }
            // `w` opens the then-arm: the else-arm must write too, and the `if` must sit in a block enclosing `r`
            let Some(close) = matching(clean, blk) else { return false };
            let rest: String = s(&clean[close + 1..hi]);
            let trimmed = rest.trim_start();
            if !trimmed.starts_with("else") || trimmed[4..].starts_with(is_ident) {
                return false;
            }
            let after_else = close + 1 + (rest.chars().count() - trimmed.chars().count()) + 4;
            let Some(open2) = (after_else..hi).find(|&j| !clean[j].is_whitespace()) else { return false };
            clean[open2] == '{' && arm_writes(open2) && own.get(1).is_some_and(|o| around.contains(o))
                && matching(clean, open2).is_some_and(|c2| c2 < r)
        })
    };
    for &r in all.iter().filter(|&&p| p >= end) {
        if !is_write(r) && !covered(r, end) {
            return false;
        }
    }
    // a `goto` reaches its label from anywhere: every read after a label some `goto` names needs a write after it
    for g in mentions(clean, &cs("goto"), lo, hi) {
        let Some((label, _)) = read_ident(clean, skip_ws(clean, g + 4)) else { return false };
        let Some(at) = mentions(clean, &label, lo, hi).into_iter().find(|&p| {
            let k = skip_ws(clean, p + label.len());
            k < hi && clean[k] == ':' && clean.get(k + 1) != Some(&':') && statement_start(clean, d, p)
        }) else {
            return false;
        };
        for &r in all.iter().filter(|&&p| p > at) {
            if !is_write(r) && !covered(r, at) {
                return false;
            }
        }
    }
    if let Some(outer) = opens.iter().copied().filter(|&o| o != lo - 1 && loop_body(clean, o)).last() {
        for &r in all.iter().filter(|&&p| p > outer && p < end) {
            if !is_write(r) && !covered(r, outer) {
                return false;
            }
        }
    }
    true
}

/// Precedence of a binary operator.
pub fn prec(op: &str) -> u8 {
    match op {
        "*" | "/" | "%" => 13,
        "+" | "-" => 12,
        "<<" | ">>" => 11,
        "<" | "<=" | ">" | ">=" => 10,
        "==" | "!=" => 9,
        "&" => 8,
        "^" => 7,
        "|" => 6,
        "&&" => 5,
        "||" => 4,
        _ => 1,
    }
}

/// The lowest precedence of a binary operator at the top level of `e` (100: an atom, a call, a cast of an atom...).
pub fn top_prec(e: &[char]) -> u8 {
    let mut low = 100u8;
    let mut depth = 0i32;
    let mut k = 0;
    let mut operand = false; // whether the last token was an operand (so the next operator is binary)
    while k < e.len() {
        let c = e[k];
        match c {
            '(' | '[' => {
                depth += 1;
                k += 1;
                continue;
            }
            ')' | ']' => {
                depth -= 1;
                operand = true;
                k += 1;
                continue;
            }
            _ => {}
        }
        if depth > 0 {
            k += 1;
            continue;
        }
        if c.is_whitespace() {
            k += 1;
            continue;
        }
        if is_ident(c) {
            while k < e.len() && (is_ident(e[k]) || e[k] == '.') {
                k += 1;
            }
            operand = true;
            continue;
        }
        let two: String = e[k..(k + 2).min(e.len())].iter().collect();
        if two == "->" || two == "++" || two == "--" {
            k += 2;
            continue;
        }
        if c == '?' || c == ',' || (c == '=' && two != "==") {
            return 1;
        }
        let op = if ["<<", ">>", "<=", ">=", "==", "!=", "&&", "||"].contains(&two.as_str()) { two } else { c.to_string() };
        if operand && prec(&op) > 1 {
            low = low.min(prec(&op));
        }
        k += op.chars().count();
        operand = false;
    }
    low
}

/// `cur op rhs` with the parentheses C needs (and around mixed precedences on the left, as people write them).
pub fn fold(cur: &str, cur_prec: u8, op: &str, rhs: &str) -> (String, u8) {
    let p = prec(op);
    // needed below the operator's precedence; added under a bitwise or shift operator, as people write `(a + 2) & 3`
    let bitwise = matches!(p, 6 | 7 | 8 | 11);
    let left = if cur_prec < p || (bitwise && cur_prec < 100 && cur_prec != p) { format!("({cur})") } else { cur.to_string() };
    let rp = top_prec(&cs(rhs));
    let right = if rp <= p { format!("({rhs})") } else { rhs.to_string() };
    (format!("{left} {op} {right}"), p)
}

/// One chain: `v = E; v op= c; ...`.
struct Chain {
    var: Text,
    start: usize,
    end: usize, // past the last `;`
    folded: String,
}

/// The `;` that ends the expression starting at `at` (outside brackets).
fn statement_end(clean: &[char], at: usize, hi: usize) -> Option<usize> {
    let mut depth = 0;
    for (k, &c) in clean.iter().enumerate().take(hi).skip(at) {
        match c {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => {
                if depth == 0 {
                    return None;
                }
                depth -= 1
            }
            ';' if depth == 0 => return Some(k),
            _ => {}
        }
    }
    None
}

fn read_ident(clean: &[char], at: usize) -> Option<(Text, usize)> {
    if at >= clean.len() || !(clean[at].is_ascii_alphabetic() || clean[at] == '_') {
        return None;
    }
    let mut k = at;
    while k < clean.len() && is_ident(clean[k]) {
        k += 1;
    }
    Some((clean[at..k].to_vec(), k))
}

fn skip_ws(clean: &[char], mut k: usize) -> usize {
    while k < clean.len() && clean[k].is_whitespace() {
        k += 1;
    }
    k
}

/// The compound update `v op= rhs;` at `at`: (op, rhs, past `;`).
fn compound(clean: &[char], v: &[char], at: usize, hi: usize) -> Option<(String, String, usize)> {
    let (name, k) = read_ident(clean, at)?;
    if name != v {
        return None;
    }
    let k = skip_ws(clean, k);
    let ops = ["<<=", ">>=", "+=", "-=", "*=", "/=", "&=", "|=", "^=", "%="];
    let op = ops.iter().find(|o| {
        let oc: Vec<char> = o.chars().collect();
        clean.len() >= k + oc.len() && clean[k..k + oc.len()] == oc[..]
    })?;
    let after = k + op.chars().count();
    let semi = statement_end(clean, after, hi)?;
    let rhs = s(&clean[after..semi]).trim().to_string();
    if rhs.is_empty() || !mentions(clean, v, after, semi).is_empty() || rhs.contains("++") || rhs.contains("--") {
        return None;
    }
    Some((op[..op.len() - 1].to_string(), rhs, semi + 1))
}

fn chains(clean: &[char], d: &Depths, lo: usize, hi: usize) -> Vec<Chain> {
    let mut out = vec![];
    let mut k = lo;
    while k < hi {
        let c = clean[k];
        if !(c.is_ascii_alphabetic() || c == '_') || (k > 0 && (is_ident(clean[k - 1]) || clean[k - 1] == '.' || clean[k - 1] == '>')) {
            k += 1;
            continue;
        }
        let Some((v, after)) = read_ident(clean, k) else {
            k += 1;
            continue;
        };
        if !statement_start(clean, d, k) || !plain_write(clean, &v, k) {
            k = after;
            continue;
        }
        let eq = skip_ws(clean, after);
        let Some(semi) = statement_end(clean, eq + 1, hi) else {
            k = after;
            continue;
        };
        let e = s(&clean[eq + 1..semi]).trim().to_string();
        let ec = cs(&e);
        if e.is_empty() || top_prec(&ec) <= 1 {
            k = after;
            continue;
        }
        let (mut cur, mut cur_prec) = (e.clone(), top_prec(&ec));
        let mut end = semi + 1;
        let mut steps = 0;
        while let Some((op, rhs, next)) = compound(clean, &v, skip_ws(clean, end), hi) {
            (cur, cur_prec) = fold(&cur, cur_prec, &op, &rhs);
            end = next;
            steps += 1;
        }
        if steps > 0 {
            out.push(Chain { var: v, start: k, end, folded: cur });
        }
        k = end.max(after);
    }
    out
}

/// The function-scope declaration `T v;` on its own line: (type text).
fn scope_type(clean: &[char], v: &[char], lo: usize, hi: usize, d: &Depths) -> Option<String> {
    let top = d.brace[lo];
    for p in mentions(clean, v, lo, hi) {
        if d.brace[p] != top {
            continue;
        }
        let k = skip_ws(clean, p + v.len());
        if k >= clean.len() || clean[k] != ';' {
            continue;
        }
        let line_start = clean[..p].iter().rposition(|&c| c == '\n').map_or(0, |x| x + 1);
        let ty = s(&clean[line_start..p]).trim().to_string();
        let plain = !ty.is_empty()
            && ty.chars().all(|c| is_ident(c) || c == ' ' || c == '*')
            && !["return", "goto", "else", "case", "break", "continue"].contains(&ty.as_str());
        if plain {
            return Some(ty);
        }
    }
    None
}

fn fresh(clean: &[char], v: &[char]) -> Text {
    let mut doubled = v.to_vec();
    doubled.extend_from_slice(v);
    if mentions(clean, &doubled, 0, clean.len()).is_empty() {
        return doubled;
    }
    for n in 2.. {
        let t = cs(&format!("{}{n}", s(v)));
        if mentions(clean, &t, 0, clean.len()).is_empty() {
            return t;
        }
    }
    unreachable!()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let (lo, hi) = (part.opening + 1, part.end.saturating_sub(1));
    let d = depths(clean);
    let found = chains(clean, &d, lo, hi);
    let mut local: Vec<Text> = vec![];
    let mut folded: Vec<Text> = vec![];
    for ch in &found {
        folded.push(edit(source, &[(ch.start, ch.end, cs(&format!("{} = {};", s(&ch.var), ch.folded)))]));
        // the block-local: the chain must open a block that is not the function body
        if prev_char(clean, ch.start) != Some('{') {
            continue;
        }
        let opens = enclosing(clean, lo - 1, ch.start);
        let Some(&open) = opens.first() else { continue };
        if open == lo - 1 {
            continue;
        }
        let Some(close) = matching(clean, open) else { continue };
        let Some(ty) = scope_type(clean, &ch.var, lo, hi, &d) else { continue };
        if !dead_after(clean, &d, &ch.var, close + 1, &opens[1..], lo, hi) {
            continue;
        }
        let nv = fresh(clean, &ch.var);
        let mut edits: Vec<Edit> = vec![(ch.start, ch.end, cs(&format!("{ty} {} = {};", s(&nv), ch.folded)))];
        for p in mentions(clean, &ch.var, ch.end, close) {
            edits.push((p, p + ch.var.len(), nv.clone()));
        }
        local.push(edit(source, &edits));
    }
    let mut seen: Vec<Text> = vec![];
    let mut out = vec![];
    for (family, list) in [("update_chain_block_local", local), ("update_chain_fold", folded)] {
        for t in list {
            if t.as_slice() != source && !seen.contains(&t) && out.len() < LIMIT {
                seen.push(t.clone());
                out.push((cs(family), t));
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "update_chain_block_local.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "void f(s32 frame, s32 a) {\n    s32 k;\n    while (g()) {\n        k = 0;\n        for (i = 5; i >= 0; i--) {\n            h(k);\n            k--;\n        }\n        if (frame & 1) {\n            k = frame / 2;\n            k += 2;\n            k &= 3;\n            h2(0x44, k, a & 0xF);\n            h2(0x45, k, (a + 4) & 0xF);\n        }\n    }\n}\n";

    #[test]
    fn gives_a_borrowing_block_its_own_folded_local() {
        let res = variants(&cs(SRC), &cs("f"));
        assert_eq!(s(&res[0].0), "update_chain_block_local", "{res:?}");
        let t = s(&res[0].1);
        assert!(t.contains("if (frame & 1) {\n            s32 kk = (frame / 2 + 2) & 3;\n            h2(0x44, kk, a & 0xF);\n            h2(0x45, kk, (a + 4) & 0xF);"), "{t}");
        // the loop still uses the function-wide k
        assert!(t.contains("h(k);\n            k--;"), "{t}");
        let folded = res.iter().find(|(f, _)| s(f) == "update_chain_fold").map(|(_, t)| s(t)).unwrap();
        assert!(folded.contains("            k = (frame / 2 + 2) & 3;\n            h2(0x44, k,"), "{folded}");
    }

    #[test]
    fn keeps_the_function_local_when_its_value_is_read_after_the_block() {
        let src = SRC.replace("    }\n}\n", "        h(k);\n    }\n}\n");
        let res = variants(&cs(&src), &cs("f"));
        assert!(res.iter().all(|(f, _)| s(f) != "update_chain_block_local"), "{res:?}");
        // the read at the loop's top after the back edge counts too
        let src = SRC.replace("        k = 0;\n", "        h(k);\n        k = 0;\n");
        let res = variants(&cs(&src), &cs("f"));
        assert!(res.iter().all(|(f, _)| s(f) != "update_chain_block_local"), "{res:?}");
    }

    #[test]
    fn a_write_in_both_arms_covers_a_later_read_and_a_goto_reaches_its_label() {
        // the loop's top writes `k` in both arms of an if/else before reading it: still dead at the back edge
        let src = SRC.replace("        k = 0;\n", "        if (a) {\n            k = 1;\n        } else {\n            k = 2;\n        }\n        h(k);\n        k = 0;\n");
        let res = variants(&cs(&src), &cs("f"));
        assert_eq!(s(&res[0].0), "update_chain_block_local", "{res:?}");
        // one arm alone does not
        let one = SRC.replace("        k = 0;\n", "        if (a) {\n            k = 1;\n        }\n        h(k);\n        k = 0;\n");
        assert!(variants(&cs(&one), &cs("f")).iter().all(|(f, _)| s(f) != "update_chain_block_local"));
        // a goto back to a label after which `k` is read before any write
        let jump = SRC.replace("    s32 k;\n", "    s32 k;\nagain:\n    h(k);\n").replace("    }\n}\n", "    }\n    goto again;\n}\n");
        assert!(variants(&cs(&jump), &cs("f")).iter().all(|(f, _)| s(f) != "update_chain_block_local"));
        let fine = jump.replace("again:\n    h(k);\n", "again:\n    k = 3;\n    h(k);\n");
        assert!(variants(&cs(&fine), &cs("f")).iter().any(|(f, _)| s(f) == "update_chain_block_local"));
    }

    #[test]
    fn folds_a_load_and_its_bias() {
        let src = "void f(s16 *p) {\n    s32 y;\n    y = p[1];\n    y += 0x34;\n    g(y);\n}\n";
        let res = variants(&cs(src), &cs("f"));
        assert_eq!(res.len(), 1, "{res:?}");
        assert!(s(&res[0].1).contains("    y = p[1] + 0x34;\n    g(y);"), "{res:?}");
    }

    #[test]
    fn parenthesises_what_c_needs() {
        assert_eq!(fold("a + b", 12, "*", "c").0, "(a + b) * c");
        assert_eq!(fold("a * b", 13, "-", "c - d").0, "a * b - (c - d)");
        assert_eq!(fold("x", 100, "<<", "2").0, "x << 2");
        assert_eq!(top_prec(&cs("-a * (b + c)")), 13);
        assert_eq!(top_prec(&cs("p->m[i]")), 100);
    }

    #[test]
    fn leaves_an_update_that_reads_the_variable() {
        let src = "void f(s32 a) {\n    s32 y;\n    y = a * 2;\n    y += y;\n    g(y);\n}\n";
        assert!(variants(&cs(src), &cs("f")).is_empty());
    }
}
