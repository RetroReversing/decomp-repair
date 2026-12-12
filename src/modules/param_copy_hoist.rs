//! Rust-only repair: a local's copy of a parameter (`p = arg1;`) written before the function's first call.
//!
//! An SN64 GCC 2.7.2 file loader (181 instructions) keeps the destination parameter in `$s2` and a copy of it in `$s3`
//! that the loading half uses, made in the delay slot of the branch after the first call. Written where m2c's reading
//! suggests, after the call's failure test, the copy is made in the block that starts at that test's label: cse sees
//! `p` equal to the parameter there and writes the parameter in its place (the older, longer-lived register stays the
//! class's first, a hypothesis from cse.c `make_regs_eqv`), so one register and every `$s3` row were gone (1325). Made
//! before the call, the copy is live out of the first block and the blocks after the test read `p` itself: 1325 -> 445.
//! The scheduler and reorg still put the `move` where the target has it.
//!
//! Each top-level `LOCAL = PARAM;` that comes after a statement with a call, whose local is not read before it and whose
//! parameter is not assigned before it, is moved above the first top-level statement that makes a call.
use super::csource::{blank, find};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "param_copy_hoist",
    families: &["param_copy_hoist"],
    needs: &["source", "name"],
    order: 1000,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "param_copy_hoist";
const KEYWORDS: [&str; 8] = ["if", "while", "for", "switch", "return", "sizeof", "do", "else"];

fn is_ident_char(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_'
}

/// Whole-word occurrences of `word` in `text`.
pub(crate) fn word_at(text: &str, word: &str) -> Vec<usize> {
    let b = text.as_bytes();
    let mut out = vec![];
    let mut from = 0;
    while let Some(i) = text[from..].find(word) {
        let at = from + i;
        let end = at + word.len();
        if (at == 0 || !is_ident_char(b[at - 1])) && (end >= b.len() || !is_ident_char(b[end])) {
            out.push(at);
        }
        from = at + word.len().max(1);
    }
    out
}

/// The identifiers immediately followed by `(` that are calls (not keywords).
fn has_call(line: &str) -> bool {
    let b = line.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if is_ident_char(b[i]) && (i == 0 || !is_ident_char(b[i - 1])) && !b[i].is_ascii_digit() {
            let s = i;
            while i < b.len() && is_ident_char(b[i]) {
                i += 1;
            }
            let word = &line[s..i];
            let mut j = i;
            while j < b.len() && (b[j] == b' ' || b[j] == b'\t') {
                j += 1;
            }
            if j < b.len() && b[j] == b'(' && !KEYWORDS.contains(&word) {
                return true;
            }
        } else {
            i += 1;
        }
    }
    false
}

/// (start of the body after `{`, end at its `}`), the parameter names, in `clean` (comments and strings blanked).
pub(crate) fn body_and_params(clean: &str, start: usize, end: usize) -> Option<(usize, usize, Vec<String>)> {
    let text = &clean[start..end];
    let open = text.find('{')? + start;
    let head = &clean[start..open];
    let lp = head.find('(')?;
    let rp = head.rfind(')')?;
    if rp <= lp {
        return None;
    }
    let params: Vec<String> = head[lp + 1..rp]
        .split(',')
        .filter_map(|p| {
            let p = p.trim().trim_end_matches(']').trim_end_matches('[');
            let name: String = p.chars().rev().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
            let name: String = name.chars().rev().collect();
            (!name.is_empty() && name != "void").then_some(name)
        })
        .collect();
    let close = clean[..end].rfind('}')?;
    (close > open).then_some((open + 1, close, params))
}

/// Byte spans of the body's lines with the brace depth at each line's start (1 = the function's own block).
pub(crate) fn lines_with_depth(clean: &str, from: usize, to: usize) -> Vec<(usize, usize, i32)> {
    let mut out = vec![];
    let mut depth = 1;
    let mut at = from;
    for line in clean[from..to].split_inclusive('\n') {
        let end = at + line.len();
        out.push((at, end, depth));
        for c in line.bytes() {
            if c == b'{' {
                depth += 1;
            } else if c == b'}' {
                depth -= 1;
            }
        }
        at = end;
    }
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    if !source.iter().all(|c| c.is_ascii()) {
        return vec![];
    }
    let Some((a, b)) = find(source, name) else { return vec![] };
    let text: String = source.iter().collect();
    let clean: String = blank(source).iter().collect();
    let Some((open, close, params)) = body_and_params(&clean, a, b) else { return vec![] };
    let lines = lines_with_depth(&clean, open, close);
    let Some(&(first_call, _, _)) = lines.iter().find(|(s, e, d)| *d == 1 && has_call(&clean[*s..*e])) else {
        return vec![];
    };
    let mut out = vec![];
    for &(s, e, d) in &lines {
        if d != 1 || s <= first_call {
            continue;
        }
        let line = clean[s..e].trim();
        let Some((local, param)) = line.strip_suffix(';').and_then(|l| l.split_once('=')) else { continue };
        let (local, param) = (local.trim(), param.trim());
        if !params.iter().any(|p| p == param) || params.iter().any(|p| p == local) {
            continue;
        }
        if local.is_empty() || !local.bytes().all(is_ident_char) || local.as_bytes()[0].is_ascii_digit() {
            continue;
        }
        // the local is declared in the body and not otherwise named before the copy; the parameter is not assigned before it
        let before = &clean[open..s];
        let declared = word_at(before, local).iter().any(|&at| {
            let line_start = before[..at].rfind('\n').map_or(0, |i| i + 1);
            let decl = before[line_start..at].trim();
            !decl.is_empty() && decl.split_whitespace().all(|w| w.bytes().all(|c| is_ident_char(c) || c == b'*'))
        });
        let used = word_at(&clean[first_call..s], local).len();
        let assigned = word_at(before, param).iter().any(|&at| {
            let rest = before[at + param.len()..].trim_start();
            (rest.starts_with('=') && !rest.starts_with("==")) || rest.starts_with("++") || rest.starts_with("+=")
                || rest.starts_with("-=") || rest.starts_with("--")
        });
        if !declared || used != 0 || assigned {
            continue;
        }
        let statement = &text[s..e];
        let mut child = String::with_capacity(text.len());
        child.push_str(&text[..first_call]);
        child.push_str(statement);
        child.push_str(&text[first_call..s]);
        child.push_str(&text[e..]);
        out.push((cs(FAMILY), child.chars().collect()));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "param_copy_hoist.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    const LOADER: &str = "s32 f(u8 *name, u8 *arg1) {\n    s32 len;\n    u8 *p;\n\n    if (find(name, &len) == -1) {\n        for (;;) { }\n    }\n    p = arg1;\n    if ((s32)p == ((s32)p & ~7)) {\n        load(p, len);\n    }\n    return arg1[0] + len;\n}\n";

    #[test]
    fn the_copy_moves_above_the_first_call() {
        let r = run(LOADER);
        assert_eq!(r.len(), 1);
        assert!(r[0].contains("    u8 *p;\n\n    p = arg1;\n    if (find(name, &len) == -1) {"));
        assert_eq!(r[0].matches("p = arg1;").count(), 1);
    }

    #[test]
    fn nothing_when_already_first_or_the_parameter_changed() {
        let early = LOADER.replace("    p = arg1;\n    if ((s32)p", "    if ((s32)p").replace("    if (find(", "    p = arg1;\n    if (find(");
        assert!(run(&early).is_empty());
        let changed = LOADER.replace("        for (;;) { }\n", "        arg1 = 0;\n");
        assert!(run(&changed).is_empty());
        let read = LOADER.replace("    if (find(name, &len) == -1) {", "    if (find(name, &len) == -1 || p) {");
        assert!(run(&read).is_empty());
    }
}
