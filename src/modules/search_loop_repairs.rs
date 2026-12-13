//! search_loop_repairs.py: m2c's `goto` list search rewritten as the `while` loop that returns what it finds.
//! Complete for every argument (the Python never raises).
use super::csource::{blank, find, splitlines};
use super::pattern_repairs::{close, finditer, lstrip, re, re_m, rstrip, slice};
use super::wave3_m_util::{fullmatch, sub};
use super::{cs, escape};
use crate::pyre::Regex;

type Text = Vec<char>;
const FAMILY: &str = "goto_search_loop";

fn esc(t: &[char]) -> String { escape(t).iter().collect() }
fn g(t: &[char]) -> String { t.iter().collect() }

fn shape() -> Regex {
    re_m(concat!(
        r"^(?P<indent>[ \t]*)(?P<result>[A-Za-z_]\w*) = (?:NULL|0);[ \t]*\n",
        r"[ \t]*if \((?P<node>[A-Za-z_]\w*) != (?:NULL|0)\) \{[ \t]*\n",
        r"[ \t]*(?P<loop>[A-Za-z_]\w*):[ \t]*\n",
        r"(?P<before>(?:[^\n:{}]*;[ \t]*\n)*?)",
        r"[ \t]*if \((?P<condition>.*)\) \{[ \t]*\n",
        r"[ \t]*(?P=node) = (?P<next>[^;\n]+);[ \t]*\n",
        r"[ \t]*(?P=result) = (?:NULL|0);[ \t]*\n",
        r"[ \t]*if \((?P=node) != (?:NULL|0)\) \{[ \t]*\n",
        r"[ \t]*goto (?P=loop);[ \t]*\n",
        r"[ \t]*\}[ \t]*\n[ \t]*\}[ \t]*\n[ \t]*\}[ \t]*\n",
        r"[ \t]*return (?P=result);[ \t]*\n"))
}

struct Hit { all: (usize, usize), r: std::collections::HashMap<String, (usize, usize)> }
impl Hit {
    fn span(&self, n: &str) -> (usize, usize) { self.r[n] }
    fn get<'a>(&self, t: &'a [char], n: &str) -> &'a [char] { let (a, b) = self.r[n]; &t[a..b] }
}

fn standalone_copy(source: &[char], clean: &[char], header: &[char], span: (usize, usize), hit: &Hit) -> bool {
    let node = hit.get(clean, "node");
    let result = hit.get(clean, "result");
    let before = hit.get(clean, "before");
    let (n, r) = (esc(node), esc(result));
    let copy_re = cs(&format!(r"\s*{r}\s*=\s*{n}\s*;\s*"));
    if node == result || fullmatch(&[&copy_re], 0, before).is_none() || re(r"/[*/]|#").search(slice(source, hit.all.0, hit.all.1), 0).is_some() {
        return false;
    }
    let number = r"(?:0[xX][0-9a-fA-F]+|[0-9]+)[uUlL]*";
    let cond_pat = cs(&format!(r"\s*M2C_FIELD\(\s*{n}\s*,\s*s32\s*\*\s*,\s*{number}\s*\)\s*!=\s*([A-Za-z_]\w*)\s*"));
    let condition = fullmatch(&[&cond_pat], 0, hit.get(clean, "condition"));
    let next_pat = cs(&format!(r"\s*M2C_FIELD\(\s*{n}\s*,\s*void\s*\*\*\s*,\s*{number}\s*\)\s*"));
    let next_node = fullmatch(&[&next_pat], 0, hit.get(clean, "next"));
    let (Some(condition), Some(_)) = (condition, next_node) else { return false };
    let cond_text = hit.get(clean, "condition");
    let key = &cond_text[condition[2].unwrap()..condition[3].unwrap()];
    let k = esc(key);
    let whole = slice(clean, span.0, span.1);
    if key == node || key == result
        || re(&format!(r"(?&)\s*(?:{n}|{r}|{k})\b")).search(whole, 0).is_some()
        || [&n, &r].iter().any(|v| re(&format!(r"\bvoid\s*\*\s*{v}\b")).find_all(whole).len() != 1) {
        return false;
    }
    // `clean.find('{', span0, span1)` is the body's opening brace (the caller found one)
    let brace = clean[span.0..span.1.min(clean.len())].iter().position(|&c| c == '{').map(|p| p + span.0);
    let Some(brace) = brace else { return false };
    if re(&format!(r"\bs32\s+{k}\s*(?:,|\))")).search(slice(clean, span.0, brace), 0).is_none() { return false; }
    let mut context = source.to_vec();
    context.push('\n');
    context.extend_from_slice(header);
    if re(r"\bvolatile\b").search(whole, 0).is_some() { return false; }
    let macros = finditer(&re_m(r"^\s*#\s*define[^\n]*"), &context, 0, context.len());
    for name in [&n, &r, &k] {
        let w = re(&format!(r"\b{name}\b"));
        for m in &macros {
            if w.search(slice(&context, m[0].unwrap(), m[1].unwrap()), 0).is_some() { return false; }
        }
    }
    let defs = finditer(&re_m(r"^\s*#\s*(?:define|undef)\s+M2C_FIELD\b[^\n]*"), &context, 0, context.len());
    if defs.len() != 1 { return false; }
    let pat = cs(r"\s*#\s*define\s+M2C_FIELD\(expr,\s*type_ptr,\s*offset\)\s*\(\*\(type_ptr\)\(\(s8\s*\*\)\(expr\)\s*\+\s*\(offset\)\)\)\s*");
    fullmatch(&[&pat], 0, slice(&context, defs[0][0].unwrap(), defs[0][1].unwrap())).is_some()
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let Some(span) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(opening) = clean[span.0..span.1.min(clean.len())].iter().position(|&c| c == '{').map(|p| p + span.0) else { return vec![] };
    let Some(end) = close(&clean, opening, '{', '}') else { return vec![] };
    let pat = shape();
    let mut result = vec![];
    for m in finditer(&pat, &clean, opening, end) {
        let hit = Hit { all: (m[0].unwrap(), m[1].unwrap()), r: pat.names.iter().map(|(k, &i)| (k.clone(), (m[2 * i].unwrap(), m[2 * i + 1].unwrap()))).collect() };
        let node = hit.get(&clean, "node").to_vec();
        let found = hit.get(&clean, "result").to_vec();
        let mut condition = hit.get(source, "condition").to_vec();
        let copy_re = re(&format!(r"(?<![\w.>]){}\s*=\s*{}\s*,\s*", g(&found), g(&node)));
        let copy = finditer(&copy_re, &condition, 0, condition.len());
        let goto = re(&format!(r"\bgoto\s+{}\b", g(hit.get(&clean, "loop")))).find_all(slice(&clean, opening, end)).len();
        if goto != 1 { continue; }
        let mut before_text = hit.get(source, "before").to_vec();
        if copy.len() == 1 {
            let (a, b) = (copy[0][0].unwrap(), copy[0][1].unwrap());
            condition = [&condition[..a], &condition[b..]].concat();
        } else if copy.is_empty() && standalone_copy(source, &clean, header, span, &hit) {
            before_text = vec![];
        } else {
            continue;
        }
        let rest: Text = [slice(&clean, opening, hit.all.0), slice(&clean, hit.all.1, end)].concat();
        let indent = g(hit.get(&clean, "indent"));
        let inner = format!("{indent}    ");
        let before: String = splitlines(&before_text).iter()
            .filter(|l| !rstrip(lstrip(l)).is_empty())
            .map(|l| format!("{inner}{}\n", g(rstrip(lstrip(l))))).collect();
        let nodes = g(&node);
        let next = g(rstrip(lstrip(hit.get(source, "next"))));
        let lp = format!("{indent}while ({nodes} != NULL) {{\n{before}{inner}if (!({cond})) {{\n{inner}    return {nodes};\n{inner}}}\n{inner}{nodes} = {next};\n{indent}}}\n{indent}return NULL;\n", cond = g(&condition));
        let mut text: Text = [&source[..hit.all.0], &cs(&lp)[..], &source[hit.all.1..]].concat();
        let f = g(&found);
        let decl = re_m(&format!(r"^[ \t]*[\w ]+?[\s*]+{f}\s*;[ \t]*\n"));
        let stripped = sub(&decl, &[], &rest, 0);
        if re(&format!(r"(?<![\w.>]){f}\b")).search(&stripped, 0).is_none() {
            text = sub(&decl, &[], &text, 1);
        }
        result.push((cs(FAMILY), text));
    }
    result.truncate(2);
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "search_loop_repairs.variants" => Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
