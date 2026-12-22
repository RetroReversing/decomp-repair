//! loop_goto_form_repairs.py: a `do`/`while`/`for` loop written as a backward `goto`, so gcc 2.7.2's loop pass leaves it alone.
//! Public Python-named functions: `variants(source, name)`. Statements come from `goto_structure_repairs::Arena`.
use super::csource::{blank, find, strip};
use super::goto_structure_repairs::{indent_of, Arena, Part, St};
use super::pattern_repairs::{close, group, lstrip, re};
use super::wave24a_util::fullmatch;
use crate::scan::top_pieces;
use std::collections::BTreeSet;

type Text = Vec<char>;

const FAMILY: &str = "loop_goto_form";
const SHARED_UPDATE: &str = "loop_shared_update";

fn cs(s: &str) -> Text {
    s.chars().collect()
}
fn s(t: &[char]) -> String {
    t.iter().collect()
}
fn is_kind(k: &str) -> bool {
    matches!(k, "do" | "while" | "for")
}

fn fresh(source: &[char], stem: &str) -> String {
    let mut n = 1;
    while re(&format!(r"\b{stem}{n}\b")).search(source, 0).is_some() {
        n += 1;
    }
    format!("{stem}{n}")
}

/// `_breaks(body)`: the jumps that leave this loop, or `None` for a label or a `case` of its own.
fn breaks(a: &Arena, body: &Part) -> Option<Vec<usize>> {
    let mut found = vec![];
    for (st, nested) in a.walked(&a.lists[body.list]) {
        let x = &a.sts[st];
        if x.kind == "label" || (x.kind == "case" && !nested) {
            return None;
        }
        if x.kind == "jump" && !nested && x.target.is_none() && x.end - x.start >= 5 {
            found.push(st);
        }
    }
    Some(found)
}

fn variant(a: &Arena, source: &[char], clean: &[char], st: usize) -> Option<Option<Text>> {
    let x: &St = &a.sts[st];
    let body = x.body.as_ref()?;
    let Some(jumps) = breaks(a, body) else { return Some(None) };
    let continues = |j: usize| lstrip(strip(&clean[a.sts[j].start..a.sts[j].end])).starts_with(&cs("continue"));
    // In a loop with no step (`while (c)`, `for (i = 0; c;)`) a `continue` goes where the label stands; a `do` goes to
    // its test and a stepping `for` to its step, which the label is not.
    let steps = match (x.kind, x.cond) {
        ("do", _) => true,
        ("for", Some(c)) => top_pieces(&source[c.0..c.1], &[';'], 3).map_or(true, |p| p.len() != 3 || !strip(&p[2]).is_empty()),
        _ => false,
    };
    if steps && jumps.iter().any(|&j| continues(j)) {
        return Some(None);
    }
    let (start, end) = if body.block { (body.open + 1, body.close - 1) } else {
        let f = a.lists[body.list][0];
        (a.sts[f].start, a.sts[f].end)
    };
    let label = fresh(source, "loop_goto_");
    let done = fresh(source, "loop_goto_end_");
    let mut text = source[start..end].to_vec();
    let mut order = jumps.clone();
    order.sort_by_key(|&j| std::cmp::Reverse(a.sts[j].start));
    for j in order {
        let (js, je) = (a.sts[j].start, a.sts[j].end);
        let mut t = text[..js - start].to_vec();
        t.extend(cs(&format!("goto {};", if continues(j) { &label } else { &done })));
        t.extend_from_slice(&text[je - start..]);
        text = t;
    }
    let cond = x.cond?;
    let cond_text = &source[cond.0..cond.1];
    let indent = s(&indent_of(source, x.start));
    // `text.strip('\n').rstrip() + '\n'`
    let mut b = 0;
    let mut e = text.len();
    while b < e && text[b] == '\n' { b += 1; }
    while e > b && text[e - 1] == '\n' { e -= 1; }
    let trimmed = super::pattern_repairs::rstrip(&text[b..e]);
    let mut inner = s(trimmed);
    inner.push('\n');
    if !body.block {
        inner = format!("{indent}    {}\n", s(strip(&text)));
    }
    let tail = if jumps.iter().any(|&j| !continues(j)) { format!("{indent}{done}:;\n") } else { String::new() };
    let out: String;
    if x.kind == "do" {
        out = format!("{label}:\n{indent}{{\n{inner}{indent}}}\n{indent}if ({})\n{indent}{{\n{indent}    goto {label};\n{indent}}}\n{tail}", s(strip(cond_text)));
    } else {
        let mut step = String::new();
        let mut init = String::new();
        let mut c = s(strip(cond_text));
        if x.kind == "for" {
            let pieces = top_pieces(cond_text, &[';'], 3)?;
            if pieces.len() != 3 {
                return Some(None);
            }
            let p: Vec<String> = pieces.iter().map(|p| s(strip(p))).collect();
            init = p[0].clone();
            c = p[1].clone();
            step = p[2].clone();
            if c.is_empty() {
                c = "1".into();
            }
            if !init.is_empty() {
                init = format!("{init};\n{indent}");
            }
            if !step.is_empty() {
                step = format!("{indent}    {step};\n");
            }
        }
        out = format!("{init}{label}:\n{indent}if ({c})\n{indent}{{\n{inner}{step}{indent}    goto {label};\n{indent}}}\n{tail}");
    }
    let mut result = source[..x.start].to_vec();
    result.extend(cs(&out));
    let rest = &source[x.end..];
    result.extend_from_slice(if rest.first() == Some(&'\n') { &rest[1..] } else { rest });
    Some(Some(result))
}

fn continue_updates(a: &Arena, list: usize, clean: &[char], update: &[char], out: &mut Vec<(usize, usize)>) {
    let stmts = &a.lists[list];
    for w in stmts.windows(2) {
        let (prev, jump) = (&a.sts[w[0]], &a.sts[w[1]]);
        if prev.kind == "simple" && jump.kind == "jump" && fullmatch(r"continue\s*;", &clean[jump.start..jump.end]).is_some() && despace(&clean[prev.start..prev.end]) == update {
            out.push((prev.start, jump.end));
        }
    }
    for &st in stmts {
        if !is_kind(a.sts[st].kind) && a.sts[st].kind != "switch" {
            for part in a.children(st) {
                continue_updates(a, part.list, clean, update, out);
            }
        }
    }
}

fn despace(t: &[char]) -> Text {
    t.iter().copied().filter(|&c| !crate::scan::py_isspace(c)).collect()
}

fn shared_update(a: &Arena, source: &[char], clean: &[char], lp: usize) -> Option<Text> {
    let body = a.sts[lp].body.as_ref()?;
    let stmts = &a.lists[body.list];
    if !body.block || stmts.is_empty() || clean[body.open..body.close].contains(&'#') {
        return None;
    }
    let tail = &a.sts[*stmts.last().unwrap()];
    let update = &clean[tail.start..tail.end];
    let assignment = fullmatch(r"([A-Za-z_]\w*)\s*=\s*([A-Za-z_]\w*)\s*;", update);
    if tail.kind != "simple" || assignment.is_none() {
        return None;
    }
    let assignment = assignment.unwrap();
    let mut all = vec![];
    continue_updates(a, body.list, clean, &despace(update), &mut all);
    let copies: Vec<(usize, usize)> = all.into_iter().filter(|&(x, y)| source[x..y] == clean[x..y]).collect();
    if copies.is_empty() {
        return None;
    }
    let names: BTreeSet<Text> = [group(update, &assignment, 1).to_vec(), group(update, &assignment, 2).to_vec()].into_iter().collect();
    let declaration = re(r"[A-Za-z_]\w*(?:\s+|\s*\*)\s*(?:[A-Za-z_]|\()");
    for (st, nested) in a.walked(stmts) {
        let x = &a.sts[st];
        if x.kind != "simple" || nested {
            continue;
        }
        let text = &clean[x.start..x.end];
        if declaration.match_at(text, 0).is_some() && re(r"[A-Za-z_]\w*").find_all(text).iter().any(|m| names.contains(&text[m[0].unwrap()..m[1].unwrap()])) {
            return None;
        }
    }
    let first_copy = copies.iter().map(|c| c.0).min().unwrap();
    for &st in stmts {
        let x = &a.sts[st];
        if x.kind == "simple" && declaration.match_at(&clean[x.start..x.end], 0).is_some() && first_copy < x.start && x.start < tail.start {
            return None;
        }
    }
    let label = fresh(source, "loop_update_");
    let mut edits: Vec<(usize, usize, Text)> = copies.iter().map(|&(x, y)| (x, y, cs(&format!("goto {label};")))).collect();
    edits.push((tail.start, tail.start, cs(&format!("{label}: "))));
    edits.sort();
    let mut result = source.to_vec();
    for (x, y, rep) in edits.into_iter().rev() {
        let mut t = result[..x].to_vec();
        t.extend(rep);
        t.extend_from_slice(&result[y..]);
        result = t;
    }
    Some(result)
}

/// `variants(source, name)`; `None` ("ni"): never, kept for symmetry with the dispatch.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some(sp) = find(source, name) else { return Some(vec![]) };
    let clean = blank(source);
    let Some(opening) = (sp.0..sp.1.min(clean.len())).find(|&i| clean[i] == '{') else { return Some(vec![]) };
    let Some(end) = close(&clean, opening, '{', '}').filter(|&e| e != 0) else { return Some(vec![]) };
    if re(r"\b(do|while|for)\b").search(&clean[opening..end], 0).is_none() {
        return Some(vec![]);
    }
    let mut a = Arena::empty();
    let Ok(root) = a.parse(&clean, opening + 1, end - 1) else { return Some(vec![]) };
    let (mut shared, mut found): (Vec<(Text, Text)>, Vec<(Text, Text)>) = (vec![], vec![]);
    let mut blocks = vec![];
    a.blocks(root, &mut blocks);
    for list in blocks {
        for &st in &a.lists[list] {
            if is_kind(a.sts[st].kind) {
                if let Some(t) = shared_update(&a, source, &clean, st) {
                    if !t.is_empty() {
                        shared.push((cs(SHARED_UPDATE), t));
                    }
                }
                if let Some(t) = variant(&a, source, &clean, st)? {
                    if t != source {
                        found.push((cs(FAMILY), t));
                    }
                }
            }
        }
    }
    shared.extend(found);
    shared.truncate(6);
    Some(shared)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "loop_goto_form_repairs.variants" => {
            if a.len() != 2 || a.iter().any(|x| *x == "none") {
                return Some("ni".into());
            }
            match variants(&text(a[0]), &text(a[1])) {
                Some(v) => Some(list(&v, |(f, t)| tuple(&[super::fmt::s(f), super::fmt::s(t)]))),
                None => Some("ni".into()),
            }
        }
        _ => None,
    }
}

#[cfg(test)]
mod continue_tests {
    use super::*;

    #[test]
    fn a_continue_of_a_stepless_loop_is_the_goto_back() {
        let out = |src: &str| -> Vec<String> { variants(&cs(src), &cs("f")).unwrap().into_iter().map(|(_, t)| s(&t)).collect() };
        let retry = out("void f(void) {\n    for (;;) {\n        g();\n        while (h()) {\n            continue;\n        }\n        if (k()) {\n            continue;\n        }\n        break;\n    }\n}\n");
        assert!(retry.iter().any(|c| c.contains("goto loop_goto_1;\n        }\n        goto loop_goto_end_1;") && c.contains("while (h()) {\n            continue;")), "{retry:?}");
        // a stepping `for` goes to its step, which the label is not
        assert!(out("void f(s32 i) {\n    for (i = 0; i < 3; i++) {\n        if (k()) {\n            continue;\n        }\n    }\n}\n").is_empty());
    }
}
