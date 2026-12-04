//! goto_tree_range_switch.py: m2c's `if`/`goto` tree of range tests over one variable, written as a `switch`.
//! Complete. Not reproducible: the Python picks the shared tail with `max(set(keys), key=(count, len))`, so two
//! different tails with the same count and length are chosen by string-hash order; this picks the first seen
//! (the generator keeps such ties out).
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{close, close_paren, re, slice, slice_from};
use super::wave13_c_util::*;
use super::wave3_m_util::{find_ch, lstrip, rfind_ch, rstrip, strip};
use super::{cs, escape};
use crate::scan::py_isspace;

const FAMILY: &str = "goto_tree_range_switch";
const MIN_ARMS: usize = 3;
const STEPS: usize = 500;
const TEST: &str = r"\s*(?:\(\s*s32\s*\)\s*)?([A-Za-z_]\w*)\s*(==|!=|<=|>=|<|>)\s*(0[xX][0-9a-fA-F]+|\d+)\s*\Z";
const CONSTANT: &str = r"([A-Za-z_]\w*)\s*=\s*(-?(?:0[xX][0-9a-fA-F]+|\d+))\s*;\Z";

/// `Unsupported` is the module's own exception (the answer is `[]`); `Raise` is Python raising (the answer is `ni`).
enum Fail { Unsupported, Raise }
type F<T> = Result<T, Fail>;
impl From<()> for Fail { fn from(_: ()) -> Fail { Fail::Raise } }

#[derive(Clone)]
enum Kind { Label(Text), Goto(Text), Jump(usize), IfNot(Text, usize), Statement(Text) }
#[derive(Clone)]
struct Item { kind: Kind, at: usize, end: usize }

fn test_match(t: &[char]) -> Option<Caps> { re(TEST).match_at(t, 0) }

fn skip(clean: &[char], mut at: usize) -> usize {
    while at < clean.len() && py_isspace(clean[at]) { at += 1; }
    at
}

fn flatten(clean: &[char], mut at: usize, end: usize, code: &mut Vec<Option<Item>>) -> F<()> {
    loop {
        while at < end && py_isspace(clean[at]) { at += 1; }
        if at >= end { return Ok(()); }
        at = statement(clean, at, end, code)?;
    }
}

fn statement(clean: &[char], at: usize, end: usize, code: &mut Vec<Option<Item>>) -> F<usize> {
    if let Some(label) = re(r"\s*([A-Za-z_]\w*)\s*:(?!:)").match_at(clean, at) {
        let l = g(clean, &label, 1);
        if txt(l) != "case" && txt(l) != "default" {
            code.push(Some(Item { kind: Kind::Label(l.to_vec()), at, end }));
            return Ok(label[1].unwrap());
        }
    }
    if at >= clean.len() { return Err(Fail::Raise); } // IndexError
    if clean[at] == '{' {
        let shut = close(clean, at, '{', '}').filter(|&s| s != 0).ok_or(Fail::Unsupported)?;
        flatten(clean, at + 1, shut - 1, code)?;
        return Ok(shut);
    }
    if clean[at] == ';' { return Ok(at + 1); }
    if re(r"(?:for|while|do|switch|case|default)\b").match_at(clean, at).is_some() { return Err(Fail::Unsupported); }
    if let Some(head) = re(r"if\s*\(").match_at(clean, at) {
        let h_end = head[1].unwrap();
        let shut = close_paren(clean, h_end - 1).filter(|&s| s != 0).ok_or(Fail::Unsupported)?;
        let jump = code.len();
        code.push(None);
        let mut after = skip(clean, shut);
        after = statement(clean, after, end, code)?;
        let cond = slice(clean, h_end, shut - 1).to_vec();
        if let Some(other) = re(r"\s*else\b").match_at(clean, after) {
            let leave = code.len();
            code.push(None);
            code[jump] = Some(Item { kind: Kind::IfNot(cond, code.len()), at, end });
            let next = skip(clean, other[1].unwrap());
            after = statement(clean, next, end, code)?;
            code[leave] = Some(Item { kind: Kind::Jump(code.len()), at, end });
        } else {
            code[jump] = Some(Item { kind: Kind::IfNot(cond, code.len()), at, end });
        }
        return Ok(after);
    }
    let stop = find_ch(clean, ';', at, end).ok_or(Fail::Unsupported)?;
    let text = clean[at..stop + 1].to_vec();
    if let Some(j) = re(r"goto\s+([A-Za-z_]\w*)\s*;\Z").match_at(&text, 0) {
        code.push(Some(Item { kind: Kind::Goto(g(&text, &j, 1).to_vec()), at, end }));
    } else if text.contains(&'{') {
        return Err(Fail::Unsupported);
    } else {
        code.push(Some(Item { kind: Kind::Statement(text), at, end }));
    }
    Ok(stop + 1)
}

fn compare(op: &[char], a: i128, b: i128) -> bool {
    match txt(op).as_str() { "==" => a == b, "!=" => a != b, "<" => a < b, "<=" => a <= b, ">" => a > b, _ => a >= b }
}

/// `_run`: (constant assignments in the order of their last write, index of the first other statement).
fn run(code: &[Item], labels: &[(Text, usize)], var: &[char], value: i128, mut at: usize) -> F<(Vec<(Text, Text)>, usize)> {
    let mut state: Vec<(Text, Text)> = vec![];
    for _ in 0..STEPS {
        if at >= code.len() { return Ok((state, at)); }
        match &code[at].kind {
            Kind::Label(_) => at += 1,
            Kind::Goto(d) => at = labels.iter().rev().find(|(n, _)| n == d).ok_or(Fail::Unsupported)?.1,
            Kind::Jump(d) => at = *d,
            Kind::IfNot(cond, d) => {
                let Some(t) = test_match(cond) else { return Ok((state, at)) };
                if g(cond, &t, 1) != var { return Ok((state, at)); }
                at = if compare(g(cond, &t, 2), value, num(g(cond, &t, 3))?) { at + 1 } else { *d };
            }
            Kind::Statement(d) => {
                let Some(c) = re(CONSTANT).match_at(d, 0) else { return Ok((state, at)) };
                if g(d, &c, 1) == var { return Ok((state, at)); }
                let n = g(d, &c, 1).to_vec();
                state.retain(|(k, _)| *k != n);
                state.push((n, g(d, &c, 2).to_vec()));
                at += 1;
            }
        }
    }
    Err(Fail::Unsupported)
}

/// `_tail`: the source that runs from statement `at` to its return, or to the end of the function.
fn tail(source: &[char], clean: &[char], code: &[Item], at: usize, closing: usize) -> F<Text> {
    if at >= code.len() { return Ok(vec![]); }
    let (start, end) = (code[at].at, code[at].end);
    let mut text = rstrip(slice(source, start, end)).to_vec();
    let mut plain = rstrip(slice(clean, start, end)).to_vec();
    let returns = re(r"\breturn\b\s*;").search(&plain, 0).is_some();
    let depth_zero: Vec<usize> = re(r"\breturn\s*;").find_all(&plain).iter().map(|h| h[0].unwrap())
        .filter(|&s| plain[..s].iter().filter(|&&c| c == '{').count() == plain[..s].iter().filter(|&&c| c == '}').count()).collect();
    if let Some(&z) = depth_zero.first() {
        text = rstrip(slice(&text, 0, z)).to_vec();
        plain = plain[..z].to_vec();
    } else if returns || end != closing {
        return Err(Fail::Unsupported);
    }
    if re(r"\b(?:goto|return|break|continue)\b|(?m:^\s*[A-Za-z_]\w*\s*:(?!:))").search(&plain, 0).is_some() { return Err(Fail::Unsupported); }
    Ok(text)
}

/// `_indented(text, indent)`.
fn indented(text: &[char], indent: &[char]) -> Text {
    let trimmed: &[char] = {
        let a = text.iter().position(|&c| c != '\n').unwrap_or(text.len());
        let b = text.iter().rposition(|&c| c != '\n').map_or(a, |p| p + 1);
        &text[a..b]
    };
    let lines: Vec<&[char]> = trimmed.split(|&c| c == '\n').collect();
    let common = lines[1..].iter().filter(|l| !strip(l).is_empty()).map(|l| l.len() - lstrip(l).len()).min().unwrap_or(0);
    let mut out: Text = indent.to_vec();
    out.extend_from_slice(strip(lines[0]));
    for l in &lines[1..] {
        out.push('\n');
        if !strip(l).is_empty() { out.extend_from_slice(indent); out.extend_from_slice(slice_from(l, common)); }
    }
    out
}

fn label(low: i128, high: i128) -> String {
    let number = |n: i128| if n < 10 { n.to_string() } else { format!("0x{:X}", n) };
    if low == high { format!("case {}:", number(low)) } else { format!("case {} ... {}:", number(low), number(high)) }
}

struct Arm { low: Option<i128>, high: Option<i128>, kept: Vec<(Text, Text)>, key: Text, tail: Text }
impl Arm { fn same(&self, o: &Arm) -> bool { self.kept == o.kept && self.key == o.key } }

fn inner(source: &[char], name: &[char]) -> F<Vec<(Text, Text)>> {
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    if re(&format!(r"\bvoid\s+{}\s*\(", txt(&escape(name)))).search(&part.clean, 0).is_none() { return Ok(vec![]); }
    let clean = &part.clean;
    let Some(closing) = rfind_ch(clean, '}', 0, part.end) else { return Ok(vec![]) };
    if !has(part.body(), "goto") { return Ok(vec![]); }
    let Some(first) = re(r"\bif\s*\(").search(&clean[..closing], part.opening + 1) else { return Ok(vec![]) };
    let (f_start, f_end) = (first[0].unwrap(), first[1].unwrap());
    if slice(clean, part.opening + 1, f_start).contains(&'{') { return Ok(vec![]); }
    let shut = close_paren(clean, f_end - 1).filter(|&s| s != 0);
    let test = shut.and_then(|s| { let t = slice(clean, f_end, s - 1); test_match(t).map(|c| (t.to_vec(), c)) });
    let Some((tt, tc)) = test else { return Ok(vec![]) };
    let var = g(&tt, &tc, 1).to_vec();
    let mut raw: Vec<Option<Item>> = vec![];
    let result: F<Vec<(Option<i128>, Option<i128>, Vec<(Text, Text)>, Text)>> = (|| {
        flatten(clean, f_start, closing, &mut raw)?;
        let code: Vec<Item> = raw.iter().map(|i| i.clone().ok_or(Fail::Raise)).collect::<F<_>>()?;
        let mut labels: Vec<(Text, usize)> = vec![];
        for (i, it) in code.iter().enumerate() { if let Kind::Label(n) = &it.kind { labels.push((n.clone(), i)); } }
        let mut edges: Vec<i128> = vec![];
        for it in &code {
            if let Kind::IfNot(cond, _) = &it.kind {
                if let Some(f) = test_match(cond) {
                    if g(cond, &f, 1) == var.as_slice() {
                        let value = num(g(cond, &f, 3))?;
                        let add: Vec<i128> = match txt(g(cond, &f, 2)).as_str() {
                            "<" | ">=" => vec![value], "<=" | ">" => vec![value + 1], _ => vec![value, value + 1],
                        };
                        for v in add { if !edges.contains(&v) { edges.push(v); } }
                    }
                }
            }
        }
        edges.sort();
        if edges.is_empty() { return Ok(vec![]); }
        let mut spans: Vec<(Option<i128>, Option<i128>)> = vec![(None, Some(edges[0] - 1))];
        for w in edges.windows(2) { spans.push((Some(w[0]), Some(w[1] - 1))); }
        spans.push((Some(*edges.last().unwrap()), None));
        let mut runs = vec![];
        for (low, high) in spans {
            let (state, at) = run(&code, &labels, &var, low.or(high).unwrap(), 0)?;
            runs.push((low, high, state, tail(source, clean, &code, at, closing)?));
        }
        Ok(runs)
    })();
    let runs = result?;
    if runs.is_empty() { return Ok(vec![]); }
    let squash_ws = |t: &[char]| -> Text { t.iter().copied().filter(|&c| !py_isspace(c)).collect() };
    let keys: Vec<Text> = runs.iter().map(|r| squash_ws(&r.3)).collect();
    let mut shared: &Text = &keys[0];
    let mut best = (0usize, 0usize);
    for k in &keys {
        let score = (keys.iter().filter(|x| *x == k).count(), k.len());
        if score > best { best = score; shared = k; }
    }
    let shared = shared.clone();
    let mut arms: Vec<Arm> = vec![];
    for ((low, high, state, tl), key) in runs.into_iter().zip(keys) {
        let kept: Vec<(Text, Text)> = state.into_iter().filter(|(n, _)| key == shared || re(&format!(r"\b{}\b", txt(n))).search(&tl, 0).is_some()).collect();
        let cand = Arm { low, high, kept, key, tail: tl };
        match arms.last_mut() {
            Some(last) if last.same(&cand) => last.high = cand.high,
            _ => arms.push(cand),
        }
    }
    let (default, lastarm) = (&arms[0], arms.last().unwrap());
    if !default.same(lastarm) || default.key == shared { return Ok(vec![]); }
    let cases: Vec<&Arm> = if arms.len() > 2 { arms[1..arms.len() - 1].iter().filter(|a| !a.same(default)).collect() } else { vec![] };
    if cases.len() < MIN_ARMS || cases.iter().filter(|a| a.key == shared).count() < 2 { return Ok(vec![]); }
    let line_start = rfind_ch(source, '\n', 0, f_start).map_or(0, |p| p + 1);
    let indent_found: Text = source[line_start..].iter().copied().take_while(|&c| c == ' ' || c == '\t').collect();
    let indent: Text = if indent_found.is_empty() { cs("    ") } else { indent_found };
    let step = cs("    ");
    let mut lines: Vec<Text> = vec![cs(&format!("switch ({}) {{", txt(&var)))];
    let ind = txt(&indent);
    let body = |arm: &Arm, lines: &mut Vec<Text>| {
        for (variable, value) in &arm.kept { lines.push(cs(&format!("{ind}    {} = {};", txt(variable), txt(value)))); }
        if arm.key == shared {
            lines.push(cs(&format!("{ind}    break;")));
        } else {
            if !arm.tail.is_empty() {
                let mut i2 = indent.clone();
                i2.extend_from_slice(&step);
                lines.push(indented(&arm.tail, &i2));
            }
            lines.push(cs(&format!("{ind}    return;")));
        }
    };
    for arm in &cases {
        lines.push(cs(&format!("{ind}{}", label(arm.low.unwrap(), arm.high.unwrap()))));
        body(arm, &mut lines);
    }
    lines.push(cs(&format!("{ind}default:")));
    body(default, &mut lines);
    lines.push(cs(&format!("{ind}}}")));
    let joined = &cases.iter().find(|a| a.key == shared).unwrap().tail;
    let mut text: Text = lines.join(&'\n');
    if !joined.is_empty() { text.push('\n'); text.extend(indented(joined, &indent)); }
    let stop = rstrip(slice(source, 0, closing)).len();
    Ok(vec![(cs(FAMILY), edit(source, &[(f_start, stop, text)]))])
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> R<Vec<(Text, Text)>> {
    match inner(source, name) { Ok(v) => Ok(v), Err(Fail::Unsupported) => Ok(vec![]), Err(Fail::Raise) => Err(()) }
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "goto_tree_range_switch.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Ok(v) => list(&v, |(f, t)| tuple(&[s(f), s(t)])),
            Err(()) => "ni".into(),
        }),
        _ => None,
    }
}
