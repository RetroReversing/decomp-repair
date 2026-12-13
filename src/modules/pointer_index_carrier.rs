//! pointer_index_carrier.py: a record pointer that first holds the widened index it is computed from
//! (`p = (i * 0x24) + TABLE;` -> `p = (T *)(s32)i; p = ((s32)p * 0x24) + TABLE;`). At most 4 proposals.
//! Also the typed element form with any index expression (`p = &TABLE[starts[k][0]];` ->
//! `p = (T *)(s32)starts[k][0]; p = &TABLE[(s32)p];`): an SN GCC 2.7.2 `-O1` poly-flag setter loaded the `s16`
//! index straight into the pointer's register (`lh $a1; sll $v0,$a1,3; ...; addu $a1,$v0,$v1`), 15 -> 0; an `s32`
//! index local of its own left the three register rows. The allocation reading is a hypothesis; the judge decides.
use super::csource::{blank, find, strip};
use super::{cs, rx};
use crate::pyre::{Regex, MULTILINE};

type Text = Vec<char>;

const FAMILY: &str = "pointer_index_carrier";
const ID: &str = r"[A-Za-z_]\w*";
const NUM: &str = r"(?:0[xX][0-9A-Fa-f]+|\d+)";
const LIMIT: usize = 4;

fn join(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

/// `_body(source, name)`: the offsets of the function's braces.
fn body(source: &[char], name: &[char]) -> Option<(usize, usize)> {
    let span = find(source, name)?;
    let clean = blank(source);
    let opening = clean[span.0..span.1.min(clean.len())].iter().position(|&c| c == '{')? + span.0;
    let mut depth = 0i32;
    for i in opening..span.1 {
        depth += (clean[i] == '{') as i32 - (clean[i] == '}') as i32;
        if depth == 0 {
            return Some((opening, i + 1));
        }
    }
    None
}

struct Form {
    re: Regex,
    i: usize,
    k: usize,
    b: usize,
    first: bool,
}

/// `&B[E]` with B an identifier and E a bracket-balanced expression that is not a plain identifier: `(B, E)`.
fn element_form(rhs: &[char]) -> Option<(Text, Text)> {
    let rest = rhs.strip_prefix(&['&'][..])?;
    let rest = strip(rest);
    let n = rest.iter().position(|c| !(c.is_ascii_alphanumeric() || *c == '_'))?;
    if n == 0 || rest[0].is_ascii_digit() {
        return None;
    }
    let base = rest[..n].to_vec();
    let after = strip(&rest[n..]);
    if after.first() != Some(&'[') || after.last() != Some(&']') {
        return None;
    }
    let inner = &after[1..after.len() - 1];
    let mut depth = 0i32;
    for &c in inner {
        depth += (c == '[' || c == '(') as i32 - (c == ']' || c == ')') as i32;
        if depth < 0 {
            return None;
        }
    }
    if depth != 0 {
        return None;
    }
    let index = strip(inner).to_vec();
    if index.is_empty() || index.iter().all(|c| c.is_ascii_alphanumeric() || *c == '_') || index.contains(&'*') {
        return None;
    }
    Some((base, index))
}

/// `variants(source, name)`: `[(family, child)]`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some((opening, end)) = body(source, name) else { return vec![] };
    let body = &source[opening..end];
    let ptr_re = rx(&[&cs(&format!(r"(?m)^[ \t]*(?P<t>(?:const\s+)?{ID}(?:\s+{ID})?)\s*\*\s*(?P<p>{ID})\s*;"))], MULTILINE);
    let mut pointers: Vec<(Text, Text)> = vec![];
    for m in ptr_re.find_all(body) {
        let t = strip(&body[m[2].unwrap()..m[3].unwrap()]).to_vec();
        let p = body[m[4].unwrap()..m[5].unwrap()].to_vec();
        match pointers.iter_mut().find(|(k, _)| *k == p) {
            Some(e) => e.1 = t,
            None => pointers.push((p, t)),
        }
    }
    let forms = [
        Form { re: rx(&[&cs(&format!(r"(?:\(?\s*(?P<i>{ID})\s*\*\s*(?P<k>{NUM})\s*\)?\s*\+\s*(?P<b>{ID}))\Z"))], 0), i: 1, k: 2, b: 3, first: true },
        Form { re: rx(&[&cs(&format!(r"(?:(?P<b>{ID})\s*\+\s*\(?\s*(?P<i>{ID})\s*\*\s*(?P<k>{NUM})\s*\)?)\Z"))], 0), b: 1, i: 2, k: 3, first: false },
        Form { re: rx(&[&cs(&format!(r"(?:(?&)\s*(?P<b>{ID})\s*\[\s*(?P<i>{ID})\s*\*\s*(?P<k>{NUM})\s*\])\Z"))], 0), b: 1, i: 2, k: 3, first: false },
    ];
    let stmt = rx(&[&cs(&format!(r"(?m)^(?P<ind>[ \t]*)(?P<p>{ID})\s*=\s*(?P<rhs>[^;\n]+);[ \t]*$"))], MULTILINE);
    let mut out = vec![];
    for m in stmt.find_all(body) {
        let g = |n: usize| &body[m[2 * n].unwrap()..m[2 * n + 1].unwrap()];
        let p = g(2);
        let Some((_, t)) = pointers.iter().find(|(k, _)| k == p) else { continue };
        let rhs = strip(g(3));
        for form in &forms {
            let Some(f) = form.re.match_at(rhs, 0) else { continue };
            let h = |n: usize| &rhs[f[2 * n].unwrap()..f[2 * n + 1].unwrap()];
            if h(form.i) == p || h(form.b) == p {
                continue;
            }
            let template = |p: &[char]| {
                if form.first {
                    join(&[&cs("(((s32)"), p, &cs(" * "), h(form.k), &cs(") + "), h(form.b), &cs(")")])
                } else {
                    join(&[&cs("("), h(form.b), &cs(" + ((s32)"), p, &cs(" * "), h(form.k), &cs("))")])
                }
            };
            let mut address = template(p);
            if *t != cs("void") {
                address = join(&[&cs("("), t, &cs(" *)"), &address]);
            }
            let ind = g(1);
            let new = join(&[ind, p, &cs(" = ("), t, &cs(" *)(s32)"), h(form.i), &cs(";\n"), ind, p, &cs(" = "), &address, &cs(";")]);
            let start = opening + m[0].unwrap();
            out.push((cs(FAMILY), join(&[&source[..start], &new, &source[opening + m[1].unwrap()..]])));
            break;
        }
        if out.len() < LIMIT {
            if let Some((b, e)) = element_form(rhs) {
                let mentions = |w: &[char]| {
                    let s: String = w.iter().collect();
                    let pn: String = p.iter().collect();
                    s.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).any(|tok| tok == pn)
                };
                let start = opening + m[0].unwrap();
                let tail = opening + m[1].unwrap();
                if b != p && !mentions(&e) && !forms.iter().any(|f| f.re.match_at(rhs, 0).is_some()) {
                    let ind = g(1);
                    let new = join(&[ind, p, &cs(" = ("), t, &cs(" *)(s32)"), &e, &cs(";\n"), ind, p, &cs(" = &"), &b, &cs("[(s32)"), p, &cs("];")]);
                    out.push((cs(FAMILY), join(&[&source[..start], &new, &source[tail..]])));
                }
            }
        }
        if out.len() >= LIMIT {
            break;
        }
    }
    // The element form in a declaration's initializer: `T *p = &B[E];`.
    let decl = rx(&[&cs(&format!(r"(?m)^(?P<ind>[ \t]*)(?P<t>(?:const\s+)?{ID}(?:\s+{ID})?)\s*\*\s*(?P<p>{ID})\s*=\s*(?P<rhs>[^;\n]+);[ \t]*$"))], MULTILINE);
    for m in decl.find_all(body) {
        if out.len() >= LIMIT {
            break;
        }
        let g = |n: usize| &body[m[2 * n].unwrap()..m[2 * n + 1].unwrap()];
        let (ind, t, p, rhs) = (g(1), strip(g(2)), g(3), strip(g(4)));
        let Some((b, e)) = element_form(rhs) else { continue };
        let pn: String = p.iter().collect();
        let es: String = e.iter().collect();
        if b == p || es.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).any(|tok| tok == pn) {
            continue;
        }
        let new = join(&[ind, t, &cs(" *"), p, &cs(" = ("), t, &cs(" *)(s32)"), &e, &cs(";\n"), ind, p, &cs(" = &"), &b, &cs("[(s32)"), p, &cs("];")]);
        let start = opening + m[0].unwrap();
        out.push((cs(FAMILY), join(&[&source[..start], &new, &source[opening + m[1].unwrap()..]])));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, c)| c.into_iter().collect()).collect()
    }

    #[test]
    fn element_index_expression_carried_in_the_pointer() {
        let src = "void f(u8 list) {\n    PolyVert *v;\n    v = &polyVertRows[polySlotStarts[list][0]];\n    v->a = 1;\n}\n";
        let out = run(src);
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("    v = (PolyVert *)(s32)polySlotStarts[list][0];\n    v = &polyVertRows[(s32)v];\n"), "{}", out[0]);
    }

    #[test]
    fn element_form_in_a_declaration() {
        let src = "void f(u8 list) {\n    PolyVert *v = &polyVertRows[polySlotStarts[list][0]];\n    v->a = 1;\n}\n";
        let out = run(src);
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("    PolyVert *v = (PolyVert *)(s32)polySlotStarts[list][0];\n    v = &polyVertRows[(s32)v];\n"), "{}", out[0]);
    }

    #[test]
    fn element_form_skips_plain_indexes_and_self_reference() {
        assert!(run("void f(s32 i) {\n    Rec *v = &rows[i];\n}\n").is_empty());
        assert!(run("void f(s32 i) {\n    Rec *v;\n    v = &rows[v->n];\n}\n").is_empty());
    }
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "pointer_index_carrier.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
