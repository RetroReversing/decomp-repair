//! Rust-only repair: globals saved through locals before they are overwritten, written as copies global to global.
//!
//! m2c reads the scheduler's load temporaries as locals (`t = G; G = 2; ... S = t;`). Written `S = G;` for each, ahead of
//! the overwrites and in the order of the stores, GCC hoists the address halves in the order the target does and sinks
//! the stores itself. An SN GCC 2.8.1 N64 function: 140 -> 0.
use super::integer_repair_support::view;
use super::pattern_repairs::{re, re_m};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "global_copy_run_unstaged",
    families: &["global_copy_run_unstaged"],
    needs: &["source", "name"],
    order: 176,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "global_copy_run_unstaged";

/// One `left = right;` line, both sides a single name or literal.
struct Line {
    left: String,
    right: String,
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let end = part.end.min(part.clean.len());
    let body = &part.clean[part.opening..end];
    let simple = re(r"^[ \t]*([A-Za-z_]\w*)[ \t]*=[ \t]*([A-Za-z_]\w*|-?(?:0x[0-9A-Fa-f]+|\d+))[ \t]*;[ \t\r]*$");
    // (start, end past the newline, the statement) per maximal run of such lines
    let mut runs: Vec<Vec<(usize, usize, Line)>> = vec![];
    let mut run: Vec<(usize, usize, Line)> = vec![];
    let mut at = 0;
    for line in body.split_inclusive(|c| *c == '\n') {
        let bare = if line.last() == Some(&'\n') { &line[..line.len() - 1] } else { line };
        match simple.match_at(bare, 0) {
            Some(m) => {
                let text = |k: usize| bare[m[2 * k].unwrap()..m[2 * k + 1].unwrap()].iter().collect::<String>();
                run.push((at, at + line.len(), Line { left: text(1), right: text(2) }));
            }
            None => runs.push(std::mem::take(&mut run)),
        }
        at += line.len();
    }
    runs.push(run);

    let local = |n: &str| re_m(&format!(r"^[ \t]*[su](?:8|16|32)[ \t]+{n}[ \t]*;[ \t]*\n")).search(body, 0).map(|d| (d[0].unwrap(), d[1].unwrap()));
    let global = |n: &str| n.starts_with("D_") && local(n).is_none();
    let mentions = |n: &str| re(&format!(r"(?<![\w.>]){n}\b")).find_all(body).len();

    for run in runs {
        // a local loaded once from a global and read once, by a store to a global further down the run
        let folded: Vec<(usize, usize)> = (0..run.len())
            .filter_map(|load| {
                let t = &run[load].2;
                // the declaration, the load and the one read
                if !global(&t.right) || local(&t.left).is_none() || mentions(&t.left) != 3 {
                    return None;
                }
                let store = (load + 1..run.len()).find(|&i| run[i].2.right == t.left && global(&run[i].2.left))?;
                Some((load, store))
            })
            .collect();
        if folded.len() < 2 {
            continue;
        }
        // the copies, in the order of the stores: (line, the global copied from)
        let mut copies: Vec<(usize, String)> = folded.iter().map(|&(load, store)| (store, run[load].2.right.clone())).collect();
        let first = folded[0].0;
        copies.extend((first..run.len()).filter(|&i| global(&run[i].2.left) && global(&run[i].2.right)).map(|i| (i, run[i].2.right.clone())));
        copies.sort();
        let taken: Vec<usize> = folded.iter().map(|f| f.0).chain(copies.iter().map(|c| c.0)).collect();
        // (a copy that read a global an earlier copy wrote would now read the new value)
        if copies.iter().enumerate().any(|(n, c)| copies[..n].iter().any(|before| run[before.0].2.left == c.1)) {
            continue;
        }
        let indent: String = body[run[first].0..run[first].1].iter().take_while(|c| matches!(c, ' ' | '\t')).collect();
        let mut text: String = copies.iter().map(|(i, from)| format!("{indent}{} = {from};\n", run[*i].2.left)).collect();
        for i in (first..run.len()).filter(|i| !taken.contains(i)) {
            text.push_str(&format!("{indent}{} = {};\n", run[i].2.left, run[i].2.right));
        }
        let mut edits: Vec<(usize, usize, String)> = vec![(run[first].0, run[run.len() - 1].1, text)];
        edits.extend(folded.iter().filter_map(|&(load, _)| local(&run[load].2.left)).map(|(a, b)| (a, b, String::new())));
        edits.sort_by_key(|e| std::cmp::Reverse(e.0));
        let mut child = source.to_vec();
        for (a, b, new) in edits {
            child.splice(part.opening + a..part.opening + b, new.chars());
        }
        return vec![(cs(FAMILY), child)];
    }
    vec![]
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "global_copy_run_unstaged.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_saved_globals_are_copied_first() {
        let source = "void f(void) {\n    u16 a;\n    u16 b;\n\n    a = D_1;\n    b = D_2;\n    D_1 = 5;\n    D_2 = 6;\n    D_8 = b;\n    D_7 = D_3;\n    D_9 = a;\n}\n";
        let out = variants(&cs(source), &cs("f"));
        assert_eq!(out[0].1.iter().collect::<String>(), "void f(void) {\n\n    D_8 = D_2;\n    D_7 = D_3;\n    D_9 = D_1;\n    D_1 = 5;\n    D_2 = 6;\n}\n");
    }

    #[test]
    fn a_local_read_again_stays() {
        let source = "void f(void) {\n    u16 a;\n    u16 b;\n\n    a = D_1;\n    b = D_2;\n    D_8 = b;\n    D_9 = a;\n    g(a);\n    g(b);\n}\n";
        assert!(variants(&cs(source), &cs("f")).is_empty());
    }
}
