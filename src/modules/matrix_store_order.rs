//! Rust-only repair: a run of constant-index stores into one array written in index order, and with its first row last.
//!
//! m2c writes them in the target's scheduled order; the source filled a 3x3 frame matrix row by row, the first row (the
//! cross product of the others) last. KMC GCC 2.7.2, an N64 function: 50 -> 20.
use super::integer_repair_support::view;
use super::pattern_repairs::{re, re_m};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "matrix_store_order",
    families: &["matrix_store_order"],
    needs: &["source", "name"],
    order: 183,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "matrix_store_order";

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let end = part.end.min(part.clean.len());
    let body = &part.clean[part.opening..end];
    let store = re_m(r"^[ \t]*([A-Za-z_]\w*)\[(0x[0-9A-Fa-f]+|\d+)\] = [^;\n]*;[ \t]*\n");
    let mut runs: Vec<Vec<(String, u64, usize, usize)>> = vec![];
    for m in store.find_all(body) {
        let array: String = body[m[2].unwrap()..m[3].unwrap()].iter().collect();
        let index: String = body[m[4].unwrap()..m[5].unwrap()].iter().collect();
        let Some(index) = index.strip_prefix("0x").map_or_else(|| index.parse().ok(), |h| u64::from_str_radix(h, 16).ok()) else { continue };
        let item = (array, index, part.opening + m[0].unwrap(), part.opening + m[1].unwrap());
        match runs.last_mut() {
            Some(run) if run.last().is_some_and(|l| l.0 == item.0 && l.3 == item.2) => run.push(item),
            _ => runs.push(vec![item]),
        }
    }
    let mut out: Vec<(Text, Text)> = vec![];
    for run in runs.into_iter().filter(|r| r.len() >= 6).take(3) {
        let mut sorted = run.clone();
        sorted.sort_by_key(|s| s.1);
        if sorted.windows(2).any(|w| w[0].1 == w[1].1) {
            continue;
        }
        let row = |index: u64| (index - sorted[0].1) / 3;
        let mut orders = vec![sorted.clone()];
        for first in [1u64, 2] {
            let mut rotated = sorted.clone();
            rotated.sort_by_key(|s| ((row(s.1) + 3 - first) % 3, s.1));
            orders.push(rotated);
        }
        for order in orders {
            let written: Text = order.iter().flat_map(|s| source[s.2..s.3].to_vec()).collect();
            let mut child = source.to_vec();
            child.splice(run[0].2..run[run.len() - 1].3, written);
            if child != source {
                out.push((cs(FAMILY), child));
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "matrix_store_order.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stores_go_in_index_and_row_order() {
        let src = "void f(void) {\n    a[1] = 0;\n    a[0] = 1;\n    a[2] = 2;\n    a[5] = 5;\n    a[3] = 3;\n    a[4] = 4;\n}\n";
        let out = variants(&cs(src), &cs("f"));
        assert!(out.iter().any(|(_, t)| t.iter().collect::<String>().contains("a[3] = 3;\n    a[4] = 4;\n    a[5] = 5;\n    a[0] = 1;\n    a[1] = 0;")));
    }
}
