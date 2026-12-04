//! scalar_normalization_scope.py: keep a scalar normalization copy distinct during old-compiler CSE.
//! Public: [`variants`]`(source, name, header)`. The Python reads the conditional's three pieces with `ast.parse`; here a
//! small parser of the same subset (names, integer literals, unary and binary `-`, `<`, parentheses) stands in, and any
//! piece outside that subset cannot satisfy the Python's shape tests either. Complete for every argument.
use super::csource::strip;
use super::integer_repair_support::{edit, locals_for, refs, view, Decl, IDENT};
use super::pattern_repairs::{close, finditer, group, re, re_m, rstrip, slice};
use super::pointer_pair_repairs::qualified_types;
use super::wave21a_util::{encode, esc, joined};
use super::cs;

type Text = Vec<char>;
type Out = Vec<(&'static str, Text)>;

pub const FAMILY: &str = "scalar_normalization_scope";
const LIMIT: usize = 4;

#[derive(Debug, Clone)]
enum E {
    Name(Text),
    Int(bool),
    Neg(Box<E>),
    Sub(Box<E>, Box<E>),
    Cmp(Box<E>, Vec<E>),
}

#[derive(Debug, Clone, PartialEq)]
enum Tok {
    Name(Text),
    Int(bool),
    Open,
    Close,
    Minus,
    Less,
}

const KEYWORDS: [&str; 35] = [
    "False", "None", "True", "and", "as", "assert", "async", "await", "break", "class", "continue", "def", "del", "elif", "else", "except",
    "finally", "for", "from", "global", "if", "import", "in", "is", "lambda", "nonlocal", "not", "or", "pass", "raise", "return", "try",
    "while", "with", "yield",
];

/// Python 3 integer literal: `Some(is_zero)`, `None` when it is no valid int literal.
fn int_literal(w: &[char]) -> Option<bool> {
    let s: String = w.iter().collect();
    let b = s.as_bytes();
    let digits = |body: &str, ok: &dyn Fn(u8) -> bool| -> Option<bool> {
        let bs = body.as_bytes();
        if bs.is_empty() {
            return None;
        }
        let mut prev_digit = false;
        let mut zero = true;
        for &c in bs {
            if c == b'_' {
                if !prev_digit {
                    return None;
                }
                prev_digit = false;
            } else if ok(c) {
                prev_digit = true;
                if c != b'0' {
                    zero = false;
                }
            } else {
                return None;
            }
        }
        if !prev_digit {
            return None;
        }
        Some(zero)
    };
    if b.len() >= 2 && b[0] == b'0' && matches!(b[1], b'x' | b'X') {
        return digits(&s[2..], &|c| c.is_ascii_hexdigit());
    }
    if b.len() >= 2 && b[0] == b'0' && matches!(b[1], b'o' | b'O') {
        return digits(&s[2..], &|c| (b'0'..=b'7').contains(&c));
    }
    if b.len() >= 2 && b[0] == b'0' && matches!(b[1], b'b' | b'B') {
        return digits(&s[2..], &|c| c == b'0' || c == b'1');
    }
    if b[0] == b'0' {
        // `0(_?0)*`
        let mut zero_ok = true;
        let mut i = 1;
        while i < b.len() {
            if b[i] == b'0' {
                i += 1;
            } else if b[i] == b'_' && i + 1 < b.len() && b[i + 1] == b'0' {
                i += 2;
            } else {
                zero_ok = false;
                break;
            }
        }
        return zero_ok.then_some(true);
    }
    digits(&s, &|c| c.is_ascii_digit()).map(|_| false)
}

fn lex(t: &[char]) -> Option<Vec<Tok>> {
    let mut out = vec![];
    let mut depth = 0i32;
    let mut i = 0;
    while i < t.len() {
        let c = t[i];
        match c {
            ' ' | '\t' | '\x0c' => i += 1,
            '\n' | '\r' => {
                if depth <= 0 {
                    return None;
                }
                i += 1;
            }
            '\\' if t.get(i + 1) == Some(&'\n') => i += 2,
            '(' => {
                depth += 1;
                out.push(Tok::Open);
                i += 1;
            }
            ')' => {
                depth -= 1;
                out.push(Tok::Close);
                i += 1;
            }
            '-' => {
                out.push(Tok::Minus);
                i += 1;
            }
            '<' => {
                out.push(Tok::Less);
                i += 1;
            }
            c if c.is_ascii_alphanumeric() || c == '_' => {
                let start = i;
                while i < t.len() && (t[i].is_ascii_alphanumeric() || t[i] == '_') {
                    i += 1;
                }
                let w = &t[start..i];
                if w[0].is_ascii_digit() {
                    out.push(Tok::Int(int_literal(w)?));
                } else {
                    let s: String = w.iter().collect();
                    if KEYWORDS.contains(&s.as_str()) {
                        return None;
                    }
                    out.push(Tok::Name(w.to_vec()));
                }
            }
            _ => return None,
        }
    }
    Some(out)
}

struct P {
    toks: Vec<Tok>,
    at: usize,
}

impl P {
    fn atom(&mut self) -> Option<E> {
        match self.toks.get(self.at)?.clone() {
            Tok::Name(n) => {
                self.at += 1;
                Some(E::Name(n))
            }
            Tok::Int(z) => {
                self.at += 1;
                Some(E::Int(z))
            }
            Tok::Open => {
                self.at += 1;
                let e = self.compare()?;
                if self.toks.get(self.at) != Some(&Tok::Close) {
                    return None;
                }
                self.at += 1;
                Some(e)
            }
            _ => None,
        }
    }
    fn unary(&mut self) -> Option<E> {
        if self.toks.get(self.at) == Some(&Tok::Minus) {
            self.at += 1;
            return Some(E::Neg(Box::new(self.unary()?)));
        }
        self.atom()
    }
    fn sum(&mut self) -> Option<E> {
        let mut left = self.unary()?;
        while self.toks.get(self.at) == Some(&Tok::Minus) {
            self.at += 1;
            left = E::Sub(Box::new(left), Box::new(self.unary()?));
        }
        Some(left)
    }
    fn compare(&mut self) -> Option<E> {
        let left = self.sum()?;
        let mut comps = vec![];
        while self.toks.get(self.at) == Some(&Tok::Less) {
            self.at += 1;
            comps.push(self.sum()?);
        }
        Some(if comps.is_empty() { left } else { E::Cmp(Box::new(left), comps) })
    }
}

/// `ast.parse(text.strip(), mode='eval').body` for the subset; `None`: a syntax error or something outside the subset.
fn parse(t: &[char]) -> Option<E> {
    let toks = lex(strip(t))?;
    let mut p = P { toks, at: 0 };
    let e = p.compare()?;
    (p.at == p.toks.len()).then_some(e)
}

fn is_name(e: &E, n: &[char]) -> bool {
    matches!(e, E::Name(x) if x == n)
}

fn is_zero(e: &E) -> bool {
    matches!(e, E::Int(true))
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Out {
    let Some(part) = view(source, name) else { return vec![] };
    let context = joined(header, source);
    let qualified = qualified_types(&super::csource::sub(&re(r"\bconst\b"), &context, &cs("volatile")));
    let kinds: [Text; 3] = [cs("int"), cs("signed int"), cs("s32")];
    let mut declarations: Vec<(Text, Decl)> = vec![];
    for d in locals_for(&part) {
        let t = d.type_(&part).to_vec();
        if kinds.contains(&t) && !qualified.contains(&t) {
            let n = d.name(&part).to_vec();
            match declarations.iter_mut().find(|(k, _)| *k == n) {
                Some(e) => e.1 = d,
                None => declarations.push((n, d)),
            }
        }
    }
    let lookup = |n: &[char]| declarations.iter().find(|(k, _)| k == n).map(|(_, d)| d);
    let available = |variable: &[char], start: usize| -> bool {
        let decl = lookup(variable).unwrap();
        let scopes: Vec<usize> = (part.opening..decl.start)
            .filter(|&a| part.clean[a] == '{' && close(&part.clean, a, '{', '}').unwrap_or(0) > decl.end)
            .collect();
        let end = scopes.iter().max().and_then(|&m| close(&part.clean, m, '{', '}'));
        decl.end < start
            && start < end.unwrap_or(0)
            && re(&format!(r"(?<!&)&(?!&)\s*\(*\s*{}\b", esc(variable))).search(part.body(), 0).is_none()
    };
    let mut result: Out = vec![];
    let body = part.body();
    for hit in finditer(&re(&format!(r"\b({IDENT})\s*=\s*([^;{{}}]+);")), body, 0, body.len()) {
        let origin = group(body, &hit, 1).to_vec();
        if lookup(&origin).is_none() {
            continue;
        }
        let mut text: Text = strip(group(body, &hit, 2)).to_vec();
        while text.first() == Some(&'(') && text.last() == Some(&')') {
            let mut depth = 0i64;
            let mut pos = 0;
            for (p, &c) in text.iter().enumerate() {
                pos = p;
                depth += (c == '(') as i64 - (c == ')') as i64;
                if depth == 0 {
                    break;
                }
            }
            if pos != text.len() - 1 {
                break;
            }
            text = strip(&text[1..text.len() - 1]).to_vec();
        }
        let pieces: Vec<&[char]> = text.split(|&c| c == '?' || c == ':').collect();
        if pieces.len() != 3 {
            continue;
        }
        let (Some(condition), Some(negative), Some(positive)) = (parse(pieces[0]), parse(pieces[1]), parse(pieces[2])) else {
            // a piece the Python's parser would reject (or that is outside its subset) cannot pass its shape tests
            continue;
        };
        let (negated, operand) = match &negative {
            E::Sub(l, r) => (Some(&**l), Some(&**r)),
            _ => (None, None),
        };
        let unary = matches!(negated, Some(E::Neg(x)) if is_name(x, &origin));
        let zero_sub = matches!(negated, Some(E::Sub(l, r)) if is_zero(l) && is_name(r, &origin));
        let cond_ok = matches!(&condition, E::Cmp(l, c) if is_name(l, &origin) && c.len() == 1 && is_zero(&c[0]));
        let Some(E::Name(operand)) = operand else { continue };
        if !(cond_ok && (unary || zero_sub) && is_name(&positive, &origin)) {
            continue;
        }
        let operand = operand.clone();
        if operand == origin || lookup(&operand).is_none() {
            continue;
        }
        let start = part.opening + 1 + hit[0].unwrap();
        let stop = part.opening + 1 + hit[1].unwrap();
        if !matches!(rstrip(slice(&part.clean, part.opening + 1, start)).last(), Some(';' | '{' | '}')) {
            continue;
        }
        if !available(&origin, start) || !available(&operand, start) {
            continue;
        }
        let directives: Vec<Text> =
            finditer(&re_m(r"^\s*#.*$"), &context, 0, context.len()).iter().map(|m| group(&context, m, 0).to_vec()).collect();
        let types = [&origin, &operand]
            .iter()
            .map(|v| esc(lookup(v).unwrap().type_(&part)))
            .collect::<Vec<_>>()
            .join("|");
        let both = re(&format!(r"\b(?:{}|{})\b", esc(&origin), esc(&operand)));
        let define = re(&format!(r"\s*#\s*define\s+(?:{types})\b"));
        if directives.iter().any(|line| {
            rstrip(line).last() == Some(&'\\') || both.search(line, 0).is_some() || define.match_at(line, 0).is_some()
        }) {
            continue;
        }
        let origin_type = lookup(&origin).unwrap().type_(&part).to_vec();
        let saved: Vec<&Decl> = declarations
            .iter()
            .filter(|(v, d)| {
                *v != origin && *v != operand && d.type_(&part) == origin_type.as_slice() && available(v, start) && refs(&part, d).is_empty()
            })
            .map(|(_, d)| d)
            .collect();
        for decl in saved.into_iter().take(LIMIT) {
            let variable = decl.name(&part).to_vec();
            let vre = re(&format!(r"\b{}\b", esc(&variable)));
            if directives.iter().any(|line| vre.search(line, 0).is_some()) {
                continue;
            }
            let (o, v, p) = (origin.iter().collect::<String>(), variable.iter().collect::<String>(), operand.iter().collect::<String>());
            let replacement = format!("do {{{v}={o}; if({o}<0){{{o}=0;{v}=-{v}-{p};}}}} while(0); {o}={v};");
            result.push((FAMILY, edit(source, &[(start, stop, cs(&replacement))])));
            if result.len() >= LIMIT {
                return result;
            }
        }
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::text;
    match name {
        "scalar_normalization_scope.variants" => {
            if a.len() < 2 || a.len() > 3 || a.iter().any(|x| *x == "none") {
                return Some("ni".into());
            }
            let header = if a.len() == 3 { text(a[2]) } else { vec![] };
            Some(encode(&variants(&text(a[0]), &text(a[1]), &header)))
        }
        _ => None,
    }
}
