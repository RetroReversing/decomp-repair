//! Sequential loops that share one counter, even when a nested loop's own counter sits between them, and a word
//! counter that m2c wrote with halfword masks (`(i << 16) >> 12`, `(i & 0xFFFF) != 80`) narrowed back to a `s16`.
//!
//! GCC 2.7.2's global allocator hands out callee-saved registers by `floor_log2(refs) * refs / live length`. Three
//! sequential loops over one `s16 i` make one pseudo with many references, which outranks an inner loop's counter and
//! takes the first free saved register; written as three variables, the inner counter ranks first and the outer
//! counters swap registers with it. An N64 game's 384-instruction set-up routine (three loops, the middle one
//! nested) was 55 points away with every row a `$s2`/`$s3` swap, and matched once the three loops' counters were one
//! variable. `loop_counter_unify` cannot propose that: it gives up on a width group as soon as two counters overlap
//! (the nested one does), and the last loop's counter was a `s32` read only through halfword masks, so it was not
//! even in the group.
//!
//! The children: each masked word counter narrowed alone; then, with those narrowed, the counters of one width whose
//! loops do not overlap merged into the first of them (the nested counter keeps its own name).

use super::csource::find;
use super::loop_counter_roles_repairs::{apply, overlap, rename};
use super::loop_counter_unify::{scan_with, widest, width};
use super::pattern_repairs::{re, re_m, slice};
use super::{cs, escape, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "loop_counter_chain",
    families: &["loop_counter_chain"],
    needs: &["source", "name"],
    order: 1001,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;
type Edit = (usize, usize, Text);

const FAMILY: &str = "loop_counter_chain";
const IDENT: &str = r"[A-Za-z_]\w*";
const NUMBER: &str = r"(?:-?\d+|0x[0-9A-Fa-f]+)[uUlL]*";
const WORD: &str = r"(?:(?:unsigned|signed)\s+)?(?:int|long)|[su]32";

fn st(t: &[char]) -> String { t.iter().collect() }
fn esc(t: &[char]) -> String { escape(t).iter().collect() }

fn number(t: &[char]) -> Option<i64> {
    let s: String = st(t).trim().trim_end_matches(['u', 'U', 'l', 'L']).to_string();
    if let Some(h) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) { i64::from_str_radix(h, 16).ok() } else { s.parse().ok() }
}

/// `do { i = 0; } while (0);` is a fence around a counter's start: the same program as `i = 0;`, and the counter
/// scan only sees a start written plainly before its loop.
fn unfence(source: &[char], name: &[char]) -> Text {
    let Some(sp) = find(source, name) else { return source.to_vec() };
    let fence = re(&format!(r"do\s*\{{\s*({IDENT}\s*=\s*{NUMBER}\s*;)\s*\}}\s*while\s*\(\s*0\s*\)\s*;"));
    let edits: Vec<Edit> = fence.find_all(slice(source, sp.0, sp.1)).iter()
        .map(|m| (sp.0 + m[0].unwrap(), sp.0 + m[1].unwrap(), source[sp.0 + m[2].unwrap()..sp.0 + m[3].unwrap()].to_vec()))
        .collect();
    apply(source, &edits)
}

/// Rewrite one word counter that is only started, stepped by one and read through halfword masks as an `s16`.
fn narrow_one(source: &[char], body: (usize, usize), var: &[char], decl: (usize, usize)) -> Option<Text> {
    let v = esc(var);
    let text = slice(source, body.0, body.1);
    let mentions: Vec<(usize, usize)> = re(&format!(r"(?<![\w.>]){v}\b")).find_all(text).iter()
        .map(|m| (body.0 + m[0].unwrap(), body.0 + m[1].unwrap()))
        .filter(|&(a, _)| !(decl.0 <= a && a < decl.1)).collect();
    if mentions.is_empty() { return None; }
    let mut covered: Vec<(usize, usize)> = vec![];
    let mut edits: Vec<Edit> = vec![];
    let mut masked = 0;
    let at = |m: &Vec<Option<usize>>, g: usize| body.0 + m[g].unwrap();
    for m in re(&format!(r"(?<![\w.>]){v}\s*=\s*{NUMBER}\s*;|(?<![\w.>]){v}\s*(?:\+=\s*1\s*;|\+\+)|\+\+\s*{v}\b")).find_all(text) {
        covered.push((at(&m, 0), at(&m, 1)));
    }
    for m in re(&format!(r"\(\s*{v}\s*&\s*(?:0xFFFF|0xffff|65535)\s*\)")).find_all(text) {
        covered.push((at(&m, 0), at(&m, 1)));
        edits.push((at(&m, 0), at(&m, 1), cs(&format!("((u16) {})", st(var)))));
        masked += 1;
    }
    // `(i << 16) >> k`, written directly or through a temporary nothing else reads.
    let shifted = |k: i64| -> Option<String> {
        Some(match k { 16 => st(var), 0..=15 => format!("({} << {})", st(var), 16 - k), 17..=31 => format!("({} >> {})", st(var), k - 16), _ => return None })
    };
    for m in re(&format!(r"\(\s*{v}\s*<<\s*(?:0x10|16)\s*\)\s*>>\s*({NUMBER})")).find_all(text) {
        let k = number(&source[at(&m, 2)..at(&m, 3)])?;
        covered.push((at(&m, 0), at(&m, 1)));
        edits.push((at(&m, 0), at(&m, 1), cs(&shifted(k)?)));
        masked += 1;
    }
    for m in re_m(&format!(r"({IDENT})\s*=\s*{v}\s*<<\s*(?:0x10|16)\s*;[ \t]*\n[ \t]*({IDENT})\s*=\s*({IDENT})\s*>>\s*({NUMBER})\s*;")).find_all(text) {
        let t = &source[at(&m, 2)..at(&m, 3)];
        if source[at(&m, 6)..at(&m, 7)] != *t { continue; }
        let k = number(&source[at(&m, 8)..at(&m, 9)])?;
        let uses = re(&format!(r"(?<![\w.>]){}\b", esc(t))).find_all(text).len();
        // the temporary's declaration, its set and its one read
        let declared = re_m(&format!(r"^[ \t]*[A-Za-z_][\w \t]*[ \t]{}[ \t]*;", esc(t))).search(text, 0).is_some();
        if uses != 2 + usize::from(declared) { continue; }
        covered.push((at(&m, 0), at(&m, 1)));
        let u = st(&source[at(&m, 4)..at(&m, 5)]);
        edits.push((at(&m, 0), at(&m, 1), cs(&format!("{u} = {};", shifted(k)?))));
        masked += 1;
    }
    if masked == 0 || mentions.iter().any(|&(a, b)| !covered.iter().any(|&(c, d)| c <= a && b <= d)) { return None; }
    let line: Text = source[decl.0..decl.1].iter().copied().take_while(|&c| c == ' ' || c == '\t').collect();
    edits.push((decl.0, decl.1, cs(&format!("{}s16 {};\n", st(&line), st(var)))));
    Some(apply(source, &edits))
}

/// Every masked word counter, one child each, and one with them all.
fn narrowed(source: &[char], name: &[char]) -> Vec<Text> {
    let Some(sp) = find(source, name) else { return vec![] };
    let Some(open) = (sp.0..sp.1).find(|&i| source[i] == '{') else { return vec![] };
    let decls = re_m(&format!(r"^[ \t]*({WORD})[ \t]+({IDENT})[ \t]*;[ \t]*\n"));
    let names: Vec<Text> = decls.find_all(slice(source, open, sp.1)).iter()
        .map(|m| source[open + m[4].unwrap()..open + m[5].unwrap()].to_vec()).collect();
    let mut out: Vec<Text> = vec![];
    let mut all = source.to_vec();
    for var in &names {
        let locate = |src: &[char]| -> Option<((usize, usize), (usize, usize))> {
            let sp = find(src, name)?;
            let open = (sp.0..sp.1).find(|&i| src[i] == '{')?;
            let d = re_m(&format!(r"^[ \t]*(?:{WORD})[ \t]+{}[ \t]*;[ \t]*\n", esc(var))).search(slice(src, open, sp.1), 0)?;
            Some(((open, sp.1), (open + d[0].unwrap(), open + d[1].unwrap())))
        };
        if let Some((body, decl)) = locate(source) {
            if let Some(t) = narrow_one(source, body, var, decl) { out.push(t); }
        }
        if let Some((body, decl)) = locate(&all) {
            if let Some(t) = narrow_one(&all, body, var, decl) { all = t; }
        }
    }
    if out.len() > 1 { out.push(all); }
    out
}

/// The counters of one width whose loops do not overlap, merged into the first of them.
fn chained(source: &[char], name: &[char]) -> Vec<Text> {
    let Some((found, clean)) = scan_with(source, name, true) else { return vec![] };
    let mut result: Vec<Text> = vec![];
    let mut widths: Vec<&str> = vec![];
    for (_, i) in &found { let w = width(&i.kind).unwrap(); if !widths.contains(&w) { widths.push(w); } }
    for w in widths {
        let mut members: Vec<&(Text, super::loop_counter_unify::Info)> = found.iter().filter(|(_, i)| width(&i.kind) == Some(w)).collect();
        members.sort_by_key(|(_, i)| i.regions[0].0);
        // One chain from each counter onward: the first loops' counters may belong to another family of loops (a
        // grid's inner counter, in the case above, kept its own name while the later three merged).
        for start in 0..members.len() {
            let mut chain: Vec<&(Text, super::loop_counter_unify::Info)> = vec![];
            for m in &members[start..] {
                if chain.iter().all(|c| c.1.regions.iter().all(|a| m.1.regions.iter().all(|b| !overlap(a, b)))) { chain.push(m); }
            }
            if chain.len() < 2 { continue; }
            let survivor = &chain[0];
            let mut edits: Vec<Edit> = vec![];
            for other in &chain[1..] {
                for region in &other.1.regions { edits.extend(rename(region, &survivor.0)); }
                edits.push((other.1.decl.0, other.1.decl.1, vec![]));
            }
            let names: Vec<Text> = chain.iter().map(|c| c.0.clone()).collect();
            let wanted = widest(&found, &names);
            if wanted != survivor.1.kind {
                let line: Text = clean[survivor.1.decl.0..].iter().copied().take_while(|&c| c == ' ' || c == '\t').collect();
                edits.push((survivor.1.decl.0, survivor.1.decl.1, cs(&format!("{}{} {};\n", st(&line), wanted, st(&survivor.0)))));
            }
            let text = apply(source, &edits);
            if !result.contains(&text) { result.push(text); }
        }
    }
    result
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let base = unfence(source, name);
    let mut starts = vec![base.clone()];
    starts.extend(narrowed(&base, name));
    let mut result: Vec<(String, Text)> = vec![];
    let mut push = |t: Text| { if t != source && !result.iter().any(|(_, r)| *r == t) { result.push((FAMILY.to_string(), t)); } };
    for (i, s) in starts.iter().enumerate() {
        if i > 0 { push(s.clone()); }
        for t in chained(s, name) { push(t); }
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "loop_counter_chain.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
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

    const NESTED: &str = "void f(void) {\n    s16 i;\n    s16 j;\n    s16 k;\n    s32 m;\n    s32 t;\n    s32 u;\n    i = 0;\n    do {\n        a(i);\n        i++;\n    } while (i != 4);\n    j = 0;\n    do {\n        k = 0;\n        do {\n            b(j, k);\n            k++;\n        } while (k != 3);\n        j++;\n    } while (j != 5);\n    do { m = 0; } while (0);\n    do {\n        t = m << 0x10;\n        u = t >> 0xC;\n        c(u);\n        m += 1;\n    } while ((m & 0xFFFF) != 0x50);\n}\n";

    #[test]
    fn masked_word_counter_is_narrowed() {
        let out = run(NESTED);
        let narrowed = out.iter().find(|t| t.contains("s16 m;")).expect("a narrowed child");
        assert!(narrowed.contains("u = (m << 4);"));
        assert!(narrowed.contains("while (((u16) m) != 0x50)"));
        assert!(!narrowed.contains("t = m"));
    }

    #[test]
    fn sequential_counters_merge_around_a_nested_one() {
        let out = run(NESTED);
        // the case that motivated it: all three outer counters one variable, the nested one kept
        let merged = out.iter().find(|t| !t.contains("s16 j;") && !t.contains(" m;")).expect("a merged child");
        assert!(merged.contains("s16 k;"));
        assert!(merged.contains("b(i, k);"));
        assert!(merged.contains("u = (i << 4);"));
        assert!(merged.contains("while (((u16) i) != 0x50)"));
        // without the narrowed counter, the two halfword counters still merge
        assert!(out.iter().any(|t| !t.contains("s16 j;") && t.contains("s32 m;")));
    }

    #[test]
    fn temporary_steps_count_and_every_start_is_a_chain() {
        let src = "void f(void) {\n    s16 a;\n    s16 i;\n    s16 j;\n    s16 t;\n    a = 0;\n    do {\n        g(a);\n        a++;\n    } while (a != 2);\n    i = 0;\n    do {\n        g(i);\n        t = i + 1;\n        i = t;\n    } while (t != 4);\n    j = 0;\n    do {\n        h(j);\n        t = j + 1;\n        j = t;\n    } while (t != 5);\n}\n";
        let out = run(src);
        assert!(out.iter().any(|t| !t.contains("s16 i;") && !t.contains("s16 j;") && t.contains("h(a);")));
        assert!(out.iter().any(|t| t.contains("s16 a;") && t.contains("g(a);") && t.contains("h(i);") && !t.contains("s16 j;")));
    }

    #[test]
    fn counter_read_some_other_way_is_kept_wide() {
        let src = "void f(void) {\n    s32 m;\n    m = 0;\n    do {\n        c((m << 0x10) >> 0xC, m);\n        m += 1;\n    } while ((m & 0xFFFF) != 0x50);\n}\n";
        assert!(run(src).iter().all(|t| t.contains("s32 m;")));
    }

    #[test]
    fn overlapping_counters_alone_give_nothing() {
        let src = "void f(void) {\n    s16 j;\n    s16 k;\n    j = 0;\n    do {\n        k = 0;\n        do {\n            b(j, k);\n            k++;\n        } while (k != 3);\n        j++;\n    } while (j != 5);\n}\n";
        assert!(run(src).is_empty());
    }
}
