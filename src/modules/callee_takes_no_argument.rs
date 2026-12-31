//! Rust-only repair: m2c's literal argument of a callee that takes none, dropped with its prototype.
//!
//! `$a0` at the call holds the join's value a branch delay slot put there, so m2c writes `f(8)`; the slot is empty in the
//! target. A 54-instruction N64 handler: 200 -> 0 with `void f(void);` and `f();`.
use super::integer_repair_support::view;
use super::pattern_repairs::{re, re_m};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "callee_takes_no_argument",
    families: &["callee_takes_no_argument"],
    needs: &["source", "name", "asm"],
    order: 181,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "callee_takes_no_argument";

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let mut out = vec![];
    let head = &part.clean[..part.opening];
    let end = part.end.min(part.clean.len());
    for proto in re_m(r"^[ \t]*(?:[A-Za-z_]\w*[ \t]+\**)+([A-Za-z_]\w*)\s*\(\s*(?:s32|M2C_UNK|int|u32)(?:\s+\w+)?\s*\)\s*;").find_all(head) {
        let callee: String = head[proto[2].unwrap()..proto[3].unwrap()].iter().collect();
        let body = &part.clean[part.opening..end];
        let calls = re(&format!(r"(?<![\w.>]){callee}\s*\(\s*(-?(?:0[xX][0-9A-Fa-f]+|\d+))\s*\)")).find_all(body);
        // a call the listing sets `$a0` for passes it; without a listing nothing says the slot is empty
        let listed = super::call_arity_from_registers::calls(asm);
        let mut sites = listed.iter().filter(|c| c.0 == callee).peekable();
        if calls.is_empty() || sites.peek().is_none() || sites.any(|c| c.1[0].is_some()) {
            continue;
        }
        let whole: String = head[proto[0].unwrap()..proto[1].unwrap()].iter().collect();
        let Some(open) = whole.find('(') else { continue };
        for call in calls.iter().take(4) {
            let mut child = source.to_vec();
            let (a, b) = (part.opening + call[2].unwrap(), part.opening + call[3].unwrap());
            child.splice(a..b, std::iter::empty());
            let from = proto[0].unwrap() + whole[..open].chars().count() + 1;
            let to = proto[0].unwrap() + whole[..whole.rfind(')').unwrap_or(open)].chars().count();
            child.splice(from..to, "void".chars());
            out.push((cs(FAMILY), child));
        }
    }
    out.truncate(8);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "callee_takes_no_argument.variants" => {
            let (source, name, asm) = (text(a[0]), text(a[1]), text(a.get(2).copied().unwrap_or("")));
            let mut v = variants(&source, &name, &asm);
            v.retain(|(_, child)| super::call_slots::keeps(&source, child, &name, &asm));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_argument_and_the_formal_go() {
        let out = variants(&cs("void g(s32);\nvoid f(void) {\n    g(8);\n}\n"), &cs("f"), &cs("jal g\nnop\n"));
        assert_eq!(out[0].1.iter().collect::<String>(), "void g(void);\nvoid f(void) {\n    g();\n}\n");
    }

    #[test]
    fn an_argument_the_listing_sets_stays() {
        let source = cs("void g(s32);\nvoid f(void) {\n    g(8);\n}\n");
        assert!(variants(&source, &cs("f"), &cs("jal g\naddiu $a0, $zero, 8\n")).is_empty());
        assert!(variants(&source, &cs("f"), &cs("")).is_empty());
    }
}
