//! label_copy_join_sink: m2c's join through a label whose block only sets a local (`} else { block_114: v = X; }`, with
//! `goto block_114;` on other paths and the same `v = X;` written on every path that reaches the join), written as one
//! `v = X;` after the `if`, the gotos, the label's `else` and the copies on the paths gone.
//!
//! The case (SN64 GCC 2.8.1, `-O2`, a 1,060-instruction N64 frame update, 2765 -> 910): the address of a record set on
//! five paths before a call that reads it. The copies on the paths gave the pointer several sets and the gotos another
//! block order; set once after the `if`, the jumps and the delay-slot `lui` fall where the target has them. Every set
//! of the local must be the same `v = X;` and every read of it must come after the label's block.
use super::csource::find;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "label_copy_join_sink",
    families: &["label_copy_join_sink"],
    needs: &["source", "name"],
    order: 100,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "label_copy_join_sink";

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

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some((s, e)) = find(source, name) else { return vec![] };
    let src: String = source.iter().collect();
    let pre: String = source[..s].iter().collect();
    let text: String = source[s..e.min(source.len())].iter().collect();
    let post: String = source[e.min(source.len())..].iter().collect();
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    for n in 1..lines.len().saturating_sub(2) {
        let label = lines[n].trim();
        let Some(l) = label.strip_suffix(':') else { continue };
        if !is_ident(l) || lines[n - 1].trim() != "} else {" || lines[n + 2].trim() != "}" {
            continue;
        }
        let copy = lines[n + 1].trim();
        let Some((v, x)) = copy.strip_suffix(';').and_then(|c| c.split_once(" = ")) else { continue };
        // the value is an address or a literal (the same wherever it is computed): `(u8 *)&G + 4`, `&G`, `0`
        let address = x.contains('&') || x.chars().all(|c| c.is_ascii_hexdigit() || c == 'x');
        let calls = x.char_indices().any(|(i, c)| c == '(' && i > 0 && is_ident_char(x.as_bytes()[i - 1] as char));
        if !is_ident(v) || !address || calls {
            continue;
        }
        // every line naming v before the join is exactly the copy (or its declaration)
        let decl_ok = |t: &str| t.ends_with(&format!(" {v};")) || t.ends_with(&format!("*{v};"));
        let before: Vec<usize> = (0..n + 2).filter(|&k| mentions(lines[k], v) > 0).collect();
        if before.iter().any(|&k| {
            let t = lines[k].trim();
            t != copy && !(decl_ok(t) && !t.contains('='))
        }) {
            continue;
        }
        let gotos: Vec<usize> = (0..lines.len()).filter(|&k| lines[k].trim() == format!("goto {l};")).collect();
        if gotos.is_empty() || text.matches(&format!("{l}:")).count() != 1 {
            continue;
        }
        let mut drop = vec![false; lines.len()];
        let mut replace: Vec<Option<String>> = vec![None; lines.len()];
        for &k in &before {
            if lines[k].trim() == copy {
                drop[k] = true;
            }
        }
        for &g in &gotos {
            // `} else {` / `goto L;` / `}`: the whole `else` goes
            if g >= 1 && g + 1 < lines.len() && lines[g - 1].trim() == "} else {" && lines[g + 1].trim() == "}" {
                let ind: String = lines[g - 1].chars().take_while(|c| *c == ' ' || *c == '\t').collect();
                replace[g - 1] = Some(format!("{ind}}}\n"));
                drop[g] = true;
                drop[g + 1] = true;
            } else {
                drop[g] = true;
            }
        }
        let ind: String = lines[n - 1].chars().take_while(|c| *c == ' ' || *c == '\t').collect();
        replace[n - 1] = Some(format!("{ind}}}\n{ind}{copy}\n"));
        drop[n] = true;
        drop[n + 1] = true;
        drop[n + 2] = true;
        let mut child = String::new();
        for k in 0..lines.len() {
            if let Some(r) = &replace[k] {
                child.push_str(r);
            } else if !drop[k] {
                child.push_str(lines[k]);
            }
        }
        let whole = format!("{pre}{child}{post}");
        if whole != src {
            out.push((cs(FAMILY), cs(&whole)));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "label_copy_join_sink.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kids(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    const SRC: &str = "void f(void) {\n    u8 *v;\n    if (a) {\n        if (b) {\n            v = (u8 *)&G + 4;\n            g();\n        } else {\n            goto block_9;\n        }\n    } else {\nblock_9:\n        v = (u8 *)&G + 4;\n    }\n    h(v);\n}\n";

    #[test]
    fn sets_the_local_once_after_the_join() {
        let k = kids(SRC);
        assert_eq!(k, vec!["void f(void) {\n    u8 *v;\n    if (a) {\n        if (b) {\n            g();\n        }\n    }\n    v = (u8 *)&G + 4;\n    h(v);\n}\n".to_string()]);
    }

    #[test]
    fn a_path_that_reads_or_sets_it_otherwise_is_left_alone() {
        assert!(kids(&SRC.replace("            g();\n", "            g(v);\n")).is_empty());
        assert!(kids(&SRC.replace("            v = (u8 *)&G + 4;\n            g();\n", "            v = (u8 *)&H + 4;\n            g();\n")).is_empty());
    }
}
