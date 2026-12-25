//! stack_float_callee_buffer: a float buffer a callee fills, which m2c splits into an `M2C_UNK spA;` passed as
//! `&spA` and a `s32 spB[n];` of the elements read afterwards. When the target loads those elements straight into
//! float registers (`lwc1`), the two are one `f32 spA[]`: every `spB[k]` becomes `spA[k + (B - A) / 4]`, and the
//! reads lose the int-to-float conversion. The array is sized to the next stack home, or else to the last element.
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{group, re, re_m, span};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "stack_float_callee_buffer",
    families: &["stack_float_callee_buffer"],
    needs: &["source", "name", "asm"],
    order: 100,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "stack_float_callee_buffer";

type Text = Vec<char>;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// The sp offsets the target loads into a float register.
fn float_loads(asm: &str) -> Vec<u32> {
    let load = re(r"\blwc1[ \t]+\$?\w+,[ \t]*(0[xX][0-9a-fA-F]+|\d+)\(\$?sp\)");
    let text = cs(asm);
    load.find_all(&text)
        .iter()
        .filter_map(|m| {
            let n = st(group(&text, m, 1));
            match n.strip_prefix("0x").or_else(|| n.strip_prefix("0X")) {
                Some(hex) => u32::from_str_radix(hex, 16).ok(),
                None => n.parse().ok(),
            }
        })
        .collect()
}

/// The body with the buffer at `home` and the elements `spB[count]` joined, `size` elements long.
fn joined(body: &str, unk: &str, elements: &str, shift: u32, size: u32) -> Option<String> {
    let text = cs(body);
    let mut edits = vec![];
    for m in re(&format!(r"\b{elements}\b([ \t]*\[[ \t]*(\d+)[ \t]*\])?")).find_all(&text) {
        let (a, b) = span(&m, 0);
        let line = text[..a].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
        if st(&text[line..a]).trim() == "s32" {
            continue;
        }
        // Any use but a constant element read (the array passed on, indexed by a variable) is left alone.
        m[4]?;
        if st(&text[b..]).trim_start().starts_with('=') && !st(&text[b..]).trim_start().starts_with("==") {
            return None;
        }
        let k: u32 = st(group(&text, &m, 2)).parse().ok()?;
        edits.push((a, b, cs(&format!("{unk}[{}]", k + shift))));
    }
    for m in re(&format!(r"(&[ \t]*)?\b{unk}\b")).find_all(&text) {
        let (a, b) = span(&m, 0);
        let line = text[..a].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
        if st(&text[line..a]).trim() == "M2C_UNK" {
            continue;
        }
        m[2]?;
        edits.push((a, b, cs(unk)));
    }
    for (pattern, new) in [
        (format!(r"^[ \t]*s32[ \t]+{elements}[ \t]*\[[^\]\n]*\][ \t]*;[ \t]*\n"), String::new()),
        (format!(r"M2C_UNK[ \t]+{unk}[ \t]*;"), format!("f32 {unk}[{size}];")),
    ] {
        let m = re_m(&pattern).search(&text, 0)?;
        let (a, b) = span(&m, 0);
        edits.push((a, b, cs(&new)));
    }
    edits.sort_by_key(|e| e.0);
    Some(st(&edit(&text, &edits)))
}

/// The element shifts the target's loads allow: every element read must be one of them. m2c's own index can sit one
/// past the element the target loads (its `spB[0]` a placeholder), so that shift is tried too.
fn shifts(body: &str, elements: &str, gap: u32, start: u32, loads: &[u32]) -> Vec<u32> {
    let text = cs(body);
    let read: Vec<u32> = re(&format!(r"\b{elements}[ \t]*\[[ \t]*(\d+)[ \t]*\](?![ \t]*;)"))
        .find_all(&text)
        .iter()
        .filter_map(|m| st(group(&text, m, 1)).parse().ok())
        .collect();
    [gap, gap.saturating_sub(1)]
        .into_iter()
        .filter(|&shift| !read.is_empty() && read.iter().all(|&k| loads.contains(&(start + 4 * (k + shift)))))
        .collect()
}

/// `variants(source, name, asm)`: at most two sizes for each of at most two shifts, for the first such pair.
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let loads = float_loads(&st(asm));
    let Some(part) = view(source, name) else { return vec![] };
    if loads.is_empty() {
        return vec![];
    }
    let body = st(&source[part.opening..part.end]);
    let text = cs(&body);
    let unknown = re_m(r"^[ \t]*M2C_UNK[ \t]+sp([0-9A-F]+)[ \t]*;");
    let array = re_m(r"^[ \t]*s32[ \t]+sp([0-9A-F]+)[ \t]*\[[ \t]*(\d+)[ \t]*\][ \t]*;");
    let home = re_m(r"^[ \t]*[A-Za-z_]\w*[ \t*]+sp([0-9A-F]+)\b");
    let hex = |t: &[char]| u32::from_str_radix(&st(t), 16).ok();
    let homes: Vec<u32> = home.find_all(&text).iter().filter_map(|m| hex(group(&text, m, 1))).collect();
    for u in unknown.find_all(&text) {
        let Some(start) = hex(group(&text, &u, 1)) else { continue };
        for a in array.find_all(&text) {
            let (Some(at), Ok(count)) = (hex(group(&text, &a, 1)), st(group(&text, &a, 2)).parse::<u32>()) else { continue };
            if at <= start || (at - start) % 4 != 0 || at - start > 0x40 || homes.iter().any(|&h| h > start && h < at) {
                continue;
            }
            let (unk, elements) = (format!("sp{start:X}"), format!("sp{at:X}"));
            let gap = (at - start) / 4;
            let mut out = vec![];
            for shift in shifts(&body, &elements, gap, start, &loads) {
                let mut sizes = vec![];
                if let Some(&next) = homes.iter().filter(|&&h| h >= at + 4 * count).min() {
                    sizes.push((next - start) / 4);
                }
                if !sizes.contains(&(shift + count)) {
                    sizes.push(shift + count);
                }
                out.extend(
                    sizes
                        .into_iter()
                        .filter_map(|size| joined(&body, &unk, &elements, shift, size))
                        .map(|new| (cs(FAMILY), edit(source, &[(part.opening, part.end, cs(&new))]))),
                );
            }
            if !out.is_empty() {
                return out;
            }
        }
    }
    vec![]
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "stack_float_callee_buffer.variants" => {
            let asm = if a.len() > 2 { text(a[2]) } else { vec![] };
            let v = variants(&text(a[0]), &text(a[1]), &asm);
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        n if n.starts_with("stack_float_callee_buffer.") => Some("ni".into()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "void f(void) {\n    f32 sp38[3];\n    s32 sp1C[4];\n    M2C_UNK sp10;\n\n    g(&sp10);\n    sp38[0] = sp1C[1] * 2.0f;\n}\n";

    #[test]
    fn joins_the_buffer_and_shifts_the_elements() {
        let out = variants(&cs(SRC), &cs("f"), &cs("lwc1 $f4, 0x20($sp)\n"));
        assert_eq!(out.len(), 2);
        assert_eq!(st(&out[0].1), "void f(void) {\n    f32 sp38[3];\n    f32 sp10[10];\n\n    g(sp10);\n    sp38[0] = sp10[4] * 2.0f;\n}\n");
        assert!(st(&out[1].1).contains("f32 sp10[7];"));
    }

    #[test]
    fn nothing_without_float_loads_or_with_other_uses() {
        assert!(variants(&cs(SRC), &cs("f"), &cs("lw $t0, 0x20($sp)\n")).is_empty());
        let passed = SRC.replace("g(&sp10);", "g(&sp10, sp1C);");
        assert!(variants(&cs(&passed), &cs("f"), &cs("lwc1 $f4, 0x20($sp)\n")).is_empty());
    }
}
