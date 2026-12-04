//! compare_flag_arm_share.py: a compare inside an `if` arm held in a flag local shared with the `else` arm's store.
//! Complete for every argument (the Python never raises).
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{close, close_paren, finditer, group, re, re_m, span, Edit};
use super::{cs, escape};
use crate::pyre::Regex;
use crate::scan::{py_isalnum, py_isspace};

type Text = Vec<char>;
const LIMIT: usize = 8;

fn g(t: &[char]) -> String { t.iter().collect() }
fn strip(t: &[char]) -> &[char] {
    let (mut a, mut b) = (0, t.len());
    while a < b && py_isspace(t[a]) { a += 1; }
    while b > a && py_isspace(t[b - 1]) { b -= 1; }
    &t[a..b]
}
fn starts(t: &[char], pos: usize, p: &str) -> bool {
    let p: Vec<char> = p.chars().collect();
    pos <= t.len() && t.len() - pos >= p.len() && t[pos..pos + p.len()] == p[..]
}
fn after_space(clean: &[char], mut pos: usize) -> usize {
    while pos < clean.len() && py_isspace(clean[pos]) { pos += 1; }
    pos
}

fn block(clean: &[char], pos: usize) -> Option<(usize, usize)> {
    let pos = after_space(clean, pos);
    if pos >= clean.len() || clean[pos] != '{' { return None; }
    close(clean, pos, '{', '}').map(|e| (pos, e))
}

fn else_block(clean: &[char], pos: usize, if_re: &Regex) -> Option<(usize, usize)> {
    let pos = after_space(clean, pos);
    if !starts(clean, pos, "else") || (pos + 4 < clean.len() && (py_isalnum(clean[pos + 4]) || clean[pos + 4] == '_')) { return None; }
    let pos = after_space(clean, pos + 4);
    if starts(clean, pos, "if") {
        let found = if_re.match_at(clean, pos)?;
        let stop = close_paren(clean, found[1].unwrap() - 1)?;
        return block(clean, stop);
    }
    block(clean, pos)
}

fn simple_compare(condition: &[char], rel: &Regex, floatish: &Regex) -> bool {
    let inner = strip(condition);
    if re(r"&&|\|\||\?|[^=!<>]=[^=]|\w\s*\(").search(inner, 0).is_some() { return false; }
    rel.match_at(inner, 0).is_some() && floatish.search(inner, 0).is_none()
}

fn fresh(clean: &[char]) -> Option<&'static str> {
    ["flag", "cmp", "test", "less"].into_iter().find(|n| re(&format!(r"\b{n}\b")).search(clean, 0).is_none())
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let Some(flag) = fresh(clean) else { return vec![] };
    let top = part.opening + 1;
    let line_end = source[top.min(source.len())..].iter().position(|&c| c == '\n').map(|p| p + top);
    let indent: Text = match line_end {
        Some(le) => source[le + 1..].iter().take_while(|&&c| py_isspace(c)).filter(|&&c| c != '\n').copied().collect(),
        None => cs("    "),
    };
    let indent = if indent.is_empty() { cs("    ") } else { indent };
    let mut declaration = cs("\n");
    declaration.extend(&indent);
    declaration.extend(cs(&format!("int {flag};")));
    let if_re = re(r"\bif\s*\(");
    let rel = re(r"(?P<a>[^<>=!]+?)\s*(?P<op><=|>=|<(?![<=])|>(?![>=]))\s*(?P<b>[^<>=!]+)\Z");
    let floatish = re(r"\d\.\d|\d[fF]\b|\b(?:f32|f64|float|double)\b");
    let store_re = re_m(r"^(?P<indent>[ \t]*)(?P<lhs>[^;{}=\n]+?)\s*=(?!=)\s*(?P<value>[^;{}\n]+);");
    let ops = re(r"[-+*/%&|^]|<<|>>");
    let lone = re(r"-?\s*\w+\Z");
    let callish = re(r"\w\s*\(|[?]");
    let mut result: Vec<(Text, Text)> = vec![];
    for outer in finditer(&if_re, clean, part.opening, part.end) {
        let Some(stop) = close_paren(clean, outer[1].unwrap() - 1) else { continue };
        let Some(then) = block(clean, stop) else { continue };
        let Some(other) = else_block(clean, then.1, &if_re) else { continue };
        let mut compares = vec![];
        for inner in finditer(&if_re, clean, then.0, then.1) {
            let paren = inner[1].unwrap() - 1;
            if let Some(end) = close_paren(clean, paren) {
                if simple_compare(&clean[paren + 1..end - 1], &rel, &floatish) { compares.push((inner[0].unwrap(), paren, end)); }
            }
        }
        let mut stores = vec![];
        for f in finditer(&store_re, clean, other.0 + 1, other.1 - 1) {
            let value = strip(group(clean, &f, 3));
            let operators: Text = g(value).replace("->", ".").chars().collect();
            if ops.search(&operators, 0).is_some() && lone.match_at(value, 0).is_none() && callish.search(value, 0).is_none()
                && floatish.search(value, 0).is_none() && g(strip(group(clean, &f, 2))) != flag {
                stores.push(f);
            }
        }
        for &(start, paren, end) in &compares {
            let line = source[..start].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
            let pad: Text = if strip(&source[line..start]).is_empty() { source[line..start].to_vec() } else { cs("    ") };
            for store in &stores {
                let (ls, le) = span(store, 2);
                let (vs, ve) = span(store, 3);
                let lhs = strip(&clean[ls..le]);
                let value = strip(&clean[vs..ve]);
                let mut a: Text = cs(&format!("{flag} = "));
                a.extend(strip(&source[paren + 1..end - 1]));
                a.extend(cs(";\n"));
                a.extend(&pad);
                a.extend(cs(&format!("if ({flag})")));
                let mut b: Text = cs(&format!("{flag} = "));
                b.extend(strip(&source[vs..ve]));
                b.extend(cs(";\n"));
                b.extend(group(clean, store, 1));
                b.extend(strip(&source[ls..le]));
                b.extend(cs(&format!(" = {flag};")));
                if !lhs.is_empty() && !value.is_empty() {
                    let edits: Vec<Edit> = vec![(top, top, declaration.clone()), (start, end, a), (ls, store[1].unwrap(), b)];
                    result.push((cs("compare_flag_arm_share"), edit(source, &edits)));
                }
                if result.len() >= LIMIT { return result; }
            }
        }
    }
    let _ = escape;
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "compare_flag_arm_share.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
