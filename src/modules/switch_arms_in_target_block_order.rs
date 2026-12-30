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
//! The same tree written as `if`s with the bodies inside, in a loop, is written flat first (a `goto` a leaf) and the
//! bodies follow in that order.
//!
//! Two switches over the same values have a tree each, and the source alone does not say which is whose: other trees' orders
//! are offered for those too, at most three a switch (an N64 game's actor state machine: 60 -> 0 with the second tree's
//! order).
//!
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
fn arrives(code: &Listing, start: usize, tested: &str, value: i64, seeded: bool) -> Option<Arrival> {
    let mut regs = code.held.clone();
    // a saved register reused elsewhere still holds the constant last put into it before the tree (a loop's preheader)
    for k in 0..9 {
        let reg = format!("$s{k}");
        let stores = |r: &Row| r.op.starts_with('b') || matches!(r.op.as_str(), "sb" | "sh" | "sw" | "sd" | "swl" | "swr" | "sdl" | "sdr");
        let last = code.rows[..start].iter().rev().find(|r| r.args[0] == reg && !stores(r));
        if let Some(v) = last.and_then(|r| r.sets(&HashMap::new()).flatten()).filter(|_| !regs.contains_key(&reg)) {
            regs.insert(reg, v.1);
        }
    }
    // the constant of the first compare may be loaded before the value is, in the slot of the branch above the tree
    for row in code.rows[start.saturating_sub(2)..start].iter().filter(|_| seeded) {
        if let Some((r, v)) = row.sets(&HashMap::new()).flatten() {
            regs.insert(r, v);
        }
    }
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

/// The most orders one `switch` is offered in, one for each tree of the target that tells its bodies apart.
const MAX_ORDERS: usize = 3;

/// The rows the units' first bodies start at, for the trees of the target that tell every body apart. A unit whose bodies
/// were all folded into the tree's slots has no place of its own (`None`). First the first such tree found. With a `twin`
/// (another switch over the same values, so the target has a tree for each and the source doesn't say which is whose),
/// then every other order, read with the constants loaded above a tree too, the ones that change nothing left out.
fn blocks(code: &Listing, units: &[Unit], twin: bool) -> Vec<Vec<Option<usize>>> {
    let mut found = vec![];
    let _ = trees(code, units, false, 1, &mut found);
    if twin {
        let _ = trees(code, units, true, MAX_ORDERS, &mut found);
    }
    found
}

/// The values a switch's cases name.
fn values_of(units: &[Unit]) -> std::collections::BTreeSet<i64> {
    units.iter().flat_map(|u| u.bodies.iter().flatten().flatten().copied()).collect()
}

/// The units in the order their blocks stand, the ones with no block first, as written.
fn order_of(starts: &[Option<usize>]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..starts.len()).collect();
    order.sort_by_key(|&u| starts[u]);
    order
}

fn trees(code: &Listing, units: &[Unit], seeded: bool, most: usize, found: &mut Vec<Vec<Option<usize>>>) -> Option<()> {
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
            let outside = if default { arrives(code, start, r, others[0], seeded) } else { None };
            if default && (outside.is_none() || others.iter().any(|&v| arrives(code, start, r, v, seeded) != outside)) {
                continue;
            }
            for unit in units {
                let mut placed = None;
                for labels in &unit.bodies {
                    let mut at: Option<Arrival> = None;
                    for value in labels {
                        let here = match value {
                            Some(v) => arrives(code, start, r, *v, seeded),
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
            let order = order_of(&starts);
            let as_written = order.windows(2).all(|w| w[0] < w[1]);
            if (!seeded || !as_written) && !found.iter().any(|f| order_of(f) == order) {
                found.push(starts);
            }
            if found.len() >= most {
                return Some(());
            }
        }
    }
    Some(())
}

/// A tree of compares of one variable written as `if`s with the bodies inside, in a loop's body.
struct Dispatch<'a> {
    arena: &'a Arena,
    clean: &'a [char],
    /// the loop body's own statements, where the labels a leaf jumps to stand
    outer: usize,
    /// the item of it the tree starts at
    first: usize,
    tested: String,
}

/// `V op K`, casts and parentheses aside: the variable, the operator and the number.
fn test_of(text: &[char]) -> Option<(String, String, i64)> {
    let m = re(r"\s*\(*\s*(?:\(\s*[su](?:8|16|32)\s*\)\s*)?\(*\s*([A-Za-z_]\w*)\s*\)*\s*(==|!=|<=|>=|<|>)\s*(-?(?:0[xX][0-9a-fA-F]+|\d+))[uU]?\s*\)*\s*\Z").match_at(text, 0)?;
    let part = |k: usize| text[m[2 * k].unwrap()..m[2 * k + 1].unwrap()].iter().collect::<String>();
    Some((part(1), part(2), number(&part(3))?))
}

fn holds(op: &str, value: i64, than: i64) -> bool {
    match op {
        "==" => value == than,
        "!=" => value != than,
        "<" => value < than,
        "<=" => value <= than,
        ">" => value > than,
        _ => value >= than,
    }
}

impl Dispatch<'_> {
    fn text(&self, a: usize, b: usize) -> &[char] {
        &self.clean[a..b]
    }

    /// The test an `if` makes of the tree's variable.
    fn test(&self, st: usize) -> Option<(String, i64)> {
        let s = &self.arena.sts[st];
        if s.kind != "if" {
            return None;
        }
        let (a, b) = s.cond?;
        let (name, op, than) = test_of(self.text(a, b))?;
        (name == self.tested).then_some((op, than))
    }

    fn labelled(&self, name: &[char]) -> Option<usize> {
        // a jump back to before the tree is not a way into one of its bodies
        self.arena.lists[self.outer].iter().enumerate().skip(self.first).find(|&(_, &s)| self.arena.sts[s].kind == "label" && self.arena.sts[s].name.as_deref() == Some(name)).map(|(i, _)| i)
    }

    /// The first statement the tree runs for `value` that is no test of it, from item `at` of `list` on, `rest` what
    /// follows the lists it stands in.
    fn walk(&self, list: usize, at: usize, rest: &mut Vec<(usize, usize)>, value: i64) -> Option<(usize, usize)> {
        let (mut list, mut at) = (list, at);
        for _ in 0..100 {
            let Some(&st) = self.arena.lists[list].get(at) else {
                (list, at) = rest.pop()?;
                continue;
            };
            let s = &self.arena.sts[st];
            if let Some((op, than)) = self.test(st) {
                let taken = if holds(&op, value, than) { s.then.as_ref() } else { s.other.as_ref() };
                if let Some(part) = taken {
                    rest.push((list, at + 1));
                    (list, at) = (part.list, 0);
                } else {
                    at += 1;
                }
            } else if s.kind == "goto" {
                let target = s.target.as_deref()?;
                (list, at) = (self.outer, self.labelled(target)? + 1);
                rest.clear();
            } else if s.kind == "label" {
                at += 1;
            } else {
                return Some((list, at));
            }
        }
        None
    }

    /// The last statement of the leaf at `(list, at)` and whether it jumps away.
    fn leaf(&self, list: usize, at: usize) -> Option<(usize, bool)> {
        for &st in &self.arena.lists[list][at..] {
            let s = &self.arena.sts[st];
            let text = self.text(s.start, s.end);
            // a declaration would leave its block, and a label would stand in the middle of a body
            if s.kind == "label" || re(r"(?:(?:const|volatile|unsigned|struct|union)\s+)*[A-Za-z_]\w*[\s*]+[A-Za-z_]\w*\s*(?:=|;|\[)").match_at(text, 0).is_some() && re(r"(?:return|goto)\b").match_at(text, 0).is_none() {
                return None;
            }
            if s.kind == "jump" || s.kind == "goto" || (s.kind == "simple" && re(r"return\b").match_at(text, 0).is_some()) {
                return Some((st, true));
            }
        }
        // only the loop body's own tail may run off the end
        (list == self.outer).then(|| (*self.arena.lists[list].last().unwrap(), false))
    }

    fn emit(&self, list: usize, at: usize, names: &HashMap<(usize, usize), String>, pad: &str, out: &mut String) -> Option<()> {
        for (place, &st) in self.arena.lists[list].iter().enumerate().skip(at) {
            let s = &self.arena.sts[st];
            if s.kind == "label" {
                continue;
            }
            if self.test(st).is_some() {
                let (a, b) = s.cond?;
                out.push_str(&format!("{pad}if ({}) {{\n", self.text(a, b).iter().collect::<String>()));
                let inner = format!("{pad}    ");
                self.emit(s.then.as_ref()?.list, 0, names, &inner, out)?;
                if let Some(other) = &s.other {
                    out.push_str(&format!("{pad}}} else {{\n"));
                    self.emit(other.list, 0, names, &inner, out)?;
                }
                out.push_str(&format!("{pad}}}\n"));
            } else {
                let key = if s.kind == "goto" { (self.outer, self.labelled(s.target.as_deref()?)? + 1) } else { (list, place) };
                out.push_str(&format!("{pad}goto {};\n", names.get(&key)?));
                break;
            }
        }
        Some(())
    }
}

/// An `if` tree with its bodies inside, in a loop, written flat: the tests with a `goto` a leaf, then the bodies in the
/// order of the blocks the target's tree branches to. GCC lays nested bodies out where they stand in the tests.
fn if_dispatch(source: &[char], clean: &[char], arena: &Arena, code: &Listing) -> Vec<Text> {
    let mut out = vec![];
    for looped in &arena.sts {
        if !matches!(looped.kind, "do" | "while" | "for") {
            continue;
        }
        let Some(body) = looped.body.as_ref().filter(|b| b.block) else { continue };
        let items = &arena.lists[body.list];
        let found = items.iter().enumerate().find_map(|(i, &st)| {
            let s = &arena.sts[st];
            let (a, b) = s.cond.filter(|_| s.kind == "if")?;
            Some((i, test_of(&clean[a..b])?.0))
        });
        let Some((first, tested)) = found else { continue };
        let dispatch = Dispatch { arena, clean, outer: body.list, first, tested };
        let mut known: Vec<i64> = vec![];
        let mut stack: Vec<usize> = items[first..].to_vec();
        while let Some(st) = stack.pop() {
            if let Some((_, than)) = dispatch.test(st) {
                known.push(than);
                let s = &arena.sts[st];
                for part in [s.then.as_ref(), s.other.as_ref()].into_iter().flatten() {
                    stack.extend(arena.lists[part.list].iter());
                }
            }
        }
        known.sort_unstable();
        known.dedup();
        if known.len() < 2 || known.len() > MAX_CASES {
            continue;
        }
        let (low, high) = (known[0], known[known.len() - 1]);
        let outside = [low - 5, low - 1, high + 1, high + 5];
        let values: Vec<i64> = known.iter().flat_map(|&k| [k - 1, k, k + 1]).chain(outside).collect();
        // each leaf, with the values that reach it
        let mut leaves: Vec<((usize, usize), Vec<i64>)> = vec![];
        let mut lost = false;
        for &v in &values {
            let Some(key) = dispatch.walk(body.list, first, &mut vec![], v) else {
                lost = true;
                break;
            };
            match leaves.iter_mut().find(|l| l.0 == key) {
                Some(l) => l.1.push(v),
                None => leaves.push((key, vec![v])),
            }
        }
        if lost || leaves.len() < 3 {
            continue;
        }
        let Some(ends) = leaves.iter().map(|&((list, at), _)| dispatch.leaf(list, at)).collect::<Option<Vec<_>>>() else { continue };
        // no body already flat: that order is the target's to keep or another repair's to move
        if leaves.iter().all(|l| l.0 .0 == body.list) {
            continue;
        }
        let units: Vec<Unit> = leaves
            .iter()
            .map(|(_, values)| {
                let mut labels: Vec<Option<i64>> = values.iter().map(|&v| Some(v)).collect();
                if values.iter().any(|v| outside.contains(v)) {
                    labels = values.iter().filter(|v| known.contains(v)).map(|&v| Some(v)).chain([None]).collect();
                }
                Unit { from: 0, to: 0, bodies: vec![labels], closed: true }
            })
            .collect();
        let Some(starts) = blocks(code, &units, false).into_iter().next() else { continue };
        let order = order_of(&starts);
        let mut names: HashMap<(usize, usize), String> = HashMap::new();
        for (n, &((list, at), _)) in leaves.iter().enumerate() {
            let before = at.checked_sub(1).map(|p| &arena.sts[arena.lists[list][p]]).filter(|s| s.kind == "label");
            let name = before.and_then(|s| s.name.as_ref()).map_or_else(|| format!("__arm_{n}"), |n| n.iter().collect());
            names.insert((list, at), name);
        }
        let start = arena.sts[items[first]].start;
        let pad: String = indent_of(source, start).iter().collect();
        let mut text = String::new();
        if dispatch.emit(body.list, first, &names, &pad, &mut text).is_none() {
            continue;
        }
        let mut text = text.trim_start().to_string();
        for (place, &u) in order.iter().enumerate() {
            let ((list, at), _) = &leaves[u];
            let (last, jumps) = ends[u];
            let from = arena.sts[arena.lists[*list][*at]].start;
            text.push_str(&format!("{}:\n{pad}", names[&(*list, *at)]));
            text.extend(&source[from..arena.sts[last].end]);
            text.push('\n');
            if !jumps && place + 1 != order.len() {
                text.push_str(&format!("{pad}continue;\n"));
            }
            text.push_str(&pad);
        }
        let end = arena.sts[items[items.len() - 1]].end;
        // every statement the old tree held is in a leaf or is the tree: code after a jump would be lost with it
        let held: usize = leaves.iter().zip(&ends).map(|(((list, at), _), (last, _))| arena.lists[*list][*at..].iter().position(|s| s == last).unwrap_or(0) + 1).sum();
        let mut stack: Vec<usize> = items[first..].to_vec();
        let mut plain = 0;
        while let Some(st) = stack.pop() {
            let s = &arena.sts[st];
            if dispatch.test(st).is_some() {
                for part in [s.then.as_ref(), s.other.as_ref()].into_iter().flatten() {
                    stack.extend(arena.lists[part.list].iter());
                }
            } else if !matches!(s.kind, "label" | "goto") || leaves.iter().any(|l| arena.lists[l.0 .0].get(l.0 .1) == Some(&st)) {
                plain += 1;
            }
        }
        if held < plain {
            continue;
        }
        out.push(super::integer_repair_support::edit(source, &[(start, end, cs(text.trim_end()))]));
    }
    out
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(&'static str, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if asm.is_empty() || re(r"\bswitch\b|\bif\b").search(part.body(), 0).is_none() {
        return vec![];
    }
    let Some(end) = super::pattern_repairs::close(&part.clean, part.opening, '{', '}') else { return vec![] };
    let mut arena = Arena::empty();
    if arena.parse(&part.clean, part.opening + 1, end - 1).is_err() {
        return vec![];
    }
    let code = listing(&asm.iter().collect::<String>());
    let mut out: Vec<(&'static str, Text)> = if_dispatch(source, &part.clean, &arena, &code).into_iter().take(2).map(|t| (FAMILY, t)).collect();
    let mut every: Vec<(usize, usize, Text)> = vec![];
    // the orders of trees after the first, each offered alone
    let mut later: Vec<(usize, usize, Text)> = vec![];
    let switches: Vec<(usize, Vec<Unit>)> = (0..arena.sts.len())
        .filter(|&at| arena.sts[at].kind == "switch")
        .filter_map(|at| Some((at, units(source, &part.clean, &arena, at)?)))
        .collect();
    for (switch, units) in &switches {
        if units.len() < 2 || units.iter().map(|u| u.bodies.len()).sum::<usize>() > MAX_CASES {
            continue;
        }
        let twin = switches.iter().any(|(other, others)| other != switch && values_of(others) == values_of(units));
        for (tree, starts) in blocks(&code, units, twin).iter().enumerate() {
            let order = order_of(starts);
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
            let edit = (units[0].from, last.to - tail, cs(&texts.join(&format!("\n{pad}"))));
            if tree == 0 {
                every.push(edit);
            } else {
                later.push(edit);
            }
        }
    }
    let apply = |edits: &[(usize, usize, Text)]| super::integer_repair_support::edit(source, edits);
    // a switch inside another's arm moves with it: those are offered one at a time
    let nested = every.windows(2).any(|w| w[1].0 < w[0].1);
    if every.len() > 1 && !nested {
        out.push((FAMILY, apply(&every)));
    }
    out.extend(every.iter().chain(&later).map(|e| (FAMILY, apply(std::slice::from_ref(e)))));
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
    fn a_second_tree_over_the_same_values_is_offered_too() {
        let tree = |names: [&str; 3], at: &str| {
            format!(
                "  lh         $v1, 0x0($a0)
  addiu      $v0, $zero, 0x1
  beq        $v1, $v0, .{at}one
   addiu     $v0, $zero, 0x2
  beq        $v1, $v0, .{at}two
   addiu     $v0, $zero, 0x3
  beq        $v1, $v0, .{at}three
   nop
  j          .{at}end
   nop
.{at}{}:
  jal        x
   nop
  j          .{at}end
   nop
.{at}{}:
  jal        y
   nop
  j          .{at}end
   nop
.{at}{}:
  jal        z
   nop
.{at}end:
  nop
", names[0], names[1], names[2]
            )
        };
        let asm = format!("glabel f\n{}{}  jr         $ra\n   nop\n", tree(["one", "two", "three"], "La"), tree(["three", "one", "two"], "Lb"));
        let arms = "    switch (*p) {\n    case 1:\n        a1();\n        break;\n    case 2:\n        a2();\n        break;\n    case 3:\n        a3();\n        break;\n    }\n";
        let second = arms.replace("a1", "b1").replace("a2", "b2").replace("a3", "b3");
        let src = format!("void f(short *p) {{\n{arms}{second}}}\n");
        let out: Vec<String> = variants(&cs(&src), &cs("f"), &cs(&asm)).into_iter().map(|(_, t)| t.iter().collect()).collect();
        let moved = "case 3:\n        b3();\n        break;\n    case 1:\n        b1();";
        assert!(out.iter().any(|t| t.contains(moved) && t.contains("case 1:\n        a1();\n        break;\n    case 2:")), "{out:?}");
    }

    #[test]
    fn the_first_compares_constant_may_sit_in_the_slot_before_the_load() {
        let asm = "glabel f
  beqz       $v0, .Lend
   addiu     $v0, $zero, 0x1
  lhu        $v1, 0x0($a0)
  beq        $v1, $v0, .Lone
   addiu     $v0, $zero, 0x2
  beq        $v1, $v0, .Ltwo
   nop
  j          .Lend
   nop
.Ltwo:
  jal        b
   nop
  j          .Lend
   nop
.Lone:
  jal        a
   nop
.Lend:
  jr         $ra
   nop
";
        let src = "void f(short *p) {\n    switch (*p) {\n    case 1:\n        a();\n        break;\n    case 2:\n        b();\n        break;\n    }\n}\n";
        let out: Vec<String> = variants(&cs(src), &cs("f"), &cs(asm)).into_iter().map(|(_, t)| t.iter().collect()).collect();
        assert_eq!(out, vec!["void f(short *p) {\n    switch (*p) {\n    case 2:\n        b();\n        break;\n    case 1:\n        a();\n        break;\n    }\n}\n".to_string()]);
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
    fn a_tree_written_as_ifs_in_a_loop_is_written_flat_with_the_bodies_in_block_order() {
        let body = "        if (s != 1) {\n            if (s >= 2) {\n                if (s != 2) {\n                    goto other;\n                }\n                c();\n                continue;\n            }\n            goto other;\n        }\n        b();\n        continue;\n";
        let asm = "glabel f
  lh         $v1, 0x0($a0)
  addiu      $v0, $zero, 0x1
  beq        $v1, $v0, .Lone
   slti      $v0, $v1, 0x2
  bnez       $v0, .Lother
   addiu     $v0, $zero, 0x2
  beq        $v1, $v0, .Ltwo
   nop
  j          .Lother
   nop
.Ltwo:
  jal        c
   nop
  j          .Lend
   nop
.Lone:
  jal        b
   nop
  j          .Lend
   nop
.Lother:
  jal        d
   nop
.Lend:
  jr         $ra
   nop
";
        let src = format!("void f(s16 s) {{\n    do {{\n{body}other:\n        d();\n    }} while (x);\n}}\n");
        let out: Vec<String> = variants(&cs(&src), &cs("f"), &cs(asm)).into_iter().map(|(_, t)| t.iter().collect()).collect();
        assert_eq!(out.len(), 1, "{out:?}");
        let c = out[0].find("c();").unwrap();
        let b = out[0].find("b();").unwrap();
        let d = out[0].find("d();").unwrap();
        assert!(c < b && b < d, "{}", out[0]);
        assert!(out[0].contains("goto other;") && out[0].matches("goto __arm_").count() == 2, "{}", out[0]);
        // a body that falls into the next test is no leaf
        assert!(variants(&cs(&src.replace("c();\n                continue;", "c();")), &cs("f"), &cs(asm)).is_empty());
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
