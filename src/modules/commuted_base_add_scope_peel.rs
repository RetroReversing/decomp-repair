//! commuted_base_add_scope_peel: a cursor set from `(T) (a + b)` written `(T) (b + a)`, together with one statement
//! nested in several `do { } while (0);` weight wrappers peeled to fewer.
//!
//! SN GCC 2.8.1 (`-G0 -mips3 -O2`), on a 117-instruction N64 table walk: the target's `addu $s4, $v0, $s5` adds the
//! record offset first, where the saved best's `p = (void *) ((u32) arg0 + (u32) i * 20U);` gave `addu $s3, $s5, $v0`
//! and the cursor and the counter exchanged saved registers (60). The search's three `do { } while (0)` around the
//! cursor's `p += 0x14` had been tuned for the other operand order: swapping the operands alone left 60, peeling the
//! wrappers alone gave 5, and both together were exact. Hypothesis (not checked in the compiler source): the operand
//! order decides the add's form after combine, and each wrapper adds a loop-depth reference to the cursor's
//! allocation priority, so the two only pay off as one child.
//!
//! Children: each `(a + b)` swap of a one-line assignment `x = (T) (a + b);` alone, each multiply-wrapped statement
//! peeled to each shallower depth alone, and every swap with every peel.

use super::{cs, RustRepairMeta};

type Text = Vec<char>;

const FAMILY: &str = "commuted_base_add_scope_peel";
const LIMIT: usize = 48;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 96,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

fn word(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_'
}

/// The function's body as (just past its `{`, its `}`).
fn body(src: &str, name: &str) -> Option<(usize, usize)> {
    let b = src.as_bytes();
    let mut from = 0;
    while let Some(off) = src[from..].find(name) {
        let at = from + off;
        from = at + name.len();
        if (at > 0 && word(b[at - 1])) || b.get(at + name.len()).is_some_and(|&c| word(c)) {
            continue;
        }
        let mut k = at + name.len();
        while k < b.len() && b[k].is_ascii_whitespace() {
            k += 1;
        }
        if k >= b.len() || b[k] != b'(' {
            continue;
        }
        let mut depth = 0;
        while k < b.len() {
            match b[k] {
                b'(' => depth += 1,
                b')' => {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                }
                _ => {}
            }
            k += 1;
        }
        k += 1;
        while k < b.len() && b[k].is_ascii_whitespace() {
            k += 1;
        }
        if k >= b.len() || b[k] != b'{' {
            continue;
        }
        let open = k;
        let mut depth = 0;
        while k < b.len() {
            match b[k] {
                b'{' => depth += 1,
                b'}' => {
                    depth -= 1;
                    if depth == 0 {
                        return Some((open + 1, k));
                    }
                }
                _ => {}
            }
            k += 1;
        }
        return None;
    }
    None
}

/// Split `t` at its one top-level ` + `: (a, b).
fn top_plus(t: &str) -> Option<(&str, &str)> {
    let b = t.as_bytes();
    let mut depth = 0i32;
    let mut at = None;
    for k in 0..b.len() {
        match b[k] {
            b'(' => depth += 1,
            b')' => depth -= 1,
            b'+' if depth == 0 && k > 0 && b[k - 1] == b' ' && b.get(k + 1) == Some(&b' ') => {
                if at.is_some() {
                    return None;
                }
                at = Some(k);
            }
            b'-' | b'?' | b'<' | b'>' | b'&' | b'|' | b'=' if depth == 0 => return None,
            _ => {}
        }
    }
    let k = at?;
    Some((t[..k - 1].trim(), t[k + 2..].trim()))
}

/// `x = (T) (a + b);` on its own line: the line with the operands exchanged.
fn swapped(line: &str) -> Option<String> {
    let t = line.trim_end();
    let stmt = t.trim_start().strip_suffix(';')?;
    let (x, rhs) = stmt.split_once(" = ")?;
    if !x.bytes().all(word) || rhs.contains(" = ") {
        return None;
    }
    let rhs = rhs.trim();
    let close = rhs.rfind(')')?;
    if close + 1 != rhs.len() {
        return None;
    }
    let open = rhs[..close].char_indices().rev().scan(0i32, |d, (i, c)| {
        if c == ')' {
            *d += 1;
        } else if c == '(' {
            if *d == 0 {
                return Some(Some(i));
            }
            *d -= 1;
        }
        Some(None)
    });
    let open = open.flatten().next()?;
    let (a, b) = top_plus(&rhs[open + 1..close])?;
    let indent: String = line.chars().take_while(|c| c.is_whitespace()).collect();
    Some(format!("{indent}{x} = {}({b} + {a});\n", &rhs[..open]))
}

/// A line `do { do { ... S ... } while (0); } while (0);` of depth >= 2: (indent, S, depth).
fn wrapped(line: &str) -> Option<(String, String, usize)> {
    let mut t = line.trim();
    let mut depth = 0;
    while let Some(inner) = t.strip_prefix("do {").and_then(|r| r.strip_suffix("} while (0);")) {
        t = inner.trim();
        depth += 1;
    }
    if depth < 2 || t.contains('{') || t.contains('}') || !t.ends_with(';') || t.matches(';').count() != 1 {
        return None;
    }
    let indent: String = line.chars().take_while(|c| c.is_whitespace()).collect();
    Some((indent, t.to_string(), depth))
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let src: String = source.iter().collect();
    let name: String = name.iter().collect();
    let mut out: Vec<(Text, Text)> = vec![];
    let Some((b0, b1)) = body(&src, &name) else { return out };
    let lines: Vec<&str> = src[b0..b1].split_inclusive('\n').collect();
    let mut swaps = vec![];
    let mut peels = vec![];
    for (i, l) in lines.iter().enumerate() {
        if let Some(s) = swapped(l) {
            swaps.push((i, s));
        }
        if let Some((ind, s, depth)) = wrapped(l) {
            for d in 0..depth {
                let w = format!("{ind}{}{s}{}\n", "do { ".repeat(d), " } while (0);".repeat(d));
                peels.push((i, w));
            }
        }
    }
    let mut seen = std::collections::HashSet::new();
    let mut emit = |edits: &[&(usize, String)], out: &mut Vec<(Text, Text)>| {
        let mut ls: Vec<String> = lines.iter().map(|l| l.to_string()).collect();
        for (i, l) in edits {
            ls[*i] = l.clone();
        }
        let whole = format!("{}{}{}", &src[..b0], ls.concat(), &src[b1..]);
        if out.len() < LIMIT && whole != src && seen.insert(whole.clone()) {
            out.push((cs(FAMILY), cs(&whole)));
        }
    };
    for s in &swaps {
        for p in &peels {
            if s.0 != p.0 {
                emit(&[s, p], &mut out);
            }
        }
    }
    for e in swaps.iter().chain(peels.iter()) {
        emit(&[e], &mut out);
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "commuted_base_add_scope_peel.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "void f(void *arg0, s32 n) {\n    s32 i;\n    void *p;\n\n    i = n + 1;\n    p = (void *) ((u32) arg0 + (u32) i * 20U);\n    while (i < 9) {\n        g(p);\n        do { do { do { p += 0x14; } while (0); } while (0); } while (0);\n        i += 1;\n    }\n}\n";

    fn all(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).iter().map(|v| v.1.iter().collect()).collect()
    }

    #[test]
    fn swap_and_peel_come_together_and_alone() {
        let out = all(SRC);
        let swap = "    p = (void *) ((u32) i * 20U + (u32) arg0);\n";
        assert!(out.iter().any(|v| v.contains(swap) && v.contains("        do { p += 0x14; } while (0);\n")), "{out:#?}");
        assert!(out.iter().any(|v| v.contains(swap) && v.contains("        p += 0x14;\n")));
        assert!(out.iter().any(|v| v.contains(swap) && v.contains("do { do { do {")));
        assert!(out.iter().any(|v| !v.contains(swap) && v.contains("        do { do { p += 0x14; } while (0); } while (0);\n")));
        assert!(!out.iter().any(|v| v.contains("i = 1 + n")), "a plain sum without a cast is not a base add");
    }

    #[test]
    fn nothing_to_do_gives_nothing() {
        assert!(all("void f(void) {\n    g();\n}\n").is_empty());
    }

    #[test]
    fn dispatch_answers() {
        assert!(dispatch("commuted_base_add_scope_peel.variants", &["void f(void){}", "f"]).is_some());
    }
}
