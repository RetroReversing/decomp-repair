//! A run of three or more address-adjacent `extern` scalar globals, or two of different widths, written as one
//! tentative (non-`extern`, uninitialized) struct defined in the unit, its members read and written directly:
//!
//! ```c
//! extern s16 D_80121FF0;            typedef struct { s16 unk0; s16 unk2; u8 unk4; } S_80121FF0;
//! extern s16 D_80121FF2;     ->     S_80121FF0 D_80121FF0;
//! extern u8 D_80121FF4;             ...
//! D_80121FF0 = 0;                   D_80121FF0.unk0 = 0;
//! D_80121FF2 = 0;                   D_80121FF0.unk2 = 0;
//! D_80121FF4 = 0;                   D_80121FF0.unk4 = 0;
//! ```
//!
//! IDO 5.3 `-O1` (no `uopt`): stores to separate `extern` globals each get their own `lui $at, %hi(sym)`, and so do
//! the members of an `extern` struct; only a struct defined in the unit (a tentative definition is enough) let `as1`
//! keep one `lui $at` for all three stores. Measured on a 236-instruction N64 game initialiser whose target stores
//! `sh $zero; sh $zero; sb $zero` through one `lui $at`: 201 with three externs, 201 with an `extern` struct, 1 with
//! the tentative struct (the last row was the frame). That `as1` shares `%hi` only for a symbol defined in the unit
//! is a hypothesis drawn from these probes (and the pair probes in `tentative_global_pair_struct`), not read in IDO's
//! source, which is proprietary.
//!
//! `tentative_global_pair_struct` covers exactly two globals of one type; this family takes the runs it cannot: three
//! or more members, or members of different widths. Members follow C layout: each one's address is the previous
//! member's end rounded up to its own size, so the struct's offsets are the globals' addresses. A member the function
//! never names stays in the struct when it sits between named ones (the offsets need it) and is dropped from the ends.

use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, group, re_m, Edit};
use super::tentative_global_pair_struct::collect_symbol_edits;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "tentative_global_run_struct",
    families: &["tentative_global_run_struct"],
    needs: &["source", "name"],
    order: 184,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const LIMIT: usize = 4;

#[derive(Clone)]
struct ExternDecl {
    start: usize,
    end: usize,
    indent: String,
    ty: String,
    size: u64,
    sym: String,
    addr: u64,
}

fn scalar_size(ty: &str) -> Option<u64> {
    match ty {
        "u8" | "s8" => Some(1),
        "u16" | "s16" => Some(2),
        "u32" | "s32" | "f32" => Some(4),
        _ => None,
    }
}

fn mentions(text: &[char], ident: &str) -> bool {
    let needle: Vec<char> = ident.chars().collect();
    let n = needle.len();
    if n == 0 || text.len() < n {
        return false;
    }
    let word = |c: char| c.is_ascii_alphanumeric() || c == '_';
    (0..=text.len() - n).any(|i| {
        text[i..i + n] == needle[..]
            && (i == 0 || !word(text[i - 1]))
            && (i + n == text.len() || !word(text[i + n]))
    })
}

/// The maximal runs of declarations laid out as C would lay out a struct of them, in address order.
fn runs(mut decls: Vec<ExternDecl>) -> Vec<Vec<ExternDecl>> {
    decls.sort_by_key(|d| d.addr);
    let mut out: Vec<Vec<ExternDecl>> = Vec::new();
    let mut cur: Vec<ExternDecl> = Vec::new();
    for d in decls {
        let follows = cur.last().is_some_and(|p| {
            let end = p.addr + p.size;
            let aligned = end.div_ceil(d.size) * d.size;
            d.addr == aligned
        });
        if !follows {
            if cur.len() >= 2 {
                out.push(std::mem::take(&mut cur));
            }
            cur.clear();
        }
        cur.push(d);
    }
    if cur.len() >= 2 {
        out.push(cur);
    }
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let ext_re = re_m(
        r"^([ \t]*)extern[ \t]+(u8|s8|u16|s16|u32|s32|f32)[ \t]+(D_([0-9A-Fa-f]{6,8}))[ \t]*;[ \t]*\r?\n?",
    );
    let mut decls: Vec<ExternDecl> = Vec::new();
    for m in finditer(&ext_re, source, 0, part.opening) {
        let (Some(start), Some(end)) = (m[0], m[1]) else { continue };
        let ty: String = group(source, &m, 2).iter().collect();
        let hex: String = group(source, &m, 4).iter().collect();
        let Some(size) = scalar_size(&ty) else { continue };
        let Ok(addr) = u64::from_str_radix(&hex, 16) else { continue };
        if addr % size != 0 {
            continue;
        }
        decls.push(ExternDecl {
            start,
            end,
            indent: group(source, &m, 1).iter().collect(),
            ty,
            size,
            sym: group(source, &m, 3).iter().collect(),
            addr,
        });
    }

    let body = &source[part.opening + 1..part.end];
    let mut out: Vec<(Vec<char>, Vec<char>)> = Vec::new();
    for run in runs(decls) {
        // Drop members the function never names from both ends.
        let used: Vec<bool> = run.iter().map(|d| mentions(body, &d.sym)).collect();
        let (Some(first), Some(last)) = (used.iter().position(|&u| u), used.iter().rposition(|&u| u)) else {
            continue;
        };
        let run = &run[first..=last];
        let named = used[first..=last].iter().filter(|&&u| u).count();
        let mixed = run.iter().any(|d| d.ty != run[0].ty);
        if named < 2 || (run.len() < 3 && !mixed) {
            continue; // two of one type: tentative_global_pair_struct's
        }
        let head = &run[0];
        let struct_ty = format!("S_{}", &head.sym[2..]);
        if mentions(source, &struct_ty) {
            continue;
        }
        let mut edits: Vec<Edit> = Vec::new();
        let mut fields = String::new();
        let mut ok = true;
        for d in run {
            let field = format!("unk{:X}", d.addr - head.addr);
            fields.push_str(&format!("{} {}; ", d.ty, field));
            let replacement = format!("{}.{}", head.sym, field);
            if collect_symbol_edits(source, part.opening + 1, part.end, &d.ty, &d.sym, &replacement, &mut edits)
                .is_none()
            {
                ok = false;
                break;
            }
        }
        if !ok {
            continue;
        }
        let decl = format!(
            "{indent}typedef struct {{ {fields}}} {struct_ty};\n{indent}{struct_ty} {sym};\n",
            indent = head.indent,
            sym = head.sym,
        );
        for (k, d) in run.iter().enumerate() {
            edits.push((d.start, d.end, if k == 0 { cs(&decl) } else { vec![] }));
        }
        let candidate = edit(source, &edits);
        if candidate != source {
            out.push((cs("tentative_global_run_struct"), candidate));
            if out.len() >= LIMIT {
                break;
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "tentative_global_run_struct.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str, name: &str) -> Vec<String> {
        variants(&cs(src), &cs(name)).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn mixed_width_triple_becomes_one_defined_struct() {
        // The IDO 5.3 -O1 initialiser's three flag stores, before the fix (201) and after (1, then 0 with the frame).
        let src = "\
extern s16 D_80121FF0;
extern s16 D_80121FF2;
extern u8 D_80121FF4;
extern s32 D_80128DDC;
void func_80084700(void)
{
  D_80121FF0 = 0; D_80121FF2 = 0; D_80121FF4 = 0; D_80128DDC = 5;
  if (D_80121FF4 == 0)
  {
    do
    {
      func_80085408();
    }
    while (D_80121FF4 == 0);
  }
}
";
        let out = run(src, "func_80084700");
        assert_eq!(out.len(), 1);
        let t = &out[0];
        assert!(t.contains("typedef struct { s16 unk0; s16 unk2; u8 unk4; } S_80121FF0;\nS_80121FF0 D_80121FF0;\n"));
        assert!(!t.contains("extern s16 D_80121FF0;"));
        assert!(!t.contains("D_80121FF2"));
        assert!(!t.contains("D_80121FF4"));
        assert!(t.contains("D_80121FF0.unk0 = 0; D_80121FF0.unk2 = 0; D_80121FF0.unk4 = 0; D_80128DDC = 5;"));
        assert!(t.contains("while (D_80121FF0.unk4 == 0);"));
        assert!(t.contains("extern s32 D_80128DDC;"));
    }

    #[test]
    fn padded_member_and_unused_middle_member_keep_offsets() {
        let src = "\
extern u8 D_80200000;
extern s16 D_80200002;
extern s32 D_80200004;
extern u8 D_80200010;
void f(void)
{
    D_80200000 = 1;
    D_80200004 = 2;
}
";
        let out = run(src, "f");
        assert_eq!(out.len(), 1);
        let t = &out[0];
        assert!(t.contains("typedef struct { u8 unk0; s16 unk2; s32 unk4; } S_80200000;"));
        assert!(t.contains("D_80200000.unk0 = 1;"));
        assert!(t.contains("D_80200000.unk4 = 2;"));
        assert!(t.contains("extern u8 D_80200010;"));
    }

    #[test]
    fn leaves_same_type_pairs_and_address_taken_runs_alone() {
        let pair = "\
extern s16 D_80300000;
extern s16 D_80300002;
void f(void) { D_80300000 = 0; D_80300002 = 0; }
";
        assert!(run(pair, "f").is_empty());
        let taken = "\
extern s16 D_80300000;
extern s16 D_80300002;
extern u8 D_80300004;
void g(void *);
void f(void) { g(&D_80300002); D_80300000 = 0; D_80300004 = 0; }
";
        assert!(run(taken, "f").is_empty());
    }

    #[test]
    fn misaligned_neighbour_breaks_the_run() {
        let src = "\
extern u8 D_80400000;
extern s32 D_80400001;
extern u8 D_80400005;
void f(void) { D_80400000 = 0; D_80400001 = 0; D_80400005 = 0; }
";
        assert!(run(src, "f").is_empty());
    }
}
