//! Rust-only repair: m2c's join of two arms that each add a signed half of a shifted value, written back as the arms.
//!
//! GCC 2.7.2 cross-jumps the common tail of
//!
//! ```c
//! if (flags & 0x100) { yaw += (delta >> 4) / 2; } else { yaw += (delta >> 3) / 2; }
//! ```
//!
//! (the sign-bias `srl 31`, the `addu`, the `sra 1` and the store), so the arms keep only their shifts and m2c drafts
//!
//! ```c
//! var_v0 = delta >> 4;
//! if (!(flags & 0x100)) { var_v0 = delta >> 3; }
//! yaw = (s32)((u32)yaw + (u32)((s32)(var_v0 + ((u32)delta >> 31)) >> 1));
//! ```
//!
//! with the sign bit read from `delta`, not from the shifted value, so the halving families that need one operand
//! (`sign_bias_shift_divide`) never see a division. The joined draft gives the shared value its own register for the
//! whole tail; written as the two arms the shifts and the halving fall where the target has them (a steering update in
//! a 1,000-instruction N64 actor function, SN GCC 2.7.2: 1102 -> 877 with the bias add written as its own statement).
//! Children: the arms in the draft's test order, and the same arms under the negated test (the order the developer
//! more likely wrote, and the one that matched).
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, Edit};
use super::{cs, escape, RustRepairMeta};

type Text = Vec<char>;

const FAMILY: &str = "cross_jumped_halving_arms";
const LIMIT: usize = 6;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "cross_jumped_halving_arms",
    families: &["cross_jumped_halving_arms"],
    needs: &["source", "name"],
    order: 158,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

/// An operand m2c writes for the shifted value: a name, a member chain or a field macro without nested parentheses.
const OPERAND: &str = r"[A-Za-z_][\w.]*(?:->[\w.]+)*";
const SHIFT: &str = r"(?:0[xX][0-9A-Fa-f]+|\d+)";

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn squeeze(t: &[char]) -> String {
    t.iter().filter(|c| !c.is_whitespace()).collect()
}

/// `!(x)` whose parentheses enclose the whole test, as `x`; anything else negated as `!(test)`.
fn negate(test: &str) -> String {
    let t = test.trim();
    if let Some(inner) = t.strip_prefix('!') {
        let inner = inner.trim_start();
        if inner.starts_with('(') && inner.ends_with(')') {
            let body = &inner[1..inner.len() - 1];
            let mut depth = 0i64;
            if body.chars().all(|c| {
                match c {
                    '(' => depth += 1,
                    ')' => depth -= 1,
                    _ => {}
                }
                depth >= 0
            }) && depth == 0
            {
                return body.trim().to_string();
            }
        }
    }
    format!("!({t})")
}

/// Whether `word` appears as a whole identifier in `t`.
fn mentions(t: &[char], word: &[char]) -> bool {
    let w = st(&escape(word));
    re(&format!(r"(?<![\w.>]){w}(?!\w)")).search(t, 0).is_some()
}

/// The update `lhs op rhs` adds exactly `half` to `lhs` (`+=`, or `=` with `lhs +` in m2c's unsigned casts).
fn adds_half(lhs: &[char], op: &[char], rhs: &[char], half: &str) -> bool {
    let (l, r) = (squeeze(lhs), squeeze(rhs));
    if st(op) == "+=" {
        return r == half || r == format!("({half})");
    }
    [
        format!("{l}+{half}"),
        format!("({l}+{half})"),
        format!("(s32)((u32){l}+{half})"),
        format!("(s32)({l}+{half})"),
    ]
    .contains(&r)
}

fn sites(source: &[char], name: &[char]) -> Vec<(Edit, Edit)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let pattern = re_m(&format!(
        r"^([ \t]*)({IDENT})\s*=\s*(?:\(s32\)\s*)?({OPERAND})\s*>>\s*({SHIFT})\s*;[ \t]*\n[ \t]*if\s*\((.+)\)\s*\{{\s*\2\s*=\s*(?:\(s32\)\s*)?\3\s*>>\s*({SHIFT})\s*;\s*\}}(?!\s*else\b)[ \t]*\n[ \t]*([^;={{}}\n]+?)\s*(\+=|=)\s*([^;{{}}]+);"
    ));
    let mut out = vec![];
    for hit in finditer(&pattern, clean, part.opening, part.end) {
        let (start, end) = (hit[0].unwrap(), hit[1].unwrap());
        let lead = group(clean, &hit, 1);
        let (var, operand) = (group(clean, &hit, 2), group(clean, &hit, 3));
        let (first, test, second) = (group(clean, &hit, 4), group(clean, &hit, 5), group(clean, &hit, 6));
        let (lhs, op, rhs) = (group(clean, &hit, 7), group(clean, &hit, 8), group(clean, &hit, 9));
        // The halving of the joined value, with the sign bit of the unshifted operand (the shift keeps the sign).
        let half = format!("(s32)({}+((u32){}>>31))>>1", squeeze(var), squeeze(operand));
        let wrapped = [format!("(u32)({half})"), format!("({half})"), half.clone()];
        let rhs_s = squeeze(rhs);
        let Some(h) = wrapped.iter().find(|h| rhs_s.contains(h.as_str())) else { continue };
        if !adds_half(lhs, op, rhs, h) {
            continue;
        }
        // The joined value must die in the update: its declaration may stay, nothing else may read it.
        if mentions(lhs, var) || mentions(test, var) || mentions(&clean[end..part.end], var) {
            continue;
        }
        let (lead, lhs, operand) = (st(lead), st(lhs).trim().to_string(), st(operand));
        let (first, second, test) = (st(first), st(second), st(test).trim().to_string());
        let arms = |t: &str, a: &str, b: &str| -> Text {
            cs(&format!(
                "{lead}if ({t}) {{\n{lead}    {lhs} += ({operand} >> {a}) / 2;\n{lead}}} else {{\n{lead}    {lhs} += ({operand} >> {b}) / 2;\n{lead}}}"
            ))
        };
        out.push(((start, end, arms(&test, &second, &first)), (start, end, arms(&negate(&test), &first, &second))));
    }
    out
}

/// `variants(source, name)`: each joined halving as its two arms, in the draft's test order and negated.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let mut out: Vec<(Text, Text)> = vec![];
    for (kept, flipped) in sites(source, name).into_iter().take(LIMIT) {
        for (family, e) in [(FAMILY.to_string(), flipped), (format!("{FAMILY}_draft_order"), kept)] {
            let next = edit(source, &[e]);
            if next != source && !out.iter().any(|(_, t)| *t == next) {
                out.push((cs(&family), next));
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "cross_jumped_halving_arms.variants" => {
            Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DRAFT: &str = "void f(s32 *obj, s32 delta) {
    s32 var_v0;

    var_v0 = delta >> 4;
    if (!(obj[1] & 0x100)) {
        var_v0 = delta >> 3;
    }
    obj[5] = (s32)((u32)obj[5] + (u32)((s32)(var_v0 + ((u32)delta >> 31)) >> 1));
    obj[2] = 0;
}
";

    fn texts(src: &str) -> Vec<(String, String)> {
        variants(&cs(src), &cs("f")).into_iter().map(|(f, t)| (st(&f), st(&t))).collect()
    }

    #[test]
    fn joined_halving_becomes_two_arms() {
        let out = texts(DRAFT);
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].0, FAMILY);
        assert!(out[0].1.contains(
            "    if (obj[1] & 0x100) {\n        obj[5] += (delta >> 4) / 2;\n    } else {\n        obj[5] += (delta >> 3) / 2;\n    }\n    obj[2] = 0;"
        ));
        assert!(out[1].1.contains("if (!(obj[1] & 0x100)) {\n        obj[5] += (delta >> 3) / 2;\n    } else {\n        obj[5] += (delta >> 4) / 2;"));
    }

    #[test]
    fn compound_update_and_member_operand() {
        let src = "void f(Actor *a) {\n    int t;\n    t = a->angle >> 2;\n    if (a->mode) {\n        t = a->angle >> 5;\n    }\n    a->yaw += (s32)(t + ((u32)a->angle >> 31)) >> 1;\n}\n";
        let out = texts(src);
        assert_eq!(out.len(), 2);
        assert!(out[0].1.contains("if (!(a->mode)) {\n        a->yaw += (a->angle >> 2) / 2;\n    } else {\n        a->yaw += (a->angle >> 5) / 2;\n    }"));
    }

    #[test]
    fn value_read_later_or_other_sign_is_left() {
        // The joined value is read after the update: the arms would lose it.
        let later = DRAFT.replace("obj[2] = 0;", "obj[2] = var_v0;");
        assert!(texts(&later).is_empty());
        // The sign bit of another value is not this halving.
        let other = DRAFT.replace("((u32)delta >> 31)", "((u32)obj[3] >> 31)");
        assert!(texts(&other).is_empty());
        // An else arm is not the cross-jumped shape.
        let with_else = DRAFT.replace("var_v0 = delta >> 3;\n    }", "var_v0 = delta >> 3;\n    } else {\n        obj[4] = 1;\n    }");
        assert!(texts(&with_else).is_empty());
    }
}
