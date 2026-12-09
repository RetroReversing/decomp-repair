//! symbol_pointer_into_loop: a pointer local set to a global's address just before a loop and used only inside it
//! (`col = (char *)&D_8007B370; for (...) { ... col[1] ... D_8007B370 ... }`), set again as the loop body's first
//! statement instead, when the body also reads that global by name.
//!
//! GCC (MIPS, split addresses) builds `&SYM` as a `%hi` pseudo and a `%lo` sum. Set before the loop, the `%hi` pseudo
//! dies there and the body's own read of `SYM` builds another `%hi` inside the loop. Set inside the body, cse shares
//! one `%hi` between the pointer and the read; loop.c hoists both to the preheader and the `%hi` stays live in a saved
//! register for the read (`lui $s3, %hi(SYM); addiu $s2, $s3, %lo(SYM)` before the loop, `lbu $v0, %lo(SYM)($s3)` in
//! it). An SN64 GCC 2.8.1 effect handler's particle loop (1387 instructions, `-O2 -mfp64`) needed exactly that: the
//! pre-state scored 4625 in fast_judge, the function 0 with it (the app's judge saved the match). Observed on one
//! function; the cse/loop.c account is read from the dumps of that function, not from a controlled test.
//!
//! Offered when the set is followed, in its block, only by plain statements that don't mention the local and then by
//! a `for`/`while`/`do` loop with a braced body; every other mention of the local is a read inside that body; the body
//! names the global itself.
use super::csource::find;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "symbol_pointer_into_loop",
    families: &["symbol_pointer_into_loop"],
    needs: &["source", "name"],
    order: 100,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "symbol_pointer_into_loop";
const LIMIT: usize = 6;

fn is_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn is_ident(t: &str) -> bool {
    !t.is_empty() && !t.starts_with(|c: char| c.is_ascii_digit()) && t.chars().all(is_word)
}

/// Byte offsets of `word` in `text` at word boundaries.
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
        (Some('<'), Some('<')) | (Some('>'), Some('>')) => !after[2..].starts_with('='),
        _ => true,
    }
}

/// `P = (T *)&SYM;` or `P = &SYM;`: (P, SYM).
fn symbol_set(line: &str) -> Option<(String, String)> {
    let body = line.trim().strip_suffix(';')?;
    let (lhs, rhs) = body.split_once('=')?;
    let p = lhs.trim();
    if !is_ident(p) || rhs.starts_with('=') {
        return None;
    }
    let mut r = rhs.trim();
    if r.starts_with('(') {
        let close = r.find(')')?;
        if !r[1..close].contains('*') {
            return None;
        }
        r = r[close + 1..].trim_start();
    }
    let sym = r.strip_prefix('&')?.trim();
    is_ident(sym).then(|| (p.to_string(), sym.to_string()))
}

fn loop_head(line: &str) -> bool {
    let t = line.trim();
    (t.starts_with("for (") || t.starts_with("for(") || t.starts_with("while (") || t.starts_with("while(") || t == "do {")
        && t.ends_with('{')
}

fn matching_close(text: &str, open: usize) -> Option<usize> {
    let mut depth = 0i64;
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

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Vec<char>)> {
    let Some((s, e)) = find(source, name) else { return vec![] };
    let e = e.min(source.len());
    let pre: String = source[..s].iter().collect();
    let text: String = source[s..e].iter().collect();
    let post: String = source[e..].iter().collect();
    // line spans of the function's text
    let mut lines: Vec<(usize, usize)> = vec![];
    let mut at = 0;
    for line in text.split_inclusive('\n') {
        lines.push((at, at + line.len()));
        at += line.len();
    }
    let mut out: Vec<(String, Vec<char>)> = vec![];
    for (k, &(ls, le)) in lines.iter().enumerate() {
        let Some((p, sym)) = symbol_set(&text[ls..le]) else { continue };
        // plain statements that don't mention P, then the loop's head
        let mut head = None;
        for &(hs, he) in &lines[k + 1..] {
            let line = &text[hs..he];
            if loop_head(line) {
                head = Some((hs, he));
                break;
            }
            let t = line.trim();
            if t.is_empty() {
                continue;
            }
            if !t.ends_with(';') || t.contains('{') || t.contains('}') || !mentions(line, &p).is_empty() {
                break;
            }
        }
        let Some((hs, he)) = head else { continue };
        if !mentions(&text[hs..he], &p).is_empty() {
            continue;
        }
        let open = hs + text[hs..he].rfind('{').unwrap();
        let Some(close) = matching_close(&text, open) else { continue };
        // every other mention of P (after its declaration) is a read in the body
        // (a declaration line, `T *p;`, is not a use)
        let line_of = |m: usize| lines.iter().find(|&&(a, b)| (a..b).contains(&m)).map_or("", |&(a, b)| text[a..b].trim());
        let declaration = |m: usize| {
            let l = line_of(m);
            !l.starts_with("return") && !l.contains('=') && !l.contains('(') && l.ends_with(&format!("{p};")) && l.len() > p.len() + 1
        };
        let others: Vec<usize> = mentions(&text, &p).into_iter().filter(|&m| !(ls..le).contains(&m) && !declaration(m)).collect();
        if others.is_empty() || others.iter().any(|&m| m <= open || m >= close || !is_read(&text, m, p.len())) {
            continue;
        }
        let body = &text[open + 1..close];
        if mentions(body, &sym).is_empty() {
            continue;
        }
        let indent: String = body
            .split('\n')
            .skip(1)
            .find(|l| !l.trim().is_empty())
            .map(|l| l.chars().take_while(|c| c.is_whitespace()).collect())
            .unwrap_or_default();
        let set = text[ls..le].trim().to_string();
        let child = format!("{}{}\n{indent}{set}{}", &text[..ls], &text[le..=open], &text[open + 1..]);
        let whole = format!("{pre}{child}{post}");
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
        "symbol_pointer_into_loop.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kids(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    const SRC: &str = "void f(P *p) {\n    s32 i;\n    char *col;\n\n    i = 12;\n    col = (char *)&D_8007B370;\n    x = 64.0f;\n    for (; i > 0; i--, p++) {\n        col[3] = p->life;\n        g(D_8007B370, col[1], col[2], col[3]);\n    }\n}\n";

    #[test]
    fn the_set_moves_to_the_body_top() {
        let k = kids(SRC);
        assert_eq!(k.len(), 1, "{k:?}");
        assert_eq!(k[0], "void f(P *p) {\n    s32 i;\n    char *col;\n\n    i = 12;\n    x = 64.0f;\n    for (; i > 0; i--, p++) {\n        col = (char *)&D_8007B370;\n        col[3] = p->life;\n        g(D_8007B370, col[1], col[2], col[3]);\n    }\n}\n");
        // the plain `&SYM` form too
        assert!(kids(&SRC.replace("(char *)&D_8007B370;", "&D_8007B370;"))[0].contains("{\n        col = &D_8007B370;\n"));
    }

    #[test]
    fn left_alone() {
        // the body never names the global
        assert!(kids(&SRC.replace("g(D_8007B370, ", "g(0, ")).is_empty());
        // the pointer is read after the loop, stepped in it, or read between the set and the loop
        assert!(kids(&SRC.replace("    }\n}\n", "    }\n    h(col);\n}\n")).is_empty());
        assert!(kids(&SRC.replace("col[3] = p->life;", "col++;")).is_empty());
        assert!(kids(&SRC.replace("x = 64.0f;", "x = col[0];")).is_empty());
        // something other than plain statements before the loop
        assert!(kids(&SRC.replace("    x = 64.0f;\n", "    if (x) {\n        y = 1;\n    }\n")).is_empty());
    }
}
