//! Rust-only repair: m2c's three-label goto ladder between an `if`'s arms, written as one `if` with the joined
//! condition and the `else` arm's block first.
//!
//! ```text
//!     if (A) {                                      if (!(A) || ((!(B) || (C)) && (D))) {
//!         if (B) {                                      S3
//!             if (C) { goto L1; }                   } else {
//!             goto L2;                                  S2
//!         }                                 ->      }
//!     L1:
//!         if (D) { goto L3; }
//!     L2:
//!         S2
//!     } else {
//!     L3:
//!         S3
//!     }
//! ```
//!
//! GCC lays blocks out in source order, so m2c's form puts S2 first while the target fell through into S3 and branched
//! to S2 (`beq ... ; beql $v1, $v0, <S2>; sb $zero` with the particle code after it). A 2011-instruction N64 player
//! update (SN GCC 2.8.1) went 4070 -> 3425 with the child, two regions matched. The labels must be used only by the
//! ladder's gotos. Proposals; the byte judge decides.
use super::csource::find;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "goto_ladder_joined_if",
    families: &["goto_ladder_joined_if"],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "goto_ladder_joined_if";

fn cond(line: &str) -> Option<String> {
    let t = line.trim();
    let inner = t.strip_prefix("if (")?.strip_suffix(") {")?;
    Some(inner.to_string())
}

fn goto_of(line: &str) -> Option<String> {
    let t = line.trim();
    Some(t.strip_prefix("goto ")?.strip_suffix(';')?.trim().to_string())
}

fn label_of(line: &str) -> Option<String> {
    let t = line.trim();
    let l = t.strip_suffix(':')?;
    (!l.is_empty() && l.chars().all(|c| c == '_' || c.is_ascii_alphanumeric()) && l != "default").then(|| l.to_string())
}

fn count_word(text: &str, word: &str) -> usize {
    let c: Vec<char> = text.chars().collect();
    let w: Vec<char> = word.chars().collect();
    let id = |x: char| x == '_' || x.is_ascii_alphanumeric();
    (0..c.len())
        .filter(|&i| c[i..].starts_with(&w) && (i == 0 || !id(c[i - 1])) && c.get(i + w.len()).map_or(true, |&x| !id(x)))
        .count()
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

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Vec<char>)> {
    let Some((start, end)) = find(source, name) else { return vec![] };
    let text: String = source.iter().collect();
    let byte = |i: usize| source[..i].iter().map(|c| c.len_utf8()).sum::<usize>();
    let (bs, be) = (byte(start), byte(end));
    let body = &text[bs..be];
    let lines: Vec<&str> = body.split_inclusive('\n').collect();
    let mut found = Vec::new();
    for i in 0..lines.len() {
        let Some(a) = cond(lines[i]) else { continue };
        let Some(b) = lines.get(i + 1).and_then(|l| cond(l)) else { continue };
        let Some(c) = lines.get(i + 2).and_then(|l| cond(l)) else { continue };
        let Some(l1) = lines.get(i + 3).and_then(|l| goto_of(l)) else { continue };
        if lines.get(i + 4).map(|l| l.trim()) != Some("}") {
            continue;
        }
        let Some(l2) = lines.get(i + 5).and_then(|l| goto_of(l)) else { continue };
        if lines.get(i + 6).map(|l| l.trim()) != Some("}") || lines.get(i + 7).and_then(|l| label_of(l)) != Some(l1.clone()) {
            continue;
        }
        let Some(d) = lines.get(i + 8).and_then(|l| cond(l)) else { continue };
        let Some(l3) = lines.get(i + 9).and_then(|l| goto_of(l)) else { continue };
        if lines.get(i + 10).map(|l| l.trim()) != Some("}") || lines.get(i + 11).and_then(|l| label_of(l)) != Some(l2.clone()) {
            continue;
        }
        let Some(close_a) = close(&lines, i) else { continue };
        if lines[close_a].trim() != "} else {" || lines.get(close_a + 1).and_then(|l| label_of(l)) != Some(l3.clone()) {
            continue;
        }
        let Some(close_else) = close(&lines, close_a) else { continue };
        if lines[close_else].trim() != "}" {
            continue;
        }
        if [&l1, &l2, &l3].iter().any(|l| count_word(body, l) != 2) || l1 == l2 || l2 == l3 || l1 == l3 {
            continue;
        }
        let indent: String = lines[i].chars().take_while(|c| *c == ' ' || *c == '\t').collect();
        let s2 = lines[i + 12..close_a].concat();
        let s3 = lines[close_a + 2..close_else].concat();
        let mut out = String::with_capacity(text.len());
        out.push_str(&text[..bs]);
        out.push_str(&lines[..i].concat());
        out.push_str(&format!("{indent}if (!({a}) || ((!({b}) || ({c})) && ({d}))) {{\n"));
        out.push_str(&s3);
        out.push_str(&format!("{indent}}} else {{\n"));
        out.push_str(&s2);
        out.push_str(&lines[close_else..].concat());
        out.push_str(&text[be..]);
        found.push((FAMILY.to_string(), cs(&out)));
    }
    found
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    if name != "goto_ladder_joined_if.variants" || a.len() < 2 {
        return None;
    }
    let v = variants(&text(a[0]), &text(a[1]));
    Some(list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "void func(s32 a, s32 b, s32 c, s32 d) {\n    if (a != 1) {\n        if (b != 1) {\n            if (c == 1) {\n                goto block_1;\n            }\n            goto block_2;\n        }\nblock_1:\n        if (d != 0) {\n            goto block_3;\n        }\nblock_2:\n        g = 0;\n    } else {\nblock_3:\n        h = 1;\n        k = 2;\n    }\n    done();\n}\n";

    #[test]
    fn joins_the_ladder_with_the_else_arm_first() {
        let v = variants(&cs(SRC), &cs("func"));
        assert_eq!(v.len(), 1);
        let out: String = v[0].1.iter().collect();
        assert_eq!(out, "void func(s32 a, s32 b, s32 c, s32 d) {\n    if (!(a != 1) || ((!(b != 1) || (c == 1)) && (d != 0))) {\n        h = 1;\n        k = 2;\n    } else {\n        g = 0;\n    }\n    done();\n}\n");
    }

    #[test]
    fn not_when_a_label_has_another_goto() {
        let src = SRC.replace("    done();\n", "    goto block_2;\n");
        assert!(variants(&cs(&src), &cs("func")).is_empty());
    }
}
