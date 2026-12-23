//! A straight run of stores through one pointer argument (`o->x70 = 0x44C; o->x10 = 0; ..`) written in another
//! order than the target's: put the stores in the order the target issues them, and then also give each group of
//! constants the target builds together its locals, set just before a `do { } while (0);` around that group's
//! stores (the shape `store_group_constant_fence` gives the run's head, for every group the target shows).
//!
//! The order comes from the target: each store's field offset (read from offset-named fields, `x6C`, `unk_6C`,
//! `field_6C`) is matched to the target's stores through the same pointer register, occurrence by occurrence, so
//! two stores to one field keep their order. A store whose value the target loads through another pointer (a float
//! read and converted, `lwc1; trunc.w.s; swc1`) is placed by its load, since the scheduler sinks the store itself.
//! A local set from a global (`p = gPlayerActor;`) goes where the target loads that global, else just before its
//! first reader. Nothing crosses a call, a read through the stored pointer or a local set twice.
//!
//! The groups: the target's constant builds (`li`, `lui; addiu`, a global's `lui; lw`) that run together between
//! two stores form a cluster; a cluster of two or more, or one whose value is not stored next, was launched ahead of
//! its users (SN64 GCC 2.8.1 sched.c: the first insn after a loop note depends on every register set before it, so
//! values set in locals before a fence launch together there; written as literals each `li` lands by its store).
//! A 55-instruction camera initialiser went from 1115 (plain, the target's store order) to 55 with three such groups
//! and from its saved best (220, another store order) to the same 55 in one step; `constant_local_weight_scope`
//! then closes it (55 -> 30 -> 0).
//!
//! `store_target_order_globals`: the same for a run of stores to globals (`G = 0; A[2] = 0xFF;`), matched by
//! symbol and element offset (`%lo(A)` stores, or `off($r)` through `addiu $r, .., %lo(A)`), each reordered child
//! offered with `store_run_fence_base`'s fences over it as well: a 37-instruction frame reset went from its saved
//! best (200, another store order) to 0 in one step, where the fences alone needed the target's order first.
use super::integer_repair_support::{view, View};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "store_target_order";
const GROUPED: &str = "store_target_order_groups";
const GLOBALS: &str = "store_target_order_globals";
const MIN_STORES: usize = 3;
const MAX_STORES: usize = 40;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY, GROUPED, GLOBALS],
    needs: &["source", "name", "asm"],
    order: 169,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn is_ident(word: &str) -> bool {
    let mut chars = word.chars();
    matches!(chars.next(), Some(c) if c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn literal_value(word: &str) -> Option<i64> {
    let word = word.trim();
    let (neg, w) = match word.strip_prefix('-') {
        Some(rest) => (true, rest.trim()),
        None => (false, word),
    };
    let w = w.trim_end_matches(|c| c == 'u' || c == 'U' || c == 'l' || c == 'L');
    let v = if let Some(hex) = w.strip_prefix("0x").or_else(|| w.strip_prefix("0X")) {
        i64::from_str_radix(hex, 16).ok()?
    } else if !w.is_empty() && w.chars().all(|c| c.is_ascii_digit()) {
        w.parse().ok()?
    } else {
        return None;
    };
    Some(if neg { -v } else { v })
}

fn word_in(text: &str, word: &str) -> bool {
    let bytes = text.as_bytes();
    let mut from = 0;
    while let Some(found) = text[from..].find(word) {
        let start = from + found;
        let end = start + word.len();
        let before = start == 0 || !(bytes[start - 1].is_ascii_alphanumeric() || bytes[start - 1] == b'_');
        let after = end == bytes.len() || !(bytes[end].is_ascii_alphanumeric() || bytes[end] == b'_');
        if before && after {
            return true;
        }
        from = end;
    }
    false
}

/// A call in an expression: an identifier followed by `(` (casts are `(T)`, never `ident(`).
fn has_call(text: &str) -> bool {
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i].is_ascii_alphabetic() || bytes[i] == b'_' {
            let start = i;
            while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }
            let word = &text[start..i];
            let mut j = i;
            while j < bytes.len() && bytes[j] == b' ' {
                j += 1;
            }
            if j < bytes.len() && bytes[j] == b'(' && word != "sizeof" {
                return true;
            }
        } else {
            i += 1;
        }
    }
    false
}

/// The byte offset an offset-named field spells: `x6C`, `unk6C`, `unk_6C`, `field_6C`, `f6C`.
fn field_offset(field: &str) -> Option<i64> {
    for prefix in ["unk_", "unk", "field_", "x", "f", "_"] {
        if let Some(rest) = field.strip_prefix(prefix) {
            if !rest.is_empty() && rest.len() <= 4 && rest.chars().all(|c| c.is_ascii_hexdigit()) {
                return i64::from_str_radix(rest, 16).ok();
            }
        }
    }
    None
}

#[derive(Clone, Debug)]
enum Stmt {
    /// `base->field = value;`
    Store { field: String, offset: i64, value: String },
    /// `local = value;`
    Set { local: String, value: String },
}

fn parse(line: &str, base: &str, locals: &[String]) -> Option<Stmt> {
    let text = line.trim().strip_suffix(';')?;
    if text.contains(';') || text.contains("==") || text.contains('{') || text.contains('}') || has_call(text) {
        return None;
    }
    let (left, right) = text.split_once('=')?;
    let (left, right) = (left.trim(), right.trim());
    if left.ends_with(|c| "+-*/%&|^<>!".contains(c)) || right.is_empty() {
        return None;
    }
    if let Some((b, f)) = left.split_once("->") {
        let (b, f) = (b.trim(), f.trim());
        if b != base || !is_ident(f) || right.contains(&format!("{base}->")) || word_in(right, base) {
            return None;
        }
        return Some(Stmt::Store { field: f.to_string(), offset: field_offset(f)?, value: right.to_string() });
    }
    if is_ident(left) && locals.iter().any(|l| l == left) && !right.contains("->") {
        return Some(Stmt::Set { local: left.to_string(), value: right.to_string() });
    }
    None
}

#[derive(Clone, Debug)]
struct Insn {
    op: String,
    args: Vec<String>,
}

fn parse_asm(asm: &[char]) -> Vec<Insn> {
    let text: String = asm.iter().collect();
    let mut out = Vec::new();
    for raw in text.lines() {
        let mut line = raw.trim();
        while let Some(start) = line.find("/*") {
            match line[start..].find("*/") {
                Some(end) => {
                    let rest = format!("{}{}", &line[..start], &line[start + end + 2..]);
                    return_line(&rest, &mut out);
                    line = "";
                    break;
                }
                None => {
                    line = &line[..start];
                }
            }
        }
        if !line.is_empty() {
            return_line(line, &mut out);
        }
    }
    out
}

fn return_line(line: &str, out: &mut Vec<Insn>) {
    let line = line.trim();
    if line.is_empty() || line.ends_with(':') || line.starts_with('.') || line.starts_with("glabel") || line.starts_with("endlabel") {
        return;
    }
    let (op, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
    let args = rest.split(',').map(|a| a.trim().to_string()).filter(|a| !a.is_empty()).collect();
    out.push(Insn { op: op.to_string(), args });
}

/// `(offset, base)` of `off($reg)`.
fn memory(arg: &str) -> Option<(String, String)> {
    let open = arg.rfind('(')?;
    let base = arg[open + 1..].strip_suffix(')')?.trim().to_string();
    Some((arg[..open].trim().to_string(), base))
}

fn is_store(op: &str) -> bool {
    matches!(op, "sw" | "sh" | "sb" | "sd" | "swc1" | "sdc1")
}

fn is_load(op: &str) -> bool {
    matches!(op, "lw" | "lh" | "lhu" | "lb" | "lbu" | "ld" | "lwc1" | "ldc1")
}

fn is_branch(op: &str) -> bool {
    op.starts_with('b') || op.starts_with('j')
}

/// The register an instruction writes (none for stores and branches).
fn dest(insn: &Insn) -> Option<&str> {
    if is_store(&insn.op) || is_branch(&insn.op) || insn.args.is_empty() {
        return None;
    }
    if insn.op == "mtc1" || insn.op == "dmtc1" {
        return insn.args.get(1).map(|s| s.as_str());
    }
    Some(insn.args[0].as_str())
}

fn parse_offset(text: &str) -> Option<i64> {
    let (neg, w) = match text.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, text),
    };
    let v = if w.is_empty() {
        0
    } else if let Some(hex) = w.strip_prefix("0x").or_else(|| w.strip_prefix("0X")) {
        i64::from_str_radix(hex, 16).ok()?
    } else {
        w.parse().ok()?
    };
    Some(if neg { -v } else { v })
}

#[derive(Clone, Debug)]
struct AsmStore {
    pos: usize,
    offset: i64,
    value: String,
}

#[derive(Clone, Debug)]
enum Build {
    /// a constant or an address, in `reg`, built at `pos`
    Value { reg: String },
    /// a global's word loaded into `reg` (`lui; lw %lo(sym)`)
    Global { sym: String },
}

/// The stores through the argument's registers before the first branch or call, and the constant builds.
fn target_events(insns: &[Insn], arg_reg: &str) -> (Vec<AsmStore>, Vec<(usize, Build)>, Vec<Insn>) {
    let mut bases: Vec<String> = vec![arg_reg.to_string()];
    let mut stores = Vec::new();
    let mut builds = Vec::new();
    let mut region = Vec::new();
    for (pos, insn) in insns.iter().enumerate() {
        if is_branch(&insn.op) {
            break;
        }
        region.push(insn.clone());
        if is_store(&insn.op) && insn.args.len() == 2 {
            if let Some((off, base)) = memory(&insn.args[1]) {
                if bases.contains(&base) {
                    if let Some(offset) = parse_offset(&off) {
                        stores.push(AsmStore { pos, offset, value: insn.args[0].clone() });
                    }
                }
            }
            continue;
        }
        let Some(d) = dest(insn).map(|d| d.to_string()) else { continue };
        let source = insn.args.get(1).map(|s| s.as_str()).unwrap_or("");
        let moved = matches!(insn.op.as_str(), "addu" | "or" | "daddu" | "move")
            && bases.iter().any(|b| b == source)
            && insn.args.get(2).map(|a| a == "$zero" || a == "$0").unwrap_or(insn.op == "move");
        bases.retain(|b| *b != d);
        if moved {
            bases.push(d.clone());
            continue;
        }
        let a = &insn.args;
        let constant = (matches!(insn.op.as_str(), "addiu" | "ori" | "daddiu") && a.len() == 3 && (a[1] == "$zero" || a[1] == "$0"))
            || insn.op == "li";
        if constant {
            builds.push((pos, Build::Value { reg: d }));
        } else if insn.op == "lui" {
            builds.push((pos, Build::Value { reg: d }));
        } else if matches!(insn.op.as_str(), "addiu" | "ori") && a.len() == 3 && a[1] == d {
            // the low half of a `lui` pair: the pair is one build, at the `lui`
            if let Some(&(_, Build::Value { ref reg, .. })) = builds.last() {
                if *reg == d {
                    continue;
                }
            }
        } else if insn.op == "lw" && a.len() == 2 {
            if let Some((off, base)) = memory(&a[1]) {
                if base == d {
                    if let Some(sym) = off.strip_prefix("%lo(").and_then(|s| s.strip_suffix(')')) {
                        if let Some(&(lui, Build::Value { ref reg, .. })) = builds.last() {
                            if *reg == d {
                                builds.pop();
                                builds.push((lui, Build::Global { sym: sym.to_string() }));
                                continue;
                            }
                        }
                    }
                }
            }
        }
    }
    (stores, builds, region)
}

/// The position that orders a target store: its own, or that of the load through another pointer its value
/// comes from (followed back through conversions and moves).
fn store_key(insns: &[Insn], store: &AsmStore, bases_at: &dyn Fn(usize) -> bool) -> usize {
    let mut reg = store.value.clone();
    let mut at = store.pos;
    for _ in 0..4 {
        let Some(def) = (0..at).rev().find(|&i| dest(&insns[i]) == Some(reg.as_str())) else { return store.pos };
        let insn = &insns[def];
        if is_load(&insn.op) {
            let foreign = insn.args.get(1).and_then(|a| memory(a)).map(|(off, base)| {
                !off.starts_with("%lo(") && base != "$sp" && base != "$zero" && !bases_at(def)
            });
            return if foreign == Some(true) { def } else { store.pos };
        }
        let op = insn.op.as_str();
        let converts = ["trunc.", "cvt.", "mov.", "neg.", "abs.", "round.", "floor.", "ceil."].iter().any(|p| op.starts_with(p))
            || op == "mfc1"
            || op == "mtc1";
        if !converts {
            return store.pos;
        }
        reg = if op == "mtc1" { insn.args[0].clone() } else { insn.args.get(1).cloned().unwrap_or_default() };
        at = def;
    }
    store.pos
}

fn fresh(body: &str, taken: &[String], base: &str) -> String {
    let mut n = 0;
    loop {
        let name = format!("{base}{n}");
        if !word_in(body, &name) && !taken.contains(&name) {
            return name;
        }
        n += 1;
    }
}

fn params(head: &str) -> Vec<String> {
    let Some(open) = head.rfind('(') else { return vec![] };
    head[open + 1..]
        .trim_end_matches(|c: char| c == ')' || c.is_whitespace() || c == '{')
        .split(',')
        .map(|p| {
            let p = p.trim();
            let start = p.rfind(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).map(|i| i + 1).unwrap_or(0);
            p[start..].to_string()
        })
        .collect()
}

fn locals_of(clean_lines: &[&str]) -> Vec<String> {
    let mut out = Vec::new();
    for line in clean_lines {
        let t = line.trim();
        let Some(t) = t.strip_suffix(';') else { continue };
        if t.contains('=') || t.contains('(') {
            continue;
        }
        let words: Vec<&str> = t.split(|c: char| c == ',' || c == ' ' || c == '*').filter(|w| !w.is_empty()).collect();
        if words.len() < 2 || !matches!(words[0], "s8" | "u8" | "s16" | "u16" | "s32" | "u32" | "f32" | "f64" | "int" | "void" | "char" | "short" | "long" | "unsigned" | "signed" | "float" | "double" | "struct")
            && !words[0].chars().next().map(|c| c.is_ascii_uppercase()).unwrap_or(false)
        {
            continue;
        }
        // `T a, *b;`: every word after the type; `struct S *p;` skips the tag
        let skip = if words[0] == "struct" || words[0] == "unsigned" || words[0] == "signed" { 2 } else { 1 };
        out.extend(words.iter().skip(skip).filter(|w| is_ident(w)).map(|w| w.to_string()));
    }
    out
}

fn same_value(a: &str, b: &str) -> bool {
    match (literal_value(a), literal_value(b)) {
        (Some(x), Some(y)) => x == y,
        _ => a.split_whitespace().collect::<String>() == b.split_whitespace().collect::<String>(),
    }
}

/// `spB4.mC = e` or `sp40 = e`: the frame slot's name, the statement's offset from `$sp`, and its value.
fn frame_store(line: &str) -> Option<(String, i64, String)> {
    let text = line.trim().strip_suffix(';')?;
    if text.contains(';') || text.contains("==") || text.contains('{') || text.contains('}') || text.contains("++") || text.contains("--") || has_call(text) {
        return None;
    }
    let (left, right) = text.split_once('=')?;
    let (left, right) = (left.trim(), right.trim());
    if left.ends_with(|c| "+-*/%&|^<>!".contains(c)) || right.is_empty() || right.contains('=') {
        return None;
    }
    let (local, member) = left.split_once('.').map_or((left, None), |(l, m)| (l, Some(m)));
    let hex = local.strip_prefix("sp").filter(|h| !h.is_empty() && h.len() <= 4 && h.chars().all(|c| c.is_ascii_hexdigit()))?;
    let mut offset = i64::from_str_radix(hex, 16).ok()?;
    if let Some(member) = member {
        offset += field_offset(member).or_else(|| member.strip_prefix('m').and_then(|h| i64::from_str_radix(h, 16).ok()))?;
    }
    Some((local.to_string(), offset, right.to_string()))
}

/// A run of independent stores to frame records or `spXX` scalars, in the order of the target's `off($sp)` stores,
/// then in rising offsets (where the C's frame is not the target's, only the order of the offsets is known). A
/// 3x3 product stored in another order than the target's `swc1 0xB4..0xD4($sp)` went from 90 to 26.
fn frame_variants(source: &[char], opening: usize, end: usize, body: &str, insns: &[Insn]) -> Vec<(Vec<char>, Vec<char>)> {
    let original: String = source[opening + 1..end - 1].iter().collect();
    let lines: Vec<&str> = original.split('\n').collect();
    let clean: Vec<&str> = body.split('\n').collect();
    let mut output = Vec::new();
    if lines.len() != clean.len() {
        return output;
    }
    let targets: Vec<i64> = insns
        .iter()
        .filter(|i| is_store(&i.op) && i.args.len() == 2)
        .filter_map(|i| memory(&i.args[1]).filter(|(_, base)| base == "$sp").and_then(|(off, _)| parse_offset(&off)))
        .collect();
    let parsed: Vec<Option<(String, i64, String)>> = clean.iter().map(|l| frame_store(l)).collect();
    let mut start = 0;
    while start < parsed.len() {
        // the longest run from here whose stores are to distinct slots and whose values read none of them
        let mut run: Vec<&(String, i64, String)> = vec![];
        for stmt in parsed[start..].iter() {
            let Some(stmt) = stmt else { break };
            let clashes = run.iter().any(|r| r.1 == stmt.1 || word_in(&stmt.2, &r.0) || word_in(&r.2, &stmt.0));
            if clashes || word_in(&stmt.2, &stmt.0) || run.len() == MAX_STORES {
                break;
            }
            run.push(stmt);
        }
        if run.len() < MIN_STORES {
            start += 1;
            continue;
        }
        let mut orders: Vec<Vec<usize>> = vec![];
        let places: Vec<Option<usize>> = run.iter().map(|r| targets.iter().position(|&t| t == r.1)).collect();
        if places.iter().all(Option::is_some) {
            let mut order: Vec<usize> = (0..run.len()).collect();
            order.sort_by_key(|&k| places[k]);
            orders.push(order);
        }
        let mut rising: Vec<usize> = (0..run.len()).collect();
        rising.sort_by_key(|&k| run[k].1);
        orders.push(rising);
        orders.dedup();
        for order in orders {
            if order.iter().enumerate().all(|(at, &k)| at == k) {
                continue;
            }
            let mut all: Vec<&str> = lines.clone();
            for (at, &k) in order.iter().enumerate() {
                all[start + at] = lines[start + k];
            }
            let mut child: Vec<char> = source[..opening + 1].to_vec();
            child.extend(all.join("\n").chars());
            child.extend(source[end - 1..].iter());
            output.push((cs(FAMILY), child));
        }
        start += run.len();
    }
    output
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let body: String = part.body().iter().collect();
    if word_in(&body, "volatile") || word_in(&body, "asm") {
        return vec![];
    }
    let insns = parse_asm(asm);
    // a straight run stays one in a function with gotos (a label ends it), so only the pointer passes skip those
    let framed = frame_variants(source, part.opening, part.end, &body, &insns);
    if word_in(&body, "goto") {
        return framed;
    }
    let head: String = source[..part.opening].iter().collect();
    let args = params(&head);
    let original: String = source[part.opening + 1..part.end - 1].iter().collect();
    let lines: Vec<&str> = original.split('\n').collect();
    let clean: Vec<&str> = body.split('\n').collect();
    if lines.len() != clean.len() {
        return vec![];
    }
    let locals = locals_of(&clean);
    let mut output = Vec::new();
    for (index, base) in args.iter().enumerate().take(4) {
        if !is_ident(base) {
            continue;
        }
        let arg_reg = format!("$a{index}");
        let (asm_stores, builds, region) = target_events(&insns, &arg_reg);
        let parsed: Vec<Option<Stmt>> = clean.iter().map(|l| parse(l, base, &locals)).collect();
        // the longest run of parsed lines holding the stores
        let mut i = 0;
        while i < parsed.len() {
            if parsed[i].is_none() {
                i += 1;
                continue;
            }
            let start = i;
            while i < parsed.len() && parsed[i].is_some() {
                i += 1;
            }
            let run: Vec<Stmt> = parsed[start..i].iter().map(|s| s.clone().unwrap()).collect();
            let stores = run.iter().filter(|s| matches!(s, Stmt::Store { .. })).count();
            if !(MIN_STORES..=MAX_STORES).contains(&stores) {
                continue;
            }
            if let Some(children) = rewrite(base, &run, &asm_stores, &builds, &region, &body, &locals) {
                let indent: String = lines[start].chars().take_while(|c| c.is_whitespace()).collect();
                for (family, out, decl) in children {
                    let mut all: Vec<String> = lines.iter().map(|l| l.to_string()).collect();
                    all.splice(start..i, out.iter().map(|l| format!("{indent}{l}")));
                    if let Some(decl) = decl {
                        let at = clean.iter().position(|l| !l.trim().is_empty()).unwrap_or(0);
                        all.insert(at, format!("{indent}{decl}"));
                    }
                    let mut child: Vec<char> = source[..part.opening + 1].to_vec();
                    child.extend(all.join("\n").chars());
                    child.extend(source[part.end - 1..].iter());
                    if child != source {
                        output.push((cs(family), child));
                    }
                }
            }
        }
    }
    output.extend(global_variants(source, name, &insns, &part, &args, &locals));
    output.extend(framed);
    output
}

type Child = (&'static str, Vec<String>, Option<String>);

fn render(stmt: &Stmt, base: &str) -> String {
    match stmt {
        Stmt::Store { field, value, .. } => format!("{base}->{field} = {value};"),
        Stmt::Set { local, value } => format!("{local} = {value};"),
    }
}

fn rewrite(base: &str, run: &[Stmt], asm_stores: &[AsmStore], builds: &[(usize, Build)], region: &[Insn], body: &str, locals: &[String]) -> Option<Vec<Child>> {
    // match each source store to a target store, occurrence by occurrence of its offset
    let mut used = vec![false; asm_stores.len()];
    let mut matched: Vec<Option<usize>> = Vec::new();
    for stmt in run {
        match stmt {
            Stmt::Store { offset, .. } => {
                let k = asm_stores.iter().enumerate().position(|(k, s)| !used[k] && s.offset == *offset)?;
                used[k] = true;
                matched.push(Some(k));
            }
            Stmt::Set { .. } => matched.push(None),
        }
    }
    // locals set twice in the run, or read before the run sets them, are left alone
    let sets: Vec<&String> = run.iter().filter_map(|s| if let Stmt::Set { local, .. } = s { Some(local) } else { None }).collect();
    if (1..sets.len()).any(|k| sets[..k].contains(&sets[k])) {
        return None;
    }
    let is_base = |_: usize| false;
    let mut keys: Vec<f64> = vec![0.0; run.len()];
    for (k, stmt) in run.iter().enumerate() {
        if let Some(m) = matched[k] {
            keys[k] = store_key(region, &asm_stores[m], &is_base) as f64;
        } else if let Stmt::Set { value, .. } = stmt {
            let global = builds.iter().find_map(|(pos, b)| match b {
                Build::Global { sym } if global_set(run, sym).as_deref() == Some(value.trim()) => Some(*pos as f64),
                _ => None,
            });
            keys[k] = global.unwrap_or(f64::NAN);
        }
    }
    // a set with no target position goes just before its first reader
    for k in 0..run.len() {
        if let Stmt::Set { local, .. } = &run[k] {
            if keys[k].is_nan() {
                let first = (0..run.len())
                    .filter(|&j| j != k && reads(&run[j], local))
                    .map(|j| keys[j])
                    .filter(|v| !v.is_nan())
                    .fold(f64::INFINITY, f64::min);
                keys[k] = if first.is_finite() { first - 0.5 } else { k as f64 - 0.25 };
            }
        }
    }
    let mut order: Vec<usize> = (0..run.len()).collect();
    order.sort_by(|&a, &b| keys[a].partial_cmp(&keys[b]).unwrap_or(std::cmp::Ordering::Equal).then(a.cmp(&b)));
    // every read of a local the run sets stays after the set; stores to one field keep their order
    for (at, &k) in order.iter().enumerate() {
        for &j in &order[at + 1..] {
            if let Stmt::Set { local, .. } = &run[j] {
                if reads(&run[k], local) {
                    return None;
                }
            }
            if let (Stmt::Store { offset: a, .. }, Stmt::Store { offset: b, .. }) = (&run[k], &run[j]) {
                if a == b && k > j {
                    return None;
                }
            }
        }
    }
    let ordered: Vec<Stmt> = order.iter().map(|&k| run[k].clone()).collect();
    let mut children: Vec<Child> = Vec::new();
    if order.iter().enumerate().any(|(a, &b)| a != b) {
        children.push((FAMILY, ordered.iter().map(|s| render(s, base)).collect(), None));
    }
    let store_at: Vec<Option<usize>> = order.iter().map(|&k| matched[k].map(|m| asm_stores[m].pos)).collect();
    for fence_last in [false, true] {
        if let Some((lines, decl)) = grouped(&ordered, &store_at, asm_stores, builds, region, base, body, locals, fence_last) {
            children.push((GROUPED, lines, Some(decl)));
        }
    }
    Some(children)
}

/// The global a target `lw %lo(sym)` reads, as the run spells it: `sym` itself, or (the target names data by
/// address, `D_800BD06C`, where the source has a name) the run's only local set from a bare identifier.
fn global_set(run: &[Stmt], sym: &str) -> Option<String> {
    let globals: Vec<&String> = run
        .iter()
        .filter_map(|s| match s {
            Stmt::Set { value, .. } if is_ident(value.trim()) => Some(value),
            _ => None,
        })
        .collect();
    if globals.iter().any(|v| v.trim() == sym) {
        return Some(sym.to_string());
    }
    (globals.len() == 1).then(|| globals[0].trim().to_string())
}

fn reads(stmt: &Stmt, local: &str) -> bool {
    match stmt {
        Stmt::Store { value, .. } => word_in(value, local),
        Stmt::Set { value, .. } => word_in(value, local),
    }
}

#[allow(clippy::too_many_arguments)]
fn grouped(
    ordered: &[Stmt],
    store_at: &[Option<usize>],
    asm_stores: &[AsmStore],
    builds: &[(usize, Build)],
    region: &[Insn],
    base: &str,
    body: &str,
    _locals: &[String],
    fence_last: bool,
) -> Option<(Vec<String>, String)> {
    // clusters: builds with no store of the base between them
    let mut clusters: Vec<Vec<(usize, Build)>> = Vec::new();
    let mut last_end = 0usize;
    for (pos, build) in builds {
        let separated = asm_stores.iter().any(|s| s.pos > last_end && s.pos < *pos);
        if clusters.is_empty() || separated {
            clusters.push(Vec::new());
        }
        clusters.last_mut().unwrap().push((*pos, build.clone()));
        last_end = *pos;
    }
    // the source text of a value build: the first store of its register after it
    let consumer = |reg: &str, pos: usize| -> Option<usize> {
        // the `%lo` half of a `lui` pair updates the register in place: not a new value
        let next_def = (pos + 1..region.len())
            .find(|&i| dest(&region[i]) == Some(reg) && region[i].args.get(1).map(|a| a != reg).unwrap_or(true))
            .unwrap_or(usize::MAX);
        asm_stores.iter().position(|s| s.pos > pos && s.pos < next_def && s.value == reg)
    };
    struct Group {
        before: usize, // the target position of the first store after the cluster
        values: Vec<(String, bool)>, // (source value, is a global set's local)
    }
    let mut groups: Vec<Group> = Vec::new();
    for cluster in &clusters {
        let first_pos = cluster[0].0;
        let next_store = asm_stores.iter().position(|s| s.pos > first_pos)?;
        let mut values = Vec::new();
        let mut early = cluster.len() >= 2;
        for (pos, build) in cluster {
            match build {
                Build::Value { reg, .. } => {
                    let c = consumer(reg, *pos)?;
                    // one store between a lone build and its user is the scheduler filling a slot, not a launch
                    if cluster.len() == 1 && c > next_store + 1 {
                        early = true;
                    }
                    let k = store_at.iter().position(|p| *p == Some(asm_stores[c].pos))?;
                    let Stmt::Store { value, .. } = &ordered[k] else { return None };
                    values.push((value.clone(), false));
                }
                Build::Global { sym } => {
                    // a global's word is read by later loads, never stored: a lone one ahead of stores was launched
                    early = true;
                    let value = global_set(ordered, sym);
                    let set = ordered.iter().find_map(|s| match s {
                        Stmt::Set { local, value: v } if Some(v.trim()) == value.as_deref() => Some(local.clone()),
                        _ => None,
                    });
                    values.push((set?, true));
                }
            }
        }
        if early {
            groups.push(Group { before: asm_stores[next_store].pos, values });
        }
    }
    if groups.is_empty() || (groups.len() == 1 && groups[0].values.len() < 2) {
        return None;
    }
    let mut names: Vec<String> = Vec::new();
    let mut decls: Vec<(String, String)> = Vec::new(); // (name, value)
    let mut out: Vec<String> = Vec::new();
    let mut open = false;
    let mut group_at = 0;
    for (k, stmt) in ordered.iter().enumerate() {
        while group_at < groups.len() && store_at[k].map(|p| p >= groups[group_at].before).unwrap_or(false) {
            if open {
                out.push("} while (0);".to_string());
                open = false;
            }
            for (value, is_set) in &groups[group_at].values {
                if *is_set {
                    let line = ordered.iter().find(|s| matches!(s, Stmt::Set { local, .. } if local == value))?;
                    out.push(render(line, base));
                } else if !decls.iter().any(|(_, v)| same_value(v, value)) {
                    let n = fresh(body, &names, "k");
                    names.push(n.clone());
                    out.push(format!("{n} = {value};"));
                    decls.push((n, value.clone()));
                }
            }
            let last = group_at + 1 == groups.len();
            if !last || fence_last {
                out.push("do {".to_string());
                open = true;
            }
            group_at += 1;
        }
        match stmt {
            // a set a group launches is written with its group
            Stmt::Set { local, .. } if groups.iter().any(|g| g.values.iter().any(|(v, set)| *set && v == local)) => continue,
            Stmt::Store { field, value, .. } => {
                let v = decls.iter().find(|(_, v)| same_value(v, value)).map(|(n, _)| n.clone()).unwrap_or_else(|| value.clone());
                out.push(format!("{base}->{field} = {v};"));
            }
            Stmt::Set { .. } => out.push(render(stmt, base)),
        }
    }
    if open {
        out.push("} while (0);".to_string());
    }
    if group_at < groups.len() || decls.is_empty() {
        return None;
    }
    let ints: Vec<&String> = decls.iter().filter(|(_, v)| literal_value(v).is_some()).map(|(n, _)| n).collect();
    let ptrs: Vec<&String> = decls.iter().filter(|(_, v)| literal_value(v).is_none()).map(|(n, _)| n).collect();
    let mut decl = String::new();
    if !ints.is_empty() {
        decl.push_str(&format!("s32 {};", ints.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(", ")));
    }
    if !ptrs.is_empty() {
        if !decl.is_empty() {
            decl.push(' ');
        }
        decl.push_str(&format!("void *{};", ptrs.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(", *")));
    }
    Some((out, decl))
}

// ---- stores to globals (`G = 0; A[2] = 0xFF;`), matched by symbol and element offset ----

#[derive(Clone, Debug)]
enum GStmt {
    Store { sym: String, index: i64, lhs: String, value: String },
    Set { local: String, value: String },
}

fn parse_global(line: &str, locals: &[String], args: &[String]) -> Option<GStmt> {
    let text = line.trim().strip_suffix(';')?;
    if text.contains(';') || text.contains("==") || text.contains('{') || text.contains('}') || has_call(text) {
        return None;
    }
    let (left, right) = text.split_once('=')?;
    let (left, right) = (left.trim(), right.trim());
    if left.ends_with(|c| "+-*/%&|^<>!".contains(c)) || right.is_empty() || right.contains("->") {
        return None;
    }
    let mine = |w: &str| locals.iter().any(|l| l == w) || args.iter().any(|a| a == w);
    if is_ident(left) && locals.iter().any(|l| l == left) {
        return Some(GStmt::Set { local: left.to_string(), value: right.to_string() });
    }
    let (sym, index) = match left.split_once('[') {
        Some((s, rest)) => (s.trim(), literal_value(rest.strip_suffix(']')?)?),
        None => (left, 0),
    };
    if !is_ident(sym) || mine(sym) {
        return None;
    }
    Some(GStmt::Store { sym: sym.to_string(), index, lhs: left.to_string(), value: right.to_string() })
}

#[derive(Clone, Debug)]
struct GlobalStore {
    pos: usize,
    sym: String,
    offset: i64,
    width: i64,
    value: String,
}

/// `SYM`, `SYM + 4`, `SYM+0x4` inside `%lo(..)`.
fn lo_symbol(arg: &str) -> Option<(String, i64)> {
    let inner = arg.strip_prefix("%lo(")?.split(")(").next()?.trim_end_matches(')');
    match inner.split_once('+') {
        Some((s, n)) => Some((s.trim().to_string(), parse_offset(n.trim())?)),
        None => Some((inner.trim().to_string(), 0)),
    }
}

fn global_stores(insns: &[Insn]) -> Vec<GlobalStore> {
    let mut addresses: Vec<(String, String)> = Vec::new(); // (register, symbol)
    let mut out = Vec::new();
    for (pos, insn) in insns.iter().enumerate() {
        if is_store(&insn.op) && insn.args.len() == 2 {
            let width = match insn.op.as_str() {
                "sb" => 1,
                "sh" => 2,
                "sd" | "sdc1" => 8,
                _ => 4,
            };
            let Some((off, base)) = memory(&insn.args[1]) else { continue };
            let found = if off.starts_with("%lo(") {
                lo_symbol(&insn.args[1])
            } else {
                let at = addresses.iter().find(|(r, _)| *r == base).map(|(_, s)| s.clone());
                at.and_then(|s| parse_offset(&off).map(|o| (s, o)))
            };
            if let Some((sym, offset)) = found {
                out.push(GlobalStore { pos, sym, offset, width, value: insn.args[0].clone() });
            }
            continue;
        }
        let Some(d) = dest(insn).map(|d| d.to_string()) else { continue };
        addresses.retain(|(r, _)| *r != d);
        if matches!(insn.op.as_str(), "addiu" | "daddiu") && insn.args.len() == 3 {
            if let Some((sym, 0)) = lo_symbol(&insn.args[2]) {
                addresses.push((d, sym));
            }
        }
    }
    out
}

fn global_variants(source: &[char], name: &[char], insns: &[Insn], part: &View, args: &[String], locals: &[String]) -> Vec<(Vec<char>, Vec<char>)> {
    let body: String = part.body().iter().collect();
    let original: String = source[part.opening + 1..part.end - 1].iter().collect();
    let lines: Vec<&str> = original.split('\n').collect();
    let clean: Vec<&str> = body.split('\n').collect();
    let stores = global_stores(insns);
    if stores.len() < MIN_STORES {
        return vec![];
    }
    let parsed: Vec<Option<GStmt>> = clean.iter().map(|l| parse_global(l, locals, args)).collect();
    // every store the source writes before a line, by (symbol, index): a run's stores skip that many target stores
    let mut output = Vec::new();
    let mut i = 0;
    while i < parsed.len() {
        if parsed[i].is_none() {
            i += 1;
            continue;
        }
        let start = i;
        while i < parsed.len() && parsed[i].is_some() {
            i += 1;
        }
        let run: Vec<GStmt> = parsed[start..i].iter().map(|s| s.clone().unwrap()).collect();
        let count = run.iter().filter(|s| matches!(s, GStmt::Store { .. })).count();
        if !(MIN_STORES..=MAX_STORES).contains(&count) {
            continue;
        }
        let before: Vec<(String, i64)> = clean[..start]
            .iter()
            .filter_map(|l| match parse_global(l, locals, args) {
                Some(GStmt::Store { sym, index, .. }) => Some((sym, index)),
                _ => None,
            })
            .collect();
        let Some(order) = global_order(&run, &stores, &before, insns) else { continue };
        if order.iter().enumerate().all(|(a, &b)| a == b) {
            continue;
        }
        let indent: String = lines[start].chars().take_while(|c| c.is_whitespace()).collect();
        let mut all: Vec<String> = lines.iter().map(|l| l.to_string()).collect();
        let out: Vec<String> = order.iter().map(|&k| format!("{indent}{}", lines[start + k].trim())).collect();
        all.splice(start..i, out);
        let mut child: Vec<char> = source[..part.opening + 1].to_vec();
        child.extend(all.join("\n").chars());
        child.extend(source[part.end - 1..].iter());
        // the order alone rarely scores better: the fences that launch the run's constants go with it in one step
        for (_, fenced) in super::store_run_fence_base::variants(&child, name) {
            output.push((cs(GLOBALS), fenced));
        }
        output.push((cs(GLOBALS), child));
    }
    output
}

fn global_order(run: &[GStmt], stores: &[GlobalStore], before: &[(String, i64)], insns: &[Insn]) -> Option<Vec<usize>> {
    let mut used = vec![false; stores.len()];
    let mut keys: Vec<f64> = vec![f64::NAN; run.len()];
    let mut seen: Vec<(String, i64)> = before.to_vec();
    for (k, stmt) in run.iter().enumerate() {
        if let GStmt::Store { sym, index, .. } = stmt {
            let skip = seen.iter().filter(|(s, x)| s == sym && x == index).count();
            let m = stores
                .iter()
                .enumerate()
                .filter(|(_, s)| s.sym == *sym && s.offset == index * s.width)
                .nth(skip)
                .map(|(m, _)| m)?;
            if used[m] {
                return None;
            }
            used[m] = true;
            seen.push((sym.clone(), *index));
            let st = AsmStore { pos: stores[m].pos, offset: 0, value: stores[m].value.clone() };
            keys[k] = store_key(insns, &st, &|_| false) as f64;
        }
    }
    let sets: Vec<&String> = run.iter().filter_map(|s| if let GStmt::Set { local, .. } = s { Some(local) } else { None }).collect();
    if (1..sets.len()).any(|k| sets[..k].contains(&sets[k])) {
        return None;
    }
    let value = |s: &GStmt| match s {
        GStmt::Store { value, .. } | GStmt::Set { value, .. } => value.clone(),
    };
    for k in 0..run.len() {
        if let GStmt::Set { local, .. } = &run[k] {
            let first = (0..run.len()).filter(|&j| word_in(&value(&run[j]), local)).map(|j| keys[j]).filter(|v| !v.is_nan()).fold(f64::INFINITY, f64::min);
            keys[k] = if first.is_finite() { first - 0.5 } else { k as f64 - 0.25 };
        }
    }
    let mut order: Vec<usize> = (0..run.len()).collect();
    order.sort_by(|&a, &b| keys[a].partial_cmp(&keys[b]).unwrap_or(std::cmp::Ordering::Equal).then(a.cmp(&b)));
    // nothing that depends on another statement crosses it: a read of a stored symbol or a set local, one target twice
    let written = |s: &GStmt| match s {
        GStmt::Store { sym, .. } => sym.clone(),
        GStmt::Set { local, .. } => local.clone(),
    };
    let target = |s: &GStmt| match s {
        GStmt::Store { sym, index, .. } => (sym.clone(), *index),
        GStmt::Set { local, .. } => (local.clone(), -1),
    };
    for (at, &k) in order.iter().enumerate() {
        for &j in &order[at + 1..] {
            if j < k && (word_in(&value(&run[k]), &written(&run[j])) || word_in(&value(&run[j]), &written(&run[k])) || target(&run[j]) == target(&run[k])) {
                return None;
            }
        }
    }
    Some(order)
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "store_target_order.variants" if args.len() >= 2 => {
            let asm = if args.len() > 2 { text(args[2]) } else { vec![] };
            let children = variants(&text(args[0]), &text(args[1]), &asm);
            Some(list(&children, |(family, child)| tuple(&[s(family), s(child)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ASM: &str = "glabel f\n/* 0 */  addiu $sp, $sp, -0x18\n/* 4 */  sw $s0, 0x10($sp)\n/* 8 */  addu $s0, $a0, $zero\n\
/* c */  addiu $a2, $zero, -0x800\n/* 10 */ addiu $v1, $zero, 0x44C\n/* 14 */ addiu $v0, $zero, 0x1\n/* 18 */ sw $ra, 0x14($sp)\n\
/* 1c */ sw $v1, 0x70($s0)\n/* 20 */ sw $v1, 0x78($s0)\n/* 24 */ addiu $v1, $zero, 0x1388\n/* 28 */ sw $v0, 0x6C($s0)\n\
/* 2c */ addiu $v0, $zero, 0xBB8\n/* 30 */ sw $v0, 0x7C($s0)\n/* 34 */ lui $v0, %hi(gP)\n/* 38 */ lw $v0, %lo(gP)($v0)\n\
/* 3c */ sw $zero, 0x10($s0)\n/* 40 */ sw $a2, 0x14($s0)\n/* 44 */ sw $v1, 0x78($s0)\n/* 48 */ lwc1 $f0, 0x4($v0)\n\
/* 4c */ lwc1 $f2, 0x8($v0)\n/* 50 */ trunc.w.s $f4, $f2\n/* 54 */ swc1 $f4, 0x20($s0)\n/* 58 */ sw $v1, 0x94($s0)\n\
/* 5c */ trunc.w.s $f0, $f0\n/* 60 */ swc1 $f0, 0x1C($s0)\n/* 64 */ jal g\n/* 68 */ addu $a0, $s0, $zero\n";

    #[test]
    fn frame_stores_follow_the_targets_slots_even_after_a_goto_label() {
        let src = "void f(Obj *o) {\n    S spB4;\n\n    spB4.m4 = o->a * 2;\n    spB4.m0 = o->b;\n    spB4.m8 = o->c;\n    g(&spB4);\n}\n";
        let asm = "glabel f\n  swc1 $f4, 0xB4($sp)\n  swc1 $f6, 0xB8($sp)\n  swc1 $f8, 0xBC($sp)\n";
        let out = variants(&cs(src), &cs("f"), &cs(asm));
        let first: String = out[0].1.iter().collect();
        assert!(first.contains("    spB4.m0 = o->b;\n    spB4.m4 = o->a * 2;\n    spB4.m8 = o->c;\n"), "{first}");
    }

    const SAVED: &str = "void f(Obj *o) {\n    Obj *p;\n\n    o->x10 = 0;\n    o->x14 = -0x800;\n    o->x78 = 0x44C;\n    o->x78 = 0x1388;\n    o->x6C = 1;\n    p = gP;\n    o->x7C = 0xBB8;\n    o->x94 = 0x1388;\n    o->x1C = p->x4;\n    o->x20 = p->x8;\n    o->x70 = 0x44C;\n    g(o);\n}\n";

    fn children(src: &str) -> Vec<(String, String)> {
        variants(&cs(src), &cs("f"), &cs(ASM)).iter().map(|(f, c)| (f.iter().collect(), c.iter().collect())).collect()
    }

    #[test]
    fn puts_the_stores_in_the_target_order() {
        let kids = children(SAVED);
        let plain = kids.iter().find(|(f, _)| f == FAMILY).expect("a reordered child");
        assert!(plain.1.contains(
            "    o->x70 = 0x44C;\n    o->x78 = 0x44C;\n    o->x6C = 1;\n    o->x7C = 0xBB8;\n    p = gP;\n    o->x10 = 0;\n    o->x14 = -0x800;\n    o->x78 = 0x1388;\n    o->x1C = p->x4;\n    o->x20 = p->x8;\n    o->x94 = 0x1388;\n    g(o);"
        ), "{}", plain.1);
    }

    #[test]
    fn sets_each_launched_group_before_a_fence() {
        let kids = children(SAVED);
        let grouped = kids.iter().find(|(f, _)| f == GROUPED).expect("a grouped child");
        assert!(grouped.1.contains(
            "    k0 = -0x800;\n    k1 = 0x44C;\n    k2 = 1;\n    do {\n    o->x70 = k1;\n    o->x78 = k1;\n    } while (0);\n    k3 = 0x1388;\n    do {\n    o->x6C = k2;\n    o->x7C = 0xBB8;\n    } while (0);\n    p = gP;\n    o->x10 = 0;\n    o->x14 = k0;\n    o->x78 = k3;"
        ), "{}", grouped.1);
        assert!(grouped.1.contains("o->x94 = k3;") && grouped.1.starts_with("void f(Obj *o) {\n    s32 k0, k1, k2, k3;\n    Obj *p;"), "{}", grouped.1);
    }

    #[test]
    fn leaves_runs_the_target_does_not_show() {
        assert!(variants(&cs(SAVED), &cs("f"), &cs("glabel f\n jr $ra\n nop\n")).is_empty());
        let read = SAVED.replace("    o->x70 = 0x44C;\n", "    o->x70 = o->x10;\n");
        assert!(children(&read).iter().all(|(_, c)| c.contains("o->x70 = o->x10;\n    g(o);")));
    }
    const GLOBAL_ASM: &str = "glabel f\n/* 0 */ lui $v0, %hi(D_A)\n/* 4 */ sw $zero, %lo(D_A)($v0)\n/* 8 */ lui $a1, %hi(B)\n\
/* c */ addiu $v1, $a1, %lo(B)\n/* 10 */ addiu $a0, $zero, 0xFF\n/* 14 */ sw $a0, 0x8($v1)\n/* 18 */ sw $zero, 0x4($v1)\n\
/* 1c */ lui $v0, %hi(D_C)\n/* 20 */ sw $zero, %lo(D_C)($v0)\n/* 24 */ sw $zero, %lo(B)($a1)\n/* 28 */ jr $ra\n/* 2c */ nop\n";

    #[test]
    fn puts_global_stores_in_the_target_order() {
        let src = "void f(s32 a) {\n    D_C = 0;\n    B[0] = 0;\n    B[1] = 0;\n    B[2] = 0xFF;\n    D_A = 0;\n}\n";
        let kids: Vec<(String, String)> = variants(&cs(src), &cs("f"), &cs(GLOBAL_ASM)).iter().map(|(f, c)| (f.iter().collect(), c.iter().collect())).collect();
        assert!(kids.iter().any(|(f, c)| f == GLOBALS && c.contains("    D_A = 0;\n    B[2] = 0xFF;\n    B[1] = 0;\n    D_C = 0;\n    B[0] = 0;\n}")), "{kids:?}");
        // a read of a stored global keeps its place
        let read = src.replace("    D_A = 0;\n", "    D_A = D_C;\n");
        let kids = variants(&cs(&read), &cs("f"), &cs(GLOBAL_ASM));
        assert!(kids.is_empty());
    }
}
