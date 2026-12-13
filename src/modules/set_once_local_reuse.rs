//! set_once_local_reuse: a local the function sets in one statement only, written into a dead local of the same type
//! that other statements also set, including one declared in a list (`u32 i, row, col;`).
//!
//! GCC's first scheduler (sched.c, `birthing_insn_p`) launches the set of a pseudo that is set exactly once as soon as it
//! is ready, so it sinks to the end of its block when the scheduler works backwards: a call result narrowed into a fresh
//! local (`repeat = (u8) f(); ... g(&a[i], 0, repeat * 16);`) came out after the call's other argument set-up (`sll $a0;
//! addu $a0; move $a1; andi $s0, $v0, 0xff`) where the target has the `andi` right after the call. Written into a loop
//! counter the function has finished with (`col`, set by two other loops), the pseudo has three sets, is not boosted,
//! and keeps its source order (SN64 GCC 2.8.1 `-O2`, an 821-instruction N64 image-table loader: the last 60 -> 1, the 1
//! being the jump tables the local judge cannot read; the app's judge said byte-identical). `dead_scratch_reuse` makes the
//! same kind of edit but reads only one-name declarations, so the counter in `u32 i, row, col;` was never offered.
//! Observed on one function.
use super::c_scan::enclosing_block;
use super::dead_scratch_reuse::valid;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{group, re, slice, slice_from, Edit};
use super::{cs, escape, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "set_once_local_reuse",
    families: &["set_once_local_reuse"],
    needs: &["source", "name"],
    order: 100,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;
const FAMILY: &str = "set_once_local_reuse";
const LIMIT: usize = 8;
const PER_LOCAL: usize = 3;
const TYPES: &str = r"(?:unsigned\s+(?:char|short|int|long)|signed\s+(?:char|short|int|long)|[su](?:8|16|32|64)|f32|f64|float|double|char|short|int|long)";

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn esc(t: &[char]) -> String {
    st(&escape(t))
}

/// A local of the function's outermost block: its name, its type (with the declarator's stars) and its declaration
/// (the statement's span, and the span of this name's item in the list).
#[derive(Clone, Debug)]
struct Local {
    name: Text,
    kind: String,
    statement: (usize, usize),
    item: (usize, usize),
    items: usize,
}

fn locals(clean: &[char], lo: usize, hi: usize) -> Option<Vec<Local>> {
    let decl = re(&format!(r"(?:\A|(?<=[;{{}}]))\s*({TYPES})\s+([*\s]*{IDENT}(?:\s*,\s*[*\s]*{IDENT})*)\s*;"));
    let item = re(&format!(r"([*\s]*)({IDENT})"));
    let mut out = vec![];
    for m in decl.find_all(slice(clean, lo, hi)) {
        let start = lo + m[2].unwrap();
        if enclosing_block(clean, start as isize, lo as isize)? >= 0 {
            continue;
        }
        let base: String = st(group(slice(clean, lo, hi), &m, 1)).split_whitespace().collect::<Vec<_>>().join(" ");
        let list_at = lo + m[4].unwrap();
        let list = slice(clean, list_at, lo + m[5].unwrap()).to_vec();
        let found = item.find_all(&list);
        for it in &found {
            let stars = group(&list, it, 1).iter().filter(|&&c| c == '*').count();
            out.push(Local {
                name: group(&list, it, 2).to_vec(),
                kind: format!("{base}{}", "*".repeat(stars)),
                statement: (start, lo + m[1].unwrap()),
                item: (list_at + it[0].unwrap(), list_at + it[1].unwrap()),
                items: found.len(),
            });
        }
    }
    Some(out)
}

/// Occurrences of `name` in `clean[low:high]` that are not member names.
fn occurrences(clean: &[char], name: &[char], low: usize, high: usize) -> Vec<(usize, usize)> {
    re(&format!(r"(?<![\w.>]){}\b", esc(name)))
        .find_all(slice(clean, low, high))
        .iter()
        .map(|m| (low + m[0].unwrap(), low + m[1].unwrap()))
        .filter(|&(s, _)| !(s >= 2 && clean[s - 2] == '-' && clean[s - 1] == '>'))
        .collect()
}

fn writes(clean: &[char], name: &[char], low: usize, high: usize) -> usize {
    let n = esc(name);
    re(&format!(r"(?<![\w.>]){n}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)|\+\+\s*{n}\b|--\s*{n}\b|(?<![\w.>]){n}\s*(?:\+\+|--)"))
        .find_all(slice(clean, low, high))
        .len()
}

/// The edit that takes `local` out of its declaration: the whole line when it is alone, else its item and one comma.
fn undeclare(source: &[char], clean: &[char], local: &Local) -> Edit {
    if local.items == 1 {
        let (s, e) = local.statement;
        let s = s + slice(clean, s, e).iter().position(|c| !c.is_whitespace()).unwrap_or(0);
        let first = source[..s].iter().rposition(|&c| c == '\n').map_or(0, |q| q + 1);
        let last = source[e..].iter().position(|&c| c == '\n').map_or(source.len(), |q| q + e + 1);
        if slice(source, first, s).iter().all(|c| c.is_whitespace()) && slice(source, e, last).iter().all(|c| c.is_whitespace()) {
            return (first, last, vec![]);
        }
        return (s, e, vec![]);
    }
    let (s, e) = local.item;
    if let Some(m) = re(r"^\s*,").search(slice_from(clean, e), 0) {
        return (s, e + m[1].unwrap(), vec![]);
    }
    let before = slice(clean, local.statement.0, s);
    let comma = before.iter().rposition(|&c| c == ',').map_or(s, |q| local.statement.0 + q);
    (comma, e, vec![])
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let (lo, hi) = (part.opening + 1, part.end - 1);
    let Some(all) = locals(clean, lo, hi) else { return vec![] };
    let taken = |n: &[char]| re(&format!(r"(?&)\s*{}\b", esc(n))).search(slice(clean, lo, hi), 0).is_some();
    let mut found: Vec<(usize, usize, usize)> = vec![]; // (distance, x, y)
    for (xi, x) in all.iter().enumerate() {
        if all.iter().filter(|l| l.name == x.name).count() > 1 || taken(&x.name) {
            continue;
        }
        let body = occurrences(clean, &x.name, x.statement.1, hi);
        if body.len() < 2 || writes(clean, &x.name, x.statement.1, hi) != 1 {
            continue;
        }
        let (first, last) = (body[0].0, body[body.len() - 1].1);
        if re(&format!(r"^{}\s*=(?!=)", esc(&x.name))).search(slice_from(clean, first), 0).is_none() {
            continue;
        }
        let mut candidates: Vec<(usize, usize)> = vec![];
        for (yi, y) in all.iter().enumerate() {
            if y.name == x.name || y.kind != x.kind || taken(&y.name) || all.iter().filter(|l| l.name == y.name).count() > 1 {
                continue;
            }
            // the point: after the edit the value's register has several sets
            if writes(clean, &y.name, y.statement.1, hi) == 0 {
                continue;
            }
            if valid(clean, lo, hi, &y.name, first, last) != Some(true) {
                continue;
            }
            let before = occurrences(clean, &y.name, y.statement.1, first);
            candidates.push((before.last().map_or(clean.len(), |&(_, e)| first - e), yi));
        }
        candidates.sort();
        for (distance, yi) in candidates.into_iter().take(PER_LOCAL) {
            found.push((distance, xi, yi));
        }
    }
    found.sort();
    let mut out: Vec<(String, Text)> = vec![];
    for (_, xi, yi) in found {
        let (x, y) = (&all[xi], &all[yi]);
        let mut edits: Vec<Edit> = occurrences(clean, &x.name, x.statement.1, hi).into_iter().map(|(s, e)| (s, e, y.name.clone())).collect();
        edits.push(undeclare(source, clean, x));
        let text = edit(source, &edits);
        if text != source && !out.iter().any(|(_, t)| *t == text) {
            out.push((FAMILY.to_string(), text));
        }
        if out.len() >= LIMIT {
            break;
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "set_once_local_reuse.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kids(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    const SRC: &str = "void f(Rec *a, u32 n) {\n    u32 i, row, col;\n    u32 repeat;\n\n    for (i = 0; i < n; i++) {\n        switch (g()) {\n        case 1:\n            for (col = 0; col < 16; col++) {\n                h(col);\n            }\n            break;\n        case 30:\n            repeat = (u8)g();\n            k(&a[i], 0, repeat * 16);\n            i += repeat - 1;\n            break;\n        }\n    }\n}\n";

    #[test]
    fn the_set_once_local_goes_into_a_counter_from_a_declaration_list() {
        let k = kids(SRC);
        assert!(!k.is_empty(), "{k:?}");
        let c = k.iter().find(|c| c.contains("col = (u8)g();")).expect("a child with col");
        assert!(c.contains("    u32 i, row, col;\n\n") && !c.contains("repeat"), "{c}");
        assert!(c.contains("            k(&a[i], 0, col * 16);\n            i += col - 1;\n"), "{c}");
    }

    #[test]
    fn a_local_read_after_the_range_or_never_set_is_no_host() {
        // row is never written: it cannot make the value multi-set
        assert!(!kids(SRC).iter().any(|c| c.contains("row = (u8)g();")));
        // col read after repeat's range without a write first
        let read_later = SRC.replace("            break;\n        }\n    }\n}\n", "            break;\n        }\n    }\n    h(col);\n}\n");
        assert!(!kids(&read_later).iter().any(|c| c.contains("col = (u8)g();")), "{read_later}");
    }

    #[test]
    fn a_list_item_is_removed_with_its_comma() {
        let src = "void f(void) {\n    s32 a, once, b;\n\n    a = 1;\n    h(a);\n    once = g();\n    h(once);\n    b = 2;\n    h(b);\n}\n";
        let k = kids(src);
        let c = k.iter().find(|c| c.contains("a = g();")).expect("child");
        assert!(c.contains("    s32 a, b;\n") && c.contains("    a = g();\n    h(a);\n"), "{c}");
    }
}
