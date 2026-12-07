//! Two or more reads or writes `*(T *)(base + index * STRIDE + K)` off one base, index and stride, written as members
//! of a record array: `((Rec *)(base + K0))[index].fK`, with `Rec` a STRIDE-byte record declared before the function
//! (K0 the lowest offset, each member at `K - K0`).
//!
//! Why (IDO 7.1 -O2, measured): the byte-offset sum gives `addu $v0, $t7, $a3` (the scaled index first); the record
//! array's element address is the base plus the scaled index, `addu $v0, $a3, $t7`, the target's. No other spelling
//! of the sum (`index * S + base`, `(s32)` sums, a pointer local) moved it.
//!
//! Case: a 37-instruction N64 matrix setter (IDO 7.1 `-O2 -mips2 -G 0`, built as C++): copies three floats from the
//! record `arg0[0x228]` of a 20-byte table at `arg0 + 0x1D4` and passes two of its words to calls. After the frame
//! fixes (`offset_pointer_local_inline`) the score was 10, two `addu` rows; the record view: 10 -> 0.
use super::csource::{blank, find};
use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "strided_sum_record_view",
    families: &["strided_sum_record_view"],
    needs: &["source", "name"],
    order: 184,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "strided_sum_record_view";

fn size_of(t: &str) -> Option<i64> {
    Some(match t {
        "s8" | "u8" | "char" => 1,
        "s16" | "u16" | "short" => 2,
        "s32" | "u32" | "f32" | "int" | "float" | "void *" => 4,
        _ => return None,
    })
}

fn number(t: &str) -> Option<i64> {
    let t = t.trim();
    if let Some(h) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        i64::from_str_radix(h, 16).ok()
    } else {
        t.parse().ok()
    }
}

struct Access {
    start: usize,
    end: usize,
    ty: String,
    offset: i64,
}

/// A record name no identifier in the text uses yet.
fn record_name(source: &[char]) -> String {
    let text: String = source.iter().collect();
    (0..).map(|n| if n == 0 { "StridedRecord".to_string() } else { format!("StridedRecord{n}") })
        .find(|name| !text.contains(name.as_str()))
        .unwrap()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some((fs, fe)) = find(source, name) else {
        return vec![];
    };
    let masked = blank(source);
    let Some(body) = (fs..fe).find(|&k| masked[k] == '{') else {
        return vec![];
    };
    // `*(T *)(base + index * S + K)`: base a name, index a name or `name[N]`.
    let rx = re(r"\*[ \t]*\([ \t]*(s8|u8|char|s16|u16|short|s32|u32|f32|int|float)[ \t]*\*[ \t]*\)[ \t]*\([ \t]*([A-Za-z_]\w*)[ \t]*\+[ \t]*([A-Za-z_]\w*(?:[ \t]*\[[ \t]*(?:0x[0-9A-Fa-f]+|\d+)[ \t]*\])?)[ \t]*\*[ \t]*(0x[0-9A-Fa-f]+|\d+)[ \t]*\+[ \t]*(0x[0-9A-Fa-f]+|\d+)[ \t]*\)");
    let mut groups: Vec<((String, String, i64), Vec<Access>)> = Vec::new();
    for m in finditer(&rx, &masked, body, fe) {
        let ty: String = group(source, &m, 1).iter().collect();
        let base: String = group(source, &m, 2).iter().collect();
        let index: String = group(source, &m, 3).iter().filter(|c| !c.is_whitespace()).collect();
        let (Some(stride), Some(offset)) = (number(&group(source, &m, 4).iter().collect::<String>()),
                                            number(&group(source, &m, 5).iter().collect::<String>())) else {
            continue;
        };
        let access = Access { start: m[0].unwrap(), end: m[1].unwrap(), ty, offset };
        let key = (base, index, stride);
        match groups.iter_mut().find(|(k, _)| *k == key) {
            Some((_, list)) => list.push(access),
            None => groups.push((key, vec![access])),
        }
    }
    let mut out: Vec<(Vec<char>, Vec<char>)> = Vec::new();
    for ((base, index, stride), list) in groups {
        let low = list.iter().map(|a| a.offset).min().unwrap();
        // The members: one type per offset, inside the record, not overlapping.
        let mut members: Vec<(i64, String)> = Vec::new();
        let mut ok = stride > 0 && stride <= 0x400;
        for a in &list {
            let at = a.offset - low;
            match members.iter().find(|(o, _)| *o == at) {
                Some((_, t)) => ok &= *t == a.ty,
                None => members.push((at, a.ty.clone())),
            }
        }
        members.sort();
        if members.len() < 2 {
            continue;
        }
        let mut cursor = 0;
        let mut fields = String::new();
        for (at, ty) in &members {
            let size = size_of(ty).unwrap();
            if *at < cursor || at % size != 0 || at + size > stride {
                ok = false;
                break;
            }
            if *at > cursor {
                fields.push_str(&format!("    u8 pad{:X}[0x{:X}];\n", cursor, at - cursor));
            }
            fields.push_str(&format!("    {ty} f{at:X};\n"));
            cursor = at + size;
        }
        if !ok {
            continue;
        }
        if cursor < stride {
            fields.push_str(&format!("    u8 pad{:X}[0x{:X}];\n", cursor, stride - cursor));
        }
        let rec = record_name(source);
        let mut next = source.to_vec();
        let mut edits: Vec<(usize, usize, String)> = list.iter().map(|a| {
            (a.start, a.end, format!("((({rec} *)({base} + 0x{low:X}))[{index}].f{:X})", a.offset - low))
        }).collect();
        edits.sort_by_key(|e| e.0);
        for (s, e, rep) in edits.into_iter().rev() {
            next.splice(s..e, rep.chars());
        }
        let decl = format!("typedef struct {{\n{fields}}} {rec};\n");
        next.splice(fs..fs, decl.chars());
        if !out.iter().any(|(_, t)| *t == next) {
            out.push((cs(FAMILY), next));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "strided_sum_record_view.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    const SRC: &str = "void m(f32 *);\ns32 g(f32 *, s32, s32);\nvoid f(u8 *arg0)\n{\n\
  m((f32 *)(arg0 + 0x18));\n\
  *(f32 *)(arg0 + 0x48) = *(f32 *)(arg0 + arg0[0x228] * 0x14 + 0x1D4);\n\
  *(f32 *)(arg0 + 0x4C) = *(f32 *)(arg0 + arg0[0x228] * 0x14 + 0x1D8);\n\
  g((f32 *)(arg0 + 0x18), *(s32 *)(arg0 + arg0[0x228] * 0x14 + 0x1E0), 0x7A);\n\
  g((f32 *)(arg0 + 0x18), *(s32 *)(arg0 + arg0[0x228] * 0x14 + 0x1E4), 0x78);\n}\n";

    #[test]
    fn strided_sums_become_one_record_array() {
        let out = texts(SRC);
        assert_eq!(out.len(), 1, "{out:?}");
        let t = &out[0];
        assert!(t.starts_with("void m(f32 *);\ns32 g(f32 *, s32, s32);\ntypedef struct {\n    f32 f0;\n    f32 f4;\n    u8 pad8[0x4];\n    s32 fC;\n    s32 f10;\n} StridedRecord;\nvoid f(u8 *arg0)\n"), "{t}");
        assert!(t.contains("*(f32 *)(arg0 + 0x48) = (((StridedRecord *)(arg0 + 0x1D4))[arg0[0x228]].f0);"), "{t}");
        assert!(t.contains("g((f32 *)(arg0 + 0x18), (((StridedRecord *)(arg0 + 0x1D4))[arg0[0x228]].f10), 0x78);"), "{t}");
        assert!(!t.contains("* 0x14"), "{t}");
    }

    #[test]
    fn one_access_or_a_member_past_the_stride_is_left_alone() {
        let one = "void f(u8 *arg0)\n{\n  *(f32 *)(arg0 + 4) = *(f32 *)(arg0 + arg0[1] * 0x14 + 0x1D4);\n}\n";
        assert!(texts(one).is_empty());
        let wide = SRC.replace("0x1E4", "0x1E8");
        assert!(texts(&wide).is_empty(), "{:?}", texts(&wide));
        let clash = SRC.replace("*(s32 *)(arg0 + arg0[0x228] * 0x14 + 0x1E0)", "*(s16 *)(arg0 + arg0[0x228] * 0x14 + 0x1D8)");
        assert!(texts(&clash).is_empty(), "{:?}", texts(&clash));
    }
}
