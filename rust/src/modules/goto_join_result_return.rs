//! goto_join_result_return.py: m2c's shared result jumped into from an earlier arm, written as `else if` with an early return.
//! `Err(())` (the dispatch answers `ni`): the preset's constant is one Python's `int(.., 0)` rejects (`012`).
use super::csource::{blank, find, strip};
use super::integer_repair_support::{edit, view, INTEGER, IDENT, NUMBER};
use super::pattern_repairs::{close, finditer, negate, re, re_m};
use super::wave3_m_util::{fullmatch, grp, int0};
use super::cs;
use crate::scan::py_isspace;

const FAMILY: &str = "goto_join_result_return";
type Text = Vec<char>;
type Block = (usize, usize, usize, usize);

fn tx(t: &[char]) -> String {
    t.iter().collect()
}

fn rstrip_len(t: &[char]) -> usize {
    let mut e = t.len();
    while e > 0 && py_isspace(t[e - 1]) {
        e -= 1;
    }
    e
}

/// `_if_block(clean, match)`.
fn if_block(clean: &[char], end_of_if: usize) -> Option<Block> {
    let opening = end_of_if - 1;
    let closing = close(clean, opening, '(', ')')?;
    let brace = re(r"\s*\{").match_at(clean, closing)?;
    let end = close(clean, brace[1].unwrap() - 1, '{', '}')?;
    Some((opening, closing, brace[1].unwrap() - 1, end))
}

/// `_declared(clean, span_start, end, ident)`.
fn declared(clean: &[char], span_start: usize, end: usize, ident: &[char]) -> Option<String> {
    let rx = re(&format!(r"(?<![\w.>])({INTEGER})\s+{}\s*(?=[;,)=])", tx(ident)));
    let seg = &clean[span_start.min(clean.len())..end.min(clean.len())];
    let hits = rx.find_all(seg);
    if hits.len() == 1 {
        let g = &seg[hits[0][2].unwrap()..hits[0][3].unwrap()];
        Some(g.split(|&c| py_isspace(c)).filter(|w| !w.is_empty()).map(tx).collect::<Vec<_>>().join(" "))
    } else {
        None
    }
}

fn indent_of(source: &[char], at: usize) -> Text {
    let line = (0..at).rev().find(|&i| source[i] == '\n').map_or(0, |i| i + 1);
    source[line..at].iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect()
}

fn rfind_nl(source: &[char], at: usize) -> usize {
    (0..at.min(source.len())).rev().find(|&i| source[i] == '\n').map_or(0, |i| i + 1)
}

/// `source.find('\n', from) + 1` (0 when absent).
fn find_nl_plus(source: &[char], from: usize) -> usize {
    (from..source.len()).find(|&i| source[i] == '\n').map_or(0, |i| i + 1)
}

fn only_space(t: &[char]) -> bool {
    t.iter().all(|&c| py_isspace(c))
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Result<Vec<(Text, Text)>, ()> {
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    if !tx(part.body()).contains("goto") {
        return Ok(vec![]);
    }
    let (clean, opening, end) = (&part.clean, part.opening, part.end);
    let start = find(source, name).unwrap().0;
    let if_rx = re(r"(?<![\w.>])if\s*\(");
    let mut ifs: Vec<(usize, Block)> = vec![];
    for m in finditer(&if_rx, clean, opening + 1, end) {
        if let Some(b) = if_block(clean, m[1].unwrap()) {
            ifs.push((m[0].unwrap(), b));
        }
    }
    let join_rx = re(&format!(r"\s*(?P<result>{IDENT})\s*=\s*(?P<value>{IDENT}|{NUMBER})\s*;\s*(?=if\s*\()"));
    let (gr, gv) = (join_rx.names["result"], join_rx.names["value"]);
    let else_rx = re(r"\s*else\b");
    let label_rx = re(&format!(
        r"(?<=[;{{}}])\s*(?P<label>{IDENT})\s*:(?!:)\s*(?P<result>{IDENT})\s*=\s*(?P<value>{IDENT}|{NUMBER})\s*;\s*\Z"
    ));
    let (gl, glr, glv) = (label_rx.names["label"], label_rx.names["result"], label_rx.names["value"]);
    let mut result = vec![];
    for join in finditer(&join_rx, clean, opening + 1, end) {
        let (js, je) = (join[0].unwrap(), join[1].unwrap());
        let pre = &clean[..js];
        if pre[..rstrip_len(pre)].last() != Some(&'}') {
            continue;
        }
        let Some(outer) = ifs.iter().find(|(at, _)| *at == je).map(|x| x.1) else { continue };
        let (_, outer_cond_end, outer_open, outer_end) = outer;
        let v = grp(clean, &join, gr).unwrap().to_vec();
        let r = grp(clean, &join, gv).unwrap().to_vec();
        let vs = tx(&v);
        if else_rx.match_at(clean, outer_end).is_some()
            || fullmatch(&[&cs(&format!(r"\s*return\s+{vs}\s*;\s*\}}\s*"))], 0, &clean[outer_end..end]).is_none()
        {
            continue;
        }
        let Some(&(inner_at, inner)) = ifs.iter().rev().find(|(at, b)| {
            outer_open < *at && *at < outer_end && fullmatch(&[&cs(r"\s*\}")], 0, &clean[b.3..outer_end]).is_some()
        }) else { continue };
        let lab_hi = inner.3 - 1;
        let Some(labelled) = finditer(&label_rx, clean, inner.2 + 1, lab_hi).into_iter().next() else { continue };
        if grp(clean, &labelled, glr).unwrap() != &v[..] || grp(clean, &labelled, glv).unwrap() != &r[..] {
            continue;
        }
        let label = tx(grp(clean, &labelled, gl).unwrap());
        // the guards
        let mut guards: Vec<(usize, Block, usize, usize)> = vec![];
        let mut at = rstrip_len(&clean[..js]);
        loop {
            let Some(&(head, guard)) = ifs.iter().find(|(_, b)| b.3 == at) else { break };
            let seg = &clean[guard.2..guard.3];
            let jump = re(&format!(r"(?<=[;{{}}])\s*goto\s+{label}\s*;\s*\}}\Z")).search(seg, 0);
            let Some(jump) = jump else { break };
            if re(r"\belse\s*\Z").search(&clean[..head], 0).is_some() {
                break;
            }
            guards.push((head, guard, guard.2 + jump[0].unwrap(), guard.2 + jump[1].unwrap() - 1));
            at = rstrip_len(&clean[..head]);
        }
        guards.reverse();
        let label_count = re(&format!(r"\b{label}\b")).find_all(part.body()).len();
        if guards.is_empty() || label_count != guards.len() + 1 {
            continue;
        }
        let sets = re(&format!(r"(?<![\w.>]){vs}\s*=\s*(?P<constant>-?{NUMBER})\s*;"));
        let gc = sets.names["constant"];
        let seg = &clean[outer_open..inner_at];
        let sets: Vec<_> = sets.find_all(seg);
        let kind = declared(clean, start, end, &v);
        let nv = re(&format!(r"(?<![\w.>]){vs}\b")).find_all(&clean[start..end]).len();
        let Some(kind) = kind else { continue };
        if sets.len() != 1 || nv != 5 {
            continue;
        }
        let constant = seg[sets[0][2 * gc].unwrap()..sets[0][2 * gc + 1].unwrap()].to_vec();
        let digits: Text = {
            let mut d: Text = constant.iter().skip_while(|&&c| c == '-').copied().collect();
            while d.last().map_or(false, |c| "uUlL".contains(*c)) {
                d.pop();
            }
            d
        };
        let value = int0(&digits)?;
        if !matches!(value, Some(x) if x <= 0x7F) || constant.first() == Some(&'-') {
            continue;
        }
        let (set_at, set_end) = (outer_open + sets[0][0].unwrap(), outer_open + sets[0][1].unwrap());
        let mid = &clean[outer_open + 1..set_at];
        if mid.iter().filter(|&&c| c == '{').count() != mid.iter().filter(|&&c| c == '}').count() {
            continue;
        }
        let before = &clean[..set_at];
        if before[..rstrip_len(before)].last().map_or(false, |c| !";{}".contains(*c)) {
            continue;
        }
        if fullmatch(&[&cs(NUMBER)], 0, &r).is_none() {
            let rs = tx(&r);
            let mut conditions = clean[outer.0..outer_cond_end].to_vec();
            conditions.extend_from_slice(&clean[inner.0..inner.1]);
            let writes = format!(r"(?:\+\+|--|&)\s*{rs}\b|(?<![\w.>]){rs}\s*(?:\+\+|--|(?:[-+*/%&|^]|<<|>>)?=(?!=))");
            if declared(clean, start, end, &r).as_deref() != Some(kind.as_str())
                || re(&format!(r"(?<![&\w])&\s*{rs}\b")).search(part.body(), 0).is_some()
                || re(&writes).search(&conditions, 0).is_some()
            {
                continue;
            }
        }
        let condition = strip(&source[inner.0 + 1..inner.1 - 1]).to_vec();
        let inverse = match negate(&condition) {
            Some(t) if !t.is_empty() => t,
            _ => {
                let mut o = cs("!(");
                o.extend_from_slice(&condition);
                o.push(')');
                o
            }
        };
        let inner_indent = tx(&indent_of(source, inner_at));
        let mut edits: Vec<(usize, usize, Text)> = vec![];
        for (index, (_, guard, jump_start, _)) in guards.iter().enumerate() {
            let word = (*jump_start..clean.len()).find(|&i| clean[i..].starts_with(&cs("goto"))).unwrap();
            let semicolon = (word..clean.len()).find(|&i| clean[i] == ';').unwrap() + 1;
            let line = rfind_nl(source, word);
            let stop = find_nl_plus(source, semicolon);
            let alone = only_space(&source[line..word]) && only_space(&source[semicolon.min(stop.max(semicolon))..stop.max(semicolon)]);
            edits.push(if alone { (line, stop, vec![]) } else { (word, semicolon, vec![]) });
            if index + 1 < guards.len() {
                edits.push((guard.3, guards[index + 1].0, cs(" else ")));
            }
        }
        edits.push((guards.last().unwrap().1 .3, je, cs(" else ")));
        let line = rfind_nl(source, set_at);
        let stop = find_nl_plus(source, set_end);
        let alone = only_space(&source[line..set_at]) && only_space(&source[set_end..stop.max(set_end)]);
        edits.push(if alone { (line, stop, vec![]) } else { (set_at, set_end, vec![]) });
        let mut inv = cs("(");
        inv.extend(inverse);
        inv.push(')');
        edits.push((inner.0, inner.1, inv));
        edits.push((inner.2, inner.3, cs(&format!("{{\n{inner_indent}    return {};\n{inner_indent}}}", tx(&constant)))));
        let tail = re(&format!(r"return\s+{vs}\s*;"));
        let tail_hit = finditer(&tail, clean, outer_end, end).into_iter().next().unwrap();
        edits.push((tail_hit[0].unwrap(), tail_hit[1].unwrap(), cs(&format!("return {};", tx(&r)))));
        let decl = re_m(&format!(r"^[ \t]*{INTEGER}\s+{vs}\s*;[ \t]*\n")).search(&clean[opening..end], 0);
        if let Some(d) = decl {
            edits.push((opening + d[0].unwrap(), opening + d[1].unwrap(), vec![]));
        }
        let text = edit(source, &edits);
        let b = blank(&text);
        if b.iter().filter(|&&c| c == '{').count() == b.iter().filter(|&&c| c == '}').count() {
            result.push((cs(FAMILY), text));
        }
    }
    Ok(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "goto_join_result_return.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Ok(v) => list(&v, |(f, t)| tuple(&[s(f), s(t)])),
            Err(()) => "ni".to_string(),
        }),
        _ => None,
    }
}
