//! Rust-only repair: fold m2c scaled-4-byte offset/pointer spill locals on `extern char[]`
//! tables into typed `extern char *SYM[];` array indexing (`SYM[idx]`).
//!
//! When a function indexes one or more pointer/word tables by the same index, m2c emits:
//! ```c
//! extern char D_A[];
//! extern char D_B[];
//! ...
//! s32 sp34;
//! s32 temp_t2;
//! s32 **temp_v1;
//! s32 **sp30;
//! ...
//! temp_t2 = idx * 4;
//! temp_v1 = temp_t2 + D_A;
//! sp30 = temp_v1;
//! sp34 = temp_t2;
//! use(*temp_v1, *temp_v1);
//! use(*((s32 *)((s8 *)D_B + sp34)));
//! ```
//! Under IDO 5.3/7.1 `-O2`, those extra locals inflate the stack frame (`0x50` or `0x48` vs
//! target `0x40`) even though IDO's own CSE spills `&D_A[idx]` and `idx * 4` automatically.
//! Promoting the tables to `extern char *D_...[];`, rewriting every dereference to `D_...[idx]`,
//! and removing the dead scaled-offset and spill locals lets IDO emit the exact target frame.
//!
//! Case: `aero-fighters-assaul` `func_8028F07C` (IDO 5.3 -O2, 187 insns): saved best score 5
//! (frame `0x50`) -> 0 (frame `0x40`) in one step.

use super::aero_text::text;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m};
use super::{cs, RustRepairMeta};
use std::collections::{BTreeMap, HashMap, HashSet};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "scaled_table_spill_fold",
    families: &["scaled_table_spill_fold"],
    needs: &["source", "name"],
    order: 87,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "scaled_table_spill_fold";

fn to_string(slice: &[char]) -> String {
    slice.iter().collect()
}

fn count_ident(clean: &[char], from: usize, to: usize, ident: &str) -> usize {
    finditer(&re(&format!(r"\b{ident}\b")), clean, from, to).len()
}

fn count_writes(clean: &[char], from: usize, to: usize, ident: &str) -> usize {
    let pat = re(&format!(
        r"(?<![\w.>*])\b{ident}\s*(?:=(?!=)|\+=|-=|\*=|/=|%=|&=|\|=|\^=|<<=|>>=|\+\+|--)|(?:\+\+|--)\s*{ident}\b|(?&)\s*{ident}\b"
    ));
    finditer(&pat, clean, from, to).len()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let body_start = part.opening + 1;
    let body_end = part.end;

    // 1. Collect `extern char/s8/u8 SYM[];` declarations before the function.
    let ext_re = re(&format!(
        r"\bextern\s+(?:const\s+)?(char|s8|u8)\s+({IDENT})\s*\[\s*\]\s*;"
    ));
    let mut externs: HashMap<String, (usize, usize, String)> = HashMap::new();
    for m in finditer(&ext_re, clean, 0, part.opening) {
        let ty = to_string(group(clean, &m, 1));
        let sym = to_string(group(clean, &m, 2));
        externs.insert(sym, (m[0].unwrap(), m[1].unwrap(), ty));
    }
    if externs.is_empty() {
        return vec![];
    }

    let mut out = vec![];
    let mut seen: HashSet<Vec<char>> = HashSet::new();

    // 2. Find single-assignment scaled-4-byte offset locals: `off = idx * 4;` or `off = idx << 2;`
    let scale_re = re_m(&format!(
        r"^[ \t]*({IDENT})\s*=\s*(?:\(\s*)?({IDENT})(?:\s*\))?\s*(?:\*\s*4|<<\s*2)\s*;[ \t]*\n"
    ));
    for sm in finditer(&scale_re, clean, body_start, body_end) {
        let off = to_string(group(clean, &sm, 1));
        let idx = to_string(group(clean, &sm, 2));
        if off == idx || count_writes(clean, body_start, body_end, &off) != 1 {
            continue;
        }
        // `idx` must not be modified after `off = idx * 4;`.
        if count_writes(clean, sm[1].unwrap(), body_end, &idx) != 0 {
            continue;
        }

        let mut edits: Vec<(usize, usize, Vec<char>)> = vec![(sm[0].unwrap(), sm[1].unwrap(), vec![])];
        let mut dead_locals: Vec<String> = vec![off.clone()];
        let mut off_names: Vec<String> = vec![off.clone()];

        // 3. Find single-assignment copy aliases: `sp34 = off;`
        let alias_re = re_m(&format!(r"^[ \t]*({IDENT})\s*=\s*{off}\s*;[ \t]*\n"));
        for am in finditer(&alias_re, clean, sm[1].unwrap(), body_end) {
            let alias = to_string(group(clean, &am, 1));
            if alias == off || alias == idx {
                continue;
            }
            if count_writes(clean, body_start, body_end, &alias) == 1 {
                edits.push((am[0].unwrap(), am[1].unwrap(), vec![]));
                dead_locals.push(alias.clone());
                off_names.push(alias);
            }
        }

        // 4. Find pointer temps: `ptr = off_name + SYM;` or `ptr = SYM + off_name;`
        let off_alt = off_names.join("|");
        let ptr_re = re_m(&format!(
            r"^[ \t]*({IDENT})\s*=\s*(?:(?:{off_alt})\s*\+\s*(?:\(\s*(?:char|s8|u8)\s*\*\s*\)\s*)?({IDENT})|(?:\(\s*(?:char|s8|u8)\s*\*\s*\)\s*)?({IDENT})\s*\+\s*(?:{off_alt}))\s*;[ \t]*\n"
        ));
        let mut ptr_map: Vec<(String, String)> = vec![]; // (ptr_local, sym)
        let mut touched_syms: BTreeMap<String, (usize, usize, String)> = BTreeMap::new();
        for pm in finditer(&ptr_re, clean, sm[1].unwrap(), body_end) {
            let ptr = to_string(group(clean, &pm, 1));
            let sym = if pm[4].is_some() {
                to_string(group(clean, &pm, 2))
            } else {
                to_string(group(clean, &pm, 3))
            };
            let Some(ext_info) = externs.get(&sym) else {
                continue;
            };
            if count_writes(clean, body_start, body_end, &ptr) != 1 {
                continue;
            }
            edits.push((pm[0].unwrap(), pm[1].unwrap(), vec![]));
            dead_locals.push(ptr.clone());
            ptr_map.push((ptr.clone(), sym.clone()));
            touched_syms.insert(sym, ext_info.clone());

            // 4b. Find dead spill copies of `ptr`: `sp30 = ptr;` never read elsewhere.
            let dead_re = re_m(&format!(r"^[ \t]*({IDENT})\s*=\s*{ptr}\s*;[ \t]*\n"));
            for dm in finditer(&dead_re, clean, pm[1].unwrap(), body_end) {
                let dname = to_string(group(clean, &dm, 1));
                if dname == ptr {
                    continue;
                }
                if count_writes(clean, body_start, body_end, &dname) == 1
                    && count_ident(clean, dm[1].unwrap(), body_end, &dname) == 0
                {
                    edits.push((dm[0].unwrap(), dm[1].unwrap(), vec![]));
                    dead_locals.push(dname);
                }
            }
        }

        // 5a. Replace `*ptr` dereferences with `SYM[idx]`.
        let mut replaced_derefs = 0usize;
        for (ptr, sym) in &ptr_map {
            let deref_re = re(&format!(r"(?<![\w\)])\*\s*{ptr}\b"));
            for dm in finditer(&deref_re, clean, sm[1].unwrap(), body_end) {
                edits.push((dm[0].unwrap(), dm[1].unwrap(), cs(&format!("{sym}[{idx}]"))));
                replaced_derefs += 1;
            }
        }

        // 5b. Replace `*((T *)((s8/u8/char *)SYM + off_name))` or `*(T *)((s8/u8/char *)SYM + off_name)`
        // and commuted `off_name + SYM`.
        let cast_re = re(&format!(
            r"\*\s*\(?\s*\(\s*(?:s32|u32|(?:char|s8|u8|void)\s*\*)\s*\*\s*\)\s*\(\s*(?:(?:\(\s*(?:char|s8|u8)\s*\*\s*\)\s*)?({IDENT})\s*\+\s*(?:{off_alt})|(?:{off_alt})\s*\+\s*(?:\(\s*(?:char|s8|u8)\s*\*\s*\)\s*)?({IDENT}))\s*\)\s*\)?"
        ));
        for cm in finditer(&cast_re, clean, sm[1].unwrap(), body_end) {
            let full_match = text(clean, cm[0].unwrap(), cm[1].unwrap());
            // Ensure balanced outer parens if matched optional `(` / `)` asymmetrically.
            let opens = full_match.chars().filter(|&c| c == '(').count();
            let closes = full_match.chars().filter(|&c| c == ')').count();
            let (start, mut end) = (cm[0].unwrap(), cm[1].unwrap());
            if opens + 1 == closes && full_match.ends_with(')') {
                end -= 1;
            } else if opens != closes {
                continue;
            }
            let sym = if cm[2].is_some() {
                to_string(group(clean, &cm, 1))
            } else {
                to_string(group(clean, &cm, 2))
            };
            let Some(ext_info) = externs.get(&sym) else {
                continue;
            };
            edits.push((start, end, cs(&format!("{sym}[{idx}]"))));
            touched_syms.insert(sym, ext_info.clone());
            replaced_derefs += 1;
        }

        if replaced_derefs == 0 || touched_syms.is_empty() {
            continue;
        }

        // 6. Promote touched `extern char SYM[];` -> `extern char *SYM[];`.
        for (sym, (es, ee, ty)) in &touched_syms {
            edits.push((*es, *ee, cs(&format!("extern {ty} *{sym}[];"))));
        }

        // 7. Remove local declarations of dead_locals (only if no remaining uses after body edits).
        // First apply body+extern edits to verify dead_locals are truly dead.
        edits.sort_by_key(|e| e.0);
        if edits.windows(2).any(|w| w[0].1 > w[1].0) {
            continue;
        }
        let prelim = edit(source, &edits);
        let Some(pview) = view(&prelim, name) else {
            continue;
        };
        let pclean = &pview.clean;
        let mut all_dead = true;
        let mut decl_edits: Vec<(usize, usize, Vec<char>)> = vec![];
        for dl in &dead_locals {
            let decl_re = re_m(&format!(
                r"^[ \t]*(?!return\b|goto\b|else\b)(?:register\s+)?[A-Za-z_][\w \t]*[\*\s]+\b{dl}\s*;[ \t]*\n"
            ));
            let decls = finditer(&decl_re, pclean, pview.opening + 1, pview.end);
            let total_uses = count_ident(pclean, pview.opening + 1, pview.end, dl);
            if total_uses > decls.len() {
                all_dead = false;
                break;
            }
            for dm in decls {
                decl_edits.push((dm[0].unwrap(), dm[1].unwrap(), vec![]));
            }
        }
        if !all_dead {
            continue;
        }

        decl_edits.sort_by_key(|e| e.0);
        if decl_edits.windows(2).any(|w| w[0].1 > w[1].0) {
            continue;
        }
        let cand = if decl_edits.is_empty() {
            prelim
        } else {
            edit(&prelim, &decl_edits)
        };
        if cand != source && seen.insert(cand.clone()) {
            out.push((cs(FAMILY), cand));
        }
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "scaled_table_spill_fold.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folds_scaled_offset_and_pointer_spill_temps_into_ptr_array_index() {
        let src = cs(concat!(
            "extern char D_803235E4[];\n",
            "extern char D_803236C8[];\n",
            "extern char D_803236F0[];\n",
            "extern u8 D_8032AA80;\n",
            "void func_8028F07C(void *arg0) {\n",
            "    s32 sp34;\n",
            "    s32 temp_t2;\n",
            "    s32 **temp_v1;\n",
            "    s32 **sp30;\n",
            "    register u32 sp3C;\n",
            "    sp3C = D_8032AA80 - 0x10;\n",
            "    temp_t2 = sp3C * 4;\n",
            "    temp_v1 = temp_t2 + D_803235E4;\n",
            "    sp30 = temp_v1;\n",
            "    sp34 = temp_t2;\n",
            "    func_8021E87C(func_802CE2E0(*temp_v1, 0, 0x140), 0xCE, *temp_v1);\n",
            "    func_8021E87C(0xEB, 0xA0, *((s32 *)((s8 *)D_803236C8 + sp34)));\n",
            "    func_8021E87C(0xEB, 0x82, *((s32 *)((s8 *)D_803236F0 + sp34)));\n",
            "}\n",
        ));
        let res = variants(&src, &cs("func_8028F07C"));
        assert_eq!(res.len(), 1);
        let out = to_string(&res[0].1);
        assert!(out.contains("extern char *D_803235E4[];"));
        assert!(out.contains("extern char *D_803236C8[];"));
        assert!(out.contains("extern char *D_803236F0[];"));
        assert!(out.contains("func_8021E87C(func_802CE2E0(D_803235E4[sp3C], 0, 0x140), 0xCE, D_803235E4[sp3C]);"));
        assert!(out.contains("func_8021E87C(0xEB, 0xA0, D_803236C8[sp3C]);"));
        assert!(out.contains("func_8021E87C(0xEB, 0x82, D_803236F0[sp3C]);"));
        assert!(!out.contains("sp34"));
        assert!(!out.contains("temp_t2"));
        assert!(!out.contains("temp_v1"));
        assert!(!out.contains("sp30"));
    }

    #[test]
    fn skips_when_offset_local_still_has_unmatched_use() {
        let src = cs(concat!(
            "extern char D_A[];\n",
            "s32 func(s32 idx) {\n",
            "    s32 off;\n",
            "    off = idx * 4;\n",
            "    use(*((s32 *)((s8 *)D_A + off)));\n",
            "    return off;\n",
            "}\n",
        ));
        let res = variants(&src, &cs("func"));
        assert!(res.is_empty());
    }
}
