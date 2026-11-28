//! dead_narrow_counter.py: a narrow local counted in an empty arm inside a loop (and the dead-loop-length variant).
//! Complete for every argument (no keep-Python domain).
use super::csource::{blank, find};
use super::pattern_repairs::{close, finditer, slice, slice_from};
use super::wave10_p_util::*;

const FAMILY: &str = "dead_narrow_counter";
const LENGTH: &str = "dead_loop_length";
const NAME: &str = "dead_count";
const LIMIT: isize = 12;
const LENGTH_LIMIT: usize = 30;
const COUNTS: [usize; 5] = [4, 3, 5, 6, 2];

type Out = Vec<(String, Text)>;

/// `_loop_bodies(clean, opening, end)`: `(brace, closing)` of every loop body in the function.
fn loop_bodies(clean: &[char], opening: usize, end: usize) -> Vec<(usize, usize)> {
    let loop_rx = rxf(r"\b(?:for|while)\s*\(|\bdo\s*\{", 0);
    let rest_rx = rxf(r"\s*\{", 0);
    let mut bodies = vec![];
    for m in finditer(&loop_rx, clean, opening, end) {
        let (ms, me) = (m[0].unwrap(), m[1].unwrap());
        let brace = if clean[ms] == 'd' && clean.get(ms + 1) == Some(&'o') {
            me - 1
        } else {
            let Some(stop) = close(clean, me - 1, '(', ')') else { continue };
            let Some(rest) = rest_rx.match_at(slice(clean, stop, end), 0) else { continue };
            stop + rest[1].unwrap() - 1
        };
        if let Some(last) = close(clean, brace, '{', '}') {
            bodies.push((brace, last));
        }
    }
    bodies
}

/// `_fresh(clean, base)`.
fn fresh(clean: &[char], base: &str) -> String {
    let taken: Vec<String> = rxf(&format!(r"\b{base}\d*\b"), 0).find_all(clean).iter().map(|m| st(&clean[m[0].unwrap()..m[1].unwrap()])).collect();
    if !taken.iter().any(|t| t == base) {
        return base.to_string();
    }
    let mut k = 2;
    while taken.contains(&format!("{base}{k}")) {
        k += 1;
    }
    format!("{base}{k}")
}

/// `_plain_arms(clean, lo, hi)`: closing braces of the `if (...) { ... }` blocks without an `else`, those that jump out last.
fn plain_arms(clean: &[char], lo: usize, hi: usize) -> Vec<usize> {
    let if_rx = rxf(r"\bif\s*\(", 0);
    let brace_rx = rxf(r"\s*\{", 0);
    let else_rx = rxf(r"\s*else\b", 0);
    let jump = rxf(r"\b(?:continue|break|return|goto)\b", 0);
    let mut arms: Vec<(bool, usize)> = vec![];
    for m in finditer(&if_rx, clean, lo, hi) {
        let Some(stop) = close(clean, m[1].unwrap() - 1, '(', ')') else { continue };
        let Some(brace) = brace_rx.match_at(slice(clean, stop, hi), 0) else { continue };
        let start = stop + brace[1].unwrap() - 1;
        let Some(last) = close(clean, start, '{', '}') else { continue };
        if else_rx.match_at(slice(clean, last, hi), 0).is_none() {
            arms.push((jump.search(slice(clean, 0, last), start).is_some(), last));
        }
    }
    arms.sort();
    arms.into_iter().map(|(_, l)| l).collect()
}

fn indent_of(source: &[char], at: usize) -> String {
    st(&indent_at(source, line_start(source, at)))
}

fn lengthened(source: &[char], clean: &[char], opening: usize, bodies: &[(usize, usize)]) -> Out {
    let prefix = fresh(clean, NAME);
    let mut result: Out = vec![];
    let call_rx = rxf(r"\b(?!(?:if|for|while|switch|return|sizeof)\b)[A-Za-z_]\w*\s*\(", 0);
    let last_jump = rxf(r"(?:\b(?:continue|break|goto\s+\w+)|\breturn\b[^;{}]*)\s*;\s*$", 0);
    let loops: Vec<(usize, usize)> = bodies.iter().copied().filter(|&(lo, hi)| call_rx.search(slice(clean, 0, hi), lo).is_some()).take(3).collect();
    for (lo, hi) in loops {
        let tail = hi - 1;
        let jump = last_jump.search(slice(clean, lo + 1, tail), 0);
        let mut at = jump.map_or(tail, |j| lo + 1 + j[0].unwrap());
        while at > 0 && matches!(source[at - 1], ' ' | '\t') {
            at -= 1;
        }
        let inner = format!("{}    ", indent_of(source, tail));
        for count in COUNTS {
            let arms = plain_arms(clean, lo + 1, tail);
            let mut options: Vec<Option<usize>> = arms.into_iter().take(2).map(Some).collect();
            options.push(None);
            for arm in options {
                for kind in ["u8", "s16"] {
                    let n = count + arm.is_some() as usize;
                    let names: Vec<String> = (0..n).map(|k| format!("{prefix}_{k}")).collect();
                    let counted: String = names[names.len() - count..].iter().map(|x| format!("{inner}{x}++;\n")).collect();
                    let mut text: Text = [slice(source, 0, at), &tx(&counted)[..], slice_from(source, at)].concat();
                    if let Some(arm) = arm {
                        let pad = indent_of(source, arm - 1);
                        text = [slice(&text, 0, arm), &tx(&format!(" else {{\n{pad}    {}++;\n{pad}}}", names[0]))[..], slice_from(&text, arm)].concat();
                    }
                    let decls: String = names.iter().map(|x| format!("\n    {kind} {x} = 0;")).collect();
                    result.push((LENGTH.to_string(), [slice(&text, 0, opening + 1), &tx(&decls)[..], slice_from(&text, opening + 1)].concat()));
                    if result.len() >= LENGTH_LIMIT {
                        return result;
                    }
                }
            }
        }
    }
    result
}

/// `variants(source, name, limit=12)`.
pub fn variants(source: &[char], name: &[char], limit: isize) -> Out {
    let Some(span) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(opening) = clean[span.0..span.1.min(clean.len())].iter().position(|&c| c == '{').map(|p| p + span.0) else { return vec![] };
    let Some(end) = close(&clean, opening, '{', '}') else { return vec![] };
    let bodies = loop_bodies(&clean, opening + 1, end);
    if bodies.is_empty() {
        return vec![];
    }
    let empty_rx = rxf(r"\{\s*\}", 0);
    let arm_before = rxf(r"(?:\)|\belse)\s*$", 0);
    let sites: Vec<Vec<Option<usize>>> = finditer(&empty_rx, &clean, opening + 1, end)
        .into_iter()
        .filter(|m| {
            let (ms, me) = (m[0].unwrap(), m[1].unwrap());
            bodies.iter().any(|&(lo, hi)| lo < ms && me <= hi) && arm_before.search(slice(&clean, 0, ms), 0).is_some()
        })
        .collect();
    let first = fresh(&clean, NAME);
    let second = fresh(&clean, &format!("{NAME}_b"));
    let mut result: Out = vec![];
    'outer: for m in &sites {
        let (ms, me) = (m[0].unwrap(), m[1].unwrap());
        let ls = line_start(&clean, ms);
        let lead: Text = source[ls..ms.min(source.len())].iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect();
        let outer = st(&lead);
        let indent = format!("{outer}    ");
        let options = [
            (format!("u8 {first} = 0;"), format!("{first} = ({first} + 1) & 7;")),
            (format!("u8 {first} = 0;"), format!("{first}++;")),
            (format!("u8 {first} = 0, {second} = 0;"), format!("{first}++;\n{indent}{second}++;")),
        ];
        for (decl, body) in options {
            let arm = format!("{{\n{indent}{body}\n{outer}}}");
            let text: Text = [slice(source, 0, ms), &tx(&arm)[..], slice_from(source, me)].concat();
            let text: Text = [slice(&text, 0, opening + 1), &tx(&format!("\n    {decl}"))[..], slice_from(&text, opening + 1)].concat();
            result.push((FAMILY.to_string(), text));
            if result.len() as isize >= limit {
                break;
            }
        }
        if result.len() as isize >= limit {
            break 'outer;
        }
    }
    result.extend(lengthened(source, &clean, opening, &bodies));
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "dead_narrow_counter.variants" => {
            let limit = if a.len() > 2 { int(a[2]) } else { LIMIT };
            let r = variants(&text(a[0]), &text(a[1]), limit);
            Some(list(&r, |(f, x)| tuple(&[s(&super::cs(f)), s(x)])))
        }
        _ => None,
    }
}
