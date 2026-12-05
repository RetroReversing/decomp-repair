//! sdk_shape_repairs.py: bounded SDK-style word setters using the candidate's declared record and payload types.
//! `variants` restores inline setters' typed pointer locals for plain word-array stores through one record parameter.
use super::csource::{blank, find};
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, span};

type Text = Vec<char>;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let body = part.body().to_vec();
    if re(r"\b(?:volatile|asm|__asm__)\b").search(&body, 0).is_some() {
        return vec![];
    }
    let Some((start, _)) = find(source, name) else { return vec![] };
    let signature = &part.clean[start.min(part.opening)..part.opening];
    let Some(pointer) = re(&format!(r"\b({IDENT})\s*\*\s*({IDENT})\s*(?=[,)])")).search(signature, 0) else { return vec![] };
    let record = st(group(signature, &pointer, 1));
    let parameter = st(group(signature, &pointer, 2));
    let mut ctx_in: Text = header.to_vec();
    ctx_in.push('\n');
    ctx_in.extend_from_slice(&source[..start]);
    let context = blank(&ctx_in);
    let Some(declaration) = re(&format!(r"\btypedef\s+struct\s*(?:{IDENT}\s*)?\{{([^{{}}]*)\}}\s*{record}\s*;")).search(&context, 0) else { return vec![] };
    let decl_body = group(&context, &declaration, 1);
    if re(r"\bvolatile\b").search(decl_body, 0).is_some() {
        return vec![];
    }
    let pattern = re(&format!(
        r"\(\s*\(\s*(u32|unsigned\s+int)\s*\*\s*\)\s*{parameter}\s*->\s*({IDENT})\s*\)\s*\[\s*([01])\s*\]\s*=\s*({IDENT}|[0-9]+)\s*;"
    ));
    let mut hits = finditer(&pattern, &body, 0, body.len());
    hits.truncate(2);
    if hits.is_empty() || group(&body, &hits[0], 2) != group(&body, hits.last().unwrap(), 2) {
        return vec![];
    }
    let field = st(group(&body, &hits[0], 2));
    if re(&format!(r"\b(?:void|u32|unsigned\s+int)\s*\*\s*{field}\s*;")).search(decl_body, 0).is_none() {
        return vec![];
    }
    let mut hs: Text = header.to_vec();
    hs.push('\n');
    hs.extend_from_slice(source);
    if re_m(&format!(r"^\s*#\s*define\s+(?:{record}|{parameter}|{field})\b")).search(&hs, 0).is_some() {
        return vec![];
    }
    let mut helpers = String::new();
    let mut changes: Vec<(usize, usize, Text)> = vec![];
    let mut ctx2: Text = context.clone();
    ctx2.push('\n');
    ctx2.extend_from_slice(&part.clean);
    for (i, hit) in hits.iter().enumerate() {
        let helper = format!("decomp_word_setter_{i}");
        if re(&format!(r"\b{helper}\b")).search(&ctx2, 0).is_some() {
            return vec![];
        }
        let typ = st(group(&body, hit, 1));
        let index = st(group(&body, hit, 3));
        let value = st(group(&body, hit, 4));
        helpers.push_str(&format!(
            "static __inline void {helper}({record} *object, {typ} value)\n{{\n {typ} *words;\n words=({typ}*)object->{field};\n words[{index}]=value;\n}}\n"
        ));
        let (s, e) = span(hit, 0);
        changes.push((part.opening + 1 + s, part.opening + 1 + e, format!("{helper}({parameter}, {value});").chars().collect()));
    }
    let line = source[..start].iter().filter(|&&c| c == '\n').count() + 1;
    changes.push((start, start, format!("{helpers}#line {line} \"func.c\"\n").chars().collect()));
    vec![("sdk_inline_word_setters".to_string(), edit(source, &changes))]
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "sdk_shape_repairs.variants" => {
            let header = if a.len() > 2 { text(a[2]) } else { vec![] };
            Some(list(&variants(&text(a[0]), &text(a[1]), &header), |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])))
        }
        _ => None,
    }
}
