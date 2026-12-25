//! Rust-only repair: an if ladder that picks a value into a local, stored once after it (`G = v;`), written with the
//! store in every arm, the nested default-then-override tests flattened into one `else if` chain.
//!
//! m2c writes a ladder of range tests as `else { v = A; if (x >= N) { v = B; ... } } G = v;`. Stored in each arm
//! (`else if (x < N) { G = A; } else ...`), the arm's constant is the operand of its own store, so it is not the same
//! value as the next test's compare constant and the compiler keeps both loads of it; the stores are cross-jumped back
//! into one. A 300-instruction N64 keyboard handler with four such ladders (KMC gcc 2.7.2 -O2), 2215 -> 55.
//!
//! Every path of a ladder must assign the local, and the local must be mentioned nowhere else.
use super::csource::blank;
use super::integer_repair_support::view;
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "join_ladder_stores_in_arms",
    families: &["join_ladder_stores_in_arms"],
    needs: &["source", "name"],
    order: 181,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "join_ladder_stores_in_arms";
const DEPTH: usize = 24;

enum Node {
    Leaf(String),
    If(String, Box<Node>, Box<Node>),
}

fn is_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn mentions(t: &[char], word: &[char]) -> Vec<usize> {
    let n = word.len();
    (0..t.len().saturating_sub(n - 1))
        .filter(|&i| {
            t[i..i + n] == *word
                && (i == 0 || (!is_word(t[i - 1]) && t[i - 1] != '.' && !(t[i - 1] == '>' && i > 1 && t[i - 2] == '-')))
                && (i + n == t.len() || !is_word(t[i + n]))
        })
        .collect()
}

struct Parser<'a> {
    source: &'a [char],
    clean: &'a [char],
    at: usize,
    var: &'a [char],
}

impl Parser<'_> {
    fn space(&mut self) {
        while self.at < self.clean.len() && self.clean[self.at].is_whitespace() {
            self.at += 1;
        }
    }

    fn eat(&mut self, word: &str) -> bool {
        self.space();
        let n = word.len();
        let end = self.at + n;
        let found = end <= self.clean.len()
            && self.clean[self.at..end].iter().copied().eq(word.chars())
            && !(word.ends_with(is_word) && self.clean.get(end).is_some_and(|&c| is_word(c)));
        if found {
            self.at = end;
        }
        found
    }

    fn text(&self, from: usize, to: usize) -> Option<String> {
        let t: String = self.source[from..to].iter().collect();
        let t = t.trim();
        (!t.is_empty() && mentions(&self.clean[from..to], self.var).is_empty()).then(|| t.to_string())
    }

    fn condition(&mut self) -> Option<String> {
        if !self.eat("(") {
            return None;
        }
        let from = self.at;
        let mut depth = 1;
        while self.at < self.clean.len() {
            match self.clean[self.at] {
                '(' => depth += 1,
                ')' => depth -= 1,
                _ => {}
            }
            self.at += 1;
            if depth == 0 {
                return self.text(from, self.at - 1);
            }
        }
        None
    }

    /// `v = E;`, giving `E`.
    fn assign(&mut self) -> Option<String> {
        let start = self.at;
        let var: String = self.var.iter().collect();
        if !self.eat(&var) || !self.eat("=") || self.clean.get(self.at) == Some(&'=') {
            self.at = start;
            return None;
        }
        let from = self.at;
        while self.at < self.clean.len() && !matches!(self.clean[self.at], ';' | '{' | '}') {
            self.at += 1;
        }
        if self.clean.get(self.at) != Some(&';') {
            return None;
        }
        self.at += 1;
        self.text(from, self.at - 1)
    }

    /// The statement or block after an `if` or `else`, every path of which assigns the local.
    fn block(&mut self, depth: usize) -> Option<Node> {
        if depth > DEPTH {
            return None;
        }
        if !self.eat("{") {
            return if self.eat("if") { self.branch(depth + 1) } else { self.assign().map(Node::Leaf) };
        }
        let node = if self.eat("if") {
            self.branch(depth + 1)?
        } else {
            let value = self.assign()?;
            if self.eat("if") {
                // `v = D; if (c) { ... }`: the default, then what overrides it.
                let cond = self.condition()?;
                let over = self.block(depth + 1)?;
                Node::If(cond, Box::new(over), Box::new(Node::Leaf(value)))
            } else {
                Node::Leaf(value)
            }
        };
        self.eat("}").then_some(node)
    }

    /// An `if` with its `else`, the word `if` already read.
    fn branch(&mut self, depth: usize) -> Option<Node> {
        let cond = self.condition()?;
        let then = self.block(depth)?;
        if !self.eat("else") {
            return None;
        }
        let other = self.block(depth)?;
        Some(Node::If(cond, Box::new(then), Box::new(other)))
    }
}

/// `!cond`, with a single comparison turned round.
fn negate(cond: &str) -> String {
    let chars: Vec<char> = cond.chars().collect();
    let mut depth = 0;
    let mut found: Vec<(usize, usize)> = vec![];
    let mut plain = true;
    let mut i = 0;
    while i < chars.len() {
        let next = chars.get(i + 1).copied().unwrap_or(' ');
        match chars[i] {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            '-' if next == '>' => i += 1,
            '<' | '>' if next == chars[i] => i += 1,
            '&' | '|' if depth == 0 && next == chars[i] => plain = false,
            '?' if depth == 0 => plain = false,
            '<' | '>' | '=' | '!' if depth == 0 && next == '=' => {
                found.push((i, 2));
                i += 1;
            }
            '<' | '>' if depth == 0 => found.push((i, 1)),
            _ => {}
        }
        i += 1;
    }
    if plain && found.len() == 1 {
        let (at, n) = found[0];
        let op: String = chars[at..at + n].iter().collect();
        let turned = match op.as_str() {
            "<" => ">=",
            ">" => "<=",
            "<=" => ">",
            ">=" => "<",
            "==" => "!=",
            _ => "==",
        };
        let left: String = chars[..at].iter().collect();
        let right: String = chars[at + n..].iter().collect();
        return format!("{left}{turned}{right}");
    }
    format!("!({cond})")
}

fn emit(node: Node, store: &str, indent: &str) -> String {
    let Node::If(mut cond, mut then, mut other) = node else {
        let Node::Leaf(value) = node else { unreachable!() };
        return format!("{{\n{indent}    {store} = {value};\n{indent}}}");
    };
    // The override goes last, so that the chain carries on after its own default.
    if matches!(*then, Node::If(..)) && matches!(*other, Node::Leaf(_)) {
        cond = negate(&cond);
        std::mem::swap(&mut then, &mut other);
    }
    let first = emit(*then, store, indent);
    let rest = match *other {
        Node::If(..) => emit(*other, store, indent),
        Node::Leaf(value) => format!("{{\n{indent}    {store} = {value};\n{indent}}}"),
    };
    let first = if first.starts_with('{') {
        first
    } else {
        let inner = first.replace('\n', "\n    ");
        format!("{{\n{indent}    {inner}\n{indent}}}")
    };
    format!("if ({cond}) {first} else {rest}")
}

/// One ladder with its store: the span it replaces, its local and its new text.
struct Ladder {
    from: usize,
    to: usize,
    var: Text,
    text: String,
}

/// `G = v;` at `at`: the stored-to name, the local and the end of the statement.
fn store_at(clean: &[char], at: usize) -> Option<(Text, Text, usize)> {
    let word = |mut i: usize| {
        let from = i;
        while clean.get(i).is_some_and(|&c| is_word(c)) {
            i += 1;
        }
        (from < i && !clean[from].is_ascii_digit()).then(|| (clean[from..i].to_vec(), i))
    };
    let space = |mut i: usize| {
        while clean.get(i).is_some_and(|c| c.is_whitespace()) {
            i += 1;
        }
        i
    };
    let (global, i) = word(at)?;
    let i = space(i);
    if clean.get(i) != Some(&'=') {
        return None;
    }
    let (var, i) = word(space(i + 1))?;
    let i = space(i);
    (clean.get(i) == Some(&';')).then_some((global, var, i + 1))
}

fn ladders(source: &[char], clean: &[char], from: usize) -> Vec<Ladder> {
    let mut out: Vec<Ladder> = vec![];
    let ifs: Vec<usize> = mentions(&clean[from..], &cs("if")).into_iter().map(|i| i + from).collect();
    for at in from..clean.len() {
        // A store right after a closing brace.
        if clean[at] != '}' {
            continue;
        }
        let Some(start) = (at + 1..clean.len()).find(|&i| !clean[i].is_whitespace()) else { continue };
        let Some((global, var, end)) = store_at(clean, start) else { continue };
        if global == var {
            continue;
        }
        // The outermost `if` whose ladder ends exactly at that brace.
        for &open in ifs.iter().filter(|&&i| i < at && out.last().is_none_or(|l| i >= l.to)) {
            let mut parser = Parser { source, clean, at: open + 2, var: &var };
            let Some(node) = parser.branch(0) else { continue };
            if parser.at != at + 1 {
                continue;
            }
            let line = source[..open].iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1);
            let indent: String = source[line..open].iter().take_while(|&&c| c == ' ' || c == '\t').collect();
            let store: String = global.iter().collect();
            out.push(Ladder { from: open, to: end, var: var.clone(), text: emit(node, &store, &indent) });
            break;
        }
    }
    out
}

fn applied(source: &[char], chosen: &[&Ladder], gone: &[(usize, usize)]) -> Text {
    let mut edits: Vec<(usize, usize, &str)> = chosen.iter().map(|l| (l.from, l.to, l.text.as_str())).collect();
    edits.extend(gone.iter().map(|&(a, b)| (a, b, "")));
    edits.sort_by_key(|e| e.0);
    let mut text: Text = vec![];
    let mut done = 0;
    for (a, b, piece) in edits {
        text.extend_from_slice(&source[done..a]);
        text.extend(piece.chars());
        done = b;
    }
    text.extend_from_slice(&source[done..]);
    text
}

/// The line declaring `var` alone, when it sits at `at`.
fn declaration(clean: &[char], at: usize) -> Option<(usize, usize)> {
    let start = clean[..at].iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1);
    let end = at + clean[at..].iter().position(|&c| c == '\n')?;
    let line: String = clean[start..end].iter().collect();
    let line = line.trim();
    let words: Vec<&str> = line.strip_suffix(';')?.split_whitespace().collect();
    let plain = words.len() >= 2 && words.iter().all(|w| w.chars().all(is_word)) && words[0] != "return";
    plain.then_some((start, end + 1))
}

/// `variants(source, name)`: every ladder at once, then each alone.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(function) = mentions(&clean, name).into_iter().next() else { return vec![] };
    let Some(open) = (function..clean.len()).find(|&i| clean[i] == '{') else { return vec![] };
    let close = (open + part.body().len() + 1).min(clean.len());
    let mut found = ladders(source, &clean[..close], open);

    // A local used anywhere but its declaration and these ladders keeps its value for someone else.
    let mut declarations: Vec<(Text, (usize, usize))> = vec![];
    let mut vars: Vec<Text> = found.iter().map(|l| l.var.clone()).collect();
    vars.sort();
    vars.dedup();
    for var in vars {
        let outside: Vec<usize> = mentions(&clean[open..close], &var)
            .into_iter()
            .map(|i| i + open)
            .filter(|&i| !found.iter().any(|l| l.var == var && l.from <= i && i < l.to))
            .collect();
        match outside.as_slice() {
            [one] if declaration(&clean, *one).is_some() => declarations.push((var, declaration(&clean, *one).unwrap())),
            _ => found.retain(|l| l.var != var),
        }
    }
    if found.is_empty() {
        return vec![];
    }
    let child = |chosen: Vec<&Ladder>| {
        let gone: Vec<(usize, usize)> = declarations
            .iter()
            .filter(|(var, _)| {
                let all = found.iter().filter(|l| &l.var == var).count();
                all > 0 && chosen.iter().filter(|l| &l.var == var).count() == all
            })
            .map(|d| d.1)
            .collect();
        (FAMILY.to_string(), applied(source, &chosen, &gone))
    };
    let mut out = vec![child(found.iter().collect())];
    if found.len() > 1 {
        out.extend(found.iter().take(8).map(|l| child(vec![l])));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "join_ladder_stores_in_arms.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| {
            tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])
        })),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn nested_overrides_become_a_chain_of_stores() {
        let out = run("void f(void) {\n    s16 v;\n    if (G == -1) {\n        v = 2;\n    } else {\n        v = -3;\n        if (G >= 3) {\n            v = -2;\n            if (G >= 6) {\n                v = G - 9;\n            }\n        }\n    }\n    G = v;\n}\n");
        assert_eq!(out.len(), 1);
        let got: String = out[0].split_whitespace().collect::<Vec<_>>().join(" ");
        assert_eq!(got, "void f(void) { if (G == -1) { G = 2; } else if (G < 3) { G = -3; } else if (G >= 6) { G = G - 9; } else { G = -2; } }");
    }

    #[test]
    fn a_local_read_later_is_kept() {
        assert!(run("void f(void) { s16 v; if (a) { v = 1; } else { v = 2; } G = v; h(v); }").is_empty());
        assert!(run("void f(void) { s16 v; if (a) { v = 1; } G = v; }").is_empty());
    }
}
