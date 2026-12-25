//! Rust-only repair: every m2c temporary written out at its uses, as one child.
//!
//! m2c holds each value a register kept across calls in a local of its own (`temp_a2 = p->m1C0; temp_a3 = 0x3E8 *
//! temp_a2; f(.., temp_a3, .., temp_a3);`). The compiler shares such values by itself, so the source wrote them out,
//! and every declared word grows the frame. Inlining one temporary at a time (`single_use_inline` and the like) does
//! not help: each is used two or three times, and the frame only comes right when all are gone. A JSON rule cannot say
//! it: each temporary's reads run from its assignment to its next one, inside the block that holds it.
//! Case: an IDO 5.3 results screen from m2c's draft (26 temporaries; with its call arguments fixed, 3370 -> 0).
//!
//! A temporary is inlined only when every read of it follows an assignment in the same block (or a nested one), and the
//! assigned expression has no call, no `++`/`--` and no assignment. Scaffold blocks `{ s32 __add_a = A; s32 __add_b =
//! B; t = __add_b + __add_a; }` are first read as `t = A + B;`.
use super::aero_text::match_close;
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "m2c_temporaries_inline_all",
    families: &["m2c_temporaries_inline_all"],
    needs: &["source", "name"],
    order: 98,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "m2c_temporaries_inline_all";
/// Fewer temporaries than this and the one-at-a-time families already reach it.
const FEWEST: usize = 3;

type Text = Vec<char>;

fn unsplit_sums(source: &[char]) -> Text {
    let split = re(r"\{\s*s32 __add_a = ([^;{}]+);\s*s32 __add_b = ([^;{}]+);\s*([A-Za-z_]\w*) = __add_b \+ __add_a;\s*\}");
    let edits: Vec<(usize, usize, Text)> = finditer(&split, source, 0, source.len())
        .into_iter()
        .filter_map(|m| {
            let part = |g| group(source, &m, g).iter().collect::<String>();
            Some((m[0]?, m[1]?, cs(&format!("{} = {} + {};", part(3), part(1), part(2)))))
        })
        .collect();
    edit(source, &edits)
}

/// The end of the block holding `at`: the first unmatched `}` after it.
fn block_end(clean: &[char], at: usize, limit: usize) -> usize {
    let mut depth = 0usize;
    for i in at..limit {
        match clean[i] {
            '{' => depth += 1,
            '}' if depth == 0 => return i,
            '}' => depth -= 1,
            _ => {}
        }
    }
    limit
}

fn pure(expr: &str) -> bool {
    let chars = cs(expr);
    !expr.contains("++")
        && !expr.contains("--")
        && re(r"(?<![=!<>])=(?!=)").search(&chars, 0).is_none()
        && re(r"(?<![\w*)])(?!sizeof\b)[A-Za-z_]\w*\s*\(").search(&chars, 0).is_none()
}

/// The expression as one operand: parenthesised unless it is a name, a number or a member chain.
fn operand(expr: &str) -> String {
    let chars = cs(expr);
    if re(r"\A(?:[A-Za-z_]\w*|0x[0-9A-Fa-f]+|\d+)(?:(?:->|\.)\w+)*\Z").search(&chars, 0).is_some() {
        return expr.to_string();
    }
    if chars.first() == Some(&'(') && match_close(&chars, 0) == Some(chars.len() - 1) {
        return expr.to_string();
    }
    format!("({expr})")
}

/// `source` with `temp` written out, or None when some read of it isn't covered by an assignment.
fn inline_one(source: &[char], name: &[char], temp: &str) -> Option<Text> {
    let part = view(source, name)?;
    let clean = &part.clean;
    let body = part.opening + 1;
    let assign = re(&format!(r"(?<![\w.>]){temp}\s*=(?!=)\s*([^;{{}}]+?)\s*;"));
    let found = finditer(&assign, clean, body, part.end);
    let declaration = re(&format!(r"\n[ \t]*(?:s32|u32|s16|u16|s8|u8|f32|int)\s+{temp}\s*;"));
    let declared = finditer(&declaration, clean, body, part.end).first().cloned()?;
    let uses = finditer(&re(&format!(r"(?<![\w.>]){temp}\b")), clean, body, part.end);
    let mut edits: Vec<(usize, usize, Text)> = vec![(declared[0]?, declared[1]?, vec![])];
    let mut covered = 1; // the declaration's own mention
    for (i, m) in found.iter().enumerate() {
        let (a, b) = (m[0]?, m[1]?);
        // a statement of its own, not a declaration or a condition
        let before = clean[body..a].iter().rev().find(|c| !c.is_whitespace());
        if !matches!(before, None | Some(';') | Some('{') | Some('}') | Some(':')) {
            return None;
        }
        let expr: String = source[m[2]?..m[3]?].iter().collect();
        if !pure(&expr) || uses.iter().any(|u| u[0].map_or(false, |u| u > m[2].unwrap() && u < b)) {
            return None;
        }
        let end = block_end(clean, b, part.end);
        let next = found.get(i + 1).and_then(|n| n[0]).filter(|&n| n < end).unwrap_or(end);
        covered += 1;
        for u in &uses {
            let (ua, ub) = (u[0]?, u[1]?);
            if ua >= b && ua < next {
                edits.push((ua, ub, cs(&operand(&expr))));
                covered += 1;
            }
        }
        edits.push((a, b, vec![]));
    }
    // (a temporary never read or written is only its declaration)
    if covered != uses.len() || found.is_empty() && uses.len() > 1 {
        return None;
    }
    edits.sort_by_key(|e| e.0);
    Some(edit(source, &edits))
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let mut child = unsplit_sums(source);
    let Some(part) = view(&child, name) else { return vec![] };
    let declared = re(r"\n[ \t]*(?:s32|u32|s16|u16|s8|u8|f32|int)\s+(temp_\w+)\s*;");
    let temps: Vec<String> = finditer(&declared, &part.clean, part.opening, part.end)
        .iter()
        .map(|m| group(&part.clean, m, 1).iter().collect())
        .collect();
    let mut done = 0;
    // an expression may read another temporary: repeat until none goes
    let mut left = temps;
    loop {
        let before = done;
        left.retain(|temp| match inline_one(&child, name, temp) {
            Some(next) => {
                child = next;
                done += 1;
                false
            }
            None => true,
        });
        if done == before {
            break;
        }
    }
    if done < FEWEST {
        return vec![];
    }
    vec![(cs(FAMILY), child)]
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "m2c_temporaries_inline_all.variants" => {
            let v = variants(&super::fmt::text(a[0]), &super::fmt::text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).iter().map(|v| v.1.iter().collect()).collect()
    }

    #[test]
    fn every_temporary_is_written_out_at_its_uses() {
        let src = "void f(T *p) {\n    s32 temp_a2;\n    s32 temp_a3;\n    s32 temp_v0;\n    switch (p->m0) {\n    case 0:\n        temp_a2 = p->m4;\n        temp_a3 = 0x3E8 * temp_a2;\n        g(temp_a3, temp_a3);\n        break;\n    case 1:\n        temp_a2 = p->m8;\n        g(temp_a2);\n        break;\n    }\n    { s32 __add_a = p->m4; s32 __add_b = p->m8; temp_v0 = __add_b + __add_a; }\n    g(temp_v0);\n}\n";
        let v = all(src);
        assert_eq!(v.len(), 1);
        assert!(v[0].contains("g((0x3E8 * p->m4), (0x3E8 * p->m4));"), "{v:?}");
        assert!(v[0].contains("g(p->m8);") && v[0].contains("g((p->m4 + p->m8));"), "{v:?}");
        assert!(!v[0].contains("temp_"), "{v:?}");
    }

    #[test]
    fn a_read_outside_the_assigning_block_keeps_the_temporary() {
        let src = "void f(T *p) {\n    s32 temp_a2;\n    s32 temp_a3;\n    s32 temp_v0;\n    if (p->m0) {\n        temp_a2 = p->m4;\n    }\n    temp_a3 = h(p);\n    temp_v0 = p->m8;\n    g(temp_a2, temp_a3, temp_v0);\n}\n";
        assert!(all(src).is_empty());
    }
}
