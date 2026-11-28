//! loop_exit_cse_forms.py: three loop and cse spellings GCC 2.7.2 keeps apart (and-break, test assignment, head loop
//! note) and their combination. Complete for every argument.
use super::csource::rfind_char;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close, close_paren, finditer, group, re, slice, Edit};
use super::wave3_m_util::strip;
use super::cs;
use crate::scan::py_isspace;

type Text = Vec<char>;
const AND_BREAK: &str = "loop_and_break";
const ASSIGN: &str = "loop_test_assignment";
const NOTE: &str = "arm_head_loop_note";
const COMBINED: &str = "loop_exit_cse_combined";
const LIMIT: usize = 8;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn indent_of(source: &[char], offset: usize) -> Text {
    let line = (rfind_char(source, '\n', offset) + 1) as usize;
    source[line..offset].iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect()
}

fn starts_with(t: &[char], at: usize, lit: &str) -> bool {
    let l = cs(lit);
    t.len() >= at + l.len() && t[at..at + l.len()] == l[..]
}

fn split_and(condition: &[char]) -> Option<(Text, Text)> {
    let mut depth = 0i64;
    let mut cut: Option<usize> = None;
    for (offset, &ch) in condition.iter().enumerate() {
        if ch == '(' || ch == '[' {
            depth += 1;
        } else if ch == ')' || ch == ']' {
            depth -= 1;
        } else if depth == 0 {
            if starts_with(condition, offset, "||") || ch == '?' || ch == ',' {
                return None;
            }
            if cut.is_none() && starts_with(condition, offset, "&&") {
                cut = Some(offset);
            }
        }
    }
    let cut = cut?;
    Some((strip(&condition[..cut]).to_vec(), strip(&condition[cut + 2..]).to_vec()))
}

fn and_break(source: &[char], name: &[char]) -> Vec<Text> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let mut result = vec![];
    let do_re = re(r"\bdo\s*\{");
    let tail_re = re(r"\s*while\s*\(");
    let cont = re(r"\bcontinue\b");
    for hit in finditer(&do_re, clean, part.opening, part.end) {
        let opening = hit[1].unwrap() - 1;
        let Some(end) = close(clean, opening, '{', '}').filter(|&e| e != 0) else { continue };
        let Some(tail) = tail_re.match_at(clean, end) else { continue };
        if cont.search(&clean[opening..end], 0).is_some() {
            continue;
        }
        let paren = tail[1].unwrap() - 1;
        let Some(stop) = close_paren(clean, paren).filter(|&e| e != 0) else { continue };
        let Some(halves) = split_and(slice(source, paren + 1, stop - 1)) else { continue };
        let outer = indent_of(source, hit[0].unwrap());
        let mut inner = outer.clone();
        inner.extend(cs("    "));
        let (o, i) = (st(&outer), st(&inner));
        let break_test = format!("    if (!({})) {{\n{i}    break;\n{i}}}\n{o}", st(&halves.0));
        result.push(edit(source, &[(end - 1, end - 1, cs(&break_test)), (paren + 1, stop - 1, halves.1.clone())]));
    }
    result
}

fn squash(t: &[char]) -> Text {
    t.iter().copied().filter(|&c| !py_isspace(c)).collect()
}

fn assign(source: &[char], name: &[char]) -> Vec<Text> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let mut result = vec![];
    let primed = re(&format!(
        r"(?<![\w.>\]])(?P<var>{IDENT})\s*=(?!=)\s*(?P<expr>[^;{{}}]+);(?P<gap>\s*)while\s*\(\s*(?P=var)\s*(?P<op>!=|==|<=|>=|<(?!<)|>(?!>))\s*(?P<limit>-?\w+)\s*\)\s*\{{"
    ));
    let (g_var, g_expr, g_op, g_limit) = (primed.names["var"], primed.names["expr"], primed.names["op"], primed.names["limit"]);
    let cont = re(r"\bcontinue\b");
    for hit in finditer(&primed, clean, part.opening, part.end) {
        let opening = hit[1].unwrap() - 1;
        let Some(end) = close(clean, opening, '{', '}').filter(|&e| e != 0) else { continue };
        if cont.search(&clean[opening..end], 0).is_some() {
            continue;
        }
        let var = st(group(clean, &hit, g_var));
        let region = &clean[opening..end];
        let last_re = re(&format!(r"(?<![\w.>\]]){var}\s*=(?!=)\s*(?P<expr>[^;{{}}]+);\s*\}}$"));
        let Some(last) = last_re.search(region, 0) else { continue };
        let last_expr = group(region, &last, last_re.names["expr"]);
        if squash(last_expr) != squash(group(clean, &hit, g_expr)) {
            continue;
        }
        let hs = hit[0].unwrap();
        let before = super::pattern_repairs::rstrip(&clean[..hs]);
        if !matches!(before.last(), Some(';') | Some('{') | Some('}')) {
            continue;
        }
        let mut start = opening + last[0].unwrap();
        let line = (rfind_char(source, '\n', start) + 1) as usize;
        if strip(&source[line..start]).is_empty() {
            if line == 0 {
                // Python would pass -1 to `edit`; not reachable for a function body after its signature
                continue;
            }
            start = line - 1;
        }
        let expression = st(strip(&source[hit[2 * g_expr].unwrap()..hit[2 * g_expr + 1].unwrap()]));
        let test = format!("while (({var} = {expression}) {} {}) {{", st(group(clean, &hit, g_op)), st(group(clean, &hit, g_limit)));
        let semi = region.iter().rposition(|&c| c == ';').unwrap();
        let stop = opening + semi + 1;
        result.push(edit(source, &[(hs, hit[1].unwrap(), cs(&test)), (start, stop, vec![])]));
    }
    result
}

fn noted(source: &[char], name: &[char]) -> Vec<(usize, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let mut result = vec![];
    let if_re = re(r"\bif\s*\(");
    let brace_re = re(r"\s*\{");
    let do_re = re(r"\s*do\s*\{\s*\}");
    let ident_re = re(&format!(r"(?<![\w.>]){IDENT}"));
    let index_re = re(&format!(r"\[\s*(?:\([^()\[\]]*\)\s*)?({IDENT})\b[^\[\]]*\]"));
    for hit in finditer(&if_re, clean, part.opening, part.end) {
        let paren = hit[1].unwrap() - 1;
        let Some(stop) = close_paren(clean, paren).filter(|&e| e != 0) else { continue };
        let Some(brace) = brace_re.match_at(clean, stop) else { continue };
        let opening = brace[1].unwrap() - 1;
        let Some(end) = close(clean, opening, '{', '}').filter(|&e| e != 0) else { continue };
        let inside = slice(clean, opening + 1, end - 1);
        if do_re.match_at(inside, 0).is_some() {
            continue;
        }
        let region = slice(clean, paren, stop);
        let tested: Vec<Text> = ident_re.find_all(region).iter().map(|m| region[m[0].unwrap()..m[1].unwrap()].to_vec()).collect();
        let indexed: Vec<Text> = index_re.find_all(inside).iter().map(|m| group(inside, m, 1).to_vec()).collect();
        if !tested.iter().any(|t| indexed.contains(t)) {
            continue;
        }
        let mut indent = indent_of(source, hit[0].unwrap());
        indent.extend(cs("    "));
        result.push((opening + 1, cs(&format!("\n{}do {{ }} while (0);", st(&indent)))));
    }
    result
}

fn note(source: &[char], name: &[char]) -> Vec<Text> {
    noted(source, name).into_iter().map(|(o, t)| edit(source, &[(o, o, t)])).collect()
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let mut result: Vec<(String, Text)> = vec![];
    for (family, make) in [(AND_BREAK, and_break as fn(&[char], &[char]) -> Vec<Text>), (ASSIGN, assign), (NOTE, note)] {
        for child in make(source, name).into_iter().take(LIMIT) {
            result.push((family.to_string(), child));
        }
    }
    let mut combined = source.to_vec();
    let mut applied = 0;
    for make in [assign as fn(&[char], &[char]) -> Vec<Text>, and_break] {
        let children = make(&combined, name);
        if let Some(first) = children.into_iter().next() {
            combined = first;
            applied += 1;
        }
    }
    let notes = noted(&combined, name);
    if !notes.is_empty() {
        let edits: Vec<Edit> = notes.into_iter().map(|(o, t)| (o, o, t)).collect();
        combined = edit(&combined, &edits);
        applied += 1;
    }
    if applied > 1 {
        result.insert(0, (COMBINED.to_string(), combined));
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "loop_exit_cse_forms.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
        _ => None,
    }
}
