//! list_walk_ladder_unwrap.py: an m2c break/fence ladder around a linked-list find, written as the plain do/while walk.
use super::csource::{strip, sub};
use super::integer_repair_support::{view, IDENT};
use super::pattern_repairs::{group, re, re_m, slice, slice_from, span};
use super::cs;
use crate::pyre::DOTALL;

type Text = Vec<char>;

fn join(parts: &[&[char]]) -> Text {
    parts.concat()
}

/// `variants(source, name)`: `[(family, new_source)]`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let Some(last) = part.clean[..part.end.min(part.clean.len())].iter().rposition(|&c| c == '}') else { return vec![] };
    if last < part.opening + 1 {
        return vec![];
    }
    let body = slice(&part.clean, part.opening + 1, last);
    let local = re_m(&format!(r"^[ \t]*(?!return\b)(?:[A-Za-z_][\w ]*?)[ \t]+\**[ \t]*{IDENT}[ \t]*;[ \t]*\n"));
    let code = sub(&local, body, &[]);
    // `LADDER.fullmatch(code)`: the pattern with `\Z` after it
    let ladder = super::rx(
        &[&cs(&format!(
            r"(?:\s*(?P<v>{IDENT})\s*=\s*(?P<head>[^;]+);\s*if\s*\(\s*(?P=v)\s*!=\s*(?P<nil>NULL|0)\s*\)\s*{{\s*(?P<r>{IDENT})\s*=\s*(?P=nil)\s*;\s*do\s*{{(?P<fence>.*?)if\s*\(\s*!\s*\((?P<test>[^;{{}}]+?)\)\s*\)\s*(?:{{\s*)?break\s*;\s*(?:}}\s*)?(?P=v)\s*=\s*(?P<next>[^;]+);\s*(?P=r)\s*=\s*(?P=nil)\s*;\s*}}\s*while\s*\(\s*(?P=v)\s*!=\s*(?P=nil)\s*\)\s*;\s*}}\s*return\s+(?P=r)\s*;\s*$)\Z"
        ))],
        DOTALL,
    );
    let Some(hit) = ladder.match_at(&code, 0) else { return vec![] };
    let g = |n: &str| group(&code, &hit, ladder.names[n]);
    let fence = g("fence");
    if re(r"__fence|__repair").search(fence, 0).is_none() || re(r"\bif\b").search(fence, 0).is_some() {
        return vec![];
    }
    let test_re = super::rx(&[&cs(r"(?:\s*(?P<a>[^!=<>&|?]+?(?:\([^;]*\))?)\s*!=\s*(?P<b>[^&|?]+?)\s*)\Z")], 0);
    let test_text = g("test");
    let Some(test) = test_re.match_at(test_text, 0) else { return vec![] };
    if re(r"&&|\|\|").search(test_text, 0).is_some() {
        return vec![];
    }
    let (v, nil) = (g("v"), g("nil"));
    let vs: String = v.iter().collect();
    let Some(decl) = re_m(&format!(r"^[ \t]*([A-Za-z_][\w ]*?[ \t]*\*+)[ \t]*{vs}[ \t]*;")).search(body, 0) else { return vec![] };
    let kind = strip(group(body, &decl, 1));
    let ta = strip(group(test_text, &test, test_re.names["a"]));
    let tb = strip(group(test_text, &test, test_re.names["b"]));
    let head = strip(g("head"));
    let next = strip(g("next"));
    let _ = span;
    let new = join(&[
        &cs("\n    "), kind, &cs(" "), v, &cs(";\n\n    "), v, &cs(" = "), head, &cs(";\n    if ("), v, &cs(" != "), nil,
        &cs(") {\n        do {\n            if ("), ta, &cs(" == "), tb, &cs(") {\n                return "), v,
        &cs(";\n            }\n            "), v, &cs(" = "), next, &cs(";\n        } while ("), v, &cs(" != "), nil,
        &cs(");\n    }\n    return "), nil, &cs(";\n"),
    ]);
    let text = join(&[slice(source, 0, part.opening + 1), &new, slice_from(source, last)]);
    if text != source { vec![(cs("list_walk_ladder_unwrap"), text)] } else { vec![] }
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "list_walk_ladder_unwrap.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
