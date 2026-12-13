//! constant_into_reading_arm.py: a literal set before a branch that only the code on one side reads, set at the head of
//! that side.
use super::cs;
use super::integer_repair_support::view;
use super::line_scan::{apply, block_end, block_open, lines, mentions, relaid, Line};
use super::pattern_repairs::{group, re};

const FAMILY: &str = "constant_into_reading_arm";
/// `LIMIT`.
pub const LIMIT: usize = 8;

fn declared_re(name: &[char]) -> crate::pyre::Regex {
    re(&format!(r"(?:(?:(?:unsigned|signed) )?[A-Za-z_]\w*[ \t]+{};)\Z", name.iter().collect::<String>()))
}

/// `_uses(body, name, skip)`: the lines that name `name`, other than its declaration and the line `skip`.
fn uses(body: &[Line], name: &[char], skip: usize) -> Vec<usize> {
    let declared = declared_re(name);
    (0..body.len())
        .filter(|&i| i != skip && mentions(&body[i].text, name) && declared.match_at(body[i].stripped(), 0).is_none())
        .collect()
}

fn local(body: &[Line], name: &[char]) -> bool {
    let declared = declared_re(name);
    let mut text: Vec<char> = vec![];
    for (i, l) in body.iter().enumerate() {
        if i > 0 {
            text.push('\n');
        }
        text.extend_from_slice(&l.text);
    }
    let taken = re(&format!(r"(?&)\s*{}\b(?!\s*(?:\.|->|\[))", name.iter().collect::<String>()));
    body.iter().any(|l| declared.match_at(l.stripped(), 0).is_some()) && taken.search(&text, 0).is_none()
}

fn count(t: &[char], ch: char) -> isize {
    t.iter().filter(|&&c| c == ch).count() as isize
}

/// `_block_limit(body, start)`: the line that closes the block holding `start` (the body's end for the outer block).
fn block_limit(body: &[Line], start: usize) -> usize {
    let mut depth = 0;
    for i in start..body.len() {
        depth += count(&body[i].text, '{') - count(&body[i].text, '}');
        if depth < 0 {
            return i;
        }
    }
    body.len()
}

fn moved(source: &[char], body: &[Line], i: usize, opening: usize) -> Vec<char> {
    let following = &body[opening + 1];
    let mut text = following.indent().to_vec();
    text.extend_from_slice(body[i].stripped());
    text.push('\n');
    apply(source, &[(body[i].start, body[i].end, vec![]), (following.start, following.start, text)])
}

/// `variants(source, name)`: each `V = K;` before an `if` that only one side reads, moved to the head of that side.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let source = relaid(source, name);
    let Some(part) = view(&source, name) else { return vec![] };
    let body = lines(&part, &source);
    let set = re(r"(?:([A-Za-z_]\w*) = -?(?:0[xX][0-9A-Fa-f]+|\d+)[uU]?;)\Z");
    let leaves_re = re(r"(?:return\b[^;]*|goto ([A-Za-z_]\w*));\Z");
    let ends = |t: &[char]| t.last().is_some_and(|c| matches!(c, ';' | '{' | '}' | ':'));
    let mut out = vec![];
    for (i, line) in body.iter().enumerate() {
        let Some(hit) = set.match_at(line.stripped(), 0) else { continue };
        if i + 1 >= body.len() || !body[i + 1].stripped().starts_with(&cs("if (")) {
            continue;
        }
        let value = group(line.stripped(), &hit, 1).to_vec();
        if !local(&body, &value) {
            continue;
        }
        if i > 0 && !ends(body[i - 1].stripped()) {
            continue;
        }
        let test = i + 1;
        let opening = block_open(&body, test);
        let closing = opening.and_then(|o| block_end(&body, o));
        let (Some(opening), Some(closing)) = (opening, closing) else { continue };
        if mentions(&body[test].text, &value) {
            continue;
        }
        let used = uses(&body, &value, i);
        if used.is_empty() {
            continue;
        }
        if closing + 1 < body.len() && body[closing + 1].stripped() == cs("else").as_slice() {
            let other = block_open(&body, closing + 1);
            let end = other.and_then(|o| block_end(&body, o));
            let (Some(other), Some(end)) = (other, end) else { continue };
            for (first, last) in [(opening, closing), (other, end)] {
                if used.iter().all(|&u| first < u && u < last) && first + 1 < last {
                    out.push((cs(FAMILY), moved(&source, &body, i, first)));
                }
            }
            continue;
        }
        if closing + 1 >= body.len() || body[closing + 1].stripped().starts_with(&cs("else")) {
            continue;
        }
        let leaves_text = body[closing - 1].stripped();
        let leaves = leaves_re.match_at(leaves_text, 0);
        let limit = block_limit(&body, closing + 1);
        let Some(leaves) = leaves else { continue };
        if !used.iter().all(|&u| closing < u && u < limit) {
            continue;
        }
        if let (Some(a), Some(b)) = (leaves.get(2).copied().flatten(), leaves.get(3).copied().flatten()) {
            let mut label = leaves_text[a..b].to_vec();
            label.push(':');
            let at: Vec<usize> = (0..body.len()).filter(|&j| body[j].stripped().starts_with(&label)).collect();
            if at.len() != 1 || used.iter().any(|&u| u >= at[0]) {
                continue;
            }
        }
        let following = &body[closing + 1];
        let mut text = following.indent().to_vec();
        text.extend_from_slice(line.stripped());
        text.push('\n');
        out.push((cs(FAMILY), apply(&source, &[(line.start, line.end, vec![]), (following.start, following.start, text)])));
    }
    out.truncate(LIMIT);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "constant_into_reading_arm.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
