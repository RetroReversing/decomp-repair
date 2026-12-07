//! An empty label after an if/else that ends an enclosing `if` block: `} else { ... }\n  label: ;\n}`.
//!
//! m2c leaves such a label (`dummy_label_N: ;`) where the original control flow had a join, and a cleanup that drops it
//! loses the match. In an IDO 7.1 -O2 N64 state-machine function (a byte state per slot, two `if (state == K)` blocks
//! that each end in an `if (flag) { a } else { b }`), the label after the second block's inner if/else is what gives the
//! final read-back its own register (`lh $a0` rather than `lh $v1`) and keeps the `b` arm's store in the branch's delay
//! slot: 265 -> 20 with the label, then 0 with the block's two stores in source order. Hypothesis, not read from the
//! compiler's source: the label is a basic-block boundary that IDO's optimiser keeps, so the join after the if/else is
//! not merged into the arms and the value read after it gets a fresh live range.
//!
//! The label is inserted only where an `if`/`else` chain is the last statement of a block that itself belongs to an
//! `if` or `else`, the shape that matched; one variant per site, at most eight.

use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "nested_if_tail_label",
    families: &["nested_if_tail_label"],
    needs: &["source", "name"],
    order: 1507,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "nested_if_tail_label";

/// For every `}` the index of its matching `{`, skipping comments, strings and character literals.
fn braces(c: &[char]) -> Vec<Option<usize>> {
    let mut out = vec![None; c.len()];
    let mut stack = vec![];
    let mut i = 0;
    while i < c.len() {
        match c[i] {
            '/' if c.get(i + 1) == Some(&'/') => {
                while i < c.len() && c[i] != '\n' {
                    i += 1;
                }
                continue;
            }
            '/' if c.get(i + 1) == Some(&'*') => {
                i += 2;
                while i + 1 < c.len() && !(c[i] == '*' && c[i + 1] == '/') {
                    i += 1;
                }
                i += 2;
                continue;
            }
            '"' | '\'' => {
                let q = c[i];
                i += 1;
                while i < c.len() && c[i] != q {
                    if c[i] == '\\' {
                        i += 1;
                    }
                    i += 1;
                }
            }
            '{' => stack.push(i),
            '}' => out[i] = stack.pop(),
            _ => {}
        }
        i += 1;
    }
    out
}

/// The text of the line holding `at`, up to `at`, trimmed.
fn line_before(c: &[char], at: usize) -> String {
    let start = c[..at].iter().rposition(|&x| x == '\n').map_or(0, |p| p + 1);
    c[start..at].iter().collect::<String>().trim().to_string()
}

/// Whether the block opened at `open` is the body of an `if (...)` or an `else`.
fn if_block(c: &[char], open: usize) -> bool {
    let mut head = line_before(c, open);
    if head.is_empty() {
        // The brace on a line of its own: the header is the previous non-empty line.
        let mut end = c[..open].iter().rposition(|&x| x == '\n').unwrap_or(0);
        while end > 0 {
            let l = line_before(c, end);
            if !l.is_empty() {
                head = l;
                break;
            }
            end = c[..end].iter().rposition(|&x| x == '\n').unwrap_or(0);
        }
    }
    let head = head.trim_start_matches('}').trim_start();
    head.starts_with("if ") || head.starts_with("if(") || head == "else" || head.starts_with("else if")
}

/// The start of the if/else chain whose last block opens at `open`: walks back over `} else` links.
fn chain_start(c: &[char], open: usize, close: &[Option<usize>]) -> usize {
    let mut open = open;
    loop {
        let start = c[..open].iter().rposition(|&x| x == '\n').map_or(0, |p| p + 1);
        let mut head: String = c[start..open].iter().collect();
        let mut base = start;
        if head.trim().is_empty() {
            // A brace on its own line: its header is the line before.
            let end = start.saturating_sub(1);
            base = c[..end].iter().rposition(|&x| x == '\n').map_or(0, |p| p + 1);
            head = c[base..end].iter().collect();
        }
        let t = head.trim_start();
        if !t.starts_with("else") && !t.starts_with("} else") {
            return base;
        }
        // The `}` closing the previous arm: on this line, or the last one before it.
        let k = if t.starts_with('}') {
            base + head.find('}').unwrap()
        } else {
            match c[..base].iter().rposition(|&x| !x.is_whitespace()) {
                Some(k) if c[k] == '}' => k,
                _ => return base,
            }
        };
        match close[k] {
            Some(o) => open = o,
            None => return base,
        }
    }
}

fn fresh(source: &str) -> String {
    let mut n = 0;
    loop {
        let label = if n == 0 { "repair_tail_label".to_string() } else { format!("repair_tail_label_{n}") };
        if !source.contains(&label) {
            return label;
        }
        n += 1;
    }
}

pub fn variants(source: &[char], _name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let c = source;
    let close = braces(c);
    let src: String = c.iter().collect();
    let label = fresh(&src);
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    for i in 0..c.len() {
        let Some(open) = close[i] else { continue };
        // The next significant character closes the enclosing block.
        let Some(j) = (i + 1..c.len()).find(|&k| !c[k].is_whitespace()) else { continue };
        let Some(outer) = close[j] else { continue };
        if !if_block(c, open) || !if_block(c, outer) {
            continue;
        }
        // The chain must hold an `else`, and an existing label there already does the job.
        // The last arm itself is the `else` (its header, on the brace's line or the line before, names it).
        let start = chain_start(c, open, &close);
        let header_start = c[..open].iter().rposition(|&x| x == '\n').map_or(0, |p| p + 1);
        let header_line = header_start.saturating_sub(1);
        let prev_start = c[..header_line].iter().rposition(|&x| x == '\n').map_or(0, |p| p + 1);
        let own = line_before(c, open);
        let header = if own.is_empty() { c[prev_start..header_line].iter().collect::<String>() } else { own };
        if !header.contains("else") || line_before(c, j).ends_with(": ;") {
            continue;
        }
        let line_start = c[..start].iter().rposition(|&x| x == '\n').map_or(0, |p| p + 1);
        let indent: String = c[line_start..].iter().take_while(|x| **x == ' ' || **x == '\t').collect();
        let mut text: String = c[..=i].iter().collect();
        text.push_str(&format!("\n{indent}{label}: ;"));
        text.extend(&c[i + 1..]);
        out.push((cs(FAMILY), cs(&text)));
        if out.len() >= 8 {
            break;
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "nested_if_tail_label.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const STATE: &str = "u8 f(s32 i)\n{\n  if (s == 2) {\n    D_8[i] = 3;\n    D_4[i] -= 1;\n    if (D_4[i] == -1) {\n      if (D_C[i] != 0) {\n        D_4[i] = D_0[i] - 1;\n      } else {\n        D_4[i] = 0;\n      }\n    }\n  }\n  return D_4[i];\n}\n";

    fn texts(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn labels_the_join_after_the_inner_if_else() {
        let want = "      } else {\n        D_4[i] = 0;\n      }\n      repair_tail_label: ;\n    }\n  }\n  return";
        let got = texts(STATE);
        assert_eq!(got.len(), 1, "{got:?}");
        assert!(got[0].contains(want), "{}", got[0]);
    }

    #[test]
    fn needs_an_else_and_an_if_block_around_it() {
        // No else in the chain.
        assert!(texts("void f(void)\n{\n  if (a) {\n    if (b) {\n      x = 1;\n    }\n  }\n}\n").is_empty());
        // The enclosing block is a loop, not an if.
        assert!(texts("void f(void)\n{\n  while (a) {\n    if (b) {\n      x = 1;\n    } else {\n      x = 2;\n    }\n  }\n}\n").is_empty());
    }

    #[test]
    fn brace_on_its_own_line() {
        let src = "void f(void)\n{\n  if (a)\n  {\n    if (b)\n    {\n      x = 1;\n    }\n    else\n    {\n      x = 2;\n    }\n  }\n}\n";
        let got = texts(src);
        assert_eq!(got.len(), 1, "{got:?}");
        assert!(got[0].contains("    }\n    repair_tail_label: ;\n  }"), "{}", got[0]);
    }

    #[test]
    fn an_existing_label_is_left_alone() {
        let src = "void f(void)\n{\n  if (a) {\n    if (b) {\n      x = 1;\n    } else {\n      x = 2;\n    }\n    done: ;\n  }\n}\n";
        assert!(texts(src).is_empty());
    }
}
