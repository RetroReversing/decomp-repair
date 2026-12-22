//! Rust-only repair: a pointer m2c derived from another one at a fixed offset and stepped beside it, folded back into
//! offsets from the first pointer, where every use is an `M2C_FIELD` access.
//!
//! ```text
//! a1 = t4 + 0xA;                              (gone)
//! a0 = t5 + 0xF;                              (gone)
//! for (;;) {                                  for (;;) {
//!     M2C_FIELD(a0, s16 *, -0xD) = x;   ->        M2C_FIELD(t5, s16 *, 0x2) = x;
//!     M2C_FIELD(a0, u8 *, -3) =                   M2C_FIELD(t5, u8 *, 0xc) =
//!         M2C_FIELD(a1, u8 *, 1);                     M2C_FIELD(t4, u8 *, 0xb);
//!     a0 += 0x10;                             (gone)
//!     t5 += 0x10;                                 t5 += 0x10;
//!     a1 += 0x10;                             (gone)
//!     t4 += 0x10;                                 t4 += 0x10;
//! }                                           }
//! ```
//!
//! GCC 2.8's loop optimizer picks one register per group of addresses that step together (a combined giv) and writes
//! the others as offsets from it, so the target shows `a0 = t5 + 0xF` with `sh -0xD($a0)` and m2c reads that register
//! back as a pointer of its own. Written that way the C gives the optimizer a second induction variable it keeps (in a
//! `goto` loop nothing is combined at all), and once the loop is a real one the optimizer re-derives a base of its own
//! choosing (`t5 + 0xE` and every field one off: 19 operand rows of 150 in a 3,000-instruction N64 particle routine,
//! SN GCC 2.8.1 `-mfp32`). The fields written from the one walking pointer let it choose the target's base again:
//! that routine went 22277 -> 20972 with this fold and the stores of each arm written in field order, and its other
//! particle loop the same way (with its loops made real loops, 20935 -> 20334).
//!
//! A pointer is folded only when every mention of it is its own `p = q + K;`, `p += S;` (with as many `q += S;` of the
//! same step) or the first argument of an `M2C_FIELD`; its declaration stays. Each pointer is offered alone, and all of
//! them together.
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, group, re, re_m};
use super::{cs, escape, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "m2c_field_offset_pointer_fold",
    families: &["m2c_field_offset_pointer_fold"],
    needs: &["source", "name"],
    order: 61,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "m2c_field_offset_pointer_fold";
const IDENT: &str = r"[A-Za-z_]\w*";
const NUMBER: &str = r"(?:0[xX][0-9a-fA-F]+|\d+)";
const MAX_POINTERS: usize = 12;

type Text = Vec<char>;
type Edit = (usize, usize, Text);

fn s(t: &[char]) -> String {
    t.iter().collect()
}

fn number(t: &str) -> Option<i64> {
    let t: String = t.chars().filter(|c| !c.is_whitespace()).collect();
    let (neg, body) = match t.strip_prefix('-') {
        Some(rest) => (true, rest.to_string()),
        None => (false, t),
    };
    let v = if let Some(h) = body.strip_prefix("0x").or_else(|| body.strip_prefix("0X")) {
        i64::from_str_radix(h, 16).ok()?
    } else {
        body.parse::<i64>().ok()?
    };
    Some(if neg { -v } else { v })
}

fn hex(v: i64) -> String {
    if v < 0 { format!("-0x{:X}", -v) } else { format!("0x{v:X}") }
}

/// What to cut for the statement at `[a, b)`, which starts its line: the whole line when nothing else is on it, else
/// the statement alone (a fence pass joins `p = q + 4; if (...) {`, and the fold missed it).
fn cut(clean: &[char], a: usize, b: usize) -> Option<(usize, usize)> {
    let start = clean[..a].iter().rposition(|c| *c == '\n').map_or(0, |p| p + 1);
    if !clean[start..a].iter().all(|c| *c == ' ' || *c == '\t') {
        return None;
    }
    let mut end = b;
    while end < clean.len() && (clean[end] == ' ' || clean[end] == '\t') {
        end += 1;
    }
    if end < clean.len() && clean[end] == '\n' {
        return Some((start, end + 1));
    }
    (end < clean.len()).then_some((a, end))
}

/// The edits that fold pointer `p` into `q`, or `None` when some mention of `p` is not one this fold reads.
fn fold(clean: &[char], lo: usize, hi: usize, p: &str) -> Option<Vec<Edit>> {
    let ep = s(&escape(&cs(p)));
    let init = re_m(&format!(r"^[ \t]*{ep}[ \t]*=[ \t]*({IDENT})[ \t]*\+[ \t]*({NUMBER})[ \t]*;"));
    let step = re_m(&format!(r"^[ \t]*{ep}[ \t]*\+=[ \t]*({NUMBER})[ \t]*;"));
    let field = re(&format!(r"\bM2C_FIELD\([ \t]*{ep}[ \t]*,[ \t]*([^,()]+?)[ \t]*,[ \t]*(-?[ \t]*{NUMBER})[ \t]*\)"));
    let decl = re_m(&format!(r"^[ \t]*(?:const[ \t]+)?(?:unsigned[ \t]+)?{IDENT}[ \t]*\*+[ \t]*{ep}[ \t]*;"));
    let mention = re(&format!(r"(?<![\w.>])\b{ep}\b"));
    let mut edits: Vec<Edit> = vec![];
    let mut covered: Vec<(usize, usize)> = vec![];
    let (mut base, mut offset, mut stride): (Option<String>, i64, Option<i64>) = (None, 0, None);
    let mut steps = 0usize;
    for m in finditer(&init, clean, lo, hi) {
        let q = s(group(clean, &m, 1));
        let k = number(&s(group(clean, &m, 2)))?;
        if q == p || base.as_ref().is_some_and(|b| *b != q) || (base.is_some() && k != offset) {
            return None;
        }
        base = Some(q);
        offset = k;
        let (a, b) = (m[0].unwrap(), m[1].unwrap());
        let line = cut(clean, a + clean[a..b].iter().take_while(|c| **c == ' ' || **c == '\t').count(), b)?;
        covered.push((a, b));
        edits.push((line.0, line.1, vec![]));
    }
    let q = base?;
    for m in finditer(&step, clean, lo, hi) {
        let k = number(&s(group(clean, &m, 1)))?;
        if stride.is_some_and(|st| st != k) {
            return None;
        }
        stride = Some(k);
        let (a, b) = (m[0].unwrap(), m[1].unwrap());
        let line = cut(clean, a + clean[a..b].iter().take_while(|c| **c == ' ' || **c == '\t').count(), b)?;
        covered.push((a, b));
        edits.push((line.0, line.1, vec![]));
        steps += 1;
    }
    if let Some(st) = stride {
        let eq = s(&escape(&cs(&q)));
        let qstep = re_m(&format!(r"^[ \t]*{eq}[ \t]*\+=[ \t]*({NUMBER})[ \t]*;"));
        let qsteps = finditer(&qstep, clean, lo, hi);
        if qsteps.len() != steps || qsteps.iter().any(|m| number(&s(group(clean, m, 1))) != Some(st)) {
            return None;
        }
    }
    // q is only stepped (the lockstep lines above) after p is first set from it: never set another way, nor its address taken
    let eq = s(&escape(&cs(&q)));
    let qmention = re(&format!(r"(?<![\w.>])\b{eq}\b"));
    let qstep_line = re_m(&format!(r"^[ \t]*{eq}[ \t]*\+=[ \t]*{NUMBER}[ \t]*;"));
    let first_init = covered.iter().map(|c| c.0).min()?;
    for m in finditer(&qmention, clean, first_init, hi) {
        let (a, b) = (m[0].unwrap(), m[1].unwrap());
        let before: String = clean[..a].iter().rev().skip_while(|c| **c == ' ' || **c == '\t').take(2).collect();
        if before.starts_with('&') || before == "++" || before == "--" {
            return None;
        }
        let mut k = b;
        while k < hi && (clean[k] == ' ' || clean[k] == '\t') {
            k += 1;
        }
        let next: String = clean[k..(k + 2).min(hi)].iter().collect();
        let line = clean[..a].iter().rposition(|c| *c == '\n').map_or(0, |x| x + 1);
        let leads = clean[line..a].iter().all(|c| *c == ' ' || *c == '\t');
        let compound = ["-=", "*=", "/=", "|=", "&=", "^="].contains(&next.as_str());
        let assigns = next == "++" || next == "--" || (leads && ((next.starts_with('=') && next != "==") || compound));
        if assigns {
            return None;
        }
        if next == "+=" {
            if !leads || qstep_line.match_at(clean, line).is_none() {
                return None;
            }
        }
    }
    let mut fields = 0usize;
    for m in finditer(&field, clean, lo, hi) {
        let ty = s(group(clean, &m, 1));
        let off = number(&s(group(clean, &m, 2)))?;
        let (a, b) = (m[0].unwrap(), m[1].unwrap());
        covered.push((a, b));
        edits.push((a, b, cs(&format!("M2C_FIELD({q}, {ty}, {})", hex(off + offset)))));
        fields += 1;
    }
    if fields == 0 {
        return None;
    }
    for m in finditer(&decl, clean, lo, hi) {
        covered.push((m[0].unwrap(), m[1].unwrap()));
    }
    for m in finditer(&mention, clean, lo, hi) {
        let a = m[0].unwrap();
        if !covered.iter().any(|(x, y)| *x <= a && a < *y) {
            return None;
        }
    }
    Some(edits)
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let (lo, hi) = (part.opening + 1, part.end);
    let init = re_m(&format!(r"^[ \t]*({IDENT})[ \t]*=[ \t]*{IDENT}[ \t]*\+[ \t]*{NUMBER}[ \t]*;"));
    let mut names: Vec<String> = vec![];
    for m in finditer(&init, clean, lo, hi) {
        let p = s(group(clean, &m, 1));
        if !names.contains(&p) {
            names.push(p);
        }
    }
    let mut out: Vec<(Text, Text)> = vec![];
    let mut all: Vec<Edit> = vec![];
    let mut folded = 0usize;
    for p in names.iter().take(MAX_POINTERS) {
        if let Some(edits) = fold(clean, lo, hi, p) {
            let text = edit(source, &edits);
            if text != source {
                out.push((cs(FAMILY), text));
                all.extend(edits);
                folded += 1;
            }
        }
    }
    if folded > 1 {
        let text = edit(source, &all);
        if text != source && !out.iter().any(|(_, t)| *t == text) {
            out.push((cs(FAMILY), text));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "m2c_field_offset_pointer_fold.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "void f(char *t5, char *t4, s32 n) {\n    void *a0;\n    void *a1;\n    s32 i;\n    i = 0;\n    a1 = t4 + 0xA;\n    a0 = t5 + 0xF;\n    for (;;) {\n        if (i < n) {\n            *(s16 *)t5 = 1;\n            M2C_FIELD(a0, s16 *, -0xD) = 2;\n            M2C_FIELD(a0, u8 *, -3) = M2C_FIELD(a1, u8 *, 1);\n            M2C_FIELD(a0, u8 *, 0) = 7;\n            a0 += 0x10;\n            t5 += 0x10;\n            a1 += 0x10;\n            t4 += 0x10;\n            i += 1;\n            continue;\n        }\n        break;\n    }\n}\n";

    #[test]
    fn folds_each_pointer_and_both() {
        let res = variants(&cs(SRC), &cs("f"));
        assert_eq!(res.len(), 3, "{res:?}");
        let both = s(&res[2].1);
        assert!(both.contains("M2C_FIELD(t5, s16 *, 0x2) = 2;"), "{both}");
        assert!(both.contains("M2C_FIELD(t5, u8 *, 0xC) = M2C_FIELD(t4, u8 *, 0xB);"), "{both}");
        assert!(both.contains("M2C_FIELD(t5, u8 *, 0xF) = 7;"), "{both}");
        assert!(!both.contains("a0 +="), "{both}");
        assert!(!both.contains("a1 = t4"), "{both}");
        assert!(both.contains("t5 += 0x10;") && both.contains("t4 += 0x10;"), "{both}");
    }

    #[test]
    fn leaves_a_pointer_read_another_way() {
        let src = SRC.replace("            i += 1;\n", "            g(a0);\n            i += 1;\n");
        let res = variants(&cs(&src), &cs("f"));
        assert_eq!(res.len(), 1, "{res:?}");
        assert!(s(&res[0].1).contains("M2C_FIELD(a0, u8 *, -3) = M2C_FIELD(t4, u8 *, 0xB);"));
    }

    #[test]
    fn folds_an_init_that_shares_its_line() {
        let src = SRC.replace("a0 = t5 + 0xF;\n    for", "a0 = t5 + 0xF; for");
        let res = variants(&cs(&src), &cs("f"));
        assert_eq!(res.len(), 3, "{res:?}");
        let both = s(&res[2].1);
        assert!(both.contains("    for (;;) {") && !both.contains("a0 = t5"), "{both}");
    }

    #[test]
    fn needs_the_base_to_step_alike() {
        let src = SRC.replace("            t5 += 0x10;\n", "            t5 += 0x8;\n");
        let res = variants(&cs(&src), &cs("f"));
        assert_eq!(res.len(), 1, "{res:?}");
    }

    #[test]
    fn leaves_a_reassigned_base() {
        let src = SRC.replace("            t4 += 0x10;\n", "            t4 += 0x10;\n            t4 = g(t4);\n");
        let res = variants(&cs(&src), &cs("f"));
        assert_eq!(res.len(), 1, "{res:?}");
    }
}
