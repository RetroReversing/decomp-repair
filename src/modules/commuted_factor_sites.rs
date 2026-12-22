//! Rust-only repair: `commuted_factor`'s swap made at two sites together.
//!
//! Two arms ending in the same statement are cross-jumped into one tail; swapping factors in one alone splits the
//! tails (10 extra instructions, 30 -> 1440), in both it matches (30 -> 0, a 161-instruction N64 function, KMC GCC 2.7.2).
use super::commuted_factor;
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "commuted_factor_sites",
    families: &["commuted_factor_sites"],
    needs: &["source", "name"],
    order: 179,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "commuted_factor_sites";
const LIMIT: usize = 24;

/// The one span `child` changed: (from, to in `source`, the new text).
fn change(source: &[char], child: &[char]) -> (usize, usize, Text) {
    let head = source.iter().zip(child).take_while(|(a, b)| a == b).count();
    let tail = source[head..].iter().rev().zip(child[head..].iter().rev()).take_while(|(a, b)| a == b).count();
    (head, source.len() - tail, child[head..child.len() - tail].to_vec())
}

pub fn pairs(source: &[char], children: &[Text]) -> Vec<(Text, Text)> {
    let changes: Vec<_> = children.iter().take(32).map(|c| change(source, c)).collect();
    let mut found: Vec<(usize, Text)> = vec![];
    for (i, a) in changes.iter().enumerate() {
        for b in &changes[i + 1..] {
            let (first, second) = if a.0 <= b.0 { (a, b) } else { (b, a) };
            if first.1 > second.0 {
                continue;
            }
            let mut child = source.to_vec();
            child.splice(second.0..second.1, second.2.iter().copied());
            child.splice(first.0..first.1, first.2.iter().copied());
            // the more alike the two changes, the likelier they are one shape in two arms
            let alike = first.2.iter().zip(&second.2).take_while(|(x, y)| x == y).count()
                + first.2.iter().rev().zip(second.2.iter().rev()).take_while(|(x, y)| x == y).count();
            let unlike = first.2.len().max(second.2.len()).saturating_sub(alike);
            found.push((unlike, child));
        }
    }
    found.sort_by_key(|f| f.0);
    found.into_iter().take(LIMIT).map(|f| (cs(FAMILY), f.1)).collect()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let children: Vec<Text> = commuted_factor::variants(source, name, &[]).unwrap_or_default().into_iter().map(|(_, t)| cs(&t)).collect();
    pairs(source, &children)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "commuted_factor_sites.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_changes_are_made_together() {
        let source = cs("a*b; c; a*b;");
        let out = pairs(&source, &[cs("b*a; c; a*b;"), cs("a*b; c; b*a;")]);
        assert_eq!(out[0].1, cs("b*a; c; b*a;"));
    }
}
