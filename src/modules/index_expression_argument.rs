//! Rust-only repair: the index another argument multiplies, appended as a further argument of the callee.
//!
//! The target loads it straight into the next argument register; the callee's own definition ignores it, so its matched
//! prototype is shorter. An N64 animation setter on SN GCC 2.7.2.
use super::integer_repair_support::view;
use super::pattern_repairs::{re, re_m};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "index_expression_argument",
    families: &["index_expression_argument"],
    needs: &["source", "name", "asm"],
    order: 209,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "index_expression_argument";

/// The `)` closing the `(` at `open`.
fn closing(text: &[char], open: usize) -> Option<usize> {
    let mut depth = 0;
    for (i, &c) in text.iter().enumerate().skip(open) {
        match c {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
    }
    None
}

/// `unguarded`, without the children that pass a call an argument the target never sets (`call_slots::gains_fit`).
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let mut out = unguarded(source, name);
    out.retain(|(_, child)| super::call_slots::gains_fit(source, child, name, asm));
    out
}

fn unguarded(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let end = part.end.min(part.clean.len());
    let head = &part.clean[..part.opening];
    let body = &part.clean[part.opening..end];
    let mut out: Vec<(Text, Text)> = vec![];
    for proto in re_m(r"^[ \t]*(?:[A-Za-z_]\w*[ \t]+\**)+([A-Za-z_]\w*)\s*\(([^()]*)\)\s*;").find_all(head) {
        let callee: String = head[proto[2].unwrap()..proto[3].unwrap()].iter().collect();
        let formals: String = head[proto[4].unwrap()..proto[5].unwrap()].iter().collect();
        if formals.split(',').count() >= 4 || formals.trim() == "void" || formals.contains("...") {
            continue;
        }
        // (close paren, the index expression) of each call
        let mut calls: Vec<(usize, String)> = vec![];
        for m in re(&format!(r"(?<![\w.>]){callee}\s*\(")).find_all(body) {
            let open = m[1].unwrap() - 1;
            let Some(close) = closing(body, open) else { continue };
            let arguments: Text = body[open + 1..close].to_vec();
            let index = re(r"\(M2C_FIELD\(").find_all(&arguments).into_iter().find_map(|f| {
                let at = f[0].unwrap() + 1 + "M2C_FIELD".len();
                let stop = closing(&arguments, at)?;
                let scaled: String = arguments[stop + 1..].iter().take(3).collect();
                (scaled == " * " || scaled == " <<").then(|| arguments[f[0].unwrap() + 1..=stop].iter().collect::<String>())
            });
            match index {
                Some(index) => calls.push((close, index)),
                None => {
                    calls.clear();
                    break;
                }
            }
        }
        if calls.is_empty() {
            continue;
        }
        let mut child = source.to_vec();
        for (close, index) in calls.iter().rev() {
            let at = part.opening + close;
            child.splice(at..at, format!(", {index}").chars());
        }
        child.splice(proto[5].unwrap()..proto[5].unwrap(), ", s32".chars());
        out.push((cs(FAMILY), child));
    }
    out.truncate(8);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "index_expression_argument.variants" => Some(list(&variants(&text(a[0]), &text(a[1]), &text(a.get(2).copied().unwrap_or(""))), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_index_follows() {
        let out = variants(&cs("void g(void *, s32);\nvoid f(void *a) {\n    g(a, M2C_FIELD(((M2C_FIELD(a, s32 *, 0x2C) * 4) + a), s32 *, 0x1C));\n}\n"), &cs("f"), &[]);
        assert_eq!(out[0].1.iter().collect::<String>(), "void g(void *, s32, s32);\nvoid f(void *a) {\n    g(a, M2C_FIELD(((M2C_FIELD(a, s32 *, 0x2C) * 4) + a), s32 *, 0x1C), M2C_FIELD(a, s32 *, 0x2C));\n}\n");
    }
}
