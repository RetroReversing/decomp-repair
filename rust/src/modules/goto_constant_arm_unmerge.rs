//! Rust-only repair: m2c's two guarded arms that load a constant each and share one compare on it, written as one
//! `||` condition per arm with its own constant.
//!
//! ```text
//!     if (C) {                                      if (C) {
//!         if (G1) {                                     if (!(G1) || (T[K1])) {
//!             v = K1;                                       S
//!             goto L;                                   }
//!         }                                         } else {
//!         goto M;                              ->       if (!(G2) || (T[K2])) {
//!     }                                                     S
//!     if (G2) {                                         }
//!         v = K2;                                   }
//!     L:
//!         if (T[v]) {
//!             goto M;
//!         }
//!     } else {
//!     M:
//!         S
//!     }
//! ```
//!
//! Each arm of the source compared against its own constant. The constant is then a reload into whatever register the
//! compare's add leaves free, and cross-jumping (after allocation) joins the two identical tails, which is the code
//! m2c reads back as a variable and a goto. Written with the variable, the constant is a pseudo of its own and takes
//! the first free register. In a 66-instruction Thumb range test (old_agbcc) the target loaded both constants into
//! `r6` where the draft's variable sat in `r0`. The unmerged arms alone scored worse (15 -> 700): the match also needs
//! the parameter that the function offsets updated in place (`t = p + K` as `p += K`), so the second kind of child is
//! this rewrite with `param_in_place_update` applied: 15 -> 0. Proposals; the byte judge decides.
use super::csource::find;
use super::{cs, param_in_place_update, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "goto_constant_arm_unmerge",
    families: &["goto_constant_arm_unmerge"],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "goto_constant_arm_unmerge";

fn cond(line: &str) -> Option<&str> {
    line.trim().strip_prefix("if (")?.strip_suffix(") {")
}

fn goto_of(line: &str) -> Option<&str> {
    Some(line.trim().strip_prefix("goto ")?.strip_suffix(';')?.trim())
}

fn label_of(line: &str) -> Option<&str> {
    let l = line.trim().strip_suffix(':')?;
    (!l.is_empty() && l.chars().all(is_word) && l != "default").then_some(l)
}

fn is_word(c: char) -> bool {
    c == '_' || c.is_ascii_alphanumeric()
}

/// Byte offsets of `word` standing alone in `text`.
fn word_at(text: &str, word: &str) -> Vec<usize> {
    text.match_indices(word)
        .map(|(i, _)| i)
        .filter(|&i| {
            !text[..i].chars().next_back().is_some_and(|c| is_word(c) || c == '.' || c == '>')
                && !text[i + word.len()..].chars().next().is_some_and(is_word)
        })
        .collect()
}

/// `v = K;` with an integer literal `K`: `(v, K)`.
fn constant_set(line: &str) -> Option<(&str, &str)> {
    let (v, k) = line.trim().strip_suffix(';')?.split_once(" = ")?;
    if v.is_empty() || !v.chars().all(is_word) || v.starts_with(|c: char| c.is_ascii_digit()) {
        return None;
    }
    let digits = k.strip_prefix('-').unwrap_or(k);
    (digits.starts_with(|c: char| c.is_ascii_digit()) && digits.chars().all(is_word)).then_some((v, k))
}

/// Index of the line closing the block opened on `open` (a line ending in `{`), by brace depth.
fn close(lines: &[&str], open: usize) -> Option<usize> {
    let mut depth = 0i32;
    for (i, line) in lines.iter().enumerate().skip(open) {
        let line = if i == open { line.trim_start().strip_prefix('}').unwrap_or(line) } else { line };
        for c in line.chars() {
            if c == '{' {
                depth += 1;
            } else if c == '}' {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
        }
    }
    None
}

fn substitute(text: &str, word: &str, value: &str) -> String {
    let value = if value.starts_with('-') { format!("({value})") } else { value.to_string() };
    let at = word_at(text, word);
    let mut out = String::new();
    let mut done = 0;
    for i in at {
        out.push_str(&text[done..i]);
        out.push_str(&value);
        done = i + word.len();
    }
    out.push_str(&text[done..]);
    out
}

/// The function body with the ladder starting at line `i` unmerged.
fn unmerge(body: &str, lines: &[&str], i: usize) -> Option<String> {
    let at = |n: usize| lines.get(i + n).map(|l| l.trim());
    let outer = cond(lines[i])?;
    let g1 = cond(lines.get(i + 1)?)?;
    let (v, k1) = constant_set(lines.get(i + 2)?)?;
    let l = goto_of(lines.get(i + 3)?)?;
    if at(4)? != "}" {
        return None;
    }
    let m = goto_of(lines.get(i + 5)?)?;
    if at(6)? != "}" {
        return None;
    }
    let g2 = cond(lines.get(i + 7)?)?;
    let (v2, k2) = constant_set(lines.get(i + 8)?)?;
    if v2 != v || label_of(lines.get(i + 9)?)? != l {
        return None;
    }
    let test = cond(lines.get(i + 10)?)?;
    if goto_of(lines.get(i + 11)?)? != m || at(12)? != "}" || at(13)? != "} else {" || label_of(lines.get(i + 14)?)? != m {
        return None;
    }
    let end = close(lines, i + 13)?;
    if lines[end].trim() != "}" || close(lines, i + 7)? != i + 13 {
        return None;
    }
    // The shared block is written twice: nothing in it may be a jump target.
    if lines[i + 15..end].iter().any(|s| label_of(s).is_some() || s.trim().starts_with("case ") || s.trim().starts_with("default:")) {
        return None;
    }
    // The variable lives only in the two constants and the shared compare, the labels only in this ladder.
    let declaration = lines[..i].iter().position(|s| {
        let words: Vec<&str> = s.split_whitespace().collect();
        words.len() == 2 && words[1].strip_suffix(';') == Some(v)
    })?;
    if word_at(test, v).len() != 1 || word_at(body, v).len() != 4 || word_at(body, l).len() != 2 || word_at(body, m).len() != 3 || l == m {
        return None;
    }
    let indent: String = lines[i].chars().take_while(|c| *c == ' ' || *c == '\t').collect();
    let inner: String = lines[i + 15..end]
        .iter()
        .map(|s| if s.trim().is_empty() { s.to_string() } else { format!("    {s}") })
        .collect();
    let arm = |guard: &str, k: &str| format!("{indent}    if (!({guard}) || ({})) {{\n{inner}{indent}    }}\n", substitute(test, v, k));
    let mut out = lines[..declaration].concat();
    out.push_str(&lines[declaration + 1..i].concat());
    out.push_str(&format!("{indent}if ({outer}) {{\n"));
    out.push_str(&arm(g1, k1));
    out.push_str(&format!("{indent}}} else {{\n"));
    out.push_str(&arm(g2, k2));
    out.push_str(&format!("{indent}}}\n"));
    out.push_str(&lines[end + 1..].concat());
    Some(out)
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some((start, end)) = find(source, name) else { return vec![] };
    let head: String = source[..start].iter().collect();
    let body: String = source[start..end].iter().collect();
    let tail: String = source[end..].iter().collect();
    let lines: Vec<&str> = body.split_inclusive('\n').collect();
    let mut out: Vec<(Vec<char>, Vec<char>)> = Vec::new();
    for i in 0..lines.len() {
        let Some(new) = unmerge(&body, &lines, i) else { continue };
        let child = cs(&format!("{head}{new}{tail}"));
        let updated = param_in_place_update::variants(&child, name);
        out.push((cs(FAMILY), child));
        out.extend(updated.into_iter().map(|(_, text)| (cs(FAMILY), text)));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    if name != "goto_constant_arm_unmerge.variants" || a.len() < 2 {
        return None;
    }
    Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)])))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "s32 func(s32 a, s32 b, s32 mode) {\n    s32 low;\n    s32 offset;\n    s32 result;\n    s32 shifted;\n\n    result = -1;\n    low = a + 7;\n    shifted = b + 0x50;\n    if (mode == 7) {\n        if (low <= a) {\n            offset = 0xFFFFC000;\n            goto block_6;\n        }\n        goto block_7;\n    }\n    if (low <= a) {\n        offset = -16;\nblock_6:\n        if (low < (s32) (a + offset)) {\n            goto block_7;\n        }\n    } else {\nblock_7:\n        result = 0;\n    }\n    return result + shifted;\n}\n";

    const UNMERGED: &str = "s32 func(s32 a, s32 b, s32 mode) {\n    s32 low;\n    s32 result;\n    s32 shifted;\n\n    result = -1;\n    low = a + 7;\n    shifted = b + 0x50;\n    if (mode == 7) {\n        if (!(low <= a) || (low < (s32) (a + 0xFFFFC000))) {\n            result = 0;\n        }\n    } else {\n        if (!(low <= a) || (low < (s32) (a + (-16)))) {\n            result = 0;\n        }\n    }\n    return result + shifted;\n}\n";

    fn texts(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("func")).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    #[test]
    fn unmerges_the_arms_and_updates_the_parameter_in_the_same_child() {
        let out = texts(SRC);
        assert_eq!(out[0], UNMERGED);
        assert_eq!(out[1], UNMERGED.replace("    s32 shifted;\n", "").replace("shifted = b + 0x50;", "b += 0x50;").replace("result + shifted", "result + b"));
    }

    #[test]
    fn not_when_the_variable_or_a_label_is_used_elsewhere() {
        assert!(texts(&SRC.replace("return result + shifted;", "return result + offset;")).is_empty());
        assert!(texts(&SRC.replace("    result = -1;\n", "    if (b) { goto block_7; }\n")).is_empty());
    }

    #[test]
    fn not_when_an_arm_loads_something_that_is_not_a_literal() {
        assert!(texts(&SRC.replace("offset = -16;", "offset = next();")).is_empty());
    }
}
