//! Rust-only repair: unwrap block-scoped `{ T *p_site_N = rhs; stmt(p_site_N); }` splits back
//! into assignments to the outer declared pointer local `p`.
//!
//! ```text
//! u8 *p;                                      u8 *p;
//! if (cond) {                                 if (cond) {
//!     if (a) {                                    if (a) {
//!         { u8 *p_site_1 = gMgr;                      p = gMgr;
//!           res = p_site_1 + 0x4E3C; }    ->          res = p + 0x4E3C;
//!     } else {                                    } else {
//!         { u8 *p_site_2 = gMgr;                      p = gMgr;
//!           res = p_site_2 + 0x365C; }                res = p + 0x365C;
//!     }                                           }
//! } else {                                    } else {
//!     p = gMgr; ...                               p = gMgr; ...
//! }                                           }
//! if (res == NULL) { use(p); }                if (res == NULL) { use(p); }
//! ```
//!
//! Why (N64 IDO 7.1 NCC `-O2 -mips2 -G 0`, `func_803195E0` / `findNearestActiveVehicle` in Aero
//! Fighters Assault, 188 insns, score 632 -> 0):
//! `pointer_site_local_split` only checks that `p` is unused for the remainder of the inner block,
//! so it can split `p = gMgr;` inside both arms of an `if` even when a later block after the join
//! reads `p`. That leaves `p` uninitialized along the `if` path; under IDO 7.1 `-O2`, the
//! uninitialized live-in local forces an extra stack reload (`lw $v0, 0x40($sp)`) and inflates
//! the frame from `-0x40` to `-0x88`. Unwrapping all `p_site_N` blocks back to `p = rhs; stmt(p);`
//! restores initialization across every branch and drops the score from 632 directly to 0.
use std::collections::{HashMap, HashSet};

use super::arm_flow_kit::{matching, units};
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::Edit;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "pointer_site_local_unwrap",
    families: &["pointer_site_local_unwrap"],
    needs: &["source", "name"],
    order: 97,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "pointer_site_local_unwrap";
const LIMIT: usize = 6;

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn ident(s: &str) -> bool {
    let mut it = s.chars();
    matches!(it.next(), Some(c) if c.is_alphabetic() || c == '_') && it.all(is_word)
}

/// Every whole-word occurrence of `word` in `clean[lo..hi]` (not after `.` or `->`).
fn occurrences(clean: &[char], lo: usize, hi: usize, word: &str) -> Vec<usize> {
    let w: Vec<char> = word.chars().collect();
    let mut out = vec![];
    let mut i = lo;
    while i + w.len() <= hi {
        if clean[i..i + w.len()] == w[..]
            && (i == 0
                || !is_word(clean[i - 1])
                    && clean[i - 1] != '.'
                    && !(i >= 2 && clean[i - 2] == '-' && clean[i - 1] == '>'))
            && (i + w.len() >= clean.len() || !is_word(clean[i + w.len()]))
        {
            out.push(i);
            i += w.len();
        } else {
            i += 1;
        }
    }
    out
}

/// Parse `TYPE *name;` (one star, plain type words): `(type, name)`.
fn pointer_decl(text: &str) -> Option<(String, String)> {
    let t = text.trim().strip_suffix(';')?.trim();
    let star = t.find('*')?;
    if t[star + 1..].contains('*')
        || t.contains('=')
        || t.contains('[')
        || t.contains(',')
        || t.contains('(')
    {
        return None;
    }
    let ty = t[..star].trim();
    let name = t[star + 1..].trim();
    if !ident(name) || ty.is_empty() || !ty.split_whitespace().all(ident) {
        return None;
    }
    if ty
        .split_whitespace()
        .any(|w| matches!(w, "return" | "goto" | "case" | "extern" | "static"))
    {
        return None;
    }
    Some((
        ty.split_whitespace().collect::<Vec<_>>().join(" "),
        name.to_string(),
    ))
}

/// Parse `TYPE *<base>_site_<digits> = <rhs>;`: `(ty, local, base, rhs_slice)`.
fn parse_site_decl(clean: &[char], source: &[char], a: usize, b: usize) -> Option<(String, String, String, String)> {
    if b <= a || clean[b - 1] != ';' {
        return None;
    }
    let eq = (a..b).find(|&i| clean[i] == '=')?;
    if clean.get(eq + 1) == Some(&'=') {
        return None;
    }
    let lhs: String = clean[a..eq].iter().collect();
    let star = lhs.find('*')?;
    if lhs[star + 1..].contains('*') || lhs.contains('(') || lhs.contains('[') || lhs.contains(',') {
        return None;
    }
    let ty_raw = lhs[..star].trim();
    let local = lhs[star + 1..].trim();
    if ty_raw.is_empty() || !ty_raw.split_whitespace().all(ident) || !ident(local) {
        return None;
    }
    let pos = local.rfind("_site_")?;
    let base = &local[..pos];
    let num = &local[pos + "_site_".len()..];
    if base.is_empty() || !ident(base) || num.is_empty() || !num.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let rhs: String = source[eq + 1..b - 1].iter().collect();
    let rhs = rhs.trim().to_string();
    if rhs.is_empty() || rhs.contains(';') || rhs.contains('{') || rhs.contains('}') {
        return None;
    }
    let ty = ty_raw.split_whitespace().collect::<Vec<_>>().join(" ");
    Some((ty, local.to_string(), base.to_string(), rhs))
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let Some(body_end) = matching(clean, part.opening) else {
        return vec![];
    };
    let Some(top) = units(clean, part.opening + 1, body_end) else {
        return vec![];
    };

    // Map declared top-level pointer local names to their canonical pointer target type.
    let mut ptr_decls: HashMap<String, String> = HashMap::new();
    for &(da, db) in &top {
        let decl: String = clean[da..db].iter().collect();
        if let Some((ptype, pname)) = pointer_decl(&decl) {
            ptr_decls.insert(pname, ptype);
        }
    }
    if ptr_decls.is_empty() {
        return vec![];
    }

    // Collect every 2-statement `{ T *base_site_N = rhs; stmt; }` block.
    let mut edits_all: Vec<(String, Edit)> = vec![];
    for k in (part.opening + 1)..body_end {
        if clean[k] != '{' {
            continue;
        }
        let Some(close) = matching(clean, k) else {
            continue;
        };
        let Some(list) = units(clean, k + 1, close) else {
            continue;
        };
        if list.len() != 2 {
            continue;
        }
        let (a1, b1) = list[0];
        let (a2, b2) = list[1];
        let Some((ty, local, base, rhs)) = parse_site_decl(clean, source, a1, b1) else {
            continue;
        };
        let Some(outer_ty) = ptr_decls.get(&base) else {
            continue;
        };
        let uses = occurrences(clean, a2, b2, &local);
        if uses.is_empty() {
            continue;
        }
        let repl_ident = if outer_ty == &ty {
            base.clone()
        } else {
            format!("({ty} *) {base}")
        };
        let local_len = local.chars().count();
        let mut stmt = String::new();
        let mut cur = a2;
        for at in uses {
            stmt.extend(source[cur..at].iter());
            stmt.push_str(&repl_ident);
            cur = at + local_len;
        }
        stmt.extend(source[cur..b2].iter());
        let unwrapped = format!("{base} = {rhs}; {stmt}");
        edits_all.push((base, (k, close + 1, cs(&unwrapped))));
    }

    if edits_all.is_empty() {
        return vec![];
    }

    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    let mut seen: HashSet<Vec<char>> = HashSet::new();
    seen.insert(source.to_vec());

    let mut push_edits = |edits: &[Edit]| {
        if out.len() >= LIMIT {
            return;
        }
        let child = edit(source, edits);
        if seen.insert(child.clone()) {
            out.push((cs(FAMILY), child));
        }
    };

    // 1. All site blocks unwrapped together.
    let all: Vec<Edit> = edits_all.iter().map(|(_, e)| e.clone()).collect();
    push_edits(&all);

    // 2. If multiple distinct base pointers had site blocks, offer each base pointer's group.
    let mut bases: Vec<String> = vec![];
    for (b, _) in &edits_all {
        if !bases.contains(b) {
            bases.push(b.clone());
        }
    }
    if bases.len() > 1 {
        for b in &bases {
            let group: Vec<Edit> = edits_all
                .iter()
                .filter(|(k, _)| k == b)
                .map(|(_, e)| e.clone())
                .collect();
            push_edits(&group);
        }
    }

    // 3. Individual sites (if more than one).
    if edits_all.len() > 1 {
        for (_, e) in &edits_all {
            push_edits(std::slice::from_ref(e));
        }
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "pointer_site_local_unwrap.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f"))
            .into_iter()
            .map(|(_, t)| t.into_iter().collect())
            .collect()
    }

    #[test]
    fn unwraps_both_site_splits_to_restore_outer_init() {
        let src = "\
void *f(void *arg0) {
    void *var_s3;
    u8 *var_v0_2;

    var_s3 = NULL;
    if (sGameMode == 0xC) {
        if (*(s32 *)((s8 *)arg0 + 0x14) == 4) {
            { u8 *var_v0_2_site_1 = gVehicleManager; var_s3 = var_v0_2_site_1 + 0x4E3C; }
        } else {
            { u8 *var_v0_2_site_2 = gVehicleManager; var_s3 = var_v0_2_site_2 + 0x365C; }
        }
    } else {
        var_v0_2 = gVehicleManager;
    }
    if (var_s3 == NULL) {
        use(var_v0_2);
    }
    return var_s3;
}
";
        let out = texts(src);
        assert_eq!(out.len(), 3);
        assert!(out[0].contains("var_v0_2 = gVehicleManager; var_s3 = var_v0_2 + 0x4E3C;"));
        assert!(out[0].contains("var_v0_2 = gVehicleManager; var_s3 = var_v0_2 + 0x365C;"));
        assert!(!out[0].contains("_site_"));
    }

    #[test]
    fn restores_cast_when_outer_pointer_type_differs() {
        let src = "\
void f(void) {
    s32 *p;
    u8 *q;
    if (a) {
        { u8 *p_site_1 = logT; q = i + p_site_1; }
    }
    use(p);
}
";
        let out = texts(src);
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("p = logT; q = i + (u8 *) p;"));
    }

    #[test]
    fn skips_unrelated_blocks() {
        let src = "\
void f(void) {
    u8 *other;
    { u8 *unknown_site_1 = gMgr; use(unknown_site_1); }
    { u8 *other_site_1 = gMgr; a = other_site_1; b = other_site_1; }
}
";
        assert!(texts(src).is_empty());
    }
}
