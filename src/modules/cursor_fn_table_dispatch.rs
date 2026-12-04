//! Rust-only repair: load function pointer from a table via `*arg1` before advancing `*arg1`
//! and calling it (`jalr`).
//!
//! Matches `func_8001EAE8`: `s32 *p = *arg1; Fn fn = D_800585E0[*(u16 *)p]; *arg1 = p + 1; fn(arg0, arg1);`.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "cursor_fn_table_dispatch",
    families: &["cursor_fn_table_dispatch"],
    needs: &["source", "name", "asm"],
    order: 92,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "cursor_fn_table_dispatch";

fn to_string(slice: &[char]) -> String {
    slice.iter().collect()
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let asm_str = to_string(asm);
    if !asm_str.is_empty() && !asm_str.contains("jalr") {
        return vec![];
    }
    let clean = &part.clean;
    let mut out = vec![];
    let mut seen = std::collections::HashSet::new();
    let mut push = |cand: Vec<char>| {
        if cand != source && seen.insert(cand.clone()) {
            out.push((cs(FAMILY), cand));
        }
    };

    // Match `*arg = p + 1; table[*(u16 *)p](...);` or `*arg += 1; table[idx](...);`
    let adv_then_call = re(&format!(
        r"(\*{IDENT}\s*=\s*(?:\(s8\s*\*\)\s*)?{IDENT}\s*\+\s*(?:1|4)\s*;)\s*({IDENT}\s*\[[^\]]+\])\s*(\([^;]*\)\s*;)"
    ));
    for m in finditer(&adv_then_call, clean, part.opening, part.end) {
        let adv = to_string(group(clean, &m, 1));
        let callee = to_string(group(clean, &m, 2));
        let args = to_string(group(clean, &m, 3));
        let repl = cs(&format!(
            "{{ __typeof__({callee}) __fn = {callee}; {adv} __fn{args} }}"
        ));
        push(edit(source, &[(m[0].unwrap(), m[1].unwrap(), repl)]));
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "cursor_fn_table_dispatch.variants" => {
            let asm = if a.len() > 2 { text(a[2]) } else { vec![] };
            let v = variants(&text(a[0]), &text(a[1]), &asm);
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hoists_fn_table_lookup_before_cursor_advance() {
        let src = cs(
            "s32 func(void *arg0, s32 **arg1) {\n    s32 *p = *arg1;\n    *arg1 = p + 1;\n    D_800585E0[*(u16 *)p](arg0, arg1);\n    return 0;\n}\n",
        );
        let asm = cs("lhu $v0, 0($v1)\njalr $v0\nsw $v1, 0($a1)\n");
        let res = variants(&src, &cs("func"), &asm);
        assert!(res.iter().any(|(_, t)| to_string(t).contains("__fn = D_800585E0[*(u16 *)p];")));
    }
}
