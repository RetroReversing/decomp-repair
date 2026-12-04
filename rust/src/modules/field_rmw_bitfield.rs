//! field_rmw_bitfield.py: m2c's mask-and-shift update of a packed field, written as a bit-field update (`p->state |= 0x10;`).
//! Complete. A number the Python's `int(x, 0)` rejects (a `u`/`l` suffix or a leading-zero decimal), one beyond 128 bits,
//! or an expression nested deeper than the Python's recursion allows hands the case back (`ni`).
use super::csource::{blank, find, strip};
use super::pattern_repairs::{finditer, re, re_m};
use super::wave3_m_util::int0;
use super::{cs, escape};
use crate::pyre::{Regex, DOTALL};
use crate::scan::py_isspace;
use std::collections::{BTreeMap, BTreeSet};

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;
/// `FAMILY`.
pub const FAMILY: &str = "field_rmw_bitfield";
const LIMIT: usize = 8;
const ID: &str = r"[A-Za-z_]\w*";
const NUM: &str = r"(?:0[xX][0-9A-Fa-f]+|\d+)[uU]?[lL]?";
const CASTS: &str = r"(?:unsigned\s+int|unsigned\s+long|unsigned|signed|int|long|u32|s32|u_int|s_int)";
const MAX_DEPTH: usize = 100;

/// The Python raises or the port cannot follow it: hand the case back.
#[derive(Debug)]
pub struct Raises;
type R<T> = Result<T, Raises>;

fn pat(p: &str) -> String {
    p.replace("@I", ID).replace("@N", NUM).replace("@C", CASTS)
}

fn pre(p: &str) -> Regex {
    re(&pat(p))
}

fn prem(p: &str) -> Regex {
    re_m(&pat(p))
}

fn fm(p: &str, t: &[char]) -> Option<Caps> {
    re(&format!("(?:{})\\Z", pat(p))).match_at(t, 0)
}

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn g<'a>(t: &'a [char], m: &[Option<usize>], n: usize) -> &'a [char] {
    gt(t, m, n).unwrap()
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

fn lstrip(t: &[char]) -> &[char] {
    let mut a = 0;
    while a < t.len() && py_isspace(t[a]) {
        a += 1;
    }
    &t[a..]
}

/// `int(text, 0)` for a NUM token: a suffix or a leading-zero decimal raises in Python.
fn int_token(t: &[char]) -> R<i128> {
    if t.last().map_or(false, |c| "uUlL".contains(*c)) {
        return Err(Raises);
    }
    match int0(t) {
        Ok(Some(v)) if v <= i128::MAX as u128 => Ok(v as i128),
        _ => Err(Raises),
    }
}

// --- the expression reader --------------------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
enum Tree {
    Num(i128),
    Id(Text),
    Bin(String, Box<Tree>, Box<Tree>),
    Bad,
}

const LEVELS: [&[&str]; 5] = [&["|"], &["&"], &["<<", ">>"], &["+", "-"], &["*"]];

struct Parse {
    tokens: Vec<Text>,
    at: usize,
    ok: bool,
    depth: usize,
}

impl Parse {
    fn peek(&self) -> Option<&Text> {
        self.tokens.get(self.at)
    }

    fn take(&mut self) -> Option<Text> {
        let t = self.peek().cloned();
        self.at += 1;
        t
    }

    fn binary(&mut self, level: usize) -> R<Tree> {
        if level == LEVELS.len() {
            return self.unary();
        }
        let mut left = self.binary(level + 1)?;
        while let Some(p) = self.peek() {
            let s = st(p);
            if !LEVELS[level].contains(&s.as_str()) {
                break;
            }
            self.take();
            let right = self.binary(level + 1)?;
            left = Tree::Bin(s, Box::new(left), Box::new(right));
        }
        Ok(left)
    }

    fn unary(&mut self) -> R<Tree> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return Err(Raises);
        }
        let r = self.unary_inner();
        self.depth -= 1;
        r
    }

    fn unary_inner(&mut self) -> R<Tree> {
        let token = self.peek().cloned();
        let Some(token) = token else {
            self.ok = false;
            return Ok(Tree::Bad);
        };
        if token == ['('] {
            let save = self.at;
            self.take();
            let mut words: Vec<String> = vec![];
            while let Some(p) = self.peek() {
                let w = st(p);
                let is_id = fm("@I", p).is_some();
                if is_id && ["unsigned", "signed", "int", "long", "u32", "s32", "u_int", "s_int", "short", "char"].contains(&w.as_str()) {
                    words.push(w);
                    self.take();
                } else {
                    break;
                }
            }
            let joined = words.join(" ");
            if !words.is_empty()
                && self.peek() == Some(&vec![')'])
                && ["unsigned", "int", "long", "u32", "s32", "unsigned int", "signed int", "unsigned long", "u_int", "s_int"].contains(&joined.as_str())
            {
                self.take();
                return self.unary();
            }
            self.at = save + 1;
            let inner = self.binary(0)?;
            if self.take() != Some(vec![')']) {
                self.ok = false;
            }
            return Ok(inner);
        }
        if fm("@N", &token).is_some() {
            self.take();
            let trimmed: Text = token.iter().copied().collect::<Text>();
            let end = trimmed.iter().rposition(|c| !"uUlL".contains(*c)).map_or(0, |p| p + 1);
            return Ok(Tree::Num(int_token(&trimmed[..end]).or_else(|_| {
                // `rstrip('uUlL')` removes the suffix before `int(.., 0)`: only the leading-zero rule or size can raise here
                Err(Raises)
            })?));
        }
        if fm("@I", &token).is_some() {
            self.take();
            return Ok(Tree::Id(token));
        }
        self.ok = false;
        Ok(Tree::Bad)
    }
}

fn parse(text: &[char]) -> R<Option<Tree>> {
    let tokens: Vec<Text> = pre(r"@I|@N|<<|>>|[()|&*+~^-]").find_all(text).iter().map(|m| text[m[0].unwrap()..m[1].unwrap()].to_vec()).collect();
    let mut p = Parse { tokens, at: 0, ok: true, depth: 0 };
    let tree = p.binary(0)?;
    Ok(if p.ok && p.at == p.tokens.len() { Some(tree) } else { None })
}

fn mul_to_shift(node: Tree) -> Tree {
    if let Tree::Bin(op, l, r) = &node {
        if op == "*" {
            if let Tree::Num(v) = **r {
                if v > 0 && v & (v - 1) == 0 {
                    return Tree::Bin("<<".into(), l.clone(), Box::new(Tree::Num(127 - v.leading_zeros() as i128 + 0)));
                }
            }
        }
    }
    node
}

fn is_id(t: &Tree, word: &[char]) -> bool {
    matches!(t, Tree::Id(w) if w.as_slice() == word)
}

/// `_field(node, word)`: `(((word >> S) & W) | K)` or `((word >> S) | K)` as `(S, W or None, K)`.
fn field(node: &Tree, word: &[char]) -> Option<(i128, Option<i128>, i128)> {
    let Tree::Bin(op, a, b) = node else { return None };
    if op != "|" {
        return None;
    }
    for (shifted, constant) in [(a, b), (b, a)] {
        let Tree::Num(k) = **constant else { continue };
        let mut shifted: &Tree = shifted;
        let mut width = None;
        if let Tree::Bin(o, l, r) = shifted {
            if o == "&" {
                if let Tree::Num(w) = **r {
                    shifted = l;
                    width = Some(w);
                }
            }
        }
        if let Tree::Bin(o, l, r) = shifted {
            if o == ">>" && is_id(l, word) {
                if let Tree::Num(s) = **r {
                    return Some((s, width, k));
                }
            }
        }
    }
    None
}

fn resolve(node: &Tree, locals: &BTreeMap<Text, Tree>, depth: usize) -> R<Tree> {
    if depth > 150 {
        return Err(Raises);
    }
    match node {
        Tree::Id(n) if locals.contains_key(n) => resolve(&locals[n], locals, depth + 1),
        Tree::Bin(op, l, r) => Ok(Tree::Bin(op.clone(), Box::new(resolve(l, locals, depth + 1)?), Box::new(resolve(r, locals, depth + 1)?))),
        other => Ok(other.clone()),
    }
}

/// `_decode(tree, word, locals_)`: `(S, width, K)` when `tree` stores `word` with the field at bit S or-ed with K.
fn decode(tree: &Tree, word: &[char], locals: &BTreeMap<Text, Tree>) -> R<Option<(i128, i128, i128)>> {
    let tree = resolve(tree, locals, 0)?;
    let Tree::Bin(op, a, b) = &tree else { return Ok(None) };
    if op != "|" {
        return Ok(None);
    }
    for (kept, put) in [(a, b), (b, a)] {
        let Tree::Bin(ko, k1, k2) = &**kept else { continue };
        if ko != "&" {
            continue;
        }
        if !is_id(k1, word) && !is_id(k2, word) {
            continue;
        }
        let mask = if is_id(k1, word) { k2 } else { k1 };
        let Tree::Num(mask_v) = **mask else { continue };
        let put = mul_to_shift((**put).clone());
        let Tree::Bin(po, pl, pr) = &put else { continue };
        if po != "<<" {
            continue;
        }
        let Tree::Num(_) = **pr else { continue };
        let Some((shift, width, constant)) = field(pl, word) else { continue };
        let bits = match width {
            None => 32 - shift,
            Some(w) if w & (w + 1) == 0 && w != 0 => (128 - w.leading_zeros()) as i128,
            _ => continue,
        };
        if bits <= 0 || shift + bits > 32 || constant <= 0 || (constant >> bits) != 0 {
            continue;
        }
        let want = !(((1i128 << bits) - 1) << shift) & 0xFFFF_FFFF;
        if (mask_v & 0xFFFF_FFFF) != want {
            continue;
        }
        return Ok(Some((shift, bits, constant)));
    }
    Ok(None)
}

// --- the function -----------------------------------------------------------------------------------------------

type Stmt = Option<(usize, usize, Text)>;

fn statements(clean: &[char], opening: usize, closing: usize) -> Vec<Stmt> {
    let (mut out, mut start, mut depth) = (vec![], opening + 1, 0i64);
    for at in opening + 1..closing.min(clean.len()) {
        let ch = clean[at];
        if ch == '(' || ch == '[' {
            depth += 1;
        } else if ch == ')' || ch == ']' {
            depth -= 1;
        } else if depth == 0 && (ch == '{' || ch == '}' || ch == ':') {
            out.push(None);
            start = at + 1;
        } else if depth == 0 && ch == ';' {
            let text = sl(clean, start, at);
            if !strip(text).is_empty() {
                let lead = text.len() - lstrip(text).len();
                out.push(Some((start + lead, at + 1, lstrip(text).to_vec())));
            }
            start = at + 1;
        }
    }
    out
}

fn access_re() -> Regex {
    pre(concat!(
        r"\*\(\(\s*(?:u32|s32|unsigned int|unsigned|int|long)\s*\*\s*\)\s*\(\(\(\s*(?:char|u8|s8)\s*\*\s*\)\s*(?P<base>@I)\s*\)\s*\+\s*(?P<off>@N)\s*\)\)",
        r"|\*\(\s*(?:u32|s32|unsigned int|unsigned|int|long)\s*\*\s*\)\s*\(\(\s*(?:char|u8|s8)\s*\*\s*\)\s*(?P<cbase>@I)\s*\+\s*(?P<coff>@N)\s*\)"
    ))
}

/// `(base, offset)` of an `_ACCESS` full match.
fn access_parts(rx: &Regex, t: &[char], m: &Caps) -> (Text, Text) {
    let n = |name: &str| -> Option<Text> {
        let i = *rx.names.get(name)?;
        gt(t, m, i).map(|x| x.to_vec())
    };
    let base = n("base").or_else(|| n("cbase")).unwrap_or_default();
    let off = n("off").or_else(|| n("coff")).unwrap_or_default();
    (base, off)
}

fn full_access(rx: &Regex, t: &[char]) -> Option<Caps> {
    let r = re(&format!("(?:{})\\Z", rx_source(rx)));
    r.match_at(t, 0)
}

fn rx_source(_rx: &Regex) -> String {
    pat(concat!(
        r"\*\(\(\s*(?:u32|s32|unsigned int|unsigned|int|long)\s*\*\s*\)\s*\(\(\(\s*(?:char|u8|s8)\s*\*\s*\)\s*(?P<base>@I)\s*\)\s*\+\s*(?P<off>@N)\s*\)\)",
        r"|\*\(\s*(?:u32|s32|unsigned int|unsigned|int|long)\s*\*\s*\)\s*\(\(\s*(?:char|u8|s8)\s*\*\s*\)\s*(?P<cbase>@I)\s*\+\s*(?P<coff>@N)\s*\)"
    ))
}

/// `_walk(statements, top, base, offset)`: `(index of the load, its variable, [indices between])`.
fn walk(statements: &[Stmt], top: isize, base: &[char], offset: i128, access: &Regex) -> R<Option<(usize, Text, Vec<usize>)>> {
    let mut middle = vec![];
    let load_re = re_s(&pat(r"\s*(?P<var>@I)\s*=\s*(?:\(\s*@C\s*\)\s*)?(?P<load>\(?\s*\*.+)\Z"));
    let load_names = load_re.names.clone();
    let calls = re(r"\w\s*\(|\*\s*\(\(|\+\+|--");
    let assign = pre(r"\s*@I\s*=");
    let stop = (top - 9).max(-1);
    let mut back = top;
    while back > stop {
        let Some((_, _, text)) = &statements[back as usize] else { return Ok(None) };
        let m = load_re.match_at(text, 0);
        if let Some(m) = &m {
            let li = load_names["load"];
            let mut t: Text = strip(gt(text, m, li).unwrap()).to_vec();
            while t.first() == Some(&'(') && t.last() == Some(&')') && full_access(access, strip(&t[1..t.len() - 1])).is_some() {
                t = strip(&t[1..t.len() - 1]).to_vec();
            }
            if let Some(a) = full_access(access, &t) {
                let (b, o) = access_parts(access, &t, &a);
                if b == base && int_token(&o)? == offset {
                    return Ok(Some((back as usize, gt(text, m, load_names["var"]).unwrap().to_vec(), middle)));
                }
            }
        }
        if calls.search(text, 0).is_some() && assign.match_at(text, 0).is_none() {
            return Ok(None);
        }
        if access.search(text, 0).is_some() && re(r"\s*\*").match_at(text, 0).is_some() {
            return Ok(None);
        }
        middle.push(back as usize);
        back -= 1;
    }
    Ok(None)
}

fn re_s(p: &str) -> Regex {
    super::rx(&[&cs(p)], DOTALL)
}

type Arm = (i128, i128, i128, Vec<usize>);

/// `_arm(statements, value, walked)`: `(shift, bits, constant, [statement indices to drop])`.
fn arm(statements: &[Stmt], value: &[char], walked: &(usize, Text, Vec<usize>)) -> R<Option<Arm>> {
    let (load, var, middle) = walked;
    let mut locals: BTreeMap<Text, Tree> = BTreeMap::new();
    let mut sorted_middle = middle.clone();
    sorted_middle.sort();
    let assign = re_s(&pat(r"\s*(@I)\s*=\s*(.+)\Z"));
    let text_of = |k: usize| statements[k].as_ref().unwrap().2.clone();
    for &back in &sorted_middle {
        let t = text_of(back);
        if let Some(m) = assign.match_at(&t, 0) {
            if let Some(tree) = parse(g(&t, &m, 2))? {
                locals.insert(g(&t, &m, 1).to_vec(), tree);
            }
        }
    }
    let Some(tree) = parse(value)? else { return Ok(None) };
    let Some((shift, bits, constant)) = decode(&tree, var, &locals)? else { return Ok(None) };
    let ids = |t: &[char]| -> BTreeSet<Text> { re(ID).find_all(t).iter().map(|m| t[m[0].unwrap()..m[1].unwrap()].to_vec()).collect() };
    let mut used: BTreeSet<Text> = BTreeSet::new();
    let mut todo: Vec<Text> = ids(value).into_iter().collect();
    while let Some(local) = todo.pop() {
        if locals.contains_key(&local) && !used.contains(&local) {
            used.insert(local.clone());
            let starts = pre(&format!(r"\s*{}\s*=", esc(&local)));
            let k = middle.iter().find(|&&k| starts.match_at(&text_of(k), 0).is_some()).ok_or(Raises)?;
            todo.extend(ids(&text_of(*k)));
        }
    }
    let lead = pre(r"\s*(@I)\s*=");
    let lead_id = pre(r"\s*(@I)");
    let mut defs = vec![];
    for &k in &sorted_middle {
        let t = text_of(k);
        if lead.match_at(&t, 0).is_some() {
            if let Some(m) = lead_id.match_at(&t, 0) {
                if used.contains(g(&t, &m, 1)) {
                    defs.push(k);
                }
            }
        }
    }
    let mut drop = vec![*load];
    drop.extend(defs);
    Ok(Some((shift, bits, constant, drop)))
}

/// `_store(text)`: `(base, offset, value)` of a store `*ACC = value;` to a word.
fn store(text: &[char], access: &Regex) -> R<Option<(Text, i128, Option<Text>)>> {
    let m = re_s(r"\s*(?P<access>.+?)\s*=\s*(?P<value>[^=].*)\Z");
    let Some(c) = m.match_at(text, 0) else { return Ok(None) };
    if pre(r"\s*(?:if|else|while|for|do|switch|case|default|return|goto|break|continue|typedef)\b").match_at(text, 0).is_some() {
        return Ok(None);
    }
    let a = strip(g(text, &c, 1)).to_vec();
    let Some(target) = full_access(access, &a) else { return Ok(None) };
    let (base, off_text) = access_parts(access, &a, &target);
    let offset = int_token(&off_text)?;
    let value = g(text, &c, 2).to_vec();
    Ok(Some((base, offset, if offset.rem_euclid(4) == 0 { Some(value) } else { None })))
}

struct Item {
    offset: i128,
    base: Text,
    fields: Vec<(i128, i128)>,
    /// `(statement index, shift, constant, tail, is_goto)`; `tail` empty for a plain update.
    edits: Vec<(usize, i128, i128, Text, bool)>,
    plain: bool,
    drop: Vec<usize>,
    replaced: Vec<(usize, usize)>,
    join: bool,
}

fn updates(clean: &[char], opening: usize, closing: usize) -> R<(Vec<Item>, Vec<Stmt>)> {
    let stmts = statements(clean, opening, closing);
    let access = access_re();
    let mut items: Vec<Item> = vec![];
    for index in 0..stmts.len() {
        let Some(item) = &stmts[index] else { continue };
        let Some((base, offset, Some(value))) = store(&item.2, &access)? else { continue };
        let Some(walked) = walk(&stmts, index as isize - 1, &base, offset, &access)? else { continue };
        if let Some((shift, bits, constant, drop)) = arm(&stmts, &value, &walked)? {
            items.push(Item {
                offset,
                base,
                fields: vec![(shift, bits)],
                edits: vec![(index, shift, constant, vec![], false)],
                plain: true,
                drop,
                replaced: vec![(item.0, item.1)],
                join: false,
            });
        }
    }
    let region = sl(clean, opening, closing);
    let label_re = prem(r"^[ \t]*(@I)[ \t]*:(?!:)");
    for m in label_re.find_all(region) {
        let label = g(region, &m, 1).to_vec();
        let (position, after) = (opening + m[0].unwrap(), opening + m[1].unwrap());
        let Some(index) = stmts.iter().position(|s| s.as_ref().map_or(false, |s| s.0 >= after)) else { continue };
        if index + 1 >= stmts.len() || stmts[index + 1].is_none() || label == cs("default") {
            continue;
        }
        let Some((base, offset, Some(value))) = store(&stmts[index].as_ref().unwrap().2, &access)? else { continue };
        let next_text = strip(&stmts[index + 1].as_ref().unwrap().2).to_vec();
        let Some(goes) = fm(r"goto\s+(@I)", &next_text) else { continue };
        let target = g(&next_text, &goes, 1).to_vec();
        let goto_label = pre(&format!(r"goto\s+{}", esc(&label)));
        let mut ends: Vec<(usize, bool)> = stmts
            .iter()
            .enumerate()
            .filter(|(_, s)| s.as_ref().map_or(false, |s| fm(&format!(r"goto\s+{}", esc(&label)), strip(&s.2)).is_some()))
            .map(|(k, _)| (k, true))
            .collect();
        let _ = goto_label;
        let before: Vec<usize> = stmts.iter().enumerate().filter(|(_, s)| s.as_ref().map_or(false, |s| s.1 <= position)).map(|(k, _)| k).collect();
        if let Some(&last) = before.last() {
            let between_none = stmts[last + 1..index.max(last + 1)].iter().all(|x| x.is_none());
            if between_none && pre(r"\s*(?:goto|return|break)\b").match_at(&stmts[last].as_ref().unwrap().2, 0).is_none() {
                ends.push((last, false));
            }
        }
        if ends.is_empty() {
            continue;
        }
        let (mut edits, mut drop, mut fields, mut ok) = (vec![], vec![], vec![], true);
        for (k, is_goto) in ends {
            let top = if is_goto { k as isize - 1 } else { k as isize };
            let walked = walk(&stmts, top, &base, offset, &access)?;
            let a = match &walked {
                Some(w) => arm(&stmts, &value, w)?,
                None => None,
            };
            let Some((shift, bits, constant, dropped)) = a else {
                ok = false;
                break;
            };
            let mut tail = cs(" goto ");
            tail.extend_from_slice(&target);
            tail.push(';');
            edits.push((k, shift, constant, tail, is_goto));
            drop.extend(dropped);
            fields.push((shift, bits));
        }
        if ok {
            items.push(Item { offset, base, fields, edits, plain: false, drop, replaced: vec![(position, stmts[index + 1].as_ref().unwrap().1)], join: true });
        }
    }
    Ok((items, stmts))
}

fn layout(fields: &[(i128, i128)]) -> Option<Vec<(i128, i128)>> {
    let mut f: Vec<(i128, i128)> = fields.iter().copied().collect::<BTreeSet<_>>().into_iter().collect();
    f.reverse();
    let mut last = 32;
    for &(shift, width) in &f {
        if shift + width > last {
            return None;
        }
        last = shift;
    }
    Some(f)
}

fn typedef(offset: i128, fields: &[(i128, i128)]) -> String {
    let (mut members, mut top): (Vec<String>, i128) = (vec![], 32);
    for &(shift, width) in fields {
        if shift + width < top {
            members.push(format!("unsigned int : {};", top - shift - width));
        }
        members.push(format!("unsigned int f{shift} : {width};"));
        top = shift;
    }
    if top > 0 {
        members.push(format!("unsigned int : {top};"));
    }
    format!("typedef struct {{ char pad[0x{offset:X}]; {} }} __repair_bits_{offset:X};\n", members.join(" "))
}

fn splice(t: &[char], start: usize, end: usize, repl: &[char]) -> Text {
    let mut out = t[..start.min(t.len())].to_vec();
    out.extend_from_slice(repl);
    out.extend_from_slice(&t[end.min(t.len())..]);
    out
}

/// `variants(source, name)`: every update of one word at once for each word, then every update of every word.
pub fn variants(source: &[char], name: &[char]) -> R<Vec<(String, Text)>> {
    let none: R<Vec<(String, Text)>> = Ok(vec![]);
    let Some(span) = find(source, name) else { return none };
    let clean = blank(source);
    let Some(opening) = (span.0..span.1.min(clean.len())).find(|&k| clean[k] == '{') else { return none };
    let Some(closing) = (0..span.1.min(clean.len())).rev().find(|&k| clean[k] == '}') else { return none };
    if closing < opening || re_m(r"^\s*#").search(sl(&clean, span.0, span.1), 0).is_some() {
        return none;
    }
    let (items, statements) = updates(&clean, opening, closing)?;
    if items.is_empty() {
        return none;
    }
    let mut words: BTreeMap<i128, Vec<&Item>> = BTreeMap::new();
    for item in &items {
        words.entry(item.offset).or_default().push(item);
    }
    let region: Text = sl(&clean, opening, closing).to_vec();
    let decl_like = pre(r"\s*(?:(?:unsigned|signed|register|volatile|const)\s+)*@I(?:\s*\*+\s*|\s+)@I\s*");

    let build = |offsets: &[i128]| -> R<Option<Text>> {
        let (mut edits, mut declarations, mut replaced, mut candidates): (Vec<(usize, usize, Text)>, Vec<String>, Vec<(usize, usize)>, Vec<usize>) =
            (vec![], vec![], vec![], vec![]);
        for &offset in offsets {
            let chosen = &words[&offset];
            let all: Vec<(i128, i128)> = chosen.iter().flat_map(|i| i.fields.iter().copied()).collect();
            let Some(lay) = layout(&all) else { continue };
            if lay.is_empty() || re(&format!(r"__repair_bits_{offset:X}\b")).search(&clean, 0).is_some() {
                continue;
            }
            declarations.push(typedef(offset, &lay));
            for item in chosen {
                let kind = format!("((__repair_bits_{offset:X} *) {})->f", st(&item.base));
                for edit in &item.edits {
                    let (k, shift, constant) = (edit.0, edit.1, edit.2);
                    let update = format!("{kind}{shift} |= 0x{constant:X};");
                    let (start, end, _) = statements[k].as_ref().unwrap();
                    if item.plain {
                        edits.push((*start, *end, cs(&update)));
                    } else if edit.4 {
                        edits.push((*start, *end, [cs(&update), edit.3.clone()].concat()));
                    } else {
                        let prefix = sl(source, 0, *start);
                        let blanks = re(r"([ \t]*)$").search(prefix, 0).map(|m| prefix[m[2].unwrap()..m[3].unwrap()].to_vec()).unwrap_or_default();
                        edits.push((*end, *end, [cs("\n"), blanks, cs(&update), edit.3.clone()].concat()));
                    }
                }
                replaced.extend(item.replaced.iter().copied());
                candidates.extend(item.drop.iter().copied());
                if item.join {
                    edits.push((item.replaced[0].0, item.replaced[0].1, vec![]));
                }
            }
        }
        if edits.is_empty() {
            return Ok(None);
        }
        let cand: BTreeSet<usize> = candidates.iter().copied().collect();
        let mut spans = replaced.clone();
        spans.extend(cand.iter().map(|&k| {
            let s = statements[k].as_ref().unwrap();
            (s.0, s.1)
        }));
        for item in statements.iter().flatten() {
            if fm(
                r"\s*(?:(?:unsigned|signed|register|volatile|const)\s+)*@I(?:\s*\*+\s*|\s+)@I\s*",
                &item.2,
            )
            .is_some()
            {
                spans.push((item.0, item.1));
            }
        }
        let _ = &decl_like;
        let mut names: Vec<(Text, Vec<usize>)> = vec![];
        let lead = pre(r"\s*(@I)");
        for &k in &cand {
            let t = &statements[k].as_ref().unwrap().2;
            let m = lead.match_at(t, 0).ok_or(Raises)?;
            let n = g(t, &m, 1).to_vec();
            match names.iter_mut().find(|(x, _)| *x == n) {
                Some(e) => e.1.push(k),
                None => names.push((n, vec![k])),
            }
        }
        for (local, owners) in names {
            let rx = pre(&format!(r"\b{}\b(?!\s*=(?!=))", esc(&local)));
            let reads = rx.find_all(&region).iter().any(|m| {
                let at = opening + m[0].unwrap();
                !spans.iter().any(|&(a, b)| a <= at && at < b)
            });
            if reads {
                continue;
            }
            for k in owners {
                let (mut first, mut last) = (statements[k].as_ref().unwrap().0, statements[k].as_ref().unwrap().1);
                while first > 0 && (source[first - 1] == ' ' || source[first - 1] == '\t') {
                    first -= 1;
                }
                if first > 0 && source[first - 1] == '\n' && source.get(last) == Some(&'\n') {
                    last += 1;
                }
                edits.push((first, last, vec![]));
            }
        }
        let unique: BTreeSet<(usize, usize, Text)> = edits.into_iter().collect();
        let mut new = source.to_vec();
        for (start, end, repl) in unique.into_iter().rev() {
            new = splice(&new, start, end, &repl);
        }
        let decls: Text = cs(&declarations.concat());
        let mut out = new[..span.0.min(new.len())].to_vec();
        out.extend(decls);
        out.extend_from_slice(&new[span.0.min(new.len())..]);
        Ok(Some(out))
    };

    let offsets: Vec<i128> = words.keys().copied().collect();
    let mut groups: Vec<Vec<i128>> = offsets.iter().map(|&o| vec![o]).collect();
    if groups.len() > 1 {
        groups.push(offsets.clone());
    }
    let (mut out, mut seen): (Vec<(String, Text)>, Vec<Text>) = (vec![], vec![]);
    for group in groups {
        if let Some(new) = build(&group)? {
            if new != source && !seen.contains(&new) {
                seen.push(new.clone());
                out.push((FAMILY.to_string(), new));
            }
        }
    }
    out.truncate(LIMIT);
    Ok(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "field_rmw_bitfield.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Ok(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
            Err(Raises) => "ni".into(),
        }),
        _ => Some("ni".into()),
    }
}
