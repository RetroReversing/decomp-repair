//! exit_run_label_goto: a copy of the short exit `X; return;` that a label already holds, written as a jump to that
//! label.
//!
//! ```text
//!     if (k == 4) {                         if (k == 4) {
//!         p->state = 0U;           ->           goto out;
//!         return;                           }
//!     }                                     ...
//!     ...                               out:
//! out:                                      p->state = 0U;
//!     p->state = 0U;                        return;
//!     return;
//! ```
//!
//! m2c writes every arm that GCC's jump2 left with its own copy of an epilogue store (`sh $zero` before the return) as
//! that store and `return;`, but writes the arms whose exit jumps to the one shared copy as `goto out;`. Which arms
//! the original jumped decides which copies the compiler keeps: a source that writes the store in every arm lets
//! cross-jumping merge some of them into another label's tail, and the target's own exits move. The reverse of
//! `goto_exit_tail_copy`. An 1100-instruction N64 game-object state handler (SN GCC 2.8.1, `-G0 -mips3 -O2`) needed two
//! such arms jumping to its shared `0x7A = 0` exit (the app's judge on its saved source: 20920 -> 19015 with every copy rewritten).
//! A run of at most three plain statements ending in `return;` is replaced wherever it stands as whole statements,
//! not under a braceless `if`/`else`/loop. Offered with every copy rewritten, then each alone. Proposals; the byte
//! judge decides.

use super::integer_repair_support::view;
use super::{cs, RustRepairMeta};

const FAMILY: &str = "exit_run_label_goto";
const LIMIT: usize = 16;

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

fn label_of(line: &str) -> Option<&str> {
    let l = line.trim().strip_suffix(':')?;
    (is_ident(l) && l != "default").then_some(l)
}

fn plain(line: &str) -> bool {
    let t = line.trim();
    if !t.ends_with(';') || t.contains('{') || t.contains('}') {
        return false;
    }
    let first = t.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).next().unwrap_or("");
    !matches!(first, "if" | "for" | "while" | "do" | "switch" | "case" | "default" | "goto" | "return" | "break" | "continue")
}

/// The statements that follow line `at` (labels and blank lines skipped) when they are `X...; return;`: line numbers.
fn run_after(clean: &[&str], at: usize) -> Option<Vec<usize>> {
    let mut k = at + 1;
    while k < clean.len() && (clean[k].trim().is_empty() || label_of(clean[k]).is_some()) {
        k += 1;
    }
    let mut run = Vec::new();
    while k < clean.len() && run.len() <= 3 {
        let t = clean[k].trim();
        if t == "return;" {
            run.push(k);
            return (run.len() > 1).then_some(run);
        }
        if !plain(t) {
            return None;
        }
        run.push(k);
        k += 1;
    }
    None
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
    // (label, its run's statements, the lines that run occupies)
    let mut exits: Vec<(String, Vec<String>, Vec<usize>)> = Vec::new();
    for (k, l) in clean.iter().enumerate() {
        let Some(label) = label_of(l) else { continue };
        if let Some(run) = run_after(&clean, k) {
            let texts = run.iter().map(|&r| clean[r].trim().to_string()).collect();
            // of several labels on one exit (m2c's `case` labels above its block label), jump to the last
            exits.retain(|(_, _, o)| *o != run);
            exits.push((label.to_string(), texts, run));
        }
    }
    // copies: (first line, last line, label)
    let mut copies: Vec<(usize, usize, String)> = Vec::new();
    for (label, texts, own) in &exits {
        let n = texts.len();
        for start in 0..clean.len().saturating_sub(n - 1) {
            if own.contains(&start) || copies.iter().any(|(a, b, _)| start <= *b && start + n - 1 >= *a) {
                continue;
            }
            if (0..n).any(|i| clean[start + i].trim() != texts[i]) {
                continue;
            }
            // a statement under a braceless `if`/`else`/loop would take only the first line
            let prev = (0..start).rev().find(|&p| !clean[p].trim().is_empty()).map(|p| clean[p].trim()).unwrap_or("{");
            if prev.ends_with(')') || prev == "else" || prev.ends_with(" else") || prev == "do" {
                continue;
            }
            // a copy another exit's label holds as its own run is that label's exit, not a copy
            if exits.iter().any(|(_, _, o)| o.contains(&start)) {
                continue;
            }
            copies.push((start, start + n - 1, label.clone()));
        }
    }
    if copies.is_empty() {
        return vec![];
    }
    let render = |chosen: &[&(usize, usize, String)]| -> String {
        let mut out: Vec<String> = Vec::new();
        let mut k = 0;
        while k < lines.len() {
            if let Some((a, b, label)) = chosen.iter().find(|c| c.0 == k).copied() {
                let indent: String = lines[*a].chars().take_while(|c| c.is_whitespace()).collect();
                out.push(format!("{indent}goto {label};"));
                k = b + 1;
                continue;
            }
            out.push(lines[k].to_string());
            k += 1;
        }
        out.join("\n")
    };
    let mut groups: Vec<Vec<&(usize, usize, String)>> = vec![copies.iter().collect()];
    if copies.len() > 1 {
        groups.extend(copies.iter().map(|c| vec![c]));
    }
    groups
        .iter()
        .take(LIMIT)
        .map(|g| {
            let mut child: Vec<char> = source[..part.opening + 1].to_vec();
            child.extend(render(g).chars());
            child.extend(source[part.end - 1..].iter());
            (cs(FAMILY), child)
        })
        .collect()
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "exit_run_label_goto.variants" if args.len() == 2 => {
            let children = variants(&text(args[0]), &text(args[1]));
            Some(list(&children, |(family, child)| tuple(&[s(family), s(child)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "void f(s32 *p, s32 k) {\n    if (k == 4) {\n        p[2] = 0U;\n        return;\n    }\n    g(k);\n    if (k == 5) {\n        goto out;\n    }\n    if (k == 6) p[2] = 0U;\n    return;\n    p[2] = 0U;\n    return;\nout:\n    p[2] = 0U;\n    return;\n}\n";

    fn texts(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).iter().map(|(_, c)| c.iter().collect()).collect()
    }

    #[test]
    fn jumps_to_the_label_holding_the_same_exit() {
        let t = texts(SOURCE);
        assert_eq!(t.len(), 3, "{}", t.join("\n--\n"));
        assert!(t[0].contains("    if (k == 4) {\n        goto out;\n    }\n"), "{}", t[0]);
        assert!(t[0].contains("    return;\n    goto out;\nout:\n    p[2] = 0U;\n    return;\n"), "{}", t[0]);
    }

    #[test]
    fn leaves_a_braceless_if_alone() {
        let t = texts(SOURCE);
        assert!(t.iter().all(|c| c.contains("    if (k == 6) p[2] = 0U;\n")), "{}", t.join("\n--\n"));
    }

    #[test]
    fn declines_without_a_labelled_exit() {
        assert!(texts("void f(s32 *p) {\n    if (p) {\n        p[2] = 0U;\n        return;\n    }\n    p[2] = 0U;\n    return;\n}\n").is_empty());
    }
}
