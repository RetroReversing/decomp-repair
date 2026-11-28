//! shared_return_hoist.py: a shared `return K;` moved from the end of the function to the first place that jumps to it.
//! Complete for every argument.
use super::arm_block_support::{brace_pairs, statements};
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close, finditer, re, rstrip, slice, Edit};
use super::wave3_m_util::{fullmatch, grp, span};
use super::cs;

type Text = Vec<char>;

const FAMILY: &str = "shared_return_hoist";
const LIMIT: usize = 8;

fn strip(t: &[char]) -> &[char] { super::csource::strip(t) }

/// `_negated(text)`.
fn negated(t: &[char]) -> Text {
    let t = strip(t);
    if let Some(m) = fullmatch(&[&cs(r"([\w.\->\[\]]+)\s*(==|!=)\s*([\w.\->\[\]]+)")], 0, t) {
        let mut out = grp(t, &m, 1).unwrap().to_vec();
        out.push(' ');
        out.extend(cs(if grp(t, &m, 2).unwrap() == ['!', '='] { "==" } else { "!=" }));
        out.push(' ');
        out.extend_from_slice(grp(t, &m, 3).unwrap());
        return out;
    }
    let mut out = cs("!(");
    out.extend_from_slice(t);
    out.push(')');
    out
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let clean = &part.clean;
    let labelled = re(&format!(r"({IDENT})\s*:\s*return\s+(-?[0-9.][\w.]*)\s*;\s*\}}\s*$"));
    let Some(end) = labelled.search(slice(clean, 0, part.end), 0) else { return Some(vec![]) };
    if end[0].unwrap() < part.opening { return Some(vec![]); }
    let label = grp(clean, &end, 1).unwrap().to_vec();
    let pairs = match brace_pairs(clean, part.opening as isize, part.end as isize)? {
        Some(p) if !p.is_empty() => p,
        _ => return Some(vec![]),
    };
    let ls: String = label.iter().collect();
    let (vs, ve) = span(&end, 2);
    let value = slice(source, vs, ve);
    let mut out: Vec<(Text, Text)> = vec![];
    let if_ = re(r"\bif\s*\(");
    for hit in finditer(&if_, clean, part.opening, end[0].unwrap()) {
        let (hs, he) = span(&hit, 0);
        let Some(paren) = close(clean, he - 1, '(', ')') else { continue };
        let Some(brace) = re(r"\s*\{").match_at(clean, paren) else { continue };
        let opening = brace[1].unwrap() - 1;
        let Some(&(_, closing)) = pairs.iter().find(|p| p.0 == opening) else { continue };
        let Some(after) = re(&format!(r"\s*(goto\s+{ls}\s*;)")).match_at(clean, closing + 1) else { continue };
        let inner = statements(clean, opening as isize + 1, closing as isize)?;
        let Some(&(ia, ib)) = inner.last() else { continue };
        if fullmatch(&[&cs(&format!(r"goto\s+{ls}\s*;"))], 0, strip(slice(clean, ia, ib))).is_none() { continue; }
        let line = source[..hs].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
        let indent: Text = source[line..].iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect();
        // body = source[opening+1:closing].strip('\n').rstrip()
        let raw = slice(source, opening + 1, closing);
        let (mut a, mut b) = (0, raw.len());
        while a < b && raw[a] == '\n' { a += 1; }
        while b > a && raw[b - 1] == '\n' { b -= 1; }
        let body = rstrip(&raw[a..b]);
        let mut prefix = indent.clone();
        prefix.extend(cs("    "));
        let lines: Vec<Text> = body.split(|&c| c == '\n').map(|l| if l.starts_with(&prefix) { l[4.min(l.len())..].to_vec() } else { l.to_vec() }).collect();
        let body_text: Text = lines.join(&'\n');
        let condition = negated(slice(source, he, paren - 1));
        let mut new: Text = cs("if (");
        new.extend_from_slice(&condition);
        new.extend(cs(") {\n"));
        new.extend_from_slice(&label);
        new.extend(cs(":\n"));
        new.extend_from_slice(&indent);
        new.extend(cs("    return "));
        new.extend_from_slice(value);
        new.extend(cs(";\n"));
        new.extend_from_slice(&indent);
        new.extend(cs("}\n"));
        new.extend_from_slice(&body_text);
        let es = end[0].unwrap();
        let semi = clean[ve..].iter().position(|&c| c == ';').unwrap();
        let mut goto: Text = if source[es - 1] == '\n' { cs("    ") } else { vec![] };
        goto.extend(cs("goto "));
        goto.extend_from_slice(&label);
        goto.push(';');
        let edits: Vec<Edit> = vec![(hs, span(&after, 1).1, new), (es, ve + semi + 1, goto)];
        let result = edit(source, &edits);
        if result != source && !out.iter().any(|(_, t)| *t == result) {
            out.push((cs(FAMILY), result));
        }
        if out.len() >= LIMIT { break; }
    }
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "shared_return_hoist.variants" => Some(variants(&text(a[0]), &text(a[1])).map_or("ni".into(), |r| list(&r, |(f, t)| tuple(&[s(f), s(t)])))),
        _ => None,
    }
}
