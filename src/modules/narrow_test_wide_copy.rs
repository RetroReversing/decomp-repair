//! Rust-only repair: a narrow local tested against a sentinel (`if (b != -1) { if (b < 0) { .. (u8)b .. } }`) read
//! inside that arm through a copy in a word local that is dead there (`w = b;` at the top of the arm, `w` for `b`
//! after it), and the cursor that the same stretch steps (`u8 *p = q + 1;`) kept in another dead word local.
//!
//! A 1,012-instruction N64 actor update (SN GCC 2.7.2, `-G0 -mips3 -O2`) reads a byte script in a goto loop: `lb v1`,
//! then `move a0,v1` and the sign test and the `andi` on `a0`. Written with the `s8` local alone, the test and the
//! `andi` read `v1` and the cursor `p + 1` lands in `a0`: two swapped registers (42). cse makes a copy into a pseudo
//! that lives beyond the block the canonical register of its class, so the later reads use the copy; a word local the
//! function already uses elsewhere is such a pseudo. Keeping the cursor in another reused word local gives it that
//! local's conflicts, which keep it out of `a0`, and global allocation puts it in `a2`: 42 -> 22 with every register
//! right (what is left is the frame). A fresh block local does neither (137 for the copy alone, worse for others).
//!
//! The program: the narrow local (`s8`/`s16`/`u8`/`u16`/`char`/`short`) is tested `!=` against a number and the arm
//! reads it without writing it. A word local (`s32`/`int`, declared with no initializer) is dead there when nothing
//! names it from the earliest label that a later `goto` jumps back to (or the `if` when there is none) to the end of
//! the function, nor anywhere in a C loop that holds the `if`. The copy is the same value (a sign or zero extension that
//! every later read truncates or compares the same). The cursor is a pointer local named only from that region to the
//! end of the `if`/`else`, first by a plain assignment; it is kept as a word with casts back at each read.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close, finditer, group, re, slice, span, Edit};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "narrow_test_wide_copy",
    families: &["narrow_test_wide_copy"],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "narrow_test_wide_copy";
const LIMIT: usize = 6;
/// Word locals tried for the copy, and for the cursor beside each.
const COPIES: usize = 3;
const CURSORS: usize = 2;

type Text = Vec<char>;

fn named(name: &str) -> String {
    format!(r"(?<![\w.])(?<!->){name}(?!\w)")
}

/// `name` written in `text`: assigned, stepped or its address taken.
fn written(text: &[char], name: &str) -> bool {
    re(&format!(r"(?<!->)(?<!\.)\b{name}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)|(?:\+\+|--)\s*{name}\b|\b{name}\s*(?:\+\+|--)|(?&)\s*{name}\b"))
        .search(text, 0)
        .is_some()
}

fn mentions(clean: &[char], name: &str, from: usize, to: usize) -> Vec<usize> {
    finditer(&re(&named(name)), clean, from, to).iter().map(|m| span(m, 0).0).collect()
}

/// The `{` at `open` is a loop's body: `do {`, `for (..) {`, `while (..) {`.
fn loop_body(clean: &[char], open: usize) -> bool {
    let mut k = open;
    while k > 0 && clean[k - 1].is_whitespace() {
        k -= 1;
    }
    let word = |end: usize, w: &str| {
        let n = w.len();
        end >= n && clean[end - n..end].iter().copied().eq(w.chars()) && (end == n || !(clean[end - n - 1].is_alphanumeric() || clean[end - n - 1] == '_'))
    };
    if word(k, "do") {
        return true;
    }
    if k == 0 || clean[k - 1] != ')' {
        return false;
    }
    let mut depth = 0i32;
    let mut j = k;
    while j > 0 {
        j -= 1;
        match clean[j] {
            ')' => depth += 1,
            '(' => {
                depth -= 1;
                if depth == 0 {
                    break;
                }
            }
            _ => {}
        }
    }
    while j > 0 && clean[j - 1].is_whitespace() {
        j -= 1;
    }
    word(j, "for") || word(j, "while")
}

/// The C loops (`{` to past `}`) that hold `at`.
fn loops_around(clean: &[char], opening: usize, at: usize) -> Vec<(usize, usize)> {
    let mut stack: Vec<usize> = vec![];
    for k in opening + 1..at {
        match clean[k] {
            '{' => stack.push(k),
            '}' => {
                stack.pop();
            }
            _ => {}
        }
    }
    stack.into_iter().filter(|&b| loop_body(clean, b)).filter_map(|b| close(clean, b, '{', '}').map(|e| (b, e))).collect()
}

/// Every block (`{` to past `}`) that holds `at`, the function's own body aside.
fn blocks_around(clean: &[char], opening: usize, at: usize) -> Vec<(usize, usize)> {
    let mut stack: Vec<usize> = vec![];
    for k in opening + 1..at {
        match clean[k] {
            '{' => stack.push(k),
            '}' => {
                stack.pop();
            }
            _ => {}
        }
    }
    stack.into_iter().filter_map(|b| close(clean, b, '{', '}').map(|e| (b, e))).collect()
}

/// Where the region a dead local must not be named in starts: the earliest label before `at` that a `goto` at or
/// after `at` jumps to, else `at`.
fn region_start(clean: &[char], opening: usize, end: usize, at: usize) -> usize {
    let mut start = at;
    for m in finditer(&re(&format!(r"(?m)^[ \t]*({IDENT})[ \t]*:(?!:)")), clean, opening + 1, at) {
        let label: String = group(clean, &m, 1).iter().collect();
        if matches!(label.as_str(), "default" | "case") {
            continue;
        }
        if re(&format!(r"\bgoto\s+{label}\s*;")).search(slice(clean, at, end), 0).is_some() {
            start = start.min(span(&m, 0).0);
        }
    }
    start
}

/// Word locals with no initializer that nothing names from `from` to the end of the function nor in `loops`.
fn dead_words(clean: &[char], opening: usize, end: usize, from: usize, loops: &[(usize, usize)], around: &[(usize, usize)]) -> Vec<String> {
    let decl = re(&format!(r"(?m)^[ \t]*(?:s32|int|signed int)[ \t]+({IDENT})[ \t]*;"));
    let mut out: Vec<(u8, usize, String)> = vec![];
    for m in finditer(&decl, clean, opening + 1, end) {
        let name: String = group(clean, &m, 1).iter().collect();
        let after = span(&m, 0).1;
        if after > from || out.iter().any(|(_, _, n)| *n == name) {
            continue;
        }
        if !mentions(clean, &name, from, end).is_empty() || loops.iter().chain(around).any(|&(a, b)| !mentions(clean, &name, a, b).is_empty()) {
            continue;
        }
        if re(&format!(r"(?&)\s*{name}\b")).search(slice(clean, opening, end), 0).is_some() {
            continue;
        }
        let last = mentions(clean, &name, after, from).last().copied().unwrap_or(0);
        out.push((rank(&name), last, name));
    }
    // argument-register locals first, then the nearest earlier use: m2c names a local by the register it held, and the
    // pseudo that takes over its name is pulled toward that register (`var_a0` for the copy and `var_a2` for the
    // cursor gave 22; `sp22`, `temp_v0_12` or a local still used just before the loop gave 52-362)
    out.sort_by(|a, b| a.0.cmp(&b.0).then(b.1.cmp(&a.1)));
    out.into_iter().map(|(_, _, n)| n).collect()
}

/// How likely `name` is to sit in a caller-saved register, from m2c's register-named locals (`var_a0`, `temp_a2_3`).
fn rank(name: &str) -> u8 {
    let Some(m) = re(r"^(?:var|temp)_([avt])[0-9]").match_at(&cs(name), 0) else { return 3 };
    match cs(name)[m[2].unwrap()] {
        'a' => 0,
        'v' => 1,
        _ => 2,
    }
}

struct Site {
    /// first statement of the arm, and its indentation
    head: usize,
    indent: Text,
    narrow: String,
    /// the arm's reads of the narrow local
    reads: Vec<usize>,
    region: usize,
    /// past the whole `if`/`else`
    stop: usize,
    loops: Vec<(usize, usize)>,
    /// the blocks that hold the region: a local named there is live into the test that guards it
    around: Vec<(usize, usize)>,
}

fn sites(source: &[char], clean: &[char], opening: usize, end: usize) -> Vec<Site> {
    let narrow = re(&format!(r"(?m)^[ \t]*(?:s8|s16|u8|u16|char|short|signed char|unsigned char|unsigned short)[ \t]+({IDENT})[ \t]*;"));
    let names: Vec<String> = finditer(&narrow, clean, opening + 1, end).iter().map(|m| group(clean, m, 1).iter().collect()).collect();
    let test = re(&format!(r"\bif\s*\(\s*({IDENT})\s*!=\s*\(?\s*-?\s*(?:0[xX][0-9a-fA-F]+|\d+)\s*\)?\s*\)\s*\{{"));
    let mut out = vec![];
    for m in finditer(&test, clean, opening + 1, end) {
        let n: String = group(clean, &m, 1).iter().collect();
        if !names.contains(&n) {
            continue;
        }
        let (at, brace_end) = span(&m, 0);
        let brace = brace_end - 1;
        let Some(arm_end) = close(clean, brace, '{', '}') else { continue };
        let arm = slice(clean, brace + 1, arm_end - 1);
        if written(arm, &n) {
            continue;
        }
        let reads = mentions(clean, &n, brace + 1, arm_end - 1);
        if reads.is_empty() {
            continue;
        }
        let mut head = brace + 1;
        while head < arm_end - 1 && clean[head].is_whitespace() {
            head += 1;
        }
        let mut line = head;
        while line > 0 && source[line - 1] != '\n' {
            line -= 1;
        }
        if !slice(source, line, head).iter().all(|c| *c == ' ' || *c == '\t') {
            continue;
        }
        let mut stop = arm_end;
        let mut j = arm_end;
        while j < end && clean[j].is_whitespace() {
            j += 1;
        }
        if slice(clean, j, j + 4) == cs("else").as_slice() && !clean.get(j + 4).map_or(false, |c| c.is_alphanumeric() || *c == '_') {
            let mut q = j + 4;
            while q < end && clean[q].is_whitespace() {
                q += 1;
            }
            if q < end && clean[q] == '{' {
                stop = close(clean, q, '{', '}').unwrap_or(arm_end);
            }
        }
        out.push(Site {
            head,
            indent: slice(source, line, head).to_vec(),
            narrow: n,
            reads,
            region: region_start(clean, opening, end, at),
            stop,
            loops: loops_around(clean, opening, at),
            around: blocks_around(clean, opening, region_start(clean, opening, end, at)),
        });
    }
    out
}

/// A pointer local named only between `region` and `stop`, first by `p = expr;`: its edits kept in `word`.
fn cursor(source: &[char], clean: &[char], opening: usize, end: usize, site: &Site, word: &str) -> Vec<Vec<Edit>> {
    let decl = re(&format!(r"(?m)^[ \t]*((?:const[ \t]+)?(?:u8|s8|u16|s16|u32|s32|char|void)[ \t]*\*)[ \t]*({IDENT})[ \t]*;"));
    let mut out = vec![];
    for m in finditer(&decl, clean, opening + 1, site.region) {
        let ty: String = group(clean, &m, 1).iter().filter(|c| !c.is_whitespace()).collect();
        let p: String = group(clean, &m, 2).iter().collect();
        let uses = mentions(clean, &p, span(&m, 0).1, end);
        if uses.len() < 2 || uses[0] < site.region || *uses.last().unwrap() >= site.stop {
            continue;
        }
        let first = uses[0];
        let Some(set) = re(&format!(r"{p}\s*=(?!=)\s*([^;]+);")).match_at(clean, first) else { continue };
        let (vs, ve) = span(&set, 1);
        let value = slice(source, vs, ve).iter().collect::<String>();
        if mentions(clean, &p, vs, ve).len() > 0 || uses[1..].iter().any(|&u| written(slice(clean, u, (u + p.len() + 4).min(end)), &p)) {
            continue;
        }
        let mut edits: Vec<Edit> = vec![(first, span(&set, 0).1, cs(&format!("{word} = (s32)({});", value.trim())))];
        for &u in &uses[1..] {
            edits.push((u, u + p.len(), cs(&format!("({ty})({word})"))));
        }
        out.push(edits);
    }
    out
}

/// `variants(source, name)`: `[(family, new_source)]`, at most `LIMIT`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let (opening, end) = (part.opening, part.end);
    let mut out: Vec<(Text, Text)> = vec![];
    let mut seen: Vec<Text> = vec![source.to_vec()];
    let mut push = |edits: &[Edit], out: &mut Vec<(Text, Text)>| {
        let t = edit(source, edits);
        if !seen.contains(&t) {
            seen.push(t.clone());
            out.push((cs(FAMILY), t));
        }
    };
    for site in sites(source, clean, opening, end) {
        let words = dead_words(clean, opening, end, site.region, &site.loops, &site.around);
        for w in words.iter().take(COPIES) {
            let mut copy: Vec<Edit> = vec![(site.head, site.head, cs(&format!("{w} = {};\n", site.narrow)).into_iter().chain(site.indent.iter().copied()).collect())];
            for &r in &site.reads {
                copy.push((r, r + site.narrow.len(), cs(w)));
            }
            for c in words.iter().filter(|c| *c != w).take(CURSORS) {
                for moved in cursor(source, clean, opening, end, &site, c).into_iter().take(1) {
                    let both: Vec<Edit> = copy.iter().cloned().chain(moved).collect();
                    if both.iter().enumerate().all(|(i, a)| both.iter().skip(i + 1).all(|b| a.1 <= b.0 || b.1 <= a.0 || (a.0 == a.1 && b.0 == b.1 && a.0 != b.0))) {
                        push(&both, &mut out);
                    }
                }
            }
            push(&copy, &mut out);
            if out.len() >= LIMIT {
                break;
            }
        }
        if out.len() >= LIMIT {
            break;
        }
    }
    out.truncate(LIMIT);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "narrow_test_wide_copy.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    const LOOP: &str = "void f(u8 **o, s32 k) {\n    s32 a;\n    s32 b;\n    s8 c;\n    u8 *p;\n    u8 *q;\n\n    a = k * 3;\n    b = a + k;\n    g(a, b);\nloop_1:\n    q = *o;\n    p = q + 1;\n    *o = p;\n    c = q[1];\n    if (c != -1) {\n        if (c < 0) {\n            h(0x100 - (u8)c);\n            goto loop_1;\n        }\n    } else {\n        *o = p - q[2];\n    }\n}\n";

    #[test]
    fn copies_the_byte_into_a_dead_word_and_keeps_the_cursor_in_another() {
        let out = run(LOOP);
        let both = out.iter().find(|t| t.contains("b = (s32)(q + 1);")).unwrap_or_else(|| panic!("{out:?}"));
        assert!(both.contains("    if (c != -1) {\n        a = c;\n        if (a < 0) {\n            h(0x100 - (u8)a);"), "{both}");
        assert!(both.contains("*o = (u8*)(b);") && both.contains("*o = (u8*)(b) - q[2];"), "{both}");
        assert!(out.iter().any(|t| t.contains("a = c;") && t.contains("p = q + 1;")), "{out:?}");
    }

    #[test]
    fn argument_register_locals_are_tried_first() {
        let src = LOOP.replace("s32 a;\n    s32 b;\n", "s32 var_s3;\n    s32 var_a0;\n    s32 temp_a2_3;\n").replace("a = k * 3;\n    b = a + k;\n    g(a, b);", "var_s3 = k;\n    var_a0 = k * 3;\n    temp_a2_3 = var_a0 + k;\n    g(var_s3, var_a0, temp_a2_3);");
        let out = run(&src);
        assert!(out[0].contains("var_a0 = c;") || out[0].contains("temp_a2_3 = c;"), "{}", out[0]);
        assert!(!out[0].contains("var_s3 = c;") && !out[0].contains("var_s3 = (s32)"), "{}", out[0]);
    }

    #[test]
    fn a_word_read_after_the_loop_label_is_not_dead() {
        let src = LOOP.replace("    q = *o;\n", "    q = *o + a;\n");
        let out = run(&src);
        assert!(out.iter().all(|t| !t.contains("a = c;")), "{out:?}");
        assert!(out.iter().any(|t| t.contains("b = c;")), "{out:?}");
    }

    #[test]
    fn a_written_or_untested_narrow_local_is_left() {
        assert!(run(&LOOP.replace("h(0x100 - (u8)c);", "c += 1; h(c);")).is_empty());
        assert!(run(&LOOP.replace("if (c != -1)", "if (k != -1)")).is_empty());
    }

    #[test]
    fn a_word_used_in_an_enclosing_loop_is_not_dead() {
        let src = "void f(s8 *s, s32 n) {\n    s32 w;\n    s8 c;\n    do {\n        w = n;\n        g(w);\n        c = *s++;\n        if (c != 0) {\n            h(c);\n        }\n    } while (--n);\n}\n";
        assert!(run(src).is_empty());
    }
}
