//! Rust-only repair: a straight-line function's values as one local per target register, its parameter's fields as members.
//!
//! ```text
//! temp_t8 = A;                                     temp_t8 = A;
//! M2C_FIELD(arg0, s32 *, 0x18) = temp_t8;          ((ArgRecord *) arg0)->m18 = temp_t8;
//! M2C_FIELD(arg0, s32 *, 0x28) = (s32) B;    ->    temp_t8 = B; ((ArgRecord *) arg0)->m28 = temp_t8;
//! temp_t8_2 = C;                                   temp_t8 = C;
//! M2C_FIELD(arg0, s32 *, 0x2C) = temp_t8_2;        ((ArgRecord *) arg0)->m2C = temp_t8;
//! ```
//!
//! A save/restore function has one basic block. A value set once is a local pseudo and local-alloc hands it `$v0` and up;
//! a C variable set several times is a global pseudo, coloured afterwards, and gets what is left (`$t8`, `$t9`). So when
//! m2c shows several values in one of those registers (`temp_t8`, `temp_t8_2`, and plain copies whose load and store in the
//! target go through it) they were one variable. The members matter too: a store through a record member never conflicts
//! with a scalar global (sched.c 2.7.2, `MEM_IN_STRUCT_P`), a store through a cast does, and the order of the whole block
//! follows from that. Either edit alone is worse, so they are one child.
//!
//! Faithfulness: the body has no branch, label or block; two values share a local only when the first is dead before the
//! second is set; every access of the parameter is one field, and no two fields overlap.
//!
//! Case: an N64 render-state swap (KMC GCC 2.7.2 -O2, 97 instructions).
//!
//! Rule capability considered: `{asm:name}` reads one register, but a rule cannot test that lives are disjoint, nor type a
//! record from all the offsets of a body.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, slice};
use super::{cs, RustRepairMeta};
use std::collections::{BTreeMap, BTreeSet};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "register_role_locals_record",
    families: &["register_role_locals_record"],
    needs: &["source", "name", "asm"],
    order: 64,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "register_role_locals_record";

type Text = Vec<char>;

fn text(x: &[char]) -> String {
    x.iter().collect()
}

fn number(t: &str) -> Option<i64> {
    match t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        Some(h) => i64::from_str_radix(h, 16).ok(),
        None => t.parse().ok(),
    }
}

fn width(ty: &str) -> Option<i64> {
    match ty {
        "s8" | "u8" => Some(1),
        "s16" | "u16" => Some(2),
        "s32" | "u32" | "f32" => Some(4),
        "s64" | "u64" | "f64" => Some(8),
        _ => None,
    }
}

/// `offset -> register` for the stores of a value just loaded from a global, off a register other than `$sp`.
fn staged_stores(asm: &[char]) -> BTreeMap<i64, String> {
    let mut from_global: BTreeMap<String, bool> = BTreeMap::new();
    let mut out: BTreeMap<i64, String> = BTreeMap::new();
    let mut twice = BTreeSet::new();
    for line in text(asm).lines() {
        let line = line.rfind("*/").map_or(line, |k| &line[k + 2..]);
        let mut parts = line.split_whitespace();
        let op = parts.next().unwrap_or("");
        let rest: String = parts.collect();
        let Some((reg, place)) = rest.split_once(',') else { continue };
        if matches!(op, "sw" | "sh" | "sb") {
            let Some((k, base)) = place.strip_suffix(')').and_then(|p| p.split_once('(')) else { continue };
            let Some(k) = number(k) else { continue };
            if base != "$sp" && from_global.get(reg) == Some(&true) && out.insert(k, reg.trim_start_matches('$').to_string()).is_some() {
                twice.insert(k);
            }
        } else if op.starts_with('l') && op != "lui" {
            from_global.insert(reg.to_string(), place.contains("%lo("));
        } else if reg.starts_with('$') {
            from_global.insert(reg.to_string(), false);
        }
    }
    out.retain(|k, _| !twice.contains(k));
    out
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    build(source, name, asm).map(|c| vec![(cs(FAMILY), c)]).unwrap_or_default()
}

fn build(source: &[char], name: &[char], asm: &[char]) -> Option<Text> {
    let part = view(source, name)?;
    let clean = &part.clean;
    let start = part.opening + 1;
    let end = (start..part.end.min(clean.len())).rev().find(|&i| clean[i] == '}')?;
    let body = slice(clean, start, end);
    if re(r"[{}?]|&&|\|\||\b(?:if|goto|while|for|switch|return)\b|(?m)^\w+:").search(body, 0).is_some() {
        return None;
    }
    let all = |rx: &str| finditer(&re(rx), clean, start, end);
    // The parameter whose fields the body reads and writes, all as `M2C_FIELD(p, T *, K)`.
    let mut found: BTreeMap<String, BTreeMap<i64, String>> = BTreeMap::new();
    for m in all(&format!(r"M2C_FIELD\((?P<p>{IDENT}), (?P<t>[suf]\d+) \*, (?P<k>0x[0-9A-Fa-f]+|\d+)\)")) {
        let g = |k: usize| text(group(clean, &m, k));
        let fields = found.entry(g(1)).or_default();
        if fields.insert(number(&g(3))?, g(2)).is_some_and(|t| t != g(2)) {
            return None;
        }
    }
    let (param, fields) = found.into_iter().max_by_key(|f| f.1.len())?;
    if fields.len() < 4 || re(&format!(r"(?m)^[ \t]*{IDENT}[ *]+{param};")).search(body, 0).is_some() {
        return None;
    }
    let accesses = all(&format!(r"M2C_FIELD\({param}, [suf]\d+ \*, (?P<k>0x[0-9A-Fa-f]+|\d+)\)"));
    if all(&format!(r"\b{param}\b")).len() != accesses.len() {
        return None;
    }
    let mut record = String::from("typedef struct {");
    let mut at = 0;
    for (&k, t) in &fields {
        let w = width(t)?;
        if k < at || k % w != 0 {
            return None;
        }
        if k > at {
            record.push_str(&format!(" u8 gap{at:X}[{:#x}];", k - at));
        }
        record.push_str(&format!(" {t} m{k:X};"));
        at = k + w;
    }
    let mut fresh = String::from("ArgRecord");
    while re(&format!(r"\b{fresh}\b")).search(clean, 0).is_some() {
        fresh.push('_');
    }
    record.push_str(&format!(" }} {fresh};\n"));
    let member = |k: i64| format!("(({fresh} *) {param})->m{k:X}");

    // The values m2c numbered by register: `temp_t8`, `temp_t8_2`, each set once.
    let mut roles: BTreeMap<String, Vec<(String, String, usize, usize)>> = BTreeMap::new();
    let mut decls: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    for m in all(r"(?m)^[ \t]*(?P<t>[suf]\d+) (?P<v>temp_(?P<r>[a-z]\d)(?:_\d+)?);[ \t]*\n") {
        let (t, v, r) = (text(group(clean, &m, 1)), text(group(clean, &m, 2)), text(group(clean, &m, 3)));
        let uses: Vec<usize> = all(&format!(r"\b{v}\b")).iter().filter_map(|u| u[0]).filter(|&p| p >= m[1].unwrap_or(0)).collect();
        if uses.len() < 2 || all(&format!(r"\b{v} =(?!=)")).len() != 1 {
            continue;
        }
        decls.insert(v.clone(), (m[0]?, m[1]?));
        roles.entry(r).or_default().push((v, t, uses[0], *uses.last()?));
    }
    // The plain copies whose value the target keeps in a register: `field = (T) Global;`.
    let stores = staged_stores(asm);
    let mut copies: BTreeMap<String, Vec<(usize, usize, i64, String, String)>> = BTreeMap::new();
    for m in all(&format!(r"M2C_FIELD\({param}, (?P<t>[suf]\d+) \*, (?P<k>0x[0-9A-Fa-f]+|\d+)\) = (?:\([suf]\d+\) )?(?P<g>{IDENT});")) {
        let g = |k: usize| text(group(clean, &m, k));
        let k = number(&g(2))?;
        if g(3).starts_with("temp_") || g(3).starts_with("var_") {
            continue;
        }
        if let Some(r) = stores.get(&k) {
            copies.entry(r.clone()).or_default().push((m[0]?, m[1]?, k, g(1), g(3)));
        }
    }
    let mut edits: Vec<(usize, usize, Text)> = vec![];
    let mut merged = false;
    for (r, values) in &mut roles {
        values.sort_by_key(|v| v.2);
        let ty = values[0].1.clone();
        let through: Vec<_> = copies.remove(r).unwrap_or_default().into_iter().filter(|c| c.3 == ty).collect();
        if values.len() + through.len() < 2 || values.iter().any(|v| v.1 != ty) {
            continue;
        }
        // one variable: each value dead before the next is set
        if values.windows(2).any(|w| w[1].2 <= w[0].3) || through.iter().any(|c| values.iter().any(|v| v.2 < c.1 && c.0 < v.3)) {
            continue;
        }
        let keep = values[0].0.clone();
        for v in &values[1..] {
            let d = decls[&v.0];
            edits.push((d.0, d.1, vec![]));
            for u in all(&format!(r"\b{}\b", v.0)) {
                if u[0]? >= d.1 {
                    edits.push((u[0]?, u[1]?, cs(&keep)));
                }
            }
        }
        for c in &through {
            edits.push((c.0, c.1, cs(&format!("{keep} = {};\n    {} = {keep};", c.4, member(c.2)))));
        }
        merged = true;
    }
    if !merged {
        return None;
    }
    let taken: Vec<(usize, usize)> = edits.iter().map(|e| (e.0, e.1)).collect();
    for m in &accesses {
        let s = m[0]?;
        if !taken.iter().any(|t| t.0 <= s && s < t.1) {
            edits.push((s, m[1]?, cs(&member(number(&text(group(clean, m, 1)))?))));
        }
    }
    // The typedef goes above the function's own line.
    let head = (0..part.opening).rev().find(|&i| matches!(clean[i], ';' | '}' | '#')).map_or(0, |i| i + 1);
    let line = (head..part.opening).find(|&i| clean[i] == '\n' && slice(clean, i, part.opening).iter().any(|c| c.is_alphanumeric())).map_or(0, |i| i + 1);
    edits.push((line, line, cs(&record)));
    edits.sort_by_key(|e| (e.0, e.1));
    if edits.windows(2).any(|w| w[1].0 < w[0].1) {
        return None;
    }
    let out = edit(source, &edits);
    (out != source).then_some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text as arg, tuple};
    let [source, function, asm] = a else {
        return None;
    };
    match name {
        "register_role_locals_record.variants" => Some(list(&variants(&arg(source), &arg(function), &arg(asm)), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DRAFT: &str = "extern s32 A;

void f(void *arg0) {
    s32 temp_t0;
    s32 temp_t8;
    s32 temp_t8_2;

    temp_t0 = M2C_FIELD(arg0, s32 *, 4);
    M2C_FIELD(arg0, s32 *, 4) = (s32) A;
    A = temp_t0;
    temp_t8 = B;
    B = M2C_FIELD(arg0, s32 *, 8);
    M2C_FIELD(arg0, s32 *, 8) = temp_t8;
    temp_t8_2 = C;
    C = M2C_FIELD(arg0, u16 *, 0x10);
    D = M2C_FIELD(arg0, s32 *, 0x14);
    M2C_FIELD(arg0, s32 *, 0x14) = temp_t8_2;
}
";
    const ASM: &str = "lui $t8, %hi(A)\nlw $t8, %lo(A)($t8)\nsw $t8, 0x4($a0)\nlw $t8, %lo(B)($t8)\nsw $t8, 0x8($a0)\n";

    fn child(source: &str) -> Option<String> {
        variants(&cs(source), &cs("f"), &cs(ASM)).first().map(|c| c.1.iter().collect())
    }

    #[test]
    fn one_local_per_register_with_copies_through_it() {
        let c = child(DRAFT).unwrap();
        assert!(c.contains("extern s32 A;\ntypedef struct { u8 gap0[0x4]; s32 m4; s32 m8; u8 gapC[0x4]; u16 m10; u8 gap12[0x2]; s32 m14; } ArgRecord;\n\nvoid f("), "{c}");
        assert!(c.contains("    temp_t8 = A;\n    ((ArgRecord *) arg0)->m4 = temp_t8;\n"), "{c}");
        assert!(c.contains("temp_t8 = C;") && c.contains("->m14 = temp_t8;") && !c.contains("temp_t8_2"), "{c}");
    }

    #[test]
    fn nothing_where_lives_cross_or_the_body_branches() {
        let crossed = DRAFT.replace("    temp_t8_2 = C;\n", "").replace("    temp_t8 = B;\n", "    temp_t8 = B;\n    temp_t8_2 = C;\n");
        assert!(child(&crossed).is_none());
        assert!(child(&DRAFT.replace("    D = ", "    if (A) D = ")).is_none());
    }
}
