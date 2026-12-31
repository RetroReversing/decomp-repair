//! `captured_repairs`' call arity (a callee's last two or three simple arguments taken off with its prototype's), with
//! the target's listing: offered only where the target shows those are no arguments (`call_slots`). It was offered
//! from the source alone, and dropped the `1` a target puts in `$a2`.
use super::{captured_repairs, cs, RustRepairMeta};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "captured_call_arity",
    families: &["call_arity"],
    needs: &["source", "name", "asm"],
    order: 1000,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

/// `variants(source, name, asm)`.
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let mut found = captured_repairs::variants(source, name);
    found.retain(|(family, child)| *family == cs("call_arity") && super::call_slots::keeps(source, child, name, asm));
    found
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "captured_call_arity.variants" => {
            let found = variants(&text(a[0]), &text(a[1]), &text(a.get(2).copied().unwrap_or("")));
            Some(list(&found, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "s32 g(void *, s32, s32, void *);\nvoid f(void *arg0) {\n    g(arg0, 1, 1, arg0);\n}\n";

    #[test]
    fn keeps_a_constant_the_target_sets_and_drops_a_register_it_does_not() {
        let asm = cs("or $a3, $a0, $zero\n jal h\n nop\n or $a0, $s0, $zero\n addiu $a1, $zero, 0x1\n jal g\n addiu $a2, $zero, 0x1\n");
        assert!(variants(&cs(SOURCE), &cs("f"), &asm).is_empty(), "$a0 was lost with the call before");
        let asm = cs("jal h\n nop\n addiu $a1, $zero, 0x1\n jal g\n or $a0, $s0, $zero\n");
        let found = variants(&cs(SOURCE), &cs("f"), &asm);
        assert!(found.iter().any(|v| v.1.iter().collect::<String>().replace(' ', "").contains("g(arg0,1);")), "{found:?}");
    }
}
