//! dispatch_fallthrough_switch.py: m2c's dispatch tree whose last case is the code after it, read back as the `switch` it came from.
//! `ni`: where Python raises (a case constant `int(text, 0)` rejects, such as a leading-zero decimal, or one beyond 2^100).
use super::csource::{blank, find};
use super::pattern_repairs::{close, finditer, group, re, slice};
use super::wave3_m_util::{int0, strip};
use super::{cs, escape};
use crate::pyre::Regex;
use crate::scan::py_isspace;
use std::rc::Rc;

type Text = Vec<char>;
const MAX_CASE_VALUES: i128 = 8;
const DEPTH: usize = 4;

/// `_Bail` (answer `[]`) or an uncaught Python exception (answer `ni`).
enum Fail { Bail, Raise }
type R<T> = Result<T, Fail>;

fn g(t: &[char]) -> String { t.iter().collect() }

#[derive(PartialEq, Clone, Copy)]
enum Kind { Block, Label, If, Plain }

struct Node {
    kind: Kind,
    start: usize,
    end: usize,
    name: Text,
    items: Vec<Rc<Node>>,
    condition: Text,
    then: Option<Rc<Node>>,
    other: Option<Rc<Node>>,
}
type N = Rc<Node>;

fn node(kind: Kind, start: usize, end: usize) -> Node {
    Node { kind, start, end, name: vec![], items: vec![], condition: vec![], then: None, other: None }
}

fn skip(clean: &[char], at: usize, end: usize) -> R<usize> {
    if at > end { return Err(Fail::Raise); }
    let mut i = at;
    while i < end && i < clean.len() && py_isspace(clean[i]) { i += 1; }
    Ok(i)
}

fn closed(clean: &[char], at: usize, l: char, r: char) -> R<usize> {
    match close(clean, at, l, r) { Some(s) if s != 0 => Ok(s), _ => Err(Fail::Bail) }
}

fn statement(clean: &[char], at: usize, end: usize) -> R<N> {
    if at >= clean.len() { return Err(Fail::Raise); }
    let cut = &clean[..end.min(clean.len())];
    if clean[at] == '{' {
        let stop = closed(clean, at, '{', '}')?;
        let mut n = node(Kind::Block, at, stop);
        n.items = statements(clean, at + 1, stop - 1)?;
        return Ok(Rc::new(n));
    }
    if at <= cut.len() {
        if let Some(l) = re(r"([A-Za-z_]\w*)\s*:(?!:)").match_at(cut, at) {
            let name = group(cut, &l, 1);
            if g(name) != "case" && g(name) != "default" {
                let mut n = node(Kind::Label, at, l[1].unwrap());
                n.name = name.to_vec();
                return Ok(Rc::new(n));
            }
        }
    }
    let word = if at <= cut.len() { re(r"(if|for|while|switch|do)\b").match_at(cut, at) } else { None };
    if let Some(w) = word {
        let wname = g(group(cut, &w, 1));
        let wend = w[1].unwrap();
        if wname == "do" {
            let body = statement(clean, skip(clean, wend, end)?, end)?;
            let stop = (body.end..end.min(clean.len())).find(|&i| clean[i] == ';').ok_or(Fail::Bail)?;
            return Ok(Rc::new(node(Kind::Plain, at, stop + 1)));
        }
        let opening = skip(clean, wend, end)?;
        if clean.get(opening) != Some(&'(') { return Err(Fail::Bail); }
        let after = closed(clean, opening, '(', ')')?;
        let body = statement(clean, skip(clean, after, end)?, end)?;
        if wname != "if" { return Ok(Rc::new(node(Kind::Plain, at, body.end))); }
        let (mut other, mut stop) = (None, body.end);
        let follow = skip(clean, body.end, end)?;
        if follow <= cut.len() && re(r"else\b").match_at(cut, follow).is_some() {
            let o = statement(clean, skip(clean, follow + 4, end)?, end)?;
            stop = o.end;
            other = Some(o);
        }
        let mut n = node(Kind::If, at, stop);
        n.condition = slice(clean, opening + 1, after - 1).to_vec();
        n.then = Some(body);
        n.other = other;
        return Ok(Rc::new(n));
    }
    let mut depth = 0i32;
    for i in at..end.min(clean.len()) {
        let c = clean[i];
        if "([{".contains(c) { depth += 1; }
        if ")]}".contains(c) { depth -= 1; }
        if c == ';' && depth == 0 { return Ok(Rc::new(node(Kind::Plain, at, i + 1))); }
        if !"()[]{};".contains(c) { continue; }
    }
    Err(Fail::Bail)
}

fn statements(clean: &[char], at: usize, end: usize) -> R<Vec<N>> {
    let mut items = vec![];
    let mut at = skip(clean, at, end)?;
    while at < end {
        let n = statement(clean, at, end)?;
        at = skip(clean, n.end, end)?;
        items.push(n);
    }
    Ok(items)
}

fn inside(n: &Option<N>) -> Vec<N> {
    match n {
        None => vec![],
        Some(x) if x.kind == Kind::Block => x.items.clone(),
        Some(x) => vec![x.clone()],
    }
}

/// `TEST.match(condition)`: (var, op, constant text, whole).
fn test_of(cond: &[char]) -> Option<(Text, Text, Text)> {
    let m = re(r"^\s*(?:\(\s*(?:s32|u32|int)\s*\)\s*)?([A-Za-z_]\w*)\s*(==|!=|<=|>=|<|>)\s*(-?(?:0[xX][0-9a-fA-F]+|\d+))[uUlL]*\s*$").match_at(cond, 0)?;
    Some((group(cond, &m, 1).to_vec(), group(cond, &m, 2).to_vec(), group(cond, &m, 3).to_vec()))
}

fn int_of(t: &[char]) -> R<i128> {
    let (neg, rest) = if t.first() == Some(&'-') { (true, &t[1..]) } else { (false, t) };
    let v = int0(rest).map_err(|_| Fail::Raise)?.ok_or(Fail::Raise)?;
    if v >= 1u128 << 100 { return Err(Fail::Raise); }
    Ok(if neg { -(v as i128) } else { v as i128 })
}

fn tested(n: &N, var: &[char]) -> Option<(Text, Text, Text)> {
    if n.kind != Kind::If { return None; }
    test_of(&n.condition).filter(|t| t.0 == var)
}

fn values(n: &N, var: &[char], found: &mut Vec<i128>, tests: &mut usize) -> R<()> {
    let Some(t) = tested(n, var) else { return Ok(()) };
    let c = int_of(&t.2)?;
    *tests += 1;
    match g(&t.1).as_str() {
        "==" | "!=" => { found.push(c); found.push(c + 1); }
        "<" | ">=" => found.push(c),
        _ => found.push(c + 1),
    }
    for child in inside(&n.then).into_iter().chain(inside(&n.other)) { values(&child, var, found, tests)?; }
    Ok(())
}

fn op(o: &str, a: i128, b: i128) -> bool {
    match o { "==" => a == b, "!=" => a != b, "<" => a < b, "<=" => a <= b, ">" => a > b, _ => a >= b }
}

fn walk(clean: &[char], items: &[N], var: &[char], value: i128, out: &mut Vec<N>) -> R<bool> {
    for n in items {
        if let Some(t) = tested(n, var) {
            let branch = if op(&g(&t.1), value, int_of(&t.2)?) { &n.then } else { &n.other };
            if walk(clean, &inside(branch), var, value, out)? { return Ok(true); }
            continue;
        }
        if n.kind == Kind::Label { return Err(Fail::Bail); }
        let text = slice(clean, n.start, n.end);
        if re(&format!(r"(?<![\w.>]){}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)", g(&escape(var)))).search(text, 0).is_some() { return Err(Fail::Bail); }
        out.push(n.clone());
        if n.kind == Kind::Plain && re(r"(?:return|goto)\b").match_at(text, 0).is_some() { return Ok(true); }
    }
    Ok(false)
}

fn continuation(items: &[N], name: &[char], trail: &[N]) -> Option<Vec<N>> {
    for (index, n) in items.iter().enumerate() {
        let mut after: Vec<N> = items[index + 1..].to_vec();
        if n.kind == Kind::Label && n.name == name {
            after.extend(trail.iter().cloned());
            return Some(after);
        }
        let branches: Vec<Option<N>> = match n.kind {
            Kind::Block => vec![Some(n.clone())],
            Kind::If => vec![n.then.clone(), n.other.clone()],
            _ => vec![],
        };
        for b in branches {
            if b.is_none() { continue; }
            let mut t2 = after.clone();
            t2.extend(trail.iter().cloned());
            if let Some(found) = continuation(&inside(&b), name, &t2) { return Some(found); }
        }
    }
    None
}

fn leaves(clean: &[char], nodes: &[N]) -> bool {
    match nodes.iter().rev().find(|n| n.kind != Kind::Label) {
        Some(l) => l.kind == Kind::Plain && re(r"(?:return|goto)\b").match_at(slice(clean, l.start, l.end), 0).is_some(),
        None => false,
    }
}

struct Writer<'a> { source: &'a [char], clean: &'a [char], head: Vec<N>, tail: Option<Text>, goto: Regex, loopre: Regex }

impl Writer<'_> {
    fn text(&self, n: &N, seen: &[Text]) -> R<Text> {
        if n.kind == Kind::Label { return Ok(vec![]); }
        let (start, end) = (n.start, n.end);
        let found = finditer(&self.goto, self.clean, start, end);
        let mut labels: Vec<(usize, usize, Text)> = vec![];
        let mut stack = vec![n.clone()];
        while let Some(item) = stack.pop() {
            match item.kind {
                Kind::Label => labels.push((item.start, item.end, vec![])),
                Kind::Block => stack.extend(item.items.iter().cloned()),
                Kind::If => stack.extend(item.then.iter().chain(item.other.iter()).cloned()),
                Kind::Plain => {}
            }
        }
        if !found.is_empty() && self.loopre.search(&self.clean[..end.min(self.clean.len())], start).is_some() { return Err(Fail::Bail); }
        let mut edits = labels;
        for hit in &found { edits.push((hit[0].unwrap(), hit[1].unwrap(), self.jump(hit, seen)?)); }
        edits.sort();
        let (mut out, mut at): (Text, usize) = (vec![], start);
        for (l, r, new) in edits {
            out.extend_from_slice(slice(self.source, at, l));
            out.extend(new);
            at = r;
        }
        out.extend_from_slice(slice(self.source, at, end));
        Ok(out)
    }

    fn jump(&self, hit: &[Option<usize>], seen: &[Text]) -> R<Text> {
        let name = group(self.clean, hit, 1).to_vec();
        if self.tail.as_ref() == Some(&name) { return Ok(cs("break;")); }
        let run = continuation(&self.head, &name, &[]);
        let Some(run) = run else { return Err(Fail::Bail) };
        if seen.contains(&name) || seen.len() >= DEPTH { return Err(Fail::Bail); }
        let mut seen2 = seen.to_vec();
        seen2.push(name);
        let mut parts: Vec<String> = vec![];
        for n in &run { parts.push(g(&self.text(n, &seen2)?)); }
        if !leaves(self.clean, &run) { parts.push("break;".into()); }
        let joined = parts.iter().map(|p| g(strip(&cs(p)))).filter(|p| !p.is_empty()).collect::<Vec<_>>().join(" ");
        let before = slice(self.clean, 0, hit[0].unwrap());
        let mut b = before.len();
        while b > 0 && py_isspace(before[b - 1]) { b -= 1; }
        let before = &before[..b];
        let braced = before.last() == Some(&')') || re(r"\belse$").search(before, 0).is_some();
        Ok(cs(&if braced { format!("{{ {joined} }}") } else { joined }))
    }
}

fn lines(parts: &[Text], indent: &str) -> String {
    let mut out = String::new();
    for part in parts {
        let ls: Vec<String> = part.split(|&c| c == '\n').map(|l| g(strip(l))).filter(|l| !l.is_empty()).collect();
        let mut depth = 0i32;
        for line in ls {
            if line.starts_with('}') { depth -= 1; }
            out += &format!("{indent}{}{line}\n", "    ".repeat(depth.max(0) as usize));
            depth += line.matches('{').count() as i32 - line.matches('}').count() as i32 + line.starts_with('}') as i32;
        }
    }
    out
}

fn number(v: i128) -> String {
    if -10 < v && v < 10 { v.to_string() } else if v < 0 { format!("-0x{:x}", -v) } else { format!("0x{:x}", v) }
}

type Path = (Vec<(usize, usize)>, bool, Vec<N>);

fn compute(source: &[char], name: &[char]) -> R<Vec<(Text, Text)>> {
    let Some(span) = find(source, name) else { return Ok(vec![]) };
    let clean = blank(source);
    let opening = (span.0..span.1.min(clean.len())).find(|&i| clean[i] == '{');
    let end = opening.and_then(|o| close(&clean, o, '{', '}'));
    let (Some(opening), Some(end)) = (opening, end) else { return Ok(vec![]) };
    if end == 0 || slice(&clean, opening, end).contains(&'#') { return Ok(vec![]); }
    let items = statements(&clean, opening + 1, end - 1)?;
    let Some((at, tree)) = items.iter().enumerate().find(|(_, n)| n.kind == Kind::If && test_of(&n.condition).is_some()) else { return Ok(vec![]) };
    let var = test_of(&tree.condition).unwrap().0;
    let rest: Vec<N> = items[at + 1..].to_vec();
    if rest.is_empty() { return Ok(vec![]); }
    let (mut found, mut tests) = (vec![], 0usize);
    values(tree, &var, &mut found, &mut tests)?;
    if tests < 2 { return Ok(vec![]); }
    found.sort();
    found.dedup();
    let mut starts = vec![found[0] - 1];
    starts.extend(found.iter().copied());
    let mut paths: Vec<Path> = vec![];
    for &value in &starts {
        let mut out = vec![];
        let left = walk(&clean, &[tree.clone()], &var, value, &mut out)?;
        paths.push((out.iter().map(|n| (n.start, n.end)).collect(), !left, out));
    }
    let key = |p: &Path| -> (Vec<Text>, bool) { (p.0.iter().map(|&(a, b)| slice(&clean, a, b).to_vec()).collect(), p.1) };
    let default = key(&paths[0]);
    if key(paths.last().unwrap()) != default { return Ok(vec![]); }
    let mut groups: Vec<((Vec<Text>, bool), usize, Option<Vec<i128>>)> = vec![];
    for (index, &value) in starts.iter().enumerate() {
        let k = key(&paths[index]);
        if k == default { continue; }
        let last = starts[index + 1] - 1;
        if last - value + 1 > MAX_CASE_VALUES { return Ok(vec![]); }
        if let Some(gr) = groups.iter_mut().find(|gr| gr.0 == k) {
            gr.2.as_mut().unwrap().extend(value..=last);
        } else {
            groups.push((k, index, Some((value..=last).collect())));
        }
    }
    groups.push((default, 0, None));
    if groups.iter().filter(|gr| paths[gr.1].1).count() != 1 || groups.len() < 3 { return Ok(vec![]); }
    let goto = re(r"\bgoto\s+([A-Za-z_]\w*)\s*;");
    let mut targets: Vec<Text> = vec![];
    for gr in &groups {
        for n in &paths[gr.1].2 {
            let t = slice(&clean, n.start, n.end);
            for m in finditer(&goto, t, 0, t.len()) {
                let nm = group(t, &m, 1).to_vec();
                if !targets.contains(&nm) { targets.push(nm); }
            }
        }
    }
    if targets.iter().any(|t| continuation(&rest, t, &[]).is_none()) { return Ok(vec![]); }
    let tails: Vec<usize> = rest.iter().enumerate().filter(|(_, n)| n.kind == Kind::Label && targets.contains(&n.name)).map(|(i, _)| i).collect();
    let cut = tails.last().copied().unwrap_or(rest.len());
    let head: Vec<N> = rest[..cut].to_vec();
    let tail: Vec<N> = if cut + 1 <= rest.len() { rest[cut + 1..].to_vec() } else { vec![] };
    let tail_label = if tails.is_empty() { None } else { Some(rest[cut].name.clone()) };
    if tail.iter().any(|n| n.kind == Kind::Label) { return Ok(vec![]); }
    let writer = Writer { source, clean: &clean, head: head.clone(), tail: tail_label, goto: re(r"\bgoto\s+([A-Za-z_]\w*)\s*;"), loopre: re(r"\b(?:for|while|do|switch)\b") };
    let line = (0..tree.start.min(source.len())).rev().find(|&i| source[i] == '\n').map_or(0, |i| i + 1);
    let indent: String = slice(source, line, tree.start).iter().take_while(|&&c| c == ' ' || c == '\t').collect();
    let inner = format!("{indent}    ");
    let mut result: Vec<(Text, Text)> = vec![];
    for keep in [false, true] {
        if keep && targets.is_empty() { break; }
        let mut body = format!("switch ({}) {{\n", g(&var));
        let mut order: Vec<&((Vec<Text>, bool), usize, Option<Vec<i128>>)> = groups.iter().collect();
        order.sort_by_key(|gr| (gr.2.is_none(), gr.2.as_ref().and_then(|v| v.first().copied()).unwrap_or(0)));
        for gr in order {
            match &gr.2 {
                Some(vs) => for v in vs { body += &format!("{indent}case {}:\n", number(*v)); },
                None => body += &format!("{indent}default:\n"),
            }
            let mut nodes: Vec<N> = paths[gr.1].2.clone();
            if paths[gr.1].1 { nodes.extend(if keep { rest.iter().cloned().collect::<Vec<_>>() } else { head.clone() }); }
            let parts: Vec<Text> = if keep {
                nodes.iter().map(|n| slice(source, n.start, n.end).to_vec()).collect()
            } else {
                let mut p = vec![];
                for n in &nodes { p.push(writer.text(n, &[])?); }
                p
            };
            body += &lines(&parts, &inner);
            if !leaves(&clean, &nodes) { body += &format!("{inner}break;\n"); }
        }
        body += &format!("{indent}}}");
        if !keep && !tail.is_empty() {
            let l = lines(&[slice(source, tail[0].start, tail.last().unwrap().end).to_vec()], &indent);
            body += &format!("\n{}", l.trim_end_matches('\n'));
        }
        let mut text = slice(source, 0, tree.start).to_vec();
        text.extend(cs(&body));
        text.push('\n');
        text.extend_from_slice(slice(source, end - 1, usize::MAX));
        if result.iter().all(|(_, o)| *o != text) { result.push((cs("dispatch_fallthrough_switch"), text)); }
    }
    Ok(result)
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Text, Text)>> {
    match compute(source, name) {
        Ok(v) => Some(v),
        Err(Fail::Bail) => Some(vec![]),
        Err(Fail::Raise) => None,
    }
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "dispatch_fallthrough_switch.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Some(v) => list(&v, |(f, t)| tuple(&[s(f), s(t)])),
            None => "ni".into(),
        }),
        _ => None,
    }
}
