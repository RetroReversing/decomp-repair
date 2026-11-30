//! Rust-only repair: pack two scalar loop-tracking locals (`best`, `best_val`) into a local
//! 8-byte stack struct `struct { T1 a; T2 b; } __pair;` when target keeps them at `0($sp)`/`4($sp)`.
//!
//! Matches `func_80027020`, `func_800270AC`, and `func_8002710C` where GCC 2.7.2 puts a local
//! 8-byte (or 16-byte) struct on the stack while still scheduling `sw` into the `beqz` delay slot.
use super::integer_repair_support::{view, IDENT};
use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "local_pair_struct_stack",
    families: &["local_pair_struct_stack"],
    needs: &["source", "name", "asm"],
    order: 98,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "local_pair_struct_stack";

fn to_string(slice: &[char]) -> String {
    slice.iter().collect()
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let asm_str = to_string(asm);
    if !asm_str.is_empty() && !(asm_str.contains("0x0($sp)") && asm_str.contains("0x4($sp)")) {
        return vec![];
    }
    let clean = &part.clean;
    let body = to_string(&clean[part.opening..part.end]);
    if body.contains("__pair") {
        return vec![];
    }
    let mut out = vec![];
    let mut seen = std::collections::HashSet::new();
    let mut push = |cand: Vec<char>| {
        if cand != source && seen.insert(cand.clone()) {
            out.push((cs(FAMILY), cand));
        }
    };

    // Find two adjacent scalar/pointer declarations: `T1 a = INIT1; T2 b = INIT2;`
    let pair_re = re(&format!(
        r"(void\s*\*|s32|u32|{IDENT}\s*\*)\s*({IDENT})\s*=\s*([^;\n]+);\s*(s32|u32|void\s*\*)\s*({IDENT})\s*=\s*([^;\n]+);"
    ));
    for m in finditer(&pair_re, clean, part.opening, part.end) {
        let t1 = to_string(group(clean, &m, 1)).trim().to_string();
        let v1 = to_string(group(clean, &m, 2));
        let init1 = to_string(group(clean, &m, 3)).trim().to_string();
        let t2 = to_string(group(clean, &m, 4)).trim().to_string();
        let v2 = to_string(group(clean, &m, 5));
        let init2 = to_string(group(clean, &m, 6)).trim().to_string();
        if v1 == v2 {
            continue;
        }
        let tail = to_string(&source[m[1].unwrap()..part.end]);
        let r1 = re(&format!(r"\b{v1}\b"));
        let r2 = re(&format!(r"\b{v2}\b"));
        let tail_chars = cs(&tail);
        if finditer(&r1, &tail_chars, 0, tail_chars.len()).is_empty()
            || finditer(&r2, &tail_chars, 0, tail_chars.len()).is_empty()
        {
            continue;
        }
        let mut new_tail = tail;
        new_tail = replace_word(&new_tail, &v1, "__pair.a");
        new_tail = replace_word(&new_tail, &v2, "__pair.b");

        for pad in ["", " u32 pad[2];"] {
            let mut cand = String::new();
            cand.push_str(&to_string(&source[..m[0].unwrap()]));
            cand.push_str(&format!(
                "struct {{ {t1} a; {t2} b;{pad} }} __pair; __pair.a = {init1}; __pair.b = {init2};"
            ));
            cand.push_str(&new_tail);
            cand.push_str(&to_string(&source[part.end..]));
            push(cs(&cand));
        }
    }

    out
}

fn replace_word(text: &str, word: &str, repl: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let bytes = text.as_bytes();
    let wb = word.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if i + wb.len() <= bytes.len() && &bytes[i..i + wb.len()] == wb {
            let prev_ok = i == 0 || !(bytes[i - 1].is_ascii_alphanumeric() || bytes[i - 1] == b'_');
            let next_ok = i + wb.len() == bytes.len()
                || !(bytes[i + wb.len()].is_ascii_alphanumeric() || bytes[i + wb.len()] == b'_');
            if prev_ok && next_ok {
                out.push_str(repl);
                i += wb.len();
                continue;
            }
        }
        out.push(bytes[i] as char);
        i += 1;
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "local_pair_struct_stack.variants" => {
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
    fn packs_best_tracker_pair_into_local_struct() {
        let src = cs(
            "void *func(void *p) {\n    void *best = NULL;\n    u32 best_val = 0;\n    if (p) { best = p; best_val = 1; }\n    return best;\n}\n",
        );
        let asm = cs("sw $zero, 0x0($sp)\nsw $v0, 0x4($sp)\n");
        let res = variants(&src, &cs("func"), &asm);
        assert!(res.iter().any(|(_, t)| {
            let s = to_string(t);
            s.contains("__pair.a = NULL;") && s.contains("return __pair.a;")
        }));
    }
}
