//! Rust-only repair: rewrite a span subtraction `x - y` through a live shifted bound local
//! `a = x - 1` (as `a - y + 1`) or `a = x + 1` (as `a - y - 1`).
//!
//! Under KMC GCC 2.7.2 (`-O2 -g`), when `a` remains live after the span expression (for example,
//! an inclusive end row `last = h - 1;` later passed to `gDPLoadTile` / `gDPSetTileSize`), writing
//! `rows = (last - t + 1) * 4;` instead of `rows = (h - t) * 4;` causes `combine.c:2306` to fold
//! `i1: last = h - 1; i2: P = last - t; i3: rows = P + 1` back into the exact same `h - t`
//! instructions (`newi2pat != 0`) without clearing `reg_n_refs[P]`. `alter_reg` then assigns an
//! 8-byte stack slot to the dead pseudo `P`, shifting subsequent reload spills by `+8` bytes and
//! matching `func_80032364` in Rugrats in Paris (`25 -> 0`, 740 insns).
//!
//! Families:
//! * `inclusive_bound_span_slot`:
//!   Rewrites `x - y` to `a - y + 1` (when `a = x - 1`) or `a - y - 1` (when `a = x + 1`) when
//!   neither `a` nor `x` is modified in between and `a` is still referenced afterwards.
use super::aero_text::is_ident;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, Edit};
use super::{cs, RustRepairMeta};
use std::collections::BTreeSet;

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "inclusive_bound_span_slot",
    families: &["inclusive_bound_span_slot"],
    needs: &["source", "name"],
    order: 97,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "inclusive_bound_span_slot";
const LIMIT: usize = 8;

const KEYWORDS: &[&str] = &[
    "if", "while", "for", "switch", "return", "sizeof", "do", "else", "goto", "break", "continue", "case", "default",
    "void", "const", "volatile", "static", "extern", "register", "struct", "union", "enum", "typedef",
];

fn is_word_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn word_positions(clean: &[char], lo: usize, hi: usize, word: &str) -> Vec<usize> {
    let w: Vec<char> = word.chars().collect();
    let mut out = vec![];
    let mut i = lo;
    while i + w.len() <= hi {
        if clean[i..i + w.len()] == w[..]
            && (i == 0 || !is_word_char(clean[i - 1]))
            && (i + w.len() >= clean.len() || !is_word_char(clean[i + w.len()]))
        {
            let mut b = i;
            while b > 0 && clean[b - 1].is_whitespace() {
                b -= 1;
            }
            let member = b > 0 && (clean[b - 1] == '.' || (b > 1 && clean[b - 1] == '>' && clean[b - 2] == '-'));
            if !member {
                out.push(i);
            }
            i += w.len();
        } else {
            i += 1;
        }
    }
    out
}

/// True if `var` is assigned, incremented/decremented, or has its address taken in `clean[lo..hi]`.
fn is_modified(clean: &[char], lo: usize, hi: usize, var: &str) -> bool {
    let len = var.len();
    for pos in word_positions(clean, lo, hi, var) {
        // Check prefix ++ / -- / &
        let mut b = pos;
        while b > lo && clean[b - 1].is_whitespace() {
            b -= 1;
        }
        if b > lo && clean[b - 1] == '&' && !(b >= lo + 2 && clean[b - 2] == '&') {
            return true;
        }
        if b >= lo + 2 && ((clean[b - 1] == '+' && clean[b - 2] == '+') || (clean[b - 1] == '-' && clean[b - 2] == '-')) {
            return true;
        }
        // Check suffix ++ / -- / = / op=
        let mut f = pos + len;
        while f < hi && clean[f].is_whitespace() {
            f += 1;
        }
        if f + 1 < hi && ((clean[f] == '+' && clean[f + 1] == '+') || (clean[f] == '-' && clean[f + 1] == '-')) {
            return true;
        }
        if f < hi && clean[f] == '=' && !(f + 1 < hi && clean[f + 1] == '=') {
            return true;
        }
        if f + 1 < hi
            && clean[f + 1] == '='
            && matches!(clean[f], '+' | '-' | '*' | '/' | '%' | '&' | '|' | '^')
        {
            return true;
        }
        if f + 2 < hi
            && clean[f + 2] == '='
            && ((clean[f] == '<' && clean[f + 1] == '<') || (clean[f] == '>' && clean[f + 1] == '>'))
        {
            return true;
        }
    }
    false
}

/// Return the enclosing `{ ... }` block's closing brace index for `pos`, or `body_end`.
fn enclosing_block_end(clean: &[char], body_start: usize, body_end: usize, pos: usize) -> usize {
    let mut stack: Vec<usize> = vec![body_start];
    let mut i = body_start + 1;
    while i < body_end {
        match clean[i] {
            '{' => stack.push(i),
            '}' => {
                if let Some(&open) = stack.last() {
                    if open <= pos && pos < i {
                        return i;
                    }
                }
                stack.pop();
            }
            _ => {}
        }
        i += 1;
    }
    body_end
}

fn prev_non_ws(clean: &[char], lo: usize, pos: usize) -> Option<char> {
    let mut i = pos;
    while i > lo {
        i -= 1;
        if !clean[i].is_whitespace() {
            return Some(clean[i]);
        }
    }
    None
}

fn next_non_ws(clean: &[char], pos: usize, hi: usize) -> Option<char> {
    let mut i = pos;
    while i < hi {
        if !clean[i].is_whitespace() {
            return Some(clean[i]);
        }
        i += 1;
    }
    None
}

/// Check that replacing `x - y` with `a - y + 1` (or `a - y - 1`) preserves operator precedence.
fn precedence_safe(clean: &[char], lo: usize, hi: usize, start: usize, end: usize) -> bool {
    let prev = prev_non_ws(clean, lo, start);
    let ok_prev = match prev {
        None => true,
        Some('(' | '=' | ',' | '?' | ':' | '+' | ';' | '{') => true,
        _ => false,
    };
    if !ok_prev {
        return false;
    }
    // Reject `==`, `!=`, `<=`, `>=` when prev is `=` — actually `==` has `=` before `=` so `a == x - y` is safe,
    // because `==` binds looser than `+`/`-`! All of `=`, `(`, `,`, `?`, `:`, `+`, `;`, `{` bind looser or equal.
    let next = next_non_ws(clean, end, hi);
    match next {
        None => true,
        Some(')' | ';' | ',' | '?' | ':' | '+' | '-' | ']' | '=' | '!' | '<' | '>' | '&' | '|') => true,
        _ => false,
    }
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let body_start = part.opening;
    let body_end = part.end;

    // Match `a = x - 1;` or `a = x + 1;` (simple identifier assignment statement).
    let assign_pat = re(&format!(r"(?<![A-Za-z0-9_.\->])({IDENT})\s*=\s*({IDENT})\s*([+-])\s*1\s*;"));
    let sub_pat = re(&format!(r"(?<![A-Za-z0-9_.\->])({IDENT})\s*-\s*({IDENT})(?![A-Za-z0-9_])"));

    let mut out: Vec<(Text, Text)> = vec![];
    let mut seen: BTreeSet<Text> = BTreeSet::new();

    for m in finditer(&assign_pat, clean, body_start + 1, body_end) {
        let Some(m_start) = m[0] else { continue };
        let Some(m_end) = m[1] else { continue };
        let a: String = group(clean, &m, 1).iter().collect();
        let x: String = group(clean, &m, 2).iter().collect();
        let sign: String = group(clean, &m, 3).iter().collect();

        if a == x || !is_ident(&a) || !is_ident(&x) {
            continue;
        }
        if KEYWORDS.contains(&a.as_str()) || KEYWORDS.contains(&x.as_str()) {
            continue;
        }
        // Make sure `a = ...` isn't `==` or a struct member `.a =` / `->a =` or `!=`
        if let Some(p) = prev_non_ws(clean, body_start, m_start) {
            if !matches!(p, ';' | '{' | '}' | ':' | ')') {
                continue;
            }
        }

        let block_end = enclosing_block_end(clean, body_start, body_end, m_start);
        let search_lo = m_end;
        let search_hi = block_end.min(body_end);
        if search_lo >= search_hi {
            continue;
        }

        for sm in finditer(&sub_pat, clean, search_lo, search_hi) {
            let Some(s_start) = sm[0] else { continue };
            let Some(s_end) = sm[1] else { continue };
            let lhs: String = group(clean, &sm, 1).iter().collect();
            let rhs: String = group(clean, &sm, 2).iter().collect();

            if lhs != x || rhs == a || rhs == x || !is_ident(&rhs) || KEYWORDS.contains(&rhs.as_str()) {
                continue;
            }
            // Reject member access on rhs (`y.field` or `y->field`) or call (`y(...)`)
            if let Some(n) = next_non_ws(clean, s_end, search_hi) {
                if n == '(' || n == '.' || n == '[' {
                    continue;
                }
                if n == '-' && s_end + 1 < search_hi && clean[s_end..search_hi].iter().collect::<String>().trim_start().starts_with("->") {
                    continue;
                }
            }
            if !precedence_safe(clean, search_lo, search_hi, s_start, s_end) {
                continue;
            }
            // Neither `a` nor `x` may be modified between `a = x +- 1;` and `x - y`.
            if is_modified(clean, search_lo, s_start, &a) || is_modified(clean, search_lo, s_start, &x) {
                continue;
            }
            // `a` must stay live after the rewritten expression so GCC's combine keeps `newi2pat != 0`.
            if word_positions(clean, s_end, body_end, &a).is_empty() {
                continue;
            }

            let inv_op = if sign == "-" { "+" } else { "-" };
            let repl = format!("{a} - {rhs} {inv_op} 1");
            let edits: Vec<Edit> = vec![(s_start, s_end, cs(&repl))];
            let cand = edit(source, &edits);
            if cand != source && seen.insert(cand.clone()) {
                out.push((cs(FAMILY), cand));
                if out.len() >= LIMIT {
                    return out;
                }
            }
        }
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "inclusive_bound_span_slot.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str, fname: &str) -> Vec<String> {
        variants(&cs(src), &cs(fname)).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    // func_80032364 shape (gcc-2.7.2-kmc -O2 -g, 25 -> 0)
    const FUNC_80032364: &str = "\
void func_80032364(s32 h, s32 t) {
    s32 last;
    s32 rows;
    last = h - 1;
    rows = (h - t) * 4;
    use_tile(rows, t, last);
}
";

    #[test]
    fn rewrites_inclusive_bound_span_when_bound_stays_live() {
        let out = run(FUNC_80032364, "func_80032364");
        assert_eq!(out.len(), 1, "{out:?}");
        assert_eq!(
            out[0],
            "\
void func_80032364(s32 h, s32 t) {
    s32 last;
    s32 rows;
    last = h - 1;
    rows = (last - t + 1) * 4;
    use_tile(rows, t, last);
}
"
        );
    }

    #[test]
    fn rewrites_plus_one_bound_with_minus_one() {
        let src = "\
s32 f(s32 h, s32 t) {
    s32 next;
    s32 span;
    next = h + 1;
    span = h - t;
    return span + next;
}
";
        let out = run(src, "f");
        assert_eq!(out.len(), 1, "{out:?}");
        assert!(out[0].contains("span = next - t - 1;"), "{}", out[0]);
    }

    #[test]
    fn skips_when_bound_is_dead_after_span() {
        let src = "\
s32 f(s32 h, s32 t) {
    s32 last;
    s32 rows;
    last = h - 1;
    rows = (h - t) * 4;
    return rows;
}
";
        assert!(run(src, "f").is_empty());
    }

    #[test]
    fn skips_when_source_or_bound_reassigned_in_between() {
        let src = "\
s32 f(s32 h, s32 t) {
    s32 last;
    s32 rows;
    last = h - 1;
    h += 2;
    rows = (h - t) * 4;
    return rows + last;
}
";
        assert!(run(src, "f").is_empty());
    }

    #[test]
    fn skips_when_precedence_would_change() {
        let src = "\
s32 f(s32 h, s32 t, s32 k) {
    s32 last;
    s32 rows;
    last = h - 1;
    rows = k * h - t;
    return rows + last;
}
";
        assert!(run(src, "f").is_empty());
    }
}
