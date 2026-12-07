//! Rust-only repair: byte-addressed `extern char SYM[];` tables written back as the typed row arrays the game declared.
//!
//! m2c (and saved bests built from it) declare an untyped table `extern char polyRows[];` and read it as
//! `*(s16 *)(polyRows + i * 0x24)`. A developer wrote `extern s16 polyRows[][0x12];` and `polyRows[i][0]`.
//! The two compile to the same bytes outside loops, but not inside one (GCC 2.7.2, SN64 2.7.2 0001 `-O1`, N64): for
//! `SYM + i * K` expand forces the symbol into a pseudo *before* the index is computed, so CSE shares it across the
//! block and loop.c sees a long-lived invariant `(set (reg) (symbol_ref))` worth hoisting (`move_movables`:
//! `threshold * savings * lifetime >= insn_count`). An `ARRAY_REF` computes the index first and the symbol right at
//! its use, so its lifetime is one insn and loop.c leaves it: the target's `lui $at, %hi(SYM); addu; lh %lo(SYM)($at)`
//! inside the loop, with only the constants hoisted. A list-unlink walk (179 instructions) went 10795 -> 0 with every
//! table rewritten at once; the per-table children are offered too.
//!
//! Every use of the symbol in the source must be `*(T *)(SYM + E * K)` or `(T *)(SYM + E * K)` (m2c's doubled
//! parentheses `*((T *) (SYM + E * K))` too) with one stride `K` that the row's element size divides. The element type
//! is the first dereferenced type (the first cast when none is read); reads of another type keep their cast on the row (`*(U *)SYM[E]`), so every child is
//! the same program.
use super::integer_repair_support::{edit, view, IDENT};

use super::pattern_repairs::{close, finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "char_extern_row_arrays",
    families: &["char_extern_row_arrays"],
    needs: &["source", "name"],
    order: 86,
    lanes: &["draft", "beam", "local"],
    archs: &["any"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "char_extern_row_arrays";
const TYPES: &str = r"s8|u8|char|s16|u16|s32|u32|int|f32|float";

type Text = Vec<char>;
type Edit = (usize, usize, Text);

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn size(kind: &str) -> Option<i128> {
    Some(match kind {
        "s8" | "u8" | "char" => 1,
        "s16" | "u16" => 2,
        "s32" | "u32" | "int" | "f32" | "float" => 4,
        _ => return None,
    })
}

fn number(text: &str) -> Option<i128> {
    let t = text.trim().trim_end_matches(['u', 'U']);
    if let Some(h) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        return i128::from_str_radix(h, 16).ok();
    }
    if t.len() > 1 && t.starts_with('0') {
        return None;
    }
    t.parse::<i128>().ok()
}

/// Split `E * K` at its last top-level `*` whose right side is a literal: `(E, K)`.
fn index_and_stride(inner: &[char]) -> Option<(String, i128)> {
    let mut depth = 0i64;
    let mut last = None;
    for (i, &c) in inner.iter().enumerate() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            '*' if depth == 0 => last = Some(i),
            '+' | '-' | '<' | '>' | '&' | '|' | '?' | ',' | '=' if depth == 0 => last = None,
            _ => {}
        }
    }
    let at = last?;
    let index = st(&inner[..at]).trim().to_string();
    let stride = number(&st(&inner[at + 1..]))?;
    if index.is_empty() || stride <= 0 {
        return None;
    }
    Some((index, stride))
}

/// One access: its span, its type, whether it is dereferenced, its index expression and stride.
struct Access {
    start: usize,
    end: usize,
    kind: String,
    deref: bool,
    index: String,
    stride: i128,
}

fn accesses(clean: &[char], sym: &str, from: usize, to: usize) -> Option<Vec<Access>> {
    let head = re(&format!(
        r"(\*\s*)?\(\s*(\(\s*)?({TYPES})\s*\*\s*\)\s*\(\s*{sym}\s*\+"
    ));
    let mut out = vec![];
    for m in finditer(&head, clean, from, to) {
        let start = m[0]?;
        let deref = m[2].is_some();
        let doubled = m[4].is_some();
        let kind = st(group(clean, &m, 3));
        // The `(` that opens `(SYM + ...)`: the last `(` before the symbol in the match.
        let open = (start..m[1]?).rev().find(|&i| clean[i] == '(')?;
        let shut = close(clean, open, '(', ')')?;
        let plus = m[1]?;
        let (index, stride) = index_and_stride(&clean[plus..shut - 1])?;
        let mut end = shut;
        if doubled {
            while end < clean.len() && clean[end].is_whitespace() {
                end += 1;
            }
            if clean.get(end) != Some(&')') {
                return None;
            }
            end += 1;
        }
        out.push(Access { start, end, kind, deref, index, stride });
    }
    Some(out)
}

fn words(clean: &[char], sym: &str, from: usize, to: usize) -> usize {
    finditer(&re(&format!(r"\b{sym}\b")), clean, from, to).len()
}

/// A table this repair can rewrite: its symbol, element type and stride, and the new declaration's edit.
struct Plan {
    sym: String,
    element: String,
    stride: i128,
    decl: Edit,
}

/// `Some(plan)` when every use of `sym` is an access of one stride the element size divides.
fn plan(clean: &[char], decl: (usize, usize), sym: &str, opening: usize, end: usize) -> Option<Plan> {
    let total = words(clean, sym, 0, clean.len());
    let inside = words(clean, sym, opening, end);
    if total != inside + 1 {
        return None; // used outside this function (or declared twice)
    }
    let found = accesses(clean, sym, opening, end)?;
    if found.is_empty() || found.len() != inside {
        return None;
    }
    let first = found.iter().find(|a| a.deref).unwrap_or(&found[0]).kind.clone();
    // Mixed signedness of one width: the signed type, so reads of it need no conversion (an `s16` row read as `u16`
    // becomes `(u16)row[i][0]`, the same value).
    let element = found
        .iter()
        .filter(|a| a.deref && size(&a.kind) == size(&first) && integer(&a.kind))
        .map(|a| a.kind.clone())
        .find(|k| k.starts_with('s'))
        .unwrap_or(first);
    let width = size(&element)?;
    let stride = found[0].stride;
    if found.iter().any(|a| a.stride != stride) || stride % width != 0 {
        return None;
    }
    let text = cs(&format!("extern {element} {sym}[][0x{:X}];", stride / width));
    Some(Plan { sym: sym.to_string(), element, stride, decl: (decl.0, decl.1, text) })
}

fn integer(kind: &str) -> bool {
    !matches!(kind, "f32" | "float")
}

/// Whether the access at `a` is written (assigned, compound-assigned with `+`/`-`, or stepped).
fn written(text: &[char], a: &Access) -> bool {
    let after: String = text[a.end..].iter().take(4).collect::<String>();
    let after = after.trim_start();
    let before: String = text[..a.start].iter().rev().take(3).collect::<String>().chars().rev().collect();
    let before = before.trim_end();
    (after.starts_with('=') && !after.starts_with("=="))
        || after.starts_with("+=")
        || after.starts_with("-=")
        || after.starts_with("++")
        || after.starts_with("--")
        || before.ends_with("++")
        || before.ends_with("--")
}

fn spelled(text: &[char], a: &Access, p: &Plan) -> Text {
    let (sym, index) = (&p.sym, &a.index);
    let same_width = size(&a.kind) == size(&p.element) && integer(&a.kind) && integer(&p.element);
    cs(&if a.kind == p.element && a.deref {
        format!("{sym}[{index}][0]")
    } else if a.kind == p.element {
        format!("{sym}[{index}]")
    } else if a.deref && same_width && written(text, a) {
        // The same bits are stored whichever signedness the row has.
        format!("{sym}[{index}][0]")
    } else if a.deref && same_width {
        // A read converted to the access's own type keeps its value.
        format!("(({}){sym}[{index}][0])", a.kind)
    } else if a.deref {
        format!("(*({} *){sym}[{index}])", a.kind)
    } else {
        format!("(({} *){sym}[{index}])", a.kind)
    })
}

/// Rewrite the tables in `plans`, innermost accesses first (an index can hold another table's access).
fn apply(source: &[char], name: &[char], plans: &[&Plan]) -> Option<Text> {
    let mut text = edit(source, &plans.iter().map(|p| p.decl.clone()).collect::<Vec<_>>());
    for _ in 0..64 {
        let part = view(&text, name)?;
        let mut found: Vec<(Access, &Plan)> = vec![];
        for p in plans {
            for a in accesses(&part.clean, &p.sym, part.opening, part.end)? {
                if a.stride != p.stride {
                    return None;
                }
                found.push((a, p));
            }
        }
        if found.is_empty() {
            return Some(text);
        }
        let inner: Vec<Edit> = found
            .iter()
            .filter(|(a, _)| !found.iter().any(|(b, _)| a.start < b.start && b.end <= a.end))
            .map(|(a, p)| (a.start, a.end, spelled(&part.clean, a, p)))
            .collect();
        text = edit(&text, &inner);
    }
    None
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let decl = re(&format!(r"\bextern\s+(?:char|s8|u8)\s+({IDENT})\s*\[\s*\]\s*;"));
    let mut plans: Vec<Plan> = vec![];
    for m in finditer(&decl, clean, 0, part.opening) {
        let sym = st(group(clean, &m, 1));
        if let Some(p) = plan(clean, (m[0].unwrap(), m[1].unwrap()), &sym, part.opening, part.end) {
            plans.push(p);
        }
    }
    let mut out: Vec<(Text, Text)> = vec![];
    let mut push = |cand: Option<Text>| {
        if let Some(cand) = cand {
            if cand != source && !out.iter().any(|(_, t)| *t == cand) {
                out.push((cs(FAMILY), cand));
            }
        }
    };
    if plans.len() > 1 {
        push(apply(source, name, &plans.iter().collect::<Vec<_>>()));
    }
    for p in &plans {
        push(apply(source, name, &[p]));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "char_extern_row_arrays.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOOP: &str = "extern s16 firstFree;\nextern char recs[];\nextern char rows[];\nextern char lists[];\n\
void unlink(s32 arg0, u8 list)\n{\n    u16 cur;\n    s16 idx = arg0;\n    u8 *entry;\n\n\
    cur = *(u16 *)(rows + list * 0x24);\n    while ((s16)cur != -2) {\n\
        if (*(u8 *)(recs + (s16)cur * 0x24) == 0xFC) return;\n\
        if ((s16)cur == idx) {\n            *((u8 *) (recs + (s16)cur * 0x24)) = 0xFC;\n\
            entry = (u8 *)(lists + list * 8);\n            *(u16 *)(entry + 6) = 1;\n            return;\n        }\n\
        cur = *(s16 *)(rows + (s16)cur * 0x24);\n    }\n}\n";

    fn children() -> Vec<String> {
        variants(&cs(LOOP), &cs("unlink")).into_iter().map(|(_, t)| st(&t)).collect()
    }

    #[test]
    fn rewrites_every_table_in_one_child() {
        let all = children();
        let both = all
            .iter()
            .find(|s| s.contains("extern u8 recs[][0x24];") && s.contains("extern s16 rows[][0x12];"))
            .expect("one child rewrites every table");
        assert!(both.contains("if (recs[(s16)cur][0] == 0xFC) return;"));
        assert!(both.contains("recs[(s16)cur][0] = 0xFC;"));
        assert!(both.contains("cur = ((u16)rows[list][0]);"));
        assert!(both.contains("cur = rows[(s16)cur][0];"));
        assert!(both.contains("extern u8 lists[][0x8];"));
        assert!(both.contains("entry = lists[list];"));
    }

    #[test]
    fn offers_each_table_alone() {
        let all = children();
        assert!(all.iter().any(|s| s.contains("extern u8 recs[][0x24];") && s.contains("extern char rows[];")));
        assert_eq!(all.len(), 4);
    }

    #[test]
    fn leaves_a_table_with_another_use() {
        let src = LOOP.replace("return;\n        }", "return;\n        }\n        firstFree = *(rows + 1);");
        let all: Vec<String> = variants(&cs(&src), &cs("unlink")).into_iter().map(|(_, t)| st(&t)).collect();
        assert!(all.iter().all(|s| s.contains("extern char rows[];")));
        assert!(!all.is_empty());
    }

    #[test]
    fn rewrites_nested_accesses_inside_out() {
        let src = "extern char rows[];\nextern char prevs[];\nvoid f(s16 c)\n{\n    *(s16 *)(prevs + *(s16 *)(rows + c * 0x24) * 0x24) = -2;\n}\n";
        let all: Vec<String> = variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| st(&t)).collect();
        assert!(all.iter().any(|s| s.contains("prevs[rows[c][0]][0] = -2;")), "{all:?}");
    }

    #[test]
    fn leaves_mixed_strides() {
        let src = LOOP.replace("(rows + (s16)cur * 0x24)", "(rows + (s16)cur * 0x7)");
        let all: Vec<String> = variants(&cs(&src), &cs("unlink")).into_iter().map(|(_, t)| st(&t)).collect();
        assert!(all.iter().all(|s| s.contains("extern char rows[];")));
    }
}
