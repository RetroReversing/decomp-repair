//! compare_operand_holder: a comparison of a memory read against a float local that was just loaded with a constant,
//! with the memory read taken into a dead float local of the function first (`h = M; k = K; if (h == k)`).
//!
//! The case (SN64 GCC 2.8.1, `-O2 -mfp64`, a 1,060-instruction N64 frame update, 910 -> 830): the target loads the
//! global before the constant (`lwc1 $f0, G; lui $at; lwc1 $f20, K; c.eq.s`), every spelling of
//! `k = K; if (G == k)` loaded the constant first. Hypothesis (sched.c, not confirmed against every case): the first
//! scheduler launches an insn whose destination pseudo is set exactly once as soon as it is ready, so the anonymous
//! read of `G` goes next to the compare; a fresh local set once does the same (measured: 910). A local the function
//! sets again later (so its pseudo has two sets) is not boosted and keeps the source order. Only locals that are
//! dead here are offered: every later mention of the holder is after the guarded block and starts with an assignment,
//! so reusing it does not change what the program computes.
use super::csource::find;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "compare_operand_holder",
    families: &["compare_operand_holder"],
    needs: &["source", "name"],
    order: 100,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "compare_operand_holder";
const LIMIT: usize = 6;
const FLOATS: &[&str] = &["f32", "float"];

fn is_ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn is_ident(t: &str) -> bool {
    !t.is_empty() && !t.chars().next().unwrap().is_ascii_digit() && t.chars().all(is_ident_char)
}

/// Byte offsets of `word` as a whole identifier in `text`.
fn mentions(text: &str, word: &str) -> Vec<usize> {
    let b = text.as_bytes();
    let mut out = vec![];
    let mut at = 0;
    while let Some(i) = text[at..].find(word) {
        let s = at + i;
        let e = s + word.len();
        let before = s == 0 || !is_ident_char(b[s - 1] as char);
        let after = e >= b.len() || !is_ident_char(b[e] as char);
        if before && after {
            out.push(s);
        }
        at = s + word.len().max(1);
    }
    out
}

/// The function's top-level declarations `T name;` (one name per line), in order.
fn locals(body: &str) -> Vec<(String, String)> {
    let mut out = vec![];
    for line in body.lines() {
        let t = line.trim();
        if !t.ends_with(';') || t.contains('=') || t.contains('(') {
            continue;
        }
        let words: Vec<&str> = t[..t.len() - 1].split_whitespace().collect();
        if words.len() == 2 && is_ident(words[0]) && is_ident(words[1]) {
            out.push((words[0].to_string(), words[1].to_string()));
        }
    }
    out
}

/// Index of the `}` closing the `{` at `open`.
fn close_of(text: &str, open: usize) -> Option<usize> {
    let mut depth = 0i32;
    for (i, c) in text[open..].char_indices() {
        match c {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(open + i);
                }
            }
            _ => {}
        }
    }
    None
}

/// `k = K;` followed by `if (M op k) {` (or `if (k op M)`): (start of the assignment line, its indent, k, the
/// condition's span, M's span inside the text).
struct Site {
    line_start: usize,
    indent: String,
    left: (usize, usize),
    block_end: usize,
}

fn sites(text: &str, floats: &[String], names: &[String]) -> Vec<Site> {
    let mut out = vec![];
    let mut offset = 0;
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let mut starts = vec![];
    for l in &lines {
        starts.push(offset);
        offset += l.len();
    }
    for i in 0..lines.len().saturating_sub(1) {
        let a = lines[i].trim_end();
        let indent: String = a.chars().take_while(|c| *c == ' ' || *c == '\t').collect();
        let t = a.trim();
        let Some(eq) = t.find(" = ") else { continue };
        let k = &t[..eq];
        if !t.ends_with(';') || !floats.iter().any(|f| f == k) {
            continue;
        }
        let b = lines[i + 1].trim_end();
        let bt = b.trim();
        if !bt.starts_with("if (") || !bt.ends_with(") {") {
            continue;
        }
        let cond = &bt[4..bt.len() - 3];
        let cond_at = starts[i + 1] + (b.len() - bt.len()) + 4;
        for op in [" == ", " != ", " < ", " > ", " <= ", " >= "] {
            let Some(p) = cond.find(op) else { continue };
            let (l, r) = (cond[..p].trim(), cond[p + op.len()..].trim());
            // the memory read on the left, the constant's local on the right
            if r != k || l.is_empty() || names.iter().any(|n| n == l) || l.contains(" == ") || l.contains("&&") || l.contains("||") {
                continue;
            }
            let open = starts[i + 1] + b.len() - 1;
            let Some(end) = close_of(text, open) else { continue };
            out.push(Site { line_start: starts[i], indent: indent.clone(), left: (cond_at, cond_at + p), block_end: end });
            break;
        }
    }
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some((s, e)) = find(source, name) else { return vec![] };
    let src: String = source.iter().collect();
    let pre: String = source[..s].iter().collect();
    let text: String = source[s..e.min(source.len())].iter().collect();
    let post: String = source[e.min(source.len())..].iter().collect();
    let Some(open) = text.find('{') else { return vec![] };
    let decls = locals(&text[open..]);
    let floats: Vec<String> = decls.iter().filter(|(t, _)| FLOATS.contains(&t.as_str())).map(|(_, n)| n.clone()).collect();
    if floats.len() < 2 {
        return vec![];
    }
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    let names: Vec<String> = decls.iter().map(|(_, n)| n.clone()).collect();
    for site in sites(&text, &floats, &names) {
        let left = text[site.left.0..site.left.1].to_string();
        // dead holders: not mentioned before the site, first mention after the guarded block is `h = `
        let mut holders: Vec<(usize, String)> = vec![];
        for h in &floats {
            let at = mentions(&text, h);
            let decl = at.first().copied().unwrap_or(0);
            let used: Vec<usize> = at.into_iter().filter(|&p| p != decl).collect();
            if used.is_empty() || used.iter().any(|&p| p < site.block_end) || left.contains(h.as_str()) {
                continue;
            }
            let first = used[0];
            if !text[first + h.len()..].trim_start().starts_with("= ") {
                continue;
            }
            holders.push((first, h.clone()));
        }
        // the farthest first: it is the least likely to share a register with anything near the site
        holders.sort_by(|a, b| b.0.cmp(&a.0));
        for (_, h) in holders.into_iter().take(LIMIT) {
            let mut child = String::new();
            child.push_str(&text[..site.line_start]);
            child.push_str(&format!("{}{} = {};\n", site.indent, h, left));
            child.push_str(&text[site.line_start..site.left.0]);
            child.push_str(&h);
            child.push_str(&text[site.left.1..]);
            let whole = format!("{pre}{child}{post}");
            if whole != src {
                out.push((cs(FAMILY), cs(&whole)));
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "compare_operand_holder.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "extern f32 G;\nvoid f(void) {\n    f32 k;\n    f32 a;\n    f32 b;\n    g();\n    k = *(f32 *)0x218178;\n    if (G == k) {\n        h();\n    }\n    G = k;\n    a = *(f32 *)0x10;\n    b = a;\n    use(b);\n}\n";

    fn kids(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    #[test]
    fn reads_the_compared_global_into_a_dead_local_first() {
        let k = kids(SRC);
        assert_eq!(k.len(), 2, "{k:?}");
        // `b` is first set farther away: offered first
        assert!(k[0].contains("    b = G;\n    k = *(f32 *)0x218178;\n    if (b == k) {"), "{}", k[0]);
        assert!(k[1].contains("    a = G;\n    k = *(f32 *)0x218178;\n    if (a == k) {"), "{}", k[1]);
    }

    #[test]
    fn a_holder_used_before_or_read_first_is_not_offered() {
        // `b` is read before it is set after the block: not dead there
        let src = SRC.replace("    b = a;\n    use(b);\n", "    use(b);\n    b = a;\n");
        assert_eq!(kids(&src).len(), 1);
        let src = SRC.replace("    g();\n", "    g(a);\n");
        assert!(kids(&src).iter().all(|k| !k.contains("a = G;")));
    }

    #[test]
    fn a_plain_local_compare_is_left_alone() {
        let src = SRC.replace("if (G == k)", "if (b == k)");
        assert!(kids(&src).is_empty());
    }
}
