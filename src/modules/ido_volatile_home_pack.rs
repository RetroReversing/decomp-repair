//! Rust-only repair: replace unused `int *__repair_homeN = &param;` scaffolding with a `volatile`
//! parameter, fold dead write-only and immutable relay locals, and narrow wide return-value locals
//! masked with `& 0xFF` to `u8` so sub-word locals pack into one 4-byte stack slot under IDO 7.1.
//!
//! ```text
//! s32 f(s32 arg0) {                         s32 f(volatile s32 arg0) {
//! int *__repair_home0 = &arg0;                  u8 temp_a1;
//!     u8 sp1F;                                  u8 var_v1;
//!     register unsigned long var_v1;   ->
//!     register int sp18;                        temp_a1 = D_X;
//!     u8 temp_a1;                               g(D_S, temp_a1);
//!     temp_a1 = D_X;                            if ((s32) temp_a1 > 0) {
//!     sp1F = temp_a1;                               D_X = (unsigned)temp_a1 - 1;
//!     g(D_S, temp_a1);                              var_v1 = 1;
//!     sp18 = temp_a1;                           } else {
//!     if ((s32) temp_a1 > 0) {                      var_v1 = 0;
//!         D_X = (unsigned)sp1F - 1;             }
//!         var_v1 = 1;                           return var_v1 & 0xFF;
//!     } else { var_v1 = 0; }                }
//!     return var_v1 & 0xFF;
//! }
//! ```
//!
//! Why (N64 IDO 7.1 `-O2 -mips2`, `func_802AB7A0` in Aero Fighters Assault, score 3 -> 0):
//! IDO 7.1 reserves a stack slot for every declared local even when kept in a register, and rounds
//! the frame to 8 bytes. An unused `int *__repair_home0 = &arg0;` homes `$a0` at `framesize($sp)`
//! (`sw $a0, 0x20($sp)`) but costs a 4-byte local slot; marking `arg0` `volatile` emits the same
//! `sw $a0, framesize($sp)` with zero local slots. Dropping dead write-only (`sp18 = temp_a1;`)
//! and immutable relay (`sp1F = temp_a1;`) locals and narrowing `register unsigned long var_v1;`
//! (assigned only `0`/`1`, returned `& 0xFF`) to `u8` packs `temp_a1` and `var_v1` into a single
//! 4-byte word (`0x1E..0x1F`), shrinking the frame from `0x30` to `0x20` while keeping `sb`/`sw`
//! spill slots at `0x1F($sp)` and `0x18($sp)`.
use super::aero_text::text;
use super::integer_repair_support::{address_taken, edit, view, View};
use super::pattern_repairs::{finditer, re, re_m, slice};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "ido_volatile_home_pack",
    families: &["ido_volatile_home_pack"],
    needs: &["source", "name"],
    order: 98,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "ido_volatile_home_pack";
const PARAM_TYPES: &[&str] = &["s32", "int", "u32", "unsigned int", "long", "unsigned long"];

type Edit = (usize, usize, Vec<char>);

fn is_id(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn is_ident(s: &str) -> bool {
    let mut it = s.chars();
    matches!(it.next(), Some(c) if c.is_alphabetic() || c == '_') && it.all(is_id)
}

fn parse_small_u8(s: &str) -> Option<u8> {
    let t = s.trim().trim_end_matches(['u', 'U', 'l', 'L']);
    let v = if let Some(h) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        u32::from_str_radix(h, 16).ok()?
    } else {
        t.parse::<u32>().ok()?
    };
    u8::try_from(v).ok()
}

fn hits(clean: &[char], name: &str, from: usize, to: usize) -> Vec<usize> {
    let n: Vec<char> = name.chars().collect();
    let mut out = vec![];
    let mut i = from;
    while i + n.len() <= to {
        if clean[i..i + n.len()] == n[..]
            && (i == 0 || !is_id(clean[i - 1]))
            && (i + n.len() >= clean.len() || !is_id(clean[i + n.len()]))
        {
            let mut p = i;
            while p > 0 && clean[p - 1] == ' ' {
                p -= 1;
            }
            let member = p > 0
                && (clean[p - 1] == '.' || (clean[p - 1] == '>' && p > 1 && clean[p - 2] == '-'));
            if !member {
                out.push(i);
            }
            i += n.len();
        } else {
            i += 1;
        }
    }
    out
}

struct SimpleDecl {
    /// Full line span including leading indent and trailing newline (if any).
    line_start: usize,
    line_end: usize,
    /// Span of the type prefix (excluding indent and variable name).
    type_start: usize,
    type_end: usize,
    ty: String,
    var: String,
}

fn find_simple_decls(clean: &[char], part: &View) -> Vec<SimpleDecl> {
    let rx = re_m(
        r"^([ \t]*)((?:register\s+)?(?:(?:unsigned|signed)\s+)?(?:long|int|short|char|s8|u8|s16|u16|s32|u32))\s+([A-Za-z_]\w*)[ \t]*;[ \t]*\n?",
    );
    let mut out = vec![];
    for m in finditer(&rx, clean, part.opening + 1, part.end.saturating_sub(1)) {
        let line_start = m[0].unwrap();
        let line_end = m[1].unwrap();
        let type_start = m[4].unwrap();
        let type_end = m[5].unwrap();
        let ty = text(clean, type_start, type_end).trim().to_string();
        let var = text(clean, m[6].unwrap(), m[7].unwrap());
        if matches!(ty.as_str(), "return" | "else" | "goto" | "case") {
            continue;
        }
        out.push(SimpleDecl { line_start, line_end, type_start, type_end, ty, var });
    }
    out
}

struct Assign {
    /// Full line span (from line start to after `;` and optional newline).
    line_start: usize,
    line_end: usize,
    /// Statement span (from first non-ws char to after `;`).
    stmt_start: usize,
    stmt_end: usize,
    lhs: String,
    rhs: String,
}

fn find_assignments(clean: &[char], from: usize, to: usize) -> Vec<Assign> {
    let mut out = vec![];
    let mut start = from;
    for i in from..to {
        let c = clean[i];
        if c == '{' || c == '}' {
            start = i + 1;
        } else if c == ';' {
            let mut s = start;
            while s < i && clean[s].is_whitespace() {
                s += 1;
            }
            let stmt = &clean[s..i];
            let mut eq = None;
            for (k, &ch) in stmt.iter().enumerate() {
                if ch != '=' {
                    continue;
                }
                let before = if k > 0 { stmt[k - 1] } else { ' ' };
                let after = stmt.get(k + 1).copied().unwrap_or(' ');
                if after == '=' || "=!<>+-*/%&|^".contains(before) {
                    if after == '=' {
                        break;
                    }
                    continue;
                }
                eq = Some(k);
                break;
            }
            if let Some(k) = eq {
                let lhs = text(stmt, 0, k).trim().to_string();
                let rhs = text(stmt, k + 1, stmt.len()).trim().to_string();
                if is_ident(&lhs) {
                    let mut ls = s;
                    while ls > from && matches!(clean[ls - 1], ' ' | '\t') {
                        ls -= 1;
                    }
                    let mut le = i + 1;
                    while le < to && matches!(clean[le], ' ' | '\t') {
                        le += 1;
                    }
                    if le < to && clean[le] == '\n' {
                        le += 1;
                    }
                    out.push(Assign {
                        line_start: ls,
                        line_end: le,
                        stmt_start: s,
                        stmt_end: i + 1,
                        lhs,
                        rhs,
                    });
                }
            }
            start = i + 1;
        }
    }
    out
}

/// Edits replacing unused `int *__repair_homeN = &param;` with `volatile` on `param`.
fn unused_home_to_volatile_edits(clean: &[char], part: &View, name: &[char]) -> Vec<Edit> {
    let decl = re_m(
        r"^[ \t]*(?:int|s32|u32|unsigned\s+int)\s*\*\s*(__repair_home\d+)\s*=\s*&\s*([A-Za-z_]\w*)\s*;[ \t]*\n?",
    );
    let body_from = part.opening + 1;
    let body_to = part.end.saturating_sub(1);
    let head = text(clean, 0, part.opening);
    let sig_at = head.rfind(&format!("{}(", text(name, 0, name.len()))).unwrap_or(0);
    let head_chars = cs(&head);
    let mut edits = vec![];
    for m in finditer(&decl, clean, body_from, body_to) {
        let home = text(clean, m[2].unwrap(), m[3].unwrap());
        let param = text(clean, m[4].unwrap(), m[5].unwrap());
        // Only when __repair_homeN is completely unused outside its own declaration.
        let uses: Vec<usize> = hits(clean, &home, body_from, body_to)
            .into_iter()
            .filter(|&h| !(m[0].unwrap() <= h && h < m[1].unwrap()))
            .collect();
        if !uses.is_empty() {
            continue;
        }
        let ptn = re(&format!(r"\b((?:volatile\s+)?(?:{}))\s+{}\b", PARAM_TYPES.join("|"), param));
        let Some(pm) = finditer(&ptn, &head_chars, sig_at, head_chars.len()).last().cloned() else {
            continue;
        };
        let (ts, te) = (pm[2].unwrap(), pm[3].unwrap());
        let pty = text(&head_chars, ts, te);
        if pty.contains("volatile") {
            continue;
        }
        edits.push((ts, te, cs(&format!("volatile {pty}"))));
        edits.push((m[0].unwrap(), m[1].unwrap(), vec![]));
    }
    edits
}

/// Edits dropping dead write-only locals and folding immutable relay locals (`w = v;`).
fn dead_and_relay_edits(clean: &[char], part: &View, decls: &[SimpleDecl], assigns: &[Assign]) -> Vec<Edit> {
    let body_from = part.opening + 1;
    let body_to = part.end.saturating_sub(1);
    let body = part.body();
    let assign_count = |n: &str| assigns.iter().filter(|a| a.lhs == n).count();
    let mut edits = vec![];
    for d in decls {
        if address_taken(body, &cs(&d.var)) || assign_count(&d.var) != 1 {
            continue;
        }
        let Some(a) = assigns.iter().find(|a| a.lhs == d.var) else { continue };
        let all = hits(clean, &d.var, body_from, body_to);
        let reads: Vec<usize> = all
            .into_iter()
            .filter(|&h| {
                !(d.line_start <= h && h < d.line_end) && !(a.stmt_start <= h && h < a.stmt_end)
            })
            .collect();
        // 1. Dead write-only local: assigned a pure identifier or integer literal, never read.
        if reads.is_empty() && (is_ident(&a.rhs) || parse_small_u8(&a.rhs).is_some()) {
            edits.push((d.line_start, d.line_end, vec![]));
            edits.push((a.line_start, a.line_end, vec![]));
            continue;
        }
        // 2. Immutable relay local: `w = v;` where `v` is never reassigned after `a` and `w` is only read after `a`.
        if !reads.is_empty()
            && is_ident(&a.rhs)
            && a.rhs != d.var
            && reads.iter().all(|&h| h >= a.stmt_end)
            && !address_taken(body, &cs(&a.rhs))
            && assigns.iter().all(|other| other.lhs != a.rhs || other.stmt_end <= a.stmt_start)
        {
            // Verify `v` is not modified via `++` or `--` or compound assignment in the body.
            let mut_rx = re(&format!(r"(?:\+\+|--)\s*{v}\b|\b{v}\s*(?:\+\+|--|[+\-*/%&|^]=)", v = a.rhs));
            if mut_rx.search(slice(clean, body_from, body_to), 0).is_some() {
                continue;
            }
            edits.push((d.line_start, d.line_end, vec![]));
            edits.push((a.line_start, a.line_end, vec![]));
            for h in reads {
                edits.push((h, h + d.var.len(), cs(&a.rhs)));
            }
        }
    }
    edits
}

/// Edits narrowing wide integer locals whose values are in `0..=255` and whose reads are masked `& 0xFF` to `u8`.
fn narrow_masked_return_edits(clean: &[char], part: &View, decls: &[SimpleDecl], assigns: &[Assign]) -> Vec<Edit> {
    let body_from = part.opening + 1;
    let body_to = part.end.saturating_sub(1);
    let body = part.body();
    let mut edits = vec![];
    for d in decls {
        if !matches!(
            d.ty.as_str(),
            "int"
                | "s32"
                | "u32"
                | "unsigned int"
                | "long"
                | "unsigned long"
                | "register int"
                | "register s32"
                | "register u32"
                | "register unsigned int"
                | "register long"
                | "register unsigned long"
        ) {
            continue;
        }
        if address_taken(body, &cs(&d.var)) {
            continue;
        }
        let my_assigns: Vec<&Assign> = assigns.iter().filter(|a| a.lhs == d.var).collect();
        if my_assigns.is_empty() || !my_assigns.iter().all(|a| parse_small_u8(&a.rhs).is_some()) {
            continue;
        }
        let all = hits(clean, &d.var, body_from, body_to);
        let reads: Vec<usize> = all
            .into_iter()
            .filter(|&h| {
                !(d.line_start <= h && h < d.line_end)
                    && !my_assigns.iter().any(|a| a.stmt_start <= h && h < a.stmt_end)
            })
            .collect();
        if reads.is_empty() {
            continue;
        }
        let mask_rx = re(r"^[ \t]*&[ \t]*0[xX][fF][fF]\b");
        if reads.iter().all(|&h| mask_rx.search(slice(clean, h + d.var.len(), body_to), 0).is_some()) {
            edits.push((d.type_start, d.type_end, cs("u8")));
        }
    }
    edits
}

fn non_overlapping(mut edits: Vec<Edit>) -> Option<Vec<Edit>> {
    edits.sort_by_key(|e| (e.0, e.1));
    if edits.windows(2).all(|w| w[0].1 <= w[1].0) {
        Some(edits)
    } else {
        None
    }
}

fn push_unique(out: &mut Vec<(Vec<char>, Vec<char>)>, source: &[char], edits: Vec<Edit>) {
    if edits.is_empty() {
        return;
    }
    let Some(edits) = non_overlapping(edits) else { return };
    let cand = edit(source, &edits);
    if cand != source && !out.iter().any(|(_, c)| *c == cand) {
        out.push((cs(FAMILY), cand));
    }
}

/// Emit declaration-order swaps of adjacent `u8` locals in `cand` so sub-word byte offsets
/// (`0x1F` vs `0x1E` under IDO 7.1) are both tried in one step.
fn swap_u8_decls(cand: &[char], name: &[char]) -> Vec<Vec<char>> {
    let Some(part) = view(cand, name) else { return vec![] };
    let decls = find_simple_decls(&part.clean, &part);
    let u8s: Vec<&SimpleDecl> = decls.iter().filter(|d| d.ty == "u8").collect();
    let mut out = vec![];
    for w in u8s.windows(2) {
        let (a, b) = (w[0], w[1]);
        let a_txt = cand[a.line_start..a.line_end].to_vec();
        let b_txt = cand[b.line_start..b.line_end].to_vec();
        let swapped = edit(cand, &[(a.line_start, a.line_end, b_txt), (b.line_start, b.line_end, a_txt)]);
        if swapped != cand && !out.contains(&swapped) {
            out.push(swapped);
        }
    }
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let body_from = part.opening + 1;
    let body_to = part.end.saturating_sub(1);
    let decls = find_simple_decls(clean, &part);
    let assigns = find_assignments(clean, body_from, body_to);

    let home_edits = unused_home_to_volatile_edits(clean, &part, name);
    let fold_edits = dead_and_relay_edits(clean, &part, &decls, &assigns);
    let narrow_edits = narrow_masked_return_edits(clean, &part, &decls, &assigns);

    let mut out = vec![];
    // 1. Combined child first (all three together often required to shrink an IDO frame in one step).
    let mut all = Vec::new();
    all.extend(home_edits.iter().cloned());
    all.extend(fold_edits.iter().cloned());
    all.extend(narrow_edits.iter().cloned());
    push_unique(&mut out, source, all);
    if let Some((_, combined)) = out.first().cloned() {
        for swapped in swap_u8_decls(&combined, name) {
            if !out.iter().any(|(_, c)| *c == swapped) {
                out.push((cs(FAMILY), swapped));
            }
        }
    }

    // 2. Individual sub-repairs for partial cases.
    push_unique(&mut out, source, home_edits);
    push_unique(&mut out, source, narrow_edits);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "ido_volatile_home_pack.variants" => {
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

    fn run(src: &str, func: &str) -> Vec<String> {
        variants(&cs(src), &cs(func)).iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn matches_func_802ab7a0_shape_in_one_combined_step() {
        let src = "\
s32 func_80231A24();
extern char D_80326270[];
extern u8 D_80348B98;

s32 func_802AB7A0(s32 arg0) {
int *__repair_home0 = &arg0;

    u8 sp1F;
    register unsigned long var_v1;
    register int sp18;
    u8 temp_a1;

    temp_a1 = D_80348B98;
    sp1F = temp_a1;
    func_80231A24(D_80326270, temp_a1);
    sp18 = temp_a1;
    if ((s32) temp_a1 > 0)
    {
        D_80348B98 = (unsigned)sp1F - 1;
        var_v1 = 1;
    }
    else
    {
      var_v1 = 0;
    }
    return var_v1 & 0xFF;
}
";
        let got = run(src, "func_802AB7A0");
        assert!(!got.is_empty());
        let first = &got[0];
        assert!(first.contains("s32 func_802AB7A0(volatile s32 arg0)"), "{first}");
        assert!(!first.contains("__repair_home0"), "{first}");
        assert!(!first.contains("sp1F"), "{first}");
        assert!(!first.contains("sp18"), "{first}");
        assert!(first.contains("    u8 var_v1;"), "{first}");
        assert!(first.contains("D_80348B98 = (unsigned)temp_a1 - 1;"), "{first}");
        assert!(
            got.iter().any(|c| c.contains("    u8 temp_a1;\n    u8 var_v1;")),
            "expected swapped u8 declaration order in {got:#?}"
        );
    }

    #[test]
    fn standalone_unused_home_pointer_becomes_volatile() {
        let src = "void f(s32 arg0) {\nint *__repair_home0 = &arg0;\n    g();\n}\n";
        let got = run(src, "f");
        assert_eq!(got.len(), 1);
        assert!(got[0].contains("void f(volatile s32 arg0)") && !got[0].contains("__repair_home0"));
    }

    #[test]
    fn used_home_pointer_is_not_touched() {
        let src = "void f(s32 arg0) {\nint *__repair_home0 = &arg0;\n    g(*__repair_home0);\n}\n";
        assert!(run(src, "f").is_empty());
    }

    #[test]
    fn does_not_delete_call_assignment_or_narrow_out_of_range() {
        let src = "s32 f(s32 a) {\n    s32 dead;\n    s32 ret;\n    dead = side_effect();\n    ret = 300;\n    return ret & 0xFF;\n}\n";
        assert!(run(src, "f").is_empty());
    }
}
