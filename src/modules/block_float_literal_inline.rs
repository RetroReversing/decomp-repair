//! block_float_literal_inline: a float local set once to a literal and read only by the statements after it in the same
//! block (`k = 0.125f; dx = (b.x - a.x) * k; dy = (b.y - a.y) * k; dz = ...;`), written as the literal at each read.
//!
//! As a user variable the literal is one pseudo whose set loop.c may hoist out of an enclosing loop as a whole
//! statement. Written inline, cse makes the constant one pseudo with no user set, and loop.c weighs it as a moved
//! constant (`threshold * savings * lifetime >= insn_count`, loop.c move_movables): in a big loop it stays where it is
//! used. An SN64 GCC 2.8.1 effect handler (1387 instructions, `-O2 -mfp64`) loads its `0.125` inside the outer loop,
//! after a call; with the local, the load moved above the loop's guard (pre-state 4650 in fast_judge, 0 with the
//! literals written inline; the app's judge saved the match). Observed on one function.
//!
//! `preheader_local_inline` handles a literal local set before a loop that reads it; this one handles a literal local
//! anywhere (inside a loop above all), read only after its set and inside its block. Each local alone, then all of
//! them together.
use super::csource::find;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "block_float_literal_inline",
    families: &["block_float_literal_inline"],
    needs: &["source", "name"],
    order: 100,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "block_float_literal_inline";
const LIMIT: usize = 16;
const FLOAT_TYPES: &[&str] = &["f32", "f64", "float", "double"];

fn is_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn is_ident(t: &str) -> bool {
    !t.is_empty() && !t.starts_with(|c: char| c.is_ascii_digit()) && t.chars().all(is_word)
}

fn mentions(text: &str, word: &str) -> Vec<usize> {
    let b = text.as_bytes();
    text.match_indices(word)
        .map(|(s, _)| s)
        .filter(|&s| {
            let e = s + word.len();
            (s == 0 || !is_word(b[s - 1] as char)) && (e >= b.len() || !is_word(b[e] as char))
        })
        .collect()
}

/// Whether the mention of a `len`-byte name at `at` only reads it (no assignment, step or address taken).
fn is_read(text: &str, at: usize, len: usize) -> bool {
    let after = text[at + len..].trim_start();
    let before = text[..at].trim_end();
    if after.starts_with("++") || after.starts_with("--") || before.ends_with("++") || before.ends_with("--") {
        return false;
    }
    if before.ends_with('&') && !before.ends_with("&&") {
        return false;
    }
    let mut chars = after.chars();
    match (chars.next(), chars.next()) {
        (Some('='), Some('=')) => true,
        (Some('='), _) => false,
        (Some(op), Some('=')) if "+-*/%&|^".contains(op) => false,
        _ => true,
    }
}

/// A float literal (`0.125f`, `-32.0f`, `1e3f`, `2.0`), returned as written.
fn float_literal(t: &str) -> Option<&str> {
    let t = t.trim();
    let digits = t.strip_prefix('-').unwrap_or(t);
    let digits = digits.strip_suffix(['f', 'F']).unwrap_or(digits);
    let ok = !digits.is_empty()
        && digits.starts_with(|c: char| c.is_ascii_digit() || c == '.')
        && (digits.contains('.') || digits.contains(['e', 'E']))
        && digits.chars().all(|c| c.is_ascii_digit() || "eE.+-".contains(c));
    ok.then_some(t)
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Vec<char>)> {
    let Some((s, e)) = find(source, name) else { return vec![] };
    let e = e.min(source.len());
    let pre: String = source[..s].iter().collect();
    let text: String = source[s..e].iter().collect();
    let post: String = source[e..].iter().collect();
    let Some(open) = text.find('{') else { return vec![] };
    let mut lines: Vec<(usize, usize)> = vec![];
    let mut at = 0;
    for line in text.split_inclusive('\n') {
        lines.push((at, at + line.len()));
        at += line.len();
    }
    // one rewrite per local: (declaration line, set line, literal, the reads)
    let mut found: Vec<((usize, usize), (usize, usize), String, String, Vec<usize>)> = vec![];
    for &(ds, de) in &lines {
        if ds < open {
            continue;
        }
        let Some(decl) = text[ds..de].trim().strip_suffix(';') else { continue };
        let w: Vec<&str> = decl.split_whitespace().collect();
        if w.len() != 2 || !FLOAT_TYPES.contains(&w[0]) || !is_ident(w[1]) {
            continue;
        }
        let v = w[1];
        let all: Vec<usize> = mentions(&text, v).into_iter().filter(|&m| !(ds..de).contains(&m)).collect();
        let Some(&first) = all.first() else { continue };
        let Some(&(ss, se)) = lines.iter().find(|&&(a, b)| (a..b).contains(&first)) else { continue };
        let set = text[ss..se].trim();
        let Some(rhs) = set.strip_prefix(v).and_then(|r| r.trim_start().strip_prefix('=')).and_then(|r| r.strip_suffix(';')) else { continue };
        if rhs.starts_with('=') || text[ss..first].trim() != "" {
            continue;
        }
        let Some(lit) = float_literal(rhs) else { continue };
        let reads: Vec<usize> = all[1..].to_vec();
        if reads.is_empty() || reads.iter().any(|&m| !is_read(&text, m, v.len())) {
            continue;
        }
        // the reads stay inside the set's block
        let last = *reads.last().unwrap();
        let mut depth = 0i64;
        if text[se..last].chars().any(|c| {
            match c {
                '{' => depth += 1,
                '}' => depth -= 1,
                _ => {}
            }
            depth < 0
        }) {
            continue;
        }
        let lit = if lit.starts_with('-') { format!("({lit})") } else { lit.to_string() };
        found.push(((ds, de), (ss, se), v.to_string(), lit, reads));
    }
    let build = |picked: &[usize]| -> String {
        // edits from the end of the text back
        let mut edits: Vec<(usize, usize, String)> = vec![];
        for &k in picked {
            let (decl, set, v, lit, reads) = &found[k];
            edits.push((decl.0, decl.1, String::new()));
            edits.push((set.0, set.1, String::new()));
            for &m in reads {
                edits.push((m, m + v.len(), lit.clone()));
            }
        }
        edits.sort_by(|a, b| b.0.cmp(&a.0));
        let mut child = text.clone();
        for (a, b, new) in edits {
            child.replace_range(a..b, &new);
        }
        format!("{pre}{child}{post}")
    };
    let mut out: Vec<(String, Vec<char>)> = vec![];
    let mut picks: Vec<Vec<usize>> = (0..found.len()).map(|k| vec![k]).collect();
    if found.len() > 1 {
        picks.push((0..found.len()).collect());
    }
    for pick in picks {
        let whole = build(&pick);
        if !out.iter().any(|(_, t)| t.iter().collect::<String>() == whole) {
            out.push((FAMILY.to_string(), cs(&whole)));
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
        "block_float_literal_inline.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kids(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    const SRC: &str = "void f(V *a, V *b, s32 n) {\n    f32 k;\n    f32 dx;\n    s32 i;\n\n    for (i = 0; i < n; i++) {\n        g(i);\n        k = 0.125f;\n        dx = (b->x - a->x) * k;\n        h(dx * k);\n    }\n}\n";

    #[test]
    fn the_literal_is_written_at_each_read() {
        let k = kids(SRC);
        assert_eq!(k.len(), 1, "{k:?}");
        assert_eq!(k[0], "void f(V *a, V *b, s32 n) {\n    f32 dx;\n    s32 i;\n\n    for (i = 0; i < n; i++) {\n        g(i);\n        dx = (b->x - a->x) * 0.125f;\n        h(dx * 0.125f);\n    }\n}\n");
        // a negative literal is parenthesised
        assert!(kids(&SRC.replace("k = 0.125f;", "k = -32.0f;"))[0].contains("(b->x - a->x) * (-32.0f);"));
    }

    #[test]
    fn two_locals_alone_and_together() {
        let src = SRC.replace("    f32 dx;\n", "    f32 dx;\n    f32 m;\n").replace("        h(dx * k);\n", "        m = 2.0f;\n        h(dx * k * m);\n");
        let k = kids(&src);
        assert_eq!(k.len(), 3, "{k:?}");
        assert!(k[2].contains("h(dx * 0.125f * 2.0f);") && !k[2].contains("f32 m;"), "{}", k[2]);
    }

    #[test]
    fn left_alone() {
        // set twice, read before its set, read outside its block, a non-literal, an integer local
        assert!(kids(&SRC.replace("h(dx * k);", "k = 1.0f;\n        h(dx * k);")).is_empty());
        assert!(kids(&SRC.replace("g(i);", "g(k);")).is_empty());
        assert!(kids(&SRC.replace("    }\n}\n", "    }\n    h(k);\n}\n")).is_empty());
        assert!(kids(&SRC.replace("k = 0.125f;", "k = a->x;")).is_empty());
        assert!(kids(&SRC.replace("f32 k;", "s32 k;").replace("0.125f", "8")).is_empty());
        // its address taken
        assert!(kids(&SRC.replace("h(dx * k);", "h(&k);")).is_empty());
    }
}
