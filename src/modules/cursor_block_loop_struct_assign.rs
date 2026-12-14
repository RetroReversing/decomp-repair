//! cursor_block_loop_struct_assign: a `do { } while (src != base + N);` loop that copies a block a round at a time
//! through two cursors, followed by the copy of the block's last few words, written as the one struct assignment it was.
//!
//! SN GCC 2.8.1 (`-G0 -mips3 -O2`), on a 57-instruction N64 save/restore routine: GCC expands a struct assignment of
//! 0x1C4 bytes into a loop of four `lw`/`sw` pairs per round, two cursors stepping by 0x10, a `bne` on the source cursor
//! and the leftover word copied after it. The saved best spelled each loop as `do { M2C_FIELD(d, W4 *, 0) = *(W4 *) ((s8
//! *) s + 0); s += 0x10; d += 0x10; } while (s != (arg0 + 0x1D8));` (with `W4` a four-word struct) plus a tail copy, and
//! several `do { } while (0)` weight wrappers around the bumps; it stayed at 75 with the registers of the two cursors
//! exchanged. Written as `*(Block113_s32 *) (&D) = *(Block113_s32 *) (arg0 + 0x18);` it was exact: the loop is what
//! the compiler makes of the assignment, and only the assignment gives the compiler's own cursor order.
//! `word_loop_struct_assign` handles m2c's labelled `goto` form of the same loop, with one word per statement.
//!
//! The rewrite is exact: the loop body must be one copy at offset 0 of a word or a struct of words, from the source
//! cursor to the destination cursor, and the two bumps by the copy's size; the two statements right before the loop set
//! the cursors, and the loop's bound is the tested cursor's start plus a multiple of the round. A copy right after the
//! loop from the same cursors is the block's tail. Neither cursor may be read afterwards before it is set again.
//! One child per loop, and one with every loop when there are several.

use super::{cs, RustRepairMeta};

type Text = Vec<char>;

const FAMILY: &str = "cursor_block_loop_struct_assign";
const LIMIT: usize = 8;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 40,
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

fn number(t: &str) -> Option<i64> {
    let t = t.trim().trim_end_matches(['U', 'u']);
    if let Some(h) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        i64::from_str_radix(h, 16).ok()
    } else if t.chars().all(|c| c.is_ascii_digit()) && !t.is_empty() {
        t.parse().ok()
    } else {
        None
    }
}

/// The index just past the bracket that closes the one at `open`.
fn close(s: &str, open: usize) -> Option<usize> {
    let b = s.as_bytes();
    let (o, c) = match b[open] {
        b'(' => (b'(', b')'),
        b'{' => (b'{', b'}'),
        _ => return None,
    };
    let mut depth = 0i32;
    for (k, &ch) in b.iter().enumerate().skip(open) {
        if ch == o {
            depth += 1;
        } else if ch == c {
            depth -= 1;
            if depth == 0 {
                return Some(k + 1);
            }
        }
    }
    None
}

/// The function's definition: (start of its line, its body's `{`, just past its `}`).
fn function(src: &str, name: &str) -> Option<(usize, usize, usize)> {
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
        let mut k = close(src, k)?;
        while k < b.len() && b[k].is_ascii_whitespace() {
            k += 1;
        }
        if k >= b.len() || b[k] != b'{' {
            continue;
        }
        let line = src[..at].rfind('\n').map_or(0, |n| n + 1);
        return Some((line, k, close(src, k)?));
    }
    None
}

/// The statement with its comments and `do { ... } while (0);` weight wrappers taken away.
fn plain(s: &str) -> String {
    let mut t = String::new();
    let mut rest = s;
    while let Some(i) = rest.find("/*") {
        t.push_str(&rest[..i]);
        match rest[i..].find("*/") {
            Some(j) => rest = &rest[i + j + 2..],
            None => {
                rest = "";
            }
        }
    }
    t.push_str(rest);
    let t = t.replace("} while (0);", " ").replace("do {", " ");
    t.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Strip parentheses that wrap the whole text.
fn unparen(t: &str) -> &str {
    let mut t = t.trim();
    while t.starts_with('(') && close(t, 0) == Some(t.len()) {
        t = t[1..t.len() - 1].trim();
    }
    t
}

/// `*(T *) p`, `*(T *) ((s8 *) p + 0)` or `M2C_FIELD(p, T *, 0)`: (pointer, type).
fn deref(t: &str) -> Option<(String, String)> {
    let t = unparen(t);
    if let Some(args) = t.strip_prefix("M2C_FIELD(") {
        let args = args.strip_suffix(')')?;
        let parts: Vec<&str> = args.split(',').map(str::trim).collect();
        if parts.len() != 3 || number(parts[2]) != Some(0) || !ident(parts[0]) {
            return None;
        }
        let ty = parts[1].strip_suffix('*')?.trim();
        return Some((parts[0].to_string(), ty.to_string()));
    }
    let r = t.strip_prefix('*')?.trim_start();
    if !r.starts_with('(') {
        return None;
    }
    let end = close(r, 0)?;
    let ty = r[1..end - 1].trim().strip_suffix('*')?.trim().to_string();
    let p = unparen(&r[end..]);
    if ident(p) {
        return Some((p.to_string(), ty));
    }
    // `(s8 *) p + 0`
    let (head, off) = p.rsplit_once('+')?;
    if number(off) != Some(0) {
        return None;
    }
    let head = head.trim();
    let after = head.strip_prefix('(').and_then(|h| h.split_once(')')).map(|(c, v)| (c.trim(), v.trim()))?;
    if !matches!(after.0.replace(' ', "").as_str(), "s8*" | "u8*" | "char*") || !ident(after.1) {
        return None;
    }
    Some((after.1.to_string(), ty))
}

/// The size of a word or of a typedef'd struct holding one array of words.
fn size(src: &str, ty: &str) -> Option<i64> {
    if matches!(ty, "s32" | "u32" | "int" | "unsigned int" | "M2C_UNK" | "M2C_UNK32") {
        return Some(4);
    }
    let key = format!("}} {ty};");
    let at = src.find(&key)?;
    let open = src[..at].rfind("typedef struct")?;
    let inner = src[open..at].split_once('{')?.1.trim();
    let inner = inner.strip_suffix(';')?;
    if inner.contains(';') {
        return None;
    }
    let (head, n) = inner.strip_suffix(']')?.rsplit_once('[')?;
    let elem = head.trim().rsplit_once(' ')?.0.trim();
    if !matches!(elem, "s32" | "u32" | "int") {
        return None;
    }
    Some(4 * number(n)?)
}

/// `dst = src` as a block copy: (destination pointer, source pointer, bytes).
fn copy(src: &str, stmt: &str) -> Option<(String, String, i64)> {
    let (l, r) = stmt.split_once(" = ")?;
    let (d, lt) = deref(l)?;
    let (s, rt) = deref(r)?;
    if lt != rt || d == s {
        return None;
    }
    Some((d, s, size(src, &lt)?))
}

/// `x = value` with `x` an identifier: (x, value).
fn assign(stmt: &str) -> Option<(String, String)> {
    let (l, r) = stmt.split_once(" = ")?;
    let l = l.trim();
    (ident(l) && !r.contains(" = ")).then(|| (l.to_string(), r.trim().to_string()))
}

/// `base + n` (or `base`): (base, n).
fn offset(t: &str) -> (String, i64) {
    let t = unparen(t);
    if let Some((b, n)) = t.rsplit_once('+') {
        if let Some(n) = number(n) {
            return (unparen(b).to_string(), n);
        }
    }
    (t.to_string(), 0)
}

/// Is `name` read in `rest` before it is set again?
fn read_later(rest: &str, name: &str) -> bool {
    let b = rest.as_bytes();
    let mut from = 0;
    while let Some(off) = rest[from..].find(name) {
        let at = from + off;
        from = at + name.len();
        if (at > 0 && word(b[at - 1])) || b.get(at + name.len()).is_some_and(|&c| word(c)) {
            continue;
        }
        let after = rest[at + name.len()..].trim_start();
        return !(after.starts_with('=') && !after.starts_with("=="));
    }
    false
}

/// Statements as (start of line, just past the line, text) for the lines of `body` (one statement per line).
fn lines(body: &str, base: usize) -> Vec<(usize, usize, String)> {
    let mut out = vec![];
    let mut pos = 0;
    for line in body.split_inclusive('\n') {
        out.push((base + pos, base + pos + line.len(), line.to_string()));
        pos += line.len();
    }
    out
}

struct Found {
    start: usize,
    end: usize,
    text: String,
    words: i64,
}

fn loops(src: &str, open: usize, end: usize) -> Vec<Found> {
    let mut out = vec![];
    let ls = lines(&src[open + 1..end - 1], open + 1);
    let mut i = 0;
    while i < ls.len() {
        let line = ls[i].2.trim();
        if line != "do {" {
            i += 1;
            continue;
        }
        let brace = ls[i].0 + ls[i].2.find('{').unwrap();
        let Some(shut) = close(src, brace) else { break };
        let after = &src[shut..];
        let Some(cond_end) = after.find(';') else { break };
        let tail = after[..cond_end].trim();
        let found = (|| {
            let cond = tail.strip_prefix("while")?.trim();
            let cond = unparen(cond);
            if cond == "0" {
                return None;
            }
            let (cur, bound) = cond.split_once("!=")?;
            let (cur, bound) = (cur.trim(), bound.trim());
            let stmts: Vec<String> = plain(&src[brace + 1..shut - 1]).split(';').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
            if stmts.len() != 3 {
                return None;
            }
            let mut copied = None;
            let mut bumps = vec![];
            for s in &stmts {
                if let Some(c) = copy(src, s) {
                    copied = Some(c);
                } else {
                    let (v, k) = s.split_once("+=")?;
                    bumps.push((v.trim().to_string(), number(k)?));
                }
            }
            let (d, s, k) = copied?;
            bumps.sort();
            let mut want = vec![(d.clone(), k), (s.clone(), k)];
            want.sort();
            if bumps != want || (cur != s && cur != d) {
                return None;
            }
            // The two statements right before the loop set the cursors.
            let (mut a, mut b) = (i.checked_sub(2)?, i - 1);
            while ls[b].2.trim().is_empty() {
                b = b.checked_sub(1)?;
                a = b.checked_sub(1)?;
            }
            let mut inits = std::collections::HashMap::new();
            for j in [a, b] {
                let (v, x) = assign(plain(&ls[j].2).trim_end_matches(';'))?;
                inits.insert(v, x);
            }
            let (dx, sx) = (inits.get(&d)?.clone(), inits.get(&s)?.clone());
            let (b0, c0) = offset(if cur == s { &sx } else { &dx });
            let (b1, c1) = offset(bound);
            let rounds = c1 - c0;
            if b0 != b1 || rounds <= 0 || rounds % k != 0 {
                return None;
            }
            // The statement after the loop may copy the tail.
            let mut stop = shut + cond_end + 1;
            stop += src[stop..].find('\n').map_or(src.len() - stop, |n| n + 1);
            let mut total = rounds;
            let next_end = src[stop..].find('\n').map(|n| stop + n + 1);
            if let Some(ne) = next_end {
                if let Some((td, ts, t)) = copy(src, plain(&src[stop..ne]).trim_end_matches(';')) {
                    if td == d && ts == s {
                        total += t;
                        stop = ne;
                    }
                }
            }
            if total % 4 != 0 || read_later(&src[stop..end], &d) || read_later(&src[stop..end], &s) {
                return None;
            }
            let indent: String = ls[a].2.chars().take_while(|c| c.is_whitespace()).collect();
            let words = total / 4;
            let text = format!("{indent}*(Block{words}_s32 *) ({dx}) = *(Block{words}_s32 *) ({sx});\n");
            Some(Found { start: ls[a].0, end: stop, text, words })
        })();
        match found {
            Some(f) => {
                let stop = f.end;
                out.push(f);
                while i < ls.len() && ls[i].0 < stop {
                    i += 1;
                }
            }
            None => i += 1,
        }
    }
    out
}

fn apply(src: &str, line: usize, finds: &[&Found]) -> String {
    let mut text = src.to_string();
    for f in finds.iter().rev() {
        text.replace_range(f.start..f.end, &f.text);
    }
    let mut types = String::new();
    let mut seen = std::collections::BTreeSet::new();
    for f in finds {
        let name = format!("Block{}_s32", f.words);
        if seen.insert(f.words) && !src.contains(&format!("}} {name};")) {
            types.push_str(&format!("typedef struct {{ s32 v[{}]; }} {name};\n", f.words));
        }
    }
    text.insert_str(line, &types);
    text
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let src: String = source.iter().collect();
    let name: String = name.iter().collect();
    let Some((line, open, end)) = function(&src, &name) else { return vec![] };
    let found = loops(&src, open, end);
    let mut out: Vec<(Text, Text)> = vec![];
    if found.len() > 1 {
        out.push((cs(FAMILY), cs(&apply(&src, line, &found.iter().collect::<Vec<_>>()))));
    }
    for f in found.iter().take(LIMIT) {
        out.push((cs(FAMILY), cs(&apply(&src, line, &[f]))));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "cursor_block_loop_struct_assign.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "extern s32 D_8007DA48;\nextern char D_8007F618[];\ntypedef struct { s32 w[4]; } W4;\ntypedef struct { s32 w[3]; } W3;\n\nvoid f(void *arg0) {\n    char *var_v0;\n    char *var_v1;\n    void *var_v1_2;\n\n    if (M2C_FIELD(arg0, s32 *, 0x10) != -1) {\n        do { var_v0 = &D_8007DA48; } while (0);\n        var_v1 = arg0 + 0x18;\n        do {\n            M2C_FIELD(var_v0, W4 *, 0x0) = *(W4 *) ((s8 *) var_v1 + 0x0);\n            /*__repair_loop_weight*/do { var_v1 += 0x10; } while (0);\n            do { do { var_v0 += 0x10; } while (0); } while (0);\n        } while (var_v1 != (arg0 + 0x1D8));\n        *(s32 *)var_v0 = *(s32 *)var_v1;\n        do { var_v1 = D_8007F618; } while (0);\n        var_v1_2 = arg0 + 0x1DC;\n        do {\n            M2C_FIELD(var_v1, W4 *, 0x0) = *(W4 *) ((s8 *) var_v1_2 + 0x0);\n            do { var_v1_2 += 0x10; } while (0);\n            var_v1 += 0x10;\n        } while (var_v1_2 != (arg0 + 0x22C));\n        M2C_FIELD(var_v1, W3 *, 0x0) = *(W3 *) ((s8 *) var_v1_2 + 0x0);\n        g();\n    }\n}\n";

    fn all(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).iter().map(|v| v.1.iter().collect()).collect()
    }

    #[test]
    fn both_loops_become_struct_assignments_with_their_tails() {
        let out = all(SRC);
        assert_eq!(out.len(), 3, "{out:#?}");
        let both = &out[0];
        assert!(both.contains("typedef struct { s32 v[113]; } Block113_s32;\ntypedef struct { s32 v[23]; } Block23_s32;\nvoid f("), "{both}");
        assert!(both.contains("        *(Block113_s32 *) (&D_8007DA48) = *(Block113_s32 *) (arg0 + 0x18);\n        *(Block23_s32 *) (D_8007F618) = *(Block23_s32 *) (arg0 + 0x1DC);\n        g();\n"), "{both}");
        assert!(!both.contains("while (var_v1"), "{both}");
        assert!(out[1].contains("Block113_s32") && out[1].contains("} while (var_v1_2 != (arg0 + 0x22C));"));
        assert!(out[2].contains("Block23_s32") && out[2].contains("} while (var_v1 != (arg0 + 0x1D8));"));
    }

    #[test]
    fn a_cursor_read_after_the_loop_keeps_the_loop() {
        let src = SRC.replace("        g();\n", "        g(var_v1_2);\n");
        let out = all(&src);
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("Block113_s32") && !out[0].contains("Block23_s32"));
    }

    #[test]
    fn a_loop_that_does_more_than_copy_is_left_alone() {
        let src = SRC.replace("            var_v1 += 0x10;\n", "            var_v1 += 0x10;\n            h();\n");
        let out = all(&src);
        assert_eq!(out.len(), 1);
        assert!(!out[0].contains("Block23_s32"));
        let src = SRC.replace("(arg0 + 0x1D8)", "(arg0 + 0x1D4)");
        assert!(!all(&src).iter().any(|v| v.contains("Block113_s32")));
    }

    #[test]
    fn dispatch_answers() {
        assert!(dispatch("cursor_block_loop_struct_assign.variants", &["void f(void){}", "f"]).is_some());
    }
}
