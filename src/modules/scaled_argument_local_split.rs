//! Rust-only repair: a float local set to `(E) * K / D` (two literal factors) and then only passed on, kept as `E`
//! with the scaling written at each read (`V = E;` ... `__sinf(V * K / D)`), and float locals set to a literal moved
//! down to the statement that first reads them; offered alone and as one combined child.
//!
//! GCC 2.x's cse shares `V * K / D` between the reads by itself (calls don't clobber pseudos), so both spellings are
//! the same instructions, but the allocation differs: with the scaling in the local the `add.s` of `E` is written
//! straight into the long-lived variable (one long range that starts at the add), while with `V = E` the sum is a
//! short block-local value and the shared product is born at the `mul.s`, which ranks it above a constant kept across
//! the calls (`180.0f`) and the eye coordinate (global.c's `floor_log2 (refs) * refs / live_length`; hypothesis read
//! from the `-O1` registers, not from a dump). A literal set early in a block keeps its pseudo live over the calls
//! before its first read and takes a saved register another value needs.
//! A 1494-instruction N64 orbit-camera update (KMC GCC 2.7.2 `-G0 -mips3 -mgp32 -mfp32 -O1`) matched only with both:
//! 640 with neither, 2474 with the split alone, 2785 with the sink alone, 0 with both.
//! Children: every split with each sink (the combined step) and with every sink, every split at once, each split alone,
//! each sink alone and every sink at once (at most `MAX_SINGLE` of each kind).
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, re, re_m};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "scaled_argument_local_split",
    families: &["scaled_argument_local_split"],
    needs: &["source", "name"],
    order: 90,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "scaled_argument_local_split";
const IDENT: &str = r"[A-Za-z_]\w*";
const LIT: &str = r"(?:\d+\.\d*|\.\d+|\d+)[fF]?";
const FLOATS: &str = r"(?:f32|f64|float|double)";
const MAX_SINGLE: usize = 12;

type Text = Vec<char>;
type Edit = (usize, usize, Text);

fn s(t: &[char]) -> String {
    t.iter().collect()
}

/// Brace depth at every index of `clean[from..to]` (depth before the character), relative to `from`.
fn depths(clean: &[char], from: usize, to: usize) -> Vec<i32> {
    let mut d = 0;
    let mut out = Vec::with_capacity(to - from);
    for c in &clean[from..to] {
        out.push(d);
        match c {
            '{' => d += 1,
            '}' => d -= 1,
            _ => {}
        }
    }
    out
}

fn balanced(t: &str) -> bool {
    let mut d = 0i32;
    for c in t.chars() {
        match c {
            '(' => d += 1,
            ')' => {
                d -= 1;
                if d < 0 {
                    return false;
                }
            }
            _ => {}
        }
    }
    d == 0
}

/// Every word occurrence of `var` in `clean[from..to]` that is not a member name: (start, end).
fn occurrences(clean: &[char], var: &str, from: usize, to: usize) -> Vec<(usize, usize)> {
    let r = re(&format!(r"(?<![\w.>]){var}\b"));
    finditer(&r, clean, from, to).iter().map(|m| (m[0].unwrap(), m[1].unwrap())).collect()
}

/// Whether the occurrence at `end` is written (`=`, `op=`, `++`, `--`).
fn written(clean: &[char], start: usize, end: usize) -> bool {
    let after: String = clean[end..(end + 3).min(clean.len())].iter().collect();
    let after = after.trim_start();
    let before: String = clean[start.saturating_sub(2)..start].iter().collect();
    (after.starts_with('=') && !after.starts_with("=="))
        || ["+=", "-=", "*=", "/=", "|=", "&=", "^=", "++", "--"].iter().any(|op| after.starts_with(op))
        || before.ends_with("++")
        || before.ends_with("--")
}

/// The start of the first line in `clean[from..to]` that is a `case`/`default`/goto label: the value doesn't flow there.
fn label_line(clean: &[char], from: usize, to: usize) -> usize {
    let r = re_m(&format!(r"^[ \t]*(?:case\b[^:\n]*|default|{IDENT})[ \t]*:(?!:)"));
    finditer(&r, clean, from, to).first().map(|m| m[0].unwrap()).unwrap_or(to)
}

fn locals(clean: &[char], from: usize, to: usize) -> Vec<String> {
    let decl = re_m(&format!(r"^[ \t]*{FLOATS}\s+({IDENT})\s*;"));
    finditer(&decl, clean, from, to).iter().map(|m| s(&clean[m[2].unwrap()..m[3].unwrap()])).collect()
}

/// The splits: `V = (E) op1 K op2 D;` rewritten as `V = E;`, each read up to the next write as `V op1 K op2 D`.
fn splits(source: &[char], clean: &[char], from: usize, to: usize, floats: &[String]) -> Vec<Vec<Edit>> {
    let site = re_m(&format!(
        r"^([ \t]*)({IDENT})\s*=\s*\((.+)\)\s*([*/])\s*({LIT})\s*([*/])\s*({LIT})\s*;[ \t]*$"
    ));
    let mut out = vec![];
    for m in finditer(&site, clean, from, to) {
        let var = s(&clean[m[4].unwrap()..m[5].unwrap()]);
        if !floats.contains(&var) {
            continue;
        }
        let inner = s(&source[m[6].unwrap()..m[7].unwrap()]);
        if !balanced(&inner) || !occurrences(&cs(&inner), &var, 0, inner.chars().count()).is_empty() {
            continue;
        }
        let (op1, k, op2, d) = (
            s(&clean[m[8].unwrap()..m[9].unwrap()]),
            s(&source[m[10].unwrap()..m[11].unwrap()]),
            s(&clean[m[12].unwrap()..m[13].unwrap()]),
            s(&source[m[14].unwrap()..m[15].unwrap()]),
        );
        if !finditer(&re(&format!(r"(?&)\s*\(*\s*{var}\b")), clean, from, to).is_empty() {
            continue;
        }
        let stmt_end = m[1].unwrap();
        let stop = label_line(clean, stmt_end, to);
        let mut reads = vec![];
        let mut ok = true;
        for (a, b) in occurrences(clean, &var, stmt_end, stop) {
            if written(clean, a, b) {
                // the value read on the right of this write is still ours (`V = V + 1`): leave the site
                let line_start = clean[..a].iter().rposition(|&c| c == '\n').map(|p| p + 1).unwrap_or(0);
                if reads.iter().any(|&(ra, _)| ra >= line_start) {
                    ok = false;
                }
                let semi = (b..to).find(|&i| clean[i] == ';').unwrap_or(to);
                if !occurrences(clean, &var, b, semi).is_empty() {
                    ok = false;
                }
                break;
            }
            reads.push((a, b));
        }
        if !ok || reads.is_empty() {
            continue;
        }
        let ind = s(&source[m[2].unwrap()..m[3].unwrap()]);
        let mut edits: Vec<Edit> = vec![(m[0].unwrap(), stmt_end, cs(&format!("{ind}{var} = {inner};")))];
        for (a, b) in reads {
            let prev = clean[..a].iter().rev().find(|c| !c.is_whitespace()).copied().unwrap_or(' ');
            let next = clean[b..].iter().find(|c| !c.is_whitespace()).copied().unwrap_or(' ');
            let bare = matches!(prev, '(' | ',' | '=') && matches!(next, ')' | ',' | ';');
            let scaled = format!("{var} {op1} {k} {op2} {d}");
            edits.push((a, b, cs(&if bare { scaled } else { format!("({scaled})") })));
        }
        out.push(edits);
    }
    out
}

/// The sinks: `Z = LIT;` (a float local) moved to just before the first later statement of the same block that reads
/// `Z`, when that is not the next statement and nothing in between reads or writes it.
fn sinks(source: &[char], clean: &[char], from: usize, to: usize, floats: &[String]) -> Vec<Vec<Edit>> {
    let site = re_m(&format!(r"^[ \t]*({IDENT})\s*=\s*-?{LIT}\s*;[ \t]*\n"));
    let depth = depths(clean, from, to);
    let mut out = vec![];
    for m in finditer(&site, clean, from, to) {
        let var = s(&clean[m[2].unwrap()..m[3].unwrap()]);
        if !floats.contains(&var) {
            continue;
        }
        let (start, end) = (m[0].unwrap(), m[1].unwrap());
        let here = depth[start - from];
        let stop = label_line(clean, end, to);
        let Some(&(use_at, _)) = occurrences(clean, &var, end, stop).first() else { continue };
        let line = clean[..use_at].iter().rposition(|&c| c == '\n').map(|p| p + 1).unwrap_or(0);
        if line <= end || depth[line - from] != here || (end..line).any(|i| depth[i - from] < here) {
            continue;
        }
        // only past statements of the same block (no brace left open at the target line)
        if (line..use_at).any(|i| matches!(clean[i], '{' | '}')) {
            continue;
        }
        let moved = s(&source[start..end]);
        out.push(vec![(start, end, vec![]), (line, line, cs(&moved))]);
    }
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let (from, to) = (part.opening + 1, part.end.saturating_sub(1));
    let floats = locals(clean, from, to);
    if floats.is_empty() {
        return vec![];
    }
    let split = splits(source, clean, from, to, &floats);
    let sink = sinks(source, clean, from, to, &floats);
    let mut out: Vec<(Text, Text)> = vec![];
    let mut seen = std::collections::HashSet::new();
    let mut push = |edits: Vec<Edit>| {
        if edits.is_empty() {
            return;
        }
        let cand = edit(source, &edits);
        if cand != source && seen.insert(cand.clone()) {
            out.push((cs(FAMILY), cand));
        }
    };
    let all: Vec<Edit> = split.iter().flatten().cloned().collect();
    let sunk: Vec<Edit> = sink.iter().flatten().cloned().collect();
    if !all.is_empty() {
        for one in sink.iter().take(MAX_SINGLE) {
            let mut both = all.clone();
            both.extend(one.iter().cloned());
            push(both);
        }
        if sink.len() > 1 {
            let mut both = all.clone();
            both.extend(sunk.iter().cloned());
            push(both);
        }
    }
    push(all);
    for one in split.iter().take(MAX_SINGLE) {
        push(one.clone());
    }
    for one in sink.iter().take(MAX_SINGLE) {
        push(one.clone());
    }
    push(sunk);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "scaled_argument_local_split.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "void f(u16 i) {\n    f32 ang;\n    f32 x;\n    f32 z;\n    f32 inv;\n    ang = (a[i] + b[i]) * 3.14f / 180.0f;\n    x = __sinf(ang) * d[i];\n    x = x - __sinf(ang) * 2.0f + ang;\n    z = 0.0f;\n    inv = 1.0f / x;\n    x = g(inv);\n    q = 400.0f;\n    p = z;\n}\n";

    #[test]
    fn combined_child_first() {
        let res = variants(&cs(SRC), &cs("f"));
        assert!(res.len() >= 3, "{}", res.len());
        let both = s(&res[0].1);
        assert!(both.contains("    ang = a[i] + b[i];\n"), "{both}");
        assert!(both.contains("x = __sinf(ang * 3.14f / 180.0f) * d[i];"), "{both}");
        assert!(both.contains("+ (ang * 3.14f / 180.0f);"), "{both}");
        assert!(both.contains("    q = 400.0f;\n    z = 0.0f;\n    p = z;\n"), "{both}");
        assert!(!both.contains("    z = 0.0f;\n    inv"), "{both}");
        let split = s(&res[1].1);
        assert!(split.contains("    ang = a[i] + b[i];\n") && split.contains("    z = 0.0f;\n    inv"), "{split}");
    }

    #[test]
    fn each_sink_alone_with_the_splits() {
        let src = "void f(void) {\n    f32 v;\n    f32 z;\n    f32 k;\n    v = (a + b) * 3.14f / 180.0f;\n    z = 0.0f;\n    g(v);\n    k = 400.0f;\n    h(z);\n    h(k * z);\n}\n";
        let res = variants(&cs(src), &cs("f"));
        let first = s(&res[0].1);
        assert!(first.contains("    g(v * 3.14f / 180.0f);\n    k = 400.0f;\n    z = 0.0f;\n    h(z);\n"), "{first}");
        let second = s(&res[1].1);
        assert!(second.contains("    z = 0.0f;\n    g(v * 3.14f / 180.0f);\n    h(z);\n    k = 400.0f;\n    h(k * z);"), "{second}");
    }

    #[test]
    fn leaves_globals_self_reads_and_other_blocks() {
        let src = "void f(void) {\n    f32 v;\n    G = (a + b) * 2.0f / 3.0f;\n    v = (v + b) * 2.0f / 3.0f;\n    use(v);\n}\n";
        assert!(variants(&cs(src), &cs("f")).is_empty());
        let src = "void f(void) {\n    f32 z;\n    z = 0.0f;\n    g();\n    if (c) {\n        use(z);\n    }\n}\n";
        assert!(variants(&cs(src), &cs("f")).is_empty());
    }

    #[test]
    fn stops_at_case_labels() {
        let src = "void f(s32 k) {\n    f32 v;\n    switch (k) {\n    case 0:\n        v = (a + b) * 3.14f / 180.0f;\n        g(v);\n        break;\n    case 1:\n        g(v);\n        break;\n    }\n}\n";
        let res = variants(&cs(src), &cs("f"));
        assert_eq!(res.len(), 1);
        let out = s(&res[0].1);
        assert!(out.contains("g(v * 3.14f / 180.0f);\n        break;\n    case 1:\n        g(v);"), "{out}");
    }
}
