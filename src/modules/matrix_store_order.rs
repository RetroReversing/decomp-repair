//! Rust-only repair: a run of constant-index stores into one array written in index order, and with its first row last.
//!
//! m2c writes them in the target's scheduled order; the source filled a 3x3 frame matrix row by row, the first row (the
//! cross product of the others) last. KMC GCC 2.7.2, an N64 function: 50 -> 20.
//!
//! The same for a matrix written with two subscripts through a path (`p->mat.m[2][1] = p->inv.m[1][2] = e;`, a chained
//! store counts by its first destination): the run in row-major and in column-major order of that matrix. KMC GCC
//! 2.7.2 -g, a rotation builder of nine chained pair stores drafted in the target's scheduled order: 1260 -> 0 with
//! the rows in order; no single swap improved.
//!
//! A chain that fills several places of that same matrix (`m[3][0] = m[3][1] = .. = 0.0f;`) has no place in either order:
//! the run is also tried with such chains left where they stand. KMC GCC 2.7.2 -g, a part's display list whose 3x3
//! rotation is copied column by column before the zeros: 66 -> 0, against 660 with the chain sorted in.
//!
//! A whole last row (three stores or more) is also kept after the others: a look-at matrix's rotation column by column,
//! then its translation row. KMC GCC 2.7.2 -O2, 173 instructions: 1375 -> 0, against 190 with the rows in order.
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
    out.extend(grids(source, body, part.opening));
    out
}

fn number(text: &str) -> Option<u64> {
    text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")).map_or_else(|| text.parse().ok(), |h| u64::from_str_radix(h, 16).ok())
}

/// Runs of six or more stores whose first destination is `PATH[i][j]`, one matrix a run: row-major, then column-major.
fn grids(source: &[char], body: &[char], opening: usize) -> Vec<(Text, Text)> {
    let mut out = grid_orders(source, body, opening, false);
    for child in grid_orders(source, body, opening, true) {
        if !out.contains(&child) {
            out.push(child);
        }
    }
    out
}

/// `grids` with every store a member of its run, or with a chain inside the one matrix ending the run it stands in.
fn grid_orders(source: &[char], body: &[char], opening: usize, chains_stay: bool) -> Vec<(Text, Text)> {
    let store = re_m(r"^[ \t]*([A-Za-z_]\w*(?:(?:->|\.)[A-Za-z_]\w*)*)\[(0x[0-9A-Fa-f]+|\d+)\]\[(0x[0-9A-Fa-f]+|\d+)\] = [^;\n]*;[ \t]*\n");
    let mut runs: Vec<Vec<(String, (u64, u64), usize, usize)>> = vec![];
    for m in store.find_all(body) {
        let text = |k: usize| body[m[2 * k].unwrap()..m[2 * k + 1].unwrap()].iter().collect::<String>();
        let (Some(i), Some(j)) = (number(&text(2)), number(&text(3))) else { continue };
        let item = (text(1), (i, j), opening + m[0].unwrap(), opening + m[1].unwrap());
        let value: String = body[m[7].unwrap()..m[1].unwrap()].iter().collect();
        if chains_stay && value.split('=').skip(1).any(|d| d.trim().strip_prefix(item.0.as_str()).is_some_and(|rest| rest.starts_with('['))) && value.matches('=').count() > 1 {
            continue;
        }
        match runs.last_mut() {
            Some(run) if run.last().is_some_and(|l| l.0 == item.0 && l.3 == item.2) => run.push(item),
            _ => runs.push(vec![item]),
        }
    }
    let mut out: Vec<(Text, Text)> = vec![];
    for run in runs.into_iter().filter(|r| r.len() >= 6).take(3) {
        let mut rows = run.clone();
        rows.sort_by_key(|s| s.1);
        if rows.windows(2).any(|w| w[0].1 == w[1].1) {
            continue;
        }
        let mut columns = run.clone();
        columns.sort_by_key(|s| (s.1 .1, s.1 .0));
        // the rows above in column order and the last one (a translation) after them
        let last = rows[rows.len() - 1].1 .0;
        let mut kept = columns.clone();
        kept.sort_by_key(|s| s.1 .0 == last);
        let whole_last = kept.iter().filter(|s| s.1 .0 == last).count() >= 3 && kept[0].1 .0 != last;
        let mut orders = vec![rows, columns];
        if whole_last {
            orders.push(kept);
        }
        for order in orders {
            let written: Text = order.iter().flat_map(|s| source[s.2..s.3].to_vec()).collect();
            let mut child = source.to_vec();
            child.splice(run[0].2..run[run.len() - 1].3, written);
            if child != source && !out.iter().any(|(_, t)| *t == child) {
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

    #[test]
    fn chained_two_subscript_stores_go_in_row_and_column_order() {
        let src = "void f(N *p, float a, float b) {\n    p->k = 2;\n    p->mat.m[1][1] = p->inv.m[1][1] = a;\n    p->mat.m[0][1] = p->inv.m[1][0] = b;\n    p->mat.m[1][0] = p->inv.m[0][1] = a * b;\n    p->mat.m[0][0] = p->inv.m[0][0] = a + b;\n    p->mat.m[2][1] = p->inv.m[1][2] = -a;\n    p->mat.m[2][0] = p->inv.m[0][2] = -b;\n    return;\n}\n";
        let out: Vec<String> = variants(&cs(src), &cs("f")).iter().map(|(_, t)| t.iter().collect()).collect();
        assert_eq!(out.len(), 2);
        assert!(out[0].contains("p->k = 2;\n    p->mat.m[0][0] = p->inv.m[0][0] = a + b;\n    p->mat.m[0][1] = p->inv.m[1][0] = b;\n    p->mat.m[1][0] = p->inv.m[0][1] = a * b;\n    p->mat.m[1][1] = p->inv.m[1][1] = a;\n    p->mat.m[2][0] = p->inv.m[0][2] = -b;\n    p->mat.m[2][1] = p->inv.m[1][2] = -a;\n    return;"));
        assert!(out[1].contains("p->k = 2;\n    p->mat.m[0][0] = p->inv.m[0][0] = a + b;\n    p->mat.m[1][0] = p->inv.m[0][1] = a * b;\n    p->mat.m[2][0] = p->inv.m[0][2] = -b;\n    p->mat.m[0][1]"));
    }

    #[test]
    fn a_chain_inside_the_matrix_may_stay_where_it_is() {
        let copies = |order: &[(u8, u8)]| order.iter().map(|(i, j)| format!("    m[{i}][{j}] = r[{i}][{j}];\n")).collect::<String>();
        let zeros = "    m[0][3] = m[1][3] = 0.0f;\n";
        let src = format!("void f(float r[3][3]) {{\n{}{zeros}}}\n", copies(&[(0, 0), (0, 1), (0, 2), (1, 0), (1, 1), (1, 2)]));
        let out: Vec<String> = variants(&cs(&src), &cs("f")).iter().map(|(_, t)| t.iter().collect()).collect();
        let wanted = format!("{}{zeros}", copies(&[(0, 0), (1, 0), (0, 1), (1, 1), (0, 2), (1, 2)]));
        assert!(out.iter().any(|c| c.contains(&wanted)), "{out:?}");
        // the order with the chain among them is still offered
        assert!(out.iter().any(|c| c.contains("m[0][2] = r[0][2];\n    m[0][3] = m[1][3] = 0.0f;\n    m[1][0]")), "{out:?}");
    }

    #[test]
    fn a_whole_last_row_may_stay_after_the_columns() {
        let stores = |order: &[(u8, u8)]| order.iter().map(|(i, j)| format!("    m[{i}][{j}] = v{i}{j};\n")).collect::<String>();
        let src = format!("void f(int (*m)[4]) {{\n{}}}\n", stores(&[(0, 0), (0, 1), (1, 0), (1, 1), (2, 0), (2, 1), (2, 2)]));
        let out: Vec<String> = variants(&cs(&src), &cs("f")).iter().map(|(_, t)| t.iter().collect()).collect();
        assert!(out.iter().any(|c| c.contains(&stores(&[(0, 0), (1, 0), (0, 1), (1, 1), (2, 0), (2, 1), (2, 2)]))), "{out:?}");
    }

    #[test]
    fn a_short_or_repeated_two_subscript_run_is_left() {
        let short = "void f(N *p) {\n    p->m[1][1] = 1;\n    p->m[0][1] = 2;\n    p->m[1][0] = 3;\n    p->m[0][0] = 4;\n    p->m[2][1] = 5;\n}\n";
        assert!(variants(&cs(short), &cs("f")).is_empty());
        let twice = "void f(N *p) {\n    p->m[1][1] = 1;\n    p->m[0][1] = 2;\n    p->m[1][0] = 3;\n    p->m[0][0] = 4;\n    p->m[2][1] = 5;\n    p->m[1][1] = 6;\n}\n";
        assert!(variants(&cs(twice), &cs("f")).is_empty());
    }
}
