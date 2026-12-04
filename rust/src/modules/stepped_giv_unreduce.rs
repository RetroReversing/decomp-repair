//! Rust-only repair: locals that m2c stepped beside another stepped local (`b += 6;` beside `j += 3;`), written back
//! as the expression of that local they were (`(j + 1) * 2`), so the compiler's own loop pass reduces them again.
//!
//! GCC's loop pass (`loop.c`, strength reduction) turns `(j + 1) * 2` in a loop that steps `j += 3` into a new
//! register started at 2 and stepped by 6, and m2c reads that register back as a C local of its own (`b = 2;` before
//! the loop, `b += 6;` in it). The compiled code of m2c's spelling has the same instructions, but its locals are user
//! variables with two sets each where the original's reduced registers were the loop pass's own pseudos: their
//! reference counts, live lengths and the first scheduler's "birthing" rule (`sched.c`, a single-set register is
//! scheduled next to its use) differ, and so do the registers and the order of the loop's preheader. In a
//! 3,000-instruction N64 display-list builder (SN GCC 2.8.1 `-O2 -mfp32`) the two triangle loops
//! (`gSP1Triangle(DL++, j, j + 1, j + 2, 0)` with `j += 3`) went 220 -> 185 written back this way, and the hoisted
//! `lui` of the command word moved to the target's place between the counter's start and the reduced registers'.
//! (The loop pass's behaviour is read from GCC 2.8's loop.c; the scores are one function, judged by the app.)
//!
//! Loops considered: innermost loops whose body steps a base local `b` by an integer and another local `g` by a
//! multiple `m >= 2` of that step, both started from integer constants in the lines just before the loop. Each use
//! of `g` becomes `b`'s multiple plus the constant that holds at that line (counting which of the two steps the line
//! comes after); `g`'s start and step are dropped, and a one-shot fence around `b`'s step is opened (a step inside
//! `do { } while (0)` is not a basic induction variable of the loop, and nothing is reduced: 185 -> 4635). A second child also writes the loop's temporaries of `b`
//! (`t = (b + 1) * 2 & 0xFF;`, m2c's spelling of a delay slot) into the one statement that reads them, moved before
//! the steps, the way the original computed them. Children: every loop rewritten, then each loop alone.
use super::body_line_support::{assigns, body, has_ident, indent, is_ident, replace_ident, Body};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "stepped_giv_unreduce",
    families: &["stepped_giv_unreduce"],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "stepped_giv_unreduce";
const LOOKBACK: usize = 24;
const LIMIT: usize = 24;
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

/// The statement of a line, with a one-shot fence `do { S } while (0);` opened.
fn unfenced(t: &str) -> &str {
    let t = t.trim();
    if let Some(r) = t.strip_prefix("do {") {
        if let Some(inner) = r.strip_suffix("} while (0);") {
            return inner.trim();
        }
    }
    t
}

fn int(t: &str) -> Option<i64> {
    let t = t.trim().trim_end_matches(['U', 'u']);
    let (neg, t) = match t.strip_prefix('-') {
        Some(r) => (true, r.trim()),
        None => (false, t),
    };
    let v = if let Some(h) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        i64::from_str_radix(h, 16).ok()?
    } else if !t.is_empty() && t.chars().all(|c| c.is_ascii_digit()) {
        t.parse().ok()?
    } else {
        return None;
    };
    Some(if neg { -v } else { v })
}

/// `v += K;`, `v -= K;`, `v++;`, `v--;`: the variable and its step.
fn step(t: &str) -> Option<(String, i64)> {
    let t = unfenced(t);
    let w = first_word(t);
    if !is_ident(w) {
        return None;
    }
    let rest = t[w.len()..].trim();
    let k = match rest {
        "++;" => 1,
        "--;" => -1,
        _ => {
            let (sign, r) = if let Some(r) = rest.strip_prefix("+=") {
                (1, r)
            } else if let Some(r) = rest.strip_prefix("-=") {
                (-1, r)
            } else {
                return None;
            };
            sign * int(r.trim().strip_suffix(';')?)?
        }
    };
    (k != 0).then(|| (w.to_string(), k))
}

/// `a = b = K;`: the assigned names and the constant.
fn init(t: &str) -> Option<(Vec<String>, i64)> {
    let t = t.trim().strip_suffix(';')?;
    if t.contains("==") || t.contains('{') {
        return None;
    }
    let parts: Vec<&str> = t.split('=').map(str::trim).collect();
    if parts.len() < 2 || !parts[..parts.len() - 1].iter().all(|p| is_ident(p)) {
        return None;
    }
    Some((parts[..parts.len() - 1].iter().map(|p| p.to_string()).collect(), int(parts[parts.len() - 1])?))
}

/// `(open, close)` line indices of each innermost loop.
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
        out.push((open, close));
    }
    out
}

/// The start of `v` in the lines just before the loop: (line, constant). Only balanced lines are crossed.
fn start(lines: &[String], open: usize, v: &str) -> Option<(usize, i64)> {
    let lo = open.saturating_sub(LOOKBACK);
    for k in (lo..open).rev() {
        let t = lines[k].trim();
        if super::body_line_support::delta(t) != 0 {
            return None;
        }
        if !has_ident(t, v) {
            continue;
        }
        let (names, c) = init(t)?;
        return names.iter().any(|n| n == v).then_some((k, c));
    }
    None
}

/// `b`'s multiple plus a constant, as C.
fn multiple(b: &str, m: i64, c: i64) -> String {
    if c == 0 {
        format!("({b} * {m})")
    } else if c % m == 0 {
        let d = c / m;
        if d > 0 {
            format!("(({b} + {d}) * {m})")
        } else {
            format!("(({b} - {}) * {m})", -d)
        }
    } else if c > 0 {
        format!("({b} * {m} + {c})")
    } else {
        format!("({b} * {m} - {})", -c)
    }
}

/// Drop `v` from its start line (the whole line when it starts only `v`).
fn drop_start(line: &str, v: &str) -> Option<String> {
    let (names, c) = init(line)?;
    let rest: Vec<&String> = names.iter().filter(|n| *n != v).collect();
    if rest.is_empty() {
        return None;
    }
    let chain: Vec<&str> = rest.iter().map(|s| s.as_str()).collect();
    Some(format!("{}{} = {c};", indent(line), chain.join(" = ")))
}

/// One loop rewritten: `Some(lines)` with every reducible local written as its base's multiple.
fn rewrite(lines: &[String], open: usize, close: usize, inline: bool) -> Option<Vec<String>> {
    let steps: Vec<(usize, String, i64)> =
        (open + 1..close).filter_map(|k| step(&lines[k]).map(|(v, s)| (k, v, s))).collect();
    let once = |v: &str| steps.iter().filter(|(_, w, _)| w == v).count() == 1;
    // the loop's own test lines: a local they read is not rewritten
    let tested = |v: &str| (open..close).any(|k| {
        let t = lines[k].trim();
        (t.starts_with("if ") || t.starts_with("if(") || t.starts_with("while") || t.starts_with("for")) && has_ident(t, v)
    });
    let mut best: Option<Vec<String>> = None;
    for (bk, b, kb) in &steps {
        if !once(b) || tested(b) {
            continue;
        }
        let Some((_, b0)) = start(lines, open, b) else { continue };
        let mut out = lines.to_vec();
        let mut removed = vec![];
        let mut done = 0;
        for (gk, g, kg) in &steps {
            if g == b || !once(g) || kg % kb != 0 || tested(g) {
                continue;
            }
            let m = kg / kb;
            if m < 2 {
                continue;
            }
            let Some((sk, g0)) = start(lines, open, g) else { continue };
            // `g` lives only in its start line, this loop and its declaration
            let elsewhere = lines.iter().enumerate().any(|(k, l)| {
                let t = l.trim();
                let declaration = !t.contains('=') && !t.contains('(') && !t.starts_with("return");
                has_ident(l, g) && k != sk && !(open..=close).contains(&k) && !declaration
            });
            if elsewhere {
                continue;
            }
            let base = g0 - m * b0;
            for k in open + 1..close {
                if k == *gk || !has_ident(&out[k], g) {
                    continue;
                }
                if assigns(unfenced(&out[k]), g) {
                    break;
                }
                let sg = (*gk < k) as i64;
                let sb = (*bk < k) as i64;
                out[k] = replace_ident(&out[k], g, &multiple(b, m, base + kg * (sg - sb)));
            }
            if (open + 1..close).any(|k| k != *gk && has_ident(&out[k], g)) {
                continue;
            }
            match drop_start(&out[sk], g) {
                Some(l) => out[sk] = l,
                None => removed.push(sk),
            }
            removed.push(*gk);
            done += 1;
        }
        if done == 0 {
            continue;
        }
        // a fenced step hides the base from the loop pass as an induction variable: open it
        out[*bk] = format!("{}{}", indent(&out[*bk]), unfenced(&out[*bk]));
        if inline && !inline_temps(&mut out, open, close, b, *bk, &mut removed) {
            continue;
        }
        removed.sort_unstable();
        removed.dedup();
        for k in removed.into_iter().rev() {
            out.remove(k);
        }
        best = Some(out);
        break;
    }
    best
}

/// The loop's temporaries of `b` written into the one statement that reads them, moved before `b`'s step.
fn inline_temps(out: &mut [String], open: usize, close: usize, b: &str, bk: usize, removed: &mut Vec<usize>) -> bool {
    let live = |k: usize, removed: &Vec<usize>| !removed.contains(&k);
    let mut temps: Vec<(usize, String, String)> = vec![];
    for k in open + 1..bk {
        if !live(k, removed) {
            continue;
        }
        let t = unfenced(&out[k]);
        let Some(eq) = t.find('=') else { continue };
        let lhs = t[..eq].trim();
        if !is_ident(lhs) || t[eq..].starts_with("==") || !t.ends_with(';') || t.contains('{') {
            continue;
        }
        let rhs = t[eq + 1..].trim().trim_end_matches(';').trim();
        if !has_ident(rhs, b) || has_ident(rhs, lhs) {
            continue;
        }
        let uses: Vec<usize> = (open + 1..close).filter(|&j| j != k && live(j, removed) && has_ident(&out[j], lhs)).collect();
        let total = out.iter().filter(|l| has_ident(l, lhs)).count();
        // the temporary, its declaration and one reader
        if uses.len() != 1 || total > 3 {
            continue;
        }
        temps.push((k, lhs.to_string(), rhs.to_string()));
    }
    if temps.is_empty() {
        return false;
    }
    let readers: Vec<usize> = temps
        .iter()
        .map(|(_, t, _)| (open + 1..close).find(|&j| live(j, removed) && has_ident(&out[j], t) && !temps.iter().any(|(k, _, _)| *k == j)).unwrap_or(0))
        .collect();
    let reader = readers[0];
    if reader == 0 || readers.iter().any(|&r| r != reader) {
        return false;
    }
    // the reader moves before the first step at or after `b`'s: only steps and the dropped lines lie between
    let steps_from = (bk..reader).filter(|&j| live(j, removed)).collect::<Vec<_>>();
    let to = if reader > bk {
        if steps_from.iter().any(|&j| step(&out[j]).is_none()) {
            return false;
        }
        let stepped: Vec<String> = steps_from.iter().filter_map(|&j| step(&out[j]).map(|(v, _)| v)).collect();
        if stepped.iter().any(|v| has_ident(&out[reader], v)) {
            return false;
        }
        Some(bk)
    } else {
        None
    };
    let mut line = out[reader].clone();
    for (k, t, rhs) in &temps {
        line = replace_ident(&line, t, &format!("({rhs})"));
        removed.push(*k);
    }
    // the dropped lines (temporaries, steps of reduced locals) are removed by the caller; move the reader
    match to {
        Some(at) => {
            let ind = indent(&out[at]);
            let moved = format!("{ind}{}", line.trim());
            // shift the lines bk..reader down by one, then place the reader at bk
            for j in (at..reader).rev() {
                out[j + 1] = out[j].clone();
            }
            out[at] = moved;
            for r in removed.iter_mut() {
                if (at..reader).contains(r) {
                    *r += 1;
                }
            }
        }
        None => out[reader] = line,
    }
    true
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(b) = body(source, name) else { return vec![] };
    let loops = innermost_loops(&b);
    let mut out: Vec<Text> = vec![];
    for inline in [true, false] {
        // every loop, from the last so earlier line numbers stay valid
        let mut all = b.lines.clone();
        let mut any = 0;
        for &(open, close) in loops.iter().rev() {
            if let Some(l) = rewrite(&all, open, close, inline) {
                all = l;
                any += 1;
            }
        }
        if any > 0 {
            out.push(Body::join(&all));
        }
        if any > 1 {
            for &(open, close) in &loops {
                if let Some(l) = rewrite(&b.lines, open, close, inline) {
                    out.push(Body::join(&l));
                }
            }
        }
    }
    let mut seen = std::collections::HashSet::new();
    out.into_iter().filter(|t| seen.insert(t.clone())).take(LIMIT).map(|t| (cs(FAMILY), t)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "stepped_giv_unreduce.variants" => {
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

    const SRC: &str = "void f(u32 *out, s32 n) {\n    s32 a, b, i, j, x, y, z;\n    i = j = 0;\n    a = 4;\n    b = 2;\n    for (;;) {\n        x = a & 0xFF;\n        if (i < n) {\n            a += 6;\n            y = b & 0xFF;\n            b += 6;\n            do { z = j * 2; } while (0);\n            j += 3;\n            i += 1;\n            *out++ = ((z & 0xFF) << 16) | (y << 8) | x;\n            continue;\n        }\n        break;\n    }\n}\n";

    #[test]
    fn writes_reduced_locals_back_and_inlines_their_temporaries() {
        let res = variants(&cs(SRC), &cs("f"));
        assert!(!res.is_empty());
        let first = s(&res[0].1);
        assert!(!first.contains("a = 4;") && !first.contains("b = 2;"), "{first}");
        assert!(!first.contains("a += 6;") && !first.contains("b += 6;"), "{first}");
        assert!(first.contains(
            "            *out++ = (((j * 2) & 0xFF) << 16) | ((((j + 1) * 2) & 0xFF) << 8) | (((j + 2) * 2) & 0xFF);\n            j += 3;\n            i += 1;\n"
        ), "{first}");
        // the plain child keeps the temporaries, each written from `j` as it is on its line
        let plain = res.iter().map(|(_, t)| s(t)).find(|t| t.contains("x = ((j + 2) * 2) & 0xFF;")).expect("plain child");
        assert!(plain.contains("y = ((j + 1) * 2) & 0xFF;"), "{plain}");
    }

    #[test]
    fn counts_the_steps_a_line_comes_after() {
        let src = "void f(u32 *out, s32 n) {\n    s32 b, i, j;\n    j = 0;\n    b = 2;\n    for (i = 0; i < n; i++) {\n        j += 3;\n        *out++ = b;\n        b += 6;\n    }\n}\n";
        let res = variants(&cs(src), &cs("f"));
        // after `j += 3` and before `b += 6`, b == 2 * j - 4
        assert!(res.iter().any(|(_, t)| s(t).contains("*out++ = ((j - 2) * 2);")), "{:?}", res.iter().map(|(_, t)| s(t)).collect::<Vec<_>>());
    }

    #[test]
    fn leaves_a_local_read_after_the_loop() {
        let src = "s32 f(s32 n) {\n    s32 b, i, j;\n    j = 0;\n    b = 2;\n    for (i = 0; i < n; i++) {\n        j += 3;\n        b += 6;\n    }\n    return b;\n}\n";
        assert!(variants(&cs(src), &cs("f")).is_empty());
    }
}
