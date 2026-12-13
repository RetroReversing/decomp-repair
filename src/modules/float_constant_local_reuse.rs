//! float_constant_local_reuse.py: reuse a dead float local as a constant carrier before its next assignment.
//! Domain: `flags` is a list of strings (the module tests `'-O1' in flags`).
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{group, re, re_m, slice, slice_from, span};
use super::{cs, escape};

type Text = Vec<char>;

const FAMILY: &str = "float_constant_local_reuse";

fn word(t: &str) -> crate::pyre::Regex {
    re(&format!(r"\b{t}\b"))
}

/// `variants(source, name, flags=(), header='')`: `[(family, source)]`.
pub fn variants(source: &[char], name: &[char], flags: &[Text], header: &[char]) -> Vec<(Text, Text)> {
    let mut context = source.to_vec();
    context.push('\n');
    context.extend_from_slice(header);
    if re_m(r"^\s*#\s*(?:define|undef)\s+(?:f32|float)\b|\btypedef\b[^;]*\bvolatile\b[^;]*\bf32\s*;").search(&context, 0).is_some() {
        return vec![];
    }
    let Some(part) = view(source, name) else { return vec![] };
    if !flags.iter().any(|f| *f == cs("-O1")) {
        return vec![];
    }
    let body = slice(&part.clean, part.opening, part.end);
    if re(r"\b(?:volatile|goto|asm|__asm__)\b").search(body, 0).is_some() {
        return vec![];
    }
    let decl_re = re_m(&format!(r"^\s*(?:f32|float)\s+({IDENT}(?:\s*,\s*{IDENT})*)\s*;"));
    let ident = re(IDENT);
    let mut names: Vec<Text> = vec![];
    for d in decl_re.find_all(body) {
        let decl = group(body, &d, 1);
        for n in ident.find_all(decl) {
            names.push(group(decl, &n, 0).to_vec());
        }
    }
    let pattern = re_m(&format!(r"^(?P<indent>[ \t]*)(?P<dest>{IDENT})\s*(?P<op>[+-]=)\s*(?P<literal>(?:\d+\.\d*|\.\d+)[fF])\s*;"));
    let (ii, di, oi, li) = (pattern.names["indent"], pattern.names["dest"], pattern.names["op"], pattern.names["literal"]);
    let st = |t: &[char]| t.iter().collect::<String>();
    let mut result = vec![];
    for m in pattern.find_all(body) {
        let (ms, me) = span(&m, 0);
        for carrier in &names {
            let cname = st(carrier);
            let esc = st(&escape(carrier));
            let w = word(&esc);
            if *carrier == group(body, &m, di)
                || re(&format!(r"(?&)\s*{esc}\b")).search(body, 0).is_some()
                || w.find_all(slice(body, 0, ms)).len() != 1
            {
                continue;
            }
            // The old value is dead: the next reference must overwrite it.
            let after = slice_from(body, me);
            let Some(later) = w.search(after, 0) else { continue };
            let tail = slice_from(after, later[0].unwrap());
            let Some(assignment) = re(&format!(r"{esc}\s*=(?!=)([^;]*);")).match_at(tail, 0) else { continue };
            if w.search(group(tail, &assignment, 1), 0).is_some() {
                continue;
            }
            let statement = format!(
                "{}{cname} = {}; {} {} {cname};",
                st(group(body, &m, ii)),
                st(group(body, &m, li)),
                st(group(body, &m, di)),
                st(group(body, &m, oi))
            );
            result.push((cs(FAMILY), edit(source, &[(part.opening + ms, part.opening + me, cs(&statement))])));
        }
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "float_constant_local_reuse.variants" => {
            let flags: Vec<Text> = items(a[2]).iter().map(|f| text(f)).collect();
            Some(list(&variants(&text(a[0]), &text(a[1]), &flags, &text(a[3])), |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
