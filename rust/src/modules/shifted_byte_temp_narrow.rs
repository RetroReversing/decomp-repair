//! shifted_byte_temp_narrow.py: a word local holding a shifted byte, declared as the halfword it becomes.
use super::{cs, escape, rx};
use crate::modules::csource;
use crate::pyre::MULTILINE;

type Text = Vec<char>;

const MAX_CHILDREN: usize = 8;

fn join(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

fn narrow(source: &[char], span: (usize, usize), text: &[char], decls: &[&Vec<Option<usize>>]) -> Text {
    let mut order: Vec<&&Vec<Option<usize>>> = decls.iter().collect();
    order.sort_by(|a, b| b[0].cmp(&a[0]));
    let mut text = text.to_vec();
    for d in order {
        text = join(&[&text[..d[4].unwrap()], &cs("u16"), &text[d[5].unwrap()..]]);
    }
    join(&[&source[..span.0], &text, &source[span.1..]])
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let family = cs("shifted_byte_temp_narrow");
    let Some(span) = csource::find(source, name) else { return vec![] };
    let text = &source[span.0..span.1];
    let decl_re = rx(&[&cs(r"^([ \t]*)(u32|s32|int|unsigned int|unsigned)[ \t]+([A-Za-z_]\w*)[ \t]*;")], MULTILINE);
    let mut found: Vec<Vec<Option<usize>>> = vec![];
    for decl in decl_re.find_all(text) {
        let v = escape(&text[decl[6].unwrap()..decl[7].unwrap()]);
        let build = |pre: &str, post: &str| join(&[&cs(pre), &v, &cs(post)]);
        let shift = rx(
            &[&build(r"(?<![\w.>])", r"\s*<<=\s*[1-8]\b|(?<![\w.>])"), &v, &cs(r"\s*=\s*"), &v, &cs(r"\s*<<\s*[1-8]\b")],
            0,
        )
        .search(text, 0);
        let reads = rx(&[&build(r"(?<![\w.>])", r"\s*=(?!=)\s*[\w.>\-]+\s*\[[^\]]*\]\s*[,;)]")], 0).find_all(text);
        let writes = rx(
            &[&build(r"(?<![\w.>])", r"\s*(?:=(?!=)|[-+*/|&^%]=|<<=|>>=|\+\+|--)|(?:\+\+|--)\s*"), &v, &cs(r"\b|&\s*"), &v, &cs(r"\b")],
            0,
        )
        .find_all(text);
        if shift.is_none() || reads.len() != 1 || writes.len() != 2 {
            continue;
        }
        let uses = rx(&[&build(r"(?<![\w.>])", r"\b")], 0)
            .find_all(text)
            .iter()
            .filter(|m| !(decl[0].unwrap() <= m[0].unwrap() && m[0].unwrap() < decl[1].unwrap()))
            .count();
        if uses != 3 {
            continue;
        }
        found.push(decl);
    }
    let mut out = vec![];
    for d in found.iter().take(MAX_CHILDREN - 1) {
        out.push((family.clone(), narrow(source, span, text, &[d])));
    }
    if found.len() > 1 {
        let all: Vec<&Vec<Option<usize>>> = found.iter().collect();
        out.push((family, narrow(source, span, text, &all)));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "shifted_byte_temp_narrow.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
