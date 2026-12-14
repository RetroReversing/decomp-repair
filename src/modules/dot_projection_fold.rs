//! Rust-only repair: a vector projection m2c spread over load, product and sum temporaries, written the way it was
//! programmed: `d = a0 * b0 + a1 * b1 + a2 * b2;` then `b_k = b_k - d * a_k;` per component, with one dot local shared
//! by every such block of the function.
//!
//! An SN GCC 2.8.1 `-mfp32` N64 function (a bowling game's basis orthogonaliser, 83 instructions, 200 -> 0) removed a
//! vector's component along a normalised one, once on a global record and once per record of a ten-element table.
//! m2c had held every field in its own `f64` local, every product and partial sum in another, the updated components in
//! store temporaries (two of them stored in reverse order), and named the dot product `temp_fv1` in one block and
//! `temp_fv1_2` in the other. The instructions were already the target's; only the FP registers differed. Those
//! temporaries are user variables to GCC, and their number, lifetimes and the merged dot local are what global.c
//! colours by: inlining the loads alone (200), sharing the dot local alone (210), or folding one block without the
//! other (120) all missed; written as source the whole set matched. A one-step search sees none of it, so this family
//! offers the combined child (every block rewritten, one dot local) as well as each block alone.
//!
//! A block is a run of consecutive simple assignments (`local = expr;` to a float local, or a store through a pointer,
//! field or array) in one brace level. The run is evaluated symbolically (each float local replaced by what it holds)
//! and taken only when every store it makes is `B_k = B_k - D * A_k` (or `A_k * D`) for one sum of products `D`, no `A`
//! is stored, every float local the run assigns is mentioned only inside such runs (first as an assignment), and at
//! least two components are stored. Memory reads are written where they are used, so stores and reads must be of
//! distinct places, which is what the symbolic match proves textually. Hypotheses about allocation are not confirmed in
//! the compiler's source; the exact judge decides.
use super::integer_repair_support::{edit, view};
use super::{cs, RustRepairMeta};
use std::collections::{HashMap, HashSet};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "dot_projection_fold",
    families: &["dot_projection_fold"],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "dot_projection_fold";

type Text = Vec<char>;

#[derive(Clone, Debug, PartialEq, Eq)]
enum Expr {
    Atom(String),
    Bin(char, Box<Expr>, Box<Expr>),
}

fn ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// A tiny expression parser: `+ - * /`, parentheses, float casts (dropped) and atoms (identifiers with call
/// arguments, subscripts, `.`/`->` chains, prefix `*`/`&`, numbers). `None` for anything else.
struct Parser<'a> {
    s: &'a [char],
    i: usize,
    floats: &'a HashSet<String>,
}

const FLOAT_TYPES: &[&str] = &["f64", "f32", "double", "float"];

impl<'a> Parser<'a> {
    fn ws(&mut self) {
        while self.i < self.s.len() && self.s[self.i].is_whitespace() {
            self.i += 1;
        }
    }
    fn peek(&mut self) -> Option<char> {
        self.ws();
        self.s.get(self.i).copied()
    }
    fn sum(&mut self) -> Option<Expr> {
        let mut left = self.product()?;
        while let Some(c @ ('+' | '-')) = self.peek() {
            self.i += 1;
            let right = self.product()?;
            left = Expr::Bin(c, Box::new(left), Box::new(right));
        }
        Some(left)
    }
    fn product(&mut self) -> Option<Expr> {
        let mut left = self.unary()?;
        while let Some(c @ ('*' | '/')) = self.peek() {
            self.i += 1;
            let right = self.unary()?;
            left = Expr::Bin(c, Box::new(left), Box::new(right));
        }
        Some(left)
    }
    fn balanced(&self, from: usize) -> Option<usize> {
        let (open, shut) = match self.s[from] {
            '(' => ('(', ')'),
            '[' => ('[', ']'),
            _ => return None,
        };
        let mut depth = 0i32;
        for k in from..self.s.len() {
            if self.s[k] == open {
                depth += 1;
            } else if self.s[k] == shut {
                depth -= 1;
                if depth == 0 {
                    return Some(k + 1);
                }
            }
        }
        None
    }
    fn unary(&mut self) -> Option<Expr> {
        match self.peek()? {
            '(' => {
                let end = self.balanced(self.i)?;
                let inner: String = self.s[self.i + 1..end - 1].iter().collect();
                if FLOAT_TYPES.contains(&inner.trim()) {
                    self.i = end;
                    return self.unary();
                }
                self.i += 1;
                let e = self.sum()?;
                if self.peek()? != ')' {
                    return None;
                }
                self.i += 1;
                Some(e)
            }
            _ => self.atom(),
        }
    }
    fn atom(&mut self) -> Option<Expr> {
        self.ws();
        let start = self.i;
        while self.i < self.s.len() && matches!(self.s[self.i], '*' | '&') {
            self.i += 1;
            self.ws();
        }
        if self.i < self.s.len() && self.s[self.i] == '(' {
            // `*(T *)p`-style: a cast operand of a dereference is part of the atom.
            let end = self.balanced(self.i)?;
            self.i = end;
            self.ws();
        }
        let ident_start = self.i;
        while self.i < self.s.len() && (ident_char(self.s[self.i]) || self.s[self.i] == '.') {
            self.i += 1;
        }
        if self.i == ident_start {
            return None;
        }
        loop {
            match self.s.get(self.i) {
                Some('(') | Some('[') => self.i = self.balanced(self.i)?,
                Some('.') => {
                    self.i += 1;
                    while self.i < self.s.len() && ident_char(self.s[self.i]) {
                        self.i += 1;
                    }
                }
                Some('-') if self.s.get(self.i + 1) == Some(&'>') => {
                    self.i += 2;
                    while self.i < self.s.len() && ident_char(self.s[self.i]) {
                        self.i += 1;
                    }
                }
                _ => break,
            }
        }
        let raw: String = self.s[start..self.i].iter().collect();
        let text = raw.split_whitespace().collect::<Vec<_>>().join(" ");
        let _ = self.floats;
        Some(Expr::Atom(text))
    }
}

fn parse(text: &[char], floats: &HashSet<String>) -> Option<Expr> {
    let mut p = Parser { s: text, i: 0, floats };
    let e = p.sum()?;
    p.ws();
    (p.i == text.len()).then_some(e)
}

fn substitute(e: &Expr, env: &HashMap<String, Expr>) -> Expr {
    match e {
        Expr::Atom(a) => env.get(a).cloned().unwrap_or_else(|| e.clone()),
        Expr::Bin(op, l, r) => Expr::Bin(*op, Box::new(substitute(l, env)), Box::new(substitute(r, env))),
    }
}

fn render(e: &Expr) -> String {
    fn prec(e: &Expr) -> u8 {
        match e {
            Expr::Atom(_) => 3,
            Expr::Bin('*' | '/', _, _) => 2,
            Expr::Bin(..) => 1,
        }
    }
    match e {
        Expr::Atom(a) => a.clone(),
        Expr::Bin(op, l, r) => {
            let mine = prec(e);
            let ls = if prec(l) < mine { format!("({})", render(l)) } else { render(l) };
            let rs = if prec(r) <= mine && !matches!(r.as_ref(), Expr::Atom(_)) { format!("({})", render(r)) } else { render(r) };
            format!("{ls} {op} {rs}")
        }
    }
}

/// The products of a left-leaning or nested sum of at least two `x * y` terms.
fn products(e: &Expr, out: &mut Vec<(Expr, Expr)>) -> bool {
    match e {
        Expr::Bin('+', l, r) => products(l, out) && products(r, out),
        Expr::Bin('*', l, r) => {
            out.push(((**l).clone(), (**r).clone()));
            true
        }
        _ => false,
    }
}

fn atom(e: &Expr) -> Option<&str> {
    match e {
        Expr::Atom(a) => Some(a),
        _ => None,
    }
}

struct Line {
    start: usize,
    end: usize,
    indent: String,
    lhs: String,
    rhs: Text,
}

struct Run {
    lines: Vec<Line>,
    assigned: Vec<String>,
    dot: Expr,
    dot_name: String,
    stores: Vec<(String, String)>,
}

/// The function's float locals (`f64 a;`, `f32 b, c;` at the start of a line).
fn float_locals(body: &str) -> HashSet<String> {
    let mut out = HashSet::new();
    for line in body.lines() {
        let t = line.trim();
        let Some(rest) = FLOAT_TYPES.iter().find_map(|ty| t.strip_prefix(ty).filter(|r| r.starts_with(' '))) else {
            continue;
        };
        let Some(rest) = rest.trim().strip_suffix(';') else { continue };
        for name in rest.split(',') {
            let n = name.trim();
            if !n.is_empty() && n.chars().all(ident_char) {
                out.insert(n.to_string());
            }
        }
    }
    out
}

/// Each line of the body that is one simple assignment `lhs = rhs;`, with its span in the source.
fn assignment(source: &[char], start: usize, end: usize) -> Option<Line> {
    let text: String = source[start..end].iter().collect();
    let indent: String = text.chars().take_while(|c| c.is_whitespace()).collect();
    let t = text.trim();
    let t = t.strip_suffix(';')?;
    if t.contains(';') || t.contains('{') || t.contains('}') {
        return None;
    }
    let chars: Vec<char> = t.chars().collect();
    let mut depth = 0i32;
    let mut eq = None;
    for (k, &c) in chars.iter().enumerate() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            '=' if depth == 0 => {
                let prev = if k > 0 { chars[k - 1] } else { ' ' };
                let next = chars.get(k + 1).copied().unwrap_or(' ');
                if next == '=' || "=!<>+-*/%&|^".contains(prev) {
                    return None;
                }
                eq = Some(k);
                break;
            }
            _ => {}
        }
    }
    let eq = eq?;
    let lhs_raw: String = chars[..eq].iter().collect();
    let lhs = lhs_raw.split_whitespace().collect::<Vec<_>>().join(" ");
    if lhs.is_empty() {
        return None;
    }
    Some(Line { start, end, indent, lhs, rhs: chars[eq + 1..].to_vec() })
}

fn mentions(body: &[char], name: &str) -> Vec<usize> {
    let n: Vec<char> = name.chars().collect();
    let mut out = vec![];
    let mut k = 0;
    while k + n.len() <= body.len() {
        if body[k..k + n.len()] == n[..]
            && (k == 0 || !(ident_char(body[k - 1]) || body[k - 1] == '.' || body[k - 1] == '>'))
            && (k + n.len() == body.len() || !ident_char(body[k + n.len()]))
        {
            out.push(k);
            k += n.len();
        } else {
            k += 1;
        }
    }
    out
}

/// Evaluate one run of assignment lines; `Some` when it is a projection.
fn projection(lines: Vec<Line>, floats: &HashSet<String>) -> Option<Run> {
    let mut env: HashMap<String, Expr> = HashMap::new();
    let mut assigned: Vec<String> = vec![];
    let mut stores: Vec<(String, Expr)> = vec![];
    let mut last_name: HashMap<String, String> = HashMap::new();
    for line in &lines {
        let e = substitute(&parse(&line.rhs, floats)?, &env);
        if floats.contains(&line.lhs) {
            if !assigned.contains(&line.lhs) {
                assigned.push(line.lhs.clone());
            }
            last_name.insert(render(&e), line.lhs.clone());
            env.insert(line.lhs.clone(), e);
        } else {
            stores.push((line.lhs.clone(), e));
        }
    }
    if stores.len() < 2 {
        return None;
    }
    let mut dot: Option<Expr> = None;
    let mut out = vec![];
    for (lv, e) in &stores {
        let Expr::Bin('-', l, r) = e else { return None };
        if atom(l) != Some(lv.as_str()) {
            return None;
        }
        let Expr::Bin('*', x, y) = r.as_ref() else { return None };
        let (d, a) = match (atom(x), atom(y)) {
            (_, Some(a)) if !matches!(x.as_ref(), Expr::Atom(_)) => (x.as_ref(), a),
            (Some(a), _) if !matches!(y.as_ref(), Expr::Atom(_)) => (y.as_ref(), a),
            _ => return None,
        };
        match &dot {
            None => dot = Some(d.clone()),
            Some(k) if k == d => {}
            _ => return None,
        }
        out.push((lv.clone(), a.to_string()));
    }
    let dot = dot?;
    let mut terms = vec![];
    if !products(&dot, &mut terms) || terms.len() < 2 || terms.iter().any(|(x, y)| atom(x).is_none() || atom(y).is_none()) {
        return None;
    }
    let stored: HashSet<&str> = out.iter().map(|(b, _)| b.as_str()).collect();
    if out.iter().any(|(_, a)| stored.contains(a.as_str())) || stored.len() != out.len() {
        return None;
    }
    // Every store's `A` is a factor of the dot product (the projection is along that vector).
    let factors: HashSet<String> = terms.iter().flat_map(|(x, y)| [render(x), render(y)]).collect();
    if out.iter().any(|(b, a)| !factors.contains(a) || !factors.contains(b)) {
        return None;
    }
    let dot_name = last_name.get(&render(&dot))?.clone();
    // Stores in the order their components appear in the dot product.
    let rank = |a: &str| terms.iter().position(|(x, y)| atom(x) == Some(a) || atom(y) == Some(a)).unwrap_or(usize::MAX);
    out.sort_by_key(|(_, a)| rank(a));
    Some(Run { lines, assigned, dot, dot_name, stores: out })
}

fn runs(source: &[char], part_open: usize, part_end: usize, floats: &HashSet<String>) -> Vec<Run> {
    let mut found = vec![];
    let mut current: Vec<Line> = vec![];
    let mut k = part_open + 1;
    let flush = |current: &mut Vec<Line>, found: &mut Vec<Run>| {
        // The longest suffix whose first line is a float local's assignment.
        let lines = std::mem::take(current);
        let Some(first) = lines.iter().position(|l| floats.contains(&l.lhs)) else { return };
        if let Some(r) = projection(lines.into_iter().skip(first).collect(), floats) {
            found.push(r);
        }
    };
    while k < part_end {
        let end = source[k..part_end].iter().position(|&c| c == '\n').map(|p| k + p).unwrap_or(part_end);
        match assignment(source, k, end) {
            Some(line) if floats.contains(&line.lhs) || line.lhs.contains(['(', '[', '.', '>', '*']) => current.push(line),
            _ => flush(&mut current, &mut found),
        }
        k = end + 1;
    }
    flush(&mut current, &mut found);
    found
}

/// `variants(source, name)`: every projection block rewritten with one dot local, then each block alone.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let body: String = part.body().iter().collect();
    let floats = float_locals(&body);
    if floats.is_empty() {
        return vec![];
    }
    let found = runs(&part.clean, part.opening, part.end.saturating_sub(1), &floats);
    if found.is_empty() {
        return vec![];
    }
    // Every float local a run assigns is mentioned only inside runs, and first by an assignment in each.
    let body_chars: Vec<char> = part.clean[..part.end].to_vec();
    let safe = |r: &Run| -> bool {
        r.assigned.iter().all(|n| {
            mentions(&body_chars[part.opening..], n).iter().all(|&m| {
                let at = part.opening + m;
                let line_start = body_chars[..at].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
                let line: String = body_chars[line_start..at].iter().collect();
                if FLOAT_TYPES.iter().any(|ty| line.trim_start().starts_with(&format!("{ty} "))) {
                    return true; // its declaration
                }
                found.iter().any(|q| q.lines.first().map(|l| l.start).unwrap_or(0) <= at && at < q.lines.last().map(|l| l.end).unwrap_or(0))
            }) && r.lines.iter().find(|l| mentions(&l.rhs, n).len() + usize::from(l.lhs == *n) > 0).is_some_and(|l| l.lhs == *n && mentions(&l.rhs, n).is_empty())
        })
    };
    let good: Vec<&Run> = found.iter().filter(|r| safe(r)).collect();
    if good.is_empty() {
        return vec![];
    }
    let rewrite = |r: &Run, dot_name: &str| -> (usize, usize, Text) {
        let first = r.lines.first().unwrap();
        let last = r.lines.last().unwrap();
        let ind = &first.indent;
        let mut text = format!("{}{dot_name} = {};\n", ind.trim_start_matches('\n'), render(&r.dot));
        for (b, a) in &r.stores {
            text.push_str(&format!("{ind}{b} = {b} - {dot_name} * {a};\n"));
        }
        text.pop();
        (first.start, last.end, cs(&text))
    };
    let mut out: Vec<(Text, Text)> = vec![];
    let mut seen: HashSet<Text> = HashSet::new();
    let mut push = |t: Text, out: &mut Vec<(Text, Text)>| {
        if t != source && seen.insert(t.clone()) {
            out.push((cs(FAMILY), t));
        }
    };
    // The combined child: one dot local (the first block's) for every block.
    let shared = good[0].dot_name.clone();
    push(edit(source, &good.iter().map(|r| rewrite(r, &shared)).collect::<Vec<_>>()), &mut out);
    // Every block with its own dot local.
    push(edit(source, &good.iter().map(|r| rewrite(r, &r.dot_name)).collect::<Vec<_>>()), &mut out);
    if good.len() > 1 {
        for r in &good {
            push(edit(source, &[rewrite(r, &r.dot_name)]), &mut out);
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "dot_projection_fold.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        n if n.starts_with("dot_projection_fold.") => Some("ni".into()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "void f(u8 *p, u8 *q) {
    f64 a0;
    f64 b0;
    f64 a1;
    f64 b1;
    f64 t1;
    f64 t2;
    f64 d;
    f64 d_2;
    f64 nb0;
    f64 u;

    g(p);
    a0 = M2C_FIELD(p, f64 *, 0x0);
    b0 = M2C_FIELD(p, f64 *, 0x18);
    t1 = a0 * b0;
    a1 = M2C_FIELD(p, f64 *, 0x8);
    b1 = M2C_FIELD(p, f64 *, 0x20);
    d = t1 + (a1 * b1);
    nb0 = b0 - (d * a0);
    M2C_FIELD(p, f64 *, 0x18) = nb0;
    M2C_FIELD(p, f64 *, 0x20) = (f64) (b1 - (d * a1));
    g(q);
    t2 = M2C_FIELD(q, f64 *, 0x0) * M2C_FIELD(q, f64 *, 0x18);
    d_2 = t2 + M2C_FIELD(q, f64 *, 0x8) * M2C_FIELD(q, f64 *, 0x20);
    u = d_2 * M2C_FIELD(q, f64 *, 0x8);
    M2C_FIELD(q, f64 *, 0x20) = (f64) (M2C_FIELD(q, f64 *, 0x20) - u);
    M2C_FIELD(q, f64 *, 0x18) = M2C_FIELD(q, f64 *, 0x18) - (d_2 * M2C_FIELD(q, f64 *, 0x0));
}
";

    #[test]
    fn folds_both_blocks_with_one_dot_local() {
        let res = variants(&cs(SRC), &cs("f"));
        assert!(!res.is_empty());
        let t: String = res[0].1.iter().collect();
        let p = "M2C_FIELD(p, f64 *, 0x";
        assert!(t.contains(&format!("    d = {p}0) * {p}18) + {p}8) * {p}20);\n    {p}18) = {p}18) - d * {p}0);\n    {p}20) = {p}20) - d * {p}8);\n    g(q);")), "{t}");
        let q = "M2C_FIELD(q, f64 *, 0x";
        // The second block reuses `d`, and its stores follow the dot product's component order.
        assert!(t.contains(&format!("    d = {q}0) * {q}18) + {q}8) * {q}20);\n    {q}18) = {q}18) - d * {q}0);\n    {q}20) = {q}20) - d * {q}8);\n}}")), "{t}");
        // The second child keeps each block's own dot local; then each block alone.
        assert_eq!(res.len(), 4);
        assert!(res[1].1.iter().collect::<String>().contains("d_2 = M2C"));
    }

    #[test]
    fn nothing_when_a_temporary_lives_on_or_a_store_is_not_a_projection() {
        let live = SRC.replace("    g(q);\n", "    g(q);\n    h(nb0);\n");
        let res = variants(&cs(&live), &cs("f"));
        assert!(res.iter().all(|(_, t)| t.iter().collect::<String>().contains("nb0 = b0")), "the first block must stay");
        let other = SRC.replace("(f64) (b1 - (d * a1))", "(f64) (b1 + (d * a1))");
        let res = variants(&cs(&other), &cs("f"));
        assert!(res.iter().all(|(_, t)| t.iter().collect::<String>().contains("nb0 = b0")));
        assert!(variants(&cs("void f(void) {\n    s32 x;\n    x = 1;\n}\n"), &cs("f")).is_empty());
    }

    #[test]
    fn dispatch_answers() {
        assert!(dispatch("dot_projection_fold.variants", &["\"x\"", "\"f\""]).is_some());
        assert_eq!(dispatch("other.variants", &[]), None);
    }
}
