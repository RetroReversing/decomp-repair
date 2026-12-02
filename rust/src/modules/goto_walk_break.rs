//! goto_walk_break.py: m2c's guarded walk that leaves from the middle, written as the `while` with a `break` it was.
//! Complete for every argument.
use super::branch_polarity_repairs::negate_any;
use super::csource::{blank, find, splitlines, strip};
use super::pattern_repairs::{close, close_paren, group, re, slice, slice_from};
use super::{cs, escape};

type Text = Vec<char>;
type Four = (usize, usize, usize, usize);

const FAMILY: &str = "goto_walk_break";
const LIMIT: usize = 8;

fn squash(t: &[char]) -> Text {
    t.iter().copied().filter(|&c| !crate::scan::py_isspace(c)).collect()
}

fn head() -> crate::pyre::Regex {
    re(r"(?<![\w])if\s*(?=\()")
}

/// `_if(clean, at)`.
fn if_at(clean: &[char], at: usize) -> Option<Four> {
    let h = head().match_at(clean, at)?;
    let hend = h[1].unwrap();
    let shut = close_paren(clean, hend).filter(|&s| s != 0)?;
    let b = re(r"\s*\{").match_at(clean, shut)?;
    let bend = b[1].unwrap();
    let end = close(clean, bend - 1, '{', '}').filter(|&e| e != 0)?;
    Some((hend + 1, shut - 1, bend - 1, end))
}

/// `_other(clean, end)`.
fn other(clean: &[char], end: usize) -> Option<(usize, usize)> {
    let f = re(r"\s*else\s*\{").match_at(clean, end)?;
    let stop = close(clean, f[1].unwrap() - 1, '{', '}').filter(|&e| e != 0)?;
    Some((f[1].unwrap() - 1, stop))
}

/// `_again(clean, start, stop, condition, label)`.
fn again(clean: &[char], start: usize, stop: usize, condition: &[char], label: &[char]) -> bool {
    let text = slice(clean, start, stop);
    let at = text.iter().take_while(|&&c| crate::scan::py_isspace(c)).count();
    let Some(found) = if_at(text, at) else { return false };
    if !strip(slice_from(text, found.3)).is_empty() {
        return false;
    }
    let mut goto = cs("goto");
    goto.extend_from_slice(label);
    goto.push(';');
    squash(slice(text, found.0, found.1)) == condition && squash(slice(text, found.2 + 1, found.3 - 1)) == goto
}

fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(span) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let mut result: Vec<(String, Text)> = vec![];
    let hre = head();
    let mut at = span.0;
    let mut advance = false;
    let upto = &clean[..span.1.min(clean.len())];
    let labre = re(r"\s*\{\s*([A-Za-z_]\w*)\s*:(?!:)");
    let special = re(r"[{}:?]|\b(?:goto|break|continue|case|default|if|for|while|do|switch)\b");
    let mut hits = vec![];
    while let Some(c) = hre.search_from(upto, at, advance) {
        advance = c[1] == c[0];
        at = c[1].unwrap();
        hits.push(c);
    }
    for hit in hits {
        let hstart = hit[0].unwrap();
        let Some(outer) = if_at(&clean, hstart) else { continue };
        if re(r"\s*else\b").match_at(slice_from(&clean, outer.3), 0).is_some() || re(r"\belse\s*$").search(&clean[..hstart], 0).is_some() {
            continue;
        }
        let Some(labelled) = labre.match_at(&clean, outer.2) else { continue };
        let label = group(&clean, &labelled, 1).to_vec();
        let lend = labelled[1].unwrap();
        let goto_n = re(&format!(r"\bgoto\s+{}\b", st(&escape(&label)))).find_all(slice(&clean, span.0, span.1)).len();
        if goto_n != 1 {
            continue;
        }
        let Some(test) = hre.search(&clean[..outer.3.min(clean.len())], lend) else { continue };
        let tstart = test[0].unwrap();
        let Some(inner) = if_at(&clean, tstart) else { continue };
        if special.search(&clean[..tstart], lend).is_some() {
            continue;
        }
        let Some(oth) = other(&clean, inner.3) else { continue };
        if !strip(slice(&clean, oth.1, outer.3 - 1)).is_empty() {
            continue;
        }
        let condition = squash(slice(&clean, outer.0, outer.1));
        if re(r"\+\+|--|(?<![=!<>])=(?!=)").search(&condition, 0).is_some() {
            continue;
        }
        let then = (inner.2 + 1, inner.3 - 1);
        let fallback = (oth.0 + 1, oth.1 - 1);
        let asked = slice(source, inner.0, inner.1);
        let (leave, test_text): ((usize, usize), Text) = if again(&clean, then.0, then.1, &condition, &label) {
            (fallback, negate_any(asked).unwrap_or_default())
        } else if again(&clean, fallback.0, fallback.1, &condition, &label) {
            (then, strip(asked).to_vec())
        } else {
            continue;
        };
        if test_text.is_empty()
            || re(r"\b(?:goto|break|continue|case|default)\b|[A-Za-z_]\w*\s*:(?!:)\s").search(slice(&clean, leave.0, leave.1), 0).is_some()
        {
            continue;
        }
        let start = hstart;
        let ls = source[..start.min(source.len())].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
        let line = &source[ls..start];
        let indent: Text = line.iter().copied().take_while(|&c| c == ' ' || c == '\t').collect();
        let mut inside = indent.clone();
        inside.extend(cs("    "));
        let mut deeper = indent.clone();
        deeper.extend(cs("        "));
        let lines_of = |t: &[char], lead: &Text| -> Text {
            let mut out = vec![];
            for l in splitlines(t) {
                let s = strip(l);
                if !s.is_empty() {
                    out.extend_from_slice(lead);
                    out.extend_from_slice(s);
                    out.push('\n');
                }
            }
            out
        };
        let body = lines_of(slice(source, lend, tstart), &inside);
        let left = lines_of(slice(source, leave.0, leave.1), &deeper);
        let mut lp = cs("while (");
        lp.extend_from_slice(slice(source, outer.0, outer.1));
        lp.extend(cs(") {\n"));
        lp.extend(body);
        lp.extend_from_slice(&inside);
        lp.extend(cs("if ("));
        lp.extend(test_text);
        lp.extend(cs(") {\n"));
        lp.extend(left);
        lp.extend_from_slice(&deeper);
        lp.extend(cs("break;\n"));
        lp.extend_from_slice(&inside);
        lp.extend(cs("}\n"));
        lp.extend_from_slice(&indent);
        lp.push('}');
        let mut text = source[..start].to_vec();
        text.extend(lp);
        text.extend_from_slice(slice_from(source, outer.3));
        result.push((FAMILY.to_string(), text));
        if result.len() >= LIMIT {
            break;
        }
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "goto_walk_break.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
