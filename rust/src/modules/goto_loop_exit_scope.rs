//! goto_loop_exit_scope.py: a backward-`goto` loop's pointer step moved into the body and the loop wrapped in
//! `do { } while (0)`. Complete for every argument (`variants(source, name)`).
use super::csource::{blank, find};
use super::pattern_repairs::{close, re, re_m, splice, IDENT};
use super::wave3_m_util::{find_ch, finditer, grp, lstrip, rstrip, strip};
use super::cs;
use crate::scan::py_isspace;

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;

const FAMILY: &str = "goto_loop_exit_scope";
const LIMIT: usize = 24;

struct Loop {
    label: Text,
    start: usize,
    cond: (usize, usize),
    block: (usize, usize),
    end: usize,
    indent: Text,
}

fn t(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

fn ends_with(x: &[char], p: &str) -> bool {
    let p = cs(p);
    x.len() >= p.len() && x[x.len() - p.len()..] == p[..]
}

fn split_ws(x: &[char]) -> Vec<&[char]> {
    x.split(|&c| py_isspace(c)).filter(|p| !p.is_empty()).collect()
}

fn sl(x: &[char], a: usize, b: usize) -> &[char] {
    let b = b.min(x.len());
    if a >= b { &[] } else { &x[a..b] }
}

fn apply(source: &[char], edits: &[(usize, usize, Text)]) -> Text {
    let mut e = edits.to_vec();
    e.sort();
    e.reverse();
    splice(source.to_vec(), &e)
}

/// `_loops(source, name, strict)`: (clean, opening, end, loops).
fn loops(source: &[char], name: &[char], strict: bool) -> Option<(Text, usize, usize, Vec<Loop>)> {
    let span = find(source, name)?;
    let clean = blank(source);
    let opening = find_ch(&clean, '{', span.0, span.1)?;
    let end = close(&clean, opening, '{', '}')?;
    let mut found = vec![];
    let lp = re_m(&format!(r"^([ \t]*)({IDENT}):[ \t]*\n[ \t]*if\s*\("));
    for hit in finditer(&lp, &clean, opening, end) {
        let paren = hit[1].unwrap() - 1;
        let Some(cond_end) = close(&clean, paren, '(', ')') else { continue };
        let Some(brace) = re(r"\s*\{").match_at(&clean, cond_end) else { continue };
        let open_at = brace[1].unwrap() - 1;
        let Some(block_end) = close(&clean, open_at, '{', '}') else { continue };
        let label = grp(&clean, &hit, 2).unwrap().to_vec();
        let l: String = label.iter().collect();
        let tail = if strict { "$" } else { "" };
        if re(&format!(r"goto\s+{l}\s*;\s*\}}{tail}")).search(sl(&clean, open_at, block_end), 0).is_none() {
            continue;
        }
        if re(r"\s*else\b").match_at(sl(&clean, block_end, end), 0).is_some() {
            continue;
        }
        let region = sl(&clean, opening, end);
        let bad = re(&format!(r"(?<![\w.>]){l}\b")).find_all(region).iter().any(|m| {
            let p = opening + m[0].unwrap();
            !(hit[0].unwrap() <= p && p < block_end)
        });
        if bad {
            continue;
        }
        found.push(Loop {
            label,
            start: hit[0].unwrap(),
            cond: (paren, cond_end),
            block: (open_at, block_end),
            end: block_end,
            indent: grp(&clean, &hit, 1).unwrap().to_vec(),
        });
    }
    Some((clean, opening, end, found))
}

/// `_collapse_guards(source, name)`.
fn collapse_guards(source: &[char], name: &[char]) -> Text {
    let Some((clean, _o, _e, ls)) = loops(source, name, false) else { return source.to_vec() };
    let mut edits: Vec<(usize, usize, Text)> = vec![];
    let guard = re_m(r"^([ \t]*)if\s*\(");
    let side = re(r"[^=!<>]=[^=]|\+\+|--|\w\s*\(");
    for l in &ls {
        let inner = sl(&clean, l.block.0 + 1, l.block.1 - 1);
        let Some(hit) = guard.find_all(inner).into_iter().last() else { continue };
        let paren = l.block.0 + 1 + hit[1].unwrap() - 1;
        let Some(cond_end) = close(&clean, paren, '(', ')') else { continue };
        let Some(then_open) = re(r"\s*\{").match_at(&clean, cond_end) else { continue };
        let Some(then_end) = close(&clean, then_open[1].unwrap() - 1, '{', '}') else { continue };
        let Some(else_open) = re(r"\s*else\s*\{").match_at(&clean, then_end) else { continue };
        let Some(else_end) = close(&clean, else_open[1].unwrap() - 1, '{', '}') else { continue };
        if else_end != l.block.1 - 1 && !strip(sl(&clean, else_end, l.block.1 - 1)).is_empty() {
            continue;
        }
        let condition = sl(&clean, paren + 1, cond_end - 1);
        let then_text = sl(source, then_open[1].unwrap(), then_end - 1);
        let else_text = sl(source, else_open[1].unwrap(), else_end - 1);
        if split_ws(then_text) != split_ws(else_text)
            || side.search(condition, 0).is_some()
            || !then_text.windows(4).any(|w| *w == cs("goto")[..])
        {
            continue;
        }
        let trimmed = {
            let mut a = 0;
            let mut b = then_text.len();
            while a < b && then_text[a] == '\n' {
                a += 1;
            }
            while a < b && then_text[b - 1] == '\n' {
                b -= 1;
            }
            rstrip(&then_text[a..b]).to_vec()
        };
        edits.push((l.block.0 + 1 + hit[0].unwrap(), else_end, trimmed));
    }
    if edits.is_empty() { source.to_vec() } else { apply(source, &edits) }
}

fn wrapped(clean: &[char], l: &Loop) -> bool {
    let before = rstrip(sl(clean, 0, l.start));
    ends_with(before, "do {") && re(r"\s*\}\s*while\s*\(\s*0\s*\)\s*;").match_at(sl(clean, l.end, clean.len()), 0).is_some()
}

fn step_edit(clean: &[char], end: usize, l: &Loop) -> Option<Vec<(usize, usize, Text)>> {
    let cond = sl(clean, l.cond.0 + 1, l.cond.1 - 1);
    let steps: Vec<Caps> = re(&format!(r"\*\s*\(\s*({IDENT})\s*(--|\+\+)\s*\)|\*\s*({IDENT})\s*(--|\+\+)")).find_all(cond);
    if steps.len() != 1 {
        return None;
    }
    let step = &steps[0];
    let pointer = grp(cond, step, 1).or_else(|| grp(cond, step, 3)).unwrap().to_vec();
    let sign = grp(cond, step, 2).or_else(|| grp(cond, step, 4)).unwrap().to_vec();
    let p: String = pointer.iter().collect();
    let word = re(&format!(r"(?<![\w.>]){p}\b"));
    if word.find_all(cond).len() != 1 {
        return None;
    }
    let region = sl(clean, l.end, end - 1);
    // the region is a slice, so lookbehind sees only its own text, as in Python
    if let Some(nxt) = word.find_all(region).first() {
        let nend = l.end + nxt[1].unwrap();
        if re(r"\s*=(?!=)").match_at(sl(clean, nend, end), 0).is_none() {
            return None;
        }
        let stmt_end = find_ch(clean, ';', nend, clean.len())?;
        if word.search(sl(clean, nend, stmt_end), 0).is_some() {
            return None;
        }
    }
    let at = l.cond.0 + 1;
    let indent = t(&[&l.indent, &cs("  ")]);
    let mut r = cs("*");
    r.extend_from_slice(&pointer);
    Some(vec![
        (at + step[0].unwrap(), at + step[1].unwrap(), r),
        (l.block.0 + 1, l.block.0 + 1, t(&[&cs("\n"), &indent, &pointer, &sign, &cs(";")])),
    ])
}

fn wrap_edit(l: &Loop) -> Vec<(usize, usize, Text)> {
    vec![
        (l.start, l.start, t(&[&l.indent, &cs("do {\n")])),
        (l.end, l.end, t(&[&cs("\n"), &l.indent, &cs("} while (0);")])),
    ]
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let source = collapse_guards(source, name);
    let Some((clean, _opening, end, ls)) = loops(&source, name, true) else { return vec![] };
    if ls.is_empty() {
        return vec![];
    }
    let steps: Vec<Vec<(usize, usize, Text)>> = ls.iter().map(|l| step_edit(&clean, end, l).unwrap_or_default()).collect();
    let wraps: Vec<Vec<(usize, usize, Text)>> =
        ls.iter().map(|l| if wrapped(&clean, l) { vec![] } else { wrap_edit(l) }).collect();
    let mut out: Vec<Text> = vec![];
    let mut add = |edits: Vec<(usize, usize, Text)>| {
        if edits.is_empty() {
            return;
        }
        let text = apply(&source, &edits);
        if text != source && out.iter().all(|o| *o != text) {
            out.push(text);
        }
    };
    let every_step: Vec<_> = steps.iter().flatten().cloned().collect();
    let every_wrap: Vec<_> = wraps.iter().flatten().cloned().collect();
    add([every_step.clone(), every_wrap.clone()].concat());
    for i in 0..ls.len() {
        add([steps[i].clone(), wraps[i].clone()].concat());
    }
    for i in 0..ls.len() {
        add(steps[i].clone());
        add(wraps[i].clone());
    }
    add(every_step);
    add(every_wrap);
    out.into_iter().take(LIMIT).map(|x| (cs(FAMILY), x)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let _ = lstrip(&[]);
    match name {
        "goto_loop_exit_scope.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
