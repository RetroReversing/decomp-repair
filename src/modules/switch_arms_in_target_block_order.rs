//! Rust-only repair: the arms of a written `switch` in the order of the blocks the target's compare tree branches to.
//!
//! ```text
//! switch (*(s16 *) msg) {               beq  $v1, 2, C2         switch (*(s16 *) msg) {
//! case 1: A; break;                     slti $v0, $v1, 3        case 4: C; for (;;) { }
//! case 2: B; break;                     beql $v0, $zero, HI     case 1: A; break;
//! case 4: C; for (;;) { }               beq  $v1, 1, C1   ->    case 0xABE: D; break;
//! case 0xABE: D; break;                 j    out                case 2: B; break;
//! }                                     (blocks: C4 C1 CABE C2) }
//! ```
//!
//! A `switch` of few or sparse cases has no jump table: the compiler tests the value in a tree of compares and lays the
//! bodies out in source order. m2c writes the cases by value, so the order is lost, and every body lands at the wrong place.
//! The tree is run here, in the target's listing, once for each case value (and for values no case names, for `default`):
//! where it arrives is that body's block. `compare_tree_arm_order` reads diff rows of large switches and
//! `switch_case_order_repairs` jump tables; neither knows a small tree's branch targets.
//!
//! KMC GCC 2.7.2 -O2, a scheduler loop over message codes 1, 2, 4 and 0xABE: 3960 -> 1490 in one child.
//! Arms that fall through stay with the one they fall into. A one-statement arm that lives only in a `beql` slot has no
//! block: it can stand anywhere, and goes first (mission-impossible, 11 arms: 970 -> 0 with the arms in block order).
//! Declined when a case is no integer, when two bodies arrive at one block (cross-jumped), or when the order is the
//! target's already.
use std::collections::{HashMap, HashSet};

use super::goto_structure_repairs::{indent_of, Arena};
use super::integer_repair_support::view;
use super::pattern_repairs::{re, slice};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "switch_arms_in_target_block_order",
    families: &["switch_arms_in_target_block_order"],
    needs: &["source", "name", "asm"],
    order: 97,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;

const FAMILY: &str = "switch_arms_in_target_block_order";
const MAX_CASES: usize = 64;

#[derive(PartialEq)]
struct Row {
    op: String,
    args: Vec<String>,
}

struct Listing {
    rows: Vec<Row>,
    /// the saved registers that hold one constant through the function (`$s2` = 1 reused as a case value)
    held: Regs,
    labels: HashMap<String, usize>,
}

fn listing(asm: &str) -> Listing {
    let mut out = Listing { rows: vec![], held: HashMap::new(), labels: HashMap::new() };
    for line in asm.lines() {
        let line = match (line.find("/*"), line.find("*/")) {
            (Some(a), Some(b)) if a < b => format!("{}{}", &line[..a], &line[b + 2..]),
            _ => line.to_string(),
        };
        let line = line.trim();
        if let Some(name) = line.strip_suffix(':') {
            out.labels.insert(name.trim().to_string(), out.rows.len());
            continue;
        }
        let (op, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
        if op.is_empty() || op.starts_with('.') || matches!(op, "glabel" | "endlabel" | "nonmatching" | "alabel" | "jlabel" | "dlabel") {
            if matches!(op, "alabel" | "jlabel") {
                out.labels.insert(rest.trim().to_string(), out.rows.len());
            }
            continue;
        }
        out.rows.push(Row { op: op.to_string(), args: rest.split(',').map(|a| a.trim().to_string()).collect() });
    }
    for k in 0..9 {
        let reg = format!("$s{k}");
        let mut value = None;
        let mut one = true;
        for row in out.rows.iter().filter(|r| r.args[0] == reg && !r.op.starts_with('b') && !matches!(r.op.as_str(), "sb" | "sh" | "sw" | "sd" | "swl" | "swr" | "sdl" | "sdr")) {
            if row.op == "lw" && row.args.get(1).is_some_and(|a| a.ends_with("($sp)")) {
                continue; // restored on the way out
            }
            let set = row.sets(&HashMap::new()).flatten().map(|x| x.1);
            one &= set.is_some() && (value.is_none() || value == set);
            value = set;
        }
        if let Some(v) = value.filter(|_| one) {
            out.held.insert(reg, v);
        }
    }
    out
}

fn number(text: &str) -> Option<i64> {
    let (sign, digits) = match text.strip_prefix('-') {
        Some(d) => (-1, d),
        None => (1, text),
    };
    let digits = digits.trim_end_matches(['u', 'U', 'l', 'L']);
    let value = match digits.strip_prefix("0x").or(digits.strip_prefix("0X")) {
        Some(h) => i64::from_str_radix(h, 16).ok()?,
        None => digits.parse().ok()?,
    };
    Some(sign * value)
}

type Regs = HashMap<String, i64>;

fn get(regs: &Regs, reg: &str) -> Option<i64> {
    if reg == "$zero" { Some(0) } else { regs.get(reg).copied() }
}

impl Row {
    /// The register it sets and the value, for what a compare tree uses; `None` for any other instruction.
    fn sets(&self, regs: &Regs) -> Option<Option<(String, i64)>> {
        let a = |i: usize| self.args.get(i).map(String::as_str).unwrap_or("");
        let word = |v: i64| v as i32 as i64;
        let value = match self.op.as_str() {
            "nop" => return Some(None),
            "li" => number(a(1)).map(word),
            "lui" => number(a(1)).map(|v| word(v << 16)),
            "move" => get(regs, a(1)),
            "addiu" => get(regs, a(1)).zip(number(a(2))).map(|(x, y)| word(x + y)),
            "ori" => get(regs, a(1)).zip(number(a(2))).map(|(x, y)| x | y),
            "xori" => get(regs, a(1)).zip(number(a(2))).map(|(x, y)| x ^ y),
            "addu" | "or" => get(regs, a(1)).zip(get(regs, a(2))).filter(|_| a(1) == "$zero" || a(2) == "$zero").map(|(x, y)| x + y),
            "slti" => get(regs, a(1)).zip(number(a(2))).map(|(x, y)| (x < y) as i64),
            "sltiu" => get(regs, a(1)).zip(number(a(2))).map(|(x, y)| ((x as u32) < (y as i32 as u32)) as i64),
            _ => None,
        };
        value.map(|v| Some((a(0).to_string(), v)))
    }

    /// The label a branch goes to, and whether it is taken (`None`: an operand isn't known).
    fn branch(&self, regs: &Regs) -> Option<(&str, Option<bool>)> {
        let a = |i: usize| self.args.get(i).map(String::as_str).unwrap_or("");
        let op = self.op.strip_suffix('l').filter(|o| o.len() > 2).unwrap_or(&self.op);
        let one = |f: fn(i64) -> bool| Some((a(1), get(regs, a(0)).map(f)));
        match op {
            "beq" => Some((a(2), get(regs, a(0)).zip(get(regs, a(1))).map(|(x, y)| x == y))),
            "bne" => Some((a(2), get(regs, a(0)).zip(get(regs, a(1))).map(|(x, y)| x != y))),
            "beqz" => one(|x| x == 0),
            "bnez" => one(|x| x != 0),
            "blez" => one(|x| x <= 0),
            "bgtz" => one(|x| x > 0),
            "bltz" => one(|x| x < 0),
            "bgez" => one(|x| x >= 0),
            "b" | "j" => Some((a(0), Some(true))),
            _ => None,
        }
    }

    fn likely(&self) -> bool {
        self.op.len() > 2 && self.op.ends_with('l') && self.op.starts_with('b')
    }
}

/// Whether the code at `at` still tests the value: constants and compares, then a branch on the value or on `compared`, a
/// compare of it made in the slot before.
fn tests(code: &Listing, mut at: usize, regs: &Regs, tested: &str, compared: Option<&String>) -> bool {
    let mut from: HashSet<String> = HashSet::from([tested.to_string()]);
    from.extend(compared.cloned());
    for _ in 0..6 {
        let Some(row) = code.rows.get(at) else { return false };
        if row.branch(regs).is_some() {
            return !matches!(row.op.as_str(), "b" | "j") && row.args.iter().any(|a| from.contains(a));
        }
        match row.op.as_str() {
            "slti" | "sltiu" | "xori" if row.args.get(1).is_some_and(|a| from.contains(a)) => {
                from.insert(row.args[0].clone());
            }
            "nop" | "li" | "lui" | "ori" => {}
            "addiu" | "addu" | "or" if row.args.get(1).is_some_and(|a| a == "$zero") => {}
            _ => return false,
        }
        at += 1;
    }
    false
}

/// Where the tree sends a value: the row its body starts at, or `folded` when the body has no block of its own.
#[derive(Clone, Copy, PartialEq)]
struct Arrival {
    at: usize,
    folded: bool,
}

/// Where the body for `value` starts, the tree entered at `start` with the value in `tested`.
fn arrives(code: &Listing, start: usize, tested: &str, value: i64) -> Option<Arrival> {
    let mut regs = code.held.clone();
    regs.insert(tested.to_string(), value);
    let mut at = start;
    for _ in 0..200 {
        let row = code.rows.get(at)?;
        if let Some((label, taken)) = row.branch(&regs) {
            let row_of_branch = row;
            let to = *code.labels.get(label)?;
            let taken = taken?;
            let mut compared = None;
            if taken || !row.likely() {
                // a slot filled from the body it goes to is that body's; only constants matter to the tree
                if let Some(Some((r, v))) = code.rows.get(at + 1)?.sets(&regs) {
                    let slot = &code.rows[at + 1];
                    if slot.op.starts_with("slti") && slot.args.get(1).is_some_and(|a| a == tested) {
                        compared = Some(r.clone());
                    }
                    regs.insert(r, v);
                } else if let Some(r) = code.rows[at + 1].args.first() {
                    regs.remove(r);
                }
            }
            regs.insert(tested.to_string(), value);
            let slot_at = at + 1;
            at = if taken { to } else { at + 2 };
            if !tests(code, at, &regs, tested, compared.as_ref()) {
                // `j default` closes a path of the tree
                let row = code.rows.get(at)?;
                let straight = !taken && matches!(row.op.as_str(), "b" | "j");
                if straight {
                    return code.labels.get(row.args.first()?).map(|&at| Arrival { at, folded: false });
                }
                // a likely branch's slot is the first instruction of the block it goes to, taken from there: the body
                // starts one row up, or, when that row is another instruction, the slot was all the body had
                if let Some(slot) = code.rows.get(slot_at).filter(|slot| taken && row_of_branch.likely() && slot.op != "nop") {
                    // ... or, when the row was taken away from a block only the tree reaches, at what is left of it
                    let joined = code.rows.iter().any(|r| matches!(r.op.as_str(), "j" | "b") && code.labels.get(&r.args[0]) == Some(&at));
                    return Some(match at.checked_sub(1) {
                        Some(up) if code.rows[up] == *slot => Arrival { at: up, folded: false },
                        _ => Arrival { at, folded: joined },
                    });
                }
                return Some(Arrival { at, folded: false });
            }
            continue;
        }
        match row.sets(&regs)? {
            Some((r, _)) if r == tested => return None,
            Some((r, v)) => {
                regs.insert(r, v);
            }
            None => {}
        }
        at += 1;
    }
    None
}

/// One body with the labels in front of it, and the bodies it falls into.
struct Unit {
    from: usize,
    to: usize,
    /// the values of each body's labels in it (`None`: `default`)
    bodies: Vec<Vec<Option<i64>>>,
    closed: bool,
}

fn units(source: &[char], clean: &[char], arena: &Arena, switch: usize) -> Option<Vec<Unit>> {
    let body = arena.sts[switch].body.as_ref().filter(|b| b.block)?;
    let items = &arena.lists[body.list];
    if items.is_empty() || arena.sts[items[0]].kind != "case" {
        return None;
    }
    let mut out: Vec<Unit> = vec![];
    let mut i = 0;
    while i < items.len() {
        let start = arena.sts[items[i]].start;
        let mut labels = vec![];
        while i < items.len() && arena.sts[items[i]].kind == "case" {
            let text = slice(clean, arena.sts[items[i]].start, arena.sts[items[i]].end);
            labels.push(if text.starts_with(&cs("default")) {
                None
            } else {
                let value: String = text.iter().skip(4).collect::<String>().trim().trim_end_matches(':').trim().trim_matches(['(', ')']).to_string();
                Some(number(&value)? as i32 as i64)
            });
            i += 1;
        }
        let first = i;
        while i < items.len() && arena.sts[items[i]].kind != "case" {
            i += 1;
        }
        let to = if i < items.len() { arena.sts[items[i]].start } else { body.close - 1 };
        let closed = i > first && {
            let last = items[i - 1];
            let text = slice(clean, arena.sts[last].start, arena.sts[last].end);
            let endless = re(r"(?:for\s*\(\s*;\s*;\s*\)|while\s*\(\s*1\s*\))").match_at(text, 0).is_some() && re(r"\bbreak\b").search(text, 0).is_none();
            matches!(arena.sts[last].kind, "jump" | "goto") || endless || (arena.sts[last].kind == "simple" && re(r"return\b").match_at(text, 0).is_some())
        };
        match out.last_mut() {
            Some(u) if !u.closed => {
                u.to = to;
                u.bodies.push(labels);
                u.closed = closed;
            }
            _ => out.push(Unit { from: start, to, bodies: vec![labels], closed }),
        }
    }
    let _ = source;
    Some(out)
}

/// The rows the units' first bodies start at, when some tree of the target tells every body apart. A unit whose bodies
/// were all folded into the tree's slots has no place of its own (`None`).
fn blocks(code: &Listing, units: &[Unit]) -> Option<Vec<Option<usize>>> {
    let values: Vec<i64> = units.iter().flat_map(|u| u.bodies.iter().flatten().flatten().copied()).collect();
    let known: HashSet<i64> = values.iter().copied().collect();
    let default = units.iter().any(|u| u.bodies.iter().flatten().any(|v| v.is_none()));
    let (low, high) = (*values.iter().min()?, *values.iter().max()?);
    let others: Vec<i64> = [low - 5, low - 1, high + 1, high + 5].into_iter().chain((low..high).take(300).filter(|v| !known.contains(v)).take(2)).collect();
    let mut tried: HashSet<(usize, String)> = HashSet::new();
    for start in 0..code.rows.len() {
        let mut registers: Vec<&String> = vec![];
        for row in code.rows[start..].iter().take(4) {
            let tested = match row.op.as_str() {
                "slti" | "sltiu" => row.args.get(1),
                _ if row.branch(&HashMap::new()).is_some() => row.args.first(),
                _ => None,
            };
            registers.extend(tested.filter(|r| r.starts_with('$') && *r != "$zero"));
        }
        'register: for r in registers {
            if !tried.insert((start, r.clone())) || !tests(code, start, &HashMap::new(), r, None) {
                continue;
            }
            let mut starts = vec![];
            let mut seen = HashSet::new();
            let outside = if default { arrives(code, start, r, others[0]) } else { None };
            if default && (outside.is_none() || others.iter().any(|&v| arrives(code, start, r, v) != outside)) {
                continue;
            }
            for unit in units {
                let mut placed = None;
                for labels in &unit.bodies {
                    let mut at: Option<Arrival> = None;
                    for value in labels {
                        let here = match value {
                            Some(v) => arrives(code, start, r, *v),
                            None => outside,
                        };
                        if here.is_none() || at.is_some_and(|a| Some(a) != here) {
                            continue 'register;
                        }
                        at = here;
                    }
                    let Some(here) = at else { continue 'register };
                    if here.folded {
                        continue;
                    }
                    if !seen.insert(here.at) {
                        continue 'register;
                    }
                    placed = placed.or(Some(here.at));
                }
                starts.push(placed);
            }
            if starts.iter().all(Option::is_none) {
                continue;
            }
            return Some(starts);
        }
    }
    None
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(&'static str, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if asm.is_empty() || re(r"\bswitch\b").search(part.body(), 0).is_none() {
        return vec![];
    }
    let Some(end) = super::pattern_repairs::close(&part.clean, part.opening, '{', '}') else { return vec![] };
    let mut arena = Arena::empty();
    if arena.parse(&part.clean, part.opening + 1, end - 1).is_err() {
        return vec![];
    }
    let code = listing(&asm.iter().collect::<String>());
    let mut out: Vec<(&'static str, Text)> = vec![];
    let mut every: Vec<(usize, usize, Text)> = vec![];
    for switch in 0..arena.sts.len() {
        if arena.sts[switch].kind != "switch" {
            continue;
        }
        let Some(units) = units(source, &part.clean, &arena, switch) else { continue };
        if units.len() < 2 || units.iter().map(|u| u.bodies.len()).sum::<usize>() > MAX_CASES {
            continue;
        }
        let Some(starts) = blocks(&code, &units) else { continue };
        let mut order: Vec<usize> = (0..units.len()).collect();
        order.sort_by_key(|&u| starts[u]); // the ones with no block first, as written
        if order.windows(2).all(|w| w[0] < w[1]) {
            continue;
        }
        let pad: String = indent_of(source, units[0].from).iter().collect();
        let texts: Vec<String> = order
            .iter()
            .enumerate()
            .map(|(place, &u)| {
                let unit = &units[u];
                let text = slice(source, unit.from, unit.to).iter().collect::<String>().trim_end().to_string();
                if unit.closed || place + 1 == order.len() { text } else { format!("{text}\n{pad}    break;") }
            })
            .collect();
        let last = units.last().unwrap();
        let tail = slice(source, last.from, last.to).iter().rev().take_while(|c| c.is_whitespace()).count();
        every.push((units[0].from, last.to - tail, cs(&texts.join(&format!("\n{pad}")))));
    }
    let apply = |edits: &[(usize, usize, Text)]| super::integer_repair_support::edit(source, edits);
    // a switch inside another's arm moves with it: those are offered one at a time
    let nested = every.windows(2).any(|w| w[1].0 < w[0].1);
    if every.len() > 1 && !nested {
        out.push((FAMILY, apply(&every)));
    }
    out.extend(every.iter().map(|e| (FAMILY, apply(std::slice::from_ref(e)))));
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "switch_arms_in_target_block_order.variants" => {
            let v = variants(&text(a[0]), &text(a[1]), &text(a[2]));
            Some(list(&v, |(f, x)| tuple(&[s(&cs(f)), s(x)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TREE: &str = "glabel f
    /* 0 80000000 00000000 */  addiu      $s2, $zero, 0x1
    /* 0 80000000 00000000 */  lh         $v1, 0x0($a0)
    /* 4 80000004 00000000 */  addiu      $v0, $zero, 0x2
    /* 8 80000008 00000000 */  beq        $v1, $v0, .L80000070
    /* C 8000000C 00000000 */   slti      $v0, $v1, 0x3
    /* 10 80000010 00000000 */  beql      $v0, $zero, .L80000030
    /* 14 80000014 00000000 */   addiu    $v0, $zero, 0x4
    /* 18 80000018 00000000 */  nop
    /* 1C 8000001C 00000000 */  beq       $v1, $s2, .L80000050
    /* 20 80000020 00000000 */   nop
    /* 24 80000024 00000000 */  j         .L80000080
    /* 28 80000028 00000000 */   nop
  .L80000030:
    /* 30 80000030 00000000 */  beq       $v1, $v0, .L80000048
    /* 34 80000034 00000000 */   nop
    /* 38 80000038 00000000 */  j         .L80000080
    /* 3C 8000003C 00000000 */   nop
  .L80000048:
    /* 48 80000048 00000000 */  jal       a
    /* 4C 8000004C 00000000 */   nop
  .L80000050:
    /* 50 80000050 00000000 */  jal       b
    /* 54 80000054 00000000 */   nop
    /* 58 80000058 00000000 */  j         .L80000080
    /* 5C 8000005C 00000000 */   nop
  .L80000070:
    /* 70 80000070 00000000 */  jal       c
    /* 74 80000074 00000000 */   nop
  .L80000080:
    /* 80 80000080 00000000 */  jr        $ra
    /* 84 80000084 00000000 */   nop
";

    fn run(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f"), &cs(TREE)).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn the_arms_follow_the_blocks_the_tree_branches_to() {
        let src = "void f(short *p) {\n    switch (*p) {\n    case 1:\n        b();\n        break;\n    case 2:\n        c();\n        break;\n    case 4:\n        a();\n        for (;;) {\n        }\n    }\n    d();\n}\n";
        assert_eq!(
            run(src),
            vec!["void f(short *p) {\n    switch (*p) {\n    case 4:\n        a();\n        for (;;) {\n        }\n    case 1:\n        b();\n        break;\n    case 2:\n        c();\n        break;\n    }\n    d();\n}\n".to_string()]
        );
    }

    #[test]
    fn an_arm_that_falls_through_takes_its_next_along_and_the_last_gets_its_break() {
        let src = "void f(short *p) {\n    switch (*p) {\n    case 2:\n        c();\n        break;\n    case 4:\n        a();\n    case 1:\n        b();\n    }\n}\n";
        assert_eq!(
            run(src),
            vec!["void f(short *p) {\n    switch (*p) {\n    case 4:\n        a();\n    case 1:\n        b();\n        break;\n    case 2:\n        c();\n        break;\n    }\n}\n".to_string()]
        );
    }

    #[test]
    fn a_body_in_a_likely_slot_has_no_block_and_a_copied_first_instruction_starts_its_block() {
        let asm = "glabel f
  lh         $v1, 0x0($a0)
  addiu      $v0, $zero, 0x1
  beql       $v1, $v0, .Lend
   addiu     $s0, $zero, 0xD
  addiu      $v0, $zero, 0x2
  beql       $v1, $v0, .Ltwo_next
   addiu     $a0, $zero, 0x5
  addiu      $v0, $zero, 0x4
  beql       $v1, $v0, .Lfour
   addiu     $a0, $zero, 0x7
  addiu      $v0, $zero, 0x3
  beq        $v1, $v0, .Lthree
   nop
  j          .Lend
   nop
.Lthree:
  jal        c
   nop
  j          .Lend
   nop
  addiu      $a0, $zero, 0x5
.Ltwo_next:
  jal        b
   nop
  j          .Lend
   nop
.Lfour:
  jal        e
   nop
.Lend:
  jr         $ra
   nop
";
        let src = "void f(short *p) {\n    switch (*p) {\n    case 1:\n        x = 13;\n        break;\n    case 2:\n        b(5);\n        break;\n    case 3:\n        c();\n        break;\n    case 4:\n        e(7);\n        break;\n    }\n}\n";
        let out: Vec<String> = variants(&cs(src), &cs("f"), &cs(asm)).into_iter().map(|(_, t)| t.iter().collect()).collect();
        assert_eq!(out, vec!["void f(short *p) {\n    switch (*p) {\n    case 1:\n        x = 13;\n        break;\n    case 3:\n        c();\n        break;\n    case 2:\n        b(5);\n        break;\n    case 4:\n        e(7);\n        break;\n    }\n}\n".to_string()]);
    }

    #[test]
    fn the_targets_own_order_and_unknown_values_are_left_alone() {
        let same = "void f(short *p) {\n    switch (*p) {\n    case 4:\n        a();\n        break;\n    case 1:\n        b();\n        break;\n    case 2:\n        c();\n        break;\n    }\n}\n";
        assert!(run(same).is_empty());
        assert!(run(&same.replace("case 1:", "case ONE:")).is_empty());
        // a value the tree doesn't tell from the others
        assert!(run(&same.replace("case 4:", "case 7:").replace("case 1:", "case 9:")).is_empty());
    }
}
