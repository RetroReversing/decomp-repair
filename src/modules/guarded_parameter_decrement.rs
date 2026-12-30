//! Rust-only repair: `v = p - 1;` above `if (p != 0)` written `p--;` inside the guard's place, `v` gone.
//!
//! m2c hoists the decrement of a counted parameter. An N64 string compare on KMC GCC 2.7.2: 245 -> 20.
use super::integer_repair_support::view;
use super::pattern_repairs::{re, re_m};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "guarded_parameter_decrement",
    families: &["guarded_parameter_decrement"],
    needs: &["source", "name"],
    order: 223,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "guarded_parameter_decrement";

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let end = part.end.min(part.clean.len());
    let body = &part.clean[part.opening..end];
    let text = |a: usize, b: usize| body[a..b].iter().collect::<String>();
    let mut out: Vec<(Text, Text)> = vec![];
    for m in re_m(r"^[ \t]*([A-Za-z_]\w*) = ([A-Za-z_]\w*) - 1;[ \t]*\n").find_all(body).iter().take(4) {
        let (copy, parameter) = (text(m[2].unwrap(), m[3].unwrap()), text(m[4].unwrap(), m[5].unwrap()));
        let Some(guard) = re_m(&format!(r"^([ \t]*)if \({copy} != -1\) \{{")).search(body, m[1].unwrap()) else { continue };
        // a parameter of this function: stepping a global in place stores what the draft never stored
        let header = part.clean[..part.opening].iter().rposition(|&c| c == ';' || c == '}').map_or(0, |p| p + 1);
        let head: String = part.clean[header..part.opening].iter().collect();
        if !head.split(|c: char| !c.is_alphanumeric() && c != '_').any(|w| w == parameter) {
            continue;
        }
        // the parameter is not read once the copy exists
        let reads = re(&format!(r"(?<![\w.>]){parameter}\b")).find_all(&body[m[1].unwrap()..]).len();
        // but for a `p == 0` guard, which `p--` then follows
        if reads != re(&format!(r"if \({parameter} [=!]= 0\)")).find_all(&body[m[1].unwrap()..]).len() {
            continue;
        }
        let word = re(&format!(r"(?<![\w.>]){copy}\b"));
        let mut edits: Vec<(usize, usize, String)> = word.find_all(body).into_iter().filter(|u| u[0].unwrap() >= guard[0].unwrap()).map(|u| (u[0].unwrap(), u[1].unwrap(), parameter.clone())).collect();
        edits.push((m[0].unwrap(), m[1].unwrap(), String::new()));
        edits.push((guard[0].unwrap(), guard[0].unwrap(), format!("{}{parameter}--;\n", text(guard[2].unwrap(), guard[3].unwrap()))));
        let declaration = re_m(&format!(r"^[ \t]*[A-Za-z_]\w* {copy};[ \t]*\n"));
        edits.extend(declaration.search(body, 0).map(|d| (d[0].unwrap(), d[1].unwrap(), String::new())));
        edits.sort_by_key(|e| std::cmp::Reverse((e.0, e.1)));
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
        "guarded_parameter_decrement.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_parameter_counts_down() {
        let out = variants(&cs("s32 f(s32 n) {\n    s32 v;\n\n    v = n - 1;\n    if (v != -1) {\n        v -= 1;\n    }\n    return 0;\n}\n"), &cs("f"));
        assert_eq!(out[0].1.iter().collect::<String>(), "s32 f(s32 n) {\n\n    n--;\n    if (n != -1) {\n        n -= 1;\n    }\n    return 0;\n}\n");
    }
    #[test]
    fn a_global_is_not_stepped_in_place() {
        assert!(variants(&cs("s32 f(void) {\n    s32 v;\n\n    v = D_80001000 - 1;\n    if (v != -1) {\n        v -= 1;\n    }\n    return 0;\n}\n"), &cs("f")).is_empty());
    }

}
