//! narrow_count_copy_repairs.py: a narrow unsigned global compared as a signed count, copied into an `s32` local first. Complete.
use super::integer_repair_support::view;
use super::line_scan::{apply, lines, with_local};
use super::pattern_repairs::{re, slice};
use super::wave3_m_util::grp;
use super::{cs, escape};
use std::collections::BTreeSet;

type Text = Vec<char>;

const FAMILY: &str = "narrow_count_copy";

fn replace_all(t: &[char], old: &[char], new: &[char]) -> Text {
    let mut out = vec![];
    let mut i = 0;
    while i < t.len() {
        if !old.is_empty() && t[i..].starts_with(old) {
            out.extend_from_slice(new);
            i += old.len();
        } else {
            out.push(t[i]);
            i += 1;
        }
    }
    out
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let mut all = source.to_vec();
    all.push('\n');
    all.extend_from_slice(header);
    let narrow_re = re(r"\bextern\s+(?:u8|u16|unsigned\s+char|unsigned\s+short)\s+([A-Za-z_]\w*)\s*;");
    let narrow: BTreeSet<Text> = narrow_re.find_all(&all).iter().map(|m| slice(&all, m[2].unwrap(), m[3].unwrap()).to_vec()).collect();
    if narrow.is_empty() {
        return vec![];
    }
    let body = lines(&part, source);
    let test = re(r"if \(\(\(s32\) ([A-Za-z_]\w*)\) (?:> 0|>= 1)\)\Z");
    let mut out = vec![];
    for line in &body {
        let Some(hit) = test.match_at(line.stripped(), 0) else { continue };
        let n = grp(line.stripped(), &hit, 1).unwrap().to_vec();
        if !narrow.contains(&n) {
            continue;
        }
        let mut local = n.clone();
        local.extend(cs("_count"));
        let esc: String = escape(&local).iter().collect();
        if re(&format!(r"\b{esc}\b")).search(&part.clean, 0).is_some() {
            continue;
        }
        let mut decl = cs("s32 ");
        decl.extend_from_slice(&local);
        decl.push(';');
        let Some(declaration) = with_local(source, &part, &decl) else { continue };
        let mut copy = line.indent().to_vec();
        copy.extend_from_slice(&local);
        copy.extend(cs(" = "));
        copy.extend_from_slice(&n);
        copy.extend(cs(";\n"));
        let mut old = cs("((s32) ");
        old.extend_from_slice(&n);
        old.push(')');
        let new_test = replace_all(&line.source, &old, &local);
        out.push((FAMILY.to_string(), apply(source, &[declaration, (line.start, line.start, copy), (line.start, line.start + line.source.len(), new_test)])));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "narrow_count_copy_repairs.variants" => {
            let r = variants(&text(a[0]), &text(a[1]), &text(a[2]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
