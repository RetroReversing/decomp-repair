//! Rust-only repair: a scalar global declared `extern T X[];` and read as `X[0]`, declaration and every use together.
//!
//! As a scalar, GCC shares or hoists its address and reorders the stores around it; as an array element each use gets
//! its own `lui %hi` / `%lo` pair at its statement. An N64 routine reading two `u16` globals: 465 -> 0.
use super::integer_repair_support::view;
use super::pattern_repairs::{re, re_m};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "scalar_global_as_array",
    families: &["scalar_global_as_array"],
    needs: &["source", "name"],
    order: 175,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "scalar_global_as_array";
const LIMIT: usize = 10;

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let head = &part.clean[..part.opening];
    let end = part.end.min(part.clean.len());
    let body = &part.clean[part.opening..end];
    // per global: its declaration's `;` and each use
    let mut found: Vec<Vec<(usize, usize, String)>> = vec![];
    // the ones a call is handed as a whole argument: a table's elements, chosen arm by arm
    let mut passed: Vec<Vec<(usize, usize, String)>> = vec![];
    for decl in re_m(r"^[ \t]*extern\s+(?:[su](?:8|16|32)|f32|int|short|char)\s+([A-Za-z_]\w*)\s*;").find_all(head) {
        let global: String = head[decl[2].unwrap()..decl[3].unwrap()].iter().collect();
        let uses = re(&format!(r"(&\s*)?(?<![\w.>]){global}\b")).find_all(body);
        if uses.is_empty() {
            continue;
        }
        let mut edits = vec![(decl[3].unwrap(), decl[3].unwrap(), "[]".to_string())];
        for hit in &uses {
            let (from, to) = (part.opening + hit[0].unwrap(), part.opening + hit[1].unwrap());
            // `&X` is the array itself
            let written = if hit[2].is_some() { global.clone() } else { format!("{global}[0]") };
            edits.push((from, to, written));
        }
        let argument = uses.iter().any(|hit| {
            hit[2].is_none()
                && body[..hit[0].unwrap()].iter().rev().find(|c| !c.is_whitespace()) == Some(&',')
                && matches!(body[hit[1].unwrap()..].iter().find(|c| !c.is_whitespace()), Some(',' | ')'))
        });
        if argument {
            passed.push(edits.clone());
        }
        found.push(edits);
        if found.len() == 24 {
            break;
        }
    }
    let apply = |chosen: &[Vec<(usize, usize, String)>]| {
        let mut edits: Vec<&(usize, usize, String)> = chosen.iter().flatten().collect();
        edits.sort_by(|a, b| b.0.cmp(&a.0));
        let mut out = source.to_vec();
        for (a, b, t) in edits {
            out.splice(*a..*b, t.chars());
        }
        out
    };
    let mut out = vec![];
    if found.len() > 1 {
        out.push((cs(FAMILY), apply(&found)));
    }
    // (all of them is above, two of them are among the pairs below when they stand side by side)
    if passed.len() > 2 && passed.len() < found.len() {
        out.push((cs(FAMILY), apply(&passed)));
    }
    out.extend(found.iter().take(LIMIT).map(|one| (cs(FAMILY), apply(std::slice::from_ref(one)))));
    // two at a time: a run that reads a pair of globals
    for pair in found.windows(2).take(LIMIT) {
        if found.len() > 2 {
            out.push((cs(FAMILY), apply(pair)));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "scalar_global_as_array.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn declaration_and_uses_change_together() {
        let out = variants(&cs("extern u16 D_1;\nvoid f(u16 *p) {\n    p[0] = D_1;\n    g(&D_1);\n}\n"), &cs("f"));
        let text: String = out[0].1.iter().collect();
        assert!(text.contains("extern u16 D_1[];") && text.contains("p[0] = D_1[0];") && text.contains("g(D_1);"), "{text}");
    }

    #[test]
    fn the_globals_calls_are_handed_move_together() {
        let source = "extern s32 flag;\nextern u16 D_1;\nextern u16 D_2;\nextern u16 D_3;\nvoid f(s32 a) {\n    if (flag) {\n        g(a, D_1);\n    } else if (a) {\n        g(a, D_2);\n    } else {\n        g(a, D_3);\n    }\n}\n";
        let out = variants(&cs(source), &cs("f"));
        let wanted = source.replace("u16 D_1;", "u16 D_1[];").replace("u16 D_2;", "u16 D_2[];").replace("u16 D_3;", "u16 D_3[];")
            .replace("a, D_1", "a, D_1[0]").replace("a, D_2", "a, D_2[0]").replace("a, D_3", "a, D_3[0]");
        assert!(out.iter().any(|(_, text)| text.iter().collect::<String>() == wanted));
    }
}
