//! compare_tree_default_switch.py: m2c's compare tree whose default arm is reached by a `goto` into a sibling arm,
//! written back as the `switch`. `variants` answers `None` (keep the Python) where Python raises (`int(term, 0)` on a
//! constant with a leading zero or beyond 128 bits, a `find` that fails on rewritten text) and where the answer
//! would depend on Python's set order (two used labels naming one arm).
use super::csource::{blank, find, sl, strip};
use super::integer_repair_support::IDENT;
use super::pattern_repairs::{close, finditer, re, rstrip};
use super::wave3_m_util::{grp, int0, span};
use super::cs;
use crate::scan::py_isspace;
use std::collections::HashMap;

type Text = Vec<char>;
pub type Span = (usize, usize);
pub type Ni = ();

const FAMILY: &str = "compare_tree_default_switch";

fn st(t: &[char]) -> String { t.iter().collect() }

fn num(term: &str) -> Result<i128, Ni> {
    match int0(&cs(term)) { Ok(Some(v)) if v <= i128::MAX as u128 => Ok(v as i128), _ => Err(()) }
}

fn is_digit(term: &str) -> bool { term.chars().next().map_or(false, |c| c.is_ascii_digit()) }

fn sum(text: &[char]) -> Option<Vec<(i32, String)>> {
    let t: Text = text.iter().map(|&c| if c == '(' || c == ')' { ' ' } else { c }).collect();
    let t = strip(&t).to_vec();
    let term = re(r"\s*([+-]?)\s*(0[xX][0-9a-fA-F]+|\d+|[A-Za-z_]\w*)[uUlL]*");
    let (mut at, mut out) = (0, vec![]);
    while at < t.len() {
        let f = term.match_at(&t, at)?;
        let sign = grp(&t, &f, 1).unwrap();
        if !out.is_empty() && sign.is_empty() { return None; }
        out.push((if sign == ['-'] { -1 } else { 1 }, st(grp(&t, &f, 2).unwrap())));
        at = f[1].unwrap();
    }
    if out.is_empty() { None } else { Some(out) }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Op { Eq, Ne, Lt, Gt, Le, Ge }

#[derive(Clone, Debug)]
pub struct Cond { pub var: String, pub op: Op, pub bound: i128 }

impl Cond {
    pub fn test(&self, v: i128) -> bool {
        match self.op { Op::Eq => v == self.bound, Op::Ne => v != self.bound, Op::Lt => v < self.bound, Op::Gt => v > self.bound, Op::Le => v <= self.bound, Op::Ge => v >= self.bound }
    }
}

pub fn condition(text: &[char]) -> Result<Option<Cond>, Ni> {
    let text = super::csource::sub(&re(r"\(\s*(?:signed\s+|unsigned\s+)?(?:s8|u8|s16|u16|s32|u32|int|short|char)\s*\)"), text, &[]);
    if re(r"-\s*\(|&&|\|\||\?").search(&text, 0).is_some() { return Ok(None); }
    let found = re(r"==|!=|<=|>=|(?<![<>])<(?![<=])|(?<![<>-])>(?![>=])").find_all(&text);
    if found.len() != 1 { return Ok(None); }
    let (s, e) = span(&found[0], 0);
    let (Some(left), Some(right)) = (sum(&text[..s]), sum(&text[e..])) else { return Ok(None) };
    let mut names: Vec<String> = vec![];
    for (_, t) in left.iter().chain(right.iter()) { if !is_digit(t) && !names.contains(t) { names.push(t.clone()); } }
    if names.len() != 1 || right.iter().any(|(_, t)| !is_digit(t)) { return Ok(None); }
    let signs: Vec<i32> = left.iter().filter(|(_, t)| !is_digit(t)).map(|(s, _)| *s).collect();
    if signs != [1] { return Ok(None); }
    let mut offset: i128 = 0;
    for (sg, t) in &left { if is_digit(t) { offset = offset.checked_add(*sg as i128 * num(t)?).ok_or(())?; } }
    let mut bound: i128 = 0;
    for (sg, t) in &right { bound = bound.checked_add(*sg as i128 * num(t)?).ok_or(())?; }
    let bound = bound.checked_sub(offset).ok_or(())?;
    let op = match st(&text[s..e]).as_str() { "==" => Op::Eq, "!=" => Op::Ne, "<=" => Op::Le, ">=" => Op::Ge, "<" => Op::Lt, _ => Op::Gt };
    Ok(Some(Cond { var: names.pop().unwrap(), op, bound }))
}

pub struct Parsed { pub cond: Span, pub then: Span, pub other: Option<Span>, pub end: usize }

pub fn statement_if(clean: &[char], at: usize) -> Option<Parsed> {
    let head = re(r"if\s*\(").match_at(clean, at)?;
    let cond_end = close(clean, head[1].unwrap() - 1, '(', ')')?;
    let brace = re(r"\s*\{").match_at(clean, cond_end)?;
    let then_end = close(clean, brace[1].unwrap() - 1, '{', '}')?;
    let cond = (head[1].unwrap(), cond_end - 1);
    let then = (brace[1].unwrap(), then_end - 1);
    if let Some(other) = re(r"\s*else\s*\{").match_at(clean, then_end) {
        let else_end = close(clean, other[1].unwrap() - 1, '{', '}')?;
        return Some(Parsed { cond, then, other: Some((other[1].unwrap(), else_end - 1)), end: else_end });
    }
    if let Some(chained) = re(r"\s*else\s+(?=if\b)").match_at(clean, then_end) {
        let nested = statement_if(clean, chained[1].unwrap())?;
        return Some(Parsed { cond, then, other: Some((chained[1].unwrap(), nested.end)), end: nested.end });
    }
    if re(r"\s*else\b").match_at(clean, then_end).is_some() { return None; }
    Some(Parsed { cond, then, other: None, end: then_end })
}

pub enum Node { If(Cond, Box<Node>, Box<Node>), Leaf(Span) }

pub fn tree(clean: &[char], start: usize, stop: usize, variable: &str) -> Result<Node, Ni> {
    let seg = sl(clean, start, stop);
    let lead = seg.len() - super::pattern_repairs::lstrip(seg).len();
    let parsed = statement_if(clean, start + lead);
    if let Some(p) = &parsed {
        if strip(sl(clean, p.end, stop)).is_empty() {
            if let Some(c) = condition(sl(clean, p.cond.0, p.cond.1))? {
                if c.var == variable {
                    let then = tree(clean, p.then.0, p.then.1, variable)?;
                    let other = match p.other { Some(o) => tree(clean, o.0, o.1, variable)?, None => Node::Leaf((p.end, p.end)) };
                    return Ok(Node::If(c, Box::new(then), Box::new(other)));
                }
            }
        }
        if p.other.is_none() && re(&format!(r"\s*goto\s+{IDENT}\s*;\s*$")).match_at(sl(clean, p.then.0, p.then.1), 0).is_some() {
            if let Some(c) = condition(sl(clean, p.cond.0, p.cond.1))? {
                if c.var == variable { return Ok(Node::If(c, Box::new(Node::Leaf(p.then)), Box::new(Node::Leaf((p.end, stop))))); }
            }
        }
    }
    Ok(Node::Leaf((start, stop)))
}

pub fn walk<'a>(n: &'a Node, out: &mut Vec<&'a Node>) {
    out.push(n);
    if let Node::If(_, a, b) = n { walk(a, out); walk(b, out); }
}

pub fn leaf_for(mut n: &Node, v: i128) -> Span {
    loop {
        match n { Node::If(c, a, b) => n = if c.test(v) { a } else { b }, Node::Leaf(s) => return *s }
    }
}

pub fn own_break(clean: &[char], sp: Span) -> bool {
    let original = sl(clean, sp.0, sp.1).to_vec();
    let mut text = original.clone();
    for found in re(r"\b(for|while|switch|do)\b").find_all(&original) {
        let from = found[1].unwrap();
        let Some(opening) = (from..text.len()).find(|&i| text[i] == '{') else { continue };
        if let Some(end) = close(&text, opening, '{', '}') {
            for i in opening..end { text[i] = ' '; }
        }
    }
    re(r"\bbreak\b").search(&text, 0).is_some()
}

fn squash(t: &[char]) -> Text { t.iter().copied().filter(|&c| !py_isspace(c)).collect() }

type Label = (Span, usize, usize);

fn resolve(source: &[char], clean: &[char], leaves: &[Span]) -> Result<Option<(HashMap<Span, Span>, HashMap<String, Label>)>, Ni> {
    let mut labels: Vec<(String, Label)> = vec![];
    let lab = re(&format!(r"(?<![\w?])({IDENT})\s*:(?!:)"));
    for &sp in leaves {
        let seg = sl(clean, sp.0, sp.1);
        for f in lab.find_all(seg) {
            let n = st(grp(seg, &f, 1).unwrap());
            if n != "default" && n != "case" {
                let val = (sp, sp.0 + span(&f, 0).0, sp.0 + span(&f, 0).1);
                match labels.iter_mut().find(|(k, _)| *k == n) { Some(slot) => slot.1 = val, None => labels.push((n, val)) }
            }
        }
    }
    let (mut out, mut used): (HashMap<Span, Span>, Vec<String>) = (HashMap::new(), vec![]);
    let jump_re = re(&format!(r"(?:^|(?<=[;{{}}\s]))goto\s+({IDENT})\s*;\s*$"));
    for &sp in leaves {
        let seg = sl(clean, sp.0, sp.1);
        let jump = jump_re.search(seg, 0);
        let hit = jump.as_ref().and_then(|j| { let n = st(grp(seg, j, 1).unwrap()); labels.iter().find(|(k, _)| *k == n).map(|(k, v)| (k.clone(), *v)) });
        if let (Some(j), Some((n, (target, begin, _)))) = (&jump, hit) {
            let before = squash(sl(source, sp.0, sp.0 + span(j, 0).0));
            if target == sp || before != squash(sl(source, target.0, begin)) { return Ok(None); }
            out.insert(sp, target);
            if !used.contains(&n) { used.push(n); }
        } else {
            out.insert(sp, sp);
        }
    }
    let map: HashMap<String, Label> = used.iter().map(|n| (n.clone(), labels.iter().find(|(k, _)| k == n).unwrap().1)).collect();
    Ok(Some((out, map)))
}

fn goto_count(text: &[char], name: &str) -> usize { re(&format!(r"\bgoto\s+{name}\b")).find_all(text).len() }

fn body(source: &[char], sp: Span, labels: &HashMap<String, Label>, indent: &[char]) -> Result<Text, Ni> {
    let mut text = sl(source, sp.0, sp.1).to_vec();
    let mut hits = 0;
    for (name, (target, begin, end)) in labels {
        if *target == sp && goto_count(source, name) == 1 {
            hits += 1;
            text = [sl(source, sp.0, *begin).to_vec(), sl(source, *end, sp.1).to_vec()].concat();
        }
    }
    if hits > 1 { return Err(()); }
    let text = strip(&text).to_vec();
    if text.is_empty() { return Ok(vec![]); }
    let ind = st(indent);
    Ok(cs(&format!("{ind}    {{\n{ind}        {}\n{ind}    }}\n", st(&text))))
}

fn rewrite(source: &[char], clean: &[char], at: usize) -> Result<Option<Vec<Text>>, Ni> {
    let Some(parsed) = statement_if(clean, at) else { return Ok(None) };
    let Some(cond) = condition(sl(clean, parsed.cond.0, parsed.cond.1))? else { return Ok(None) };
    let (variable, stop) = (cond.var.clone(), parsed.end);
    let tr = tree(clean, at, stop, &variable)?;
    let mut nodes = vec![];
    walk(&tr, &mut nodes);
    let tests: Vec<&Cond> = nodes.iter().filter_map(|n| if let Node::If(c, _, _) = n { Some(c) } else { None }).collect();
    let leaves: Vec<Span> = nodes.iter().filter_map(|n| if let Node::Leaf(s) = n { Some(*s) } else { None }).collect();
    if tests.len() < 3 { return Ok(None); }
    let Some((runs, labels)) = resolve(source, clean, &leaves)? else { return Ok(None) };
    if labels.is_empty() { return Ok(None); }
    for name in labels.keys() {
        if goto_count(clean, name) != goto_count(sl(clean, at, stop), name) { return Ok(None); }
    }
    let arm = |value: i128| -> Option<Span> {
        let sp = runs[&leaf_for(&tr, value)];
        if strip(sl(source, sp.0, sp.1)).is_empty() { None } else { Some(sp) }
    };
    let mut constants: Vec<i128> = tests.iter().map(|c| c.bound).collect();
    constants.sort();
    constants.dedup();
    let mut probes: Vec<i128> = constants.iter().flat_map(|k| [k - 1, *k, k + 1]).collect();
    probes.sort();
    probes.dedup();
    let far = arm(constants[constants.len() - 1] + 100000);
    if arm(constants[0] - 100000) != far && constants[0] > 1 { return Ok(None); }
    let mut cases: Vec<(Option<Span>, Vec<i128>)> = vec![];
    for &value in &probes {
        if value >= 0 && arm(value) != far {
            let a = arm(value);
            match cases.iter_mut().find(|(k, _)| *k == a) { Some(slot) => slot.1.push(value), None => cases.push((a, vec![value])) }
        }
    }
    let top = constants[constants.len() - 1];
    for c in &tests {
        let k = c.bound;
        for value in [k - 2, k + 2, (k + top).div_euclid(2)] {
            if value >= 0 && arm(value) != far && !probes.contains(&value) { return Ok(None); }
        }
    }
    let values: Vec<i128> = cases.iter().flat_map(|(_, g)| g.iter().copied()).collect();
    if values.is_empty() || values.len() > 24 || (values.len() > 2 && values.iter().any(|v| values.iter().filter(|x| *x == v).count() > 1)) { return Ok(None); }
    if cases.iter().map(|(k, _)| *k).chain(std::iter::once(far)).any(|s| s.map_or(false, |s| own_break(clean, s))) { return Ok(None); }
    let indent = re(r"[ \t]*$").search(&source[..at], 0).map(|m| source[m[0].unwrap()..m[1].unwrap()].to_vec()).unwrap_or_default();
    let mut order: Vec<usize> = (0..cases.len()).collect();
    order.sort_by_key(|&i| cases[i].0.map_or(-1i64, |s| s.0 as i64));
    let ind = st(&indent);
    let block = |i: usize| -> Result<String, Ni> {
        let (sp, vals) = &cases[i];
        let mut s = String::new();
        for v in vals { if *v > 9 { s += &format!("{ind}case {v:#x}:\n"); } else { s += &format!("{ind}case {v}:\n"); } }
        if let Some(sp) = sp { s += &st(&body(source, *sp, &labels, &indent)?); }
        s += &format!("{ind}    break;\n");
        Ok(s)
    };
    let default = match far {
        Some(f) => format!("{ind}default:\n{}{ind}    break;\n", st(&body(source, f, &labels, &indent)?)),
        None => String::new(),
    };
    let mut out = vec![];
    for first in [false, true] {
        if first && default.is_empty() { continue; }
        let mut arms = String::new();
        for &i in &order { arms += &block(i)?; }
        let arms = if first { format!("{default}{arms}") } else { format!("{arms}{default}") };
        out.push([source[..at].to_vec(), cs(&format!("switch ({variable}) {{\n{arms}{ind}}}")), source[stop..].to_vec()].concat());
    }
    Ok(Some(out))
}

fn sink(text: &[char], name: &[char]) -> Result<Option<Text>, Ni> {
    let clean = blank(text);
    let sp = find(text, name).ok_or(())?;
    for sw in re(r"\bswitch\s*\(").find_all(sl(&clean, 0, sp.1)) {
        let from = sw[1].unwrap();
        let Some(opening) = (from..clean.len()).find(|&i| clean[i] == '{') else { continue };
        let Some(end) = close(&clean, opening, '{', '}') else { continue };
        let Some(store) = re(&format!(r"\s*([^;{{}}=]+?)\s*=\s*({IDENT})\s*;")).match_at(&clean, end) else { continue };
        let (ts, te) = span(&store, 1);
        let target = text[ts..te].to_vec();
        let local = st(grp(&clean, &store, 2).unwrap());
        let body = sl(&clean, opening, end).to_vec();
        let ends = re(&format!(r"(?<![\w.>]){local}(\s*)=(?!=)([^;{{}}]*);(?=[\s}}]*break\s*;)")).find_all(&body);
        let w = re(&format!(r"\b{local}\b"));
        if ends.is_empty() || !body.windows(7).any(|x| x == cs("default").as_slice())
            || ends.len() != re(r"\bbreak\s*;").find_all(&body).len()
            || w.find_all(&body).len() != ends.len()
            || w.find_all(sl(&clean, sp.0, sp.1)).len() != ends.len() + 2
            || w.search(&target, 0).is_some() { continue; }
        let mut arms = sl(text, opening, end).to_vec();
        for f in ends.iter().rev() {
            let (a, b) = span(f, 0);
            let (v0, v1) = span(f, 2);
            arms = [arms[..a].to_vec(), target.clone(), cs(" = "), strip(&arms[v0..v1]).to_vec(), cs(";"), arms[b..].to_vec()].concat();
        }
        let out = [text[..opening].to_vec(), arms, text[store[1].unwrap()..].to_vec()].concat();
        let decl = re(&format!(r"\n[ \t]*(?:s8|u8|s16|u16|s32|u32|int|short|char)[ \t]+{local}[ \t]*;"));
        return Ok(Some(super::csource::sub(&decl, &out, &[])));
    }
    Ok(None)
}

/// The source with every declaration at the head of a nested block moved to the function's top: an arm that opens with
/// one is not read as part of the compare tree (#1cf0: a `s16 v;` ahead of the label gave no switch at all). `None` when
/// there is none, or two blocks declare one name.
fn hoisted(source: &[char], name: &[char]) -> Option<Text> {
    let sp = find(source, name)?;
    let clean = blank(source);
    let opening = (sp.0..sp.1.min(clean.len())).find(|&i| clean[i] == '{')?;
    let decl = re(&format!(r"\{{(?:\s*(?:s8|u8|s16|u16|s32|u32|f32|f64|int|short|char|void\s*\*)[ \t*]+{IDENT}\s*;)+"));
    let one = re(&format!(r"\s*(?:s8|u8|s16|u16|s32|u32|f32|f64|int|short|char|void\s*\*)[ \t*]+({IDENT})\s*;"));
    let mut cuts: Vec<Span> = vec![];
    for f in decl.find_all(sl(&clean, 0, sp.1)) {
        if f[0].unwrap() > opening {
            cuts.push((f[0].unwrap() + 1, f[1].unwrap()));
        }
    }
    if cuts.is_empty() { return None; }
    let mut moved: Vec<String> = vec![];
    for &(a, b) in &cuts {
        for f in one.find_all(sl(&clean, a, b)) {
            let n = st(grp(sl(&clean, a, b), &f, 1).unwrap());
            if re(&format!(r"(?:s8|u8|s16|u16|s32|u32|f32|f64|int|short|char|\*)[ \t*]+{n}\s*[;=,)\[]")).find_all(sl(&clean, sp.0, sp.1)).len() != 1 { return None; }
            moved.push(st(strip(sl(source, a + f[0].unwrap(), a + f[1].unwrap()))));
        }
    }
    let mut out = source.to_vec();
    for &(a, b) in cuts.iter().rev() {
        out.drain(a..b);
    }
    let lines: String = moved.iter().map(|d| format!("\n    {d}")).collect();
    let at = opening + 1;
    Some([out[..at].to_vec(), cs(&lines), out[at..].to_vec()].concat())
}

fn variants_hoisted(source: &[char], name: &[char]) -> Result<Vec<(String, Text)>, Ni> {
    let mut results = match hoisted(source, name) {
        Some(moved) => variants_inner(&moved, name)?,
        None => vec![],
    };
    for child in variants_inner(source, name)? {
        if !results.contains(&child) { results.push(child); }
    }
    Ok(results)
}

fn variants_inner(source: &[char], name: &[char]) -> Result<Vec<(String, Text)>, Ni> {
    let Some(sp) = find(source, name) else { return Ok(vec![]) };
    if !source.windows(4).any(|w| w == ['g', 'o', 't', 'o']) { return Ok(vec![]); }
    let clean = blank(source);
    let position = (sp.0..sp.1.min(clean.len())).find(|&i| clean[i] == '{').unwrap_or(0);
    let if_re = re(r"if\s*\(");
    let mut spans: Vec<Span> = vec![];
    let mut out: Vec<usize> = vec![];
    for f in finditer(&if_re, &clean, position, sp.1) {
        let at = span(&f, 0).0;
        if spans.iter().any(|&(a, b)| a <= at && at < b) || rstrip(&clean[..at]).ends_with(&cs("else")) { continue; }
        if rewrite(source, &clean, at)?.is_some() {
            spans.push((at, statement_if(&clean, at).ok_or(())?.end));
            out.push(at);
        }
    }
    if out.is_empty() { return Ok(vec![]); }
    let mut results: Vec<(String, Text)> = vec![];
    for choice in 0..2usize {
        let mut text = source.to_vec();
        for _ in 0..out.len() {
            let now = blank(&text);
            let from = find(&text, name).ok_or(())?.0;
            let start = (from..now.len()).find(|&i| now[i] == '{').unwrap_or(0);
            for f in finditer(&if_re, &now, start, now.len()) {
                let at = span(&f, 0).0;
                if rstrip(&now[..at]).ends_with(&cs("else")) { continue; }
                if let Some(rw) = rewrite(&text, &now, at)? {
                    text = rw[choice.min(rw.len() - 1)].clone();
                    break;
                }
            }
        }
        if text != source && !results.iter().any(|(_, t)| *t == text) {
            if let Some(sunk) = sink(&text, name)? { results.push((FAMILY.to_string(), sunk)); }
            results.push((FAMILY.to_string(), text));
        }
    }
    Ok(results)
}

/// `variants(source, name)`; `None` where Python raises or depends on set order (see the module doc).
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> { variants_hoisted(source, name).ok() }

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "compare_tree_default_switch.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Some(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
            None => "ni".into(),
        }),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn declarations_at_an_arms_head_do_not_stop_the_switch() {
        let plain = "void f(u32 t) {\n    if (t != 2) {\n        if (t < 3U) {\n            if (t == 1) {\n                a();\n            } else {\n                goto block_10;\n            }\n        } else if (t != 3) {\nblock_10:\n            d();\n        } else {\n            c();\n        }\n    } else {\n        b();\n    }\n}\n";
        let declared = plain.replace("(t != 3) {\n", "(t != 3) {\n            s16 v;\n").replace("(t != 2) {\n", "(t != 2) {\n        s32 w;\n");
        let got = variants(&cs(&declared), &cs("f")).unwrap();
        assert!(got.iter().any(|(_, t)| { let t = st(t); t.contains("case 2:") && !t.contains("goto") && t.contains("s16 v;") && t.contains("s32 w;") }), "{:?}", got.iter().map(|(_, t)| st(t)).collect::<Vec<_>>());
        assert!(!variants(&cs(plain), &cs("f")).unwrap().is_empty());
    }
}
