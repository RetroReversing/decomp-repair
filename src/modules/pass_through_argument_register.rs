//! Rust-only repair: a callee takes one more argument than m2c saw, passed straight through from this function's own.
//!
//! The target never writes the register before the `jal`; m2c invented an unused `f32` parameter slot instead. An N64
//! tree walk on KMC GCC 2.7.2: 11 -> 0 with a rule.
use super::integer_repair_support::view;
use super::pattern_repairs::{re, re_m};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "pass_through_argument_register",
    families: &["pass_through_argument_register"],
    needs: &["source", "name"],
    order: 221,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "pass_through_argument_register";

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let end = part.end.min(part.clean.len());
    let clean = &part.clean;
    let body = &clean[part.opening..end];
    let Some(open) = clean[..part.opening].iter().rposition(|&c| c == '(') else { return vec![] };
    let list: Text = clean[open..part.opening].to_vec();
    let Some(phantom) = re(r"f32 (?:unused\w*|arg\d), ").search(&list, 0) else { return vec![] };
    let word: String = list[phantom[0].unwrap() + 4..phantom[1].unwrap() - 2].iter().collect();
    if !re(&format!(r"(?<![\w.>]){word}\b")).find_all(body).is_empty() {
        return vec![];
    }
    let arguments = list.iter().filter(|&&c| c == ',').count() + 1;
    let mut out: Vec<(Text, Text)> = vec![];
    // the call whose arguments are this function's first ones, one short
    for call in re(r"return ([A-Za-z_]\w*)\(([^()\n]*)\);").find_all(body).iter().take(4) {
        let callee: String = body[call[2].unwrap()..call[3].unwrap()].iter().collect();
        let passed: String = body[call[4].unwrap()..call[5].unwrap()].iter().collect();
        let position = passed.split(',').count();
        if position >= 4 || arguments > 6 {
            continue;
        }
        for kind in ["s16 *", "s32 ", "void *"] {
            let new = format!("arg{position}_passed");
            // the new parameter takes the register after the call's last one; the phantom slot goes
            let kept: String = list.iter().collect::<String>().replacen(&format!("f32 {word}, "), "", 1);
            let mut pieces: Vec<String> = kept.trim_end().trim_end_matches('{').trim_end().trim_start_matches('(').trim_end_matches(')').split(", ").map(String::from).collect();
            if position > pieces.len() {
                continue;
            }
            // a parameter nothing reads already sits in that register
            let idle = pieces.get(position).and_then(|p| p.rsplit([' ', '*']).next()).filter(|n| n.chars().all(|c| c.is_alphanumeric() || c == '_')).is_some_and(|n| re(&format!(r"(?<![\w.>]){n}\b")).find_all(body).is_empty());
            let mut variants = vec![(new.clone(), false)];
            if idle {
                variants.push((pieces[position].rsplit([' ', '*']).next().unwrap_or("").to_string(), true));
            }
            for (new, replaces) in variants {
            let mut pieces = pieces.clone();
            if replaces {
                pieces[position] = format!("{kind}{new}");
            } else {
                pieces.insert(position, format!("{kind}{new}"));
            }
            let header = format!("({}) ", pieces.join(", "));
            let mut child = source.to_vec();
            child.splice(part.opening + call[5].unwrap()..part.opening + call[5].unwrap(), format!(", {new}").chars());
            child.splice(open..part.opening, header.chars());
            // a prototype of the callee gains the parameter too
            let prototype = re_m(&format!(r"^[^\n=(]*\b{callee}\(([^()\n]*)\);"));
            if let Some(p) = prototype.search(&clean[..open], 0) {
                let formals: String = clean[p[2].unwrap()..p[3].unwrap()].iter().collect();
                if formals.split(',').count() == position && formals != "void" {
                    child.splice(p[3].unwrap()..p[3].unwrap(), format!(", {}", kind.trim_end()).chars());
                }
            }
            out.push((cs(FAMILY), child));
            }
        }
    }
    out.truncate(12);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "pass_through_argument_register.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_parameter_passes_through() {
        let out = variants(&cs("s32 g(void *, s16);\ns32 f(void *a, s16 b, f32 unused_parameter, s32 c) {\n    return g(a, b);\n}\n"), &cs("f"));
        assert_eq!(out[0].1.iter().collect::<String>(), "s32 g(void *, s16, s16 *);\ns32 f(void *a, s16 b, s16 *arg2_passed, s32 c) {\n    return g(a, b, arg2_passed);\n}\n");
    }

    #[test]
    fn an_array_parameter_is_not_a_name() {
        // `arg2[]` in a pattern is an unclosed class, which panicked
        let src = cs("s32 g(s32);\ns32 f(s32 arg0, f32 arg1, s32 arg2[]) {\n    return g(arg0);\n}\n");
        variants(&src, &cs("f"));
    }
}
