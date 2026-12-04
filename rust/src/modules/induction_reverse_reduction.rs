//! induction_reverse_reduction.py: a reduced induction variable written back as the counter's multiple, and the `goto`
//! chain that stepped it as a `switch`. Public Python-named functions: `variants`. `Bail` is the module's own exception;
//! an error Python does not catch (`int('-010', 0)`, a number beyond `i128`) hands the case back (`ni`).
use super::integer_repair_support::{edit, view, View, IDENT, NUMBER};
use super::pattern_repairs::{close, finditer, group, py_int, re, rstrip, slice};
use super::wave24a_util::{esc, fullmatch, st};
use crate::pyre::{Regex, DOTALL};
use crate::scan::py_isspace;
use std::collections::{BTreeMap, BTreeSet};

type Text = Vec<char>;
type E = (usize, usize, Text);

#[derive(Debug)]
enum Fail {
    Bail,
    Raise,
}
type R<T> = Result<T, Fail>;

const FAMILY: &str = "induction_reverse_reduction";
const SWITCH_FAMILY: &str = "dispatch_goto_switch";
const MAX_CASES: usize = 16;
const MAX_STEPS: usize = 400;
const MAX_CHILDREN: usize = 8;

fn ch(s: &str) -> Text {
    s.chars().collect()
}

fn lstrip_ws(t: &[char]) -> &[char] {
    let mut a = 0;
    while a < t.len() && py_isspace(t[a]) {
        a += 1;
    }
    &t[a..]
}
fn strip_ws(t: &[char]) -> &[char] {
    rstrip(lstrip_ws(t))
}

fn rg(p: &str) -> Regex {
    re(p)
}
fn rg_dotall(p: &str) -> Regex {
    super::rx(&[&ch(p)], DOTALL)
}

/// `_number(text)`: `int(re.sub(r'[uUlL]+$', '', text), 0)`.
fn number(text: &[char]) -> R<i128> {
    let mut e = text.len();
    while e > 0 && "uUlL".contains(text[e - 1]) {
        e -= 1;
    }
    let t = strip_ws(&text[..e]);
    let (neg, body) = match t.first() {
        Some('-') => (true, &t[1..]),
        Some('+') => (false, &t[1..]),
        _ => (false, t),
    };
    let v = if body.len() >= 2 && body[0] == '0' && (body[1] == 'x' || body[1] == 'X') {
        py_int(body, 16)
    } else if body.len() > 1 && body[0] == '0' {
        if body.iter().all(|&c| c == '0') { Some(0) } else { None }
    } else {
        py_int(body, 10)
    };
    let v = v.ok_or(Fail::Raise)?;
    Ok(if neg { -v } else { v })
}

#[derive(Clone, PartialEq, Debug)]
enum Node {
    Block { start: usize, stop: usize, kids: Vec<Node> },
    Goto { start: usize, stop: usize, label: Text },
    Label { start: usize, stop: usize, name: Text },
    If { start: usize, stop: usize, cond: Text, then: Box<Node>, other: Option<Box<Node>> },
    Simple { start: usize, stop: usize, text: Text },
    Opaque { start: usize, stop: usize },
}

impl Node {
    fn start(&self) -> usize {
        match self {
            Node::Block { start, .. } | Node::Goto { start, .. } | Node::Label { start, .. } | Node::If { start, .. } | Node::Simple { start, .. } | Node::Opaque { start, .. } => *start,
        }
    }
    fn stop(&self) -> usize {
        match self {
            Node::Block { stop, .. } | Node::Goto { stop, .. } | Node::Label { stop, .. } | Node::If { stop, .. } | Node::Simple { stop, .. } | Node::Opaque { stop, .. } => *stop,
        }
    }
}

fn skip(clean: &[char], mut pos: usize, end: usize) -> usize {
    while pos < end && py_isspace(clean[pos]) {
        pos += 1;
    }
    pos
}

fn ident_at(t: &[char]) -> Text {
    re(IDENT).match_at(t, 0).map_or(vec![], |m| t[..m[1].unwrap()].to_vec())
}

fn statement(clean: &[char], pos: usize, end: usize) -> R<(Node, usize)> {
    let pos = skip(clean, pos, end);
    if pos >= end {
        return Err(Fail::Bail);
    }
    if clean[pos] == '{' {
        let stop = close(clean, pos, '{', '}').filter(|&s| s != 0).ok_or(Fail::Bail)?;
        if stop > end {
            return Err(Fail::Bail);
        }
        let kids = block(clean, pos + 1, stop - 1)?;
        return Ok((Node::Block { start: pos, stop, kids }, stop));
    }
    let tail = slice(clean, pos, end);
    let word = st(&ident_at(tail));
    let has = !word.is_empty();
    if has && ["return", "break", "continue", "case", "default"].contains(&word.as_str()) {
        return Err(Fail::Bail);
    }
    if has && word == "goto" {
        let hit = re(&format!(r"goto\s+({IDENT})\s*;")).match_at(tail, 0).ok_or(Fail::Bail)?;
        return Ok((Node::Goto { start: pos, stop: pos + hit[1].unwrap(), label: group(tail, &hit, 1).to_vec() }, pos + hit[1].unwrap()));
    }
    let opaque_word = ["while", "for", "switch", "do"].contains(&word.as_str());
    if has && word != "if" && !opaque_word {
        if let Some(label) = re(&format!(r"({IDENT})\s*:(?!:)")).match_at(tail, 0) {
            return Ok((Node::Label { start: pos, stop: pos + label[1].unwrap(), name: group(tail, &label, 1).to_vec() }, pos + label[1].unwrap()));
        }
    }
    if has && word == "if" {
        let paren = skip(clean, pos + 2, end);
        if paren >= end || clean[paren] != '(' {
            return Err(Fail::Bail);
        }
        let after = close(clean, paren, '(', ')').filter(|&s| s != 0).ok_or(Fail::Bail)?;
        let (then, mut here) = statement(clean, after, end)?;
        let mut other = None;
        let look = skip(clean, here, end);
        if re(r"else\b").match_at(slice(clean, look, end), 0).is_some() {
            let (o, h) = statement(clean, look + 4, end)?;
            other = Some(Box::new(o));
            here = h;
        }
        return Ok((Node::If { start: pos, stop: here, cond: clean[paren + 1..after - 1].to_vec(), then: Box::new(then), other }, here));
    }
    if has && opaque_word {
        return opaque(clean, pos, end, &word);
    }
    let stop = (pos..end).find(|&i| clean[i] == ';').ok_or(Fail::Bail)?;
    for (a, b) in [('(', ')'), ('{', '}'), ('[', ']')] {
        let ca = clean[pos..stop].iter().filter(|&&c| c == a).count();
        let cb = clean[pos..stop].iter().filter(|&&c| c == b).count();
        if ca != cb {
            return Err(Fail::Bail);
        }
    }
    Ok((Node::Simple { start: pos, stop: stop + 1, text: clean[pos..stop + 1].to_vec() }, stop + 1))
}

fn opaque(clean: &[char], pos: usize, end: usize, word: &str) -> R<(Node, usize)> {
    if word == "do" {
        let brace = skip(clean, pos + 2, end);
        if clean.get(brace) != Some(&'{') {
            return Err(Fail::Bail);
        }
        let stop = close(clean, brace, '{', '}').filter(|&s| s != 0);
        let tail = match stop {
            Some(s) => re(r"\s*while\s*\([^;{}]*\)\s*;").match_at(slice(clean, s, end), 0),
            None => None,
        };
        let tail = tail.ok_or(Fail::Bail)?;
        let stop = stop.unwrap();
        return Ok((Node::Opaque { start: pos, stop: stop + tail[1].unwrap() }, stop + tail[1].unwrap()));
    }
    let paren = skip(clean, pos + word.len(), end);
    let after = if clean.get(paren) == Some(&'(') { close(clean, paren, '(', ')').filter(|&s| s != 0) } else { None };
    let after = after.ok_or(Fail::Bail)?;
    let (_, here) = statement(clean, after, end)?;
    Ok((Node::Opaque { start: pos, stop: here }, here))
}

fn block(clean: &[char], mut pos: usize, end: usize) -> R<Vec<Node>> {
    let mut nodes = vec![];
    while skip(clean, pos, end) < end {
        let (n, p) = statement(clean, pos, end)?;
        nodes.push(n);
        pos = p;
    }
    Ok(nodes)
}

fn walk<'a>(nodes: &'a [Node], out: &mut Vec<&'a Node>) {
    for n in nodes {
        out.push(n);
        match n {
            Node::Block { kids, .. } => walk(kids, out),
            Node::If { then, other, .. } => {
                walk(std::slice::from_ref(&**then), out);
                if let Some(o) = other {
                    walk(std::slice::from_ref(&**o), out);
                }
            }
            _ => {}
        }
    }
}

fn walked(nodes: &[Node]) -> Vec<&Node> {
    let mut v = vec![];
    walk(nodes, &mut v);
    v
}

fn has_jump(nodes: &[Node]) -> bool {
    walked(nodes).iter().any(|n| matches!(n, Node::Goto { .. } | Node::Label { .. }))
}

#[derive(Clone)]
enum Op {
    Stmt(Text),
    Jmp(Text),
    Label(Text),
    Brf(Text, Text),
}

fn compile(nodes: &[Node], ops: &mut Vec<Op>, fresh: &mut usize) -> R<()> {
    for node in nodes {
        match node {
            Node::Simple { text, .. } => ops.push(Op::Stmt(strip_ws(text).to_vec())),
            Node::Goto { label, .. } => ops.push(Op::Jmp(label.clone())),
            Node::Label { name, .. } => ops.push(Op::Label(name.clone())),
            Node::Block { kids, .. } => compile(kids, ops, fresh)?,
            Node::If { cond, then, other, .. } => {
                *fresh += 1;
                let skip_l = ch(&format!(".else{}", *fresh));
                *fresh += 1;
                let done = ch(&format!(".end{}", *fresh));
                ops.push(Op::Brf(cond.clone(), skip_l.clone()));
                compile(std::slice::from_ref(&**then), ops, fresh)?;
                if let Some(o) = other {
                    ops.push(Op::Jmp(done.clone()));
                    ops.push(Op::Label(skip_l));
                    compile(std::slice::from_ref(&**o), ops, fresh)?;
                    ops.push(Op::Label(done));
                } else {
                    ops.push(Op::Label(skip_l));
                }
            }
            Node::Opaque { .. } => return Err(Fail::Bail),
        }
    }
    Ok(())
}

fn compare_re() -> Regex {
    re(&format!(r"^\(*\s*({IDENT})\s*(==|!=|<=|>=|<|>)\s*(-?{NUMBER})\s*\)*$"))
}
fn assign_re() -> Regex {
    re(&format!(r"^({IDENT})\s*=\s*(-?{NUMBER})\s*;$"))
}
fn step_re() -> Regex {
    re(&format!(r"^({IDENT})\s*\+=\s*({NUMBER})\s*;$"))
}

fn holds(cond: &[char], known: &BTreeMap<String, i128>) -> R<bool> {
    let c = strip_ws(cond);
    let hit = compare_re().match_at(c, 0).ok_or(Fail::Bail)?;
    let x = st(group(c, &hit, 1));
    let left = *known.get(&x).ok_or(Fail::Bail)?;
    let right = number(group(c, &hit, 3))?;
    Ok(match st(group(c, &hit, 2)).as_str() {
        "==" => left == right,
        "!=" => left != right,
        "<" => left < right,
        "<=" => left <= right,
        ">" => left > right,
        _ => left >= right,
    })
}

type Effects = Vec<Text>;

fn run(ops: &[Op], counter: &str, value: i128, stepped: &BTreeSet<String>) -> R<(Effects, BTreeMap<String, i64>, BTreeSet<String>)> {
    let mut labels: BTreeMap<Text, usize> = BTreeMap::new();
    for (at, op) in ops.iter().enumerate() {
        if let Op::Label(n) = op {
            labels.insert(n.clone(), at);
        }
    }
    let mut known: BTreeMap<String, i128> = BTreeMap::new();
    known.insert(counter.to_string(), value);
    let mut text: BTreeMap<String, Text> = BTreeMap::new();
    let mut effects: Effects = vec![];
    let mut steps: BTreeMap<String, i64> = stepped.iter().map(|s| (s.clone(), 0)).collect();
    let (mut pc, mut spent) = (0usize, 0usize);
    let assign = assign_re();
    let stepre = step_re();
    let call = rg_dotall(&format!(r"^{IDENT}\s*\(.*\)\s*;$"));
    let ident = re(IDENT);
    while pc < ops.len() {
        spent += 1;
        let op = &ops[pc];
        pc += 1;
        if spent > MAX_STEPS {
            return Err(Fail::Bail);
        }
        match op {
            Op::Jmp(arg) => {
                pc = *labels.get(arg).ok_or(Fail::Bail)?;
            }
            Op::Brf(arg, label) => {
                if !holds(arg, &known)? {
                    pc = *labels.get(label).ok_or(Fail::Raise)?;
                }
            }
            Op::Label(_) => {}
            Op::Stmt(arg) => {
                let a = assign.match_at(arg, 0);
                let s = stepre.match_at(arg, 0);
                let step_var = s.as_ref().map(|m| st(group(arg, m, 1)));
                if let Some(v) = step_var.filter(|v| steps.contains_key(v)) {
                    *steps.get_mut(&v).unwrap() += 1;
                } else if let Some(a) = a.filter(|m| {
                    let v = st(group(arg, m, 1));
                    v != counter && !steps.contains_key(&v)
                }) {
                    let v = st(group(arg, &a, 1));
                    let lit = group(arg, &a, 2).to_vec();
                    known.insert(v.clone(), number(&lit)?);
                    text.insert(v, lit);
                } else if call.match_at(arg, 0).is_some() && !ident.find_all(arg).iter().any(|m| steps.contains_key(&st(&arg[m[0].unwrap()..m[1].unwrap()]))) {
                    let eff = super::csource::sub_with(&ident, arg, |t, m| {
                        let w = st(&t[m[0].unwrap()..m[1].unwrap()]);
                        text.get(&w).cloned().unwrap_or_else(|| t[m[0].unwrap()..m[1].unwrap()].to_vec())
                    });
                    effects.push(eff);
                } else {
                    return Err(Fail::Bail);
                }
            }
        }
    }
    Ok((effects, steps, text.keys().cloned().collect()))
}

type Cases = BTreeMap<i128, Effects>;

fn chain_cases(nodes: &[Node], counter: &str, stepped: &BTreeSet<String>) -> R<(Option<Cases>, Effects, BTreeSet<String>)> {
    let mut ops = vec![];
    let mut fresh = 0usize;
    compile(nodes, &mut ops, &mut fresh)?;
    let mut marks: BTreeSet<i128> = BTreeSet::new();
    let cmp = compare_re();
    for op in &ops {
        if let Op::Brf(arg, _) = op {
            let c = strip_ws(arg);
            let hit = cmp.match_at(c, 0).ok_or(Fail::Bail)?;
            marks.insert(number(group(c, &hit, 3))?);
        }
    }
    let mut pts: BTreeSet<i128> = BTreeSet::new();
    for m in &marks {
        for d in [-1i128, 0, 1] {
            pts.insert(m.checked_add(d).ok_or(Fail::Raise)?);
        }
    }
    let points: Vec<i128> = pts.into_iter().collect();
    if points.is_empty() {
        return Err(Fail::Bail);
    }
    let ends = (points[0].checked_sub(5).ok_or(Fail::Raise)?, points[points.len() - 1].checked_add(5).ok_or(Fail::Raise)?);
    let mut results: BTreeMap<i128, Effects> = BTreeMap::new();
    let mut temps: BTreeSet<String> = BTreeSet::new();
    let mut all = points.clone();
    all.push(ends.0);
    all.push(ends.1);
    for value in all {
        let (effects, steps, assigned) = run(&ops, counter, value, stepped)?;
        if steps.values().any(|&c| c != 1) {
            return Err(Fail::Bail);
        }
        results.insert(value, effects);
        temps.extend(assigned);
    }
    if results[&ends.0] != results[&ends.1] {
        return Err(Fail::Bail);
    }
    let default = results[&ends.0].clone();
    let cases: Cases = points.iter().filter(|v| results[v] != default).map(|v| (*v, results[v].clone())).collect();
    let broken = cases.keys().any(|&v| [v - 1, v + 1].iter().any(|near| !results.contains_key(near) && ends.0 < *near && *near < ends.1));
    if cases.is_empty() || cases.len() > MAX_CASES || broken {
        return Ok((None, default, temps));
    }
    Ok((Some(cases), default, temps))
}

fn switch_text(counter: &str, cases: &Cases, default: &Effects, indent: &[char]) -> Text {
    let mut groups: Vec<(Vec<i128>, &Effects)> = vec![];
    for (value, eff) in cases {
        if let Some(last) = groups.last_mut() {
            if last.1 == eff && *last.0.last().unwrap() == value - 1 {
                last.0.push(*value);
                continue;
            }
        }
        groups.push((vec![*value], eff));
    }
    let mut pad = indent.to_vec();
    pad.extend(ch("    "));
    let join = |e: &Effects| -> Text {
        let mut o: Text = vec![];
        for (i, x) in e.iter().enumerate() {
            if i > 0 {
                o.push(' ');
            }
            o.extend_from_slice(x);
        }
        o
    };
    let mut lines: Vec<Text> = vec![ch(&format!("switch ({counter}) {{"))];
    for (values, effects) in &groups {
        let mut l = pad.clone();
        l.extend(ch(&values.iter().map(|v| format!("case {v}:")).collect::<Vec<_>>().join(" ")));
        l.push(' ');
        l.extend(join(effects));
        l.extend(ch(" break;"));
        lines.push(l);
    }
    if !default.is_empty() {
        let mut l = pad.clone();
        l.extend(ch("default: "));
        l.extend(join(default));
        l.extend(ch(" break;"));
        lines.push(l);
    }
    let mut last = indent.to_vec();
    last.push('}');
    lines.push(last);
    let mut out = vec![];
    for (i, l) in lines.iter().enumerate() {
        if i > 0 {
            out.push('\n');
        }
        out.extend_from_slice(l);
    }
    out
}

fn line_span(source: &[char], start: usize, end: usize) -> (usize, usize) {
    let left = source[..start].iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1);
    let right = source[end.min(source.len())..].iter().position(|&c| c == '\n').map_or(source.len(), |i| end + i);
    if strip_ws(&source[left..start]).is_empty() && strip_ws(slice(source, end, right)).is_empty() {
        return (left, (right + 1).min(source.len()));
    }
    (start, end)
}

struct Loop {
    keyword: usize,
    opening: usize,
    end: usize,
    tail_end: usize, // `loop.end + loop.tail.end()`
    cond: Text,
    body: Vec<Node>,
    counter: String,
    limit: Text,
}

fn collapse_ws(t: &[char]) -> Text {
    // `re.sub(r'\s+', ' ', t)`
    super::csource::sub(&re(r"\s+"), t, &[' '])
}

fn loops_of(part: &View) -> R<Vec<Loop>> {
    let clean = &part.clean;
    let mut out = vec![];
    let region = slice(clean, part.opening, part.end);
    let tail_re = re(r"\s*while\s*\(([^;{}]*)\)\s*;");
    let step_pat = re(&format!(r"^({IDENT})\s*(?:\+=\s*1|\+\+)\s*;$"));
    let cond_pat = re(&format!(r"^\s*\(?\s*({IDENT})\s*<\s*([^;{{}}=]+?)\s*\)?\s*$"));
    for hit in finditer(&re(r"\bdo\s*\{"), region, 0, usize::MAX) {
        let opening = part.opening + hit[1].unwrap() - 1;
        let end = close(clean, opening, '{', '}').filter(|&e| e != 0);
        let Some(end) = end else { continue };
        let Some(tail) = tail_re.match_at(&clean[end..], 0) else { continue };
        if re(r"\b(?:return|break|continue)\b").search(slice(clean, opening, end), 0).is_some() {
            continue;
        }
        let body = match block(clean, opening + 1, end - 1) {
            Ok(b) => b,
            Err(Fail::Bail) => continue,
            Err(e) => return Err(e),
        };
        let Some(Node::Simple { text: last_text, .. }) = body.last() else { continue };
        let last_text = strip_ws(last_text).to_vec();
        let Some(step) = step_pat.match_at(&last_text, 0) else { continue };
        let tail_cond = group(&clean[end..], &tail, 1).to_vec();
        let Some(cond) = cond_pat.match_at(&tail_cond, 0) else { continue };
        let counter = group(&last_text, &step, 1).to_vec();
        let e = group(&tail_cond, &cond, 2).to_vec();
        if group(&tail_cond, &cond, 1) != counter.as_slice() || re(&format!(r"\b{}\b", st(&counter))).search(&e, 0).is_some() {
            continue;
        }
        out.push(Loop {
            keyword: hit[0].unwrap() + part.opening,
            opening,
            end,
            tail_end: end + tail[1].unwrap(),
            cond: tail_cond.clone(),
            body,
            counter: st(&counter),
            limit: collapse_ws(strip_ws(&e)),
        });
    }
    Ok(out)
}

fn rlast(t: &[char], c: char, end: usize) -> Option<usize> {
    t[..end.min(t.len())].iter().rposition(|&x| x == c)
}

fn simple_run(clean: &[char], mut stop: usize, floor: usize) -> Vec<(usize, usize, Text)> {
    let mut run: Vec<(usize, usize, Text)> = vec![];
    loop {
        let text = rstrip(slice(clean, floor, stop));
        let end = floor + text.len();
        if text.last() != Some(&';') {
            return run;
        }
        let a = if text.len() >= 1 { rlast(text, ';', text.len() - 1) } else { None };
        let b = text.iter().rposition(|&c| c == '{');
        let c = text.iter().rposition(|&c| c == '}');
        let begin = [a, b, c].iter().flatten().max().map_or(0, |m| m + 1);
        let raw = &clean[floor + begin..end];
        let statement = strip_ws(raw);
        let starts_bad = statement.first() == Some(&'#') || statement.starts_with(&ch("else")) || re(r"(?:if|while|for|do)\b").match_at(statement, 0).is_some();
        if statement.is_empty() || starts_bad {
            return run;
        }
        let lead = raw.len() - lstrip_ws(raw).len();
        run.insert(0, (floor + begin + lead, end, statement.to_vec()));
        stop = floor + begin;
        if begin == 0 {
            return run;
        }
    }
}

struct Guard {
    c: Text,
}

fn entry(part: &View, lp: &Loop) -> (Option<Guard>, usize, Vec<(usize, usize, Text)>) {
    let clean = &part.clean;
    let floor = part.opening + 1;
    let inside = simple_run(clean, lp.keyword, floor);
    let top = if inside.is_empty() { lp.keyword } else { inside[0].0 };
    let brace = rstrip(slice(clean, floor, top)).to_vec();
    let no = (None, lp.keyword, inside.clone());
    if brace.last() != Some(&'{') {
        return no;
    }
    let before = rstrip(&brace[..brace.len() - 1]);
    if before.last() != Some(&')') {
        return no;
    }
    let shut = floor + before.len() - 1;
    let (mut depth, mut at) = (0i64, shut as isize);
    while at >= floor as isize {
        depth += match clean[at as usize] {
            ')' => 1,
            '(' => -1,
            _ => 0,
        };
        if depth == 0 {
            break;
        }
        at -= 1;
    }
    let head = if at >= floor as isize { re(r"\bif\s*$").search(slice(clean, floor, at as usize), 0) } else { None };
    if at < floor as isize || head.is_none() {
        return no;
    }
    let at = at as usize;
    let guard = Guard { c: clean[at + 1..shut].to_vec() };
    let start = floor + head.unwrap()[0].unwrap();
    let mut run = simple_run(clean, start, floor);
    run.extend(inside);
    (Some(guard), start, run)
}

enum Flag {
    Own,
    Span(usize, usize),
}

fn guard_flag(part: &View, guard: &Guard, run: &[(usize, usize, Text)], lp: &Loop) -> Option<Flag> {
    let cond = collapse_ws(strip_ws(&guard.c));
    let limit = esc(&lp.limit);
    let test = format!(r"\(?\s*(?:{limit}\s*>\s*0|0\s*<\s*{limit})\s*\)?");
    if fullmatch(&format!(r"\(?\s*{test}\s*\)?"), &cond).is_some() {
        return Some(Flag::Own);
    }
    if fullmatch(IDENT, &cond).is_none() {
        return None;
    }
    let cs_ = st(&cond);
    for (begin, end, text) in run {
        if fullmatch(&format!(r"{cs_}\s*=\s*{test};"), &collapse_ws(text)).is_some() {
            let uses = re(&format!(r"\b{cs_}\b")).find_all(slice(&part.clean, part.opening, part.end)).len();
            return if uses == 3 { Some(Flag::Span(*begin, *end)) } else { None };
        }
    }
    None
}

fn in_spans(at: usize, nodes: &[&Node]) -> bool {
    nodes.iter().any(|n| n.start() <= at && at < n.stop())
}

fn written(clean: &[char], lp: &Loop, var: &str, steps: &[&Node]) -> bool {
    let pat = re(&format!(r"\b{var}\b"));
    let write = re(r"\s*(?:=(?!=)|[-+*/%&|^]=|<<=|>>=|\+\+|--|\[|\.)");
    let before = re(r"(?:&|\+\+|--)\s*$");
    for u in finditer(&pat, slice(clean, lp.opening + 1, lp.end), 0, usize::MAX) {
        let at = lp.opening + 1 + u[0].unwrap();
        if in_spans(at, steps) {
            continue;
        }
        let vlen = var.chars().count();
        if write.match_at(slice(clean, at + vlen, clean.len()), 0).is_some() || before.search(&clean[..at], 0).is_some() {
            return true;
        }
    }
    false
}

type Reduced = Vec<(String, (i128, Vec<Node>))>;

fn simple_text(n: &Node) -> Option<&Text> {
    match n {
        Node::Simple { text, .. } => Some(text),
        _ => None,
    }
}

fn reductions(part: &View, lp: &Loop, runv: &[(usize, usize, Text)], body: &[Node]) -> R<(Reduced, Option<Vec<Node>>)> {
    let clean = &part.clean;
    let assign = assign_re();
    let stepre = step_re();
    let starts: Vec<String> = runv.iter().filter_map(|(_, _, t)| assign.match_at(t, 0).map(|m| st(group(t, &m, 1)))).collect();
    let after = slice(clean, lp.tail_end, part.end);
    let mut steps: Vec<(String, Vec<Node>)> = vec![];
    for node in walked(body) {
        let step = simple_text(node).and_then(|t| {
            let t = strip_ws(t).to_vec();
            stepre.match_at(&t, 0).map(|m| st(group(&t, &m, 1)))
        });
        if let Some(v) = step {
            if v != lp.counter && starts.contains(&v) {
                if let Some(x) = steps.iter_mut().find(|x| x.0 == v) {
                    x.1.push(node.clone());
                } else {
                    steps.push((v, vec![node.clone()]));
                }
            }
        }
    }
    let mut reduced: Reduced = vec![];
    for (var, nodes) in &steps {
        let mut ks: Vec<i128> = vec![];
        for n in nodes {
            let t = strip_ws(simple_text(n).unwrap()).to_vec();
            let m = stepre.match_at(&t, 0).unwrap();
            let k = number(group(&t, &m, 2))?;
            if !ks.contains(&k) {
                ks.push(k);
            }
        }
        let wr = re(&format!(r"\b{var}\b"));
        let refs: Vec<&Node> = nodes.iter().collect();
        if ks.len() == 1 && wr.search(after, 0).is_none() && wr.search(&lp.cond, 0).is_none() && !written(clean, lp, var, &refs) {
            reduced.push((var.clone(), (ks[0], nodes.clone())));
        }
    }
    let first = body.iter().position(|n| has_jump(std::slice::from_ref(n)));
    let chain: Option<Vec<Node>> = first.map(|f| body[f..].to_vec());
    if let Some(f) = first {
        if walked(&body[..f]).iter().any(|n| matches!(n, Node::Label { .. })) {
            return Err(Fail::Bail);
        }
    }
    let place = chain.as_ref().map(|c| c[0].start());
    let names: Vec<String> = reduced.iter().map(|x| x.0.clone()).collect();
    for var in names {
        let (_k, nodes) = reduced.iter().find(|x| x.0 == var).unwrap().1.clone();
        let inside: Vec<&Node> = nodes
            .iter()
            .filter(|n| chain.as_ref().is_some_and(|c| c[0].start() <= n.start() && n.start() < c[c.len() - 1].stop()))
            .collect();
        let top: Vec<&Node> = body.iter().filter(|n| nodes.contains(n)).collect();
        let refs: Vec<&Node> = nodes.iter().collect();
        let pat = re(&format!(r"\b{var}\b"));
        let uses: Vec<usize> = finditer(&pat, slice(clean, lp.opening + 1, lp.end), 0, usize::MAX)
            .iter()
            .map(|m| lp.opening + 1 + m[0].unwrap())
            .filter(|&at| !in_spans(at, &refs))
            .collect();
        let ok = if chain.is_some() { inside.len() == nodes.len() } else { top.len() == 1 && nodes.len() == 1 };
        let limit = if chain.is_some() { place.unwrap() } else { nodes[0].start() };
        if !ok || uses.iter().any(|&u| u >= limit) {
            reduced.retain(|x| x.0 != var);
        }
    }
    Ok((reduced, chain))
}

fn expression(counter: &str, k: i128, base: &[char], whole: bool) -> R<String> {
    let scaled = if k == 1 { counter.to_string() } else { format!("{counter} * {k}") };
    let text = if number(base)? == 0 { scaled } else { format!("{scaled} + {}", st(base)) };
    Ok(if whole || text == counter { text } else { format!("({text})") })
}

fn outside_uses(part: &View, names: &BTreeSet<String>, spans: &[(usize, usize)]) -> bool {
    let clean = &part.clean;
    let mut cut: Vec<(usize, usize)> = spans.to_vec();
    for name in names {
        let pat = super::pattern_repairs::re_m(&format!(r"^[ \t]*[A-Za-z_][\w ]*?[ \t*]+{}\s*;", esc(&ch(name))));
        for m in finditer(&pat, clean, 0, usize::MAX) {
            cut.push((m[0].unwrap(), m[1].unwrap()));
        }
    }
    for name in names {
        let pat = re(&format!(r"\b{}\b", esc(&ch(name))));
        for m in finditer(&pat, slice(clean, part.opening, part.end), 0, usize::MAX) {
            let at = part.opening + m[0].unwrap();
            if !cut.iter().any(|&(a, b)| a <= at && at < b) {
                return true;
            }
        }
    }
    false
}

fn dedent(text: &[char], header: &[char], indent: &[char]) -> Text {
    let Some(at) = super::pattern_repairs::find_text(text, header, 0) else { return text.to_vec() };
    let opened = at + header.len() - 1;
    let Some(stop) = close(text, opened, '{', '}').filter(|&s| s != 0) else { return text.to_vec() };
    let mut lines: Vec<Text> = text[opened + 1..stop - 1].split(|&c| c == '\n').map(|x| x.to_vec()).collect();
    let mut prefix = indent.to_vec();
    prefix.extend(ch("        "));
    let inner: Vec<&Text> = lines[1..].iter().filter(|l| !strip_ws(l).is_empty()).collect();
    if !inner.is_empty() && inner.iter().all(|l| l.starts_with(&prefix)) {
        let first = lines[0].clone();
        let mut nl = vec![first];
        for l in &lines[1..] {
            nl.push(if !strip_ws(l).is_empty() { l[4..].to_vec() } else { l.clone() });
        }
        lines = nl;
    }
    let last = lines.len() - 1;
    if strip_ws(&lines[last]).is_empty() {
        lines[last] = indent.to_vec();
    }
    let mut out = text[..opened + 1].to_vec();
    for (i, l) in lines.iter().enumerate() {
        if i > 0 {
            out.push('\n');
        }
        out.extend_from_slice(l);
    }
    out.extend_from_slice(&text[stop - 1..]);
    out
}

fn for_edits(
    source: &[char],
    part: &View,
    lp: &Loop,
    guard: &Option<Guard>,
    guard_at: usize,
    runv: &[(usize, usize, Text)],
    starts: &[(String, (usize, usize, Text))],
) -> Option<Vec<E>> {
    let guard = guard.as_ref()?;
    let flag = guard_flag(part, guard, runv, lp)?;
    let tail_end = lp.tail_end;
    let shut = re(r"\s*\}").match_at(slice(&part.clean, tail_end, part.clean.len()), 0)?;
    let counter_start = &starts.iter().find(|x| x.0 == lp.counter).unwrap().1;
    let mut consumed: Vec<(usize, usize)> = vec![(counter_start.0, counter_start.1)];
    if let Flag::Span(b, e) = flag {
        consumed.push((b, e));
    }
    let mut edits: Vec<E> = consumed.iter().map(|&(b, e)| { let (l, r) = line_span(source, b, e); (l, r, vec![]) }).collect();
    let assign = assign_re();
    if runv.iter().any(|p| p.0 >= guard_at && assign.match_at(&p.2, 0).is_none()) {
        return None;
    }
    let step = lp.body.last().unwrap();
    let (l, r) = line_span(source, step.start(), step.stop());
    edits.push((l, r, vec![]));
    edits.push((guard_at, lp.opening + 1, ch(&format!("for ({0} = 0; {0} < {1}; {0}++) {{", lp.counter, st(&lp.limit)))));
    edits.push((lp.end - 1, tail_end + shut[1].unwrap(), vec!['}']));
    Some(edits)
}

fn apply_edits(source: &[char], edits: &[E]) -> R<Text> {
    let mut ordered: Vec<E> = edits.to_vec();
    ordered.sort();
    ordered.dedup();
    for w in ordered.windows(2) {
        if w[1].0 < w[0].1 {
            return Err(Fail::Bail);
        }
    }
    Ok(edit(source, &ordered))
}

fn indent_of(source: &[char], at: usize) -> Text {
    let line = source[..at].iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1);
    let tail = &source[line..];
    let n = tail.iter().take_while(|&&c| c == ' ' || c == '\t').count();
    tail[..n].to_vec()
}

fn children(source: &[char], part: &View, lp: &Loop) -> R<Vec<(&'static str, Text)>> {
    let clean = &part.clean;
    let counter = lp.counter.clone();
    let body: Vec<Node> = lp.body[..lp.body.len() - 1].to_vec();
    let (guard, guard_at, runv) = entry(part, lp);
    let assign = assign_re();
    let mut starts: Vec<(String, (usize, usize, Text))> = vec![];
    for (b, e, text) in &runv {
        if let Some(m) = assign.match_at(text, 0) {
            let v = st(group(text, &m, 1));
            let item = (*b, *e, group(text, &m, 2).to_vec());
            if let Some(x) = starts.iter_mut().find(|x| x.0 == v) {
                x.1 = item;
            } else {
                starts.push((v, item));
            }
        }
    }
    let Some(cs0) = starts.iter().find(|x| x.0 == counter) else { return Err(Fail::Bail) };
    if number(&cs0.1 .2)? != 0 {
        return Err(Fail::Bail);
    }
    let last = lp.body.last().unwrap().clone();
    if written(clean, lp, &counter, &[&last]) {
        return Err(Fail::Bail);
    }
    let (reduced, chain) = reductions(part, lp, &runv, &body)?;
    let mut switch: Option<E> = None;
    if let Some(chain) = &chain {
        let stepped: BTreeSet<String> = reduced.iter().map(|x| x.0.clone()).collect();
        let (cases, default, temps) = chain_cases(chain, &counter, &stepped)?;
        if let Some(cases) = cases {
            let span = (chain[0].start(), chain[chain.len() - 1].stop());
            if !outside_uses(part, &temps, &[span]) {
                let indent = indent_of(source, span.0);
                switch = Some((span.0, span.1, switch_text(&counter, &cases, &default, &indent)));
            }
        }
    }
    if (chain.is_some() && reduced.is_empty() && switch.is_none()) || !(!reduced.is_empty() || switch.is_some()) {
        return Err(Fail::Bail);
    }
    if !reduced.is_empty() {
        let mut names: BTreeSet<String> = reduced.iter().map(|x| x.0.clone()).collect();
        names.insert(counter.clone());
        let decl = re(&format!(r"^(?:{IDENT}[ \t*]+)+{IDENT}\s*;$"));
        let ident = re(IDENT);
        for (_b, _e, text) in &runv {
            if assign.match_at(text, 0).is_none()
                && decl.match_at(text, 0).is_none()
                && ident.find_all(text).iter().any(|m| names.contains(&st(&text[m[0].unwrap()..m[1].unwrap()])))
            {
                return Err(Fail::Bail);
            }
        }
    }
    let family = if !reduced.is_empty() { FAMILY } else { SWITCH_FAMILY };
    let mut reduce: Vec<E> = vec![];
    for (var, (k, nodes)) in &reduced {
        let st_ = &starts.iter().find(|x| &x.0 == var).unwrap().1;
        let (b, e) = line_span(source, st_.0, st_.1);
        reduce.push((b, e, vec![]));
        for node in nodes {
            let (b, e) = line_span(source, node.start(), node.stop());
            reduce.push((b, e, vec![]));
        }
        let refs: Vec<&Node> = nodes.iter().collect();
        let pat = re(&format!(r"\b{var}\b"));
        for u in finditer(&pat, slice(clean, lp.opening + 1, lp.end), 0, usize::MAX) {
            let at = lp.opening + 1 + u[0].unwrap();
            if in_spans(at, &refs) {
                continue;
            }
            let vlen = var.chars().count();
            let before = rstrip(&clean[..at]).last().copied();
            let after = lstrip_ws(&clean[(at + vlen).min(clean.len())..]).first().copied();
            let whole = before.map_or(true, |c| c == '(' || c == ',') && after.map_or(true, |c| c == ')' || c == ',');
            reduce.push((at, at + vlen, ch(&expression(&counter, *k, &st_.2, whole)?)));
        }
    }
    let mut chained: Vec<E> = reduce.iter().filter(|e| !switch.as_ref().is_some_and(|s| s.0 <= e.0 && e.0 < s.1)).cloned().collect();
    if let Some(s) = &switch {
        chained.push(s.clone());
    }
    let loops = for_edits(source, part, lp, &guard, guard_at, &runv, &starts);
    let header = ch(&format!("for ({0} = 0; {0} < {1}; {0}++) {{", counter, st(&lp.limit)));
    let indent = indent_of(source, guard_at);
    let mut kids: Vec<(Vec<E>, bool)> = vec![];
    for (edits, wanted) in [(&chained, switch.is_some()), (&reduce, true)] {
        if !wanted {
            continue;
        }
        let mut extras: Vec<Vec<E>> = vec![];
        if let Some(l) = &loops {
            if !l.is_empty() {
                extras.push(l.clone());
            }
        }
        extras.push(vec![]);
        for extra in extras {
            let as_for = !extra.is_empty();
            let mut all = edits.clone();
            all.extend(extra);
            kids.push((all, as_for));
        }
    }
    let mut out = vec![];
    for (edits, as_for) in kids {
        let text = match apply_edits(source, &edits) {
            Ok(t) => t,
            Err(Fail::Bail) => continue,
            Err(e) => return Err(e),
        };
        out.push((family, if as_for { dedent(&text, &header, &indent) } else { text }));
    }
    Ok(out)
}

/// `variants(source, name)`: `[(family, text)]`; `None`: Python raises (keep the Python).
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let r = (|| -> R<Vec<(Text, Text)>> {
        let mut result: Vec<(Text, Text)> = vec![];
        let mut seen: Vec<Text> = vec![source.to_vec()];
        for lp in loops_of(&part)? {
            let made = match children(source, &part, &lp) {
                Ok(m) => m,
                Err(Fail::Bail) => continue,
                Err(e) => return Err(e),
            };
            for (family, text) in made {
                if !seen.contains(&text) && result.len() < MAX_CHILDREN {
                    seen.push(text.clone());
                    result.push((ch(family), text));
                }
            }
        }
        Ok(result)
    })();
    r.ok()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "induction_reverse_reduction.variants" => {
            if a.len() != 2 || a.iter().any(|x| *x == "none") {
                return Some("ni".into());
            }
            Some(variants(&text(a[0]), &text(a[1])).map_or("ni".into(), |v| list(&v, |(f, t)| tuple(&[s(f), s(t)]))))
        }
        _ => None,
    }
}
