//! constant_copy_arm_assign.py: `if (c) { a = b; }` between two locals holding one literal, rewritten with the literal
//! assigned in both arms. Left to Python (`None`) only for a literal that does not fit an `i128`.
use super::pattern_repairs::blank_tail;
use super::csource::rfind_char;
use super::integer_repair_support::{view, IDENT};
use super::pattern_repairs::{close, close_paren, finditer, py_int, re, slice, slice_from};
use super::wave3_m_util::{fullmatch, grp, span, strip};
use super::{cs, escape};

const FAMILY: &str = "constant_copy_arm_assign";
const LIMIT: usize = 4;
const NUMBER: &str = r"(?:0[xX][0-9a-fA-F]+|\d+)[uUlL]*";
const TYPE: &str = r"(?:unsigned\s+(?:long|int|short|char)|signed\s+(?:long|int|short|char)|[su](?:8|16|32)|int|long|short|char)";

type Text = Vec<char>;
/// (start, end, kind): kind true = a declaration, false = a statement.
type Site = (usize, usize, bool);

fn esc(n: &[char]) -> String {
    String::from_iter(escape(n))
}

/// `_value(text)`; `None`: Python's int would not fit an `i128`.
fn value(t: &[char]) -> Option<i128> {
    let t = strip(t);
    let mut end = t.len();
    while end > 0 && matches!(t[end - 1], 'u' | 'U' | 'l' | 'L') {
        end -= 1;
    }
    let t = &t[..end];
    let hex = t.len() >= 2 && t[0] == '0' && (t[1] == 'x' || t[1] == 'X');
    py_int(t, if hex { 16 } else { 10 })
}

type Lit = Option<(i128, Site)>;

fn literal_of(clean: &[char], name: &[char], before: usize, low: usize) -> Result<Lit, ()> {
    let window = slice(clean, low, before);
    let mut last: Lit = None;
    let set = re(&format!(r"(?<![\w.>]){}\s*=(?!=)\s*({NUMBER})\s*;", esc(name)));
    for hit in finditer(&set, window, 0, window.len()) {
        let (s, e) = span(&hit, 0);
        let head = super::wave3_m_util::rstrip(&window[..s]);
        if !matches!(head.last(), None | Some(';') | Some('{') | Some('}')) {
            continue;
        }
        last = Some((value(grp(window, &hit, 1).unwrap()).ok_or(())?, (low + s, low + e, false)));
    }
    let mut declared: Lit = None;
    let decl = re(&format!(r"\b{TYPE}\s+{}\s*=\s*({NUMBER})\s*;", esc(name)));
    for hit in finditer(&decl, window, 0, window.len()) {
        let (s, e) = span(&hit, 0);
        declared = Some((value(grp(window, &hit, 1).unwrap()).ok_or(())?, (low + s, low + e, true)));
    }
    if let Some(d) = declared {
        if last.map_or(true, |l| l.1 .0 < d.1 .0) {
            return Ok(Some(d));
        }
    }
    Ok(last)
}

fn assignments(clean: &[char], name: &[char], before: usize, low: usize) -> Vec<(usize, Text)> {
    let window = slice(clean, low, before);
    let r = re(&format!(r"(?<![\w.>]){}\s*=(?!=)\s*([^;{{}}]+?)\s*;", esc(name)));
    finditer(&r, window, 0, window.len())
        .iter()
        .map(|h| (low + h[1].unwrap(), strip(grp(window, h, 1).unwrap()).to_vec()))
        .collect()
}

fn held(clean: &[char], name: &[char], before: usize, low: usize, depth: usize) -> Result<Option<i128>, ()> {
    let direct = literal_of(clean, name, before, low)?;
    let sets = assignments(clean, name, before, low);
    let window = slice(clean, low, before);
    let declared = re(&format!(r"\b{TYPE}\s+{}\s*=\s*({NUMBER})\s*;", esc(name))).search(window, 0);
    if let Some(l) = sets.last() {
        if !l.1.is_empty() && fullmatch(&[&cs(NUMBER)], 0, &l.1).is_some() {
            return Ok(Some(value(&l.1).ok_or(())?));
        }
        if depth == 0 && fullmatch(&[&cs(IDENT)], 0, &l.1).is_some() {
            return held(clean, &l.1, before, low, 1);
        }
    }
    if sets.is_empty() {
        if let Some(d) = declared {
            return Ok(Some(value(grp(window, &d, 1).unwrap()).ok_or(())?));
        }
        if let Some(d) = direct {
            return Ok(Some(d.0));
        }
    }
    Ok(None)
}

fn run(source: &[char], name: &[char]) -> Result<Vec<(String, Text)>, ()> {
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    let clean = &part.clean;
    let (low, high) = (part.opening + 1, part.end - 1);
    let mut result: Vec<(String, Text)> = vec![];
    let window = slice(clean, low, high);
    for branch in finditer(&re(r"\bif\s*\("), window, 0, window.len()) {
        let start = low + branch[0].unwrap();
        let Some(end_condition) = close_paren(clean, low + branch[1].unwrap() - 1) else { continue };
        let Some(opening) = re(r"\s*\{").match_at(slice_from(clean, end_condition), 0) else { continue };
        let brace = end_condition + opening[1].unwrap() - 1;
        let Some(brace_end) = close(clean, brace, '{', '}') else { continue };
        let body = slice(clean, brace + 1, brace_end - 1);
        let pat = cs(&format!(r"\s*({IDENT})\s*=\s*({IDENT})\s*;\s*"));
        let Some(copy) = fullmatch(&[&pat], 0, body) else { continue };
        if re(r"\s*else\b").match_at(slice_from(clean, brace_end), 0).is_some() {
            continue;
        }
        let (target, source_name) = (grp(body, &copy, 1).unwrap().to_vec(), grp(body, &copy, 2).unwrap().to_vec());
        if target == source_name {
            continue;
        }
        let Some(literal_b) = literal_of(clean, &source_name, start, low)? else { continue };
        if held(clean, &target, start, low, 0)? != Some(literal_b.0) {
            continue;
        }
        let init = literal_b.1;
        if re(&format!(r"(?<![\w.>]){}\b", esc(&source_name))).search(slice(clean, init.1, start), 0).is_some() {
            continue;
        }
        if re(&format!(r"(?&)\s*{}\b|\bvolatile\b", esc(&source_name))).search(slice(clean, low, high), 0).is_some() {
            continue;
        }
        let val = slice(source, init.0, init.1);
        let eq = val.iter().position(|&c| c == '=').unwrap();
        let num = re(NUMBER).search(&val[eq..], 0).unwrap();
        let number = val[eq + num[0].unwrap()..eq + num[1].unwrap()].to_vec();
        let before = slice(source, 0, start);
        let ind = blank_tail(before);
        let indent = before[ind[0].unwrap()..ind[1].unwrap()].to_vec();
        let step = if indent.contains(&'\t') { cs("\t") } else { cs("    ") };
        let mut arm = indent.clone();
        for p in [&step, &source_name, &cs(" = "), &number, &cs(";\n")] {
            arm.extend_from_slice(p);
        }
        let mut replaced = cs("if (");
        replaced.extend_from_slice(slice(source, low + branch[1].unwrap(), end_condition - 1));
        replaced.extend(cs(") {\n"));
        replaced.extend_from_slice(&arm);
        for p in [&indent, &step, &target, &cs(" = "), &source_name, &cs(";\n"), &indent, &cs("} else {\n")] {
            replaced.extend_from_slice(p);
        }
        replaced.extend_from_slice(&arm);
        replaced.extend_from_slice(&indent);
        replaced.push('}');
        let mut edits: Vec<(usize, usize, Text)> = vec![(start, brace_end, replaced)];
        if init.2 {
            let head: &[char] = &val[..eq];
            let mut t = super::wave3_m_util::rstrip(head).to_vec();
            t.push(';');
            edits.push((init.0, init.1, t));
        } else {
            let line_start = (rfind_char(source, '\n', init.0) + 1) as usize;
            if strip(slice(source, line_start, init.0)).is_empty() {
                let tail = slice(source, init.1, init.1 + 1);
                edits.push((line_start, init.1 + (tail == ['\n']) as usize, vec![]));
            } else {
                edits.push((init.0, init.1, vec![]));
            }
        }
        edits.sort_by(|a, b| b.cmp(a));
        let mut text = source.to_vec();
        for (s, e, r) in edits {
            let mut n = slice(&text, 0, s).to_vec();
            n.extend_from_slice(&r);
            n.extend_from_slice(slice_from(&text, e));
            text = n;
        }
        if text != source {
            result.push((FAMILY.to_string(), text));
        }
    }
    result.truncate(LIMIT);
    Ok(result)
}

/// `variants(source, name)`; `None` for a literal that overflows an `i128`.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    run(source, name).ok()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "constant_copy_arm_assign.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            None => "ni".to_string(),
            Some(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
        }),
        _ => None,
    }
}
