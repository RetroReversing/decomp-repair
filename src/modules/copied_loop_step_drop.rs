//! Rust-only repair: one copy of a loop the function repeats does not step a pointer its siblings step.
//!
//! Observed on SN64 GCC 2.7.2 (`-G0 -mips3 -O2`), a 5519-instruction lit quad renderer of an N64 game. It walks the
//! same quad list in several copies of one loop (one per mesh flag), each ending in `d += 2; v++; ix += 4; q++;`, where
//! `ix` points at four `s16` normal indices per quad. The last copy's tail in the target steps `d`, `v` and `q` but
//! never `ix`: the original reads the first quad's indices every time round (a bug in the game, kept by its compiler).
//! With the step in place the loop optimizer makes `ix` a biv, reduces its `ix + 4` and `ix + 6` addresses to a giv
//! that takes a saved register, and the matrix base the target keeps in `$s1` falls back to `%lo` loads; the score sat
//! at 24160 through every spelling of the loop. Dropping the step (no biv, no givs, `lh 6($s0)` off the plain pointer)
//! took it to 3002, and the function matched four edits later.
//!
//! Sites: the trailing run of step statements (`x++;`, `++x;`, `x--;`, `x += K;`, `x -= K;`, `x = x + K;`, K a
//! number or a name) of each `while`/`for` loop body in the function, for a variable the function or one of the
//! file's macros reads besides its steps (the case's loops read `ix` only inside their emit macro) and that the loop's
//! condition does not name. A step counts when at least two loops end with the same step of the same variable (the
//! copies), and each loop holding it gets one child without it, at most `LIMIT`. A loop alone in its shape is left
//! alone: dropping its only step is a guess no copy supports.
use super::csource::blank;
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::re;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "copied_loop_step_drop",
    families: &["copied_loop_step_drop"],
    needs: &["source", "name"],
    order: 64,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "copied_loop_step_drop";
const LIMIT: usize = 12;

type Text = Vec<char>;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn word_at(t: &[char], i: usize, w: &str) -> bool {
    let w: Vec<char> = w.chars().collect();
    if i + w.len() > t.len() || t[i..i + w.len()] != w[..] {
        return false;
    }
    let before = i == 0 || !(t[i - 1].is_alphanumeric() || t[i - 1] == '_');
    let after = i + w.len() >= t.len() || !(t[i + w.len()].is_alphanumeric() || t[i + w.len()] == '_');
    before && after
}

/// The index just past the bracket matching the one at `open` (`(` or `{`), within `hi`.
fn close_of(t: &[char], open: usize, hi: usize) -> Option<usize> {
    let (o, c) = (t[open], if t[open] == '(' { ')' } else { '}' });
    let mut depth = 0i32;
    for (i, &ch) in t.iter().enumerate().take(hi).skip(open) {
        if ch == o {
            depth += 1;
        } else if ch == c {
            depth -= 1;
            if depth == 0 {
                return Some(i + 1);
            }
        }
    }
    None
}

fn names(t: &[char], name: &str) -> usize {
    (0..t.len()).filter(|&i| word_at(t, i, name)).count()
}

struct Step {
    var: String,
    key: String,
    /// The span deleted: the statement with its indentation and line break when it is alone on its line.
    cut: (usize, usize),
}

/// The loops of `clean[lo..hi]`: `(condition, body)` spans, the body without its braces.
fn loops(clean: &[char], lo: usize, hi: usize) -> Vec<((usize, usize), (usize, usize))> {
    let mut out = vec![];
    for i in lo..hi {
        if !(word_at(clean, i, "while") || word_at(clean, i, "for")) {
            continue;
        }
        let mut j = i + if clean[i] == 'w' { 5 } else { 3 };
        while j < hi && clean[j].is_whitespace() {
            j += 1;
        }
        if j >= hi || clean[j] != '(' {
            continue;
        }
        let Some(cond_end) = close_of(clean, j, hi) else { continue };
        let mut k = cond_end;
        while k < hi && clean[k].is_whitespace() {
            k += 1;
        }
        // `} while (x);` ends a do-loop and `while (x) stmt;` has no block: neither has a tail to read.
        if k >= hi || clean[k] != '{' {
            continue;
        }
        let Some(body_end) = close_of(clean, k, hi) else { continue };
        out.push(((j + 1, cond_end - 1), (k + 1, body_end - 1)));
    }
    out
}

/// The trailing step statements of a loop body `clean[lo..hi]`, last first.
fn tail_steps(clean: &[char], lo: usize, hi: usize) -> Vec<Step> {
    let step = re(r"^\s*(?:([A-Za-z_]\w*)\s*(\+\+|--|\+=\s*(?:0[xX][0-9A-Fa-f]+|\d+|[A-Za-z_]\w*)|-=\s*(?:0[xX][0-9A-Fa-f]+|\d+|[A-Za-z_]\w*)|=\s*([A-Za-z_]\w*)\s*\+\s*(?:0[xX][0-9A-Fa-f]+|\d+))|(\+\+|--)\s*([A-Za-z_]\w*))\s*;\s*$");
    let mut out = vec![];
    let mut end = hi;
    loop {
        let mut e = end;
        while e > lo && clean[e - 1].is_whitespace() {
            e -= 1;
        }
        if e <= lo || clean[e - 1] != ';' {
            break;
        }
        let mut s = e - 1;
        while s > lo && !matches!(clean[s - 1], ';' | '{' | '}') {
            s -= 1;
        }
        let text: Text = clean[s..e].to_vec();
        let Some(m) = step.search(&text, 0) else { break };
        let grab = |k: usize| m.get(2 * k).copied().flatten().zip(m.get(2 * k + 1).copied().flatten()).map(|(a, b)| st(&text[a..b]));
        let (var, how) = match (grab(1), grab(4), grab(5)) {
            (Some(v), _, _) => {
                if let Some(base) = grab(3) {
                    if base != v {
                        break;
                    }
                }
                (v, grab(2).unwrap_or_default())
            }
            (None, Some(op), Some(v)) => (v, op),
            _ => break,
        };
        let how: String = how.chars().filter(|c| !c.is_whitespace()).collect();
        // One spelling per step: `x++`, `x += 1` and `x = x + 1` are all `+1`.
        let key = if let Some(k) = how.strip_prefix("+=") {
            format!("+{k}")
        } else if let Some(k) = how.strip_prefix("-=") {
            format!("-{k}")
        } else if how.starts_with('=') {
            format!("+{}", how.rsplit('+').next().unwrap_or_default())
        } else if how == "++" {
            "+1".to_string()
        } else {
            "-1".to_string()
        };
        // The statement's own line, when nothing else shares it.
        let mut a = s;
        while a > lo && (clean[a - 1] == ' ' || clean[a - 1] == '\t' || clean[a - 1] == '\n') {
            if clean[a - 1] == '\n' {
                break;
            }
            a -= 1;
        }
        let own_line = a == 0 || clean[a - 1] == '\n';
        let mut b = e;
        while b < hi && (clean[b] == ' ' || clean[b] == '\t') {
            b += 1;
        }
        let cut = if own_line && b < clean.len() && clean[b] == '\n' { (a, b + 1) } else { (s, e) };
        out.push(Step { var, key, cut });
        end = s;
    }
    out
}

/// Every `#define` of the file with its continuation lines, joined: where a macro the loops expand reads a variable.
fn define_text(clean: &[char]) -> Text {
    let mut out = vec![];
    let mut inside = false;
    for line in clean.split(|&c| c == '\n') {
        let head: String = line.iter().collect::<String>().trim_start().to_string();
        if !inside && !(head.starts_with('#') && head[1..].trim_start().starts_with("define")) {
            continue;
        }
        out.extend_from_slice(line);
        out.push('\n');
        inside = line.iter().rev().find(|c| !c.is_whitespace()) == Some(&'\\');
    }
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = blank(source);
    // Every loop's tail steps, each marked with whether it may be dropped: the variable is read somewhere besides its
    // steps (in the loop, or in a macro the loop expands: the case's loops read `ix` only inside their emit macro), and
    // the loop's condition does not name it (dropping that step would never end the loop).
    let defines = define_text(&clean);
    let mut tails: Vec<(Vec<Step>, (usize, usize))> = vec![];
    for (cond, body) in loops(&clean, part.opening + 1, part.end.saturating_sub(1)) {
        tails.push((tail_steps(&clean, body.0, body.1), cond));
    }
    let mut found: Vec<Vec<(Step, bool)>> = vec![];
    for (steps, cond) in tails.iter() {
        let mut marked = vec![];
        for s in steps {
            let stepped = tails.iter().flat_map(|(t, _)| t.iter()).filter(|t| t.var == s.var).count();
            let reads = names(&clean[part.opening..part.end], &s.var) + names(&defines, &s.var);
            let droppable = reads > stepped && names(&clean[cond.0..cond.1], &s.var) == 0;
            marked.push((Step { var: s.var.clone(), key: s.key.clone(), cut: s.cut }, droppable));
        }
        found.push(marked);
    }
    let mut out: Vec<(Text, Text)> = vec![];
    for steps in &found {
        for (s, droppable) in steps {
            let copies = found.iter().filter(|o| o.iter().any(|(t, _)| t.var == s.var && t.key == s.key)).count();
            if !droppable || copies < 2 || source[s.cut.0..s.cut.1] != clean[s.cut.0..s.cut.1] {
                continue;
            }
            out.push((cs(FAMILY), edit(source, &[(s.cut.0, s.cut.1, vec![])])));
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
        "copied_loop_step_drop.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn children(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, c)| st(&c)).collect()
    }

    const COPIES: &str = "void f(Q *q, short *ix, int *d) {\n    if (k) {\n        while (q->n != 0) {\n            use(ix[0], ix[3]);\n            d += 2;\n            ix += 4;\n            q++;\n        }\n    } else {\n        while (q->n != 0) {\n            use(ix[0], ix[2]);\n            d += 2;\n            ix += 4;\n            q++;\n        }\n    }\n}\n";

    #[test]
    fn drops_a_step_each_copy_of_the_loop_shares() {
        let res = children(COPIES);
        // Each loop: `q++` (q is read by the condition: kept), `ix += 4` and `d += 2` (d is not read: kept).
        assert_eq!(res.len(), 2, "{res:?}");
        assert!(res[0].contains("use(ix[0], ix[3]);\n            d += 2;\n            q++;"), "{}", res[0]);
        assert!(res[0].contains("use(ix[0], ix[2]);\n            d += 2;\n            ix += 4;"), "{}", res[0]);
        assert!(res[1].contains("use(ix[0], ix[2]);\n            d += 2;\n            q++;"), "{}", res[1]);
    }

    #[test]
    fn reads_every_step_spelling() {
        let src = "void f(void) {\n    while (n) { a[i] = 0; i = i + 1; p++; }\n    while (m) { b[i] = p[1]; i += 1; ++p; }\n}\n";
        let res = children(src);
        assert_eq!(res.len(), 4, "{res:?}");
        assert!(res[0].contains("{ a[i] = 0; i = i + 1; }"), "{}", res[0]);
        assert!(res[1].contains("{ a[i] = 0; p++; }"), "{}", res[1]);
        assert!(res[2].contains("{ b[i] = p[1]; i += 1; }"), "{}", res[2]);
        assert!(res[3].contains("{ b[i] = p[1]; ++p; }"), "{}", res[3]);
    }

    #[test]
    fn counts_a_read_inside_a_macro_the_loop_expands() {
        let src = "#define EMIT() use(ix[0])\nvoid f(void) {\n    while (a) {\n        EMIT();\n        ix += 4;\n    }\n    while (b) {\n        EMIT();\n        ix += 4;\n    }\n}\n";
        let res = children(src);
        assert_eq!(res.len(), 2, "{res:?}");
        assert!(res[1].contains("while (a) {\n        EMIT();\n        ix += 4;\n    }\n    while (b) {\n        EMIT();\n    }"), "{}", res[1]);
    }

    #[test]
    fn leaves_other_shapes() {
        let none = |src: &str| assert!(children(src).is_empty(), "{src}");
        // One loop: nothing to copy from.
        none("void f(void) {\n    while (q->n) {\n        use(ix[0]);\n        ix += 4;\n    }\n}\n");
        // Steps that differ between the loops.
        none("void f(void) {\n    while (a) { use(ix[0]); ix += 4; }\n    while (b) { use(ix[0]); ix += 2; }\n}\n");
        // The condition reads the stepped variable.
        none("void f(void) {\n    while (*p) { use(p[1]); p++; }\n    while (*p) { use(p[2]); p++; }\n}\n");
        // A do-loop's tail and a step that is not last are not read.
        none("void f(void) {\n    do { ix += 4; use(ix[0]); } while (a);\n    while (b) { ix += 4; use(ix[0]); }\n}\n");
    }
}
