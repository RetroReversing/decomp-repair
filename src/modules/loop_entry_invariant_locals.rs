//! Three loop-invariant values of a table-clearing function written the way its source held them, as one child:
//! the literal a counted `do { *(s32 *)p = 1; ... } while (n >= 0);` fill stores, set into a local at the very top
//! of the body; a `char` table that a halfword-scaled index (`* 2`) is added to, read into an integer local just
//! before the statement in front of the loop that walks it, and stored through as `s16`; and the search's
//! `do { ... } while (0);` fences opened.
//!
//! Found on a clear routine (SN GCC 2.8.1, `sn-n64-281 -G0 -mips3 -O2`, 40 instructions) that fills a word table
//! with 1, clears a 4 x 62 halfword table row by row and clears a byte table. m2c typed the halfword table `char[]`
//! and its store `sb` (320); the halfword store alone gave 120, with the target's `li $a1, 1` scheduled first and
//! its `move $a1, $a2` after the table address. The literal held in a local set first put the `li` first, but only
//! with the fence around the global stores opened (120 with it, 280 opened alone, 60 together); the table address
//! read into a local between the two counter initialisations put the copy after it, and only an integer local
//! gave the target's `addu $v0, $v1, $a3` operand order (a `char *` local: 5, `s32`: 0). Hypothesis: the local
//! is set at the entry (a constant pseudo with an early birth), and the integer base keeps the address the second
//! PLUS operand where a pointer is canonicalised first. Each edit alone is neutral or worse, so they come as one
//! child (also as the subsets, for functions that need fewer).
//!
//! Offered only when the store is an integer literal through a cast pointer local inside a `do { } while` with a
//! condition other than 0, and (for the base) the table is declared `extern char NAME[];` and the target has an
//! `sh` store.
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "loop_entry_invariant_locals",
    families: &["loop_entry_invariant_locals"],
    needs: &["source", "name", "asm"],
    order: 183,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "loop_entry_invariant_locals";
const CONST_LOCAL: &str = "loop_fill_value";

type Text = Vec<char>;

fn is_ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// The matching close of the bracket at `open` (`(`/`)` or `{`/`}`).
fn close_of(t: &[char], open: usize) -> Option<usize> {
    let (o, c) = (t[open], if t[open] == '(' { ')' } else { '}' });
    let mut depth = 0i32;
    for (i, &ch) in t.iter().enumerate().skip(open) {
        if ch == o {
            depth += 1;
        } else if ch == c {
            depth -= 1;
            if depth == 0 {
                return Some(i);
            }
        }
    }
    None
}

/// Positions of the word `w` (whole identifier) in `t[from..to]`.
fn words(t: &[char], w: &str, from: usize, to: usize) -> Vec<usize> {
    let w: Text = w.chars().collect();
    let mut out = vec![];
    if w.is_empty() {
        return out;
    }
    let mut i = from;
    while i + w.len() <= to {
        if t[i..i + w.len()] == w[..]
            && (i == 0 || !is_ident(t[i - 1]))
            && (i + w.len() >= t.len() || !is_ident(t[i + w.len()]))
        {
            out.push(i);
            i += w.len();
        } else {
            i += 1;
        }
    }
    out
}

fn skip_ws(t: &[char], mut i: usize) -> usize {
    while i < t.len() && t[i].is_whitespace() {
        i += 1;
    }
    i
}

/// The body braces `(open, close)` of the function `name`'s definition.
fn body(t: &[char], name: &str) -> Option<(usize, usize)> {
    for at in words(t, name, 0, t.len()) {
        let p = skip_ws(t, at + name.chars().count());
        if p >= t.len() || t[p] != '(' {
            continue;
        }
        let close = close_of(t, p)?;
        let b = skip_ws(t, close + 1);
        if b < t.len() && t[b] == '{' {
            return Some((b, close_of(t, b)?));
        }
    }
    None
}

fn starts(t: &[char], at: usize, s: &str) -> bool {
    let s: Text = s.chars().collect();
    at + s.len() <= t.len() && t[at..at + s.len()] == s[..]
}

fn line_start(t: &[char], at: usize) -> usize {
    t[..at].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1)
}

/// `do {` ... `} while (0);` fences in `(open, close)`: (start of `do`, end of `{`, the `}`, end of `;`).
fn fences(t: &[char], open: usize, close: usize) -> Vec<(usize, usize, usize, usize)> {
    let mut out = vec![];
    for d in words(t, "do", open, close) {
        let b = skip_ws(t, d + 2);
        if b >= close || t[b] != '{' {
            continue;
        }
        let Some(e) = close_of(t, b) else { continue };
        let w = skip_ws(t, e + 1);
        if !starts(t, w, "while") {
            continue;
        }
        let p = skip_ws(t, w + 5);
        if p >= close || t[p] != '(' {
            continue;
        }
        let Some(pc) = close_of(t, p) else { continue };
        let cond: String = t[p + 1..pc].iter().filter(|c| !c.is_whitespace()).collect();
        let semi = skip_ws(t, pc + 1);
        if cond == "0" && semi < t.len() && t[semi] == ';' {
            out.push((d, b + 1, e, semi + 1));
        }
    }
    out
}

/// The first statement after the body's declarations: the start of the first line that is not a declaration.
fn first_statement(t: &[char], open: usize, close: usize) -> usize {
    let mut i = open + 1;
    let types = ["s8", "u8", "s16", "u16", "s32", "u32", "s64", "u64", "f32", "f64", "char", "short", "int", "long",
        "unsigned", "signed", "void", "struct", "const", "volatile", "M2C_UNK", "M2C_UNK8", "M2C_UNK16", "M2C_UNK32"];
    while i < close {
        let s = skip_ws(t, i);
        let mut e = s;
        while e < close && is_ident(t[e]) {
            e += 1;
        }
        let word: String = t[s..e].iter().collect();
        if !types.contains(&word.as_str()) {
            return line_start(t, s);
        }
        match t[s..close].iter().position(|&c| c == ';') {
            Some(p) => i = s + p + 1,
            None => return line_start(t, s),
        }
    }
    close
}

struct Edit(usize, usize, Text);

fn apply(t: &[char], mut edits: Vec<Edit>) -> Text {
    edits.sort_by_key(|e| (e.0, e.1));
    let mut out = vec![];
    let mut at = 0;
    for Edit(a, b, new) in edits {
        if a < at {
            return t.to_vec();
        }
        out.extend_from_slice(&t[at..a]);
        out.extend(new);
        at = b;
    }
    out.extend_from_slice(&t[at..]);
    out
}

/// The literal fill: (literal span, literal text) of `*(INT *)ident = LIT;` inside a counted `do { } while (c)`.
fn fill_literal(t: &[char], open: usize, close: usize) -> Option<(usize, usize, String)> {
    let ints = ["s32", "u32", "int", "s16", "u16", "s8", "u8"];
    for d in words(t, "do", open, close) {
        let b = skip_ws(t, d + 2);
        if b >= close || t[b] != '{' {
            continue;
        }
        let e = close_of(t, b)?;
        let w = skip_ws(t, e + 1);
        if !starts(t, w, "while") {
            continue;
        }
        let p = skip_ws(t, w + 5);
        let cond: String = match (p < close && t[p] == '(').then(|| close_of(t, p)).flatten() {
            Some(pc) => t[p + 1..pc].iter().filter(|c| !c.is_whitespace()).collect(),
            None => continue,
        };
        if cond == "0" {
            continue;
        }
        let mut i = b + 1;
        while i < e {
            if starts(t, i, "*(") {
                let mut k = skip_ws(t, i + 2);
                let s = k;
                while k < e && is_ident(t[k]) {
                    k += 1;
                }
                let ty: String = t[s..k].iter().collect();
                let k = skip_ws(t, k);
                if ints.contains(&ty.as_str()) && k + 1 < e && t[k] == '*' {
                    let k = skip_ws(t, k + 1);
                    if k < e && t[k] == ')' {
                        let mut v = skip_ws(t, k + 1);
                        let vs = v;
                        while v < e && is_ident(t[v]) {
                            v += 1;
                        }
                        let eq = skip_ws(t, v);
                        if v > vs && eq + 1 < e && t[eq] == '=' && t[eq + 1] != '=' {
                            let ls = skip_ws(t, eq + 1);
                            let mut le = ls;
                            while le < e && is_ident(t[le]) {
                                le += 1;
                            }
                            let lit: String = t[ls..le].iter().collect();
                            let semi = skip_ws(t, le);
                            let number = lit.starts_with(|c: char| c.is_ascii_digit());
                            if number && lit != "0" && semi < e && t[semi] == ';' {
                                return Some((ls, le, lit));
                            }
                        }
                    }
                }
            }
            i += 1;
        }
    }
    None
}

/// `*(EXPR + TABLE) = LIT;` with `* 2` in EXPR and `extern char TABLE[];`: (store start `*`, EXPR open, EXPR
/// close, TABLE position, TABLE name, the enclosing loop's head at the body's top level).
fn halfword_store(t: &[char], open: usize, close: usize) -> Option<(usize, usize, usize, usize, String, usize)> {
    let decls: String = t[..open].iter().collect();
    let mut i = open + 1;
    while i < close {
        if t[i] == '*' && i + 1 < close && t[i + 1] == '(' && (i == 0 || matches!(t[i - 1], ' ' | '\t' | '\n' | '{' | ';')) {
            let po = i + 1;
            let pc = close_of(t, po)?;
            let after = skip_ws(t, pc + 1);
            if after < close && t[after] == '=' && t[after + 1] != '=' {
                let inner: String = t[po + 1..pc].iter().collect();
                let flat: String = inner.chars().filter(|c| !c.is_whitespace()).collect();
                if flat.contains("*2") {
                    // The table: the last identifier after a top-level `+`.
                    let mut e = pc;
                    while e > po && t[e - 1].is_whitespace() {
                        e -= 1;
                    }
                    let mut s = e;
                    while s > po && is_ident(t[s - 1]) {
                        s -= 1;
                    }
                    let table: String = t[s..e].iter().collect();
                    let before = t[po + 1..s].iter().rev().find(|c| !c.is_whitespace());
                    let declared = decls.contains(&format!("extern char {table}[];"));
                    if before == Some(&'+') && declared && !table.is_empty() {
                        // The enclosing loop head at the body's top level.
                        let mut depth = 0i32;
                        let mut head = None;
                        let mut k = open + 1;
                        let mut stmt = open + 1;
                        let mut parens = 0i32;
                        while k < i {
                            match t[k] {
                                '{' => depth += 1,
                                '}' => depth -= 1,
                                '(' => parens += 1,
                                ')' => parens -= 1,
                                _ => {}
                            }
                            if depth == 0 && parens == 0 && matches!(t[k], ';' | '}' | '{') {
                                stmt = k + 1;
                            }
                            k += 1;
                        }
                        let s0 = skip_ws(t, stmt);
                        if starts(t, s0, "for") || starts(t, s0, "while") || starts(t, s0, "do") {
                            head = Some(s0);
                        }
                        return head.map(|h| (i, po, pc, s, table, h));
                    }
                }
            }
        }
        i += 1;
    }
    None
}

/// `variants(source, name, asm)`: the combined child first, then its subsets.
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let name: String = name.iter().collect();
    let Some((open, close)) = body(source, &name) else { return vec![] };
    let mut out: Vec<(Text, Text)> = vec![];
    let push = |out: &mut Vec<(Text, Text)>, t: Text| {
        if t != source && !out.iter().any(|(_, o)| *o == t) {
            out.push((cs(FAMILY), t));
        }
    };
    let first = first_statement(source, open, close);
    let indent: String = {
        let s = skip_ws(source, first);
        source[first..s].iter().filter(|&&c| c == ' ' || c == '\t').collect()
    };
    let fence_edits: Vec<Edit> = fences(source, open, close)
        .into_iter()
        .flat_map(|(d, b, e, semi)| [Edit(d, b, vec![]), Edit(e, semi, vec![])])
        .collect();
    let has_const_local = !words(source, CONST_LOCAL, 0, source.len()).is_empty();
    let fill = fill_literal(source, open, close).filter(|_| !has_const_local);
    let const_edits = |lit: &(usize, usize, String)| -> Vec<Edit> {
        vec![
            Edit(open + 1, open + 1, cs(&format!("\n{indent}s32 {CONST_LOCAL};"))),
            Edit(first, first, cs(&format!("{indent}{CONST_LOCAL} = {};\n", lit.2))),
            Edit(lit.0, lit.1, cs(CONST_LOCAL)),
        ]
    };
    let asm_text: String = asm.iter().collect();
    let has_sh = asm_text.split(|c: char| !c.is_ascii_alphanumeric()).any(|w| w == "sh");
    let store = if has_sh { halfword_store(source, open, close) } else { None };
    // Base insertion points: before the last statement in front of the loop head, and at the loop head.
    let base_edits = |st: &(usize, usize, usize, usize, String, usize)| -> Vec<Vec<Edit>> {
        let (star, po, _pc, tpos, table, head) = st;
        let local = format!("{table}_base");
        if !words(source, &local, 0, source.len()).is_empty() {
            return vec![];
        }
        let head_line = line_start(source, *head);
        let mut points = vec![];
        let prev_end = source[..head_line].iter().rposition(|&c| c == ';');
        if let Some(pe) = prev_end.filter(|&p| p > first) {
            let prev_line = line_start(source, pe);
            let ps = skip_ws(source, prev_line);
            if ps > first && source[ps] != '}' {
                points.push(prev_line);
            }
        }
        points.push(head_line);
        points
            .into_iter()
            .map(|at| {
                let ind: String = source[at..skip_ws(source, at)].iter().filter(|&&c| c == ' ' || c == '\t').collect();
                vec![
                    Edit(open + 1, open + 1, cs(&format!("\n{indent}s32 {local};"))),
                    Edit(at, at, cs(&format!("{ind}{local} = (s32){table};\n"))),
                    Edit(*star, *po, cs("*(s16 *)")),
                    Edit(*tpos, tpos + table.chars().count(), cs(&local)),
                ]
            })
            .collect()
    };
    let bases: Vec<Vec<Edit>> = store.as_ref().map(base_edits).unwrap_or_default();
    let clone = |v: &[Edit]| -> Vec<Edit> { v.iter().map(|e| Edit(e.0, e.1, e.2.clone())).collect() };
    let merge = |parts: &[&[Edit]]| -> Text {
        // Declarations at the body's opening share a position: join them in order.
        let mut decl = vec![];
        let mut rest = vec![];
        for p in parts {
            for e in clone(p) {
                if e.0 == open + 1 && e.1 == open + 1 {
                    decl.extend(e.2);
                } else {
                    rest.push(e);
                }
            }
        }
        if !decl.is_empty() {
            rest.push(Edit(open + 1, open + 1, decl));
        }
        // Insertions at one point keep the order given.
        let mut joined: Vec<Edit> = vec![];
        for e in rest {
            if let Some(j) = joined.iter_mut().find(|j| j.0 == e.0 && j.1 == e.1 && e.0 == e.1) {
                j.2.extend(e.2);
            } else {
                joined.push(e);
            }
        }
        apply(source, joined)
    };
    let c = fill.as_ref().map(const_edits).unwrap_or_default();
    for b in &bases {
        push(&mut out, merge(&[&fence_edits, &c, b]));
    }
    if !c.is_empty() {
        push(&mut out, merge(&[&fence_edits, &c]));
    }
    for b in &bases {
        push(&mut out, merge(&[&fence_edits, b]));
        push(&mut out, merge(&[b]));
    }
    if !c.is_empty() && !bases.is_empty() {
        for b in &bases {
            push(&mut out, merge(&[&c, b]));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "loop_entry_invariant_locals.variants" => {
            let asm = if a.len() > 2 { text(a[2]) } else { vec![] };
            Some(list(&variants(&text(a[0]), &text(a[1]), &asm), |(f, t)| tuple(&[s(f), s(t)])))
        }
        n if n.starts_with("loop_entry_invariant_locals.") => Some("ni".into()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The clear routine's saved best (320 under `sn-n64-281 -G0 -mips3 -O2`).
    const SAVED: &str = r#"extern char D_8009C220[];
extern char D_8009C240[];
extern char D_8009C430[];
extern s16 D_8009C528;
extern s16 D_8009C52A;

void func_8003FD9C(void) {
    char *__base_D_8009C220;
    char *var_v1_1;
    char *var_v1_2_;
    s32 var_a0;
    s32 var_a0_2;
    s32 var_a1;
    s32 var_a2;
    s32 var_v1_3;
    char *var_v0;

    var_a0 = 0x3D;
    var_v1_1 = D_8009C430;
    var_v1_2_ = var_v1_1 + (0xF4);
    D_8009C528 = 0;
    do { D_8009C52A = 0;
    do {
        *(s32 *)var_v1_2_ = 1;
        var_a0 -= 1;
        var_v1_2_ -= 4;
    } while (var_a0 >= 0);
    var_a2 = 0;
    var_a1 = 0; } while (0);
for (;;)
{
    var_a0_2 = 0;
    if (var_a2 < 4) {
        for (; var_a0_2 < 62; var_a0_2++) {
            *((var_a1 + var_a0_2 * 2) + D_8009C240) = 0;
        }
        var_a1 += 0x7C;
        var_a2 += 1;
        continue;
    }
break;
}
    var_v1_3 = 0x16;
    __base_D_8009C220 = D_8009C220;
    var_v0 = __base_D_8009C220 + 0x16;
    do {
        *(s8 *)var_v0 = 0;
        var_v1_3 -= 1;
        var_v0 -= 1;
    } while (var_v1_3 >= 0);
}
"#;
    const ASM: &str = "sw $a1, 0x0($v1)\nsh $zero, 0x0($v0)\nsb $zero, 0x0($v0)\n";

    fn run(src: &str, asm: &str) -> Vec<String> {
        variants(&cs(src), &cs("func_8003FD9C"), &cs(asm)).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn combined_child_first() {
        let out = run(SAVED, ASM);
        let first = &out[0];
        assert!(first.contains("{\n    s32 loop_fill_value;\n    s32 D_8009C240_base;\n"), "{first}");
        assert!(first.contains("\n\n    loop_fill_value = 1;\n    var_a0 = 0x3D;"), "{first}");
        assert!(first.contains("*(s32 *)var_v1_2_ = loop_fill_value;"), "{first}");
        assert!(first.contains("    D_8009C528 = 0;\n     D_8009C52A = 0;"), "{first}");
        assert!(first.contains("    var_a2 = 0;\n    D_8009C240_base = (s32)D_8009C240;\n    var_a1 = 0; \nfor (;;)"), "{first}");
        assert!(first.contains("*(s16 *)((var_a1 + var_a0_2 * 2) + D_8009C240_base) = 0;"), "{first}");
        assert!(!first.contains("while (0)"), "{first}");
        // The other byte loop is untouched.
        assert!(first.contains("*(s8 *)var_v0 = 0;"), "{first}");
        assert!(out.len() >= 4, "{out:?}");
    }

    #[test]
    fn no_halfword_store_no_base() {
        let out = run(SAVED, "sw $a1, 0x0($v1)\nsb $zero, 0x0($v0)\n");
        assert!(!out.is_empty());
        assert!(out.iter().all(|o| !o.contains("D_8009C240_base")), "{out:?}");
        assert!(run(&SAVED.replace("var_v1_2_ = 1;", "var_v1_2_ = 0;"), "sb $zero, 0($v0)").is_empty());
    }

    #[test]
    fn dispatch_answers() {
        assert!(dispatch("loop_entry_invariant_locals.variants", &["u:x", "u:f"]).is_some());
        assert_eq!(dispatch("other.variants", &[]), None);
    }
}
