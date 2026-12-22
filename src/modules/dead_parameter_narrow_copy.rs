//! Rust-only repair: a narrow local first assigned after a parameter's last read is that parameter, retyped.
//!
//! KMC GCC 2.7.2 keeps the copy in the parameter's register. An N64 sound setter: 130 -> 120.
use super::integer_repair_support::view;
use super::pattern_repairs::{re, re_m};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "dead_parameter_narrow_copy",
    families: &["dead_parameter_narrow_copy"],
    needs: &["source", "name"],
    order: 197,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "dead_parameter_narrow_copy";

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let end = part.end.min(part.clean.len());
    let clean = &part.clean;
    let body = &clean[part.opening..end];
    let Some(open) = clean[..part.opening].iter().rposition(|&c| c == '(') else { return vec![] };
    let list: String = clean[open..part.opening].iter().collect();
    let mut out: Vec<(Text, Text)> = vec![];
    for d in re_m(r"^[ \t]+(s16|u16|s8|u8) ([A-Za-z_]\w*);[^\n]*\n").find_all(body) {
        let text = |k: usize| body[d[2 * k].unwrap()..d[2 * k + 1].unwrap()].iter().collect::<String>();
        let (kind, local) = (text(1), text(2));
        let word = re(&format!(r"(?<![\w.>]){local}\b"));
        let uses: Vec<_> = word.find_all(body).into_iter().filter(|u| u[0].unwrap() >= d[1].unwrap()).collect();
        let Some(first) = uses.first().and_then(|u| u[0]) else { continue };
        for piece in re(r"(?:s32|u32|s16|u16|s8|u8|int) ([A-Za-z_]\w*)\s*(?=[,)])").find_all(&cs(&list)) {
            let chars = cs(&list);
            let parameter: String = chars[piece[2].unwrap()..piece[3].unwrap()].iter().collect();
            if !re(&format!(r"(?<![\w.>]){parameter}\b")).find_all(&body[first..]).is_empty() {
                continue;
            }
            let mut child = source.to_vec();
            for u in uses.iter().rev() {
                child.splice(part.opening + u[0].unwrap()..part.opening + u[1].unwrap(), parameter.chars());
            }
            child.drain(part.opening + d[0].unwrap()..part.opening + d[1].unwrap());
            child.splice(open + piece[0].unwrap()..open + piece[2].unwrap(), format!("{kind} ").chars());
            out.push((cs(FAMILY), child));
        }
    }
    out.truncate(16);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "dead_parameter_narrow_copy.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_parameter_holds_the_copy() {
        let out = variants(&cs("void f(s32 a, s32 b) {\n    s16 v;\n\n    g(a + b);\n    v = a;\n    h(v);\n}\n"), &cs("f"));
        assert!(out.iter().any(|(_, t)| t.iter().collect::<String>() == "void f(s32 a, s16 b) {\n\n    g(a + b);\n    b = a;\n    h(b);\n}\n"), "{}", out.len());
    }
}
