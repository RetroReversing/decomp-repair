//! Rust-only repair: an `s16` parameter and every `s16` local widened to `s32`, call arguments cast back.
//!
//! The target sign-extends at the calls, not at each step. An N64 menu drawer on KMC GCC 2.7.2.
use super::integer_repair_support::view;
use super::pattern_repairs::{re, re_m};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "narrow_parameter_web_widening",
    families: &["narrow_parameter_web_widening"],
    needs: &["source", "name"],
    order: 203,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "narrow_parameter_web_widening";

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let end = part.end.min(part.clean.len());
    let clean = &part.clean;
    let body = &clean[part.opening..end];
    let Some(open) = clean[..part.opening].iter().rposition(|&c| c == '(') else { return vec![] };
    let list: Text = clean[open..part.opening].to_vec();
    let text = |s: &[char]| s.iter().collect::<String>();
    let locals: Vec<(usize, usize, String)> = re_m(r"^[ \t]+s16 ([A-Za-z_]\w*);")
        .find_all(body)
        .iter()
        .map(|m| (m[2].unwrap() - 4, m[2].unwrap() - 1, text(&body[m[2].unwrap()..m[3].unwrap()])))
        .collect();
    let mut out: Vec<(Text, Text)> = vec![];
    for p in re(r"(?<![\w*])s16 ([A-Za-z_]\w*)\s*(?=[,)])").find_all(&list) {
        let parameter = text(&list[p[2].unwrap()..p[3].unwrap()]);
        // the copy web: what is assigned from the parameter, or from the web, plus a constant
        let mut web = vec![parameter.clone()];
        for _ in 0..locals.len() {
            for l in &locals {
                if web.contains(&l.2) {
                    continue;
                }
                let copied = format!(r"(?<![\w.>]){} = ({})(?: [+-] (?:0x[0-9A-Fa-f]+|\d+))?;", l.2, web.join("|"));
                if re(&copied).search(body, 0).is_some() {
                    web.push(l.2.clone());
                }
            }
        }
        let mut edits: Vec<(usize, usize, &str)> = locals.iter().filter(|l| web.contains(&l.2)).map(|l| (part.opening + l.0, part.opening + l.1, "s32")).collect();
        edits.push((open + p[0].unwrap(), open + p[0].unwrap() + 3, "s32"));
        // a whole argument that is one of the widened names
        let argument = re(&format!(r"(?:(?<=\w\()|(?<=, ))({})(?=[,)])", web.join("|")));
        edits.extend(argument.find_all(body).iter().map(|a| (part.opening + a[0].unwrap(), part.opening + a[0].unwrap(), "(s16) ")));
        edits.sort_by_key(|e| std::cmp::Reverse((e.0, e.1)));
        let mut child = source.to_vec();
        for (a, b, new) in edits {
            child.splice(a..b, new.chars());
        }
        out.push((cs(FAMILY), child));
    }
    out.truncate(4);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "narrow_parameter_web_widening.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_web_widens() {
        let out = variants(&cs("void f(s16 a) {\n    s16 v;\n\n    v = a;\n    g(x, v);\n}\n"), &cs("f"));
        assert_eq!(out[0].1.iter().collect::<String>(), "void f(s32 a) {\n    s32 v;\n\n    v = a;\n    g(x, (s16) v);\n}\n");
    }
}
