//! Rust-only repair: a load that an `if` tests and its call then passes again, read once into a function-scope local
//! that is free at that point.
//!
//! ```text
//! s32 y;                                          s32 y;
//! ...                                             ...
//! if (tbl[row][0].id != 0) {                      y = tbl[row][0].id;
//!     f(x + d, 0x14, tbl[row][0].id, n);   ->     if (y != 0) {
//! }                                                   f(x + d, 0x14, y, n);
//! ...                                             }
//! y = p[1] + 0x34;                                ...
//! ```
//!
//! The case (SN GCC 2.7.2, `-O2`, a 1,016-instruction N64 menu-drawing function, 557 -> 347): the first of three title
//! groups. Written twice, CSE folds the two loads into one pseudo anyway, but a pseudo born in the test; read into the
//! function's `y` (an earlier and a later block's coordinate), the value is one more set of a long-lived local, which
//! moved the allocation of the whole group (and the scheduling of the stack reload beside it) to the target's. A fresh
//! block-local holder scored 712 and two other free locals 712 and 832: which local it is matters, so every free one is
//! offered.
//!
//! Offered for `if (E != 0) {` or `if (E) {` at statement start, `E` a side-effect-free load (an index, a member or a
//! dereference; no call, assignment, `++` or `--`), whose block (no `else`) starts with a call statement that passes `E`
//! again and calls nothing in its arguments. A holder is a function-scope `s32`/`int` local not mentioned in `E` whose
//! value is dead after the `if` (`update_chain_block_local::dead_after`). One variant per holder, in declaration order.

use super::integer_repair_support::{edit, view};
use super::pattern_repairs::Edit;
use super::update_chain_block_local::{dead_after, depths, enclosing, is_ident, matching, mentions, s, statement_start};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "guard_load_free_local",
    families: &["guard_load_free_local"],
    needs: &["source", "name"],
    order: 64,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "guard_load_free_local";
const LIMIT: usize = 4;

type Text = Vec<char>;

fn norm(t: &str) -> String {
    let mut out = String::new();
    for c in t.chars().filter(|c| !c.is_whitespace()) {
        out.push(c);
    }
    out
}

/// Whether `c` assigns (`=` that is not a comparison) or steps (`++`, `--`) anything.
fn assigns(c: &[char]) -> bool {
    let e: String = c.iter().collect();
    if e.contains("++") || e.contains("--") {
        return true;
    }
    (0..c.len()).any(|k| {
        let prev = if k > 0 { c[k - 1] } else { ' ' };
        let next = c.get(k + 1).copied().unwrap_or(' ');
        c[k] == '=' && !matches!(prev, '=' | '!' | '<' | '>') && next != '='
    })
}

/// Whether `e` is a side-effect-free load: it indexes, selects a member or dereferences, and calls and assigns nothing.
fn pure_load(e: &str) -> bool {
    let c: Vec<char> = e.chars().collect();
    if !(e.contains('[') || e.contains('.') || e.contains("->") || e.trim_start().starts_with('*')) {
        return false;
    }
    !assigns(&c) && !(0..c.len()).any(|k| c[k] == '(' && has_call_before(&c, k))
}

/// Whether the `(` at `k` follows an identifier (a call), other than `sizeof`.
fn has_call_before(c: &[char], k: usize) -> bool {
    let mut j = k;
    while j > 0 && c[j - 1].is_whitespace() {
        j -= 1;
    }
    let end = j;
    while j > 0 && is_ident(c[j - 1]) {
        j -= 1;
    }
    if j == end {
        return false;
    }
    let word: String = c[j..end].iter().collect();
    !["sizeof", "if", "while", "for", "switch", "return"].contains(&word.as_str())
}

/// The function-scope `s32`/`int` locals declared one to a line: (name).
fn scope_ints(clean: &[char], lo: usize, hi: usize, top: i32, brace: &[i32]) -> Vec<String> {
    let text = s(&clean[lo..hi]);
    let mut out = vec![];
    let mut off = 0;
    for line in text.split('\n') {
        let at = lo + text[..off].chars().count();
        off += line.len() + 1;
        if brace[at] != top {
            continue;
        }
        let t = line.trim();
        for ty in ["s32 ", "int ", "signed int "] {
            if let Some(rest) = t.strip_prefix(ty) {
                if let Some(v) = rest.strip_suffix(';') {
                    let v = v.trim();
                    if !v.is_empty() && v.chars().all(is_ident) {
                        out.push(v.to_string());
                    }
                }
            }
        }
    }
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let (lo, hi) = (part.opening + 1, part.end.saturating_sub(1));
    let d = depths(clean);
    let holders = scope_ints(clean, lo, hi, d.brace[lo], &d.brace);
    let mut out: Vec<Text> = vec![];
    for at in mentions(clean, &cs("if"), lo, hi) {
        if out.len() >= LIMIT * 3 {
            break;
        }
        if !statement_start(clean, &d, at) {
            continue;
        }
        let mut k = at + 2;
        while k < hi && clean[k].is_whitespace() {
            k += 1;
        }
        if k >= hi || clean[k] != '(' {
            continue;
        }
        let Some(cclose) = matching(clean, k) else { continue };
        let cond = s(&clean[k + 1..cclose]);
        let (expr, zero) = match cond.trim().strip_suffix("!= 0") {
            Some(e) => (e.trim().to_string(), true),
            None => (cond.trim().to_string(), false),
        };
        if !pure_load(&expr) || expr.contains("&&") || expr.contains("||") || expr.contains('?') {
            continue;
        }
        let mut b = cclose + 1;
        while b < hi && clean[b].is_whitespace() {
            b += 1;
        }
        if b >= hi || clean[b] != '{' {
            continue;
        }
        let Some(bclose) = matching(clean, b) else { continue };
        let after: String = s(&clean[bclose + 1..hi]).trim_start().to_string();
        if after.starts_with("else") && !after[4..].starts_with(is_ident) {
            continue;
        }
        // the block's first statement: a call whose arguments pass `E` and call nothing
        let first_semi = match (b + 1..bclose).find(|&j| clean[j] == ';' && d.paren[j] == d.paren[b]) {
            Some(j) => j,
            None => continue,
        };
        let stmt = s(&clean[b + 1..first_semi]);
        let st = stmt.trim();
        let Some(open) = st.find('(') else { continue };
        let callee = st[..open].trim();
        if callee.is_empty() || !callee.chars().all(is_ident) || !st.ends_with(')') {
            continue;
        }
        let args: Vec<char> = st[open + 1..st.len() - 1].chars().collect();
        if (0..args.len()).any(|j| args[j] == '(' && has_call_before(&args, j)) || assigns(&args) {
            continue;
        }
        let want = norm(&expr);
        // occurrences of E in the statement, by normalised text, at argument boundaries
        let stmt_chars: Vec<char> = clean[b + 1..first_semi].to_vec();
        let mut hits: Vec<(usize, usize)> = vec![];
        let mut j = 0;
        while j < stmt_chars.len() {
            if stmt_chars[j] == ',' || stmt_chars[j] == '(' {
                // the argument starting after j
                let mut a0 = j + 1;
                while a0 < stmt_chars.len() && stmt_chars[a0].is_whitespace() {
                    a0 += 1;
                }
                let mut depth = 0;
                let mut a1 = a0;
                while a1 < stmt_chars.len() {
                    match stmt_chars[a1] {
                        '(' | '[' => depth += 1,
                        ')' | ']' if depth == 0 => break,
                        ')' | ']' => depth -= 1,
                        ',' if depth == 0 => break,
                        _ => {}
                    }
                    a1 += 1;
                }
                let arg: String = stmt_chars[a0..a1].iter().collect();
                if norm(&arg) == want {
                    let trimmed = arg.trim_end().chars().count();
                    hits.push((b + 1 + a0, b + 1 + a0 + trimmed));
                }
            }
            j += 1;
        }
        if hits.is_empty() {
            continue;
        }
        let opens = enclosing(clean, lo - 1, at);
        let line_start = clean[..at].iter().rposition(|&c| c == '\n').map_or(0, |x| x + 1);
        let indent: String = clean[line_start..at].iter().collect();
        if !indent.chars().all(|c| c == ' ' || c == '\t') {
            continue;
        }
        for v in &holders {
            let vc = cs(v);
            if !mentions(&cs(&expr), &vc, 0, expr.chars().count()).is_empty() {
                continue;
            }
            if !dead_after(clean, &d, &vc, bclose + 1, &opens, lo, hi) {
                continue;
            }
            let test = if zero { format!("{v} != 0") } else { v.clone() };
            let mut edits: Vec<Edit> = vec![(at, at, cs(&format!("{v} = {expr};\n{indent}"))), (k + 1, cclose, cs(&test))];
            for &(a, z) in &hits {
                edits.push((a, z, vc.clone()));
            }
            out.push(edit(source, &edits));
        }
    }
    let mut seen: Vec<Text> = vec![];
    out.into_iter()
        .filter(|t| t.as_slice() != source && !seen.contains(t) && {
            seen.push(t.clone());
            true
        })
        .take(LIMIT)
        .map(|t| (cs(FAMILY), t))
        .collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "guard_load_free_local.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "void f(s32 row, s32 x, s16 *p) {\n    s32 y;\n    s32 n;\n    n = g();\n    if (D_tbl[row][0].id != 0) {\n        h(x + 2, 0x14, D_tbl[row][0].id, n);\n    }\n    y = p[1] + 0x34;\n    h(x, y, n, 0);\n}\n";

    #[test]
    fn reads_the_load_once_into_a_free_local() {
        let res = variants(&cs(SRC), &cs("f"));
        assert_eq!(res.len(), 1, "{res:?}");
        let t = s(&res[0].1);
        assert!(t.contains("    y = D_tbl[row][0].id;\n    if (y != 0) {\n        h(x + 2, 0x14, y, n);\n    }"), "{t}");
    }

    #[test]
    fn leaves_a_local_whose_value_is_still_needed() {
        // `n` is read after the if; `y` read before its write
        let src = SRC.replace("    y = p[1] + 0x34;\n    h(x, y, n, 0);\n", "    h(x, y, n, 0);\n");
        assert!(variants(&cs(&src), &cs("f")).is_empty());
        // inside a loop, a read at the loop's top before any write sees the value from the back edge
        let looped = "void f(s32 row, s32 x) {\n    s32 y;\n    while (g()) {\n        h(y, 0, 0, 0);\n        if (D_tbl[row].id != 0) {\n            h(x, 0x14, D_tbl[row].id, 0);\n        }\n        y = 1;\n    }\n}\n";
        assert!(variants(&cs(looped), &cs("f")).is_empty());
        let fine = looped.replace("        h(y, 0, 0, 0);\n", "        y = 2;\n        h(y, 0, 0, 0);\n");
        assert_eq!(variants(&cs(&fine), &cs("f")).len(), 1);
    }

    #[test]
    fn leaves_a_load_through_a_call_or_an_argument_that_calls() {
        let call = SRC.replace("D_tbl[row][0].id", "q(row)->id");
        assert!(variants(&cs(&call), &cs("f")).is_empty());
        let arg = SRC.replace("h(x + 2, 0x14,", "h(k(x), 0x14,");
        assert!(variants(&cs(&arg), &cs("f")).is_empty());
    }
}
