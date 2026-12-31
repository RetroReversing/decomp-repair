//! Rust-only repair: introduce a local alias for a `void *` parameter dereferenced in a loop.
//!
//! When a function takes `void *arg0`, passes `arg0` to a helper, and also indexes `arg0` via
//! `M2C_FIELD(arg0, ...)` or a cast, GCC 2.7.2 often keeps a separate callee-saved copy of the
//! typed local (`hdr = arg0;`).
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "param_void_ptr_alias_local",
    families: &["param_void_ptr_alias_local"],
    needs: &["source", "name", "asm"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "param_void_ptr_alias_local";

fn to_string(slice: &[char]) -> String {
    slice.iter().collect()
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    // a global declared above is read into its copy at the top, so no call may come before a use of it
    let Some(list) = re(r"\(([^()]*)\)\s*$").search(&clean[..part.opening], 0) else { return vec![] };
    let (hdr_start, hdr_end) = (list[2].unwrap(), list[3].unwrap());
    let body_str = to_string(&clean[part.opening..part.end]);
    if body_str.contains("__repair_hdr_") {
        return vec![];
    }

    let param_re = re(&format!(r"\bvoid\s*\*\s*({IDENT})\b"));
    let mut out = vec![];
    let mut seen = std::collections::HashSet::new();
    let mut push = |cand: Vec<char>| {
        if cand != source && seen.insert(cand.clone()) {
            out.push((cs(FAMILY), cand));
        }
    };

    let call = re(r"(?<![\w.>])(?!(?:M2C_FIELD|M2C_BITWISE|sizeof|if|while|for|switch|return)\b)[A-Za-z_]\w*\s*\(|\)\(");
    let calls: Vec<usize> = finditer(&call, clean, part.opening, part.end).iter().map(|c| c[0].unwrap()).collect();
    let jumps = re(r"\b(?:while|for|do|goto)\b").search(&clean[part.opening..part.end], 0).is_some();
    let global_re = re(&format!(r"(?m)^(?:extern\s+)?void\s*\*\s*({IDENT})\s*;"));
    let params: Vec<_> = finditer(&param_re, clean, hdr_start, hdr_end).into_iter().map(|m| (m, false)).collect();
    let globals = finditer(&global_re, clean, 0, part.opening).into_iter().map(|m| (m, true));
    for (m, global) in params.into_iter().chain(globals) {
        let p = to_string(group(clean, &m, 1));
        // one given another value, or whose address is taken, is not its copy from then on
        let changed = re(&format!(r"(?<![\w.>]){p}\s*(?:\+\+|--|(?:[-+*/%&|^]|<<|>>)?=(?!=))|(?:\+\+|--)\s*{p}\b|(?<![\w)\]])\s*(?&)\s*{p}\b"));
        if changed.search(&clean[part.opening..part.end], 0).is_some() {
            continue;
        }
        if !body_str.contains(&format!("M2C_FIELD({p},")) && !body_str.contains(&format!("(s8 *){p}")) {
            continue;
        }
        let alias = format!("__repair_hdr_{p}");
        let insert_pos = part.opening + 1;
        let decl = format!("\n    void *{alias} = {p};");
        // Replace `M2C_FIELD(p,` in the body with `M2C_FIELD(alias,`
        let mut edits: Vec<(usize, usize, Vec<char>)> = vec![(insert_pos, insert_pos, cs(&decl))];
        let use_re = re(&format!(r"M2C_FIELD\(\s*{p}\s*,"));
        let mut replaced = 0usize;
        for um in finditer(&use_re, clean, part.opening, part.end) {
            edits.push((um[0].unwrap(), um[1].unwrap(), cs(&format!("M2C_FIELD({alias},"))));
            replaced += 1;
        }
        let last = finditer(&re(&format!(r"(?<![\w.>]){p}\b")), clean, part.opening, part.end).last().map_or(0, |u| u[0].unwrap());
        if global && calls.iter().any(|&at| jumps || at < last) && !read_once_first(asm, &p) {
            continue;
        }
        if replaced > 0 {
            push(edit(source, &edits));
        }
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "param_void_ptr_alias_local.variants" => {
            let v = variants(&text(a[0]), &text(a[1]), &if a.len() > 2 { text(a[2]) } else { vec![] });
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

/// Whether the listing loads `global` once, before its first call: what it reads after a call is that first value.
fn read_once_first(asm: &[char], global: &str) -> bool {
    let text: String = asm.iter().collect();
    let (load, named) = (format!("%lo({global})("), format!("({global})"));
    let (mut loads, mut called) = (0, false);
    for line in text.lines() {
        let code = line.rsplit("*/").next().unwrap_or("").trim();
        let op = code.split_whitespace().next().unwrap_or("");
        if op == "jal" || op == "jalr" {
            called = true;
        } else if code.contains(&named) && op != "lui" {
            // another use of the address could read it again
            if called || op != "lw" || !code.contains(&load) {
                return false;
            }
            loads += 1;
        }
    }
    loads == 1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aliases_void_ptr_param() {
        let src = cs("s32 func(void *arg0) {\n    return M2C_FIELD(arg0, s32 *, 4);\n}\n");
        let res = variants(&src, &cs("func"), &[]);
        assert!(res.iter().any(|(_, t)| to_string(t).contains("void *__repair_hdr_arg0 = arg0;") && to_string(t).contains("M2C_FIELD(__repair_hdr_arg0,")));
    }

    #[test]
    fn a_global_is_copied_only_where_no_call_comes_before_a_use() {
        let kept = cs("extern void *D_1;\nvoid f(void) {\n    M2C_FIELD(D_1, s32 *, 4) = 1;\n    g();\n}\n");
        assert_eq!(variants(&kept, &cs("f"), &[]).len(), 1);
        let src = cs("extern void *D_1;\nvoid f(void) {\n    g();\n    M2C_FIELD(D_1, s32 *, 4) = 1;\n}\n");
        assert!(variants(&src, &cs("f"), &[]).is_empty());
    }
    #[test]
    fn a_global_the_listing_reads_once_before_its_calls_is_copied() {
        let src = cs("extern void *D_1;\nvoid f(void) {\n    g();\n    M2C_FIELD(D_1, s32 *, 4) = 1;\n}\n");
        let made = |asm: &str| variants(&src, &cs("f"), &cs(asm)).len();
        assert_eq!(made("lui $s0, %hi(D_1)\nlw $s0, %lo(D_1)($s0)\njal g\nnop\nsw $v0, 4($s0)\n"), 1);
        assert_eq!(made("jal g\nnop\nlui $v0, %hi(D_1)\nlw $v0, %lo(D_1)($v0)\n"), 0);
        assert_eq!(made("lw $s0, %lo(D_1)($s0)\njal g\nnop\nlw $v0, %lo(D_1)($v0)\n"), 0);
    }

}
