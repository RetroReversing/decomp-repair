//! loop_argument_inline.py: a call argument m2c computed one iteration ahead, written as the counter expression at the call.
//! `_value` evaluates plain integer arithmetic as Python's `eval` does (an i128 evaluator with the same grammar and
//! precedence); anything that overflows an `i128`, a negative `**` exponent (a float in Python), a literal `int(text, 0)`
//! rejects (`010`) or a text with newline-like whitespace makes `variants` answer `None` ("keep the Python").
use super::csource::{blank, find, rfind_char, sub};
use super::integer_repair_support::{edit, IDENT};
use super::loop_address_hoist_repairs::loops_of;
use super::pattern_repairs::{close, finditer, py_int, re, slice, span, Edit};
use super::{cs, escape};

const FAMILY: &str = "loop_argument_inline";
const NUMBER: &str = r"(?:0[xX][0-9a-fA-F]+|\d+)[uUlL]*";

type Text = Vec<char>;
struct Ni;

#[derive(Debug)]
enum Ex {
    Num(i128),
    Un(char, Box<Ex>),
    Bin(&'static str, Box<Ex>, Box<Ex>),
    Cmp(Box<Ex>, Vec<(char, Ex)>),
}

struct Parser {
    toks: Vec<String>,
    at: usize,
    depth: usize,
}

impl Parser {
    fn peek(&self) -> Option<&str> {
        self.toks.get(self.at).map(|s| s.as_str())
    }
    fn eat(&mut self, ops: &[&'static str]) -> Option<&'static str> {
        let p = self.peek()?;
        let o = ops.iter().find(|o| **o == p)?;
        self.at += 1;
        Some(o)
    }
    fn compare(&mut self) -> Result<Option<Ex>, Ni> {
        let Some(first) = self.level(0)? else { return Ok(None) };
        let mut rest = vec![];
        while let Some(op) = self.eat(&["<", ">"]) {
            let Some(r) = self.level(0)? else { return Ok(None) };
            rest.push((op.chars().next().unwrap(), r));
        }
        Ok(Some(if rest.is_empty() { first } else { Ex::Cmp(Box::new(first), rest) }))
    }
    /// Binary levels: 0 `|`, 1 `^`, 2 `&`, 3 shifts, 4 `+ -`, 5 `*`.
    fn level(&mut self, k: usize) -> Result<Option<Ex>, Ni> {
        const OPS: [&[&str]; 6] = [&["|"], &["^"], &["&"], &["<<", ">>"], &["+", "-"], &["*"]];
        if k == 6 {
            return self.factor();
        }
        let Some(mut left) = self.level(k + 1)? else { return Ok(None) };
        while let Some(op) = self.eat(OPS[k]) {
            let Some(right) = self.level(k + 1)? else { return Ok(None) };
            left = Ex::Bin(op, Box::new(left), Box::new(right));
        }
        Ok(Some(left))
    }
    fn factor(&mut self) -> Result<Option<Ex>, Ni> {
        self.depth += 1;
        if self.depth > 90 {
            return Err(Ni);
        }
        let r = self.factor_inner();
        self.depth -= 1;
        r
    }
    fn factor_inner(&mut self) -> Result<Option<Ex>, Ni> {
        if let Some(op) = self.eat(&["+", "-", "~"]) {
            let Some(inner) = self.factor()? else { return Ok(None) };
            return Ok(Some(Ex::Un(op.chars().next().unwrap(), Box::new(inner))));
        }
        let Some(base) = self.atom()? else { return Ok(None) };
        if self.eat(&["**"]).is_some() {
            let Some(exp) = self.factor()? else { return Ok(None) };
            return Ok(Some(Ex::Bin("**", Box::new(base), Box::new(exp))));
        }
        Ok(Some(base))
    }
    fn atom(&mut self) -> Result<Option<Ex>, Ni> {
        let Some(t) = self.peek() else { return Ok(None) };
        if t == "(" {
            self.at += 1;
            let Some(inner) = self.compare()? else { return Ok(None) };
            if self.eat(&[")"]).is_none() {
                return Ok(None);
            }
            return Ok(Some(inner));
        }
        if t.chars().all(|c| c.is_ascii_digit()) {
            let v: i128 = t.parse().map_err(|_| Ni)?;
            self.at += 1;
            return Ok(Some(Ex::Num(v)));
        }
        Ok(None)
    }
}

fn tokens(text: &[char]) -> Option<Vec<String>> {
    let mut out = vec![];
    let mut i = 0;
    while i < text.len() {
        let c = text[i];
        if c == ' ' || c == '\t' {
            i += 1;
        } else if c.is_ascii_digit() {
            let s = i;
            while i < text.len() && text[i].is_ascii_digit() {
                i += 1;
            }
            out.push(text[s..i].iter().collect());
        } else {
            let two: String = text[i..(i + 2).min(text.len())].iter().collect();
            if two == "<<" || two == ">>" || two == "**" {
                out.push(two);
                i += 2;
            } else if two == "<>" || two == "->" {
                return None; // Python's tokenizer reads these as one token: a syntax error
            } else {
                out.push(c.to_string());
                i += 1;
            }
        }
    }
    Some(out)
}

fn run(e: &Ex) -> Result<Option<i128>, Ni> {
    Ok(match e {
        Ex::Num(v) => Some(*v),
        Ex::Un(op, x) => {
            let Some(v) = run(x)? else { return Ok(None) };
            Some(match op {
                '-' => v.checked_neg().ok_or(Ni)?,
                '+' => v,
                _ => !v,
            })
        }
        Ex::Cmp(first, rest) => {
            let Some(mut left) = run(first)? else { return Ok(None) };
            let mut ok = true;
            for (op, r) in rest {
                let Some(right) = run(r)? else { return Ok(None) };
                ok = if *op == '<' { left < right } else { left > right };
                if !ok {
                    break;
                }
                left = right;
            }
            Some(ok as i128)
        }
        Ex::Bin(op, a, b) => {
            let Some(x) = run(a)? else { return Ok(None) };
            let Some(y) = run(b)? else { return Ok(None) };
            Some(match *op {
                "|" => x | y,
                "^" => x ^ y,
                "&" => x & y,
                "+" => x.checked_add(y).ok_or(Ni)?,
                "-" => x.checked_sub(y).ok_or(Ni)?,
                "*" => x.checked_mul(y).ok_or(Ni)?,
                "<<" => {
                    if y < 0 {
                        return Ok(None);
                    }
                    if x == 0 {
                        0
                    } else if y >= 127 {
                        return Err(Ni);
                    } else {
                        x.checked_mul(1i128 << y).ok_or(Ni)?
                    }
                }
                ">>" => {
                    if y < 0 {
                        return Ok(None);
                    }
                    if y >= 127 { if x < 0 { -1 } else { 0 } } else { x >> y }
                }
                _ => {
                    if y < 0 || y > u32::MAX as i128 {
                        return Err(Ni);
                    }
                    match x {
                        0 | 1 => if y == 0 { 1 } else { x },
                        -1 => if y % 2 == 0 { 1 } else { -1 },
                        _ => x.checked_pow(y as u32).ok_or(Ni)?,
                    }
                }
            })
        }
    })
}

/// `_value(text, counter=None, number=None)`: `Ok(None)` is the Python's `None`, `Err` hands back to the Python.
fn value(text: &[char], counter: Option<&[char]>, number: Option<i128>) -> Result<Option<i128>, Ni> {
    let mut text = sub(&re(r"\(\s*(?:s8|u8|s16|u16|s32|u32|int|long|unsigned|char|short)\s*\)"), text, &[]);
    if let Some(counter) = counter {
        let rx = re(&format!(r"(?<![\w.>]){}\b", escape(counter).iter().collect::<String>()));
        text = sub(&rx, &text, &cs(&number.unwrap().to_string()));
    }
    let num = re(r"\b(0[xX][0-9a-fA-F]+|\d+)[uUlL]*\b");
    let mut out: Text = vec![];
    let mut last = 0;
    for m in num.find_all(&text) {
        let (a, b) = span(&m, 0);
        let (ga, gb) = span(&m, 1);
        let g = &text[ga..gb];
        let v = if g.len() > 1 && (g[1] == 'x' || g[1] == 'X') {
            py_int(g, 16)
        } else {
            let v = py_int(g, 10);
            if g.len() > 1 && g[0] == '0' && v != Some(0) { None } else { v }
        };
        let v = v.ok_or(Ni)?; // int('010', 0) raises ValueError outside the try: the Python raises
        out.extend_from_slice(&text[last..a]);
        out.extend(cs(&v.to_string()));
        last = b;
    }
    out.extend_from_slice(&text[last..]);
    let text = out;
    if text.is_empty() {
        return Ok(None);
    }
    for &c in &text {
        if matches!(c, '\n' | '\r' | '\x0b' | '\x0c') || (c as u32 > 127 && c.is_whitespace()) {
            return Err(Ni);
        }
        if !(c == ' ' || c == '\t' || c.is_ascii_digit() || "()&|^~+-*<>".contains(c)) {
            return Ok(None);
        }
    }
    let Some(toks) = tokens(&text) else { return Ok(None) };
    let mut p = Parser { toks, at: 0, depth: 0 };
    let Some(ex) = p.compare()? else { return Ok(None) };
    if p.at != p.toks.len() {
        return Ok(None);
    }
    run(&ex)
}

/// `variants(source, name)`. `None`: see the module note.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some(sp) = find(source, name) else { return Some(vec![]) };
    let clean = blank(source);
    let Some(opening) = clean[sp.0..sp.1.min(clean.len())].iter().position(|&c| c == '{').map(|p| p + sp.0) else {
        return Some(vec![]);
    };
    let end = close(&clean, opening, '{', '}').unwrap_or(sp.1);
    let mut result: Vec<(Text, Text)> = vec![];
    let id = IDENT;
    let head = re(r"do\s*\{");
    let last_rx = re(&format!(r"(?:^|[;{{}}])\s*(?P<stmt>(?P<arg>{id})\s*=(?!=)\s*(?P<expr>[^;{{}}]+?)\s*;)\s*$"));
    let (g_stmt, g_arg, g_expr) = (last_rx.names["stmt"], last_rx.names["arg"], last_rx.names["expr"]);
    for lp in loops_of(&clean, opening, end) {
        let text = slice(&clean, lp.0, lp.1);
        let Some(b) = head.match_at(text, 0) else { continue };
        let body_open = lp.0 + b[1].unwrap() - 1;
        let Some(body_end) = close(&clean, body_open, '{', '}') else { continue };
        let inner = slice(&clean, body_open + 1, body_end - 1);
        let lasts = finditer(&last_rx, inner, 0, inner.len());
        let Some(tail) = lasts.last() else { continue };
        let arg: Text = inner[span(tail, g_arg).0..span(tail, g_arg).1].to_vec();
        let expr: Text = inner[span(tail, g_expr).0..span(tail, g_expr).1].to_vec();
        let tail_stmt = span(tail, g_stmt);
        let step_rx = re(&format!(r"(?P<c>{id})\s*(?:\+=\s*(?P<k>{NUMBER})|\+\+)\s*;"));
        let Some(step) = step_rx.search(&inner[..tail_stmt.0], 0) else { continue };
        let counter: Text = inner[span(&step, step_rx.names["c"]).0..span(&step, step_rx.names["c"]).1].to_vec();
        let esc_counter: String = escape(&counter).iter().collect();
        if counter == arg || re(&format!(r"(?<![\w.>]){esc_counter}\b")).search(&expr, 0).is_none() {
            continue;
        }
        let before = slice(&clean, opening, lp.0);
        let esc_arg: String = escape(&arg).iter().collect();
        let preset_rx = re(&format!(
            r"(?:do\s*\{{\s*)?(?<![\w.>]){esc_arg}\s*=(?!=)\s*(?P<v>[^;{{}}]+?)\s*;(?:\s*\}}\s*while\s*\(\s*0\s*\)\s*;)?\s*$"
        ));
        let start_rx = re(&format!(r"(?<![\w.>]){esc_counter}\s*=(?!=)\s*(?P<v>{NUMBER})\s*;"));
        let presets = finditer(&preset_rx, before, 0, before.len());
        let starts = finditer(&start_rx, before, 0, before.len());
        let (Some(preset), Some(start)) = (presets.last(), starts.last()) else { continue };
        let sv = span(start, start_rx.names["v"]);
        let pv = span(preset, preset_rx.names["v"]);
        let first = match value(&before[sv.0..sv.1], None, None) {
            Ok(v) => v,
            Err(Ni) => return None,
        };
        let entry = match value(&before[pv.0..pv.1], None, None) {
            Ok(v) => v,
            Err(Ni) => return None,
        };
        let (Some(first), Some(entry)) = (first, entry) else { continue };
        match value(&expr, Some(&counter), Some(first)) {
            Ok(Some(v)) if v == entry => {}
            Ok(_) => continue,
            Err(Ni) => return None,
        }
        // the argument is read only in the body, before the counter's step, and nowhere else in the function
        let reg = re(&format!(r"(?<![\w.>]){esc_arg}\b"));
        let decl = re(&format!(r"[ \t]*[A-Za-z_][\w ]*[ \t]+{esc_arg}[ \t]*;[ \t]*$"));
        let region = slice(&clean, opening, end);
        let mut reads = vec![];
        for m in finditer(&reg, region, 0, region.len()) {
            let at = opening + m[0].unwrap();
            let line_start = (rfind_char(&clean, '\n', at) + 1) as usize;
            let line_end = match clean[at..].iter().position(|&c| c == '\n') {
                Some(p) => at + p,
                None => clean.len() - 1, // Python's `find` answers -1: the slice stops before the last character
            };
            let line = if line_end >= line_start { &clean[line_start..line_end] } else { &clean[0..0] };
            if decl.match_at(line, 0).is_none() {
                reads.push((m[0].unwrap(), m[1].unwrap()));
            }
        }
        let step_at = span(&step, 0).0;
        let inside: Vec<&(usize, usize)> =
            reads.iter().filter(|m| body_open < opening + m.0 && opening + m.0 < body_open + 1 + step_at).collect();
        if reads.len() != inside.len() + 2 || inside.is_empty() {
            continue;
        }
        let mut edits: Vec<Edit> = vec![(body_open + 1 + tail_stmt.0, body_open + 1 + tail_stmt.1, vec![])];
        let mut wrapped = vec!['('];
        wrapped.extend_from_slice(&expr);
        wrapped.push(')');
        for m in &inside {
            edits.push((opening + m.0, opening + m.1, wrapped.clone()));
        }
        let whole = span(preset, 0);
        let wrapper = re(r"do\s*\{\s*$").search(&before[..whole.0], 0);
        let tail_wrap = re(r"\}\s*while\s*\(\s*0\s*\)\s*;\s*$").search(&before[whole.0..whole.1], 0).is_some();
        let first_char = match wrapper {
            Some(w) if tail_wrap => w[0].unwrap(),
            _ => whole.0,
        };
        edits.push((opening + first_char, opening + whole.1, vec![]));
        let child = edit(source, &edits);
        let item = (cs(FAMILY), child.clone());
        if child != source && !result.contains(&item) {
            result.push(item);
        }
    }
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "loop_argument_inline.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            None => "ni".to_string(),
            Some(v) => list(&v, |(f, t)| tuple(&[s(f), s(t)])),
        }),
        _ => None,
    }
}
