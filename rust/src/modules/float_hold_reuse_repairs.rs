//! float_hold_reuse_repairs.py: a float expression held in a local the function reuses, and a single-use float temporary
//! written inline. `variants` answers `Err(())` (`ni`) where the Python raises (an `if` without a parenthesis, an arm that
//! starts past the end of the source, an inline of a statement an earlier hold rewrote).
use super::csource::{blank, find, strip};
use super::pattern_repairs::{close, finditer, group, re, rstrip, slice, slice_from};
use super::wave3_m_util::{fullmatch, sub as sub_lit};
use super::{cs, escape};
use crate::scan::py_isspace;
use std::collections::BTreeSet;
use std::rc::Rc;

type Text = Vec<char>;
const FAMILY: &str = "float_hold_reuse";
const OPTIONS: usize = 2;
const MAX_SITES: usize = 4;
const MAX_INLINES: usize = 4;
const LIMIT: usize = 300;
const IDENT: &str = r"[A-Za-z_]\w*";

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}
fn word(name: &[char]) -> crate::pyre::Regex {
    re(&format!(r"(?<![\w.>]){}\b", esc(name)))
}
fn cat(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}
fn lstrip_ws(t: &[char]) -> &[char] {
    let mut s = 0;
    while s < t.len() && py_isspace(t[s]) {
        s += 1;
    }
    &t[s..]
}

/// `_binary(value)`: the top-level binary operators `(position, operator)`.
fn binary(value: &[char]) -> Vec<(usize, char)> {
    let (mut depth, mut found) = (0i64, vec![]);
    for (position, &c) in value.iter().enumerate() {
        if c == '(' || c == '[' {
            depth += 1;
        } else if c == ')' || c == ']' {
            depth -= 1;
        } else if depth == 0 && "+-*/".contains(c) {
            let before = rstrip(&value[..position]);
            if let Some(&l) = before.last() {
                if (l == ')' || l == ']' || l.is_alphanumeric() || l == '_' || l == '.') && !((l == 'e' || l == 'E') && re(r"\d[eE]$").search(before, 0).is_some()) {
                    found.push((position, c));
                }
            }
        }
    }
    found
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Stmt,
    Plain,
    If,
}

struct Node {
    kind: Kind,
    start: usize,
    stop: usize,
    braced: bool,
    items: usize,
    then: usize,
    otherwise: Option<usize>,
    condition: (usize, usize),
}

enum Fail {
    Unread,
    Raise,
}

struct Function {
    source: Text,
    clean: Rc<Text>,
    end: usize,
    floats: Vec<Text>,
    statements: Vec<(usize, usize, usize)>,
    nodes: Vec<Node>,
    lists: Vec<Vec<usize>>,
    owner: Vec<Option<(usize, usize)>>,
}

impl Function {
    fn new_list(&mut self, owner: Option<(usize, usize)>) -> usize {
        self.lists.push(vec![]);
        self.owner.push(owner);
        self.lists.len() - 1
    }

    fn skip(&self, mut position: usize) -> usize {
        while position < self.end && py_isspace(self.clean[position]) {
            position += 1;
        }
        position
    }

    fn block(&mut self, items: usize, position: usize, stop: usize, braced: bool) -> Result<(), Fail> {
        let mut position = self.skip(position);
        while position < stop {
            position = self.item(items, position, stop, braced)?;
            position = self.skip(position);
        }
        Ok(())
    }

    fn item(&mut self, items: usize, position: usize, stop: usize, braced: bool) -> Result<usize, Fail> {
        let clean = Rc::clone(&self.clean);
        let Some(&c) = clean.get(position) else { return Err(Fail::Raise) };
        if c == '{' {
            let Some(closing) = close(&clean, position, '{', '}') else { return Err(Fail::Unread) };
            self.block(items, position + 1, closing - 1, true)?;
            return Ok(closing);
        }
        if c == ';' {
            return Ok(position + 1);
        }
        let w = re(&format!(r"(?:if|else|return|case|default|break|continue|typedef)\b|{IDENT}")).match_at(slice_from(&clean, position), 0).map(|m| slice(slice_from(&clean, position), 0, m[1].unwrap()).to_vec());
        if w.as_deref() == Some(&cs("if")[..]) {
            let id = self.nodes.len();
            self.nodes.push(Node { kind: Kind::If, start: position, stop: position, braced, items, then: 0, otherwise: None, condition: (0, 0) });
            let Some(opening) = (position..clean.len()).find(|&i| clean[i] == '(') else { return Err(Fail::Raise) };
            let Some(closing) = close(&clean, opening, '(', ')') else { return Err(Fail::Unread) };
            self.nodes[id].condition = (opening, closing);
            let at = self.lists[items].len();
            let then = self.new_list(Some((items, at)));
            self.nodes[id].then = then;
            let after = self.arm(then, closing, stop)?;
            let probe = self.skip(after);
            let mut after = after;
            if re(r"else\b").match_at(slice(&clean, probe, probe + 5), 0).is_some() {
                let other = self.new_list(Some((items, at)));
                self.nodes[id].otherwise = Some(other);
                after = self.arm(other, probe + 4, stop)?;
            }
            self.nodes[id].stop = after;
            self.lists[items].push(id);
            return Ok(after);
        }
        let (mut depth, mut cursor) = (0i64, position);
        while cursor < stop {
            let ch = clean[cursor];
            depth += (ch == '(') as i64 - (ch == ')') as i64;
            if depth == 0 && ch == ';' {
                break;
            }
            if depth == 0 && (ch == '{' || ch == '}') {
                return Err(Fail::Unread);
            }
            cursor += 1;
        }
        if cursor >= stop {
            return Err(Fail::Unread);
        }
        let text = slice(&clean, position, cursor + 1);
        let plain = re(r"(?:if|else|while|for|do|return|switch|case|default|break|continue|goto|typedef)\b").match_at(text, 0).is_some()
            || re(r"(?:volatile\s+|register\s+|const\s+)*(?:unsigned\s+|signed\s+)?(?:f32|f64|float|double|s8|u8|s16|u16|s32|u32|s64|u64|int|long|short|char|void)\b").match_at(text, 0).is_some();
        let id = self.nodes.len();
        self.nodes.push(Node { kind: if plain { Kind::Plain } else { Kind::Stmt }, start: position, stop: cursor + 1, braced, items, then: 0, otherwise: None, condition: (0, 0) });
        if !plain {
            self.statements.push((position, cursor + 1, id));
        }
        self.lists[items].push(id);
        Ok(cursor + 1)
    }

    fn arm(&mut self, items: usize, position: usize, stop: usize) -> Result<usize, Fail> {
        let position = self.skip(position);
        let Some(&c) = self.clean.get(position) else { return Err(Fail::Raise) };
        if c == '{' {
            let Some(closing) = close(&self.clean, position, '{', '}') else { return Err(Fail::Unread) };
            self.block(items, position + 1, closing - 1, true)?;
            return Ok(closing);
        }
        self.item(items, position, stop, false)
    }

    /// `_state`: `'read'`, `'killed'` or `'untouched'` as 2, 1, 0.
    fn state(&self, local: &[char], items: &[usize]) -> u8 {
        let w = word(local);
        for &id in items {
            let node = &self.nodes[id];
            if node.kind == Kind::If {
                if w.search(slice(&self.clean, 0, node.condition.1), node.condition.0).is_some() {
                    return 2;
                }
                let arms = [self.state(local, &self.lists[node.then]), self.state(local, node.otherwise.map_or(&[][..], |o| &self.lists[o][..]))];
                if arms.contains(&2) {
                    return 2;
                }
                if arms == [1, 1] {
                    return 1;
                }
                continue;
            }
            let text = slice(&self.clean, node.start, node.stop);
            if w.search(text, 0).is_none() {
                continue;
            }
            let assigned = re(&format!(r"\s*{}\s*=(?!=)\s*([^;]*);", esc(local))).match_at(text, 0);
            if let Some(a) = assigned {
                if node.kind == Kind::Stmt && w.search(group(text, &a, 1), 0).is_none() {
                    return 1;
                }
            }
            return 2;
        }
        0
    }

    fn dead_after(&self, local: &[char], node: usize) -> bool {
        let mut node = node;
        loop {
            let items = self.nodes[node].items;
            let at = self.lists[items].iter().position(|&n| n == node).unwrap();
            let state = self.state(local, &self.lists[items][at + 1..]);
            if state != 0 {
                return state == 1;
            }
            match self.owner[items] {
                None => return true,
                Some((list, pos)) => node = self.lists[list][pos],
            }
        }
    }
}

fn build(source: &[char], name: &[char]) -> Result<Option<Function>, ()> {
    let Some(span) = find(source, name) else { return Ok(None) };
    let clean = blank(source);
    let Some(opening) = (span.0..span.1.min(clean.len())).find(|&i| clean[i] == '{') else { return Ok(None) };
    let end = match close(&clean, opening, '{', '}') {
        Some(e) if e != 0 => e,
        _ => return Ok(None),
    };
    if re(r"\b(?:for|while|do|goto|switch|asm|__asm__)\b").search(slice(&clean, opening, end), 0).is_some() {
        return Ok(None);
    }
    let mut floats: Vec<Text> = vec![];
    let decl = re(r"(?:^|(?<=[;{}]))\s*(?:f32|float)\s+([^;(){}*]+);");
    for hit in finditer(&decl, &clean, opening, end) {
        for part in group(&clean, &hit, 1).split(|&c| c == ',') {
            if let Some(local) = re(&format!(r"\s*({IDENT})\s*(?:=[^,]*)?$")).match_at(part, 0) {
                let n = group(part, &local, 1).to_vec();
                if !floats.contains(&n) {
                    floats.push(n);
                }
            }
        }
    }
    let mut f = Function { source: source.to_vec(), clean: Rc::new(clean), end, floats, statements: vec![], nodes: vec![], lists: vec![], owner: vec![] };
    let body = f.new_list(None);
    match f.block(body, opening + 1, end - 1, true) {
        Ok(()) => {}
        Err(Fail::Unread) => return Ok(None),
        Err(Fail::Raise) => return Err(()),
    }
    Ok(if f.floats.is_empty() || f.statements.is_empty() { None } else { Some(f) })
}

fn group_sites(f: &Function, index: usize) -> Vec<(usize, usize)> {
    let (start, stop, _) = f.statements[index];
    let text = slice(&f.clean, start, stop);
    let allowed = r"[\w\s.+\-*/()\[\]]+";
    let mut found: Vec<(usize, usize)> = vec![];
    for opening in 0..text.len() {
        if text[opening] != '(' {
            continue;
        }
        if let Some(last) = found.last() {
            if opening < last.1 {
                continue;
            }
        }
        let Some(closing) = close(text, opening, '(', ')') else { continue };
        let inner = slice(text, opening + 1, closing - 1);
        let ops = binary(inner);
        if !ops.iter().any(|&(_, op)| op == '+' || op == '-') || fullmatch(&[&cs(allowed)], 0, inner).is_none() || re(&format!(r"{IDENT}\s*\(")).search(inner, 0).is_some() {
            continue;
        }
        let floating = re(r"(?<![\w.])(?:\d+\.\d*|\.\d+|\d+)[fF]\b").search(inner, 0).is_some() || f.floats.iter().any(|l| word(l).search(inner, 0).is_some());
        let double = re(r"(?<![\w.])(?:\d+\.\d*|\.\d+)(?![\dfFeE])|(?<![\w.])\d+[eE][+-]?\d+(?![fF])").search(inner, 0).is_some();
        if !inner.contains(&'*') || double || !floating {
            continue;
        }
        let before = rstrip(slice(text, 0, opening));
        let after = lstrip_ws(slice_from(text, closing));
        let mut product = after.first() == Some(&'*') && !(after.len() >= 2 && after[0] == '*' && after[1] == '*');
        product = product || (before.last() == Some(&'*') && re(r"[\w)\]]\s*\*$").search(before, 0).is_some());
        let ok_before = match before.last() {
            None => true,
            Some(&l) => l.is_alphanumeric() || l == ')' || l == '_',
        };
        if product && !ok_before {
            found.push((start + opening, start + closing));
        }
    }
    found
}

type Hold = (usize, (usize, usize), Vec<Text>);

fn holds_of(f: &Function) -> Vec<Hold> {
    let mut sites: Vec<Hold> = vec![];
    for (index, &(start, stop, node)) in f.statements.iter().enumerate() {
        let mentioned = slice(&f.clean, start, stop);
        if !f.nodes[node].braced {
            continue;
        }
        for group in group_sites(f, index) {
            let carriers: Vec<Text> = f.floats.iter().filter(|l| word(l).search(mentioned, 0).is_none() && f.dead_after(l, node)).cloned().collect();
            if !carriers.is_empty() {
                sites.push((index, group, carriers.into_iter().take(OPTIONS).collect()));
            }
        }
    }
    sites.truncate(MAX_SITES);
    sites
}

fn inlines_of(f: &Function) -> Vec<(usize, usize, Text)> {
    let mut found = vec![];
    let allowed = r"[\w\s.+\-*/()\[\]]+";
    for index in 0..f.statements.len().saturating_sub(1) {
        let ((a0, a1, first), (b0, b1, second)) = (f.statements[index], f.statements[index + 1]);
        let (nf, ns) = (&f.nodes[first], &f.nodes[second]);
        if nf.items != ns.items || !nf.braced {
            continue;
        }
        let list = &f.lists[nf.items];
        let pf = list.iter().position(|&n| n == first).unwrap();
        let ps = list.iter().position(|&n| n == second).unwrap();
        if pf + 1 != ps {
            continue;
        }
        let stmt = slice(&f.clean, a0, a1);
        let Some(assigned) = fullmatch(&[&cs(&format!(r"({IDENT})\s*=(?!=)\s*([^;]*);"))], 0, stmt) else { continue };
        let local = group(stmt, &assigned, 1).to_vec();
        if !f.floats.contains(&local) {
            continue;
        }
        let value = group(stmt, &assigned, 2);
        if word(&local).search(value, 0).is_some()
            || fullmatch(&[&cs(allowed)], 0, value).is_none()
            || re(&format!(r"{IDENT}\s*\(")).search(value, 0).is_some()
            || re(r"(?<![\w.])(?:\d+\.\d*|\.\d+)(?![\dfFeE])|(?<![\w.])\d+[eE][+-]?\d+(?![fF])").search(value, 0).is_some()
            || re(r"(?:^|[*/(+-])\s*-").search(value, 0).is_some()
        {
            continue;
        }
        let text = slice(&f.clean, b0, b1);
        let w = word(&local);
        let Some(use_) = w.search(text, 0) else { continue };
        if w.find_all(text).len() != 1 || re(r"\s*=(?!=)").match_at(slice_from(text, use_[1].unwrap()), 0).is_some() {
            continue;
        }
        if f.dead_after(&local, second) {
            found.push((index, index + 1, local));
        }
    }
    found.truncate(MAX_INLINES);
    found
}

fn render(f: &Function, holds: &[Hold], inlines: &[(usize, usize, Text)], choice: &[Option<usize>], subset: &[usize]) -> Result<Text, ()> {
    let source = &f.source;
    let mut prefix: Vec<Text> = vec![vec![]; f.statements.len()];
    let mut body: Vec<Text> = f.statements.iter().map(|&(s, e, _)| slice(source, s, e).to_vec()).collect();
    let mut cut: Vec<isize> = vec![0; f.statements.len()];
    for (site, carrier) in holds.iter().zip(choice) {
        let Some(c) = carrier else { continue };
        let carrier = &site.2[*c];
        let (index, (opening, closing)) = (site.0, site.1);
        let start = f.statements[index].0;
        let text = body[index].clone();
        let inner = strip(slice(source, opening + 1, closing - 1)).to_vec();
        let (left, right) = (opening as isize - start as isize + cut[index], closing as isize - start as isize + cut[index]);
        if left < 0 || right < 0 {
            return Err(());
        }
        body[index] = cat(&[slice(&text, 0, left as usize), carrier, slice_from(&text, right as usize)]);
        cut[index] += carrier.len() as isize - (closing - opening) as isize;
        prefix[index].extend(cs(&format!("{} = {}; ", carrier.iter().collect::<String>(), inner.iter().collect::<String>())));
    }
    let mut deleted: BTreeSet<usize> = BTreeSet::new();
    for &number in subset {
        let (first, second, local) = &inlines[number];
        let Some(m) = super::wave3_m_util::fullmatch(&[&cs(&format!(r"\s*{}\s*=\s*(.*?);", esc(local)))], crate::pyre::DOTALL, &body[*first]) else { return Err(()) };
        let value = strip(group(&body[*first], &m, 1)).to_vec();
        let atom = fullmatch(&[&cs(r"-?[\w.]+")], 0, &value).is_some();
        let repl = if atom { value } else { cat(&[&cs("("), &value, &cs(")")]) };
        body[*second] = sub_lit(&word(local), &repl, &body[*second], 1);
        deleted.insert(*first);
    }
    let mut pieces: Text = vec![];
    let mut position = 0;
    for (index, &(start, stop, _)) in f.statements.iter().enumerate() {
        pieces.extend(slice(source, position, start));
        if !deleted.contains(&index) {
            pieces.extend(&prefix[index]);
            pieces.extend(&body[index]);
        } else if !prefix[index].is_empty() {
            pieces.extend(rstrip(&prefix[index]));
        }
        position = stop;
    }
    pieces.extend(slice_from(source, position));
    Ok(pieces)
}

fn combinations(n: usize, size: usize) -> Vec<Vec<usize>> {
    let mut out = vec![];
    let mut cur: Vec<usize> = vec![];
    fn go(start: usize, n: usize, size: usize, cur: &mut Vec<usize>, out: &mut Vec<Vec<usize>>) {
        if cur.len() == size {
            out.push(cur.clone());
            return;
        }
        for i in start..n {
            cur.push(i);
            go(i + 1, n, size, cur, out);
            cur.pop();
        }
    }
    go(0, n, size, &mut cur, &mut out);
    out
}

pub fn variants(source: &[char], name: &[char]) -> Result<Vec<(String, Text)>, ()> {
    let Some(f) = build(source, name)? else { return Ok(vec![]) };
    let (holds, inlines) = (holds_of(&f), inlines_of(&f));
    if holds.is_empty() && inlines.is_empty() {
        return Ok(vec![]);
    }
    // choices: the product of [None, *carriers] per site, the last site varying fastest
    let sizes: Vec<usize> = holds.iter().map(|h| h.2.len() + 1).collect();
    let total: usize = sizes.iter().product();
    let mut choices: Vec<Vec<Option<usize>>> = vec![];
    for mut n in 0..total {
        let mut choice = vec![None; sizes.len()];
        for k in (0..sizes.len()).rev() {
            let d = n % sizes[k];
            n /= sizes[k];
            choice[k] = if d == 0 { None } else { Some(d - 1) };
        }
        choices.push(choice);
    }
    let mut configurations: Vec<((i64, i64), usize, usize, Vec<usize>)> = vec![];
    for (ci, choice) in choices.iter().enumerate() {
        for size in 0..=inlines.len() {
            for subset in combinations(inlines.len(), size) {
                let edits = choice.iter().filter(|c| c.is_some()).count() + subset.len();
                if edits > 0 {
                    let rank = if edits <= 2 { (0, edits as i64) } else { (1, -(edits as i64)) };
                    configurations.push((rank, configurations.len(), ci, subset));
                }
            }
        }
    }
    configurations.sort();
    let mut result: Vec<(String, Text)> = vec![];
    let mut seen: Vec<Text> = vec![source.to_vec()];
    for (_, _, ci, subset) in &configurations {
        let text = render(&f, &holds, &inlines, &choices[*ci], subset)?;
        if !seen.contains(&text) {
            seen.push(text.clone());
            result.push((FAMILY.to_string(), text));
        }
        if result.len() >= LIMIT {
            break;
        }
    }
    Ok(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "float_hold_reuse_repairs.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Err(()) => "ni".to_string(),
            Ok(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
        }),
        _ => None,
    }
}
