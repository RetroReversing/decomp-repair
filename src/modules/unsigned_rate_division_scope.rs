//! unsigned_rate_division_scope.py: stage an unsigned rate quotient before the target resets a global.
use super::{cs, rx};
use crate::modules::csource;
use crate::pyre::IGNORECASE;
use std::collections::HashSet;

type Text = Vec<char>;

const ID: &str = r"[A-Za-z_]\w*";

fn grp<'a>(t: &'a [char], c: &[Option<usize>], n: usize) -> &'a [char] {
    &t[c[2 * n].unwrap()..c[2 * n + 1].unwrap()]
}

fn join(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

/// `re.sub(pattern, '', text)`.
fn remove(re: &crate::pyre::Regex, text: &[char]) -> Text {
    let (mut out, mut at) = (vec![], 0);
    for m in re.find_all(text) {
        out.extend_from_slice(&text[at..m[0].unwrap()]);
        at = m[1].unwrap();
    }
    out.extend_from_slice(&text[at..]);
    out
}

fn squeeze(t: &[char]) -> Text {
    t.iter().copied().filter(|&c| !crate::scan::py_isspace(c)).collect()
}

/// `variants(source, name, arch, asm, header='')`.
pub fn variants(source: &[char], name: &[char], arch: &[char], asm: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let family = cs("unsigned_rate_division_scope");
    let Some(span) = csource::find(source, name) else { return vec![] };
    if arch != cs("mips").as_slice() {
        return vec![];
    }
    let clean = csource::blank(source);
    let assembly = remove(&rx(&[&cs(r"/\*[^\n]*?\*/")], 0), asm);
    if rx(&[&cs(r"\b0x10624dd3\b")], IGNORECASE).search(&assembly, 0).is_none()
        || rx(&[&cs(r"\b0xaaaaaaab\b")], IGNORECASE).search(&assembly, 0).is_none()
    {
        return vec![];
    }
    let idre = rx(&[&cs(ID)], 0);
    let both = join(&[&clean, &cs("\n"), header]);
    let used: HashSet<Text> = idre.find_all(&both).iter().map(|m| both[m[0].unwrap()..m[1].unwrap()].to_vec()).collect();
    let reset = rx(
        &[&cs(&format!(
            r"(?:\bif\s*\(\s*({ID})\s*!=\s*0\s*\)\s*{{\s*)(({ID})\s*=\s*0\s*;)\s*({ID})\s*=\s*([^;{{}}]+);"
        ))],
        0,
    );
    let limited = &clean[..span.1];
    let mut pos = span.0;
    while let Some(hit) = reset.search(limited, pos) {
        pos = hit[1].unwrap();
        let (count, global, out, expr) = (grp(limited, &hit, 1), grp(limited, &hit, 3), grp(limited, &hit, 4), grp(limited, &hit, 5));
        let shape = squeeze(expr);
        let c: String = count.iter().collect();
        let pat = format!(
            r"\(\(\(\(\(\(\*({ID})\)\*{c}\)/1000\)>>6\)/3\)\*(?:0x[cC]0|192)\)\+(?:0x[cC]0|192)\Z"
        );
        let Some(e) = rx(&[&cs(&pat)], 0).match_at(&shape, 0) else { continue };
        if global == out {
            continue;
        }
        let pointer = grp(&shape, &e, 1).to_vec();
        let store = join(&[&cs(r"\bmultu\b[^\n]*\n(?:[^\n]*\n){0,4}?\s*sw\s+\$zero,\s*%lo\("), global, &cs(r"\)[^\n]*\n\s*mfhi\s+(\$\w+)\s*\n\s*srl\s+\$\w+,\s*\1,\s*(?:7|0x7)\b")]);
        // the symbol is an identifier: re.escape leaves it alone
        if rx(&[store.as_slice()], 0).search(&assembly, 0).is_none() {
            continue;
        }
        let mut quotient = cs("__repair_rate_quotient");
        while used.contains(&quotient) {
            quotient.push('_');
        }
        let (a, b) = (hit[2 * 2].unwrap(), hit[1].unwrap());
        let (cc, dd) = (hit[4].unwrap(), hit[5].unwrap());
        let line = source[..a].iter().rposition(|&ch| ch == '\n').map_or(0, |p| p + 1);
        let indent: Text = source[line..].iter().copied().take_while(|&ch| ch != '\n' && crate::scan::py_isspace(ch)).collect();
        let replacement = join(&[
            &cs("u32 "), &quotient, &cs(";\n"), &indent, &quotient, &cs(" = ((*"), &pointer, &cs(") * "), count, &cs(") / 1000U;\n"),
            &indent, &source[cc..dd], &cs("\n"), &indent, out, &cs(" = ("), &quotient, &cs(" / 192U) * 0xC0U + 0xC0U;"),
        ]);
        return vec![(family, join(&[&source[..a], &replacement, &source[b..]]))];
    }
    vec![]
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "unsigned_rate_division_scope.variants" => {
            let header = if a.len() > 4 { text(a[4]) } else { vec![] };
            Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2]), &text(a[3]), &header), |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
