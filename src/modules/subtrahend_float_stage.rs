//! Rust-only repair: the second operands of a cluster of float subtractions loaded into `register f32` locals first.
//! Where three or more `a - p->x` subtractions read one pointer's floats, the game loaded them into short-lived locals
//! before subtracting. Under IDO `-O2` that takes the registers the other operand's call-crossing locals would have
//! held, so those are stored to their homes and read back, as the target does. A second child also reads each first
//! operand back from the local already holding that very field.
//!
//! An IDO 7.1 `-O2` vector function of 140 instructions: 580 to 234 with this step and the reuse, which removed every
//! register difference; the rest needed other edits.
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, group, re, re_m, Edit};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 186,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "subtrahend_float_stage";

type Text = Vec<char>;

fn s(t: &[char]) -> String {
    t.iter().collect()
}

/// A float field read, as m2c and hand C spell it: group 1/2 the pointer, 3/4 the offset.
const READ: &str = r"(?:\(\*\(\(f32 \*\) \(\(\(char \*\) ([A-Za-z_]\w*)\) \+ (0x[0-9A-Fa-f]+|\d+)\)\)\)|M2C_FIELD\(([A-Za-z_]\w*), f32 \*, (0x[0-9A-Fa-f]+|\d+)\))";

struct Sub {
    start: usize,
    end: usize,
    base: String,
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let (lo, hi) = (part.opening + 1, part.end);
    let pattern = re(&format!(r"-\s*({READ})"));
    // `view` blanks comments and strings, keeping positions.
    let subs: Vec<Sub> = finditer(&pattern, &part.clean, lo, hi)
        .iter()
        .map(|m| {
            let base = if group(&part.clean, m, 2).is_empty() { group(&part.clean, m, 4) } else { group(&part.clean, m, 2) };
            Sub { start: m[2].unwrap(), end: m[3].unwrap(), base: s(base) }
        })
        .collect();
    let Some(base) = subs.iter().map(|x| x.base.clone()).find(|b| subs.iter().filter(|x| &x.base == b).count() >= 3) else {
        return vec![];
    };
    let cluster: Vec<&Sub> = subs.iter().filter(|x| x.base == base).take(4).collect();
    let (first, last) = (cluster[0].start, cluster[cluster.len() - 1].end);
    // One straight run: no call, brace or label between the first and the last subtraction.
    let between = s(&part.clean[first..last]).replace("M2C_FIELD(", "(");
    let call = re(r"\b[A-Za-z_]\w*\s*\(");
    let between_chars = cs(&between);
    if between.contains(['{', '}']) || !finditer(&call, &between_chars, 0, between_chars.len()).is_empty() {
        return vec![];
    }
    let line = part.clean[..first].iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1);
    let indent: String = part.clean[line..].iter().take_while(|c| **c == ' ' || **c == '\t').collect();
    let names: Vec<String> = (0..cluster.len()).map(|i| format!("__sub{i}")).collect();
    if names.iter().any(|n| s(source).contains(n)) {
        return vec![];
    }
    let decls: String = names.iter().map(|n| format!("\n{indent}register f32 {n};")).collect();
    let loads: String = cluster.iter().zip(&names).map(|(x, n)| format!("{indent}{n} = {};\n", s(&source[x.start..x.end]))).collect();
    let mut edits: Vec<Edit> = vec![(lo, lo, cs(&decls)), (line, line, cs(&loads))];
    for (x, n) in cluster.iter().zip(&names) {
        edits.push((x.start, x.end, cs(n)));
    }
    let mut out = vec![];
    // The first operands read back from the locals that already hold those fields.
    let held = re_m(&format!(r"^[ \t]*([A-Za-z_]\w*)[ \t]*=[ \t]*\*\s*(\(\(f32 \*\) \(\(\(char \*\) [A-Za-z_]\w*\) \+ (?:0x[0-9A-Fa-f]+|\d+)\)\))[ \t]*;"));
    let mut reuse: Vec<Edit> = vec![];
    for m in finditer(&held, &part.clean, lo, line) {
        let local = s(group(&part.clean, &m, 1));
        let read = format!("(*{})", s(group(&part.clean, &m, 2)));
        let needle = cs(&read);
        let mut at = line;
        while at + needle.len() <= hi {
            if part.clean[at..at + needle.len()] == needle[..] && !cluster.iter().any(|x| x.start == at) {
                reuse.push((at, at + needle.len(), cs(&local)));
                at += needle.len();
            } else {
                at += 1;
            }
        }
    }
    if !reuse.is_empty() {
        let mut both = edits.clone();
        both.extend(reuse);
        out.push((cs(FAMILY), edit(source, &both)));
    }
    out.push((cs(FAMILY), edit(source, &edits)));
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "subtrahend_float_stage.variants" => {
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
    fn stages_three_second_operands() {
        let src = "void f(void *p, void *q) {\n    f32 a, b, c;\n    a = M2C_FIELD(p, f32 *, 0x30) - M2C_FIELD(q, f32 *, 0x30);\n    b = 1.0f - M2C_FIELD(q, f32 *, 0x34);\n    c = 2.0f - M2C_FIELD(q, f32 *, 0x38);\n    g(a, b, c);\n}\n";
        let out = variants(&cs(src), &cs("f"));
        assert_eq!(out.len(), 1);
        let txt = s(&out[0].1);
        assert!(txt.contains("register f32 __sub2;"));
        assert!(txt.contains("    __sub0 = M2C_FIELD(q, f32 *, 0x30);\n"));
        assert!(txt.contains("b = 1.0f - __sub1;"));
        assert!(variants(&cs(&src.replace("    c = 2.0f", "    h();\n    c = 2.0f")), &cs("f")).is_empty());
    }
}
