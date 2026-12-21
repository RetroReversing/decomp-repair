//! masked_constant_live_source.py: a masked constant (`0 & 0xFF`) that the target computes from the live variable it came from.
//! `variants` returns `None` where Python raises (`int()` of a decimal literal with a leading zero) or a literal passes 128 bits.
use super::integer_repair_support::{dominates, edit, view, written_in, IDENT, NUMBER};
use super::pattern_repairs::{finditer, group, re, re_m, span};
use super::wave3_m_util::int0;
use super::{cs, escape};

type Text = Vec<char>;
const FAMILY: &str = "masked_constant_live_source";
const LIMIT: usize = 6;

fn value(text: &[char]) -> Option<u128> {
    let end = text.iter().rposition(|c| !"uUlL".contains(*c)).map_or(0, |p| p + 1);
    int0(&text[..end]).ok().flatten()
}

/// `_has_mask(asm, mask)`.
fn has_mask(asm: &[char], mask: &[char]) -> bool {
    if asm.is_empty() {
        return true;
    }
    let lower: Text = asm.iter().flat_map(|c| c.to_lowercase()).collect();
    let m: String = mask[2..].iter().flat_map(|c| c.to_lowercase()).collect();
    re(&format!(r"\bandi\s+\$\w+\s*,\s*\$\w+\s*,\s*(?:0x)?{m}\b")).search(&lower, 0).is_some()
}

/// `variants(source, name, asm='')`.
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let body = &part.clean;
    let region = &body[part.opening..part.end];
    if re_m(r"\b(?:volatile|asm|__asm__)\b|^\s*#").search(region, 0).is_some() {
        return Some(vec![]);
    }
    let masked = re_m(&format!(r"^(?P<lead>[ \t]*)(?P<lhs>{IDENT})\s*=\s*(?P<k>{NUMBER})\s*&\s*(?P<m>0[xX](?:[fF]{{2}}|[fF]{{4}}))\s*;"));
    let assigned_re = re_m(&format!(r"(?<![\w.>])(?P<name>{IDENT})\s*=\s*(?P<k>{NUMBER})\s*;"));
    let mut out: Vec<(Text, Text)> = vec![];
    for hit in finditer(&masked, body, part.opening, part.end) {
        let (lhs, k_text, m_text) = (group(body, &hit, 2), group(body, &hit, 3), group(body, &hit, 4));
        if !has_mask(asm, m_text) {
            continue;
        }
        let k = value(k_text)?;
        // A variable holds `k` at the site only when its last assignment before it is `n = k;`, that assignment runs on
        // every path to the site, and nothing writes `n` after it. #2ca9: `var_v0 = 1 & 0xFF;` became
        // `var_v0 = var_s3 & 0xFF;` from a `var_s3 = 1;` in another branch, where `var_s3` is 0: a different program.
        let site = hit[0].unwrap();
        let assigned: Vec<(Text, (usize, usize), Option<u128>)> = finditer(&assigned_re, body, part.opening, site)
            .iter()
            .map(|a| (group(body, a, 1).to_vec(), span(a, 0), value(group(body, a, 2))))
            .collect();
        if assigned.iter().any(|(n, _, v)| n != lhs && v.is_none()) {
            return None;
        }
        let mut sources: Vec<Text> = vec![];
        for (n, _, _) in &assigned {
            if *n == lhs || sources.contains(n) {
                continue;
            }
            let Some((_, (a_start, a_end), v)) = assigned.iter().rev().find(|(m, _, _)| m == n) else { continue };
            let name_start = a_start + body[*a_start..].iter().position(|c| !c.is_whitespace()).unwrap_or(0);
            if *v != Some(k)
                || !dominates(body, name_start, *a_end, site)
                || written_in(body, n, *a_end, part.end)
                || super::integer_repair_support::address_taken(&body[part.opening..part.end], n)
            {
                continue;
            }
            sources.push(n.clone());
        }
        let rest = &body[hit[1].unwrap()..part.end.min(body.len())];
        let m_s: String = m_text.iter().collect();
        let reads: Vec<bool> = sources
            .iter()
            .map(|n| re(&format!(r"\b{}\s*&\s*{}", escape(n).iter().collect::<String>(), m_s)).search(rest, 0).is_some())
            .collect();
        let mut order: Vec<usize> = (0..sources.len()).collect();
        order.sort_by_key(|&i| !reads[i]);
        for &i in order.iter().take(3) {
            let (at, _) = span(&hit, 3);
            let mut t = sources[i].clone();
            t.extend(cs(" & "));
            t.extend_from_slice(m_text);
            out.push((cs(FAMILY), edit(source, &[(at, span(&hit, 4).1, t)])));
        }
    }
    let mut dedup: Vec<(Text, Text)> = vec![];
    for o in out {
        if !dedup.contains(&o) {
            dedup.push(o);
        }
    }
    dedup.truncate(LIMIT);
    Some(dedup)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    match name {
        "masked_constant_live_source.variants" => Some(match variants(&text(a[0]), &text(a[1]), &text(a[2])) {
            Some(v) => list(&v, |(f, t)| tuple(&[s(f), s(t)])),
            None => "ni".into(),
        }),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f"), &cs("")).unwrap().into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn a_constant_comes_from_a_variable_that_holds_it_there() {
        let got = run("void f(void) {\n    s32 x;\n    s32 flag;\n    flag = 1;\n    g();\n    if (a) {\n        x = 1 & 0xFF;\n    }\n}\n");
        assert_eq!(got, ["void f(void) {\n    s32 x;\n    s32 flag;\n    flag = 1;\n    g();\n    if (a) {\n        x = flag & 0xFF;\n    }\n}\n"]);
    }

    #[test]
    fn never_from_a_variable_that_may_hold_something_else() {
        // #2ca9: `var_s3 = 1;` sat in another branch; where the mask is, `var_s3` is 0
        let other_branch = "void f(void) {\n    s32 x;\n    s32 s3;\n    s3 = 0;\n    if (a) {\n        s3 = 1;\n        x = s3 & 0xFF;\n    } else {\n        x = 1 & 0xFF;\n    }\n}\n";
        assert!(run(other_branch).is_empty(), "{:?}", run(other_branch));
        // set to it under an `if`, written again later, or its address taken
        assert!(run("void f(void) {\n    s32 x;\n    s32 s3;\n    if (a) {\n        s3 = 1;\n    }\n    x = 1 & 0xFF;\n}\n").is_empty());
        assert!(run("void f(void) {\n    s32 x;\n    s32 s3;\n    s3 = 1;\n    while (a) {\n        x = 1 & 0xFF;\n        s3 = 2;\n    }\n}\n").is_empty());
        assert!(run("void f(void) {\n    s32 x;\n    s32 s3;\n    s3 = 1;\n    h(&s3);\n    x = 1 & 0xFF;\n}\n").is_empty());
        // a `case` that enters between them (one of a `switch` opened after the assignment cannot)
        assert!(run("void f(void) {\n    s32 x;\n    s32 s3;\n    switch (a) {\n    case 0:\n        s3 = 1;\n    case 1:\n        x = 1 & 0xFF;\n    }\n}\n").is_empty());
        assert_eq!(run("void f(void) {\n    s32 x;\n    s32 s3;\n    s3 = 1;\n    switch (a) {\n    case 1:\n        x = 1 & 0xFF;\n    }\n}\n").len(), 1);
    }
}
