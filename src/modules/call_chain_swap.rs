//! call_chain_swap: a chained assignment of a computed value, `a = b = f(x);`, with its two targets exchanged:
//! `b = a = f(x);`.
//!
//! Why: GCC stores the targets of a chain right to left, so the order of the two stores after the call follows the
//! order the source named them in. `constant_chain_swap` only exchanges chains of a literal; an N64 scene-setup
//! switch (KMC gcc 2.7.2 -O2, 842 instructions) stored an allocator's result to two globals in the other order, and
//! exchanging them was its last step (40 -> 0). The value may be any expression without an assignment in it; the
//! literal chains stay with `constant_chain_swap`.
use super::integer_repair_support::view;
use super::pattern_repairs::{contains, finditer, re};
use super::wave10_p_util::gspan;
use super::{cs, rx, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "call_chain_swap",
    families: &["call_chain_swap"],
    needs: &["source", "name"],
    order: 57,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;
const FAMILY: &str = "call_chain_swap";
const LIMIT: usize = 8;
const LVALUE: &str = r"[*(\w][^;{}=!<>?]*?(?:->[^;{}=!<>?]*?)*";

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if re(r"\bvolatile\b").search(&part.clean[part.opening..part.end], 0).is_some() {
        return vec![];
    }
    let chain = rx(
        &[&cs(&format!(
            r"(?<=[;{{}}])(?P<gap>\s*)(?P<first>{LVALUE})(?<![-+*/%&|^\s])(?P<one>\s*=\s*)(?P<second>{LVALUE})(?<![-+*/%&|^\s])(?P<two>\s*=\s*)(?P<value>[^;{{}}=]+)\s*;"
        ))],
        0,
    );
    let literal = re(r"^\s*-?(?:0[xX][0-9a-fA-F]+|\d+(?:\.\d+f?)?)[uUlL]*\s*$");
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
        let (vs, ve) = gspan(&hit, &chain, "value").unwrap();
        let first = &source[fs..fe];
        let second = &source[ss..se];
        let value = &part.clean[vs..ve];
        let opens = value.iter().filter(|&&c| c == '(').count();
        if first == second
            || invalid(first)
            || invalid(second)
            || literal.search(value, 0).is_some()
            || opens != value.iter().filter(|&&c| c == ')').count()
            || contains(value, "++")
            || contains(value, "--")
        {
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
        "call_chain_swap.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| {
            tuple(&[s(&cs(f)), s(t)])
        })),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str, name: &str) -> Vec<String> {
        let s: Vec<char> = src.chars().collect();
        variants(&s, &cs(name)).into_iter().map(|(_, c)| c.into_iter().collect()).collect()
    }

    /// The scene-setup switch's last step: the allocator's result stored to the base before the cursor.
    #[test]
    fn exchanges_the_targets_of_a_call_chain() {
        let src = "void f(void) {\n    if (gSize != 0) {\n        gBase = gCursor = alloc(gSize);\n    }\n}\n";
        let out = run(src, "f");
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("gCursor = gBase = alloc(gSize);"));
    }

    #[test]
    fn leaves_literals_side_effects_and_single_assignments_alone() {
        assert!(run("void f(void) {\n    a = b = 3;\n}\n", "f").is_empty());
        assert!(run("void f(void) {\n    a = b = c++;\n}\n", "f").is_empty());
        assert!(run("void f(void) {\n    a = g(x);\n}\n", "f").is_empty());
        assert!(run("void f(void) {\n    p[g()] = b = h();\n}\n", "f").is_empty());
        assert!(run("void f(void) {\n    volatile int v;\n    a = b = g();\n}\n", "f").is_empty());
    }

    #[test]
    fn exchanges_an_expression_chain() {
        let out = run("void f(int x) {\n    p->a = q[1] = x + 4;\n}\n", "f");
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("q[1] = p->a = x + 4;"));
    }
}
