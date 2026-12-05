//! scope_topology_repairs.py: move macro-scope boundaries (do{..}while(0)) without moving operations.
//! Public Python-named function: `variants`. Python `facts` is `bit_predicate_repairs::facts`.
use super::bit_predicate_repairs::{facts, wrap};
use super::integer_repair_support::{edit, IDENT};
use super::pattern_repairs::{close, finditer, group, re, slice, span};

type Text = Vec<char>;

const FAMILIES: [&str; 3] = ["operation_scope_depth", "operation_scope_merge", "operation_scope_unwrap"];

fn idents(t: &[char]) -> Vec<Text> {
    re(IDENT).find_all(t).iter().map(|m| t[m[0].unwrap()..m[1].unwrap()].to_vec()).collect()
}

fn push_unique(results: &mut Vec<(String, Text)>, item: (String, Text)) {
    results.push(item);
}

/// `variants(source, name, header='', arch=None, *, language=None, int_bits=None)`.
pub fn variants(source: &[char], name: &[char], header: &[char], arch: Option<&[char]>, language: Option<&[char]>, int_bits: Option<i128>) -> Vec<(String, Text)> {
    let Some((part, types, _macros)) = facts(source, name, header, arch, language, int_bits) else { return vec![] };
    let macros = _macros;
    let mut results: Vec<(String, Text)> = vec![];
    let region = slice(&part.clean, part.opening, part.end);
    let pattern = re(&format!(r"(?<=[;{{}}])\s*({IDENT})\s*=(?!=)([^;{{}}]+);"));
    let bad = re(&format!(r"[^\w\s+*<()\-0-9]|\b{IDENT}\s*\("));
    let ops = re(r"<<|\*|\+");
    for hit in finditer(&pattern, region, 0, region.len()) {
        let dest = group(region, &hit, 1);
        if !types.iter().any(|(n, _)| n == dest) {
            continue;
        }
        let rhs = group(region, &hit, 2);
        if !idents(rhs).iter().all(|n| types.iter().any(|(t, _)| t == n)) || ops.search(rhs, 0).is_none() {
            continue;
        }
        if bad.search(rhs, 0).is_some() || rhs.windows(2).any(|w| w == ['+', '+'] || w == ['-', '-']) {
            continue;
        }
        let (hs, he) = span(&hit, 0);
        let (start, end) = (part.opening + hs, part.opening + he);
        for depth in [1usize, 3, 5] {
            let w: Text = wrap(&source[start..end].iter().collect::<String>(), depth).chars().collect();
            push_unique(&mut results, (FAMILIES[0].to_string(), edit(source, &[(start, end, w)])));
        }
        if results.len() >= 9 {
            break;
        }
    }
    let mut loops: Vec<(usize, usize, usize, usize)> = vec![];
    let dopat = re(r"\bdo\s*\{");
    let latch = re(r"\s*while\s*\(\s*0\s*\)\s*;");
    let banned = re(r"\b(?:break|continue|return|goto|case|default|volatile|asm|__asm__)\b|#|(?<!:):(?!:)");
    for hit in finditer(&dopat, region, 0, region.len()) {
        let (hs, he) = span(&hit, 0);
        let begin = part.opening + hs;
        let opening = part.opening + he - 1;
        let Some(end) = close(&part.clean, opening, '{', '}') else { continue };
        if end == 0 {
            continue;
        }
        let Some(l) = latch.match_at(&part.clean, end) else { continue };
        let body = slice(&part.clean, opening + 1, end - 1);
        if banned.search(body, 0).is_some() {
            continue;
        }
        if idents(body).iter().any(|n| macros.contains(n)) {
            continue;
        }
        loops.push((begin, opening, end, l[1].unwrap()));
    }
    for &(begin, opening, end, stop) in loops.iter().take(4) {
        let stop_abs = stop;
        results.push((FAMILIES[2].to_string(), edit(source, &[(begin, stop_abs, source[opening..end].to_vec())])));
        let right = loops.iter().find(|l| l.0 >= stop_abs && slice(&part.clean, stop_abs, l.0).iter().all(|c| crate::scan::py_isspace(*c)));
        if let Some(r) = right {
            let mut body: String = source[opening..end].iter().collect();
            body.extend(source[r.1..r.2].iter());
            let w: Text = wrap(&body, 1).chars().collect();
            results.push((FAMILIES[1].to_string(), edit(source, &[(begin, r.3, w)])));
        }
    }
    let mut out: Vec<(String, Text)> = vec![];
    for r in results {
        if !out.contains(&r) {
            out.push(r);
        }
    }
    out.truncate(17);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "scope_topology_repairs.variants" => {
            if a.len() != 6 || a[0] == "none" || a[1] == "none" || a[2] == "none" {
                return Some("ni".into());
            }
            let arch = if a[3] == "none" { None } else { Some(text(a[3])) };
            let language = if a[4] == "none" { None } else { Some(text(a[4])) };
            let Ok(bits) = (if a[5] == "none" { Ok(None) } else { a[5].parse::<i128>().map(Some) }) else { return Some("ni".into()) };
            let v = variants(&text(a[0]), &text(a[1]), &text(a[2]), arch.as_deref(), language.as_deref(), bits);
            Some(list(&v, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])))
        }
        _ => None,
    }
}
