//! pool_read_local_sink: a local set once from a raw literal-pool word (`k = *((f32 *) 0x217D7C);`) above calls that
//! don't read it, moved down to just above the statement that first reads it; and when that statement is a call whose
//! later argument makes a call itself, written into the argument (`f(.., k = *((f32 *) 0x217D80), (f32) (g() % 50));`).
//!
//! Why (SN64 GCC 2.8.1 `-O2 -mfp64`, a 620-instruction N64 particle spawner in an overlay linked without its KSEG0 bit,
//! 790 -> 550): the game wrote float literals; the compiler loads a pool word where the literal is first used and cse
//! keeps the register across later calls (a pool `MEM` is unchanging). While the app cannot link the overlay's literals,
//! the absolute read is the stand-in, but a read cannot cross a call (memory may change), so the read must sit where the
//! literal's first use was: after the first call of the run (`lui; lwc1 $f22` after `jal`), or, for a call's argument,
//! after the arguments that make calls of their own, which GCC 2.8 computes first (`precompute_arguments`). The raw pool
//! words never change, so moving the read across the calls keeps the program's meaning.
//!
//! Offered for each `local = *((T *) 0xADDR);` statement (a plain local, assigned exactly once): the move to just
//! above the first statement of its block that mentions the local (when at least one statement is passed), and, when
//! that statement is `f(..., local, ...)` with a call in a later argument, the assignment written as that argument.
use super::arm_block_support::{line_start, statements};
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::re;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "pool_read_local_sink",
    families: &["pool_read_local_sink"],
    needs: &["source", "name"],
    order: 100,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;
const FAMILY: &str = "pool_read_local_sink";
const LIMIT: usize = 12;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// The `{` and `}` of the innermost block around `at` (the function body at most).
fn enclosing(clean: &[char], at: usize, lo: usize, hi: usize) -> Option<(usize, usize)> {
    let mut depth = 0i64;
    let mut open = None;
    for p in (lo..at).rev() {
        match clean[p] {
            '}' => depth += 1,
            '{' if depth == 0 => {
                open = Some(p);
                break;
            }
            '{' => depth -= 1,
            _ => {}
        }
    }
    let open = open?;
    let mut depth = 0i64;
    for p in open + 1..hi {
        match clean[p] {
            '{' => depth += 1,
            '}' if depth == 0 => return Some((open, p)),
            '}' => depth -= 1,
            _ => {}
        }
    }
    None
}

/// The top-level argument spans of the call whose `(` is at `open` (offsets into `t`), and its `)`.
fn arguments(t: &[char], open: usize) -> Option<(Vec<(usize, usize)>, usize)> {
    let (mut depth, mut start, mut spans) = (0i64, open + 1, vec![]);
    for p in open + 1..t.len() {
        match t[p] {
            '(' | '[' | '{' => depth += 1,
            ')' if depth == 0 => {
                spans.push((start, p));
                return Some((spans, p));
            }
            ')' | ']' | '}' => depth -= 1,
            ',' if depth == 0 => {
                spans.push((start, p));
                start = p + 1;
            }
            _ => {}
        }
    }
    None
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let (lo, hi) = (part.opening, part.end.saturating_sub(1));
    let body = &clean[lo..hi];
    let read = re(&format!(r"({IDENT})\s*=\s*(\*\s*\(\s*\(?\s*(?:f32|float|f64|double|s32|u32|int)\s*\*\s*\)\s*\(?\s*0[xX][0-9A-Fa-f]+\s*\)?\s*\)?)\s*;"));
    let call = re(&format!(r"{IDENT}\s*\("));
    let mut out: Vec<(String, Text)> = vec![];
    for m in read.find_all(body) {
        let (s, e) = (lo + m[0].unwrap(), lo + m[1].unwrap());
        if s > lo && (clean[s - 1].is_alphanumeric() || clean[s - 1] == '_' || clean[s - 1] == '.' || clean[s - 1] == '>') {
            continue;
        }
        let local = st(&clean[lo + m[2].unwrap()..lo + m[3].unwrap()]);
        let value = st(&source[lo + m[4].unwrap()..lo + m[5].unwrap()]);
        let word = re(&format!(r"(?<![\w.>]){local}\b"));
        // a plain local, declared in the function, assigned only here, never through its address
        let declared = re(&format!(r"(?:f32|float|f64|double|s32|u32|int)\s+{local}\s*;")).search(body, 0).is_some();
        let sets = re(&format!(r"(?<![\w.>]){local}\s*(?:[-+*/|&^]|<<|>>)?=(?!=)")).find_all(body).len();
        if !declared || sets != 1 || re(&format!(r"(?&)\s*{local}\b")).search(body, 0).is_some() {
            continue;
        }
        let Some((open, close)) = enclosing(clean, s, lo, hi + 1) else { continue };
        let Some(spans) = statements(clean, open as isize + 1, close as isize) else { continue };
        let Some(k) = spans.iter().position(|&(a, b)| a <= s && e <= b) else { continue };
        if spans[k] != (s, e) {
            continue;
        }
        let Some(j) = (k + 1..spans.len()).find(|&j| word.search(&clean[spans[j].0..spans[j].1], 0).is_some()) else { continue };
        let line_a = line_start(clean, s as isize).unwrap_or(s);
        let line_b = clean[e..].iter().position(|&c| c == '\n').map_or(e, |p| e + p + 1);
        let alone = clean[line_a..s].iter().all(|c| c.is_whitespace()) && clean[e..line_b].iter().all(|c| c.is_whitespace());
        let (cut_a, cut_b) = if alone { (line_a, line_b) } else { (s, e) };
        let stmt = st(&source[s..e]);
        let (ta, tb) = spans[j];
        if j > k + 1 {
            let at = line_start(clean, ta as isize).unwrap_or(ta);
            let indent = st(&source[at..ta]);
            let insert = if indent.chars().all(char::is_whitespace) { (at, at, cs(&format!("{indent}{stmt}\n"))) } else { (ta, ta, cs(&format!("{stmt} "))) };
            let child = edit(source, &[(cut_a, cut_b, vec![]), insert]);
            if child != source && !out.iter().any(|(_, t)| *t == child) {
                out.push((FAMILY.to_string(), child));
            }
        }
        // into the call's argument, when a later argument is computed first because it makes a call
        if let Some(c) = call.match_at(clean, ta) {
            let paren = c[1].unwrap() - 1;
            if let Some((args, end)) = arguments(clean, paren) {
                let tail = st(&clean[end + 1..tb]);
                let exact: Vec<usize> = (0..args.len()).filter(|&i| st(&clean[args[i].0..args[i].1]).trim() == local).collect();
                if tail.trim() == ";" && exact.len() == 1 {
                    let i = exact[0];
                    let later_call = args[i + 1..].iter().any(|&(a, b)| call.search(&clean[a..b], 0).is_some());
                    let mentions = word.find_all(&clean[ta..tb]).len();
                    if later_call && mentions == 1 {
                        let (a, b) = args[i];
                        let lead = st(&source[a..b]);
                        let pad = &lead[..lead.len() - lead.trim_start().len()];
                        let child = edit(source, &[(cut_a, cut_b, vec![]), (a, b, cs(&format!("{pad}{local} = {value}")))]);
                        if child != source && !out.iter().any(|(_, t)| *t == child) {
                            out.push((FAMILY.to_string(), child));
                        }
                    }
                }
            }
        }
        if out.len() >= LIMIT {
            break;
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "pool_read_local_sink.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kids(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("func")).into_iter().map(|(_, t)| st(&t)).collect()
    }

    #[test]
    fn the_read_moves_to_its_first_use() {
        let src = "void func(f32 *v) {\n  f32 a;\n  f32 k;\n  a = *((f32 *) 0x217D74);\n  k = *((f32 *) 0x217D7C);\n  v[0] = g(a);\n  v[1] = h(a) + k;\n  v[2] = h(a) + k;\n}\n";
        let got = kids(src);
        // `a` passes the read of `k`; `k` passes the first call
        assert_eq!(got.len(), 2);
        assert!(got.iter().any(|t| t.contains("  v[0] = g(a);\n  k = *((f32 *) 0x217D7C);\n  v[1] = h(a) + k;")), "{got:?}");
    }

    #[test]
    fn the_read_goes_into_the_argument_computed_after_a_call() {
        let src = "void func(f32 *v) {\n  f32 k;\n  v[0] = g(1.0f);\n  k = *((f32 *) 0x217D80);\n  f(0xF, v, k, (f32) ((r() % 50) + 100));\n  f(0xE, v, k, (f32) ((r() % 50) + 100));\n}\n";
        let got = kids(src);
        assert_eq!(got.len(), 1);
        assert!(got[0].contains("  v[0] = g(1.0f);\n  f(0xF, v, k = *((f32 *) 0x217D80), (f32) ((r() % 50) + 100));\n  f(0xE, v, k,"), "{}", got[0]);
    }

    #[test]
    fn left_alone() {
        // assigned twice
        assert!(kids("void func(f32 *v) {\n  f32 k;\n  k = *((f32 *) 0x217D7C);\n  g(v);\n  k += 1.0f;\n  v[1] = k;\n}\n").is_empty());
        // a symbol, not a raw pool address
        assert!(kids("void func(f32 *v) {\n  f32 k;\n  k = *((f32 *) &D_80001234);\n  g(v);\n  v[1] = k;\n}\n").is_empty());
        // read by the very next statement and no later argument makes a call
        assert!(kids("void func(f32 *v) {\n  f32 k;\n  k = *((f32 *) 0x217D7C);\n  f(v, k);\n}\n").is_empty());
    }
}
