//! inverted_clamp_store_arms.py: a clamp whose two values meet in one store, written as the inverted test with the store in each arm.
use super::csource::find;
use super::{cs, escape, rx};

type Text = Vec<char>;

fn grp<'a>(t: &'a [char], c: &[Option<usize>], n: usize) -> &'a [char] {
    &t[c[2 * n].unwrap()..c[2 * n + 1].unwrap()]
}

fn invert(op: &[char]) -> Vec<char> {
    let s: String = op.iter().collect();
    cs(match s.as_str() {
        ">" => "<=",
        "<" => ">=",
        ">=" => "<",
        "<=" => ">",
        "==" => "!=",
        _ => "==",
    })
}

/// `variants(source, name)`: `[(family, source)]`, at most 6.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some((s, e)) = find(source, name) else { return vec![] };
    let body = &source[s..e];
    let pat = rx(
        &[&cs(
            r"(\n[ \t]*)if \((\w+) (>=|<=|==|!=|>|<) ([^()\n]+)\)\s*\{\s*(\w+) = ([^;\n]+);\s*\}\s*else\s*\{\s*\5 = ([^;\n]+);\s*\}(\s*\{?\s*)(\*\(\([^;\n]*?\)\)|\w+(?:->\w+|\[[^\]\n]+\])*) = \5;",
        )],
        0,
    );
    let mut out = vec![];
    for m in pat.find_all(body) {
        let g = |n: usize| grp(body, &m, n);
        let (ind, t, op, k, v, first, second, gap, dest) = (g(1), g(2), g(3), g(4), g(5), g(6), g(7), g(8), g(9));
        let (m0, m1) = (m[0].unwrap(), m[1].unwrap());
        let later = rx(&[&cs(r"\b"), &escape(v), &cs(r"\b")], 0);
        if later.search(&body[m1..], 0).is_some() {
            continue;
        }
        let mut gap = gap.to_vec();
        while matches!(gap.last(), Some(' ') | Some('\t')) {
            gap.pop();
        }
        let sp = cs(" ");
        let inv = invert(op);
        let (lb, rb, semi, eq, pad2) = (cs("{"), cs("}"), cs(";"), cs(" = "), cs("  "));
        let (kif, kelse, op_, cl) = (cs("if ("), cs("else"), inv.as_slice(), cs(")"));
        let parts: Vec<&[char]> = vec![
            ind, &kif, t, &sp, op_, &sp, k, &cl, ind, &lb, ind, &pad2, dest, &eq, second, &semi, ind, &rb, ind, &kelse, ind, &lb, ind, &pad2, dest,
            &eq, first, &semi, ind, &rb, &gap,
        ];
        let new: Text = parts.iter().flat_map(|p| p.iter().copied()).collect();
        let mut text: Text = source[..s].to_vec();
        text.extend_from_slice(&body[..m0]);
        text.extend(new);
        text.extend_from_slice(&body[m1..]);
        text.extend_from_slice(&source[e..]);
        out.push((cs("inverted_clamp_store_arms"), text));
    }
    out.truncate(6);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "inverted_clamp_store_arms.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
