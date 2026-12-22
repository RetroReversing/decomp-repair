//! Rust-only repair: a record pointer for `D[index - 1]` written as the index stepped in place. m2c keeps the address,
//! `temp = ((arg1 - 1) * 8) + D;`, and reads fields off it; the source stepped the index (`arg1--;`) and read members
//! of an array of records, `D[arg1].field`. The record (members, size) comes from the offsets read, which a rule
//! cannot declare. A byte read cast at once (`(s8) temp->u8`) declares the member with the cast's type.
//!
//! An SN GCC 2.7.2 (`-O2`) function of 39 instructions: 60 with the pointer, 0 with the stepped index and members.
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, group, re, re_m, Edit};
use super::{cs, escape, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 188,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "record_pointer_index";

type Text = Vec<char>;

fn s(t: &[char]) -> String {
    t.iter().collect()
}

fn esc(t: &str) -> String {
    s(&escape(&cs(t)))
}

fn number(t: &str) -> Option<i64> {
    t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")).map_or_else(|| t.parse().ok(), |h| i64::from_str_radix(h, 16).ok())
}

fn size_of(ty: &str) -> i64 {
    match ty {
        "u8" | "s8" => 1,
        "u16" | "s16" => 2,
        _ => 4,
    }
}

fn all(clean: &[char], pattern: &str, lo: usize, hi: usize) -> Vec<(usize, usize, Vec<String>)> {
    let pattern = re_m(pattern);
    finditer(&pattern, clean, lo, hi)
        .iter()
        .map(|m| (m[0].unwrap(), m[1].unwrap(), (1..m.len() / 2).map(|i| s(group(clean, m, i))).collect()))
        .collect()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let (lo, hi) = (part.opening + 1, part.end);
    let number_re = r"(0x[0-9A-Fa-f]+|\d+)";
    let pattern = format!(
        r"^[ \t]*([A-Za-z_]\w*)\s*=\s*\(\s*\(\s*([A-Za-z_]\w*)\s*(?:-\s*{number_re}\s*)?\)\s*\*\s*{number_re}\s*\)\s*\+\s*([A-Za-z_]\w*)\s*;[ \t]*\r?\n"
    );
    let mut out = vec![];
    for (start, end, g) in all(clean, &pattern, lo, hi) {
        let (pointer, index, symbol) = (&g[0], &g[1], &g[4]);
        let less = if g[2].is_empty() { 0 } else { number(&g[2]).unwrap_or(0) };
        let Some(stride) = number(&g[3]) else { continue };
        let declared = all(clean, &format!(r"^[ \t]*extern[ \t]+(?:char|u8|s8|unsigned char)[ \t]+{}[ \t]*\[[ \t]*\][ \t]*;[ \t]*\r?\n", esc(symbol)), 0, part.opening);
        let decl_line = all(clean, &format!(r"^[ \t]*(?:[A-Za-z_]\w*[ \t]+)+\*[ \t]*{}[ \t]*;[ \t]*\r?\n", esc(pointer)), lo, hi);
        let (Some(declared), Some(decl_line)) = (declared.first(), decl_line.first()) else { continue };
        if all(clean, &format!(r"\b{}\b", esc(symbol)), lo, hi).len() != 1 {
            continue;
        }
        let read = format!(
            r"(?:\(\s*(s8|u8|s16|u16)\s*\)\s*)?M2C_FIELD\(\s*{}\s*,\s*([su](?:8|16|32)|f32)\s*\*\s*,\s*{number_re}\s*\)",
            esc(pointer)
        );
        let reads = all(clean, &read, lo, hi);
        // Every use of the pointer is one of those reads.
        let uses = all(clean, &format!(r"(?<![\w.>]){}\b", esc(pointer)), lo, hi).len();
        if reads.is_empty() || uses != reads.len() + 2 || reads.iter().any(|r| r.0 < end) {
            continue;
        }
        let mut members: Vec<(i64, String)> = vec![];
        let mut fits = true;
        for r in &reads {
            let Some(offset) = number(&r.2[2]) else { continue };
            let cast = &r.2[0];
            let ty = if !cast.is_empty() && size_of(cast) == size_of(&r.2[1]) { cast.clone() } else { r.2[1].clone() };
            match members.iter().find(|m| m.0 == offset) {
                Some(m) => fits &= m.1 == ty,
                None => members.push((offset, ty)),
            }
        }
        members.sort();
        let record = format!("__repair_record_{symbol}");
        let mut body = String::new();
        let mut at = 0;
        for (offset, ty) in &members {
            fits &= *offset >= at && offset % size_of(ty) == 0;
            if *offset > at {
                body.push_str(&format!(" u8 pad_{at:X}[{}];", offset - at));
            }
            body.push_str(&format!(" {ty} field_{offset:X};"));
            at = offset + size_of(ty);
        }
        if !fits || at > stride {
            continue;
        }
        if at < stride {
            body.push_str(&format!(" u8 pad_{at:X}[{}];", stride - at));
        }
        let header = format!("typedef struct {{{body} }} {record};\nextern {record} {symbol}[];\n");
        // Stepping the index changes what later statements see: only when nothing else reads it.
        let index_uses = all(clean, &format!(r"(?<![\w.>]){}\b", esc(index)), end, hi);
        let mut choices: Vec<(bool, String)> = vec![];
        if less != 0 {
            if index_uses.is_empty() {
                choices.push((true, index.clone()));
            }
            choices.push((false, format!("{index} - {less}")));
        } else {
            choices.push((false, index.clone()));
        }
        for (step, subscript) in choices {
            let indent: String = clean[start..].iter().take_while(|c| **c == ' ' || **c == '\t').collect();
            let statement = match (step, less) {
                (false, _) => String::new(),
                (true, 1) => format!("{indent}{index}--;\n"),
                (true, _) => format!("{indent}{index} -= {less};\n"),
            };
            let mut edits: Vec<Edit> =
                vec![(declared.0, declared.1, cs(&header)), (decl_line.0, decl_line.1, vec![]), (start, end, cs(&statement))];
            for r in &reads {
                let Some(offset) = number(&r.2[2]) else { continue };
                edits.push((r.0, r.1, cs(&format!("{symbol}[{subscript}].field_{offset:X}"))));
            }
            out.push((cs(FAMILY), edit(source, &edits)));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "record_pointer_index.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_index_is_stepped_and_the_reads_become_members() {
        let src = "extern char D_1000[];\nvoid f(s32 a) {\n    void *p;\n\n    p = ((a - 1) * 8) + D_1000;\n    g((s8) M2C_FIELD(p, u8 *, 1), M2C_FIELD(p, s8 *, 7));\n}\n";
        let out = variants(&cs(src), &cs("f"));
        assert_eq!(out.len(), 2);
        let txt = s(&out[0].1);
        assert!(txt.contains("typedef struct { u8 pad_0[1]; s8 field_1; u8 pad_2[5]; s8 field_7; } __repair_record_D_1000;\nextern __repair_record_D_1000 D_1000[];"), "{txt}");
        assert!(txt.contains("    a--;\n    g(D_1000[a].field_1, D_1000[a].field_7);") && !txt.contains("void *p"), "{txt}");
        assert!(variants(&cs(&src.replace("    g(", "    h(p);\n    g(")), &cs("f")).is_empty());
    }
}
