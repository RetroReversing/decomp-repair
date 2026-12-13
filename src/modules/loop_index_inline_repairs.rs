//! loop_index_inline_repairs.py: write a loop's index arithmetic where it is used (`variants(source, name)`). The Python
//! `_value` calls `eval` on digits and arithmetic: the twin has its own parser for that language (int arithmetic with
//! `+ - * ** << >> & | ^ ~` and chained `<`/`>`), with i128 values. `ni` where Python would leave i128 (overflow, a
//! negative exponent that makes a float, a huge shift or power), `()` or deep nesting, a whitespace other than a space in
//! the evaluated text, or a decimal literal with a leading zero in a constant (Python's `int` raises).
use super::integer_repair_support::{edit, view};
use super::local_inline_repairs::{changed, plain};
use super::pattern_repairs::{finditer, group, re, re_m, span, Edit};
use super::wave21a_util::*;
use super::wave3_m_util::{fullmatch, int0, strip, sub};
use super::cs;
use std::collections::BTreeSet;

const FAMILY: &str = "loop_index_inline";
const LIMIT: usize = 8;
const ASSIGN: &str = r"^([ \t]*)([A-Za-z_]\w*)[ \t]*=[ \t]*([^;{}=][^;{}]*);[ \t]*\n";

// ---- the expression language `_value` evaluates -------------------------------------------------------------------
#[derive(Debug)]
enum Err {
    Caught,
    Bail,
}

enum Node {
    Num(i128),
    Un(char, Box<Node>),
    Bin(&'static str, Box<Node>, Box<Node>),
    Cmp(Box<Node>, Vec<(char, Node)>),
}

#[derive(Clone, PartialEq, Debug)]
enum Tok {
    Num(i128),
    Op(&'static str),
}

/// Tokens, `Err::Caught` for what Python's tokenizer or parser rejects (a SyntaxError).
fn tokens(t: &[char]) -> Result<Vec<Tok>, Err> {
    let mut out = vec![];
    let mut i = 0;
    while i < t.len() {
        let c = t[i];
        if c == ' ' {
            i += 1;
        } else if c.is_ascii_digit() {
            if c == '0' && i + 1 < t.len() && (t[i + 1] == 'x' || t[i + 1] == 'X') {
                let mut j = i + 2;
                while j < t.len() && t[j].is_ascii_hexdigit() {
                    j += 1;
                }
                if j == i + 2 {
                    return Err(Err::Caught);
                }
                let s: String = t[i + 2..j].iter().collect();
                let v = i128::from_str_radix(&s, 16).map_err(|_| Err::Bail)?;
                out.push(Tok::Num(v));
                i = j;
            } else {
                let mut j = i;
                while j < t.len() && t[j].is_ascii_digit() {
                    j += 1;
                }
                let s: String = t[i..j].iter().collect();
                if s.len() > 1 && s.starts_with('0') && s.chars().any(|c| c != '0') {
                    return Err(Err::Caught);
                }
                let v = s.parse::<i128>().map_err(|_| Err::Bail)?;
                out.push(Tok::Num(v));
                i = j;
            }
            if i < t.len() && (t[i].is_alphanumeric() || t[i] == '_') {
                return Err(Err::Caught);
            }
        } else {
            let two: String = t[i..(i + 2).min(t.len())].iter().collect();
            let op = match two.as_str() {
                "<<" => Some("<<"),
                ">>" => Some(">>"),
                "**" => Some("**"),
                "->" | "<>" => return Err(Err::Caught),
                _ => None,
            };
            if let Some(op) = op {
                out.push(Tok::Op(op));
                i += 2;
                continue;
            }
            let op = match c {
                '(' => "(",
                ')' => ")",
                '+' => "+",
                '-' => "-",
                '*' => "*",
                '&' => "&",
                '|' => "|",
                '^' => "^",
                '<' => "<",
                '>' => ">",
                '~' => "~",
                _ => return Err(Err::Caught),
            };
            out.push(Tok::Op(op));
            i += 1;
        }
    }
    Ok(out)
}

struct Parser {
    toks: Vec<Tok>,
    at: usize,
    depth: usize,
}

impl Parser {
    fn peek(&self) -> Option<&Tok> {
        self.toks.get(self.at)
    }
    fn op(&self) -> Option<&'static str> {
        match self.peek() {
            Some(Tok::Op(o)) => Some(*o),
            _ => None,
        }
    }
    fn comparison(&mut self) -> Result<Node, Err> {
        let first = self.level(0)?;
        let mut rest = vec![];
        while let Some(o @ ("<" | ">")) = self.op() {
            self.at += 1;
            rest.push((o.chars().next().unwrap(), self.level(0)?));
        }
        Ok(if rest.is_empty() { first } else { Node::Cmp(Box::new(first), rest) })
    }
    /// Binary levels: 0 `|`, 1 `^`, 2 `&`, 3 shifts, 4 `+ -`, 5 `*`.
    fn level(&mut self, n: usize) -> Result<Node, Err> {
        const OPS: [&[&str]; 6] = [&["|"], &["^"], &["&"], &["<<", ">>"], &["+", "-"], &["*"]];
        if n == 6 {
            return self.factor();
        }
        let mut left = self.level(n + 1)?;
        while let Some(o) = self.op() {
            if !OPS[n].contains(&o) {
                break;
            }
            self.at += 1;
            let right = self.level(n + 1)?;
            left = Node::Bin(o, Box::new(left), Box::new(right));
        }
        Ok(left)
    }
    fn factor(&mut self) -> Result<Node, Err> {
        match self.op() {
            Some(o @ ("+" | "-" | "~")) => {
                self.at += 1;
                self.depth += 1;
                if self.depth > 50 {
                    return Err(Err::Bail);
                }
                let inner = self.factor()?;
                self.depth -= 1;
                Ok(Node::Un(o.chars().next().unwrap(), Box::new(inner)))
            }
            _ => self.power(),
        }
    }
    fn power(&mut self) -> Result<Node, Err> {
        let base = self.atom()?;
        if self.op() == Some("**") {
            self.at += 1;
            self.depth += 1;
            if self.depth > 50 {
                return Err(Err::Bail);
            }
            let exp = self.factor()?;
            self.depth -= 1;
            return Ok(Node::Bin("**", Box::new(base), Box::new(exp)));
        }
        Ok(base)
    }
    fn atom(&mut self) -> Result<Node, Err> {
        match self.peek().cloned() {
            Some(Tok::Num(v)) => {
                self.at += 1;
                Ok(Node::Num(v))
            }
            Some(Tok::Op("(")) => {
                self.at += 1;
                if self.op() == Some(")") {
                    return Err(Err::Bail); // `()` is an empty tuple
                }
                self.depth += 1;
                if self.depth > 50 {
                    return Err(Err::Bail);
                }
                let inner = self.comparison()?;
                self.depth -= 1;
                if self.op() != Some(")") {
                    return Err(Err::Caught);
                }
                self.at += 1;
                Ok(inner)
            }
            _ => Err(Err::Caught),
        }
    }
}

fn eval(n: &Node) -> Result<i128, Err> {
    match n {
        Node::Num(v) => Ok(*v),
        Node::Un(o, a) => {
            let v = eval(a)?;
            match o {
                '+' => Ok(v),
                '-' => v.checked_neg().ok_or(Err::Bail),
                _ => Ok(!v),
            }
        }
        Node::Cmp(first, rest) => {
            let mut left = eval(first)?;
            for (o, node) in rest {
                let right = eval(node)?;
                let ok = if *o == '<' { left < right } else { left > right };
                if !ok {
                    return Ok(0);
                }
                left = right;
            }
            Ok(1)
        }
        Node::Bin(o, a, b) => {
            let (x, y) = (eval(a)?, eval(b)?);
            match *o {
                "+" => x.checked_add(y).ok_or(Err::Bail),
                "-" => x.checked_sub(y).ok_or(Err::Bail),
                "*" => x.checked_mul(y).ok_or(Err::Bail),
                "&" => Ok(x & y),
                "|" => Ok(x | y),
                "^" => Ok(x ^ y),
                "<<" => {
                    if y < 0 {
                        Err(Err::Caught)
                    } else if x == 0 {
                        Ok(0)
                    } else if y >= 127 {
                        Err(Err::Bail)
                    } else {
                        x.checked_mul(1i128 << y).ok_or(Err::Bail)
                    }
                }
                ">>" => {
                    if y < 0 {
                        Err(Err::Caught)
                    } else if y >= 128 {
                        Ok(if x < 0 { -1 } else { 0 })
                    } else {
                        Ok(x >> y)
                    }
                }
                _ => {
                    if y < 0 {
                        Err(Err::Bail)
                    } else if x == 0 || x == 1 {
                        Ok(if y == 0 { 1 } else { x })
                    } else if x == -1 {
                        Ok(if y % 2 == 0 { 1 } else { -1 })
                    } else if y > 200 {
                        Err(Err::Bail)
                    } else {
                        x.checked_pow(y as u32).ok_or(Err::Bail)
                    }
                }
            }
        }
    }
}

/// `_value(expression, constants)`: `Ok(None)` for Python's `None`.
fn value(expression: &[char], constants: &[(Text, i128)]) -> Result<Option<i128>, Bail> {
    let mut text = expression.to_vec();
    for (key, number) in constants {
        text = sub(&re(&format!(r"\b{}\b", esc(key))), &cs(&number.to_string()), &text, 0);
    }
    if re(r"[0-9xXa-fA-F\s()+\-*&|^<>~]+\Z").match_at(&text, 0).is_none() {
        return Ok(None);
    }
    let stripped = sub(&re(r"0[xX][0-9a-fA-F]+"), &[], &text, 0);
    if re(r"[A-Za-z_]").search(&stripped, 0).is_some() {
        return Ok(None);
    }
    if text.iter().any(|&c| c != ' ' && crate::scan::py_isspace(c)) {
        return Err(Bail);
    }
    let run = || -> Result<i128, Err> {
        let toks = tokens(&text)?;
        let mut p = Parser { toks, at: 0, depth: 0 };
        let tree = p.comparison()?;
        if p.at != p.toks.len() {
            return Err(Err::Caught);
        }
        eval(&tree)
    };
    match run() {
        Ok(v) => Ok(Some(v)),
        Err(Err::Caught) => Ok(None),
        Err(Err::Bail) => Err(Bail),
    }
}

// ---- the repairs ---------------------------------------------------------------------------------------------------
fn python_close(clean: &[char], opening: usize) -> Option<usize> {
    let mut depth = 0i64;
    for index in opening..clean.len() {
        if clean[index] == '{' {
            depth += 1;
        } else if clean[index] == '}' {
            depth -= 1;
            if depth == 0 {
                return Some(index);
            }
        }
    }
    None
}

/// `(do start, body start, body end, loop end)`.
fn loops(clean: &[char], base: usize, end: usize) -> Vec<(usize, usize, usize, usize)> {
    let region = &clean[base..end.min(clean.len())];
    let tail_re = re(r"\}\s*while\s*\([^;]*\)\s*;");
    let mut out = vec![];
    for m in finditer(&re(r"\bdo\s*\{"), region, 0, region.len()) {
        let opening = base + m[1].unwrap() - 1;
        let closing = python_close(clean, opening);
        let tail = match closing {
            Some(c) if c > 0 => tail_re.match_at(&clean[c..end.min(clean.len()).max(c)], 0),
            _ => None,
        };
        if let (Some(c), Some(t)) = (closing, tail) {
            out.push((base + m[0].unwrap(), opening + 1, c, c + t[1].unwrap()));
        }
    }
    out
}

fn depth_zero(clean: &[char], start: usize, position: usize) -> bool {
    let seg = &clean[start.min(clean.len())..position.max(start).min(clean.len())];
    seg.iter().filter(|&&c| c == '{').count() == seg.iter().filter(|&&c| c == '}').count()
}

fn names(expression: &[char]) -> BTreeSet<Text> {
    finditer(&re(r"(?<![\w.])[A-Za-z_]\w*"), expression, 0, expression.len()).iter().map(|m| expression[m[0].unwrap()..m[1].unwrap()].to_vec()).collect()
}

fn declarations(clean: &[char], local: &[char]) -> usize {
    let p = re_m(&format!(r"^[ \t]*(?:volatile\s+)?[A-Za-z_][\w ]*?[ *]+{}\s*;", st(local)));
    finditer(&p, clean, 0, clean.len()).len()
}

fn spelled(expression: &[char]) -> Text {
    if fullmatch(&[&cs(r"\w+")], 0, expression).is_some() {
        expression.to_vec()
    } else {
        let mut t = cs("(");
        t.extend_from_slice(expression);
        t.push(')');
        t
    }
}

fn limit_of(expression: &[char], body: &[char]) -> usize {
    let mut limit = body.len();
    for operand in names(expression) {
        let o = st(&operand);
        let found = re(&format!(
            r"(?<![*\w]){o}\s*(?:[-+*/|&^]|<<|>>)?=(?!=)|\b{o}\s*(?:\+\+|--)|(?:\+\+|--)\s*{o}\b|(?&)\s*{o}\b"
        ))
        .search(body, 0);
        if let Some(f) = found {
            limit = limit.min(f[0].unwrap());
        }
    }
    limit
}

fn word(local: &[char]) -> crate::pyre::Regex {
    re(&format!(r"\b{}\b", st(local)))
}

fn inline_temporaries(source: &[char], name: &[char]) -> Option<Text> {
    let part = view(source, name)?;
    let (clean, base) = (&part.clean, part.opening + 1);
    let assign = re_m(ASSIGN);
    let prefix = re(r"(?:temp|var)_");
    for (_do_start, start, stop, loop_end) in loops(clean, base, part.end) {
        let region = &clean[start..stop.max(start)];
        for m in finditer(&assign, region, 0, region.len()) {
            let local = group(region, &m, 2).to_vec();
            let (e0, e1) = span(&m, 3);
            let expression = strip(&source[start + e0..start + e1]).to_vec();
            let position = start + m[0].unwrap();
            if prefix.match_at(&local, 0).is_none() || !plain(&expression) || !depth_zero(clean, start, position) || names(&expression).contains(&local) {
                continue;
            }
            let after = start + m[1].unwrap();
            let body = &clean[after.min(stop)..stop.max(after.min(stop))];
            let limit = limit_of(&expression, body);
            let uses: Vec<usize> = finditer(&word(&local), body, 0, body.len()).iter().map(|u| after + u[0].unwrap()).collect();
            let whole = &clean[base..part.end];
            let others = finditer(&word(&local), whole, 0, whole.len()).len();
            let declared = declarations(whole, &local);
            let tail = &clean[stop.min(clean.len())..loop_end.max(stop).min(clean.len())];
            if uses.is_empty() || uses.iter().any(|&u| u - after >= limit) || changed(&st(&local), body) || others != uses.len() + 1 + declared || word(&local).search(tail, 0).is_some() {
                continue;
            }
            let mut edits: Vec<Edit> = vec![(position, start + m[1].unwrap(), vec![])];
            edits.extend(uses.iter().map(|&u| (u, u + local.len(), spelled(&expression))));
            return Some(edit(source, &edits));
        }
    }
    None
}

fn substitute_carried(source: &[char], name: &[char]) -> Result<Option<Text>, Bail> {
    let Some(part) = view(source, name) else { return Ok(None) };
    let (clean, base) = (&part.clean, part.opening + 1);
    let assign = re_m(ASSIGN);
    let prefix = re(r"(?:temp|var)_");
    for (do_start, start, stop, _loop_end) in loops(clean, base, part.end) {
        let region = &clean[start..stop.max(start)];
        let last = finditer(&assign, region, 0, region.len());
        let Some(bottom) = last.last() else { continue };
        if !strip(&region[bottom[1].unwrap()..]).is_empty() {
            continue;
        }
        let carried = group(region, bottom, 2).to_vec();
        let (e0, e1) = span(bottom, 3);
        let expression = strip(&source[start + e0..start + e1]).to_vec();
        if prefix.match_at(&carried, 0).is_none() || !plain(&expression) || names(&expression).contains(&carried) || !depth_zero(clean, start, start + bottom[0].unwrap()) {
            continue;
        }
        let before_region = &clean[base..do_start.max(base)];
        let before_re = re_m(&format!(r"^[ \t]*{}[ \t]*=[ \t]*([^;{{}}=][^;{{}}]*);[ \t]*\n[ \t]*$", st(&carried)));
        let Some(before) = before_re.search(before_region, 0) else { continue };
        let (i0, i1) = span(&before, 1);
        let initial = strip(&source[base + i0..base + i1]).to_vec();
        let mut constants: Vec<(Text, i128)> = vec![];
        let mut broke = false;
        let mut bad = false;
        let pre = &clean[base..base + before[0].unwrap()];
        for operand in names(&expression) {
            let o = st(&operand);
            let sets = finditer(&re_m(&format!(r"^[ \t]*{o}[ \t]*=[ \t]*(0[xX][0-9a-fA-F]+|[0-9]+)[ \t]*;")), pre, 0, pre.len());
            let writes = finditer(&re(&format!(r"(?<![*\w]){o}\s*(?:[-+*/|&^]|<<|>>)?=(?!=)")), before_region, 0, before_region.len());
            if sets.len() != 1 || writes.len() != 1 {
                broke = true;
                continue;
            }
            match int0(group(pre, &sets[0], 1)) {
                Ok(Some(v)) if v <= i128::MAX as u128 => constants.push((operand.clone(), v as i128)),
                _ => bad = true,
            }
        }
        if bad {
            return Err(Bail);
        }
        if broke {
            continue;
        }
        let init = value(&initial, &[])?;
        if init.is_none() || init != value(&expression, &constants)? {
            continue;
        }
        let body = &clean[start..start + bottom[0].unwrap()];
        let limit = limit_of(&expression, body);
        let uses: Vec<usize> = finditer(&word(&carried), body, 0, body.len()).iter().map(|u| start + u[0].unwrap()).collect();
        let whole = &clean[base..part.end];
        let outside = finditer(&word(&carried), whole, 0, whole.len()).len();
        let declared = declarations(whole, &carried);
        if uses.is_empty() || uses.iter().any(|&u| u - start >= limit) || changed(&st(&carried), body) || outside != uses.len() + 2 + declared {
            continue;
        }
        let mut edits: Vec<Edit> = vec![(base + before[0].unwrap(), base + before[1].unwrap(), vec![]), (start + bottom[0].unwrap(), start + bottom[1].unwrap(), vec![])];
        edits.extend(uses.iter().map(|&u| (u, u + carried.len(), spelled(&expression))));
        return Ok(Some(edit(source, &edits)));
    }
    Ok(None)
}

pub fn variants(source: &[char], name: &[char]) -> Result<Vec<(&'static str, Text)>, Bail> {
    let mut result: Vec<Text> = vec![];
    let mut seen: Vec<Text> = vec![source.to_vec()];
    let mut add = |text: &Option<Text>| {
        if let Some(t) = text {
            if !t.is_empty() && !seen.contains(t) {
                seen.push(t.clone());
                result.push(t.clone());
            }
        }
    };
    let carried = substitute_carried(source, name)?;
    for text in [carried.clone(), Some(source.to_vec())] {
        let mut current = text;
        while current.as_ref().map_or(false, |c| !c.is_empty()) {
            current = inline_temporaries(current.as_ref().unwrap(), name);
            add(&current);
        }
    }
    add(&carried);
    result.truncate(LIMIT);
    Ok(result.into_iter().map(|t| (FAMILY, t)).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::text;
    match name {
        "loop_index_inline_repairs.variants" => Some(variants(&text(a[0]), &text(a[1])).map_or("ni".to_string(), |r| encode(&r))),
        _ => None,
    }
}
