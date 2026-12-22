//! Rust-only repair: `p = &T[i];` read as `p->m` written `T[i].m` at every use, the local gone.
//!
//! An N64 scheduler loop on SN GCC 2.7.2: 630 -> 0.
use super::integer_repair_support::view;
use super::pattern_repairs::{re, re_m};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "element_pointer_inline",
    families: &["element_pointer_inline"],
    needs: &["source", "name"],
    order: 198,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "element_pointer_inline";

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let end = part.end.min(part.clean.len());
    let body = &part.clean[part.opening..end];
    let mut out: Vec<(Text, Text)> = vec![];
    for m in re_m(r"^[ \t]*([A-Za-z_]\w*) = &([A-Za-z_]\w*\[(?:[^\[\]\n;])+\]);[ \t]*\n").find_all(body).iter().take(8) {
        let text = |k: usize| body[m[2 * k].unwrap()..m[2 * k + 1].unwrap()].iter().collect::<String>();
        let (local, element) = (text(1), text(2));
        let word = re(&format!(r"(?<![\w.>]){local}\b"));
        let members = re(&format!(r"(?<![\w.>]){local}->"));
        let uses = members.find_all(body);
        // the declaration and the assignment are the only other mentions
        let declaration = re_m(&format!(r"^[ \t]*(?:struct )?[A-Za-z_]\w* \*\s*{local};[^\n]*\n")).search(body, 0);
        let Some(declaration) = declaration else { continue };
        if uses.is_empty() || word.find_all(body).len() != uses.len() + 2 {
            continue;
        }
        let mut edits: Vec<(usize, usize, String)> = uses.iter().map(|u| (u[0].unwrap(), u[1].unwrap(), format!("{element}."))).collect();
        edits.push((m[0].unwrap(), m[1].unwrap(), String::new()));
        edits.push((declaration[0].unwrap(), declaration[1].unwrap(), String::new()));
        edits.sort_by_key(|e| std::cmp::Reverse(e.0));
        let mut child = source.to_vec();
        for (a, b, new) in edits {
            child.splice(part.opening + a..part.opening + b, new.chars());
        }
        out.push((cs(FAMILY), child));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "element_pointer_inline.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_element_is_written_out() {
        let out = variants(&cs("void f(void) {\n    Mode *v;\n\n    v = &T[m];\n    v->x -= 1;\n}\n"), &cs("f"));
        assert_eq!(out[0].1.iter().collect::<String>(), "void f(void) {\n\n    T[m].x -= 1;\n}\n");
    }
}
