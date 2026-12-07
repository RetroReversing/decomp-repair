//! A backward-`goto` loop wrapped in a one-shot `do { first; label: ... if (c) goto label; } while (0);` whose
//! first statement is not the label: GCC 2.7.2's flow.c weights every use inside it by loop depth (as for a real
//! nested loop), while loop.c's `scan_loop` skips the one-shot loop as "phony" (its first insn after
//! `NOTE_INSN_LOOP_BEG` is not a label) and so hoists nothing out of it. A plain goto loop gets no weight; a real
//! `do`/`for`/`while` gets the weight but loop.c hoists the row's invariants (and an inner loop's hoisted array bases)
//! out to the function head. An N64 track-tile drawer (SN GCC 2.7.2 `-O1`, 256 instructions) needed exactly this:
//! 1803 -> 190, then 0 (docs/learnings/finding/phony-one-shot-loop-weights-without-hoisting.md).
//!
//! Children: for each backward goto loop at one brace depth, the wrapper opened before the one, two or three plain
//! statements just above its label (each a different allocation weight for the values they set) and closed after
//! the statement holding the backward `goto`.

use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "phony_loop_weight",
    families: &["phony_loop_weight"],
    needs: &["source", "name"],
    order: 158,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "phony_loop_weight";
const LIMIT: usize = 6;
const MAX_LEAD: usize = 3;
const TYPE_WORDS: &[&str] = &[
    "s8", "u8", "s16", "u16", "s32", "u32", "s64", "u64", "f32", "f64", "int", "char", "short", "long", "float",
    "double", "void", "unsigned", "signed", "struct", "union", "enum", "const", "static", "register", "volatile",
    "extern", "typedef",
];
const KEYWORDS: &[&str] = &["case", "default", "else", "do", "while", "for", "if", "switch", "return", "goto"];

fn is_ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// Comments and string/char literals blanked to spaces, so scans see only code (same length as `s`).
fn blank(s: &[char]) -> Vec<char> {
    let mut out = s.to_vec();
    let mut i = 0;
    while i < s.len() {
        if s[i] == '/' && i + 1 < s.len() && s[i + 1] == '/' {
            while i < s.len() && s[i] != '\n' {
                out[i] = ' ';
                i += 1;
            }
        } else if s[i] == '/' && i + 1 < s.len() && s[i + 1] == '*' {
            let start = i;
            i += 2;
            while i + 1 < s.len() && !(s[i] == '*' && s[i + 1] == '/') {
                i += 1;
            }
            let stop = (i + 2).min(s.len());
            for c in out.iter_mut().take(stop).skip(start) {
                if *c != '\n' {
                    *c = ' ';
                }
            }
            i = stop;
        } else if s[i] == '"' || s[i] == '\'' {
            let q = s[i];
            i += 1;
            while i < s.len() && s[i] != q {
                if s[i] == '\\' {
                    out[i] = ' ';
                    i += 1;
                }
                if i < s.len() {
                    out[i] = ' ';
                }
                i += 1;
            }
            i += 1;
        } else {
            i += 1;
        }
    }
    out
}

fn word_at(c: &[char], i: usize) -> String {
    let mut j = i;
    while j < c.len() && is_ident(c[j]) {
        j += 1;
    }
    c[i..j].iter().collect()
}

fn match_close(c: &[char], open: usize) -> Option<usize> {
    let (o, cl) = (c[open], match c[open] { '{' => '}', '(' => ')', _ => ']' });
    let mut depth = 0i32;
    for (i, &ch) in c.iter().enumerate().skip(open) {
        if ch == o {
            depth += 1;
        } else if ch == cl {
            depth -= 1;
            if depth == 0 {
                return Some(i);
            }
        }
    }
    None
}

fn match_open(c: &[char], close: usize) -> Option<usize> {
    let (cl, o) = (c[close], match c[close] { '}' => '{', ')' => '(', _ => '[' });
    let mut depth = 0i32;
    let mut i = close as isize;
    while i >= 0 {
        let ch = c[i as usize];
        if ch == cl {
            depth += 1;
        } else if ch == o {
            depth -= 1;
            if depth == 0 {
                return Some(i as usize);
            }
        }
        i -= 1;
    }
    None
}

/// The body braces of function `name`: (open, close).
fn function_body(c: &[char], name: &str) -> Option<(usize, usize)> {
    let n: Vec<char> = name.chars().collect();
    let mut i = 0;
    while i + n.len() <= c.len() {
        if c[i..i + n.len()] == n[..]
            && (i == 0 || !is_ident(c[i - 1]))
            && (i + n.len() == c.len() || !is_ident(c[i + n.len()]))
        {
            let mut j = i + n.len();
            while j < c.len() && c[j].is_whitespace() {
                j += 1;
            }
            if j < c.len() && c[j] == '(' {
                if let Some(close) = match_close(c, j) {
                    let mut k = close + 1;
                    while k < c.len() && c[k].is_whitespace() {
                        k += 1;
                    }
                    if k < c.len() && c[k] == '{' {
                        return match_close(c, k).map(|e| (k, e));
                    }
                }
            }
        }
        i += 1;
    }
    None
}

/// Brace depth of every position inside `lo..hi` relative to `lo`.
fn depth_at(c: &[char], lo: usize, pos: usize) -> i32 {
    let mut d = 0;
    for &ch in &c[lo..pos] {
        if ch == '{' {
            d += 1;
        } else if ch == '}' {
            d -= 1;
        }
    }
    d
}

/// Start of the plain statement ending just before `end` (which points past its `;` or closing `}`), or None when
/// it is not one this family moves (a declaration, a labelled or `else` statement, an `if`/loop head, a case).
fn statement_start(c: &[char], lo: usize, end: usize) -> Option<usize> {
    let mut e = end;
    while e > lo && c[e - 1].is_whitespace() {
        e -= 1;
    }
    if e <= lo + 1 {
        return None;
    }
    let last = c[e - 1];
    let mut s = if last == ';' {
        let mut k = e - 1;
        let mut paren = 0i32;
        while k > lo {
            let ch = c[k - 1];
            if ch == ')' || ch == ']' {
                paren += 1;
            } else if ch == '(' || ch == '[' {
                paren -= 1;
            } else if paren == 0 && (ch == ';' || ch == '{' || ch == '}' || ch == ':') {
                break;
            }
            k -= 1;
        }
        k
    } else if last == '}' {
        // a bare `{ ... }` block (the only braced statement taken whole)
        let open = match_open(c, e - 1)?;
        let mut k = open;
        while k > lo && c[k - 1].is_whitespace() {
            k -= 1;
        }
        if k <= lo || !(c[k - 1] == ';' || c[k - 1] == '{' || c[k - 1] == '}') {
            return None;
        }
        open
    } else {
        return None;
    };
    while s < e && c[s].is_whitespace() {
        s += 1;
    }
    if s >= e {
        return None;
    }
    if is_ident(c[s]) {
        let w = word_at(c, s);
        if TYPE_WORDS.contains(&w.as_str()) || KEYWORDS.contains(&w.as_str()) {
            return None;
        }
        // `name:` label or `Type *p;`-style declaration of a typedef'd name
        let mut k = s + w.len();
        while k < e && c[k].is_whitespace() {
            k += 1;
        }
        if k < e && c[k] == ':' {
            return None;
        }
        if k < e && (is_ident(c[k]) || (c[k] == '*' && c[s].is_ascii_uppercase())) {
            return None;
        }
    }
    let body: String = c[s..e].iter().collect();
    if body.contains("goto") || body.contains("break") || body.contains("continue") || body.contains("return") {
        return None;
    }
    Some(s)
}

/// Each backward goto loop of the function: (label start, end of the statement holding the last `goto label;`).
fn goto_loops(c: &[char], lo: usize, hi: usize) -> Vec<(usize, usize)> {
    let mut out = vec![];
    let mut i = lo + 1;
    while i < hi {
        if is_ident(c[i]) && !is_ident(c[i - 1]) {
            let w = word_at(c, i);
            let mut k = i + w.len();
            while k < hi && c[k].is_whitespace() {
                k += 1;
            }
            let mut p = i;
            while p > lo && c[p - 1].is_whitespace() {
                p -= 1;
            }
            let at_statement = p > lo && (c[p - 1] == ';' || c[p - 1] == '{' || c[p - 1] == '}');
            if at_statement
                && k + 1 < hi
                && c[k] == ':'
                && c[k + 1] != ':'
                && !KEYWORDS.contains(&w.as_str())
                && !TYPE_WORDS.contains(&w.as_str())
            {
                if let Some(end) = last_goto(c, k + 1, hi, &w) {
                    if depth_at(c, i, end) == 0 {
                        out.push((i, end));
                    }
                }
            }
            i += w.len();
            continue;
        }
        i += 1;
    }
    out
}

/// End of the statement holding the last `goto label;` in `from..hi` (an `if (...) goto label;` or
/// `if (...) { goto label; }`), when it sits at the label's depth.
fn last_goto(c: &[char], from: usize, hi: usize, label: &str) -> Option<usize> {
    let mut found = None;
    let mut i = from;
    while i + 4 < hi {
        if c[i..i + 4] == ['g', 'o', 't', 'o'] && !is_ident(c[i - 1]) && !is_ident(c[i + 4]) {
            let mut k = i + 4;
            while k < hi && c[k].is_whitespace() {
                k += 1;
            }
            if word_at(c, k) == label {
                let mut e = k + label.len();
                while e < hi && c[e].is_whitespace() {
                    e += 1;
                }
                if e < hi && c[e] == ';' {
                    let mut end = e + 1;
                    let mut j = end;
                    while j < hi && c[j].is_whitespace() {
                        j += 1;
                    }
                    if j < hi && c[j] == '}' {
                        if let Some(open) = match_open(c, j) {
                            let mut b = open;
                            while b > 0 && c[b - 1].is_whitespace() {
                                b -= 1;
                            }
                            if b > 0 && c[b - 1] == ')' {
                                end = j + 1;
                            }
                        }
                    }
                    found = Some(end);
                }
            }
        }
        i += 1;
    }
    found
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let c = blank(source);
    let name: String = name.iter().collect();
    let Some((lo, hi)) = function_body(&c, &name) else { return vec![] };
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    for (label, end) in goto_loops(&c, lo, hi) {
        let region: String = c[label..end].iter().collect();
        if region.contains("break") || region.contains("continue") || region.contains("case ") {
            continue;
        }
        let mut start = label;
        for _ in 0..MAX_LEAD {
            let Some(s) = statement_start(&c, lo, start) else { break };
            // already wrapped: `do {` right above
            let mut b = s;
            while b > lo && c[b - 1].is_whitespace() {
                b -= 1;
            }
            let before: String = c[lo..b].iter().collect();
            if before.trim_end().ends_with("do {") || before.trim_end().ends_with("do{") {
                break;
            }
            start = s;
            let mut text = source[..start].to_vec();
            text.extend(cs("do {\n"));
            text.extend_from_slice(&source[start..end]);
            text.extend(cs("\n} while (0);"));
            text.extend_from_slice(&source[end..]);
            if !out.iter().any(|(_, t)| *t == text) {
                out.push((cs(FAMILY), text));
            }
            if out.len() >= LIMIT {
                return out;
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "phony_loop_weight.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BEFORE: &str = "void f(s32 arg0) {\n    s32 row;\n    u32 index;\n    s32 col;\n    half = size / 2;\n    row = 0;\n    { u32 t = arg0 & 0xFF; index = t * 35; }\nouter:\n    col = 0;\n    do {\n        g(index, row, col);\n        col++;\n    } while (col < 11);\n    row++;\n    if (row < 11) goto outer;\n    h();\n}\n";

    fn texts(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn wraps_goto_loop_with_the_statements_above_its_label() {
        let v = texts(BEFORE);
        assert_eq!(v.len(), 3);
        // the child that matched the track-tile drawer: the wrapper opened before the index block
        let one = "    row = 0;\n    do {\n{ u32 t = arg0 & 0xFF; index = t * 35; }\nouter:\n    col = 0;\n    do {\n        g(index, row, col);\n        col++;\n    } while (col < 11);\n    row++;\n    if (row < 11) goto outer;\n} while (0);\n    h();";
        assert!(v[0].contains(one), "{}", v[0]);
        assert!(v[1].contains("    do {\nrow = 0;\n"));
        assert!(v[2].contains("    do {\nhalf = size / 2;\n"));
        for t in &v {
            assert_eq!(t.matches("} while (0);").count(), 1);
        }
    }

    #[test]
    fn braced_goto_and_declarations() {
        let src = "void f(void) {\n    s32 i;\n    i = 0;\nloop:\n    g(i);\n    i++;\n    if (i < 4) { goto loop; }\n}\n";
        let v = texts(src);
        assert_eq!(v.len(), 1);
        assert!(v[0].contains("do {\ni = 0;\nloop:"));
        assert!(v[0].contains("if (i < 4) { goto loop; }\n} while (0);"));
    }

    #[test]
    fn leaves_wrapped_loops_breaks_and_forward_gotos_alone() {
        let wrapped = "void f(void) {\n    s32 i;\n    do {\n    i = 0;\nloop:\n    i++;\n    if (i < 4) goto loop;\n    } while (0);\n}\n";
        assert!(texts(wrapped).is_empty());
        let brk = "void f(void) {\n    s32 i;\n    i = 0;\nloop:\n    if (g()) break;\n    if (i < 4) goto loop;\n}\n";
        assert!(texts(brk).is_empty());
        let forward = "void f(void) {\n    s32 i;\n    i = 0;\n    if (i) goto out;\n    g();\nout:\n    h();\n}\n";
        assert!(texts(forward).is_empty());
    }
}
