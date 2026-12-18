//! Rust-only repair: extract repeated inline C++ vtable pointer loads
//! (`M2C_FIELD(*(void **)(base + OFF), ...)(*(s16 *)(*(u8 **)(base + OFF) + THUNK_OFF) + ...)`)
//! into a shared `u8 *vt;` local assigned before each virtual call.
//!
//! ```text
//!     f32 sp2C;
//!     ...
//!     M2C_FIELD(*(void **)(arg0 + 0x27C), void (**)(void *), 0x1C)(
//!         *(s16 *)(*(u8 **)(arg0 + 0x27C) + 0x18) + arg0 + 0x1A4);
//!   ->
//!     f32 sp2C;
//!     u8 *vt;
//!     ...
//!     vt = *(u8 **)(arg0 + 0x27C);
//!     M2C_FIELD(vt, void (**)(void *), 0x1C)(*(s16 *)(vt + 0x18) + arg0 + 0x1A4);
//! ```
//!
//! Why (N64 `ido-7.1 -O2 -mips2 -G 0 -non_shared -Xcpluscomm -Wab,-r4300_mul`, `func_802B3EE4` in
//! Aero Fighters Assault, score 17 -> 0):
//! Hypothesis (unconfirmed in proprietary IDO source): when an inline virtual call loads the same
//! vtable pointer `*(void **)(arg0 + 0x27C)` twice inside one call expression while a subobject
//! pointer (`arg0 + 0x1A4`) is CSE-spilled across the `jalr $t9`, IDO 7.1 `uopt` reserves an extra
//! 4-byte spill word below the CSE spill (landing the CSE spill at `0x24($sp)` with `0x20($sp)`
//! unused). Hoisting the vtable load into a local `u8 *vt;` removes that extra spill reservation,
//! gives `vt` a 4-byte local home at `0x28($sp)`, and shifts the CSE spill of `arg0 + 0x1A4` /
//! `0x364` / `0x4F8` from `0x24($sp)` to `0x20($sp)` inside the same `0x78` frame.
use std::collections::BTreeMap;

use super::aero_text::text;
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, re, IDENT};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "ido_vtable_ptr_local_extract",
    families: &[
        "ido_vtable_ptr_local_extract",
        "ido_vtable_ptr_local_extract_all",
    ],
    needs: &["source", "name"],
    order: 186,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "ido_vtable_ptr_local_extract";
const FAMILY_ALL: &str = "ido_vtable_ptr_local_extract_all";
const LIMIT_GROUPS: usize = 4;

type Edit = (usize, usize, Vec<char>);

/// Find the position right after the last top-level local declaration in the function body,
/// together with its indentation. Returns `(insert_pos, indent)`.
fn decl_insert_point(clean: &[char], body_from: usize, body_to: usize) -> Option<(usize, String)> {
    let body = text(clean, body_from, body_to);
    let mut last_decl_end: Option<usize> = None;
    let mut last_indent = String::from("    ");
    let mut offset = 0usize;

    let decl_rx = re(&format!(
        r"^(?P<ind>[ \t]+)(?:const\s+|register\s+|static\s+|unsigned\s+|signed\s+)*(?:void|char|short|int|long|float|double|s8|u8|s16|u16|s32|u32|f32|f64|M2C_UNK\d*|{IDENT})\s+\**\s*{IDENT}(?:\s*\[[^\]]*\])*\s*;\s*$"
    ));

    for line in body.split_inclusive('\n') {
        let trimmed = line.trim();
        let line_chars = line.chars().count();
        if trimmed.is_empty() {
            offset += line_chars;
            continue;
        }
        let line_no_nl = line.trim_end_matches(['\r', '\n']);
        let line_vec = cs(line_no_nl);
        if !finditer(&decl_rx, &line_vec, 0, line_vec.len()).is_empty() {
            let ind: String = line.chars().take_while(|c| *c == ' ' || *c == '\t').collect();
            if !ind.is_empty() {
                last_indent = ind;
            }
            offset += line_chars;
            last_decl_end = Some(body_from + offset);
        } else {
            break;
        }
    }

    last_decl_end.map(|pos| (pos, last_indent))
}

fn fresh_vt_name(clean: &[char], body_from: usize, body_to: usize) -> String {
    let body = text(clean, body_from, body_to);
    for cand in ["vt", "vt_0", "vt_1", "vt_2", "vt_ptr"] {
        let rx = re(&format!(r"\b{cand}\b"));
        let bvec = cs(&body);
        if finditer(&rx, &bvec, 0, bvec.len()).is_empty() {
            return cand.to_string();
        }
    }
    "__vt_local".to_string()
}

struct VcallHit {
    line_start: usize,
    line_end: usize,
    key: String, // e.g. "arg0 + 0x27C"
    rewritten: String,
}

fn find_vcall_hits(clean: &[char], body_from: usize, body_to: usize, vt_name: &str) -> Vec<VcallHit> {
    // Match a single-line statement of the form:
    //   <indent>M2C_FIELD(*(void **)(<base> + <off>), <rest_of_line>);
    // where the same `*(u8 **)(<base> + <off>)` (or `*(void **)(<base> + <off>)`) appears
    // inside the call arguments as well.
    let line_rx = re(&format!(
        r"(?m)^([ \t]*)(M2C_FIELD\(\*\((?:void|u8|s8)\s*\*\*\)\(\s*({IDENT}\s*\+\s*(?:0[xX][0-9A-Fa-f]+|\d+))\s*\)\s*,[^\n;]+;)"
    ));

    let mut hits = Vec::new();
    for m in finditer(&line_rx, clean, body_from, body_to) {
        let line_start = m[0].unwrap();
        let line_end = m[1].unwrap();
        let indent = text(clean, m[2].unwrap(), m[3].unwrap());
        let stmt = text(clean, m[4].unwrap(), m[5].unwrap());
        let key = text(clean, m[6].unwrap(), m[7].unwrap());

        let void_pat = format!("*(void **)({key})");
        let u8_pat = format!("*(u8 **)({key})");
        let s8_pat = format!("*(s8 **)({key})");

        let count = stmt.matches(&void_pat).count()
            + stmt.matches(&u8_pat).count()
            + stmt.matches(&s8_pat).count();
        if count < 2 {
            continue;
        }

        let replaced = stmt
            .replace(&void_pat, vt_name)
            .replace(&u8_pat, vt_name)
            .replace(&s8_pat, vt_name);
        let rewritten = format!("{indent}{vt_name} = *(u8 **)({key});\n{indent}{replaced}");
        hits.push(VcallHit {
            line_start,
            line_end,
            key,
            rewritten,
        });
    }
    hits
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let body_from = part.opening + 1;
    let body_to = part.end.saturating_sub(1);
    if body_from >= body_to {
        return vec![];
    }

    let Some((decl_pos, decl_indent)) = decl_insert_point(clean, body_from, body_to) else {
        return vec![];
    };

    let vt_name = fresh_vt_name(clean, body_from, body_to);
    let hits = find_vcall_hits(clean, body_from, body_to, &vt_name);
    if hits.is_empty() {
        return vec![];
    }

    // Group hits by `(base + off)` key in deterministic order of first appearance.
    let mut order: Vec<String> = Vec::new();
    let mut by_key: BTreeMap<String, Vec<&VcallHit>> = BTreeMap::new();
    for h in &hits {
        if !by_key.contains_key(&h.key) {
            order.push(h.key.clone());
        }
        by_key.entry(h.key.clone()).or_default().push(h);
    }

    let decl_line = cs(&format!("{decl_indent}u8 *{vt_name};\n"));
    let mut out: Vec<(Vec<char>, Vec<char>)> = Vec::new();

    for key in order.iter().take(LIMIT_GROUPS) {
        let group = &by_key[key];
        let mut edits: Vec<Edit> = Vec::with_capacity(group.len() + 1);
        edits.push((decl_pos, decl_pos, decl_line.clone()));
        for h in group {
            edits.push((h.line_start, h.line_end, cs(&h.rewritten)));
        }
        let cand = edit(source, &edits);
        if cand != source && !out.iter().any(|(_, c)| *c == cand) {
            out.push((cs(FAMILY), cand));
        }
    }

    if order.len() > 1 {
        let mut edits: Vec<Edit> = Vec::with_capacity(hits.len() + 1);
        edits.push((decl_pos, decl_pos, decl_line));
        for h in &hits {
            edits.push((h.line_start, h.line_end, cs(&h.rewritten)));
        }
        let cand = edit(source, &edits);
        if cand != source && !out.iter().any(|(_, c)| *c == cand) {
            out.push((cs(FAMILY_ALL), cand));
        }
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "ido_vtable_ptr_local_extract.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str, func: &str) -> Vec<(String, String)> {
        variants(&cs(src), &cs(func))
            .into_iter()
            .map(|(f, t)| (f.into_iter().collect(), t.into_iter().collect()))
            .collect()
    }

    #[test]
    fn extracts_repeated_inline_vtable_ptr_per_slot_and_all() {
        let src = "\
void func_802B3EE4(u8 *arg0, s32 arg1) {
    f32 sp74;
    f32 sp34[16];
    f32 sp30;
    f32 sp2C;

    M2C_FIELD(*(void **)(arg0 + 0x1A0), void (**)(void *, s32), 0xBC)(*(s16 *)(*(u8 **)(arg0 + 0x1A0) + 0xB8) + arg0, 0x1E);
    M2C_FIELD(*(void **)(arg0 + 0x27C), void (**)(void *), 0x1C)(*(s16 *)(*(u8 **)(arg0 + 0x27C) + 0x18) + arg0 + 0x1A4);
    M2C_FIELD(*(void **)(arg0 + 0x27C), void (**)(void *, s32), 0xA4)(*(s16 *)(*(u8 **)(arg0 + 0x27C) + 0xA0) + arg0 + 0x1A4, 1);
}
";
        let got = run(src, "func_802B3EE4");
        assert_eq!(got.len(), 3);
        assert_eq!(got[0].0, FAMILY);
        assert_eq!(got[1].0, FAMILY);
        assert_eq!(got[2].0, FAMILY_ALL);

        // Second child extracts the 0x27C vtable loads (matches func_802B3EE4 score 17 -> 0).
        assert!(got[1].1.contains("    f32 sp2C;\n    u8 *vt;\n"));
        assert!(got[1].1.contains(
            "    vt = *(u8 **)(arg0 + 0x27C);\n    M2C_FIELD(vt, void (**)(void *), 0x1C)(*(s16 *)(vt + 0x18) + arg0 + 0x1A4);"
        ));
        assert!(got[1].1.contains(
            "    vt = *(u8 **)(arg0 + 0x27C);\n    M2C_FIELD(vt, void (**)(void *, s32), 0xA4)(*(s16 *)(vt + 0xA0) + arg0 + 0x1A4, 1);"
        ));
        // Combined child extracts both 0x1A0 and 0x27C.
        assert!(got[2].1.contains("    vt = *(u8 **)(arg0 + 0x1A0);\n"));
        assert!(got[2].1.contains("    vt = *(u8 **)(arg0 + 0x27C);\n"));
    }

    #[test]
    fn skips_single_use_or_already_extracted_vtable() {
        let src = "\
void f(u8 *arg0) {
    u8 *vt;

    vt = *(u8 **)(arg0 + 0x27C);
    M2C_FIELD(vt, void (**)(void *), 0x1C)(*(s16 *)(vt + 0x18) + arg0);
}
";
        assert!(run(src, "f").is_empty());
    }
}
