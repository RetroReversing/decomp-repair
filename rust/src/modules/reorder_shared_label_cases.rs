//! reorder_shared_label_cases.py: move one non-fallthrough switch case while retaining shared internal labels.
//! Public Python-named function: `variants(source, name, header='')`. Hands back (`None`) when `brace_pairs` does.
use super::arm_block_support::brace_pairs;
use super::cs;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close, close_paren, finditer, group, lstrip, re, re_m, rstrip, slice};
use super::wave21a_util::esc;
use super::wave24a_util::fullmatch;
use std::collections::BTreeSet;

type Text = Vec<char>;

const FAMILY: &str = "reorder_shared_label_cases";
const LIMIT: usize = 56;

fn idents(t: &[char]) -> Vec<Text> {
    re(IDENT).find_all(t).iter().map(|m| t[m[0].unwrap()..m[1].unwrap()].to_vec()).collect()
}

fn strip(t: &[char]) -> &[char] {
    lstrip(rstrip(t))
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let mut context = source.to_vec();
    context.push('\n');
    context.extend_from_slice(header);
    if re(r"\b__(?:LINE|COUNTER)__\b").search(&context, 0).is_some() {
        return Some(vec![]);
    }
    let macro_re = re_m(&format!(r"^\s*#\s*(?:define|undef)\s+({IDENT})\b"));
    let macros: BTreeSet<Text> = finditer(&macro_re, &context, 0, context.len()).iter().map(|m| group(&context, m, 1).to_vec()).collect();
    let clean = &part.clean;
    let mut result: Vec<(String, Text)> = vec![];
    let region = slice(clean, part.opening, part.end);
    let label_re = re_m(r"^[ \t]*(?:case\s+([^:]+?)\s*|default\s*):");
    let brace_re = re(r"\s*\{");
    for head in finditer(&re(r"\bswitch\s*\("), region, 0, region.len()) {
        let paren = part.opening + head[1].unwrap() - 1;
        let after = close_paren(clean, paren).filter(|&a| a != 0);
        let brace = after.and_then(|a| brace_re.match_at(slice(clean, a, part.end), 0));
        let Some(brace) = brace else { continue };
        let opening = after.unwrap() + brace[1].unwrap() - 1;
        let end = close(clean, opening, '{', '}').filter(|&e| e != 0);
        let pairs = match end {
            Some(e) => match brace_pairs(clean, opening as isize, e as isize) {
                None => return None,
                Some(p) => p,
            },
            None => None,
        };
        let Some(pairs) = pairs.filter(|p| !p.is_empty()) else { continue };
        let end = end.unwrap();
        let labels: Vec<Vec<Option<usize>>> = finditer(&label_re, clean, opening + 1, end - 1)
            .into_iter()
            .filter(|m| !pairs.iter().any(|&(a, b)| a != opening && a < m[0].unwrap() && m[0].unwrap() < b))
            .collect();
        let value = |m: &Vec<Option<usize>>| m[2].is_some();
        if !(3..=9).contains(&labels.len()) || value(&labels[labels.len() - 1]) || labels[..labels.len() - 1].iter().any(|m| !value(m)) {
            continue;
        }
        let mut spans: Vec<(usize, usize)> = vec![];
        for i in 0..labels.len() - 1 {
            let stop = labels[i + 1][0].unwrap();
            let body = strip(slice(clean, labels[i][1].unwrap(), stop));
            if fullmatch(&format!(r"goto\s+{IDENT}\s*;"), body).is_some() {
                spans.push((labels[i][0].unwrap(), stop));
                continue;
            }
            if body.first() != Some(&'{') {
                break;
            }
            let Some(block) = close(body, 0, '{', '}').filter(|&b| b != 0) else { break };
            if fullmatch(r"\s*break\s*;\s*", slice(body, block, body.len())).is_none() {
                break;
            }
            spans.push((labels[i][0].unwrap(), stop));
        }
        if spans.len() != labels.len() - 1 {
            continue;
        }
        let internal = slice(clean, opening, end);
        let default = cs("default");
        let case = cs("case");
        let named: BTreeSet<Text> = finditer(&re(&format!(r"(?<![\w?:])({IDENT})\s*:(?!:)")), internal, 0, internal.len())
            .iter()
            .map(|m| group(internal, m, 1).to_vec())
            .filter(|n| *n != default && *n != case)
            .collect();
        let jumps: BTreeSet<Text> = finditer(&re(&format!(r"\bgoto\s+({IDENT})\s*;")), internal, 0, internal.len()).iter().map(|m| group(internal, m, 1).to_vec()).collect();
        if named.intersection(&jumps).next().is_none() || named.intersection(&macros).next().is_some() {
            continue;
        }
        let mut outside = slice(clean, part.opening, opening).to_vec();
        outside.extend_from_slice(slice(clean, end, part.end));
        if named.iter().any(|l| re(&format!(r"\bgoto\s+{}\b", esc(l))).search(&outside, 0).is_some()) {
            continue;
        }
        let null_defs: Vec<Text> = finditer(&re_m(r"^\s*#\s*define\s+NULL\s+([^\n]+)"), &context, 0, context.len()).iter().map(|m| group(&context, m, 1).to_vec()).collect();
        let null_ok = fullmatch_nulls(&null_defs) && re_m(r"^\s*#\s*undef\s+NULL\b").search(&context, 0).is_none();
        let safe_null = !null_defs.is_empty() && null_ok;
        let nul = cs("NULL");
        let used: BTreeSet<Text> = idents(internal).into_iter().collect();
        if macros.iter().any(|m| !(safe_null && *m == nul) && used.contains(m)) {
            continue;
        }
        let texts: Vec<&[char]> = spans.iter().map(|&(a, b)| &source[a..b]).collect();
        for old in 0..texts.len() {
            for new in 0..texts.len() {
                if old == new {
                    continue;
                }
                let mut order: Vec<usize> = (0..texts.len()).collect();
                let item = order.remove(old);
                order.insert(new, item);
                let changed: Text = order.iter().flat_map(|&i| texts[i].iter().copied()).collect();
                result.push((FAMILY.to_string(), edit(source, &[(spans[0].0, spans[spans.len() - 1].1, changed)])));
                if result.len() >= LIMIT {
                    return Some(result);
                }
            }
        }
    }
    Some(result)
}

fn fullmatch_nulls(defs: &[Text]) -> bool {
    defs.iter().all(|d| fullmatch(r"\s*\(\s*\(\s*void\s*\*\s*\)\s*0\s*\)\s*", d).is_some())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "reorder_shared_label_cases.variants" => {
            if a.len() != 3 || a.iter().any(|x| *x == "none") {
                return Some("ni".into());
            }
            let Some(v) = variants(&text(a[0]), &text(a[1]), &text(a[2])) else { return Some("ni".into()) };
            Some(list(&v, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])))
        }
        _ => None,
    }
}
