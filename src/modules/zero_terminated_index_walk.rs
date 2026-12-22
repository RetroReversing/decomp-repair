//! Rust-only repair: a word list walked by a copy of a parameter pointer, written as the index loop.
//!
//! `p = arg; do { f(*(s32 *)p); p += 4; } while (*(s32 *)p != 0);` was `i = 0; ... arg[i]; i++;`, loop.c's own cursor.
//! An N64 menu drawer on KMC GCC 2.7.2.
use super::integer_repair_support::view;
use super::pattern_repairs::{re, re_m};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "zero_terminated_index_walk",
    families: &["zero_terminated_index_walk"],
    needs: &["source", "name"],
    order: 202,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "zero_terminated_index_walk";

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let end = part.end.min(part.clean.len());
    let body = &part.clean[part.opening..end];
    let Some(declarations) = re_m(r"^[ \t]*\n").search(body, 0) else { return vec![] };
    let mut out: Vec<(Text, Text)> = vec![];
    for m in re_m(r"^[ \t]*([A-Za-z_]\w*) = ([A-Za-z_]\w*);[ \t]*\n").find_all(body) {
        let text = |a: usize, b: usize| body[a..b].iter().collect::<String>();
        let (cursor, list) = (text(m[2].unwrap(), m[3].unwrap()), text(m[4].unwrap(), m[5].unwrap()));
        let step = re_m(&format!(r"^[ \t]*{cursor} \+= (4|1);[ \t]*\n"));
        let Some(stepped) = step.search(body, m[1].unwrap()) else { continue };
        let by_bytes = text(stepped[2].unwrap(), stepped[3].unwrap()) == "4";
        // every read of the cursor is the word it points at
        let read = if by_bytes { re(&format!(r"\*\(s32 \*\){cursor}\b")) } else { re(&format!(r"\*{cursor}\b")) };
        let reads: Vec<_> = read.find_all(body).into_iter().filter(|r| r[0].unwrap() >= m[1].unwrap()).collect();
        let mentions = re(&format!(r"(?<![\w.>]){cursor}\b")).find_all(&body[m[1].unwrap()..]).len();
        if reads.is_empty() || mentions != reads.len() + 1 {
            continue;
        }
        let mut edits: Vec<(usize, usize, String)> = reads.iter().map(|r| (r[0].unwrap(), r[1].unwrap(), format!("{list}[walk]"))).collect();
        edits.push((m[4].unwrap() - cursor.chars().count() - 3, m[5].unwrap(), "walk = 0".to_string()));
        edits.push((stepped[2].unwrap() - cursor.chars().count() - 4, stepped[3].unwrap(), "walk++".to_string()));
        edits.sort_by_key(|e| std::cmp::Reverse(e.0));
        let mut child = source.to_vec();
        for (a, b, new) in edits {
            child.splice(part.opening + a..part.opening + b, new.chars());
        }
        let at = part.opening + declarations[0].unwrap();
        child.splice(at..at, "    s32 walk;\n".chars());
        out.push((cs(FAMILY), child));
    }
    out.truncate(4);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "zero_terminated_index_walk.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cursor_becomes_an_index() {
        let src = "void f(s32 *a) {\n    s32 *p;\n\n    p = a;\n    do {\n        g(*(s32 *)p);\n        p += 4;\n    } while (*(s32 *)p != 0);\n}\n";
        let out = variants(&cs(src), &cs("f"));
        let text: String = out[0].1.iter().collect();
        assert!(text.contains("walk = 0;") && text.contains("g(a[walk]);") && text.contains("walk++;") && text.contains("while (a[walk] != 0)"), "{text}");
    }
}
