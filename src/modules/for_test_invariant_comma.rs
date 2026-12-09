//! A loop-invariant assignment written just before a `for` loop, moved into the loop's test after the compare:
//! `X = E; for (I; C; S)` as `for (I; t = C, X = E, t; S)`, with `t` a new `s32`.
//!
//! Why (an N64 SN GCC 2.8.1 `-O2` animation sampler, 803 instructions, matched by hand from 12208): two counting loops
//! `i = 0; base = w & ~1; for (; i < n; i++) { .. }` need a `for` (jump.c's copied entry test and its
//! `NOTE_INSN_LOOP_VTOP` make reorg predict the body's skip branches taken, which leaves the inner `bnez` slot empty
//! as in the target; a guarded `do { } while` steals the loop test's `slt` into it). But the copied test
//! `slt t, i, n; beqz t` is folded to `blez n` by combine from three insns (`i = 0`, the `slt`, the jump), and
//! combine re-emits the still-needed `i = 0` where the `slt` was: after the `li -2; and` of `base`, so sched2 kept
//! `li; and; i = 0` where the target has `i = 0; li; and` (14 reordered rows, 420 points). Writing `base`'s
//! assignment inside the test after the compare puts the `slt` (and so the re-emitted `i = 0`) ahead of the `li; and`
//! in the copied test; loop.c hoists the in-loop copy and cse2 drops it as redundant. 420 -> 0, both loops needed it.
//! The plain `X = E, C` spelling (assignment before the compare) is offered too; it leaves the order as it was.
//!
//! Only side-effect-free tests and invariants that read no memory, call nothing and use nothing the loop writes are
//! moved, so every child computes what the parent did.
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "for_test_invariant_comma",
    families: &["for_test_invariant_comma"],
    needs: &["source", "name"],
    order: 159,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "for_test_invariant_comma";
const LIMIT: usize = 8;

fn is_ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn skip_ws(t: &[char], mut i: usize) -> usize {
    while i < t.len() && t[i].is_whitespace() {
        i += 1;
    }
    i
}

fn ident_at(t: &[char], i: usize) -> Option<(String, usize)> {
    if i >= t.len() || !(t[i].is_ascii_alphabetic() || t[i] == '_') || (i > 0 && is_ident_char(t[i - 1])) {
        return None;
    }
    let mut j = i;
    while j < t.len() && is_ident_char(t[j]) {
        j += 1;
    }
    Some((t[i..j].iter().collect(), j))
}

/// Index after the bracket matching the one at `i`.
fn close(t: &[char], i: usize, open: char, shut: char) -> Option<usize> {
    let mut depth = 0i32;
    for (k, &c) in t.iter().enumerate().skip(i) {
        if c == open {
            depth += 1;
        } else if c == shut {
            depth -= 1;
            if depth == 0 {
                return Some(k + 1);
            }
        }
    }
    None
}

fn idents(t: &[char]) -> Vec<String> {
    let mut out = vec![];
    let mut i = 0;
    while i < t.len() {
        if t[i].is_ascii_digit() {
            while i < t.len() && is_ident_char(t[i]) {
                i += 1; // a number and its suffix
            }
        } else if let Some((w, j)) = ident_at(t, i) {
            out.push(w);
            i = j;
        } else {
            i += 1;
        }
    }
    out
}

/// Positions of `name` as a whole word in `t`.
fn word_hits(t: &[char], name: &str) -> Vec<usize> {
    let n: Vec<char> = name.chars().collect();
    let mut out = vec![];
    let mut i = 0;
    while i + n.len() <= t.len() {
        if t[i..i + n.len()] == n[..]
            && (i == 0 || !is_ident_char(t[i - 1]))
            && (i + n.len() == t.len() || !is_ident_char(t[i + n.len()]))
        {
            out.push(i);
            i += n.len();
        } else {
            i += 1;
        }
    }
    out
}

/// Whether `t` writes `name` (`name =`, `name op=`, `name++`, `++name`, `--`, or takes its address).
fn assigns(t: &[char], name: &str) -> bool {
    for h in word_hits(t, name) {
        let after = skip_ws(t, h + name.chars().count());
        let rest: String = t[after..t.len().min(after + 3)].iter().collect();
        if rest.starts_with("++") || rest.starts_with("--") {
            return true;
        }
        if rest.starts_with('=') && !rest.starts_with("==") {
            return true;
        }
        let ops = ["+=", "-=", "*=", "/=", "%=", "&=", "|=", "^=", "<<=", ">>="];
        if ops.iter().any(|o| rest.starts_with(o)) {
            return true;
        }
        let mut b = h;
        while b > 0 && t[b - 1].is_whitespace() {
            b -= 1;
        }
        if b >= 2 && ((t[b - 1] == '+' && t[b - 2] == '+') || (t[b - 1] == '-' && t[b - 2] == '-')) {
            return true;
        }
        if b >= 1 && t[b - 1] == '&' && (b < 2 || t[b - 2] != '&') {
            return true;
        }
    }
    false
}

/// No assignment, step or call: a test or value that can be evaluated once more without changing anything.
fn pure(t: &[char]) -> bool {
    let s: String = t.iter().collect();
    if s.contains("++") || s.contains("--") || s.contains('{') || s.contains('}') || s.contains(';') || s.contains('?') {
        return false;
    }
    let c: Vec<char> = s.chars().collect();
    for (k, &ch) in c.iter().enumerate() {
        if ch == '=' {
            let prev = if k > 0 { c[k - 1] } else { ' ' };
            let next = c.get(k + 1).copied().unwrap_or(' ');
            if next == '=' || prev == '=' || prev == '!' || prev == '<' || prev == '>' {
                continue;
            }
            return false;
        }
    }
    // A call: an identifier followed by `(` (casts start with `(`, so they pass).
    let mut i = 0;
    while i < c.len() {
        if let Some((_, j)) = ident_at(&c, i) {
            if c.get(skip_ws(&c, j)) == Some(&'(') {
                return false;
            }
            i = j;
        } else {
            i += 1;
        }
    }
    true
}

/// An invariant that reads only registers: no dereference, index, member, `*` or address.
fn register_only(t: &[char]) -> bool {
    let s: String = t.iter().collect();
    pure(t) && !s.contains("->") && !s.contains('[') && !s.contains('*') && !s.contains('.') && !address_of(t)
}

/// Whether `t` takes an address: a unary `&` (one not between two operands).
fn address_of(t: &[char]) -> bool {
    for (k, &c) in t.iter().enumerate() {
        if c != '&' || t.get(k + 1) == Some(&'&') || (k > 0 && t[k - 1] == '&') {
            continue;
        }
        let mut b = k;
        while b > 0 && t[b - 1].is_whitespace() {
            b -= 1;
        }
        if b == 0 || !(is_ident_char(t[b - 1]) || t[b - 1] == ')' || t[b - 1] == ']') {
            return true;
        }
    }
    false
}

/// One movable statement before a `for`: its span, the local and the value.
struct Moved {
    start: usize,
    end: usize,
    name: String,
    expr: String,
}

struct Site {
    /// Index of `for`'s test inside the header: the test is `t[test.0..test.1]`.
    test: (usize, usize),
    moved: Vec<Moved>,
}

/// Start of the statement that ends at `end` (exclusive, `t[end - 1] == ';'`): after the previous `;`, `{` or `}`.
fn statement_start(t: &[char], end: usize) -> usize {
    let mut s = end - 1;
    while s > 0 && !matches!(t[s - 1], ';' | '{' | '}') {
        s -= 1;
    }
    skip_ws(t, s)
}

/// The `for` loop whose keyword is at `at`, with the assignments just before it that can move into its test.
fn site_at(t: &[char], at: usize, func_end: usize) -> Option<Site> {
    let (kw, i) = ident_at(t, at)?;
    if kw != "for" {
        return None;
    }
    let open = skip_ws(t, i);
    if t.get(open) != Some(&'(') {
        return None;
    }
    let shut = close(t, open, '(', ')')?;
    let header = &t[open + 1..shut - 1];
    let semis: Vec<usize> = header.iter().enumerate().filter(|(_, &c)| c == ';').map(|(k, _)| k).collect();
    if semis.len() != 2 {
        return None;
    }
    let (ts, te) = (open + 1 + semis[0] + 1, open + 1 + semis[1]);
    if t[ts..te].iter().all(|c| c.is_whitespace()) || !pure(&t[ts..te]) {
        return None; // an empty test has nothing to put the value after; a test with effects stays as it is
    }
    let body_at = skip_ws(t, shut);
    let body_end = if t.get(body_at) == Some(&'{') {
        close(t, body_at, '{', '}')?
    } else {
        (body_at..func_end).find(|&p| t[p] == ';')? + 1
    };
    let lp = &t[open..body_end];
    // Walk back over the statements before the `for` (at most three), in the same block. A statement moves into the
    // test when it is a register-only assignment to a local the loop never names; the ones stepped over (and those
    // that move) must not touch what a moved one sets or reads.
    let mut moved: Vec<Moved> = vec![];
    let mut passed: Vec<char> = vec![];
    let mut end = at;
    for _ in 0..3 {
        let mut e = end;
        while e > 0 && t[e - 1].is_whitespace() {
            e -= 1;
        }
        if e == 0 || t[e - 1] != ';' {
            break;
        }
        let s = statement_start(t, e);
        let stmt = &t[s..e - 1];
        let Some((name, j)) = ident_at(stmt, 0) else { break };
        if ["return", "goto", "break", "continue", "case", "default"].contains(&name.as_str()) {
            break;
        }
        let jj = skip_ws(stmt, j);
        let expr = &stmt[(jj + 1).min(stmt.len())..];
        let movable = stmt.get(jj) == Some(&'=')
            && stmt.get(jj + 1) != Some(&'=')
            && register_only(expr)
            && word_hits(lp, &name).is_empty()
            && !idents(expr).iter().any(|id| id == &name || assigns(lp, id))
            // What it sets and reads is untouched between it and the loop.
            && word_hits(&passed, &name).is_empty()
            && !idents(expr).iter().any(|id| assigns(&passed, id));
        if movable {
            let mut ls = s;
            while ls > 0 && t[ls - 1] != '\n' && t[ls - 1].is_whitespace() {
                ls -= 1;
            }
            let mut le = e;
            while le < t.len() && t[le] != '\n' && t[le].is_whitespace() {
                le += 1;
            }
            if le < t.len() && t[le] == '\n' {
                le += 1;
            }
            let line_alone = (ls == 0 || t[ls - 1] == '\n') && (le == t.len() || t[le - 1] == '\n');
            let (a, b) = if line_alone { (ls, le) } else { (s, e) };
            moved.push(Moved { start: a, end: b, name, expr: expr.iter().collect::<String>().trim().to_string() });
        }
        let mut next = t[s..e].to_vec();
        next.push(' ');
        next.extend(passed);
        passed = next;
        end = s;
    }
    if moved.is_empty() {
        return None;
    }
    Some(Site { test: (ts, te), moved })
}

/// A local name not used in `func`.
fn fresh(func: &[char]) -> String {
    for n in 0.. {
        let name = if n == 0 { "loop_test".to_string() } else { format!("loop_test{n}") };
        if word_hits(func, &name).is_empty() {
            return name;
        }
    }
    unreachable!()
}

/// Apply `sites` (each with the moves chosen) to `source`. `after` puts the value after the compare (through `tmp`).
fn apply(source: &[char], open: usize, sites: &[(usize, (usize, usize), Vec<&Moved>)], after: bool, tmp: &str) -> Vec<char> {
    // Edits: (start, end, replacement), applied from the back.
    let mut edits: Vec<(usize, usize, String)> = vec![];
    for (_, (ts, te), moves) in sites {
        let test: String = source[*ts..*te].iter().collect::<String>().trim().to_string();
        let values: Vec<String> = moves.iter().rev().map(|m| format!("{} = {}", m.name, m.expr)).collect();
        let new = if after {
            format!(" {tmp} = {test}, {}, {tmp}", values.join(", "))
        } else {
            format!(" {}, {test}", values.join(", "))
        };
        edits.push((*ts, *te, new));
        for m in moves {
            edits.push((m.start, m.end, String::new()));
        }
    }
    if after {
        edits.push((open + 1, open + 1, format!("\n    s32 {tmp};")));
    }
    edits.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.cmp(&a.1)));
    let mut text = source.to_vec();
    for (s, e, r) in edits {
        text.splice(s..e, r.chars());
    }
    text
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let name: String = name.iter().collect();
    let Some(def) = word_hits(source, &name).into_iter().find(|&h| {
        let after = skip_ws(source, h + name.chars().count());
        source.get(after) == Some(&'(')
            && close(source, after, '(', ')').map(|e| source.get(skip_ws(source, e)) == Some(&'{')).unwrap_or(false)
    }) else {
        return vec![];
    };
    let open = skip_ws(source, close(source, skip_ws(source, def + name.chars().count()), '(', ')').unwrap());
    let Some(func_end) = close(source, open, '{', '}') else { return vec![] };
    let tmp = fresh(&source[open..func_end]);
    let mut sites = vec![];
    for at in word_hits(&source[..func_end], "for") {
        if at > open {
            if let Some(site) = site_at(source, at, func_end) {
                sites.push(site);
            }
        }
    }
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    let push = |text: Vec<char>, out: &mut Vec<(Vec<char>, Vec<char>)>| {
        if text != source && !out.iter().any(|(_, t)| *t == text) && out.len() < LIMIT {
            out.push((cs(FAMILY), text));
        }
    };
    // Every loop's nearest invariant at once first (the case this was written for needed two loops), then each loop
    // alone, then each loop with all its movable assignments, then the plain comma spelling.
    let nearest: Vec<(usize, (usize, usize), Vec<&Moved>)> =
        sites.iter().enumerate().map(|(k, s)| (k, s.test, vec![&s.moved[0]])).collect();
    if nearest.len() > 1 {
        push(apply(source, open, &nearest, true, &tmp), &mut out);
    }
    for one in &nearest {
        push(apply(source, open, std::slice::from_ref(one), true, &tmp), &mut out);
    }
    for (k, s) in sites.iter().enumerate() {
        if s.moved.len() > 1 {
            push(apply(source, open, &[(k, s.test, s.moved.iter().collect())], true, &tmp), &mut out);
        }
    }
    for one in &nearest {
        push(apply(source, open, std::slice::from_ref(one), false, &tmp), &mut out);
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "for_test_invariant_comma.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "void f(s32 n, s32 *tbl, s32 w, u8 *keys, Track *track)\n{\n    s32 i;\n    s32 base;\n    s32 base2;\n    if (w != 0) {\n        keys = track->rotKeys;\n        i = 0;\n        base = w & ~1;\n        for (; i < n; i++) {\n            if (tbl[i] != 0 && !(tbl[i] & 1)) {\n                keys += track->stride;\n            }\n        }\n        g(base, keys);\n    }\n    if (w != 1) {\n        base2 = w & ~1;\n        for (i = 0; i < n; i++) {\n            if (tbl[i] != 0) {\n                keys += 2;\n            }\n        }\n        g(base2, keys);\n    }\n}\n";

    fn texts(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn moves_both_loops_invariants_after_the_compare() {
        let out = texts(SRC);
        let first = &out[0];
        assert!(first.contains("\n    s32 loop_test;"), "{first}");
        assert!(first.contains("for (; loop_test = i < n, base = w & ~1, loop_test; i++)"), "{first}");
        assert!(first.contains("for (i = 0; loop_test = i < n, base2 = w & ~1, loop_test; i++)"), "{first}");
        assert!(!first.contains("        base = w & ~1;\n"), "{first}");
        assert!(first.contains("        i = 0;\n"), "{first}");
        // One loop at a time, and the plain spelling, are offered too.
        assert!(out.iter().any(|t| t.contains("base = w & ~1;\n") && t.contains("base2 = w & ~1, loop_test")));
        assert!(out.iter().any(|t| t.contains("for (; base = w & ~1, i < n; i++)") && !t.contains("loop_test")));
    }

    #[test]
    fn leaves_invariants_the_loop_reads_or_that_read_memory() {
        let src = SRC.replace("keys += track->stride;", "keys += base;").replace("base2 = w & ~1;", "base2 = *tbl;");
        let out = texts(&src);
        assert!(out.iter().all(|t| !t.contains("base = w & ~1,") && !t.contains("base2 = *tbl,")), "{out:?}");
    }

    #[test]
    fn leaves_values_the_loop_changes() {
        let src = SRC.replace("base = w & ~1;", "base = i + 1;").replace("base2 = w & ~1;", "base2 = n;").replace("keys += 2;", "keys += 2; n--;");
        assert!(texts(&src).is_empty(), "{:?}", texts(&src));
    }

    #[test]
    fn picks_a_fresh_temporary() {
        let src = SRC.replace("s32 base2;", "s32 base2;\n    s32 loop_test;");
        let out = texts(&src);
        assert!(out[0].contains("s32 loop_test1;") && out[0].contains("loop_test1 = i < n"), "{}", out[0]);
    }
}
