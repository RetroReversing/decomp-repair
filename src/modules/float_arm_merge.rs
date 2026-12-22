//! Rust-only repair: two float locals that are never live at once on any path merged into one, although their mentions
//! interleave in the text (arms of an if/else chain).
//!
//! `float_local_merge` pairs a local with one first mentioned after its last mention, so lives that are disjoint only
//! per path are missed: a 127-instruction N64 steering routine (KMC GCC 2.7.2 -O2) kept a clamp's result and the value
//! it consumes apart (15 -> 10 -> 0 with a statement respelling). Liveness comes from the control-flow graph.
use super::integer_repair_support::{edit, refs, view, Decl};
use super::local_flow::{analyze_checked, Flow};
use super::pattern_repairs::{re_m, Edit};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "float_arm_merge",
    families: &["float_arm_merge"],
    needs: &["source", "name"],
    order: 171,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "float_arm_merge";
const LIMIT: usize = 12;

/// Neither local is written while the other is still to be read: `var = temp + K;` ending `temp`'s life is no overlap,
/// which `local_flow::disjoint` counts as one.
fn apart(flow: &Flow, left: &Decl, right: &Decl) -> bool {
    let (a, b) = (left.name(&flow.part), right.name(&flow.part));
    flow.nodes.iter().all(|n| {
        let after = |x: &[char]| n.successors.iter().any(|&i| flow.nodes[i].live.contains(x));
        !(n.defines.contains(a) && (after(b) || n.defines.contains(b))) && !(n.defines.contains(b) && after(a))
    })
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    // the flow analysis follows integer locals: `s32` is as long as `f32`, so every offset stands
    let mut copy = source.to_vec();
    let mut floats: Vec<String> = vec![];
    for decl in re_m(r"^[ \t]*f32[ \t]+([A-Za-z_]\w*)[ \t]*;").find_all(&part.clean[part.opening..part.end.min(part.clean.len())]) {
        let typed = part.opening + decl[0].unwrap();
        if let Some(f) = (typed..part.opening + decl[2].unwrap()).find(|&i| copy[i] == 'f') {
            copy[f] = 's';
        }
        floats.push(part.clean[part.opening + decl[2].unwrap()..part.opening + decl[3].unwrap()].iter().collect());
    }
    if floats.len() < 2 {
        return vec![];
    }
    let Ok(Some(flow)) = analyze_checked(&copy, name, None, false) else { return vec![] };
    let fp = &flow.part;
    let locals: Vec<&Decl> = flow
        .locals
        .iter()
        .filter(|d| floats.contains(&d.name(fp).iter().collect()) && !refs(fp, d).is_empty())
        .collect();
    // (kept, gone) pairs that interleave textually and are never live together
    let mut pairs: Vec<(usize, usize)> = vec![];
    for (i, left) in locals.iter().enumerate() {
        for (j, right) in locals.iter().enumerate().skip(i + 1) {
            let (a, b) = (refs(fp, left), refs(fp, right));
            let overlap = a[0].0 < b[b.len() - 1].0 && b[0].0 < a[a.len() - 1].0;
            if overlap && apart(&flow, left, right) {
                pairs.push((i, j));
                pairs.push((j, i));
            }
        }
    }
    let merge = |chosen: &[(usize, usize)]| -> Text {
        let mut edits: Vec<Edit> = vec![];
        for &(kept, gone) in chosen {
            let decl = locals[gone];
            // the declaration's whole line goes
            let from = source[..decl.start].iter().rposition(|&c| c == '\n').map_or(decl.start, |p| p);
            edits.push((from.max(part.opening + 1), decl.end, vec![]));
            let into = locals[kept].name(fp).to_vec();
            edits.extend(refs(fp, decl).into_iter().map(|(s, e)| (s, e, into.clone())));
        }
        edits.sort();
        edit(source, &edits)
    };
    let mut out: Vec<(Text, Text)> = vec![];
    // every independent pair at once
    let mut used: Vec<usize> = vec![];
    let mut all: Vec<(usize, usize)> = vec![];
    for &(kept, gone) in &pairs {
        if kept < gone && !used.contains(&kept) && !used.contains(&gone) {
            used.extend([kept, gone]);
            all.push((kept, gone));
        }
    }
    if all.len() > 1 {
        out.push((cs(FAMILY), merge(&all)));
    }
    // the merges m2c's register names ask for, together: `var_ft0` into `temp_ft0` and `var_fs0` into `temp_fs0`
    let register = |i: usize| {
        let name: String = locals[i].name(fp).iter().collect();
        name.rsplit('_').find(|w| w.starts_with('f')).unwrap_or("").to_string()
    };
    for into_first in [true, false] {
        let mut used: Vec<usize> = vec![];
        let mut named: Vec<(usize, usize)> = vec![];
        for &(kept, gone) in &pairs {
            if (kept < gone) == into_first && !register(kept).is_empty() && register(kept) == register(gone) && !used.contains(&kept) && !used.contains(&gone) {
                used.extend([kept, gone]);
                named.push((kept, gone));
            }
        }
        if named.len() > 1 {
            out.push((cs(FAMILY), merge(&named)));
        }
    }
    for pair in pairs.iter().take(LIMIT) {
        let child = (cs(FAMILY), merge(std::slice::from_ref(pair)));
        if !out.contains(&child) {
            out.push(child);
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "float_arm_merge.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_of_different_arms_share_one_local() {
        let src = "void f(f32 x) {\n    f32 a;\n    f32 b;\n\n    if (x > 0.0f) {\n        a = x;\n        g = a;\n    } else {\n        b = -x;\n        g = b;\n    }\n    a = 1.0f;\n    g = a;\n}\n";
        let out = variants(&cs(src), &cs("f"));
        assert!(out.iter().any(|(_, t)| {
            let t: String = t.iter().collect();
            t.contains("a = -x;\n        g = a;") && !t.contains("f32 b;")
        }), "{:?}", out.iter().map(|(_, t)| t.iter().collect::<String>()).collect::<Vec<_>>());
    }
}
