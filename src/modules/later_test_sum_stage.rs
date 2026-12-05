//! later_test_sum_stage.py: a later test's `p->member + K` held in a local ahead of the test before it.
//! `variants(source, name, header)`: at most `LIMIT` sites, one per child.
use super::integer_repair_support::{edit, view, View, IDENT, NUMBER};
use super::pattern_repairs::{close, close_paren, finditer, group, re, slice, span};
use super::{cs, escape, rx};
use crate::scan::py_isspace;

const FAMILY: &str = "later_test_sum_stage";
const LIMIT: usize = 8;
const LOCAL: &str = "__stage_sum";
const INTEGER: &str = r"(?:(?:unsigned|signed)(?:\s+(?:char|short|int|long))?|[su](?:8|16|32)|char|short|int|long)";

type Text = Vec<char>;

fn join(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

fn words(t: &[char]) -> Vec<&[char]> {
    t.split(|c| py_isspace(*c)).filter(|w| !w.is_empty()).collect()
}

/// `_integer_member(member, context)`: every declaration of a field or variable called `member` is an integer, and there is one.
fn integer_member(member: &[char], context: &[char]) -> bool {
    let decl = rx(&[&cs(r"([A-Za-z_][\w]*(?:\s+[A-Za-z_]\w*)*)(\s*\**\s*)\b"), &escape(member), &cs(r"\s*(?:;|,)")], 0);
    let integer = re(&format!("^{INTEGER}$"));
    let mut declared: Vec<(Text, Text)> = vec![];
    for m in finditer(&decl, context, 0, context.len()) {
        declared.push((group(context, &m, 1).to_vec(), group(context, &m, 2).to_vec()));
    }
    declared.retain(|(kind, _)| {
        let first = words(kind)[0];
        !["return", "goto", "else"].iter().any(|k| first == cs(k).as_slice())
    });
    !declared.is_empty()
        && declared.iter().all(|(kind, stars)| {
            // `kind.split('struct ')[-1]`
            let needle = cs("struct ");
            let mut start = 0;
            let mut i = 0;
            while i + needle.len() <= kind.len() {
                if kind[i..i + needle.len()] == needle[..] {
                    start = i + needle.len();
                    i += needle.len();
                } else {
                    i += 1;
                }
            }
            !stars.contains(&'*') && integer.search(&kind[start..], 0).is_some()
        })
}

fn sites(part: &View, header: &[char]) -> Vec<(usize, Vec<Option<usize>>)> {
    let clean = &part.clean;
    let context = join(&[header, &['\n'], clean]);
    let if_re = re(r"\bif\s*\(");
    let jump_re = re(&format!(r"\s*(?:\{{\s*)?(?:break|continue|return\b[^;{{}}]*|goto\s+{IDENT})\s*;(?:\s*\}})?"));
    let second_re = re(r"\s*(?:else\s+)?if\s*\(");
    let bad = re(r"&&|\|\||\?|\+\+|--|(?<![<>=!])=(?!=)");
    let member = format!(r"(?P<base>{IDENT})\s*->\s*(?P<member>{IDENT})");
    let sum = re(&format!(
        r"(?<![\w.>\]\)*&+\-])(?:{member}\s*[+-]\s*{NUMBER}|{NUMBER}\s*\+\s*(?P<base2>{IDENT})\s*->\s*(?P<member2>{IDENT}))(?![\w.\[(*/]|\s*(?:->|[.\[(*/%+\-]|<<|>>))"
    ));
    let mut out = vec![];
    for first in finditer(&if_re, clean, part.opening + 1, part.end) {
        let (fs, fe) = span(&first, 0);
        let before = super::pattern_repairs::rstrip(slice(clean, part.opening, fs));
        if !matches!(before.last(), Some('{') | Some(';') | Some('}')) {
            continue;
        }
        let paren = fe - 1;
        let Some(stop) = close_paren(clean, paren) else { continue };
        let Some(jump) = jump_re.match_at(clean, stop) else { continue };
        let Some(second) = second_re.match_at(clean, jump[1].unwrap()) else { continue };
        let opened = second[1].unwrap() - 1;
        let Some(ended) = close_paren(clean, opened) else { continue };
        let condition = slice(clean, opened + 1, ended - 1);
        if bad.search(condition, 0).is_some() {
            continue;
        }
        for hit in finditer(&sum, clean, opened + 1, ended - 1) {
            let pick = |a: usize, b: usize| if hit[2 * a].is_some() { group(clean, &hit, a) } else { group(clean, &hit, b) };
            let base = pick(1, 3);
            let mem = pick(2, 4);
            let reach = rx(&[&cs(r"(?<![\w.>])"), &escape(base), &cs(r"\s*->")], 0);
            if reach.search(slice(clean, paren, stop), 0).is_none() {
                continue;
            }
            if integer_member(mem, &context) {
                out.push((fs, hit));
            }
        }
    }
    out
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if source.windows(LOCAL.len()).any(|w| w == cs(LOCAL).as_slice()) || re(r"\b(?:volatile|asm|__asm__)\b").search(part.body(), 0).is_some() {
        return vec![];
    }
    let mut out: Vec<(String, Text)> = vec![];
    for (start, hit) in sites(&part, header) {
        let (hs, he) = span(&hit, 0);
        let line = super::csource::rfind_char(source, '\n', start) + 1;
        let lead = slice(source, line as usize, start);
        let indent: &[char] = if lead.iter().all(|c| py_isspace(*c)) { lead } else { &[] };
        let opening = part.opening + 1;
        let local = cs(LOCAL);
        let child = edit(
            source,
            &[
                (opening, opening, join(&[&cs("\n  int "), &local, &cs(";")])),
                (start, start, join(&[&local, &cs(" = "), slice(source, hs, he), &cs(";\n"), indent])),
                (hs, he, local.clone()),
            ],
        );
        out.push((FAMILY.to_string(), child));
        if out.len() >= LIMIT {
            break;
        }
    }
    let mut seen: Vec<(String, Text)> = vec![];
    for o in out {
        if !seen.contains(&o) {
            seen.push(o);
        }
    }
    seen
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "later_test_sum_stage.variants" => {
            let header = if a.len() > 2 { text(a[2]) } else { vec![] };
            Some(list(&variants(&text(a[0]), &text(a[1]), &header), |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])))
        }
        _ => None,
    }
}
