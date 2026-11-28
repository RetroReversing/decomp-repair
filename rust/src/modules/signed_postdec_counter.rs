//! signed_postdec_counter.py: a counted loop's unsigned counter, retyped as the signed word the game counted with.
use super::csource::blank;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, span};
use super::{cs, escape};

type Text = Vec<char>;

const FAMILY: &str = "signed_postdec_counter";

fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// `variants(source, name, header='')`: `[(family, source)]`, one per retypable counter declaration.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let mut context = blank(header);
    context.push('\n');
    context.extend_from_slice(&part.clean);
    if re(r"\b(?:volatile|asm|__asm__)\b").search(part.body(), 0).is_some() {
        return vec![];
    }
    let pattern = re(&format!(r"(?:(?<=[;{{}})])|^)\s*(?P<type>unsigned\s+int|unsigned|u32)\s+(?P<name>{IDENT})\s*;"));
    let (ti, ni) = (pattern.names["type"], pattern.names["name"]);
    let mut out = vec![];
    for hit in finditer(&pattern, &part.clean, part.opening + 1, part.end) {
        let counter = st(&escape(group(&part.clean, &hit, ni)));
        let body = part.body();
        let c = &counter;
        if re(&format!(r"\b{c}\s*--\s*(?:!=|==)\s*0\b|\(\s*{c}\s*--\s*\)")).search(body, 0).is_none() {
            continue;
        }
        if re(&format!(r"\b(?:unsigned\s+int|unsigned|u32|s32|int|u16|s16|u8|s8)\s+{c}\b")).find_all(body).len() != 1 {
            continue; // shadowed or redeclared: a second binding of the name
        }
        let left = format!(r"\b{c}\s*(?:<=|>=|<(?![<=])|>(?![>=])|/|%|>>(?!=))");
        let right = format!(r"(?:(?<![<>])(?:<=|>=)|(?<![<>])<(?![<=])|(?<![<>])>(?![>=])|/|%)\s*{c}\b");
        if re(&format!("{left}|{right}")).search(body, 0).is_some() {
            continue; // an ordering, a division or a logical shift of it: the sign is read there
        }
        if re(&format!(r"&\s*{c}\b(?!\s*[&|])")).search(body, 0).is_some() && re(&format!(r"(?<![&\w])&\s*{c}\b")).search(body, 0).is_some() {
            continue; // its address is taken
        }
        let ty = group(&part.clean, &hit, ti);
        let kind = st(ty).split(|ch: char| crate::scan::py_isspace(ch)).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ");
        if kind == "u32" {
            let td = re(r"\btypedef\s+([^;{}]+)\s+u32\s*;");
            let typedefs: Vec<Text> = td.find_all(&context).iter().map(|m| group(&context, m, 1).to_vec()).collect();
            if !typedefs.is_empty() && !(typedefs.len() == 1 && typedefs[0] == cs("unsigned int")) {
                continue;
            }
        }
        let signed = match kind.as_str() {
            "u32" => "s32",
            _ => "int",
        };
        let (s0, s1) = span(&hit, ti);
        out.push((cs(FAMILY), edit(source, &[(s0, s1, cs(signed))])));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "signed_postdec_counter.variants" => {
            let header = a.get(2).map_or(vec![], |h| text(h));
            Some(list(&variants(&text(a[0]), &text(a[1]), &header), |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
