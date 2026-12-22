//! Rust-only repair: m2c's two stores to one scalar global, `G = a; G = b;`, where the target stores the second
//! value past it (`sh ..., %lo(G)($at)` then `sw ..., %lo(G+4)($at)`), written as the record the game declared there,
//! defined in the unit (a tentative definition, not `extern`), with a member store for each:
//!
//! ```c
//! typedef struct { s16 field_0; s16 pad_2[1]; s32 field_4; } __repair_record_D_80128DC8;  // pad only when needed
//! __repair_record_D_80128DC8 D_80128DC8;
//! ...
//! D_80128DC8.field_0 = 1;
//! D_80128DC8.field_4 = (s32) arg0;
//! ```
//!
//! m2c named both stores after the record's first member (the second one's own label never reached its draft), so
//! the C stores twice to one address: no family can fix that from the source alone, and the target's assembly says
//! where the second store goes and how wide it is. An IDO 5.3 `-O1 -mips1` message sender (28 instructions, a mailbox
//! record of a halfword command and a word argument jammed into a queue) scored 205 as m2c wrote it, 320 with the
//! record declared `extern` (a second `lui $at, %hi(G+4)` for the word store), and 0 with the record defined in the
//! unit: the target shares one `lui $at` across both members. A matched sibling in the same game declares its
//! mailbox record the same way. That IDO's `as1` shares `%hi` across members only for a symbol defined in the unit
//! is a hypothesis drawn from these probes (`tentative_global_pair_direct` saw the same on two byte externs); IDO's
//! source is not public.
//!
//! A second store whose symbol the project renamed (`%lo(gName)($at)`) has no address in its text: it is taken as the
//! next slot of the same width when it goes through the very `$at` of the first store. An N64 `ido-7.1 -O1` function
//! copying a position of three floats into globals: 150 as m2c wrote it, 0 with the record.
//!
//! Offered only when the two stores are adjacent statements, the target stores the global's declared width at its
//! own address and another store at a positive, aligned offset within 64 bytes, and no declaration in the source
//! already names that address (`tentative_global_pair_direct` covers two declared neighbours). Other reads of the
//! global become reads of the first member; `&G` stays the record's address. The second value is cast to the
//! member's type unless it is a literal.
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, group, re, re_m, Edit};
use super::{cs, escape, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "overwritten_global_record_pair",
    families: &["overwritten_global_record_pair"],
    needs: &["source", "name", "asm"],
    order: 185,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "overwritten_global_record_pair";
const LIMIT: usize = 4;
const MAX_OFFSET: i64 = 64;

type Text = Vec<char>;

fn s(t: &[char]) -> String {
    t.iter().collect()
}

fn scalar_size(ty: &str) -> Option<i64> {
    match ty {
        "u8" | "s8" | "M2C_UNK8" => Some(1),
        "u16" | "s16" | "M2C_UNK16" => Some(2),
        "u32" | "s32" | "f32" | "M2C_UNK" | "M2C_UNK32" => Some(4),
        _ => None,
    }
}

/// The member type a store instruction writes.
fn store_type(op: &str) -> Option<(&'static str, i64)> {
    match op {
        "sb" => Some(("s8", 1)),
        "sh" => Some(("s16", 2)),
        "sw" => Some(("s32", 4)),
        "swc1" => Some(("f32", 4)),
        _ => None,
    }
}

fn hex_address(sym: &str) -> Option<i64> {
    let hex = sym.strip_prefix("D_")?;
    if hex.len() < 6 || hex.len() > 8 {
        return None;
    }
    i64::from_str_radix(hex, 16).ok()
}

fn number(t: &str) -> Option<i64> {
    let t = t.trim();
    match t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        Some(h) => i64::from_str_radix(h, 16).ok(),
        None => t.parse().ok(),
    }
}

/// Each `%lo` store of the target: (op, symbol, offset written after it).
fn stores(asm: &[char]) -> Vec<(String, String, i64)> {
    let pat = re(r"\b(sb|sh|sw|swc1)\s+\$\w+\s*,\s*%lo\(\s*([A-Za-z_]\w*)\s*(?:\+\s*(0[xX][0-9A-Fa-f]+|\d+)\s*)?\)");
    let mut out = vec![];
    for m in finditer(&pat, asm, 0, asm.len()) {
        let off = group(asm, &m, 3);
        let off = if off.is_empty() { Some(0) } else { number(&s(off)) };
        if let Some(off) = off {
            out.push((s(group(asm, &m, 1)), s(group(asm, &m, 2)), off));
        }
    }
    out
}

/// The offset from `base` of a store to `sym + off`, when it can be told.
fn relative(base: &str, sym: &str, off: i64) -> Option<i64> {
    if sym == base {
        return Some(off);
    }
    Some(hex_address(sym)? + off - hex_address(base)?)
}

/// Project names (no address in them) the target stores to through the `$at` of the store to `base` itself, with
/// nothing writing `$at` between: the assembler shares one `lui` only for a neighbour, so the second member.
fn shared_at_names(asm: &[char], base: &str) -> Vec<(String, String)> {
    let store = re(r"\b(sb|sh|sw|swc1)\s+\$\w+\s*,\s*%lo\(\s*([A-Za-z_]\w*)\s*\)\s*\(\s*\$at\s*\)");
    let writes_at = re(r"\b[a-z][a-z0-9.]*\s+\$at\b");
    let mut out = vec![];
    let mut held = false;
    for line in s(asm).lines() {
        let line: Text = line.chars().collect();
        if let Some(m) = finditer(&store, &line, 0, line.len()).first() {
            let sym = s(group(&line, m, 2));
            if sym == base {
                held = true;
            } else if held && hex_address(&sym).is_none() {
                out.push((s(group(&line, m, 1)), sym));
            }
        } else if !finditer(&writes_at, &line, 0, line.len()).is_empty() {
            held = false;
        }
    }
    out
}

fn is_ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// Every whole-word occurrence of `sym` in `t[start..end]`.
fn occurrences(t: &[char], start: usize, end: usize, sym: &str) -> Vec<usize> {
    let needle: Vec<char> = sym.chars().collect();
    let n = needle.len();
    let mut out = vec![];
    let mut i = start;
    while i + n <= end {
        if t[i..i + n] == needle[..]
            && (i == 0 || !is_ident_char(t[i - 1]))
            && (i + n >= t.len() || !is_ident_char(t[i + n]))
        {
            out.push(i);
            i += n;
        } else {
            i += 1;
        }
    }
    out
}

fn is_literal(v: &str) -> bool {
    let v = v.trim().trim_start_matches('-').trim_end_matches(['u', 'U', 'l', 'L']);
    number(v).is_some()
}

fn declared_elsewhere(clean: &[char], end: usize, addr: i64) -> bool {
    let decl = re_m(r"^[ \t]*(?:extern[ \t]+)?[A-Za-z_][\w \t\*]*?\b(D_[0-9A-Fa-f]{6,8})\b");
    finditer(&decl, clean, 0, end).iter().any(|m| hex_address(&s(group(clean, m, 1))) == Some(addr))
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    if asm.is_empty() {
        return vec![];
    }
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let targets = stores(asm);
    if targets.is_empty() {
        return vec![];
    }
    let ext = re_m(r"^([ \t]*)extern[ \t]+([A-Za-z_]\w*)[ \t]+([A-Za-z_]\w*)[ \t]*;[ \t]*\r?\n?");
    let mut out: Vec<(Text, Text)> = vec![];
    for m in finditer(&ext, clean, 0, part.opening) {
        let (d0, d1) = (m[0].unwrap(), m[1].unwrap());
        let indent = s(group(source, &m, 1));
        let ty = s(group(source, &m, 2));
        let sym = s(group(source, &m, 3));
        let Some(size) = scalar_size(&ty) else { continue };
        let record = format!("__repair_record_{sym}");
        if !occurrences(clean, 0, clean.len(), &record).is_empty() {
            continue;
        }
        // The target stores the declared width at the global's own address.
        let own = targets.iter().any(|(op, t, off)| {
            relative(&sym, t, *off) == Some(0) && store_type(op).map(|x| x.1) == Some(size)
        });
        if !own {
            continue;
        }
        // m2c's two adjacent stores to it.
        let esc = s(&escape(&cs(&sym)));
        let pair = re_m(&format!(
            r"^([ \t]*){esc}[ \t]*=(?!=)[ \t]*([^;]+?)[ \t]*;[ \t]*\r?\n[ \t]*({esc})[ \t]*=(?!=)[ \t]*([^;]+?)[ \t]*;"
        ));
        let pairs = finditer(&pair, clean, part.opening + 1, part.end);
        if pairs.len() != 1 {
            continue;
        }
        let pm = &pairs[0];
        let second_lhs = pm[6].unwrap();
        let (v0, v1) = (pm[8].unwrap(), pm[9].unwrap());
        let value = s(&source[v0..v1]);
        let mut offsets: Vec<(i64, &'static str, i64)> = vec![];
        for (op, t, off) in &targets {
            let (Some(k), Some((mty, w))) = (relative(&sym, t, *off), store_type(op)) else { continue };
            if k <= 0 || k >= MAX_OFFSET || k % w != 0 || k < size || offsets.iter().any(|o| o.0 == k) {
                continue;
            }
            if declared_elsewhere(clean, part.opening, hex_address(&sym).map_or(i64::MIN, |a| a + k)) {
                continue;
            }
            offsets.push((k, mty, w));
        }
        // A renamed neighbour has no address to read: it sits at the next slot of its own width.
        for (op, _) in shared_at_names(asm, &sym) {
            let Some((mty, w)) = store_type(&op) else { continue };
            let k = (size + w - 1) / w * w;
            if w == size && !offsets.iter().any(|o| o.0 == k) {
                offsets.push((k, mty, w));
            }
        }
        for (k, mty, w) in offsets {
            let natural = (size + w - 1) / w * w;
            let pad = if natural == k {
                String::new()
            } else {
                format!(" u8 pad_{:X}[{}];", size, k - size)
            };
            let decl = format!(
                "{indent}typedef struct {{ {ty} field_0;{pad} {mty} field_{k:X}; }} {record};\n{indent}{record} {sym};\n"
            );
            let mut edits: Vec<Edit> = vec![(d0, d1, cs(&decl))];
            let mut bad = false;
            for at in occurrences(clean, part.opening + 1, part.end, &sym) {
                let mut p = at;
                while p > 0 && (clean[p - 1] == ' ' || clean[p - 1] == '\t') {
                    p -= 1;
                }
                let after = clean.get(at + sym.len()).copied().unwrap_or(' ');
                if after == '.' || after == '[' || (p > 0 && (clean[p - 1] == '.' || clean[p - 1] == '>')) {
                    bad = true;
                    break;
                }
                if p > 0 && clean[p - 1] == '&' && (p < 2 || clean[p - 2] != '&') {
                    continue;
                }
                let member = if at == second_lhs { format!("{sym}.field_{k:X}") } else { format!("{sym}.field_0") };
                edits.push((at, at + sym.len(), cs(&member)));
            }
            if bad {
                break;
            }
            if !is_literal(&value) {
                let simple = value.chars().all(is_ident_char);
                let cast = if simple { format!("({mty}) {value}") } else { format!("({mty}) ({value})") };
                edits.push((v0, v1, cs(&cast)));
            }
            let child = edit(source, &edits);
            if child != source {
                let item = (cs(FAMILY), child);
                if !out.contains(&item) {
                    out.push(item);
                }
                if out.len() >= LIMIT {
                    return out;
                }
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "overwritten_global_record_pair.variants" => {
            let asm = if a.len() > 2 { text(a[2]) } else { vec![] };
            let v = variants(&text(a[0]), &text(a[1]), &asm);
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "\
M2C_UNK osJamMesg(M2C_UNK *, s16 *, M2C_UNK);       /* extern */
M2C_UNK osRecvMesg(M2C_UNK *, M2C_UNK *, M2C_UNK);  /* extern */
extern M2C_UNK D_80128D18;
extern M2C_UNK D_80128D50;
extern s16 D_80128DC8;

void func_80088BA4(void *arg0) {
    M2C_UNK sp1C;
    void *sp18;

    sp18 = arg0;
    if (M2C_FIELD(arg0, s32 *, 0x88) != 1) {
        D_80128DC8 = 1;
        D_80128DC8 = arg0;
        osJamMesg(&D_80128D50, &D_80128DC8, 0);
        osRecvMesg(&D_80128D18, &sp1C, 1);
    }
}
";

    const ASM: &str = "\
addiu      $t8, $zero, 0x1
lui        $at, %hi(D_80128DC8)
lui        $a0, %hi(D_80128D50)
lui        $a1, %hi(D_80128DC8)
sh         $t8, %lo(D_80128DC8)($at)
sw         $t6, %lo(D_80128DCC)($at)
addiu      $a1, $a1, %lo(D_80128DC8)
";

    #[test]
    fn mailbox_pair_becomes_a_defined_record() {
        // IDO 5.3 -O1: 205 as m2c wrote it, 320 with an extern record, 0 with this child.
        let out = variants(&cs(SRC), &cs("func_80088BA4"), &cs(ASM));
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].0, cs(FAMILY));
        let txt = s(&out[0].1);
        assert!(txt.contains(
            "typedef struct { s16 field_0; s32 field_4; } __repair_record_D_80128DC8;\n__repair_record_D_80128DC8 D_80128DC8;\n"
        ));
        assert!(!txt.contains("extern s16 D_80128DC8;"));
        assert!(txt.contains("        D_80128DC8.field_0 = 1;\n        D_80128DC8.field_4 = (s32) arg0;\n"));
        assert!(txt.contains("osJamMesg(&D_80128D50, &D_80128DC8, 0);"));
    }

    #[test]
    fn offset_written_after_the_symbol_and_padding() {
        let src = "\
extern u8 D_80200000;

void f(s32 a, s32 b) {
    D_80200000 = a;
    D_80200000 = b + 1;
}
";
        let asm = "sb $t6, %lo(D_80200000)($at)\nsw $t7, %lo(D_80200000+0x8)($at)\n";
        let out = variants(&cs(src), &cs("f"), &cs(asm));
        assert_eq!(out.len(), 1);
        let txt = s(&out[0].1);
        assert!(txt.contains("typedef struct { u8 field_0; u8 pad_1[7]; s32 field_8; } __repair_record_D_80200000;"));
        assert!(txt.contains("D_80200000.field_0 = a;\n    D_80200000.field_8 = (s32) (b + 1);"));
    }

    #[test]
    fn a_renamed_neighbour_through_the_same_at() {
        let src = "\
extern f32 D_80200000;
extern f32 gSecond;

void f(void *p) {
    D_80200000 = M2C_FIELD(p, f32 *, 0x28);
    D_80200000 = M2C_FIELD(p, f32 *, 0x2C);
}
";
        let asm = "lui $at, %hi(D_80200000)\nswc1 $f4, %lo(D_80200000)($at)\nnop\nswc1 $f6, %lo(gSecond)($at)\n";
        let out = variants(&cs(src), &cs("f"), &cs(asm));
        assert_eq!(out.len(), 1);
        let txt = s(&out[0].1);
        assert!(txt.contains("typedef struct { f32 field_0; f32 field_4; } __repair_record_D_80200000;"));
        assert!(txt.contains("D_80200000.field_4 = (f32) (M2C_FIELD(p, f32 *, 0x2C));"));
        // Its own lui: the neighbour could be anywhere.
        let apart = asm.replace("nop\n", "lui $at, %hi(gSecond)\n");
        assert!(variants(&cs(src), &cs("f"), &cs(&apart)).is_empty());
    }

    #[test]
    fn declines_without_asm_or_a_second_address() {
        assert!(variants(&cs(SRC), &cs("func_80088BA4"), &[]).is_empty());
        let own_only = "sh $t8, %lo(D_80128DC8)($at)\nsh $t6, %lo(D_80128DC8)($at)\n";
        assert!(variants(&cs(SRC), &cs("func_80088BA4"), &cs(own_only)).is_empty());
        // A declared neighbour is tentative_global_pair_direct's case.
        let declared = SRC.replace("extern s16 D_80128DC8;", "extern s16 D_80128DC8;\nextern s32 D_80128DCC;");
        assert!(variants(&cs(&declared), &cs("func_80088BA4"), &cs(ASM)).is_empty());
        // Stores that are not adjacent statements are not m2c's lost label.
        let apart = SRC.replace("        D_80128DC8 = arg0;\n", "").replace(
            "        osRecvMesg(&D_80128D18, &sp1C, 1);\n",
            "        osRecvMesg(&D_80128D18, &sp1C, 1);\n        D_80128DC8 = arg0;\n",
        );
        assert!(variants(&cs(&apart), &cs("func_80088BA4"), &cs(ASM)).is_empty());
    }

    #[test]
    fn dispatch_returns_the_child() {
        // Arguments arrive encoded (`fmt::text`); without the asm the family declines.
        assert!(dispatch("overwritten_global_record_pair.variants", &["\"x\"", "\"f\""]).is_some());
        assert!(dispatch("overwritten_global_record_pair.variants", &["\"x\"", "\"f\"", "\"\""]).is_some());
        assert_eq!(dispatch("other.variants", &[]), None);
    }
}
