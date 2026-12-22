//! Rust-only repair: a small local array only ever indexed by constants, split into scalars.
//!
//! GCC will not move an array element's store past a call's argument loads. An N64 lighting loop on SN GCC 2.7.2:
//! 1390 -> 175.
use super::integer_repair_support::view;
use super::pattern_repairs::{re, re_m};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "local_array_scalars",
    families: &["local_array_scalars"],
    needs: &["source", "name"],
    order: 211,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "local_array_scalars";

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let end = part.end.min(part.clean.len());
    let body = &part.clean[part.opening..end];
    let mut out: Vec<(Text, Text)> = vec![];
    for d in re_m(r"^([ \t]+)(f32|s32) ([A-Za-z_]\w*)\[([234])\];").find_all(body) {
        let text = |k: usize| body[d[2 * k].unwrap()..d[2 * k + 1].unwrap()].iter().collect::<String>();
        let (indent, kind, array) = (text(1), text(2), text(3));
        let length: usize = text(4).parse().unwrap_or(0);
        let word = re(&format!(r"(?<![\w.>]){array}\b"));
        let uses: Vec<_> = word.find_all(body).into_iter().filter(|u| u[0].unwrap() >= d[1].unwrap()).collect();
        let element = re(&format!(r"\A{array}\[([0-3])\]"));
        let mut edits: Vec<(usize, usize, String)> = vec![];
        for u in &uses {
            let at = u[0].unwrap();
            let rest: Text = body[at..body.len().min(at + array.chars().count() + 4)].to_vec();
            let Some(m) = element.match_at(&rest, 0) else { break };
            let index: String = rest[m[2].unwrap()..m[3].unwrap()].iter().collect();
            edits.push((at, at + m[1].unwrap(), format!("{array}_{index}")));
        }
        if uses.is_empty() || edits.len() != uses.len() {
            continue;
        }
        let names: Vec<String> = (0..length).map(|i| format!("{array}_{i}")).collect();
        edits.push((d[0].unwrap(), d[1].unwrap(), format!("{indent}{kind} {};", names.join(", "))));
        edits.sort_by_key(|e| std::cmp::Reverse(e.0));
        let mut child = source.to_vec();
        for (a, b, new) in edits {
            child.splice(part.opening + a..part.opening + b, new.chars());
        }
        out.push((cs(FAMILY), child));
    }
    out.truncate(6);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "local_array_scalars.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_elements_become_locals() {
        let out = variants(&cs("void f(void) {\n    f32 p[2];\n\n    p[0] = a;\n    g(&p[1]);\n}\n"), &cs("f"));
        assert_eq!(out[0].1.iter().collect::<String>(), "void f(void) {\n    f32 p_0, p_1;\n\n    p_0 = a;\n    g(&p_1);\n}\n");
    }
}
