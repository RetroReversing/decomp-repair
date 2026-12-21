//! Rust-only repair: a plain (non-`register`) integer local that only carries a value into the next `if`'s test,
//! `int t; ... t = a % 2; if ((t == 0) && ...)`, written as the test itself, `if (!(a % 2) && ...)`, with the frame
//! home the local had given to the array declared right after it (`u8 buf[4]` -> `u8 buf[8]`).
//!
//! IDO 5.3 `-O1` (one function, a hypothesis read from the output; IDO's source is not public): at `-O1` every plain
//! local lives in its frame home, so `t = a % 2;` stores the remainder (`sw $t1, 0x60($sp)` in the branch's delay
//! slot) where the target has a `nop`: the target's remainder was never a variable. Inlined as `(a % 2) == 0` the
//! front end folds the test to `andi`/`bnez` and the remainder's `bgez`/`beqz`/`addiu -2` sequence goes (765 on a
//! 230-instruction N64 menu-text function, from 205); `!(a % 2)` keeps the full signed remainder and tests it with
//! `bnez`, as the target does. Dropping the local also moves every later local's home 4 bytes up: m2c had sized the
//! string buffer declared after it to the gap it saw (`u8 sp5C[0x4]`, the buffer really 8 bytes up to the local's
//! slot), so that array grows by the local's 4 bytes and every other slot stays where it was. The inline alone is
//! frame rows only, the grown buffer alone moves nothing; together 205 -> 5 (the last row was an `addu` order,
//! `ido_int_base_byte_pointer`, then 0).
//!
//! The children compute the same test: the local had no other reader, the expression has no side effects and no
//! call, and nothing runs between the assignment and the test. `t == 0` becomes `!(E)`, `t != 0` and a bare `t`
//! become `(E)`. `ido_spilled_test_temp_inline` is the inline with the grown array (only when an array of 1-, 2- or
//! 4-byte elements is declared right after the local); `ido_spilled_test_temp_inline_plain` is the inline alone.
use super::csource::{blank, find};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "ido_spilled_test_temp_inline";
const PLAIN: &str = "ido_spilled_test_temp_inline_plain";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY, PLAIN],
    needs: &["source", "name"],
    order: 433,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

type Edit = (usize, usize, String);

const WORD_TYPES: &[&str] = &["int", "s32", "u32", "signed int", "unsigned int", "long", "unsigned long"];

fn is_word_char(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_'
}

fn ident(t: &str) -> bool {
    !t.is_empty() && !t.as_bytes()[0].is_ascii_digit() && t.bytes().all(is_word_char)
}

fn balanced(t: &str) -> bool {
    let mut depth = 0i32;
    for c in t.chars() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => {
                depth -= 1;
                if depth < 0 {
                    return false;
                }
            }
            _ => {}
        }
    }
    depth == 0
}

fn word_hits(text: &str, word: &str, from: usize, to: usize) -> Vec<usize> {
    let b = text.as_bytes();
    let mut out = vec![];
    let mut at = from;
    while at < to {
        let Some(p) = text[at..to].find(word) else { break };
        let s = at + p;
        let e = s + word.len();
        let before_ok = s == 0 || !is_word_char(b[s - 1]);
        let after_ok = e >= b.len() || !is_word_char(b[e]);
        let pre = text[..s].trim_end();
        if before_ok && after_ok && !pre.ends_with('.') && !pre.ends_with("->") {
            out.push(s);
        }
        at = e;
    }
    out
}

/// The whole line holding `at` (start of the line, just past its newline), when the line holds nothing else
/// than `from..to`.
fn own_line(text: &str, from: usize, to: usize) -> Option<(usize, usize)> {
    let start = text[..from].rfind('\n').map_or(0, |p| p + 1);
    let end = text[to..].find('\n').map_or(text.len(), |p| to + p + 1);
    (text[start..from].trim().is_empty() && text[to..end].trim().is_empty()).then_some((start, end))
}

/// An expression with no side effects and no call.
fn pure(e: &str) -> bool {
    !e.trim().is_empty() && balanced(e) && effect_free(e)
}

/// No assignment, step or call in `e` (which may be a prefix of a condition, its parentheses open).
fn effect_free(e: &str) -> bool {
    let b = e.as_bytes();
    if e.contains("++") || e.contains("--") || e.contains([',', '{', '}', ';', '?']) {
        return false;
    }
    for i in 0..b.len() {
        if b[i] == b'=' {
            let prev = if i > 0 { b[i - 1] } else { b' ' };
            let next = b.get(i + 1).copied().unwrap_or(b' ');
            if !(matches!(prev, b'=' | b'!' | b'<' | b'>') || next == b'=') {
                return false;
            }
        }
        // a call: an identifier followed by `(` (a cast's closing `)` before `(` is fine)
        if b[i] == b'(' {
            let pre = e[..i].trim_end();
            if pre.as_bytes().last().is_some_and(|c| is_word_char(*c)) {
                let word_start = pre.rfind(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).map_or(0, |p| p + 1);
                if !matches!(&pre[word_start..], "sizeof" | "return") {
                    return false;
                }
            }
        }
    }
    true
}

fn elem_size(kind: &str) -> Option<u64> {
    match kind.split_whitespace().collect::<Vec<_>>().join(" ").as_str() {
        "u8" | "s8" | "char" | "unsigned char" | "signed char" => Some(1),
        "u16" | "s16" | "short" | "unsigned short" => Some(2),
        "u32" | "s32" | "int" | "unsigned int" | "f32" | "float" => Some(4),
        _ => None,
    }
}

/// The array declared on the next non-blank line after `after`: (span of its length literal, the grown length).
fn next_array_growth(clean: &str, after: usize, end: usize, bytes: u64) -> Option<Edit> {
    let line_end = clean[after..end].find('\n').map(|p| after + p + 1)?;
    let next = clean[line_end..end].lines().find(|l| !l.trim().is_empty())?;
    let at = line_end + clean[line_end..end].find(next)?;
    let t = next.trim();
    let decl = t.strip_suffix(';')?;
    let open = decl.find('[')?;
    let close = decl.rfind(']')?;
    if close + 1 != decl.len() || decl[open + 1..close].contains('[') {
        return None;
    }
    let head = decl[..open].trim();
    let sp = head.rfind(char::is_whitespace)?;
    let (kind, name) = (head[..sp].trim(), head[sp..].trim());
    if !ident(name) || kind.contains(['*', '(']) || kind.starts_with("static") || kind.starts_with("extern") {
        return None;
    }
    let size = elem_size(kind.strip_prefix("register").map(str::trim).unwrap_or(kind))?;
    if bytes % size != 0 {
        return None;
    }
    let raw = decl[open + 1..close].trim();
    let (hex, n) = match raw.strip_prefix("0x").or_else(|| raw.strip_prefix("0X")) {
        Some(h) => (true, u64::from_str_radix(h, 16).ok()?),
        None => (false, raw.parse::<u64>().ok()?),
    };
    let grown = n + bytes / size;
    let lit_at = at + next.find('[')? + 1;
    let lit_end = at + next.rfind(']')?;
    Some((lit_at, lit_end, if hex { format!("0x{grown:X}") } else { grown.to_string() }))
}

fn apply(source: &str, edits: &[Edit]) -> Option<String> {
    let mut ordered = edits.to_vec();
    ordered.sort();
    let mut out = String::new();
    let mut at = 0;
    for (s, e, r) in ordered {
        if s < at {
            return None;
        }
        out.push_str(&source[at..s]);
        out.push_str(&r);
        at = e;
    }
    out.push_str(&source[at..]);
    Some(out)
}

/// The edits for one local: (inline edits without the frame change, the array growth if any).
fn site(clean: &str, opening: usize, end: usize, decl: (usize, usize), name: &str) -> Option<(Vec<Edit>, Option<Edit>)> {
    let hits = word_hits(clean, name, opening + 1, end);
    // the declaration, the assignment and one reader
    if hits.len() != 3 || hits[0] < decl.0 || hits[0] >= decl.1 {
        return None;
    }
    let (set, read) = (hits[1], hits[2]);
    let after = clean[set + name.len()..end].trim_start();
    let rest = after.strip_prefix('=')?;
    if rest.starts_with('=') || !clean[..set].trim_end().ends_with([';', '{', '}']) {
        return None;
    }
    let eq = set + name.len() + (clean[set + name.len()..end].len() - after.len());
    let semi = eq + clean[eq..end].find(';')?;
    let expr = clean[eq + 1..semi].trim();
    if !pure(expr) {
        return None;
    }
    // the next statement is the `if` whose test reads it, before anything else could change the expression's operands
    let next = clean[semi + 1..end].trim_start();
    let if_at = semi + 1 + (clean[semi + 1..end].len() - next.len());
    if !(next.starts_with("if ") || next.starts_with("if(")) {
        return None;
    }
    let cond_open = if_at + clean[if_at..end].find('(')?;
    let mut depth = 0i32;
    let mut cond_close = None;
    for (k, c) in clean[cond_open..end].bytes().enumerate() {
        match c {
            b'(' => depth += 1,
            b')' => {
                depth -= 1;
                if depth == 0 {
                    cond_close = Some(cond_open + k);
                    break;
                }
            }
            _ => {}
        }
    }
    let cond_close = cond_close?;
    if read <= cond_open || read >= cond_close || !effect_free(&clean[cond_open + 1..read]) {
        return None;
    }
    // the reader's form
    let tail = clean[read + name.len()..cond_close].trim_start();
    let gap = clean[read + name.len()..cond_close].len() - tail.len();
    let before = clean[cond_open + 1..read].trim_end();
    let paren = format!("({expr})");
    let (from, to, with) = if let Some(z) = tail.strip_prefix("==").map(str::trim_start).filter(|z| z.starts_with('0') && !z[1..].starts_with(|c: char| c.is_ascii_alphanumeric())) {
        let to = read + name.len() + gap + (tail.len() - z.len()) + 1;
        (read, to, format!("!{paren}"))
    } else if let Some(z) = tail.strip_prefix("!=").map(str::trim_start).filter(|z| z.starts_with('0') && !z[1..].starts_with(|c: char| c.is_ascii_alphanumeric())) {
        let to = read + name.len() + gap + (tail.len() - z.len()) + 1;
        (read, to, paren)
    } else if before.ends_with('!') && !before.ends_with("!!") {
        (read, read + name.len(), paren)
    } else if tail.starts_with(['&', '|', ')']) || tail.is_empty() {
        (read, read + name.len(), paren)
    } else {
        return None;
    };
    let mut edits: Vec<Edit> = vec![(from, to, with)];
    let set_end = semi + 1;
    let (s0, s1) = own_line(clean, set, set_end).unwrap_or((set, set_end));
    edits.push((s0, s1, String::new()));
    let (d0, d1) = own_line(clean, decl.0, decl.1).unwrap_or(decl);
    edits.push((d0, d1, String::new()));
    let growth = next_array_growth(clean, decl.1, end, 4);
    Some((edits, growth))
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(span) = find(source, name) else { return vec![] };
    let text: String = source.iter().collect();
    let clean: String = blank(source).iter().collect();
    if !text.is_ascii() || clean.len() != text.len() {
        return vec![];
    }
    let end = span.1.min(clean.len());
    let Some(opening) = clean[span.0..end].find('{').map(|p| span.0 + p) else { return vec![] };
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    let mut push = |family: &str, child: Option<String>| {
        if let Some(child) = child {
            let child = cs(&child);
            if child != source && !out.iter().any(|(_, c)| *c == child) {
                out.push((cs(family), child));
            }
        }
    };
    // plain word-sized local declarations, one name each: `int t;`
    let mut at = opening + 1;
    while at < end {
        let Some(semi) = clean[at..end].find(';').map(|p| at + p) else { break };
        let line_start = clean[..semi].rfind(['\n', ';', '{', '}']).map_or(0, |p| p + 1).max(at);
        let stmt = clean[line_start..semi].trim();
        at = semi + 1;
        let Some(sp) = stmt.rfind(char::is_whitespace) else { continue };
        let (kind, local) = (stmt[..sp].trim(), stmt[sp..].trim());
        let kind = kind.split_whitespace().collect::<Vec<_>>().join(" ");
        if !ident(local) || !WORD_TYPES.contains(&kind.as_str()) {
            continue;
        }
        let Some(first) = clean[line_start..semi].find(stmt.split_whitespace().next().unwrap_or("")) else { continue };
        let decl_from = line_start + first;
        let Some((edits, growth)) = site(&clean, opening, end, (decl_from, semi + 1), local) else { continue };
        if let Some(g) = growth {
            let mut all = edits.clone();
            all.push(g);
            push(FAMILY, apply(&text, &all));
        }
        push(PLAIN, apply(&text, &edits));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "ido_spilled_test_temp_inline.variants" => {
            Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BEST: &str = "s32 sprintf();\nvoid f(u8 arg1) {\n    u8 sp70[0x10];\n    register s32 temp_s0;\n    int temp;\n    u8 sp5C[0x4];\n    u8 sp48[0x14];\n\n    if ((s32) arg1 >= 4) {\n        arg1 = arg1 - 4;\n        temp = arg1 % 2;\n        if ((temp == 0) && (arg1 / 2 < 0xA)) {\n            sprintf(&sp70, \"a\");\n        } else {\n            sprintf(&sp5C, \"b\");\n        }\n    }\n    sprintf(&sp48, \"c\");\n}\n";

    fn kids(src: &str) -> Vec<(String, String)> {
        variants(&cs(src), &cs("f")).into_iter().map(|(f, c)| (f.iter().collect(), c.iter().collect())).collect()
    }

    #[test]
    fn inlines_the_test_with_not_and_gives_its_home_to_the_next_array() {
        let out = kids(BEST);
        assert_eq!(out.len(), 2, "{out:?}");
        assert_eq!(out[0].0, FAMILY);
        let child = &out[0].1;
        assert!(!child.contains("int temp;"), "{child}");
        assert!(!child.contains("temp = arg1 % 2;"), "{child}");
        assert!(child.contains("if ((!(arg1 % 2)) && (arg1 / 2 < 0xA)) {"), "{child}");
        assert!(child.contains("    register s32 temp_s0;\n    u8 sp5C[0x8];\n    u8 sp48[0x14];"), "{child}");
        assert_eq!(out[1].0, PLAIN);
        assert!(out[1].1.contains("u8 sp5C[0x4];"));
        assert!(out[1].1.contains("if ((!(arg1 % 2)) && "));
    }

    #[test]
    fn reads_not_equal_and_bare_tests() {
        let ne = BEST.replace("(temp == 0)", "(temp != 0)");
        assert!(kids(&ne)[0].1.contains("if (((arg1 % 2)) && "));
        let bare = BEST.replace("(temp == 0)", "temp");
        assert!(kids(&bare)[0].1.contains("if ((arg1 % 2) && "));
    }

    #[test]
    fn declines_register_locals_second_readers_calls_and_gaps() {
        assert!(kids(&BEST.replace("    int temp;", "    register int temp;")).is_empty());
        assert!(kids(&BEST.replace("sprintf(&sp48, \"c\");", "sprintf(&sp48, \"c\", temp);")).is_empty());
        assert!(kids(&BEST.replace("temp = arg1 % 2;", "temp = g(arg1) % 2;")).is_empty());
        let gap = BEST.replace("temp = arg1 % 2;\n", "temp = arg1 % 2;\n        arg1 = 3;\n");
        assert!(kids(&gap).is_empty());
    }

    #[test]
    fn without_a_following_array_only_the_plain_inline() {
        let src = BEST.replace("    u8 sp5C[0x4];\n", "    s32 n;\n").replace("&sp5C", "&sp48");
        let out = kids(&src);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].0, PLAIN);
    }
}
