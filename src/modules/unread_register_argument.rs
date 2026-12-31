//! Rust-only repair: one more argument at every call of a callee, and in its prototype.
//!
//! The caller's source passed a value the callee's own definition ignores, so the matched prototype is shorter and m2c
//! drops it. The target sets the next argument register before each call. An N64 function on SN GCC 2.7.2: 660 -> 145.
use super::integer_repair_support::view;
use super::pattern_repairs::{re, re_m};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "unread_register_argument",
    families: &["unread_register_argument"],
    needs: &["source", "name", "asm"],
    order: 193,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "unread_register_argument";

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
    let locals: Vec<String> = re_m(r"^[ \t]+(?:s32|u32|s16|u16|s8|u8) ([A-Za-z_]\w*);")
        .find_all(body)
        .iter()
        .map(|m| body[m[2].unwrap()..m[3].unwrap()].iter().collect())
        .collect();
    let mut out: Vec<(Text, Text)> = vec![];
    for proto in re_m(r"^[ \t]*(?:[A-Za-z_]\w*[ \t]+\**)+([A-Za-z_]\w*)\s*\(([^()]*)\)\s*;").find_all(head) {
        let callee: String = head[proto[2].unwrap()..proto[3].unwrap()].iter().collect();
        let formals: String = head[proto[4].unwrap()..proto[5].unwrap()].iter().collect();
        let count = formals.split(',').count();
        if count >= 4 || formals.trim() == "void" || formals.contains("...") || formals.contains("f32") {
            continue;
        }
        // calls with simple arguments, all of them
        let calls = re(&format!(r"(?<![\w.>]){callee}\s*\(((?:[^()\n]|\((?:[^()\n]|\([^()\n]*\))*\))*)\);")).find_all(body);
        if calls.len() < 2 {
            continue;
        }
        for local in &locals {
            // a value the function holds: set before the first call
            if re(&format!(r"(?<![\w.>]){local} = ")).find_all(&body[..calls[0][0].unwrap()]).is_empty() {
                continue;
            }
            let mut child = source.to_vec();
            for call in calls.iter().rev() {
                let at = part.opening + call[3].unwrap();
                child.splice(at..at, format!(", {local}").chars());
            }
            let at = proto[5].unwrap();
            child.splice(at..at, ", s32".chars());
            out.push((cs(FAMILY), child));
        }
    }
    out.truncate(16);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "unread_register_argument.variants" => Some(list(&variants(&text(a[0]), &text(a[1]), &text(a.get(2).copied().unwrap_or(""))), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_call_and_the_prototype_widen() {
        let out = variants(&cs("void g(void *, s32);\nvoid f(void) {\n    s32 n;\n\n    n = 1;\n    g(a, 2);\n    g(b, 2);\n}\n"), &cs("f"), &[]);
        assert_eq!(out[0].1.iter().collect::<String>(), "void g(void *, s32, s32);\nvoid f(void) {\n    s32 n;\n\n    n = 1;\n    g(a, 2, n);\n    g(b, 2, n);\n}\n");
    }
}
