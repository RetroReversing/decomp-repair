//! Rust-only repair: the low byte of a halfword field, read through the halfword (`*(s16 *)p & 0xFF`) instead of as
//! the byte after it (`p[1]`).
//!
//! On big-endian MIPS the low byte of the halfword at `p` is the byte at `p + 1`. A function that keeps `p` in a
//! register (a byte pointer to a record's halfword field, `p = base + 0x22`, read back and stored through) and reads
//! that low byte as `p[1]` gets a separate `lui; lbu %lo(base+0x23)` in GCC 2.7.2 (SN64 2.7.2): cse folds `p + 1`
//! with `p`'s known constant value into a constant address. Written as the halfword masked to its low byte, the
//! load's address is `p` itself, which cse leaves in its register (a register address is no dearer than a constant
//! one), and combine then narrows `(and (mem:HI p) 255)` to the byte at `p + 1`: `lbu $a2, 1($s0)` off the pointer's
//! register, as the target has it (hypothesis from the pass dumps; the cse rule is `find_best_addr`, the narrowing
//! `make_extraction`).
//!
//! Evidence: a 197-instruction N64 state reset (SN64 GCC 2.7.2, `-G0 -mips3 -O2`), 1080 -> 0 once its scratch
//! value was held in the loop counter (`merge_integer_lifetimes`, 1621 -> 1080); the masked read alone took the
//! saved draft 1621 -> 1326. The rewrite is offered only for a pointer the function also reads or writes as a
//! halfword at the even offset just before the byte, so the byte is that halfword's low byte.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, span};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "halfword_low_byte_read",
    families: &["halfword_low_byte_read"],
    needs: &["source", "name"],
    order: 85,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "halfword_low_byte_read";

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn number(t: &str) -> Option<i64> {
    let t = t.trim();
    if let Some(h) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        i64::from_str_radix(h, 16).ok()
    } else {
        t.parse().ok()
    }
}

fn spelled(k: i64) -> String {
    if k < 10 {
        k.to_string()
    } else {
        format!("0x{k:X}")
    }
}

/// True when the text after `at` starts an assignment to what precedes it (`=` but not `==`, a compound
/// assignment, `++` or `--`): a byte that is written is not a read to rewrite.
fn written(clean: &[char], at: usize) -> bool {
    let mut i = at;
    while i < clean.len() && clean[i].is_whitespace() {
        i += 1;
    }
    let c = |k: usize| clean.get(k).copied().unwrap_or(' ');
    match c(i) {
        '=' => c(i + 1) != '=',
        '+' | '-' => c(i + 1) == c(i) || c(i + 1) == '=',
        '*' | '/' | '%' | '&' | '|' | '^' => c(i + 1) == '=',
        '<' | '>' => c(i + 1) == c(i) && c(i + 2) == '=',
        _ => false,
    }
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let mut out = vec![];
    let mut seen = std::collections::HashSet::new();
    let mut push = |cand: Vec<char>| {
        if cand != source && seen.insert(cand.clone()) {
            out.push((cs(FAMILY), cand));
        }
    };

    // The halfword accesses through a pointer: `*(s16 *)p` and `*(u16 *)(p + K)`, with K even.
    let half_re = re(&format!(
        r"\*\s*\(\s*(s16|u16|short|unsigned short)\s*\*\s*\)\s*(?:({IDENT})|\(\s*({IDENT})\s*\+\s*(0[xX][0-9A-Fa-f]+|\d+)\s*\))"
    ));
    let mut halves: Vec<(String, i64, String)> = vec![];
    for m in finditer(&half_re, clean, part.opening, part.end) {
        let ty = st(group(clean, &m, 1));
        let (ptr, k) = if m[4].is_some() {
            // A bare identifier that is itself indexed or called (`*(s16 *)p[2]`, `f(..)`) is not a pointer here.
            let (_, e) = span(&m, 2);
            let mut i = e;
            while i < clean.len() && clean[i].is_whitespace() {
                i += 1;
            }
            if matches!(clean.get(i), Some('[') | Some('(') | Some('.')) || clean.get(i..i + 2) == Some(&['-', '>'][..]) {
                continue;
            }
            (st(group(clean, &m, 2)), 0)
        } else {
            let Some(k) = number(&st(group(clean, &m, 4))) else { continue };
            (st(group(clean, &m, 3)), k)
        };
        if k % 2 == 0 && !halves.iter().any(|(p, kk, _)| *p == ptr && *kk == k) {
            halves.push((ptr, k, ty));
        }
    }
    if halves.is_empty() {
        return out;
    }

    // The byte reads just after them: `p[K + 1]`, read (not written).
    let byte_re = re(&format!(r"\b({IDENT})\s*\[\s*(0[xX][0-9A-Fa-f]+|\d+)\s*\]"));
    let mut sites: Vec<(usize, usize, String)> = vec![];
    for m in finditer(&byte_re, clean, part.opening, part.end) {
        let ptr = st(group(clean, &m, 1));
        let Some(k) = number(&st(group(clean, &m, 2))) else { continue };
        let (s, e) = span(&m, 0);
        // A member or a pointer's element (`a.p[1]`, `q->p[1]`) is another object.
        if s > 0 && (clean[s - 1] == '.' || (s > 1 && clean[s - 1] == '>' && clean[s - 2] == '-')) {
            continue;
        }
        if written(clean, e) {
            continue;
        }
        if k % 2 == 0 {
            continue;
        }
        let Some((_, base, ty)) = halves.iter().find(|(p, kk, _)| *p == ptr && *kk == k - 1) else { continue };
        // The pointer must be a byte pointer: `p[1]` is then the byte at p + 1.
        let decl = re(&format!(r"\b(?:u8|s8|char|unsigned\s+char|signed\s+char)\s*\*\s*{}\b", regex_escape(&ptr)));
        if finditer(&decl, clean, 0, clean.len()).is_empty() {
            continue;
        }
        let address = if *base == 0 { ptr.clone() } else { format!("({ptr} + {})", spelled(*base)) };
        sites.push((s, e, format!("(*({ty} *){address} & 0xFF)")));
    }
    // Each read alone, then all of them at once (they usually come together with the pointer's other reads).
    for (s, e, text) in &sites {
        push(edit(source, &[(*s, *e, cs(text))]));
    }
    if sites.len() > 1 {
        let all: Vec<_> = sites.iter().map(|(s, e, t)| (*s, *e, cs(t))).collect();
        push(edit(source, &all));
    }
    out
}

fn regex_escape(t: &str) -> String {
    t.chars().map(|c| if c.is_alphanumeric() || c == '_' { c.to_string() } else { format!("\\{c}") }).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "halfword_low_byte_read.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("func_8002A1E0")).into_iter().map(|(_, t)| st(&t)).collect()
    }

    /// The state reset's step: the byte after the halfword field read through the halfword, held in the loop
    /// counter that the function reuses afterwards.
    #[test]
    fn reads_the_low_byte_through_the_halfword() {
        let src = "extern u8 D_801C2310[];\nvoid func_80021068(s8 *a, void *b);\n\
void func_8002A1E0(void) {\n    s32 i;\n    u8 *p;\n\n    p = D_801C2310 + 0x22;\n    i = p[1] + 0x1000;\n\
    func_80021068((s8 *)D_801C2310, 0);\n    *(s16 *)p = i;\n    for (i = 0; i < 4; i++) {\n    }\n}\n";
        let got = run(src);
        assert_eq!(got.len(), 1);
        assert!(got[0].contains("    i = (*(s16 *)p & 0xFF) + 0x1000;\n"), "{}", got[0]);
        assert!(got[0].contains("*(s16 *)p = i;"));
    }

    #[test]
    fn uses_the_halfword_offset_and_type() {
        let src = "void func_8002A1E0(u8 *q) {\n    s32 v = q[5];\n    *(u16 *)(q + 4) = v + 1;\n}\n";
        let got = run(src);
        assert_eq!(got.len(), 1);
        assert!(got[0].contains("s32 v = (*(u16 *)(q + 4) & 0xFF);"), "{}", got[0]);
    }

    #[test]
    fn leaves_writes_unrelated_offsets_and_wide_pointers() {
        // A byte written, not read.
        assert!(run("void func_8002A1E0(u8 *p) {\n    p[1] = 3;\n    *(s16 *)p = 0;\n}\n").is_empty());
        // No halfword at the even offset before the byte.
        assert!(run("void func_8002A1E0(u8 *p) {\n    s32 v = p[3];\n    *(s16 *)p = v;\n}\n").is_empty());
        // Not a byte pointer: `p[1]` is not the byte at p + 1.
        assert!(run("void func_8002A1E0(s16 *p) {\n    s32 v = p[1];\n    *(s16 *)p = v;\n}\n").is_empty());
        // Comparison is still a read.
        let got = run("void func_8002A1E0(u8 *p) {\n    if (p[1] == 2) {\n        *(s16 *)p = 0;\n    }\n}\n");
        assert_eq!(got.len(), 1);
        assert!(got[0].contains("if ((*(s16 *)p & 0xFF) == 2)"));
    }
}
