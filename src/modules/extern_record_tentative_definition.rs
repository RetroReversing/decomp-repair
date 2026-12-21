//! An `extern` record global whose fields the function stores to, defined in
//! the unit instead: `extern Msg D_80128DC8;` becomes the tentative definition
//! `Msg D_80128DC8;`.
//!
//! m2c declares every global it reads as `extern`, also one that a saved best
//! has already typed as a record. Under IDO 5.3 `-O1` an `-O1` message poster
//! (28 instructions) stored two fields of one record global, a halfword and the
//! word after it: the target builds `%hi` once (`lui $at`) and stores both
//! fields through it, while the `extern` record took a second `lui $at` for the
//! word field (220). The same record defined in the unit (no `extern`, no other
//! change) was byte-identical (0); its matched neighbour, which stores the same
//! two fields, defines the record the same way. `tentative_global_pair_struct`
//! covers the other half of this shape (two scalar `extern`s that should be one
//! record); this family covers a record that is already one but still `extern`.
//!
//! Hypothesis (not confirmed in IDO source, which is proprietary): `as1` shares
//! one `%hi` between the stores only for a symbol defined in the unit, where the
//! offsets are known not to cross a 64 KiB boundary.
//!
//! The child drops `extern` from the declaration, nothing else; it is offered
//! only when the type is a complete record in the unit (a `typedef` closed by
//! `}` or a `struct Tag { ... }` defined there, or an inline `struct { ... }`),
//! the declaration has one declarator and no initializer, and the function
//! stores to at least one field and touches at least two different ones.

use super::integer_repair_support::view;
use super::pattern_repairs::{finditer, group, re, re_m};
use super::{escape, RustRepairMeta};
use std::collections::BTreeSet;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "extern_record_tentative_definition",
    families: &["extern_record_tentative_definition"],
    needs: &["source", "name"],
    order: 184,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const LIMIT: usize = 4;

fn esc(s: &str) -> String {
    let c: Vec<char> = s.chars().collect();
    escape(&c).iter().collect()
}

/// Whether `ty` names a record whose definition the unit holds before `upto`.
fn complete_record(clean: &[char], upto: usize, ty: &str) -> bool {
    let t = ty.trim();
    if t.starts_with("struct") || t.starts_with("union") {
        if t.contains('{') {
            return true;
        }
        let tag = t.split_whitespace().nth(1).unwrap_or("");
        if tag.is_empty() {
            return false;
        }
        let def = re(&format!(r"\b(?:struct|union)\s+{}\s*\{{", esc(tag)));
        return !finditer(&def, clean, 0, upto).is_empty();
    }
    let closed = re(&format!(r"\}}\s*{}\s*;", esc(t)));
    let tagged = re(&format!(r"\btypedef\s+(?:struct|union)\s+(\w+)\s+{}\s*;", esc(t)));
    if !finditer(&closed, clean, 0, upto).is_empty() {
        return true;
    }
    for m in finditer(&tagged, clean, 0, upto) {
        let tag: String = group(clean, &m, 1).iter().collect();
        let def = re(&format!(r"\b(?:struct|union)\s+{}\s*\{{", esc(&tag)));
        if !finditer(&def, clean, 0, upto).is_empty() {
            return true;
        }
    }
    false
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let body_start = part.opening + 1;
    let body_end = part.end.saturating_sub(1).max(body_start);
    let decl = re_m(
        r"^[ \t]*(extern[ \t]+)((?:struct|union)[ \t]*\w*[ \t]*\{[^{}]*\}|(?:struct|union)[ \t]+\w+|[A-Za-z_]\w*)[ \t]+([A-Za-z_]\w*)[ \t]*;",
    );
    let mut cuts: Vec<(usize, usize)> = Vec::new();
    let mut seen: BTreeSet<String> = BTreeSet::new();
    for m in finditer(&decl, clean, 0, part.opening) {
        let (Some(es), Some(ee)) = (m[2], m[3]) else { continue };
        let ty: String = group(clean, &m, 2).iter().collect();
        let sym: String = group(clean, &m, 3).iter().collect();
        if !seen.insert(sym.clone()) || !complete_record(clean, es, &ty) {
            continue;
        }
        let member = re(&format!(r"\b{}\s*\.\s*([A-Za-z_]\w*)", esc(&sym)));
        let store = re(&format!(r"\b{}\s*\.\s*[A-Za-z_]\w*(?:\s*\[[^\]]*\])*\s*=[^=]", esc(&sym)));
        let members: BTreeSet<String> = finditer(&member, clean, body_start, body_end)
            .iter()
            .map(|m| group(clean, m, 1).iter().collect())
            .collect();
        if members.len() < 2 || finditer(&store, clean, body_start, body_end).is_empty() {
            continue;
        }
        cuts.push((es, ee));
        if cuts.len() == LIMIT {
            break;
        }
    }
    let family: Vec<char> = "extern_record_tentative_definition".chars().collect();
    let apply = |chosen: &[(usize, usize)]| -> Vec<char> {
        let mut out = source.to_vec();
        for &(s, e) in chosen.iter().rev() {
            out.drain(s..e);
        }
        out
    };
    let mut out: Vec<(Vec<char>, Vec<char>)> = cuts.iter().map(|c| (family.clone(), apply(&[*c]))).collect();
    if cuts.len() > 1 {
        out.push((family.clone(), apply(&cuts)));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "extern_record_tentative_definition.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::cs;

    const POSTER: &str = "\
typedef s32 M2C_UNK;
typedef struct {
    s16 unk0;
    s32 unk4;
} Msg;
M2C_UNK func_800B3BFC(M2C_UNK *);
M2C_UNK osJamMesg(M2C_UNK *, s16 *, M2C_UNK);
M2C_UNK osRecvMesg(M2C_UNK *, M2C_UNK *, M2C_UNK);
extern M2C_UNK D_800DF888;
extern M2C_UNK D_800DF8AC;
extern M2C_UNK D_80128D18;
extern M2C_UNK D_80128D50;
extern Msg D_80128DC8;

void func_80088C14(s32 arg0) {
    M2C_UNK sp1C;
    D_80128DC8.unk4 = arg0;
    D_80128DC8.unk0 = 0;
    func_800B3BFC(&D_800DF888);
    osJamMesg(&D_80128D50, &D_80128DC8.unk0, 0);
    osRecvMesg(&D_80128D18, &sp1C, 1);
    func_800B3BFC(&D_800DF8AC);
}
";

    #[test]
    fn defines_the_stored_record_in_the_unit() {
        // IDO 5.3 -O1 message poster: 220 with the extern record, 0 defined.
        let out = variants(&cs(POSTER), &cs("func_80088C14"));
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].0, cs("extern_record_tentative_definition"));
        let txt: String = out[0].1.iter().collect();
        assert_eq!(txt, POSTER.replace("extern Msg D_80128DC8;", "Msg D_80128DC8;"));
        // The scalar externs stay external.
        assert!(txt.contains("extern M2C_UNK D_80128D50;"));
    }

    #[test]
    fn inline_and_tagged_records_count() {
        let src = "\
struct Pair { s16 a; s32 b; };
typedef struct Tag T;
struct Tag { u8 x; u8 y; };
extern struct Pair P;
extern T Q;
extern struct { s16 a; s32 b; } R;
void f(s32 v) {
    P.a = 1; P.b = v;
    Q.x = 1; Q.y = 2;
    R.a = 3; R.b = v;
}
";
        let out = variants(&cs(src), &cs("f"));
        // One child per record, then all three at once.
        assert_eq!(out.len(), 4);
        let all: String = out[3].1.iter().collect();
        assert!(!all.contains("extern"));
        assert!(all.contains("struct Pair P;"));
        assert!(all.contains("T Q;"));
        assert!(all.contains("struct { s16 a; s32 b; } R;"));
    }

    #[test]
    fn skips_scalars_incomplete_types_and_reads_only() {
        let src = "\
typedef struct Opaque Opaque;
typedef struct { s16 a; s32 b; } Rec;
extern s32 S;
extern Opaque O;
extern Rec ReadOnly;
extern Rec OneField;
extern Rec Arr[2];
void f(s32 v) {
    S = v;
    O.a = 1; O.b = 2;
    v = ReadOnly.a + ReadOnly.b;
    OneField.a = v;
    Arr[0].a = 1; Arr[0].b = 2;
}
";
        assert!(variants(&cs(src), &cs("f")).is_empty());
    }
}
