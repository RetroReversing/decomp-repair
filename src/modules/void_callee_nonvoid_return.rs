//! Rust-only repair: retype a local `void callee(...)` prototype to `void *callee(...)`
//! (both on the current source and combined with `do { ... } while (0)` fence removal).
//!
//! Under IDO 7.1 `-O2`, a callee prototyped `void` lets `uopt` treat `$v0` as free
//! immediately after the call, allocating post-call multi-use constants/temps to `$v0`/`$v1`
//! instead of `$v1`/`$a0`. When the real callee returns a word/pointer (e.g. `void *`),
//! declaring it `void *` marks `$v0` as defined by the call so post-call constants shift up
//! by one register (`$v0 -> $v1`, `$v1 -> $a0`). Earlier search passes often insert a
//! `do { ... } while (0)` fence to shift one constant out of `$v0`; on that fenced source,
//! neither unfencing alone (15 -> 30) nor flipping `void` alone (15 -> 15) improves the
//! score, so this module emits both the standalone prototype flip and the combined
//! unfenced + prototype-flip child (15 -> 0 on `func_8029C0AC`).
use super::csource::blank;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m};
use super::scaffold_strip;
use super::{cs, escape, RustRepairMeta};
use std::collections::HashSet;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "void_callee_nonvoid_return",
    families: &["void_callee_nonvoid_return"],
    needs: &["source", "name", "header"],
    order: 96,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "void_callee_nonvoid_return";
const LIMIT: usize = 6;

fn to_string(slice: &[char]) -> String {
    slice.iter().collect()
}

fn find_void_protos(source: &[char], name: &[char], header: &[char]) -> Vec<(String, usize, usize)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let body = &clean[part.opening..part.end];
    let shared = blank(header);
    let proto_re = re_m(&format!(
        r"^[ \t]*(?:extern[ \t]+)?(void)[ \t]+({IDENT})[ \t]*\([^;{{]*\)[ \t]*;"
    ));
    let mut found: Vec<(String, usize, usize, usize)> = vec![];
    let mut seen_names: HashSet<String> = HashSet::new();
    for m in finditer(&proto_re, clean, 0, part.opening) {
        let callee_chars = group(clean, &m, 2);
        if callee_chars == name {
            continue;
        }
        let callee = to_string(callee_chars);
        if !seen_names.insert(callee.clone()) {
            continue;
        }
        let esc = to_string(&escape(callee_chars));
        if !shared.is_empty() && re(&format!(r"\b{esc}\b")).search(&shared, 0).is_some() {
            continue;
        }
        // Only consider callees actually called inside the function body; record last call offset
        // so callees closer to post-call constant materialization are tried first.
        let call_re = re(&format!(r"(?<![\w.>])\b{esc}[ \t]*\("));
        let calls = finditer(&call_re, body, 0, body.len());
        if let Some(last) = calls.last() {
            let v_start = m[2].unwrap();
            let v_end = m[3].unwrap();
            found.push((callee, v_start, v_end, last[0].unwrap()));
        }
    }
    // Prioritize callees called latest in the function body.
    found.sort_by(|a, b| b.3.cmp(&a.3));
    found.truncate(LIMIT);
    found.into_iter().map(|(c, s, e, _)| (c, s, e)).collect()
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let protos = find_void_protos(source, name, header);
    if protos.is_empty() {
        return vec![];
    }
    let unfenced = scaffold_strip::unfence(source, name).filter(|u| u != source);
    let unfenced_protos: Vec<(String, usize, usize)> = unfenced
        .as_deref()
        .map(|u| find_void_protos(u, name, header))
        .unwrap_or_default();

    let mut out = vec![];
    let mut seen: HashSet<Vec<char>> = HashSet::new();
    let mut push = |cand: Vec<char>| {
        if cand != source && seen.insert(cand.clone()) {
            out.push((cs(FAMILY), cand));
        }
    };

    for (callee, v_start, v_end) in &protos {
        let cand = edit(source, &[(*v_start, *v_end, cs("void *"))]);
        push(cand);
        if let Some(u) = unfenced.as_deref() {
            if let Some((_, us, ue)) = unfenced_protos.iter().find(|(c, _, _)| c == callee) {
                let combined = edit(u, &[(*us, *ue, cs("void *"))]);
                push(combined);
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "void_callee_nonvoid_return.variants" => {
            let hdr = a.get(2).copied().unwrap_or("");
            let v = variants(&text(a[0]), &text(a[1]), &text(hdr));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retypes_void_callee_and_combines_with_unfence() {
        let src = cs(
            "extern char D_803403F0[];\n\
void func_8028B9E0(void *p);\n\
void *SystemHeap_Malloc(s32 size);\n\
void SystemHeap_RunBlockFunc8(void *p, s32 a, s32 b, void *f);\n\
void *func_8029C0AC(void *arg0) {\n\
    if ((arg0 != NULL) || ((arg0 = SystemHeap_Malloc(0x152C)) != NULL)) {\n\
        do {\n\
            func_8028B9E0(arg0);\n\
            SystemHeap_RunBlockFunc8((u8 *)arg0 + 0xFA0, 3, 0x1A0, func_8028B9E0);\n\
            *((u8 *)arg0 + 0x14E8) = 0xFF;\n\
        } while (0);\n\
        *((u8 *)arg0 + 0x14FC) = 0xFF;\n\
    }\n\
    return arg0;\n\
}\n",
        );
        let res = variants(&src, &cs("func_8029C0AC"), &cs(""));
        assert!(res.iter().any(|(_, t)| {
            let s = to_string(t);
            s.contains("void * SystemHeap_RunBlockFunc8(") || s.contains("void *SystemHeap_RunBlockFunc8(")
        }));
        assert!(res.iter().any(|(_, t)| {
            let s = to_string(t);
            (s.contains("void * SystemHeap_RunBlockFunc8(") || s.contains("void *SystemHeap_RunBlockFunc8("))
                && !s.contains("while (0)")
        }));
    }

    #[test]
    fn skips_header_declared_callee() {
        let src = cs(
            "void helper(void *p);\n\
void func(void *p) {\n\
    helper(p);\n\
}\n",
        );
        let res = variants(&src, &cs("func"), &cs("void helper(void *p);"));
        assert!(res.is_empty());
    }
}
