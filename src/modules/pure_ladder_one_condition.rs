//! Rust-only repair: m2c's `if`/`goto` ladder of side-effect-free tests around one body, written as the one condition the
//! source had.
//!
//! ```text
//! if (a == 0) {                                 if (a != 0 || b != 0 || d != 0 || c != 0) {
//!     w = v >> 13;                                  f(((i << 16) >> 13) + base);
//!     if (b == 0) {                             }
//!         if (d != 0 || c != 0) {
//!             v = i << 16;
//!             goto block_6;
//!         }                               ->
//!     } else {
//!         goto block_7;
//!     }
//! } else {
//! block_6:
//!     w = v >> 13;
//! block_7:
//!     f(w + base);
//! }
//! ```
//!
//! A long `&&`/`||` condition compiles to a run of tests that share two exits. Where the compiler moved a shift or a compare
//! into the tests' delay slots, m2c finds copies on the paths, prints comma expressions, and jumps into the arms. This walks
//! the ladder: every path is a run of tests on values known at its head (the copies are read through), and all paths end at
//! the body or past the statement. The tests, merged where they share an exit, are the condition again. When the two halves of
//! the ladder test different constants (cross-jumped halves of an `if`/`else`), each half gets its own condition and body.
//!
//! Declined when a path does anything but set plain locals, when a value read later differs between paths, or when the
//! tests don't nest. The label ladders known so far (`compound_or_goto_ladder`, `goto_ladder_joined_if`, `goto_tail_early_exit`,
//! `or_guard_continue`) match fixed shapes and stop at a copy or a comma in the way.
use std::collections::{BTreeMap, BTreeSet, HashMap};

use super::goto_structure_repairs::{indent_of, paths, Arena, TI};
use super::integer_repair_support::{address_taken, edit, view, IDENT};
use super::pattern_repairs::{close, re, slice, Edit};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "pure_ladder_one_condition",
    families: &["pure_ladder_one_condition"],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;
pub(super) type Env = BTreeMap<String, String>;

const FAMILY: &str = "pure_ladder_one_condition";
const LIMIT: usize = 6;
const MAX_NODES: usize = 160;
const MAX_CONDITION: usize = 3000;
/// The ladder's body, and the way past it.
const BODY: usize = 0;
const PAST: usize = 1;

pub(super) fn st(t: &[char]) -> String {
    t.iter().collect()
}

#[derive(Clone)]
struct Node {
    test: String,
    yes: usize,
    no: usize,
}

struct Ladder<'a> {
    clean: &'a [char],
    arena: &'a Arena,
    trails: &'a [Vec<TI>],
    types: &'a HashMap<String, String>,
    /// the statement the body starts with
    body: usize,
    /// the ladder's last statement, and where its first starts
    root: usize,
    start: usize,
    nodes: Vec<Node>,
    steps: usize,
    at_body: Option<Env>,
    past: Vec<Env>,
}

/// A value where `v` stood: its conversion to `v`'s type written out when leaving it away could change the value.
pub(super) fn converted(value: &str, ty: &str) -> String {
    let v = value.trim();
    if matches!(ty, "s32" | "int" | "void *" | "M2C_UNK") || re(r"-?[\d.]\w*\Z").match_at(&cs(v), 0).is_some() || v.starts_with(&format!("({ty})")) {
        return v.to_string();
    }
    format!("({ty}) {}", grouped(v))
}

pub(super) fn grouped(v: &str) -> String {
    let t = cs(v);
    let atom = re(&format!(r"(?:{IDENT}|[\d.]\w*|{IDENT}\s*\([^()]*\))\Z")).match_at(&t, 0).is_some();
    if atom || (t.first() == Some(&'(') && close(&t, 0, '(', ')') == Some(t.len())) { v.to_string() } else { format!("({v})") }
}

pub(super) fn through(text: &str, env: &Env) -> String {
    let t = cs(text);
    let edits: Vec<Edit> = re(&format!(r"(?<![\w.>]){IDENT}"))
        .find_all(&t)
        .iter()
        .filter_map(|m| {
            let (a, b) = (m[0].unwrap(), m[1].unwrap());
            env.get(&st(&t[a..b])).map(|v| (a, b, cs(&grouped(v))))
        })
        .collect();
    st(&edit(&t, &edits)).trim().to_string()
}

/// `text` without the parentheses around all of it.
pub(super) fn bare(text: &str) -> String {
    let mut t = cs(text.trim());
    while t.first() == Some(&'(') && close(&t, 0, '(', ')') == Some(t.len()) {
        t = cs(st(&t[1..t.len() - 1]).trim());
    }
    st(&t)
}

/// `text` cut at `mark` outside every bracket.
pub(super) fn parts(text: &str, mark: &str) -> Vec<String> {
    let (t, m) = (cs(text), cs(mark));
    let (mut depth, mut from, mut i) = (0i32, 0, 0);
    let mut out = vec![];
    while i < t.len() {
        match t[i] {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            _ if depth == 0 && t[i..].starts_with(&m) => {
                out.push(st(&t[from..i]));
                i += m.len();
                from = i;
                continue;
            }
            _ => {}
        }
        i += 1;
    }
    out.push(st(&t[from..]));
    out
}

pub(super) fn has_call(text: &str) -> bool {
    let t = cs(text);
    re(&format!(r"\b(?!sizeof\b|M2C_\w+)({IDENT})\s*\(")).search(&t, 0).is_some()
}

pub(super) fn changes(text: &str) -> bool {
    re(r"(?<![=!<>])=(?!=)|\+\+|--").search(&cs(text), 0).is_some()
}

pub(super) fn not(test: &str) -> String {
    let t = bare(test);
    if parts(&t, "||").len() == 1 && parts(&t, "&&").len() == 1 && parts(&t, "?").len() == 1 {
        for (a, b) in [("==", "!="), ("!=", "==")] {
            let p = parts(&t, a);
            if p.len() == 2 && parts(&t, b).len() == 1 && parts(&t, " & ").len() == 1 && parts(&t, " | ").len() == 1 && parts(&t, " ^ ").len() == 1 {
                return format!("{}{b}{}", p[0], p[1]);
            }
        }
        if let Some(inner) = t.strip_prefix('!') {
            if grouped(inner.trim()) == inner.trim() {
                return bare(inner);
            }
        }
        // KMC GCC 2.7.2 tests `!((a != 0) & b)` with a jump of its own, `(...) == 0` with the target's (3072 -> 2492)
        if ["<", ">", "!"].iter().all(|o| parts(&t, o).len() == 1) {
            return format!("{} == 0", grouped(&t));
        }
    }
    format!("!({t})")
}

impl<'a> Ladder<'a> {
    fn code(&self, s: usize) -> String {
        st(slice(self.clean, self.arena.sts[s].start, self.arena.sts[s].end))
    }

    fn node(&mut self, test: String, yes: usize, no: usize) -> Option<usize> {
        if yes == no {
            return Some(yes);
        }
        if let Some(k) = self.nodes.iter().position(|n| n.test == test && n.yes == yes && n.no == no) {
            return Some(k);
        }
        self.nodes.push(Node { test, yes, no });
        (self.nodes.len() <= MAX_NODES).then_some(self.nodes.len() - 1)
    }

    /// `v = E` or `v op= E` read into `env`.
    fn assign(&self, text: &str, env: &mut Env) -> Option<()> {
        let t = cs(text.trim());
        let m = re(&format!(r"({IDENT})\s*(<<|>>|[-+*/%&|^])?=(?!=)\s*")).match_at(&t, 0)?;
        let name = st(&t[m[2]?..m[3]?]);
        let ty = self.types.get(&name)?;
        let value = st(&t[m[1]?..]);
        if changes(&value) || has_call(&value) || value.contains("volatile") {
            return None;
        }
        let mut value = bare(&through(&value, env));
        if let (Some(a), Some(b)) = (m[4], m[5]) {
            let old = env.get(&name).cloned().unwrap_or(name.clone());
            value = format!("{} {} {}", grouped(&old), st(&t[a..b]), grouped(&value));
        }
        env.insert(name, converted(&value, ty));
        Some(())
    }

    /// The nodes for `test`, going on at `yes` or `no` (made once the values each side leaves are known).
    fn test(&mut self, text: &str, env: Env, yes: &dyn Fn(&mut Self, Env) -> Option<usize>, no: &dyn Fn(&mut Self, Env) -> Option<usize>) -> Option<usize> {
        self.steps += 1;
        if self.steps > 2000 {
            return None;
        }
        let t = bare(text);
        let commas = parts(&t, ",");
        if commas.len() > 1 {
            let mut env = env;
            for c in &commas[..commas.len() - 1] {
                self.assign(c, &mut env)?;
            }
            return self.test(&commas[commas.len() - 1], env, yes, no);
        }
        let any = parts(&t, "||");
        if any.len() > 1 {
            let rest = any[1..].join("||");
            return self.test(&any[0], env, yes, &|l, e| l.test(&rest, e, yes, no));
        }
        let all = parts(&t, "&&");
        if all.len() > 1 {
            let rest = all[1..].join("&&");
            return self.test(&all[0], env, &|l, e| l.test(&rest, e, yes, no), no);
        }
        if let Some(inner) = t.strip_prefix('!') {
            let inner = inner.trim();
            if inner.starts_with('(') && close(&cs(inner), 0, '(', ')') == Some(inner.chars().count()) {
                return self.test(inner, env, no, yes);
            }
        }
        if changes(&t) || has_call(&t) {
            return None;
        }
        let shown = bare(&through(&t, &env));
        let a = yes(self, env.clone())?;
        let b = no(self, env)?;
        self.node(shown, a, b)
    }

    /// Control reaches statement `idx` of `list` (or its end) with the values `env`.
    fn from(&mut self, trail: &[TI], env: Env) -> Option<usize> {
        let mut env = env;
        let mut trail = trail.to_vec();
        loop {
            self.steps += 1;
            if self.steps > 2000 {
                return None;
            }
            let at = *trail.last()?;
            let Some(&s) = self.arena.lists[at.list].get(at.idx) else {
                trail.pop();
                let up = trail.last_mut()?;
                let owner = up.owner?;
                if self.arena.sts[owner].kind != "if" && self.arena.sts[owner].kind != "block" {
                    return None;
                }
                if owner == self.root {
                    self.past.push(env);
                    return Some(PAST);
                }
                *up = TI { list: up.list, idx: up.idx + 1, owner: None };
                continue;
            };
            if s == self.body {
                match &mut self.at_body {
                    None => self.at_body = Some(env),
                    Some(seen) => {
                        // a value the paths disagree on is unknown at the body
                        let odd: Vec<String> = seen.keys().chain(env.keys()).filter(|k| seen.get(*k) != env.get(*k)).cloned().collect();
                        for k in odd {
                            seen.insert(k, String::new());
                        }
                    }
                }
                return Some(BODY);
            }
            match self.arena.sts[s].kind {
                "label" => {}
                "goto" => {
                    let target = self.arena.sts[s].target.clone()?;
                    let label = (0..self.arena.sts.len()).find(|&l| self.arena.sts[l].kind == "label" && self.arena.name(l) == target.as_slice())?;
                    if self.arena.sts[label].start < self.start || self.arena.sts[label].start >= self.arena.sts[self.root].end {
                        // only the way out of the whole ladder
                        let (r, l) = (self.trails[self.root].last()?, self.trails[label].last()?);
                        let next = self.arena.lists[r.list][r.idx + 1..].iter().take_while(|&&x| self.arena.sts[x].kind == "label").any(|&x| x == label);
                        if r.list != l.list || !next {
                            return None;
                        }
                        self.past.push(env);
                        return Some(PAST);
                    }
                    if self.arena.sts[label].start < self.arena.sts[s].start {
                        return None;
                    }
                    trail = self.trails[label].clone();
                }
                "simple" => {
                    let text = self.code(s);
                    let text = text.trim().trim_end_matches(';').trim().to_string();
                    if !text.is_empty() {
                        self.assign(&text, &mut env)?;
                    }
                }
                "block" => {
                    let body = self.arena.sts[s].body.clone()?;
                    trail.last_mut()?.owner = Some(s);
                    trail.push(TI { list: body.list, idx: 0, owner: None });
                    continue;
                }
                "if" => {
                    let (a, b) = self.arena.sts[s].cond?;
                    let text = st(slice(self.clean, a, b));
                    let mut inside = trail.clone();
                    inside.last_mut()?.owner = Some(s);
                    let mut then = inside.clone();
                    then.push(TI { list: self.arena.sts[s].then.as_ref()?.list, idx: 0, owner: None });
                    let other = match &self.arena.sts[s].other {
                        Some(o) => {
                            inside.push(TI { list: o.list, idx: 0, owner: None });
                            Some(inside)
                        }
                        None if s == self.root => None,
                        None => {
                            let mut on = trail.clone();
                            on.last_mut()?.idx += 1;
                            Some(on)
                        }
                    };
                    return self.test(&text, env, &|l, e| l.from(&then, e), &|l, e| match &other {
                        Some(o) => l.from(o, e),
                        None => {
                            l.past.push(e);
                            Some(PAST)
                        }
                    });
                }
                _ => return None,
            }
            trail.last_mut()?.idx += 1;
        }
    }

    /// The condition the nodes under `root` make for reaching the body, merged two at a time.
    fn condition(&self, root: usize) -> Option<String> {
        if root <= PAST {
            return None;
        }
        let mut live: BTreeSet<usize> = BTreeSet::new();
        let mut open = vec![root];
        while let Some(k) = open.pop() {
            if k > PAST && live.insert(k) {
                open.extend([self.nodes[k].yes, self.nodes[k].no]);
            }
        }
        let mut nodes: BTreeMap<usize, (Node, u8)> = live.iter().map(|&k| (k, (self.nodes[k].clone(), 0))).collect();
        // 1: an `||` of parts, 2: an `&&` of parts
        let wrap = |t: &str, kind: u8, want: u8| if kind != 0 && kind != want { format!("({t})") } else { t.to_string() };
        let single = |t: String| if parts(&t, "?").len() > 1 || parts(&t, "||").len() > 1 { format!("({t})") } else { t };
        'merge: while nodes.len() > 1 {
            let mut parents: HashMap<usize, usize> = HashMap::new();
            for (n, _) in nodes.values() {
                *parents.entry(n.yes).or_default() += 1;
                *parents.entry(n.no).or_default() += 1;
            }
            // the innermost pair first: `a && (b || c)` before what stands in front of it
            let keys: Vec<usize> = nodes.keys().copied().collect();
            for &a in &keys {
                let (first, kind) = nodes[&a].clone();
                for (b, x, on_yes) in [(first.yes, first.no, true), (first.no, first.yes, false)] {
                    if b <= PAST || b == root || parents.get(&b) != Some(&1) {
                        continue;
                    }
                    let (second, other) = nodes[&b].clone();
                    // both leave for `x`: on the first's other side, and on one side of the second
                    let (and, yes, no) = if second.no == x {
                        (true, second.yes, x)
                    } else if second.yes == x {
                        (false, x, second.no)
                    } else {
                        continue;
                    };
                    let want = if and { 2 } else { 1 };
                    let plain = on_yes == and;
                    let left = if plain { wrap(&if kind == 0 { single(first.test.clone()) } else { first.test.clone() }, kind, want) } else { not(&first.test) };
                    let right = wrap(&if other == 0 { single(second.test.clone()) } else { second.test.clone() }, other, want);
                    let test = format!("{left} {} {right}", if and { "&&" } else { "||" });
                    if test.len() > MAX_CONDITION {
                        return None;
                    }
                    nodes.remove(&b);
                    nodes.insert(a, (Node { test, yes, no }, want));
                    continue 'merge;
                }
            }
            return None;
        }
        let (last, _) = nodes.values().next()?.clone();
        match (last.yes, last.no) {
            (BODY, PAST) => Some(last.test),
            (PAST, BODY) => Some(not(&last.test)),
            _ => None,
        }
    }
}

/// The plain locals and parameters whose address is never taken, with their types.
pub(super) fn types(clean: &[char], opening: usize, end: usize) -> HashMap<String, String> {
    let body = slice(clean, opening, end);
    let mut out: HashMap<String, String> = HashMap::new();
    let mut twice: BTreeSet<String> = BTreeSet::new();
    let decl = re(&format!(r"(?<=[;{{}}])\s*((?:unsigned\s+|signed\s+|struct\s+)?{IDENT}(?:\s*\*+\s*|\s+))({IDENT})\s*(?=[;=])"));
    for m in decl.find_all(body) {
        let ty = st(&body[m[2].unwrap()..m[3].unwrap()]).split_whitespace().collect::<Vec<_>>().join(" ");
        let name = st(&body[m[4].unwrap()..m[5].unwrap()]);
        if matches!(ty.as_str(), "return" | "goto" | "else" | "case") {
            continue;
        }
        if out.insert(name.clone(), ty).is_some() {
            twice.insert(name);
        }
    }
    out.retain(|n, t| !twice.contains(n) && !t.contains("volatile") && !address_taken(body, &cs(n)));
    out
}

/// `value` written at the body's one read of `name`, when only plain locals are set before it.
fn placed(text: &str, name: &str, value: &str, types: &HashMap<String, String>) -> Option<String> {
    let t = cs(text);
    let hits = re(&format!(r"(?<![\w.>]){name}\b")).find_all(&t);
    let [m] = hits.as_slice() else { return None };
    let before = st(&t[..m[0]?]);
    let done = before.rfind(';').map_or("", |i| &before[..i + 1]);
    let set: Vec<String> = done.split_terminator(';').map(|x| cs(x.trim())).map(|x| re(&format!(r"({IDENT})\s*=(?!=)[^=]*\Z")).match_at(&x, 0).map_or(String::new(), |m| st(&x[m[2].unwrap()..m[3].unwrap()]))).collect();
    let inputs = cs(value);
    let used = |n: &String| re(&format!(r"(?<![\w.>]){n}\b")).search(&inputs, 0).is_some();
    if has_call(done) || done.contains(['{', '}']) || set.iter().any(|n| !types.contains_key(n) || used(n)) || re(r"\b(?:for|while|do)\b").search(&cs(&before), 0).is_some() {
        return None;
    }
    Some(format!("{before}{}{}", grouped(value), st(&t[m[1]?..])))
}

pub(super) fn read_in(text: &[char], name: &str) -> bool {
    let word = re(&format!(r"(?<![\w.>]){name}\b"));
    let store = re(r"\s*=(?!=)");
    let declared = re(r"(?:^|[;{}])\s*(?!return\b)(?:\w+\s+)*\w+(?:\s+|\s*\*+\s*)\Z");
    word.find_all(text).iter().any(|m| {
        let (a, b) = (m[0].unwrap(), m[1].unwrap());
        store.match_at(&text[b..], 0).is_none() && declared.search(&text[a.saturating_sub(80)..a], 0).is_none()
    })
}

fn rewrite(source: &[char], clean: &[char], end: usize, opening: usize, arena: &Arena, trails: &[Vec<TI>], types: &HashMap<String, String>, root: usize) -> Option<Text> {
    let sts = &arena.sts;
    let ti = *trails[root].last()?;
    let items = &arena.lists[ti.list];
    // `if`s in front that jump into this one are the ladder's first part
    let jumps_in = |s: usize| arena.walked(&[s]).iter().any(|&(g, _)| sts[g].kind == "goto" && arena.labels(&[root]).iter().any(|&l| sts[g].target.as_deref() == Some(arena.name(l))));
    let top_at = (0..ti.idx).find(|&i| jumps_in(items[i])).unwrap_or(ti.idx);
    if items[top_at..ti.idx].iter().any(|&s| sts[s].kind != "if") {
        return None;
    }
    let inside: Vec<usize> = arena.walked(&items[top_at..=ti.idx]).into_iter().filter(|&(_, l)| !l).map(|x| x.0).collect();
    let labels: Vec<usize> = inside.iter().copied().filter(|&s| sts[s].kind == "label").collect();
    // every jump to a label in the ladder comes from the ladder
    let mut jumped = vec![];
    for &l in &labels {
        let jumps: Vec<usize> = (0..sts.len()).filter(|&s| sts[s].kind == "goto" && sts[s].target.as_deref() == Some(arena.name(l))).collect();
        if jumps.iter().any(|&g| sts[g].start < sts[items[top_at]].start || sts[g].start >= sts[root].end) {
            return None;
        }
        // a jump back is a loop, not a way into the body
        if jumps.iter().any(|&g| sts[g].start > sts[l].start) {
            return None;
        }
        if !jumps.is_empty() {
            jumped.push(l);
        }
    }
    // the plain copies just in front are read through too when only the ladder reads them
    let mut first = top_at;
    while first > 0 && sts[items[first - 1]].kind == "simple" {
        let text = st(slice(clean, sts[items[first - 1]].start, sts[items[first - 1]].end));
        let Some(m) = re(&format!(r"({IDENT})\s*=(?!=)[^;]*;\Z")).match_at(&cs(&text), 0) else { break };
        let name = st(&cs(&text)[m[2]?..m[3]?]);
        let from = sts[items[first - 1]].start;
        let elsewhere = [slice(clean, opening, from), slice(clean, sts[root].end, end)].concat();
        // one the ladder doesn't set again is the source's own
        let again = re(&format!(r"(?<![\w.>]){name}\s*(?:<<|>>|[-+*/%&|^])?=(?!=)")).search(slice(clean, sts[items[top_at]].start, sts[root].end), 0).is_some();
        if !again || !types.contains_key(&name) || has_call(&text) || read_in(&elsewhere, &name) {
            break;
        }
        first -= 1;
    }
    for &l in jumped.iter().rev() {
        let at = *trails[l].last()?;
        let list = &arena.lists[at.list];
        let start = (at.idx + 1..list.len()).find(|&i| sts[list[i]].kind != "label")?;
        let body = list[start];
        if sts[body].kind == "simple" && re(&format!(r"\s*{IDENT}\s+\**{IDENT}\s*[;=]")).match_at(&clean[sts[body].start..], 0).is_some() && !clean[sts[body].start..].starts_with(&cs("return")) {
            continue;
        }
        let run = &list[start..];
        if !arena.labels(run).iter().all(|b| !jumped.contains(b) || {
            let name = sts[*b].name.clone();
            (0..sts.len()).filter(|&g| sts[g].kind == "goto" && sts[g].target == name).all(|g| sts[g].start >= sts[body].start)
        }) {
            continue;
        }
        let mut ladder = Ladder { clean, arena, trails, types, body, root, start: sts[items[top_at]].start, nodes: vec![Node { test: String::new(), yes: 0, no: 0 }, Node { test: String::new(), yes: 0, no: 0 }], steps: 0, at_body: None, past: vec![] };
        let mut env = Env::new();
        if items[first..top_at].iter().any(|&s| ladder.assign(ladder.code(s).trim().trim_end_matches(';'), &mut env).is_none()) {
            continue;
        }
        let Some(top) = ladder.from(&trails[items[top_at]], env) else { continue };
        let Some(at_body) = ladder.at_body.clone() else { continue };
        if top <= PAST {
            continue;
        }
        // values something later reads
        let body_text = slice(clean, sts[body].start, sts[*run.last()?].end);
        let mut text = st(slice(source, sts[body].start, sts[*run.last()?].end));
        let outside = [slice(clean, opening, sts[items[first]].start), slice(clean, sts[root].end, end)].concat();
        let names: BTreeSet<String> = ladder.past.iter().chain([&at_body]).flat_map(|e| e.keys().cloned()).collect();
        let (mut before, mut head) = (vec![], vec![]);
        let mut fine = true;
        for n in names {
            let later = read_in(&outside, &n);
            let here = read_in(body_text, &n);
            if !later && !here {
                continue;
            }
            let value = at_body.get(&n).cloned().unwrap_or_default();
            if later {
                fine &= !ladder.past.is_empty() && ladder.past.iter().all(|e| e.get(&n) == ladder.past[0].get(&n));
                let Some(gone) = ladder.past[0].get(&n) else { fine = false; break };
                let set_first = re(&format!(r"\s*{n}\s*=(?!=)")).match_at(body_text, 0).is_some();
                fine &= set_first || *gone == value;
                before.push(format!("{n} = {gone};"));
            } else {
                fine &= !value.is_empty();
                if let Some(t) = placed(&text, &n, &value, types) {
                    text = t;
                    continue;
                }
                head.push(format!("{n} = {value};"));
            }
        }
        if !fine {
            continue;
        }
        let pad = st(&indent_of(source, sts[items[first]].start));
        let inner = format!("{pad}    ");
        let old = st(&indent_of(source, sts[body].start));
        let mut lines: Vec<String> = head.iter().map(|h| format!("{inner}{h}")).collect();
        for (i, l) in text.lines().enumerate() {
            lines.push(if i == 0 { format!("{inner}{l}") } else if l.trim().is_empty() { String::new() } else { format!("{inner}{}", l.strip_prefix(old.as_str()).unwrap_or(l.trim_start())) });
        }
        let body_lines = lines.join("\n");
        let written = |c: &str, pad: &str| format!("if ({c}) {{\n{body_lines}\n{pad}}}");
        let mut out = String::new();
        for b in &before {
            out.push_str(&format!("{b}\n{pad}"));
        }
        if let Some(c) = ladder.condition(top) {
            out.push_str(&written(&c, &pad));
        } else {
            // two halves that test different values
            let node = ladder.nodes[top].clone();
            let (Some(a), Some(b)) = (ladder.condition(node.yes), ladder.condition(node.no)) else { continue };
            if run.len() > 3 || !arena.labels(run).is_empty() {
                continue;
            }
            let half = |c: &str| {
                let sets: String = before.iter().map(|x| format!("{inner}{x}\n")).collect();
                let deeper: String = body_lines.lines().map(|l| format!("    {l}\n")).collect();
                format!("{sets}{inner}if ({c}) {{\n{deeper}{inner}}}\n")
            };
            out = format!("if ({}) {{\n{}{pad}}} else {{\n{}{pad}}}", node.test, half(&a), half(&b));
        }
        let edits: Vec<Edit> = vec![(sts[items[first]].start, sts[root].end, cs(&out))];
        return Some(edit(source, &edits));
    }
    None
}

fn once(source: &[char], name: &[char], skip: usize) -> Option<Text> {
    let part = view(source, name)?;
    let end = close(&part.clean, part.opening, '{', '}')?;
    let body = slice(&part.clean, part.opening, end);
    if re(r"\bgoto\b").search(body, 0).is_none() || re(r"\b(?:asm|__asm__|setjmp)\b").search(body, 0).is_some() {
        return None;
    }
    let mut arena = Arena::empty();
    let top = arena.parse(&part.clean, part.opening + 1, end - 1).ok()?;
    let mut found = vec![];
    paths(&arena, top, &[], &mut found);
    let mut trails = vec![vec![]; arena.sts.len()];
    for (s, trail) in found {
        trails[s] = trail;
    }
    let types = types(&part.clean, part.opening, end);
    let mut roots: Vec<usize> = (0..arena.sts.len()).filter(|&s| arena.sts[s].kind == "if" && !arena.labels(&[s]).is_empty()).collect();
    // the widest ladder first: an inner one is part of it
    roots.sort_by_key(|&s| (arena.sts[s].start, std::cmp::Reverse(arena.sts[s].end)));
    roots.into_iter().filter_map(|s| rewrite(source, &part.clean, end, part.opening, &arena, &trails, &types, s)).nth(skip)
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(&'static str, Text)> {
    let mut out: Vec<Text> = vec![];
    // every ladder, then each alone
    let mut all: Option<Text> = None;
    for _ in 0..LIMIT {
        match once(all.as_deref().unwrap_or(source), name, 0) {
            Some(t) => all = Some(t),
            None => break,
        }
    }
    out.extend(all);
    for k in 0..LIMIT {
        match once(source, name, k) {
            Some(t) if !out.contains(&t) => out.push(t),
            Some(_) => {}
            None => break,
        }
    }
    out.into_iter().map(|t| (FAMILY, t)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "pure_ladder_one_condition.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, x)| tuple(&[s(&cs(f)), s(x)])))
        }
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
    fn a_ladder_with_copies_on_its_paths_is_one_or() {
        let src = "extern int A[], B[], C[], D[];\nvoid g(int);\nvoid f(int i, int k) {\n    s32 v;\n    s32 w;\n\n    v = i << 16;\n    if (A[k] == 0) {\n        w = v >> 13;\n        if (B[k] == 0) {\n            if ((D[k] != 0) || (C[k] != 0)) {\n                v = i;\n                v <<= 16;\n                goto block_6;\n            }\n        } else {\n            goto block_7;\n        }\n    } else {\nblock_6:\n        w = v >> 13;\nblock_7:\n        g(w + k);\n    }\n    g(0);\n}\n";
        let out = run(src);
        assert!(
            out[0].contains("    if (A[k] != 0 || B[k] != 0 || D[k] != 0 || C[k] != 0) {\n        g(((i << 16) >> 13) + k);\n    }\n    g(0);\n"),
            "{}", out[0]
        );
        assert!(!out[0].contains("block_") && !out[0].contains("v = i"), "{}", out[0]);
    }

    #[test]
    fn a_comma_chain_and_jumps_into_the_else_are_guards_of_the_body() {
        let src = "extern int A[], B[];\nvoid g(int);\nvoid f(int c, int a, int q) {\n    s32 v;\n\n    if ((c != a) && ((v = c < a, (((q != 0) & (c < a)) == 0)) || (v = c < a, (A[c] != a)))) {\n        if ((q == 0) & v) {\n            if (B[c] == a) {\n                if (B[a] != 3) {\n                    goto block_9;\n                }\n            } else {\n                goto block_9;\n            }\n        } else {\nblock_9:\n            g(c);\n        }\n    }\n}\n";
        let out = run(src);
        assert!(out[0].contains("if (c != a && ("), "{}", out[0]);
        assert!(out[0].contains("((q == 0) & (c < a)) == 0"), "{}", out[0]);
        assert!(out[0].contains("{\n        g(c);\n    }\n}\n") && !out[0].contains("goto"), "{}", out[0]);
    }

    #[test]
    fn a_path_with_an_effect_or_a_value_read_later_is_left_alone() {
        let call = "void g(int);\nvoid f(int a, int b) {\n    if (a == 0) {\n        g(1);\n        if (b == 0) {\n            goto block_2;\n        }\n    } else {\nblock_2:\n        g(2);\n    }\n}\n";
        assert!(run(call).is_empty(), "{:?}", run(call));
        let later = "void g(int);\nvoid f(int a, int b) {\n    s32 v;\n    if (a == 0) {\n        v = 1;\n        if (b == 0) {\n            v = 2;\n            goto block_2;\n        }\n    } else {\n        v = 3;\nblock_2:\n        g(2);\n    }\n    g(v);\n}\n";
        assert!(run(later).is_empty(), "{:?}", run(later));
    }

    #[test]
    fn a_goto_loop_under_an_if_is_no_ladder() {
        let src = "void g(int);\nvoid f(int a, int b) {\n    s32 v;\n    if (a != 0) {\n        v = 0;\nloop_1:\n        g(v);\n        v += 1;\n        if (v != b) {\n            goto loop_1;\n        }\n    }\n}\n";
        assert!(run(src).is_empty(), "{:?}", run(src));
    }

    #[test]
    fn two_halves_that_test_different_constants_get_a_condition_each() {
        let src = "extern int S, A, B, C;\nvoid g(int);\nvoid f(int k) {\n    s32 r;\n    s32 v;\n    s32 w;\n\n    if (k >= 3) {\n        r = 0;\n        if (S == 0) {\n            if (A < B) {\n                v = C == B;\n                w = k ^ 4;\n                goto block_35;\n            }\n            goto block_41;\n        }\n        goto block_37;\n    }\n    if (S != 5) {\n        r = 0;\n        if (S == 0) {\n            v = C == B;\n            w = k ^ 2;\nblock_35:\n            if (!(v & (w == 0))) {\n                goto block_37;\n            }\n            goto block_41;\n        }\nblock_37:\n        if (S == 2) {\n            goto block_41;\n        }\n    } else {\nblock_41:\n        r = 1;\n    }\n    g(r);\n}\n";
        let out = run(src);
        let text = &out[0];
        assert!(text.contains("    if (k >= 3) {\n        r = 0;\n        if (") && text.contains("k ^ 4") && text.contains("k ^ 2"), "{text}");
        assert_eq!(text.matches("r = 1;").count(), 2, "{text}");
        assert!(!text.contains("goto"), "{text}");
    }
}
