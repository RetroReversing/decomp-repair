//! retarget_store_run_from_asm: a straight run of `*(f32 *) ((char *) base + OFF) = array[k];` stores from a stack
//! array, rewritten to the target's own (source slot, destination offset) pairs. Duplicate destinations are kept:
//! a function may store twice to one field and never to its neighbour, which no reordering of the draft can say.
//! Diff-gated by nature (it changes what is written), so it only proposes what the target's loads and stores show.
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, group, re_m, span};
use super::{cs, RustRepairMeta};
use std::collections::HashMap;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "retarget_store_run_from_asm",
    families: &["retarget_store_run_from_asm"],
    needs: &["source", "name", "asm"],
    order: 100,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "retarget_store_run_from_asm";
const LIMIT: usize = 2;

type Text = Vec<char>;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn number(text: &str) -> Option<i64> {
    match text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
        Some(hex) => i64::from_str_radix(hex, 16).ok(),
        None => text.parse().ok(),
    }
}

/// Runs of word stores whose value was loaded from the stack: `(sp offset, destination offset)`, one run per
/// destination register, broken at calls.
fn target_runs(asm: &str) -> Vec<Vec<(i64, i64)>> {
    let mut loaded: HashMap<String, i64> = HashMap::new();
    let mut runs: Vec<Vec<(i64, i64)>> = vec![];
    let mut base = String::new();
    for raw in asm.lines() {
        let line = raw.rsplit("*/").next().unwrap_or("").trim();
        let mut words = line.splitn(2, char::is_whitespace);
        let op = words.next().unwrap_or("");
        let rest: String = words.next().unwrap_or("").chars().filter(|c| !c.is_whitespace() && *c != '$').collect();
        if matches!(op, "jal" | "jalr") {
            loaded.clear();
            base.clear();
            continue;
        }
        let Some((reg, address)) = rest.split_once(',') else { continue };
        let memory = address.strip_suffix(')').and_then(|a| a.split_once('(')).and_then(|(o, b)| {
            let o = if o.is_empty() { Some(0) } else { number(o) };
            o.map(|o| (o, b.to_string()))
        });
        match (op, memory) {
            ("lwc1" | "lw", Some((offset, b))) if b == "sp" => {
                loaded.insert(reg.to_string(), offset);
            }
            ("swc1" | "sw", Some((offset, b))) if b != "sp" => {
                if let Some(&from) = loaded.get(reg) {
                    if b != base || runs.is_empty() {
                        base = b;
                        runs.push(vec![]);
                    }
                    if let Some(run) = runs.last_mut() {
                        run.push((from, offset));
                    }
                }
            }
            ("swc1" | "sw" | "sb" | "sh", _) => {}
            _ => {
                loaded.remove(reg);
            }
        }
    }
    runs
}

/// The target's `(element, destination)` pairs for a draft run, when one window of a target run reads the same
/// elements (the array's home is the one unknown) and disagrees about at most two of the draft's pairs.
fn retargeted(draft: &[(i64, i64)], runs: &[Vec<(i64, i64)>]) -> Option<Vec<(i64, i64)>> {
    let n = draft.len();
    let mut elements: Vec<i64> = draft.iter().map(|p| p.0).collect();
    elements.sort_unstable();
    let mut found: Option<Vec<(i64, i64)>> = None;
    for run in runs {
        for window in run.windows(n) {
            let low = window.iter().map(|p| p.0).min()?;
            let home = low - 4 * elements[0];
            if window.iter().any(|p| (p.0 - home) % 4 != 0) {
                continue;
            }
            let pairs: Vec<(i64, i64)> = window.iter().map(|p| ((p.0 - home) / 4, p.1)).collect();
            let mut read: Vec<i64> = pairs.iter().map(|p| p.0).collect();
            read.sort_unstable();
            if read != elements || draft.iter().filter(|p| !pairs.contains(p)).count() > 2 {
                continue;
            }
            match &found {
                Some(other) if *other != pairs => return None,
                _ => found = Some(pairs),
            }
        }
    }
    found.filter(|pairs| pairs.as_slice() != draft)
}

/// `variants(source, name, asm)`: at most `LIMIT` children, one per store run that the target orders otherwise.
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let runs = target_runs(&st(asm));
    if runs.is_empty() {
        return vec![];
    }
    let line = re_m(concat!(
        r"^([ \t]*)\*[ \t]*\([ \t]*(f32|s32|u32)[ \t]*\*[ \t]*\)[ \t]*\([ \t]*\([ \t]*char[ \t]*\*[ \t]*\)[ \t]*([A-Za-z_]\w*)",
        r"[ \t]*\+[ \t]*(0[xX][0-9a-fA-F]+|\d+)[ \t]*\)[ \t]*=[ \t]*([A-Za-z_]\w*)\[[ \t]*(\d+)[ \t]*\][ \t]*;[ \t]*\n"
    ));
    // One entry per draft run: its span, the text every line shares, and its (element, destination) pairs.
    let mut blocks: Vec<(usize, usize, [String; 4], Vec<(i64, i64)>)> = vec![];
    for m in finditer(&line, &part.clean, part.opening + 1, part.end) {
        let (start, end) = span(&m, 0);
        let word = |k: usize| st(group(&part.clean, &m, k));
        let (Some(offset), Some(element)) = (number(&word(4)), number(&word(6))) else { continue };
        let shared = [word(1), word(2), word(3), word(5)];
        match blocks.last_mut() {
            Some(block) if block.1 == start && block.2 == shared => {
                block.1 = end;
                block.3.push((element, offset));
            }
            _ => blocks.push((start, end, shared, vec![(element, offset)])),
        }
    }
    let mut out = vec![];
    for (start, end, [indent, kind, base, array], draft) in blocks {
        if draft.len() < 3 || out.len() == LIMIT {
            continue;
        }
        let Some(pairs) = retargeted(&draft, &runs) else { continue };
        let text: String = pairs
            .iter()
            .map(|&(element, offset)| {
                let offset = if offset < 10 { offset.to_string() } else { format!("0x{offset:X}") };
                format!("{indent}*({kind} *) ((char *) {base} + {offset}) = {array}[{element}];\n")
            })
            .collect();
        out.push((cs(FAMILY), edit(source, &[(start, end, cs(&text))])));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "retarget_store_run_from_asm.variants" => {
            let asm = if a.len() > 2 { text(a[2]) } else { vec![] };
            let v = variants(&text(a[0]), &text(a[1]), &asm);
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        n if n.starts_with("retarget_store_run_from_asm.") => Some("ni".into()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "void f(char *p) {\n    f32 v[4];\n    g(v);\n    *(f32 *) ((char *) p + 0) = v[0];\n    *(f32 *) ((char *) p + 8) = v[3];\n    *(f32 *) ((char *) p + 4) = v[1];\n}\n";
    const ASM: &str = "jal g\nlwc1 $f0, 0x20($sp)\nswc1 $f0, 0x0($s0)\nlwc1 $f0, 0x24($sp)\nswc1 $f0, 0x4($s0)\nlwc1 $f0, 0x2C($sp)\nswc1 $f0, 0x4($s0)\n";

    #[test]
    fn keeps_the_targets_pairs_and_a_duplicate_destination() {
        let out = variants(&cs(SRC), &cs("f"), &cs(ASM));
        assert_eq!(out.len(), 1);
        let text = st(&out[0].1);
        assert!(text.contains("+ 4) = v[1];\n    *(f32 *) ((char *) p + 4) = v[3];\n}"), "{text}");
    }

    #[test]
    fn nothing_when_the_target_agrees_or_reads_other_elements() {
        let agreeing = "lwc1 $f0, 0x20($sp)\nswc1 $f0, 0x0($s0)\nlwc1 $f0, 0x2C($sp)\nswc1 $f0, 0x8($s0)\nlwc1 $f0, 0x24($sp)\nswc1 $f0, 0x4($s0)\n";
        assert!(variants(&cs(SRC), &cs("f"), &cs(agreeing)).is_empty());
        let other = ASM.replace("0x2C($sp)", "0x30($sp)");
        assert!(variants(&cs(SRC), &cs("f"), &cs(&other)).is_empty());
        assert!(variants(&cs(SRC), &cs("f"), &cs("jr $ra\n")).is_empty());
    }
}
