//! reuse_measured_index.py: reuse a dead scalar local for the byte index after a measured argument.
//! Public Python-named function: `variants(source, name, header='', flags=None)` (`flags`: list or one string).
use super::cs;
use super::csource::blank;
use super::integer_repair_support::{edit, split_args, view, IDENT};
use super::paired_coordinate_address::{byte_record_index, definitions};
use super::pattern_repairs::{close, finditer, group, lstrip, re, rstrip, slice, span};
use super::pointer_pair_repairs::{pure, qualified_types, Macros};
use super::wave21a_util::esc;
use super::wave31a_util::{mget, parse_flags};

type Text = Vec<char>;

const FAMILY: &str = "reuse_measured_index";

fn idents(t: &[char]) -> Vec<Text> {
    re(IDENT).find_all(t).iter().map(|m| t[m[0].unwrap()..m[1].unwrap()].to_vec()).collect()
}

fn find_char(t: &[char], c: char, from: usize, to: usize) -> Option<usize> {
    (from..to.min(t.len())).find(|&i| t[i] == c)
}

/// `_dead_after(text, end, part_end, variable, macros)`.
pub fn dead_after(text: &[char], end: usize, part_end: usize, variable: &[char], macros: &Macros) -> bool {
    let v = esc(variable);
    let word = re(&format!(r"\b{v}\b"));
    if re(&format!(r"(?&)\s*\(*\s*{v}\b")).search(text, 0).is_some() {
        return false;
    }
    for (_, params, body) in macros {
        if word.search(body, 0).is_some() {
            let listed = match params {
                None => false,
                Some(p) => p.split(|&c| c == ',').any(|x| lstrip(rstrip(x)) == variable),
            };
            if !listed {
                return false;
            }
        }
    }
    let later = slice(text, end, part_end);
    let Some(first) = word.search(later, 0) else { return true };
    let pos = end + first[0].unwrap();
    if re(r"\{\s*$").search(slice(text, end, pos), 0).is_none() {
        return false;
    }
    let rest = slice(text, pos, part_end);
    let Some(assign) = re(&format!(r"{v}\s*=\s*([^;]+);")).match_at(rest, 0) else { return false };
    if word.search(group(rest, &assign, 1), 0).is_some() {
        return false;
    }
    let Some(opening) = (end..pos).rev().find(|&i| text[i] == '{') else { return false };
    let Some(closing) = close(text, opening, '{', '}') else { return false };
    closing != 0
        && re(r"\b(?:case|default)\s*[^;{}]*:").search(slice(text, pos, closing), 0).is_none()
        && word.search(slice(text, closing, part_end), 0).is_none()
}

/// `_inside_loop(text, opening, position)`.
pub fn inside_loop(text: &[char], opening: usize, position: usize) -> bool {
    let loops = re(r"\b(?:for|while)\s*\(|\bdo\s*\{");
    for lp in finditer(&loops, text, opening, position) {
        let (ls, le) = span(&lp, 0);
        let (start, end);
        if text[ls] == 'd' {
            let Some(s) = find_char(text, '{', ls, le) else { return false };
            start = s;
            end = close(text, s, '{', '}');
        } else {
            let Some(paren) = find_char(text, '(', ls, le) else { return false };
            let Some(after) = close(text, paren, '(', ')') else { return true };
            if after == 0 {
                return true;
            }
            let Some(b) = (after..text.len()).find(|&i| !crate::scan::py_isspace(text[i])) else { continue };
            start = b;
            if text[start] == '{' {
                end = close(text, start, '{', '}');
            } else {
                end = (start..text.len()).find(|&i| text[i] == ';').map(|s| s + 1);
            }
        }
        if let Some(e) = end {
            if e != 0 && start <= position && position < e {
                return true;
            }
        }
    }
    false
}

/// `variants(source, name, header='', flags=None)`.
pub fn variants(source: &[char], name: &[char], header: &[char], flags: &[Text]) -> Vec<(String, Text)> {
    let fl: Vec<String> = flags.iter().map(|f| f.iter().collect()).collect();
    if !fl.iter().any(|f| f == "-mgp32")
        || fl.iter().any(|x| {
            ["-D", "-include", "-imacros", "-Wp,", "-Xpreprocessor", "@", "-mgp64"].iter().any(|p| x.starts_with(p)) || (x.starts_with("-mabi") && x != "-mabi=32" && x != "-mabi=o32")
        })
    {
        return vec![];
    }
    let clean = blank(source);
    let hclean = blank(header);
    let mut context = clean.clone();
    context.push('\n');
    context.extend_from_slice(&hclean);
    if re(r"(?m)^\s*#\s*(?:include|if|ifdef|ifndef|elif|else|endif|undef)\b|\b(?:volatile|_Atomic|asm|__asm__|goto|setjmp|longjmp)\b").search(&clean, 0).is_some()
        || re(r"(?m)^\s*#\s*(?:include|import)\b").search(&hclean, 0).is_some()
        || qualified_types(&context).contains(&cs("s32"))
    {
        return vec![];
    }
    let Some(part) = view(source, name) else { return vec![] };
    let from = clean[..part.opening].iter().rposition(|&c| c == '}').map_or(0, |p| p + 1);
    let active = slice(&clean, from, part.end).to_vec();
    let macros = definitions(&context);
    if mget(&macros, &cs("s32")).is_some() {
        return vec![];
    }
    let mut names: Vec<Text> = vec![];
    let region = slice(&clean, part.opening + 1, part.end).to_vec();
    for decl in finditer(&re(&format!(r"\bs32\s+({IDENT})\s*;")), &region, 0, region.len()) {
        let before = &region[..decl[0].unwrap()];
        if before.iter().filter(|&&c| c == '{').count() != before.iter().filter(|&&c| c == '}').count() {
            continue;
        }
        let n = group(&region, &decl, 1).to_vec();
        let sh = re(&format!(r"\b{IDENT}\s+\**\s*{}\s*(?=[;=,\[)])", esc(&n)));
        if finditer(&sh, &active, 0, active.len()).len() == 1 {
            names.push(n);
        }
    }
    let pattern = re(&format!(r"({IDENT})\s*\(\s*({IDENT})\s*,\s*({IDENT})\s*\(([^(){{}};]+)\)\s*,\s*({IDENT})\s*\[\s*({IDENT}\s*\.\s*{IDENT})\s*\]\s*\[\s*1\s*\]"));
    let mut result: Vec<(String, Text)> = vec![];
    for m in finditer(&pattern, &clean, part.opening, part.end) {
        let ms = m[0].unwrap();
        if inside_loop(&clean, part.opening, ms) {
            continue;
        }
        let (draw, measure, margs, table, index) = (group(&clean, &m, 1), group(&clean, &m, 3), group(&clean, &m, 4), group(&clean, &m, 5), group(&clean, &m, 6));
        if mget(&macros, draw).is_some() || mget(&macros, measure).is_some() || mget(&macros, table).is_some() {
            continue;
        }
        let Some(opening) = find_char(&clean, '(', m[2].unwrap(), clean.len()) else { return vec![] };
        let finish = close(&clean, opening, '(', ')').filter(|&f| f != 0);
        let semi = finish.and_then(|f| re(r"\s*;").match_at(slice(&clean, f, part.end), 0));
        let Some(semi) = semi else { continue };
        let finish = finish.unwrap();
        if re(&format!(r"\bs32\s+{}\s*\([^;{{}}]*\)\s*;", esc(measure))).search(&context, 0).is_none() {
            continue;
        }
        let end = finish + semi[1].unwrap();
        if !byte_record_index(index, &clean, &hclean, &macros, &active) {
            continue;
        }
        if !split_args(margs).iter().all(|&(a, b)| pure(&margs[a..b], &macros, 0)) {
            continue;
        }
        let rest_all = slice(&clean, m[1].unwrap(), finish - 1);
        let k = rest_all.iter().position(|&c| c != ' ' && c != ',').unwrap_or(rest_all.len());
        let rest = &rest_all[k..];
        if !split_args(rest).iter().all(|&(a, b)| pure(&rest[a..b], &macros, 0)) {
            continue;
        }
        let used = idents(slice(&clean, ms, end));
        let target = names.iter().find(|n| mget(&macros, n).is_none() && !used.contains(n) && dead_after(&clean, end, part.end, n, &macros));
        let Some(target) = target else { continue };
        let (is, ie) = span(&m, 6);
        let mut code = cs("(");
        code.extend_from_slice(target);
        code.extend(cs(" = "));
        code.extend_from_slice(&source[is..ie]);
        code.extend(cs(", "));
        code.extend_from_slice(target);
        code.push(')');
        result.push((FAMILY.to_string(), edit(source, &[(is, ie, code)])));
    }
    result.truncate(6);
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "reuse_measured_index.variants" => {
            if a.len() != 4 || a[0] == "none" || a[1] == "none" || a[2] == "none" {
                return Some("ni".into());
            }
            let Some(flags) = parse_flags(a[3]) else { return Some("ni".into()) };
            Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2]), &flags), |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])))
        }
        _ => None,
    }
}
