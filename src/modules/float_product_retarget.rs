//! float_product_retarget.py: a float product written into the variable it multiplies, written into another float that
//! is free there.
use super::cs;
use super::integer_repair_support::view;
use super::line_scan::{apply, block_end, lines, mentions, Line};
use super::pattern_repairs::{finditer, group, re, re_m, Edit};

const FAMILY: &str = "float_product_retarget";
/// `LIMIT`.
pub const LIMIT: usize = 6;
/// `SPAN`.
pub const SPAN: usize = 14;

fn count(t: &[char], ch: char) -> isize {
    t.iter().filter(|&&c| c == ch).count() as isize
}

fn assigns(text: &[char], name: &[char]) -> bool {
    re(&format!(r"\s*{}\s*(?:[-+*/]|)=(?!=)", name.iter().collect::<String>())).match_at(text, 0).is_some()
}

/// `_enclosing(body, index)`: the `{` line around the line at `index` and its closing line (`None` inside).
fn enclosing(body: &[Line], index: usize) -> Option<(usize, Option<usize>)> {
    let mut depth = 0;
    for i in (0..=index).rev() {
        depth += count(&body[i].text, '}') - count(&body[i].text, '{');
        if depth < 0 {
            return Some((i, block_end(body, i)));
        }
    }
    None
}

/// `_loop_around(body, index)`: (open, close) of the innermost `do { } while` around the line at `index`.
fn loop_around(body: &[Line], index: usize) -> Option<(usize, usize)> {
    let mut probe = index;
    loop {
        let around = enclosing(body, probe)?;
        let end = around.1?;
        if around.0 > 0 && body[around.0 - 1].stripped() == cs("do").as_slice() {
            return Some((around.0, end));
        }
        if around.0 == 0 {
            return None;
        }
        probe = around.0 - 1;
    }
}

/// `variants(source, name)`: the float product written through each other free float local (at most `LIMIT`).
pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let region = &part.clean[..part.end.min(part.clean.len())];
    let floats: Vec<Vec<char>> = finditer(&re_m(r"^[ \t]*(?:f32|float)[ \t]+([A-Za-z_]\w*)[ \t]*;"), region, 0, region.len())
        .iter()
        .map(|m| group(region, m, 1).to_vec())
        .collect();
    if floats.len() < 2 {
        return vec![];
    }
    let body = lines(&part, source);
    let line_re = re(r"([A-Za-z_]\w*)\s*=(?!=)\s*([^;]*);$");
    let callish = re(r"\b\w+\s*\(");
    let mut result = vec![];
    for (index, line) in body.iter().enumerate() {
        let Some(hit) = line_re.match_at(line.stripped(), 0) else { continue };
        let (var, rhs) = (group(line.stripped(), &hit, 1).to_vec(), group(line.stripped(), &hit, 2).to_vec());
        if !floats.contains(&var) || !mentions(&rhs, &var) || callish.search(&rhs, 0).is_none() || !rhs.contains(&'*') {
            continue;
        }
        let (Some(around), Some(lp)) = (enclosing(&body, index), loop_around(&body, index)) else { continue };
        let Some(around_end) = around.1 else { continue };
        let end = (index + 1..around_end).find(|&k| assigns(body[k].stripped(), &var)).unwrap_or(around_end);
        if end - index > SPAN {
            continue;
        }
        let first = body[lp.0..=lp.1].iter().map(|b| b.stripped()).find(|t| mentions(t, &var)).unwrap();
        if !assigns(first, &var) {
            continue;
        }
        let eq = first.iter().position(|&c| c == '=').unwrap();
        if mentions(&first[eq + 1..], &var) && first != line.stripped() {
            continue;
        }
        if (end..lp.1 + 1).any(|k| k >= around_end && k != index && mentions(body[k].stripped(), &var)) {
            continue;
        }
        if let Some(after_var) = (lp.1 + 1..body.len()).find(|&k| mentions(body[k].stripped(), &var)) {
            if !assigns(body[after_var].stripped(), &var) {
                continue;
            }
        }
        let mut inside: Vec<char> = vec![];
        for (n, b) in body[lp.0..=lp.1].iter().enumerate() {
            if n > 0 {
                inside.push(' ');
            }
            inside.extend_from_slice(b.stripped());
        }
        let var_re = re(&format!(r"(?<![\w.>]){}\b", var.iter().collect::<String>()));
        for other in &floats {
            if *other == var || mentions(&inside, other) {
                continue;
            }
            if let Some(after) = (lp.1 + 1..body.len()).find(|&k| mentions(body[k].stripped(), other)) {
                if !assigns(body[after].stripped(), other) {
                    continue;
                }
            }
            let mut edits: Vec<Edit> = vec![];
            for k in index..end {
                for f in var_re.find_all(&body[k].text) {
                    let (a, b) = (f[0].unwrap(), f[1].unwrap());
                    if k == index && a > body[k].text.iter().position(|&c| c == '=').unwrap() {
                        continue;
                    }
                    edits.push((body[k].start + a, body[k].start + b, other.clone()));
                }
            }
            if !edits.is_empty() {
                result.push((cs(FAMILY), apply(source, &edits)));
            }
        }
    }
    result.truncate(LIMIT);
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "float_product_retarget.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
