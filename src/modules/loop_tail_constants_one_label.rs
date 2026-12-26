//! Rust-only repair: a loop's tail where every path sets the counter to one of two constants, its `continue` guards, as
//! an else-if chain whose paths to one constant meet at a label in the last arm.
//!
//! ```text
//! if (r < 0 && r != -4) {                       if (r < 0 && r != -4) {
//!     x = f(-r);                                    x = f(-r);
//!     if (x == 0) { i = 2; } else { i = -1; }       i = 2;
//!     continue;                                     if (x != 0) {
//! }                                                     goto again;
//! if (r != -4) {                                    }
//!     i = 2;                                    } else if (r == -4) {
//!     continue;                                     r = g(i);
//! }                                         ->      if (r != -2) {
//! r = g(i);                                             i = 2;
//! if (r == -2) {                                    } else {
//!     i = -1;                                       again:
//! } else {                                              i = -1;
//!     i = 2;                                        }
//! }                                             } else {
//!                                                   i = 2;
//!                                               }
//! ```
//!
//! Where the target reaches one `li` of the second constant by branches from several tests (`bnel v0, zero, L; li s1, -1`),
//! the source had one assignment: reorg steals it into each branch's delay slot. The first constant follows each call,
//! which lets it fill the call's slot in place of the last argument. Neither step pays alone on an N64 card check (SN GCC
//! 2.7.2 -O2; the constants alone 1700, from 1190), both together with the chain are exact.
//!
//! Why no rule: the arms are found by walking the guards to the loop's end, and the label goes to whichever arm sets the
//! constant without a call before it.
use super::goto_structure_repairs::{indent_of, Arena};
use super::integer_repair_support::{address_taken, edit, view, IDENT, NUMBER};
use super::pattern_repairs::{close, re, slice, Edit};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "loop_tail_constants_one_label",
    families: &["loop_tail_constants_one_label"],
    needs: &["source", "name"],
    order: 97,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;
type Stack = Vec<(usize, usize)>;

const FAMILY: &str = "loop_tail_constants_one_label";

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn mentions(t: &[char], name: &str) -> bool {
    re(&format!(r"(?<![\w.>]){name}\b")).search(t, 0).is_some()
}

fn calls(t: &str) -> bool {
    re(r"\b(?!if\b|while\b|for\b|switch\b|return\b|sizeof\b|M2C_FIELD\b)[A-Za-z_]\w*\s*\(").search(&cs(t), 0).is_some()
}

enum Node {
    Leaf(String),
    Do(usize, Box<Node>),
    If((usize, usize), Box<Node>, Box<Node>),
}

struct Tail<'a> {
    source: &'a [char],
    clean: &'a [char],
    arena: &'a Arena,
    /// the loop's body
    body: usize,
    counter: &'a str,
    nodes: usize,
}

impl Tail<'_> {
    fn text(&self, s: usize) -> &[char] {
        &self.clean[self.arena.sts[s].start..self.arena.sts[s].end]
    }

    fn constant(&self, s: usize) -> Option<String> {
        let t = self.text(s);
        let m = re(&format!(r"{}\s*=(?!=)\s*(-?\s*{NUMBER})\s*;\Z", self.counter)).match_at(t, 0)?;
        Some(st(&t[m[2]?..m[3]?]).replace(' ', ""))
    }

    /// Nothing in it sets the counter or leaves.
    fn plain(&self, s: usize) -> bool {
        let t = self.text(s);
        let sets = re(&format!(r"(?<![\w.>]){}\s*(?:=(?!=)|\+\+|--|[-+*/|&^]=)", self.counter));
        re(r"\b(?:goto|continue|break|return)\b").search(t, 0).is_none() && sets.search(t, 0).is_none()
    }

    fn walk(&mut self, mut at: Stack, mut held: Option<String>) -> Option<Node> {
        self.nodes += 1;
        if self.nodes > 60 {
            return None;
        }
        loop {
            let &(list, k) = at.last()?;
            let Some(&s) = self.arena.lists[list].get(k) else {
                if list == self.body {
                    return held.map(Node::Leaf);
                }
                at.pop();
                at.last_mut()?.1 += 1;
                continue;
            };
            if let Some(k) = self.constant(s) {
                held = Some(k);
                at.last_mut()?.1 += 1;
                continue;
            }
            let x = &self.arena.sts[s];
            if x.kind == "jump" && re(r"continue\b").match_at(self.text(s), 0).is_some() {
                return held.map(Node::Leaf);
            }
            if x.kind == "if" && !self.plain(s) {
                let cond = x.cond?;
                if held.is_some() && mentions(&self.clean[cond.0..cond.1], self.counter) {
                    return None;
                }
                let (mut yes, mut no) = (at.clone(), at);
                yes.push((x.then.as_ref()?.list, 0));
                match &x.other {
                    Some(o) => no.push((o.list, 0)),
                    None => no.last_mut()?.1 += 1,
                }
                let (a, b) = (self.walk(yes, held.clone())?, self.walk(no, held)?);
                return Some(Node::If(cond, Box::new(a), Box::new(b)));
            }
            if !matches!(x.kind, "simple" | "if") || !self.plain(s) || held.is_some() && mentions(self.text(s), self.counter) {
                return None;
            }
            at.last_mut()?.1 += 1;
            return Some(Node::Do(s, Box::new(self.walk(at, held)?)));
        }
    }

    fn cond(&self, c: (usize, usize)) -> String {
        st(&self.source[c.0..c.1]).split_whitespace().collect::<Vec<_>>().join(" ")
    }
}

fn level(t: &str, ops: &[&str]) -> bool {
    let (mut depth, c) = (0, t.as_bytes());
    for i in 0..c.len() {
        match c[i] {
            b'(' | b'[' => depth += 1,
            b')' | b']' => depth -= 1,
            _ if depth == 0 && ops.iter().any(|o| t[i..].starts_with(o)) => return true,
            _ => {}
        }
    }
    false
}

fn opposite(t: &str) -> String {
    let t = t.trim();
    if !level(t, &["&&", "||", "?"]) {
        for (a, b) in [("!=", "=="), ("==", "!=")] {
            if level(t, &[a]) && t.matches(a).count() == 1 {
                return t.replacen(a, b, 1);
            }
        }
        if re(r"[\w.\->\[\]]+\Z").match_at(&cs(t), 0).is_some() {
            return format!("{t} == 0");
        }
    }
    format!("!({t})")
}

/// The leaves, last written first asked: (constant, reached straight after a call's test).
fn leaves(node: &Node, called: bool, t: &Tail, out: &mut Vec<(String, bool)>) {
    match node {
        Node::Leaf(k) => out.push((k.clone(), called)),
        Node::Do(s, rest) => {
            let called = calls(&st(t.text(*s)));
            leaves(rest, called, t, out);
        }
        Node::If(c, a, b) => {
            let pair = matches!((&**a, &**b), (Node::Leaf(_), Node::Leaf(_)));
            let called = pair && (called || calls(&t.cond(*c)));
            leaves(a, called, t, out);
            leaves(b, called, t, out);
        }
    }
}

struct Writer<'a> {
    t: &'a Tail<'a>,
    first: &'a str,
    second: &'a str,
    /// the local a call's result goes to, and whether one had to be made
    value: &'a str,
    made: bool,
    labelled: bool,
    gotos: usize,
    label: &'a str,
}

impl Writer<'_> {
    /// `node`'s statements at `pad`; `called`: the last one written was a call, whose place takes the first constant.
    fn write(&mut self, node: &Node, pad: &str, last: Option<usize>, out: &mut String) -> Option<()> {
        let t = self.t;
        match node {
            Node::Leaf(k) if k == self.first => out.push_str(&format!("{pad}{} = {k};\n", t.counter)),
            Node::Leaf(k) => {
                if self.labelled {
                    return None;
                }
                self.labelled = true;
                let less = &pad[..pad.len().saturating_sub(4)];
                out.push_str(&format!("{less}{}:\n{pad}{} = {k};\n", self.label, t.counter));
            }
            Node::Do(s, rest) => {
                let next = matches!(&**rest, Node::If(_, a, b) if matches!((&**a, &**b), (Node::Leaf(a), Node::Leaf(b)) if a != b));
                if next && calls(&st(t.text(*s))) {
                    out.push_str(&self.after_call(*s, pad)?);
                    return self.write(rest, pad, Some(*s), out);
                }
                let (a, b) = (t.arena.sts[*s].start, t.arena.sts[*s].end);
                out.push_str(&format!("{pad}{}\n", placed(&st(&t.source[a..b]), indent_of(t.source, a).len(), pad.len())));
                self.write(rest, pad, None, out)?;
            }
            Node::If(c, a, b) => {
                let mut cond = t.cond(*c);
                if let (Node::Leaf(x), Node::Leaf(y)) = (&**a, &**b) {
                    if x == y {
                        return None;
                    }
                    let inside = calls(&cond);
                    if last.is_some() || inside {
                        if inside {
                            // the call out of its test
                            let whole = cs(&cond);
                            let m = re(r"(?P<f>[A-Za-z_]\w*\s*\(.*\))\s*(?P<rest>(?:[<>]=?|[=!]=)\s*-?\w+)?\Z").match_at(&whole, 0)?;
                            let f = st(&whole[m[2]?..m[3]?]);
                            let rest = m[4].map_or("!= 0".to_string(), |p| st(&whole[p..m[5].unwrap()]));
                            out.push_str(&format!("{pad}{} = {f};\n{pad}{} = {};\n", self.value, t.counter, self.first));
                            self.made = true;
                            cond = format!("{} {rest}", self.value);
                        }
                        if x == self.first {
                            cond = opposite(&cond);
                        }
                        self.gotos += 1;
                        out.push_str(&format!("{pad}if ({cond}) {{\n{pad}    goto {};\n{pad}}}\n", self.label));
                        return Some(());
                    }
                }
                self.chain(cond, a, b, pad, out)?;
            }
        }
        Some(())
    }

    /// `if (..) {..} else if (..) {..} else {..}`, the arm that only sets a constant last, the labelled one after all.
    fn chain(&mut self, cond: String, a: &Node, b: &Node, pad: &str, out: &mut String) -> Option<()> {
        let weight = |n: &Node| match n {
            Node::Leaf(k) if k == self.second => 2,
            Node::Leaf(_) => 1,
            _ => 0,
        };
        let (cond, a, b) = if weight(a) > weight(b) { (opposite(&cond), b, a) } else { (cond, a, b) };
        let inner = format!("{pad}    ");
        out.push_str(&format!("{pad}if ({cond}) {{\n"));
        self.write(a, &inner, None, out)?;
        let pair = matches!(b, Node::If(c, x, y) if !(matches!((&**x, &**y), (Node::Leaf(_), Node::Leaf(_))) && calls(&self.t.cond(*c))));
        if pair {
            let mut rest = String::new();
            self.write(b, pad, None, &mut rest)?;
            out.push_str(&format!("{pad}}} else {}", rest.trim_start()));
        } else {
            out.push_str(&format!("{pad}}} else {{\n"));
            self.write(b, &inner, None, out)?;
            out.push_str(&format!("{pad}}}\n"));
        }
        Some(())
    }

    /// The statement with the first constant after its call: in each arm of an if/else that ends in one.
    fn after_call(&self, s: usize, pad: &str) -> Option<String> {
        let t = self.t;
        let x = &t.arena.sts[s];
        let (a, b) = (x.start, x.end);
        let depth = indent_of(t.source, a).len();
        let set = format!("{} = {};", t.counter, self.first);
        if x.kind == "simple" {
            return Some(format!("{pad}{}\n{pad}{set}\n", placed(&st(&t.source[a..b]), depth, pad.len())));
        }
        let mut edits: Vec<Edit> = vec![];
        for p in [&x.then, &x.other] {
            let p = p.as_ref()?;
            let &end = t.arena.lists[p.list].last()?;
            if !p.block || t.arena.sts[end].kind != "simple" || !calls(&st(t.text(end))) {
                return None;
            }
            let (e, f) = (t.arena.sts[end].start, t.arena.sts[end].end);
            edits.push((f - a, f - a, cs(&format!("\n{}{set}", st(&indent_of(t.source, e))))));
        }
        let new = edit(slice(t.source, a, b), &edits);
        Some(format!("{pad}{}\n", placed(&st(&new), depth, pad.len())))
    }
}

fn placed(text: &str, from: usize, to: usize) -> String {
    let mut lines = text.split('\n');
    let mut out = lines.next().unwrap_or("").to_string();
    for l in lines {
        let blank = l.len() - l.trim_start_matches(' ').len();
        out.push('\n');
        if blank < l.len() {
            out.push_str(&" ".repeat((blank + to).saturating_sub(from)));
            out.push_str(&l[blank..]);
        }
    }
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(&'static str, Text)> {
    found(source, name).unwrap_or_default().into_iter().map(|t| (FAMILY, t)).collect()
}

fn found(source: &[char], name: &[char]) -> Option<Vec<Text>> {
    let part = view(source, name)?;
    let end = close(&part.clean, part.opening, '{', '}')?;
    let body = slice(&part.clean, part.opening, end);
    if re(r"\bcontinue\s*;").search(body, 0).is_none() {
        return None;
    }
    let mut arena = Arena::empty();
    arena.parse(&part.clean, part.opening + 1, end - 1).ok()?;
    let mut out: Vec<Text> = vec![];
    for x in arena.sts.iter().filter(|x| matches!(x.kind, "for" | "while" | "do")) {
        let Some(list) = x.body.as_ref().filter(|b| b.block).map(|b| b.list) else { continue };
        let text = &part.clean[x.start..x.end];
        let mut counters: Vec<String> = vec![];
        for m in re(&format!(r"(?<![\w.>*])({IDENT})\s*=(?!=)\s*-?\s*{NUMBER}\s*;")).find_all(text) {
            let n = st(&text[m[2]?..m[3]?]);
            if !counters.contains(&n) && !address_taken(body, &cs(&n)) {
                counters.push(n);
            }
        }
        for counter in &counters {
            // the longest tail every path of which sets it
            for k in 0..arena.lists[list].len() {
                let mut t = Tail { source, clean: &part.clean, arena: &arena, body: list, counter, nodes: 0 };
                let Some(node) = t.walk(vec![(list, k)], None) else { continue };
                if let Some(new) = rebuilt(source, &t, &node, body, list, k) {
                    for n in new {
                        let head = part.opening + 1;
                        let t = edit(source, &n.0);
                        let t = if n.1 { edit(&t, &[(head, head, cs("\n    s32 __tail_value;"))]) } else { t };
                        if out.len() < 4 && !out.contains(&t) {
                            out.push(t);
                        }
                    }
                }
                break;
            }
        }
    }
    Some(out)
}

fn rebuilt(source: &[char], t: &Tail, node: &Node, body: &[char], list: usize, k: usize) -> Option<Vec<(Vec<Edit>, bool)>> {
    let mut all = vec![];
    leaves(node, false, t, &mut all);
    let mut kinds: Vec<String> = all.iter().map(|l| l.0.clone()).collect();
    kinds.sort();
    kinds.dedup();
    let [one, two] = &kinds[..] else { return None };
    let run = &t.arena.lists[list];
    let (a, b) = (t.arena.sts[run[k]].start, t.arena.sts[*run.last()?].end);
    let text = &t.clean[a..b];
    // a local the tail already gives a call's result to and tests
    let own = re(&format!(r"(?<![\w.>])({IDENT})\s*=(?!=)\s*{IDENT}\s*\(")).find_all(text).iter().map(|m| st(&text[m[2].unwrap()..m[3].unwrap()])).find(|n| {
        n != t.counter && re(&format!(r"\bif\s*\(\s*{n}\s*[=!<>]=?\s*0\s*\)")).search(text, 0).is_some()
    });
    let mut label = "again".to_string();
    while mentions(body, &label) {
        label.push('_');
    }
    let mut out = vec![];
    for (first, second) in [(one, two), (two, one)] {
        // one arm sets the second constant by itself, at least one more comes from a call's test
        if all.iter().filter(|l| l.0 == *second && !l.1).count() != 1 || !all.iter().any(|l| l.0 == *second && l.1) {
            continue;
        }
        for value in own.iter().map(String::as_str).chain(["__tail_value"]) {
            let mut w = Writer { t, first, second, value, made: false, labelled: false, gotos: 0, label: &label };
            let pad = st(&indent_of(source, a));
            let mut new = String::new();
            if w.write(node, &pad, None, &mut new).is_none() || !w.labelled || w.gotos == 0 {
                continue;
            }
            let fresh = w.made && value == "__tail_value";
            if value == "__tail_value" && !w.made && own.is_some() {
                continue;
            }
            out.push((vec![(a, b, cs(new.trim()))], fresh));
        }
    }
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "loop_tail_constants_one_label.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, x)| tuple(&[s(&cs(f)), s(x)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CHECK: &str = "void f(s32 *o) {\n    s32 i;\n    s32 r;\n    s32 x;\n\n    for (i = 0; i < 2; i++) {\n        r = g(o, i);\n        if (r == -2) {\n            continue;\n        }\n        if (r < 0 && r != -4) {\n            if (r == -15) {\n                x = h(15);\n            } else {\n                x = h(-r);\n            }\n            if (x == 0) {\n                i = 2;\n            } else {\n                i = -1;\n            }\n            continue;\n        }\n        if (r != -4) {\n            i = 2;\n            continue;\n        }\n        r = k(o, i);\n        if (r != -2 && r < 0) {\n            i = 2;\n            if (h(-r) > 0) {\n                i = -1;\n            }\n        } else if (r == -2) {\n            i = -1;\n        } else {\n            i = 2;\n        }\n    }\n}\n";

    fn run(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| st(&t)).collect()
    }

    #[test]
    fn the_guards_become_a_chain_and_one_label() {
        let out = run(CHECK);
        let at = out[0].find("        if (r < 0").unwrap();
        assert_eq!(
            &out[0][at..],
            "        if (r < 0 && r != -4) {\n            if (r == -15) {\n                x = h(15);\n                i = 2;\n            } else {\n                x = h(-r);\n                i = 2;\n            }\n            if (x != 0) {\n                goto again;\n            }\n        } else if (r == -4) {\n            r = k(o, i);\n            if (r != -2 && r < 0) {\n                x = h(-r);\n                i = 2;\n                if (x > 0) {\n                    goto again;\n                }\n            } else if (r != -2) {\n                i = 2;\n            } else {\n            again:\n                i = -1;\n            }\n        } else {\n            i = 2;\n        }\n    }\n}\n"
        );
    }

    #[test]
    fn a_path_that_sets_nothing_or_a_third_constant_is_left() {
        assert!(run(&CHECK.replace("        } else {\n            i = 2;\n        }\n    }\n}", "        }\n    }\n}")).is_empty());
        assert!(run(&CHECK.replace("        } else {\n            i = 2;\n        }\n    }\n}", "        } else {\n            i = 7;\n        }\n    }\n}")).is_empty());
    }
}
