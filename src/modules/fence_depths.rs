//! How many one-shot loops (`do { } while (0)`) deep each statement must stand for GCC's global register allocator to
//! hand out the target's registers: solved from the compiler's own allocation table, for all statements together.
//!
//! A register-only near miss of an old GCC is an order: `global.c` allocates the values that live across blocks by
//! `floor_log2(refs) * refs / live_length` and gives each the lowest register its earlier rivals left. A one-shot loop
//! emits no code, but each reference inside counts once more, so it moves a value up that order. The fence families
//! deepen one statement at a time and ask the judge, and the wanted order often needs four or five statements at
//! depths of their own, where every step on the way scores the same or worse (a GBA object's update, old_agbcc: 185 to
//! 90 by single steps, 0 by six fences at once).
//!
//! The library never compiles, so this is the arithmetic and the caller runs the compiler. The protocol:
//! 1. `sites(source, name)`: the places a fence can stand, in the function and in the `static` helpers it calls.
//! 2. The caller compiles the source, and once more for each site with that site one deep (`apply(source, name,
//!    [[site, 1]])`), each with `-dl -dg -dp`, and keeps the `.lreg` and `.greg` dumps and the assembly.
//! 3. `solve(name, base, rows, probes, limit)`: which register the target gives each value (the judge's rows, paired
//!    with the assembly's insn numbers), what a fence at each site adds to each value (the probes), and a beam search
//!    over a replay of `find_reg` for the depths that make every value land in the target's register. Before it, `ladder`:
//!    the values put in order one pair at a time, for a long function where a dozen of them have far to go.
//! 4. `apply` writes a plan; the caller judges it.
//!
//! Three kinds of site: a statement; the test of an `if` without `else` (`if (c) S` as `if (!(c)) goto past;`, the test
//! alone in the loops, which weights what the test reads and nothing of `S`); and the right half of an `&&` (`if (a) { if (b) S }`,
//! the inner `if` in the loops). All leave the program as it was: a one-shot loop runs its body once, and no site holds a
//! `break` or `continue` that would bind to it.
//!
//! The replay is Thumb's register file as agbcc's and old_agbcc's `thumb.h` declare it. `solve` says how many of the
//! base compile's own registers it reproduces, so a caller sees when another compiler's table is not one it can read.
use super::integer_repair_support::{edit, view, View, IDENT};
use super::pattern_repairs::{close_paren, finditer, re, slice, Edit};
use super::run_weight_scope::statement_end;
use super::statement_scope_weight::breaks_out;
use super::{cs, fmt, RustRepairMeta};
use crate::scan::py_isspace;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "fence_depths",
    families: &["deep_statement_fence"],
    needs: &["source", "name"],
    order: 186,
    lanes: &["beam", "local"],
    archs: &["arm"],
    directives: false,
    sdk: false,
};

/// Loops one site may stand in. The matched sources of the games this came from go to five.
const MAX_DEPTH: usize = 15;
/// How many more fences one step of the search puts at a site: near weights are told apart one by one, far ones reached in few steps.
const MORE: [usize; 7] = [1, 2, 3, 4, 5, 8, 13];
const MAX_SITES: usize = 640;
/// The search tries this many moves; the ladder looks at them all.
const MAX_MOVES: usize = 160;
/// How many pairs the ladder puts right before it gives up: two values in a circle never end.
const LADDER: usize = 2000;
const WIDTH: usize = 120;
const STEPS: usize = 12;
/// The annealing the beam falls back to.
const RESTARTS: usize = 32;
const ANNEAL: usize = 4000;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Statement,
    /// The test of an `if`: the brackets of its condition.
    Guard { open: usize, close: usize },
    /// The right half of an `&&`: the brackets of the whole condition and the place of the `&&`.
    Half { open: usize, close: usize, and: usize },
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Site {
    pub kind: Kind,
    pub start: usize,
    pub end: usize,
}

fn skip_space(t: &[char], mut at: usize, stop: usize) -> usize {
    while at < stop && py_isspace(t[at]) {
        at += 1;
    }
    at
}

fn starts(t: &[char], at: usize, stop: usize, pattern: &str) -> Option<usize> {
    re(pattern).match_at(slice(t, at, stop), 0).map(|m| at + m[1].unwrap())
}

/// The statements of `clean[at..stop]` and of the blocks and braceless bodies inside them, declarations left out.
fn walk(clean: &[char], mut at: usize, stop: usize, out: &mut Vec<(usize, usize)>) {
    loop {
        while at < stop && (py_isspace(clean[at]) || clean[at] == ';') {
            at += 1;
        }
        if at >= stop {
            return;
        }
        if let Some(past) = starts(clean, at, stop, &format!(r"(?:case\b[^:;{{}}]*|{IDENT}\s*):(?!:)")) {
            at = past;
            continue;
        }
        let end = statement_end(clean, at, stop);
        if end <= at as isize {
            return;
        }
        let end = end as usize;
        let declares = format!(r"(?!(?:return|goto|else)\b)(?:(?:register|const|volatile|static|extern|unsigned|signed|struct|union|enum)\s+)*{IDENT}(?:\s+|\s*\*[\s*]*){IDENT}\s*(?:\[[^\]]*\]\s*)*[=;,]");
        let jumps = r"(?:break|continue|return|goto)\b";
        if clean[at] != '{' && starts(clean, at, end, &declares).is_none() && starts(clean, at, end, jumps).is_none() {
            out.push((at, end));
        }
        inside(clean, at, end, out);
        at = end;
    }
}

/// The statements inside the statement `clean[at..end]`.
fn inside(clean: &[char], at: usize, end: usize, out: &mut Vec<(usize, usize)>) {
    let body = |from: usize, to: usize, out: &mut Vec<(usize, usize)>| {
        let from = skip_space(clean, from, to);
        if from < to && clean[from] == '{' {
            walk(clean, from + 1, to - 1, out);
        } else {
            walk(clean, from, to, out);
        }
    };
    if clean[at] == '{' {
        walk(clean, at + 1, end - 1, out);
    } else if let Some(open) = starts(clean, at, end, r"(?:if|while|for|switch)\s*\(") {
        let Some(past) = close_paren(clean, open - 1) else { return };
        let first = statement_end(clean, past, end);
        if first <= 0 {
            return;
        }
        body(past, first as usize, out);
        if let Some(other) = starts(clean, first as usize, end, r"\s*else\b") {
            body(other, end, out);
        }
    } else if let Some(open) = starts(clean, at, end, r"do\b") {
        let first = statement_end(clean, open, end);
        if first > 0 {
            body(open, first as usize, out);
        }
    }
}

/// The `if` without `else` at `start..end`: the brackets of its condition.
fn plain_if(clean: &[char], start: usize, end: usize) -> Option<(usize, usize)> {
    let open = starts(clean, start, end, r"if\s*\(")? - 1;
    let past = close_paren(clean, open)?;
    (statement_end(clean, past, end) == end as isize).then_some((open, past))
}

/// `sites(source, name)`: in source order, the sites of the function and of the file's `static` or `inline` functions it
/// calls (a fence in a helper weights every inlined copy of it).
pub fn sites(source: &[char], name: &[char]) -> Vec<Site> {
    let mut out = every_site(source, name);
    if out.len() > MAX_SITES {
        out.retain(|s| s.kind == Kind::Statement);
    }
    out.truncate(MAX_SITES);
    out
}

/// All of them, for a search that puts something else there than a fence.
pub fn every_site(source: &[char], name: &[char]) -> Vec<Site> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let mut found = vec![];
    walk(clean, part.opening + 1, part.end - 1, &mut found);
    let mut seen: HashSet<Text> = HashSet::from([name.to_vec()]);
    let body = part.body();
    for m in finditer(&re(&format!(r"\b({IDENT})\s*\(")), body, 0, body.len()) {
        let callee = body[m[2].unwrap()..m[3].unwrap()].to_vec();
        if seen.insert(callee.clone()) {
            if let Some(helper) = view(source, &callee).filter(|h| is_local(h)) {
                walk(&helper.clean, helper.opening + 1, helper.end - 1, &mut found);
            }
        }
    }
    found.sort_by_key(|&(a, b)| (a, std::cmp::Reverse(b)));
    found.dedup();
    let mut out = vec![];
    for (start, end) in found {
        let binds = |from: usize| breaks_out(slice(clean, from, end)).unwrap_or(true);
        if !binds(start) {
            out.push(Site { kind: Kind::Statement, start, end });
        }
        let Some((open, close)) = plain_if(clean, start, end) else { continue };
        out.push(Site { kind: Kind::Guard { open, close }, start, end });
        if binds(close) {
            continue;
        }
        let (mut depth, mut ands, mut or) = (0i32, vec![], false);
        for at in open + 1..close - 1 {
            match clean[at] {
                '(' | '[' => depth += 1,
                ')' | ']' => depth -= 1,
                '&' if depth == 0 && clean[at + 1] == '&' && clean[at - 1] != '&' => ands.push(at),
                // the halves of `a ? b : c` or `a || b` are not halves of an `&&`
                '|' if depth == 0 && clean[at + 1] == '|' => or = true,
                '?' if depth == 0 => or = true,
                _ => {}
            }
        }
        if !or {
            out.extend(ands.into_iter().map(|and| Site { kind: Kind::Half { open, close, and }, start, end }));
        }
    }
    out
}

/// Whether the file's function is `static` or `inline`: fencing another one would change that function's own code.
pub fn is_local(helper: &View) -> bool {
    let line = helper.clean[..helper.opening].iter().rposition(|&c| matches!(c, ';' | '}')).map_or(0, |p| p + 1);
    re(r"\b(?:static|inline|__inline__)\b").search(slice(&helper.clean, line, helper.opening), 0).is_some()
}

/// `apply(source, name, depths)`: the source with each site in that many one-shot loops. `None` for a site that is not
/// there, a depth over the limit, or two sites that both rewrite the head of one `if`.
pub fn apply(source: &[char], name: &[char], depths: &[(usize, usize)]) -> Option<Text> {
    let all = sites(source, name);
    // (place, order at that place, tie, end of what is replaced, text)
    let mut edits: Vec<(usize, i32, isize, usize, String)> = vec![];
    let mut heads = HashSet::new();
    let used = re(r"\bpast_(\d+)__").find_all(source).len();
    for (count, &(site, depth)) in depths.iter().enumerate() {
        let Site { kind, start, end } = *all.get(site)?;
        if depth > MAX_DEPTH || depths[..count].iter().any(|d| d.0 == site) {
            return None;
        }
        if depth == 0 {
            continue;
        }
        let (into, out) = ("do { ".repeat(depth), " } while (0);".repeat(depth));
        // what ends at a place is written before what starts there, the inner statement's end first and start last; an `if`
        // taken apart ends before the loops around it
        let (ends, begins) = (-2 * (start as isize), -(end as isize));
        if kind != Kind::Statement && !heads.insert(start) {
            return None;
        }
        match kind {
            Kind::Statement => {
                edits.push((start, 1, begins, start, into));
                edits.push((end, 0, ends + 1, end, out));
            }
            Kind::Guard { open, close } => {
                let label = format!("past_{}__", used + count + 1);
                edits.push((start, 2, begins, open, format!("{{ {into}if (!")));
                edits.push((close, 0, ends, close, format!(") goto {label};{out}")));
                edits.push((end, 0, ends, end, format!(" {label}: ; }}")));
            }
            Kind::Half { and, .. } => {
                edits.push((start, 2, begins, start, "{ ".into()));
                edits.push((and, 0, ends, and + 2, format!(") {{ {into}if (")));
                edits.push((end, 0, ends, end, format!("{out} }} }}")));
            }
        }
    }
    edits.sort();
    // several edits may stand at one place: join them, in that order, so `edit` sees one
    let mut joined: Vec<Edit> = vec![];
    for (at, _, _, to, text) in edits {
        match joined.last_mut() {
            Some(last) if last.0 == at => {
                last.1 = last.1.max(to);
                last.2.extend(text.chars());
            }
            _ => joined.push((at, to, cs(&text))),
        }
    }
    Some(edit(source, &joined))
}

// ---- the compiler's table ----

const HARD: usize = 17;
/// `FIXED_REGISTERS` and `CALL_USED_REGISTERS` of `thumb.h`, as bit sets.
const FIXED: u32 = 1 << 11 | 0xF << 13;
const CALL_USED: u32 = 0xF | 0x3F << 11;

fn class_of(name: &str) -> u32 {
    match name {
        "NO_REGS" => 0,
        "NONARG_LO_REGS" => 0xF0,
        "LO_REGS" => 0xFF,
        "STACK_REG" => 0x2000,
        "BASE_REGS" => 0x20FF,
        "HI_REGS" => 0xFF00,
        _ => 0x1FFFF,
    }
}

/// One value the global allocator places.
#[derive(Clone, Debug)]
struct Value {
    pseudo: usize,
    refs: i64,
    length: i64,
    size: usize,
    /// The class it is allocated from first, and the one tried when that has nothing (0: none).
    classes: [u32; 2],
    crosses_calls: bool,
    /// Hard registers it conflicts with (`local-alloc`'s included), and prefers.
    hard: u32,
    prefers: u32,
    rivals: Vec<usize>,
}

#[derive(Clone, Debug)]
struct Table {
    values: Vec<Value>,
    /// Every value's register in the compile, the block-local ones' too.
    registers: BTreeMap<usize, usize>,
    /// Registers a block-local value took: `find_reg` counts them as used.
    taken: u32,
}

/// The function's part of a dump of the whole file.
fn section<'a>(dump: &'a str, name: &str) -> Option<&'a str> {
    let Some(first) = dump.find(";; Function ") else { return Some(dump) };
    dump[first..].split(";; Function ").find(|part| part.split_whitespace().next() == Some(name))
}

fn numbers(text: &str) -> Vec<usize> {
    text.split_whitespace().map_while(|w| w.parse().ok()).collect()
}

fn read_table(lreg: &str, greg: &str, name: &str) -> Option<Table> {
    let (lreg, greg) = (section(lreg, name)?, section(greg, name)?);
    let mut order: Vec<(usize, usize)> = vec![];
    let (mut conflicts, mut prefers): (HashMap<usize, Vec<usize>>, HashMap<usize, Vec<usize>>) = Default::default();
    for line in greg.lines() {
        let Some(rest) = line.strip_prefix(";; ") else { continue };
        if let Some((_, list)) = rest.split_once(" regs to allocate:") {
            for word in list.split_whitespace() {
                match word.strip_prefix('(').and_then(|w| w.strip_suffix(')')) {
                    Some(size) => order.last_mut()?.1 = size.parse().ok()?,
                    None => order.push((word.split('+').next()?.parse().ok()?, 1)),
                }
            }
        } else if let Some((pseudo, list)) = rest.split_once(" conflicts:") {
            conflicts.insert(pseudo.parse().ok()?, numbers(list));
        } else if let Some((pseudo, list)) = rest.split_once(" preferences:") {
            prefers.insert(pseudo.parse().ok()?, numbers(list));
        }
    }
    let placed = greg.split_once(";; Register dispositions:")?.1;
    let words: Vec<&str> = placed.split(";; Hard regs used").next()?.split_whitespace().collect();
    let registers: BTreeMap<usize, usize> = words.chunks(3).filter_map(|c| Some((c.first()?.parse().ok()?, c.get(2)?.parse().ok()?))).collect();
    let mut uses: HashMap<usize, (i64, i64, &str)> = HashMap::new();
    for line in lreg.lines() {
        // Register 22 used 23 times across 186 insns; set 1 time; user var; crosses 2 calls; pref LO_REGS; pointer.
        let Some((pseudo, rest)) = line.strip_prefix("Register ").and_then(|l| l.split_once(" used ")) else { continue };
        let (Some((refs, _)), Some((_, across))) = (rest.split_once(" times"), rest.split_once(" across ")) else { continue };
        let Some((length, facts)) = across.split_once(" insns") else { continue };
        uses.insert(pseudo.parse().ok()?, (refs.parse().ok()?, length.parse().ok()?, facts));
    }
    let bits = |list: Option<&Vec<usize>>| list.map_or(0, |l| l.iter().filter(|&&r| r < HARD).fold(0u32, |set, &r| set | 1 << r));
    let global: HashSet<usize> = order.iter().map(|o| o.0).collect();
    let taken = registers.iter().filter(|(p, _)| !global.contains(p)).fold(0u32, |set, (_, &r)| set | 1 << r.min(31));
    let mut values = vec![];
    for &(pseudo, size) in &order {
        let &(refs, length, facts) = uses.get(&pseudo)?;
        let class = |word: &str| facts.split(word).nth(1).and_then(|t| t.split([';', ',', '.', ' ']).next()).map(class_of);
        let classes = match (class("; pref "), class(", else "), facts.contains(" or none")) {
            (Some(first), Some(other), _) => [first, other],
            (Some(first), None, _) => [first, 0x1FFFF],
            (None, _, true) => {
                let word = facts.split(" or none").next().and_then(|t| t.rsplit("; ").next()).unwrap_or("");
                [class_of(word), 0]
            }
            _ => [0x1FFFF, 0],
        };
        let rivals = conflicts.get(&pseudo).map(|c| order.iter().enumerate().filter(|(_, o)| o.0 != pseudo && c.contains(&o.0)).map(|(k, _)| k).collect());
        values.push(Value {
            pseudo,
            refs,
            length,
            size,
            classes,
            crosses_calls: facts.contains("crosses "),
            hard: bits(conflicts.get(&pseudo)),
            prefers: bits(prefers.get(&pseudo)),
            rivals: rivals.unwrap_or_default(),
        });
    }
    // `CONFLICTP (i, j) || CONFLICTP (j, i)`
    for k in 0..values.len() {
        for r in values[k].rivals.clone() {
            if !values[r].rivals.contains(&k) {
                values[r].rivals.push(k);
            }
        }
    }
    Some(Table { values, registers, taken })
}

/// `allocno_compare`'s priority.
fn priority(refs: i64, value: &Value) -> i64 {
    if refs <= 0 || value.length <= 0 {
        return 0;
    }
    (((63 - refs.leading_zeros() as i64) * refs) as f64 / value.length as f64 * 10000.0 * value.size as f64) as i64
}

/// `prune_preferences` and `find_reg` (`global.c`) replayed with these reference counts: each value's register.
fn replay(table: &Table, refs: &[i64]) -> Vec<Option<usize>> {
    let values = &table.values;
    let mut order: Vec<usize> = (0..values.len()).collect();
    order.sort_by_key(|&k| (-priority(refs[k], &values[k]), values[k].pseudo));
    let mut place = vec![0; values.len()];
    for (rank, &k) in order.iter().enumerate() {
        place[k] = rank;
    }
    let mut hard: Vec<u32> = values.iter().map(|v| v.hard).collect();
    let mut used_so_far = CALL_USED | table.taken;
    let mut out = vec![None; values.len()];
    for &k in &order {
        let v = &values[k];
        let others = v.rivals.iter().filter(|&&r| place[r] > place[k]).fold(0u32, |set, &r| set | values[r].prefers & !v.prefers);
        for class in v.classes {
            if class == 0 {
                continue;
            }
            let used = if v.crosses_calls { CALL_USED } else { FIXED } | !class | hard[k];
            let fits = |set: u32, r: usize| (r..r + v.size).all(|x| x < HARD && set >> x & 1 == 0) && (v.size == 1 || r < 7);
            // pass 0: no register for the first time, none that a later rival prefers
            let passes = [used | !used_so_far | others, used];
            let Some((set, mut best)) = passes.into_iter().find_map(|set| (0..HARD).find(|&r| fits(set, r)).map(|r| (set, r))) else { continue };
            if let Some(liked) = (0..HARD).find(|&r| v.prefers >> r & 1 == 1 && fits(set, r) && (r < 8) == (best < 8)) {
                best = liked;
            }
            out[k] = Some(best);
            let mine = ((1u32 << v.size) - 1) << best;
            used_so_far |= mine;
            for &r in &v.rivals {
                hard[r] |= mine;
            }
            break;
        }
    }
    out
}

// ---- what the target wants ----

/// An instruction: its name, its registers in order, and its insn number in the dumps.
#[derive(Clone, Debug, PartialEq)]
struct Line {
    op: String,
    registers: Vec<usize>,
    masked: String,
    insn: Option<usize>,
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
        _ => word.strip_prefix('r').filter(|d| d.len() <= 2 && d.chars().all(|c| c.is_ascii_digit())).and_then(|d| d.parse().ok()).filter(|&r| r < 16),
    }
}

fn read_line(text: &str, insn: Option<usize>) -> Line {
    let text = text.trim();
    let (op, operands) = text.split_once(char::is_whitespace).unwrap_or((text, ""));
    let (mut registers, mut masked, mut word) = (vec![], String::new(), String::new());
    for c in operands.chars().chain(std::iter::once('\0')) {
        if c.is_ascii_alphanumeric() || c == '_' || c == '.' {
            word.push(c);
            continue;
        }
        match register(&word) {
            Some(r) => {
                registers.push(r);
                masked.push(if r == 13 || r == 15 { 'S' } else { 'R' });
            }
            // a label's number moves with every loop above it
            None if word.starts_with(".L") => masked.push('L'),
            None => masked.push_str(&word),
        }
        word.clear();
        if !c.is_whitespace() && c != '\0' {
            masked.push(c);
        }
    }
    Line { op: op.into(), registers, masked, insn }
}

/// The function's instructions in the compiler's assembly (`-dp` writes `@ <insn number><TAB><pattern>` after each).
fn assembly(text: &str, name: &str) -> Vec<Line> {
    let label = format!("{name}:");
    let mut out = vec![];
    for line in text.lines().skip_while(|l| *l != label).skip(1) {
        if line.starts_with(".Lfe") || line.starts_with("\t.size") {
            break;
        }
        let Some(code) = line.strip_prefix('\t').filter(|c| c.starts_with(|c: char| c.is_ascii_lowercase())) else { continue };
        let mut parts = code.split('@');
        let instruction = parts.next().unwrap_or("");
        let insn = parts.filter_map(|note| note.trim().split('\t').next()?.trim().parse().ok()).next();
        out.push(read_line(instruction, insn));
    }
    out
}

/// The values each insn names, from the `.lreg` dump.
fn insn_values(lreg: &str) -> HashMap<usize, BTreeSet<usize>> {
    let mut out: HashMap<usize, BTreeSet<usize>> = HashMap::new();
    let mut current = None;
    for line in lreg.lines() {
        if line.starts_with('(') {
            let mut words = line[1..].split_whitespace();
            let kind = words.next().unwrap_or("").split('/').next().unwrap_or("");
            current = if matches!(kind, "insn" | "jump_insn" | "call_insn") { words.next().and_then(|w| w.parse::<usize>().ok()) } else { None };
        }
        let Some(insn) = current else { continue };
        // (reg/v:SI 23): the number after the mode
        for found in line.split("(reg").skip(1) {
            if !found.starts_with([':', '/']) {
                continue;
            }
            let number = found.split_whitespace().nth(1).map(|w| w.trim_end_matches(|c: char| !c.is_ascii_digit()));
            if let Some(pseudo) = number.and_then(|n| n.split(|c: char| !c.is_ascii_digit()).next()).and_then(|n| n.parse().ok()).filter(|&p| p >= HARD) {
                out.entry(insn).or_default().insert(pseudo);
            }
        }
    }
    out
}

/// The pairs of a longest common subsequence.
fn align<T: PartialEq>(a: &[T], b: &[T]) -> Vec<(usize, usize)> {
    let width = b.len() + 1;
    let mut best = vec![0u16; (a.len() + 1) * width];
    for i in (0..a.len()).rev() {
        for j in (0..b.len()).rev() {
            best[i * width + j] = if a[i] == b[j] { best[(i + 1) * width + j + 1] + 1 } else { best[(i + 1) * width + j].max(best[i * width + j + 1]) };
        }
    }
    let (mut i, mut j, mut out) = (0, 0, vec![]);
    while i < a.len() && j < b.len() {
        if a[i] == b[j] {
            out.push((i, j));
            (i, j) = (i + 1, j + 1);
        } else if best[(i + 1) * width + j] >= best[i * width + j + 1] {
            i += 1;
        } else {
            j += 1;
        }
    }
    out
}

/// A judge's row: marker, target instruction, candidate instruction.
pub type Row = (String, String, String);

/// `(to, from)` of a plain copy between two registers.
fn copied(line: &Line) -> Option<(usize, usize)> {
    let &[to, from] = &line.registers[..] else { return None };
    let plain = matches!(line.op.as_str(), "mov" | "movs") && line.masked == "R,R" || matches!(line.op.as_str(), "add" | "adds") && line.masked == "R,R,#0";
    plain.then_some((to, from))
}

/// For each value, the register the target has where the candidate has the value's, and how many operands say so.
fn wanted(table: &Table, lreg: &str, asm: &[Line], rows: &[Row]) -> BTreeMap<usize, (usize, usize)> {
    let named = insn_values(lreg);
    let mut candidate: Vec<(Line, Line)> = vec![];
    for r in rows {
        let (target, mine) = (read_line(&r.1, None), read_line(&r.2, None));
        if !mine.op.is_empty() {
            candidate.push((target, mine));
        } else if let (Some((before, mine)), Some((high, low))) = (candidate.last_mut(), copied(&target)) {
            // `adds r2, r0, r1` and only in the target `mov ip, r2`: a sum has no form for a high register, so the value's
            // own is the high one
            if high > 7 && before.registers.first() == Some(&low) && before.registers.len() == mine.registers.len() && before.op == mine.op {
                before.registers[0] = high;
            }
        }
    }
    if asm.len().saturating_mul(candidate.len()) > 30_000_000 {
        return BTreeMap::new();
    }
    let (ours, theirs): (Vec<&Vec<usize>>, Vec<&Vec<usize>>) = (asm.iter().map(|l| &l.registers).collect(), candidate.iter().map(|c| &c.1.registers).collect());
    let mut votes: BTreeMap<usize, BTreeMap<usize, usize>> = BTreeMap::new();
    for (i, k) in align(&ours, &theirs) {
        let (target, mine) = &candidate[k];
        let Some(values) = asm[i].insn.and_then(|insn| named.get(&insn)) else { continue };
        // `mov ip, r0` and `adds r7, r0, #0` are one copy: which of them it is follows from the registers
        let copies = copied(target).is_some() && copied(mine).is_some();
        if !copies && target.op != mine.op || target.registers.len() != mine.registers.len() {
            continue;
        }
        let pairs: BTreeSet<(usize, usize)> = mine.registers.iter().copied().zip(target.registers.iter().copied()).collect();
        for (got, want) in pairs {
            let mut holders = values.iter().filter(|p| table.registers.get(p) == Some(&got));
            if let (Some(&one), None) = (holders.next(), holders.next()) {
                *votes.entry(one).or_default().entry(want).or_default() += 1;
            }
        }
    }
    votes.into_iter().filter_map(|(p, v)| v.into_iter().max_by_key(|&(r, n)| (n, std::cmp::Reverse(r))).map(|(r, n)| (p, (r, n)))).collect()
}

/// `wants(name, base, rows)`: (value, its register, the register the target has in its places, how many operands say so) for every
/// value the rows speak of. Values with one wanted register that are never wanted together were one local (`value_webs.share`).
pub fn wants(name: &str, base: &Compile, rows: &[Row]) -> Option<Vec<(usize, usize, usize, usize)>> {
    let table = read_table(&base.0, &base.1, name)?;
    let votes = wanted(&table, section(&base.0, name)?, &assembly(&base.2, name), rows);
    Some(votes.iter().filter_map(|(&p, &(w, n))| table.registers.get(&p).map(|&r| (p, r, w, n))).collect())
}

/// Two values that live together cannot want one register: a stray row said so of the one with fewer operands. When
/// the rows say nothing of a value and its rivals want every register the target uses but one, it wants that one; as many
/// such rivals as registers left share them, the lowest to the one with the most references.
fn one_each(table: &Table, want: Vec<Option<(usize, usize)>>, used: u32) -> Vec<Option<(usize, usize)>> {
    let taken = |k: usize, (reg, votes): (usize, usize)| table.values[k].rivals.iter().any(|&r| want[r].is_some_and(|w| w.0 == reg && w.1 > votes));
    let mut out: Vec<Option<(usize, usize)>> = (0..want.len()).map(|k| want[k].filter(|&w| !taken(k, w))).collect();
    let mut open: Vec<usize> = (0..out.len()).filter(|&k| out[k].is_none()).collect();
    open.sort_by_key(|&k| std::cmp::Reverse(table.values[k].refs));
    let rest = |out: &[Option<(usize, usize)>], k: usize| table.values[k].rivals.iter().filter_map(|&r| out[r]).fold(used & !FIXED, |u, w| u & !(1 << w.0));
    // the certain ones first
    for most in [1, HARD as u32] {
        for &k in &open {
            let left = rest(&out, k);
            if out[k].is_some() || left == 0 || left.count_ones() > most {
                continue;
            }
            let mates = open.iter().filter(|&&o| out[o].is_none() && table.values[k].rivals.contains(&o) && rest(&out, o) == left).count();
            if left.count_ones() == 1 || left.count_ones() as usize == mates + 1 {
                out[k] = Some((left.trailing_zeros() as usize, 1));
            }
        }
    }
    out
}

/// `(value, rivals)`: one of the rivals has to be placed before the value, or it takes the register that rival wants.
fn orders(table: &Table, want: &[Option<(usize, usize)>]) -> Vec<(usize, Vec<usize>)> {
    let mut out = vec![];
    for (k, v) in table.values.iter().enumerate() {
        let Some((mine, _)) = want[k] else { continue };
        let preferred = v.classes[0] >> mine & 1 == 1;
        let class = if preferred { v.classes[0] } else { v.classes[1] };
        let barred = v.hard | if v.crosses_calls { CALL_USED } else { FIXED };
        let cheap = |r: usize| CALL_USED >> r & 1 == 1;
        for other in 0..HARD {
            if other == mine || class >> other & 1 == 0 || barred >> other & 1 == 1 {
                continue;
            }
            // every register of the preferred class is tried before the first outside it; in a class those that cost no
            // save before the saved ones, each lot in number order
            let first = (!preferred && v.classes[0] >> other & 1 == 1) || (cheap(other) && !cheap(mine)) || (cheap(other) == cheap(mine) && other < mine);
            let holders: Vec<usize> = v.rivals.iter().copied().filter(|&r| want[r].is_some_and(|w| w.0 == other)).collect();
            if first && !holders.is_empty() {
                out.push((k, holders));
            }
        }
    }
    out
}

// ---- the search ----

/// What one fence at a site does: the references it adds, and how many instructions it changed besides registers.
struct Effect {
    adds: Vec<(usize, i64)>,
    changed: usize,
}

fn effect(base: &Table, base_asm: &[Line], probe: &Table, asm: &[Line]) -> Option<Effect> {
    let at: HashMap<usize, &Value> = probe.values.iter().map(|v| (v.pseudo, v)).collect();
    if at.len() != base.values.len() {
        return None;
    }
    let mut adds = vec![];
    for (k, v) in base.values.iter().enumerate() {
        let now = at.get(&v.pseudo)?;
        // a loop moves a note or two, and a value's life with them; more is another program, not other weights
        if now.length.abs_diff(v.length) > (v.length / 10).max(1) as u64 {
            return None;
        }
        if now.refs != v.refs {
            adds.push((k, now.refs - v.refs));
        }
    }
    let mut count: HashMap<(&str, &str), i64> = HashMap::new();
    for (lines, sign) in [(base_asm, 1), (asm, -1)] {
        for l in lines {
            *count.entry((&l.op, &l.masked)).or_default() += sign;
        }
    }
    Some(Effect { adds, changed: count.values().map(|n| n.unsigned_abs() as usize).sum() })
}

#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    /// Operands whose value the replay still puts in another register than the target's: 0 is a solution.
    pub wrong: usize,
    pub depths: Vec<(usize, usize)>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Answer {
    /// How many of the base compile's globally placed values there are, and how many the replay puts where the compiler did.
    pub values: usize,
    pub reproduced: usize,
    /// `(value, its register, the target's, operands that say so)` of each value in the wrong register.
    pub wrong: Vec<(usize, usize, usize, usize)>,
    /// How many of those are block-local values, which `local-alloc` places: no plan here is about them.
    pub local: usize,
    pub plans: Vec<Plan>,
}

/// The depths that bring every value before the rivals it has to precede, one pair at a time from the lowest priority up:
/// a value raised over the one below it may have to be passed by the one above, which comes later. Each time by the effect
/// that changes the fewest instructions and raises it most for what it does to the others. On a long function many values are out of order at once and some
/// must go tens of fences up; the search's few steps from the start do not get there (354 instructions, twelve values
/// that live everywhere: 8120 -> 4920 by the search in twelve minutes, 0 by this).
fn ladder(table: &Table, start: &[i64], orders: &[(usize, Vec<usize>)], effects: &[(Vec<(usize, i64)>, Vec<(usize, usize)>)]) -> Option<Vec<usize>> {
    let (mut refs, mut depth) = (start.to_vec(), vec![0; effects.len()]);
    for _ in 0..LADDER {
        let weight: Vec<i64> = table.values.iter().zip(&refs).map(|(v, &r)| priority(r, v)).collect();
        let behind = orders.iter().filter_map(|(k, holders)| {
            let best = holders.iter().copied().max_by_key(|&h| weight[h])?;
            (weight[best] <= weight[*k]).then_some((*k, best))
        });
        let Some((below, value)) = behind.min_by_key(|&(k, _)| weight[k]) else { return Some(depth) };
        let cheapest = (0..effects.len()).filter(|&e| depth[e] < effects[e].1.len() * MAX_DEPTH).filter_map(|e| {
            let own = effects[e].0.iter().find(|a| a.0 == value && a.1 > 0)?.1;
            let others: f64 = effects[e].0.iter().filter(|a| a.0 != value).map(|a| a.1.abs() as f64).sum();
            Some((effects[e].1[0].0, others / own as f64, e))
        });
        let (.., e) = cheapest.min_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)).then(a.2.cmp(&b.2)))?;
        // a little further than a tie, for a length that moves by one
        let goal = weight[below] + weight[below] / 50 + 1;
        while depth[e] < effects[e].1.len() * MAX_DEPTH && priority(refs[value], &table.values[value]) < goal {
            depth[e] += 1;
            effects[e].0.iter().for_each(|&(k, n)| refs[k] += n);
        }
    }
    None
}

struct State {
    rank: f64,
    cost: usize,
    refs: Vec<i64>,
    /// Depth by effect (an index into `effects`).
    depth: Vec<usize>,
}

/// Depth vectors that lower `wrong`, found by annealing from no fence at all: for a target several fences away, where every
/// step on the way looks no better than none (six loops on one test, five on another and one on each of three more).
/// Always the same draw. An answer is taken back as far as `wrong` allows.
fn anneal(most: &[usize], before: usize, limit: usize, wrong: impl Fn(&[usize]) -> usize) -> Vec<(usize, Vec<usize>)> {
    if most.is_empty() {
        return vec![];
    }
    let mut state = 0x2545_F491_4F6C_DD1Du64;
    let mut draw = |below: usize| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state >> 33) as usize % below
    };
    let mut out: Vec<(usize, Vec<usize>)> = vec![];
    for _ in 0..RESTARTS {
        let mut depth = vec![0usize; most.len()];
        let cost = |w: usize, d: &[usize]| w as f64 + 0.08 * d.iter().sum::<usize>() as f64;
        let (mut left, mut best) = (before, (before, depth.clone()));
        for step in 0..ANNEAL {
            let heat = 1.5 * (1.0 - step as f64 / ANNEAL as f64) + 0.05;
            let at = draw(most.len());
            let old = depth[at];
            depth[at] = if draw(2) == 0 { (old + 1 + draw(3)).min(most[at]) } else { old - draw(old + 1) };
            let now = wrong(&depth);
            let mut was = depth.clone();
            was[at] = old;
            let worse = cost(now, &depth) - cost(left, &was);
            if worse > 0.0 && draw(1 << 20) as f64 / (1u64 << 20) as f64 > (-worse / heat).exp() {
                depth[at] = old;
                continue;
            }
            left = now;
            if (now, depth.iter().sum::<usize>()) < (best.0, best.1.iter().sum()) {
                best = (now, depth.clone());
            }
        }
        let (left, mut depth) = best;
        for at in 0..depth.len() {
            while depth[at] > 0 {
                depth[at] -= 1;
                if wrong(&depth) > left {
                    depth[at] += 1;
                    break;
                }
            }
        }
        if left < before && !out.iter().any(|o| o.1 == depth) {
            out.push((left, depth));
        }
        if out.iter().filter(|o| o.0 == 0).count() >= limit {
            break;
        }
    }
    out
}

/// One compile: its `.lreg` dump, `.greg` dump and assembly.
pub type Compile = (String, String, String);

/// The registers the target's instructions name.
fn registers_of(rows: &[Row]) -> u32 {
    rows.iter().flat_map(|r| r.1.split(|c: char| !c.is_alphanumeric())).filter_map(register).fold(0, |u, r| u | 1 << r)
}

/// `solve(name, base, rows, probes, limit)`; `probes` are `(site, compile with that site one deep)`.
pub fn solve(name: &str, base: &Compile, rows: &[Row], probes: &[(usize, Compile)], limit: usize) -> Option<Answer> {
    let table = read_table(&base.0, &base.1, name)?;
    let asm = assembly(&base.2, name);
    let votes = wanted(&table, section(&base.0, name)?, &asm, rows);
    let want = one_each(&table, table.values.iter().map(|v| votes.get(&v.pseudo).copied()).collect(), registers_of(rows));
    let start: Vec<i64> = table.values.iter().map(|v| v.refs).collect();
    let now = replay(&table, &start);
    let mut answer = Answer {
        values: table.values.len(),
        reproduced: table.values.iter().zip(&now).filter(|(v, r)| table.registers.get(&v.pseudo) == r.as_ref()).count(),
        wrong: votes.iter().filter_map(|(&p, &(w, n))| table.registers.get(&p).filter(|&&r| r != w).map(|&r| (p, r, w, n))).collect(),
        ..Answer::default()
    };
    answer.local = answer.wrong.iter().filter(|w| table.values.iter().all(|v| v.pseudo != w.0)).count();
    let wrong = |refs: &[i64]| replay(&table, refs).iter().zip(&want).map(|(r, w)| w.map_or(0, |(reg, n)| if *r == Some(reg) { 0 } else { n })).sum::<usize>();
    let before = wrong(&start);
    if before == 0 {
        return Some(answer);
    }
    // the sites that add the same references are one move; the least disturbing of them is written first
    let mut moves: BTreeMap<Vec<(usize, i64)>, Vec<(usize, usize)>> = BTreeMap::new();
    for (site, compile) in probes {
        let Some(probe) = read_table(&compile.0, &compile.1, name) else { continue };
        if let Some(e) = effect(&table, &asm, &probe, &assembly(&compile.2, name)).filter(|e| !e.adds.is_empty()) {
            moves.entry(e.adds).or_default().push((e.changed, *site));
        }
    }
    let effects: Vec<(Vec<(usize, i64)>, Vec<(usize, usize)>)> = moves
        .into_iter()
        .map(|(adds, mut sites)| {
            sites.sort();
            (adds, sites)
        })
        .collect();
    let orders = orders(&table, &want);
    // how far the priorities are from the wanted order: it falls with every step that brings a pair closer, where the
    // count of wrong registers stands still until the pair has traded places
    let distance = |refs: &[i64]| {
        let weight: Vec<f64> = table.values.iter().zip(refs).map(|(v, &r)| ((priority(r, v) + 1) as f64).ln()).collect();
        orders.iter().map(|(k, holders)| holders.iter().map(|&h| weight[*k] - weight[h]).fold(f64::INFINITY, f64::min)).filter(|&d| d >= 0.0).map(|d| d + 0.05).sum::<f64>()
    };
    let mut found: Vec<(usize, usize, Vec<usize>)> = vec![];
    if let Some(depth) = ladder(&table, &start, &orders, &effects) {
        let mut refs = start.clone();
        for ((adds, _), &d) in effects.iter().zip(&depth) {
            adds.iter().for_each(|&(k, n)| refs[k] += n * d as i64);
        }
        found.push((wrong(&refs), depth.iter().sum(), depth));
        found.retain(|f| f.0 < before);
    }
    let mut seen: HashMap<Vec<i64>, usize> = HashMap::from([(start.clone(), 0)]);
    let mut beam = vec![State { rank: distance(&start), cost: 0, refs: start.clone(), depth: vec![0; effects.len()] }];
    let steps = if found.first().is_some_and(|f| f.0 == 0) && effects.len() > MAX_MOVES { 0 } else { STEPS };
    for _ in 0..steps {
        let mut next = vec![];
        for state in &beam {
            for (e, (adds, sites)) in effects.iter().enumerate().take(MAX_MOVES) {
                for more in MORE {
                    if state.depth[e] + more > sites.len() * MAX_DEPTH {
                        break;
                    }
                    let mut refs = state.refs.clone();
                    adds.iter().for_each(|&(k, n)| refs[k] += n * more as i64);
                    let cost = state.cost + more;
                    if seen.get(&refs).is_some_and(|&c| c <= cost) {
                        continue;
                    }
                    seen.insert(refs.clone(), cost);
                    let mut depth = state.depth.clone();
                    depth[e] += more;
                    next.push(State { rank: distance(&refs) + 0.02 * cost as f64, cost, refs, depth });
                }
            }
        }
        next.sort_by(|a, b| a.rank.total_cmp(&b.rank).then(a.cost.cmp(&b.cost)));
        next.truncate(WIDTH);
        beam = next;
        found.extend(beam.iter().map(|s| (wrong(&s.refs), s.cost, s.depth.clone())).filter(|f| f.0 < before));
        if beam.is_empty() || found.iter().filter(|f| f.0 == 0).count() >= limit {
            break;
        }
    }
    if effects.len() <= MAX_MOVES && !found.iter().any(|f| f.0 == 0) {
        let refs_at = |depth: &[usize]| {
            let mut refs = start.clone();
            for (d, (adds, _)) in depth.iter().zip(&effects) {
                adds.iter().for_each(|&(k, n)| refs[k] += n * *d as i64);
            }
            refs
        };
        let most: Vec<usize> = effects.iter().map(|(_, sites)| sites.len() * MAX_DEPTH).collect();
        found.extend(anneal(&most, before, limit, |depth| wrong(&refs_at(depth))).into_iter().map(|(w, d)| (w, d.iter().sum(), d)));
    }
    let disturbed = |depth: &[usize]| depth.iter().zip(&effects).filter(|(d, _)| **d > 0).map(|(d, (_, sites))| sites.iter().take(d.div_ceil(MAX_DEPTH)).map(|s| s.0).sum::<usize>()).sum::<usize>();
    let mut found: Vec<(usize, usize, Vec<usize>)> = found.into_iter().map(|(w, c, d)| (w, c + disturbed(&d), d)).collect();
    found.sort();
    found.dedup();
    for (wrong, _, depth) in found.into_iter().take(limit) {
        let mut depths = vec![];
        for (total, (_, sites)) in depth.iter().zip(&effects) {
            let mut left = *total;
            for &(_, site) in sites {
                if left == 0 {
                    break;
                }
                depths.push((site, left.min(MAX_DEPTH)));
                left -= left.min(MAX_DEPTH);
            }
        }
        depths.sort();
        answer.plans.push(Plan { wrong, depths });
    }
    Some(answer)
}

/// Depths one statement is offered at alone; one and two are other families' (`one_shot_scope`, `statement_scope_weight`).
const ALONE: [usize; 3] = [5, 3, 9];
const ALONE_LIMIT: usize = 72;

/// `variants(source, name)`: one statement in a deep fence, the shortest statements first, for a caller without a compile to solve
/// from. A small statement holds few names, so its weight goes to one or two values; the depth needed is often five or more.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let mut plain: Vec<(usize, usize)> = sites(source, name).iter().enumerate().filter(|(_, s)| s.kind == Kind::Statement).map(|(k, s)| (s.end - s.start, k)).collect();
    plain.sort();
    let pairs = ALONE.iter().flat_map(|&d| plain.iter().map(move |&(_, k)| (k, d)));
    pairs.filter_map(|p| apply(source, name, &[p])).take(ALONE_LIMIT).map(|t| (cs("deep_statement_fence"), t)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use fmt::*;
    let string = |t: &str| text(t).iter().collect::<String>();
    let pairs = |t: &str| items(t).iter().map(|p| items(p)).filter(|p| p.len() == 2).map(|p| (int(p[0]).max(0) as usize, int(p[1]).max(0) as usize)).collect::<Vec<_>>();
    let compile = |t: &[&str]| (string(t[0]), string(t[1]), string(t[2]));
    match name {
        "fence_depths.variants" if a.len() >= 2 => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        "fence_depths.sites" if a.len() >= 2 => {
            let found = sites(&text(a[0]), &text(a[1]));
            let kind = |k: Kind| s(&cs(match k { Kind::Statement => "statement", Kind::Guard { .. } => "test", Kind::Half { .. } => "half" }));
            Some(list(&found, |f| tuple(&[kind(f.kind), i(f.start), i(f.end)])))
        }
        "fence_depths.apply" if a.len() >= 3 => Some(opt(apply(&text(a[0]), &text(a[1]), &pairs(a[2])), |t| s(&t))),
        "fence_depths.solve" if a.len() >= 5 => {
            let base = items(a[1]);
            if base.len() != 3 {
                return Some("ni".into());
            }
            let rows: Vec<Row> = items(a[2]).iter().map(|r| items(r)).filter(|r| r.len() == 3).map(|r| compile(&r)).collect();
            let probes: Vec<(usize, Compile)> = items(a[3]).iter().map(|p| items(p)).filter(|p| p.len() == 4).map(|p| (int(p[0]).max(0) as usize, compile(&p[1..]))).collect();
            Some(opt(solve(&string(a[0]), &compile(&base), &rows, &probes, int(a[4]).max(1) as usize), |r| {
                tuple(&[
                    i(r.values),
                    i(r.reproduced),
                    list(&r.wrong, |w| tuple(&[i(w.0), i(w.1), i(w.2), i(w.3)])),
                    i(r.local),
                    list(&r.plans, |p| tuple(&[i(p.wrong), list(&p.depths, |d| tuple(&[i(d.0), i(d.1)]))])),
                ])
            }))
        }
        "fence_depths.wants" if a.len() >= 3 => {
            let base = items(a[1]);
            if base.len() != 3 {
                return Some("ni".into());
            }
            let rows: Vec<Row> = items(a[2]).iter().map(|r| items(r)).filter(|r| r.len() == 3).map(|r| compile(&r)).collect();
            Some(opt(wants(&string(a[0]), &compile(&base), &rows), |w| list(&w, |v| tuple(&[i(v.0), i(v.1), i(v.2), i(v.3)]))))
        }
        n if n.starts_with("fence_depths.") => Some("ni".into()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_short_statement_is_offered_five_deep_first() {
        let out: Vec<String> = variants(&cs(SOURCE), &cs("f")).into_iter().map(|v| v.1.into_iter().collect()).collect();
        assert!(out[0].contains(&format!("{}i++;{}", "do { ".repeat(5), " } while (0);".repeat(5))), "{}", out[0]);
        assert!(out.len() <= ALONE_LIMIT);
    }

    const SOURCE: &str = "static inline void set(T *a, s32 n) {\n    a->n = n;\n}\nvoid outside(T *a) {\n    a->n = 9;\n}\nvoid f(T *p, s32 k) {\n    s32 i = 0;\n    T *q;\n    q = p->next;\n    if (p->a && q->b) {\n        set(p, k);\n        outside(q);\n    }\n    while (i < k) {\n        if (p->b == i) break;\n        i++;\n    }\n    if (k) p->a = 1; else p->a = 2;\n}\n";

    fn at(source: &str, name: &str) -> Vec<(Kind, String)> {
        let text = cs(source);
        sites(&text, &cs(name)).iter().map(|s| (s.kind, text[s.start..s.end].iter().collect::<String>())).collect()
    }

    fn write(source: &str, depths: &[(usize, usize)]) -> Option<String> {
        apply(&cs(source), &cs("f"), depths).map(|t| t.iter().collect())
    }

    fn site(source: &str, wanted: &str, kind: fn(Kind) -> bool) -> usize {
        at(source, "f").iter().position(|(k, t)| kind(*k) && t == wanted).unwrap()
    }

    #[test]
    fn finds_the_statements_of_the_function_and_of_its_static_helpers() {
        let found = at(SOURCE, "f");
        let statements: Vec<&str> = found.iter().filter(|f| f.0 == Kind::Statement).map(|f| f.1.lines().next().unwrap()).collect();
        // no declaration, nothing of a function with code of its own, and no `if` whose `break` a new loop would catch
        assert_eq!(
            statements,
            ["a->n = n;", "q = p->next;", "if (p->a && q->b) {", "set(p, k);", "outside(q);", "while (i < k) {", "i++;", "if (k) p->a = 1; else p->a = 2;", "p->a = 1;", "p->a = 2;"]
        );
        let tests: Vec<&str> = found.iter().filter(|f| matches!(f.0, Kind::Guard { .. })).map(|f| f.1.lines().next().unwrap()).collect();
        assert_eq!(tests, ["if (p->a && q->b) {", "if (p->b == i) break;"], "an `if` with an `else` has no test site");
        assert_eq!(found.iter().filter(|f| matches!(f.0, Kind::Half { .. })).count(), 1);
    }

    #[test]
    fn halves_only_of_an_and() {
        for test in ["a || b && c", "a ? b && c : d", "g(a && b)"] {
            let source = format!("void f(s32 a) {{\n    if ({test}) g(a);\n}}\n");
            assert!(at(&source, "f").iter().all(|s| !matches!(s.0, Kind::Half { .. })), "{test}");
        }
    }

    #[test]
    fn writes_each_kind_of_site() {
        let s = "void f(T *p) {\n    if (p->a && p->b) p->c = 1;\n    else2(p);\n}\n";
        let whole = "if (p->a && p->b) p->c = 1;";
        let statement = site(s, "p->c = 1;", |k| k == Kind::Statement);
        let guard = site(s, whole, |k| matches!(k, Kind::Guard { .. }));
        let half = site(s, whole, |k| matches!(k, Kind::Half { .. }));
        let outer = site(s, whole, |k| k == Kind::Statement);
        assert!(write(s, &[(statement, 2)]).unwrap().contains("if (p->a && p->b) do { do { p->c = 1; } while (0); } while (0);\n"));
        assert!(write(s, &[(guard, 1), (statement, 1)])
            .unwrap()
            .contains("{ do { if (!(p->a && p->b)) goto past_1__; } while (0); do { p->c = 1; } while (0); past_1__: ; }\n"));
        assert!(write(s, &[(half, 1), (outer, 1)]).unwrap().contains("do { { if (p->a ) { do { if ( p->b) p->c = 1; } while (0); } } } while (0);\n"));
        assert!(write(s, &[(half, 1), (statement, 1)]).unwrap().contains("if ( p->b) do { p->c = 1; } while (0); } while (0); } }\n"));
        assert!(write(s, &[(guard, 1), (outer, 1)]).unwrap().contains("p->c = 1; past_1__: ; } } while (0);\n"));
        assert_eq!(write(s, &[(guard, 1), (half, 1)]), None, "both rewrite the head of one `if`");
        assert_eq!(write(s, &[(statement, MAX_DEPTH + 1)]), None);
        assert_eq!(write(s, &[(99, 1)]), None);
        assert_eq!(write(s, &[(statement, 0)]).unwrap(), s);
    }

    /// Two values that live across blocks, 20 and 21, with these references over ten instructions each.
    fn compile(refs: (usize, usize), registers: (usize, usize)) -> Compile {
        let lreg = format!(
            ";; Function f\n\n22 registers.\n\nRegister 20 used {} times across 10 insns; set 1 time; user var; pref LO_REGS.\n\nRegister 21 used {} times across 10 insns; set 1 time; user var; pref LO_REGS.\n\n(insn 4 2 6 (set (reg/v:SI 20)\n        (const_int 5)) 1 {{*movsi_insn}} (nil)\n    (nil))\n\n(insn 6 4 8 (set (reg/v:SI 21)\n        (const_int 7)) 1 {{*movsi_insn}} (nil)\n    (nil))\n",
            refs.0, refs.1
        );
        let greg = format!(
            ";; Function f\n\n;; 2 regs to allocate: 20 21\n;; 20 conflicts: 20 21 13\n;; 21 conflicts: 20 21 13\n\n;; Register dispositions:\n20 in {}  21 in {}  \n\n;; Hard regs used:  0 1\n",
            registers.0, registers.1
        );
        let asm = format!("f:\n\tmov\tr{}, #5\t@ 4\t*movsi_insn/2\t[length = 2]\n\tmov\tr{}, #7\t@ 6\t*movsi_insn/2\t[length = 2]\n", registers.0, registers.1);
        (lreg, greg, asm)
    }

    fn rows(pairs: &[(&str, &str)]) -> Vec<Row> {
        pairs.iter().map(|(t, c)| ("r".into(), t.to_string(), c.to_string())).collect()
    }

    #[test]
    fn solves_the_depth_that_trades_two_registers() {
        // 20 goes first (4 references to 3) and takes r0; the target gives r0 to 21. One fence only ties, and a tie goes to
        // the lower number, so the site must stand two deep.
        let base = compile((4, 3), (0, 1));
        let probes = [(5, compile((5, 3), (0, 1))), (7, compile((4, 4), (0, 1)))];
        let answer = solve("f", &base, &rows(&[("movs r1, #5", "movs r0, #5"), ("movs r0, #7", "movs r1, #7")]), &probes, 4).unwrap();
        assert_eq!((answer.values, answer.reproduced, answer.local), (2, 2, 0));
        assert_eq!(answer.wrong, [(20, 0, 1, 1), (21, 1, 0, 1)]);
        assert_eq!(answer.plans[0], Plan { wrong: 0, depths: vec![(7, 2)] });
        assert_eq!(wants("f", &base, &rows(&[("movs r1, #5", "movs r0, #5"), ("movs r0, #7", "movs r1, #7")])).unwrap(), [(20, 0, 1, 1), (21, 1, 0, 1)]);
    }

    #[test]
    fn a_ladder_of_many_values_is_climbed_from_the_bottom() {
        // eight values that all live together, the last with the most references: the target gives them r0 to r7 in order
        let value = |k: usize| Value {
            pseudo: 20 + k, refs: 4 + k as i64, length: 100, size: 1, classes: [0xFF, 0x1FFFF], crosses_calls: false, hard: 1 << 13, prefers: 0, rivals: (0..8).filter(|&o| o != k).collect(),
        };
        let table = Table { values: (0..8).map(value).collect(), registers: BTreeMap::new(), taken: 0 };
        let want: Vec<Option<(usize, usize)>> = (0..8).map(|r| Some((r, 1))).collect();
        let start: Vec<i64> = table.values.iter().map(|v| v.refs).collect();
        // a statement of each value alone, and one of all of them, which helps nobody
        let mut effects: Vec<(Vec<(usize, i64)>, Vec<(usize, usize)>)> = (0..8).map(|k| (vec![(k, 1)], vec![(0, k), (0, 20 + k)])).collect();
        effects.push(((0..8).map(|k| (k, 1)).collect(), vec![(0, 9)]));
        let depth = ladder(&table, &start, &orders(&table, &want), &effects).unwrap();
        let refs: Vec<i64> = start.iter().zip(&depth).map(|(r, &d)| r + d as i64).collect();
        assert_eq!(replay(&table, &refs), (0..8).map(Some).collect::<Vec<_>>());
        assert_eq!((depth[7], depth[8]), (0, 0));
        // one in r12 has tried every low register first, r7 too, though a call spares that one
        let mut high = want.clone();
        high[0] = Some((12, 1));
        assert!(orders(&table, &high).contains(&(0, vec![7])));
        // a stray row that gives the last the first's register is not believed
        let mut stray = want.clone();
        (stray[0], stray[7]) = (Some((0, 9)), Some((0, 1)));
        assert_eq!(one_each(&table, stray.clone(), 0)[7], None);
        // and the one register left over is the last's
        assert_eq!(one_each(&table, stray, 0xFF)[7], Some((7, 1)));
        // two left over go by their references, and three for two values are not told apart
        let mut two = want.clone();
        (two[2], two[7]) = (None, None);
        let told = one_each(&table, two.clone(), 0xFF);
        assert_eq!((told[2], told[7]), (Some((7, 1)), Some((2, 1))));
        assert_eq!(one_each(&table, two, 0x1FF)[7], None);
        // no statement raises the first: no plan, and no endless climb
        assert_eq!(ladder(&table, &start, &orders(&table, &want), &effects[1..8]), None);
    }

    #[test]
    fn a_copy_and_a_high_register_say_what_the_target_wants() {
        let line = |t: &str| read_line(t, None);
        assert_eq!(copied(&line("mov ip, r0")), Some((12, 0)));
        assert_eq!(copied(&line("adds r7, r0, #0")), Some((7, 0)));
        assert_eq!(copied(&line("adds r7, r0, #4")), None);
        assert_eq!(copied(&line("add r7, r0, r1")), None);
        let base = compile((4, 3), (0, 1));
        let probes = [(7, compile((4, 4), (0, 1)))];
        // the target's 5 goes to ip by way of r1, a row of its own
        let mut wants = rows(&[("movs r1, #5", "movs r0, #5"), ("movs r0, #7", "movs r1, #7")]);
        wants.insert(1, ("<".into(), "mov ip, r1".into(), String::new()));
        assert_eq!(solve("f", &base, &wants, &probes, 4).unwrap().wrong, [(20, 0, 12, 1), (21, 1, 0, 1)]);
    }

    #[test]
    fn anneals_to_depths_no_single_step_points_at() {
        // nothing is gained until three sites stand at their depths together
        let wrong = |d: &[usize]| if d[0] >= 3 && d[2] >= 2 && d[3] == 1 { 0 } else { 4 + (d[0] + d[2]) % 2 };
        let found = anneal(&[6, 6, 6, 6], 4, 4, wrong);
        assert!(found.contains(&(0, vec![3, 0, 2, 1])), "{found:?}");
        assert_eq!(found, anneal(&[6, 6, 6, 6], 4, 4, wrong));
        assert!(anneal(&[], 4, 4, |_| 0).is_empty());
    }

    #[test]
    fn has_no_plan_when_no_register_is_wrong_or_no_site_helps() {
        let base = compile((4, 3), (0, 1));
        let same = rows(&[("movs r0, #5", "movs r0, #5"), ("movs r1, #8", "movs r1, #7")]);
        let probes = [(7, compile((4, 4), (0, 1)))];
        assert_eq!(solve("f", &base, &same, &probes, 4).unwrap().plans, []);
        let swapped = rows(&[("movs r1, #5", "movs r0, #5"), ("movs r0, #7", "movs r1, #7")]);
        assert_eq!(solve("f", &base, &swapped, &[(5, compile((5, 3), (0, 1)))], 4).unwrap().plans, []);
        assert!(solve("f", &("".into(), "".into(), "".into()), &swapped, &probes, 4).is_none());
    }

    #[test]
    fn replays_the_preference_the_calls_and_the_saved_registers() {
        let value = |pseudo, refs, crosses_calls, prefers, rivals: &[usize]| Value {
            pseudo, refs, length: 10, size: 1, classes: [0xFF, 0x1FFFF], crosses_calls, hard: 1 << 13, prefers, rivals: rivals.to_vec(),
        };
        // the first prefers r2 and gets it; the second crosses a call, so r0-r3 are not for it; the third takes the free r0
        let table = Table { values: vec![value(20, 8, false, 1 << 2, &[1, 2]), value(21, 6, true, 0, &[0, 2]), value(22, 3, false, 0, &[0, 1])], registers: BTreeMap::new(), taken: 0 };
        assert_eq!(replay(&table, &[8, 6, 3]), [Some(2), Some(4), Some(0)]);
    }

    #[test]
    fn answers_through_the_wire() {
        let wire = |t: &str| fmt::wire(t);
        let source = "void f(T *p) {\n    p->a = 1;\n}\n";
        assert!(dispatch("fence_depths.sites", &[&wire(source), &wire("f")]).unwrap().ends_with(",i:19,i:28)]"));
        assert!(dispatch("fence_depths.apply", &[&wire(source), &wire("f"), "[[0,1]]"]).unwrap().starts_with("s:"));
        assert_eq!(dispatch("fence_depths.apply", &[&wire(source), &wire("f"), "[[3,1]]"]).unwrap(), "none");
        assert_eq!(dispatch("fence_depths.solve", &[&wire("f"), "[]", "[]", "[]", "4"]).unwrap(), "ni");
    }
}
