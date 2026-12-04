//! preheader_run_order.py: the setup statements right before a loop, in every other order. Complete.
use super::integer_repair_support::{view, IDENT, NUMBER};
use super::line_scan::lines;
use super::pattern_repairs::{re, slice};
use super::wave3_m_util::grp;
use super::cs;

type Text = Vec<char>;

const FAMILY: &str = "preheader_run_order";
const LIMIT: usize = 24;

/// Next lexicographic permutation (`itertools.permutations` order over sorted indices).
fn next_perm(p: &mut [usize]) -> bool {
    if p.len() < 2 {
        return false;
    }
    let mut i = p.len() - 1;
    while i > 0 && p[i - 1] >= p[i] {
        i -= 1;
    }
    if i == 0 {
        return false;
    }
    let mut j = p.len() - 1;
    while p[j] <= p[i - 1] {
        j -= 1;
    }
    p.swap(i - 1, j);
    p[i..].reverse();
    true
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let body = lines(&part, source);
    let simple = re(&format!(
        r"(?:([ \t]*)(?:/\*__repair_loop_weight\*/)?(?:do \{{ )?({IDENT}) = (&?{IDENT}|-?{NUMBER}); ?(?:\}} while \(0\);)?[ \t]*$)\Z"
    ));
    let do_line = re(r"[ \t]*do\s*\{[ \t]*$");
    let mut result: Vec<(String, Text)> = vec![];
    for (index, line) in body.iter().enumerate() {
        if do_line.match_at(&line.text, 0).is_none() {
            continue;
        }
        let ind: Text = line.text.iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect();
        // (line index, lhs, rhs)
        let mut run: Vec<(usize, Text, Text)> = vec![];
        for back in (0..index).rev() {
            let src = &body[back].source;
            let Some(hit) = simple.match_at(src, 0) else { break };
            if grp(src, &hit, 1).unwrap() != &ind[..] {
                break;
            }
            run.insert(0, (back, grp(src, &hit, 2).unwrap().to_vec(), grp(src, &hit, 3).unwrap().to_vec()));
        }
        if run.len() > 5 {
            run.drain(..run.len() - 5);
        }
        if run.len() < 2 {
            continue;
        }
        let lhs: Vec<&Text> = run.iter().map(|r| &r.1).collect();
        let rhs: Vec<Text> = run.iter().map(|r| if r.2.first() == Some(&'&') { r.2[1..].to_vec() } else { r.2.clone() }).collect();
        let mut uniq = lhs.clone();
        uniq.sort();
        uniq.dedup();
        if uniq.len() != lhs.len() || rhs.iter().any(|r| lhs.contains(&r)) {
            continue;
        }
        let original: Vec<Text> = run
            .iter()
            .map(|r| {
                let mut t = body[r.0].source.clone();
                t.push('\n');
                t
            })
            .collect();
        let (start, end) = (body[run[0].0].start, body[run[run.len() - 1].0].end);
        let joined: Text = original.concat();
        if slice(source, start, end) != &joined[..] {
            continue;
        }
        let mut order: Vec<usize> = (0..run.len()).collect();
        while next_perm(&mut order) {
            let mut t = source[..start].to_vec();
            for &i in &order {
                t.extend_from_slice(&original[i]);
            }
            t.extend_from_slice(&source[end..]);
            result.push((FAMILY.to_string(), t));
            if result.len() >= LIMIT {
                return result;
            }
        }
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "preheader_run_order.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
