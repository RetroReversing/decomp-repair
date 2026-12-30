//! else_chain_compare_zero.py: a later `else if (EXPR == K)` arm of a chain compared with zero instead.
//! Domain: a constant `int()` refuses or that does not fit an `i128` answers `None` (keep the Python).
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, group, py_int, re, span};
use super::cs;
use crate::scan::py_isspace;

const FAMILY: &str = "else_chain_compare_zero";
const LIMIT: usize = 6;
const EXPR: &str = r"[A-Za-z_]\w*(?:(?:\.|->)\w+|\[[^\[\]()]*\])*";
const NUMBER: &str = r"(?:0[xX][0-9a-fA-F]+|\d+)[uUlL]*";

type Text = Vec<char>;

pub const REPAIR_META: super::RustRepairMeta = super::RustRepairMeta {
    module: "else_chain_compare_zero",
    families: &["else_chain_compare_zero"],
    needs: &["source", "name", "asm"],
    order: 120,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

/// Whether the listing puts `k` in a register: then the target compares with it, not with zero.
fn loaded(asm: &[char], k: &[char]) -> bool {
    let digits: Text = k.iter().copied().take_while(|c| !"uUlL".contains(*c)).collect();
    let number = |w: &str| {
        let w = w.trim_start_matches('#');
        w.strip_prefix("0x").or_else(|| w.strip_prefix("0X")).map_or_else(|| w.parse::<i128>().ok(), |h| i128::from_str_radix(h, 16).ok())
    };
    let wanted = number(&digits.iter().collect::<String>());
    let load = re(r"\b(?:li\s+\$\w+|addiu\s+\$\w+\s*,\s*\$zero|ori\s+\$\w+\s*,\s*\$zero|cmpw?i\s+r\d+|cmp\s+r\d+)\s*,\s*(#?(?:0[xX][0-9a-fA-F]+|\d+))\b");
    load.find_all(asm).iter().any(|m| number(&group(asm, m, 1).iter().collect::<String>()) == wanted)
}

/// `_zero(text)`: the constant is zero; `None` when Python's `int` raises (or the value is beyond 128 bits).
fn zero(text: &[char]) -> Option<bool> {
    let mut t = text;
    while let Some(&c) = t.last() { if "uUlL".contains(c) { t = &t[..t.len() - 1]; } else { break; } }
    let hex = text.len() >= 2 && text[0] == '0' && (text[1] == 'x' || text[1] == 'X');
    Some(py_int(t, if hex { 16 } else { 10 })? == 0)
}

fn key(t: &[char]) -> Text { t.iter().copied().filter(|&c| !py_isspace(c)).collect() }

type Caps = Vec<Option<usize>>;

fn sites(test_rx: &crate::pyre::Regex, clean: &[char], start: usize, end: usize) -> Option<Vec<Caps>> {
    let tests = finditer(test_rx, clean, start, end);
    let (ge, gk) = (test_rx.names["expr"], test_rx.names["k"]);
    let else_rx = re(r"\belse\s*$");
    let mut found = vec![];
    for (position, test) in tests.iter().enumerate() {
        let ts = test[0].unwrap();
        if zero(group(clean, test, gk))? || else_rx.search(&clean[start..ts], 0).is_none() { continue; }
        let expr = key(group(clean, test, ge));
        let mut chain: Vec<&Caps> = vec![];
        for earlier in &tests[..position] {
            if key(group(clean, earlier, ge)) != expr { continue; }
            let (mut depth, mut low) = (0i64, 0i64);
            for &ch in &clean[earlier[0].unwrap()..ts] {
                depth += (ch == '{') as i64 - (ch == '}') as i64;
                low = low.min(depth);
            }
            if depth == 0 && low == 0 { chain.push(earlier); }
        }
        if !chain.is_empty() {
            let mut any_zero = false;
            for e in &chain { if zero(group(clean, e, gk))? { any_zero = true; break; } }
            if !any_zero { found.push(test.clone()); }
        }
    }
    found.truncate(LIMIT);
    Some(found)
}

/// `variants(source, name)`; `None` is "keep the Python".
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let test_rx = re(&format!(r"\bif\s*\(\s*(?P<expr>{EXPR})\s*(?P<op>==|!=)\s*(?P<k>{NUMBER})\s*\)"));
    let mut found = sites(&test_rx, &part.clean, part.opening, part.end)?;
    found.retain(|t| !loaded(asm, group(&part.clean, t, test_rx.names["k"])));
    if found.is_empty() { return Some(vec![]); }
    let gk = test_rx.names["k"];
    let mut groups: Vec<Vec<&Caps>> = vec![];
    if found.len() > 1 { groups.push(found.iter().collect()); }
    for s in &found { groups.push(vec![s]); }
    let mut out: Vec<(String, Text)> = vec![];
    for g in groups {
        let edits: Vec<_> = g.iter().map(|t| { let (a, b) = span(t, gk); (a, b, cs("0")) }).collect();
        let item = (FAMILY.to_string(), edit(source, &edits));
        if !out.contains(&item) { out.push(item); }
    }
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "else_chain_compare_zero.variants" => {
            let Some(r) = variants(&text(a[0]), &text(a[1]), &if a.len() > 2 { text(a[2]) } else { vec![] }) else { return Some("ni".into()) };
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_constant_the_listing_loads_stays() {
        let src = cs("void f(s32 a) {\n    if (a == 1) {\n        g();\n    } else if (a == 3) {\n        h();\n    }\n}\n");
        assert_eq!(variants(&src, &cs("f"), &[]).unwrap().len(), 1);
        assert!(variants(&src, &cs("f"), &cs("addiu $at, $zero, 0x3\n")).unwrap().is_empty());
    }
}
