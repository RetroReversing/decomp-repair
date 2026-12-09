//! staged_call_args_inline: call results m2c staged in locals just before the call that is their only reader
//! (`r = rand() % 3; n += 1; f2 = g(K) + C; spawn(0xD, r, p, f2, (f32) (rand() % 50 + 100));`), written as that call's
//! arguments (`n += 1; spawn(0xD, rand() % 3, p, g(K) + C, (f32) (rand() % 50 + 100));`).
//!
//! Why (SN64 GCC 2.8.1 `-O2 -mfp64`, a 620-instruction N64 particle spawner, 490 -> 230): GCC 2.8 computes the arguments
//! that make calls first, in order, into temporaries of its own (`precompute_arguments`), so the code is the same, but a
//! user variable is another pseudo: the target keeps the call's result in `$s0` and ties the remainder to it
//! (`move $s0, $v0; ... subu $s0, $s0, $v0`), which only the compiler's own temporary gets; m2c's `r` took `$s0` for the
//! quotient instead. Inlining one of the two locals alone was worse (1245): both go at once, and each alone is offered too.
//!
//! Offered for each call statement `f(...);` whose argument is exactly a local `t` set by one of the statements just
//! before it in the same block (`t = EXPR;`, EXPR making a call), when `t` is mentioned nowhere else and the statements in
//! between make no call and assign nothing EXPR reads; the staged locals must appear in the arguments in the order they
//! were set, so the calls keep their order.
use super::arm_block_support::{line_start, statements};
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{re, re_m};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "staged_call_args_inline",
    families: &["staged_call_args_inline"],
    needs: &["source", "name"],
    order: 100,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;
const FAMILY: &str = "staged_call_args_inline";
const LIMIT: usize = 16;
const BACK: usize = 6;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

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

/// The span to cut for the statement `(a, b)`: its whole line when it stands alone there.
fn cut(clean: &[char], a: usize, b: usize) -> (usize, usize) {
    let la = line_start(clean, a as isize).unwrap_or(a);
    let lb = clean[b..].iter().position(|&c| c == '\n').map_or(b, |p| b + p + 1);
    if clean[la..a].iter().all(|c| c.is_whitespace()) && clean[b..lb].iter().all(|c| c.is_whitespace()) {
        (la, lb)
    } else {
        (a, b)
    }
}

struct Staged {
    stmt: (usize, usize),
    arg: (usize, usize),
    expr: String,
    decl: Option<(usize, usize)>,
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let (lo, hi) = (part.opening, part.end.saturating_sub(1));
    let call = re(&format!(r"({IDENT})\s*\("));
    let set = re(&format!(r"({IDENT})\s*=(?!=)\s*([^;]*);"));
    let mut out: Vec<(String, Text)> = vec![];
    let opens: Vec<usize> = (lo..hi).filter(|&p| clean[p] == '{').collect();
    for open in opens {
        let mut depth = 0i64;
        let Some(close) = (open + 1..=hi).find(|&p| {
            match clean[p] {
                '{' => depth += 1,
                '}' if depth == 0 => return true,
                '}' => depth -= 1,
                _ => {}
            }
            false
        }) else { continue };
        let Some(spans) = statements(clean, open as isize + 1, close as isize) else { continue };
        for (k, &(ta, tb)) in spans.iter().enumerate() {
            let Some(c) = call.match_at(clean, ta) else { continue };
            if ["if", "while", "for", "switch", "return", "sizeof"].contains(&st(&clean[c[2].unwrap()..c[3].unwrap()]).as_str()) {
                continue;
            }
            let Some((args, end)) = arguments(clean, c[1].unwrap() - 1) else { continue };
            if st(&clean[end + 1..tb]).trim() != ";" {
                continue;
            }
            let mut staged: Vec<Staged> = vec![];
            let mut between_sets: Vec<String> = vec![];
            for j in (k.saturating_sub(BACK)..k).rev() {
                let (sa, sb) = spans[j];
                let text = st(&clean[sa..sb]);
                let found = set.match_at(clean, sa).filter(|m| m[1].unwrap() == sb);
                let Some(m) = found else {
                    if call.search(&cs(&text), 0).is_some() || text.contains('{') {
                        break;
                    }
                    if let Some(w) = re(&format!(r"\A\s*({IDENT})")).match_at(&cs(&text), 0) {
                        between_sets.push(st(&cs(&text)[w[2].unwrap()..w[3].unwrap()]));
                    }
                    continue;
                };
                let local = st(&clean[m[2].unwrap()..m[3].unwrap()]);
                let expr = st(&source[m[4].unwrap()..m[5].unwrap()]);
                let word = re(&format!(r"(?<![\w.>]){local}\b"));
                let arg = args.iter().copied().find(|&(a, b)| st(&clean[a..b]).trim() == local);
                let decl = re_m(&format!(r"^[ \t]*[A-Za-z_][\w \t]*[ \t*]+{local}[ \t]*;[ \t]*\n")).search(&clean[..hi], lo + 1);
                let mentions = word.find_all(&clean[lo..hi]).len() - decl.is_some() as usize;
                let reads_changed = between_sets.iter().any(|v| re(&format!(r"(?<![\w.>]){v}\b")).search(&cs(&expr), 0).is_some());
                let Some(arg) = arg else { break };
                if call.search(&cs(&expr), 0).is_none() || mentions != 2 || reads_changed || word.search(&cs(&expr), 0).is_some() {
                    break;
                }
                staged.push(Staged { stmt: (sa, sb), arg, expr, decl: decl.map(|d| (d[0].unwrap(), d[1].unwrap())) });
                between_sets.push(local);
            }
            staged.reverse();
            // the calls must keep their order: set order is argument order
            if staged.is_empty() || staged.windows(2).any(|w| w[0].arg.0 > w[1].arg.0) {
                continue;
            }
            let mut picks: Vec<Vec<usize>> = vec![(0..staged.len()).collect()];
            if staged.len() > 1 {
                picks.extend((0..staged.len()).map(|i| vec![i]));
            }
            for pick in picks {
                let mut edits = vec![];
                for &i in &pick {
                    let s = &staged[i];
                    let (a, b) = cut(clean, s.stmt.0, s.stmt.1);
                    edits.push((a, b, vec![]));
                    let lead = st(&source[s.arg.0..s.arg.1]);
                    let pad = &lead[..lead.len() - lead.trim_start().len()];
                    edits.push((s.arg.0, s.arg.1, cs(&format!("{pad}{}", s.expr.trim()))));
                    if let Some((da, db)) = s.decl {
                        edits.push((da, db, vec![]));
                    }
                }
                let child = edit(source, &edits);
                if child != source && !out.iter().any(|(_, t)| *t == child) {
                    out.push((FAMILY.to_string(), child));
                }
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
        "staged_call_args_inline.variants" => {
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
    fn both_staged_results_go_into_the_call() {
        let src = "void func(s32 *p) {\n  s32 r;\n  f32 f;\n  s32 n;\n  n = 0;\n  r = rnd() % 3;\n  n += 1;\n  f = g(2.0f) + 1.0f;\n  spawn(0xD, r, p, f, (f32) ((rnd() % 50) + 100));\n  h(n);\n}\n";
        let got = kids(src);
        assert_eq!(got.len(), 3);
        assert!(got[0].contains("  n += 1;\n  spawn(0xD, rnd() % 3, p, g(2.0f) + 1.0f, (f32) ((rnd() % 50) + 100));"), "{}", got[0]);
        assert!(!got[0].contains("s32 r;") && !got[0].contains("f32 f;"), "{}", got[0]);
        assert!(got[1].contains("spawn(0xD, rnd() % 3, p, f,") && got[2].contains("spawn(0xD, r, p, g(2.0f) + 1.0f,"));
    }

    #[test]
    fn left_alone() {
        // the local is read again
        assert!(kids("void func(s32 *p) {\n  s32 r;\n  r = rnd();\n  spawn(r, p);\n  h(r);\n}\n").is_empty());
        // a call between the staging and the call would change the calls' order
        assert!(kids("void func(s32 *p) {\n  s32 r;\n  r = rnd();\n  k();\n  spawn(r, p);\n}\n").is_empty());
        // set in the other order than the arguments read them
        assert!(kids("void func(s32 *p) {\n  s32 a;\n  s32 b;\n  b = rnd();\n  a = rnd();\n  spawn(a, b);\n}\n").is_empty());
        // no call in the staged value
        assert!(kids("void func(s32 *p) {\n  s32 r;\n  r = p[1] + 2;\n  spawn(r, p);\n}\n").is_empty());
    }
}
