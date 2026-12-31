//! Rust-only repair: a literal 0 argument of a callee written as an `s16` local set to 0 first in the body.
//!
//! The target hoists the sign extension of the loop counter's zero register and stores that at every call, which
//! `s16 z; z = 0;` before the first branch gives and a literal does not: a 295-instruction N64 text drawer (SN GCC
//! 2.7.2 -O2), 958 -> 0.
use super::integer_repair_support::view;
use super::pattern_repairs::{re, re_m};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "zero_local_argument",
    families: &["zero_local_argument"],
    needs: &["source", "name"],
    order: 177,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "zero_local_argument";

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let end = part.end.min(part.clean.len());
    let body = &part.clean[part.opening..end];
    // per callee and argument position: every site passing a literal 0 there
    let mut slots: Vec<(String, usize, Vec<usize>)> = vec![];
    for m in re(r"(?<![\w.>])([A-Za-z_]\w*)\s*\(").find_all(body) {
        let callee: String = body[m[2].unwrap()..m[3].unwrap()].iter().collect();
        if ["if", "while", "for", "switch", "return", "sizeof"].contains(&callee.as_str()) || callee.starts_with("M2C_") {
            continue;
        }
        let open = m[1].unwrap() - 1;
        let Some(close) = super::pattern_repairs::close_paren(body, open) else { continue };
        let inside = &body[open + 1..close.saturating_sub(1)];
        for (position, (a, b)) in super::integer_repair_support::split_args(inside).into_iter().enumerate() {
            if inside[a..b].iter().collect::<String>().trim() != "0" {
                continue;
            }
            let at = part.opening + open + 1 + a + inside[a..b].iter().position(|&c| c == '0').unwrap_or(0);
            match slots.iter_mut().find(|s| s.0 == callee && s.1 == position) {
                Some(slot) => slot.2.push(at),
                None => slots.push((callee.clone(), position, vec![at])),
            }
        }
    }
    let mut local = "zero".to_string();
    while body.iter().collect::<String>().contains(&local) {
        local.push('z');
    }
    // the first statement: after the declarations
    let declaration = re_m(r"^[ \t]*[A-Za-z_]\w*[ \t]+\**[ \t]*[A-Za-z_]\w*[ \t]*(?:\[[^\];]*\])?[ \t]*;[ \t]*\n");
    let after = declaration.find_all(body).iter().filter(|m| {
        // `goto done;` and `return x;` read as declarations: the zero set after one would never run
        let line = body[m[0].unwrap()..m[1].unwrap()].iter().collect::<String>();
        !["return", "goto"].contains(&line.split_whitespace().next().unwrap_or(""))
    }).map(|m| m[1].unwrap()).last();
    let after = part.opening + after.unwrap_or(2);
    let mut out = vec![];
    for (_, _, sites) in slots.into_iter().take(8) {
        let mut child = source.to_vec();
        for &at in sites.iter().rev() {
            child.splice(at..at + 1, local.chars());
        }
        child.splice(after..after, format!("    {local} = 0;\n").chars());
        child.splice(part.opening + 2..part.opening + 2, format!("    s16 {local};\n").chars());
        out.push((cs(FAMILY), child));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "zero_local_argument.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_macros_offset_is_no_argument_and_a_goto_is_no_declaration() {
        assert!(variants(&cs("void f(s32 a) {\n    s32 i;\n\n    i = M2C_FIELD(a, s32 *, 0);\n}\n"), &cs("f")).is_empty());
        let out = variants(&cs("void f(s32 a) {\n    s32 i;\n\n    if (a) {\n        goto end;\n    }\n    g(0);\nend:\n    return;\n}\n"), &cs("f"));
        let text: String = out[0].1.iter().collect();
        assert!(text.contains("s32 i;\n    zero = 0;\n"), "{text}");
    }

    #[test]
    fn the_zero_is_set_first() {
        let out = variants(&cs("void f(s32 a) {\n    s32 i;\n\n    g(a, 0);\n    g(i, 0);\n}\n"), &cs("f"));
        let text: String = out[0].1.iter().collect();
        assert!(text.contains("s16 zero;") && text.contains("zero = 0;\n") && text.contains("g(a, zero);") && text.contains("g(i, zero);"), "{text}");
    }
}
