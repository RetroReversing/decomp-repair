//! Rust-only repair: m2c's stepped byte cursors over records, written back as typed records.
//!
//! m2c spells a loop over records as a byte pointer stepped by the record size, read through `M2C_FIELD(p, T *, off)`
//! and `*(T *)(p + off)`, with follower cursors `q = p + 2` stepped beside it, an inner cursor `r = p` stepped by an
//! element size over an array inside the record, and a cursor over a byte table stepped by the row length. The source
//! had `p->m`, `p->e[j].m` and `TABLE[i][j]`; the byte spellings score in the thousands where the subscripts score in the
//! hundreds, because GCC's loop.c only rebuilds the target's walks from subscripts (cal-speed/func_80092910).
//!
//! The record is typed from every access, so no JSON rule can say this: it needs the offsets and widths of all reads of
//! all the cursors at once. Two children: `p->m` with `p++`, and `base[i].m` on the outer counter.
use super::arm_flow_kit::matching;
use super::csource::{blank, find};
use super::integer_repair_support::{edit, view, View, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, Edit};
use super::{cs, escape, RustRepairMeta};
use std::collections::{BTreeMap, BTreeSet};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "stepped_record_cursor",
    families: &["stepped_record_cursor"],
    needs: &["source", "name", "header"],
    order: 101,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "stepped_record_cursor";
const NUMBER: &str = r"(?:0[xX][0-9a-fA-F]+|\d+)";

type Text = Vec<char>;

fn text(t: &[char]) -> String {
    t.iter().collect()
}

fn number(t: &str) -> Option<usize> {
    let t = t.trim();
    match t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        Some(hex) => usize::from_str_radix(hex, 16).ok(),
        None => t.parse().ok(),
    }
}

/// The bytes a value of type `t` takes, `None` for a type this cannot lay out.
fn size_of(t: &str) -> Option<usize> {
    if t.ends_with('*') {
        return Some(4);
    }
    match t {
        "s8" | "u8" | "char" => Some(1),
        "s16" | "u16" => Some(2),
        "s32" | "u32" | "f32" | "int" | "float" | "M2C_UNK" => Some(4),
        "s64" | "u64" | "f64" | "double" => Some(8),
        _ => None,
    }
}

#[derive(Clone)]
struct Loop {
    /// The `do` keyword, the body's braces and the end of its `while (...);`.
    at: usize,
    open: usize,
    close: usize,
    end: usize,
}

/// A statement `name ...;` at `from..to`.
#[derive(Clone)]
struct Statement {
    name: String,
    from: usize,
    to: usize,
    value: String,
}

struct Body<'a> {
    clean: &'a [char],
    from: usize,
    to: usize,
}

impl Body<'_> {
    fn depth(&self, from: usize, to: usize) -> i64 {
        self.clean[from..to].iter().map(|&c| (c == '{') as i64 - (c == '}') as i64).sum()
    }

    /// Every match of `pattern` in the body, as statements: group 1 the name, group 2 (when there is one) the value.
    fn statements(&self, pattern: &str) -> Vec<Statement> {
        finditer(&re_m(pattern), self.clean, self.from, self.to)
            .iter()
            // `*(u16 *)p = v;` stores through `p`: it does not assign it
            .filter(|m| {
                let before: String = self.clean[self.from..m[0].unwrap()].iter().rev().filter(|c| !c.is_whitespace()).take(2).collect();
                before != ")*"
            })
            .map(|m| Statement {
                name: text(group(self.clean, m, 1)),
                from: m[0].unwrap(),
                to: m[1].unwrap(),
                value: if m.len() > 4 && m[4].is_some() { text(group(self.clean, m, 2)).trim().to_string() } else { String::new() },
            })
            .collect()
    }

    /// The word occurrences of `name`, members of the same name aside.
    fn mentions(&self, name: &str) -> Vec<usize> {
        let n = text(&escape(&cs(name)));
        finditer(&re(&format!(r"(?<![\w.])(?<!->){n}(?!\w)")), self.clean, self.from, self.to).iter().filter_map(|m| m[0]).collect()
    }
}

/// One read or write through a cursor.
struct Access {
    from: usize,
    to: usize,
    cursor: String,
    at: usize,
    kind: String,
    index: Option<String>,
}

fn accesses(body: &Body, names: &[String]) -> Vec<Access> {
    let x = format!("(?P<x>{})(?!\\w)", names.iter().map(|n| text(&escape(&cs(n)))).collect::<Vec<_>>().join("|"));
    let t = r"(?P<t>[A-Za-z_][\w ]*?(?:\s*\*)*?)\s*\*";
    let n = format!("(?P<n>{NUMBER})");
    let patterns = [
        format!(r"M2C_FIELD\s*\(\s*\(?\s*{x}\s*\)?\s*,\s*{t}\s*,\s*{n}\s*\)"),
        format!(r"M2C_FIELD\s*\(\s*\(\s*\(\s*(?P<i>{IDENT})\s*\*\s*(?P<w>{NUMBER})\s*\)\s*\+\s*{x}\s*\)\s*,\s*{t}\s*,\s*{n}\s*\)"),
        format!(r"\*\s*\(\s*{t}\s*\)\s*\(\s*(?:\(\s*(?:char|s8|u8)\s*\*\s*\)\s*)?{x}\s*\+\s*{n}\s*\)"),
        format!(r"\*\s*\(\s*{t}\s*\)\s*{x}(?!\s*[\[(.\-+])"),
    ];
    let mut out: Vec<Access> = vec![];
    for pattern in &patterns {
        let pattern = re(pattern);
        for m in finditer(&pattern, body.clean, body.from, body.to) {
            let get = |g: &str| pattern.names.get(g).and_then(|&k| Some(text(&body.clean[m[2 * k]?..m[2 * k + 1]?])));
            let (from, to) = (m[0].unwrap(), m[1].unwrap());
            if out.iter().any(|a| from < a.to && a.from < to) {
                continue;
            }
            let kind: String = get("t").unwrap_or_default().split_whitespace().collect::<Vec<_>>().join(" ");
            let index = match (get("i"), get("w")) {
                (Some(i), Some(w)) => {
                    if number(&w) != size_of(&kind) {
                        continue;
                    }
                    Some(i)
                }
                _ => None,
            };
            let at = get("n").and_then(|n| number(&n)).unwrap_or(0);
            out.push(Access { from, to, cursor: get("x").unwrap_or_default(), at, kind, index });
        }
    }
    out
}

/// The members of a record: offset to (type, is it an array).
type Members = BTreeMap<usize, (String, bool)>;

fn member(members: &mut Members, at: usize, kind: &str, array: bool) -> Option<()> {
    let size = size_of(kind)?;
    if at % size.min(4) != 0 {
        return None;
    }
    let entry = members.entry(at).or_insert_with(|| (kind.to_string(), array));
    (size_of(&entry.0) == Some(size) && entry.1 == array).then_some(())
}

/// The fields of a struct of `size` bytes holding `members`, `inner` standing at its offset.
fn fields(members: &Members, size: usize, inner: Option<(usize, String)>) -> Option<String> {
    let mut out = String::new();
    let mut at = 0;
    let limit = inner.as_ref().map_or(size, |i| i.0);
    let offsets: Vec<usize> = members.keys().copied().collect();
    for (k, (&offset, (kind, array))) in members.iter().enumerate() {
        let width = size_of(kind)?;
        if offset < at || offset >= limit {
            return None;
        }
        if offset > at {
            out += &format!("u8 pad{at:X}[{}]; ", offset - at);
        }
        let count = if *array { (offsets.get(k + 1).copied().unwrap_or(limit) - offset) / width } else { 1 };
        if count == 0 || offset + width * count > limit {
            return None;
        }
        let space = if kind.ends_with('*') { "" } else { " " };
        out += &if *array { format!("{kind}{space}f{offset:X}[{count}]; ") } else { format!("{kind}{space}f{offset:X}; ") };
        at = offset + width * count;
    }
    if at < limit {
        out += &format!("u8 pad{at:X}[{}]; ", limit - at);
    }
    if let Some((_, declaration)) = inner {
        out += &declaration;
    }
    Some(out)
}

/// The statement's whole line when it stands alone on it, else the statement.
fn removal(source: &[char], from: usize, to: usize) -> Edit {
    let start = source[..from].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
    let stop = source[to..].iter().position(|&c| c == '\n').map_or(source.len(), |p| to + p + 1);
    let alone = source[start..from].iter().all(|c| c.is_whitespace()) && source[to..stop].iter().all(|c| c.is_whitespace());
    if alone {
        (start, stop, vec![])
    } else {
        (from, to, vec![])
    }
}

/// A byte table walked as `t = SYM` stepped by the row length outside and `r = t` stepped by one inside.
struct Table {
    edits: Vec<Edit>,
    declaration: Option<String>,
}

struct Walk {
    outer: Loop,
    inner: Option<Loop>,
    outer_counter: Option<String>,
    inner_counter: Option<String>,
}

fn counter(body: &Body, within: &Loop, zero_from: usize) -> Option<String> {
    let steps = body.statements(r"(?<![\w.>])([A-Za-z_]\w*)\s*(?:\+=\s*1|\+\+)\s*;");
    steps
        .iter()
        .filter(|s| s.from > within.open && s.to < within.close && body.depth(within.open, s.from) == 1)
        .find(|s| {
            let n = text(&escape(&cs(&s.name)));
            let sets = body.statements(&format!(r"(?<![\w.>])({n})\s*=(?!=)\s*([^;]*);"));
            sets.len() == 1 && sets[0].value == "0" && sets[0].from >= zero_from && sets[0].to <= within.at
        })
        .map(|s| s.name.clone())
}

/// The declaration `T *name;` of a byte pointer: its span and the line's indent.
fn declaration(body: &Body, name: &str) -> Option<(usize, usize)> {
    let n = text(&escape(&cs(name)));
    let found = body.statements(&format!(r"(?<![\w.>])(?:char|void|u8|s8|unsigned\s+char|signed\s+char)\s*\*\s*({n})\s*;"));
    (found.len() == 1).then(|| (found[0].from, found[0].to))
}

fn table(source: &[char], header: &[char], body: &Body, walk: &Walk, top: usize, used: &BTreeSet<String>) -> Option<Table> {
    let inner = walk.inner.as_ref()?;
    let (i, j) = (walk.outer_counter.as_ref()?, walk.inner_counter.as_ref()?);
    let outer = &walk.outer;
    let steps = body.statements(&format!(r"(?<![\w.>])([A-Za-z_]\w*)\s*\+=\s*({NUMBER})\s*;"));
    let sets = body.statements(r"(?<![\w.>])([A-Za-z_]\w*)\s*=(?!=)\s*([^;]*);");
    for step in &steps {
        let inside = step.from > outer.open && step.to < outer.close && body.depth(outer.open, step.from) == 1;
        let row = number(&step.value)?;
        if !inside || used.contains(&step.name) {
            continue;
        }
        let own: Vec<&Statement> = sets.iter().filter(|s| s.name == step.name).collect();
        if own.len() != 1 || own[0].to > outer.at {
            continue;
        }
        let symbol = own[0].value.trim_start_matches('&').trim().to_string();
        if symbol.is_empty() || !symbol.chars().all(|c| c.is_alphanumeric() || c == '_') || symbol.starts_with(|c: char| c.is_ascii_digit()) {
            continue;
        }
        let copies: Vec<&Statement> = sets.iter().filter(|s| s.value == step.name && s.from > outer.open && s.to < inner.at).collect();
        let [copy] = copies[..] else { continue };
        let own_sets = sets.iter().filter(|s| s.name == copy.name).count();
        let ones = body.statements(&format!(r"(?<![\w.>])({})\s*(?:\+=\s*1|\+\+)\s*;", text(&escape(&cs(&copy.name)))));
        if own_sets != 1 || ones.len() != 1 || !(ones[0].from > inner.open && ones[0].to < inner.close) {
            continue;
        }
        let reads = accesses(body, std::slice::from_ref(&copy.name));
        let kind = reads.first().map(|a| a.kind.clone())?;
        if size_of(&kind) != Some(1) || reads.iter().any(|a| a.at != 0 || a.kind != kind || a.from < inner.open || a.to > inner.close) {
            continue;
        }
        let (Some(first), Some(second)) = (declaration(body, &step.name), declaration(body, &copy.name)) else { continue };
        // every mention of the two cursors is one of the statements above or a read
        let covered = |at: usize, spans: &[(usize, usize)]| spans.iter().any(|&(a, b)| a <= at && at < b);
        let walker = [first, (own[0].from, own[0].to), (step.from, step.to), (copy.from, copy.to)];
        let mut reader = vec![second, (copy.from, copy.to), (ones[0].from, ones[0].to)];
        reader.extend(reads.iter().map(|a| (a.from, a.to)));
        if body.mentions(&step.name).iter().any(|&at| !covered(at, &walker)) || body.mentions(&copy.name).iter().any(|&at| !covered(at, &reader)) {
            continue;
        }
        // the symbol is the file's own to type: named nowhere else and not by the header
        let s = text(&escape(&cs(&symbol)));
        let word = re(&format!(r"(?<![\w.]){s}(?!\w)"));
        if body.mentions(&symbol).len() != 1 || word.search(&blank(header), 0).is_some() {
            continue;
        }
        let extern_re = re_m(&format!(r"^[ \t]*extern\s+(?:s8|u8|char)\s+{s}\s*(?:\[\s*\])?\s*;"));
        let whole = blank(source);
        let declared: Vec<_> = finditer(&extern_re, &whole, 0, top);
        let mentioned = finditer(&word, &whole, 0, top).len();
        if mentioned != declared.len() || declared.len() > 1 {
            continue;
        }
        let typed = format!("extern {kind} {symbol}[][{row}];");
        let mut edits: Vec<Edit> = vec![];
        for (a, b) in [first, (own[0].from, own[0].to), (step.from, step.to), (copy.from, copy.to), second, (ones[0].from, ones[0].to)] {
            edits.push(removal(source, a, b));
        }
        edits.extend(reads.iter().map(|a| (a.from, a.to, cs(&format!("{symbol}[{i}][{j}]")))));
        let declaration = match declared.first() {
            Some(m) => {
                edits.push((m[0].unwrap(), m[1].unwrap(), cs(&typed)));
                None
            }
            None => Some(typed),
        };
        return Some(Table { edits, declaration });
    }
    None
}

/// The children for one record cursor `step` of loop `outer`.
fn record(source: &[char], header: &[char], part: &View, body: &Body, name: &str, loops: &[Loop], outer: &Loop, step: &Statement) -> Option<Vec<Text>> {
    let p = step.name.clone();
    let size = number(&step.value).filter(|&k| k >= 4)?;
    let sets = body.statements(r"(?<![\w.>])([A-Za-z_]\w*)\s*=(?!=)\s*([^;]*);");
    let steps = body.statements(&format!(r"(?<![\w.>])([A-Za-z_]\w*)\s*\+=\s*({NUMBER})\s*;"));
    let own: Vec<&Statement> = sets.iter().filter(|s| s.name == p).collect();
    if own.len() != 1 || own[0].to > outer.at || steps.iter().filter(|s| s.name == p).count() != 1 {
        return None;
    }
    let start = own[0];
    let p_declared = declaration(body, &p)?;
    let in_outer = |s: &Statement| s.from > outer.open && s.to < outer.close && body.depth(outer.open, s.from) == 1;
    let offset_of = |value: &str, base: &str| -> Option<usize> {
        if value == base {
            return Some(0);
        }
        number(value.strip_prefix(base)?.trim_start().strip_prefix('+')?)
    };
    // a cursor that starts at another one stepped the same way is its follower, not a record of its own
    if steps.iter().any(|s| s.name != p && in_outer(s) && number(&s.value) == Some(size) && offset_of(&start.value, &s.name).is_some()) {
        return None;
    }
    // followers: `q = p + c` before the loop, stepped like p
    let mut shift: BTreeMap<String, usize> = BTreeMap::from([(p.clone(), 0)]);
    let mut gone: Vec<(usize, usize)> = vec![];
    for q in steps.iter().filter(|s| s.name != p && in_outer(s) && number(&s.value) == Some(size)) {
        let mine: Vec<&Statement> = sets.iter().filter(|s| s.name == q.name).collect();
        let [set] = mine[..] else { continue };
        let Some(c) = offset_of(&set.value, &p) else { continue };
        if set.from < start.to || set.to > outer.at || steps.iter().filter(|s| s.name == q.name).count() != 1 {
            continue;
        }
        let Some(declared) = declaration(body, &q.name) else { continue };
        shift.insert(q.name.clone(), c);
        gone.extend([declared, (set.from, set.to), (q.from, q.to)]);
    }
    // inner cursors: `r = p` in the body, stepped by the element size in a loop of its own
    let mut elements: BTreeMap<String, usize> = BTreeMap::new();
    let (mut inner, mut element) = (None, 0usize);
    for set in sets.iter().filter(|s| s.from > outer.open && s.to < outer.close) {
        let Some(c) = offset_of(&set.value, &p) else { continue };
        if set.name == p || shift.contains_key(&set.name) || sets.iter().filter(|s| s.name == set.name).count() != 1 {
            continue;
        }
        let mine: Vec<&Statement> = steps.iter().filter(|s| s.name == set.name).collect();
        let [r] = mine[..] else { continue };
        let Some(within) = loops.iter().find(|l| l.at > set.to && l.end <= outer.close && r.from > l.open && r.to < l.close) else { continue };
        let stride = number(&r.value)?;
        if body.depth(within.open, r.from) != 1 || inner.as_ref().is_some_and(|l: &Loop| l.at != within.at) || element != 0 && element != stride {
            continue;
        }
        let Some(declared) = declaration(body, &set.name) else { continue };
        (inner, element) = (Some(within.clone()), stride);
        elements.insert(set.name.clone(), c);
        gone.extend([declared, (set.from, set.to), (r.from, r.to)]);
    }
    let walk = Walk {
        outer: outer.clone(),
        inner: inner.clone(),
        outer_counter: counter(body, outer, part.opening),
        inner_counter: inner.as_ref().and_then(|l| counter(body, l, outer.open)),
    };
    if inner.is_some() && walk.inner_counter.is_none() {
        return None;
    }
    let names: Vec<String> = shift.keys().chain(elements.keys()).cloned().collect();
    let found = accesses(body, &names);
    // a record is read through its own cursor or a follower: a walk only its copies read is a table's
    if !found.iter().any(|a| shift.contains_key(&a.cursor)) {
        return None;
    }
    // every mention of a cursor is an access or one of the statements taken apart
    for cursor in &names {
        // testing a cursor against null says nothing about its type
        let n = text(&escape(&cs(cursor)));
        let tests = finditer(&re(&format!(r"(?<![\w.>)*]){n}\s*[!=]=\s*(?:NULL|0)(?!\w)")), body.clean, body.from, body.to);
        let spans: Vec<(usize, usize)> = found
            .iter()
            .map(|a| (a.from, a.to))
            .chain(tests.iter().map(|m| (m[0].unwrap(), m[1].unwrap())))
            .chain(gone.iter().copied())
            .chain([p_declared, (start.from, start.to), (step.from, step.to)])
            .collect();
        if body.mentions(cursor).iter().any(|&at| !spans.iter().any(|&(a, b)| a <= at && at < b)) {
            return None;
        }
    }
    if found.iter().any(|a| a.from < outer.open || a.to > outer.end) {
        return None;
    }
    if let Some(l) = &inner {
        if found.iter().any(|a| elements.contains_key(&a.cursor) && (a.from < l.open || a.to > l.end)) {
            return None;
        }
    }
    // where the element array starts: the lowest offset an inner cursor reads, on a word
    let lowest = found.iter().filter_map(|a| elements.get(&a.cursor).map(|c| a.at + c)).min();
    let first = lowest.map(|at| at - at % 4);
    let (mut outer_members, mut element_members) = (Members::new(), Members::new());
    for a in &found {
        match (elements.get(&a.cursor), first) {
            (Some(c), Some(first)) => {
                let at = (a.at + c).checked_sub(first).filter(|&at| at + size_of(&a.kind).unwrap_or(element) <= element)?;
                if a.index.is_some() {
                    return None;
                }
                member(&mut element_members, at, &a.kind, false)?;
            }
            _ => member(&mut outer_members, a.at + shift.get(&a.cursor)?, &a.kind, a.index.is_some())?,
        }
    }
    let (record_type, element_type) = (format!("Rec_{name}"), format!("Elem_{name}"));
    let mut types = String::new();
    let tail = match first {
        Some(first) => {
            let room = size.checked_sub(first).filter(|r| r % element == 0 && *r > 0)?;
            types += &format!("typedef struct {{ {}}} {element_type};\n", fields(&element_members, element, None)?);
            Some((first, format!("{element_type} e[{}]; ", room / element)))
        }
        None => None,
    };
    types += &format!("typedef struct {{ {}}} {record_type};\n", fields(&outer_members, size, tail)?);

    let top = find(source, &cs(name))?.0;
    let top = source[..top.min(source.len())].iter().rposition(|&c| c == '\n').map_or(0, |at| at + 1);
    let used: BTreeSet<String> = names.iter().cloned().collect();
    let table = table(source, header, body, &walk, top, &used);
    if let Some(extra) = table.as_ref().and_then(|t| t.declaration.as_ref()) {
        types = format!("{extra}\n{types}");
    }

    let value = text(&source[start.from..start.to]);
    let value = value.split_once('=')?.1.trim_end_matches(';').trim().to_string();
    let spelled = text(&source[p_declared.0..p_declared.1]);
    let star = spelled.find('*')?;
    let mut out = vec![];
    for indexed in [false, true] {
        let i = walk.outer_counter.clone();
        if indexed && i.is_none() {
            break;
        }
        let base = match (&i, indexed) {
            (Some(i), true) => format!("{p}[{i}]."),
            _ => format!("{p}->"),
        };
        let mut edits: Vec<Edit> = vec![(top, top, cs(&types))];
        edits.push((p_declared.0, p_declared.1, cs(&format!("{record_type} {}", &spelled[star..]))));
        edits.push((start.from, start.to, cs(&format!("{p} = ({record_type} *) ({value});"))));
        edits.push(if indexed { removal(source, step.from, step.to) } else { (step.from, step.to, cs(&format!("{p}++;"))) });
        edits.extend(gone.iter().map(|&(a, b)| removal(source, a, b)));
        for a in &found {
            let (members, at, path) = match (elements.get(&a.cursor), first) {
                (Some(c), Some(first)) => {
                    let j = walk.inner_counter.as_ref()?;
                    (&element_members, a.at + c - first, format!("{base}e[{j}]."))
                }
                _ => (&outer_members, a.at + shift.get(&a.cursor)?, base.clone()),
            };
            let (kind, _) = members.get(&at)?;
            let mut place = format!("{path}f{at:X}");
            if let Some(index) = &a.index {
                place += &format!("[{index}]");
            }
            if kind != &a.kind {
                place = format!("(*({} *) &{place})", a.kind);
            }
            edits.push((a.from, a.to, cs(&place)));
        }
        if let Some(t) = &table {
            edits.extend(t.edits.iter().cloned());
        }
        out.push(edit(source, &edits));
    }
    Some(out)
}

/// A step staged through a copy, `do { old = p; } while (0); ... p = old + K;`, written `p += K;` again: the copy's
/// declaration, the barrier and the step are all that may name `old`.
fn unstaged(source: &[char], name: &[char]) -> Text {
    let Some(part) = view(source, name) else { return source.to_vec() };
    let body = Body { clean: &part.clean, from: part.opening + 1, to: part.end.saturating_sub(1) };
    let barrier = re(&format!(r"do\s*\{{\s*(?P<old>{IDENT})\s*=\s*(?P<p>{IDENT})\s*;\s*\}}\s*while\s*\(\s*0\s*\)\s*;"));
    for m in finditer(&barrier, body.clean, body.from, body.to) {
        let (old, p) = (text(group(body.clean, &m, 1)), text(group(body.clean, &m, 2)));
        let steps = body.statements(&format!(r"(?<![\w.>])({p})\s*=(?!=)\s*({old}\s*\+\s*{NUMBER})\s*;"));
        let (Some((from, to)), [step]) = (declaration(&body, &old), &steps[..]) else { continue };
        if body.mentions(&old).len() != 3 || step.from < m[1].unwrap() {
            continue;
        }
        let by = step.value.split_once('+').map_or("", |v| v.1.trim());
        let edits = [removal(source, from, to), removal(source, m[0].unwrap(), m[1].unwrap()), (step.from, step.to, cs(&format!("{p} += {by};")))];
        return edit(source, &edits);
    }
    source.to_vec()
}

/// `variants(source, name, header)`.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(String, Text)> {
    let source = &unstaged(source, name)[..];
    let Some(part) = view(source, name) else { return vec![] };
    let body = Body { clean: &part.clean, from: part.opening + 1, to: part.end.saturating_sub(1) };
    let loops: Vec<Loop> = finditer(&re(r"\bdo\s*\{"), body.clean, body.from, body.to)
        .iter()
        .filter_map(|m| {
            let (at, open) = (m[0]?, m[1]? - 1);
            let close = matching(body.clean, open)?;
            let tail = re(r"\s*while\s*\(").match_at(&body.clean[close + 1..body.to], 0)?;
            let condition = matching(body.clean, close + tail[1]?)?;
            let end = condition + body.clean[condition..body.to].iter().position(|&c| c == ';')? + 1;
            Some(Loop { at, open, close, end })
        })
        .collect();
    let steps = body.statements(&format!(r"(?<![\w.>])([A-Za-z_]\w*)\s*\+=\s*({NUMBER})\s*;"));
    let name = text(name);
    for outer in &loops {
        for step in steps.iter().filter(|s| s.from > outer.open && s.to < outer.close && body.depth(outer.open, s.from) == 1) {
            if let Some(children) = record(source, header, &part, &body, &name, &loops, outer, step) {
                return children.into_iter().map(|c| (FAMILY.to_string(), c)).collect();
            }
        }
    }
    vec![]
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "stepped_record_cursor.variants" => {
            let header = a.get(2).map_or(vec![], |h| text_argument(h));
            let got = variants(&text_argument(a[0]), &text_argument(a[1]), &header);
            Some(list(&got, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}

fn text_argument(a: &str) -> Text {
    super::fmt::text(a)
}

#[cfg(test)]
mod tests {
    use super::*;

    const WALK: &str = "extern s8 D_80001000;\nextern char *D_80002000;\n\nvoid f(void) {\n    char *var_a1;\n    char *var_a2;\n    char *var_a3;\n    char *var_t2;\n    char *var_t5;\n    s32 var_t0;\n    s32 var_t6;\n\n    var_t2 = D_80002000;\n    var_t6 = 0;\n    var_t5 = &D_80001000;\n    var_a2 = var_t2 + 2;\n    do {\n        *(u16 *)var_a2 = 1;\n        var_t0 = 0;\n        if (*(s16 *)var_t2 > 0) {\n            var_a1 = var_t2;\n            var_a3 = var_t5;\n            do {\n                M2C_FIELD(var_a1, f32 *, 8) = g(*(s8 *)var_a3);\n                M2C_FIELD(var_a1, s8 *, 0xF) = 0;\n                var_a3 += 1;\n                var_t0 += 1;\n                var_a1 += 8;\n            } while (var_t0 < *(s16 *)var_t2);\n        }\n        var_a2 += 0x18;\n        var_t2 += 0x18;\n        var_t6 += 1;\n        var_t5 += 4;\n    } while (var_t6 < 3);\n}\n";

    fn run(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f"), &cs("")).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn nested_cursors_become_a_typed_record_an_element_array_and_a_table() {
        let got = run(WALK);
        assert_eq!(got.len(), 2);
        let pointer = &got[0];
        assert!(pointer.contains("typedef struct { f32 f0; u8 pad4[3]; s8 f7; } Elem_f;\n"), "{pointer}");
        assert!(pointer.contains("typedef struct { s16 f0; u16 f2; u8 pad4[4]; Elem_f e[2]; } Rec_f;\n"), "{pointer}");
        assert!(pointer.contains("extern s8 D_80001000[][4];"), "{pointer}");
        assert!(pointer.contains("Rec_f *var_t2;") && pointer.contains("var_t2 = (Rec_f *) (D_80002000);") && pointer.contains("var_t2++;"), "{pointer}");
        assert!(pointer.contains("var_t2->f2 = 1;") && pointer.contains("var_t2->e[var_t0].f0 = g(D_80001000[var_t6][var_t0]);"), "{pointer}");
        for gone in ["var_a1", "var_a2", "var_a3", "var_t5"] {
            assert!(!pointer.contains(gone), "{gone}: {pointer}");
        }
        assert!(got[1].contains("var_t2[var_t6].e[var_t0].f7 = 0;") && !got[1].contains("var_t2++"), "{}", got[1]);
    }

    #[test]
    fn a_null_test_and_a_step_staged_through_a_copy_are_taken() {
        let source = WALK
            .replace("    var_t6 = 0;\n", "    var_t6 = 0;\n    if (var_t2 != NULL) {\n        g(0);\n    }\n")
            .replace("    char *var_t5;\n", "    char *var_t5;\n    char *old;\n")
            .replace("        var_t2 += 0x18;\n", "        do { old = var_t2; } while (0);\n        var_t2 = old + 0x18;\n");
        let got = run(&source);
        assert_eq!(got.len(), 2);
        assert!(got[0].contains("var_t2++;") && !got[0].contains("old") && got[0].contains("var_t2 != NULL"), "{}", got[0]);
    }

    #[test]
    fn a_cursor_used_any_other_way_is_left_alone() {
        assert!(run(&WALK.replace("*(u16 *)var_a2 = 1;", "h(var_t2);")).is_empty());
        assert!(run(&WALK.replace("var_t2 = D_80002000;", "var_t2 = D_80002000;\n    var_t2 = var_t2;")).is_empty());
        assert!(run(&WALK.replace("M2C_FIELD(var_a1, s8 *, 0xF) = 0;", "M2C_FIELD(var_a1, s32 *, 8) = 0;")).iter().all(|c| !c.is_empty()));
    }
}
