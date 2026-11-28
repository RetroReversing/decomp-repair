//! constant_chain_swap.py: a chain storing one literal, `a = b = K;`, with its two targets exchanged: `b = a = K;`.
//! All inputs return `Vec` cleanly without `"ni"` fallbacks.
use super::integer_repair_support::view;
use super::pattern_repairs::{contains, finditer, re};
use super::wave10_p_util::gspan;
use super::{cs, rx};

type Text = Vec<char>;
const FAMILY: &str = "constant_chain_swap";
const LIMIT: usize = 8;
const LVALUE: &str = r"[*(\w][^;{}=!<>?]*?(?:->[^;{}=!<>?]*?)*";

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if re(r"\bvolatile\b").search(&part.clean[part.opening..part.end], 0).is_some() {
        return vec![];
    }
    let chain = rx(
        &[&cs(&format!(
            r"(?<=[;{{}}])(?P<gap>\s*)(?P<first>{LVALUE})(?<![-+*/%&|^\s])(?P<one>\s*=\s*)(?P<second>{LVALUE})(?<![-+*/%&|^\s])(?P<two>\s*=\s*)(?P<value>-?(?:0[xX][0-9a-fA-F]+|\d+(?:\.\d+f?)?)[uUlL]*)\s*;"
        ))],
        0,
    );
    let bad_call = re(r"\b(?!(?:if|sizeof|M2C_FIELD)\b)[A-Za-z_]\w*\s*\(");
    let bad_kw = re(r"(?:else|return|case|do|if|while|for)\b");
    let invalid = |text: &[char]| -> bool {
        let parens = text.iter().filter(|&&c| c == '(').count() != text.iter().filter(|&&c| c == ')').count();
        contains(text, "++")
            || contains(text, "--")
            || parens
            || bad_call.search(text, 0).is_some()
            || bad_kw.match_at(text, 0).is_some()
    };
    let mut children = vec![];
    for hit in finditer(&chain, &part.clean, part.opening, part.end) {
        let (fs, fe) = gspan(&hit, &chain, "first").unwrap();
        let (ss, se) = gspan(&hit, &chain, "second").unwrap();
        let first = &source[fs..fe];
        let second = &source[ss..se];
        if first == second || invalid(first) || invalid(second) {
            continue;
        }
        let mut child = Vec::with_capacity(source.len());
        child.extend_from_slice(&source[..fs]);
        child.extend_from_slice(second);
        child.extend_from_slice(&source[fe..ss]);
        child.extend_from_slice(first);
        child.extend_from_slice(&source[se..]);
        children.push((FAMILY.to_string(), child));
        if children.len() == LIMIT {
            break;
        }
    }
    children
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "constant_chain_swap.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| {
            tuple(&[s(&cs(f)), s(t)])
        })),
        _ => None,
    }
}
