//! Rust-only repair: constant work-RAM accesses written as members of one record at the address the target loads.
//!
//! agbcc and old_agbcc fold `*(s32 *)((s8 *)(void *)0x03005240 + 4)` (m2c's field spelling on a fixed address) or the
//! plain `*(s32 *)0x03005244` into one constant address, each loaded from the literal pool or derived from a nearby
//! constant by an add. Where the target loads the record's base into one register and reaches every field as
//! `[rB, #K]`, the game wrote a record: a member of `((struct R *)0x03005240)` is a base plus an offset, and the
//! offset stays in the instruction.
//!
//! The record is never guessed from the draft: an access is moved into it only when the target has a load or store of
//! the same width at that offset from that pool word. A local that only ever holds the base (`p = (void *)0x03005240`)
//! counts as the base, and is removed once nothing reads it.
//!
//! Children: every such access through the record (one record per base); the same without the `do { } while (0)`
//! fences a search added and with each run of constant stores to the record in the target's store order; the reorder
//! alone; both of the first two with a code symbol that is declared as data stored by address; with several bases,
//! each record on its own; and, where the target keeps `base + S` in a register and the source names that address,
//! records of size S each written through a pointer derived from the first (two and three 0x2C-byte records set up by
//! 66- and 84-instruction functions: 4950, 7895 and 8015 -> 0).
//!
//! A GBA game (old_agbcc, `-mthumb-interwork -O2`), from the saved bests in one step: a 24-instruction script check
//! 1010 -> 0, an 84-instruction fade step 1050 -> 0, two 38-instruction record initialisers 1970 -> 0, and three
//! 42-instruction ones 2675..3225 -> 0 with the ordered child; a 40-instruction clamp-and-store 975 -> 60.
use super::integer_repair_support::{edit, split_args, view, View};
use super::pattern_repairs::{close, re, re_m, Edit};
use super::{cs, escape, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "fixed_address_record_view",
    families: &["fixed_address_record_view"],
    needs: &["source", "name", "asm"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &["arm", "thumb"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "fixed_address_record_view";
const LIMIT: usize = 12;
type Text = Vec<char>;

fn s(t: &[char]) -> String {
    t.iter().collect()
}

/// A literal number, with C suffixes.
pub(super) fn number(word: &str) -> Option<i64> {
    let word = word.trim().trim_end_matches(['u', 'U', 'l', 'L']);
    match word.strip_prefix("0x").or_else(|| word.strip_prefix("0X")) {
        Some(hex) => i64::from_str_radix(hex, 16).ok(),
        None => word.parse().ok(),
    }
}

/// External and internal work RAM.
fn work_ram(address: i64) -> bool {
    (0x0200_0000..0x0400_0000).contains(&address)
}

/// One load or store in the target through a register holding a work-RAM pool word.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Access {
    base: i64,
    offset: i64,
    width: i64,
    store: bool,
    /// how far past the pool word the register itself points
    via: i64,
}

fn register(word: &str) -> Option<usize> {
    match word {
        "sb" => Some(9),
        "sl" => Some(10),
        "fp" => Some(11),
        "ip" => Some(12),
        "sp" => Some(13),
        "lr" => Some(14),
        "pc" => Some(15),
        _ => word.strip_prefix('r')?.parse().ok().filter(|&n| n < 16),
    }
}

struct Line {
    op: String,
    words: Vec<String>,
    literal: Option<i64>,
    joined: bool,
}

fn parse(asm: &str) -> Vec<Line> {
    let value = |text: &str| number(text.trim().trim_start_matches('='));
    let pool: Vec<(String, Option<i64>)> = asm
        .lines()
        .filter_map(|line| line.split_once(": .4byte"))
        .map(|(label, word)| (label.trim().to_string(), value(word.split('@').next().unwrap_or(""))))
        .collect();
    let mut out = vec![];
    let mut joined = false;
    for line in asm.lines() {
        let (code, comment) = line.split_once('@').unwrap_or((line, ""));
        let mut words: Vec<String> = code.replace(',', " ").split_whitespace().map(str::to_string).collect();
        if words.first().is_some_and(|w| w.ends_with(':')) {
            words.remove(0);
            joined |= !out.is_empty() && !words.first().is_some_and(|w| w.starts_with('.'));
        }
        if words.is_empty() || words[0].starts_with('.') || words[0].contains("func_start") {
            continue;
        }
        let op = words.remove(0);
        let mut literal = None;
        if op == "ldr" && words.len() == 2 && !words[1].starts_with('[') {
            literal = value(comment).or_else(|| value(&words[1])).or_else(|| pool.iter().find(|p| p.0 == words[1]).and_then(|p| p.1));
        }
        out.push(Line { op, words, literal, joined });
        joined = false;
    }
    out
}

/// The registers an instruction changes.
fn written(line: &Line) -> Vec<usize> {
    let op = line.op.as_str();
    if op == "bl" || op == "blx" {
        return vec![0, 1, 2, 3, 12, 14];
    }
    if op.starts_with("str") || matches!(op, "cmp" | "cmn" | "tst" | "nop" | "push" | "pop") || (op.starts_with('b') && !op.starts_with("bic")) {
        return vec![];
    }
    line.words.first().and_then(|w| register(w.trim_end_matches('!'))).into_iter().collect()
}

fn width(op: &str) -> Option<i64> {
    match op {
        "ldr" | "str" => Some(4),
        "ldrh" | "strh" | "ldsh" | "ldrsh" => Some(2),
        "ldrb" | "strb" | "ldsb" | "ldrsb" => Some(1),
        _ => None,
    }
}

fn target(asm: &str) -> Vec<Access> {
    let lines = parse(asm);
    // a register written once in the whole function keeps its value across joins
    let mut writes = [0usize; 16];
    lines.iter().for_each(|l| written(l).iter().for_each(|&r| writes[r] += 1));
    let mut held: [Option<(i64, i64)>; 16] = [None; 16];
    let mut out = vec![];
    for line in &lines {
        if line.joined {
            for r in 0..16 {
                if writes[r] > 1 {
                    held[r] = None;
                }
            }
        }
        let words: Vec<&str> = line.words.iter().map(String::as_str).collect();
        if let (Some(w), true) = (width(&line.op), words.len() >= 2 && words[1].starts_with('[')) {
            let base = register(words[1].trim_start_matches('[').trim_end_matches(']'));
            let offset = match words.get(2) {
                None => Some(0),
                Some(o) => number(o.trim_start_matches('#').trim_end_matches(']')),
            };
            if let (Some((address, delta)), Some(offset)) = (base.and_then(|b| held[b]), offset) {
                out.push(Access { base: address, offset: delta + offset, width: w, store: line.op.starts_with("str"), via: delta });
            }
        }
        let next = match (line.op.as_str(), &words[..]) {
            ("ldr", [_, _]) => line.literal.filter(|&v| work_ram(v)).map(|v| (v, 0)),
            ("mov" | "movs" | "adds" | "add", [_, from]) if register(from).is_some() && line.op.starts_with("mov") => held[register(from).unwrap()],
            ("add" | "adds", [to, step]) if step.starts_with('#') => {
                register(to).and_then(|r| held[r]).zip(number(&step[1..])).map(|((a, d), k)| (a, d + k))
            }
            ("add" | "adds", [_, from, step]) if step.starts_with('#') => {
                register(from).and_then(|r| held[r]).zip(number(&step[1..])).map(|((a, d), k)| (a, d + k))
            }
            _ => None,
        };
        for r in written(line) {
            held[r] = None;
        }
        if let (Some(value), Some(r)) = (next, words.first().and_then(|w| register(w))) {
            held[r] = Some(value);
        }
    }
    out
}

/// `e` without parentheses around the whole of it.
pub(super) fn unwrapped(mut e: &str) -> &str {
    loop {
        e = e.trim();
        let Some(inner) = e.strip_prefix('(').and_then(|x| x.strip_suffix(')')) else { return e };
        let mut depth = 0i64;
        for c in inner.chars() {
            depth += match c {
                '(' => 1,
                ')' => -1,
                _ => 0,
            };
            if depth < 0 {
                return e;
            }
        }
        e = inner;
    }
}

/// A constant (or a local that only holds one) behind casts: its address, and the type of the outermost cast.
fn constant(e: &str, aliases: &[(String, i64)]) -> Option<(i64, Option<String>)> {
    let e = unwrapped(e);
    let cast = re(r"^\(\s*(?P<t>(?:(?:const|volatile|struct|unsigned|signed)\s+)*[A-Za-z_]\w*[\s*]*)\)\s*(?=[A-Za-z_(0-9])");
    let t = cs(e);
    if let Some(m) = cast.search(&t, 0) {
        let rest = s(&t[m[1].unwrap()..]);
        let kind = s(&t[m[2].unwrap()..m[3].unwrap()]);
        return constant(&rest, aliases).map(|(a, _)| (a, Some(kind.split_whitespace().collect::<String>())));
    }
    if let Some((_, a)) = aliases.iter().find(|(n, _)| n == e) {
        return Some((*a, None));
    }
    number(e).filter(|&a| work_ram(a)).map(|a| (a, None))
}

/// Whether adding to a value of this cast type steps in bytes.
fn byte_steps(kind: Option<&str>, literal: bool) -> bool {
    match kind {
        None => literal,
        Some(k) => matches!(k, "u8*" | "s8*" | "char*" | "unsignedchar*" | "signedchar*" | "void*" | "u32" | "s32" | "int"),
    }
}

/// The address a pointer expression names: a constant, or a byte-stepped constant plus a number.
fn address(e: &str, aliases: &[(String, i64)]) -> Option<i64> {
    let e = unwrapped(e);
    let mut depth = 0i64;
    let mut plus = None;
    for (i, c) in e.char_indices() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            '+' if depth == 0 => plus = Some(i),
            _ => {}
        }
    }
    let Some(i) = plus else { return constant(e, aliases).map(|(a, _)| a) };
    let step = number(&e[i + 1..])?;
    let left = unwrapped(&e[..i]);
    let (a, kind) = constant(left, aliases)?;
    byte_steps(kind.as_deref(), number(left).is_some()).then_some(a + step)
}

/// The size of a member of this type; `None` for records and anything unknown.
pub(super) fn size(kind: &str) -> Option<i64> {
    if kind.contains(['(', '[']) {
        return None;
    }
    if kind.ends_with('*') {
        return Some(4);
    }
    match kind.split_whitespace().last()? {
        "s8" | "u8" | "char" | "M2C_UNK8" => Some(1),
        "s16" | "u16" | "short" | "M2C_UNK16" => Some(2),
        "s32" | "u32" | "int" | "long" | "f32" | "float" | "M2C_UNK" | "M2C_UNK32" => Some(4),
        _ => None,
    }
}

/// One access in the source: its span, address and type.
struct Use {
    start: usize,
    end: usize,
    address: i64,
    kind: String,
}

/// `T *` (the pointer cast of an access) as the type it reads.
fn pointee(cast: &str) -> Option<String> {
    let kind = cast.trim().strip_suffix('*')?.split_whitespace().collect::<Vec<_>>().join(" ");
    (!kind.is_empty()).then_some(kind)
}

fn uses(part: &View, aliases: &[(String, i64)]) -> Vec<Use> {
    let t = &part.clean;
    let mut out: Vec<Use> = vec![];
    let field = re(r"\bM2C_FIELD\s*\(");
    for m in field.find_all(&t[part.opening..part.end]) {
        let start = part.opening + m[0].unwrap();
        let open = part.opening + m[1].unwrap() - 1;
        let Some(end) = close(t, open, '(', ')') else { continue };
        let inner = &t[open + 1..end - 1];
        let args: Vec<String> = split_args(inner).iter().map(|&(a, b)| s(&inner[a..b]).trim().to_string()).collect();
        let [base, cast, offset] = &args[..] else { continue };
        let (Some((base, _)), Some(kind), Some(offset)) = (constant(base, aliases), pointee(cast), number(offset)) else { continue };
        out.push(Use { start, end, address: base + offset, kind });
    }
    let deref = re(r"\*\s*\(\s*(?P<t>(?:(?:const|volatile|struct|unsigned|signed)\s+)*[A-Za-z_]\w*\s*(?:\*\s*)+)\)\s*(?=\(|0[xX])");
    let literal = re(r"^0[xX][0-9A-Fa-f]+[uUlL]*");
    for m in deref.find_all(&t[part.opening..part.end]) {
        let start = part.opening + m[0].unwrap();
        let at = part.opening + m[1].unwrap();
        let cast = s(&t[part.opening + m[2].unwrap()..part.opening + m[3].unwrap()]);
        let (end, operand) = if t[at] == '(' {
            let Some(end) = close(t, at, '(', ')') else { continue };
            (end, s(&t[at + 1..end - 1]))
        } else {
            let Some(hit) = literal.search(&t[at..part.end], 0) else { continue };
            let end = at + hit[1].unwrap();
            (end, s(&t[at..end]))
        };
        // `*(T *)(x)->m` and `*(T *)(x)[i]` read through the postfix, not the constant
        let after: String = t[end..part.end].iter().skip_while(|c| c.is_whitespace()).take(2).collect();
        if after.starts_with(['[', '.', '(']) || after == "->" {
            continue;
        }
        let (Some(address), Some(kind)) = (address(&operand, aliases), pointee(&cast)) else { continue };
        out.push(Use { start, end, address, kind });
    }
    out.sort_by_key(|u| u.start);
    out
}

/// Locals assigned one work-RAM constant and nothing else.
fn aliases(part: &View) -> Vec<(String, i64)> {
    let body = &part.clean[part.opening..part.end];
    let set = re(r"(?<![\w.>*])(?P<l>[A-Za-z_]\w*)\s*=\s*(?P<v>(?:\(\s*[A-Za-z_][\w\s]*\**\s*\)\s*|\(\s*)*0[xX]0?[23][0-9A-Fa-f]{6}\s*\)*)\s*;");
    let mut out = vec![];
    for m in set.find_all(body) {
        let name = s(&body[m[2].unwrap()..m[3].unwrap()]);
        let Some((a, _)) = constant(&s(&body[m[4].unwrap()..m[5].unwrap()]), &[]) else { continue };
        let word = escape(&cs(&name)).iter().collect::<String>();
        let writes = re(&format!(r"(?<![\w.>]){word}\s*(?:[+\-*/%&|^]|<<|>>)?=(?!=)|(?:\+\+|--)\s*{word}\b|(?<![\w.>]){word}\s*(?:\+\+|--)|(?&)\s*{word}\b"));
        let declared = re(&format!(r"(?:\bchar|\bvoid|\b[su](?:8|16|32)|\bM2C_UNK\d*|\bint)\s*\**\s*{word}\s*;"));
        if writes.find_all(body).len() == 1 && declared.search(body, 0).is_some() {
            out.push((name, a));
        }
    }
    out
}

/// A member the record gets: its offset, type, and whether the target stores or loads it there.
type Member = (i64, String);

struct Record {
    base: i64,
    members: Vec<Member>,
    edits: Vec<Edit>,
}

fn tag(base: i64) -> String {
    format!("FixedRec_{base:08X}")
}

fn records(found: &[Use], seen: &[Access]) -> Vec<Record> {
    // each use's record: the target reaches its address at an offset from this pool word, at this width
    let home = |u: &Use| -> Option<i64> {
        let w = size(&u.kind)?;
        let bases = seen.iter().filter(|a| a.base + a.offset == u.address && a.width == w && a.offset >= 0);
        bases.clone().filter(|a| a.offset > 0).map(|a| a.base).max().or_else(|| bases.map(|a| a.base).next())
    };
    let homes: Vec<Option<i64>> = found.iter().map(home).collect();
    let mut bases: Vec<i64> = homes.iter().zip(found).filter_map(|(h, u)| h.filter(|&b| u.address > b)).collect();
    bases.sort();
    bases.dedup();
    let mut out = vec![];
    for base in bases {
        // a use at the base itself belongs to this record when the target reads it there
        let mine: Vec<&Use> = found
            .iter()
            .zip(&homes)
            .filter(|(u, h)| **h == Some(base) || u.address == base && seen.iter().any(|a| a.base == base && a.offset == 0 && Some(a.width) == size(&u.kind)))
            .map(|(u, _)| u)
            .collect();
        let mut members: Vec<Member> = vec![];
        for u in &mine {
            let offset = u.address - base;
            if !members.iter().any(|m| m.0 == offset) {
                members.push((offset, u.kind.clone()));
            }
        }
        members.sort_by_key(|m| m.0);
        let mut end = 0;
        members.retain(|(offset, kind)| {
            let fits = *offset >= end && offset % size(kind).unwrap_or(1) == 0;
            if fits {
                end = offset + size(kind).unwrap_or(0);
            }
            fits
        });
        let edits = mine
            .iter()
            .filter(|u| members.iter().any(|m| m.0 == u.address - base && m.1 == u.kind))
            .map(|u| (u.start, u.end, cs(&format!("(((struct {} *)0x{base:08X})->m{:X})", tag(base), u.address - base))))
            .collect();
        out.push(Record { base, members, edits });
    }
    out
}

fn declaration(record: &Record) -> String {
    let mut body = String::new();
    let mut end = 0;
    for (offset, kind) in &record.members {
        if *offset > end {
            body.push_str(&format!(" u8 pad{end:X}[0x{:X}];", offset - end));
        }
        let gap = if kind.ends_with('*') { "" } else { " " };
        body.push_str(&format!(" {kind}{gap}m{offset:X};"));
        end = offset + size(kind).unwrap_or(0);
    }
    format!("struct {} {{{body} }};\n", tag(record.base))
}

/// The span to delete for the statement `a..b`: its whole line when it stands alone on one.
pub(super) fn whole_line(t: &[char], mut a: usize, mut b: usize) -> (usize, usize) {
    let before = t[..a].iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1);
    let after = t[b..].iter().position(|&c| c == '\n').map_or(t.len(), |i| b + i + 1);
    if t[before..a].iter().chain(&t[b..after]).all(|c| c.is_whitespace()) {
        (a, b) = (before, after);
    }
    (a, b)
}

/// `source` without the aliases nothing reads any more: their declaration and their one assignment.
fn drop_unread(source: Text, name: &[char], names: &[(String, i64)]) -> Text {
    let mut text = source;
    for (alias, _) in names {
        let Some(part) = view(&text, name) else { break };
        let word = escape(&cs(alias)).iter().collect::<String>();
        let body = &part.clean[part.opening..part.end];
        if re(&format!(r"(?<![\w.>]){word}\b")).find_all(body).len() != 2 {
            continue;
        }
        let statements = [
            re(&format!(r"(?:\bchar|\bvoid|\b[su](?:8|16|32)|\bM2C_UNK\d*|\bint)\s*\**\s*{word}\s*;")),
            re(&format!(r"(?<![\w.>*]){word}\s*=[^;{{}}]*;")),
        ];
        let edits: Vec<Edit> = statements
            .iter()
            .filter_map(|p| p.search(body, 0))
            .map(|m| {
                let (a, b) = whole_line(&text, part.opening + m[0].unwrap(), part.opening + m[1].unwrap());
                (a, b, vec![])
            })
            .collect();
        if edits.len() == 2 {
            text = edit(&text, &edits);
        }
    }
    text
}

/// `source` with every `do { ... } while (0);` of the function opened.
pub(super) fn unfenced(source: &[char], name: &[char]) -> Text {
    let Some(part) = view(source, name) else { return source.to_vec() };
    let t = &part.clean;
    let mut edits: Vec<Edit> = vec![];
    let tail = re(r"^\s*while\s*\(\s*0\s*\)\s*;");
    for m in re(r"\bdo\s*\{").find_all(&t[part.opening..part.end]) {
        let start = part.opening + m[0].unwrap();
        let brace = part.opening + m[1].unwrap() - 1;
        let Some(end) = close(t, brace, '{', '}') else { continue };
        let Some(hit) = tail.search(&t[end..part.end], 0) else { continue };
        let inside = &t[brace + 1..end - 1];
        // a `break` would leave a different loop, and a declaration needs its block
        if re(r"\b(?:break|continue)\b|^\s*(?:[su](?:8|16|32)|int|char|void|struct\s+\w+|M2C_UNK\d*)\b[\s*]+\w+\s*[;=\[]").search(inside, 0).is_some() {
            continue;
        }
        edits.push((start, brace + 1, vec![]));
        edits.push((end - 1, end + hit[1].unwrap(), vec![]));
    }
    edit(source, &edits)
}

/// `source` with each run of constant stores to a record in the order the target makes them.
fn ordered(source: &[char], name: &[char], seen: &[Access]) -> Text {
    let Some(part) = view(source, name) else { return source.to_vec() };
    let store = re(r"\(*\(\(\(struct FixedRec_(?P<b>[0-9A-F]{8}) \*\)0x[0-9A-F]{8}\)->m(?P<k>[0-9A-F]+)(?:\s*\))+\s*=\s*(?:\([\w\s]+\**\)\s*)?(?:-?\s*(?:0[xX][0-9A-Fa-f]+|[0-9]+)[uU]?|(?&)\s*[A-Za-z_]\w*)\s*;");
    let plain = re(r"\*\s*\(\s*\w+[\s*]*\*\s*\)\s*0x(?P<b>0[23][0-9A-Fa-f]{6})\s*=\s*(?:\([\w\s]+\**\)\s*)?(?:-?\s*(?:0[xX][0-9A-Fa-f]+|[0-9]+)[uU]?|(?&)\s*[A-Za-z_]\w*)\s*;");
    let body = &part.clean[part.opening..part.end];
    // (start, end, address in the target)
    let mut found: Vec<(usize, usize, i64, i64)> = vec![];
    for (pattern, member) in [(&store, true), (&plain, false)] {
        for m in pattern.find_all(body) {
            let hex = |k: usize| i64::from_str_radix(&s(&body[m[2 * k].unwrap()..m[2 * k + 1].unwrap()]), 16).unwrap_or(0);
            found.push((part.opening + m[0].unwrap(), part.opening + m[1].unwrap(), hex(1), if member { hex(2) } else { 0 }));
        }
    }
    found.sort();
    // (start, end, place in the target)
    let mut runs: Vec<Vec<(usize, usize, usize)>> = vec![];
    let mut last_end = None;
    for (start, end, base, offset) in found {
        // a statement of its own, not the tail of a longer one
        let before = part.clean[..start].iter().rev().find(|c| !c.is_whitespace());
        if !matches!(before, Some(';' | '{' | '}')) {
            last_end = None;
            continue;
        }
        let Some(place) = seen.iter().position(|a| a.store && a.base == base && a.offset == offset) else {
            last_end = None;
            continue;
        };
        let follows = last_end.is_some_and(|e: usize| part.clean[e..start].iter().all(|c| c.is_whitespace()));
        if !follows {
            runs.push(vec![]);
        }
        runs.last_mut().unwrap().push((start, end, place));
        last_end = Some(end);
    }
    let mut edits: Vec<Edit> = vec![];
    for run in &runs {
        let mut sorted = run.clone();
        sorted.sort_by_key(|x| x.2);
        // two stores to one member keep their order only if left alone
        if sorted.windows(2).any(|w| w[0].2 == w[1].2) {
            continue;
        }
        for (slot, from) in run.iter().zip(&sorted) {
            if slot.0 != from.0 {
                edits.push((slot.0, slot.1, source[from.0..from.1].to_vec()));
            }
        }
    }
    edit(source, &edits)
}

/// `source` with each record store of a code symbol declared as data (`->mK) = sub_X`) storing its address, as the
/// target does with the pool word: reading the word at the symbol is a load the target does not make.
fn addressed(source: &[char]) -> Text {
    let stored = re(r"\(\(struct FixedRec_[0-9A-F]{8} \*\)0x[0-9A-F]{8}\)->m[0-9A-F]+(?:\s*\))+\s*=\s*(?:\(\s*(?:[A-Za-z_]\w*\s*=\s*)?)?(?P<sym>sub_[0-9A-F]{8})\b(?=\s*\)?\s*;)");
    let edits: Vec<Edit> = stored
        .find_all(source)
        .iter()
        .filter_map(|m| {
            let (a, b) = (m[2].unwrap(), m[3].unwrap());
            let word = s(&source[a..b]);
            let data = re(&format!(r"\bextern\s+[A-Za-z_]\w*[\s*]+{word}\s*;"));
            data.search(source, 0).map(|_| (a, a, vec!['&']))
        })
        .collect();
    edit(source, &edits)
}

/// `source` with each word local that only holds a work-RAM constant from its declaration written as the constant.
fn constants_inline(source: &[char], name: &[char]) -> Text {
    let mut text = source.to_vec();
    for _ in 0..8 {
        let Some(part) = view(&text, name) else { break };
        let body = &part.clean[part.opening..part.end];
        let declared = re(r"(?<![\w.>])(?:s32|u32|int)\s+(?P<n>[A-Za-z_]\w*)\s*=\s*(?P<v>0[xX]0?[23][0-9A-Fa-f]{6})\s*;");
        let mut edits: Vec<Edit> = vec![];
        for m in declared.find_all(body) {
            let local = s(&body[m[2].unwrap()..m[3].unwrap()]);
            let word = escape(&cs(&local)).iter().collect::<String>();
            if re(&format!(r"(?<![\w.>]){word}\s*(?:[+\-*/%&|^]|<<|>>)?=(?!=)|(?:\+\+|--)\s*{word}\b|(?<![\w.>]){word}\s*(?:\+\+|--)|(?&)\s*{word}\b")).find_all(body).len() != 1 {
                continue;
            }
            let value = body[m[4].unwrap()..m[5].unwrap()].to_vec();
            let (a, b) = whole_line(&text, part.opening + m[0].unwrap(), part.opening + m[1].unwrap());
            edits.push((a, b, vec![]));
            for hit in re(&format!(r"(?<![\w.>]){word}\b")).find_all(body) {
                let at = part.opening + hit[0].unwrap();
                if at < a || at >= b {
                    edits.push((at, part.opening + hit[1].unwrap(), value.clone()));
                }
            }
            break;
        }
        if edits.is_empty() {
            break;
        }
        text = edit(&text, &edits);
    }
    text
}

/// Records at one stride from the pool word, written through a pointer each: where the target keeps `base + S` in a
/// register of its own and the source names that address, `whole` (one long record from the base) becomes `rec0->m4`,
/// `rec1->m4`, the pointers derived from the first and assigned before the first statement that needs one.
fn strided(whole: &[char], source: &[char], name: &[char], record: &Record, seen: &[Access]) -> Option<Text> {
    let base = record.base;
    let named = |address: i64| re(&format!(r"\b0[xX]0*(?i:{address:x})\b"));
    let mut steps: Vec<i64> = seen.iter().filter(|a| a.base == base && a.via > 0).map(|a| a.via).collect();
    steps.sort();
    steps.dedup();
    steps.retain(|&d| named(base + d).search(source, 0).is_some());
    let stride = *steps.first()?;
    let count = steps.last()? / stride + 1;
    if count > 8 || steps.iter().any(|d| d % stride != 0) || s(source).contains("rec0") {
        return None;
    }
    let mut members: Vec<Member> = vec![];
    for (offset, kind) in &record.members {
        let (index, inside) = (offset / stride, offset % stride);
        if index >= count || inside + size(kind)? > stride {
            return None;
        }
        match members.iter().find(|m| m.0 == inside) {
            Some(m) if size(&m.1) != size(kind) => return None,
            Some(_) => {}
            None => members.push((inside, kind.clone())),
        }
    }
    members.sort_by_key(|m| m.0);
    if members.windows(2).any(|w| w[0].0 + size(&w[0].1).unwrap_or(0) > w[1].0) {
        return None;
    }
    let kind = format!("FixedStride_{base:08X}");
    let mut layout = declaration(&Record { base, members: members.clone(), edits: vec![] }).replace(&tag(base), &kind);
    let end = members.last().map_or(0, |m| m.0 + size(&m.1).unwrap_or(0));
    if end < stride {
        layout = layout.replace(" };", &format!(" u8 pad{end:X}[0x{:X}]; }};", stride - end));
    }
    let old = cs(&declaration(record));
    let at = (0..whole.len().saturating_sub(old.len())).find(|&i| whole[i..i + old.len()] == old[..])?;
    let mut text = edit(whole, &[(at, at + old.len(), cs(&layout))]);
    // members first, then the addresses that remain
    let part = view(&text, name)?;
    let member = re(&format!(r"\(\(struct {} \*\)0x{base:08X}\)->m(?P<k>[0-9A-F]+)", tag(base)));
    let edits: Vec<Edit> = member
        .find_all(&part.clean[part.opening..part.end])
        .iter()
        .map(|m| {
            let (a, b) = (part.opening + m[0].unwrap(), part.opening + m[1].unwrap());
            let offset = i64::from_str_radix(&s(&part.clean[part.opening + m[2].unwrap()..part.opening + m[3].unwrap()]), 16).unwrap_or(0);
            (a, b, cs(&format!("rec{}->m{:X}", offset / stride, offset % stride)))
        })
        .collect();
    text = edit(&text, &edits);
    let part = view(&text, name)?;
    let body = &part.clean[part.opening..part.end];
    let mut edits: Vec<Edit> = vec![];
    for index in 0..count {
        for hit in named(base + index * stride).find_all(body) {
            edits.push((part.opening + hit[0].unwrap(), part.opening + hit[1].unwrap(), cs(&format!("((s32) rec{index})"))));
        }
    }
    let uses = re(r"\brec[0-7]->").search(body, 0).map(|m| part.opening + m[0].unwrap());
    let first = edits.iter().map(|e| e.0).chain(uses).min()?;
    // the statement that holds it, which must be one of the function's own
    let start = (part.opening..first).rev().find(|&i| matches!(part.clean[i], ';' | '{' | '}'))? + 1;
    let depth = part.clean[part.opening..start].iter().fold(0i64, |d, &c| d + (c == '{') as i64 - (c == '}') as i64);
    if depth != 1 {
        return None;
    }
    let mut assign = format!("\n    rec0 = (struct {kind} *)0x{base:08X};");
    let mut declare = String::new();
    for index in 0..count {
        declare.push_str(&format!("\n    struct {kind} *rec{index};"));
        if index > 0 {
            assign.push_str(&format!("\n    rec{index} = (struct {kind} *)((u8 *)rec0 + 0x{:X});", index * stride));
        }
    }
    if start == part.opening + 1 {
        edits.push((start, start, cs(&format!("{declare}{assign}"))));
    } else {
        edits.push((part.opening + 1, part.opening + 1, cs(&declare)));
        edits.push((start, start, cs(&assign)));
    }
    Some(edit(&text, &edits))
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let seen = target(&s(asm));
    if seen.iter().all(|a| a.offset == 0) || s(source).contains("FixedRec_") {
        return vec![];
    }
    let Some(part) = view(source, name) else { return vec![] };
    let Some((start, _)) = super::csource::find(source, name) else { return vec![] };
    let names = aliases(&part);
    let found = uses(&part, &names);
    let all: Vec<Record> = records(&found, &seen).into_iter().filter(|r| !r.edits.is_empty()).collect();
    if all.is_empty() {
        return vec![];
    }
    let line = part.clean[..start].iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1);
    let write = |chosen: &[&Record]| -> Text {
        let mut edits: Vec<Edit> = chosen.iter().flat_map(|r| r.edits.clone()).collect();
        let declarations: String = chosen.iter().map(|r| declaration(r)).collect();
        edits.push((line, line, cs(&declarations)));
        drop_unread(edit(source, &edits), name, &names)
    };
    let whole = write(&all.iter().collect::<Vec<_>>());
    let mut texts = vec![
        whole.clone(),
        ordered(&unfenced(&whole, name), name, &seen),
        ordered(&whole, name, &seen),
    ];
    // the same with a stored code symbol's address, which the target takes from its pool
    texts.extend([addressed(&whole), addressed(&texts[1])]);
    // records one stride apart, each through its own pointer
    let inline = constants_inline(source, name);
    if let Some(part) = view(&inline, name) {
        let names = aliases(&part);
        for record in records(&uses(&part, &names), &seen) {
            let mut edits = record.edits.clone();
            let line = part.clean[..super::csource::find(&inline, name).map_or(0, |f| f.0)].iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1);
            edits.push((line, line, cs(&declaration(&record))));
            let one = drop_unread(edit(&inline, &edits), name, &names);
            let in_order = ordered(&addressed(&unfenced(&one, name)), name, &seen);
            texts.extend(strided(&in_order, &inline, name, &record, &seen));
        }
    }
    if all.len() > 1 {
        texts.extend(all.iter().map(|r| write(&[r])));
    }
    let mut out: Vec<(Text, Text)> = vec![];
    for text in texts {
        if out.len() < LIMIT && out.iter().all(|(_, other)| other != &text) {
            out.push((cs(FAMILY), text));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "fixed_address_record_view.variants" => {
            let v = variants(&text(a[0]), &text(a[1]), &text(a[2]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str, asm: &str) -> Vec<String> {
        variants(&cs(src), &cs("f"), &cs(asm)).iter().map(|(_, t)| s(t)).collect()
    }

    const INIT: &str = "push {r4, r5, lr}\n\tmovs r5, #0x00\n\tldr r4, _1 @ =0x03005240\n\tadds r0, r4, #0x0\n\tbl g\n\tmovs r0, #0x24\n\tstrb r0, [r4, #0x00]\n\tstrb r5, [r4, #0x01]\n\tmovs r0, #0x0E\n\tstr r0, [r4, #0x04]\n\tstr r5, [r4, #0x24]\n\tpop {r4, r5}\n_1: .4byte 0x03005240\n";

    #[test]
    fn moves_field_spellings_into_one_record_and_orders_the_stores() {
        let src = "void f(void) {\n    char *p;\n\n    do { g(0x03005240);\n    M2C_FIELD((void *)0x03005240, s8 *, 0) = 0x24;\n    p = (char *)((void *)0x03005240);\n    M2C_FIELD(p, s32 *, 4) = 0xE; } while (0);\n    M2C_FIELD((void *)0x03005240, s8 *, 1) = 0;\n    M2C_FIELD((void *)0x03005240, s32 *, 0x24) = 0;\n}\n";
        let out = run(src, INIT);
        let record = "struct FixedRec_03005240 { s8 m0; s8 m1; u8 pad2[0x2]; s32 m4; u8 pad8[0x1C]; s32 m24; };\n";
        let r = |k: &str| format!("(((struct FixedRec_03005240 *)0x03005240)->m{k})");
        assert_eq!(
            out[0],
            format!("{record}void f(void) {{\n\n    do {{ g(0x03005240);\n    {} = 0x24;\n    {} = 0xE; }} while (0);\n    {} = 0;\n    {} = 0;\n}}\n", r("0"), r("4"), r("1"), r("24"))
        );
        assert_eq!(
            out[1],
            format!("{record}void f(void) {{\n\n     g(0x03005240);\n    {} = 0x24;\n    {} = 0; \n    {} = 0xE;\n    {} = 0;\n}}\n", r("0"), r("1"), r("4"), r("24"))
        );
    }

    #[test]
    fn views_folded_addresses_and_byte_sums() {
        let asm = "ldr r1, _1 @ =0x03002C18\n\tldrh r0, [r1, #0x10]\n\tstrh r0, [r1, #0x12]\n";
        let src = "void f(void) {\n    *(u16 *)0x03002C2A = *(u16 *)((s8 *)((void *)0x03002C18) + 0x10);\n}\n";
        assert_eq!(
            run(src, asm)[0],
            "struct FixedRec_03002C18 { u8 pad0[0x10]; u16 m10; u16 m12; };\nvoid f(void) {\n    (((struct FixedRec_03002C18 *)0x03002C18)->m12) = (((struct FixedRec_03002C18 *)0x03002C18)->m10);\n}\n"
        );
    }

    #[test]
    fn writes_records_one_stride_apart_through_derived_pointers() {
        let asm = "ldr r5, _1 @ =0x03005240\n\tadds r4, r5, #0x0\n\tadds r4, #0x2C\n\tadds r0, r5, #0x0\n\tbl g\n\tadds r0, r4, #0x0\n\tbl g\n\tstrb r0, [r5, #0x00]\n\tstr r4, [r5, #0x24]\n\tstrb r0, [r4, #0x00]\n\tstr r0, [r4, #0x24]\n\tldr r0, _2 @ =0x0300531C\n\tstr r5, [r0, #0x00]\n";
        let src = "void f(s32 a) {\n    s32 held = 0x0300526C;\n    h(a);\n    do { g(0x03005240); } while (0);\n    g(0x0300526C);\n    M2C_FIELD((void *)0x03005240, s8 *, 0) = 1;\n    M2C_FIELD((void *)0x03005240, s32 *, 0x24) = held;\n    M2C_FIELD((void *)0x0300526C, s8 *, 0) = 2;\n    *(s32 *)0x0300531C = 0x03005240;\n    M2C_FIELD((void *)0x0300526C, s32 *, 0x24) = 0;\n}\n";
        let out = run(src, asm).pop().unwrap();
        assert!(out.starts_with("struct FixedStride_03005240 { s8 m0; u8 pad1[0x23]; s32 m24; u8 pad28[0x4]; };\n"), "{out}");
        assert!(out.contains("\n    struct FixedStride_03005240 *rec1;"), "{out}");
        assert!(out.contains("h(a);\n    rec0 = (struct FixedStride_03005240 *)0x03005240;\n    rec1 = (struct FixedStride_03005240 *)((u8 *)rec0 + 0x2C);"), "{out}");
        assert!(out.contains("(((rec0->m24))) = ((s32) rec1);") || out.contains("rec0->m24) = ((s32) rec1);"), "{out}");
        // the constant store to the other global moves behind the second record's last member
        assert!(out.find("rec1->m24").unwrap() < out.find("0x0300531C").unwrap(), "{out}");
    }

    #[test]
    fn stores_the_address_of_a_code_symbol_declared_as_data() {
        let src = "extern s32 sub_0800BD7C;\nvoid f(void) {\n    s32 t;\n    M2C_FIELD((void *)0x03005240, s32 *, 4) = (t = sub_0800BD7C);\n}\n";
        let out = run(src, "ldr r4, _1 @ =0x03005240\n\tldr r0, _2 @ =sub_0800BD7C\n\tstr r0, [r4, #0x04]\n");
        assert!(out.iter().any(|t| t.contains("->m4) = (t = &sub_0800BD7C);")));
        // a draft's own parentheses around the member
        let src = src.replace("M2C_FIELD((void *)0x03005240, s32 *, 4) =", "((*(s32 *)0x03005244)) =");
        assert!(run(&src, "ldr r4, _1 @ =0x03005240\n\tldr r0, _2 @ =sub_0800BD7C\n\tstr r0, [r4, #0x04]\n").iter().any(|t| t.contains("&sub_0800BD7C")));
    }

    #[test]
    fn leaves_addresses_the_target_loads_by_themselves() {
        let src = "void f(void) {\n    *(s32 *)0x03005244 = *(u16 *)0x03005240;\n}\n";
        // two pool words and no offset
        assert!(run(src, "ldr r1, _1 @ =0x03005244\n\tldr r0, _2 @ =0x03005240\n\tldrh r0, [r0]\n\tstr r0, [r1]\n").is_empty());
        // the offset is reached at another width
        assert!(run(src, "ldr r0, _2 @ =0x03005240\n\tstrh r0, [r0, #0x4]\n").is_empty());
        // a register loaded again after a join no longer holds the base
        let asm = "ldr r1, _2 @ =0x03005240\n\tbeq _3\n\tldr r1, [r0]\n_3:\n\tstr r0, [r1, #0x4]\n";
        assert!(run(src, asm).is_empty());
    }
}
