//! guarded_pointer_copy.py: reuse a dead pointer for the first store after a non-null guard.
//! Complete for every argument (`arch` is `None` for the Python's default).
use super::csource::{blank, find};
use super::integer_repair_support::edit;
use super::pattern_repairs::{close, finditer, rstrip, lstrip, re, re_m, slice, span};
use super::wave3_m_util::grp;
use super::{cs, escape};

type Text = Vec<char>;
const FAMILY: &str = "guarded_pointer_copy";
const IDENT: &str = r"[A-Za-z_]\w*";

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn count(t: &[char], c: char) -> usize {
    t.iter().filter(|&&x| x == c).count()
}

fn escaped(body: &[char], name: &[char]) -> bool {
    let n: String = name.iter().collect();
    re(&format!(r"\b{IDENT}\s*\*+\s*{n}\s*(?=[;=,\[])")).find_all(body).len() != 1
        || re(&format!(r"(?<!&)&(?!&)\s*(?:\(\s*)*{n}\b")).search(body, 0).is_some()
}

fn squash(t: &[char]) -> Text {
    t.iter().copied().filter(|&c| !crate::scan::py_isspace(c)).collect()
}

struct Local {
    start: usize,
    typ: Text,
    name: Text,
}

/// `variants(source, name, header='', arch=None)`.
pub fn variants(source: &[char], name: &[char], header: &[char], arch: Option<&[char]>) -> Vec<(Text, Text)> {
    if let Some(a) = arch {
        if a != cs("mips").as_slice() {
            return vec![];
        }
    }
    let Some(span_) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(start) = (span_.0..span_.1.min(clean.len())).find(|&i| clean[i] == '{') else { return vec![] };
    let body = slice(&clean, start, span_.1);
    let local_re = re_m(&format!(r"^[ \t]*({IDENT}\s*\*)\s*({IDENT})\s*;"));
    let locals: Vec<Local> = local_re
        .find_all(body)
        .iter()
        .filter(|d| {
            let s = d[0].unwrap();
            count(&body[..s], '{') == count(&body[..s], '}') + 1
        })
        .map(|d| Local { start: d[0].unwrap(), typ: grp(body, d, 1).unwrap().to_vec(), name: grp(body, d, 2).unwrap().to_vec() })
        .collect();
    let mut ctx = blank(header);
    ctx.push('\n');
    ctx.extend_from_slice(&clean);
    let macro_re = re_m(&format!(r"^\s*#\s*define\s+({IDENT})"));
    let macros: Vec<Text> = macro_re.find_all(&ctx).iter().map(|m| grp(&ctx, m, 1).unwrap().to_vec()).collect();
    let guard_re = re(&format!(r"\bif\s*\(\s*({IDENT})\s*!=\s*(?:0|NULL)\s*\)\s*\{{"));
    let store_re = re_m(r"^[ \t]*\*[^;{}\n]+?\s*=(?!=)[^;{}\n]+;");
    let transfer = re(&format!(
        r"\b(?:goto|break|continue|return|case|default)\b|(?m:(?:^|[;{{}}:])\s*{IDENT}\s*:)"
    ));
    let mut result = vec![];
    for guard in guard_re.find_all(body) {
        let origin = grp(body, &guard, 1).unwrap().to_vec();
        let (gs, ge) = span(&guard, 0);
        let origin_decls: Vec<&Local> = locals.iter().filter(|d| d.name == origin && d.start < gs).collect();
        if origin_decls.len() != 1 || macros.contains(&origin) || escaped(body, &origin) {
            continue;
        }
        let typ = squash(&origin_decls[0].typ);
        let first = ge;
        let Some(end) = close(body, first - 1, '{', '}') else { continue };
        let region = slice(body, first, end - 1);
        if transfer.search(region, 0).is_some() {
            continue;
        }
        let o = esc(&origin);
        let origin_word = re(&format!(r"\b{o}\b"));
        for store in finditer(&store_re, region, 0, region.len()) {
            let (ss, se) = span(&store, 0);
            let prefix = &region[..ss];
            if count(prefix, '{') != count(prefix, '}') || origin_word.search(prefix, 0).is_some() {
                continue;
            }
            let whole = &region[ss..se];
            let lhs = &whole[..whole.iter().position(|&c| c == '=').unwrap()];
            let refs = origin_word.find_all(lhs);
            if refs.len() != 1 {
                continue;
            }
            let reference = first + ss + refs[0][0].unwrap();
            for decl in &locals {
                let dest = &decl.name;
                if *dest == origin || macros.contains(dest) || decl.start >= gs || squash(&decl.typ) != typ {
                    continue;
                }
                if escaped(body, dest) {
                    continue;
                }
                let d = esc(dest);
                let dest_word = re(&format!(r"\b{d}\b"));
                let uses = dest_word.find_all(region);
                let Some(over) = uses.first() else { continue };
                let (os, oe) = span(over, 0);
                let before = &region[..os];
                let line_start = before.iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
                let tail = rstrip(before);
                if os < se
                    || count(before, '{') != count(before, '}')
                    || !lstrip(rstrip(&before[line_start..])).is_empty()
                    || !(tail.last() == Some(&';') || tail.last() == Some(&'}'))
                {
                    continue;
                }
                let rest = &region[oe..];
                let Some(assignment) = re(r"\s*=(?!=)\s*([^;{}]+);").match_at(rest, 0) else { continue };
                if dest_word.search(grp(rest, &assignment, 1).unwrap(), 0).is_some() {
                    continue;
                }
                let ids = re(IDENT).find_all(before);
                if ids.iter().any(|m| macros.contains(&before[m[0].unwrap()..m[1].unwrap()].to_vec())) {
                    continue;
                }
                let content = slice(source, start + first, start + end - 1);
                let Some(indent) = re(r"\n([ \t]+)\S").match_at(content, 0) else { continue };
                let indent: String = grp(content, &indent, 1).unwrap().iter().collect();
                let insert = start + first + 1;
                let dest_s: String = dest.iter().collect();
                let origin_s: String = origin.iter().collect();
                let candidate = edit(
                    source,
                    &[
                        (insert, insert, cs(&format!("{indent}{dest_s} = {origin_s};\n"))),
                        (start + reference, start + reference + origin.len(), dest.clone()),
                    ],
                );
                result.push((cs(FAMILY), candidate));
                if result.len() == 4 {
                    return result;
                }
            }
        }
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "guarded_pointer_copy.variants" => {
            let arch = if a[3] == "none" { None } else { Some(text(a[3])) };
            let r = variants(&text(a[0]), &text(a[1]), &text(a[2]), arch.as_deref());
            Some(list(&r, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
