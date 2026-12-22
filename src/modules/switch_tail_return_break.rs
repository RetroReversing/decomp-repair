//! Rust-only repair: m2c's `block_N: return X;` inside a switch case is `break` and a return after the switch.
//!
//! An N64 lookup on IDO -O1: 1200 -> 0 with the unbiased table's extra labels.
use super::integer_repair_support::view;
use super::pattern_repairs::{re, re_m};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "switch_tail_return_break",
    families: &["switch_tail_return_break"],
    needs: &["source", "name"],
    order: 215,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "switch_tail_return_break";

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let end = part.end.min(part.clean.len());
    let body = &part.clean[part.opening..end];
    let text = |a: usize, b: usize| body[a..b].iter().collect::<String>();
    let Some(opens) = re_m(r"^([ \t]*)switch \([^\n]*\) \{[ \t]*\n").search(body, 0) else { return vec![] };
    let indent = text(opens[2].unwrap(), opens[3].unwrap());
    let Some(closes) = re_m(&format!(r"^{indent}\}}[ \t]*(\n|\Z)")).search(body, opens[1].unwrap()) else { return vec![] };
    let Some(label) = re_m(r"^([A-Za-z_]\w*):[ \t]*\n[ \t]*return ([^;\n]+);[ \t]*\n").search(&body[..closes[0].unwrap()], opens[1].unwrap()) else { return vec![] };
    let (tail, value) = (text(label[2].unwrap(), label[3].unwrap()), text(label[4].unwrap(), label[5].unwrap()));
    let jumps = re(&format!(r"goto {tail};")).find_all(&body[..closes[0].unwrap()]);
    if jumps.is_empty() {
        return vec![];
    }
    let mut edits: Vec<(usize, usize, String)> = jumps.iter().map(|j| (j[0].unwrap(), j[1].unwrap(), "break;".to_string())).collect();
    edits.push((label[0].unwrap(), label[1].unwrap(), format!("{indent}    break;\n")));
    let after = closes[1].unwrap();
    edits.push((after, after, format!("{indent}return {value};\n")));
    edits.sort_by_key(|e| std::cmp::Reverse(e.0));
    let mut child = source.to_vec();
    for (a, b, new) in edits {
        child.splice(part.opening + a..part.opening + b, new.chars());
    }
    let mut out = vec![(cs(FAMILY), child.clone())];
    // the default returns itself, with a label for each value below the first case: the table starts at 0
    let lowest = re_m(r"^[ \t]*case (\d+):")
        .find_all(&child)
        .iter()
        .filter_map(|m| child[m[2].unwrap()..m[3].unwrap()].iter().collect::<String>().parse::<u64>().ok())
        .min()
        .unwrap_or(0);
    let default = re_m(r"^([ \t]*)default:[ \t]*\n([ \t]*)break;");
    if let Some(d) = default.search(&child, 0).filter(|_| lowest <= 8) {
        let text = |a: usize, b: usize| child[a..b].iter().collect::<String>();
        let (label, inside) = (text(d[2].unwrap(), d[3].unwrap()), text(d[4].unwrap(), d[5].unwrap()));
        let below: String = (0..lowest).map(|n| format!("{label}case {n}:\n")).collect();
        let mut returned = child.clone();
        returned.splice(d[0].unwrap()..d[1].unwrap(), format!("{below}{label}default:\n{inside}return {value};").chars());
        out.push((cs(FAMILY), returned));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "switch_tail_return_break.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tail_follows_the_switch() {
        let src = "s32 f(s32 a) {\n    switch (a) {\n    case 1:\n        goto block_2;\nblock_2:\n        return 1;\n    default:\n        goto block_2;\n    }\n}\n";
        let out = variants(&cs(src), &cs("f"));
        assert_eq!(out[0].1.iter().collect::<String>(), "s32 f(s32 a) {\n    switch (a) {\n    case 1:\n        break;\n        break;\n    default:\n        break;\n    }\n    return 1;\n}\n");
    }
}
