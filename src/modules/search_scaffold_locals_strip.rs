//! Rust-only repair: a permuter's zero-holder local and unused volatile array taken out, its `do { } while (0)` opened.
//!
//! The loop rules match m2c's `n > 0` guard, which `n > late_zero` hides. An N64 lookup on KMC GCC 2.7.2.
use super::integer_repair_support::view;
use super::pattern_repairs::{re, re_m};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "search_scaffold_locals_strip",
    families: &["search_scaffold_locals_strip"],
    needs: &["source", "name"],
    order: 214,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "search_scaffold_locals_strip";

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let end = part.end.min(part.clean.len());
    let body = &part.clean[part.opening..end];
    let mut edits: Vec<(usize, usize, String)> = vec![];
    for d in re_m(r"^[ \t]*(?:int|s32) ([A-Za-z_]\w*);[ \t]*\n").find_all(body) {
        let local: String = body[d[2].unwrap()..d[3].unwrap()].iter().collect();
        let Some(set) = re_m(&format!(r"^[ \t]*{local} = 0;[ \t]*\n")).search(body, 0) else { continue };
        let word = re(&format!(r"(?<![\w.>]){local}\b"));
        let uses = word.find_all(body);
        if uses.len() != 3 {
            continue;
        }
        edits.push((d[0].unwrap(), d[1].unwrap(), String::new()));
        edits.push((set[0].unwrap(), set[1].unwrap(), String::new()));
        edits.push((uses[2][0].unwrap(), uses[2][1].unwrap(), "0".to_string()));
    }
    for d in re_m(r"^[ \t]*volatile (?:u64|s64|u32|s32) ([A-Za-z_]\w*)\[\d+\];[ \t]*\n").find_all(body) {
        let local: String = body[d[2].unwrap()..d[3].unwrap()].iter().collect();
        if re(&format!(r"(?<![\w.>]){local}\b")).find_all(body).len() == 1 {
            edits.push((d[0].unwrap(), d[1].unwrap(), String::new()));
        }
    }
    if edits.is_empty() {
        return vec![];
    }
    // the one-shot fences open with them: `do {` and its own `} while (0);`
    for f in re(r"(?<![\w.>])do \{").find_all(body) {
        let mut depth = 1;
        let mut at = f[1].unwrap();
        while at < body.len() && depth > 0 {
            depth += match body[at] {
                '{' => 1,
                '}' => -1,
                _ => 0,
            };
            at += 1;
        }
        let rest: Text = body[at.min(body.len())..body.len().min(at + 12)].to_vec();
        if depth == 0 && re(r"\A while \(0\);").match_at(&rest, 0).is_some() {
            edits.push((f[0].unwrap(), f[1].unwrap(), String::new()));
            edits.push((at - 1, at + " while (0);".len(), String::new()));
        }
    }
    edits.sort_by_key(|e| std::cmp::Reverse(e.0));
    let mut child = source.to_vec();
    for (a, b, new) in edits {
        child.splice(part.opening + a..part.opening + b, new.chars());
    }
    vec![(cs(FAMILY), child)]
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "search_scaffold_locals_strip.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_holder_and_the_scratch_go() {
        let out = variants(&cs("void f(void) {\n    int z;\n    volatile u64 s[1];\n\n    z = 0;\n    if (n > z) {\n        g();\n    }\n}\n"), &cs("f"));
        assert_eq!(out[0].1.iter().collect::<String>(), "void f(void) {\n\n    if (n > 0) {\n        g();\n    }\n}\n");
    }
}
