//! rmw_read_fence.py: a global's increment after a may-alias store, its read moved before the store behind a loop note.
//! Complete.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, slice};
use super::{cs, escape};

type Text = Vec<char>;

const FAMILY: &str = "rmw_read_fence";
const NUMBER: &str = r"(?:0[xX][0-9a-fA-F]+|\d+)[uUlL]*";

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

/// `_global_type`: the type of `extern TYPE glob;` (`None`: not a plain scalar, or unknown). The first text with an
/// `extern` declaration decides.
fn global_type(texts: [&[char]; 2], glob: &[char]) -> Option<Text> {
    let pat = re_m(&format!(r"^\s*extern\s+([\w ]+?)\s+{}\s*;", esc(glob)));
    for text in texts {
        if let Some(hit) = pat.search(text, 0) {
            let kind = group(text, &hit, 1);
            let kind = super::csource::strip(kind);
            let volatile = kind.split(|&c| crate::scan::py_isspace(c)).any(|w| w == &cs("volatile")[..]);
            return if volatile { None } else { Some(kind.to_vec()) };
        }
    }
    None
}

/// `variants(source, name, header='')`: `[(FAMILY, source)]`.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if re_m(r"\b(?:goto|switch|for|while|do|asm|__asm__|setjmp|longjmp)\b|^\s*#").search(part.body(), 0).is_some() {
        return vec![];
    }
    let clean = &part.clean;
    let pair = re(&format!(
        r"(?P<lead>[ \t]*)(?P<store>\*[^;{{}}]*?[^=!<>+\-*/%&|^]=(?!=)[^;{{}}]*;)[ \t]*\n[ \t]*(?P<glob>{IDENT})\s*(?:\+\+|\+=\s*(?P<k>{NUMBER})|=\s*(?P=glob)\s*\+\s*(?P<k2>{NUMBER}))\s*;[ \t]*\n"
    ));
    let mut out = vec![];
    for hit in finditer(&pair, clean, part.opening, part.end) {
        let glob = group(clean, &hit, 3).to_vec();
        let store = group(clean, &hit, 2);
        let g = esc(&glob);
        if re(&format!(r"\b{g}\b")).search(store, 0).is_some() || re(&format!(r"\b{g}\s*\(")).search(clean, 0).is_some() {
            continue;
        }
        let Some(kind) = global_type([source, header], &glob) else { continue };
        let mut c = cs("rmw_c");
        while re(&format!(r"\b{}\b", esc(&c))).search(clean, 0).is_some() {
            c.push('_');
        }
        let lead = group(clean, &hit, 1);
        let step: Text = if hit[8].is_some() {
            group(clean, &hit, 4).to_vec()
        } else if hit[10].is_some() {
            group(clean, &hit, 5).to_vec()
        } else {
            cs("1")
        };
        let l: String = lead.iter().collect();
        let (gs, cs_, st): (String, String, String) = (glob.iter().collect(), c.iter().collect(), step.iter().collect());
        let mut text = cs(&format!("{l}do {{\n{l}  {cs_} = {gs};\n{l}}} while (0);\n{l}"));
        text.extend_from_slice(slice(source, hit[4].unwrap(), hit[5].unwrap()));
        text.extend(cs(&format!("\n{l}{gs} = {cs_} + {st};\n")));
        let opening = part.opening + 1;
        let mut decl = cs("\n  ");
        decl.extend_from_slice(&kind);
        decl.push(' ');
        decl.extend(c.iter());
        decl.push(';');
        out.push((FAMILY.to_string(), edit(source, &[(hit[0].unwrap(), hit[1].unwrap(), text), (opening, opening, decl)])));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "rmw_read_fence.variants" => {
            let header = if a.len() > 2 { text(a[2]) } else { vec![] };
            let r = variants(&text(a[0]), &text(a[1]), &header);
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
