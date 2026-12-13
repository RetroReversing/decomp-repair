//! branch_join_arm_rewrites.py: three m2c shapes of a branch whose arms the compiler merged afterwards, written as the arms
//! the game had (`condition_bit_arm_tests`, `switch_assign_if_chain`, `negated_chain_switch`).
//! Complete. The Python catches `ValueError`/`TypeError`/`IndexError` per family (a family that raises gives nothing); the
//! port reproduces those (`Exc::Caught`) at the places the Python can raise them. A literal beyond 128 bits or statement
//! nesting beyond 300 levels (the Python's recursion error) is handed back.
use super::csource::{blank, find};
use super::pattern_repairs::{re, re_m};
use super::wave3_m_util::int0;
use super::{cs, escape};
use crate::pyre::Regex;
use crate::scan::py_isspace;
use std::collections::BTreeSet;

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;
/// `FAMILY_TESTS`.
pub const FAMILY_TESTS: &str = "condition_bit_arm_tests";
/// `FAMILY_CHAIN`.
pub const FAMILY_CHAIN: &str = "switch_assign_if_chain";
/// `FAMILY_SWITCH`.
pub const FAMILY_SWITCH: &str = "negated_chain_switch";
const LIMIT: usize = 12;
const IDENT: &str = r"[A-Za-z_]\w*";
const NUMBER: &str = r"-?(?:0[xX][0-9a-fA-F]+|\d+)[uUlL]*";
const MAX_DEPTH: usize = 300;

/// A Python exception inside a family: `Caught` ones the module's own `try` swallows, `Ni` ones it does not (or the port
/// cannot follow).
#[derive(Debug, PartialEq)]
pub enum Exc {
    Caught,
    Ni,
}

type R<T> = Result<T, Exc>;

fn pat(p: &str) -> String {
    p.replace("@I", IDENT).replace("@N", NUMBER)
}

fn pre(p: &str) -> Regex {
    re(&pat(p))
}

fn fm(p: &str, t: &[char]) -> Option<Caps> {
    re(&format!("(?:{})\\Z", pat(p))).match_at(t, 0)
}

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn g<'a>(t: &'a [char], m: &[Option<usize>], n: usize) -> &'a [char] {
    &t[m[2 * n].unwrap()..m[2 * n + 1].unwrap()]
}

fn gt<'a>(t: &'a [char], m: &[Option<usize>], n: usize) -> Option<&'a [char]> {
    match (m.get(2 * n).copied().flatten(), m.get(2 * n + 1).copied().flatten()) {
        (Some(a), Some(b)) => Some(&t[a..b]),
        _ => None,
    }
}

fn sl(t: &[char], a: usize, b: usize) -> &[char] {
    let (a, b) = (a.min(t.len()), b.min(t.len()));
    if a >= b { &t[0..0] } else { &t[a..b] }
}

fn strip(t: &[char]) -> &[char] {
    super::csource::strip(t)
}

fn splice(t: &[char], start: usize, end: usize, repl: &[char]) -> Text {
    let mut out = t[..start.min(t.len())].to_vec();
    out.extend_from_slice(repl);
    out.extend_from_slice(&t[end.min(t.len())..]);
    out
}

/// `int(text.rstrip('uUlL'), 0)` for a NUMBER token.
fn number_value(t: &[char]) -> R<i128> {
    let mut end = t.len();
    while end > 0 && "uUlL".contains(t[end - 1]) {
        end -= 1;
    }
    let body = &t[..end];
    let (neg, digits) = if body.first() == Some(&'-') { (true, &body[1..]) } else { (false, body) };
    match int0(digits) {
        Err(()) => Err(Exc::Caught),
        Ok(Some(v)) if v <= i128::MAX as u128 => Ok(if neg { -(v as i128) } else { v as i128 }),
        Ok(_) => Err(Exc::Ni),
    }
}

fn ws(t: &[char], mut i: usize) -> usize {
    while i < t.len() && py_isspace(t[i]) {
        i += 1;
    }
    i
}

/// `_close(t, i, left, right)`: just past the closer that brings the depth to zero (tested after a closer).
fn close(t: &[char], i: usize, left: char, right: char) -> Option<usize> {
    let mut depth = 0i64;
    for j in i..t.len() {
        if t[j] == left {
            depth += 1;
        } else if t[j] == right {
            depth -= 1;
            if depth == 0 {
                return Some(j + 1);
            }
        }
    }
    None
}

struct Ctx {
    head: Regex,
    else_: Regex,
    do_: Regex,
    while_open: Regex,
    label: Regex,
    not_label: Regex,
}

impl Ctx {
    fn new() -> Ctx {
        Ctx {
            head: re(r"(if|switch|while|for)\s*\("),
            else_: re(r"else\b"),
            do_: re(r"do\b"),
            while_open: re(r"\s*while\s*\("),
            label: pre(r"(?:case\s+[^:;{}]+|default|@I)\s*:(?!:)"),
            not_label: re(r"(?:if|else|while|for|do|switch|return|goto|break|continue)\b"),
        }
    }

    /// `_stmt(t, i)`: end (exclusive) of the statement starting at `i` in blanked text.
    fn stmt(&self, t: &[char], i: usize, depth: usize) -> R<Option<usize>> {
        if depth > MAX_DEPTH {
            return Err(Exc::Ni);
        }
        let i = ws(t, i);
        if i >= t.len() {
            return Ok(None);
        }
        if t[i] == '{' {
            return Ok(close(t, i, '{', '}'));
        }
        if let Some(head) = self.head.match_at(t, i) {
            let Some(paren) = close(t, head[1].unwrap() - 1, '(', ')') else { return Ok(None) };
            let Some(end) = self.stmt(t, paren, depth + 1)? else { return Ok(None) };
            if g(t, &head, 1) == ['i', 'f'] {
                let nxt = ws(t, end);
                if self.else_.match_at(t, nxt).is_some() {
                    return self.stmt(t, nxt + 4, depth + 1);
                }
            }
            return Ok(Some(end));
        }
        if self.do_.match_at(t, i).is_some() {
            let Some(end) = self.stmt(t, i + 2, depth + 1)? else { return Ok(None) };
            let Some(m) = self.while_open.match_at(t, end) else { return Ok(None) };
            let paren = close(t, m[1].unwrap() - 1, '(', ')');
            let semi = paren.map(|p| ws(t, p));
            return Ok(match semi {
                Some(s) if s < t.len() && t[s] == ';' => Some(s + 1),
                _ => None,
            });
        }
        if let Some(label) = self.label.match_at(t, i) {
            if self.not_label.match_at(t, i).is_none() {
                return Ok(Some(label[1].unwrap()));
            }
        }
        let mut depth_b = 0i64;
        for j in i..t.len() {
            let c = t[j];
            if c == '(' || c == '[' {
                depth_b += 1;
            } else if c == ')' || c == ']' {
                depth_b -= 1;
            } else if c == '{' && depth_b == 0 {
                return Ok(None);
            } else if c == ';' && depth_b == 0 {
                return Ok(Some(j + 1));
            }
        }
        Ok(None)
    }

    /// `_items(t, start, end)`: the statements of the block whose braces are at `start` and `end - 1`.
    fn items(&self, t: &[char], start: usize, end: usize) -> R<Option<Vec<(usize, usize)>>> {
        let (mut out, mut i) = (vec![], start + 1);
        loop {
            i = ws(t, i);
            if i + 1 >= end {
                return Ok(Some(out));
            }
            let e = self.stmt(t, i, 0)?;
            match e {
                Some(e) if e + 1 <= end => {
                    out.push((i, e));
                    i = e;
                }
                _ => return Ok(None),
            }
        }
    }

    /// `_if_parts(t, s, e)`: (condition span, then span, else span or None).
    #[allow(clippy::type_complexity)]
    fn if_parts(&self, t: &[char], s: usize, e: usize) -> R<Option<((usize, usize), (usize, usize), Option<(usize, usize)>)>> {
        let Some(m) = re(r"if\s*\(").match_at(t, s) else { return Ok(None) };
        let paren = close(t, m[1].unwrap() - 1, '(', ')').ok_or(Exc::Caught)?;
        let then_start = ws(t, paren);
        let Some(then_end) = self.stmt(t, then_start, 0)? else { return Ok(None) };
        let nxt = ws(t, then_end);
        if nxt < e && self.else_.match_at(t, nxt).is_some() {
            let else_start = ws(t, nxt + 4);
            return Ok(Some(((m[1].unwrap(), paren - 1), (then_start, then_end), Some((else_start, e)))));
        }
        Ok(Some(((m[1].unwrap(), paren - 1), (then_start, then_end), None)))
    }
}

/// `_blocks(t, opening, end)`: (start, stop) of every `{...}` in `t[opening:end]`.
fn blocks(t: &[char], opening: usize, end: usize) -> Vec<(usize, usize)> {
    let mut out = vec![];
    for (k, &c) in sl(t, opening, end).iter().enumerate() {
        if c == '{' {
            let start = opening + k;
            if let Some(stop) = close(t, start, '{', '}') {
                out.push((start, stop));
            }
        }
    }
    out
}

fn indent(source: &[char], at: usize) -> Text {
    let line = source[..at.min(source.len())].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
    source[line..].iter().copied().take_while(|&c| c == ' ' || c == '\t').collect()
}

fn mentions(text: &[char], var: &[char]) -> usize {
    re(&format!(r"(?<![\w.>]){}\b", esc(var))).find_all(text).len()
}

fn written(name: &[char], text: &[char]) -> bool {
    let n = esc(name);
    re(&format!(r"(?<![\w.>]){n}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)")).search(text, 0).is_some()
        || re(&format!(r"(?:\+\+|--)\s*{n}\b|\b{n}\s*(?:\+\+|--)|(?&)\s*{n}\b")).search(text, 0).is_some()
}

fn plain_statement(text: &[char]) -> bool {
    let keyword = re(r"\b(?:if|else|switch|case|default|while|for|do|goto|return|break|continue)\b");
    let mut e = text.len();
    while e > 0 && py_isspace(text[e - 1]) {
        e -= 1;
    }
    keyword.search(text, 0).is_none() && !text.contains(&'{') && e > 0 && text[e - 1] == ';'
}

fn decl_count(t: &[char], opening: usize, end: usize, var: &[char]) -> usize {
    re_m(&format!(r"^[ \t]*[A-Za-z_][\w ]*?[ \t]+{}[ \t]*;", esc(var))).find_all(sl(t, opening, end)).len()
}

fn drop_declaration(source: &[char], opening: usize, var: &[char]) -> Text {
    let r = re_m(&format!(r"^[ \t]*(?:[A-Za-z_][\w ]*?)[ \t]+{}[ \t]*;[ \t]*\n", esc(var)));
    if let Some(m) = r.search(source, opening) {
        if mentions(&source[opening.min(source.len())..], var) == 1 {
            return splice(source, m[0].unwrap(), m[1].unwrap(), &[]);
        }
    }
    source.to_vec()
}

/// `_span(source, name)`: the `{` of the function's body and the end of its text.
fn span(source: &[char], name: &[char]) -> Option<(usize, usize)> {
    let s = find(source, name)?;
    let clean = blank(source);
    let region = sl(&clean, s.0, s.1);
    let head = re(&format!(r"\b{}\s*\([^\{{}};]*\)\s*\{{", esc(name))).search(region, 0)?;
    Some((s.0 + head[1].unwrap() - 1, s.1))
}

fn apply(source: &[char], edits: &[(usize, usize, Text)]) -> Text {
    let mut e = edits.to_vec();
    e.sort();
    let mut out = source.to_vec();
    for (a, b, t) in e.into_iter().rev() {
        out = splice(&out, a, b, &t);
    }
    out
}

fn join_lines(lines: &[Text]) -> Text {
    lines.concat()
}

fn arm_tests(source: &[char], name: &[char], cx: &Ctx) -> R<Vec<(String, Text)>> {
    let mut out = vec![];
    let Some((opening, end)) = span(source, name) else { return Ok(out) };
    let t = blank(source);
    let assign = pre(r"(@I)\s*=(?!=)\s*([^;{}]+?)\s*;");
    for (b_start, b_end) in blocks(&t, opening, end) {
        let Some(items) = cx.items(&t, b_start, b_end)? else { continue };
        if items.is_empty() {
            continue;
        }
        for k in 0..items.len() {
            let (s, e) = items[k];
            let Some(parts) = cx.if_parts(&t, s, e)? else { continue };
            let Some(else_span) = parts.2 else { continue };
            let mut arms: Vec<(usize, usize, (usize, usize), Text, Text)> = vec![];
            for (a_start, a_end) in [parts.1, else_span] {
                if a_start >= t.len() {
                    return Err(Exc::Caught);
                }
                if t[a_start] != '{' {
                    break;
                }
                let Some(inner) = cx.items(&t, a_start, a_end)? else { break };
                if inner.is_empty() {
                    break;
                }
                let last = inner[inner.len() - 1];
                let text = strip(sl(source, last.0, last.1)).to_vec();
                let Some(m) = fm(r"(@I)\s*=(?!=)\s*([^;{}]+?)\s*;", &text) else { break };
                let _ = &assign;
                arms.push((a_start, a_end, last, g(&text, &m, 1).to_vec(), g(&text, &m, 2).to_vec()));
            }
            if arms.len() != 2 || arms[0].3 != arms[1].3 {
                continue;
            }
            let var = arms[0].3.clone();
            let mut between: Vec<(usize, usize)> = vec![];
            let mut test: Option<(usize, usize, bool, (usize, usize))> = None;
            for &(s2, e2) in &items[k + 1..] {
                let text = sl(&t, s2, e2);
                if let Some(m) = pre(&format!(r"if\s*\(\s*(!\s*)?{}\s*\)", esc(&var))).match_at(text, 0) {
                    if let Some(p) = cx.if_parts(&t, s2, e2)? {
                        if p.2.is_none() {
                            test = Some((s2, e2, m[2].is_some(), p.1));
                        }
                    }
                    break;
                }
                if mentions(text, &var) != 0 || !plain_statement(text) {
                    break;
                }
                between.push((s2, e2));
            }
            let Some(test) = test else { continue };
            if mentions(sl(&t, opening, end), &var) != 3 + decl_count(&t, opening, end, &var) {
                continue;
            }
            let stmts: Vec<Text> = between.iter().map(|&(a, b)| sl(source, a, b).to_vec()).collect();
            let exprs: Vec<&Text> = arms.iter().map(|a| &a.4).collect();
            let memory_re = re(r"->|\*|\[|[A-Za-z_)\]]\s*\.");
            let memory = exprs.iter().any(|x| memory_re.search(x, 0).is_some());
            let joined: Text = stmts.iter().map(|x| x.as_slice()).collect::<Vec<_>>().join(&' ');
            let id_re = re(IDENT);
            if exprs.iter().any(|x| id_re.find_all(x).iter().any(|m| written(g(x, m, 0), &joined))) {
                continue;
            }
            if memory && stmts.iter().any(|x| re(r"(?<![=!<>])=(?!=)").search(x, 0).is_some()) {
                continue;
            }
            let then_text = sl(source, test.3 .0, test.3 .1);
            let mut edits: Vec<(usize, usize, Text)> = vec![];
            for (_, _, (ls, le), _, expr) in &arms {
                let pad = indent(source, *ls);
                let cond: Text = if test.2 { [cs("!("), expr.clone(), cs(")")].concat() } else { expr.clone() };
                let mut added: Text = vec![];
                for x in &stmts {
                    added.extend_from_slice(strip(x));
                    added.push('\n');
                    added.extend_from_slice(&pad);
                }
                added.extend(cs("if ("));
                added.extend_from_slice(&cond);
                added.extend(cs(")\n"));
                added.extend_from_slice(&pad);
                added.extend_from_slice(strip(then_text));
                edits.push((*ls, *le, added));
            }
            let first_start = between.first().map_or(test.0, |b| b.0);
            let line = source[..first_start.min(source.len())].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
            edits.push((line, test.1, vec![]));
            let child = apply(source, &edits);
            let child = drop_declaration(&child, opening, &var);
            if child != source {
                out.push((FAMILY_TESTS.to_string(), child));
            }
        }
    }
    Ok(out)
}

fn arm_text(var: &[char], value: &[char], follow: &[Text], pad: &[char]) -> Text {
    let mut lines: Vec<Text> = vec![[var.to_vec(), cs(" = "), value.to_vec(), cs(";")].concat()];
    lines.extend(follow.iter().cloned());
    let mut out = cs("{\n");
    for line in lines {
        out.extend_from_slice(pad);
        out.extend(cs("  "));
        out.extend(line);
        out.push('\n');
    }
    out.extend_from_slice(pad);
    out.push('}');
    out
}

type SiteEdits = Vec<((bool, usize), (usize, usize, Text))>;

fn switch_chain(source: &[char], name: &[char], cx: &Ctx) -> R<Vec<(String, Text)>> {
    let mut out = vec![];
    let Some((opening, end)) = span(source, name) else { return Ok(out) };
    let t = blank(source);
    let mut sites: Vec<(usize, SiteEdits)> = vec![];
    let arm_re = pre(r"(case\s+(@N)|default)\s*:\s*\{?\s*(@I)\s*=(?!=)\s*([^;{}]+?)\s*;\s*break\s*;\s*\}?");
    let switch_re = pre(r"switch\s*\(\s*(@I)\s*\)\s*\{");
    for (b_start, b_end) in blocks(&t, opening, end) {
        let Some(items) = cx.items(&t, b_start, b_end)? else { continue };
        if items.is_empty() {
            continue;
        }
        for k in 0..items.len() {
            let (s, e) = items[k];
            let Some(m) = switch_re.match_at(&t, s) else { continue };
            let x = g(&t, &m, 1).to_vec();
            let body = sl(&t, m[1].unwrap(), e - 1).to_vec();
            let found = arm_re.find_all(&body);
            let mut rest: Text = vec![];
            let mut at = 0;
            for f in &found {
                rest.extend_from_slice(&body[at..f[0].unwrap()]);
                at = f[1].unwrap();
            }
            rest.extend_from_slice(&body[at..]);
            // (case-or-default, number, variable, value)
            let arms: Vec<(Text, Text, Text, Text)> = found
                .iter()
                .map(|f| (g(&body, f, 1).to_vec(), gt(&body, f, 2).map(|x| x.to_vec()).unwrap_or_default(), g(&body, f, 3).to_vec(), g(&body, f, 4).to_vec()))
                .collect();
            let vars: BTreeSet<&Text> = arms.iter().map(|a| &a.2).collect();
            if !strip(&rest).is_empty() || !(2..=4).contains(&arms.len()) || vars.len() != 1 {
                continue;
            }
            let defaults: Vec<&(Text, Text, Text, Text)> = arms.iter().filter(|a| a.0 == cs("default")).collect();
            let cases: Vec<&(Text, Text, Text, Text)> = arms.iter().filter(|a| a.0 != cs("default")).collect();
            if defaults.len() != 1 || cases.is_empty() {
                continue;
            }
            let var = arms[0].2.clone();
            let mut follow: Vec<Text> = vec![];
            for &(s2, e2) in items.iter().skip(k + 1).take(3) {
                let text = sl(source, s2, e2);
                if !plain_statement(sl(&t, s2, e2)) || written(&x, text) || written(&var, text) {
                    break;
                }
                follow.push(strip(text).to_vec());
            }
            let pad = indent(source, s);
            let mut ascending: Vec<(i128, &(Text, Text, Text, Text))> = vec![];
            for c in &cases {
                ascending.push((number_value(&c.1)?, *c));
            }
            ascending.sort_by_key(|p| p.0);
            let orders: [(bool, Vec<&(Text, Text, Text, Text)>); 2] =
                [(true, ascending.iter().map(|p| p.1).collect()), (false, cases.clone())];
            let mut edits: SiteEdits = vec![];
            for count in 0..=follow.len() {
                for (key, order) in &orders {
                    let mut text: Text = vec![];
                    for (i, case) in order.iter().enumerate() {
                        if i > 0 {
                            text.push('\n');
                            text.extend_from_slice(&pad);
                            text.extend(cs("else "));
                        }
                        text.extend(cs("if ("));
                        text.extend_from_slice(&x);
                        text.extend(cs(" == "));
                        text.extend_from_slice(&case.1);
                        text.extend(cs(")\n"));
                        text.extend_from_slice(&pad);
                        text.extend(arm_text(&var, &case.3, &follow[..count], &pad));
                    }
                    text.push('\n');
                    text.extend_from_slice(&pad);
                    text.extend(cs("else\n"));
                    text.extend_from_slice(&pad);
                    text.extend(arm_text(&var, &defaults[0].3, &follow[..count], &pad));
                    let stop = if count > 0 { items[k + count].1 } else { e };
                    edits.push(((*key, count), (s, stop, text)));
                }
            }
            sites.push((follow.len(), edits));
        }
    }
    if sites.is_empty() {
        return Err(Exc::Caught);
    }
    let lookup = |edits: &SiteEdits, key: (bool, usize)| -> (usize, usize, Text) { edits.iter().find(|(k, _)| *k == key).unwrap().1.clone() };
    let mut choices: Vec<(bool, usize)> = vec![];
    for count in [3usize, 2, 1, 0] {
        for key in [true, false] {
            choices.push((key, count));
        }
    }
    for &(key, count) in &choices {
        let chosen: Vec<(usize, usize, Text)> = sites.iter().map(|(most, edits)| lookup(edits, (key, count.min(*most)))).collect();
        if sites.len() > 1 || count <= sites[0].0 {
            out.push((FAMILY_CHAIN.to_string(), apply(source, &chosen)));
        }
    }
    if sites.len() > 1 {
        for &(key, count) in &choices {
            for (most, edits) in &sites {
                if count <= *most {
                    out.push((FAMILY_CHAIN.to_string(), apply(source, &[lookup(edits, (key, count))])));
                }
            }
        }
    }
    Ok(out)
}

fn squash(t: &[char]) -> Text {
    strip(&super::csource::sub_with(&re(r"\s+"), t, |_, _| vec![' '])).to_vec()
}

fn negated_switch(source: &[char], name: &[char], cx: &Ctx) -> R<Vec<(String, Text)>> {
    let mut out = vec![];
    let Some((opening, end)) = span(source, name) else { return Ok(out) };
    let t = blank(source);
    for (b_start, b_end) in blocks(&t, opening, end) {
        let Some(items) = cx.items(&t, b_start, b_end)? else { continue };
        if items.is_empty() {
            continue;
        }
        for &(s, e) in &items {
            let Some(first) = cx.if_parts(&t, s, e)? else { continue };
            let Some(first_else) = first.2 else { continue };
            let cond = squash(sl(&t, (first.0).0, (first.0).1));
            let (x, a) = if let Some(m) = fm(r"!\s*\(\s*(@I) != (@N)\s*\)", &cond) {
                (g(&cond, &m, 1).to_vec(), g(&cond, &m, 2).to_vec())
            } else if let Some(m) = fm(r"(@I) == (@N)", &cond) {
                (g(&cond, &m, 1).to_vec(), g(&cond, &m, 2).to_vec())
            } else {
                continue;
            };
            let Some(second) = cx.if_parts(&t, first_else.0, first_else.1)? else { continue };
            let Some(second_else) = second.2 else { continue };
            let cond2 = squash(sl(&t, (second.0).0, (second.0).1));
            let Some(m2) = fm(r"(@I) != (@N)", &cond2) else { continue };
            if g(&cond2, &m2, 1) != x.as_slice() {
                continue;
            }
            let b = g(&cond2, &m2, 2).to_vec();
            if number_value(&b)? == number_value(&a)? {
                continue;
            }
            let spans = [first.1, second.1, second_else];
            let blocked = re(r"\b(?:break|continue|case|default)\b");
            if spans.iter().any(|&(p, q)| blocked.search(sl(&t, p, q), 0).is_some()) {
                continue;
            }
            if written(&x, sl(&t, s, e)) {
                continue;
            }
            let inner = |sp: (usize, usize)| -> Text {
                let mut text = strip(sl(source, sp.0, sp.1)).to_vec();
                if text.first() == Some(&'{') {
                    text = text[1..text.len() - 1].to_vec();
                }
                let (mut a0, mut b0) = (0, text.len());
                while a0 < b0 && text[a0] == '\n' {
                    a0 += 1;
                }
                while b0 > a0 && text[b0 - 1] == '\n' {
                    b0 -= 1;
                }
                let mut r = text[a0..b0].to_vec();
                r.push('\n');
                r
            };
            let pad = indent(source, s);
            let (case_a, dflt, case_b) = (inner(spans[0]), inner(spans[1]), inner(spans[2]));
            let mk = |label: Text, body: &Text| -> Text { [pad.clone(), label, cs(":\n"), body.clone(), pad.clone(), cs("  break;\n")].concat() };
            let arm_default = mk(cs("default"), &dflt);
            let arm_a = mk([cs("case "), a.clone()].concat(), &case_a);
            let arm_b = mk([cs("case "), b.clone()].concat(), &case_b);
            for order in [[&arm_default, &arm_a, &arm_b], [&arm_a, &arm_b, &arm_default]] {
                let mut text: Text = [cs("switch ("), x.clone(), cs(")\n"), pad.clone(), cs("{\n")].concat();
                for o in order {
                    text.extend_from_slice(o);
                }
                text.extend_from_slice(&pad);
                text.push('}');
                out.push((FAMILY_SWITCH.to_string(), [source[..s].to_vec(), text, source[e.min(source.len())..].to_vec()].concat()));
            }
        }
    }
    Ok(out)
}

/// `variants(source, name)`: the three families in turn (a family that raises one of the module's caught exceptions gives
/// nothing), deduplicated, at most twelve. `None`: a case the port hands back.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let cx = Ctx::new();
    let mut all: Vec<(String, Text)> = vec![];
    type Family = fn(&[char], &[char], &Ctx) -> R<Vec<(String, Text)>>;
    let families: [Family; 3] = [arm_tests, negated_switch, switch_chain];
    for family in families {
        match family(source, name, &cx) {
            Ok(found) => all.extend(found),
            Err(Exc::Caught) => {}
            Err(Exc::Ni) => return None,
        }
    }
    let mut unique: Vec<(String, Text)> = vec![];
    for (family, child) in all {
        if child.as_slice() != source && !unique.iter().any(|(_, c)| *c == child) {
            unique.push((family, child));
        }
    }
    unique.truncate(LIMIT);
    Some(unique)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "branch_join_arm_rewrites.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Some(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
            None => "ni".into(),
        }),
        _ => Some("ni".into()),
    }
}
