//! Rust-only repair: a block-scoped local written as a function-level variable of the same type that the block
//! never mentions and whose old value is dead after it.
//!
//! GCC 2.8's global allocator orders pseudos by `floor_log2(refs) * refs / live_length` and gives the first free hard
//! register in that order, so which callee-saved register a short block-local gets depends on which other pseudos it
//! competes with. When the original source reused one function-level variable for unrelated values in different
//! sections of a function (a counter read in one `if` arm and again in a later block), the target keeps those values in
//! one register, and a block-local copy of the same role loses it. In a 714-instruction N64 model loader (SN GCC 2.8.1
//! `-O2`, three sections: two format arms and an optional skin block) three such renames moved the score:
//! the first arm's second count written as the skin block's function-level `cnt` (1465 -> 1315), the second arm's
//! `u8 *cursor` written as the function-level allocation pointer `aux` (100 -> 55: `aux` lives into the skin block, so
//! cse keeps the aligned cursor canonical and its copy `start` a plain copy, as in the target), and that arm's first
//! count written as the function-level `format` it was tested against (55 -> 1, then 0 linked). The target's register
//! reuse across sections (the same `$s` register for the arm-1 count, the arm-2 cursor base and the skin index) was
//! the evidence. This is one function's evidence; why the priorities fall that way is a hypothesis.
//!
//! Each child renames one local `L` declared without initializer in a nested block (`TYPE L;`, `TYPE *L;`) to one
//! function-level variable `O` of the identical type when:
//! - `O` is declared at the top level of the body, and inside the block it is mentioned only before `L`'s first use
//!   (the allocation pointer copied into `model` before the cursor is computed);
//! - after the block, `O` is either not mentioned again or its next mention assigns it (`O = ...`, not `==`), so the
//!   value the block leaves in `O` is never read.
//!
//! - inside a loop, `O` is not read again through the back edge: it is not in the loop's condition, and its first
//!   mention in the body is an assignment at the body's top level (a loop-carried accumulator is never taken over).
//!
//! The declaration of `L` is removed and every whole-word `L` in the block becomes `O`.
//!
//! A pointer `L` may also become a word `O` (`u32`, `s32`), which holds it unchanged on these 32-bit targets: reads
//! become `(TYPE *)O` and `L = X;` becomes `O = (u32)(X);`. A block that steps `L`, takes its address or assigns it
//! inside an expression is left alone. In a 684-instruction N64 unpacker (GCC 2.7.2) the target kept a copy's two
//! pointers in the registers of two function-level `u32` counters; no fresh pointer local could outrank them.
use super::integer_repair_support::{edit, view_with_defines, IDENT, INTEGER};
use super::pattern_repairs::{finditer, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "outer_local_reuse",
    families: &["outer_local_reuse"],
    needs: &["source", "name"],
    order: 62,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "outer_local_reuse";
const LIMIT: usize = 24;
/// Pointers written as words, offered after the renames that keep the type.
const AS_WORD_LIMIT: usize = 16;

type Text = Vec<char>;

fn s(t: &[char]) -> String {
    t.iter().collect()
}

fn ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// Start positions of `word` as a whole identifier in `t[from..to]`, skipping member names (`.word`, `->word`).
fn mentions(t: &[char], word: &[char], from: usize, to: usize) -> Vec<usize> {
    let mut out = vec![];
    let mut i = from;
    while i + word.len() <= to {
        if t[i..i + word.len()] == *word
            && (i == 0 || !ident_char(t[i - 1]))
            && t.get(i + word.len()).is_none_or(|c| !ident_char(*c))
        {
            let mut b = i;
            while b > 0 && (t[b - 1] == ' ' || t[b - 1] == '\t') {
                b -= 1;
            }
            let member = b > 0 && (t[b - 1] == '.' || (b > 1 && t[b - 1] == '>' && t[b - 2] == '-'));
            if !member {
                out.push(i);
            }
            i += word.len();
            continue;
        }
        i += 1;
    }
    out
}

/// The brace depth inside the body at each position of `clean` (0 = the function's top level).
fn depths(clean: &[char], open: usize, end: usize) -> Vec<i64> {
    let mut out = vec![-1i64; clean.len()];
    let mut depth = 0i64;
    for i in open + 1..end.saturating_sub(1) {
        out[i] = depth;
        match clean[i] {
            '{' => depth += 1,
            '}' => depth -= 1,
            _ => {}
        }
    }
    out
}

/// The `{` and the position just past the matching `}` of the innermost block holding `at`.
fn block_around(clean: &[char], open: usize, end: usize, at: usize) -> Option<(usize, usize)> {
    let mut level = 0i64;
    let mut k = at;
    let start = loop {
        if k <= open {
            return None;
        }
        k -= 1;
        match clean[k] {
            '}' => level += 1,
            '{' if level == 0 => break k,
            '{' => level -= 1,
            _ => {}
        }
    };
    let mut level = 0i64;
    for (j, c) in clean.iter().enumerate().take(end).skip(start) {
        match c {
            '{' => level += 1,
            '}' => {
                level -= 1;
                if level == 0 {
                    return Some((start, j + 1));
                }
            }
            _ => {}
        }
    }
    None
}

/// Whether the statement at `at` sets `word` whatever it held: `word = E;` starting a statement, `word` not in `E`.
fn sets(clean: &[char], word: &[char], at: usize) -> bool {
    let mut b = at;
    while b > 0 && clean[b - 1].is_whitespace() {
        b -= 1;
    }
    let mut k = at + word.len();
    while k < clean.len() && clean[k].is_whitespace() {
        k += 1;
    }
    let stop = (k..clean.len()).find(|&i| clean[i] == ';').unwrap_or(clean.len());
    // or a `for`'s first clause, which runs whenever the statement does
    let mut w = b.saturating_sub(1);
    while w > 0 && clean[w - 1].is_whitespace() {
        w -= 1;
    }
    let looping = b > 0 && clean[b - 1] == '(' && w >= 3 && clean[w - 3..w] == ['f', 'o', 'r'];
    b > 0
        && (looping || matches!(clean[b - 1], ';' | '{' | '}'))
        && clean.get(k) == Some(&'=')
        && clean.get(k + 1) != Some(&'=')
        && mentions(clean, word, k + 1, stop).is_empty()
}

/// Whether the next mention of `word` from `from` sets it on every path there, or there is none.
fn dead_after(clean: &[char], word: &[char], from: usize, to: usize) -> bool {
    let Some(&at) = mentions(clean, word, from, to).first() else { return true };
    let (mut depth, mut floor) = (0i64, 0i64);
    for &c in &clean[from..at] {
        depth += i64::from(c == '{') - i64::from(c == '}');
        floor = floor.min(depth);
    }
    // inside a block of its own it may not run; a jump may go round it
    depth == floor && sets(clean, word, at) && re(r"\b(?:goto|break|continue|case|default)\b").search(&clean[from..at], 0).is_none()
}

/// Whether no `goto` back to a label before the block at `[bstart, bend)` can read `word` again: a loop m2c wrote with
/// a label, which holds the block, must not mention `word` outside it.
fn dead_around_jumps(clean: &[char], word: &[char], open: usize, end: usize, bstart: usize, bend: usize) -> bool {
    finditer(&re(&format!(r"\bgoto\s+({IDENT})")), clean, bend, end).iter().all(|m| {
        let label = s(&clean[m[2].unwrap()..m[3].unwrap()]);
        finditer(&re(&format!(r"(?<=[;{{}}:])\s*{label}\s*:(?!:)")), clean, open, bstart).iter().all(|found| {
            let from = found[1].unwrap();
            mentions(clean, word, from, bstart).is_empty() && mentions(clean, word, bend, m[0].unwrap()).is_empty()
        })
    })
}

/// The loops whose bodies hold `at`, innermost first: `(body_open, body_close, header)`, where `header` is the
/// `(...)` of a `while`/`for` before the body or of a `do`'s `while` after it.
fn loops_around(clean: &[char], open: usize, end: usize, at: usize) -> Vec<(usize, usize, (usize, usize))> {
    let mut out = vec![];
    let mut k = at;
    while let Some((bopen, bclose)) = block_around(clean, open, end, k) {
        k = bopen;
        let mut b = bopen;
        while b > open && clean[b - 1].is_whitespace() {
            b -= 1;
        }
        let word_before = |to: usize| -> String {
            let from = (open..to).rev().find(|&i| !ident_char(clean[i])).map_or(open, |i| i + 1);
            s(&clean[from..to])
        };
        if b > open && clean[b - 1] == ')' {
            let mut depth = 0i64;
            let mut p = b - 1;
            loop {
                match clean[p] {
                    ')' => depth += 1,
                    '(' => {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                    }
                    _ => {}
                }
                if p <= open {
                    break;
                }
                p -= 1;
            }
            let mut q = p;
            while q > open && clean[q - 1].is_whitespace() {
                q -= 1;
            }
            let w = word_before(q);
            if w == "while" || w == "for" {
                out.push((bopen, bclose, (p, b)));
            }
        } else if word_before(b) == "do" {
            // `do { ... } while (...)`: the condition after the body
            let mut q = bclose;
            while q < end && clean[q].is_whitespace() {
                q += 1;
            }
            let hstart = (q..end).find(|&i| clean[i] == '(').unwrap_or(q);
            let hend = (hstart..end).find(|&i| clean[i] == ';').unwrap_or(hstart);
            out.push((bopen, bclose, (hstart, hend)));
        }
    }
    out
}

/// Whether `word`'s value at the end of the block `[bstart, bend)` is never read again through an enclosing loop's
/// back edge: in every enclosing loop, `word` is not in the loop's condition, and its first mention in the body
/// before the block (or, with none there, after the block) assigns it at the body's top level.
fn dead_around_loops(clean: &[char], depth: &[i64], word: &[char], open: usize, end: usize, bstart: usize, bend: usize) -> bool {
    for (lopen, lclose, (hstart, hend)) in loops_around(clean, open, end, bstart) {
        if !mentions(clean, word, hstart, hend).is_empty() {
            return false;
        }
        let first = mentions(clean, word, lopen + 1, bstart)
            .first()
            .or(mentions(clean, word, bend, lclose).first())
            .copied();
        let Some(at) = first else { continue };
        let mut k = at + word.len();
        while k < lclose && (clean[k] == ' ' || clean[k] == '\t') {
            k += 1;
        }
        if !sets(clean, word, at) || depth[at] != depth[lopen] + 1 {
            return false;
        }
    }
    true
}

fn norm(ty: &str) -> String {
    ty.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The edits that write the pointer `word` (`ty *`, used at `uses`) as the integer `o`; None when a use can't be.
fn as_word(clean: &[char], uses: &[usize], word: &[char], o: &[char], ty: &str, int: &str) -> Option<Vec<(usize, usize, Text)>> {
    let mut edits = vec![];
    let cast = format!("({} {}){}", ty.trim_end_matches('*'), "*".repeat(ty.len() - ty.trim_end_matches('*').len()), s(o));
    for &u in uses {
        let mut before = u;
        while before > 0 && clean[before - 1].is_whitespace() {
            before -= 1;
        }
        let prev = &clean[..before];
        let mut after = u + word.len();
        while after < clean.len() && clean[after].is_whitespace() {
            after += 1;
        }
        let next = |k: usize| clean.get(after + k).copied().unwrap_or(' ');
        // stepped, or its address taken (`a & L` reads as the latter too, which only costs a child)
        let stepped = matches!(next(0), '+' | '-') && (next(1) == next(0) || next(1) == '=')
            || prev.ends_with(&['+', '+']) || prev.ends_with(&['-', '-'])
            || prev.ends_with(&['&']) && !prev.ends_with(&['&', '&'])
            || matches!(next(0), '*' | '/' | '%' | '&' | '|' | '^') && next(1) == '='
            || matches!(next(0), '<' | '>') && next(1) == next(0) && next(2) == '=';
        if stepped {
            return None;
        }
        if next(0) == '=' && next(1) != '=' {
            if !matches!(prev.last(), Some(';' | '{' | '}')) {
                return None;
            }
            let mut value = after + 1;
            while clean.get(value).is_some_and(|c| c.is_whitespace()) {
                value += 1;
            }
            let (mut depth, mut end) = (0i64, value);
            loop {
                match clean.get(end)? {
                    '(' | '[' => depth += 1,
                    ')' | ']' => depth -= 1,
                    ',' | '{' if depth == 0 => return None,
                    ';' if depth == 0 => break,
                    _ => {}
                }
                end += 1;
            }
            edits.push((u, u + word.len(), o.to_vec()));
            edits.push((value, value, cs(&format!("({int})("))));
            edits.push((end, end, cs(")")));
            continue;
        }
        // `L[i]`, `L->m`: the cast binds looser than these
        let tight = next(0) == '[' || next(0) == '.' || next(0) == '-' && next(1) == '>';
        edits.push((u, u + word.len(), cs(&if tight { format!("({cast})") } else { cast.clone() })));
    }
    edits.sort_by_key(|e| (e.0, e.1));
    Some(edits)
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some((part, _)) = view_with_defines(source, name) else { return vec![] };
    let clean = &part.clean;
    let (open, end) = (part.opening, part.end);
    let depth = depths(clean, open, end);
    // `TYPE name;`, `TYPE *name;` (group 1 the base type, 2 the stars, 3 the name).
    let local = re(&format!(r"\b({INTEGER}|f32|f64|float|double|{IDENT})[ \t]*(\**)[ \t]*({IDENT})[ \t]*;"));
    let outer = re(&format!(r"\b({INTEGER}|f32|f64|float|double|{IDENT})[ \t]*(\**)[ \t]*({IDENT})[ \t]*[;=]"));
    let keywords = ["return", "goto", "break", "continue", "case", "default", "else", "do", "sizeof"];
    let is_type = |base: &str, stars: &str| {
        !keywords.contains(&base) && (!stars.is_empty() || re(&format!(r"^{INTEGER}$|^f32$|^f64$|^float$|^double$")).search(&cs(base), 0).is_some())
    };

    let mut tops: Vec<(String, String)> = vec![];
    for m in finditer(&outer, clean, open + 1, end.saturating_sub(1)) {
        if depth[m[0].unwrap()] != 0 {
            continue;
        }
        let base = s(&clean[m[2].unwrap()..m[3].unwrap()]);
        let stars = s(&clean[m[4].unwrap()..m[5].unwrap()]);
        if !is_type(&base, &stars) {
            continue;
        }
        let word = s(&clean[m[6].unwrap()..m[7].unwrap()]);
        tops.push((format!("{}{}", norm(&base), stars), word));
    }

    let mut out: Vec<(Text, Text)> = vec![];
    let mut found: Vec<(usize, Text)> = vec![];
    let mut worded: Vec<(usize, Text)> = vec![];
    for m in finditer(&local, clean, open + 1, end.saturating_sub(1)) {
        let at = m[0].unwrap();
        if depth[at] < 1 || (at > 0 && ident_char(clean[at - 1])) {
            continue;
        }
        // A declaration starts a statement: only blanks back to the previous `;`, `{` or `}`.
        let mut b = at;
        while b > 0 && clean[b - 1].is_whitespace() {
            b -= 1;
        }
        if b > 0 && !matches!(clean[b - 1], ';' | '{' | '}') {
            continue;
        }
        let base = s(&clean[m[2].unwrap()..m[3].unwrap()]);
        let stars = s(&clean[m[4].unwrap()..m[5].unwrap()]);
        if !is_type(&base, &stars) {
            continue;
        }
        let ty = format!("{}{}", norm(&base), stars);
        let word: Text = clean[m[6].unwrap()..m[7].unwrap()].to_vec();
        let Some((bstart, bend)) = block_around(clean, open, end, at) else { continue };
        let uses: Vec<usize> = mentions(clean, &word, m[1].unwrap(), bend);
        if uses.is_empty() {
            continue;
        }
        // The line the declaration is on, with its indentation and newline, is removed.
        let line_start = (bstart..at).rev().find(|&k| clean[k] == '\n').map_or(at, |k| k + 1);
        let blank_before = clean[line_start..at].iter().all(|c| *c == ' ' || *c == '\t');
        let mut line_end = m[1].unwrap();
        if blank_before && clean.get(line_end) == Some(&'\n') {
            line_end += 1;
        }
        let decl_span = if blank_before { (line_start, line_end) } else { (at, m[1].unwrap()) };
        for (oty, oname) in &tops {
            let holds = !stars.is_empty() && matches!(oty.as_str(), "u32" | "s32");
            if (*oty != ty && !holds) || cs(oname) == word {
                continue;
            }
            let o = cs(oname);
            // `O` may be read or written in the block only before `L`'s first use: from there on its value is dead.
            if mentions(clean, &o, bstart, bend).iter().any(|&k| k >= uses[0]) || !dead_after(clean, &o, bend, end.saturating_sub(1))
                || !dead_around_loops(clean, &depth, &o, open, end, bstart, bend)
                || !dead_around_jumps(clean, &o, open, end, bstart, bend)
            {
                continue;
            }
            let mut edits = vec![(decl_span.0, decl_span.1, vec![])];
            if holds {
                let Some(more) = as_word(clean, &uses, &word, &o, &ty, oty) else { continue };
                edits.extend(more);
            } else {
                edits.extend(uses.iter().map(|&u| (u, u + word.len(), o.clone())));
            }
            let child = edit(source, &edits);
            if child != source {
                // How long `O` has been unused when `L` takes it over: its last mention before `L`'s first use.
                let last = mentions(clean, &o, open + 1, uses[0]).last().copied();
                let gap = last.map_or(usize::MAX, |k| uses[0] - k);
                if holds { &mut worded } else { &mut found }.push((gap, child));
            }
        }
    }
    // The outer variable that went unused most recently first (the arm's own `format`, the pointer it just copied):
    // a long function offers more pairs than the cap.
    found.sort_by_key(|x| x.0);
    worded.sort_by_key(|x| x.0);
    for (_, child) in found.into_iter().take(LIMIT).chain(worded.into_iter().take(AS_WORD_LIMIT)) {
        out.push((cs(FAMILY), child));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "outer_local_reuse.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "void f(s32 flags) {\n    u8 *aux;\n    s32 format;\n    format = g();\n    if (format == 1) {\n        u8 *cursor;\n        s32 n0;\n        n0 = h();\n        cursor = aux + n0;\n        k(cursor, n0);\n    }\n    aux = m();\n    k(aux, 0);\n}\n";

    #[test]
    fn renames_a_block_local_to_a_dead_outer_variable() {
        let res = variants(&cs(SRC), &cs("f"));
        let kids: Vec<String> = res.iter().map(|x| s(&x.1)).collect();
        // `n0` -> `format` (dead after the block), then `cursor` as a word in `format`; `cursor` -> `aux` is refused
        // (the block reads `aux`).
        assert_eq!(kids.len(), 2, "{kids:?}");
        assert!(kids[0].contains("    if (format == 1) {\n        u8 *cursor;\n        format = h();\n        cursor = aux + format;\n        k(cursor, format);"), "{}", kids[0]);
    }

    #[test]
    fn renames_a_pointer_when_the_outer_one_is_reassigned_later() {
        let src = "void f(void) {\n    u8 *aux;\n    u8 *model;\n    aux = a();\n    model = aux;\n    {\n        u8 *cursor;\n        cursor = model + 4;\n        k(cursor);\n    }\n    aux = m();\n    k(aux);\n}\n";
        let res = variants(&cs(src), &cs("f"));
        let kids: Vec<String> = res.iter().map(|x| s(&x.1)).collect();
        assert!(kids.iter().any(|k| k.contains("    {\n        aux = model + 4;\n        k(aux);\n    }")), "{kids:?}");
        // `model` is read after the block (`k(aux)` does not, but nothing assigns `model` first): never offered.
        assert!(!kids.iter().any(|k| k.contains("model = model + 4")), "{kids:?}");
    }

    #[test]
    fn renames_into_an_outer_variable_the_block_finished_with() {
        let src = "void f(void) {\n    u8 *aux;\n    u8 *model;\n    if (g()) {\n        u8 *cursor;\n        aux = a();\n        model = aux;\n        cursor = model + 4;\n        k(cursor);\n    }\n    aux = m();\n    k(aux, model);\n}\n";
        let res = variants(&cs(src), &cs("f"));
        let kids: Vec<String> = res.iter().map(|x| s(&x.1)).collect();
        assert!(kids.iter().any(|k| k.contains("        model = aux;\n        aux = model + 4;\n        k(aux);")), "{kids:?}");
    }

    #[test]
    fn leaves_an_outer_variable_read_after_the_block_or_of_another_type() {
        let src = "void f(void) {\n    s32 keep;\n    s16 other;\n    keep = 1;\n    {\n        s32 t;\n        t = g();\n        h(t);\n    }\n    h(keep);\n}\n";
        assert!(variants(&cs(src), &cs("f")).is_empty());
    }

    #[test]
    fn leaves_a_variable_whose_old_value_may_still_be_read() {
        let base = "void f(s32 c) {\n    s32 acc;\n    acc = 0;\n    {\n        s32 t;\n        t = g();\n        h(t);\n    }\n    acc = 1;\n    h(acc);\n}\n";
        assert!(!variants(&cs(base), &cs("f")).is_empty());
        for after in ["acc = acc + 1;", "if (c) acc = 1;", "if (c) {\n        acc = 1;\n    }", "if (c) {\n        goto L;\n    }\n    acc = 1;\n    L:"] {
            assert!(variants(&cs(&base.replace("acc = 1;", after)), &cs("f")).is_empty(), "{after}");
        }
        let looped = base.replace("    {\n        s32 t;", "loop_1:\n    k(acc);\n    {\n        s32 t;").replace("    acc = 1;\n", "    if (c) {\n        goto loop_1;\n    }\n    acc = 1;\n");
        assert!(variants(&cs(&looped), &cs("f")).is_empty(), "{looped}");
    }

    #[test]
    fn writes_a_pointer_as_a_dead_word() {
        let src = "void f(u8 *a) {\n    u32 i;\n    u32 n;\n    n = g();\n    {\n        u8 *in;\n        in = a + 12;\n        if (in[0] >= *in) {\n            k(in, n);\n        }\n        in = a;\n        k(in, n);\n    }\n    for (i = 0; i < n; i++) {\n        k(a, i);\n    }\n}\n";
        let kids: Vec<String> = variants(&cs(src), &cs("f")).iter().map(|x| s(&x.1)).collect();
        assert_eq!(kids.len(), 1, "{kids:?}");
        assert!(kids[0].contains("        i = (u32)(a + 12);\n        if (((u8 *)i)[0] >= *(u8 *)i) {\n            k((u8 *)i, n);\n        }\n        i = (u32)(a);\n        k((u8 *)i, n);"), "{}", kids[0]);
        // stepped, addressed or assigned inside an expression: a word would not do the same
        for other in ["in++;", "in += 4;", "g(&in);", "a = in = a;"] {
            let changed = src.replace("        in = a;\n", &format!("        in = a;\n        {other}\n"));
            assert!(variants(&cs(&changed), &cs("f")).is_empty(), "{other}");
        }
    }

    #[test]
    fn leaves_a_loop_carried_variable_alone() {
        // `acc` is read at the top of every pass: a block of the loop must not take it over, though nothing after the
        // loop reads it.
        let src = "void f(s32 n, s32 d) {\n    s32 acc;\n    s32 i;\n    acc = 0;\n    for (i = 0; i < n; i++) {\n        acc += d;\n        if (i & 1) {\n            s32 t;\n            t = n - i;\n            h(t, acc);\n        }\n    }\n}\n";
        let kids: Vec<String> = variants(&cs(src), &cs("f")).iter().map(|x| s(&x.1)).collect();
        assert!(!kids.iter().any(|k| k.contains("acc = n - i")), "{kids:?}");
        // a variable the loop sets first at its top level is free again at the end of the pass
        let fresh = src.replace("        acc += d;\n", "        acc = d;\n").replace("h(t, acc)", "h(t, d)");
        let kids: Vec<String> = variants(&cs(&fresh), &cs("f")).iter().map(|x| s(&x.1)).collect();
        assert!(kids.iter().any(|k| k.contains("acc = n - i")), "{kids:?}");
        // read in the loop's condition
        let cond = src.replace("i < n; i++", "i < acc; i++").replace("        acc += d;\n", "        acc = d;\n").replace("h(t, acc)", "h(t, d)");
        let kids: Vec<String> = variants(&cs(&cond), &cs("f")).iter().map(|x| s(&x.1)).collect();
        assert!(!kids.iter().any(|k| k.contains("acc = n - i")), "{kids:?}");
    }
}
