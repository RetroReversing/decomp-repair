//! result_constant_returns.py: a result local that only holds literals on the way to `return V;`, as constant returns.
//! Complete; `None` (`ni`) where Python raises something other than its own bail (a literal over 128 bits, a leading-zero
//! decimal, an empty `else if` parse).
use super::integer_repair_support::{edit, view, IDENT, NUMBER};
use super::pattern_repairs::{close, re, re_m, Edit};
use super::wave3_m_util::{find_ch, grp, int0, strip};
use super::{cs, escape};
use crate::scan::py_isspace;

type Text = Vec<char>;

const FAMILY: &str = "result_constant_returns";

enum Fail {
    Bail,
    Raise,
}

enum Node {
    S(usize, usize),
    B(usize, usize, Vec<Node>),
    If { start: usize, end: usize, then: Vec<Node>, other: Option<Vec<Node>>, then_close: usize },
}

impl Node {
    fn end(&self) -> usize {
        match self {
            Node::S(_, e) | Node::B(_, e, _) => *e,
            Node::If { end, .. } => *end,
        }
    }
}

fn parse(text: &[char], mut i: usize, stop: usize) -> Result<Vec<Node>, Fail> {
    let if_open = re(r"if\s*\(");
    let brace = re(r"\s*\{");
    let else_re = re(r"\s*else\b\s*");
    let mut nodes = vec![];
    while i < stop {
        while i < stop && py_isspace(text[i]) {
            i += 1;
        }
        if i >= stop {
            break;
        }
        if let Some(hit) = if_open.match_at(text, i) {
            let opening = hit[1].unwrap() - 1;
            let past = close(text, opening, '(', ')');
            let body = match past {
                Some(p) if p != 0 => brace.match_at(text, p),
                _ => None,
            };
            let Some(body) = body else { return Err(Fail::Bail) };
            let then_open = body[1].unwrap() - 1;
            let then_end = match close(text, then_open, '{', '}') {
                Some(e) if e != 0 => e,
                _ => return Err(Fail::Bail),
            };
            let then = parse(text, then_open + 1, then_end - 1)?;
            let (mut other, mut end) = (None, then_end);
            if let Some(tail) = else_re.match_at(text, then_end) {
                let tail_end = tail[1].unwrap();
                if text[tail_end.min(text.len())..].starts_with(&['i', 'f']) {
                    let mut rest = parse(text, tail_end, stop)?;
                    if rest.is_empty() {
                        return Err(Fail::Raise);
                    }
                    let sub = rest.swap_remove(0);
                    end = sub.end();
                    other = Some(vec![sub]);
                } else {
                    let other_open = tail_end;
                    if text.get(other_open) != Some(&'{') {
                        return Err(Fail::Bail);
                    }
                    let other_end = match close(text, other_open, '{', '}') {
                        Some(e) if e != 0 => e,
                        _ => return Err(Fail::Bail),
                    };
                    other = Some(parse(text, other_open + 1, other_end - 1)?);
                    end = other_end;
                }
            }
            nodes.push(Node::If { start: i, end, then, other, then_close: then_end - 1 });
            i = end;
            continue;
        }
        if text[i] == '{' {
            let end = match close(text, i, '{', '}') {
                Some(e) if e != 0 => e,
                _ => return Err(Fail::Bail),
            };
            nodes.push(Node::B(i, end, parse(text, i + 1, end - 1)?));
            i = end;
            continue;
        }
        let Some(end) = find_ch(text, ';', i, stop) else { return Err(Fail::Bail) };
        nodes.push(Node::S(i, end + 1));
        i = end + 1;
    }
    Ok(nodes)
}

type State = Option<u128>;

struct Walk<'a> {
    text: &'a [char],
    edits: Vec<Edit>,
    write: crate::pyre::Regex,
    literal: crate::pyre::Regex,
    ret: crate::pyre::Regex,
    ret_start: crate::pyre::Regex,
}

fn start_of(n: &Node) -> usize {
    match n {
        Node::S(s, _) | Node::B(s, _, _) => *s,
        Node::If { start, .. } => *start,
    }
}

impl<'a> Walk<'a> {
    fn full(p: &str) -> crate::pyre::Regex {
        re(&format!(r"(?:{p})\Z"))
    }

    fn is_ret(&self, a: usize, b: usize) -> bool {
        self.ret.match_at(strip(&self.text[a..b]), 0).is_some()
    }

    fn block(&mut self, nodes: &[Node], mut state: State) -> Result<(State, bool), Fail> {
        for (at, node) in nodes.iter().enumerate() {
            match node {
                Node::S(a, b) => {
                    let part = &self.text[*a..*b];
                    if self.ret.match_at(strip(part), 0).is_some() {
                        if let Some(v) = state {
                            let mut t = cs("return ");
                            t.extend(cs(&v.to_string()));
                            t.push(';');
                            self.edits.push((*a, *b, t));
                        }
                        return Ok((state, true));
                    }
                    if self.ret_start.match_at(part, 0).is_some() {
                        return Ok((state, true));
                    }
                    if let Some(lit) = self.literal.match_at(strip(part), 0) {
                        let s = strip(part);
                        let digits = grp(s, &lit, 1).unwrap();
                        let end = digits.iter().rposition(|c| !"uUlL".contains(*c)).map_or(0, |p| p + 1);
                        match int0(&digits[..end]) {
                            Ok(Some(v)) => state = Some(v),
                            _ => return Err(Fail::Raise),
                        }
                    } else if self.write.search(part, 0).is_some() {
                        state = None;
                    }
                }
                Node::B(_, _, inner) => {
                    let (s, done) = self.block(inner, state)?;
                    state = s;
                    if done {
                        return Ok((state, true));
                    }
                }
                Node::If { then, other, then_close, .. } => {
                    let last = nodes.get(at + 1);
                    let tail = other.is_none()
                        && at + 2 == nodes.len()
                        && matches!(last, Some(Node::S(..)))
                        && self.is_ret(start_of(last.unwrap()), last.unwrap().end());
                    let (then_state, then_done) = self.block(then, state)?;
                    if tail && !then_done {
                        if let (Some(ts), Some(s)) = (then_state, state) {
                            if ts != s {
                                self.edits.push((*then_close, *then_close, cs(&format!(" return {ts}; "))));
                                let l = last.unwrap();
                                self.edits.push((start_of(l), l.end(), cs(&format!("return {s};"))));
                                return Ok((state, true));
                            }
                        }
                    }
                    let (other_state, other_done) = match other {
                        Some(o) => self.block(o, state)?,
                        None => (state, false),
                    };
                    if then_done && other_done {
                        return Ok((state, true));
                    }
                    if then_done {
                        state = other_state;
                    } else if other_done {
                        state = then_state;
                    } else {
                        state = if then_state == other_state { then_state } else { None };
                    }
                }
            }
        }
        Ok((state, false))
    }
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let text = &part.clean;
    let region = &text[part.opening..part.end];
    if re_m(r"\b(?:for|while|do|switch|goto|case|default)\b|^\s*\w+\s*:(?!:)").search(region, 0).is_some() {
        return Some(vec![]);
    }
    let Some(past) = close(text, part.opening, '{', '}') else { return None };
    let nodes = match parse(text, part.opening + 1, past - 1) {
        Ok(n) => n,
        Err(Fail::Bail) => return Some(vec![]),
        Err(Fail::Raise) => return None,
    };
    let mut vars: Vec<Text> = vec![];
    for m in re(&format!(r"\breturn\s+({IDENT})\s*;")).find_all(region) {
        let v = region[m[2].unwrap()..m[3].unwrap()].to_vec();
        if !vars.contains(&v) {
            vars.push(v);
        }
    }
    let mut out = vec![];
    for var in vars {
        let v: String = var.iter().collect();
        let e: String = escape(&var).iter().collect();
        if re(&format!(r"(?&)\s*{e}\b")).search(region, 0).is_some() || re(&format!(r"\b{e}\s*=\s*{NUMBER}\s*;")).search(region, 0).is_none() {
            continue;
        }
        let _ = &v;
        let mut walk = Walk {
            text,
            edits: vec![],
            write: re(&format!(r"\b{v}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)|\b{v}\s*(?:\+\+|--)|(?:\+\+|--)\s*{v}\b")),
            literal: Walk::full(&format!(r"{v}\s*=\s*({NUMBER})\s*;")),
            ret: Walk::full(&format!(r"return\s+{v}\s*;")),
            ret_start: re(r"\s*return\b"),
        };
        match walk.block(&nodes, None) {
            Ok(_) => {}
            Err(Fail::Bail) => return Some(vec![]),
            Err(Fail::Raise) => return None,
        }
        if !walk.edits.is_empty() {
            out.push((FAMILY.to_string(), edit(source, &walk.edits)));
        }
    }
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "result_constant_returns.variants" => {
            let r = variants(&text(a[0]), &text(a[1]))?;
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
