//! goto_arm_choice_argument: m2c's two-arm choice of one value through a pair of gotos, read once at the join, written
//! as a conditional expression where it is read.
//!
//! ```text
//!     if (k == 0x31) {
//!         goto block_56;
//!     }
//!     v = p->a;                             f(k != 0x31 ? p->a : p->b, q + 0x24, 0);
//!     goto block_57;                ->
//! block_56:
//!     v = p->b;
//! block_57:
//!     f(v, q + 0x24, 0);
//! ```
//!
//! GCC expands a call argument written `c ? a : b` as a branch around two loads straight into the argument register,
//! the other arguments set up before the branch (one fills its delay slot). m2c sees two arms and a join, and the
//! variable it invents is one user pseudo shared by both arms, which global allocation puts in `$v0` with a copy to
//! `$a0` at the join: two extra instructions and the other argument moved below the branch. An 1100-instruction N64
//! game-object state handler (SN GCC 2.8.1, `-G0 -mips3 -O2`) chose a record field this way; written as the
//! conditional expression the arms loaded `$a0` directly (`lh $a0, 0x16($v0)` / `lh $a0, 0x1a($v0)`) and the shared
//! argument filled the branch's slot, as in the target. Which arm the compiler falls into follows the condition's
//! polarity, so both spellings are offered (`c ? b : a`, and the negated test `!c ? a : b`), then the value kept in its
//! variable as `v = c ? b : a;`. goto_pointer_choice_ternary covers the shape with one arm skipped by a single goto;
//! this is the shape with both arms written out.
//!
//! Only when both labels have exactly one jump, the variable is not part of the test or either value, and the value
//! the arms leave is read only at the join: the variable appears nowhere else, or the next mention after the read is
//! a plain reassignment reached in straight-line code (no label, jump, return or brace in between). Proposals; the byte
//! judge decides.

use super::integer_repair_support::view;
use super::{cs, RustRepairMeta};

const FAMILY: &str = "goto_arm_choice_argument";
const LIMIT: usize = 24;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 179,
    lanes: &["beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

fn is_ident(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') && !s.starts_with(|c: char| c.is_ascii_digit())
}

fn words(s: &str, w: &str) -> Vec<usize> {
    let b = s.as_bytes();
    let wordc = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
    s.match_indices(w)
        .map(|(k, _)| k)
        .filter(|&k| (k == 0 || !wordc(b[k - 1])) && (k + w.len() >= b.len() || !wordc(b[k + w.len()])))
        .collect()
}

/// A call in `e`: an identifier directly followed by `(` that is not `sizeof` or m2c's field macro.
fn has_call(e: &str) -> bool {
    let b = e.as_bytes();
    for (k, _) in e.match_indices('(') {
        let mut j = k;
        while j > 0 && b[j - 1] == b' ' {
            j -= 1;
        }
        let mut s = j;
        while s > 0 && (b[s - 1].is_ascii_alphanumeric() || b[s - 1] == b'_') {
            s -= 1;
        }
        if s < j && !matches!(&e[s..j], "sizeof") && !e[s..j].starts_with("M2C_FIELD") {
            return true;
        }
    }
    false
}

/// An assignment operator (not `==`, `!=`, `<=`, `>=`) or a top-level comma: text that cannot sit in a `?:` unparenthesised.
fn has_assignment_or_comma(e: &str) -> bool {
    let b = e.as_bytes();
    let mut depth = 0i32;
    for (i, &c) in b.iter().enumerate() {
        match c {
            b'(' | b'[' => depth += 1,
            b')' | b']' => depth -= 1,
            b',' if depth == 0 => return true,
            b'=' => {
                let prev = if i > 0 { b[i - 1] } else { b' ' };
                let next = b.get(i + 1).copied().unwrap_or(b' ');
                if next != b'=' && !matches!(prev, b'=' | b'!' | b'<' | b'>') {
                    return true;
                }
            }
            _ => {}
        }
    }
    e.contains("++") || e.contains("--")
}

/// `v = E;`: (v, E), E free of calls and side effects.
fn assignment(line: &str) -> Option<(&str, &str)> {
    let t = line.trim().strip_suffix(';')?;
    let (v, e) = t.split_once(" = ")?;
    let (v, e) = (v.trim(), e.trim());
    (is_ident(v) && !e.is_empty() && !has_assignment_or_comma(e) && !has_call(e)).then_some((v, e))
}

fn goto_label(s: &str) -> Option<String> {
    s.trim().strip_prefix("goto ").and_then(|g| g.strip_suffix(';')).map(|g| g.trim().to_string()).filter(|g| is_ident(g))
}

fn label_line(s: &str) -> Option<&str> {
    let t = s.trim().strip_suffix(':')?;
    is_ident(t).then_some(t)
}

/// `if (C) goto L;` on one line, or `if (C) {` / `goto L;` / `}`: (C, L, lines used).
fn guard_goto(clean: &[&str], at: usize) -> Option<(String, String, usize)> {
    let t = clean.get(at)?.trim();
    let rest = t.strip_prefix("if (")?;
    let mut depth = 1;
    let mut close = None;
    for (i, c) in rest.char_indices() {
        match c {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    close = Some(i);
                    break;
                }
            }
            _ => {}
        }
    }
    let close = close?;
    let cond = rest[..close].trim().to_string();
    let after = rest[close + 1..].trim();
    if let Some(l) = goto_label(after) {
        return Some((cond, l, 1));
    }
    if after == "{" && clean.get(at + 2).map(|l| l.trim()) == Some("}") {
        let l = goto_label(clean.get(at + 1)?)?;
        return Some((cond, l, 3));
    }
    None
}

/// The test with its sense flipped: one top-level comparison flipped in place, otherwise `!(C)`.
fn negate(cond: &str) -> String {
    const FLIPS: [(&str, &str); 6] = [(" == ", " != "), (" != ", " == "), (" <= ", " > "), (" >= ", " < "), (" < ", " >= "), (" > ", " <= ")];
    let b = cond.as_bytes();
    let mut depth = 0i32;
    let mut found: Vec<(usize, &str, &str)> = Vec::new();
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'(' | b'[' => depth += 1,
            b')' | b']' => depth -= 1,
            _ if depth == 0 => {
                for (op, flip) in FLIPS {
                    if cond[i..].starts_with(op) {
                        found.push((i, op, flip));
                        break;
                    }
                }
            }
            _ => {}
        }
        i += 1;
    }
    let logical = {
        let mut depth = 0i32;
        let mut hit = false;
        for (i, &c) in b.iter().enumerate() {
            match c {
                b'(' | b'[' => depth += 1,
                b')' | b']' => depth -= 1,
                b'&' | b'|' | b'?' if depth == 0 && (c == b'?' || b.get(i + 1) == Some(&c)) => hit = true,
                _ => {}
            }
        }
        hit
    };
    if found.len() == 1 && !logical {
        let (at, op, flip) = found[0];
        return format!("{}{}{}", &cond[..at], flip, &cond[at + op.len()..]);
    }
    format!("!({cond})")
}

/// True when the value left in `v` at line `r` is read nowhere after it: `v` appears nowhere else in the body, or the
/// next line naming it after `r` reassigns it from an expression without it, reached in straight-line code.
fn dead_after(clean: &[&str], v: &str, r: usize, skip: &[usize]) -> bool {
    let mentions: Vec<usize> = (0..clean.len()).filter(|k| !skip.contains(k) && !words(clean[*k], v).is_empty()).collect();
    let others: Vec<usize> = mentions.into_iter().filter(|&k| !is_declaration(clean[k], v)).collect();
    if others.is_empty() {
        return true;
    }
    for k in r + 1..clean.len() {
        let t = clean[k].trim();
        if !words(t, v).is_empty() {
            return match assignment(t) {
                Some((w, e)) => w == v && words(e, v).is_empty(),
                None => false,
            };
        }
        if t.is_empty() {
            continue;
        }
        if label_line(t).is_some()
            || t.contains('{')
            || t.contains('}')
            || t.starts_with("goto ")
            || t.starts_with("return")
            || t.starts_with("case ")
            || t.starts_with("default")
            || t.starts_with("break")
            || t.starts_with("continue")
        {
            return false;
        }
    }
    false
}

/// `T v;` / `T *v;` declaring `v` alone.
fn is_declaration(line: &str, v: &str) -> bool {
    let t = line.trim();
    if !t.ends_with(';') || t.split_whitespace().count() < 2 {
        return false;
    }
    let t = t.trim_end_matches(';');
    let last = t.rsplit(|c: char| c.is_whitespace() || c == '*').next().unwrap_or("");
    last == v && !t.contains('=') && !t.contains('(')
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let body: String = part.body().iter().collect();
    let original: String = source[part.opening + 1..part.end - 1].iter().collect();
    let lines: Vec<&str> = original.split('\n').collect();
    let clean: Vec<&str> = body.split('\n').collect();
    if lines.len() != clean.len() {
        return vec![];
    }
    let mut bodies: Vec<String> = Vec::new();
    for i in 0..clean.len() {
        let Some((cond, first, used)) = guard_goto(&clean, i) else { continue };
        if has_assignment_or_comma(&cond) || has_call(&cond) {
            continue;
        }
        let k = i + used;
        let Some((v, a)) = clean.get(k).and_then(|l| assignment(l)) else { continue };
        let Some(join) = clean.get(k + 1).and_then(|l| goto_label(l)) else { continue };
        if clean.get(k + 2).and_then(|l| label_line(l)) != Some(first.as_str()) {
            continue;
        }
        let Some((v2, b)) = clean.get(k + 3).and_then(|l| assignment(l)) else { continue };
        if v2 != v || clean.get(k + 4).and_then(|l| label_line(l)) != Some(join.as_str()) || join == first {
            continue;
        }
        let r = k + 5;
        let Some(read) = clean.get(r) else { continue };
        let at = words(read, v);
        if at.len() != 1 || assignment(read).map(|(w, _)| w == v).unwrap_or(false) || read.contains('{') || read.contains('}') {
            continue;
        }
        if label_line(read).is_some() || read.trim().starts_with("goto ") || read.trim().starts_with("case ") {
            continue;
        }
        if body.matches(&format!("goto {first};")).count() != 1 || body.matches(&format!("goto {join};")).count() != 1 {
            continue;
        }
        if !words(&cond, v).is_empty() || !words(a, v).is_empty() || !words(b, v).is_empty() {
            continue;
        }
        let skip: Vec<usize> = vec![k, k + 3, r];
        if !dead_after(&clean, v, r, &skip) {
            continue;
        }
        let indent: String = lines[k].chars().take_while(|c| c.is_whitespace()).collect();
        let raw_at = words(lines[r], v);
        if raw_at.len() != 1 {
            continue;
        }
        let with = |choice: &str| {
            let mut line = lines[r].to_string();
            line.replace_range(raw_at[0]..raw_at[0] + v.len(), choice);
            line
        };
        let render = |middle: Vec<String>| -> String {
            let mut out: Vec<String> = lines[..i].iter().map(|s| s.to_string()).collect();
            out.extend(middle);
            out.extend(lines[r + 1..].iter().map(|s| s.to_string()));
            out.join("\n")
        };
        let flipped = negate(&cond);
        bodies.push(render(vec![with(&format!("({flipped} ? {a} : {b})"))]));
        bodies.push(render(vec![with(&format!("({cond} ? {b} : {a})"))]));
        bodies.push(render(vec![format!("{indent}{v} = {flipped} ? {a} : {b};"), lines[r].to_string()]));
    }
    bodies
        .into_iter()
        .take(LIMIT)
        .map(|b| {
            let mut child: Vec<char> = source[..part.opening + 1].to_vec();
            child.extend(b.chars());
            child.extend(source[part.end - 1..].iter());
            (cs(FAMILY), child)
        })
        .collect()
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "goto_arm_choice_argument.variants" if args.len() == 2 => {
            let children = variants(&text(args[0]), &text(args[1]));
            Some(list(&children, |(family, child)| tuple(&[s(family), s(child)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "void f(s16 *k, s16 *p, char *q) {\n    s32 v;\n    if (k[10] == 0x31) {\n        goto block_56;\n    }\n    v = p[0xB];\n    goto block_57;\nblock_56:\n    v = p[0xD];\nblock_57:\n    g(v, q + 0x24, 0);\n    v = 2;\n    h(q, v);\n}\n";

    fn texts(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).iter().map(|(_, c)| c.iter().collect()).collect()
    }

    #[test]
    fn writes_the_choice_in_the_argument_both_ways() {
        let t = texts(SOURCE);
        assert_eq!(t.len(), 3, "{}", t.join("\n--\n"));
        assert!(t[0].contains("    s32 v;\n    g((k[10] != 0x31 ? p[0xB] : p[0xD]), q + 0x24, 0);\n    v = 2;\n"), "{}", t[0]);
        assert!(t[1].contains("    g((k[10] == 0x31 ? p[0xD] : p[0xB]), q + 0x24, 0);\n"), "{}", t[1]);
        assert!(t[2].contains("    v = k[10] != 0x31 ? p[0xB] : p[0xD];\n    g(v, q + 0x24, 0);\n"), "{}", t[2]);
        assert!(!t[0].contains("goto") && !t[0].contains("block_5"), "{}", t[0]);
    }

    #[test]
    fn one_line_guard() {
        let src = SOURCE.replace("    if (k[10] == 0x31) {\n        goto block_56;\n    }\n", "    if (k[10] == 0x31) goto block_56;\n");
        assert_eq!(texts(&src).len(), 3);
    }

    #[test]
    fn negates_a_compound_test_whole() {
        assert_eq!(negate("a == 1 && b"), "!(a == 1 && b)");
        assert_eq!(negate("(u32) x >= 5U"), "(u32) x < 5U");
        assert_eq!(negate("x"), "!(x)");
    }

    #[test]
    fn declines_a_value_read_after_the_join() {
        let src = SOURCE.replace("    v = 2;\n    h(q, v);\n", "    h(q, v);\n");
        assert!(texts(&src).is_empty());
    }

    #[test]
    fn declines_a_reassignment_behind_a_label() {
        let src = SOURCE.replace("    v = 2;\n", "L:\n    v = 2;\n");
        assert!(texts(&src).is_empty());
    }

    #[test]
    fn declines_a_label_jumped_to_twice() {
        let src = SOURCE.replace("    h(q, v);\n", "    h(q, v);\n    if (v) goto block_57;\n");
        assert!(texts(&src).is_empty());
    }

    #[test]
    fn variable_used_nowhere_else() {
        let src = SOURCE.replace("    v = 2;\n    h(q, v);\n", "    h(q, 2);\n");
        assert_eq!(texts(&src).len(), 3);
    }
}
