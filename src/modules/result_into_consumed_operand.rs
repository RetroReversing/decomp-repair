//! Rust-only repair: a temporary computed from a variable's last read written back into that variable.
//!
//! `t = a - (v - a); ... return t;` was `v = a - (v - a);`, also with gotos in the function. An N64 function on KMC GCC
//! 2.7.2: 215 -> 0.
use super::integer_repair_support::view;
use super::pattern_repairs::{re, re_m};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "result_into_consumed_operand",
    families: &["result_into_consumed_operand"],
    needs: &["source", "name"],
    order: 230,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "result_into_consumed_operand";

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let end = part.end.min(part.clean.len());
    let body = &part.clean[part.opening..end];
    let text = |a: usize, b: usize| body[a..b].iter().collect::<String>();
    let locals: Vec<(String, String, usize, usize)> = re_m(r"^[ \t]+((?:f32|s32|u32|s16|u16|s8|u8)) ([A-Za-z_]\w*);[ \t]*\n")
        .find_all(body)
        .iter()
        .map(|m| (text(m[2].unwrap(), m[3].unwrap()), text(m[4].unwrap(), m[5].unwrap()), m[0].unwrap(), m[1].unwrap()))
        .collect();
    let mut out: Vec<(Text, Text)> = vec![];
    for (kind, result, from, to) in &locals {
        let word = re(&format!(r"(?<![\w.>]){result}\b"));
        let uses: Vec<_> = word.find_all(body).into_iter().filter(|u| u[0].unwrap() >= *to).collect();
        let Some(first) = uses.first().and_then(|u| u[0]) else { continue };
        for (other_kind, operand, _, _) in &locals {
            if other_kind != kind || operand == result {
                continue;
            }
            // set once by an expression that reads the operand, which nothing reads from there on
            let set = re_m(&format!(r"^[ \t]*{result} = [^;\n]*(?<![\w.>]){operand}\b[^;\n]*;"));
            let Some(statement) = set.search(body, 0).filter(|s| s[0].unwrap() <= first) else { continue };
            // a read is any mention that does not store; a block that leaves bounds where one could follow
            let read = re(&format!(r"(?<![\w.>]){operand}\b(?! *=[^=])"));
            let after = statement[1].unwrap();
            let indent: String = body[statement[0].unwrap()..].iter().take_while(|c| **c == ' ' || **c == '\t').collect();
            let block = re_m(&format!(r"^(?!{indent})[ \t]*\}}")).search(body, after).and_then(|c| c[0]).unwrap_or(body.len());
            let leaves = re(r"(?:return[^;\n]*|goto \w+|break|continue);\s*\Z").search(&body[after..block].to_vec(), 0).is_some();
            let reach = if leaves { block } else { body.len() };
            if !read.find_all(&body[after..reach].to_vec()).is_empty() {
                continue;
            }
            let mut child = source.to_vec();
            for u in uses.iter().rev() {
                child.splice(part.opening + u[0].unwrap()..part.opening + u[1].unwrap(), operand.chars());
            }
            child.drain(part.opening + from..part.opening + to);
            out.push((cs(FAMILY), child));
        }
    }
    out.truncate(12);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "result_into_consumed_operand.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_result_takes_the_operand() {
        let out = variants(&cs("f32 f(f32 a) {\n    f32 v;\n    f32 t;\n\n    v = a;\n    t = a - (v - a);\n    if (t < 1) {\n        return 0;\n    }\n    return t;\n}\n"), &cs("f"));
        assert_eq!(out[0].1.iter().collect::<String>(), "f32 f(f32 a) {\n    f32 v;\n\n    v = a;\n    v = a - (v - a);\n    if (v < 1) {\n        return 0;\n    }\n    return v;\n}\n");
    }
}
