//! A mask written back at a join (`v &= 0xFF;`) moved into the guarded block that follows, as a block-local
//! assigned at its first use, with a later constant initialisation copied to the join so the two tests of the same
//! condition stay apart.
//!
//! Case: a display-list drawer (SN64 GCC 2.7.2 `-O1`, 75 -> 0). m2c wrote
//! `v = 0; if (s == 5) { v = x * 16; } v &= 0xFF; if (s == 5) { ... v | ~0xFF ... (v ^= 0xFF) ... return; }`.
//! The target's `andi` sits in the second test's delay slot and the block's call-crossing constants take
//! `$s1..$s4`, leaving `$s0` to the masked value: local-alloc.c only gives a register ahead of the block's other
//! quantities to a value local to that block, so the mask belongs inside the block (`(a = v & 0xFF) | ~0xFF`, then
//! `a ^= 0xFF`), and assigning it inside the first packet's word adds one insn to the life of the constant stored just
//! before it, which ranks it last (`QTY_CMP_PRI` ties are broken by birth order). With the join statement gone,
//! jump.c's `thread_jumps` sees the two identical tests with nothing between them and redirects the first branch
//! past the second; an assignment that flow later deletes as dead (the loop counter's `i = 0;` that the code
//! repeats before its loop) keeps the walk from reaching the label, and reorg then fills the slot from the block.
//! Each edit alone is worse (sink only 210, guard only 365), so the combination is one child; the sink without a
//! guard is offered too, for functions whose two tests differ anyway.

use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "join_mask_arm_sink",
    families: &["join_mask_arm_sink"],
    needs: &["source", "name"],
    order: 184,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

fn is_ident(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_'
}

/// Byte offsets of `word` in `s[from..to]` as a whole identifier.
fn word_at(s: &[u8], from: usize, to: usize, word: &[u8]) -> Vec<usize> {
    let mut out = Vec::new();
    let n = word.len();
    let mut i = from;
    while i + n <= to {
        if &s[i..i + n] == word && (i == 0 || !is_ident(s[i - 1])) && (i + n >= s.len() || !is_ident(s[i + n])) {
            out.push(i);
            i += n;
        } else {
            i += 1;
        }
    }
    out
}

/// The `{ ... }` body of the function `name`: (index of `{`, index after `}`).
fn body_range(s: &[u8], name: &[u8]) -> Option<(usize, usize)> {
    for at in word_at(s, 0, s.len(), name) {
        let mut j = at + name.len();
        while j < s.len() && s[j].is_ascii_whitespace() {
            j += 1;
        }
        if j >= s.len() || s[j] != b'(' {
            continue;
        }
        let close = matching(s, j, b'(', b')')?;
        let mut k = close + 1;
        while k < s.len() && s[k].is_ascii_whitespace() {
            k += 1;
        }
        if k < s.len() && s[k] == b'{' {
            let end = matching(s, k, b'{', b'}')?;
            return Some((k, end + 1));
        }
    }
    None
}

/// Index of the bracket closing the one at `open`.
fn matching(s: &[u8], open: usize, a: u8, b: u8) -> Option<usize> {
    let mut depth = 0i32;
    for (i, &c) in s.iter().enumerate().skip(open) {
        if c == a {
            depth += 1;
        } else if c == b {
            depth -= 1;
            if depth == 0 {
                return Some(i);
            }
        }
    }
    None
}

fn line_bounds(s: &[u8], at: usize) -> (usize, usize) {
    let start = s[..at].iter().rposition(|&c| c == b'\n').map_or(0, |p| p + 1);
    let end = s[at..].iter().position(|&c| c == b'\n').map_or(s.len(), |p| at + p + 1);
    (start, end)
}

fn ident_end(s: &[u8], from: usize) -> usize {
    let mut j = from;
    while j < s.len() && is_ident(s[j]) {
        j += 1;
    }
    j
}

fn is_int_literal(t: &str) -> bool {
    let t = t.trim_end_matches(|c| c == 'u' || c == 'U' || c == 'l' || c == 'L');
    let t = t.strip_prefix('-').unwrap_or(t);
    if let Some(h) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        !h.is_empty() && h.chars().all(|c| c.is_ascii_hexdigit())
    } else {
        !t.is_empty() && t.chars().all(|c| c.is_ascii_digit())
    }
}

/// `IDENT op= LITERAL;` or `IDENT = LITERAL;` as a whole line: (ident, op, literal).
fn simple_line(line: &str) -> Option<(String, String, String)> {
    let t = line.trim();
    let t = t.strip_suffix(';')?;
    let (lhs, rhs, op) = if let Some(p) = t.find("&=") {
        (&t[..p], &t[p + 2..], "&=")
    } else {
        let p = t.find('=')?;
        if t[p + 1..].starts_with('=') || p == 0 || "!<>+-*/%|^&".contains(t.as_bytes()[p - 1] as char) {
            return None;
        }
        (&t[..p], &t[p + 1..], "=")
    };
    let lhs = lhs.trim();
    let rhs = rhs.trim();
    if lhs.is_empty() || !lhs.bytes().all(is_ident) || lhs.as_bytes()[0].is_ascii_digit() || !is_int_literal(rhs) {
        return None;
    }
    Some((lhs.to_string(), op.to_string(), rhs.to_string()))
}

/// The declared type of local `v` (`T v;` or `T v = ...;`) in the body, if it is a plain one-word type.
fn declared_type(s: &[u8], from: usize, to: usize, v: &[u8]) -> Option<String> {
    for at in word_at(s, from, to, v) {
        let (ls, _) = line_bounds(s, at);
        let before = std::str::from_utf8(&s[ls..at]).ok()?.trim();
        let mut k = at + v.len();
        while k < s.len() && s[k] == b' ' {
            k += 1;
        }
        if k < s.len() && (s[k] == b';' || s[k] == b'=') && !before.is_empty() && before.bytes().all(|c| is_ident(c) || c == b' ')
        {
            return Some(before.to_string());
        }
    }
    None
}

/// Whether the occurrence of `v` at `at` is written (`v =`, `v op=`, `v++`, `++v`).
fn written(s: &[u8], at: usize, n: usize) -> bool {
    let mut k = at + n;
    while k < s.len() && s[k] == b' ' {
        k += 1;
    }
    let rest = &s[k..];
    let pre = s[..at].iter().rev().skip_while(|c| **c == b' ').take(2).copied().collect::<Vec<u8>>();
    if pre == b"++" || pre == b"--" || rest.starts_with(b"++") || rest.starts_with(b"--") {
        return true;
    }
    if rest.starts_with(b"=") && !rest.starts_with(b"==") {
        return true;
    }
    for op in ["+=", "-=", "*=", "/=", "%=", "&=", "|=", "^=", "<<=", ">>="] {
        if rest.starts_with(op.as_bytes()) {
            return true;
        }
    }
    false
}

fn fresh_name(s: &[u8], base: &str) -> String {
    let mut name = format!("{}_mask", base);
    let mut n = 2;
    while !word_at(s, 0, s.len(), name.as_bytes()).is_empty() {
        name = format!("{}_mask{}", base, n);
        n += 1;
    }
    name
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let text: String = source.iter().collect();
    let fname: String = name.iter().collect();
    let s = text.as_bytes();
    let Some((bfrom, bto)) = body_range(s, fname.as_bytes()) else { return Vec::new() };
    let mut out: Vec<(Vec<char>, Vec<char>)> = Vec::new();
    let mut line_start = bfrom + 1;
    while line_start < bto {
        let (ls, le) = line_bounds(s, line_start);
        line_start = le;
        let Ok(line) = std::str::from_utf8(&s[ls..le]) else { continue };
        let Some((v, op, k)) = simple_line(line) else { continue };
        if op != "&=" {
            continue;
        }
        // The next statement is `if (...) {`: the guarded block the mask moves into.
        let (ns, ne) = line_bounds(s, le.min(bto - 1));
        let Ok(next) = std::str::from_utf8(&s[ns..ne]) else { continue };
        let nt = next.trim();
        if !(nt.starts_with("if (") || nt.starts_with("if(")) || !nt.ends_with('{') {
            continue;
        }
        let open = ns + next.rfind('{').unwrap();
        let Some(close) = matching(s, open, b'{', b'}') else { continue };
        if close >= bto {
            continue;
        }
        // Faithful only when nothing after the block reads the unmasked value.
        if !word_at(s, close, bto, v.as_bytes()).is_empty() {
            continue;
        }
        let uses = word_at(s, open, close, v.as_bytes());
        let Some(&first) = uses.first() else { continue };
        if written(s, first, v.len()) {
            continue;
        }
        let ty = declared_type(s, bfrom, bto, v.as_bytes()).unwrap_or_else(|| "s32".to_string());
        let a = fresh_name(s, &v);
        let indent: String = next.chars().take_while(|c| *c == ' ' || *c == '\t').collect();
        // The block with its first read assigning the masked local and every later mention renamed.
        let mut block = String::new();
        block.push_str(&text[ns..open + 1]);
        block.push('\n');
        // The block's own indentation, read from its first line.
        let inner: String = text[open + 1..].trim_start_matches('\n').chars().take_while(|c| *c == ' ' || *c == '\t').collect();
        block.push_str(&format!("{}{} {};", inner, ty, a));
        let mut cur = open + 1;
        for (i, &u) in uses.iter().enumerate() {
            block.push_str(&text[cur..u]);
            if i == 0 {
                block.push_str(&format!("({} = {} & {})", a, v, k));
            } else {
                block.push_str(&a);
            }
            cur = u + v.len();
        }
        block.push_str(&text[cur..close + 1]);
        let tail = &text[close + 1..];
        // A later `x = K;` at the join's indentation whose variable nothing reads before it: the thread guard.
        let mut guard: Option<String> = None;
        let mut p = close + 1;
        while p < bto {
            let (gs, ge) = line_bounds(s, p);
            p = ge;
            let Ok(gl) = std::str::from_utf8(&s[gs..ge]) else { continue };
            let gi: String = gl.chars().take_while(|c| *c == ' ' || *c == '\t').collect();
            if gi != indent {
                continue;
            }
            if let Some((x, "=", lit)) = simple_line(gl).as_ref().map(|(a, b, c)| (a.clone(), b.as_str(), c.clone())) {
                if x != v && word_at(s, ns, gs, x.as_bytes()).is_empty() {
                    guard = Some(format!("{}{} = {};\n", indent, x, lit));
                }
                break;
            }
        }
        let head = &text[..ls];
        let sink: String = format!("{}{}{}", head, block, tail);
        out.push((cs("join_mask_arm_sink"), sink.chars().collect()));
        if let Some(g) = guard {
            let both = format!("{}{}{}{}", head, g, block, tail);
            out.push((cs("join_mask_arm_sink"), both.chars().collect()));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "join_mask_arm_sink.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str, name: &str) -> Vec<String> {
        let s: Vec<char> = src.chars().collect();
        variants(&s, &cs(name)).into_iter().map(|(_, c)| c.into_iter().collect()).collect()
    }

    const DRAWER: &str = "void f(void) {\n  s16 i;\n  s32 v;\n  u8 s;\n\n  s = gState;\n  v = 0;\n  if (s == 5) {\n    v = gLevel * 0x10;\n  }\n  v &= 0xFF;\n  if (s == 5) {\n    put(0xFA000000, v | ~0xFF);\n    draw(1);\n    put(0xFA000000, (v ^= 0xFF) | ~0xFF);\n    draw(2);\n    return;\n  }\n  i = 0;\n  do {\n    draw(i);\n    i++;\n  } while (i < 5);\n}\n";

    #[test]
    fn sinks_the_mask_and_copies_the_counter_init_to_the_join() {
        let out = run(DRAWER, "f");
        assert_eq!(out.len(), 2);
        let both = &out[1];
        assert!(both.contains("  }\n  i = 0;\n  if (s == 5) {\n    s32 v_mask;\n    put(0xFA000000, (v_mask = v & 0xFF) | ~0xFF);"), "{}", both);
        assert!(both.contains("put(0xFA000000, (v_mask ^= 0xFF) | ~0xFF);"));
        assert!(!both.contains("v &= 0xFF;"));
        assert!(both.contains("return;\n  }\n  i = 0;\n  do {"));
        // The sink alone, for functions whose tests differ anyway.
        assert!(!out[0].contains("  }\n  i = 0;\n  if (s == 5)"));
        assert!(out[0].contains("(v_mask = v & 0xFF)"));
    }

    #[test]
    fn keeps_the_mask_when_the_value_is_read_after_the_block() {
        let src = DRAWER.replace("    draw(i);\n", "    draw(i + v);\n");
        assert!(run(&src, "f").is_empty());
    }

    #[test]
    fn no_guard_when_the_variable_is_read_before_its_later_init() {
        let src = DRAWER.replace("    draw(1);\n", "    draw(i);\n");
        let out = run(&src, "f");
        assert_eq!(out.len(), 1);
    }

    #[test]
    fn first_use_must_be_a_read() {
        let src = DRAWER.replace("    put(0xFA000000, v | ~0xFF);\n", "    v = 3;\n");
        assert!(run(&src, "f").is_empty());
    }
}
