//! Pre-load a narrow global into `$v0` ahead of a call argument on IDO 5.3 `-O2`
//! without allocating a local variable or stack slot.
//!
//! Hypothesis (observed on `ido-5.3 -O2 -mips2` without compiler source):
//! Passing `(G + K) & M` for an `extern u8`/`s8`/`u16`/`s16` global `G` directly
//! as a non-first call argument (`call(a0, (G + 1) & 0xFFFF);`) loads `G` directly
//! into the argument register (`lui $a1; lbu $a1; addiu $a1, $a1, 1`). Introducing
//! a local `u8 v = G;` or comma temporary `(0, G)` moves the load into `$v0`
//! (`lui $v0; lbu $v0; addiu $a1, $v0, 1`), but reserves a stack slot that can
//! overflow a tight frame (`0x38 -> 0x40`). Wrapping the call in
//! `if (G || 1) call(...);` pre-loads `G` into `$v0` with zero extra stack space
//! (`func_802A9B84` / `initGameplayState` in `aero-fighters-assaul`: 15 -> 0).
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, span};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "ido_global_arg_preload_guard";
const LIMIT: usize = 8;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 118,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: true,
    sdk: false,
};

fn find_narrow_externs(clean: &[char], limit: usize) -> Vec<String> {
    let prefix = &clean[..limit.min(clean.len())];
    let pat = re(&format!(
        r"(?m)^\s*extern\s+(?:(?:unsigned|signed)\s+(?:char|short)|u8|s8|u16|s16)\s+({IDENT})\s*;"
    ));
    let mut out = Vec::new();
    for m in finditer(&pat, prefix, 0, prefix.len()) {
        let g: String = group(prefix, &m, 1).iter().collect();
        if !out.contains(&g) {
            out.push(g);
        }
    }
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let globals = find_narrow_externs(&part.clean, part.opening);
    if globals.is_empty() {
        return vec![];
    }

    let body_start = part.opening + 1;
    let body_end = part.end - 1;
    let body = &part.clean[body_start..body_end];

    // Match standalone call statements on their own line (not already guarded by `if`/`else`/`while`).
    let call_stmt = re(&format!(
        r"(?m)^([ \t]*)({IDENT}\s*\([^;\n]*,[^;\n]*\)\s*;)[ \t]*$"
    ));

    let mut out = Vec::new();
    for m in finditer(&call_stmt, body, 0, body.len()) {
        let stmt: String = group(body, &m, 2).iter().collect();
        let (ss, se) = span(&m, 2);
        // Find the first comma inside the call arguments; only target non-first args.
        let Some(open_paren) = stmt.find('(') else {
            continue;
        };
        let callee = stmt[..open_paren].trim();
        if matches!(callee, "if" | "while" | "for" | "switch" | "return" | "sizeof") {
            continue;
        }
        let Some(first_comma) = stmt[open_paren..].find(',') else {
            continue;
        };
        let after_first = &stmt[open_paren + first_comma + 1..];

        for g in &globals {
            // Skip if `g` is modified in this statement or not referenced in an arithmetic arg.
            let g_arith = re(&format!(
                r"(?:\b{g}\b\s*[+\-]|\+\s*\b{g}\b)"
            ));
            let after_chars = cs(after_first);
            if g_arith.search(&after_chars, 0).is_none() {
                continue;
            }
            let g_write = re(&format!(r"\b{g}\s*(?:=(?!=)|[+\-*/&|^]=|\+\+|--)"));
            let stmt_chars = cs(&stmt);
            if g_write.search(&stmt_chars, 0).is_some() {
                continue;
            }

            let orig_stmt: String = source[body_start + ss..body_start + se].iter().collect();
            let replacement = cs(&format!("if ({g} || 1) {orig_stmt}"));
            out.push((
                cs(FAMILY),
                edit(source, &[(body_start + ss, body_start + se, replacement)]),
            ));
            if out.len() == LIMIT {
                return out;
            }
        }
    }
    out
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "ido_global_arg_preload_guard.variants" => {
            let out = variants(&text(args[0]), &text(args[1]));
            Some(list(&out, |(family, source)| {
                tuple(&[s(family), s(source)])
            }))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guards_call_with_narrow_extern_arith_arg() {
        let before = "\
extern u8 D_80348B9B;
void func_80318E14(void *, s32);

void func_802A9B84(u8 *arg0) {
    func_80318E14((arg0 + 0x365C), (D_80348B9B + 1) & 0xFFFF);
}
";
        let expected = "\
extern u8 D_80348B9B;
void func_80318E14(void *, s32);

void func_802A9B84(u8 *arg0) {
    if (D_80348B9B || 1) func_80318E14((arg0 + 0x365C), (D_80348B9B + 1) & 0xFFFF);
}
";
        let out = variants(&cs(before), &cs("func_802A9B84"));
        assert!(out.contains(&(cs(FAMILY), cs(expected))));
    }

    #[test]
    fn skips_already_guarded_or_volatile_or_non_arith() {
        let already = "\
extern u8 D_80348B9B;
void f(void *p) {
    if (D_80348B9B || 1) g(p, (D_80348B9B + 1) & 0xFFFF);
}
";
        let vol = "\
extern volatile u8 D_80348B9B;
void f(void *p) {
    g(p, (D_80348B9B + 1) & 0xFFFF);
}
";
        let plain = "\
extern u8 D_80348B9B;
void f(void *p) {
    g(p, D_80348B9B);
}
";
        assert!(variants(&cs(already), &cs("f")).is_empty());
        assert!(variants(&cs(vol), &cs("f")).is_empty());
        assert!(variants(&cs(plain), &cs("f")).is_empty());
    }
}
