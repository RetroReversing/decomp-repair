//! arm_common_copy_join: the same copies written in both arms of an `if`/`else` (`if (c) { p = (u8 *)&G + 4; f(); q =
//! p; } else { x = 0; p = (u8 *)&G + 4; q = p; }`), written once after the `else`.
//!
//! The case (SN64 GCC 2.8.1, `-O2`, a 1,060-instruction N64 frame update, 3420 -> 910): m2c put a record's address and
//! its copy into both arms of the test before the call that reads them; set in each arm they were two sets of one
//! pseudo, the first one live across the arm's calls in a saved register the target does not spend there. Each moved
//! copy names only a local that is mentioned in neither arm otherwise, and its value is an address (or another moved
//! local), the same wherever it is computed.
use super::csource::find;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "arm_common_copy_join",
    families: &["arm_common_copy_join"],
    needs: &["source", "name"],
    order: 100,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "arm_common_copy_join";
const LIMIT: usize = 6;

fn is_ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn is_ident(t: &str) -> bool {
    !t.is_empty() && !t.chars().next().unwrap().is_ascii_digit() && t.chars().all(is_ident_char)
}

fn mentions(text: &str, word: &str) -> usize {
    let b = text.as_bytes();
    text.match_indices(word)
        .filter(|(s, _)| {
            let e = s + word.len();
            (*s == 0 || !is_ident_char(b[s - 1] as char)) && (e >= b.len() || !is_ident_char(b[e] as char))
        })
        .count()
}

fn indent(l: &str) -> usize {
    l.len() - l.trim_start().len()
}

/// The line closing the block opened on line `n` (same indent, `}` or `} else {`).
fn close(lines: &[&str], n: usize) -> Option<usize> {
    let ind = indent(lines[n]);
    (n + 1..lines.len()).find(|&k| indent(lines[k]) == ind && lines[k].trim().starts_with('}'))
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some((s, e)) = find(source, name) else { return vec![] };
    let src: String = source.iter().collect();
    let pre: String = source[..s].iter().collect();
    let text: String = source[s..e.min(source.len())].iter().collect();
    let post: String = source[e.min(source.len())..].iter().collect();
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    for n in 0..lines.len() {
        let t = lines[n].trim();
        if !(t.starts_with("if (") && t.ends_with(") {")) {
            continue;
        }
        let Some(mid) = close(&lines, n) else { continue };
        if lines[mid].trim() != "} else {" {
            continue;
        }
        let Some(end) = close(&lines, mid) else { continue };
        if lines[end].trim() != "}" {
            continue;
        }
        let inner = indent(lines[n]) + 4;
        let then_arm: Vec<usize> = (n + 1..mid).collect();
        let else_arm: Vec<usize> = (mid + 1..end).collect();
        let then_text: String = then_arm.iter().map(|&k| lines[k]).collect();
        let else_text: String = else_arm.iter().map(|&k| lines[k]).collect();
        let copy = |k: usize| -> Option<(String, String)> {
            if indent(lines[k]) != inner {
                return None;
            }
            let (l, r) = lines[k].trim().strip_suffix(';')?.split_once(" = ")?;
            is_ident(l).then(|| (l.to_string(), r.to_string()))
        };
        // copies of the else arm also in the then arm, in the else arm's order
        let mut moved: Vec<(String, String)> = vec![];
        for &k in &else_arm {
            let Some((l, r)) = copy(k) else { continue };
            let line = lines[k].trim();
            let in_then = then_arm.iter().filter(|&&j| lines[j].trim() == line && indent(lines[j]) == inner).count();
            if in_then != 1 {
                continue;
            }
            // the local is named by nothing else in either arm (reads of it by later moved copies aside)
            let others = |arm: &str| -> usize {
                arm.lines().filter(|x| x.trim() != line && !moved.iter().any(|(ml, mr)| x.trim() == format!("{ml} = {mr};"))).map(|x| mentions(x, &l)).sum()
            };
            let later_reads: usize = else_arm.iter().filter_map(|&j| copy(j)).filter(|(_, rr)| *rr == l).count();
            if others(&then_text) > later_reads || others(&else_text) > later_reads {
                continue;
            }
            let calls = r.char_indices().any(|(i, c)| c == '(' && i > 0 && is_ident_char(r.as_bytes()[i - 1] as char));
            let value_ok = (r.contains('&') && !calls) || moved.iter().any(|(ml, _)| *ml == r);
            if value_ok {
                moved.push((l, r));
            }
        }
        if moved.is_empty() {
            continue;
        }
        let gone: Vec<String> = moved.iter().map(|(l, r)| format!("{l} = {r};")).collect();
        let ind: String = lines[n].chars().take_while(|c| *c == ' ' || *c == '\t').collect();
        let mut child = String::new();
        for (k, line) in lines.iter().enumerate() {
            if k > n && k < end && indent(line) == inner && gone.iter().any(|g| line.trim() == g) {
                continue;
            }
            child.push_str(line);
            if k == end {
                for g in &gone {
                    child.push_str(&format!("{ind}{g}\n"));
                }
            }
        }
        let whole = format!("{pre}{child}{post}");
        if whole != src {
            out.push((cs(FAMILY), cs(&whole)));
        }
        if out.len() >= LIMIT {
            break;
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "arm_common_copy_join.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kids(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    const SRC: &str = "void f(void) {\n    if (c) {\n        p = (u8 *)&G + 4;\n        g();\n        q = p;\n    } else {\n        x = 0.0f;\n        p = (u8 *)&G + 4;\n        q = p;\n    }\n    h(q);\n}\n";

    #[test]
    fn writes_the_shared_copies_after_the_else() {
        assert_eq!(kids(SRC), vec!["void f(void) {\n    if (c) {\n        g();\n    } else {\n        x = 0.0f;\n    }\n    p = (u8 *)&G + 4;\n    q = p;\n    h(q);\n}\n".to_string()]);
    }

    #[test]
    fn a_copy_read_in_an_arm_stays() {
        assert!(kids(&SRC.replace("        g();\n", "        g(p);\n")).is_empty());
    }
}
