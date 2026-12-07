//! loop_call_constant_local: a literal passed to two or more calls inside a loop (`tint(p, 0xFF, 0xFF, 0xFF, 0,
//! 0x1000)` in both arms of an `if` in a `do { } while`), written as a local set just before the loop and passed by
//! name (`s32 flags = 0x1000; do { .. tint(p, .., flags); .. } while (..);`).
//!
//! loop.c hoists a literal call argument into a pseudo of its own, but it moves invariants in the order it meets them
//! in the body, so the `li` lands after whatever invariants come earlier in the body (a sign-extended parameter and a
//! value derived from it, in the case that taught this), and the hoisted pseudos get their registers in that order. A
//! local set before the loop is an ordinary assignment: it is emitted where it is written, ahead of the loop's own
//! invariants. On a 775-instruction results-menu drawer (SN64 GCC 2.7.2, `-G0 -mips3 -O1`) the target's preheader is
//! `addiu $s7, $zero, 0x1000` first, then the narrowed parameter and its `- 8`; the local, declared first in the
//! block that guards the loop, gave that order and the stores' `$s7` (380 -> 180). Offered at the top of the
//! enclosing block (when only declarations precede the loop), just before the loop, and as a scope of its own.
use super::{cs, RustRepairMeta};

const FAMILY: &str = "loop_call_constant_local";
const LIMIT: usize = 9;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 172,
    lanes: &["beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const KEYWORDS: &[&str] = &["if", "while", "for", "switch", "return", "sizeof", "do", "else"];
const TYPES: &[&str] = &[
    "s8", "u8", "s16", "u16", "s32", "u32", "s64", "u64", "f32", "f64", "int", "char", "short", "long", "unsigned",
    "signed", "float", "double", "void", "struct", "union", "const", "volatile", "register", "static",
];

fn ok(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_'
}

/// The index just past the bracket matching `b[at]` (`(`/`{`), skipping string and char literals.
fn close(b: &[u8], at: usize) -> Option<usize> {
    let (open, shut) = match b[at] {
        b'(' => (b'(', b')'),
        b'{' => (b'{', b'}'),
        _ => return None,
    };
    let mut depth = 0i32;
    let mut i = at;
    while i < b.len() {
        let c = b[i];
        if c == b'"' || c == b'\'' {
            i += 1;
            while i < b.len() && b[i] != c {
                if b[i] == b'\\' {
                    i += 1;
                }
                i += 1;
            }
        } else if c == open {
            depth += 1;
        } else if c == shut {
            depth -= 1;
            if depth == 0 {
                return Some(i + 1);
            }
        }
        i += 1;
    }
    None
}

fn skip_ws(b: &[u8], mut i: usize) -> usize {
    while i < b.len() && b[i].is_ascii_whitespace() {
        i += 1;
    }
    i
}

fn word_at(b: &[u8], at: usize, w: &str) -> bool {
    let wb = w.as_bytes();
    b.len() >= at + wb.len()
        && &b[at..at + wb.len()] == wb
        && (at == 0 || !ok(b[at - 1]))
        && !b.get(at + wb.len()).is_some_and(|&c| ok(c))
}

/// An integer literal (`0x1000`, `4096`, `0x1000U`), with its value.
fn literal(t: &str) -> Option<i64> {
    let t = t.trim();
    let d = t.trim_end_matches(['u', 'U']);
    if d.is_empty() || d.len() > 18 {
        return None;
    }
    let v = if let Some(h) = d.strip_prefix("0x").or_else(|| d.strip_prefix("0X")) {
        if h.is_empty() || !h.bytes().all(|c| c.is_ascii_hexdigit()) {
            return None;
        }
        i64::from_str_radix(h, 16).ok()?
    } else {
        if !d.bytes().all(|c| c.is_ascii_digit()) || (d.len() > 1 && d.starts_with('0')) {
            return None;
        }
        d.parse().ok()?
    };
    Some(v)
}

/// The spans of the top-level arguments of the call whose `(` is at `open` (exclusive of the parentheses).
fn args(b: &[u8], open: usize, shut: usize) -> Vec<(usize, usize)> {
    let mut out = vec![];
    let mut depth = 0;
    let mut start = open + 1;
    let mut i = open + 1;
    while i < shut - 1 {
        match b[i] {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => depth -= 1,
            b',' if depth == 0 => {
                out.push((start, i));
                start = i + 1;
            }
            b'"' | b'\'' => {
                let q = b[i];
                i += 1;
                while i < shut && b[i] != q {
                    if b[i] == b'\\' {
                        i += 1;
                    }
                    i += 1;
                }
            }
            _ => {}
        }
        i += 1;
    }
    if shut - 1 > open + 1 {
        out.push((start, shut - 1));
    }
    out
}

/// Every literal argument of a call in `b[from..to]`: (value, start, end) of the argument's text, trimmed.
fn literal_args(b: &[u8], from: usize, to: usize) -> Vec<(i64, usize, usize)> {
    let mut out = vec![];
    let mut i = from;
    while i < to {
        if b[i] == b'(' && i > from {
            let mut j = i;
            while j > from && b[j - 1].is_ascii_whitespace() {
                j -= 1;
            }
            let mut k = j;
            while k > from && ok(b[k - 1]) {
                k -= 1;
            }
            let name = std::str::from_utf8(&b[k..j]).unwrap_or("");
            let callee = !name.is_empty() && !name.as_bytes()[0].is_ascii_digit() && !KEYWORDS.contains(&name) && !TYPES.contains(&name);
            if callee {
                if let Some(shut) = close(b, i) {
                    for (s, e) in args(b, i, shut) {
                        let text = std::str::from_utf8(&b[s..e]).unwrap_or("");
                        if let Some(v) = literal(text) {
                            let lead = text.len() - text.trim_start().len();
                            let trail = text.len() - text.trim_end().len();
                            out.push((v, s + lead, e - trail));
                        }
                    }
                }
            }
        }
        i += 1;
    }
    out
}

/// The loops of the function body: (statement start, body `{`, body end just past `}`, statement end).
fn loops(b: &[u8], from: usize, to: usize) -> Vec<(usize, usize, usize, usize)> {
    let mut out = vec![];
    let mut i = from;
    while i < to {
        if word_at(b, i, "do") {
            let open = skip_ws(b, i + 2);
            if b.get(open) == Some(&b'{') {
                if let Some(end) = close(b, open) {
                    let w = skip_ws(b, end);
                    if word_at(b, w, "while") {
                        let p = skip_ws(b, w + 5);
                        if b.get(p) == Some(&b'(') {
                            if let Some(q) = close(b, p) {
                                let semi = skip_ws(b, q);
                                if b.get(semi) == Some(&b';') {
                                    out.push((i, open, end, semi + 1));
                                }
                            }
                        }
                    }
                }
            }
        } else if word_at(b, i, "while") || word_at(b, i, "for") {
            let p = skip_ws(b, i + if b[i] == b'w' { 5 } else { 3 });
            // a `while` that ends a `do` loop is not a loop head
            let before = b[from..i].iter().rposition(|c| !c.is_ascii_whitespace()).map(|x| b[from + x]);
            if b.get(p) == Some(&b'(') && before != Some(b'}') {
                if let Some(q) = close(b, p) {
                    let open = skip_ws(b, q);
                    if b.get(open) == Some(&b'{') {
                        if let Some(end) = close(b, open) {
                            out.push((i, open, end, end));
                        }
                    }
                }
            }
        }
        i += 1;
    }
    out
}

/// The `{` of the innermost block of `b[from..to]` enclosing `at`.
fn enclosing(b: &[u8], from: usize, at: usize) -> Option<usize> {
    let mut depth = 0i32;
    let mut i = at;
    while i > from {
        i -= 1;
        match b[i] {
            b'}' => depth += 1,
            b'{' => {
                if depth == 0 {
                    return Some(i);
                }
                depth -= 1;
            }
            _ => {}
        }
    }
    None
}

/// Whether `t` (the text between a block's `{` and a statement) holds only declarations.
fn declarations_only(t: &str) -> bool {
    t.split(';').map(str::trim).filter(|s| !s.is_empty()).all(|s| {
        let first: String = s.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
        TYPES.contains(&first.as_str()) && !s.contains('{')
    })
}

fn fresh(text: &str) -> String {
    let mut n = 0;
    loop {
        let name = if n == 0 { "loopConst".to_string() } else { format!("loopConst{n}") };
        if !text.contains(&name) {
            return name;
        }
        n += 1;
    }
}

fn indent_of(text: &str, at: usize) -> String {
    let a = text[..at].rfind('\n').map_or(0, |p| p + 1);
    text[a..].chars().take_while(|c| *c == ' ' || *c == '\t').collect()
}

/// `(family, child)`: see the module comment.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let text: String = source.iter().collect();
    let name: String = name.iter().collect();
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    if !text.is_ascii() {
        return out;
    }
    let b = text.as_bytes();
    let Some(head) = text.find(&format!("{name}(")) else { return out };
    let Some(open) = text[head..].find('{').map(|p| p + head) else { return out };
    let Some(end) = close(b, open) else { return out };
    let local = fresh(&text);
    for (start, body, body_end, stmt_end) in loops(b, open, end) {
        // literals passed to at least two calls in the body
        let found = literal_args(b, body, body_end);
        let mut values: Vec<i64> = vec![];
        for &(v, _, _) in &found {
            if v != 0 && !values.contains(&v) && found.iter().filter(|f| f.0 == v).count() >= 2 {
                values.push(v);
            }
        }
        for v in values {
            let kind = if v > 0x7FFF_FFFF { "u32" } else { "s32" };
            let lit: String = {
                let f = found.iter().find(|f| f.0 == v).unwrap();
                text[f.1..f.2].to_string()
            };
            let uses: Vec<(usize, usize)> = found.iter().filter(|f| f.0 == v).map(|f| (f.1, f.2)).collect();
            let replace = |t: &mut String, offset: usize| {
                for &(s, e) in uses.iter().rev() {
                    t.replace_range(s + offset..e + offset, &local);
                }
            };
            let ind = indent_of(&text, start);
            let decl = format!("{kind} {local} = {lit};");
            let mut children: Vec<String> = vec![];
            // a scope of its own around the loop
            {
                let mut t = text.clone();
                replace(&mut t, 0);
                let shift = uses.iter().map(|(s, e)| local.len() as isize - (e - s) as isize).sum::<isize>();
                let stop = (stmt_end as isize + shift) as usize;
                t.insert_str(stop, &format!("\n{ind}}}"));
                t.insert_str(start, &format!("{{\n{ind}{decl}\n{ind}"));
                children.push(t);
            }
            if let Some(block) = enclosing(b, open, start) {
                if declarations_only(&text[block + 1..start]) {
                    // first in the block, then just before the loop
                    let first = skip_ws(b, block + 1);
                    for at in [first, start] {
                        let mut t = text.clone();
                        replace(&mut t, 0);
                        let ind2 = indent_of(&text, at);
                        t.insert_str(at, &format!("{decl}\n{ind2}"));
                        children.push(t);
                    }
                }
            }
            for c in children {
                let item = (cs(FAMILY), cs(&c));
                if !out.contains(&item) {
                    out.push(item);
                }
                if out.len() >= LIMIT {
                    return out;
                }
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "loop_call_constant_local.variants" => {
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

    const SRC: &str = "void f(s32 n) {\n  s32 i;\n  if (n > 0) {\n    s32 k = n - 8;\n    do {\n      if (i == g) {\n        tint(p, 0xFF, 0xFF, 0, 0x1000);\n      } else {\n        tint(q, 0xB4, 0xB4, 0, 0x1000);\n      }\n      draw(i + k);\n      i++;\n    } while (i < n);\n  }\n}\n";

    #[test]
    fn hoists_a_repeated_call_literal_to_a_local_before_the_loop() {
        let out = run(SRC);
        let top = "void f(s32 n) {\n  s32 i;\n  if (n > 0) {\n    s32 loopConst = 0x1000;\n    s32 k = n - 8;\n    do {\n      if (i == g) {\n        tint(p, 0xFF, 0xFF, 0, loopConst);\n      } else {\n        tint(q, 0xB4, 0xB4, 0, loopConst);\n      }\n      draw(i + k);\n      i++;\n    } while (i < n);\n  }\n}\n";
        assert!(out.iter().any(|c| c == top), "{out:#?}");
        let before = "    s32 k = n - 8;\n    s32 loopConst = 0x1000;\n    do {";
        assert!(out.iter().any(|c| c.contains(before)), "{out:#?}");
        let scoped = "    {\n    s32 loopConst = 0x1000;\n    do {";
        assert!(out.iter().any(|c| c.contains(scoped) && c.contains("} while (i < n);\n    }\n")), "{out:#?}");
        // 0xFF is passed twice too, in different positions of the same calls: offered as well
        assert!(out.iter().any(|c| c.contains("tint(p, loopConst, loopConst, 0, 0x1000)")), "{out:#?}");
    }

    #[test]
    fn needs_two_calls_with_the_literal_inside_a_loop() {
        assert!(run("void f(void) {\n  s32 i;\n  do {\n    a(0x1000);\n  } while (i);\n  b(0x1000);\n}\n").is_empty());
        assert!(run("void f(void) {\n  a(0x1000);\n  b(0x1000);\n}\n").is_empty());
        assert!(run("void f(void) {\n  s32 i;\n  while (i) {\n    a(0);\n    b(0);\n  }\n}\n").is_empty());
    }

    #[test]
    fn handles_while_loops_after_statements() {
        let out = run("void f(void) {\n  s32 i;\n  i = 0;\n  while (i < 4) {\n    a(i, 300);\n    b(300);\n    i++;\n  }\n}\n");
        assert_eq!(out.len(), 1, "{out:#?}");
        assert!(out[0].contains("  {\n  s32 loopConst = 300;\n  while (i < 4) {\n    a(i, loopConst);\n    b(loopConst);"), "{}", out[0]);
    }
}
