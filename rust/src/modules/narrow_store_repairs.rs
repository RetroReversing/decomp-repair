//! narrow_store_repairs.py: typed store lifetimes and field-update folding (`variants`, `machine_drafts`) and the readers other
//! modules share (`declarations`, `declared`, `field_type`, `scalar_type`, `opaque_use`, `expression_ok`, `plain_store`, `interval`).
//! Complete for every argument except: an `interval` expression holding a character this port cannot tokenise like Python
//! (non-ASCII, `\`, `#`, NUL, form feed, carriage return) and a `fields` overflow are handed back (`ni`); a flow nested beyond
//! `local_flow::MAX_DEPTH` is handed back. `opaque_use` walks macros in sorted order where Python walks a set (arbitrary).
use super::branch_call_support::{pure, FORBIDDEN};
use super::call_lifetime_repairs::block_path;
use super::compiler_shape_repairs::fields;
use super::csource::blank;
use super::integer_abi;
use super::integer_repair_support::{edit, view, Decl, View, INTEGER};
use super::local_flow::Flow;
use super::pattern_repairs::{finditer, group, re, re_m, slice, span, Edit};
use super::wave21a_util::*;
use super::wave3_m_util::{fullmatch, strip};
use super::{branch_tail_distribution, cs, record_lifetime_recovery};
use crate::pyre::DOTALL;
use std::collections::BTreeSet;

pub const FAMILIES: [&str; 3] = ["dead_assignment_narrow_capture", "narrow_field_update_fold", "narrow_store_sequence"];
pub const IDENT: &str = r"[A-Za-z_]\w*";
/// `FIELD`: `obj->member` or `obj.member`.
pub const FIELD: &str = r"[A-Za-z_]\w*(?:->|\.)[A-Za-z_]\w*";

type Out = Vec<(&'static str, Text)>;

/// `a[:len(b)] == b`.
pub fn starts_with_path(a: &[usize], b: &[usize]) -> bool {
    a.len() >= b.len() && a[..b.len()] == *b
}

fn narrow_set(narrow: bool) -> Vec<(u32, bool)> {
    if narrow {
        vec![(8, true), (8, false), (16, true), (16, false)]
    } else {
        vec![(8, true), (8, false), (16, true), (16, false), (32, true), (32, false)]
    }
}

/// `declarations(part)`: `type name [= value];` statements (`support.DECL`) that start a statement.
pub fn declarations(part: &View) -> Vec<Decl> {
    let pattern = re(&format!(r"\b({INTEGER})\s+({IDENT})\s*(?:=\s*([^;{{}}]+))?;"));
    finditer(&pattern, &part.clean, part.opening + 1, part.end)
        .into_iter()
        .filter(|m| boundary(&part.clean, m[0].unwrap()))
        .map(|m| Decl { start: m[0].unwrap(), end: m[1].unwrap(), type_span: span(&m, 1), name_span: span(&m, 2) })
        .collect()
}

/// `declared(part, variable, pos, header)`: `(type, stars)` of the unqualified object in the enclosing lexical scopes, or `None`.
pub fn declared(part: &View, variable: &[char], pos: usize, _header: &[char]) -> Option<(Text, Text)> {
    let full = &part.clean[..part.opening];
    let signature = match full.iter().rposition(|&c| c == '(') {
        Some(i) => &full[i + 1..],
        None => full,
    };
    let pattern = re(&format!(r"\b({IDENT}(?:[ \t]+{IDENT})*?)[ \t]+(\*?)[ \t]*{}\b[ \t]*(?=[;=,)])", esc(variable)));
    let mut choices: Vec<(Vec<usize>, Text, Text)> = vec![];
    for hit in pattern.find_all(signature) {
        choices.push((vec![], strip(group(signature, &hit, 1)).to_vec(), group(signature, &hit, 2).to_vec()));
    }
    let path = block_path(part, pos);
    let before = slice(&part.clean, part.opening + 1, pos);
    for hit in pattern.find_all(before) {
        let start = part.opening + 1 + hit[0].unwrap();
        let scope = block_path(part, start);
        if starts_with_path(&path, &scope) {
            choices.push((scope, strip(group(before, &hit, 1)).to_vec(), group(before, &hit, 2).to_vec()));
        }
    }
    if choices.is_empty() {
        return None;
    }
    let depth = choices.iter().map(|c| c.0.len()).max().unwrap();
    choices.retain(|c| c.0.len() == depth);
    if choices.len() == 1 {
        let c = choices.remove(0);
        Some((c.1, c.2))
    } else {
        None
    }
}

/// `field_type(part, expression, pos, header, arch, narrow=True)`: the member's type spelling when it is a uniquely declared
/// 8/16-bit (any with `narrow` false up to 32-bit) integer member. `Err` where `fields` cannot answer.
pub fn field_type(part: &View, expression: &[char], pos: usize, header: &[char], arch: Option<&[char]>, narrow: bool) -> Result<Option<Text>, Bail> {
    let Some(hit) = fullmatch(&[&cs(&format!(r"({IDENT})(->|\.)({IDENT})"))], 0, expression) else { return Ok(None) };
    let (g1, g2, g3) = (group(expression, &hit, 1), group(expression, &hit, 2), group(expression, &hit, 3));
    let mut obj = declared(part, g1, pos, header);
    if obj.is_none() {
        let context = blank(&joined(header, &part.source[..part.opening]));
        let external: Vec<Text> =
            re(&format!(r"\bextern\s+({IDENT})\s+{}\s*;", esc(g1))).find_all(&context).iter().map(|m| group(&context, m, 1).to_vec()).collect();
        if external.len() != 1 {
            return Ok(None);
        }
        obj = Some((external[0].clone(), vec![]));
    }
    let obj = obj.unwrap();
    if re_m(&format!(r"^\s*#\s*define\s+{}\b", esc(&obj.0))).search(&joined(header, &part.source), 0).is_some() {
        return Ok(None);
    }
    if (g2 == ['-', '>']) != !obj.1.is_empty() {
        return Ok(None);
    }
    let all = fields(&joined(header, &part.source[..part.opening])).ok_or(Bail)?;
    let members: Vec<Text> = all.into_iter().filter(|(record, _, member, _)| *record == obj.0 && member == g3).map(|f| f.1).collect();
    if members.len() != 1 {
        return Ok(None);
    }
    let kind = integer_abi::scalar(&members[0], &joined(header, &part.source), arch, &[]);
    Ok(match kind {
        Some(k) if narrow_set(narrow).contains(&k) => Some(members[0].clone()),
        _ => None,
    })
}

/// `scalar_type(part, variable, pos, header, arch)`: `(bits, signed)` of a plain (non-pointer) declared scalar.
pub fn scalar_type(part: &View, variable: &[char], pos: usize, header: &[char], arch: Option<&[char]>) -> Option<(u32, bool)> {
    let obj = declared(part, variable, pos, header)?;
    if !obj.1.is_empty() {
        return None;
    }
    integer_abi::scalar(&obj.0, &joined(header, &part.source), arch, &[])
}

/// `opaque_use(part, variable, header)`: a macro can hide a read/write/address escape the plain C CFG cannot see.
pub fn opaque_use(part: &View, variable: &[char], header: &[char]) -> bool {
    let context = blank(&joined(header, &part.source));
    let mut defs: Vec<(Text, Text)> = vec![];
    for m in re_m(&format!(r"^\s*#\s*define\s+({IDENT})([^\n]*)")).find_all(&context) {
        let (k, v) = (group(&context, &m, 1).to_vec(), group(&context, &m, 2).to_vec());
        match defs.iter_mut().find(|d| d.0 == k) {
            Some(e) => e.1 = v,
            None => defs.push((k, v)),
        }
    }
    let known = |k: &Text| defs.iter().any(|d| d.0 == *k);
    let idents = |t: &[char]| -> BTreeSet<Text> { re(IDENT).find_all(t).iter().map(|m| t[m[0].unwrap()..m[1].unwrap()].to_vec()).collect() };
    let mut pending: Vec<Text> = idents(part.body()).into_iter().filter(|w| known(w)).collect();
    let mut seen: BTreeSet<Text> = BTreeSet::new();
    let word = word_re(variable);
    while let Some(m) = pending.pop() {
        if seen.contains(&m) {
            return true;
        }
        seen.insert(m.clone());
        let body = defs.iter().find(|d| d.0 == m).unwrap().1.clone();
        if body.contains(&'\\') || word.search(&body, 0).is_some() {
            return true;
        }
        if body.first() == Some(&'(')
            && re(&format!(r"\b{}\s*\([^;{{}}]*\b{}\b", esc(&m), esc(variable))).search(part.body(), 0).is_some()
        {
            return true;
        }
        pending.extend(idents(&body).into_iter().filter(|w| known(w) && !seen.contains(w)));
    }
    false
}

fn address_taken(part: &View, variable: &[char]) -> bool {
    re(&format!(r"(?<!&)&(?!&)\s*\(*\s*{}\b", esc(variable))).search(part.body(), 0).is_some()
}

/// `expression_ok(part, expression, pos, header, arch)`: a pure expression of signed 8/16/32-bit locals and small constants.
pub fn expression_ok(part: &View, expression: &[char], pos: usize, header: &[char], arch: Option<&[char]>) -> bool {
    if !pure(expression) || re(r"\b(?:0[xX][\da-fA-F]+|\d+)[uUlL]+\b").search(expression, 0).is_some() {
        return false;
    }
    for m in re(r"\b(?:0[xX][0-9a-fA-F]+|[0-9]+)\b").find_all(expression) {
        let v = &expression[m[0].unwrap()..m[1].unwrap()];
        if v.len() > 12 {
            return false;
        }
        let text: String = v.iter().collect();
        let n = if text.to_lowercase().starts_with("0x") { u64::from_str_radix(&text[2..], 16) } else { text.parse::<u64>() };
        if n.map_or(true, |n| n > 2147483647) {
            return false;
        }
    }
    let words: BTreeSet<Text> =
        re(&format!(r"\b{IDENT}\b")).find_all(expression).iter().map(|m| expression[m[0].unwrap()..m[1].unwrap()].to_vec()).collect();
    !words.is_empty()
        && words.iter().all(|w| {
            matches!(scalar_type(part, w, pos, header, arch), Some((8 | 16 | 32, true)))
                && !opaque_use(part, w, header)
                && !address_taken(part, w)
        })
}

/// `plain_store(part, start, end, header, arch)`: `obj.field = name_or_digits;` on a 8/16/32-bit field from a plain scalar or a number.
pub fn plain_store(part: &View, start: usize, end: usize, header: &[char], arch: Option<&[char]>) -> Result<bool, Bail> {
    let text = strip(slice(&part.clean, start, end));
    let Some(hit) = fullmatch(&[&cs(&format!(r"({FIELD})\s*=(?!=)\s*({IDENT}|\d+)\s*;"))], 0, text) else { return Ok(false) };
    if field_type(part, group(text, &hit, 1), start, header, arch, false)?.is_none() {
        return Ok(false);
    }
    let rhs = group(text, &hit, 2);
    Ok(!rhs[0].is_alphabetic() && rhs[0] != '_' || scalar_type(part, rhs, start, header, arch).is_some())
}

fn macros_of(header: &[char], source: &[char]) -> BTreeSet<Text> {
    let all = joined(header, source);
    re_m(&format!(r"^\s*#\s*define\s+({IDENT})\b")).find_all(&all).iter().map(|m| group(&all, m, 1).to_vec()).collect()
}

fn idents_of(t: &[char]) -> Vec<Text> {
    re(IDENT).find_all(t).iter().map(|m| t[m[0].unwrap()..m[1].unwrap()].to_vec()).collect()
}

/// `captures(part, header, arch)`: stage a captured assignment through a typed temporary around adjacent plain stores.
pub fn captures(part: &View, header: &[char], arch: Option<&[char]>) -> Result<Out, Bail> {
    let pattern = re(&format!(r"({FIELD})\s*=(?!=)\s*\(\s*({IDENT})\s*=(?!=)\s*([^;{{}}]+)\)\s*;"));
    if pattern.search(part.body(), 0).is_none() {
        return Ok(vec![]);
    }
    let decls = declarations(part);
    let flow = match Flow::build(part.clone(), &decls)? {
        Some(f) => f,
        None => return Ok(vec![]),
    };
    let mut result: Out = vec![];
    let region = slice(&part.clean, part.opening + 1, part.end.saturating_sub(1)).to_vec();
    for hit in pattern.find_all(&region) {
        let start = part.opening + 1 + hit[0].unwrap();
        let end = part.opening + 1 + hit[1].unwrap();
        let Some(node) = flow.at(start) else { continue };
        if node.start != start || node.end != end {
            continue;
        }
        let variable = group(&region, &hit, 2);
        let Some(typ) = field_type(part, group(&region, &hit, 1), start, header, arch, true)? else { continue };
        if scalar_type(part, variable, start, header, arch) != Some((32, true)) {
            continue;
        }
        if opaque_use(part, variable, header) {
            continue;
        }
        if decls.iter().filter(|d| d.name(part) == variable).count() != 1
            || !flow.names.contains(variable)
            || node.successors.iter().any(|&n| flow.nodes[n].live.contains(variable))
        {
            continue;
        }
        let rhs = strip(group(&region, &hit, 3)).to_vec();
        if !expression_ok(part, &rhs, start, header, arch) {
            continue;
        }
        let (mut first, mut last) = (start, end);
        for _ in 0..2 {
            let mut previous = None;
            for n in &flow.nodes {
                if n.end <= first && strip(slice(&part.clean, n.end, first)).is_empty() && plain_store(part, n.start, n.end, header, arch)? {
                    previous = Some(n.start);
                    break;
                }
            }
            match previous {
                Some(s) => first = s,
                None => break,
            }
        }
        for _ in 0..2 {
            let mut following = None;
            for n in &flow.nodes {
                if n.start >= last && strip(slice(&part.clean, last, n.start)).is_empty() && plain_store(part, n.start, n.end, header, arch)? {
                    following = Some(n.end);
                    break;
                }
            }
            match following {
                Some(e) => last = e,
                None => break,
            }
        }
        let mut temp = cs("__repair_next_field");
        let all = joined(header, &part.source);
        while word_re(&temp).search(&all, 0).is_some() {
            temp.push('_');
        }
        let macros = macros_of(header, &part.source);
        if idents_of(slice(&part.clean, first, last)).iter().any(|w| macros.contains(w)) {
            continue;
        }
        let mut spans = vec![(first, last)];
        if (start, end) != (first, last) {
            spans.push((start, end));
        }
        for (a, b) in spans {
            let mut body: Text = slice(&part.source, a, start).to_vec();
            body.extend_from_slice(group(&region, &hit, 1));
            body.extend(cs(" = "));
            body.extend_from_slice(&temp);
            body.push(';');
            body.extend_from_slice(slice(&part.source, end, b));
            let mut replacement = cs("{\n");
            replacement.extend_from_slice(&typ);
            replacement.push(' ');
            replacement.extend_from_slice(&temp);
            replacement.extend(cs(" = "));
            replacement.extend_from_slice(&rhs);
            replacement.extend(cs(";\n"));
            replacement.extend_from_slice(&body);
            replacement.extend(cs("\n}"));
            result.push((FAMILIES[0], edit(&part.source, &[(a, b, replacement)])));
        }
        if result.len() >= 6 {
            break;
        }
    }
    Ok(result)
}

#[derive(Debug)]
enum Tree {
    Num(i128),
    Name(Text),
    Add(Box<Tree>, Box<Tree>),
    Sub(Box<Tree>, Box<Tree>),
    Div(Box<Tree>, Box<Tree>),
    /// A valid literal outside `0..=2147483647`: a constant the interval reader refuses.
    Big,
}

const PY_KEYWORDS: [&str; 35] = [
    "False", "None", "True", "and", "as", "assert", "async", "await", "break", "class", "continue", "def", "del", "elif", "else", "except",
    "finally", "for", "from", "global", "if", "import", "in", "is", "lambda", "nonlocal", "not", "or", "pass", "raise", "return", "try",
    "while", "with", "yield",
];

fn int_literal(t: &str) -> Option<Tree> {
    let lower = t.to_ascii_lowercase();
    let (radix, digits) = if let Some(r) = lower.strip_prefix("0x") {
        (16, r.to_string())
    } else if let Some(r) = lower.strip_prefix("0o") {
        (8, r.to_string())
    } else if let Some(r) = lower.strip_prefix("0b") {
        (2, r.to_string())
    } else {
        (10, lower.clone())
    };
    let prefixed = radix != 10;
    let d = digits.as_str();
    if d.is_empty() || d.ends_with('_') || d.contains("__") || (!prefixed && d.starts_with('_')) {
        return None;
    }
    let d = d.strip_prefix('_').unwrap_or(d);
    let plain: String = d.chars().filter(|&c| c != '_').collect();
    if plain.is_empty() || !plain.chars().all(|c| c.is_digit(radix)) {
        return None;
    }
    if radix == 10 && plain.len() > 1 && plain.starts_with('0') && !plain.chars().all(|c| c == '0') {
        return None;
    }
    Some(match u128::from_str_radix(&plain, radix) {
        Ok(v) if v <= 2147483647 => Tree::Num(v as i128),
        _ => Tree::Big,
    })
}

struct Parser {
    toks: Vec<Tok>,
    at: usize,
}

#[derive(Debug, Clone)]
enum Tok {
    Int(Tree2),
    Name(Text),
    Op(char),
}

/// A `Tok::Int` payload: the value, or `Big`.
#[derive(Debug, Clone)]
enum Tree2 {
    Num(i128),
    Big,
}

fn tokens(text: &[char]) -> Result<Option<Vec<Tok>>, Bail> {
    let mut out = vec![];
    let mut depth = 0usize;
    let mut i = 0;
    while i < text.len() {
        let c = text[i];
        if !(c.is_ascii() && (c == '\n' || c == '\t' || (' '..='~').contains(&c))) || c == '\\' || c == '#' {
            return Err(Bail);
        }
        if c == ' ' || c == '\t' {
            i += 1;
        } else if c == '\n' {
            if depth == 0 {
                return Ok(None);
            }
            i += 1;
        } else if c.is_ascii_digit() {
            let mut j = i;
            while j < text.len() && (text[j].is_ascii_alphanumeric() || text[j] == '_') {
                j += 1;
            }
            if text.get(j) == Some(&'.') {
                return Ok(None);
            }
            let word: String = text[i..j].iter().collect();
            match int_literal(&word) {
                Some(Tree::Num(v)) => out.push(Tok::Int(Tree2::Num(v))),
                Some(_) => out.push(Tok::Int(Tree2::Big)),
                None => return Ok(None),
            }
            i = j;
        } else if c.is_ascii_alphabetic() || c == '_' {
            let mut j = i;
            while j < text.len() && (text[j].is_ascii_alphanumeric() || text[j] == '_') {
                j += 1;
            }
            let word: String = text[i..j].iter().collect();
            if PY_KEYWORDS.contains(&word.as_str()) {
                return Ok(None);
            }
            out.push(Tok::Name(text[i..j].to_vec()));
            i = j;
        } else if c == '/' && text.get(i + 1) == Some(&'/') {
            return Ok(None);
        } else if "+-/".contains(c) {
            out.push(Tok::Op(c));
            i += 1;
        } else if c == '(' {
            depth += 1;
            out.push(Tok::Op(c));
            i += 1;
        } else if c == ')' {
            if depth == 0 {
                return Ok(None);
            }
            depth -= 1;
            out.push(Tok::Op(c));
            i += 1;
        } else {
            return Ok(None);
        }
    }
    Ok(Some(out))
}

impl Parser {
    fn peek(&self) -> Option<&Tok> {
        self.toks.get(self.at)
    }

    fn expr(&mut self) -> Option<Tree> {
        let mut left = self.term()?;
        while let Some(Tok::Op(o)) = self.peek().cloned() {
            if o != '+' && o != '-' {
                break;
            }
            self.at += 1;
            let right = self.term()?;
            left = if o == '+' { Tree::Add(Box::new(left), Box::new(right)) } else { Tree::Sub(Box::new(left), Box::new(right)) };
        }
        Some(left)
    }

    fn term(&mut self) -> Option<Tree> {
        let mut left = self.atom()?;
        while let Some(Tok::Op('/')) = self.peek() {
            self.at += 1;
            let right = self.atom()?;
            left = Tree::Div(Box::new(left), Box::new(right));
        }
        Some(left)
    }

    fn atom(&mut self) -> Option<Tree> {
        let t = self.peek()?.clone();
        self.at += 1;
        match t {
            Tok::Int(Tree2::Num(v)) => Some(Tree::Num(v)),
            Tok::Int(Tree2::Big) => Some(Tree::Big),
            Tok::Name(n) => Some(Tree::Name(n)),
            Tok::Op('(') => {
                let inner = self.expr()?;
                match self.peek() {
                    Some(Tok::Op(')')) => {
                        self.at += 1;
                        Some(inner)
                    }
                    _ => None,
                }
            }
            _ => None,
        }
    }
}

/// `ast.parse(expression, mode='eval').body` restricted to what `interval` reads (integers, names, `+ - /`, parentheses): any other
/// tree or a syntax error is `None`, which `interval` answers `None` for as well.
fn parse(expression: &[char]) -> Result<Option<Tree>, Bail> {
    let Some(toks) = tokens(expression)? else { return Ok(None) };
    let mut p = Parser { toks, at: 0 };
    let tree = p.expr();
    Ok(match tree {
        Some(t) if p.at == p.toks.len() => Some(t),
        _ => None,
    })
}

fn signed_range(bits: (u32, bool)) -> (i128, i128) {
    if bits.1 {
        (-(1i128 << (bits.0 - 1)), (1i128 << (bits.0 - 1)) - 1)
    } else {
        (0, (1i128 << bits.0) - 1)
    }
}

/// `interval(part, expression, pos, header, arch, seen=())`: single-definition scalar intervals; anything unknown is `None`.
pub fn interval(part: &View, expression: &[char], pos: usize, header: &[char], arch: Option<&[char]>, seen: &[Text]) -> Result<Option<(i128, i128)>, Bail> {
    let expression = strip(expression);
    if expression.len() > 512 || seen.len() > 6 {
        return Ok(None);
    }
    let context = joined(header, &part.source);
    if let Some(cast) = fullmatch(&[&cs(&format!(r"\(\s*({IDENT}|signed short|unsigned short)\s*\)\s*(.+)"))], DOTALL, expression) {
        let bits = integer_abi::scalar(group(expression, &cast, 1), &context, arch, &[]);
        let Some(bits) = bits.filter(|b| narrow_set(true).contains(b)) else { return Ok(None) };
        let inner = strip(group(expression, &cast, 2));
        let is_field = fullmatch(&[&cs(FIELD)], 0, inner).is_some();
        let ok = if is_field && field_type(part, inner, pos, header, arch, true)?.is_some() {
            true
        } else {
            fullmatch(&[&cs(IDENT)], 0, inner).is_some() && interval(part, inner, pos, header, arch, seen)?.is_some()
        };
        return Ok(if ok { Some(signed_range(bits)) } else { None });
    }
    if fullmatch(&[&cs(FIELD)], 0, expression).is_some() {
        let typ = field_type(part, expression, pos, header, arch, true)?;
        let bits = typ.and_then(|t| integer_abi::scalar(&t, &context, arch, &[]));
        return Ok(bits.map(signed_range));
    }
    let Some(tree) = parse(expression)? else { return Ok(None) };
    visit(part, &tree, pos, header, arch, seen)
}

fn visit(part: &View, node: &Tree, pos: usize, header: &[char], arch: Option<&[char]>, seen: &[Text]) -> Result<Option<(i128, i128)>, Bail> {
    match node {
        Tree::Num(v) => Ok(Some((*v, *v))),
        Tree::Big => Ok(None),
        Tree::Name(var) => {
            if seen.contains(var) || opaque_use(part, var, header) {
                return Ok(None);
            }
            if re(&format!(r"&\s*\(*\s*{}\b", esc(var))).search(part.body(), 0).is_some() {
                return Ok(None);
            }
            if !matches!(scalar_type(part, var, pos, header, arch), Some((8 | 16 | 32, true))) {
                return Ok(None);
            }
            let defs = declarations(part).iter().filter(|d| d.name(part) == &var[..]).count();
            let v = esc(var);
            let writes = re(&format!(r"(?<![\w.>]){v}\s*=(?!=)\s*([^;{{}}]+);")).find_all(part.body());
            if writes.len() != 1 {
                return Ok(None);
            }
            let update = re(&format!(
                r"(?<![\w.>])(?:\(\s*)*{v}\b(?:\s*\))*\s*(?:\+\+|--|(?:<<|>>|[+*/%&|^\-])=)|(?:\+\+|--)\s*(?:\(\s*)*{v}\b"
            ));
            if update.search(part.body(), 0).is_some() {
                return Ok(None);
            }
            let write = &writes[0];
            let at = part.opening + 1 + write[0].unwrap();
            let there = block_path(part, at);
            if defs != 1 || at >= pos || !starts_with_path(&block_path(part, pos), &there) {
                return Ok(None);
            }
            let mut next = seen.to_vec();
            next.push(var.clone());
            interval(part, group(part.body(), write, 1), at, header, arch, &next)
        }
        Tree::Add(l, r) | Tree::Sub(l, r) | Tree::Div(l, r) => {
            let a = visit(part, l, pos, header, arch, seen)?;
            let b = visit(part, r, pos, header, arch, seen)?;
            let (Some(a), Some(b)) = (a, b) else { return Ok(None) };
            let result = match node {
                Tree::Add(..) => (a.0 + b.0, a.1 + b.1),
                Tree::Sub(..) => (a.0 - b.1, a.1 - b.0),
                _ => {
                    if !(b.0 == b.1 && b.0 > 0) {
                        return Ok(None);
                    }
                    let trunc = |n: i128| (n.abs() / b.0) * if n < 0 { -1 } else { 1 };
                    (trunc(a.0), trunc(a.1))
                }
            };
            Ok(if -2147483648 <= result.0 && result.0 <= result.1 && result.1 <= 2147483647 { Some(result) } else { None })
        }
    }
}

/// `folds(part, header, arch)`: `f = seed; f = a + b; f = f + n;` folded into one cast sum.
pub fn folds(part: &View, header: &[char], arch: Option<&[char]>) -> Result<Out, Bail> {
    let mut result: Out = vec![];
    let pattern = re(&format!(
        r"({FIELD})\s*=\s*({IDENT});\s*\1\s*=\s*({FIELD}|{IDENT})\s*\+\s*({FIELD}|{IDENT});\s*\1\s*=\s*\1\s*\+\s*(0|[1-9][0-9]*);"
    ));
    let region = slice(&part.clean, part.opening + 1, part.end.saturating_sub(1)).to_vec();
    for hit in pattern.find_all(&region) {
        let start = part.opening + 1 + hit[0].unwrap();
        let end = part.opening + 1 + hit[1].unwrap();
        let whole = &region[hit[0].unwrap()..hit[1].unwrap()];
        let macros = macros_of(header, &part.source);
        if idents_of(whole).iter().any(|w| macros.contains(w)) {
            continue;
        }
        let (field, seed, a, b, n) =
            (group(&region, &hit, 1), group(&region, &hit, 2), group(&region, &hit, 3), group(&region, &hit, 4), group(&region, &hit, 5));
        let Some(typ) = field_type(part, field, start, header, arch, true)? else { continue };
        if (a == field) == (b == field) {
            continue;
        }
        let other = if a == field { b } else { a };
        if fullmatch(&[&cs(IDENT)], 0, other).is_none() {
            continue;
        }
        let ia = interval(part, seed, start, header, arch, &[])?;
        let ib = interval(part, other, start, header, arch, &[])?;
        let (Some(ia), Some(ib)) = (ia, ib) else { continue };
        let bits = integer_abi::scalar(&typ, &joined(header, &part.source), arch, &[]).ok_or(Bail)?;
        let (lo, hi) = signed_range(bits);
        if n.len() > 10 {
            continue;
        }
        let nv: i128 = n.iter().collect::<String>().parse().unwrap_or(0);
        if !(lo <= ia.0 && ia.0 <= ia.1 && ia.1 <= hi) || !(-2147483648 <= lo + ib.0 && lo + ib.0 <= hi + ib.1 && hi + ib.1 <= 2147483647) || hi + nv > 2147483647 {
            continue;
        }
        let mut replacement: Text = field.to_vec();
        replacement.extend(cs(" = ("));
        replacement.extend_from_slice(&typ);
        replacement.extend(cs(")("));
        replacement.extend_from_slice(other);
        replacement.extend(cs(" + "));
        replacement.extend_from_slice(seed);
        replacement.extend(cs(") + "));
        replacement.extend_from_slice(n);
        replacement.push(';');
        let e: Edit = (start, end, replacement);
        result.push((FAMILIES[1], edit(&part.source, &[e])));
        if result.len() >= 4 {
            break;
        }
    }
    Ok(result)
}

/// `variants(source, name, header='', arch=None)`.
pub fn variants(source: &[char], name: &[char], header: &[char], arch: Option<&[char]>) -> Result<Out, Bail> {
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    if re(FORBIDDEN).search(part.body(), 0).is_some() {
        return Ok(vec![]);
    }
    let caps = captures(&part, header, arch)?;
    let mut result = caps.clone();
    result.extend(folds(&part, header, arch)?);
    if !caps.is_empty() {
        let next = view(&caps[0].1, name).ok_or(Bail)?;
        let paired = folds(&next, header, arch)?;
        if !paired.is_empty() {
            result.insert(0, (FAMILIES[2], paired[0].1.clone()));
        }
    }
    Ok(dedup(result))
}

/// `list(machine_drafts(candidates, name, header, arch))`: each original draft, then at most three extra ordinary-judge trials.
pub fn machine_drafts(candidates: &[(Text, Text)], name: &[char], header: &[char], arch: Option<&[char]>) -> Result<Vec<(Text, Text)>, Bail> {
    let mut remaining = 3usize;
    let mut out = vec![];
    for (family, source) in candidates {
        out.push((family.clone(), source.clone()));
        if remaining > 0 {
            let mut choices: Vec<(Text, Text)> = vec![];
            for (k, t) in branch_tail_distribution::variants(source, name, header, arch)? {
                choices.push((cs(k), t));
            }
            for (k, t) in record_lifetime_recovery::variants(source, name, header, arch)? {
                choices.push((cs(k), t));
            }
            for (k, t) in variants(source, name, header, arch)? {
                choices.push((cs(k), t));
            }
            for (kind, candidate) in dedup(choices).into_iter().take(remaining) {
                out.push((kind, candidate));
                remaining -= 1;
            }
        }
    }
    Ok(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{items, list, s, text, tuple};
    let header = |k: usize| a.get(k).map_or(vec![], |h| if *h == "none" { vec![] } else { text(h) });
    let arch = |k: usize| a.get(k).and_then(|x| arch_of(x));
    Some(match name {
        "narrow_store_repairs.variants" => match variants(&text(a[0]), &text(a[1]), &header(2), arch(3).as_deref()) {
            Ok(r) => encode(&r),
            Err(_) => "ni".to_string(),
        },
        "narrow_store_repairs.machine_drafts" => {
            let cands: Vec<(Text, Text)> = items(a[0])
                .iter()
                .map(|d| {
                    let p = items(d);
                    (text(p[0]), text(p[1]))
                })
                .collect();
            match machine_drafts(&cands, &text(a[1]), &header(2), arch(3).as_deref()) {
                Ok(r) => list(&r, |(f, t)| tuple(&[s(f), s(t)])),
                Err(_) => "ni".to_string(),
            }
        }
        _ => "ni".to_string(),
    })
}
