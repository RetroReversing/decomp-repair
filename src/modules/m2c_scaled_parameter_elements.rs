//! Rust-only repair: a parameter m2c typed as bytes or as a word (`u8 *arg0`, `s32 arg1`) that the function only ever
//! reads and writes as the elements of one array, `M2C_FIELD((arg0 + i * 4), f32 *, 4)`, `*(arg0 + t)` with
//! `t = i * 4;` above, `M2C_FIELD(arg0, f32 *, 0x2F0)`: declared as the pointer to that element, with plain subscripts.
//!
//! ```text
//! void f(u8 *arg0, s32 arg1) {                      void f(f32 *arg0, f32 *arg1) {
//!     ...                                               ...
//!     temp_t7 = i * 4;                          ->
//!     M2C_FIELD((arg0 + temp_t7), f32 *, 4) =           arg0[i + 1] =
//!         *(s32 *)(arg1 + temp_t7) - *(arg0 + temp_t7);     arg1[i] - arg0[i];
//!     M2C_FIELD(arg1, f32 *, 0x2F0) = 0.0f;             arg1[188] = 0.0f;
//! ```
//!
//! m2c has no type for a parameter the caller's code is not there to give, so it keeps the address arithmetic the
//! instructions do, and where the pointer's own type decides the read (`*(arg0 + t)`, `*(s32 *)(arg1 + t)`) it reads a
//! byte or an integer where the target loads a float. Case: an IDO 5.3 -O1 spline solver (136 instructions) with three
//! `f32 *` parameters, 13446 -> 2278 after `m2c_stack_buffer_arrays` had typed its two frame arrays.
//!
//! Faithfulness: every mention of the parameter must be such an access, all typed accesses must name one element
//! type, at least one must be indexed (a pointer to a record read at constant offsets is left alone), every offset is
//! a multiple of the element's size, and the function has no earlier prototype that would disagree. The untyped and
//! cast reads (`*(p + t)`, `*(s32 *)(p + t)`) become reads of the element: that changes what the C says there, to what
//! the typed accesses beside it say. The library only proposes; the judge decides.
//!
//! Why not a rule: the rewrite has to prove something about every mention of a name (a rule's site sees one match),
//! pair each access with the `t = i * 4;` above it while the index is unchanged, and divide the offsets by the
//! element's size, which no template computes for a size it has to read from another access.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, slice};
use super::{cs, escape, RustRepairMeta};
use std::collections::BTreeSet;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "m2c_scaled_parameter_elements",
    families: &["m2c_scaled_parameter_elements"],
    needs: &["source", "name"],
    order: 96,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "m2c_scaled_parameter_elements";

type Text = Vec<char>;

fn text(x: &[char]) -> String {
    x.iter().collect()
}

fn width(ty: &str) -> Option<i64> {
    match ty {
        "s16" | "u16" => Some(2),
        "s32" | "u32" | "f32" => Some(4),
        "f64" => Some(8),
        _ => None,
    }
}

fn number(t: &str) -> Option<i64> {
    let t = t.trim();
    if let Some(rest) = t.strip_prefix('-') {
        return number(rest).map(|n| -n);
    }
    match t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        Some(h) => i64::from_str_radix(h, 16).ok(),
        None => t.parse().ok(),
    }
}

struct Access {
    span: (usize, usize),
    /// The element type the access names; `None` for `*(p + t)` and a cast of another type.
    ty: Option<String>,
    /// The cast's own type, whose size must be the element's.
    cast: Option<String>,
    offset: i64,
    /// The scaled part: `i * 4`, `(i * 4)` or a name set to that above.
    scaled: Option<String>,
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    build(source, name).map(|c| vec![(cs(FAMILY), c)]).unwrap_or_default()
}

fn build(source: &[char], name: &[char]) -> Option<Text> {
    let part = view(source, name)?;
    let (start, end) = (part.opening + 1, part.end);
    let clean = &part.clean;
    // The parameter list, and no earlier declaration of the function to contradict.
    let escaped = text(&escape(name));
    let head = re(&format!(r"\b{escaped}\s*\((?P<list>[^(){{}};]*)\)\s*\{{"));
    let heads = finditer(&head, clean, 0, start);
    let own = heads.last()?;
    if own[1]? != start || finditer(&re(&format!(r"\b{escaped}\s*\(")), clean, 0, own[0]?).len() != 0 {
        return None;
    }
    let (list_start, list_end) = (own[2]?, own[3]?);
    let param = re(&format!(
        r"(?P<ty>(?:u8|s8|char|void|M2C_UNK)\s*\*|s32|u32|int|M2C_UNK)\s*(?P<n>{IDENT})\s*(?=,|$)"
    ));
    let mut edits: Vec<(usize, usize, Text)> = vec![];
    let mut dead: BTreeSet<(usize, usize)> = BTreeSet::new();
    for p in finditer(&param, clean, list_start, list_end) {
        let before = slice(clean, list_start, p[0]?);
        if !text(before).trim_end().is_empty() && !text(before).trim_end().ends_with(',') {
            continue;
        }
        let n = text(group(clean, &p, 2));
        let Some((found, lines)) = accesses(clean, start, end, &n) else { continue };
        edits.push((p[2]?, p[4]?, cs(&format!("{} *", found.0))));
        edits.extend(found.1);
        dead.extend(lines);
    }
    if edits.is_empty() {
        return None;
    }
    // The scaled offsets that nothing else reads go with their accesses.
    let all = |rx: &str| finditer(&re(rx), clean, start, end);
    let mut gone: Vec<(usize, usize, Text)> = vec![];
    for &(s, e) in &dead {
        let line = slice(clean, s, e);
        let m = re(&format!(r"({IDENT}) =")).search(line, 0)?;
        let v = text(group(line, &m, 1));
        let unread = all(&format!(r"\b{v}\b")).iter().all(|u| {
            let at = u[0].unwrap_or(0);
            dead.iter().any(|&(a, b)| a <= at && at < b)
                || edits.iter().any(|&(a, b, _)| a <= at && at < b)
                || re(&format!(r"^{v};")).search(slice(clean, at, end), 0).is_some()
        });
        if unread {
            gone.push((s, e, vec![]));
        }
    }
    edits.extend(gone);
    edits.sort_by_key(|e| (e.0, e.1));
    let mut last = 0;
    for e in &edits {
        if e.0 < last {
            return None;
        }
        last = e.1;
    }
    let out = edit(source, &edits);
    (out != source).then_some(out)
}

type Found = ((String, Vec<(usize, usize, Text)>), Vec<(usize, usize)>);

/// Every mention of parameter `n` as an element of one array: the element's type with the edits that write the
/// subscripts, and the `t = i * w;` lines the accesses read. `None` when one mention is anything else.
fn accesses(clean: &[char], start: usize, end: usize, n: &str) -> Option<Found> {
    let all = |rx: &str| finditer(&re(rx), clean, start, end);
    let part = r"[^()]+|\([^()]*\)";
    let sum = format!(r"\(\s*(?:{n} \+ (?P<e>{part})|(?P<f>{part}) \+ {n})\s*\)");
    let mut found: Vec<Access> = vec![];
    let field = format!(
        r"M2C_FIELD\(\s*(?:{n}|{sum})\s*,\s*(?P<ty>[suf](?:8|16|32|64))\s*\*\s*,\s*(?P<k>-?(?:0x[0-9A-Fa-f]+|\d+))\s*\)"
    );
    for m in all(&field) {
        let get = |k: usize| m[2 * k].map(|_| text(group(clean, &m, k)));
        found.push(Access {
            span: (m[0]?, m[1]?),
            ty: Some(get(3)?),
            cast: None,
            offset: number(&get(4)?)?,
            scaled: get(1).or_else(|| get(2)),
        });
    }
    let inside = |found: &[Access], at: usize| found.iter().any(|a| a.span.0 <= at && at < a.span.1);
    let star = format!(r"\*\s*(?:\(\s*(?P<c>[suf](?:8|16|32|64))\s*\*\s*\)\s*)?{sum}");
    for m in all(&star) {
        let s = m[0]?;
        if inside(&found, s) {
            return None;
        }
        // (a product's `*`, not a dereference)
        let lead = slice(clean, start, s).iter().rev().find(|c| !c.is_whitespace()).copied();
        if lead.is_some_and(|c| c.is_alphanumeric() || matches!(c, '_' | ')' | ']')) {
            return None;
        }
        let get = |k: usize| m[2 * k].map(|_| text(group(clean, &m, k)));
        found.push(Access { span: (s, m[1]?), ty: None, cast: get(1), offset: 0, scaled: get(2).or_else(|| get(3)) });
    }
    let mentions = all(&format!(r"\b{n}\b"));
    if mentions.is_empty() || !mentions.iter().all(|m| inside(&found, m[0].unwrap_or(0))) {
        return None;
    }
    let types: BTreeSet<&String> = found.iter().filter_map(|a| a.ty.as_ref()).collect();
    if types.len() != 1 || !found.iter().any(|a| a.scaled.is_some()) {
        return None;
    }
    let ty = (*types.iter().next()?).clone();
    let w = width(&ty)?;
    let mut lines: Vec<(usize, usize)> = vec![];
    let mut edits: Vec<(usize, usize, Text)> = vec![];
    for a in &found {
        if a.offset % w != 0 || a.cast.as_ref().is_some_and(|c| width(c) != Some(w)) {
            return None;
        }
        let k = a.offset / w;
        let sub = match &a.scaled {
            None => k.to_string(),
            Some(e) => {
                let (index, line) = index_of(clean, start, a.span.0, e, w)?;
                lines.extend(line);
                match k {
                    0 => index,
                    k if k < 0 => format!("{index} - {}", -k),
                    k => format!("{index} + {k}"),
                }
            }
        };
        edits.push((a.span.0, a.span.1, cs(&format!("{n}[{sub}]"))));
    }
    Some(((ty, edits), lines))
}

/// The index `expr` scales by `w`: `i * w`, `(i * w)`, or a name set to that above `at` with the index unchanged
/// since (that line's span is returned too).
fn index_of(clean: &[char], start: usize, at: usize, expr: &str, w: i64) -> Option<(String, Option<(usize, usize)>)> {
    let direct = re(&format!(r"^\s*\(?\s*({IDENT})\s*\*\s*(?:{w}|0x{w:X})\s*\)?\s*$"));
    let chars = cs(expr);
    if let Some(m) = direct.search(&chars, 0) {
        return Some((text(group(&chars, &m, 1)), None));
    }
    re(&format!(r"^{IDENT}$")).search(&chars, 0)?;
    let set = re(&format!(r"(?m)^[ \t]*{expr} = \(?({IDENT}) \* (?:{w}|0x{w:X})\)?;[ \t]*\n"));
    let m = finditer(&set, clean, start, at).pop()?;
    let index = text(group(clean, &m, 1));
    // (neither the index nor the scaled name may have changed between that line and the access)
    for v in [index.as_str(), expr] {
        let moved = re(&format!(r"\b{v}\s*(?:=(?!=)|\+\+|--|(?:[-+*/%&|^]|<<|>>)=)|(?:\+\+|--)\s*{v}\b"));
        if moved.search(slice(clean, m[1]?, at), 0).is_some() {
            return None;
        }
    }
    Some((index, Some((m[0]?, m[1]?))))
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text as arg, tuple};
    let [source, function] = a else {
        return None;
    };
    if name != "m2c_scaled_parameter_elements.variants" {
        return None;
    }
    Some(list(&variants(&arg(source), &arg(function)), |(f, t)| tuple(&[s(f), s(t)])))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str) -> String {
        variants(&cs(src), &cs("f")).first().map(|(_, t)| text(t)).unwrap_or_default()
    }

    #[test]
    fn parameters_read_as_scaled_elements() {
        let src = "void f(u8 *arg0, s32 arg1, s32 n) {\n    s16 i;\n    s32 temp_t7;\n\n    M2C_FIELD(arg1, f32 *, 0x2F0) = 0.0f;\n    i = 0;\n    do {\n        temp_t7 = i * 4;\n        M2C_FIELD((arg0 + temp_t7), f32 *, 4) = (f32) (*(s32 *)(arg1 + temp_t7) - *(arg0 + temp_t7));\n        i += 1;\n    } while (i < n);\n    M2C_FIELD(arg1, f32 *, 8) = M2C_FIELD(((n * 4) + arg0), f32 *, -4) * 2.0f;\n}\n";
        let got = run(src);
        assert!(got.contains("void f(f32 *arg0, f32 *arg1, s32 n) {"), "{got}");
        assert!(got.contains("arg1[188] = 0.0f;"), "{got}");
        assert!(got.contains("arg0[i + 1] = (f32) (arg1[i] - arg0[i]);"), "{got}");
        assert!(got.contains("arg1[2] = arg0[n - 1] * 2.0f;"), "{got}");
        assert!(!got.contains("temp_t7 ="), "{got}");
    }

    #[test]
    fn keeps_the_scaled_name_something_else_reads() {
        let src = "void f(u8 *arg0, s32 n) {\n    s32 t;\n\n    t = n * 2;\n    M2C_FIELD((arg0 + t), s16 *, 2) = 1;\n    g(t);\n}\n";
        let got = run(src);
        assert!(got.contains("void f(s16 *arg0, s32 n) {") && got.contains("arg0[n + 1] = 1;"), "{got}");
        assert!(got.contains("t = n * 2;"), "{got}");
    }

    #[test]
    fn leaves_a_parameter_used_any_other_way() {
        // handed on
        assert_eq!(run("void f(u8 *arg0, s32 n) {\n    M2C_FIELD((arg0 + (n * 4)), f32 *, 4) = 0.0f;\n    g(arg0);\n}\n"), "");
        // a record: constant offsets only
        assert_eq!(run("void f(u8 *arg0) {\n    M2C_FIELD(arg0, f32 *, 4) = M2C_FIELD(arg0, f32 *, 8);\n}\n"), "");
        // two element types
        assert_eq!(
            run("void f(u8 *arg0, s32 n) {\n    M2C_FIELD((arg0 + (n * 4)), f32 *, 4) = (f32) M2C_FIELD(arg0, s32 *, 0);\n}\n"),
            ""
        );
        // an offset between elements
        assert_eq!(run("void f(u8 *arg0, s32 n) {\n    M2C_FIELD((arg0 + (n * 4)), f32 *, 2) = 0.0f;\n}\n"), "");
        // the index stepped between the scaled name and the access
        assert_eq!(
            run("void f(u8 *arg0, s32 n) {\n    s32 t;\n\n    t = n * 4;\n    n += 1;\n    M2C_FIELD((arg0 + t), f32 *, 0) = 0.0f;\n}\n"),
            ""
        );
        // declared above with other types
        assert_eq!(
            run("void f(u8 *, s32);\nvoid f(u8 *arg0, s32 n) {\n    M2C_FIELD((arg0 + (n * 4)), f32 *, 4) = 0.0f;\n}\n"),
            ""
        );
    }
}
