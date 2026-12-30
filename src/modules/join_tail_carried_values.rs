//! Rust-only repair: a tail that several paths share, copied to the end of every path with the values that path carries
//! written in it.
//!
//! ```text
//! if (a) {                              if (a) {
//!     x = p->f; n = 3;                      g(p->f, 3);
//!     goto L;                               h(p);
//! }                                         return;
//! if (b) {                     ->       }
//!     x = q; n = 4;                     if (b) {
//! L:                                        g(q, 4);
//!     g(x, n);                          }
//! }                                     h(p);
//! h(p);
//! ```
//!
//! GCC's cross-jumping (jump2, after register allocation) merges tails the source wrote once per path, and m2c prints the
//! merged code: locals set on each path, then one labelled or joined run that reads them. While the tail is shared the
//! carriers are one pseudo each with every path's life; written per path they are gone or live for one path only.
//!
//! What is copied: the run after a label (`goto L;` sites) or after an `if`/`else` (its arms), up to its first
//! `goto`/`return`/`break` or the end of its block. Where the run goes on afterwards is worked out from the statement tree
//! (nothing, `break;`, `continue;`, `return;`, a `goto` to a label that is there or a new one), so a label nested in
//! another arm, or a run that falls out of several blocks, is fine. A carrier's value replaces its reads when it is a
//! constant, an address or an unchanged local, or when it is read once with nothing in between that could change it;
//! otherwise its assignment stays.
//!
//! A labelled tail too long to copy (over `MAX_RUN` statements) gives each path only its first statements, up to the last of
//! `MAX_HEAD` that reads a value the paths carry, and the paths meet again behind them: three switch arms that each stored
//! a member and went on to a screen's drawing in common (GCC 3.0 -mthumb -Os, 15 -> 0).
//!
//! The existing tail families copy without the values (`goto_arm_tail_inline`, `block_tail_into_if_arms`,
//! `mid_label_run_copy`), take constants alone (`carrier_tail_copy`) or one call with one argument
//! (`goto_selector_call_split`). Children: every shared tail at once, repeated until none is left; every label's; every
//! `if`'s; then each label and each `if` alone.
use std::collections::BTreeSet;

use super::goto_structure_repairs::{indent_of, paths, Arena, TI};
use super::integer_repair_support::{address_taken, edit, view, IDENT};
use super::pattern_repairs::{re, slice, Edit};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "join_tail_carried_values",
    families: &["join_tail_carried_values"],
    needs: &["source", "name"],
    order: 1004,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;

const FAMILY: &str = "join_tail_carried_values";
/// The labels this module makes, `join_1`: left as they are by the child that writes out m2c's own.
const MADE: &str = "join_";
const LIMIT: usize = 12;
const MAX_RUN: usize = 14;
const MAX_RUN_CHARS: usize = 1200;
const MAX_HEAD: usize = 4;
const MAX_ROUNDS: usize = 40;

/// Where control goes: a statement, the back of a loop, or the function's end.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Point {
    At(usize),
    Loop(usize),
    End,
}

struct Fun<'a> {
    /// `locals`, read once: every join of every statement asks for them
    locals: std::cell::OnceCell<Vec<Local>>,
    source: &'a [char],
    clean: &'a [char],
    opening: usize,
    end: usize,
    arena: Arena,
    trails: Vec<Vec<TI>>,
    is_void: bool,
    /// write the locals of a path that ends the function at their one read too
    fold: bool,
}

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn declaration(text: &[char]) -> bool {
    re(r"\s*(?!return\b|goto\b|else\b)[A-Za-z_]\w*(?:\s+|\s*\*+\s*)(?:\*\s*|[A-Za-z_]\w*\s+)*[A-Za-z_]\w*\s*[;=,\[]").match_at(text, 0).is_some()
}

impl<'a> Fun<'a> {
    fn kind(&self, s: usize) -> &'static str {
        self.arena.sts[s].kind
    }

    fn code(&self, s: usize) -> &[char] {
        slice(self.clean, self.arena.sts[s].start, self.arena.sts[s].end)
    }

    fn is_return(&self, s: usize) -> bool {
        self.kind(s) == "simple" && re(r"return\b").match_at(self.code(s), 0).is_some()
    }

    /// The first statement that runs after the one at the end of `trail` is done.
    fn after(&self, trail: &[TI]) -> Point {
        for d in (0..trail.len()).rev() {
            let ti = trail[d];
            if let Some(&s) = self.arena.lists[ti.list][ti.idx + 1..].iter().find(|&&s| !matches!(self.kind(s), "label" | "case")) {
                return Point::At(s);
            }
            if let Some(o) = d.checked_sub(1).and_then(|p| trail[p].owner) {
                if matches!(self.kind(o), "do" | "while" | "for") {
                    return Point::Loop(o);
                }
            }
        }
        Point::End
    }

    /// The loop or switch a `break;` at `trail` leaves; with `loops`, the loop a `continue;` goes on with.
    fn breakable(&self, trail: &[TI], loops: bool) -> Option<usize> {
        trail.iter().rev().filter_map(|ti| ti.owner).find(|&o| {
            matches!(self.kind(o), "do" | "while" | "for") || (!loops && self.kind(o) == "switch")
        })
    }

    fn label(&self, name: &[char]) -> Option<usize> {
        (0..self.arena.sts.len()).find(|&s| self.kind(s) == "label" && self.arena.name(s) == name)
    }

    /// `point` with the jumps standing there followed.
    fn resolve(&self, point: Point) -> Point {
        let mut point = point;
        for _ in 0..12 {
            let Point::At(s) = point else { return point };
            point = match self.kind(s) {
                "goto" => match self.arena.sts[s].target.as_deref().and_then(|t| self.label(t)) {
                    Some(l) => self.after(&self.trails[l]),
                    None => return point,
                },
                "jump" => {
                    let goes_on = self.code(s).starts_with(&cs("continue"));
                    match self.breakable(&self.trails[s], goes_on) {
                        Some(o) if goes_on => Point::Loop(o),
                        Some(o) => self.after(&self.trails[o]),
                        None => return point,
                    }
                }
                _ => return point,
            };
        }
        point
    }

    /// What to write at the end of `site` so that `point` runs next: the text, and the statement that needs a new label.
    fn exit(&self, point: Point, site: &[TI]) -> Option<(Text, Option<usize>)> {
        let to = self.resolve(point);
        if to == self.resolve(self.after(site)) {
            return Some((vec![], None));
        }
        if let Some(o) = self.breakable(site, false) {
            if self.resolve(self.after(&self.trails[o])) == to {
                return Some((cs("break;"), None));
            }
        }
        match to {
            Point::End if self.is_void => Some((cs("return;"), None)),
            Point::End => None,
            Point::Loop(o) if self.breakable(site, true) == Some(o) => Some((cs("continue;"), None)),
            Point::Loop(_) => None,
            Point::At(s) => {
                let ti = *self.trails[s].last()?;
                let near = self.arena.lists[ti.list][..ti.idx].iter().rev().take_while(|&&l| matches!(self.kind(l), "label" | "case")).find(|&&l| self.kind(l) == "label");
                Some(match near {
                    Some(&l) => ([&cs("goto ")[..], self.arena.name(l), &[';']].concat(), None),
                    None => (vec![], Some(s)),
                })
            }
        }
    }

    /// The names declared in the blocks around `s`, the function's own block left out.
    fn block_names(&self, s: usize) -> BTreeSet<(usize, String)> {
        let mut out = BTreeSet::new();
        for ti in self.trails[s].iter().skip(1) {
            for &d in &self.arena.lists[ti.list] {
                if self.kind(d) == "simple" && declaration(self.code(d)) {
                    for m in re(IDENT).find_all(self.code(d)) {
                        out.insert((ti.list, st(&self.code(d)[m[0].unwrap()..m[1].unwrap()])));
                    }
                }
            }
        }
        out
    }

    /// `s`'s text without the labels inside it (the original keeps them).
    fn copy_of(&self, s: usize) -> Text {
        let (from, to) = (self.arena.sts[s].start, self.arena.sts[s].end);
        let edits: Vec<Edit> = self
            .arena
            .labels(&[s])
            .into_iter()
            .map(|l| {
                let colon = (self.arena.sts[l].start..to).find(|&i| self.clean[i] == ':').unwrap_or(to - 1);
                (self.arena.sts[l].start - from, (colon + 1).max(self.arena.sts[l].end) - from, vec![])
            })
            .collect();
        edit(slice(self.source, from, to), &edits)
    }
}

fn parse<'a>(source: &'a [char], clean: &'a [char], opening: usize, end: usize, name: &[char], fold: bool) -> Option<Fun<'a>> {
    let end = super::pattern_repairs::close(clean, opening, '{', '}').filter(|&e| e <= end)?;
    let body = slice(clean, opening, end);
    if re(r"\b(?:asm|__asm__|setjmp|__repair_line)\b|\\").search(body, 0).is_some() {
        return None;
    }
    let mut arena = Arena::empty();
    let Ok(top) = arena.parse(clean, opening + 1, end - 1) else { return None };
    let mut found = vec![];
    paths(&arena, top, &[], &mut found);
    let mut trails = vec![vec![]; arena.sts.len()];
    for (s, trail) in found {
        trails[s] = trail;
    }
    let names: Vec<String> = (0..arena.sts.len()).filter(|&s| arena.sts[s].kind == "label").map(|s| st(arena.name(s))).collect();
    if names.iter().collect::<BTreeSet<_>>().len() != names.len() {
        return None;
    }
    let is_void = re(&format!(r"\bvoid\s+{}\s*\([^{{}};]*\)\s*\Z", st(&super::escape(name)))).search(&clean[..opening], 0).is_some();
    Some(Fun { locals: Default::default(), source, clean, opening, end, arena, trails, is_void, fold })
}

struct Run {
    stmts: Vec<usize>,
    /// where control goes on after it; `None` when it ends in a `return`
    next: Option<Point>,
}

/// The statements from `idx` on in `list` that one entry runs, up to a jump, a `case` or the block's end. `through`:
/// labels in the way are passed (the copy leaves them out), otherwise the run stops there.
fn run_from(f: &Fun, list: usize, idx: usize, trail: &[TI], through: bool) -> Option<Run> {
    let items = &f.arena.lists[list];
    let mut stmts = vec![];
    let mut size = 0;
    let at = |i: usize| -> Vec<TI> {
        let mut t = trail.to_vec();
        *t.last_mut().unwrap() = TI { list, idx: i, owner: None };
        t
    };
    for i in idx..items.len() {
        let s = items[i];
        match f.kind(s) {
            "label" if through => continue,
            "goto" | "jump" => return Some(Run { stmts, next: Some(Point::At(s)) }),
            "label" | "case" => return Some(Run { stmts, next: Some(f.after(&at(i))) }),
            _ => {}
        }
        if f.kind(s) == "simple" && declaration(f.code(s)) {
            return None;
        }
        size += f.code(s).len();
        stmts.push(s);
        if stmts.len() > MAX_RUN || size > MAX_RUN_CHARS {
            return None;
        }
        if f.is_return(s) {
            return Some(Run { stmts, next: None });
        }
    }
    Some(Run { stmts, next: Some(f.after(&at(items.len() - 1))) })
}

/// The first statements of the tail behind `label` that read what every jump to it sets just before, and the way on to the
/// rest of it. `None` when they read nothing carried, or nothing follows them.
fn head_from(f: &Fun, label: usize, jumps: &[usize]) -> Option<Run> {
    let at = *f.trails[label].last()?;
    let items = &f.arena.lists[at.list][at.idx + 1..];
    let set_by = |g: usize| -> Vec<usize> {
        f.trails[g].last().map_or(vec![], |ti| before(f, ti.list, ti.idx))
    };
    let carried: Vec<String> = locals(f)
        .into_iter()
        .map(|x| x.0)
        .filter(|n| jumps.iter().all(|&g| set_by(g).iter().any(|&s| assigned(&st(f.code(s)), n).is_some())))
        .collect();
    let plain = items.iter().take_while(|&&s| f.kind(s) == "simple" && !f.is_return(s) && !declaration(f.code(s))).count();
    let last = items[..plain.min(MAX_HEAD)].iter().rposition(|&s| carried.iter().any(|n| word(n).search(f.code(s), 0).is_some()))?;
    let rest = *items.get(last + 1)?;
    if matches!(f.kind(rest), "goto" | "jump" | "case" | "label") {
        return None;
    }
    Some(Run { stmts: items[..=last].to_vec(), next: Some(Point::At(rest)) })
}

/// A path's end: the statements just before it that run straight into it, and the text it replaces.
struct Entry {
    before: Vec<usize>,
    from: usize,
    to: usize,
    trail: Vec<TI>,
    indent: Text,
    /// the `goto` is an arm without braces
    bare: bool,
}

/// The plain statements that run straight into position `idx` of `list`.
fn before(f: &Fun, list: usize, idx: usize) -> Vec<usize> {
    let mut out: Vec<usize> = f.arena.lists[list][..idx]
        .iter()
        .rev()
        .take_while(|&&s| f.kind(s) == "simple" && !f.is_return(s) && !declaration(f.code(s)))
        .copied()
        .collect();
    out.reverse();
    out
}

fn word(name: &str) -> crate::pyre::Regex {
    re(&format!(r"(?<![\w.>]){name}\b(?!\s*:(?!:))"))
}

/// A local or parameter: its name, its type and where it is declared.
type Local = (String, String, Option<(usize, usize)>);

/// The integer, float and pointer locals and parameters whose address is never taken, with their type (`*` included).
fn locals(f: &Fun) -> Vec<Local> {
    f.locals.get_or_init(|| read_locals(f)).clone()
}

fn read_locals(f: &Fun) -> Vec<Local> {
    let body = slice(f.clean, f.opening, f.end);
    let mut out: Vec<(String, String, Option<(usize, usize)>)> = vec![];
    let decl = re(&format!(r"(?:(?<=[;{{}}])|(?<=\n))\s*((?:unsigned\s+|signed\s+|struct\s+)?{IDENT}(?:\s*\*+\s*|\s+))({IDENT})\s*;"));
    for m in decl.find_all(body) {
        let (a, b) = (m[2].unwrap(), m[3].unwrap());
        let ty = st(&body[a..b]);
        if !re(r"\s*(?:return|goto|else|case)\b").match_at(&cs(&ty), 0).is_some() {
            out.push((st(&body[m[4].unwrap()..m[5].unwrap()]), ty.trim().to_string(), Some((f.opening + a, f.opening + m[1].unwrap()))));
        }
    }
    let head = (0..f.opening).rev().find(|&i| matches!(f.clean[i], ';' | '}' | '#')).map_or(0, |i| i + 1);
    for m in re(&format!(r"({IDENT}(?:\s*\*+\s*|\s+))({IDENT})\s*(?=[,)])")).find_all(&f.clean[head..f.opening]) {
        let t = &f.clean[head..f.opening];
        out.push((st(&t[m[4].unwrap()..m[5].unwrap()]), st(&t[m[2].unwrap()..m[3].unwrap()]).trim().to_string(), None));
    }
    let mut names: std::collections::HashMap<String, usize> = Default::default();
    for x in &out {
        *names.entry(x.0.clone()).or_insert(0) += 1;
    }
    let amp = super::integer_repair_support::words(body);
    out.retain(|(n, t, _)| {
        let name = cs(n);
        names[n] == 1 && !t.contains("volatile") && !(amp.after_amp(&name) && address_taken(body, &name))
    });
    out
}

const LITERAL: &str = r"-?\s*(?:0[xX][0-9a-fA-F]+[uUlL]*|\d+\.\d*(?:[eE][-+]?\d+)?[fF]?|\d+[uUlL]*)";

/// A value that costs nothing to write again: a constant, an address, an unchanged local; casts allowed.
fn cheap(value: &str, known: &BTreeSet<String>) -> bool {
    let bare = st(&super::csource::sub(&re(r"^\s*(?:\(\s*\w+\s*\**\s*\)\s*)+"), &cs(value), &[]));
    let t = cs(bare.trim());
    re(&format!(r"(?:{LITERAL}|NULL|(?&)\s*{IDENT})\Z")).match_at(&t, 0).is_some() || known.contains(bare.trim())
}

fn written(text: &[char], name: &str) -> bool {
    re(&format!(r"(?<![\w.>]){name}\s*(?:=(?!=)|[-+*/%&|^]=|<<=|>>=|\+\+|--)|(?:\+\+|--)\s*{name}\b")).search(text, 0).is_some()
}

fn names_in(text: &str) -> Vec<String> {
    let t = cs(text);
    re(&format!(r"(?<![\w.>]){IDENT}")).find_all(&t).iter().map(|m| st(&t[m[0].unwrap()..m[1].unwrap()])).collect()
}

fn has_call(text: &str) -> bool {
    let t = cs(text);
    re(&format!(r"\b(?!if\b|while\b|for\b|switch\b|return\b|sizeof\b|M2C_\w+)({IDENT})\s*\(")).search(&t, 0).is_some()
}

/// `text` stores to something other than a plain local.
fn stores_memory(text: &str, own: &BTreeSet<String>) -> bool {
    let t = cs(text);
    for m in re(r"(?<![=!<>])=(?!=)|\+\+|--").find_all(&t) {
        let left = st(&t[..m[0].unwrap()]);
        let left = left.trim_end_matches(['+', '-', '*', '/', '%', '&', '|', '^', '<', '>', ' ']).trim();
        if !own.contains(left) {
            return true;
        }
    }
    false
}

/// `value` put in place of every read of `name` in `text`.
fn put(text: &str, name: &str, value: &str) -> String {
    let t = cs(text);
    let v = value.trim();
    let atom = re(&format!(r"(?:{LITERAL}|&?\s*{IDENT}|{IDENT}\s*\([^()]*\))\Z")).match_at(&cs(v), 0).is_some() && !v.starts_with('-');
    let edits: Vec<Edit> = word(name)
        .find_all(&t)
        .iter()
        .map(|m| {
            let (a, b) = (m[0].unwrap(), m[1].unwrap());
            let left = t[..a].iter().rev().find(|c| !c.is_whitespace());
            let right = t[b..].iter().find(|c| !c.is_whitespace());
            let whole = matches!(left, Some('(' | ',' | '=')) && matches!(right, Some(')' | ',' | ';')) || (st(&t[..a]).trim() == "return" && right == Some(&';'));
            (a, b, cs(&if atom || whole { v.to_string() } else { format!("({v})") }))
        })
        .collect();
    st(&edit(&t, &edits))
}

struct Item {
    text: String,
    /// a plain statement (or the `if (...)` test of one)
    simple: bool,
}

/// The value `v = E;` assigns, when `text` is such a statement.
fn assigned(text: &str, name: &str) -> Option<String> {
    let t = cs(text.trim());
    let m = re(&format!(r"{name}\s*=(?!=)\s*")).match_at(&t, 0)?;
    let value = st(&t[m[1].unwrap()..]);
    let value = value.trim().strip_suffix(';')?.trim().to_string();
    (!value.is_empty() && !stores_memory(&value, &BTreeSet::new())).then_some(value)
}

/// Write the value `items[k]` stores to `name` at its reads up to `stop`, and drop the store. `false`: it can't move.
fn place(items: &mut Vec<Item>, k: usize, stop: usize, name: &str, ty: &str, own: &BTreeSet<String>) -> bool {
    let Some(mut value) = assigned(&items[k].text, name) else { return false };
    let read = word(name);
    // `i = 59 - i;` can move to the one later read of `i`: with the statement gone, `i` there is still the value it read
    let own_input = read.search(&cs(&value), 0).is_some();
    let literal = re(&format!(r"{LITERAL}\Z")).match_at(&cs(&value), 0).is_some();
    if ty.starts_with('f') && literal && !value.contains('.') {
        if value.starts_with("0x") || value.trim_start_matches('-').len() > 6 {
            return false;
        }
        value = format!("{value}.0{}", if ty == "f32" || ty == "float" { "f" } else { "" });
    }
    let narrow = matches!(ty, "u8" | "s8" | "u16" | "s16" | "char" | "short" | "unsigned char" | "unsigned short");
    let inputs = names_in(&value);
    // what the items read of it; a later store's own left side is no read
    let left = |i: usize| if i + 1 == stop && assigned(&items[i].text, name).is_some() { 1 } else { 0 };
    let uses = |i: usize| read.find_all(&cs(&items[i].text)).len() - left(i);
    let reads: Vec<usize> = (k + 1..stop).filter(|&i| uses(i) > 0).collect();
    let Some(&last) = reads.last() else { return false };
    if left(last) > 0 || items[k + 1..last].iter().any(|i| inputs.iter().any(|n| written(&cs(&i.text), n))) {
        return false;
    }
    if own_input && (reads.len() != 1 || uses(last) != 1) {
        return false;
    }
    if !cheap(&value, own) {
        if reads.len() != 1 || uses(last) != 1 {
            return false;
        }
        let calls = has_call(&value);
        let memory = calls || value.contains(['*', '[', '.']) || value.contains("->") || value.contains("M2C_FIELD") || inputs.iter().any(|n| !own.contains(n));
        let blocked = |i: &Item| !i.simple || has_call(&i.text) || stores_memory(&i.text, own) || (calls && re(r"[*\[]|->|M2C_").search(&cs(&i.text), 0).is_some());
        if memory && items[k + 1..last].iter().any(blocked) || calls && has_call(&items[last].text) {
            return false;
        }
        if !items[last].simple {
            let t = cs(&items[last].text);
            let test = re(r"if\s*\(").match_at(&t, 0).and_then(|m| super::pattern_repairs::close_paren(&t, m[1].unwrap() - 1));
            if !matches!((test, read.search(&t, 0)), (Some(c), Some(m)) if m[0].unwrap() < c) {
                return false;
            }
        }
    }
    if narrow && !literal && !value.starts_with(&format!("({ty})")) {
        value = if re(&format!(r"{IDENT}\Z")).match_at(&cs(&value), 0).is_some() { format!("({ty}) {value}") } else { format!("({ty}) ({value})") };
    }
    for i in reads {
        items[i].text = put(&items[i].text, name, &value);
    }
    items.remove(k);
    true
}

/// Write the carriers' values into `items` (the statements before the join, then the run from `from_run` on). `free` are the
/// locals nothing else reads. How many were written.
fn carry(items: &mut Vec<Item>, from_run: usize, free: &[(String, String)], own: &BTreeSet<String>) -> usize {
    let mut joined = from_run;
    // again while one goes: a value waits behind a later carrier that writes what it reads
    loop {
        let before = joined;
        for (name, ty) in free {
            let Some(k) = (0..joined).rev().find(|&i| written(&cs(&items[i].text), name)) else { continue };
            let read = word(name);
            let stop = items.len();
            if items[joined..].iter().any(|i| read.search(&cs(&i.text), 0).is_some())
                && !items[k + 1..].iter().any(|i| written(&cs(&i.text), name))
                && place(items, k, stop, name, ty, own)
            {
                joined -= 1;
            }
        }
        if joined == before {
            return from_run - joined;
        }
    }
}

/// A path that ends the function needs no local that is stored and then read once on the way: whatever else the function
/// keeps in it, no later read sees this store.
fn fold_ending(items: &mut Vec<Item>, all: &[(String, String)], own: &BTreeSet<String>) -> usize {
    let mut done = 0;
    let mut k = items.len();
    while k > 0 {
        k -= 1;
        if !items[k].simple {
            continue;
        }
        let Some((name, ty)) = all.iter().find(|(n, _)| assigned(&items[k].text, n).is_some()).cloned() else { continue };
        let next = (k + 1..items.len()).find(|&i| written(&cs(&items[i].text), &name));
        let stop = match next {
            None => items.len(),
            Some(i) if items[i].simple && assigned(&items[i].text, &name).is_some() => i,
            Some(_) => continue,
        };
        done += place(items, k, stop, &name, &ty, own) as usize;
    }
    done
}

/// Statements as lines at `indent`; a statement of several lines moves as one.
fn laid_out(items: &[String], indent: &[char]) -> String {
    let pad = st(indent);
    let mut out = vec![];
    for text in items {
        let mut lines = text.lines();
        let first = lines.next().unwrap_or("").trim();
        out.push(format!("{pad}{first}"));
        let rest: Vec<&str> = lines.collect();
        let old = rest.last().map_or(0, |l| l.len() - l.trim_start().len());
        for l in rest {
            let own = l.len() - l.trim_start().len();
            out.push(if l.trim().is_empty() { String::new() } else { format!("{pad}{}{}", " ".repeat(own.saturating_sub(old)), l.trim_start()) });
        }
    }
    out.join("\n")
}

/// The locals only the join reads: every other mention is a plain store to them.
fn carriers(f: &Fun, run: &[usize], entries: &[Entry]) -> Vec<(String, String)> {
    let sts = &f.arena.sts;
    let inside = |at: usize, s: &usize| sts[*s].start <= at && at < sts[*s].end;
    let mut out = vec![];
    for (name, ty, decl) in locals(f) {
        let Some(decl) = decl else { continue };
        let w = word(&name);
        if !run.iter().any(|&s| w.search(f.code(s), 0).is_some()) || run.iter().any(|&s| written(f.code(s), &name)) {
            continue;
        }
        let body = slice(f.clean, f.opening, f.end);
        // `i = 59 - i;` before the join may only go where it is seen by nothing but the run: no way back to it (the next
        // round would read the `i` it no longer wrote) and no later text naming `i`
        let itself = entries.iter().any(|e| e.before.iter().any(|&s| assigned(&st(f.code(s)), &name).is_some_and(|v| w.search(&cs(&v), 0).is_some())));
        let over = !re(r"\b(?:for|while|do|goto)\b").search(body, 0).is_some()
            && run.first().is_some_and(|&first| w.find_all(body).iter().map(|m| f.opening + m[0].unwrap()).all(|a| a < sts[first].start || run.iter().any(|s| inside(a, s))));
        let alone = if itself { over } else { w.find_all(body).iter().map(|m| (f.opening + m[0].unwrap(), f.opening + m[1].unwrap())).all(|(a, b)| {
            if (decl.0 <= a && a < decl.1) || run.iter().any(|s| inside(a, s)) {
                return true;
            }
            // a read before the join, after this path's own store
            if entries.iter().any(|e| {
                let store = e.before.iter().rposition(|&s| written(f.code(s), &name));
                store.is_some_and(|k| e.before[k..].iter().any(|s| inside(a, s)))
            }) {
                return true;
            }
            let head = st(&f.clean[f.opening..a]);
            let head = head.trim_end();
            head.ends_with([';', '{', '}', ':']) && re(r"\s*=(?!=)").match_at(&f.clean[b..], 0).is_some() && {
                let stop = f.clean[b..].iter().position(|&c| c == ';').map_or(b, |p| b + p);
                w.search(&f.clean[b..stop], 0).is_none()
            }
        }) };
        if alone {
            out.push((name, ty));
        }
    }
    out
}

/// Rewrite one join: its entries get their copy, `extra` are the edits that remove or trim the original.
fn rewrite(f: &Fun, run: &Run, entries: &[Entry], extra: Vec<Edit>, need_carrier: bool, ends: bool) -> Option<Text> {
    let all: Vec<(String, String)> = locals(f).into_iter().map(|x| (x.0, x.1)).collect();
    let own: BTreeSet<String> = all.iter().map(|x| x.0.clone()).collect();
    let free = carriers(f, &run.stmts, entries);
    let used: BTreeSet<String> = run.stmts.iter().flat_map(|&s| names_in(&st(f.code(s)))).collect();
    let mut edits = extra;
    let (mut carried, mut labelled): (usize, Vec<usize>) = (0, vec![]);
    let scoped = f.block_names(run.stmts[0]);
    let free_number = (1..).find(|n| re(&format!(r"\b{MADE}{n}\b")).search(f.clean, 0).is_none())?;
    for e in entries {
        let here: BTreeSet<usize> = e.trail.iter().map(|t| t.list).collect();
        if scoped.iter().any(|(list, n)| used.contains(n) && !here.contains(list)) {
            return None;
        }
        let mut shadows = false;
        for ti in e.trail.iter().skip(1) {
            for &d in &f.arena.lists[ti.list] {
                shadows |= f.kind(d) == "simple" && declaration(f.code(d)) && !scoped.iter().any(|(l, _)| *l == ti.list) && names_in(&st(f.code(d))).iter().skip(1).any(|n| used.contains(n));
            }
        }
        if shadows {
            return None;
        }
        let mut items: Vec<Item> = e.before.iter().map(|&s| Item { text: st(slice(f.source, f.arena.sts[s].start, f.arena.sts[s].end)), simple: true }).collect();
        let first = items.len();
        items.extend(run.stmts.iter().map(|&s| Item { text: st(&f.copy_of(s)), simple: f.kind(s) == "simple" }));
        let same = f.breakable(&e.trail, false) == f.breakable(&f.trails[run.stmts[0]], false);
        if !same && f.arena.free_jumps(&run.stmts) {
            return None;
        }
        carried += carry(&mut items, first, &free, &own);
        if f.fold && ends {
            carried += fold_ending(&mut items, &all, &own);
        }
        let mut lines: Vec<String> = items.into_iter().map(|i| i.text).collect();
        if let Some(next) = run.next {
            let (text, new) = f.exit(next, &e.trail)?;
            if let Some(s) = new {
                let k = labelled.iter().position(|&l| l == s).unwrap_or_else(|| {
                    labelled.push(s);
                    labelled.len() - 1
                });
                lines.push(format!("goto {MADE}{};", free_number + k));
            } else if !text.is_empty() {
                lines.push(st(&text));
            }
        }
        let mut text = laid_out(&lines, &e.indent);
        if e.bare {
            text = format!("{{\n{text}\n{}}}", st(&e.indent));
        }
        let from = e.before.first().map_or(e.from, |&s| f.arena.sts[s].start);
        let own_line = f.source[..from].iter().rev().take_while(|c| **c != '\n').all(|c| c.is_whitespace());
        let text = if from == e.to { format!("\n{text}") } else if e.bare || own_line { text.trim_start().to_string() } else { text };
        edits.push((from, e.to, cs(&text)));
    }
    if need_carrier && carried == 0 {
        return None;
    }
    for (k, s) in labelled.into_iter().enumerate() {
        let at = f.arena.sts[s].start;
        if edits.iter().any(|x| x.0 <= at && at < x.1) {
            return None;
        }
        edits.push((at, at, cs(&format!("{MADE}{}:\n{}", free_number + k, st(&indent_of(f.source, at))))));
    }
    edits.sort();
    if edits.windows(2).any(|w| w[1].0 < w[0].1) {
        return None;
    }
    // A carrier nothing names any more loses its declaration.
    let out = edit(f.source, &edits);
    let mut drop = vec![];
    for (name, _, decl) in locals(f) {
        let Some((a, b)) = decl else { continue };
        if all.iter().any(|x| x.0 == name) && word(&name).find_all(&out).len() == 1 && a < edits[0].0 {
            let from = if f.source[..a].last() == Some(&'\n') || a == 0 { a } else { (0..a).rev().find(|&i| f.source[i] == '\n').map_or(a, |i| i + 1) };
            let whole = f.source[from..a].iter().all(|c| c.is_whitespace()) && f.source.get(b) == Some(&'\n');
            drop.push(if whole { (from, b + 1, vec![]) } else { (a, b, vec![]) });
        }
    }
    Some(edit(&out, &drop))
}

/// A `goto` and the label it goes to run one after the other, so copying the label's run at the `goto` would unroll a loop.
fn sequential(f: &Fun, label: usize, jump: usize) -> bool {
    let (a, b) = (&f.trails[label], &f.trails[jump]);
    for (x, y) in a.iter().zip(b) {
        if x.list != y.list {
            return false; // two arms of one `if`
        }
        if x.idx != y.idx {
            let in_switch = a.iter().find(|t| t.owner.is_some_and(|o| f.kind(o) == "switch" && f.arena.sts[o].body.as_ref().is_some_and(|p| p.list == x.list)));
            let between = f.arena.lists[x.list][x.idx..y.idx.max(x.idx)].iter().any(|&s| f.kind(s) == "case");
            return x.idx < y.idx && !(in_switch.is_some() && between);
        }
    }
    true
}

/// Every `goto` to `label` written as the run behind it.
fn label_join(f: &Fun, label: usize) -> Option<Text> {
    let sts = &f.arena.sts;
    let trail = f.trails[label].clone();
    let at = *trail.last()?;
    let jumps: Vec<usize> = (0..sts.len()).filter(|&s| f.kind(s) == "goto" && sts[s].target.as_deref() == Some(f.arena.name(label))).collect();
    if jumps.is_empty() || jumps.len() > 8 {
        return None;
    }
    let whole = run_from(f, at.list, at.idx + 1, &trail, true);
    let head = whole.is_none();
    let run = match whole {
        Some(run) => run,
        None => head_from(f, label, &jumps)?,
    };
    if run.stmts.is_empty() {
        return None;
    }
    let (first, last) = (run.stmts[0], *run.stmts.last()?);
    let mut entries = vec![];
    for &g in &jumps {
        if (sts[first].start <= sts[g].start && sts[g].start < sts[last].end) || sequential(f, label, g) {
            return None;
        }
        let ti = *f.trails[g].last()?;
        let mut lead = before(f, ti.list, ti.idx);
        if lead.iter().any(|&s| f.copy_of(s).contains(&'#')) {
            lead.clear();
        }
        let bare = f.trails[g].iter().rev().nth(1).and_then(|t| t.owner).is_some_and(|o| {
            [&sts[o].then, &sts[o].other, &sts[o].body].into_iter().flatten().any(|p| p.list == ti.list && !p.block)
        });
        entries.push(Entry { before: lead, from: sts[g].start, to: sts[g].end, trail: f.trails[g].clone(), indent: indent_of(f.source, sts[g].start), bare });
    }
    let colon = (sts[label].start..f.end).find(|&i| f.clean[i] == ':')?;
    let mut extra = vec![];
    let items = &f.arena.lists[at.list];
    let previous = items[..at.idx].iter().rev().find(|&&s| f.kind(s) != "label");
    let falls_in = match previous {
        Some(&p) => !(matches!(f.kind(p), "goto" | "jump") || f.is_return(p)),
        None => true,
    };
    let other_label = at.idx > 0 && f.kind(items[at.idx - 1]) == "label";
    if falls_in || other_label {
        let mut to = colon + 1;
        while to < f.end && f.clean[to] == ' ' {
            to += 1;
        }
        // `L: ;` or `L:;` keeps its empty statement only when nothing follows it in the block
        extra.push((sts[label].start, to, vec![]));
        let lead = before(f, at.list, at.idx);
        if !lead.is_empty() && !other_label && f.arena.labels(&run.stmts).is_empty() {
            let same_list = items[at.idx + 1..].iter().take(run.stmts.len()).eq(run.stmts.iter());
            if same_list {
                extra.clear();
                entries.push(Entry { before: lead, from: sts[label].start, to: sts[last].end, trail: f.trails[last].clone(), indent: indent_of(f.source, sts[first].start), bare: false });
            }
        }
    } else {
        if !f.arena.labels(&run.stmts).is_empty() {
            return None;
        }
        let mut to = sts[last].end;
        let place = f.trails[last].last()?.idx + 1;
        if run.next.is_some() {
            if let Some(&j) = items.get(place) {
                if matches!(f.kind(j), "goto" | "jump") {
                    to = sts[j].end;
                } else if f.kind(j) != "case" && !head {
                    return None;
                }
            } else {
                // the dead run was the block's last: its jumpers left it by the exit written at their own place
            }
        }
        if items[at.idx + 1..place].iter().any(|&s| f.kind(s) == "label") {
            return None;
        }
        extra.push((sts[label].start, to, vec![]));
    }
    let ends = run.next.map_or(true, |n| f.resolve(n) == Point::End);
    rewrite(f, &run, &entries, extra, head, ends)
}

/// The ends of `s`'s arms that fall out of it; `None` when an arm has no braces to put a copy in or the last `else` is missing.
fn arm_ends(f: &Fun, s: usize, out: &mut Vec<Entry>) -> Option<()> {
    let sts = &f.arena.sts;
    for part in [sts[s].then.as_ref()?, sts[s].other.as_ref()?] {
        let items = &f.arena.lists[part.list];
        if let Some(&last) = items.last() {
            if matches!(f.kind(last), "goto" | "jump") || f.is_return(last) {
                continue;
            }
            if f.kind(last) == "if" && sts[last].other.is_some() {
                arm_ends(f, last, out)?;
                continue;
            }
        }
        if !part.block {
            return None;
        }
        let lead = before(f, part.list, items.len());
        let (at, trail, indent) = match items.last() {
            Some(&l) => (sts[l].end, f.trails[l].clone(), indent_of(f.source, sts[l].start)),
            None => {
                let mut t = f.trails[s].clone();
                t.last_mut()?.owner = Some(s);
                t.push(TI { list: part.list, idx: 0, owner: None });
                (part.open + 1, t, [&indent_of(f.source, sts[s].start)[..], &cs("    ")[..]].concat())
            }
        };
        out.push(Entry { before: lead, from: at, to: at, trail, indent, bare: false });
    }
    Some(())
}

/// The run after an `if`/`else` written at the end of its arms.
/// With `head`, only the first statements go into the arms, up to the last that reads a value an arm sets just before the
/// join, and the arms meet again for the rest.
fn if_join(f: &Fun, s: usize, need_carrier: bool, head: bool) -> Option<Text> {
    let sts = &f.arena.sts;
    let trail = &f.trails[s];
    let at = *trail.last()?;
    sts[s].other.as_ref()?;
    let mut run = run_from(f, at.list, at.idx + 1, trail, false)?;
    if run.stmts.is_empty() {
        return None;
    }
    let mut entries = vec![];
    arm_ends(f, s, &mut entries)?;
    // only a copy that ends the function may drop a store the path reads once: what stays joined behind it can read it
    let ends = !head && run.next.map_or(true, |n| f.resolve(n) == Point::End);
    if head {
        let carried: Vec<String> = locals(f)
            .into_iter()
            .map(|x| x.0)
            .filter(|n| entries.iter().any(|e| e.before.iter().any(|&s| assigned(&st(f.code(s)), n).is_some())))
            .collect();
        let plain = run.stmts.iter().take_while(|&&s| f.kind(s) == "simple" && !f.is_return(s)).count();
        let last = run.stmts[..plain.min(MAX_HEAD)].iter().rposition(|&s| carried.iter().any(|n| word(n).search(f.code(s), 0).is_some()))?;
        if last + 1 == run.stmts.len() {
            return None;
        }
        run.stmts.truncate(last + 1);
    }
    if entries.len() < 2 || entries.len() > 8 || !f.arena.labels(&run.stmts).is_empty() {
        return None;
    }
    let from = sts[run.stmts[0]].start;
    let line = f.source[..from].iter().rposition(|&c| c == '\n').map_or(from, |i| i + 1);
    let from = if f.source[line..from].iter().all(|c| c.is_whitespace()) { line } else { from };
    let mut to = sts[*run.stmts.last()?].end;
    if f.source.get(to) == Some(&'\n') {
        to += 1;
    }
    rewrite(f, &Run { stmts: run.stmts, next: None }, &entries, vec![(from, to, vec![])], need_carrier, ends)
}

/// The run after `s` is the last thing the function does. A run of constant stores is left joined: a tyre model on KMC GCC
/// 2.7.2 went 6810 -> 4945 with every such run copied and -> 3270 with those two (`p->state = 40; return;`) left alone.
fn ends_after(f: &Fun, s: usize) -> bool {
    let Some(at) = f.trails[s].last() else { return false };
    match run_from(f, at.list, at.idx + 1, &f.trails[s], false) {
        Some(run) => {
            let plain = re(&format!(r"return\s*;|[^=]*[^=!<>]=\s*(?:{LITERAL})\s*;\Z"));
            run.next.map_or(true, |n| f.resolve(n) == Point::End) && !run.stmts.iter().all(|&s| plain.match_at(f.code(s), 0).is_some())
        }
        None => false,
    }
}

/// Apply `step` to the function, the joins in source order, until none is left to rewrite.
fn repeated(source: &[char], name: &[char], fold: bool, step: &dyn Fn(&Fun, usize) -> Option<Text>) -> Option<Text> {
    let mut text = source.to_vec();
    let limit = source.len() * 5 / 2 + 2000;
    let mut changed = false;
    for _ in 0..MAX_ROUNDS {
        let part = view(&text, name)?;
        let f = parse(&part.source, &part.clean, part.opening, part.end, name, fold)?;
        let Some(next) = (0..f.arena.sts.len()).find_map(|s| step(&f, s).filter(|t| t.len() <= limit && *t != text)) else { break };
        drop(f);
        text = next;
        changed = true;
    }
    changed.then_some(text)
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(&'static str, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let Some(f) = parse(&part.source, &part.clean, part.opening, part.end, name, false) else { return vec![] };
    let every_label = |f: &Fun, s: usize| if f.kind(s) == "label" { label_join(f, s) } else { None };
    let labels = |f: &Fun, s: usize| if st(f.arena.name(s)).starts_with(MADE) { None } else { every_label(f, s) };
    let ifs = |f: &Fun, s: usize| if f.kind(s) == "if" { if_join(f, s, true, false) } else { None };
    let closing_if = |f: &Fun, s: usize| if f.kind(s) == "if" && ends_after(f, s) { if_join(f, s, false, false) } else { None };
    let mut out: Vec<Text> = vec![];
    let add = |out: &mut Vec<Text>, t: Option<Text>| {
        if let Some(t) = t {
            if t != source && !out.contains(&t) && out.len() < LIMIT {
                out.push(t);
            }
        }
    };
    for fold in [false, true] {
        let all = repeated(source, name, fold, &labels);
        let base = all.clone().unwrap_or_else(|| source.to_vec());
        add(&mut out, repeated(&base, name, fold, &ifs));
        if all.is_some() {
            // with a copied label the joins that end the function pay off only together
            add(&mut out, repeated(&base, name, fold, &closing_if));
            if fold {
                let paths = repeated(&base, name, fold, &every_label);
                add(&mut out, paths.as_ref().and_then(|p| repeated(p, name, fold, &ifs)));
                add(&mut out, paths);
            }
        }
        add(&mut out, all);
    }
    // full: nothing further is kept, and each join is a copy of the function
    for s in 0..f.arena.sts.len() {
        if out.len() >= LIMIT {
            break;
        }
        add(&mut out, labels(&f, s));
        add(&mut out, ifs(&f, s));
    }
    for s in 0..f.arena.sts.len() {
        if f.kind(s) == "if" && out.len() < LIMIT {
            add(&mut out, if_join(&f, s, true, true));
        }
    }
    // a scratch one path sets again reads the merged run through one register: split per value in the same child
    let split = out.first().and_then(|t| super::byte_flag_chain::variants(t, name, &[]).ok());
    let split = split.into_iter().flatten().find(|(family, _)| family == "dead_scratch_web_split").map(|(_, t)| t);
    if let Some(t) = split.filter(|t| !out.contains(t)) {
        out.insert(1, t);
    }
    out.into_iter().map(|t| (FAMILY, t)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "join_tail_carried_values.variants" => {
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

    const HEAD: &str = "typedef struct { int a; int b; } P;\nint g(int, int);\nvoid h(P *);\n";

    #[test]
    fn a_label_in_another_arm_gives_each_jump_its_own_values_and_way_out() {
        let src = format!(
            "{HEAD}void f(P *p, int k, int q) {{\n    int x;\n    int n;\n\n    if (k == 1) {{\n        x = p->a;\n        n = 3;\n        goto block_4;\n    }}\n    if (k == 2) {{\n        x = q;\n        n = 4;\nblock_4:\n        g(x, n);\n    }}\n    h(p);\n}}\n"
        );
        let out = run(&src);
        assert_eq!(
            out[0],
            format!("{HEAD}void f(P *p, int k, int q) {{\n\n    if (k == 1) {{\n        g(p->a, 3);\n        goto join_1;\n    }}\n    if (k == 2) {{\n        g(q, 4);\n    }}\n    join_1:\n    h(p);\n}}\n"),
            "{}", out[0]
        );
        // the way out copied too: the shortest form of the path
        assert!(out.iter().any(|o| o.contains("        g(p->a, 3);\n        h(p);\n        return;\n    }\n")), "{out:?}");
    }

    #[test]
    fn a_value_made_from_the_carrier_itself_moves_to_its_one_read() {
        let src = format!("{HEAD}void f(P *p, int k) {{\n    int i;\n    int x;\n\n    i = k;\n    if (p->b != 0) {{\n        x = p[i].a;\n        i = 59 - i;\n    }} else {{\n        x = p[i].b;\n    }}\n    p->a = x;\n    p->b = p[i].a;\n}}\n");
        let out = run(&src);
        assert!(out.iter().any(|o| o.contains("p->a = p[i].a;\n        p->b = p[(59 - i)].a;")), "{out:?}");
        // in a loop the next round reads what the statement wrote
        let looped = src.replace("    if (p->b != 0) {", "    while (p->b > 0) {\n    if (p->b != 0) {").replace("p->b = p[i].a;\n}\n", "p->b = p[i].a;\n    }\n}\n");
        assert!(run(&looped).iter().all(|o| !o.contains("p[(59 - i)]")), "{:?}", run(&looped));
        // and with what needs no value of an arm left joined
        let longer = src.replace("p->b = p[i].a;\n}\n", "p->b = p[i].a;\n    h(p);\n}\n");
        assert!(run(&longer).iter().any(|o| o.contains("p->b = p[(59 - i)].a;\n    } else {") && o.contains("    }\n    h(p);\n}\n")), "{:?}", run(&longer));
    }

    #[test]
    fn the_arms_of_an_if_take_the_run_after_it_with_their_values() {
        let src = format!(
            "{HEAD}void f(P *p, int k) {{\n    int x;\n    int n;\n\n    if (k == 0) {{\n        x = p->b;\n        n = 0;\n    }} else {{\n        h(p);\n        x = p->b;\n        n = g(k, 1);\n    }}\n    p->a = g(n, x);\n}}\n"
        );
        let out = run(&src);
        assert!(out[0].contains("        p->a = g(0, p->b);\n    } else {\n        h(p);\n        x = p->b;\n        n = g(k, 1);\n        p->a = g(n, x);\n    }\n}\n"), "{}", out[0]);
    }

    #[test]
    fn a_run_in_one_switch_arm_is_copied_to_the_jumps_of_the_others() {
        let src = format!(
            "{HEAD}void f(P *p, int k) {{\n    int n;\n\n    switch (k) {{\n    case 1:\n        n = 5;\nblock_9:\n        p->a = n;\n        g(n, 1);\n        break;\n    case 2:\n        h(p);\n        n = 6;\n        goto block_9;\n    case 3:\n        h(p);\n    }}\n}}\n"
        );
        let out = run(&src);
        assert!(out[0].contains("case 1:\n        p->a = 5;\n        g(5, 1);\n        break;\n    case 2:\n        h(p);\n        p->a = 6;\n        g(6, 1);\n        break;\n    case 3:\n        h(p);\n    }\n"), "{}", out[0]);
        assert!(!out[0].contains("int n"), "{}", out[0]);
    }

    fn long_tail(first: &str) -> Vec<String> {
        let rest: String = (0..16).map(|n| format!("        g({n}, k);\n")).collect();
        run(&format!(
            "{HEAD}void f(P *p, int k) {{\n    int n;\n\n    switch (k) {{\n    case 1:\n        n = 5;\nblock_9:\n        {first}\n{rest}        break;\n    case 2:\n        h(p);\n        n = 6;\n        goto block_9;\n    }}\n}}\n"
        ))
    }

    #[test]
    fn a_tail_too_long_to_copy_gives_each_path_the_statements_that_read_its_values() {
        let out = long_tail("p->a = n;");
        assert!(!out.is_empty());
        assert!(out[0].contains("    case 1:\n        p->a = 5;\n") && out[0].contains("        h(p);\n        p->a = 6;\n        goto join_1;\n"), "{}", out[0]);
        assert_eq!(out[0].matches("g(15, k);").count(), 1, "{}", out[0]);
        assert!(out[0].contains("join_1:\n") && !out[0].contains("block_9") && !out[0].contains("int n"), "{}", out[0]);
    }

    #[test]
    fn a_long_tail_that_reads_nothing_its_paths_carry_stays_shared() {
        assert!(long_tail("p->a = k;").is_empty());
    }

    #[test]
    fn a_loop_and_a_value_read_elsewhere_are_left_alone() {
        let back = format!("{HEAD}void f(P *p, int k) {{\nblock_1:\n    g(k, 1);\n    k--;\n    if (k != 0) {{\n        goto block_1;\n    }}\n    h(p);\n}}\n");
        assert!(run(&back).is_empty(), "{:?}", run(&back));
        let read = format!("{HEAD}int f(P *p, int k) {{\n    int n;\n\n    if (k) {{\n        n = 1;\n    }} else {{\n        n = 2;\n    }}\n    g(n, n);\n    if (k > 3) {{\n        h(p);\n    }}\n    return n;\n}}\n");
        assert!(run(&read).iter().all(|o| o.contains("return 1;") || o.contains("n = 1;")), "{:?}", run(&read));
    }

    #[test]
    fn a_shared_result_and_its_label_become_one_return_per_arm() {
        let src = format!(
            "{HEAD}short f(P *p, int k, int q) {{\n    int r;\n    short v;\n\n    if (k < 5) {{\n        if (q == 0) {{\n            r = p->a * k;\n            goto block_9;\n        }}\n        r = p->a + p->b * k;\n        r /= 10;\n        goto block_9;\n    }}\n    h(p);\n    r = -p->a;\nblock_9:\n    v = (short) r;\n    return v;\n}}\n"
        );
        let out = run(&src);
        let whole = "        if (q == 0) {\n            return (short) (p->a * k);\n        }\n        r = p->a + p->b * k;\n        r /= 10;\n        return (short) r;\n    }\n    h(p);\n    return (short) (-p->a);\n}\n";
        assert!(out.iter().any(|o| o.contains(whole)), "{out:?}");
    }

    #[test]
    fn the_runs_that_end_the_function_are_copied_through_nested_arms() {
        let src = format!(
            "{HEAD}void f(P *p, int k, int q) {{\n    int w;\n\n    if (k == 9) {{\n        w = q;\n        goto end;\n    }}\n    if (k == 0) {{\n        h(p);\n        w = 2;\n    }} else {{\n        if (q > 3) {{\n            g(k, 1);\n        }} else {{\n            g(k, 2);\n        }}\n        w = g(q, k);\n        p->b = w;\n    }}\nend:\n    p->a += w * k;\n}}\n"
        );
        let out = run(&src);
        assert_eq!(out[0].matches("w = g(q, k);").count(), 2, "{}", out[0]);
        assert_eq!(out[0].matches("p->a += ").count(), 4, "{}", out[0]);
        assert!(!out[0].contains("goto") && !out[0].contains("end:"), "{}", out[0]);
    }

    #[test]
    fn a_scratch_one_path_sets_again_is_split_in_the_same_child() {
        let src = "f32 step(f32, f32);
void f(s32 i, f32 t, u8 *p) {
    f32 a;
    f32 b;
    s32 o;

    o = i * 0x30;
    if (t == *(f32 *)(p + o)) {
        a = *(f32 *)(T + o);
        b = 0.0f;
    } else {
        g(o);
        o = i * 0x30;
        a = *(f32 *)(T + o);
        b = t;
    }
    *(f32 *)(T + o) = step(b, a);
}
";
        let out: Vec<String> = variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).collect();
        assert!(out[0].matches("= step(").count() == 2 && !out[0].contains("o_web"), "{}", out[0]);
        assert!(out[1].contains("o_web = i * 0x30;") && out[1].contains("*(f32 *)(T + o_web) = step(t, *(f32 *)(T + o_web));"), "{}", out[1]);
    }
}
