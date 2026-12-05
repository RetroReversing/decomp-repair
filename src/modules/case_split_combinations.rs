//! case_split_combinations.py: each case-temporary split with each read-modify-write fold applied to it. Complete.
use super::{case_temporary_repairs, compound_global_update_repairs};
use super::cs;

type Text = Vec<char>;

const FAMILY: &str = "case_temporary_split_combined";
const SPLITS: usize = 4;
const FOLDS: usize = 6;
const LIMIT: usize = 12;

/// `variants(source, name)`: `[(FAMILY, source)]`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let mut out: Vec<(String, Text)> = vec![];
    let mut seen: Vec<Text> = vec![source.to_vec()];
    let splits: Vec<Text> = case_temporary_repairs::variants(source, name)
        .into_iter()
        .filter(|(f, _)| f == "case_temporary_split")
        .map(|(_, t)| t)
        .take(SPLITS)
        .collect();
    for split in splits {
        for (_, folded) in compound_global_update_repairs::variants(&split, name).into_iter().take(FOLDS) {
            if !seen.contains(&folded) {
                seen.push(folded.clone());
                out.push((FAMILY.to_string(), folded));
                if out.len() >= LIMIT {
                    return out;
                }
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "case_split_combinations.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
