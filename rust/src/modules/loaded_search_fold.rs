//! loaded_search_fold.py: a table search that carries each entry's loaded id in a local, written as the direct reads
//! (`*entry == key` and `key == *entry`) the loop came from.
use super::csource::{splitlines, strip};
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close, finditer, group, re, rstrip, slice, span};
use super::{cs, escape};

const FAMILY: &str = "loaded_search_fold";
type Text = Vec<char>;

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn s(t: &[char]) -> String {
    t.iter().collect()
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let text = &part.clean;
    let shape = re(&format!(
        r"(?P<lead>[ \t]*)(?P<id>{IDENT})[ \t]*=[ \t]*\*[ \t]*(?P<ptr>{IDENT})[ \t]*;[ \t]*\n(?P<pre>(?:[ \t]*{IDENT}[ \t]*=[^;{{}}\n]*;[ \t]*\n)*)(?P<lead2>[ \t]*)do[ \t]*\n?[ \t]*\{{[ \t]*\n[ \t]*(?P=ptr)[ \t]*\+=[ \t]*(?P<step>[^;\n]+);[ \t]*\n[ \t]*if[ \t]*\((?P<key>{IDENT})[ \t]*==[ \t]*(?P=id)\)[ \t]*\n?[ \t]*\{{"
    ));
    let n = |k: &str| shape.names[k];
    let mut out = vec![];
    for hit in finditer(&shape, text, part.opening, part.end) {
        let body_open = hit[1].unwrap() - 1;
        let Some(body_close) = close(text, body_open, '{', '}').filter(|&c| c != 0) else { continue };
        let body = slice(text, body_open, body_close);
        let (ident, pointer) = (group(text, &hit, n("id")), group(text, &hit, n("ptr")));
        if re(&format!(r"\b(?:{}|{})\b", esc(ident), esc(pointer))).search(body, 0).is_some() {
            continue;
        }
        let (e_id, e_ptr) = (esc(ident), esc(pointer));
        let tail = re(&format!(
            r"\s*{e_id}[ \t]*=[ \t]*\*[ \t]*{e_ptr}[ \t]*;[ \t]*\n(?P<steps>(?:[ \t]*{IDENT}[ \t]*(?:\+=|-=)[^;{{}}\n]*;[ \t]*\n)*)[ \t]*\}}[ \t]*\n?[ \t]*while[ \t]*\([ \t]*{e_id}[ \t]*(?P<op>!=|==|<|>|<=|>=)[ \t]*(?P<limit>{IDENT}|-?\d+)[ \t]*\)[ \t]*;"
        ));
        let Some(end) = tail.match_at(text, body_close) else { continue };
        let key = s(group(text, &hit, n("key")));
        let step = s(strip(group(text, &hit, n("step"))));
        let op = s(group(text, &end, tail.names["op"]));
        let limit = s(group(text, &end, tail.names["limit"]));
        let indent = s(group(text, &hit, n("lead2")));
        let steps_text = group(text, &end, tail.names["steps"]);
        let steps: String = splitlines(steps_text)
            .iter()
            .filter(|l| !strip(l).is_empty())
            .map(|l| format!("{indent}  {}\n", s(strip(l))))
            .collect();
        let pre = s(group(text, &hit, n("pre")));
        let ptr = s(pointer);
        let body_src = s(slice(source, body_open, body_close)).replace('\n', "\n  ");
        let body_src: String = rstrip(&cs(&body_src)).iter().collect();
        for first in [format!("*{ptr} == {key}"), format!("{key} == *{ptr}")] {
            let replacement = format!(
                "{pre}{indent}do\n{indent}{{\n{indent}  if ({first})\n{indent}  {body_src}\n{indent}  {ptr} += {step};\n{steps}{indent}}}\n{indent}while (*{ptr} {op} {limit});"
            );
            out.push((cs(FAMILY), edit(source, &[(span(&hit, 0).0, end[1].unwrap(), cs(&replacement))])));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "loaded_search_fold.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
