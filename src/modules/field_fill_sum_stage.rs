//! Rust-only repair: a record filled field by field, written in field order, with its one weighted sum staged.
//!
//! A 62-instruction N64 record copy (KMC GCC 2.7.2, `-G0 -mips3 -mgp32 -mfp32 -O2`) copies a name with `strcpy`
//! and then some twenty fields from one record into another, one of them a weighted sum
//! `((a * 5 + b) * 3 + 7) + c`. m2c wrote the stores in the order the second scheduler left them (`0x28` before
//! `0x24`, the last byte `0x2F` after the three halfword constants at `0x54`..`0x58`), and the search had fenced them
//! in `do { do { .. } while (0); } while (0);`. Three things had to change together, each alone scoring no
//! better (from 800 with the call fixed: 470, 615, 625; any two: 205..430):
//! - **the stores in field order.** A run of stores through one base at constant offsets, sorted by offset: the
//!   order a developer fills a structure in, and the one the scheduler reorders into the target's. Out of order, the
//!   destination pointer's live range is longer than the source's and the two parameters swap `$s0`/`$s1`
//!   (hypothesis: global.c's priority, refs over live length, the destination then ranks first);
//! - **the sum staged** as `t = a * 5 + b; u = t * 3; do { v = c + (u + 7); } while (0);`: the load of `c` must come
//!   after the product and be the first operand of the final add, so local-alloc ties it to the result's register
//!   (`lw $v1, 0x11c($s0); addu $v1, $v1, $v0` in the target). The `do { } while (0)` is a scheduling boundary that
//!   keeps the `+ 7` before that load (without it the `addiu` moves below the `lw`: 60); it is scaffolding;
//! - **the search's single-statement fences opened**.
//! With m2c's missing `strcpy` destination passed on as well (`passthrough_argument`: `strcpy(temp_a1)` ->
//! `strcpy(arg0, temp_a1)`, the target never writes `$a0`), the one child is exact (480 in the app, 800 locally
//! once the call compiled, -> 0).
//!
//! Children: every change on its own, the stores sorted with the sums staged, the same with the fences opened, and
//! that combination on each `passthrough_argument` child (the steps only pay off together).
use super::passthrough_argument_repairs;
use super::pattern_repairs::{finditer, group, re, span};
use super::{cs, RustRepairMeta};
use crate::pyre::Regex;
use std::sync::OnceLock;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "field_fill_sum_stage",
    families: &["field_fill_sum_stage"],
    needs: &["source", "name", "asm", "header"],
    order: 96,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "field_fill_sum_stage";
const LIMIT: usize = 10;
const IDENT: &str = r"[A-Za-z_]\w*";
const NUMBER: &str = r"(?:0[xX][0-9A-Fa-f]+|\d+)[uUlL]*";

type Text = Vec<char>;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// The index of the `)` closing the `(` at `open`, if any.
fn close_of(t: &[char], open: usize) -> Option<usize> {
    let mut depth = 0i32;
    for (i, &c) in t.iter().enumerate().skip(open) {
        if c == '(' {
            depth += 1;
        } else if c == ')' {
            depth -= 1;
            if depth == 0 {
                return Some(i);
            }
        }
    }
    None
}

/// `e` without blanks at its ends and without parentheses that wrap all of it (a cast's are kept: `(s32) x`).
fn strip(e: &[char]) -> Text {
    let mut t: Text = st(e).trim().chars().collect();
    while t.first() == Some(&'(') && close_of(&t, 0) == Some(t.len() - 1) {
        let inner: Text = st(&t[1..t.len() - 1]).trim().chars().collect();
        if inner.is_empty() || re(&format!(r"\A(?:(?:un)?signed\s+|const\s+|volatile\s+)*{IDENT}(?:\s*\*)*\Z")).match_at(&inner, 0).is_some() {
            break;
        }
        t = inner;
    }
    t
}

/// The operands of `e` split at its top-level binary `op` (`+` or `*`): unary signs and derefs, `++`, `+=` and
/// anything inside parentheses or brackets stay whole.
fn split_top(e: &[char], op: char) -> Vec<Text> {
    let mut parts = vec![];
    let mut depth = 0i32;
    let mut start = 0;
    for i in 0..e.len() {
        let c = e[i];
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            _ => {}
        }
        if c != op || depth != 0 {
            continue;
        }
        if e.get(i + 1) == Some(&op) || e.get(i + 1) == Some(&'=') || (i > 0 && e[i - 1] == op) {
            return vec![e.to_vec()];
        }
        let before = e[..i].iter().rev().find(|c| !c.is_whitespace());
        let binary = matches!(before, Some(&c) if c.is_alphanumeric() || c == '_' || c == ')' || c == ']');
        if !binary {
            continue;
        }
        parts.push(e[start..i].to_vec());
        start = i + 1;
    }
    parts.push(e[start..].to_vec());
    parts
}

fn literal(e: &[char]) -> bool {
    re(&format!(r"\A{NUMBER}\Z")).match_at(e, 0).is_some()
}

fn calls(e: &[char]) -> bool {
    re(r"(?<![\w.>])[A-Za-z_]\w*\s*\(").search(e, 0).is_some() || e.contains(&'=') || st(e).contains("++") || st(e).contains("--")
}

/// `(P, K2, K3, L)` of a right-hand side `((P) * K2 + K3) + L` (either operand order of each sum and product), `P`
/// itself a sum and `L` a value that is no literal.
fn weighted_sum(rhs: &[char]) -> Option<(Text, Text, Text, Text)> {
    let terms = split_top(&strip(rhs), '+');
    if terms.len() != 2 {
        return None;
    }
    for e in 0..2 {
        let (outer, last) = (strip(&terms[e]), strip(&terms[1 - e]));
        if literal(&last) || calls(&last) {
            continue;
        }
        let inner = split_top(&outer, '+');
        if inner.len() != 2 {
            continue;
        }
        let (a, b) = (strip(&inner[0]), strip(&inner[1]));
        let (scaled, k3) = if literal(&b) { (a, b) } else if literal(&a) { (b, a) } else { continue };
        let factors = split_top(&scaled, '*');
        if factors.len() != 2 {
            continue;
        }
        let (x, y) = (strip(&factors[0]), strip(&factors[1]));
        let (p, k2) = if literal(&y) { (x, y) } else if literal(&x) { (y, x) } else { continue };
        if split_top(&p, '+').len() < 2 || calls(&p) {
            continue;
        }
        return Some((p, k2, k3, last));
    }
    None
}

fn fresh(text: &[char], base: &str) -> String {
    let mut n = 1;
    loop {
        let name = if n == 1 { base.to_string() } else { format!("{base}{n}") };
        if re(&format!(r"\b{name}\b")).search(text, 0).is_none() {
            return name;
        }
        n += 1;
    }
}

fn re_assign() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(&format!(r"(?m)^([ \t]*)({IDENT})\s*=(?!=)\s*([^;{{}}]+);[ \t]*$")))
}

/// Every weighted sum `v = ((a * K + b) * K2 + K3) + c;` staged in a block of its own.
fn stage(source: &[char]) -> Option<Text> {
    let sum = fresh(source, "staged_sum");
    let scaled = fresh(source, "staged_scaled");
    let mut edits = vec![];
    for m in finditer(re_assign(), source, 0, source.len()) {
        let rhs = group(source, &m, 3);
        let Some((p, k2, k3, last)) = weighted_sum(&rhs) else { continue };
        let indent = st(&group(source, &m, 1));
        let v = st(&group(source, &m, 2));
        let (s, e) = span(&m, 0);
        let text = format!(
            "{indent}{{\n{indent}    s32 {sum};\n{indent}    s32 {scaled};\n{indent}    {sum} = {};\n{indent}    {scaled} = {sum} * {};\n{indent}    do {{ {v} = {} + ({scaled} + {}); }} while (0);\n{indent}}}",
            st(&p),
            st(&k2),
            st(&last),
            st(&k3)
        );
        edits.push((s, e, text));
    }
    if edits.is_empty() {
        return None;
    }
    let mut out = source.to_vec();
    for (s, e, t) in edits.into_iter().rev() {
        out.splice(s..e, t.chars());
    }
    Some(out)
}

/// `(base, offset)` of a store target at a constant offset from a plain name: `B[K]`, `*(T *)(B + K)`,
/// `(*(T *)((s8 *)B + K))`.
fn store_slot(lhs: &[char]) -> Option<(String, i64)> {
    let l = strip(lhs);
    let num = |t: &[char]| -> Option<i64> {
        let s = st(t);
        let s = s.trim_end_matches(['u', 'U', 'l', 'L']);
        if let Some(h) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
            i64::from_str_radix(h, 16).ok()
        } else {
            s.parse().ok()
        }
    };
    let index = re(&format!(r"\A({IDENT})\s*\[\s*({NUMBER})\s*\]\Z"));
    if let Some(m) = index.match_at(&l, 0) {
        return Some((st(&group(&l, &m, 1)), num(&group(&l, &m, 2))?));
    }
    let cast = r"\(\s*(?:(?:un)?signed\s+|const\s+|volatile\s+)*[A-Za-z_]\w*\s*\*\s*\)";
    let deref = re(&format!(r"\A\*\s*{cast}\s*\(\s*(?:{cast}\s*)?({IDENT})\s*\+\s*({NUMBER})\s*\)\Z"));
    let m = deref.match_at(&l, 0)?;
    Some((st(&group(&l, &m, 1)), num(&group(&l, &m, 2))?))
}

/// `(indent, base, offset)` of a line that is one store `slot = value;` whose value calls nothing, writes nothing and
/// reads nothing through the same base.
fn store_line(line: &[char]) -> Option<(String, String, i64)> {
    let m = re(r"\A([ \t]*)([^=;{}]+?)\s*=(?!=)\s*([^;{}]+);[ \t]*\Z").match_at(line, 0)?;
    let lhs = group(line, &m, 2);
    let rhs = group(line, &m, 3);
    let last = lhs.iter().rev().find(|c| !c.is_whitespace()).copied();
    if matches!(last, Some('+' | '-' | '*' | '/' | '%' | '&' | '|' | '^' | '<' | '>' | '!')) || calls(&rhs) {
        return None;
    }
    let (base, offset) = store_slot(&lhs)?;
    if re(&format!(r"(?<![\w.>]){base}\b")).search(&rhs, 0).is_some() {
        return None;
    }
    Some((st(&group(line, &m, 1)), base, offset))
}

/// Runs of two or more adjacent stores through one base, with one indent, sorted by offset (stable).
fn sort_runs(source: &[char]) -> Option<Text> {
    let text = st(source);
    let mut lines: Vec<String> = text.split('\n').map(String::from).collect();
    let keys: Vec<Option<(String, String, i64)>> = lines.iter().map(|l| store_line(&cs(l))).collect();
    let mut changed = false;
    let mut i = 0;
    while i < lines.len() {
        let Some((indent, base, _)) = keys[i].clone() else {
            i += 1;
            continue;
        };
        let mut j = i + 1;
        while j < lines.len() && matches!(&keys[j], Some((d, b, _)) if *d == indent && *b == base) {
            j += 1;
        }
        if j - i >= 2 {
            let mut run: Vec<(i64, String)> = (i..j).map(|k| (keys[k].as_ref().unwrap().2, lines[k].clone())).collect();
            let mut offsets: Vec<i64> = run.iter().map(|r| r.0).collect();
            offsets.dedup();
            let mut unique = offsets.clone();
            unique.sort();
            unique.dedup();
            // A slot stored twice keeps its order: sorting it would change which value stays.
            if unique.len() == j - i && run.windows(2).any(|w| w[0].0 > w[1].0) {
                run.sort_by_key(|r| r.0);
                for (k, (_, l)) in run.into_iter().enumerate() {
                    lines[i + k] = l;
                }
                changed = true;
            }
        }
        i = j;
    }
    changed.then(|| cs(&lines.join("\n")))
}

/// The search's `do { .. } while (0);` fences around one simple statement opened (nested ones too).
fn unfence(source: &[char]) -> Option<Text> {
    let fence = re(r"do\s*\{\s*((?:do\s*\{\s*)*)([^{};]*;)\s*((?:\}\s*while\s*\(\s*0\s*\)\s*;\s*)*)\}\s*while\s*\(\s*0\s*\)\s*;");
    let mut edits = vec![];
    for m in finditer(&fence, source, 0, source.len()) {
        let opens = st(&group(source, &m, 1)).matches("do").count();
        let closes = st(&group(source, &m, 3)).matches("while").count();
        if opens != closes {
            continue;
        }
        let (s, e) = span(&m, 0);
        edits.push((s, e, group(source, &m, 2).to_vec()));
    }
    if edits.is_empty() {
        return None;
    }
    let mut out = source.to_vec();
    for (s, e, t) in edits.into_iter().rev() {
        out.splice(s..e, t);
    }
    Some(out)
}

fn combined(source: &[char]) -> Option<Text> {
    let sorted = sort_runs(source).unwrap_or_else(|| source.to_vec());
    stage(&sorted).or_else(|| (sorted != source).then_some(sorted))
}

/// `variants(source, name, asm, header)`: the children described in the module's comment.
/// `unguarded`, without the children that pass a call an argument the target never sets (`call_slots::gains_fit`).
pub fn variants(source: &[char], name: &[char], asm: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let mut out = unguarded(source, name, asm, header);
    out.retain(|(_, child)| super::call_slots::gains_fit(source, child, name, asm));
    out
}

fn unguarded(source: &[char], name: &[char], asm: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let mut out: Vec<(Text, Text)> = vec![];
    let mut push = |t: Option<Text>, out: &mut Vec<(Text, Text)>| {
        if let Some(t) = t {
            if t != source && !out.iter().any(|(_, o)| *o == t) {
                out.push((cs(FAMILY), t));
            }
        }
    };
    let mut bases: Vec<Text> = vec![source.to_vec()];
    if !asm.is_empty() {
        let forwarded = passthrough_argument_repairs::variants(source, name, Some(asm), Some(&cs("mips")), header, &[], false, None, 0, None, &[]);
        for (_, t) in forwarded.unwrap_or_default().into_iter().take(2) {
            bases.push(t);
        }
    }
    for base in &bases {
        if let Some(open) = unfence(base) {
            push(combined(&open), &mut out);
        }
        push(combined(base), &mut out);
    }
    push(stage(source), &mut out);
    push(sort_runs(source), &mut out);
    out.truncate(LIMIT);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "field_fill_sum_stage.variants" => {
            let arg = |i: usize| text(a.get(i).copied().unwrap_or(""));
            let v = variants(&arg(0), &arg(1), &arg(2), &arg(3));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BEST: &str = "s32 strcpy();\n\nvoid f(void *arg0, void *arg1, s32 arg2) {\n    s32 temp_a1;\n    u8 var_v1;\n    u8 temp_v0;\n\n    temp_a1 = arg1 + 0x14;\n    strcpy(temp_a1);\n    temp_v0 = (*(u8 *)((s8 *)arg1 + 0x1B9));\n    var_v1 = temp_v0 - 1;\n    if (temp_v0 == 0) {\n        var_v1 = ((((((*(s32 *)((s8 *)arg1 + 0x1AC)) * 5) + (*(s32 *)((s8 *)arg1 + 0x12C))) * 3) + 7)) + ((*(s32 *)((s8 *)arg1 + 0x11C)));\n    }\n    (*(s8 *)((s8 *)arg0 + 0x19)) = var_v1;\n    (*(s32 *)((s8 *)arg0 + 0x28)) = arg2;\n    do { do { (*(s32 *)((s8 *)arg0 + 0x24)) = (s32) (*(s32 *)((s8 *)arg1 + 0x1AC)); } while (0); } while (0);\n    do { do { (*(u8 *)((s8 *)arg0 + 0x2C)) = (u8) (*(u8 *)((s8 *)arg1 + 0x1B8)); } while (0); } while (0);\n    (*(s16 *)((s8 *)arg0 + 0x54)) = 0xCF;\n    (*(s16 *)((s8 *)arg0 + 0x56)) = 0xCF;\n    (*(s16 *)((s8 *)arg0 + 0x58)) = 0;\n    do { do { (*(u8 *)((s8 *)arg0 + 0x2F)) = (u8) (*(u8 *)((s8 *)arg1 + 0x1BD)); } while (0); } while (0);\n}\n";

    const ASM: &str = "glabel f\n    /* 0 80011CA4 27BDFFD8 */  addiu      $sp, $sp, -0x28\n    /* 4 80011CA8 AFB1001C */  sw         $s1, 0x1C($sp)\n    /* 8 80011CAC 00808821 */  addu       $s1, $a0, $zero\n    /* C 80011CB0 AFB00018 */  sw         $s0, 0x18($sp)\n    /* 10 80011CB4 00A08021 */  addu       $s0, $a1, $zero\n    /* 14 80011CB8 AFB20020 */  sw         $s2, 0x20($sp)\n    /* 18 80011CBC 00C09021 */  addu       $s2, $a2, $zero\n    /* 1C 80011CC0 26050014 */  addiu      $a1, $s0, 0x14\n    /* 20 80011CC4 AFBF0024 */  sw         $ra, 0x24($sp)\n    /* 24 80011CC8 0C016A5C */  jal        strcpy\n    /* 28 80011CCC AFA50010 */   sw        $a1, 0x10($sp)\n    /* 2C 80011CD0 920201BC */  lbu        $v0, 0x1BC($s0)\n    /* 30 80011CD4 03E00008 */  jr         $ra\n    /* 34 80011CD8 27BD0028 */   addiu     $sp, $sp, 0x28\n";

    fn run(src: &str, asm: &str) -> Vec<String> {
        variants(&cs(src), &cs("f"), &cs(asm), &[]).into_iter().map(|(_, t)| st(&t)).collect()
    }

    #[test]
    fn stages_the_weighted_sum() {
        let out = stage(&cs("void f(s32 *p) {\n    if (p) {\n        v = ((p[1] * 5 + p[2]) * 3 + 7) + p[3];\n    }\n}\n")).map(|t| st(&t)).unwrap();
        assert!(out.contains("staged_sum = p[1] * 5 + p[2];"), "{out}");
        assert!(out.contains("staged_scaled = staged_sum * 3;"), "{out}");
        assert!(out.contains("do { v = p[3] + (staged_scaled + 7); } while (0);"), "{out}");
        let out = stage(&cs("void f(s32 *p) {\n    v = p[3] + (7 + 3 * (p[2] + p[1] * 5));\n}\n")).map(|t| st(&t)).unwrap();
        assert!(out.contains("staged_sum = p[2] + p[1] * 5;") && out.contains("v = p[3] + (staged_scaled + 7);"), "{out}");
    }

    #[test]
    fn sorts_a_store_run_by_offset() {
        let src = "void f(u8 *a, u8 *b, s32 n) {\n    *(s32 *)(a + 0x28) = n;\n    *(s32 *)(a + 0x24) = *(s32 *)(b + 0x1AC);\n    a[0x2C] = b[0x1B8];\n    *(s16 *)(a + 0x54) = 0xCF;\n    a[0x2F] = b[0x1BD];\n}\n";
        let out = st(&sort_runs(&cs(src)).unwrap());
        let order: Vec<usize> = ["0x24", "0x28", "0x2C", "0x2F", "0x54"].iter().map(|k| out.find(&format!("a + {k}")).or_else(|| out.find(&format!("a[{k}]"))).unwrap()).collect();
        assert!(order.windows(2).all(|w| w[0] < w[1]), "{out}");
    }

    #[test]
    fn leaves_dependent_or_repeated_stores() {
        assert!(sort_runs(&cs("void f(u8 *a) {\n    a[2] = 1;\n    a[1] = a[2];\n}\n")).is_none());
        assert!(sort_runs(&cs("void f(u8 *a) {\n    a[2] = 1;\n    a[1] = g();\n}\n")).is_none());
        assert!(sort_runs(&cs("void f(u8 *a) {\n    a[2] = 1;\n    a[1] = 2;\n    a[2] = 3;\n}\n")).is_none());
        assert!(stage(&cs("void f(s32 *p) { v = p[1] * 3 + 7 + p[3]; }")).is_none());
    }

    #[test]
    fn combined_child_from_the_saved_best() {
        let out = run(BEST, ASM);
        let all = out.iter().find(|t| t.contains("strcpy(arg0, temp_a1);") && t.contains("staged_scaled") && !t.contains("do { do {")).expect("combined child");
        let p24 = all.find("arg0 + 0x24").unwrap();
        let p28 = all.find("arg0 + 0x28").unwrap();
        let p2f = all.find("arg0 + 0x2F").unwrap();
        let p54 = all.find("arg0 + 0x54").unwrap();
        assert!(p24 < p28 && p2f < p54, "{all}");
        assert!(all.contains("do { var_v1 = *(s32 *)((s8 *)arg1 + 0x11C) + (staged_scaled + 7); } while (0);"), "{all}");
        // Without the target's assembly the call is left, the rest still offered.
        assert!(run(BEST, "").iter().all(|t| t.contains("strcpy(temp_a1);")));
    }
}
