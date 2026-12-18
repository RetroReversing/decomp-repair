//! product_operand_reuse_repairs.py: `g = A * B;` with one compound factor, staged through a declared scalar local that
//! the function assigns later (`h = A; g = h * B;`). Complete for every argument.
use super::csource::{blank, find, index_mentions, source_output_limit, spread_candidate_indices};
use super::global_pointer_run_repairs::{blocks, statements};
use super::pattern_repairs::{close_paren, finditer, group, re, re_m, slice, slice_from};
use super::cs;
use super::wave3_m_util::strip;
use crate::scan::py_isalnum;
use std::collections::HashSet;
use std::rc::Rc;

type Text = Vec<char>;
const FAMILY: &str = "product_operand_reuse";
const IDENT: &str = r"[A-Za-z_]\w*";

fn statement() -> crate::pyre::Regex {
    re(&format!(r"(?P<dest>{IDENT})\s*=(?!=)\s*(?P<value>[^;{{}}=]+?)\s*;"))
}

fn scalar() -> crate::pyre::Regex {
    re_m(&format!(
        r"^[ \t]*(?:register\s+)?(?:(?:unsigned|signed)\s+)?(?:long|int|short|char|u8|s8|u16|s16|u32|s32)\s+({IDENT})\s*;"
    ))
}

/// `_binary_operators(value)`: (position, operator) of each top-level binary operator.
pub fn binary_operators(value: &[char]) -> Vec<(usize, String)> {
    let (mut depth, mut found, mut position) = (0i64, vec![], 0usize);
    let two = ["<<", ">>", "&&", "||", "==", "!=", "<=", ">="];
    while position < value.len() {
        let ch = value[position];
        if ch == '(' || ch == '[' {
            depth += 1;
        } else if ch == ')' || ch == ']' {
            depth -= 1;
        } else if depth == 0 && "+-*/%&|^<>?:=!".contains(ch) {
            let pair: String = value[position..(position + 2).min(value.len())].iter().collect();
            let operator = if two.contains(&pair.as_str()) { pair } else { ch.to_string() };
            let before = crate::modules::pattern_repairs::rstrip(&value[..position]);
            if let Some(&l) = before.last() {
                if l == ')' || l == ']' || py_isalnum(l) || l == '_' {
                    found.push((position, operator.clone()));
                }
            }
            position += operator.chars().count() - 1;
        }
        position += 1;
    }
    found
}

pub fn strip_side(side: &[char]) -> Vec<char> {
    let mut side = strip(side).to_vec();
    while side.first() == Some(&'(') && close_paren(&side, 0) == Some(side.len()) {
        side = strip(&side[1..side.len() - 1]).to_vec();
    }
    side
}

pub fn compound(side: &[char]) -> bool {
    !binary_operators(&strip_side(side)).is_empty()
}

fn product(value: &[char]) -> Option<(Text, Text)> {
    let found = binary_operators(value);
    if found.len() != 1 || found[0].1 != "*" {
        return None;
    }
    let p = found[0].0;
    Some((strip(&value[..p]).to_vec(), strip(&value[p + 1..]).to_vec()))
}

fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(span) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(opening) = (span.0..span.1.min(clean.len())).find(|&i| clean[i] == '{') else { return vec![] };
    let Some(end) = crate::modules::pattern_repairs::close(&clean, opening, '{', '}') else { return vec![] };
    let scalar = scalar();
    let locals: Vec<Text> = finditer(&scalar, &clean[opening..end], 0, end - opening).iter().map(|m| group(&clean[opening..end], m, 1).to_vec()).collect();
    let key = format!("product_operand_reuse.mentions\u{0}{}", st(name));
    let mentions = crate::index::cached(source, &key, || Rc::new(index_mentions(&clean[..end], locals.iter())));
    let locals: Vec<_> = locals.iter().map(|name| {
        let word = re(&format!(r"(?<![\w.>]){}\b", st(name)));
        (name, word, &mentions[name.as_slice()])
    }).collect();
    let stmt = statement();
    let word = re(&format!(r"(?<![\w.>]){IDENT}\b"));
    let assignment = re(r"\s*=(?!=)\s*([^;]*);");
    let mut proposals = vec![];
    let mut seen_sites = HashSet::new();
    let mut seen_edits = HashSet::new();
    for (first, last) in blocks(&clean, opening, end) {
        for (start, stop) in statements(&clean, first, last) {
            let Some(hit) = stmt.match_at(&clean[..stop], start).filter(|m| m[1] == Some(stop)) else { continue };
            if !seen_sites.insert(start) {
                continue;
            }
            let dest = group(&clean, &hit, 1);
            let value = group(&clean, &hit, 2);
            let Some((left, right)) = product(value) else { continue };
            let left_compound = compound(&left);
            if left_compound == compound(&right) {
                continue;
            }
            let before_text = scalar_sub(&scalar, slice(&clean, opening, start));
            let read_names: HashSet<_> = word.find_all(&before_text).iter().map(|hit| group(&before_text, hit, 0))
                .chain(word.find_all(value).iter().map(|hit| group(value, hit, 0))).collect();
            let (factor, other) = if left_compound { (&left, &right) } else { (&right, &left) };
            let (factor, other, dest_text) = (st(factor), st(other), st(dest));
            for &(staged, ref local_word, occurrences) in &locals {
                if staged == dest || read_names.contains(staged.as_slice()) {
                    continue;
                }
                let Some(&next) = occurrences.get(occurrences.partition_point(|&p| p < stop)) else { continue };
                let rest = &clean[next + staged.len()..end];
                let Some(assigned) = assignment.match_at(rest, 0) else { continue };
                if local_word.search(group(rest, &assigned, 1), 0).is_some() {
                    continue;
                }
                let local_name = st(staged);
                for prod in [format!("{local_name} * {other}"), format!("{other} * {local_name}")] {
                    let replacement = format!("{local_name} = {factor}; {dest_text} = {prod};");
                    let proposal = (start, stop, replacement);
                    if seen_edits.insert(proposal.clone()) {
                        proposals.push(proposal);
                    }
                }
            }
        }
    }

    let limit = source_output_limit(source);
    let ordered = if proposals.len() > limit {
        spread_candidate_indices(proposals.len(), limit)
    } else {
        (0..proposals.len()).collect()
    };
    let mut result = vec![];
    let mut seen = HashSet::new();
    for index in ordered {
        let (start, stop, replacement) = &proposals[index];
        let mut text = Vec::with_capacity(source.len() + replacement.len());
        text.extend_from_slice(&source[..*start]);
        text.extend(replacement.chars());
        text.extend_from_slice(&source[*stop..]);
        if seen.insert(text.clone()) {
            result.push((FAMILY.to_string(), text));
        }
    }
    result
}

fn scalar_sub(re: &crate::pyre::Regex, t: &[char]) -> Text {
    crate::modules::csource::sub(re, t, &[])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "product_operand_reuse_repairs.variants" => {
            Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_both_operand_orders_for_an_unused_local() {
        let source = "void update(void) {\ns32 scratch;\nresult = (a + b) * c;\nscratch = 0;\n}";
        let actual = variants(&cs(source), &cs("update"));
        let expected = ["scratch * c", "c * scratch"].map(|product| {
            let statement = format!("scratch = (a + b); result = {product};");
            (FAMILY.to_string(), cs(&source.replace("result = (a + b) * c;", &statement)))
        });
        assert_eq!(actual, expected);
    }

    #[test]
    fn selects_sites_before_copying_a_large_function() {
        let mut source = String::from("void update(void) {\n");
        for i in 0..40 {
            source.push_str(&format!("s32 scratch_{i};\n"));
        }
        for i in 0..160 {
            source.push_str(&format!("result_{i} = (a + b) * c;\n"));
        }
        for i in 0..40 {
            source.push_str(&format!("scratch_{i} = 0;\n"));
        }
        source.push_str(&"/* pad */\n".repeat(4_500));
        source.push_str("}\n");
        let input = cs(&source);
        let children = variants(&input, &cs("update"));
        assert_eq!(children.len(), source_output_limit(&input));
        assert!(st(&children[0].1).contains("scratch_0 = (a + b); result_0 = scratch_0 * c;"));
        assert!(children.iter().any(|(_, child)| st(child).contains("; result_159 = scratch_")));
    }
}
