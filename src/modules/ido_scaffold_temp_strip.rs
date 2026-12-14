//! Rust-only repair: strip accumulated repair scaffolding and redundant m2c temps in one combined child.
//!
//! On IDO 7.1 (-O2), every declared local variable reserves a 4-byte stack home slot even when
//! register-allocated. A saved best stuck in a scaffolding local minimum (`__repair_narrow_*`,
//! `__repair_byte_address`, `argN_in` copy without `= 0`, multi-deep `do { } while (0)` fences,
//! and single-use `temp_*` / `sp*` locals) inflates the stack frame (e.g. `-0x50` instead of `-0x30`).
//! Stripping one scaffold at a time typically regresses register allocation (`$v1` vs `$a1`/`$a3`),
//! trapping greedy search in the oversized-frame local minimum.
//!
//! This module strips the accumulated scaffolding and redundant single-use m2c temps together in one
//! child, and also emits paired children that wrap one plain call statement in `do { call; } while (0);`
//! so IDO 7.1 register allocation can cross directly to the target frame and beat the local minimum in
//! a single step.
//!
//! Case: `aero-fighters-assaul` `func_802B1468` (IDO 7.1 -O2, 227 insns): saved best score 52
//! (frame `-0x50`) -> stripped + `do { func_80309B08(0, 0, 0); } while (0);` beats 52 in one step
//! (frame `-0x30`, exact spill slots `0x28`/`0x24`), and reaches 0 with `parameter_read_scope` +
//! `adjacent_store_swap`.

use super::aero_text::text;
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, re};
use super::{cs, RustRepairMeta};
use std::collections::HashSet;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "ido_scaffold_temp_strip",
    families: &["ido_scaffold_temp_strip"],
    needs: &["source", "name"],
    order: 94,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "ido_scaffold_temp_strip";
const MAX_CALL_COMBOS: usize = 12;

fn count_ident(clean: &[char], from: usize, to: usize, ident: &str) -> usize {
    finditer(&re(&format!(r"\b{}\b", ident)), clean, from, to).len()
}

fn strip_param_in(src: &[char], name: &[char]) -> Vec<char> {
    let mut cur = src.to_vec();
    for _ in 0..4 {
        let Some(part) = view(&cur, name) else { break };
        let clean = &part.clean;
        let head_from = clean[..part.opening].iter().rposition(|&c| c == '\n').unwrap_or(0);
        let mut applied = false;
        for m in finditer(&re(r"\b(arg\d+)_in\b"), clean, head_from, part.opening) {
            let base = text(clean, m[2].unwrap(), m[3].unwrap());
            let pat = re(&format!(
                r"[ \t]*{b}\s*=\s*{b}_in\s*;[ \t]*\n(?:[ \t]*{b}_in\s*=\s*0\s*;[ \t]*\n)?",
                b = base
            ));
            let Some(c) = finditer(&pat, clean, part.opening, part.end).first().cloned() else {
                continue;
            };
            let local = re(&format!(
                r"[ \t]*[A-Za-z_][\w \t]*\*?[ \t]*{b}\s*;[ \t]*\n",
                b = base
            ));
            let Some(l) = finditer(&local, clean, part.opening, c[0].unwrap()).first().cloned() else {
                continue;
            };
            let in_name = format!("{base}_in");
            let expected = if text(clean, c[0].unwrap(), c[1].unwrap()).contains("= 0") {
                2
            } else {
                1
            };
            if count_ident(clean, part.opening, part.end, &in_name) != expected {
                continue;
            }
            let edits = vec![
                (m[0].unwrap(), m[1].unwrap(), cs(&base)),
                (l[0].unwrap(), l[1].unwrap(), vec![]),
                (c[0].unwrap(), c[1].unwrap(), vec![]),
            ];
            cur = edit(&cur, &edits);
            applied = true;
            break;
        }
        if !applied {
            break;
        }
    }
    cur
}

fn strip_repair_narrow(src: &[char], name: &[char]) -> Vec<char> {
    let mut cur = src.to_vec();
    for _ in 0..8 {
        let Some(part) = view(&cur, name) else { break };
        let clean = &part.clean;
        let decl_re = re(r"[ \t]*[A-Za-z_][\w \t]*\*?[ \t]*(__repair_narrow_\d+)\s*;[ \t]*\n");
        let mut applied = false;
        for d in finditer(&decl_re, clean, part.opening, part.end) {
            let var = text(clean, d[2].unwrap(), d[3].unwrap());
            if count_ident(clean, part.opening, part.end, &var) != 3 {
                continue;
            }
            let pair_re = re(&format!(
                r"([ \t]*){v}\s*=\s*([^;\n]+);\s*\n[ \t]*([^;\n]+?)\s*=\s*{v}\s*;",
                v = var
            ));
            let Some(p) = finditer(&pair_re, clean, d[1].unwrap(), part.end).first().cloned() else {
                continue;
            };
            let indent = text(clean, p[2].unwrap(), p[3].unwrap());
            let rhs = text(&cur, p[4].unwrap(), p[5].unwrap());
            let lhs = text(&cur, p[6].unwrap(), p[7].unwrap());
            let repl = format!("{indent}{lhs} = {rhs};");
            let edits = vec![
                (d[0].unwrap(), d[1].unwrap(), vec![]),
                (p[0].unwrap(), p[1].unwrap(), cs(&repl)),
            ];
            cur = edit(&cur, &edits);
            applied = true;
            break;
        }
        if !applied {
            break;
        }
    }
    cur
}

fn strip_repair_byte_address(src: &[char], name: &[char]) -> Vec<char> {
    let mut cur = src.to_vec();
    for _ in 0..4 {
        let Some(part) = view(&cur, name) else { break };
        let clean = &part.clean;
        let decl_re = re(r"[ \t]*[A-Za-z_][\w \t]*\*[ \t]*(__repair_byte_address\d*)\s*;[ \t]*\n");
        let mut applied = false;
        for d in finditer(&decl_re, clean, part.opening, part.end) {
            let var = text(clean, d[2].unwrap(), d[3].unwrap());
            let assign_re = re(&format!(
                r"[ \t]*{v}\s*=\s*&\s*([A-Za-z_]\w*)\s*;[ \t]*\n",
                v = var
            ));
            let Some(a) = finditer(&assign_re, clean, d[1].unwrap(), part.end).first().cloned() else {
                continue;
            };
            let sym = text(clean, a[2].unwrap(), a[3].unwrap());
            let deref_re = re(&format!(r"\(\s*\*\s*{v}\s*\)|\*\s*{v}\b", v = var));
            let derefs = finditer(&deref_re, clean, a[1].unwrap(), part.end);
            let total_mentions = count_ident(clean, part.opening, part.end, &var);
            if derefs.is_empty() || total_mentions != 2 + derefs.len() {
                continue;
            }
            let mut edits = vec![
                (d[0].unwrap(), d[1].unwrap(), vec![]),
                (a[0].unwrap(), a[1].unwrap(), vec![]),
            ];
            for m in derefs {
                edits.push((m[0].unwrap(), m[1].unwrap(), cs(&sym)));
            }
            cur = edit(&cur, &edits);
            applied = true;
            break;
        }
        if !applied {
            break;
        }
    }
    cur
}

fn unwrap_nested_do_while(src: &[char], name: &[char]) -> Vec<char> {
    let mut cur = src.to_vec();
    for _ in 0..8 {
        let Some(part) = view(&cur, name) else { break };
        let clean = &part.clean;
        let pat = re(r"do\s*\{\s*do\s*\{([^;{}]+;)\s*\}\s*while\s*\(\s*0\s*\)\s*;\s*\}\s*while\s*\(\s*0\s*\)\s*;");
        let matches = finditer(&pat, clean, part.opening, part.end);
        if matches.is_empty() {
            break;
        }
        let edits: Vec<_> = matches
            .iter()
            .map(|m| {
                let inner = text(&cur, m[2].unwrap(), m[3].unwrap()).trim().to_string();
                (m[0].unwrap(), m[1].unwrap(), cs(&inner))
            })
            .collect();
        cur = edit(&cur, &edits);
    }
    // Also unwrap any remaining single outer do { inner; } while (0); that came from a >=3-deep chain
    // ONLY if we already unwrapped at least one nested layer above.
    if cur != src {
        for _ in 0..4 {
            let Some(part) = view(&cur, name) else { break };
            let clean = &part.clean;
            let pat = re(r"do\s*\{\s*([^;{}]+;)\s*\}\s*while\s*\(\s*0\s*\)\s*;");
            let matches = finditer(&pat, clean, part.opening, part.end);
            if matches.is_empty() {
                break;
            }
            let edits: Vec<_> = matches
                .iter()
                .map(|m| {
                    let inner = text(&cur, m[2].unwrap(), m[3].unwrap()).trim().to_string();
                    (m[0].unwrap(), m[1].unwrap(), cs(&inner))
                })
                .collect();
            cur = edit(&cur, &edits);
        }
    }
    cur
}

fn inline_switch_temp(src: &[char], name: &[char]) -> Vec<char> {
    let mut cur = src.to_vec();
    for _ in 0..4 {
        let Some(part) = view(&cur, name) else { break };
        let clean = &part.clean;
        let decl_re = re(r"[ \t]*(?:int|s32|u32|s16|u16|s8|u8)[ \t]+(temp_\w+)\s*;[ \t]*\n");
        let mut applied = false;
        for d in finditer(&decl_re, clean, part.opening, part.end) {
            let var = text(clean, d[2].unwrap(), d[3].unwrap());
            if count_ident(clean, part.opening, part.end, &var) != 3 {
                continue;
            }
            let sw_re = re(&format!(
                r"([ \t]*){v}\s*=\s*([^;\n]+);\s*\n[ \t]*switch\s*\(\s*{v}\s*\)",
                v = var
            ));
            let Some(m) = finditer(&sw_re, clean, d[1].unwrap(), part.end).first().cloned() else {
                continue;
            };
            let indent = text(clean, m[2].unwrap(), m[3].unwrap());
            let expr = text(&cur, m[4].unwrap(), m[5].unwrap()).trim().to_string();
            let repl = format!("{indent}switch ({expr})");
            let edits = vec![
                (d[0].unwrap(), d[1].unwrap(), vec![]),
                (m[0].unwrap(), m[1].unwrap(), cs(&repl)),
            ];
            cur = edit(&cur, &edits);
            applied = true;
            break;
        }
        if !applied {
            break;
        }
    }
    cur
}

fn inline_sp_arm_alias(src: &[char], name: &[char]) -> Vec<char> {
    let mut cur = src.to_vec();
    let Some(part) = view(&cur, name) else { return cur };
    let clean = &part.clean;
    let sp_decl_re = re(r"[ \t]*[A-Za-z_][\w \t]*\*[ \t]*(sp[0-9A-Fa-f]+)\s*;[ \t]*\n");
    for sd in finditer(&sp_decl_re, clean, part.opening, part.end) {
        let sp = text(clean, sd[2].unwrap(), sd[3].unwrap());
        // Match: temp_x = EXPR;\n sp = temp_x;\n CALL(temp_x,
        let arm_re = re(&format!(
            r"[ \t]*(temp_\w+)\s*=\s*([^;\n]+);\s*\n[ \t]*{sp}\s*=\s*\1\s*;[ \t]*\n",
            sp = sp
        ));
        let arms = finditer(&arm_re, clean, sd[1].unwrap(), part.end);
        if arms.len() != 2 {
            continue;
        }
        let expr0 = text(&cur, arms[0][4].unwrap(), arms[0][5].unwrap()).trim().to_string();
        let expr1 = text(&cur, arms[1][4].unwrap(), arms[1][5].unwrap()).trim().to_string();
        if expr0 != expr1 {
            continue;
        }
        let t0 = text(clean, arms[0][2].unwrap(), arms[0][3].unwrap());
        let t1 = text(clean, arms[1][2].unwrap(), arms[1][3].unwrap());
        if t0 == t1 {
            continue;
        }
        let d0_re = re(&format!(r"[ \t]*[A-Za-z_][\w \t]*\*[ \t]*{t0}\s*;[ \t]*\n"));
        let d1_re = re(&format!(r"[ \t]*[A-Za-z_][\w \t]*\*[ \t]*{t1}\s*;[ \t]*\n"));
        let Some(d0) = finditer(&d0_re, clean, part.opening, arms[0][0].unwrap()).first().cloned() else {
            continue;
        };
        let Some(d1) = finditer(&d1_re, clean, part.opening, arms[1][0].unwrap()).first().cloned() else {
            continue;
        };
        // Ensure t0 and t1 are only used once after their arm header, and sp is never assigned elsewhere.
        if count_ident(clean, part.opening, part.end, &t0) != 4
            || count_ident(clean, part.opening, part.end, &t1) != 4
        {
            continue;
        }
        let sp_assign_re = re(&format!(r"\b{sp}\s*="));
        if finditer(&sp_assign_re, clean, part.opening, part.end).len() != 2 {
            continue;
        }
        let mut edits = vec![
            (sd[0].unwrap(), sd[1].unwrap(), vec![]),
            (d0[0].unwrap(), d0[1].unwrap(), vec![]),
            (d1[0].unwrap(), d1[1].unwrap(), vec![]),
            (arms[0][0].unwrap(), arms[0][1].unwrap(), vec![]),
            (arms[1][0].unwrap(), arms[1][1].unwrap(), vec![]),
        ];
        // Replace remaining uses of t0, t1, sp with expr0
        for m in finditer(&re(&format!(r"\b{t0}\b")), clean, arms[0][1].unwrap(), part.end) {
            edits.push((m[0].unwrap(), m[1].unwrap(), cs(&expr0)));
        }
        for m in finditer(&re(&format!(r"\b{t1}\b")), clean, arms[1][1].unwrap(), part.end) {
            edits.push((m[0].unwrap(), m[1].unwrap(), cs(&expr0)));
        }
        for m in finditer(&re(&format!(r"\b{sp}\b")), clean, arms[1][1].unwrap(), part.end) {
            edits.push((m[0].unwrap(), m[1].unwrap(), cs(&expr0)));
        }
        cur = edit(&cur, &edits);
        break;
    }
    cur
}

fn inline_vtable_temp(src: &[char], name: &[char]) -> Vec<char> {
    let mut cur = src.to_vec();
    let Some(part) = view(&cur, name) else { return cur };
    let clean = &part.clean;
    let decl_re = re(r"[ \t]*void[ \t]*\*[ \t]*(temp_v\d+)\s*;[ \t]*\n");
    for d in finditer(&decl_re, clean, part.opening, part.end) {
        let var = text(clean, d[2].unwrap(), d[3].unwrap());
        let assign_re = re(&format!(
            r"[ \t]*{v}\s*=\s*([^;\n]+);\s*\n([ \t]*[^\n;]*\(\*[^\n;]+;)",
            v = var
        ));
        let Some(m) = finditer(&assign_re, clean, d[1].unwrap(), part.end).first().cloned() else {
            continue;
        };
        let expr = text(&cur, m[2].unwrap(), m[3].unwrap()).trim().to_string();
        let next_stmt = text(&cur, m[4].unwrap(), m[5].unwrap());
        let uses_in_next = finditer(&re(&format!(r"\b{var}\b")), &cs(&next_stmt), 0, next_stmt.len()).len();
        if uses_in_next == 0 || uses_in_next > 2 {
            continue;
        }
        if count_ident(clean, part.opening, part.end, &var) != 2 + uses_in_next {
            continue;
        }
        let next_chars = cs(&next_stmt);
        let next_edits: Vec<_> = finditer(&re(&format!(r"\b{var}\b")), &next_chars, 0, next_chars.len())
            .iter()
            .map(|u| (u[0].unwrap(), u[1].unwrap(), cs(&expr)))
            .collect();
        let new_next: String = edit(&next_chars, &next_edits).into_iter().collect();
        let edits = vec![
            (d[0].unwrap(), d[1].unwrap(), vec![]),
            (m[0].unwrap(), m[1].unwrap(), cs(&new_next)),
        ];
        cur = edit(&cur, &edits);
        break;
    }
    cur
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let body_str = text(&part.clean, part.opening, part.end);
    // Gate: only fire when the saved source carries repair scaffolding markers.
    let has_scaffold = body_str.contains("__repair_")
        || body_str.contains("_in;")
        || body_str.contains("do { do {");
    if !has_scaffold {
        return vec![];
    }

    let mut stripped = strip_param_in(source, name);
    stripped = strip_repair_narrow(&stripped, name);
    stripped = strip_repair_byte_address(&stripped, name);
    stripped = unwrap_nested_do_while(&stripped, name);
    stripped = inline_switch_temp(&stripped, name);
    stripped = inline_sp_arm_alias(&stripped, name);
    stripped = inline_vtable_temp(&stripped, name);

    if stripped == source {
        return vec![];
    }

    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    let mut seen: HashSet<Vec<char>> = HashSet::new();
    if seen.insert(stripped.clone()) {
        out.push((cs(FAMILY), stripped.clone()));
    }

    // Also emit paired children that wrap one standalone call statement in `do { call; } while (0);`
    // so IDO 7.1 register allocation can cross directly to the target frame in one step.
    if let Some(spart) = view(&stripped, name) {
        let call_re = re(r"([ \t]*)([A-Za-z_]\w*\([^;\n]*\);)");
        let mut combos = 0usize;
        for m in finditer(&call_re, &spart.clean, spart.opening, spart.end) {
            let line_start = spart.clean[..m[0].unwrap()]
                .iter()
                .rposition(|&c| c == '\n')
                .map_or(0, |p| p + 1);
            let prefix = text(&spart.clean, line_start, m[0].unwrap());
            if !prefix.trim().is_empty() {
                continue;
            }
            let indent = text(&stripped, m[2].unwrap(), m[3].unwrap());
            let call = text(&stripped, m[4].unwrap(), m[5].unwrap());
            if call.starts_with("if") || call.starts_with("switch") || call.starts_with("while") {
                continue;
            }
            let repl = format!("{indent}do {{ {call} }} while (0);");
            let cand = edit(&stripped, &[(m[0].unwrap(), m[1].unwrap(), cs(&repl))]);
            if seen.insert(cand.clone()) {
                out.push((cs(FAMILY), cand));
                combos += 1;
                if combos >= MAX_CALL_COMBOS {
                    break;
                }
            }
        }
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "ido_scaffold_temp_strip.variants" => {
            let v = variants(&text_of(a[0]), &text_of(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

fn text_of(a: &str) -> Vec<char> {
    super::fmt::text(a)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_ido_scaffold_and_emits_call_scope_combo() {
        let src = cs(r#"void f(u8 *arg0_in) {
    u8 *__repair_byte_address;
    u8 *arg0;
    u8 __repair_narrow_1;
    u8 *sp24;
    int temp_a0;
    u8 *temp_a0_2;
    u8 *temp_a0_3;
    void *temp_v0;
    u8 *temp_v1_2;
    arg0 = arg0_in;

    temp_a0 = g->m362A;
    switch (temp_a0) {
    case 1:
        break;
    }
    func_A(0, 0, 0);
    __repair_narrow_1 = (u8) g->m4B;
    g->m4D = __repair_narrow_1;
    __repair_byte_address = &D_1;
    if (((*__repair_byte_address) == 0xF) || ((*__repair_byte_address) == 0xB)) {
        temp_a0_2 = arg0 + 0x78;
        sp24 = temp_a0_2;
        func_B(temp_a0_2, 2U);
    } else {
        temp_a0_3 = arg0 + 0x78;
        sp24 = temp_a0_3;
        func_B(temp_a0_3, 1U);
    }
    if (D_1 == 0x10) {
        func_B(sp24, 1U);
        do { do { do { do { temp_v1_2 = g->m65FC; } while (0); } while (0); } while (0); } while (0);
        temp_v0 = ((R1 *)temp_v1_2)->m6C;
        (*(s32 (**)(void *, u8 *))((s8 *)temp_v0 + 0x2C))(((R2 *)temp_v0)->m28 + temp_v1_2, arg0);
    }
}
"#);
        let res = variants(&src, &cs("f"));
        assert!(res.len() >= 2, "expected plain stripped + call-scope combo");
        let plain: String = res[0].1.iter().collect();
        assert!(!plain.contains("arg0_in"));
        assert!(!plain.contains("__repair_narrow_1"));
        assert!(!plain.contains("__repair_byte_address"));
        assert!(!plain.contains("temp_a0"));
        assert!(!plain.contains("sp24"));
        assert!(!plain.contains("temp_v0"));
        assert!(!plain.contains("do {"));
        assert!(plain.contains("switch (g->m362A)"));
        assert!(plain.contains("g->m4D = (u8) g->m4B;"));
        assert!(plain.contains("if ((D_1 == 0xF) || (D_1 == 0xB))"));
        assert!(plain.contains("func_B(arg0 + 0x78, 2U);"));
        assert!(plain.contains("func_B(arg0 + 0x78, 1U);"));
        assert!(res.iter().any(|(_, c)| {
            let s: String = c.iter().collect();
            s.contains("do { func_A(0, 0, 0); } while (0);")
        }));
    }

    #[test]
    fn ignores_clean_function() {
        let src = cs("void f(u8 *arg0) {\n    func_A(arg0);\n}\n");
        assert!(variants(&src, &cs("f")).is_empty());
    }
}
