//! A long-lived local that is loaded from a plain memory read (`buf = G.buf;`) after an earlier statement already
//! read the same thing directly (`write(G.buf, n, 1);`): the earlier read is written through the local too,
//! `buf = G.buf; write(buf, n, 1); ... buf = G.buf;`, the second load kept.
//!
//! Why (traced in the compiler's dumps, KMC GCC 2.7.2 -O2): the instructions do not change, because combine folds the
//! new copy `buf = mem; $a0 = buf` back into `$a0 = mem` once `buf` dies there. But flow counted the local's references
//! before combine ran, and combine never takes them back, so the local gains two references (a set and a use) and
//! almost no live length. global.c orders pseudos by `floor_log2(refs) * refs / live`; two references more lift a
//! value live across both of a function's loops (7 refs over 103 insns, 0.136) above a loop's strength-reduced
//! counter (7 over 55, 0.255), so the local is coloured first and takes the lower callee-saved register the target
//! gives it. No other spelling moves that priority without changing the code: the rows are register swaps only.
//!
//! Case: a 243-instruction N64 score screen (KMC GCC 2.7.2 -O2 -g) whose text buffer pointer and the second loop's
//! x-coordinate counter had `$s6`/`$s7` swapped; this rewrite of the first `writeDecimalInt(G.buf, ...)` was the only
//! difference left (45 -> 0). 1,147 children of the library's other families left it at 45.
use super::csource::find;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "early_read_local_load",
    families: &["early_read_local_load"],
    needs: &["source", "name"],
    order: 200,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "early_read_local_load";
/// Children per function: one per (local, earlier statement) pair, nearest statement first.
const LIMIT: usize = 6;

fn ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn is_ident(s: &str) -> bool {
    let mut chars = s.chars();
    matches!(chars.next(), Some(c) if c.is_ascii_alphabetic() || c == '_') && chars.all(ident_char)
}

const KEYWORDS: &[&str] = &[
    "return", "break", "continue", "goto", "if", "else", "for", "while", "do", "switch", "case", "default", "sizeof",
];

/// The local a declaration line declares (`s8 *buf;`, `register s32 n;`), one declarator and no initializer.
fn declared(line: &str) -> Option<String> {
    let t = line.trim();
    let t = t.strip_suffix(';')?;
    if t.contains(['=', '(', ')', '[', ',', '{', '}']) {
        return None;
    }
    let words: Vec<&str> = t.split(|c: char| c.is_whitespace() || c == '*').filter(|w| !w.is_empty()).collect();
    if words.len() < 2 || KEYWORDS.contains(&words[0]) || words.iter().any(|w| !is_ident(w)) {
        return None;
    }
    Some(words[words.len() - 1].to_string())
}

/// A read with no side effects and no call: identifiers joined by `.`, `->` and `[index]` of identifiers or numbers.
fn plain_read(e: &str) -> bool {
    let e = e.trim();
    if e.is_empty() || !e.contains(['.', '[']) && !e.contains("->") {
        return false;
    }
    let allowed = |c: char| ident_char(c) || matches!(c, '.' | '[' | ']' | ' ' | '-' | '>');
    if !e.chars().all(allowed) || e.contains("--") {
        return false;
    }
    // Every `-` must start `->`, every `>` must end one.
    let b: Vec<char> = e.chars().collect();
    for (i, &c) in b.iter().enumerate() {
        if c == '-' && b.get(i + 1) != Some(&'>') || c == '>' && (i == 0 || b[i - 1] != '-') {
            return false;
        }
    }
    matches!(b.first(), Some(c) if c.is_ascii_alphabetic() || *c == '_')
}

/// Positions of `e` in `line` as a whole read: not part of a longer name or member chain, not the target of an
/// assignment, increment or `&`.
fn reads(line: &str, e: &str) -> Vec<usize> {
    let mut found = vec![];
    let mut from = 0;
    while let Some(off) = line[from..].find(e) {
        let at = from + off;
        from = at + e.len();
        let before = line[..at].trim_end();
        let after = line[at + e.len()..].trim_start();
        let bad_before = line[..at].chars().last().is_some_and(|c| ident_char(c) || c == '.' || c == '>')
            || before.ends_with('&') && !before.ends_with("&&")
            || before.ends_with("++")
            || before.ends_with("--");
        let next = line[at + e.len()..].chars().next();
        let bad_after = next.is_some_and(|c| ident_char(c) || matches!(c, '.' | '[' | '('))
            || line[at + e.len()..].starts_with("->")
            || after.starts_with("++")
            || after.starts_with("--")
            || (after.starts_with('=') && !after.starts_with("=="))
            || ["+=", "-=", "*=", "/=", "%=", "&=", "|=", "^=", "<<=", ">>="].iter().any(|op| after.starts_with(op));
        if !bad_before && !bad_after {
            found.push(at);
        }
    }
    found
}

fn mentions(line: &str, name: &str) -> bool {
    let mut from = 0;
    while let Some(off) = line[from..].find(name) {
        let at = from + off;
        from = at + name.len();
        let pre = line[..at].chars().last();
        let post = line[at + name.len()..].chars().next();
        if !pre.is_some_and(|c| ident_char(c) || c == '.' || c == '>') && !post.is_some_and(ident_char) {
            return true;
        }
    }
    false
}

/// A statement a load can go in front of: one line, ending in `;`, not a declaration or control keyword line.
fn simple_statement(line: &str) -> bool {
    let t = line.trim();
    let first: String = t.chars().take_while(|&c| ident_char(c)).collect();
    t.ends_with(';') && !t.starts_with('}') && !KEYWORDS.contains(&first.as_str()) && !t.contains('{')
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some((fs, fe)) = find(source, name) else {
        return vec![];
    };
    let src: String = source.iter().collect();
    let fs_b = source[..fs].iter().collect::<String>().len();
    let fe_b = fs_b + source[fs..fe].iter().collect::<String>().len();
    let body = &src[fs_b..fe_b];
    let Some(open) = body.find('{') else {
        return vec![];
    };
    let head_end = body[open..].find('\n').map_or(body.len(), |p| open + p + 1);
    let lines: Vec<&str> = body[head_end..].split_inclusive('\n').collect();

    // The function's own locals: the declaration lines before the first statement.
    let mut locals: Vec<String> = vec![];
    let mut first_stmt = lines.len();
    for (i, line) in lines.iter().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        match declared(line) {
            Some(n) => locals.push(n),
            None => {
                first_stmt = i;
                break;
            }
        }
    }

    let mut out: Vec<(usize, Vec<char>)> = vec![];
    for local in &locals {
        // Its first mention after the declarations must be a plain load `local = READ;`.
        let Some(load) = (first_stmt..lines.len()).find(|&i| mentions(lines[i], local)) else {
            continue;
        };
        let t = lines[load].trim();
        let Some(rhs) = t.strip_prefix(local.as_str()).map(str::trim_start).and_then(|r| r.strip_prefix('=')) else {
            continue;
        };
        if rhs.starts_with('=') {
            continue;
        }
        let Some(expr) = rhs.trim().strip_suffix(';').map(str::trim) else {
            continue;
        };
        if !plain_read(expr) || mentions(expr, local) {
            continue;
        }
        // An earlier statement that reads the same thing exactly once, nearest first.
        for j in (first_stmt..load).rev() {
            let line = lines[j];
            if !simple_statement(line) {
                continue;
            }
            let at = reads(line, expr);
            if at.len() != 1 || line.matches(expr).count() != 1 {
                continue;
            }
            let indent: String = line.chars().take_while(|c| c.is_whitespace()).collect();
            let mut text = String::new();
            text.push_str(&src[..fs_b]);
            text.push_str(&body[..head_end]);
            for (k, l) in lines.iter().enumerate() {
                if k == j {
                    text.push_str(&format!("{indent}{local} = {expr};\n"));
                    text.push_str(&l[..at[0]]);
                    text.push_str(local);
                    text.push_str(&l[at[0] + expr.len()..]);
                } else {
                    text.push_str(l);
                }
            }
            text.push_str(&src[fe_b..]);
            out.push((load - j, text.chars().collect()));
        }
    }
    out.sort_by_key(|(d, _)| *d);
    out.into_iter().take(LIMIT).map(|(_, t)| (cs(FAMILY), t)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "early_read_local_load.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    // The measured case's shape: the buffer pointer read directly for the first call, then loaded into a local
    // that both loops use.
    const SRC: &str = "typedef struct { s8 *buf; s32 x; } Label;\nextern Label G;\ns8 *w(s8 *, s32, s32);\nvoid h(void *);\n\
void f(void) {\n    s8 *buf;\n    s32 k;\n\n    w(G.buf, 7, 1);\n    G.x = 0xB6;\n    h(&G);\n    buf = G.buf;\n\
    for (k = 0; k < 9; k++) {\n        w(buf, k, 0);\n    }\n    w(buf, 9, 0);\n}\n";

    #[test]
    fn the_earlier_read_goes_through_the_local() {
        let out = texts(SRC);
        assert_eq!(out.len(), 1, "{out:?}");
        let t = &out[0];
        assert!(t.contains("\n    buf = G.buf;\n    w(buf, 7, 1);\n    G.x = 0xB6;\n    h(&G);\n    buf = G.buf;\n"), "{t}");
        assert!(t.starts_with("typedef struct"), "{t}");
    }

    #[test]
    fn no_child_when_the_local_is_used_first_or_the_read_is_written() {
        // The local already holds something before the load: putting the read in it first would clobber nothing,
        // but its first mention is not a load, so the rewrite does not apply.
        let used = "void f(void) {\n    s8 *buf;\n\n    buf = 0;\n    w(G.buf, 7, 1);\n    buf = G.buf;\n    w(buf, 1, 0);\n}\n";
        assert!(texts(used).is_empty());
        // The earlier statement writes the field: that is not a read.
        let written = "void f(void) {\n    s8 *buf;\n\n    G.buf = 0;\n    buf = G.buf;\n    w(buf, 1, 0);\n}\n";
        assert!(texts(written).is_empty());
        // A load through a call is not a plain read.
        let call = "void f(void) {\n    s32 n;\n\n    w(g().n, 1, 0);\n    n = g().n;\n    w(0, n, 0);\n}\n";
        assert!(texts(call).is_empty());
        // A longer member chain that only starts with the read is a different read.
        let chain = "void f(void) {\n    s8 *buf;\n\n    w(G.buf.p, 7, 1);\n    buf = G.buf;\n    w(buf, 1, 0);\n}\n";
        assert!(texts(chain).is_empty());
    }

    #[test]
    fn nearest_statement_first_and_capped() {
        let src = "void f(void) {\n    s32 n;\n\n    w(0, G.n, 1);\n    w(0, G.n, 2);\n    n = G.n;\n    w(0, n, 3);\n}\n";
        let out = texts(src);
        assert_eq!(out.len(), 2, "{out:?}");
        assert!(out[0].contains("    w(0, G.n, 1);\n    n = G.n;\n    w(0, n, 2);\n    n = G.n;\n"), "{}", out[0]);
        assert!(out[1].contains("    n = G.n;\n    w(0, n, 1);\n    w(0, G.n, 2);\n"), "{}", out[1]);
    }
}
