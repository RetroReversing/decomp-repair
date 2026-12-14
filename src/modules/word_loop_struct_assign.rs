//! Rust-only repair: a loop that copies one block of words, a cursor pair stepping through it, written as the one
//! struct assignment the game made.
//!
//! m2c, and the permuter's own loop shapes, spell a GCC block move of a 64-byte record (a matrix) as a labelled loop of
//! four word copies per round with two cursors that step by 0x10 and a `cursor != base + N` test closing it
//! (`__repair_rows: { ...; a += 0x10; b += 0x10; } if (a != (base + 0x40)) goto __repair_rows;`). A KMC gcc 2.7.2
//! N64 function with two such copies (a matrix saved, a matrix copied) stayed at 2861 with every loop-shape family
//! tried and matched (0 under `-g`) once both were `Mtx m = *p;`. The loop is not a program anyone wrote: a struct
//! assignment of that size is what makes gcc emit exactly this word loop.
//!
//! The rewrite is exact: the loop must be nothing but identity word copies (each store at the offset its load read, the
//! round covering the whole step) and the two cursor bumps; the copy becomes `*(BlockN_s32 *) dst = *(BlockN_s32 *) src;`
//! through the cursors' own starting values, and the cursors keep their final values (`+= total`) only when something
//! after the loop reads them.
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, group, re, re_m, span};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "word_loop_struct_assign",
    families: &["word_loop_struct_assign"],
    needs: &["source", "name"],
    order: 40,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "word_loop_struct_assign";
const ID: &str = r"[A-Za-z_]\w*";
const NUM: &str = r"(?:0[xX][0-9a-fA-F]+|\d+)";

fn num(s: &str) -> Option<i64> {
    match s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        Some(h) => i64::from_str_radix(h, 16).ok(),
        None if s.len() > 1 && s.starts_with('0') => None,
        None => s.parse().ok(),
    }
}

fn text(t: &[char]) -> String {
    t.iter().collect()
}

fn is_ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// Does `name` occur as a whole identifier in `t`?
fn mentions(t: &[char], name: &str) -> bool {
    let n: Vec<char> = name.chars().collect();
    (0..t.len().saturating_sub(n.len() - 1)).any(|i| {
        t[i..i + n.len()] == n[..] && (i == 0 || !is_ident(t[i - 1])) && t.get(i + n.len()).map_or(true, |c| !is_ident(*c))
    })
}

/// `(*(s32 *)((s8 *)P + OFF))` or the same with `s32 *` spelled `u32 *`/`int *`: (pointer, offset).
fn word_access(s: &str) -> Option<(String, i64)> {
    let r = re(&format!(
        r"\A\(?\s*\*\s*\(\s*(?:s32|u32|int|M2C_UNK)\s*\*\s*\)\s*\(\s*\(\s*(?:s8|u8|char)\s*\*\s*\)\s*({ID})\s*\+\s*({NUM})\s*\)\s*\)?\Z"
    ));
    let t = cs(s.trim());
    if let Some(m) = r.search(&t, 0) {
        return Some((text(group(&t, &m, 1)), num(&text(group(&t, &m, 2)))?));
    }
    // m2c's macro spelling, `M2C_FIELD(P, const s32 *, OFF)` included (a saved best typed the loads `const`).
    let field = re(&format!(
        r"\A\(?\s*M2C_FIELD\(\s*({ID})\s*,\s*(?:const\s+)?(?:s32|u32|int|M2C_UNK)\s*\*\s*,\s*({NUM})\s*\)\s*\)?\Z"
    ));
    let m = field.search(&t, 0)?;
    Some((text(group(&t, &m, 1)), num(&text(group(&t, &m, 2)))?))
}

/// The statements of a loop body with its braces and `do { } while (0);` fences taken away.
fn statements(body: &str) -> Vec<String> {
    let mut s = body.to_string();
    loop {
        let r = re(r"do\s*\{|\}\s*while\s*\(\s*0\s*\)");
        let t = cs(&s);
        match r.search(&t, 0) {
            Some(m) => {
                let (a, b) = (m[0].unwrap(), m[1].unwrap());
                s = text(&t[..a]) + " ; " + &text(&t[b..]);
            }
            None => break,
        }
    }
    s.replace(['{', '}'], " ; ").split(';').map(|p| p.trim().to_string()).filter(|p| !p.is_empty()).collect()
}

struct Copy {
    dst: String,
    src: String,
    offset: i64,
}

/// Every statement is a word copy (directly or through a temporary), a declaration or a cursor bump. `None` otherwise.
fn analyse(body: &str) -> Option<(Vec<Copy>, Vec<(String, i64)>)> {
    let mut temps: Vec<(String, (String, i64))> = vec![];
    let mut copies = vec![];
    let mut bumps = vec![];
    let decl = re(&format!(r"\A(?:s32|u32|int|M2C_UNK)\s+{ID}(?:\s*,\s*{ID})*\Z"));
    let bump = re(&format!(r"\A({ID})\s*\+=\s*({NUM})\Z"));
    let assign = re(&format!(r"\A(.+?)\s*=\s*(?:\(\s*(?:s32|u32|int)\s*\)\s*)?(.+)\Z"));
    for st in statements(body) {
        let t = cs(&st);
        if decl.search(&t, 0).is_some() {
            continue;
        }
        if let Some(m) = bump.search(&t, 0) {
            bumps.push((text(group(&t, &m, 1)), num(&text(group(&t, &m, 2)))?));
            continue;
        }
        let m = assign.search(&t, 0)?;
        let (lhs, rhs) = (text(group(&t, &m, 1)), text(group(&t, &m, 2)));
        let load = word_access(&rhs);
        if let Some((dst, offset)) = word_access(&lhs) {
            let (src, from) = match &load {
                Some(l) => l.clone(),
                None => temps.iter().rev().find(|(n, _)| *n == rhs.trim())?.1.clone(),
            };
            if from != offset {
                return None;
            }
            copies.push(Copy { dst, src, offset });
        } else if re(&format!(r"\A{ID}\Z")).search(&cs(&lhs), 0).is_some() {
            temps.push((lhs, load?));
        } else {
            return None;
        }
    }
    Some((copies, bumps))
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let t = &part.clean;
    let tail = re_m(&format!(
        r"^[ \t]*if\s*\(\s*({ID})\s*!=\s*\(?\s*({ID})(?:\s*\+\s*({NUM}))?\s*\)?\s*\)\s*(?:\{{\s*)?goto\s+({ID})\s*;\s*(?:\}})?[ \t]*\n"
    ));
    let mut out = vec![];
    for m in finditer(&tail, t, part.opening, part.end) {
        let (cursor, mut base, label) = (text(group(t, &m, 1)), text(group(t, &m, 2)), text(group(t, &m, 4)));
        let (tail_start, tail_end) = (m[0].unwrap(), m[1].unwrap());
        let head = re_m(&format!(r"^[ \t]*{label}\s*:[ \t]*\n?"));
        let Some(h) = finditer(&head, t, part.opening, tail_start).pop() else { continue };
        let (label_start, body_start) = (h[0].unwrap(), h[1].unwrap());
        // The bound written inline (`base + N`) or held in a local set once before the loop (`end = base + N;`, m2c's
        // `temp_a2 = var_a0 + 0x30;`), which goes with the loop when nothing else reads it.
        let mut bound_line: Option<(usize, usize)> = None;
        let end_off = match m[6] {
            Some(_) => match num(&text(group(t, &m, 3))) {
                Some(v) => v,
                None => continue,
            },
            None => {
                let set = re_m(&format!(r"^[ \t]*{base}\s*=\s*({ID})\s*\+\s*({NUM})\s*;[ \t]*\n"));
                let sets = finditer(&set, t, part.opening, part.end);
                let [b] = sets.as_slice() else { continue };
                if b[1].unwrap() > label_start {
                    continue;
                }
                let Some(v) = num(&text(group(t, b, 2))) else { continue };
                let rest: Vec<char> = t[part.opening..b[0].unwrap()].iter().chain(&t[b[1].unwrap()..tail_start]).chain(&t[tail_end..part.end]).copied().collect();
                let reads = rest.iter().collect::<String>().matches(base.as_str()).count();
                // read only in its declaration (or nowhere else): the bound line can go with the loop
                if reads <= 1 {
                    bound_line = Some((b[0].unwrap(), b[1].unwrap()));
                }
                let between = text(&t[b[1].unwrap()..label_start]);
                base = text(group(t, b, 1));
                if base == cursor && re(&format!(r"\b{cursor}\s*(?:[-+*/|&^]?=[^=]|\+\+|--)")).search(&cs(&between), 0).is_some() {
                    continue;
                }
                v
            }
        };
        let Some((copies, bumps)) = analyse(&text(&t[body_start..tail_start])) else { continue };
        let Some(first) = copies.first() else { continue };
        let (dst, src) = (first.dst.clone(), first.src.clone());
        if dst == src || copies.iter().any(|c| c.dst != dst || c.src != src) {
            continue;
        }
        let step = match bumps.as_slice() {
            [(a, x), (b, y)] if x == y && ((a == &dst && b == &src) || (a == &src && b == &dst)) => *x,
            _ => continue,
        };
        let mut offsets: Vec<i64> = copies.iter().map(|c| c.offset).collect();
        offsets.sort();
        if step < 8 || step % 4 != 0 || offsets != (0..step / 4).map(|i| i * 4).collect::<Vec<_>>() {
            continue;
        }
        if cursor != dst && cursor != src {
            continue;
        }
        // The compared cursor started at `base + c` (or `base`): the whole copy is `end_off - c` bytes.
        let from = if base == cursor {
            // the bound was taken from the cursor itself, so the copy starts where the cursor stood then
            0
        } else {
            let init = re_m(&format!(r"^[ \t]*{cursor}\s*=\s*({ID})(?:\s*\+\s*({NUM}))?\s*;[ \t]*\n"));
            let Some(i) = finditer(&init, t, part.opening, label_start).pop() else { continue };
            if text(group(t, &i, 1)) != base {
                continue;
            }
            match i[4] {
                Some(_) => match num(&text(group(t, &i, 2))) {
                    Some(v) => v,
                    None => continue,
                },
                None => 0,
            }
        };
        let total = end_off - from;
        if total <= 0 || total % step != 0 || total < 8 {
            continue;
        }
        let words = total / 4;
        let block = format!("Block{words}_s32");
        let indent = text(&t[label_start..t[label_start..].iter().position(|c| !matches!(c, ' ' | '\t')).map_or(label_start, |p| label_start + p)]);
        let mut line = format!("{indent}*({block} *) {dst} = *({block} *) {src};\n");
        let after = &t[tail_end..part.end];
        for c in [&dst, &src] {
            if mentions(after, c) {
                line.push_str(&format!("{indent}{c} += 0x{total:X};\n"));
            }
        }
        let mut edits = vec![(label_start, tail_end, cs(&line))];
        if let Some((a, b)) = bound_line {
            edits.push((a, b, vec![]));
        }
        if !mentions(t, &block) {
            let at = source.iter().position(|_| true).map_or(0, |_| super::csource::find(source, name).map_or(0, |s| s.0));
            edits.push((at, at, cs(&format!("typedef struct {{ s32 v[{words}]; }} {block};\n"))));
        }
        let _ = span;
        let cand = edit(source, &edits);
        if cand != source {
            out.push((cs(FAMILY), cand));
        }
        // The combined child: a `(void)` function whose copy source is never set (m2c's `var_a0 = var_a0;`, or no
        // assignment at all) read the caller's pointer in `$a0`: that cursor is the parameter. Alone the struct
        // assignment copies from garbage and the parameter alone leaves the loop; together they are the program.
        if let Some(c) = parameter_child(source, t, &part, &src, label_start, &edits) {
            out.push((cs(FAMILY), c));
        }
    }
    out
}

/// The struct assignment's edits plus the source cursor made the function's only parameter: its declaration and any
/// self-assignment go. Only for a `(void)` function whose body never sets the cursor from anything else before the loop.
fn parameter_child(source: &[char], t: &[char], part: &super::integer_repair_support::View, src: &str, label_start: usize, edits: &[(usize, usize, Vec<char>)]) -> Option<Vec<char>> {
    let header = &t[..part.opening];
    let void = re(r"\(\s*void\s*\)\s*\{?\s*\Z");
    let paren = header.iter().rposition(|c| *c == '(')?;
    void.search(&header[paren..].iter().chain(std::iter::once(&'{')).copied().collect::<Vec<char>>(), 0)?;
    let decl = re_m(&format!(r"^[ \t]*((?:const\s+)?{ID}\s*\*+)\s*{src}\s*;[ \t]*\n"));
    let ds = finditer(&decl, t, part.opening, label_start);
    let [d] = ds.as_slice() else { return None };
    let ty = text(group(t, d, 1)).split_whitespace().collect::<Vec<_>>().join(" ");
    let selfset = re_m(&format!(r"^[ \t]*{src}\s*=\s*{src}\s*;[ \t]*\n"));
    let selfs = finditer(&selfset, t, part.opening, label_start);
    // any other write of the cursor before the loop means it has a value of its own
    let before: String = t[d[1].unwrap()..label_start].iter().collect();
    if writes_count(&before, src) != selfs.len() {
        return None;
    }
    let close = paren + header[paren..].iter().position(|c| *c == ')')?;
    let mut all = edits.to_vec();
    all.push((paren + 1, close, cs(&format!("{}{src}", ty.trim_end()))));
    all.push((d[0].unwrap(), d[1].unwrap(), vec![]));
    for m in &selfs {
        all.push((m[0].unwrap(), m[1].unwrap(), vec![]));
    }
    let cand = edit(source, &all);
    (cand != source).then_some(cand)
}

fn writes_count(text_: &str, name: &str) -> usize {
    let w = re(&format!(r"\b{name}\s*(?:[-+*/|&^]?=[^=]|\+\+|--)|(?:\+\+|--)\s*{name}\b"));
    finditer(&w, &cs(text_), 0, text_.chars().count()).len()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "word_loop_struct_assign.variants" => {
            let v = variants(&super::fmt::text(a[0]), &super::fmt::text(a[1]));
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

    const LABEL_FORM: &str = "extern char D_80001000[];\nvoid g();\nvoid f(void *p) {\n    s32 sp10[16];\n    char *a;\n    char *b;\n    s32 t;\n    b = (char *) sp10;\n    a = D_80001000;\n    L: {\n        s32 x;\n        x = (*(s32 *)((s8 *)a + 0));\n        (*(s32 *)((s8 *)b + 0)) = (s32) x;\n        t = (*(s32 *)((s8 *)a + 4));\n        (*(s32 *)((s8 *)b + 4)) = t;\n        (*(s32 *)((s8 *)b + 8)) = (s32) (*(s32 *)((s8 *)a + 8));\n        (*(s32 *)((s8 *)b + 0xC)) = (s32) (*(s32 *)((s8 *)a + 0xC));\n        a += 0x10;\n        b += 0x10;\n    }\n    if (a != (D_80001000 + 0x40)) goto L;\n    g(p);\n}\n";

    #[test]
    fn labelled_word_loop_becomes_a_struct_assignment() {
        let out = run(LABEL_FORM);
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("typedef struct { s32 v[16]; } Block16_s32;"));
        assert!(out[0].contains("*(Block16_s32 *) b = *(Block16_s32 *) a;"));
        assert!(!out[0].contains("goto L"));
        assert!(!out[0].contains("a += 0x10"));
    }

    #[test]
    fn cursors_read_after_the_loop_keep_their_final_values() {
        let src = LABEL_FORM.replace("g(p);", "g(p, b);");
        let out = run(&src);
        assert!(out[0].contains("b += 0x40;"));
        assert!(!out[0].contains("a += 0x40;"));
    }

    #[test]
    fn offset_start_counts_the_bytes_from_it() {
        let src = LABEL_FORM.replace("a = D_80001000;", "a = D_80001000 + 0x14;").replace("D_80001000 + 0x40", "D_80001000 + 0x54");
        assert!(run(&src)[0].contains("Block16_s32"));
    }

    /// A KMC/SN draft (func_80051188 shape): `M2C_FIELD` words typed `const`, the bound held in a local taken from the
    /// cursor itself, fences inside the label block, and a `(void)` function whose source cursor is never set.
    const FENCED_FORM: &str = "extern s32 D_8009DB1C;\nextern u32 D_8009DB20;\n\nvoid f(void) {\n    void *temp_a2;\n    void *var_a0;\n    void *var_v0;\n\n    if (D_8009DB20 < 0x1C2U) {\n        var_a0 = var_a0;\n        temp_a2 = var_a0 + 0x30;\n        if (M2C_FIELD(var_a0, const s32 *, 0x10) != 0) {\n            var_v0 = (D_8009DB20 * 0x30) + D_8009DB1C;\n            __repair_rows: {\n                do { do { M2C_FIELD(var_v0, s32 *, 0) = (s32) M2C_FIELD(var_a0, const s32 *, 0);\n                M2C_FIELD(var_v0, s32 *, 4) = (s32) M2C_FIELD(var_a0, const s32 *, 4);\n                M2C_FIELD(var_v0, s32 *, 8) = (s32) M2C_FIELD(var_a0, const s32 *, 8);\n                M2C_FIELD(var_v0, s32 *, 0xC) = (s32) M2C_FIELD(var_a0, const s32 *, 0xC); } while (0); } while (0);\n                var_a0 += 0x10;\n                var_v0 += 0x10;\n            }\nif (var_a0 != temp_a2) goto __repair_rows;\n            D_8009DB20 += 1;\n        }\n    }\n}\n";

    #[test]
    fn a_bound_in_a_local_and_field_macros_become_a_struct_assignment() {
        let out = run(FENCED_FORM);
        assert_eq!(out.len(), 2);
        assert!(out[0].contains("typedef struct { s32 v[12]; } Block12_s32;"));
        assert!(out[0].contains("*(Block12_s32 *) var_v0 = *(Block12_s32 *) var_a0;"));
        assert!(!out[0].contains("goto __repair_rows"));
        assert!(!out[0].contains("temp_a2 = "));
        assert!(out[0].contains("void f(void)"));
    }

    #[test]
    fn an_unset_source_cursor_of_a_void_function_becomes_its_parameter() {
        let out = run(FENCED_FORM);
        assert!(out[1].contains("void f(void *var_a0) {"));
        assert!(!out[1].contains("var_a0 = var_a0;"));
        assert!(!out[1].contains("    void *var_a0;"));
        assert!(out[1].contains("*(Block12_s32 *) var_v0 = *(Block12_s32 *) var_a0;"));
        // a cursor with a value of its own keeps the signature
        let set = FENCED_FORM.replace("var_a0 = var_a0;", "var_a0 = (void *) D_8009DB1C;");
        assert_eq!(run(&set).len(), 1);
    }

    #[test]
    fn a_loop_that_does_more_than_copy_is_left_alone() {
        assert!(run(&LABEL_FORM.replace("(*(s32 *)((s8 *)b + 4)) = t;", "(*(s32 *)((s8 *)b + 4)) = t + 1;")).is_empty());
        assert!(run(&LABEL_FORM.replace("(*(s32 *)((s8 *)b + 8)) = (s32) (*(s32 *)((s8 *)a + 8));", "")).is_empty());
        assert!(run(&LABEL_FORM.replace("(*(s32 *)((s8 *)b + 0xC)) = (s32) (*(s32 *)((s8 *)a + 0xC))", "(*(s32 *)((s8 *)b + 0xC)) = (s32) (*(s32 *)((s8 *)a + 8))")).is_empty());
    }
}
