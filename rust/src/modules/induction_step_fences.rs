//! Rust-only repair: the statements of a loop that steps several induction variables, fenced one at a time and in
//! pairs in one-shot scopes (`do { STMT } while (0);`).
//!
//! A one-shot `do { } while (0)` is a loop to GCC's flow pass, so every register reference inside it counts once more
//! toward the pseudo's allocation priority (`floor_log2(refs) * refs / live_length`). In a loop stepping several
//! variables (`p += 16; q += 16; i += 1;`, or a triangle loop's `a += 6; b += 6; c += 3; n += 1;`) the variables'
//! priorities are often within a reference of each other, and which one takes the lower register is decided by that
//! hair. In a 3,000-instruction N64 display-list builder (SN GCC 2.8.1 `-O2 -mfp32`) the vertex loop's output pointer
//! needed its step fenced (`do { out += 0x10; } while (0);`, 345 -> 305) and the second triangle loop needed two
//! fences at once (`do { a = b & 0xFF; } while (0);` with `do { c += 3; } while (0);`: each alone was worse, 305 ->
//! 275 together). `local_weight_ladder` fences integer locals one statement at a time and never a pointer step;
//! `statement_weight_scope` stops at its first 24 sites, which a large function spends long before its last loops.
//! (The priority formula is read from GCC 2.8's global.c; the refs counted per loop level from the `.lreg` dump.)
//!
//! Loops considered: innermost `for`/`while`/`do` bodies with at least three step statements (`x += K;`, `x -= K;`,
//! `x++;`). Children: each step statement fenced alone (all loops first), then, in loops with at most ten candidate
//! statements, every pair of statements that mention a stepped variable fenced together.
use super::body_line_support::{body, has_ident, Body};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "induction_step_fences",
    families: &["induction_step_fences"],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "induction_step_fences";
const LIMIT: usize = 64;
const PAIR_LINES: usize = 10;
const KEYWORDS: [&str; 12] = ["if", "else", "for", "while", "do", "return", "switch", "case", "goto", "break", "continue", "default"];
type Text = Vec<char>;

fn word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn first_word(t: &str) -> &str {
    let end = t.find(|c: char| !word(c)).unwrap_or(t.len());
    &t[..end]
}

fn opens_loop(t: &str) -> bool {
    let w = first_word(t);
    (w == "for" || w == "while" || w == "do") && t.ends_with('{')
}

/// A plain statement on one line: ends with `;`, no braces, no control keyword, assigns something.
fn simple(t: &str) -> bool {
    t.ends_with(';')
        && !t.contains('{')
        && !t.contains('}')
        && !KEYWORDS.contains(&first_word(t))
        && (t.contains('=') || t.contains("++") || t.contains("--"))
}

/// The variable a step statement (`x += K;`, `x -= K;`, `x++;`, `x--;`) steps.
fn stepped(t: &str) -> Option<String> {
    let w = first_word(t);
    if w.is_empty() || w.chars().next().unwrap().is_ascii_digit() || KEYWORDS.contains(&w) {
        return None;
    }
    let rest = t[w.len()..].trim_start();
    let ok = rest.starts_with("++;") || rest.starts_with("--;")
        || ((rest.starts_with("+=") || rest.starts_with("-=")) && rest.ends_with(';') && !rest[2..].contains('='));
    ok.then(|| w.to_string())
}

/// `(first, last)` line indices of each innermost loop's body lines (exclusive of its opening and closing lines).
fn innermost_loops(b: &Body) -> Vec<(usize, usize)> {
    let mut out = vec![];
    for open in b.first..b.last {
        if !opens_loop(b.lines[open].trim()) {
            continue;
        }
        let mut depth = 0i64;
        let mut close = None;
        for k in open..b.last {
            for c in b.lines[k].chars() {
                match c {
                    '{' => depth += 1,
                    '}' => depth -= 1,
                    _ => {}
                }
            }
            if depth <= 0 && k > open {
                close = Some(k);
                break;
            }
        }
        let Some(close) = close else { continue };
        if (open + 1..close).any(|k| opens_loop(b.lines[k].trim())) {
            continue;
        }
        out.push((open + 1, close));
    }
    out
}

fn fenced(lines: &[String], picks: &[usize]) -> Text {
    let mut t = lines.to_vec();
    for &k in picks {
        let line = &t[k];
        let indent: String = line.chars().take_while(|c| c.is_whitespace()).collect();
        t[k] = format!("{indent}do {{ {} }} while (0);", line.trim());
    }
    Body::join(&t)
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(b) = body(source, name) else { return vec![] };
    let mut singles = vec![];
    let mut pairs = vec![];
    for (lo, hi) in innermost_loops(&b) {
        let steps: Vec<(usize, String)> =
            (lo..hi).filter_map(|k| stepped(b.lines[k].trim()).map(|v| (k, v))).collect();
        if steps.len() < 3 {
            continue;
        }
        singles.extend(steps.iter().map(|(k, _)| vec![*k]));
        let cands: Vec<usize> = (lo..hi)
            .filter(|&k| {
                let t = b.lines[k].trim();
                simple(t) && steps.iter().any(|(_, v)| has_ident(t, v))
            })
            .collect();
        if cands.len() > PAIR_LINES {
            continue;
        }
        for (i, &x) in cands.iter().enumerate() {
            for &y in &cands[i + 1..] {
                pairs.push(vec![x, y]);
            }
        }
    }
    singles
        .into_iter()
        .chain(pairs)
        .take(LIMIT)
        .map(|picks| (cs(FAMILY), fenced(&b.lines, &picks)))
        .collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "induction_step_fences.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(t: &[char]) -> String {
        t.iter().collect()
    }

    const SRC: &str = "void f(u8 *out, s32 n) {\n    s32 a, b, c, i;\n    a = 4; b = 2; c = 0; i = 0;\n    for (;;) {\n        if (i < n) {\n            x = a & 0xFF;\n            a += 6;\n            y = b & 0xFF;\n            b += 6;\n            c += 3;\n            i += 1;\n            continue;\n        }\n        break;\n    }\n}\n";

    #[test]
    fn fences_each_step_then_pairs() {
        let res = variants(&cs(SRC), &cs("f"));
        // 4 steps alone, then pairs of the 6 statements that mention a stepped variable.
        assert_eq!(res.len(), 4 + 15, "{}", res.len());
        assert!(s(&res[0].1).contains("            do { a += 6; } while (0);\n"));
        assert!(res.iter().any(|(_, c)| {
            let c = s(c);
            c.contains("do { y = b & 0xFF; } while (0);") && c.contains("do { c += 3; } while (0);")
        }));
    }

    #[test]
    fn fences_a_pointer_step() {
        let src = "void f(char *p, char *q, s32 n) {\n    s32 i;\n    for (i = 0; i < n; i++) {\n        *p = *q;\n        p += 0x10;\n        q += 0x10;\n        n -= 1;\n    }\n}\n";
        let res = variants(&cs(src), &cs("f"));
        assert!(s(&res[0].1).contains("        do { p += 0x10; } while (0);\n"), "{:?}", s(&res[0].1));
    }

    #[test]
    fn leaves_loops_with_few_steps() {
        let src = "void f(char *p, s32 n) {\n    while (n != 0) {\n        *p = 0;\n        p += 1;\n    }\n}\n";
        assert!(variants(&cs(src), &cs("f")).is_empty());
    }
}
