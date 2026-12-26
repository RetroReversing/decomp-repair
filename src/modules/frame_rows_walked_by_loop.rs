//! Rust-only repair: a run of `spNN` scalars that a counted loop walks by rows, as the two-dimensional array it is.
//!
//! ```text
//! f32 sp18; f32 sp1C; .. f32 sp74;                 f32 sp18[8][3];
//! f(x, &sp18, &sp1C, &sp20);                       f(x, &sp18[0][0], &sp18[0][1], &sp18[0][2]);
//! f(y, &sp24, &sp28, &sp2C); ..             ->     f(y, &sp18[1][0], &sp18[1][1], &sp18[1][2]); ..
//! i = 1; v = &sp24;                                for (i = 1; i < 8; i++) {
//! do { .. M2C_FIELD(v, f32 *, 4) ..                    .. sp18[i][1] ..
//!     i += 1; v += 0xC; } while (i < 8);           }
//! ```
//!
//! m2c names every slot of the frame by its offset, so an array whose rows are filled one call at a time becomes a scalar
//! per element, and the loop over it a pointer that starts at the row of the counter's first value. The step is the row,
//! and the bound the number of rows.
//!
//! Faithfulness: the pointer starts `first value * row` bytes into the run, every slot of all the rows is a declared scalar of
//! one four-byte type, every use of the pointer is a read or write inside one row, and the loop has no `continue`;
//! otherwise there is no child. A pointer that starts at row 0 with a counter from another value is declined too.
//! Case: an SN GCC 2.8.1 bounding box of a rotated box (eight corners, then a min/max loop).
//!
//! Rule capability considered: `{=hex(..)}` computes one slot's subscripts, but a rule has at most ten sites and cannot
//! check that a run of declarations is whole; `stack_run_array` makes the flat array only and leaves the pointer.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, slice};
use super::{cs, RustRepairMeta};
use std::collections::BTreeMap;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "frame_rows_walked_by_loop",
    families: &["frame_rows_walked_by_loop"],
    needs: &["source", "name"],
    order: 62,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "frame_rows_walked_by_loop";

type Text = Vec<char>;

fn text(x: &[char]) -> String {
    x.iter().collect()
}

fn number(t: &str) -> Option<i64> {
    match t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        Some(h) => i64::from_str_radix(h, 16).ok(),
        None => t.parse().ok(),
    }
}

struct Slot {
    ty: String,
    decl: (usize, usize),
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let mut out: Vec<(Text, Text)> = vec![];
    for walk in finditer(&re(&format!(r"(?m)^[ \t]*(?P<v>{IDENT}) = &sp(?P<o>[0-9A-F]+);[ \t]*\n")), &part.clean, part.opening + 1, part.end) {
        let v = text(group(&part.clean, &walk, 1));
        let Some(first) = i64::from_str_radix(&text(group(&part.clean, &walk, 2)), 16).ok() else { continue };
        let (Some(s), Some(e)) = (walk[0], walk[1]) else { continue };
        // m2c writes the step in bytes whatever type it gave the pointer; a typed draft has it in elements
        if let Some(child) = [1, 4].iter().find_map(|&scale| build(source, name, &v, first, (s, e), scale)) {
            if !out.iter().any(|o| o.1 == child) {
                out.push((cs(FAMILY), child));
            }
        }
    }
    out
}

fn build(source: &[char], name: &[char], v: &str, first: i64, start_line: (usize, usize), scale: i64) -> Option<Text> {
    let part = view(source, name)?;
    let (start, end) = (part.opening + 1, part.end);
    let clean = &part.clean;
    let within = |rx: &str, a: usize, b: usize| finditer(&re(rx), clean, a, b);
    let inside = |p: usize, r: (usize, usize)| r.0 <= p && p < r.1;
    let mut edits: Vec<(usize, usize, Text)> = vec![(start_line.0, start_line.1, vec![])];
    // The loop: the first one after the pointer's start, its steps last in the body.
    let step = format!(r"[ \t]*(?:{IDENT} \+= [^;\n]+|{IDENT}\+\+);[ \t]*\n");
    let doing = within(
        &format!(r"(?m)^(?P<l>[ \t]*)do \{{[ \t]*\n(?P<body>[\s\S]*?)(?P<steps>(?:{step})+)(?P=l)\}} while \((?P<i>{IDENT}) (?:<|!=) (?P<n>0x[0-9A-Fa-f]+|\d+)U?\);"),
        start_line.1,
        end,
    )
    .into_iter()
    .next();
    let counted = within(
        &format!(r"(?m)^(?P<l>[ \t]*)for \((?P<i>{IDENT}) = (?P<k>\d+); (?P=i) < (?P<n>0x[0-9A-Fa-f]+|\d+); (?P=i)\+\+\) \{{[ \t]*\n(?P<body>[\s\S]*?)(?P<steps>(?:{step})+)(?P=l)\}}"),
        start_line.1,
        end,
    )
    .into_iter()
    .next();
    let (m, is_do) = match (doing, counted) {
        (Some(d), Some(c)) if c[0] < d[0] => (c, false),
        (Some(d), _) => (d, true),
        (None, Some(c)) => (c, false),
        _ => return None,
    };
    let looped = (m[0]?, m[1]?);
    let g = |k: usize| text(group(clean, &m, k));
    let (i, n, body, steps) = if is_do {
        (g(4), number(&g(5))?, (m[4]?, m[5]?), (m[6]?, m[7]?))
    } else {
        (g(2), number(&g(4))?, (m[10]?, m[11]?), (m[12]?, m[13]?))
    };
    let row_step = within(&format!(r"(?m)^[ \t]*{v} \+= (?P<s>0x[0-9A-Fa-f]+|\d+);[ \t]*\n"), steps.0, steps.1).into_iter().next()?;
    let row = number(&text(group(clean, &row_step, 1)))? * scale;
    edits.push((row_step[0]?, row_step[1]?, vec![]));
    if row < 8 || row % 4 != 0 || !(2..=256).contains(&n) {
        return None;
    }
    let counter = re(&format!(r"\b{i}\b"));
    let begin = if is_do {
        let up = within(&format!(r"(?m)^[ \t]*(?:{i} \+= 1|{i}\+\+);[ \t]*\n"), steps.0, steps.1).into_iter().next()?;
        edits.push((up[0]?, up[1]?, vec![]));
        let set = within(&format!(r"(?m)^[ \t]*{i} = (?P<k>\d+);[ \t]*\n"), start, looped.0).pop()?;
        let after = slice(clean, set[1]?, looped.0);
        // straight code between the counter's start and the loop, that never uses it
        if counter.search(after, 0).is_some() || re(r"[{}]|\bgoto\b|(?m)^\w+:").search(after, 0).is_some() {
            return None;
        }
        edits.push((set[0]?, set[1]?, vec![]));
        let k = number(&text(group(clean, &set, 1)))?;
        edits.push((looped.0, body.0, cs(&format!("{}for ({i} = {k}; {i} < {n}; {i}++) {{\n", g(1)))));
        edits.push((steps.1, looped.1, cs(&format!("{}}}", g(1)))));
        k
    } else {
        number(&g(3))?
    };
    let inner = slice(clean, body.0, body.1);
    if begin >= n || re(&format!(r"\bcontinue\b|\b{i}\s*(?:=(?!=)|\+\+|--|[-+*/]=)|(?:\+\+|--)\s*{i}\b|(?&)\s*{i}\b")).search(inner, 0).is_some() {
        return None;
    }
    // The slots: whole rows from the counter's zero, one type.
    let base = first - begin * row;
    let mut slots: BTreeMap<i64, Slot> = BTreeMap::new();
    for d in within(&format!(r"(?m)^[ \t]*(?P<t>{IDENT}) sp(?P<o>[0-9A-F]+);[ \t]*\n"), start, end) {
        let offset = i64::from_str_radix(&text(group(clean, &d, 2)), 16).ok()?;
        if slots.insert(offset, Slot { ty: text(group(clean, &d, 1)), decl: (d[0]?, d[1]?) }).is_some() {
            return None;
        }
    }
    let ty = slots.get(&base)?.ty.clone();
    if !matches!(ty.as_str(), "f32" | "s32" | "u32" | "M2C_UNK") {
        return None;
    }
    let mut used = ty.clone();
    let run: Vec<i64> = (0..n * row / 4).map(|k| base + 4 * k).collect();
    if run.iter().any(|o| slots.get(o).is_none_or(|s| s.ty != ty)) {
        return None;
    }
    // Every use of the pointer: an element of the counter's row.
    let mut known: Vec<(usize, usize)> = vec![start_line, (row_step[0]?, row_step[1]?)];
    let field = format!(r"M2C_FIELD\({v}, (?P<t>{IDENT}) \*, (?P<k>0x[0-9A-Fa-f]+|\d+)\)|\*{v}\b(?!\s*(?:\+\+|--|\[))");
    for u in within(&field, body.0, body.1) {
        let at = match u[2] {
            Some(_) => {
                let t = text(group(clean, &u, 1));
                if used == "M2C_UNK" {
                    used = t.clone();
                }
                if t != used {
                    return None;
                }
                number(&text(group(clean, &u, 2)))?
            }
            None => 0,
        };
        if at % 4 != 0 || at >= row {
            return None;
        }
        known.push((u[0]?, u[1]?));
        edits.push((u[0]?, u[1]?, cs(&format!("sp{base:X}[{i}][{}]", at / 4))));
    }
    let declared = within(&format!(r"(?m)^[ \t]*{IDENT} \*+\s*{v};[ \t]*\n"), start, end).into_iter().next()?;
    let declared = (declared[0]?, declared[1]?);
    if known.len() < 3 || within(&format!(r"\b{v}\b"), start, end).iter().any(|u| !u[0].is_some_and(|p| inside(p, declared) || known.iter().any(|&k| inside(p, k)))) {
        return None;
    }
    edits.push((declared.0, declared.1, vec![]));
    for (k, o) in run.iter().enumerate() {
        let decl = slots[o].decl;
        let line = if k == 0 { cs(&format!("    {used} sp{base:X}[{n}][{}];\n", row / 4)) } else { vec![] };
        edits.push((decl.0, decl.1, line));
        for u in within(&format!(r"\bsp{o:X}\b"), start, end) {
            let (s, e) = (u[0]?, u[1]?);
            if inside(s, decl) || inside(s, start_line) {
                continue;
            }
            edits.push((s, e, cs(&format!("sp{base:X}[{}][{}]", k as i64 * 4 / row, k as i64 * 4 % row / 4))));
        }
    }
    edits.sort_by_key(|e| (e.0, e.1));
    if edits.windows(2).any(|w| w[1].0 < w[0].1) {
        return None;
    }
    let out = edit(source, &edits);
    (out != source).then_some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text as arg, tuple};
    let [source, function] = a else {
        return None;
    };
    match name {
        "frame_rows_walked_by_loop.variants" => Some(list(&variants(&arg(source), &arg(function)), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DRAFT: &str = "void f(f32 a, f32 *lo) {
    f32 sp10;
    f32 sp14;
    f32 sp18;
    f32 sp1C;
    f32 sp20;
    f32 sp24;
    f32 *v;
    s32 i;

    point(a, &sp10, &sp14);
    point(a, &sp18, &sp1C);
    point(a, &sp20, &sp24);
    i = 1;
    *lo = sp14;
    v = &sp18;
    do {
        if (M2C_FIELD(v, f32 *, 4) < *lo) {
            *lo = M2C_FIELD(v, f32 *, 4);
        }
        use(*v);
        i += 1;
        v += 8;
    } while (i < 3);
}
";

    fn children(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f")).iter().map(|c| c.1.iter().collect()).collect()
    }

    #[test]
    fn rows_filled_by_calls_and_walked_by_a_loop() {
        let out = children(DRAFT);
        assert_eq!(out.len(), 1);
        let c = &out[0];
        assert!(c.contains("    f32 sp10[3][2];\n    s32 i;\n"), "{c}");
        assert!(c.contains("point(a, &sp10[2][0], &sp10[2][1]);") && c.contains("*lo = sp10[0][1];"), "{c}");
        assert!(c.contains("for (i = 1; i < 3; i++) {\n        if (sp10[i][1] < *lo) {"), "{c}");
        assert!(c.contains("use(sp10[i][0]);\n    }\n}") && !c.contains("while"), "{c}");
    }

    #[test]
    fn a_step_in_elements_is_the_same_row() {
        assert_eq!(children(&DRAFT.replace("v += 8;", "v += 2;")), children(DRAFT));
    }

    #[test]
    fn nothing_where_the_run_is_not_whole_or_the_pointer_escapes() {
        assert!(children(&DRAFT.replace("    f32 sp24;\n", "    s32 sp24;\n")).is_empty());
        assert!(children(&DRAFT.replace("while (i < 3)", "while (i < 4)")).is_empty());
        assert!(children(&DRAFT.replace("use(*v);", "use(v);")).is_empty());
        assert!(children(&DRAFT.replace("use(*v);", "if (a) continue;")).is_empty());
    }
}
