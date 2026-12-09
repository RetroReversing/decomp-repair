//! Rust-only repair: a two-sided range test on one value that the target compiles as two separate compares to one
//! label, written as the `switch` with a case range that GCC emits that way.
//!
//! ```text
//! v = f();                                  v = f();
//! if ((v < 7) && (v >= 4)) {                switch (v) {
//!     A;                               ->   case 4:
//! } else {                                  case 5:
//!     B;                                    case 6:
//! }                                             A;
//!                                               break;
//!                                           default:
//!                                               B;
//!                                               break;
//!                                           }
//! ```
//!
//! GCC folds `v < 7 && v >= 4` into one unsigned range check (`addiu $v0, $v0, -4; sltiu $v0, $v0, 3`, fold-const.c
//! `fold_range_test`), and no spelling of the `&&` (either order, `<=`/`>`, nested `if`s that share an `else`) keeps
//! two compares. A `switch` whose only cases are one run of consecutive values sharing one body is a single case-range
//! node, which stmt.c `emit_case_nodes` tests against both bounds separately: `slti $v0, $v1, 7; beqz $v0, default;
//! slti $v0, $v1, 4; bnez $v0, default` (with the index copied, `move $v1, $v0`). That is the target's shape in a
//! 532-instruction N64 overlay function (SN GCC 2.8.1, `-O2 -mfp64 -ffast-math`): the folded `&&` left 21 differing
//! rows (the range check and the registers it shifted), the `switch` was byte-identical.
//!
//! The children are gated on the assembly: a `slti`/`sltiu` against `HI` branching away when false (`beqz`) and one
//! against `LO` branching away when true (`bnez`), on the same register and to the same label, within four
//! instructions of each other. A `v < HI && v >= LO` test (either order, `<=` and `>` forms too, parentheses
//! optional) with those bounds on a plain name or member chain, braced arms and no `break` in them (a `switch` would
//! capture it), becomes the `switch`; the `else` arm, if any, is the `default:`. An `if` that is an `else`'s body is
//! left alone. At most 16 values in the range.
use super::aero_text::{match_close, text};
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "split_range_case_switch",
    families: &["split_range_case_switch"],
    needs: &["source", "name", "asm"],
    order: 97,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "split_range_case_switch";
const MAX_VALUES: i64 = 16;

fn number(s: &str) -> Option<i64> {
    let s = s.trim().trim_end_matches(['u', 'U', 'l', 'L']);
    let (neg, s) = s.strip_prefix('-').map_or((false, s), |r| (true, r.trim_start()));
    let v = if let Some(h) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        i64::from_str_radix(h, 16).ok()?
    } else {
        s.parse().ok()?
    };
    Some(if neg { -v } else { v })
}

/// Instructions of the assembly, one per line, without `/* ... */` address comments, labels and directives.
fn instructions(asm: &[char]) -> Vec<Vec<String>> {
    let mut out = vec![];
    for line in asm.iter().collect::<String>().lines() {
        let mut l = line.trim();
        while l.starts_with("/*") {
            match l.find("*/") {
                Some(p) => l = l[p + 2..].trim(),
                None => break,
            }
        }
        if l.is_empty() || l.starts_with('.') || l.ends_with(':') || l.starts_with("glabel") || l.starts_with("endlabel")
            || l.starts_with("alabel") || l.starts_with("nonmatching")
        {
            continue;
        }
        let mut parts = l.splitn(2, char::is_whitespace);
        let op = parts.next().unwrap_or("").to_string();
        let mut words = vec![op];
        words.extend(parts.next().unwrap_or("").split(',').map(|a| a.trim().to_string()));
        out.push(words);
    }
    out
}

/// A compare-and-branch: `slti(u) t, r, K` followed within two instructions by `beqz`/`bnez t, L`:
/// (register, K, branches when the value is below K, label).
fn compares(ins: &[Vec<String>]) -> Vec<(usize, String, i64, bool, String)> {
    let mut out = vec![];
    for (i, w) in ins.iter().enumerate() {
        if !(w[0] == "slti" || w[0] == "sltiu") || w.len() != 4 {
            continue;
        }
        let Some(k) = number(&w[3]) else { continue };
        for next in ins.iter().skip(i + 1).take(2) {
            if (next[0] == "beqz" || next[0] == "bnez") && next.len() == 3 && next[1] == w[1] {
                out.push((i, w[2].clone(), k, next[0] == "bnez", next[2].clone()));
                break;
            }
            if next.get(1) == Some(&w[1]) {
                break;
            }
        }
    }
    out
}

/// The `[LO, HI)` ranges the target tests with two compares that leave to one label.
fn split_ranges(asm: &[char]) -> Vec<(i64, i64)> {
    let ins = instructions(asm);
    let cmp = compares(&ins);
    let mut out = vec![];
    for a in &cmp {
        for b in &cmp {
            let (hi, lo) = (a, b);
            // `hi`: leaves when the value is not below HI; `lo`: leaves when it is below LO
            if hi.3 || !lo.3 || hi.1 != lo.1 || hi.4 != lo.4 || hi.0.abs_diff(lo.0) > 4 || hi.0 == lo.0 {
                continue;
            }
            if lo.2 < hi.2 && hi.2 - lo.2 <= MAX_VALUES && !out.contains(&(lo.2, hi.2)) {
                out.push((lo.2, hi.2));
            }
        }
    }
    out
}

/// `v OP K`: the value's text and its bound, `(lower, LO)` or `(upper, HI)` as `[LO, HI)`.
fn bound(term: &str) -> Option<(String, bool, i64)> {
    let r = re(r"^\s*\(?\s*([A-Za-z_]\w*(?:\s*(?:->|\.)\s*[A-Za-z_]\w*)*)\s*(<=|>=|<|>)\s*(-?\s*(?:0[xX][0-9A-Fa-f]+|\d+)[uUlL]*)\s*\)?\s*$");
    let t = cs(term);
    let m = r.match_at(&t, 0)?;
    let v = text(&t, m[2]?, m[3]?);
    let op = text(&t, m[4]?, m[5]?);
    let k = number(&text(&t, m[6]?, m[7]?))?;
    Some(match op.as_str() {
        "<" => (v, false, k),
        "<=" => (v, false, k + 1),
        ">=" => (v, true, k),
        _ => (v, true, k + 1),
    })
}

/// The condition `a && b` as (value, LO, HI).
fn range_test(cond: &str) -> Option<(String, i64, i64)> {
    let mut inner = cond.trim();
    // one pair of parentheses around the whole condition
    while inner.starts_with('(') && inner.ends_with(')') {
        let t = cs(inner);
        if match_close(&t, 0) != Some(t.len() - 1) {
            break;
        }
        inner = inner[1..inner.len() - 1].trim();
    }
    let parts: Vec<&str> = inner.split("&&").collect();
    if parts.len() != 2 || parts.iter().any(|p| p.contains("||")) {
        return None;
    }
    let (va, la, ka) = bound(parts[0])?;
    let (vb, lb, kb) = bound(parts[1])?;
    let squash = |s: &str| s.chars().filter(|c| !c.is_whitespace()).collect::<String>();
    if squash(&va) != squash(&vb) || la == lb {
        return None;
    }
    let (lo, hi) = if la { (ka, kb) } else { (kb, ka) };
    Some((va, lo, hi))
}

fn skip_ws(t: &[char], mut i: usize) -> usize {
    while i < t.len() && t[i].is_whitespace() {
        i += 1;
    }
    i
}

fn has_word(t: &[char], word: &str) -> bool {
    !finditer(&re(&format!(r"\b{word}\b")), t, 0, t.len()).is_empty()
}

/// The indentation of the line holding `at`.
fn indent(source: &[char], at: usize) -> String {
    let mut s = at;
    while s > 0 && source[s - 1] != '\n' {
        s -= 1;
    }
    source[s..at].iter().take_while(|c| **c == ' ' || **c == '\t').collect()
}

/// An arm's statements (between its braces) as they are: an arm is one level deeper than its `if`, which is where a
/// case's statements go. No trailing newline.
fn arm_body(source: &[char], open: usize, close: usize) -> String {
    let body = text(source, open + 1, close);
    let lines: Vec<&str> = body.lines().filter(|l| !l.trim().is_empty()).collect();
    lines.join("\n")
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let ranges = split_ranges(asm);
    if ranges.is_empty() {
        return vec![];
    }
    let clean = &part.clean;
    let mut sites = vec![];
    for m in finditer(&re(r"\bif\s*\("), clean, part.opening + 1, part.end) {
        let start = m[0].unwrap();
        let open = m[1].unwrap() - 1;
        let Some(close) = match_close(clean, open) else { continue };
        let Some((value, lo, hi)) = range_test(&text(clean, open + 1, close)) else { continue };
        if !ranges.contains(&(lo, hi)) {
            continue;
        }
        // the `if` starts a statement of its own, not an `else`'s body
        let prev: String = clean[part.opening..start].iter().collect();
        let prev = prev.trim_end();
        if !(prev.ends_with(';') || prev.ends_with('{') || prev.ends_with('}') || prev.ends_with(':')) {
            continue;
        }
        let a_open = skip_ws(clean, close + 1);
        if clean.get(a_open) != Some(&'{') {
            continue;
        }
        let Some(a_close) = match_close(clean, a_open) else { continue };
        let mut end = a_close + 1;
        let mut other = None;
        let e = skip_ws(clean, end);
        if clean[e..].starts_with(&cs("else")) && !clean.get(e + 4).is_some_and(|c| c.is_alphanumeric() || *c == '_') {
            let b_open = skip_ws(clean, e + 4);
            if clean.get(b_open) != Some(&'{') {
                continue;
            }
            let Some(b_close) = match_close(clean, b_open) else { continue };
            other = Some((b_open, b_close));
            end = b_close + 1;
        }
        if has_word(&clean[a_open..end], "break") {
            continue;
        }
        let pad = indent(&part.source, start);
        let mut out = format!("switch ({}) {{\n", value.trim());
        for v in lo..hi {
            out.push_str(&format!("{pad}case {v}:\n"));
        }
        let a = arm_body(&part.source, a_open, a_close);
        if !a.is_empty() {
            out.push_str(&a);
            out.push('\n');
        }
        out.push_str(&format!("{pad}    break;\n"));
        if let Some((b_open, b_close)) = other {
            out.push_str(&format!("{pad}default:\n"));
            let b = arm_body(&part.source, b_open, b_close);
            if !b.is_empty() {
                out.push_str(&b);
                out.push('\n');
            }
            out.push_str(&format!("{pad}    break;\n"));
        }
        out.push_str(&format!("{pad}}}"));
        sites.push((start, end, out));
    }
    let mut out: Vec<(Vec<char>, Vec<char>)> = sites
        .iter()
        .map(|(s, e, t)| (cs(FAMILY), edit(source, &[(*s, *e, cs(t))])))
        .collect();
    if sites.len() > 1 {
        // nested sites overlap: only disjoint ones go together
        let mut chosen: Vec<&(usize, usize, String)> = vec![];
        for site in &sites {
            if chosen.iter().all(|c| site.0 >= c.1 || site.1 <= c.0) {
                chosen.push(site);
            }
        }
        if chosen.len() > 1 {
            let edits: Vec<_> = chosen.iter().map(|(s, e, t)| (*s, *e, cs(t))).collect();
            out.push((cs(FAMILY), edit(source, &edits)));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "split_range_case_switch.variants" => {
            let v = variants(&text_of(a[0]), &text_of(a[1]), &text_of(a.get(2).copied().unwrap_or("")));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

fn text_of(a: &str) -> Vec<char> {
    super::fmt::text(a)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(src: &str, asm: &str) -> Vec<String> {
        variants(&cs(src), &cs("f"), &cs(asm)).iter().map(|v| v.1.iter().collect()).collect()
    }

    const SRC: &str = "s32 g(void);\nvoid a(void);\nvoid b(void);\nvoid f(void) {\n    s32 v;\n\n    v = g();\n    if ((v < 7) && (v >= 4)) {\n        a();\n    } else {\n        b();\n    }\n}\n";
    const ASM: &str = "glabel f\n/* 0 0 */ jal g\n/* 4 4 */ nop\n/* 8 8 */ addu $v1, $v0, $zero\n/* C C */ slti $v0, $v1, 0x7\n/* 10 10 */ beqz $v0, .L1\n/* 14 14 */  slti $v0, $v1, 0x4\n/* 18 18 */ bnez $v0, .L1\n/* 1C 1C */ nop\n";

    #[test]
    fn split_range_test_becomes_a_case_range_switch() {
        let v = all(SRC, ASM);
        assert_eq!(v.len(), 1, "{v:?}");
        assert!(
            v[0].contains(
                "    v = g();\n    switch (v) {\n    case 4:\n    case 5:\n    case 6:\n        a();\n        break;\n    default:\n        b();\n        break;\n    }\n}"
            ),
            "{}",
            v[0]
        );
    }

    #[test]
    fn other_spellings_and_no_else() {
        let src = SRC.replace("(v < 7) && (v >= 4)", "v > 3 && v <= 6").replace(" else {\n        b();\n    }", "");
        let v = all(&src, ASM);
        assert_eq!(v.len(), 1, "{v:?}");
        assert!(v[0].contains("switch (v) {\n    case 4:\n    case 5:\n    case 6:\n        a();\n        break;\n    }\n}"), "{}", v[0]);
    }

    #[test]
    fn nothing_without_the_two_compares() {
        // GCC's folded range check
        let folded = "glabel f\n/* 0 0 */ addiu $v0, $v0, -0x4\n/* 4 4 */ sltiu $v0, $v0, 0x3\n/* 8 8 */ beqz $v0, .L1\n";
        assert!(all(SRC, folded).is_empty());
        // other bounds, or compares that leave to different labels
        assert!(all(&SRC.replace("v < 7", "v < 8"), ASM).is_empty());
        assert!(all(SRC, &ASM.replace("bnez $v0, .L1", "bnez $v0, .L2")).is_empty());
    }

    #[test]
    fn breaks_and_else_ifs_are_left_alone() {
        let brk = SRC.replace("        a();\n", "        a();\n        break;\n");
        assert!(all(&brk, ASM).is_empty());
        let elif = SRC.replace("    if ((v < 7)", "    if (v == 0) {\n        b();\n    } else if ((v < 7)");
        assert!(all(&elif, ASM).is_empty());
    }
}
