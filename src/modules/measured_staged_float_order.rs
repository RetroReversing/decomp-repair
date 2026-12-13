//! measured_staged_float_order.py: try paired orders for independent float captures and stores on the same base.
//! Complete for every argument; where the Python raises (a hex offset beyond 128 bits) the answer is `ni`.
use super::call_lifetime_repairs::block_path;
use super::csource::blank;
use super::integer_repair_support::{edit, view, View, IDENT};
use super::operand_lifetime_repairs::escaped;
use super::pattern_repairs::{close, finditer, group, re, re_m, rstrip, slice};
use super::cs;
use crate::pyre::Regex;
use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;
type Rows = [(Text, Text, Text)];
type Change = (usize, usize, Text);

const FAMILY: &str = "measured_staged_float_order";
const FLOAT: &str = r"(?:f32|float)";

thread_local! { static OVERFLOW: Cell<bool> = const { Cell::new(false) }; }

fn st(t: &[char]) -> String { t.iter().collect() }
fn fm(p: &str) -> Regex { re(&format!(r"(?:{p})\Z")) }
fn txt(t: &[char], c: &Caps, k: usize) -> Text { group(t, c, k).to_vec() }
fn count(pattern: &str, t: &[char]) -> usize { re(pattern).find_all(t).len() }
fn utf8_len(t: &[char]) -> usize { t.iter().map(|c| c.len_utf8()).sum() }
fn esc(t: &[char]) -> String { st(&super::escape(t)) }

/// `int(text, 16)` for `0x...` text; a value beyond 128 bits marks the whole answer `ni`.
fn hexv(t: &[char]) -> i128 {
    let s = st(t);
    match i128::from_str_radix(s.trim_start_matches("0x").trim_start_matches("0X"), 16) {
        Ok(v) => v,
        Err(_) => { OVERFLOW.with(|o| o.set(true)); 0 }
    }
}

fn address() -> String {
    format!(r"\(({FLOAT})\s*\*\)\s*\(\(\(char\s*\*\)\s*({IDENT})\)\s*\+\s*(0x[\da-fA-F]+)\)")
}

#[derive(Clone, Copy, PartialEq)]
enum Kind { Capture, Direct, Store, Read }

/// One regex match of the module's line shapes, its groups read by field name.
#[derive(Clone)]
struct Hit { kind: Kind, c: Caps }

impl Hit {
    fn start(&self) -> usize { self.c[0].unwrap() }
    fn end(&self) -> usize { self.c[1].unwrap() }
    fn idx(&self, field: &str) -> usize {
        match (self.kind, field) {
            (Kind::Capture | Kind::Direct, "local") => 1,
            (Kind::Capture | Kind::Direct, "address") => 3,
            (Kind::Capture | Kind::Direct, "field_type") => 4,
            (Kind::Capture | Kind::Direct, "base") => 5,
            (Kind::Capture | Kind::Direct, "offset") => 6,
            (Kind::Capture | Kind::Direct, "delta") => 7,
            (Kind::Capture, "helper") => 2,
            (Kind::Direct, "type") => 2,
            (Kind::Store, "field_type") => 1,
            (Kind::Store, "base") => 2,
            (Kind::Store, "offset") => 3,
            (Kind::Store, "local") => 4,
            (Kind::Read, "local") => 1,
            (Kind::Read, "address") => 2,
            (Kind::Read, "field_type") => 3,
            (Kind::Read, "base") => 4,
            (Kind::Read, "offset") => 5,
            _ => unreachable!(),
        }
    }
    fn g(&self, t: &[char], field: &str) -> Text { txt(t, &self.c, self.idx(field)) }
    fn span(&self, field: &str) -> (usize, usize) { let k = self.idx(field); (self.c[2 * k].unwrap(), self.c[2 * k + 1].unwrap()) }
    fn start_of(&self, field: &str) -> usize { self.span(field).0 }
    fn offset(&self, t: &[char]) -> i128 { hexv(group(t, &self.c, self.idx("offset"))) }
}

struct Pats { capture: Regex, direct: Regex, store: Regex, read: Regex, asm_store: Regex, asm_load: Regex, global_load: Regex }

fn pats() -> Pats {
    let a = address();
    let ident_delta = format!(r"{IDENT}(?:\.{IDENT})?");
    Pats {
        capture: re_m(&format!(r"^[ \t]*({IDENT})\s*=\s*({IDENT})\s*\(({a}),\s*({ident_delta})\s*\)\s*;[ \t]*\n")),
        direct: re_m(&format!(r"^[ \t]*({IDENT})\s*=\s*\(({FLOAT})\)\s*\(\(\*({a})\)\s*\+\s*({ident_delta})\)\s*;[ \t]*\n")),
        store: re_m(&format!(r"^[ \t]*\*\({a}\)\s*=\s*({IDENT})\s*;[ \t]*\n")),
        read: re_m(&format!(r"^[ \t]*({IDENT})\s*=\s*\*({a})\s*;[ \t]*\n")),
        asm_store: fm(r"swc1 \$f\d+, (0x[\da-f]+)\((\$\w+)\)"),
        asm_load: fm(r"lwc1 \$f\d+, (0x[\da-f]+)\((\$\w+)\)"),
        global_load: fm(&format!(r"lwc1 \$f\d+, %lo\(({IDENT})\)\(\$\w+\)")),
    }
}

fn match_hit(r: &Regex, kind: Kind, t: &[char], pos: usize, end: usize) -> Option<Hit> {
    r.match_at(slice(t, 0, end), pos).map(|c| Hit { kind, c })
}

/// `_swapped_global_loads(rows)`: (symbol, field offset, base register, row index).
fn swapped_global_loads(p: &Pats, rows: &Rows) -> Vec<(Text, i128, Text, usize)> {
    let mut out = vec![];
    for (index, (kind, target, candidate)) in rows.iter().enumerate() {
        if kind.as_slice() == [' '] { continue }
        let (Some(field), Some(global_load)) = (p.asm_load.match_at(target, 0), p.global_load.match_at(candidate, 0)) else { continue };
        for (_, later_target, later_candidate) in &rows[(index + 1).min(rows.len())..(index + 9).min(rows.len())] {
            let (Some(later_global), Some(later_field)) = (p.global_load.match_at(later_target, 0), p.asm_load.match_at(later_candidate, 0)) else { continue };
            if group(later_target, &later_global, 1) == group(candidate, &global_load, 1)
                && group(later_candidate, &later_field, 1) == group(target, &field, 1) && group(later_candidate, &later_field, 2) == group(target, &field, 2) {
                out.push((txt(candidate, &global_load, 1), hexv(group(target, &field, 1)), txt(target, &field, 2), index));
            }
        }
    }
    out
}

fn direct_capture(source: &[char], clean: &[char], hit: &Hit, kind: &[char]) -> Change {
    let mut direct = slice(source, hit.start(), hit.start_of("local")).to_vec();
    direct.extend(hit.g(clean, "local"));
    direct.extend(cs(" = ("));
    direct.extend_from_slice(kind);
    direct.extend(cs(") ((*"));
    let (a, b) = hit.span("address");
    direct.extend_from_slice(slice(source, a, b));
    direct.extend(cs(") + "));
    direct.extend(hit.g(clean, "delta"));
    direct.extend(cs(");\n"));
    (hit.start(), hit.end(), direct)
}

fn store_edit(source: &[char], stores: &[Hit], order: &[usize]) -> Change {
    let mut re_ordered = vec![];
    for i in order { re_ordered.extend_from_slice(slice(source, stores[*i].start(), stores[*i].end())); }
    (stores[0].start(), stores[stores.len() - 1].end(), re_ordered)
}

/// `_target_store_order(rows, index, base, stores)`.
fn target_store_order(p: &Pats, rows: &Rows, index: usize, base: &[char], stores: &[Hit], clean: &[char]) -> Vec<usize> {
    let mut positions: BTreeMap<i128, usize> = BTreeMap::new();
    for (i, h) in stores.iter().enumerate() { positions.insert(h.offset(clean), i); }
    let mut order = vec![];
    for (_, target, _) in &rows[index.min(rows.len())..(index + 40).min(rows.len())] {
        if let Some(m) = p.asm_store.match_at(target, 0) {
            let offset = hexv(group(target, &m, 1));
            if group(target, &m, 2) == base {
                if let Some(pos) = positions.get(&offset) {
                    order.push(*pos);
                    if order.len() == stores.len() { break }
                }
            }
        }
    }
    let set: BTreeSet<usize> = order.iter().copied().collect();
    if set.len() == stores.len() { order } else { vec![] }
}

fn permutations3() -> Vec<[usize; 3]> {
    vec![[0, 1, 2], [0, 2, 1], [1, 0, 2], [1, 2, 0], [2, 0, 1], [2, 1, 0]]
}

struct Ctx<'a> { source: &'a [char], part: &'a View, helpers: &'a BTreeMap<Text, Text>, macros: &'a BTreeSet<Text>, p: &'a Pats }

impl Ctx<'_> {
    /// `_staged_block(part, start, helpers, *, direct=False)`.
    fn staged_block(&self, start: usize, direct: bool) -> Option<(Vec<Hit>, Vec<Hit>)> {
        let (clean, end) = (&self.part.clean, self.part.end);
        let (mut captures, mut stores): (Vec<Hit>, Vec<Hit>) = (vec![], vec![]);
        let mut pos = start;
        while captures.len() <= 8 {
            let mut hit = match_hit(&self.p.capture, Kind::Capture, clean, pos, end);
            if hit.is_none() && direct { hit = match_hit(&self.p.direct, Kind::Direct, clean, pos, end); }
            let Some(h) = hit else { break };
            pos = h.end();
            captures.push(h);
        }
        while stores.len() <= 8 {
            let Some(h) = match_hit(&self.p.store, Kind::Store, clean, pos, end) else { break };
            pos = h.end();
            stores.push(h);
        }
        if !(3 <= captures.len() && captures.len() == stores.len() && stores.len() <= 8) { return None }
        for h in &captures {
            if (h.kind == Kind::Capture && !self.helpers.contains_key(&h.g(clean, "helper")))
                || (h.kind == Kind::Direct && h.g(clean, "type") != h.g(clean, "field_type")) { return None }
        }
        let key = |h: &Hit| (h.g(clean, "local"), h.g(clean, "base"), h.offset(clean));
        let captured: BTreeSet<_> = captures.iter().map(key).collect();
        let stored: BTreeSet<_> = stores.iter().map(key).collect();
        let bases: BTreeSet<Text> = captured.iter().map(|k| k.1.clone()).collect();
        let locals: BTreeSet<Text> = captured.iter().map(|k| k.0.clone()).collect();
        let offsets: BTreeSet<i128> = captured.iter().map(|k| k.2).collect();
        if captured != stored || bases.len() != 1 || locals.len() != captures.len() || offsets.len() != captures.len()
            || captured.iter().any(|k| k.2 % 4 != 0) { return None }
        Some((captures, stores))
    }

    /// `_plain_scalar(part, name, kind, at)`.
    fn plain_scalar(&self, name: &[char], kind: &[char], at: usize) -> bool {
        let part = self.part;
        let (n, k) = (st(name), st(kind));
        let declarations = finditer(&re_m(&format!(r"^[ \t]*(?:register\s+)?{k}\s+{n}\s*;")), &part.clean, part.opening + 1, at);
        if declarations.len() != 1 || count(&format!(r"\b{FLOAT}\s+{n}\b"), part.body()) != 1 || escaped(part.body(), name) { return false }
        let declaration = declarations[0][0].unwrap();
        let scope = block_path(part, declaration);
        let last = rstrip(slice(&part.clean, part.opening, declaration)).last().copied();
        let here = block_path(part, at);
        matches!(last, Some('{' | '}' | ';')) && here.len() >= scope.len() && here[..scope.len()] == scope[..]
    }

    /// `_stack_member(part, hit)`.
    fn stack_member(&self, hit: &Hit) -> bool {
        let (part, clean) = (self.part, &self.part.clean);
        let delta = hit.g(clean, "delta");
        let Some(dot) = delta.iter().position(|c| *c == '.') else { return false };
        let (owner, member) = (st(&delta[..dot]), st(&delta[dot + 1..]));
        if count(&format!(r"\}}\s*{owner}\b"), part.body()) != 1 { return false }
        for decl in finditer(&re_m(r"^[ \t]*struct\s*\{"), clean, part.opening + 1, hit.start()) {
            let end = close(clean, decl[1].unwrap() - 1, '{', '}');
            let scope = block_path(part, decl[0].unwrap());
            let here = block_path(part, hit.start());
            if let Some(end) = end {
                if end != 0 && re(&format!(r"\s*{owner}\s*;")).match_at(slice(clean, end, hit.start()), 0).is_some()
                    && here.len() >= scope.len() && here[..scope.len()] == scope[..] {
                    return re_m(&format!(r"^[ \t]*volatile\s+{}\s+{member}\s*;", st(&hit.g(clean, "field_type")))).search(slice(clean, decl[1].unwrap(), end), 0).is_some();
                }
            }
        }
        false
    }

    /// `_inline_global_candidates(...)`.
    #[allow(clippy::too_many_arguments)]
    fn inline_global(&self, captures: &[Hit], stores: &[Hit], rows: &Rows, externs: &BTreeMap<Text, Text>, unions: &BTreeMap<Text, Text>, mismatched: &BTreeSet<i128>) -> Vec<(String, Text)> {
        let (clean, source) = (&self.part.clean, self.source);
        if stores.len() < 4 || !stores[..4].iter().any(|h| mismatched.contains(&h.offset(clean))) { return vec![] }
        let mut result = vec![];
        let mut by_field: BTreeMap<(Text, i128), &Hit> = BTreeMap::new();
        let mut by_local: BTreeMap<Text, &Hit> = BTreeMap::new();
        for h in captures { by_field.insert((h.g(clean, "delta"), h.offset(clean)), h); by_local.insert(h.g(clean, "local"), h); }
        for (delta, offset, base, index) in swapped_global_loads(self.p, rows) {
            let Some(hit) = by_field.get(&(delta.clone(), offset)).copied() else { continue };
            let field_type = hit.g(clean, "field_type");
            if self.macros.contains(&delta) || externs.get(&delta) != Some(&field_type) || self.helpers[&hit.g(clean, "helper")] != field_type { continue }
            let inline = direct_capture(source, clean, hit, &externs[&delta]);
            result.push((FAMILY.to_string(), edit(source, &[inline.clone()])));
            for prefix in permutations3() {
                let mut order = vec![3];
                order.extend(prefix);
                order.extend(4..stores.len());
                result.push((FAMILY.to_string(), edit(source, &[inline.clone(), store_edit(source, stores, &order)])));
            }
            let order = target_store_order(self.p, rows, index, &base, stores, clean);
            if order.is_empty() { continue }
            let terminal = by_local[&stores[order[order.len() - 1]].g(clean, "local")];
            let delta = terminal.g(clean, "delta");
            let tfield = terminal.g(clean, "field_type");
            if unions.get(&delta) != Some(&tfield) || self.helpers[&terminal.g(clean, "helper")] != tfield
                || delta.split(|c| *c == '.').any(|part| self.macros.contains(part)) { continue }
            let terminal_inline = direct_capture(source, clean, terminal, &unions[&delta]);
            let mut orders = vec![order.clone()];
            for first in 0..order.len().saturating_sub(2) {
                for second in first + 1..order.len() - 1 {
                    let mut changed = order.clone();
                    changed.swap(first, second);
                    orders.push(changed);
                }
            }
            for choice in orders {
                result.push((FAMILY.to_string(), edit(source, &[inline.clone(), terminal_inline.clone(), store_edit(source, stores, &choice)])));
            }
        }
        result
    }

    /// `_split_staged_capture(source, part, first, helpers, macros, swapped)`.
    fn split_staged_capture(&self, first: &Hit, swapped: &BTreeSet<i128>) -> Vec<(String, Text)> {
        let (clean, source, part) = (&self.part.clean, self.source, self.part);
        let Some((captures, _)) = self.staged_block(first.start(), true) else { return vec![] };
        let names: BTreeSet<Text> = captures.iter().map(|h| h.g(clean, "local")).collect();
        let mut inputs: BTreeSet<Text> = BTreeSet::new();
        for h in &captures { for piece in h.g(clean, "delta").split(|c| *c == '.') { inputs.insert(piece.to_vec()); } }
        let base = first.g(clean, "base");
        if !captures.iter().any(|h| h.kind == Kind::Direct) || names.intersection(&inputs).next().is_some() || self.macros.intersection(&inputs).next().is_some()
            || escaped(part.body(), &base) || re(&format!(r"\b{}\s*=(?!=)", st(&base))).search(part.body(), 0).is_some()
            || captures.iter().any(|h| !self.plain_scalar(&h.g(clean, "local"), &h.g(clean, "field_type"), h.start()))
            || captures.iter().any(|h| h.kind == Kind::Capture && self.helpers[&h.g(clean, "helper")] != h.g(clean, "field_type")) { return vec![] }
        let mut options = vec![];
        for i in 0..captures.len() - 1 {
            let (field, stack) = (&captures[i], &captures[i + 1]);
            let (fdelta, sdelta) = (field.g(clean, "delta"), stack.g(clean, "delta"));
            if !swapped.contains(&field.offset(clean)) || fdelta.contains(&'.') || !sdelta.contains(&'.')
                || !self.plain_scalar(&fdelta, &field.g(clean, "field_type"), field.start()) || !self.stack_member(stack) { continue }
            let mut order: Vec<&Hit> = captures[..i].iter().collect();
            order.push(stack);
            order.push(field);
            order.extend(captures[i + 2..].iter());
            let mut lines: Text = vec![];
            for h in order {
                let pad = slice(source, h.start(), h.start_of("local")).to_vec();
                let (a, b) = h.span("address");
                let local = h.g(clean, "local");
                let ft = h.g(clean, "field_type");
                lines.extend(&pad);
                lines.extend(&local);
                lines.extend(cs(" = *"));
                lines.extend_from_slice(slice(source, a, b));
                lines.extend(cs(";\n"));
                lines.extend(&pad);
                lines.extend(&local);
                lines.extend(cs(" = ("));
                lines.extend(&ft);
                lines.extend(cs(") ("));
                lines.extend(&local);
                lines.extend(cs(" + "));
                lines.extend(h.g(clean, "delta"));
                lines.extend(cs(");\n"));
            }
            let variant = edit(source, &[(captures[0].start(), captures[captures.len() - 1].end(), lines)]);
            if utf8_len(&variant) <= 65536 { options.push((FAMILY.to_string(), variant)); }
        }
        options
    }

    /// `split_field_updates(part, macros)`: the `stores` of each fully staged update group.
    fn split_field_updates(&self) -> Vec<Vec<Hit>> {
        self.split_field_updates_full().into_iter().map(|g| g.2).collect()
    }

    /// `split_field_updates(part, macros)` with its reads and additions too: `(reads, additions, stores)`.
    fn split_field_updates_full(&self) -> Vec<(Vec<Hit>, Vec<Hit>, Vec<Hit>)> {
        let (clean, part) = (&self.part.clean, self.part);
        let mut groups = vec![];
        for first in finditer(&self.p.read, clean, part.opening + 1, part.end) {
            let first = Hit { kind: Kind::Read, c: first };
            let mut pos = first.start();
            let (mut reads, mut stores, mut adds): (Vec<Hit>, Vec<Hit>, Vec<Hit>) = (vec![], vec![], vec![]);
            while reads.len() < 8 {
                let Some(read) = match_hit(&self.p.read, Kind::Read, clean, pos, part.end) else { break };
                let (local, ft) = (st(&read.g(clean, "local")), st(&read.g(clean, "field_type")));
                let addition = re_m(&format!(r"^[ \t]*{local}\s*=\s*\({ft}\)\s*\(\s*{local}\s*\+\s*({IDENT}(?:\.{IDENT})?)\s*\)\s*;[ \t]*\n"));
                let Some(found) = match_hit(&addition, Kind::Read, clean, read.end(), part.end) else { break };
                pos = found.end();
                adds.push(found);
                reads.push(read);
            }
            while stores.len() < 8 {
                let Some(s) = match_hit(&self.p.store, Kind::Store, clean, pos, part.end) else { break };
                pos = s.end();
                stores.push(s);
            }
            if !(4 <= reads.len() && reads.len() == stores.len() && stores.len() <= 8) || match_hit(&self.p.store, Kind::Store, clean, pos, part.end).is_some() { continue }
            let offsets: BTreeSet<i128> = stores.iter().map(|h| h.offset(clean)).collect();
            let fields = |hs: &[Hit]| -> BTreeSet<(Text, i128, Text, Text)> { hs.iter().map(|h| (h.g(clean, "base"), h.offset(clean), h.g(clean, "local"), h.g(clean, "field_type"))).collect() };
            let store_bases: BTreeSet<Text> = stores.iter().map(|h| h.g(clean, "base")).collect();
            let mut watched: BTreeSet<Text> = reads.iter().map(|h| h.g(clean, "local")).collect();
            watched.insert(first.g(clean, "base"));
            if offsets.len() != stores.len() || offsets.iter().any(|o| o % 4 != 0) || fields(&reads) != fields(&stores) || store_bases.len() != 1
                || self.macros.intersection(&watched).next().is_some()
                || reads.iter().any(|h| !self.plain_scalar(&h.g(clean, "local"), &h.g(clean, "field_type"), h.start())) { continue }
            groups.push((reads, adds, stores));
        }
        groups
    }

    /// `_split_store_order(source, part, mismatched, macros)`.
    fn split_store_order(&self, mismatched: &BTreeSet<i128>) -> Vec<(String, Text)> {
        for stores in self.split_field_updates() {
            if !stores.iter().any(|h| mismatched.contains(&h.offset(&self.part.clean))) { continue }
            let mut options = vec![];
            for moved in 1..stores.len() - 1 {
                let mut order: Vec<usize> = (0..stores.len()).collect();
                order.swap(0, moved);
                options.push((FAMILY.to_string(), edit(self.source, &[store_edit(self.source, &stores, &order)])));
            }
            return options;
        }
        vec![]
    }
}

/// One read of a fully staged field update: `local = *(float *) (((char *) base) + offset);`.
#[derive(Clone, Debug)]
pub struct UpdateRead { pub start: usize, pub end: usize, pub local: Text, pub base: Text, pub offset: Text }
/// Its addition line `local = (float) (local + delta);` (`end` of the match and the `delta` text).
#[derive(Clone, Debug)]
pub struct UpdateAdd { pub end: usize, pub delta: Text }
/// Its store line `*(float *) (((char *) base) + offset) = local;`.
#[derive(Clone, Debug)]
pub struct UpdateStore { pub start: usize, pub end: usize, pub local: Text }

/// `split_field_updates(part, macros)`: each fully staged update as `(reads, additions, stores)`.
/// A hex offset past 128 bits makes the answer `None` (Python has big integers).
pub fn split_field_updates(part: &View, macros: &BTreeSet<Text>) -> Option<Vec<(Vec<UpdateRead>, Vec<UpdateAdd>, Vec<UpdateStore>)>> {
    OVERFLOW.with(|o| o.set(false));
    let p = pats();
    let helpers = BTreeMap::new();
    let ctx = Ctx { source: &part.source, part, helpers: &helpers, macros, p: &p };
    let clean = &part.clean;
    let out = ctx.split_field_updates_full().into_iter().map(|(reads, adds, stores)| (
        reads.iter().map(|h| UpdateRead { start: h.start(), end: h.end(), local: h.g(clean, "local"), base: h.g(clean, "base"), offset: h.g(clean, "offset") }).collect(),
        adds.iter().map(|h| UpdateAdd { end: h.end(), delta: txt(clean, &h.c, 1) }).collect(),
        stores.iter().map(|h| UpdateStore { start: h.start(), end: h.end(), local: h.g(clean, "local") }).collect(),
    )).collect();
    if OVERFLOW.with(|o| o.get()) { None } else { Some(out) }
}

/// `_plain_scalar(part, name, kind, at)`.
pub fn plain_scalar(part: &View, name: &[char], kind: &[char], at: usize) -> bool {
    let p = pats();
    let helpers = BTreeMap::new();
    let macros = BTreeSet::new();
    Ctx { source: &part.source, part, helpers: &helpers, macros: &macros, p: &p }.plain_scalar(name, kind, at)
}

fn run(source: &[char], name: &[char], rows: &Rows, header: &[char]) -> Vec<(String, Text)> {
    let p = pats();
    let mut mismatched: BTreeSet<i128> = BTreeSet::new();
    for (kind, target, candidate) in rows {
        if kind.as_slice() == [' '] { continue }
        let (Some(a), Some(b)) = (p.asm_store.match_at(target, 0), p.asm_store.match_at(candidate, 0)) else { continue };
        if group(target, &a, 2) == group(candidate, &b, 2) && group(target, &a, 1) != group(candidate, &b, 1) {
            mismatched.insert(hexv(group(target, &a, 1)));
            mismatched.insert(hexv(group(candidate, &b, 1)));
        }
    }
    if mismatched.is_empty() { return vec![] }
    let Some(part) = view(source, name) else { return vec![] };
    let helper_re = re(&format!(r"\b(?:inline\s+static|static\s+inline)\s+({FLOAT})\s+({IDENT})\s*\(\s*(?:\1)\s*\*\s*({IDENT})\s*,\s*(?:\1)\s+({IDENT})\s*\)\s*\{{\s*return\s+\*\s*(?:\3)\s*\+\s*(?:\4)\s*;\s*\}}"));
    let mut helpers: BTreeMap<Text, Text> = BTreeMap::new();
    for m in finditer(&helper_re, &part.clean, 0, part.opening) { helpers.insert(txt(&part.clean, &m, 2), txt(&part.clean, &m, 1)); }
    let mut combined = blank(header);
    combined.push('\n');
    combined.extend_from_slice(&part.clean);
    let decl_re = re_m(&format!(r"^[ \t]*(?:(?:extern|register)\s+)?{FLOAT}\s+({IDENT})\s*;"));
    let declarations: Vec<Text> = decl_re.find_all(&combined).iter().map(|m| txt(&combined, m, 1)).collect();
    let mut externs: BTreeMap<Text, Text> = BTreeMap::new();
    for hit in re_m(&format!(r"^[ \t]*extern\s+({FLOAT})\s+({IDENT})\s*;")).find_all(&combined) {
        let name = txt(&combined, &hit, 2);
        if count(&format!(r"\b{FLOAT}\s+{}\b", esc(&name)), &combined) == 1 { externs.insert(name, txt(&combined, &hit, 1)); }
    }
    let mut unions: BTreeMap<Text, Text> = BTreeMap::new();
    let union_re = re_m(&format!(r"^[ \t]*union\s*\{{\s*(?:s32|u32|int|unsigned\s+int)\s+{IDENT}\s*;\s*({FLOAT})\s+({IDENT})\s*;\s*\}}\s*({IDENT})\s*;"));
    for hit in finditer(&union_re, &part.clean, part.opening, part.end) {
        let mut key = txt(&part.clean, &hit, 3);
        key.push('.');
        key.extend(group(&part.clean, &hit, 2));
        unions.insert(key, txt(&part.clean, &hit, 1));
    }
    let macros: BTreeSet<Text> = re_m(&format!(r"^\s*#\s*define\s+({IDENT})")).find_all(&combined).iter().map(|m| txt(&combined, m, 1)).collect();
    if ["f32", "float", "char"].iter().any(|n| macros.contains(&cs(n))) || re_m(r"^\s*#\s*pragma\s+STDC\s+FENV_ACCESS\s+ON").search(&combined, 0).is_some()
        || re(r"\btypedef\s+([^;{}]+?)\s+f32\s*;").find_all(&combined).iter().any(|m| {
            let words: Vec<String> = group(&combined, m, 1).split(|c| crate::scan::py_isspace(*c)).filter(|x| !x.is_empty()).map(st).collect();
            words.join(" ") != "float"
        }) { return vec![] }
    let sig_start = part.clean[..part.opening].iter().rposition(|c| *c == '}').map_or(0, |i| i + 1);
    let signature = &part.clean[sig_start..part.opening];
    // `_crossed_stack_loads(rows)`
    let mut crossed_stack: BTreeSet<i128> = BTreeSet::new();
    for (index, (kind, target, candidate)) in rows.iter().enumerate() {
        if kind.as_slice() == [' '] { continue }
        let (Some(field), Some(spill)) = (p.asm_load.match_at(target, 0), p.asm_load.match_at(candidate, 0)) else { continue };
        if group(candidate, &spill, 2) != cs("$sp").as_slice() || group(target, &field, 2) == cs("$sp").as_slice() { continue }
        for (_, a, b) in &rows[(index + 1).min(rows.len())..(index + 9).min(rows.len())] {
            let (Some(later_spill), Some(later_field)) = (p.asm_load.match_at(a, 0), p.asm_load.match_at(b, 0)) else { continue };
            if group(a, &later_spill, 1) == group(candidate, &spill, 1) && group(a, &later_spill, 2) == group(candidate, &spill, 2)
                && group(b, &later_field, 1) == group(target, &field, 1) && group(b, &later_field, 2) == group(target, &field, 2) {
                crossed_stack.insert(hexv(group(target, &field, 1)));
                break;
            }
        }
    }
    let ctx = Ctx { source, part: &part, helpers: &helpers, macros: &macros, p: &p };
    let clean = &part.clean;
    for first in finditer(&p.capture, clean, part.opening, part.end) {
        let first = Hit { kind: Kind::Capture, c: first };
        let base = first.g(clean, "base");
        if re(&format!(r"[(,]\s*(?:void|char|{FLOAT})\s*\*\s*{}\s*[,)]", st(&base))).search(signature, 0).is_none() { continue }
        let Some((captures, stores)) = ctx.staged_block(first.start(), false) else {
            let mut blocked: BTreeSet<Text> = helpers.keys().cloned().collect();
            blocked.insert(base.clone());
            if !crossed_stack.is_empty() && macros.intersection(&blocked).next().is_none() {
                let choices = ctx.split_staged_capture(&first, &crossed_stack);
                if !choices.is_empty() { return choices }
            }
            continue;
        };
        let (capture_prefix, store_prefix) = (&captures[..3], &stores[..3]);
        let local_names: BTreeSet<Text> = captures.iter().map(|m| m.g(clean, "local")).collect();
        let deltas: BTreeSet<Text> = capture_prefix.iter().map(|m| m.g(clean, "delta")).collect();
        let mut blocked: BTreeSet<Text> = local_names.clone();
        blocked.extend(helpers.keys().cloned());
        blocked.insert(base.clone());
        if local_names.iter().any(|v| declarations.iter().filter(|d| *d == v).count() != 1) || macros.intersection(&blocked).next().is_some() { continue }
        let mut result = vec![];
        if !externs.is_empty() && !local_names.iter().any(|l| re(&format!(r"(?&)\s*\(*\s*{}\b", esc(l))).search(part.body(), 0).is_some()) {
            result = ctx.inline_global(&captures, &stores, rows, &externs, &unions, &mismatched);
        }
        if !store_prefix.iter().any(|m| mismatched.contains(&m.offset(clean)))
            || deltas.iter().any(|v| declarations.iter().filter(|d| *d == v).count() != 1)
            || local_names.intersection(&deltas).next().is_some() || macros.intersection(&deltas).next().is_some() {
            if !result.is_empty() { return result }
            continue;
        }
        for capture_order in [[0usize, 1, 2], [0, 2, 1]] {
            for store_order in permutations3() {
                if capture_order == [0, 1, 2] && store_order == [0, 1, 2] { continue }
                let mut changes: Vec<Change> = vec![];
                for (group_, order) in [(capture_prefix, capture_order), (store_prefix, store_order)] {
                    let mut joined = vec![];
                    for i in order { joined.extend_from_slice(slice(source, group_[i].start(), group_[i].end())); }
                    changes.push((group_[0].start(), group_[group_.len() - 1].end(), joined));
                }
                result.push((FAMILY.to_string(), edit(source, &changes)));
            }
        }
        return result;
    }
    ctx.split_store_order(&mismatched)
}

/// `variants(source, name, rows, header='')`; `None` where the Python raises.
pub fn variants(source: &[char], name: &[char], rows: &Rows, header: &[char]) -> Option<Vec<(String, Text)>> {
    OVERFLOW.with(|o| o.set(false));
    let out = run(source, name, rows, header);
    if OVERFLOW.with(|o| o.get()) { None } else { Some(out) }
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let rows: Vec<(Text, Text, Text)> = items(a[2]).iter().map(|r| { let p = items(r); (text(p[0]), text(p[1]), text(p[2])) }).collect();
    match name {
        "measured_staged_float_order.variants" => {
            let Some(v) = variants(&text(a[0]), &text(a[1]), &rows, &text(a[3])) else { return Some("ni".into()) };
            Some(list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
