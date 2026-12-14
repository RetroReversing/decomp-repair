//! Rust-only repair: a global m2c declared as a scalar (`extern s32 D_x;`) but reached only through raw byte offsets
//! of its *value* (`*(s32 *)((s8 *)D_x + 0x220C) = 1;`), written as a record at the symbol's *address*
//! (`typedef struct { char pad0[0x220C]; s32 m220C; } D_x_rec; extern volatile D_x_rec D_x; D_x.m220C = 1;`).
//!
//! The target builds the symbol's address (`lui $v0, %hi(D_x); addiu $v0, $v0, %lo(D_x); sw $v1, 0x220C($v0)`),
//! where the draft loads a pointer from it (`lw $v1, %lo(D_x)($v0)`). A plain struct field folds the offset into the
//! relocation (`sw $v1, %lo(D_x+0x220C)($at)`), one instruction short; a `volatile` record keeps the base and the
//! offset apart, as the target does (observed with SN GCC 2.8.1; a hypothesis that it holds for other GCCs too). The
//! volatile store is then scheduled above the plain read-modify-writes just before it, so a second set of children
//! also makes one (or every) global the block read-modify-writes `volatile` (a frame counter the game polls
//! elsewhere): the two edits only pay off together, so each child carries both.
//!
//! Measured on an N64 game's 42-instruction frame-swap routine (SN GCC 2.8.1 `-G0 -mips3 -O2 -mgas -meb
//! -mcpu=VR4300 -mhard-float -mfp64`): the saved best went 210 -> 0 with the child that also makes the frame counter
//! volatile; the record alone scored 540, the plain record 1000.
//!
//! A saved best that already has the record (`typedef struct { char pad0[0x2208]; s32 m2208; ... } R; extern R D_x;`,
//! read as `D_x.m2208`) gets the same idea per member (`typed_children`): the fences a search left around the body
//! (`do { ... } while (0);`) opened, each plain scalar global the function only assigns made `volatile`, and a subset
//! of the record's members read or written through `*(volatile T *)&D_x.mN`, every subset of up to four members as
//! one child each. Making the whole record volatile also pins the member stored from a parameter, which the target
//! schedules freely. Measured on an N64 game's 21-instruction RSP task start (SN GCC 2.8.1 `-G0 -mips3 -O2 -mgas
//! -meb -mcpu=VR4300 -mhard-float -mfp64`): the saved best (fenced, plain record) 340 -> 0 with the flag cleared
//! before it, the busy flag read and the started flag written volatile and the fence opened; the fence kept scored
//! 180, the whole record volatile 1010, any one edit alone 160 or worse.
use super::scaffold_strip;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, span, Edit};
use super::{cs, RustRepairMeta};
use std::collections::BTreeMap;

const FAMILY: &str = "volatile_symbol_field_store";
const LIMIT: usize = 8;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 120,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FIELD: &str = r"(?:unsigned\s+(?:char|short|int)|signed\s+(?:char|short|int)|[su](?:8|16|32)|f32|char|short|int|void\s*\*)";
const SCALAR: &str = r"(?:unsigned\s+(?:char|short|int|long)|signed\s+(?:char|short|int)|[su](?:8|16|32)|char|short|int|long)";
const NUMBER: &str = r"0[xX][0-9a-fA-F]+|[0-9]+";

fn text(t: &[char]) -> String {
    t.iter().collect()
}

fn number(t: &str) -> Option<usize> {
    match t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        Some(h) => usize::from_str_radix(h, 16).ok(),
        None => t.parse().ok(),
    }
}

fn width(kind: &str) -> usize {
    let k: String = kind.split_whitespace().collect::<Vec<_>>().join(" ");
    match k.as_str() {
        "u8" | "s8" | "char" | "unsigned char" | "signed char" => 1,
        "u16" | "s16" | "short" | "unsigned short" | "signed short" => 2,
        _ => 4,
    }
}

/// One access: the span of `*(T *)((s8 *)SYM + OFF)`, its field type and offset.
struct Access {
    start: usize,
    end: usize,
    kind: String,
    offset: usize,
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let (lo, hi) = (part.opening + 1, part.end.saturating_sub(1));
    let access = re(&format!(
        r"\*\s*\(\s*({FIELD})\s*\*\s*\)\s*\(\s*\(\s*(?:s8|u8|char|signed\s+char|unsigned\s+char)\s*\*\s*\)\s*({IDENT})\s*\+\s*({NUMBER})\s*\)"
    ));
    let mut by_symbol: BTreeMap<String, Vec<Access>> = BTreeMap::new();
    for m in finditer(&access, clean, lo, hi) {
        let (start, end) = span(&m, 0);
        let Some(offset) = number(&text(group(clean, &m, 3))) else { continue };
        by_symbol.entry(text(group(clean, &m, 2))).or_default().push(Access {
            start,
            end,
            kind: text(group(clean, &m, 1)).split_whitespace().collect::<Vec<_>>().join(" "),
            offset,
        });
    }
    let mut out = vec![];
    for (symbol, accesses) in by_symbol {
        // The symbol's one file-scope declaration is a plain scalar or byte array, before the function.
        let decl = re_m(&format!(r"^[ \t]*extern\s+{SCALAR}\s+{symbol}\s*(?:\[\s*\])?\s*;[ \t]*$"));
        let decls = finditer(&decl, clean, 0, part.opening);
        if decls.len() != 1 {
            continue;
        }
        let (decl_start, decl_end) = span(&decls[0], 0);
        // Every other mention of the symbol is one of these accesses: nothing reads its value or address otherwise.
        let mention = re(&format!(r"(?<![\w.>])\b{symbol}\b"));
        if finditer(&mention, clean, 0, clean.len()).len() != accesses.len() + 1 {
            continue;
        }
        // Fields: one type per offset, aligned, not overlapping.
        let mut fields: BTreeMap<usize, String> = BTreeMap::new();
        let mut ok = true;
        for a in &accesses {
            let w = width(&a.kind);
            if a.offset % w != 0 || fields.get(&a.offset).is_some_and(|k| *k != a.kind) {
                ok = false;
            }
            fields.insert(a.offset, a.kind.clone());
        }
        let mut cursor = 0;
        let mut members = String::new();
        for (offset, kind) in &fields {
            if *offset < cursor {
                ok = false;
                break;
            }
            if *offset > cursor {
                members.push_str(&format!(" char pad{cursor:X}[0x{:X}];", offset - cursor));
            }
            members.push_str(&format!(" {kind} m{offset:X};"));
            cursor = offset + width(kind);
        }
        if !ok || members.contains("void *") && fields.iter().any(|(o, k)| k.starts_with("void") && o % 4 != 0) {
            continue;
        }
        let record = format!("{symbol}_rec");
        let field_edits = |edits: &mut Vec<Edit>| {
            for a in &accesses {
                edits.push((a.start, a.end, cs(&format!("{symbol}.m{:X}", a.offset))));
            }
        };
        let declare = |qualifier: &str| {
            cs(&format!("typedef struct {{{members} }} {record};\nextern {qualifier}{record} {symbol};"))
        };
        // Plain globals the function read-modify-writes, declared plainly before it.
        let rmw = re(&format!(r"(?<![\w.>])\b({IDENT})\s*(?:[-+*/%&|^]|<<|>>)=|(?<![\w.>])\b({IDENT})\s*(?:\+\+|--)|(?:\+\+|--)\s*({IDENT})\b"));
        let mut counters: Vec<(String, (usize, usize))> = vec![];
        for m in finditer(&rmw, clean, lo, hi) {
            let g = (1..=3).find(|&k| m[2 * k].is_some()).map(|k| text(group(clean, &m, k))).unwrap_or_default();
            if g == symbol || counters.iter().any(|(c, _)| *c == g) {
                continue;
            }
            let d = re_m(&format!(r"^[ \t]*extern\s+({SCALAR})\s+{g}\s*;"));
            let found = finditer(&d, clean, 0, part.opening);
            if found.len() == 1 {
                counters.push((g, span(&found[0], 1)));
            }
        }
        let mut child = |qualifier: &str, pinned: &[&(String, (usize, usize))]| {
            let mut edits: Vec<Edit> = vec![(decl_start, decl_end, declare(qualifier))];
            field_edits(&mut edits);
            for (_, (start, _)) in pinned {
                edits.push((*start, *start, cs("volatile ")));
            }
            out.push((cs(FAMILY), edit(source, &edits)));
        };
        child("volatile ", &[]);
        child("", &[]);
        for c in &counters {
            child("volatile ", &[c]);
        }
        if counters.len() > 1 {
            let all: Vec<&(String, (usize, usize))> = counters.iter().collect();
            child("volatile ", &all);
        }
    }
    out.truncate(LIMIT);
    out.extend(typed_children(source, name));
    out
}

const TYPED_MEMBERS: usize = 4;

/// The per-member children of a record the source already declares (module docs).
fn typed_children(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let opened = scaffold_strip::unfence(source, name);
    let fenced = opened.is_some();
    let base: Vec<char> = opened.unwrap_or_else(|| source.to_vec());
    let Some(part) = view(&base, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let (lo, hi) = (part.opening + 1, part.end.saturating_sub(1));
    let typedef = re(r"typedef\s+struct\s*(?:\w+\s*)?\{([^{}]*)\}\s*(\w+)\s*;");
    let member = re(&format!(r"({FIELD})\s*(\w+)\s*;"));
    let mut out = vec![];
    for t in finditer(&typedef, clean, 0, part.opening) {
        let body = group(clean, &t, 1).to_vec();
        if !text(&body).contains("pad") {
            continue;
        }
        let tname = text(group(clean, &t, 2));
        let mut kinds: BTreeMap<String, String> = BTreeMap::new();
        for m in finditer(&member, &body, 0, body.len()) {
            kinds.insert(text(group(&body, &m, 2)), text(group(&body, &m, 1)).split_whitespace().collect::<Vec<_>>().join(" "));
        }
        let decl = re_m(&format!(r"^[ \t]*extern\s+{tname}\s+({IDENT})\s*;"));
        for d in finditer(&decl, clean, 0, part.opening) {
            let symbol = text(group(clean, &d, 1));
            let access = re(&format!(r"(?<![\w.>&])\b{symbol}\s*\.\s*(\w+)\b"));
            let found = finditer(&access, clean, lo, hi);
            let mention = re(&format!(r"(?<![\w.>])\b{symbol}\b"));
            if found.is_empty() || finditer(&mention, clean, lo, hi).len() != found.len() {
                continue;
            }
            let mut members: Vec<String> = vec![];
            let mut ok = true;
            for m in &found {
                let f = text(group(clean, m, 1));
                if !kinds.contains_key(&f) {
                    ok = false;
                }
                if !members.contains(&f) {
                    members.push(f);
                }
            }
            if !ok || members.is_empty() || members.len() > TYPED_MEMBERS {
                continue;
            }
            // Plain scalar globals the function only assigns (`G = v;`), declared before it.
            let store = re(&format!(r"(?<![\w.>*])\b({IDENT})\s*=(?!=)"));
            let mut pinned: Vec<usize> = vec![];
            let mut seen: Vec<String> = vec![];
            for m in finditer(&store, clean, lo, hi) {
                let g = text(group(clean, &m, 1));
                if seen.contains(&g) {
                    continue;
                }
                seen.push(g.clone());
                let gd = re_m(&format!(r"^[ \t]*extern\s+({SCALAR})\s+{g}\s*;"));
                let gds = finditer(&gd, clean, 0, part.opening);
                if gds.len() == 1 {
                    pinned.push(span(&gds[0], 1).0);
                }
            }
            if !fenced && pinned.is_empty() {
                continue;
            }
            let n = members.len();
            let mut masks: Vec<usize> = (1..(1usize << n)).collect();
            masks.sort_by_key(|m| std::cmp::Reverse(m.count_ones()));
            for mask in masks {
                let mut edits: Vec<Edit> = pinned.iter().map(|&p| (p, p, cs("volatile "))).collect();
                for m in &found {
                    let f = text(group(clean, m, 1));
                    let k = members.iter().position(|x| *x == f).unwrap();
                    if mask & (1 << k) != 0 {
                        let (s, e) = span(m, 0);
                        let kind = &kinds[&f];
                        let ptr = if kind.ends_with('*') { format!("{kind} volatile *") } else { format!("volatile {kind} *") };
                        edits.push((s, e, cs(&format!("(*({ptr})&{symbol}.{f})"))));
                    }
                }
                out.push((cs(FAMILY), edit(&base, &edits)));
            }
        }
    }
    out
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "volatile_symbol_field_store.variants" => Some(list(
            &variants(&text_arg(args[0]), &text_arg(args[1])),
            |(family, child)| tuple(&[s(family), s(child)]),
        )),
        _ => None,
    }
}

fn text_arg(a: &str) -> Vec<char> {
    super::fmt::text(a)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "s32 g();\nextern s32 D_80097030;\nextern s32 D_8009CBE0;\nextern s32 D_8009FE20;\n\nvoid f(void) {\n    g();\n    D_80097030 += 1;\n    D_8009CBE0 ^= 1;\n    (*(s32 *)((s8 *)D_8009FE20 + 0x220C)) = 1;\n}\n";

    fn children() -> Vec<String> {
        variants(&cs(SOURCE), &cs("f")).into_iter().map(|(_, c)| c.into_iter().collect()).collect()
    }

    #[test]
    fn writes_the_volatile_record_with_each_counter() {
        let rec = "typedef struct { char pad0[0x220C]; s32 m220C; } D_8009FE20_rec;\n";
        let base = SOURCE.replace("(*(s32 *)((s8 *)D_8009FE20 + 0x220C))", "(D_8009FE20.m220C)");
        let vol = base.replace("extern s32 D_8009FE20;", &format!("{rec}extern volatile D_8009FE20_rec D_8009FE20;"));
        let got = children();
        assert_eq!(got.len(), 5);
        assert_eq!(got[0], vol);
        assert_eq!(got[1], base.replace("extern s32 D_8009FE20;", &format!("{rec}extern D_8009FE20_rec D_8009FE20;")));
        // The measured match: the record and the frame counter volatile together, as one child.
        assert_eq!(got[2], vol.replace("extern s32 D_80097030;", "extern volatile s32 D_80097030;"));
        assert_eq!(got[3], vol.replace("extern s32 D_8009CBE0;", "extern volatile s32 D_8009CBE0;"));
        assert!(got[4].contains("extern volatile s32 D_80097030;") && got[4].contains("extern volatile s32 D_8009CBE0;"));
    }

    const TYPED: &str = "void load(void *);\nvoid go();\nextern s32 D_8009DE10;\n\ntypedef struct {\n    char pad0[0x2208];\n    s32 m2208;\n    s32 m220C;\n    void *m2210;\n} Rec;\nextern Rec D_8009FE20;\n\nvoid f(void *arg0) {\n    D_8009DE10 = 0;\n    do { D_8009FE20.m2210 = arg0; if (D_8009FE20.m2208 == 0) {\n        D_8009FE20.m220C = 1;\n        load(arg0);\n        go(arg0);\n    } } while (0);\n}\n";

    #[test]
    fn typed_record_members_volatile_with_the_fence_opened() {
        let got: Vec<String> = variants(&cs(TYPED), &cs("f")).into_iter().map(|(_, c)| c.into_iter().collect()).collect();
        assert_eq!(got.len(), 7);
        // The measured match: two of the three members volatile, the cleared flag volatile, no fence.
        let want = "(*(volatile s32 *)&D_8009FE20.m2208) == 0";
        let hit = got.iter().find(|c| c.contains(want) && c.contains("(*(volatile s32 *)&D_8009FE20.m220C) = 1;")
            && c.contains("{ D_8009FE20.m2210 = arg0;")).expect("the measured child");
        assert!(hit.contains("extern volatile s32 D_8009DE10;"));
        assert!(!hit.contains("while (0)"));
        assert!(got[0].contains("(*(void * volatile *)&D_8009FE20.m2210) = arg0;"));
    }

    #[test]
    fn typed_record_needs_every_mention_a_member() {
        let other = TYPED.replace("go(arg0);", "go(&D_8009FE20);");
        assert!(variants(&cs(&other), &cs("f")).is_empty());
        let plain = TYPED.replace("    D_8009DE10 = 0;\n", "").replace("do { ", "").replace(" } while (0);", "");
        assert!(variants(&cs(&plain), &cs("f")).is_empty());
    }

    #[test]
    fn keeps_symbols_read_any_other_way() {
        for (before, after) in [
            ("    g();\n", "    g(D_8009FE20);\n"),
            ("extern s32 D_8009FE20;", "extern s32 D_8009FE20;\nextern s32 D_8009FE20;"),
            ("0x220C", "0x220D"),
            ("extern s32 D_8009FE20;", "struct S *D_8009FE20;"),
        ] {
            assert!(variants(&cs(&SOURCE.replace(before, after)), &cs("f")).is_empty(), "{after}");
        }
    }
}
