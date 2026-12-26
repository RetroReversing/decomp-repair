//! A function's locals as the compiler sees them: each declaration a variable of its own (an inner block's `right` is not
//! the outer one), of any scalar or pointer type, parameters too, with what each statement reads and writes and which are
//! live after it.
//!
//! `local_flow` answers this for integer locals with one declaration each. The repairs that steer GCC's register choice need
//! the rest: a pointer local that is dead in one arm and can hold that arm's integer, two arms that each declare `s32 right`,
//! a parameter reused. The control flow is `local_flow`'s own graph; names, scopes and liveness are worked out here.
//!
//! Nothing is guessed: a variable whose address is taken, that is an array or `volatile`, or that is named inside a call of a
//! macro the file defines (which may write it) is `pinned`, and a repair leaves it alone.
use super::integer_repair_support::{member_or_goto_before, view, View, IDENT};
use super::local_flow::Flow;
use super::pattern_repairs::{close, close_paren, finditer, re, slice};
use super::escape;
use crate::scan::py_isspace;
use std::collections::{BTreeSet, HashMap};

type Text = Vec<char>;

/// Variables one function may have before the answer is "no advice".
const MAX_VARS: usize = 128;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Var {
    pub name: Text,
    /// The type before the stars, spaces squeezed, storage words dropped.
    pub base: String,
    pub stars: usize,
    /// The block the name is known in.
    pub scope: (usize, usize),
    /// The name in its declaration.
    pub at: (usize, usize),
    /// The declaration's whole statement, `;` included; for a parameter, its own words between the commas.
    pub statement: (usize, usize),
    /// Its own part of that statement: stars, name, initialiser.
    pub item: (usize, usize),
    /// How many names that statement declares.
    pub siblings: usize,
    /// The initialiser's expression.
    pub init: Option<(usize, usize)>,
    pub param: bool,
    pub pinned: bool,
}

impl Var {
    pub fn spelled(&self) -> String {
        if self.stars == 0 { self.base.clone() } else { format!("{} {}", self.base, "*".repeat(self.stars)) }
    }

    /// Its size in bytes when the type says so: a pointer or a plain integer type. `None` for a name only the header knows.
    pub fn bytes(&self) -> Option<usize> {
        if self.stars > 0 {
            return Some(4);
        }
        match self.base.as_str() {
            "u8" | "s8" | "char" | "unsigned char" | "signed char" | "bool8" => Some(1),
            "u16" | "s16" | "short" | "unsigned short" | "signed short" | "short int" => Some(2),
            "u32" | "s32" | "int" | "unsigned int" | "signed int" | "unsigned" | "long" | "unsigned long" | "long int" => Some(4),
            _ => None,
        }
    }

    pub fn unsigned(&self) -> bool {
        self.stars > 0 || self.base.starts_with('u')
    }
}

/// One statement or condition of the flow.
#[derive(Clone, Debug, Default)]
pub struct Step {
    pub span: (usize, usize),
    pub reads: BTreeSet<usize>,
    /// Written on every way through the statement, and written at all.
    pub sets: BTreeSet<usize>,
    pub writes: BTreeSet<usize>,
    pub next: Vec<usize>,
    pub live_in: BTreeSet<usize>,
    pub live_out: BTreeSet<usize>,
}

#[derive(Clone, Debug)]
pub struct Locals {
    pub part: View,
    pub vars: Vec<Var>,
    /// Every mention outside the declarations' own names, in order: start, end, variable.
    pub mentions: Vec<(usize, usize, usize)>,
    pub steps: Vec<Step>,
    pub entry: Option<usize>,
}

const TYPE_WORDS: &str = r"(?:(?:register|const|volatile|static|auto|unsigned|signed|struct|union|enum)\s+)*";

fn squeeze(text: &[char]) -> String {
    text.iter().collect::<String>().split_whitespace().filter(|w| !matches!(*w, "register" | "const" | "auto")).collect::<Vec<_>>().join(" ")
}

fn back(clean: &[char], mut at: usize) -> Option<char> {
    while at > 0 {
        at -= 1;
        if !py_isspace(clean[at]) {
            return Some(clean[at]);
        }
    }
    None
}

/// Whether the name at `at` stands under a unary `&` (brackets between them allowed).
fn addressed(clean: &[char], mut at: usize) -> bool {
    loop {
        while at > 0 && (py_isspace(clean[at - 1]) || clean[at - 1] == '(') {
            at -= 1;
        }
        if at == 0 || clean[at - 1] != '&' {
            return false;
        }
        // `a && x`, `a & x`; after a `)` it may be either, and then it counts as an address
        return at >= 2 && clean[at - 2] != '&' && back(clean, at - 1).map_or(true, |c| !(c.is_alphanumeric() || c == '_' || c == ']'));
    }
}

/// The declarators of `clean[from..to]` (after the type, before the `;`): stars, name, initialiser, plain scalar.
type Declarator = (usize, (usize, usize), Option<(usize, usize)>, bool, (usize, usize));

fn declarators(clean: &[char], from: usize, to: usize) -> Option<Vec<Declarator>> {
    let (mut out, mut at) = (vec![], from);
    let head = re(&format!(r"\s*((?:\*\s*(?:const\s+|volatile\s+)?)*)({IDENT})\s*"));
    while at < to {
        let (mut depth, mut stop) = (0i32, at);
        while stop < to && (clean[stop] != ',' || depth > 0) {
            depth += matches!(clean[stop], '(' | '[' | '{') as i32 - matches!(clean[stop], ')' | ']' | '}') as i32;
            stop += 1;
        }
        let m = head.match_at(slice(clean, 0, stop), at)?;
        let stars = clean[m[2].unwrap()..m[3].unwrap()].iter().filter(|&&c| c == '*').count();
        let volatile_pointer = slice(clean, m[2].unwrap(), m[3].unwrap()).contains(&'v');
        let past = m[1].unwrap();
        let init = (past < stop && clean[past] == '=').then(|| (past + 1, stop));
        out.push((stars, (m[4].unwrap(), m[5].unwrap()), init, (past == stop || init.is_some()) && !volatile_pointer, (m[2].unwrap(), stop)));
        at = stop + 1;
    }
    Some(out)
}

/// Blanks the `do {` and `} while (0);` of the one-shot loops between two places, those nothing jumps out of and that stand where a
/// statement of a block can.
fn unfence(clean: &mut Text, from: usize, to: usize) {
    let head = re(r"do\s*\{");
    let tail = re(r"\}\s*while\s*\(\s*0\s*\)\s*;");
    let leaves = re(r"\b(?:break|continue)\b");
    let mut open: Vec<usize> = vec![];
    let mut pairs = vec![];
    for at in from..to {
        match clean[at] {
            '{' => open.push(at),
            '}' => {
                let Some(start) = open.pop() else { return };
                if let Some(m) = tail.match_at(clean, at) {
                    let back = (from..start).rev().find(|&k| !py_isspace(clean[k])).unwrap_or(from);
                    let word = back.saturating_sub(1);
                    if back > from + 1 && head.match_at(clean, word).is_some() && matches!((from..word).rev().find(|&k| !py_isspace(clean[k])).map(|k| clean[k]), Some(';' | '{' | '}')) {
                        pairs.push((word, start + 1, at, m[1].unwrap()));
                    }
                }
            }
            _ => {}
        }
    }
    for (a, b, c, d) in pairs {
        if leaves.search(slice(clean, 0, c), b).is_none() {
            clean[a..b].fill(' ');
            clean[c..d].fill(' ');
        }
    }
}

/// Blanks what a declaration says that has no flow: `__attribute__((packed))`, and the braces of `= { 0, 1 }` with what is in them.
fn undress(clean: &mut Text, from: usize, to: usize) {
    for m in finditer(&re(r"\b__attribute__\s*\("), clean, from, to) {
        if let Some(e) = close_paren(clean, m[1].unwrap() - 1) {
            clean[m[0].unwrap()..e].fill(' ');
        }
    }
    for m in finditer(&re(r"(?<![=!<>])=\s*\{"), clean, from, to) {
        let open = m[1].unwrap() - 1;
        if let Some(e) = close(clean, open, '{', '}') {
            clean[m[0].unwrap()..e].fill(' ');
        }
    }
}

/// `read(source, name)`: `None` when the function isn't there, or has something this can't follow (`asm`, `setjmp`, syntax
/// the flow graph refuses).
pub fn read(source: &[char], name: &[char]) -> Option<Locals> {
    let part = view(source, name)?;
    let clean = part.clean.clone();
    if re(r"\b(?:asm|__asm__|setjmp|_setjmp|sigsetjmp|longjmp)\b").search(part.body(), 0).is_some() {
        return None;
    }
    // fences have no flow of their own, and a hundred of them inside each other are deeper than the builder goes
    let mut open_part = part.clone();
    unfence(&mut open_part.clean, part.opening, part.end);
    undress(&mut open_part.clean, part.opening, part.end);
    let flow = match Flow::build(open_part, &[]) {
        Ok(Some(flow)) => flow,
        _ => Flow::build(part.clone(), &[]).ok()??,
    };
    let mut vars = parameters(&part, name)?;
    let records: Vec<(usize, usize)> = finditer(&re(&format!(r"\b(?:struct|union|enum)(?:\s+{IDENT})?\s*\{{")), &clean, part.opening + 1, part.end)
        .iter()
        .filter_map(|m| Some((m[1].unwrap() - 1, close(&clean, m[1].unwrap() - 1, '{', '}')?)))
        .collect();
    let mut open = vec![];
    let mut blocks = vec![];
    for at in part.opening..part.end {
        match clean[at] {
            '{' => open.push(at),
            '}' => blocks.push((open.pop()?, at + 1)),
            _ => {}
        }
    }
    let scope_of = |at: usize| blocks.iter().filter(|b| b.0 < at && at < b.1).max_by_key(|b| b.0).copied();
    let start = re(&format!(r"(?<=[;{{}}])\s*(?!(?:return|goto|else|case|sizeof|typedef|extern)\b)({TYPE_WORDS}{IDENT}(?:\s+(?:char|short|int|long)\b)*)(?=\s*\*|\s+{IDENT}\s*[=;,\[])"));
    for m in finditer(&start, &clean, part.opening + 1, part.end) {
        let (from, to) = (m[2].unwrap(), m[3].unwrap());
        if records.iter().any(|r| r.0 < from && from < r.1) {
            continue;
        }
        let (mut depth, mut stop) = (0i32, to);
        while stop < part.end && (clean[stop] != ';' || depth > 0) {
            depth += matches!(clean[stop], '(' | '[' | '{') as i32 - matches!(clean[stop], ')' | ']' | '}') as i32;
            stop += 1;
        }
        let words = slice(&clean, from, to);
        // `a * b;` as a statement: no program says it
        let Some(list) = declarators(&clean, to, stop) else { return None };
        let odd = re(r"\b(?:volatile|static)\b").search(words, 0).is_some();
        for (stars, at, init, scalar, item) in &list {
            vars.push(Var {
                name: clean[at.0..at.1].to_vec(),
                base: squeeze(words),
                stars: *stars,
                scope: scope_of(from)?,
                at: *at,
                statement: (from, stop + 1),
                item: *item,
                siblings: list.len(),
                init: *init,
                param: false,
                pinned: odd || !scalar,
            });
        }
    }
    if vars.len() > MAX_VARS {
        return None;
    }
    let mut named: HashMap<&[char], Vec<usize>> = HashMap::new();
    for (k, v) in vars.iter().enumerate() {
        named.entry(&v.name).or_default().push(k);
    }
    let label = re(r"\s*:(?!:)");
    let ident = re(&format!(r"\b{IDENT}\b"));
    let mut mentions = vec![];
    for m in finditer(&ident, &clean, part.opening + 1, part.end) {
        let (s, e) = (m[0].unwrap(), m[1].unwrap());
        let Some(list) = named.get(&clean[s..e]) else { continue };
        if member_or_goto_before(&clean, s) || records.iter().any(|r| r.0 < s && s < r.1) || list.iter().any(|&k| vars[k].at.0 == s) {
            continue;
        }
        if label.match_at(&clean, e).is_some() && matches!(back(&clean, s), Some(';' | '{' | '}' | ':' | ')')) {
            continue;
        }
        let known = list.iter().copied().filter(|&k| vars[k].scope.0 < s && s < vars[k].scope.1 && vars[k].at.0 < s);
        if let Some(k) = known.max_by_key(|&k| vars[k].scope.0) {
            mentions.push((s, e, k));
        }
    }
    // `&p->m` and `&p[1]` are addresses of what a pointer leads to, not of the pointer
    let through = re(r"\s*(?:->|\[)");
    for &(s, e, k) in &mentions {
        if addressed(&clean, s) && !(vars[k].stars > 0 && through.match_at(&clean, e).is_some()) {
            vars[k].pinned = true;
        }
    }
    // A macro of this file may assign what it is given.
    for m in re(&format!(r"(?m:^)[ \t]*#[ \t]*define[ \t]+({IDENT})\(")).find_all(source) {
        let word: String = escape(&source[m[2].unwrap()..m[3].unwrap()]).iter().collect();
        for call in finditer(&re(&format!(r"\b{word}\s*\(")), &clean, part.opening + 1, part.end) {
            let from = call[1].unwrap() - 1;
            let to = close_paren(&clean, from)?;
            for &(s, _, k) in &mentions {
                if from < s && s < to {
                    vars[k].pinned = true;
                }
            }
        }
    }
    let mut steps: Vec<Step> = flow.nodes.iter().map(|n| Step { span: (n.start, n.end), next: n.successors.iter().copied().collect(), ..Step::default() }).collect();
    // `do { } while (0)` runs once: its test never leads back, or a fence would keep every value in it alive for a second pass
    let once = re(r"\A[\s(]*(?:while[\s(]*)?0[\s);]*\Z");
    let starts: Vec<usize> = steps.iter().map(|s| s.span.0).collect();
    for step in &mut steps {
        let head = re(r"\bwhile[\s(]*\Z").search(slice(&clean, 0, step.span.0), step.span.0.saturating_sub(16)).is_some();
        let text = &clean[step.span.0..step.span.1];
        if once.match_at(text, 0).is_some() && (head || text.first() == Some(&'w')) {
            step.next.retain(|&n| starts[n] > step.span.0);
        }
    }
    for step in &mut steps {
        effects(&clean, step, &vars, &mentions);
    }
    liveness(&mut steps);
    Some(Locals { part, vars, mentions, steps, entry: flow.entry })
}

pub fn liveness(steps: &mut [Step]) {
    let mut changed = true;
    while changed {
        changed = false;
        for k in (0..steps.len()).rev() {
            let out: BTreeSet<usize> = steps[k].next.iter().flat_map(|&n| steps[n].live_in.iter().copied()).collect();
            let mut into: BTreeSet<usize> = out.difference(&steps[k].sets).copied().collect();
            into.extend(&steps[k].reads);
            if out != steps[k].live_out || into != steps[k].live_in {
                changed = true;
                steps[k].live_out = out;
                steps[k].live_in = into;
            }
        }
    }
}

fn parameters(part: &View, name: &[char]) -> Option<Vec<Var>> {
    let clean = &part.clean;
    let word: String = escape(name).iter().collect();
    let heads = finditer(&re(&format!(r"\b{word}\s*\(")), clean, 0, part.opening);
    let from = heads.last()?[1].unwrap();
    let to = close_paren(clean, from - 1)? - 1;
    let mut out = vec![];
    let mut at = from;
    let one = re(&format!(r"\s*({TYPE_WORDS}{IDENT}(?:\s+(?:char|short|int|long)\b)*)(\s*(?:\*\s*(?:const\s+)?)+|\s+)({IDENT})\s*\Z"));
    while at < to {
        let mut stop = at;
        let mut depth = 0i32;
        while stop < to && (clean[stop] != ',' || depth > 0) {
            depth += matches!(clean[stop], '(' | '[') as i32 - matches!(clean[stop], ')' | ']') as i32;
            stop += 1;
        }
        // a parameter spelled another way (an array, a function pointer) is not one a repair can move
        if let Some(m) = one.match_at(slice(clean, 0, stop), at) {
            let words = slice(clean, m[2].unwrap(), m[3].unwrap());
            out.push(Var {
                name: clean[m[6].unwrap()..m[7].unwrap()].to_vec(),
                base: squeeze(words),
                stars: clean[m[4].unwrap()..m[5].unwrap()].iter().filter(|&&c| c == '*').count(),
                scope: (part.opening - 1, part.end),
                at: (m[6].unwrap(), m[7].unwrap()),
                statement: (at, stop),
                item: (at, stop),
                siblings: 1,
                init: None,
                param: true,
                pinned: words.iter().collect::<String>().contains("volatile"),
            });
        }
        at = stop + 1;
    }
    Some(out)
}

/// What one step reads and writes. An assignment under `&&`, `||` or `?:` writes but doesn't always, and a write inside an
/// expression that also reads the variable counts as a read first.
fn effects(clean: &[char], step: &mut Step, vars: &[Var], mentions: &[(usize, usize, usize)]) {
    let (from, to) = step.span;
    let choice = {
        let text = slice(clean, from, to);
        re(r"&&|\|\||\?").search(text, 0).map_or(to, |m| from + m[0].unwrap())
    };
    for &(s, e, k) in mentions.iter().filter(|m| from <= m.0 && m.0 < to) {
        let mut at = e;
        while at < to && py_isspace(clean[at]) {
            at += 1;
        }
        let two = |a: usize| (clean.get(a).copied().unwrap_or(' '), clean.get(a + 1).copied().unwrap_or(' '));
        let plain = at < to && two(at).0 == '=' && two(at).1 != '=';
        // `*p = x` and `(T *) p = x` do not set `p`; `(p = x)`, `q = p = x` and `, p = x` do
        let target = s == from || matches!(back(clean, s), Some('(' | '=' | ',' | ';' | '{' | '}' | ':')) && !cast_before(clean, s);
        if plain && target {
            step.writes.insert(k);
            if s < choice || back_starts(clean, from, s) {
                step.sets.insert(k);
            }
            continue;
        }
        step.reads.insert(k);
        let compound = at + 2 < to && (two(at).1 == '=' && "+-*/%&|^".contains(two(at).0) || clean[at..at + 2] == ['<', '<'] && clean[at + 2] == '=' || clean[at..at + 2] == ['>', '>'] && clean[at + 2] == '=');
        let after = matches!(two(at), ('+', '+') | ('-', '-'));
        let before = s >= from + 2 && matches!(slice(clean, s - 2, s), ['+', '+'] | ['-', '-']);
        if (compound && target) || after || before {
            step.writes.insert(k);
        }
    }
    for (k, v) in vars.iter().enumerate() {
        if !v.param && from <= v.at.0 && v.at.0 < to && v.init.is_some() {
            step.sets.insert(k);
            step.writes.insert(k);
        }
    }
}

fn back_starts(clean: &[char], from: usize, at: usize) -> bool {
    clean[from..at].iter().all(|&c| py_isspace(c))
}

/// Whether the bracket just before `at` closes a cast or a group (`(T) p`).
fn cast_before(clean: &[char], at: usize) -> bool {
    back(clean, at) == Some(')')
}

impl Locals {
    /// The variable known as `name` at `at`.
    pub fn known(&self, name: &[char], at: usize) -> Option<usize> {
        let fits = |v: &Var| v.name == name && v.scope.0 < at && at < v.scope.1 && v.at.0 < at;
        (0..self.vars.len()).filter(|&k| fits(&self.vars[k])).max_by_key(|&k| self.vars[k].scope.0)
    }

    pub fn of(&self, var: usize) -> impl Iterator<Item = (usize, usize)> + '_ {
        self.mentions.iter().filter(move |m| m.2 == var).map(|m| (m.0, m.1))
    }

    /// Whether the two may share one variable: neither is written while the other's value is still wanted.
    pub fn disjoint(&self, a: usize, b: usize) -> bool {
        if self.entry.is_some_and(|e| self.steps[e].live_in.contains(&a) && self.steps[e].live_in.contains(&b)) {
            return false;
        }
        self.steps.iter().all(|step| {
            let clash = |x: usize, y: usize| step.writes.contains(&x) && (step.live_out.contains(&y) || step.writes.contains(&y));
            !clash(a, b) && !clash(b, a)
        })
    }

    /// The step whose span holds `at`: the innermost one.
    pub fn step_at(&self, at: usize) -> Option<usize> {
        (0..self.steps.len()).filter(|&k| self.steps[k].span.0 <= at && at < self.steps[k].span.1).min_by_key(|&k| self.steps[k].span.1 - self.steps[k].span.0)
    }

    /// Whether `var` holds a value on every way to `at` (some may have left it unset otherwise).
    pub fn settled(&self, var: usize, at: usize) -> bool {
        let Some(goal) = self.step_at(at) else { return false };
        if self.vars[var].param {
            return true;
        }
        let (mut seen, mut todo) = (BTreeSet::new(), self.entry.into_iter().collect::<Vec<_>>());
        while let Some(k) = todo.pop() {
            if !seen.insert(k) {
                continue;
            }
            if k == goal {
                return false;
            }
            if !self.steps[k].sets.contains(&var) {
                todo.extend(&self.steps[k].next);
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::super::cs;
    use super::*;

    fn read_(source: &str) -> Locals {
        read(&cs(source), &cs("f")).expect("read")
    }

    fn var(l: &Locals, name: &str, nth: usize) -> usize {
        (0..l.vars.len()).filter(|&k| l.vars[k].name == cs(name)).nth(nth).unwrap()
    }

    #[test]
    fn records_and_lists_with_braces_are_only_declarations() {
        let l = read_("void f(u32 n) {\n    u32 k;\n    k = n;\n    { struct { u8 v; } __attribute__((packed)) z = { 0 }; u32 t[2] = { 1, k }; g(z.v, t); }\n    h(n);\n}\n");
        let k = var(&l, "k", 0);
        assert!(l.steps.iter().any(|s| s.reads.contains(&k)), "read in the braces");
    }

    #[test]
    fn tells_two_declarations_of_one_name_apart() {
        let l = read_("void f(u8 *p) {\n    s32 a;\n    if (p[0]) {\n        s32 r = p[1];\n        g(r);\n    } else {\n        s32 r;\n        r = p[2];\n        h(r);\n    }\n    a = 1;\n    g(a);\n}\n");
        assert_eq!(l.vars.len(), 4);
        let (one, two, a) = (var(&l, "r", 0), var(&l, "r", 1), var(&l, "a", 0));
        assert!(one != two && l.disjoint(one, two) && l.disjoint(one, a));
        assert_eq!(l.of(one).count(), 1);
        assert_eq!(l.of(two).count(), 2);
    }

    #[test]
    fn a_pointer_dead_in_one_arm_is_free_there_only_when_nobody_reads_it_later() {
        let l = read_("void f(T *o) {\n    T *c;\n    c = o->next;\n    if (o->x) {\n        s32 h;\n        h = o->y << 8;\n        g(h);\n    } else {\n        g(c->z);\n    }\n}\n");
        assert!(l.disjoint(var(&l, "c", 0), var(&l, "h", 0)));
        let l = read_("void f(T *o) {\n    T *c;\n    c = o->next;\n    if (o->x) {\n        s32 h;\n        h = o->y << 8;\n        g(h);\n    }\n    g(c->z);\n}\n");
        assert!(!l.disjoint(var(&l, "c", 0), var(&l, "h", 0)));
    }

    #[test]
    fn a_hundred_fences_are_no_nesting() {
        let src = cs(&format!("void f(u32 *p) {{\n    u32 v;\n    {}v = *p;{}\n    if (v) do {{ g(v); }} while (0);\n    do {{ if (*p) break; g(1); }} while (0);\n}}\n", "do { ".repeat(120), " } while (0);".repeat(120)));
        let l = read(&src, &cs("f")).unwrap();
        assert!(l.steps.iter().any(|s| s.writes.contains(&1) && !s.live_in.contains(&1)));
    }

    #[test]
    fn a_one_shot_loop_has_no_next_pass() {
        let src = cs("void f(u32 *p) {\n    u32 v;\n    do { do { v = *p; } while (0); } while (0);\n    g(v);\n    do { v = *p; g(v); } while (v);\n}\n");
        let l = read(&src, &cs("f")).unwrap();
        let sets: Vec<bool> = l.steps.iter().filter(|s| s.writes.len() == 1).map(|s| s.live_out.contains(&0)).collect();
        assert_eq!(sets, [true, true]);
        let src = cs("void f(u32 *p) {\n    u32 v;\n    do { do { v = *p; } while (0); } while (0);\n    g(v);\n}\n");
        let l = read(&src, &cs("f")).unwrap();
        assert!(l.steps.iter().filter(|s| s.writes.len() == 1).all(|s| !s.live_out.contains(&0)));
    }

    #[test]
    fn a_loop_keeps_what_the_next_pass_reads() {
        let l = read_("void f(void) {\n    s32 i;\n    s32 a;\n    s32 t;\n    a = 0;\n    for (i = 0; i < 4; i++) {\n        t = g(i);\n        a += t;\n    }\n    h(a);\n}\n");
        assert!(!l.disjoint(var(&l, "a", 0), var(&l, "t", 0)) && !l.disjoint(var(&l, "i", 0), var(&l, "t", 0)));
        let step = l.step_at(l.of(var(&l, "t", 0)).next().unwrap().0).unwrap();
        assert!(l.steps[step].sets.contains(&var(&l, "t", 0)));
    }

    #[test]
    fn pins_what_it_cannot_follow() {
        let l = read_("#define SET(a) a = 1\nvoid f(void) {\n    s32 x;\n    s32 y;\n    s32 z[2];\n    volatile s32 v;\n    s32 w;\n    SET(x);\n    g(&y);\n    v = 1;\n    z[0] = v;\n    w = z[0] & y;\n    g(w);\n}\n");
        let pinned: Vec<String> = l.vars.iter().filter(|v| v.pinned).map(|v| v.name.iter().collect()).collect();
        assert_eq!(pinned, ["x", "y", "z", "v"]);
    }

    #[test]
    fn a_chained_assignment_sets_both() {
        let l = read_("void f(u8 *p) {\n    s32 a, b;\n    a = b = p[0];\n    g(a, b);\n    if ((a = p[1]) != 0 && (b = p[2])) g(a, b);\n}\n");
        let (a, b) = (var(&l, "a", 0), var(&l, "b", 0));
        assert!(!l.disjoint(a, b));
        let test = l.steps.iter().find(|s| s.writes.len() == 2 && s.sets.len() == 1).unwrap();
        assert!(test.sets.contains(&a) && test.writes.contains(&b));
        assert_eq!((l.vars[a].siblings, l.vars[a].bytes()), (2, Some(4)));
    }

    #[test]
    fn knows_whether_every_way_sets_a_value() {
        let source = "void f(s32 n) {\n    s32 a;\n    s32 b;\n    a = 1;\n    if (n) {\n        b = 2;\n    }\n    g(n);\n}\n";
        let l = read_(source);
        let at = source.find("g(n)").unwrap();
        assert!(l.settled(var(&l, "a", 0), at) && !l.settled(var(&l, "b", 0), at) && l.settled(var(&l, "n", 0), at));
    }
}
