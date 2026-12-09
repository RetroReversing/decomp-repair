//! cursor_head_alias_arms: a local cursor whose step opens both arms of a branch (`if (c) { CMD(g++, A); .. } else
//! { CMD(g++, B); .. }`), stepped once before the branch and written through a copy taken where the cursor is
//! declared: `T *g = E; T *g_head = g; .. g++; if (c) { CMD(g_head, A); .. } else { CMD(g_head, B); .. }`.
//!
//! The program is the same: the copy still holds the cursor's value when the arms read it (nothing steps the cursor
//! between its declaration and the branch, and no loop starts in between), and the step moves ahead of a test that
//! does not read the cursor. What changes is where the compiler keeps the first command's address. Written in each
//! arm, the address is a copy each arm makes for itself after the branch; written as a copy at the declaration, it is
//! one value made in the block before the first test, and reorg can put that copy into the delay slot of the first
//! branch above it (the target's `beqz $t8, ..; addu $a1, $s0, $zero`), with the shared step in the inner test's slot.
//!
//! Why (SN64 GCC 2.8.1 `-O2 -mfp64 -mno-check-zero-division`, a 564-instruction N64 mesh drawer that loads each face
//! group's texture through a display-list cursor `g` and reloads only the image when the previous texture had the
//! same size): the target fills `beqz prev` with `addu $a1, $s0, $zero` and `bne type, 1` with `addiu $s0, $s0, 8`,
//! and both texture-type arms store their first command through `$a1`. Rewritten from the assembly with the commands
//! in each arm, fast_judge gave 675; `T *p = g++;` at the head of the outer arm 340; the copy taken next to the
//! cursor's declaration with the step before the inner test, 0 (byte-identical). The copy declared right before the
//! outer `if` also gave 0; stepping the cursor after the first command in each arm instead (`CMD(p, A); g++;`) gave
//! 1425. The reorg account (fill_simple_delay_slots takes an insn from before the branch; an insn after a jump is out
//! of reach) is read from that function's dumps and reorg.c, not from a controlled test.
//!
//! Offered for each braced block whose first statement is an `if (...) { .. } else { .. }` whose arms both open with
//! a statement naming a local cursor exactly once, as `g++`, when the cursor is declared with an initialiser
//! (`T *g = E;`) earlier in the function, is not assigned, stepped or address-taken between that declaration and the
//! block, the test does not name it, and no loop keyword lies between the declaration and the block.
use super::csource::find;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "cursor_head_alias_arms",
    families: &["cursor_head_alias_arms"],
    needs: &["source", "name"],
    order: 100,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "cursor_head_alias_arms";
const LIMIT: usize = 6;

fn is_word(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_'
}

fn is_ident(t: &str) -> bool {
    !t.is_empty() && !t.starts_with(|c: char| c.is_ascii_digit()) && t.bytes().all(is_word)
}

/// Byte offsets of `word` in `text` at word boundaries, not as a member (`.word`, `->word`).
fn mentions(text: &str, word: &str) -> Vec<usize> {
    let b = text.as_bytes();
    text.match_indices(word)
        .map(|(s, _)| s)
        .filter(|&s| {
            let e = s + word.len();
            (s == 0 || !(is_word(b[s - 1]) || b[s - 1] == b'.' || (b[s - 1] == b'>' && s >= 2 && b[s - 2] == b'-')))
                && (e >= b.len() || !is_word(b[e]))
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

/// The offset of the bracket closing the one at `open` (`{`/`}` or `(`/`)`).
fn matching(text: &str, open: usize) -> Option<usize> {
    let b = text.as_bytes();
    let (o, c) = match b.get(open)? {
        b'{' => (b'{', b'}'),
        b'(' => (b'(', b')'),
        _ => return None,
    };
    let mut depth = 0i64;
    for (i, &ch) in b[open..].iter().enumerate() {
        if ch == o {
            depth += 1;
        } else if ch == c {
            depth -= 1;
            if depth == 0 {
                return Some(open + i);
            }
        }
    }
    None
}

fn skip_ws(text: &str, at: usize) -> usize {
    at + text[at..].len() - text[at..].trim_start().len()
}

/// `T *g = E;` on one line with one declarator: (type with its stars, name).
fn cursor_decl(line: &str) -> Option<(String, String)> {
    let body = line.trim().strip_suffix(';')?;
    let (lhs, rhs) = body.split_once('=')?;
    if rhs.starts_with('=') || rhs.trim().is_empty() || body.contains(',') || lhs.contains('(') {
        return None;
    }
    let lhs = lhs.trim_end();
    let star = lhs.rfind('*')?;
    let name = lhs[star + 1..].trim();
    let ty = lhs[..=star].trim();
    let first: String = ty.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
    if !is_ident(name) || first.is_empty() || ["return", "if", "while", "for", "do", "switch", "case", "goto", "else"].contains(&first.as_str())
    {
        return None;
    }
    if !ty.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '*' || c == ' ' || c == '\t') {
        return None;
    }
    Some((ty.to_string(), name.to_string()))
}

/// The first statement of the block opened at `open`: (start, end past its `;`).
fn first_statement(text: &str, open: usize, close: usize) -> Option<(usize, usize)> {
    let s = skip_ws(text, open + 1);
    if s >= close || matches!(text.as_bytes()[s], b'{' | b'}') {
        return None;
    }
    let mut depth = 0i64;
    for (i, &c) in text.as_bytes()[s..close].iter().enumerate() {
        match c {
            b'(' | b'{' => depth += 1,
            b')' | b'}' => depth -= 1,
            b';' if depth == 0 => return Some((s, s + i + 1)),
            _ => {}
        }
    }
    None
}

/// The statement's only mention of `g` is `g++`: the offset of that mention.
fn single_step(text: &str, (s, e): (usize, usize), g: &str) -> Option<usize> {
    let m: Vec<usize> = mentions(&text[s..e], g).into_iter().map(|p| p + s).collect();
    (m.len() == 1 && text[m[0] + g.len()..].trim_start().starts_with("++") && !text[..m[0]].trim_end().ends_with("++"))
        .then(|| m[0])
}

/// Whether `text` closes a block it did not open: the cursor's own block ended there.
fn leaves_block(text: &str) -> bool {
    let mut depth = 0i64;
    for c in text.bytes() {
        match c {
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth < 0 {
                    return true;
                }
            }
            _ => {}
        }
    }
    false
}

fn has_loop_keyword(text: &str) -> bool {
    ["for", "while", "do"].iter().any(|k| !mentions(text, k).is_empty())
}

fn fresh(text: &str, base: &str) -> String {
    let mut name = format!("{base}_head");
    let mut n = 2;
    while !mentions(text, &name).is_empty() {
        name = format!("{base}_head{n}");
        n += 1;
    }
    name
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Vec<char>)> {
    let Some((s, e)) = find(source, name) else { return vec![] };
    let e = e.min(source.len());
    let pre: String = source[..s].iter().collect();
    let text: String = source[s..e].iter().collect();
    let post: String = source[e..].iter().collect();
    let Some(body) = text.find('{') else { return vec![] };
    let mut out: Vec<(String, Vec<char>)> = vec![];
    let mut at = 0;
    for line in text.split_inclusive('\n') {
        let (ls, le) = (at, at + line.len());
        at = le;
        if ls < body || out.len() >= LIMIT {
            continue;
        }
        let Some((ty, g)) = cursor_decl(line) else { continue };
        // each `{` after the declaration whose first statement is an if/else with both arms opening on `g++`
        for (ob, _) in text[le..].match_indices('{').map(|(p, m)| (p + le, m)) {
            if out.len() >= LIMIT {
                break;
            }
            let between = &text[le..ob];
            let untouched = mentions(between, &g).into_iter().all(|p| is_read(between, p, g.len()));
            if !untouched || has_loop_keyword(between) || leaves_block(between) {
                break;
            }
            let Some(cb) = matching(&text, ob) else { continue };
            let i = skip_ws(&text, ob + 1);
            if !text[i..].starts_with("if") || text.as_bytes().get(i + 2).is_some_and(|&c| is_word(c)) {
                continue;
            }
            let po = skip_ws(&text, i + 2);
            if text.as_bytes().get(po) != Some(&b'(') {
                continue;
            }
            let Some(pc) = matching(&text, po) else { continue };
            if !mentions(&text[po..pc], &g).is_empty() {
                continue;
            }
            let to = skip_ws(&text, pc + 1);
            if text.as_bytes().get(to) != Some(&b'{') {
                continue;
            }
            let Some(tc) = matching(&text, to) else { continue };
            let el = skip_ws(&text, tc + 1);
            if !text[el..].starts_with("else") || text.as_bytes().get(el + 4).is_some_and(|&c| is_word(c)) {
                continue;
            }
            let eo = skip_ws(&text, el + 4);
            if text.as_bytes().get(eo) != Some(&b'{') {
                continue;
            }
            let Some(ec) = matching(&text, eo) else { continue };
            if ec > cb {
                continue;
            }
            let (Some(a), Some(b)) = (first_statement(&text, to, tc), first_statement(&text, eo, ec)) else { continue };
            let (Some(sa), Some(sb)) = (single_step(&text, a, &g), single_step(&text, b, &g)) else { continue };
            let alias = fresh(&text, &g);
            let step_end = |p: usize| p + g.len() + (text[p + g.len()..].len() - text[p + g.len()..].trim_start().len()) + 2;
            let line_start = text[..i].rfind('\n').map_or(0, |p| p + 1);
            let indent = if text[line_start..i].trim().is_empty() { &text[line_start..i] } else { "" };
            let decl_indent: String = line.chars().take_while(|c| *c == ' ' || *c == '\t').collect();
            let mut child = String::with_capacity(text.len() + 64);
            child.push_str(&text[..le]);
            let stars = ty.chars().rev().take_while(|c| *c == '*' || c.is_whitespace()).filter(|c| *c == '*').count();
            let base = ty.trim_end_matches(|c: char| c == '*' || c.is_whitespace());
            child.push_str(&format!("{decl_indent}{base} {}{alias} = {g};\n", "*".repeat(stars)));
            child.push_str(&text[le..i]);
            if indent.is_empty() {
                child.push_str(&format!("{g}++; "));
            } else {
                child.push_str(&format!("{g}++;\n{indent}"));
            }
            child.push_str(&text[i..sa]);
            child.push_str(&alias);
            child.push_str(&text[step_end(sa)..sb]);
            child.push_str(&alias);
            child.push_str(&text[step_end(sb)..]);
            let child = cs(&format!("{pre}{child}{post}"));
            if child != source && !out.iter().any(|(_, t)| *t == child) {
                out.push((FAMILY.to_string(), child));
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "cursor_head_alias_arms.variants" => {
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
        variants(&cs(src), &cs("func")).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    const SRC: &str = "#define CMD(pkt, a, b) { G *_g = (pkt); _g->w0 = (a); _g->w1 = (b); }\n\
G *func(G *gfx, T *t, T *prev) {\n    G *g = gfx;\n    s32 n;\n\n    if (prev != NULL && t->w == prev->w) {\n        if (t->type == 1) {\n            CMD(g++, 0xFD180000, t->image);\n            CMD(g++, 0xE6000000, 0);\n        } else {\n            CMD(g++, 0xFD100000, t->image);\n            CMD(g++, 0xE7000000, 0);\n        }\n    } else {\n        CMD(g++, 0xF5000000, 0);\n    }\n    return g;\n}\n";

    #[test]
    fn steps_before_the_test_and_writes_the_first_command_through_a_copy() {
        let got = kids(SRC);
        assert_eq!(got.len(), 1, "{got:?}");
        let want = "    G *g = gfx;\n    G *g_head = g;\n    s32 n;\n\n    if (prev != NULL && t->w == prev->w) {\n        g++;\n        if (t->type == 1) {\n            CMD(g_head, 0xFD180000, t->image);\n            CMD(g++, 0xE6000000, 0);\n        } else {\n            CMD(g_head, 0xFD100000, t->image);\n            CMD(g++, 0xE7000000, 0);\n        }\n";
        assert!(got[0].contains(want), "{}", got[0]);
    }

    #[test]
    fn left_alone() {
        // the cursor stepped before the block, read by the test, named twice in an arm's first statement,
        // an arm that does not open on the step, no else, a loop in between
        assert!(kids(&SRC.replace("    s32 n;\n", "    s32 n;\n    g++;\n")).is_empty());
        assert!(kids(&SRC.replace("t->type == 1", "g->w0 == 1")).is_empty());
        assert!(kids(&SRC.replace("CMD(g++, 0xFD100000, t->image);", "CMD(g++, 0xFD100000, g);")).is_empty());
        assert!(kids(&SRC.replace("CMD(g++, 0xFD100000, t->image);", "n = 1;")).is_empty());
        assert!(kids(&SRC.replace("    s32 n;\n\n", "    s32 n;\n\n    while (n) n--;\n")).is_empty());
        let no_else = SRC.replace(
            "        } else {\n            CMD(g++, 0xFD100000, t->image);\n            CMD(g++, 0xE7000000, 0);\n        }\n",
            "        }\n",
        );
        assert!(kids(&no_else).is_empty());
    }
}
