//! sum_into_dying_operand: `a = b + c;` whose first operand `b` is never read again, written as `b = b + c;` with the
//! later reads of `a` reading `b`, alone and with one earlier assignment of `a` wrapped in `do { } while (0);`.
//!
//! SN GCC 2.8.1 (`-G0 -mips3 -O2`), on a 47-instruction N64 float routine (three calls, a median pick, `x * K1 +
//! (y + z) * K2`): the target's `add.d $fs1, $fs1, $fs0` writes the sum into its first operand's register, where the
//! saved best's `fs0 = fs1 + fs0;` put it in `$fs0` (30: the add, the multiply after it and the epilogue's two `ldc1`
//! restores in the other order). The sum's pseudo takes the register of the variable it is assigned to, so the
//! variable must be the dying first operand; but the extra set and use raise that variable's allocation priority and
//! the two saved float registers change places (80). A one-shot scope around the other variable's call-result
//! assignment adds a loop-depth reference to it and puts them back (0). Hypothesis (not checked in the compiler
//! source): GCC 2.x ranks saved registers by `floor_log2(refs) * refs / live_length`, `do { } while (0)` counting as a
//! loop for `refs`. `local_weight_ladder` wraps statements for weight but never renames the destination.
//!
//! Only straight-line `x = y + z;` / `x = y * z;` statements of plain identifiers are rewritten, and only when `x` is
//! not set again and `y` is not read again after it. Children: the rename alone, then the rename with each earlier
//! one-line assignment of `x` wrapped.

use super::{cs, RustRepairMeta};

type Text = Vec<char>;

const FAMILY: &str = "sum_into_dying_operand";
const LIMIT: usize = 24;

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

fn ident(t: &str) -> bool {
    let b = t.as_bytes();
    !b.is_empty() && !b[0].is_ascii_digit() && b.iter().all(|&c| word(c))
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

/// Every whole-word occurrence of `name` in `text`.
fn hits(text: &str, name: &str) -> Vec<usize> {
    let b = text.as_bytes();
    let mut out = vec![];
    let mut from = 0;
    while let Some(off) = text[from..].find(name) {
        let at = from + off;
        from = at + name.len();
        if (at > 0 && (word(b[at - 1]) || b[at - 1] == b'.' || b[at - 1] == b'>'))
            || b.get(at + name.len()).is_some_and(|&c| word(c))
        {
            continue;
        }
        out.push(at);
    }
    out
}

/// Is the occurrence at `at` the target of a plain or compound assignment, or of `++`/`--`?
fn set_at(text: &str, at: usize, name: &str) -> bool {
    let after = text[at + name.len()..].trim_start();
    let before = text[..at].trim_end();
    (after.starts_with('=') && !after.starts_with("=="))
        || ["+=", "-=", "*=", "/=", "|=", "&=", "^=", "<<=", ">>=", "%=", "++", "--"].iter().any(|op| after.starts_with(op))
        || before.ends_with("++")
        || before.ends_with("--")
        || before.ends_with('&')
}

fn rename(text: &str, from: &str, to: &str) -> String {
    let mut out = String::new();
    let mut last = 0;
    for at in hits(text, from) {
        out.push_str(&text[last..at]);
        out.push_str(to);
        last = at + from.len();
    }
    out.push_str(&text[last..]);
    out
}

/// `x = y op z;` on a line of its own: (x, y, op, z).
fn sum(line: &str) -> Option<(String, String, char, String)> {
    let t = line.trim().strip_suffix(';')?;
    let (x, rhs) = t.split_once(" = ")?;
    let (x, rhs) = (x.trim(), rhs.trim());
    for op in ['+', '*'] {
        if let Some((y, z)) = rhs.split_once(&format!(" {op} ")) {
            let (y, z) = (y.trim(), z.trim());
            if ident(x) && ident(y) && ident(z) && x != y {
                return Some((x.to_string(), y.to_string(), op, z.to_string()));
            }
        }
    }
    None
}

/// Does the statement at `[start, end)` of `text` dominate every read of `x` after it? A read past the close of the block the
/// statement is in is also reached by whatever else sets `x` (another arm of an `if`, an earlier set): renaming `x` to
/// `y` from here on would leave that other value unread and the program wrong. Such a read is allowed only when nothing
/// else sets `x` anywhere before. The function's own block never ends before a read.
fn reads_all_reached(text: &str, start: usize, end: usize, x: &str) -> bool {
    let mut open: Vec<usize> = vec![];
    for (i, c) in text[..start].bytes().enumerate() {
        match c {
            b'{' => open.push(i),
            b'}' => {
                open.pop();
            }
            _ => {}
        }
    }
    if open.is_empty() {
        return true;
    }
    let rest = &text[end..];
    let mut depth = 0usize;
    let mut block_end = rest.len();
    for (i, c) in rest.bytes().enumerate() {
        match c {
            b'{' => depth += 1,
            b'}' if depth == 0 => {
                block_end = i;
                break;
            }
            b'}' => depth -= 1,
            _ => {}
        }
    }
    let leaves = hits(rest, x).iter().any(|&a| a > block_end);
    !leaves || !hits(&text[..start], x).iter().any(|&a| set_at(&text[..start], a, x))
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let src: String = source.iter().collect();
    let name: String = name.iter().collect();
    let mut out: Vec<(Text, Text)> = vec![];
    let Some((b0, b1)) = body(&src, &name) else { return out };
    let text = &src[b0..b1];
    let mut seen = std::collections::HashSet::new();
    let mut pos = 0;
    for line in text.split_inclusive('\n') {
        let (start, end) = (pos, pos + line.len());
        pos = end;
        let Some((x, y, op, z)) = sum(line) else { continue };
        let rest = &text[end..];
        let xs = hits(rest, &x);
        if xs.is_empty() || xs.iter().any(|&a| set_at(rest, a, &x)) || !hits(rest, &y).is_empty() {
            continue;
        }
        if !reads_all_reached(text, start, end, &x) {
            continue; // another arm sets `x` and a read after the join sees it
        }
        if hits(&text[..start], &y).iter().any(|&a| text[..a].trim_end().ends_with('&')) {
            continue; // `y` has its address taken: another name may read it
        }
        let indent: String = line.chars().take_while(|c| c.is_whitespace()).collect();
        let new_line = format!("{indent}{y} = {y} {op} {z};\n");
        let tail = rename(rest, &x, &y);
        let before = &text[..start];
        let mut bases = vec![before.to_string()];
        let mut p = 0;
        for l in before.split_inclusive('\n') {
            let t = l.trim();
            if t.starts_with(&format!("{x} = ")) && t.ends_with(';') && !t[x.len() + 3..].contains(" = ") {
                let ind: String = l.chars().take_while(|c| c.is_whitespace()).collect();
                bases.push(format!("{}{ind}do {{ {t} }} while (0);\n{}", &before[..p], &before[p + l.len()..]));
            }
            p += l.len();
        }
        for b in bases {
            let whole = format!("{}{}{}{}{}", &src[..b0], b, new_line, tail, &src[b1..]);
            if out.len() < LIMIT && seen.insert(whole.clone()) {
                out.push((cs(FAMILY), cs(&whole)));
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "sum_into_dying_operand.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "f64 f(f64 *p) {\n    f64 a;\n    f64 b;\n    f64 c;\n\n    b = g(p[0]);\n    a = g(p[1]);\n    c = g(p[2]);\n    if (b <= c) {\n        a = c;\n    }\n    c = c * 2.0;\n    a = b + a;\n    return c + (a * 3.0);\n}\n";

    fn all(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).iter().map(|v| v.1.iter().collect()).collect()
    }

    #[test]
    fn the_sum_goes_to_its_dying_first_operand_with_a_weight_child() {
        let out = all(SRC);
        assert!(out[0].contains("    b = b + a;\n    return c + (b * 3.0);\n"), "{}", out[0]);
        assert!(out.iter().any(|v| v.contains("    do { a = g(p[1]); } while (0);\n") && v.contains("    b = b + a;\n")), "{out:#?}");
        assert!(out.iter().any(|v| v.contains("        do { a = c; } while (0);\n")), "{out:#?}");
    }

    #[test]
    fn an_operand_read_later_is_left_alone() {
        let src = SRC.replace("return c + (a * 3.0);", "return c + (a * b);");
        assert!(all(&src).is_empty());
        let src = SRC.replace("return c + (a * 3.0);", "a += 1.0;\n    return c + (a * 3.0);");
        assert!(all(&src).is_empty());
    }

    const ARMS: &str = "f32 f(f32 a, f32 b, f32 c) {\n    f32 r;\n    if (c > 0.0f) {\n        r = a;\n    } else {\n        r = b + c;\n    }\n    return r;\n}\n";

    #[test]
    fn a_value_set_in_the_other_arm_is_not_dropped() {
        // `r = b + c` renamed to `b = b + c` and `return b` would leave `r = a` unread
        assert!(all(ARMS).is_empty(), "{:#?}", all(ARMS));
        // the same sum with its reads inside its own block, and with no other set, is still renamed
        let inside = "f32 f(f32 a, f32 b, f32 c) {\n    f32 r;\n    if (c > 0.0f) {\n        r = b + c;\n        return r * 2.0f;\n    }\n    return a;\n}\n";
        assert!(all(inside).iter().any(|v| v.contains("b = b + c;") && v.contains("return b * 2.0f;")), "{:#?}", all(inside));
        let only = "f32 f(f32 a, f32 b, f32 c) {\n    f32 r;\n    if (c > 0.0f) {\n        r = b + c;\n    }\n    return r;\n}\n";
        assert!(!all(only).is_empty());
    }

    #[test]
    fn dispatch_answers() {
        assert!(dispatch("sum_into_dying_operand.variants", &["void f(void){}", "f"]).is_some());
    }
}
