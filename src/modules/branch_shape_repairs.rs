//! Rust-only repair: four branch and statement shapes GCC 2.7.2 keeps apart, found matching a 1384-instruction N64
//! car-steering function (KMC GCC 2.7.2 `-O1 -fexpensive-optimizations -fforce-mem`, 18179 -> 1189 with these and
//! two existing families).
//!
//! - `andif_simple_compare_nest`: fold-const.c's `fold_truthop` turns `P && Q` into a branch-free `P & Q` when `Q`
//!   compares plain locals or constants (`simple_operand_p`, BRANCH_COST >= 2), so `if (a < K && x < 20.0f && ...)`
//!   comes out as `sltu`/`and` where the target branches on every test. A nested `if` at that conjunct keeps the
//!   short-circuit jumps: `if (A && B) { if (x < 20.0f && C) {...} }`. Same meaning (no `else` follows).
//!   (14899 -> 8984 on five such chains at once.)
//! - `sum_compound_steps`: `w = a * b + c * d + e * f;` written `w = a * b; w += c * d; w += e * f;`. With
//!   `-fexpensive-optimizations` (stmt.c `preserve_subexpressions_p`) every product of the one-statement form goes to a
//!   temporary and `w` is set once (two references); the stepped form sets `w` three times and reads it twice, which
//!   lifts its global.c priority (`floor_log2 (refs) * refs / live`) past two longer-lived floats: the target's
//!   `mul.s $f28, ...; add.s $f28, $f28, $f0` (4379 from 8564 with the pair `wx`/`wz`).
//! - `else_if_head_invert`: `if (C) { A } else if (D) {...} else {...}` written `if (!C) { if (D) ... } else { A }`.
//!   GCC lays out the first arm in line; the target branched (`beql`) to `A` placed after the chain.
//! - `cond_compare_per_path`: `if ((P ? a : b) > K) X else Y` written with the test in each path,
//!   `if (P) { if (a > K) X else Y } else { if (b > K) X else Y }`. fold distributes the comparison into the
//!   COND_EXPR either way, but only the written-out form gives each path its own `X`/`Y` before cross-jumping, so
//!   `x = b; if (c) x = a` (jump.c) applies per path and jump2 merges the copies into the target's shared
//!   `lui; mtc1; bc1f` after two compares (2009 -> 1189).
use super::csource::{blank, find, unbraced_body};
use super::integer_repair_support::edit;
use super::pattern_repairs::{finditer, group, re, slice};
use super::{cs, RustRepairMeta};
use std::collections::BTreeMap;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "branch_shape_repairs",
    families: &["andif_simple_compare_nest", "sum_compound_steps", "else_if_head_invert", "cond_compare_per_path"],
    needs: &["source", "name"],
    order: 1000,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const LIMIT: usize = 24;

type Text = Vec<char>;

fn s(t: &[char]) -> String {
    t.iter().collect()
}

fn is_ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// The index of the bracket that closes the one at `open` (`(`/`)` or `{`/`}`), in `clean`.
fn close_of(clean: &[char], open: usize, hi: usize) -> Option<usize> {
    let (a, b) = match clean.get(open) {
        Some('(') => ('(', ')'),
        Some('{') => ('{', '}'),
        _ => return None,
    };
    let mut depth = 0i64;
    for (i, &ch) in clean.iter().enumerate().take(hi).skip(open) {
        if ch == a {
            depth += 1;
        } else if ch == b {
            depth -= 1;
            if depth == 0 {
                return Some(i);
            }
        }
    }
    None
}

fn skip_ws(clean: &[char], mut i: usize, hi: usize) -> usize {
    while i < hi && clean[i].is_whitespace() {
        i += 1;
    }
    i
}

fn word_at(clean: &[char], i: usize, w: &str) -> bool {
    let wc: Vec<char> = w.chars().collect();
    i + wc.len() <= clean.len()
        && clean[i..i + wc.len()] == wc[..]
        && (i == 0 || !is_ident(clean[i - 1]))
        && clean.get(i + wc.len()).map_or(true, |&c| !is_ident(c))
}

/// The function's body `[lo, hi)` (inside its braces) in `clean`.
fn body(source: &[char], clean: &[char], name: &[char]) -> Option<(usize, usize)> {
    let (fstart, fend) = find(source, name)?;
    let m = re(&format!(r"\b{}\s*\([^{{}};]*\)\s*\{{", s(name))).search(&clean[..fend.min(clean.len())], fstart)?;
    let open = m[1]? - 1;
    let close = close_of(clean, open, clean.len())?;
    Some((open + 1, close))
}

/// An `if` statement: `if` at `at`, condition `(cl, cr)` exclusive of its parentheses, then-block braces `(to, tc)`,
/// and `else` (the word's index) with what follows it `(eo, ee)` (a braced block or an `if` chain) when present.
struct IfStmt {
    at: usize,
    cl: usize,
    cr: usize,
    to: usize,
    tc: usize,
    else_at: Option<usize>,
    eo: usize,
    ee: usize,
}

/// Parses the `if` at `at` with braced arms; `ee` is one past the statement's end.
fn parse_if(clean: &[char], at: usize, hi: usize) -> Option<IfStmt> {
    if !word_at(clean, at, "if") {
        return None;
    }
    let po = skip_ws(clean, at + 2, hi);
    if clean.get(po) != Some(&'(') {
        return None;
    }
    let pc = close_of(clean, po, hi)?;
    let to = skip_ws(clean, pc + 1, hi);
    if clean.get(to) != Some(&'{') {
        return None;
    }
    let tc = close_of(clean, to, hi)?;
    let after = skip_ws(clean, tc + 1, hi);
    if word_at(clean, after, "else") {
        let eo = skip_ws(clean, after + 4, hi);
        let ee = if clean.get(eo) == Some(&'{') {
            close_of(clean, eo, hi)? + 1
        } else if word_at(clean, eo, "if") {
            parse_if(clean, eo, hi)?.ee
        } else {
            return None;
        };
        return Some(IfStmt { at, cl: po + 1, cr: pc, to, tc, else_at: Some(after), eo, ee });
    }
    Some(IfStmt { at, cl: po + 1, cr: pc, to, tc, else_at: None, eo: tc + 1, ee: tc + 1 })
}

/// Every `if` in `[lo, hi)` that parses with braced arms.
fn ifs(clean: &[char], lo: usize, hi: usize) -> Vec<IfStmt> {
    let mut out = vec![];
    let mut i = lo;
    while i + 2 <= hi {
        if clean[i] == 'i' && word_at(clean, i, "if") {
            if let Some(st) = parse_if(clean, i, hi) {
                out.push(st);
            }
        }
        i += 1;
    }
    out
}

/// `[lo, hi)` split at top-level occurrences of the two-character operator `op` (`&&`).
fn split_top(clean: &[char], lo: usize, hi: usize, op: &str) -> Vec<(usize, usize)> {
    let oc: Vec<char> = op.chars().collect();
    let (mut parts, mut depth, mut last, mut i) = (vec![], 0i64, lo, lo);
    while i < hi {
        let c = clean[i];
        if c == '(' || c == '[' {
            depth += 1;
        } else if c == ')' || c == ']' {
            depth -= 1;
        } else if depth == 0 && i + oc.len() <= hi && clean[i..i + oc.len()] == oc[..] {
            parts.push((last, i));
            i += oc.len();
            last = i;
            continue;
        }
        i += 1;
    }
    parts.push((last, hi));
    parts
}

fn trim(t: &str) -> &str {
    t.trim()
}

/// Strips balanced outer parentheses.
fn unparen(t: &str) -> String {
    let mut t = t.trim().to_string();
    loop {
        let c: Vec<char> = t.chars().collect();
        if c.len() >= 2 && c[0] == '(' && close_of(&c, 0, c.len()) == Some(c.len() - 1) {
            t = s(&c[1..c.len() - 1]).trim().to_string();
        } else {
            return t;
        }
    }
}

/// A comparison of plain locals or literals (`x < 20.0f`, `a != b`): what fold's `simple_operand_p` accepts.
fn simple_compare(part: &str) -> bool {
    let p = unparen(part);
    let rx = re(r"^(-?(?:[A-Za-z_]\w*|0[xX][0-9A-Fa-f]+|\d+(?:\.\d*)?(?:[eE][-+]?\d+)?[fF]?))\s*(?:<=|>=|==|!=|<|>)\s*(-?(?:[A-Za-z_]\w*|0[xX][0-9A-Fa-f]+|\d+(?:\.\d*)?(?:[eE][-+]?\d+)?[fF]?))$");
    let pc = cs(&p);
    rx.match_at(&pc, 0).map_or(false, |m| m[1] == Some(pc.len()))
}

fn andif_nest(source: &[char], clean: &[char], lo: usize, hi: usize) -> Vec<(Text, Text)> {
    let mut out = vec![];
    let mut all: Vec<(usize, usize, Text)> = vec![];
    for st in ifs(clean, lo, hi) {
        if st.else_at.is_some() {
            continue;
        }
        let parts = split_top(clean, st.cl, st.cr, "&&");
        if parts.len() < 2 {
            continue;
        }
        let mut first = true;
        for k in 1..parts.len() {
            if !simple_compare(&s(&clean[parts[k].0..parts[k].1])) {
                continue;
            }
            let head = trim(&s(&source[st.cl..parts[k - 1].1])).to_string();
            let tail = trim(&s(&source[parts[k].0..st.cr])).to_string();
            let edits = vec![
                (st.cl, st.cr, cs(&head)),
                (st.to, st.to + 1, cs(&format!("{{ if ({tail}) {{"))),
                (st.tc, st.tc + 1, cs("} }")),
            ];
            if first {
                all.extend(edits.iter().cloned());
                first = false;
            }
            if out.len() < LIMIT {
                out.push((cs("andif_simple_compare_nest"), edit(source, &edits)));
            }
        }
    }
    // nested `if`s change positions inside each other: the combined child takes only edits that don't overlap
    let mut spans: Vec<(usize, usize)> = vec![];
    let mut keep: Vec<(usize, usize, Text)> = vec![];
    for e in all.chunks(3) {
        let (a, b) = (e[0].0, e[2].1);
        if spans.iter().any(|&(x, y)| a < y && x < b) {
            continue;
        }
        spans.push((a, b));
        keep.extend(e.iter().cloned());
    }
    if spans.len() > 1 {
        out.push((cs("andif_simple_compare_nest"), edit(source, &keep)));
    }
    out
}

/// The terms of `expr` at top-level binary `+`, `None` when it holds anything a split would reorder or repeat.
fn plus_terms(expr: &[char]) -> Option<Vec<(usize, usize)>> {
    let (mut terms, mut depth, mut last) = (vec![], 0i64, 0usize);
    let mut prev_operand = false;
    let mut i = 0;
    while i < expr.len() {
        let c = expr[i];
        match c {
            '(' | '[' => {
                depth += 1;
                prev_operand = false;
            }
            ')' | ']' => {
                depth -= 1;
                prev_operand = true;
            }
            '?' | '=' | ',' | ';' | '{' | '}' if depth == 0 => return None,
            '|' | '&' if depth == 0 && expr.get(i + 1) == Some(&c) => return None,
            '<' | '>' if depth == 0 => return None,
            '+' | '-' if expr.get(i + 1) == Some(&c) => return None,
            '+' if depth == 0 && prev_operand => {
                terms.push((last, i));
                last = i + 1;
                prev_operand = false;
            }
            _ if c.is_whitespace() => {}
            _ => prev_operand = is_ident(c) || c == '.',
        }
        i += 1;
    }
    terms.push((last, expr.len()));
    if terms.len() < 2 || terms.iter().any(|&(a, b)| expr[a..b].iter().all(|c| c.is_whitespace())) {
        return None;
    }
    Some(terms)
}

/// What a name is declared as: its type word and how many `*` or `[` it carries, when every declaration agrees.
fn declared(clean: &[char], name: &str) -> Option<(String, usize)> {
    // `&sp40[0]` asks about `sp40[0]`: in a pattern the brackets are a class, which found `sp400`'s declaration
    if !name.chars().all(|c| c.is_alphanumeric() || c == '_') {
        return None;
    }
    let rx = re(&format!(
        r"(?m)(?:^|[;{{}}(,])[ \t]*(?:(?:static|extern|volatile|register|const|struct|union|unsigned|signed)[ \t]+)*([A-Za-z_]\w*)(?:[ \t]+|(?=\*))(?:\**[ \t]*[A-Za-z_]\w*[ \t]*(?:\[\w*\])?[ \t]*,[ \t]*)*((?:\*[ \t]*)*)\b{name}\b[ \t]*(?=([;,=)\[(]))"
    ));
    let mut found: Option<(String, usize)> = None;
    for m in finditer(&rx, clean, 0, clean.len()) {
        let word = s(group(clean, &m, 1));
        // `a * name` is a product, not a declaration
        let typed = integer_word(&word)
            || float_word(&word)
            || word == "void"
            || (word.starts_with(|c: char| c.is_ascii_uppercase()) && !word.starts_with("D_"));
        if !typed {
            continue;
        }
        let stars = group(clean, &m, 2).iter().filter(|&&c| c == '*').count() + (s(group(clean, &m, 3)) == "[") as usize;
        if found.as_ref().is_some_and(|(w, n)| (w, n) != (&word, &stars)) {
            return None;
        }
        found = Some((word, stars));
    }
    found
}

/// Whether arithmetic on a pointer to this type (`word1`) counts bytes.
fn byte_pointer(pointer: &str) -> bool {
    ["void1", "u81", "s81", "char1", "M2C_UNK81"].contains(&pointer)
}

fn float_word(word: &str) -> bool {
    ["f32", "f64", "float", "double"].contains(&word)
}

fn integer_word(word: &str) -> bool {
    ["s8", "u8", "s16", "u16", "s32", "u32", "s64", "u64", "int", "char", "short", "long", "unsigned", "signed"].contains(&word)
        || ["M2C_UNK", "M2C_UNK8", "M2C_UNK16", "M2C_UNK32"].contains(&word)
}

/// Whether anything in the term is floating point: a literal, a type or cast, a float name or one read through. What
/// an integer cast or an integer field load covers is an integer whatever it holds.
fn has_float(clean: &[char], term: &str) -> bool {
    let field = re(r"M2C_FIELD\s*\((?:[^()]|\((?:[^()]|\((?:[^()]|\([^()]*\))*\))*\))*?,\s*([A-Za-z_]\w*)[\s*]*,\s*\w+\s*\)");
    let cast = re(r"\(\s*(?:s8|u8|s16|u16|s32|u32|int)\s*\)\s*(?:[A-Za-z_]\w*|\((?:[^()]|\((?:[^()]|\((?:[^()]|\([^()]*\))*\))*\))*\))");
    let mut text = cs(term);
    while let Some(m) = field.search(&text, 0) {
        let loaded = if float_word(&s(group(&text, &m, 1))) { "1.0f" } else { "1" };
        text.splice(m[0].unwrap()..m[1].unwrap(), cs(loaded));
    }
    while let Some(m) = cast.search(&text, 0) {
        text.splice(m[0].unwrap()..m[1].unwrap(), cs("1"));
    }
    re(r"(?<![\w])(?:[0-9]+\.[0-9]*|\.[0-9]+|[0-9]+[eE][-+]?[0-9]+)|\b(?:f32|f64|float|double)\b").search(&text, 0).is_some()
        || re(r"\b[A-Za-z_]\w*").find_all(&text).into_iter().any(|m| {
            let (from, to) = (m[0].unwrap(), m[1].unwrap());
            declared(clean, &s(slice(&text, from, to))).is_some_and(|(w, stars)| {
                let read = stars == 0
                    || text[to..].iter().find(|c| !c.is_whitespace()).is_some_and(|&c| c == '[')
                    || text[..from].iter().rev().find(|c| !c.is_whitespace()).is_some_and(|&c| c == '*');
                float_word(&w) && read
            })
        })
}

/// Whether every name in the term is declared an integer (so the term is one).
fn all_integer(clean: &[char], term: &str) -> bool {
    let chars = cs(term);
    !has_float(clean, term)
        && re(r"\b[A-Za-z_]\w*").find_all(&chars).into_iter().all(|m| {
            declared(clean, &s(slice(&chars, m[0].unwrap(), m[1].unwrap()))).is_some_and(|(w, _)| integer_word(&w))
        })
}

/// The pointee of a term that is itself a pointer: a cast, a pointer's or array's name.
fn pointer_term(clean: &[char], term: &str) -> Option<String> {
    let mut t = term.trim();
    while t.starts_with('(') && t.ends_with(')') && unparen(t) != t {
        t = t[1..t.len() - 1].trim();
    }
    let chars = cs(t);
    if let Some(m) = re(r"^\(\s*([A-Za-z_]\w*)\s*((?:\*\s*)+)\)").search(&chars, 0) {
        return Some(format!("{}{}", s(group(&chars, &m, 1)), group(&chars, &m, 2).iter().filter(|&&c| c == '*').count()));
    }
    if let Some(name) = t.strip_prefix('&') {
        return Some(declared(clean, name.trim()).filter(|d| d.1 == 0).map_or("&".into(), |(w, _)| format!("{w}1")));
    }
    if re(r"^[A-Za-z_]\w*$").search(&chars, 0).is_some() {
        return declared(clean, t).filter(|d| d.1 > 0).map(|(w, n)| format!("{w}{n}"));
    }
    re(r"^M2C_FIELD\s*\(.*,\s*[\w ]+\*\s*\*\s*,[^,]*\)$").search(&chars, 0).is_some().then(|| "*".into())
}

/// Whether `var = a; var += b; ...` computes what `var = a + b + ...` does. Each step converts to `var`'s type and a
/// pointer scales what it adds: a byte pointer or an integer takes integers (and may start from a byte pointer),
/// another pointer only one to its own type, and a float sum must not begin with two integers.
fn steps_keep_the_sum(clean: &[char], var: &str, terms: &[String]) -> bool {
    let Some((word, stars)) = declared(clean, var) else { return false };
    let plain = |t: &String| pointer_term(clean, t).is_none() && !has_float(clean, t);
    // `int = int + pointer` steps the same way when the pointer comes last
    let address_last = stars == 0 && ["s32", "u32", "int"].contains(&word.as_str());
    let checked = if address_last && !has_float(clean, &terms[terms.len() - 1]) { terms.len() - 1 } else { terms.len() };
    if !(stars == 0 && float_word(&word)) && !terms[1..checked.max(1)].iter().all(plain) {
        return false;
    }
    let first = pointer_term(clean, &terms[0]);
    if stars > 0 {
        let own = format!("{word}{stars}");
        return if byte_pointer(&own) {
            first.map_or(!has_float(clean, &terms[0]), |p| byte_pointer(&p))
        } else {
            first == Some(own)
        };
    }
    if float_word(&word) {
        return !(all_integer(clean, &terms[0]) && all_integer(clean, &terms[1]));
    }
    integer_word(&word) && first.map_or(!has_float(clean, &terms[0]), |p| byte_pointer(&p))
}

fn sum_steps(source: &[char], clean: &[char], lo: usize, hi: usize) -> Vec<(Text, Text)> {
    let rx = re(r"(?m)^([ \t]*)([A-Za-z_]\w*)[ \t]*=(?!=)[ \t]*([^;{}\n]+);");
    let mut out = vec![];
    let mut all: Vec<(usize, usize, Text)> = vec![];
    let mut by_table = BTreeMap::<String, Vec<_>>::new();
    let indexed = re(r"^([A-Za-z_]\w*)\[([A-Za-z_]\w*)\]$");
    let selector = re(r"^\(?[A-Za-z_]\w*(?:[ \t]*>>[ \t]*(?:0[xX][0-9a-fA-F]+|[0-9]+))?\)?$");
    let mut at = lo;
    while let Some(m) = rx.search(&clean[..hi], at) {
        at = m[1].unwrap();
        let ind = s(&source[m[2].unwrap()..m[3].unwrap()]);
        let var = s(&clean[m[4].unwrap()..m[5].unwrap()]);
        let (el, er) = (m[6].unwrap(), m[7].unwrap());
        if ["return", "case", "goto", "else"].contains(&var.as_str()) {
            continue;
        }
        let expr: Text = clean[el..er].to_vec();
        let Some(terms) = plus_terms(&expr) else { continue };
        // the variable must not be read by its own right-hand side
        let mentions = re(&format!(r"(?<![\w.>]){var}\b"));
        if mentions.search(&expr, 0).is_some() {
            continue;
        }
        let pieces: Vec<String> = terms.iter().map(|&(a, b)| trim(&s(&source[el + a..el + b])).to_string()).collect();
        if !steps_keep_the_sum(clean, &var, &pieces) {
            continue;
        }
        let mut text = format!("{var} = {};", pieces[0]);
        for p in &pieces[1..] {
            text.push_str(&format!("\n{ind}{var} += {p};"));
        }
        if unbraced_body(clean, m[4].unwrap()) {
            text = format!("{{ {text} }}");
        }
        let e = (m[4].unwrap(), m[1].unwrap(), cs(&text));
        // Select parallel integer lookups separately from unrelated scalar and matrix sums.
        let table = match pieces.as_slice() {
            [first, second] if selector.search(&cs(first), 0).is_some() => indexed
                .search(&cs(second), 0)
                .map(|index| &second[index[2].unwrap()..index[3].unwrap()]),
            _ => None,
        };
        if let Some(table) = table {
            let declaration = re(&format!(r"(?m)^[ 	]*extern[ 	]+u16[ 	]*\*[ 	]*{table}[ 	]*;"));
            let local = re(&format!(r"(?m)^[ 	]*s16[ 	]+{var}[ 	]*;"));
            let address = re(&format!(r"&[ 	]*{var}\b"));
            if declaration.search(&clean[..lo], 0).is_some()
                && local.search(&clean[..hi], lo).is_some()
                && address.search(&clean[..hi], lo).is_none()
            {
                by_table.entry(table.to_owned()).or_default().push(e.clone());
            }
        }
        all.push(e.clone());
        if out.len() < LIMIT {
            out.push((cs("sum_compound_steps"), edit(source, &[e])));
        }
    }
    if all.len() > 1 {
        out.push((cs("sum_compound_steps"), edit(source, &all)));
    }
    for group in by_table.values().filter(|group| group.len() > 1 && group.len() < all.len()).take(LIMIT) {
        out.push((cs("sum_compound_steps"), edit(source, group)));
    }
    out
}

/// `!(C)`, or the comparison turned round when `C` is one `==` / `!=`.
fn negate(c: &str) -> String {
    let u = unparen(c);
    let uc = cs(&u);
    let parts_eq = split_top(&uc, 0, uc.len(), "==");
    let parts_ne = split_top(&uc, 0, uc.len(), "!=");
    let logical = split_top(&uc, 0, uc.len(), "&&").len() > 1 || split_top(&uc, 0, uc.len(), "||").len() > 1 || u.contains('?');
    if !logical && parts_eq.len() == 2 && parts_ne.len() == 1 {
        return format!("{} != {}", trim(&s(&uc[..parts_eq[0].1])), trim(&s(&uc[parts_eq[1].0..])));
    }
    if !logical && parts_ne.len() == 2 && parts_eq.len() == 1 {
        return format!("{} == {}", trim(&s(&uc[..parts_ne[0].1])), trim(&s(&uc[parts_ne[1].0..])));
    }
    format!("!({u})")
}

fn else_if_invert(source: &[char], clean: &[char], lo: usize, hi: usize) -> Vec<(Text, Text)> {
    let mut out = vec![];
    for st in ifs(clean, lo, hi) {
        let Some(else_at) = st.else_at else { continue };
        if !word_at(clean, st.eo, "if") {
            continue;
        }
        // an `if` that is itself the tail of an `else` is part of a chain someone else heads
        let before = s(&clean[lo..st.at]);
        if before.trim_end().ends_with("else") {
            continue;
        }
        let cond = s(&source[st.cl..st.cr]);
        let rest = s(&source[st.eo..st.ee]);
        let then = s(&source[st.to..=st.tc]);
        let _ = else_at;
        let text = format!("if ({}) {{\n{}\n}} else {}", negate(&cond), rest, then);
        if out.len() < LIMIT {
            out.push((cs("else_if_head_invert"), edit(source, &[(st.at, st.ee, cs(&text))])));
        }
    }
    out
}

/// `(P ? A : B) OP R` at the top of a condition: the spans of P, A, B and the text of ` OP R`.
fn ternary_compare(clean: &[char], cl: usize, cr: usize) -> Option<((usize, usize), (usize, usize), (usize, usize), (usize, usize))> {
    let o = skip_ws(clean, cl, cr);
    if clean.get(o) != Some(&'(') {
        return None;
    }
    let c = close_of(clean, o, cr)?;
    let rest = s(&clean[c + 1..cr]);
    let rc = cs(rest.trim());
    if !re(r"^(?:<=|>=|==|!=|<|>)\s*[^&|?]+$").match_at(&rc, 0).map_or(false, |m| m[1] == Some(rc.len())) {
        return None;
    }
    // the top-level `?` and its `:` inside the parentheses
    let (mut depth, mut q, mut colon, mut nest) = (0i64, None, None, 0i64);
    for i in o + 1..c {
        match clean[i] {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            '?' if depth == 0 => {
                if q.is_none() {
                    q = Some(i);
                } else {
                    nest += 1;
                }
            }
            ':' if depth == 0 && q.is_some() => {
                if nest == 0 {
                    colon = Some(i);
                    break;
                }
                nest -= 1;
            }
            _ => {}
        }
    }
    let (q, colon) = (q?, colon?);
    Some(((o + 1, q), (q + 1, colon), (colon + 1, c), (c + 1, cr)))
}

fn cond_per_path(source: &[char], clean: &[char], lo: usize, hi: usize) -> Vec<(Text, Text)> {
    let label = re(r"(?m)^\s*(?:case\b|default\s*:|[A-Za-z_]\w*\s*:(?!:))");
    let mut out = vec![];
    for st in ifs(clean, lo, hi) {
        let Some((p, a, b, op)) = ternary_compare(clean, st.cl, st.cr) else { continue };
        // the arms are written twice: no labels or declarations to repeat
        let span: Text = clean[st.to..st.ee].to_vec();
        if label.search(&span, 0).is_some() {
            continue;
        }
        if st.else_at.is_some() && !(clean.get(st.eo) == Some(&'{')) {
            continue;
        }
        let tx = |r: (usize, usize)| trim(&s(&source[r.0..r.1])).to_string();
        let then = s(&source[st.to..=st.tc]);
        let els = st.else_at.map(|_| format!(" else {}", s(&source[st.eo..st.ee]))).unwrap_or_default();
        let opt = tx(op);
        let text = format!(
            "if ({}) {{\n    if ({} {opt}) {then}{els}\n}} else {{\n    if ({} {opt}) {then}{els}\n}}",
            unparen(&tx(p)),
            tx(a),
            tx(b)
        );
        if out.len() < LIMIT {
            out.push((cs("cond_compare_per_path"), edit(source, &[(st.at, st.ee, cs(&text))])));
        }
    }
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let clean = blank(source);
    let Some((lo, hi)) = body(source, &clean, name) else { return vec![] };
    let mut out = andif_nest(source, &clean, lo, hi);
    out.extend(sum_steps(source, &clean, lo, hi));
    out.extend(else_if_invert(source, &clean, lo, hi));
    out.extend(cond_per_path(source, &clean, lo, hi));
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "branch_shape_repairs.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str, family: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().filter(|(f, _)| s(f) == family).map(|(_, t)| s(&t)).collect()
    }

    fn squash(t: &str) -> String {
        t.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn nests_the_if_at_a_simple_compare() {
        let src = "void f(Car *c, s32 i) {\n    f32 ang;\n    ang = g();\n    if (T[i] < 200.0f && c->p < c->q && ang < 20.0f && c->a > 0.5f) {\n        h(1);\n    }\n}\n";
        let out = run(src, "andif_simple_compare_nest");
        assert_eq!(out.len(), 1, "{out:?}");
        assert!(squash(&out[0]).contains("if (T[i] < 200.0f && c->p < c->q) { if (ang < 20.0f && c->a > 0.5f) { h(1); } }"), "{}", out[0]);
    }

    #[test]
    fn leaves_an_if_with_an_else() {
        let src = "void f(s32 i) {\n    f32 ang;\n    if (T[i] < 2 && ang < 20.0f) {\n        h(1);\n    } else {\n        h(2);\n    }\n}\n";
        assert!(run(src, "andif_simple_compare_nest").is_empty());
    }

    #[test]
    fn combines_every_chain() {
        let src = "void f(s32 i) {\n    f32 a;\n    if (T[i] < 2.0f && a < 20.0f) {\n        h(1);\n    }\n    if (U[i] > 3.0f && a < 50.0f && V[i]) {\n        h(2);\n    }\n}\n";
        let out = run(src, "andif_simple_compare_nest");
        assert_eq!(out.len(), 3);
        let all = squash(&out[2]);
        assert!(all.contains("if (T[i] < 2.0f) { if (a < 20.0f) { h(1); } }") && all.contains("if (U[i] > 3.0f) { if (a < 50.0f && V[i]) { h(2); } }"), "{all}");
    }

    #[test]
    fn steps_a_sum_into_compound_adds() {
        let src = "void f(f32 a, f32 b, f32 c) {\n    f32 w;\n    f32 z;\n    w = a * T[0] + b * T[1] + c * T[2];\n    z = a * U[0] + (b + c);\n    g(w, z);\n}\n";
        let out = run(src, "sum_compound_steps");
        assert_eq!(out.len(), 3, "{out:?}");
        assert!(out[0].contains("w = a * T[0];\n    w += b * T[1];\n    w += c * T[2];"), "{}", out[0]);
        assert!(out[1].contains("z = a * U[0];\n    z += (b + c);"), "{}", out[1]);
        assert!(out[2].contains("w += c * T[2];") && out[2].contains("z += (b + c);"));
    }

    #[test]
    fn groups_sums_of_one_typed_halfword_table() {
        let src = "extern u16 *palette;
extern u16 *other;
void f(u16 i, u16 packed, s32 selector) {
    s16 first;
    s16 second;
    s16 third;
    s32 unrelated;
    first = (packed >> 0xC) + palette[i];
    second = (selector) + palette[i];
    third = selector + other[i];
    unrelated = i + 4;
    consume(first, second, third, unrelated);
}
";
        let expected = src.replace(
            "first = (packed >> 0xC) + palette[i];",
            "first = (packed >> 0xC);
    first += palette[i];",
        ).replace(
            "second = (selector) + palette[i];",
            "second = (selector);
    second += palette[i];",
        );
        assert!(run(src, "sum_compound_steps").contains(&expected));
        assert!(!run(&src.replace("u16 *palette", "u32 *palette"), "sum_compound_steps")
            .contains(&expected.replace("u16 *palette", "u32 *palette")));
        assert!(!run(&src.replace("consume(first", "consume(&first"), "sum_compound_steps")
            .contains(&expected.replace("consume(first", "consume(&first")));
    }

    #[test]
    fn keeps_a_sum_that_reads_its_variable() {
        let src = "void f(f32 a) {\n    f32 w;\n    w = 1.0f;\n    w = w * a + a;\n    x = -a + a;\n    y = a++ + a;\n    g(w);\n}\n";
        let out = run(src, "sum_compound_steps");
        assert!(out.iter().all(|t| !t.contains("w += a;") && !t.contains("y += a;")), "{out:?}");
    }

    #[test]
    fn keeps_a_sum_whose_steps_would_compute_something_else() {
        let kept = |decls: &str, body: &str| {
            run(&format!("void f(s32 i) {{\n{decls}    {body}\n}}\n"), "sum_compound_steps").is_empty()
        };
        // a pointer started from another pointee, or from an integer, scales the constant differently
        assert!(kept("    Car *p;\n    s32 v;\n", "p = v + 0x2BFC;"));
        assert!(kept("    s16 *p;\n    u8 *v;\n", "p = v + 0x2BFC;"));
        assert!(!kept("    u8 *p;\n    u8 *v;\n", "p = v + 0x2BFC;"));
        assert!(!kept("    u8 *p;\n    s32 v;\n", "p = (u8 *) v + 0x2BFC;"));
        assert!(!kept("    void *p;\n    s32 v;\n", "p = v + 0x2BFC;"));
        assert!(kept("    s32 *p;\n    s32 v;\n", "p = v + 0x2BFC;"));
        assert!(!kept("    s32 n;\n    u8 *v;\n", "n = v + 0x2BFC;"));
        assert!(kept("    s32 n;\n    s16 *v;\n", "n = v + 2;"));
        assert!(!kept("    f32 a, w, z;\n", "w = a * z + 1;"));
        assert!(!kept("    s32 n;\n    u8 *v;\n", "n = i + v;"));
        assert!(!kept("    s32 n;\n    f32 *v;\n", "n = M2C_FIELD(v, s32 *, 0) + 1;"));
        assert!(!kept("    s32 n;\n    f32 x;\n", "n = (s32) (x * x) + 1;"));
        assert!(kept("    s32 n;\n    f32 *v;\n", "n = *v + 1;"));
        assert!(kept("    s32 n;\n    void *v;\n", "n = M2C_FIELD(v, f32 *, 4) + 1;"));
        // an integer takes each float on its own, or an address scaled
        assert!(kept("    s32 n;\n    f32 a;\n", "n = a + a;"));
        assert!(kept("    s32 n;\n", "n = i + 0.5f;"));
        assert!(kept("    s32 n;\n    s16 *p;\n", "n = p + i;"));
        assert!(!kept("    s32 n;\n    s32 m;\n", "n = m + i;"));
        // a float sum of two integers is an integer sum first
        assert!(kept("    f32 w;\n    s32 m;\n", "w = m + i;"));
        assert!(!kept("    f32 w;\n    f32 a;\n", "w = i + a;"));
        // nothing says what an undeclared name is
        assert!(kept("", "D_80001000 = i + 4;"));
    }

    #[test]
    fn inverts_the_head_of_an_else_if_chain() {
        let src = "void f(Car *c) {\n    if (c->m == 1) {\n        c->a = 0;\n    } else if (c->s < 103.0f) {\n        c->b++;\n    } else {\n        c->b = 0;\n    }\n}\n";
        let out = run(src, "else_if_head_invert");
        assert_eq!(out.len(), 1, "{out:?}");
        assert!(squash(&out[0]).contains("if (c->m != 1) { if (c->s < 103.0f) { c->b++; } else { c->b = 0; } } else { c->a = 0; }"), "{}", out[0]);
    }

    #[test]
    fn writes_the_compare_into_each_path() {
        let src = "void f(f32 d, f32 h) {\n    f32 sign;\n    if (((((d > 0.0f) ? d : -d) < 5.0f) ? g(h) : d) > 0.0f) {\n        sign = 1.0f;\n    } else {\n        sign = -1.0f;\n    }\n    k(sign);\n}\n";
        let out = run(src, "cond_compare_per_path");
        assert_eq!(out.len(), 1, "{out:?}");
        let t = squash(&out[0]);
        assert!(t.contains("if (((d > 0.0f) ? d : -d) < 5.0f) { if (g(h) > 0.0f) { sign = 1.0f; } else { sign = -1.0f; } } else { if (d > 0.0f) { sign = 1.0f; } else { sign = -1.0f; } }"), "{t}");
    }

    #[test]
    fn leaves_a_ternary_without_a_comparison() {
        let src = "void f(f32 d) {\n    if (d > 0.0f ? g() : h()) {\n        k(1);\n    }\n}\n";
        assert!(run(src, "cond_compare_per_path").is_empty());
    }

    #[test]
    fn an_unbraced_body_keeps_its_own_statement() {
        let src = "void f(s32 p, s32 q) {\n    s32 a;\n    if (p)\n        a = p + q;\n    g(a);\n}\n";
        let out = run(src, "sum_compound_steps");
        assert_eq!(out, [src.replace("a = p + q;", "{ a = p;\n        a += q; }")]);
    }

    #[test]
    fn an_element_is_not_declared_by_a_longer_name() {
        assert_eq!(declared(&cs("void f(void) {\n    s32 sp400;\n}\n"), "sp40[0]"), None);
    }
}
