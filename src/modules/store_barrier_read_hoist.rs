//! store_barrier_read_hoist.py: an address-taken struct-local member read hoisted before the pointer store that precedes
//! the `if` using it. Complete for every argument.
use super::csource::{blank, find};
use super::integer_repair_support::IDENT;
use super::pattern_repairs::{close, finditer, re, re_m, slice, slice_from};
use super::wave3_m_util::{find_ch, find_sub, grp, span, strip};
use super::{cs, escape};

type Text = Vec<char>;

const FAMILY: &str = "store_barrier_read_hoist";
const LIMIT: usize = 4;

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

/// `_field_type(clean, var, field)`.
fn field_type(clean: &[char], var: &[char], field: &[char]) -> Option<Text> {
    let decl = re(&format!(r"struct\s*(?:{IDENT}\s*)?\{{([^{{}}]*)\}}\s*{}\s*;", esc(var)));
    let member = re_m(&format!(r"^\s*([A-Za-z_][\w \t\*]*?)\s*(\*?)\s*{}\s*;", esc(field)));
    for d in decl.find_all(clean) {
        let fields = grp(clean, &d, 1).unwrap();
        if let Some(m) = member.search(fields, 0) {
            let ty = strip(grp(fields, &m, 1).unwrap());
            let mut out: Text = vec![];
            let mut gap = false;
            for &c in ty {
                if crate::scan::py_isspace(c) {
                    gap = true;
                } else {
                    if gap && !out.is_empty() {
                        out.push(' ');
                    }
                    gap = false;
                    out.push(c);
                }
            }
            if !grp(fields, &m, 2).unwrap().is_empty() {
                out.extend(cs(" *"));
            }
            return Some(out);
        }
    }
    None
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(sp) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(opening) = find_ch(&clean, '{', sp.0, sp.1) else { return vec![] };
    let store = re_m(&format!(
        r"^([ \t]*)([^;{{}}\n]*(?:->|\*)[^;{{}}\n]*?(?:[-+*/%&|^]|<<|>>)?=(?!=)[^;{{}}\n]+;)[ \t]*\n(?:[ \t]*\n)*[ \t]*if\s*\("
    ));
    let skip = re(r"\s*(?:return|if|while|for|else)\b");
    let member = re(&format!(r"(?<![\w.>])({IDENT})\.({IDENT})\b"));
    let mut out: Vec<(Text, Text)> = vec![];
    for hit in finditer(&store, &clean, opening, sp.1) {
        let stmt = grp(&clean, &hit, 2).unwrap();
        if skip.match_at(stmt, 0).is_some() {
            continue;
        }
        let cond_at = hit[1].unwrap() - 1;
        let Some(stop) = close(&clean, cond_at, '(', ')') else { continue };
        let condition = slice(&clean, cond_at + 1, stop - 1);
        let Some(first) = member.search(condition, 0) else { continue };
        let (fs, fe) = span(&first, 0);
        let lead: Text = condition[..fs].iter().copied().filter(|&c| c != '(').collect();
        let lead = strip(&lead);
        if !(lead.is_empty() || lead == ['!']) {
            continue;
        }
        let (var, field) = (grp(condition, &first, 1).unwrap(), grp(condition, &first, 2).unwrap());
        let region = slice(&clean, opening, sp.1);
        if re(&format!(r"(?&)\s*{}\.{}\b", esc(var), esc(field))).search(region, 0).is_none() {
            continue;
        }
        let Some(kind) = field_type(region, var, field) else { continue };
        let mut copy = field.to_vec();
        copy.extend(cs("_early"));
        if re(&format!(r"\b{}\b", esc(&copy))).search(&clean, 0).is_some() {
            continue;
        }
        let at = cond_at + 1 + fs;
        let mut text: Text = source[..at].to_vec();
        text.extend_from_slice(&copy);
        text.extend_from_slice(slice_from(source, at + (fe - fs)));
        let store_at = hit[0].unwrap();
        let mut line: Text = grp(&clean, &hit, 1).unwrap().to_vec();
        line.extend_from_slice(&copy);
        line.extend(cs(" = "));
        line.extend_from_slice(var);
        line.push('.');
        line.extend_from_slice(field);
        line.extend(cs(";\n"));
        text.splice(store_at..store_at, line);
        let brace = find_sub(&text, &cs("{"), sp.0);
        let body = match brace {
            Some(b) => find_sub(&text, &cs("\n"), b).map_or(0, |n| n + 1),
            None => 0, // unreachable: the `{` found in the clean text is still there
        };
        let mut decl_indent: Text = slice_from(&text, body).iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect();
        if decl_indent.is_empty() {
            decl_indent = cs("  ");
        }
        let mut decl = decl_indent;
        decl.extend_from_slice(&kind);
        if !kind.ends_with(&['*']) {
            decl.push(' ');
        }
        decl.extend_from_slice(&copy);
        decl.extend(cs(";\n"));
        text.splice(body..body, decl);
        out.push((cs(FAMILY), text));
    }
    out.truncate(LIMIT);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "store_barrier_read_hoist.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
