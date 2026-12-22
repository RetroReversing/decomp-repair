//! Rust-only repair: an integer phase split, with a one-shot scope on a set of the phase that keeps the name.
//!
//! Splitting a shared local moves the remaining phase from a shared pseudo to its own, whose priority is then usually
//! too low for the register it now wants; a `do { v = e; } while (0);` is the matching weight. Each alone was worse or
//! flat on a 40-instruction N64 byte swapper (KMC GCC 2.7.2): the split 15 -> 75, the scope 15; together 0. No chain
//! of improving steps composes them.
use super::pattern_repairs::{re, re_m};
use super::phase_lifetime_repairs;
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "split_phase_weighted",
    families: &["split_phase_weighted"],
    needs: &["source", "name", "header"],
    order: 170,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "split_phase_weighted";
const LIMIT: usize = 8;

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let Ok(splits) = phase_lifetime_repairs::splits(source, name, header) else { return vec![] };
    let mut out: Vec<(Text, Text)> = vec![];
    for split in splits {
        let Some(phase) = re(r"__repair_phase_([A-Za-z_]\w*)").search(&split, 0) else { continue };
        let kept: String = split[phase[2].unwrap()..phase[3].unwrap()].iter().collect();
        // the kept phase's sets right before a `goto`: the join value the other path falls into
        let sets = re_m(&format!(r"(?<![\w.>]){kept} = [^;{{}}]+;(?=\s*goto\s+\w+\s*;)"));
        for set in sets.find_all(&split) {
            let (a, b) = (set[0].unwrap(), set[1].unwrap());
            let mut child = split[..a].to_vec();
            child.extend(cs("do { "));
            child.extend_from_slice(&split[a..b]);
            child.extend(cs(" } while (0);"));
            child.extend_from_slice(&split[b..]);
            let item = (cs(FAMILY), child);
            if !out.contains(&item) {
                out.push(item);
            }
            if out.len() >= LIMIT {
                return out;
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "split_phase_weighted.variants" => {
            let header = if a.len() > 2 && a[2] != "none" { text(a[2]) } else { vec![] };
            Some(list(&variants(&text(a[0]), &text(a[1]), &header), |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_kept_phase_gets_the_scope() {
        let src = "void f(u32 a) {\n    s32 v;\n\n    v = a & 0xFF000000;\n    if (v == 5) {\n        v = a & 0xFFFF0000;\n        goto join;\n    }\n    v = 0;\njoin:\n    g = v;\n}\n";
        let out = variants(&cs(src), &cs("f"), &[]);
        assert!(out.iter().any(|(_, t)| t.iter().collect::<String>().contains("do { v = a & 0xFFFF0000; } while (0);")), "{}", out.len());
    }
}
