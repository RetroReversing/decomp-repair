//! element_run_pointer: a run of member reads (`x = v[j].x; y = v[j].y; z = v[j].z;`) or member stores
//! (`v[j].x = a; v[j].y = b;`) of one element of a local record array, at a variable index, written through one pointer
//! to the element: `p = &v[j]; x = p->x; ...`. The pointer is a pointer local of the element type that is dead at the
//! run (its next use sets it again), one child each, or a new one in a block around the run. Store runs also get the
//! `(&v[j])->x = a;` spelling (family `element_store_arrow`), and a run already in that spelling gets the pointer too.
//!
//! Why (SN64 GCC 2.8.1 `-O2 -mfp64`, a 1003-instruction N64 ring effect that transforms five points by a matrix in a
//! loop): the target reads each point through one register, `addu $v0, $s1, $t2; lwc1 ($v0); lwc1 4($v0);
//! lwc1 8($v0)`, with the element address formed once and kept for the three loads. Written as `v[j].x`, each member
//! read is its own ARRAY_REF and the address is rebuilt around the scheduled multiplies. Read through the pointer the
//! function already had for the same element type (it was set to the output element two lines later), the loop took
//! the target's address form and its register choices with it: 87 differing rows to 62. A new pointer local instead
//! was much worse (141 rows): its extra pseudo moved the allocation, so the reuse children come first. The stores'
//! `(&v[j])->x` spelling (an INDIRECT_REF of a PLUS, not an ARRAY_REF) gave the target's `(base + index) + offset`
//! store address and took another 600 off the score; a pointer for the stores took the rows from 62 to 55.
//!
//! Offered when the index is a plain identifier not assigned in the run, at least two members are read or stored, and
//! the array is declared in the function as `T name[N];` (the pointer is `T *`).
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::re;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "element_run_pointer",
    families: &["element_run_pointer", "element_store_arrow"],
    needs: &["source", "name"],
    order: 100,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;
const POINTER: &str = "element_run_pointer";
const ARROW: &str = "element_store_arrow";
const LIMIT: usize = 12;
const KEYWORDS: &[&str] = &["return", "goto", "case", "else", "sizeof", "do", "if", "while", "for", "switch"];

fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// One statement of a run: its span, the index, the member, and for a read the target, for a store the value.
struct Stmt {
    start: usize,
    end: usize,
    index: String,
    member: String,
    other: String,
}

fn indentation(source: &[char], at: usize) -> String {
    let mut a = at;
    while a > 0 && (source[a - 1] == ' ' || source[a - 1] == '\t') {
        a -= 1;
    }
    st(&source[a..at])
}

fn runs(stmts: Vec<Stmt>, clean: &[char]) -> Vec<Vec<Stmt>> {
    let mut out: Vec<Vec<Stmt>> = vec![];
    let mut cur: Vec<Stmt> = vec![];
    for s in stmts {
        let joins = cur.last().is_some_and(|last: &Stmt| {
            last.index == s.index && clean[last.end..s.start].iter().all(|c| c.is_whitespace())
        });
        if !joins {
            if cur.len() >= 2 {
                out.push(std::mem::take(&mut cur));
            }
            cur.clear();
        }
        cur.push(s);
    }
    if cur.len() >= 2 {
        out.push(cur);
    }
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let (lo, hi) = (part.opening + 1, part.end.saturating_sub(1));
    let mut out: Vec<(String, Text)> = vec![];
    let push = |out: &mut Vec<(String, Text)>, family: &str, child: Text| {
        if child != source && out.len() < LIMIT && !out.iter().any(|(_, t)| *t == child) {
            out.push((family.to_string(), child));
        }
    };
    let arrays = re(&format!(r"(?<![\w.>])({IDENT})\s+({IDENT})\s*\[[^\]\[;]*\]\s*;"));
    for a in arrays.find_all(&clean[..hi]) {
        if a[0].unwrap() < lo {
            continue;
        }
        let ty = st(&clean[a[2].unwrap()..a[3].unwrap()]);
        let arr = st(&clean[a[4].unwrap()..a[5].unwrap()]);
        if KEYWORDS.contains(&ty.as_str()) {
            continue;
        }
        let reads = re(&format!(r"(?<![\w.>])({IDENT})\s*=\s*{arr}\s*\[\s*({IDENT})\s*\]\s*\.\s*({IDENT})\s*;"));
        // `v[j].x = a;`, or already spelled `(&v[j])->x = a;` (the arrow child's own output)
        let stores = re(&format!(
            r"(?<![\w.>&(])(?:{arr}\s*\[\s*({IDENT})\s*\]\s*\.|\(\s*&\s*{arr}\s*\[\s*({IDENT})\s*\]\s*\)\s*->)\s*({IDENT})\s*=(?!=)([^;]*);"
        ));
        let take = |rx: &crate::pyre::Regex, read: bool| -> Vec<Stmt> {
            rx.find_all(&clean[..hi])
                .into_iter()
                .filter(|m| m[0].unwrap() >= lo)
                .map(|m| {
                    let g = |k: usize| st(&clean[m[2 * k].unwrap()..m[2 * k + 1].unwrap()]);
                    if read {
                        Stmt { start: m[0].unwrap(), end: m[1].unwrap(), index: g(2), member: g(3), other: g(1) }
                    } else {
                        let index = if m[2].is_some() { g(1) } else { g(2) };
                        let other = st(&source[m[8].unwrap()..m[9].unwrap()]);
                        Stmt { start: m[0].unwrap(), end: m[1].unwrap(), index, member: g(3), other }
                    }
                })
                .filter(|s| !read || s.other != s.index)
                .collect()
        };
        // pointer locals of the element type
        let ptrs = re(&format!(r"(?<![\w.>])(?:struct\s+)?{ty}\s*\*\s*({IDENT})\s*;"));
        let pointers: Vec<String> = ptrs
            .find_all(&clean[..hi])
            .into_iter()
            .filter(|m| m[0].unwrap() >= lo)
            .map(|m| st(&clean[m[2].unwrap()..m[3].unwrap()]))
            .collect();
        for (read, stmts) in [(true, take(&reads, true)), (false, take(&stores, false))] {
            for run in runs(stmts, clean) {
                let (start, end) = (run[0].start, run[run.len() - 1].end);
                let index = run[0].index.clone();
                // the index must not be set inside the run
                if read && run.iter().any(|s| s.other == index) {
                    continue;
                }
                let indent = indentation(source, start);
                let line = |p: &str, s: &Stmt| {
                    if read {
                        format!("{} = {p}->{};", s.other, s.member)
                    } else {
                        format!("{p}->{} ={};", s.member, s.other)
                    }
                };
                let body = |p: &str, ind: &str| -> String {
                    run.iter().map(|s| line(p, s)).collect::<Vec<_>>().join(&format!("\n{ind}"))
                };
                for p in &pointers {
                    let used = re(&format!(r"(?<![\w.>]){p}\b"));
                    if used.search(&clean[start..end], 0).is_some() {
                        continue;
                    }
                    // dead at the run: its next use sets it again (or there is none)
                    if let Some(next) = used.search(&clean[..hi], end) {
                        let at = next[0].unwrap();
                        if re(&format!(r"{p}\s*=(?!=)")).match_at(clean, at).is_none() {
                            continue;
                        }
                    }
                    let text = format!("{p} = &{arr}[{index}];\n{indent}{}", body(p, &indent));
                    push(&mut out, POINTER, edit(source, &[(start, end, cs(&text))]));
                }
                let mut fresh = "elem".to_string();
                while re(&format!(r"\b{fresh}\b")).search(clean, 0).is_some() {
                    fresh.push('_');
                }
                let inner = format!("{indent}    ");
                let text = format!("{{\n{inner}{ty} *{fresh} = &{arr}[{index}];\n{inner}{}\n{indent}}}", body(&fresh, &inner));
                push(&mut out, POINTER, edit(source, &[(start, end, cs(&text))]));
                if !read {
                    let edits: Vec<_> = run
                        .iter()
                        .map(|s| (s.start, s.end, cs(&format!("(&{arr}[{index}])->{} ={};", s.member, s.other))))
                        .collect();
                    push(&mut out, ARROW, edit(source, &edits));
                }
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "element_run_pointer.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEAD: &str = "typedef struct { f32 x, y, z; } Vec;\n";

    fn kids(src: &str) -> Vec<(String, String)> {
        variants(&cs(src), &cs("func")).into_iter().map(|(f, t)| (f, st(&t))).collect()
    }

    #[test]
    fn reads_through_the_dead_pointer() {
        let src = format!("{HEAD}void func(void) {{\n    Vec a[5];\n    Vec b[5];\n    Vec *p;\n    f32 x, y, z;\n    u32 j;\n    for (j = 0; j < 5; j++) {{\n        x = a[j].x;\n        y = a[j].y;\n        z = a[j].z;\n        p = &b[j];\n        p->x = x + y + z;\n    }}\n}}\n");
        let got = kids(&src);
        assert!(got[0].0 == POINTER && got[0].1.contains("        p = &a[j];\n        x = p->x;\n        y = p->y;\n        z = p->z;\n        p = &b[j];"), "{}", got[0].1);
        assert!(got.iter().any(|(f, t)| f == POINTER && t.contains("        {\n            Vec *elem = &a[j];\n            x = elem->x;\n            y = elem->y;\n            z = elem->z;\n        }\n")));
    }

    #[test]
    fn stores_through_a_pointer_and_as_arrows() {
        let src = format!("{HEAD}void func(f32 s) {{\n    Vec b[5];\n    Vec *q;\n    u32 j;\n    for (j = 0; j < 5; j++) {{\n        b[j].x = s * 2.0f;\n        b[j].y = s;\n        q = &b[0];\n        g(q);\n    }}\n}}\n");
        let got = kids(&src);
        assert!(got.iter().any(|(f, t)| f == POINTER && t.contains("        q = &b[j];\n        q->x = s * 2.0f;\n        q->y = s;\n        q = &b[0];")));
        assert!(got.iter().any(|(f, t)| f == ARROW && t.contains("        (&b[j])->x = s * 2.0f;\n        (&b[j])->y = s;\n")));
    }

    #[test]
    fn arrow_stores_through_a_pointer() {
        let src = format!("{HEAD}void func(f32 s) {{\n    Vec b[5];\n    Vec *q;\n    u32 j;\n    (&b[j])->x = s;\n    (&b[j])->y = s * s;\n    q = &b[1];\n    g(q);\n}}\n");
        let got = kids(&src);
        assert!(got.iter().any(|(f, t)| f == POINTER && t.contains("    q = &b[j];\n    q->x = s;\n    q->y = s * s;\n    q = &b[1];")));
        assert!(got.iter().all(|(f, _)| f != ARROW));
    }

    #[test]
    fn left_alone() {
        // the pointer is read after the run before it is set again
        let live = format!("{HEAD}void func(Vec *p) {{\n    Vec a[5];\n    f32 x, y;\n    u32 j;\n    x = a[j].x;\n    y = a[j].y;\n    g(p);\n}}\n");
        assert!(kids(&live).iter().all(|(_, t)| !t.contains("p = &a[j]")));
        // different indices, a single read, the index set in the run
        assert!(kids(&format!("{HEAD}void func(void) {{\n    Vec a[5];\n    f32 x, y;\n    u32 i, j;\n    x = a[i].x;\n    y = a[j].y;\n    g(x, y);\n}}\n")).is_empty());
        assert!(kids(&format!("{HEAD}void func(void) {{\n    Vec a[5];\n    f32 x;\n    u32 j;\n    x = a[j].x;\n    g(x);\n}}\n")).is_empty());
        assert!(kids(&format!("{HEAD}void func(void) {{\n    Vec a[5];\n    s32 j;\n    f32 y;\n    j = a[j].x;\n    y = a[j].y;\n    g(y);\n}}\n")).is_empty());
    }
}
