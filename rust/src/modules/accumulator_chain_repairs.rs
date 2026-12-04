//! accumulator_chain_repairs.py: a one-use temporary of a loaded shift folded into the accumulator its product starts.
//! Complete for every argument.
use super::integer_repair_support::view;
use super::line_scan::apply;
use super::pattern_repairs::{finditer, re};
use super::wave3_m_util::grp;
use super::{cs, escape, rx};

type Text = Vec<char>;

const FAMILY: &str = "accumulator_chain";

fn cat(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let mut out = vec![];
    let pattern = re(concat!(
        r"([ \t]*)([A-Za-z_]\w*) = \((.*?) >> (\d+)\);[ \t]*\n",
        r"((?:[ \t]*[^\n{};]*;[ \t]*\n){0,4})",
        r"[ \t]*([A-Za-z_]\w*) = \2 \* ([^;]*);"
    ));
    let casts = re(r"\(\s*(?:[su](?:8|16|32)|char|f32)\s*\**\s*\)");
    let calls = re(r"\b[A-Za-z_]\w*\s*\(");
    for hit in finditer(&pattern, &part.clean, part.opening, part.end) {
        let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
        let t = grp(&part.clean, &hit, 2).unwrap();
        let load0 = grp(&part.clean, &hit, 3).unwrap();
        let n = grp(&part.clean, &hit, 4).unwrap();
        let mid = grp(&part.clean, &hit, 5).unwrap();
        let a = grp(&part.clean, &hit, 6).unwrap();
        let x = grp(&part.clean, &hit, 7).unwrap();
        let tail = &part.clean[he..(he + 160).min(part.clean.len())];
        let follow = rx(&[&cs(r"\s*"), &escape(a), &cs(r" = \("), &escape(a), &cs(r" >> "), n, &cs(r"\) \*")], 0);
        if follow.match_at(tail, 0).is_none() {
            continue;
        }
        if !mid.is_empty() {
            let same = rx(&[&cs(r"(?<![\w.>])(?:"), &escape(t), &cs("|"), &escape(a), &cs(r")\b")], 0);
            if same.search(mid, 0).is_some() {
                continue;
            }
            let stripped = super::wave3_m_util::sub(&casts, &[], mid, 0);
            if calls.search(&stripped, 0).is_some() {
                continue;
            }
        }
        let indent = grp(&part.clean, &hit, 1).unwrap();
        let mut load: Text = load0.to_vec();
        if load.len() >= 2 && load[0] == '(' && load[load.len() - 1] == ')' && load[1] == '*' {
            load = load[1..load.len() - 1].to_vec();
        }
        if load.first() != Some(&'*') {
            continue;
        }
        let first = cat(&[a, &cs(" = "), &load, &cs(";\n")]);
        let product = cat(&[indent, a, &cs(" = ("), a, &cs(" >> "), n, &cs(") * "), x, &cs(";")]);
        let (ms, me) = (hit[10].unwrap(), hit[11].unwrap());
        let mid_source = &source[ms..me];
        let at = hs + indent.len();
        out.push((FAMILY.to_string(), apply(source, &[(at, he, cat(&[&first, mid_source, &product]))])));
        if !mid.is_empty() {
            let trimmed = rstrip_nl(mid_source);
            out.push((FAMILY.to_string(), apply(source, &[(at, he, cat(&[&first, &product, &['\n'], trimmed]))])));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "accumulator_chain_repairs.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}

fn rstrip_nl(t: &[char]) -> &[char] {
    let mut b = t.len();
    while b > 0 && t[b - 1] == '\n' {
        b -= 1;
    }
    &t[..b]
}
