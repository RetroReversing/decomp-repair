//! Rust-only repair: a call's float arguments written in the order the target puts them in `$a1`..`$a3`.
//!
//! With an integer or pointer first argument, o32 passes the floats after it in integer registers, and the target says
//! what each one holds: a constant (`lui $a3, 0x3F80`, or `mfc1 $a3, $f12` of a register set from one) or a variable
//! (`mfc1` of any other register, `lw $a1, 0x2E0($s0)`). Agents and drafts often have the right values in the wrong
//! places, `scale(m, 1.0f, p->x, p->y)` for `scale(m, p->x, p->y, 1.0f)`, and the registers of everything around the
//! call follow. A proven constant is written where the target has it; the variables the call already names fill the
//! other places, two places the target loads from one register taking the same one. All calls of a callee make one
//! child, since they are usually wrong together. An N64 C++ vehicle update (IDO 7.1): 630 -> 0.
use super::csource::strip;
use super::integer_repair_support::view;
use super::pattern_repairs::{close, re};
use super::target_call_constant_repairs::code_of;
use super::{cs, escape, RustRepairMeta};
use std::collections::{BTreeMap, BTreeSet};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "float_arguments_as_target_loads",
    families: &["float_arguments_as_target_loads"],
    needs: &["source", "name", "asm"],
    order: 176,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "float_arguments_as_target_loads";
/// Ways to fill one call's variable places, and calls of one callee.
const WAYS: usize = 6;
const CALLS: usize = 16;

type Code = [(String, Text)];

/// What the target has in an argument register at the call.
#[derive(Clone, PartialEq, Debug)]
enum Held {
    Constant(f32),
    /// The register or memory it comes from: equal ones hold one value.
    Variable(String),
    Unknown,
}

struct Slot {
    held: Held,
    /// It came out of a floating-point register, so it is a float whatever the C says.
    float: bool,
}

fn operands(args: &[char]) -> Vec<String> {
    args.iter().collect::<String>().split(',').map(|part| part.trim().to_string()).collect()
}

fn writes(code: &Code, at: usize, register: &str) -> bool {
    let (op, args) = &code[at];
    let args = operands(args);
    if matches!(op.as_str(), "mtc1" | "dmtc1" | "ctc1") {
        return args.get(1).is_some_and(|a| a == register);
    }
    let reads = ["sw", "sh", "sb", "sd", "swc1", "sdc1", "swl", "swr", "j", "jr", "jal", "jalr", "b", "nop"];
    !reads.contains(&op.as_str()) && !op.starts_with("b") && !op.starts_with("c.") && args[0] == register
}

/// What follows `b`, `j` or `jr` and its slot up to the next label never runs: a branch-likely took it into its own slot
/// and left it there (`mtc1 $at, $f14` once more, with another constant in `$at` by then).
fn drop_unreached(code: &mut Code, labels: &BTreeSet<usize>) {
    let mut dead = false;
    for at in 0..code.len() {
        dead &= !labels.contains(&at);
        if dead {
            code[at] = ("nop".to_string(), vec![]);
        }
        dead |= at > 0 && matches!(code[at - 1].0.as_str(), "b" | "j" | "jr");
    }
}

/// The last instruction before `end` (and not before `start`) that sets `register`.
fn setter(code: &Code, start: usize, end: usize, register: &str) -> Option<usize> {
    (start..end).rev().find(|&at| writes(code, at, register))
}

/// The upper half a `lui` loads: `0x3F80` or `(0x3F800000 >> 16)`.
fn upper(text: &str) -> Option<u32> {
    let whole = text.trim_start_matches('(').trim_end_matches(')');
    let (number, shifted) = match whole.split_once(">>") {
        Some((n, by)) if by.trim() == "16" => (n.trim(), true),
        Some(_) => return None,
        None => (whole.trim(), false),
    };
    let value = u32::from_str_radix(number.strip_prefix("0x")?, 16).ok()?;
    if shifted { Some(value & 0xFFFF_0000) } else { (value <= 0xFFFF).then_some(value << 16) }
}

/// The bits an integer register holds after the instruction at `at`, when that is a constant.
fn bits(code: &Code, at: usize) -> Option<u32> {
    let (op, args) = &code[at];
    let args = operands(args);
    match op.as_str() {
        "lui" => upper(args.get(1)?),
        "ori" => {
            let low = u32::from_str_radix(args.get(2)?.strip_prefix("0x")?, 16).ok()?;
            let high = setter(code, 0, at, &args[1]).filter(|&h| code[h].0 == "lui")?;
            Some(bits(code, high)? | low)
        }
        "move" if args.get(1)? == "$zero" => Some(0),
        "or" | "addu" if args.get(1)? == "$zero" && args.get(2)? == "$zero" => Some(0),
        _ => None,
    }
}

fn constant(value: u32) -> Held {
    let float = f32::from_bits(value);
    if float.is_normal() || value == 0 { Held::Constant(float) } else { Held::Unknown }
}

/// What `register` holds at the call in `code[call]`, whose delay slot counts; set since the call before it.
fn slot(code: &Code, start: usize, call: usize, register: &str) -> Slot {
    let none = Slot { held: Held::Unknown, float: false };
    let at = if writes(code, call + 1, register) { Some(call + 1) } else { setter(code, start, call, register) };
    let Some(at) = at else { return none };
    let args = operands(&code[at].1);
    match code[at].0.as_str() {
        "mfc1" if args.len() == 2 => {
            let Some(set) = setter(code, 0, at, &args[1]) else {
                return Slot { held: Held::Variable(args[1].clone()), float: true };
            };
            let (op, from) = &code[set];
            let held = if op == "mtc1" {
                let source = operands(from)[0].clone();
                if source == "$zero" {
                    Held::Constant(0.0)
                } else {
                    setter(code, 0, set, &source).and_then(|s| bits(code, s)).map_or(Held::Unknown, constant)
                }
            } else if op == "lwc1" && from.iter().collect::<String>().contains("%lo(") {
                Held::Unknown // (a literal of the pool or a global: the listing doesn't say which)
            } else {
                Held::Variable(format!("{}@{set}", args[1]))
            };
            Slot { held, float: true }
        }
        "lw" if args.len() == 2 && !args[1].contains('%') => Slot { held: Held::Variable(args[1].clone()), float: false },
        _ => Slot { held: bits(code, at).map_or(Held::Unknown, constant), float: false },
    }
}

/// The arguments of the call whose `(` is at `open`: their spans in `clean`, trimmed.
fn arguments(clean: &[char], open: usize) -> Option<Vec<(usize, usize)>> {
    let end = close(clean, open, '(', ')')? - 1;
    let (mut depth, mut from, mut found) = (0i32, open + 1, vec![]);
    for at in open + 1..end {
        match clean[at] {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            ',' if depth == 0 => {
                found.push((from, at));
                from = at + 1;
            }
            _ => {}
        }
    }
    found.push((from, end));
    let trimmed = |(mut a, mut b): (usize, usize)| {
        while a < b && clean[a].is_whitespace() { a += 1 }
        while b > a && clean[b - 1].is_whitespace() { b -= 1 }
        (a, b)
    };
    Some(found.into_iter().map(trimmed).collect())
}

fn literal(text: &str) -> Option<f32> {
    let number = text.strip_suffix(['f', 'F'])?;
    (!number.starts_with("0x") && number.contains(['.', 'e'])).then(|| number.parse().ok()).flatten()
}

/// Every way to give `places` different ones of `names`, the names' own order first.
fn fillings(names: usize, places: usize) -> Vec<Vec<usize>> {
    let mut all: Vec<Vec<usize>> = vec![vec![]];
    for _ in 0..places {
        all = all.iter().flat_map(|way| (0..names).filter(|n| !way.contains(n)).map(|n| [&way[..], &[n]].concat())).collect();
    }
    all.sort_by_key(|way| !way.windows(2).all(|pair| pair[0] < pair[1]));
    all.truncate(WAYS);
    all
}

/// The ways to write one call's arguments: `(place, new text)` for each that changes. Empty when the call agrees.
fn ways(written: &[String], held: &[Slot]) -> Vec<Vec<(usize, String)>> {
    let evidence: Vec<usize> = (1..written.len()).filter(|&i| literal(&written[i]).is_some() || held[i - 1].float).collect();
    let (Some(&first), Some(&last)) = (evidence.first(), evidence.last()) else { return vec![] };
    let (mut keys, mut names): (Vec<&String>, Vec<&String>) = (vec![], vec![]);
    let mut wrong = false;
    let mut by_key: BTreeMap<&String, &String> = BTreeMap::new();
    for i in first..=last {
        let value = literal(&written[i]);
        if value.is_none() && !names.contains(&&written[i]) {
            names.push(&written[i]);
        }
        match &held[i - 1].held {
            Held::Constant(k) => wrong |= value.is_some_and(|v| v != *k),
            Held::Variable(key) => {
                if !keys.contains(&key) {
                    keys.push(key);
                }
                wrong |= value.is_some() || *by_key.entry(key).or_insert(&written[i]) != &written[i];
            }
            Held::Unknown => {}
        }
    }
    if !wrong || keys.len() > names.len() {
        return vec![];
    }
    let mut found = vec![];
    for way in fillings(names.len(), keys.len()) {
        let mut edits = vec![];
        for i in first..=last {
            let new = match &held[i - 1].held {
                Held::Constant(k) if literal(&written[i]) != Some(*k) => format!("{k:?}f"),
                Held::Variable(key) => names[way[keys.iter().position(|k| *k == key).unwrap()]].clone(),
                _ => continue,
            };
            if new != written[i] {
                edits.push((i, new));
            }
        }
        if !edits.is_empty() {
            found.push(edits);
        }
    }
    found
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let end = part.end.min(part.clean.len());
    let (mut code, labels) = code_of(asm);
    drop_unreached(&mut code, &labels.values().copied().collect());
    let mut sites: BTreeMap<Text, Vec<usize>> = BTreeMap::new();
    let mut before: BTreeMap<usize, usize> = BTreeMap::new();
    let mut start = 0;
    for (at, (op, callee)) in code.iter().enumerate().take(code.len().saturating_sub(1)) {
        if op == "jal" || op == "jalr" {
            before.insert(at, start);
            start = at + 2; // (the argument registers don't outlive a call)
            if op == "jal" {
                sites.entry(strip(callee).to_vec()).or_default().push(at);
            }
        }
    }
    let mut found = vec![];
    for (callee, calls) in &sites {
        let written = re(&format!(r"(?<![.>\w:]){}\s*\(", callee_pattern(callee))).find_all(&part.clean[part.opening..end]);
        if written.len() != calls.len() || calls.len() > CALLS {
            continue; // (which call is which is only known when none is missing)
        }
        // the edits of each way of each call that is wrong
        let mut wrong: Vec<Vec<Vec<(usize, usize, String)>>> = vec![];
        for (hit, &call) in written.iter().zip(calls) {
            let Some(spans) = arguments(&part.clean, part.opening + hit[1].unwrap() - 1) else { continue };
            let texts: Vec<String> = spans.iter().map(|&(a, b)| source[a..b].iter().collect()).collect();
            // (a float first argument moves the rest to the FPU's registers; a double takes two)
            let double = re(r"^-?\d*\.\d*(?:[eE][-+]?\d+)?$");
            if !(2..=4).contains(&texts.len()) || literal(&texts[0]).is_some() || texts.iter().any(|t| double.match_at(&cs(t), 0).is_some()) {
                continue;
            }
            let held: Vec<Slot> = (1..texts.len()).map(|i| slot(&code, before[&call], call, &format!("$a{i}"))).collect();
            let options: Vec<Vec<(usize, usize, String)>> = ways(&texts, &held)
                .into_iter()
                .map(|way| way.into_iter().map(|(i, new)| (spans[i].0, spans[i].1, new)).collect())
                .collect();
            if !options.is_empty() {
                wrong.push(options);
            }
        }
        if wrong.is_empty() {
            continue;
        }
        // all calls the likeliest way, then one of them another way, then each call alone
        let mut children = vec![wrong.iter().flat_map(|options| options[0].clone()).collect::<Vec<_>>()];
        for (changed, options) in wrong.iter().enumerate() {
            for other in &options[1..] {
                let rest = wrong.iter().enumerate().filter(|(n, _)| *n != changed).flat_map(|(_, o)| o[0].clone());
                children.push(rest.chain(other.clone()).collect());
            }
        }
        if wrong.len() > 1 {
            children.extend(wrong.iter().map(|options| options[0].clone()));
        }
        for mut edits in children {
            edits.sort_by_key(|e| std::cmp::Reverse(e.0));
            let mut child = source.to_vec();
            for (a, b, new) in edits {
                child.splice(a..b, new.chars());
            }
            if !found.iter().any(|(_, c)| *c == child) {
                found.push((cs(FAMILY), child));
            }
        }
    }
    found
}

fn callee_pattern(callee: &[char]) -> String {
    escape(callee).iter().collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "float_arguments_as_target_loads.variants" => {
            Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2])), |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(body: &str, asm: &str) -> Vec<String> {
        let source = format!("void f(Rec *p, f32 t, f32 s) {{\n{body}}}\n");
        let start = "void f(Rec *p, f32 t, f32 s) {\n".len();
        variants(&cs(&source), &cs("f"), &cs(asm)).iter().map(|(_, c)| c[start..c.len() - 2].iter().collect()).collect()
    }

    const MEMBERS: &str = "glabel f\n  lui $at, (0x3F800000 >> 16)\n  mtc1 $at, $fa0\n  addiu $a0, $sp, 0x70\n  mfc1 $a3, $fa0\n  \
                           lw $a1, 0x2E0($s0)\n  jal scale\n  lw $a2, 0x2E4($s0)\n";
    const ONE_VALUE: &str = "  lui $at, 0x3F80\n  mtc1 $at, $f12\n  mov.s $f2, $f14\n  mfc1 $a1, $f2\n  mfc1 $a2, $f2\n  \
                             mfc1 $a3, $f12\n  jal scale\n  nop\n  jr $ra\n  nop\n";

    #[test]
    fn the_constant_goes_where_the_target_has_it() {
        assert_eq!(run("    scale(m, 1.0f, p->x, p->y);\n", MEMBERS)[0], "    scale(m, p->x, p->y, 1.0f);\n");
        assert!(run("    scale(m, p->x, p->y, 1.0f);\n", MEMBERS).is_empty());
    }

    #[test]
    fn one_register_passed_twice_is_one_value_and_all_calls_change_together() {
        let body = "    scale(m, 1.0f, p->x, p->y);\n    scale(m, t, s, s);\n";
        let out = run(body, &format!("{MEMBERS}{ONE_VALUE}"));
        assert_eq!(out[0], "    scale(m, p->x, p->y, 1.0f);\n    scale(m, t, t, 1.0f);\n");
        assert!(out.contains(&"    scale(m, p->x, p->y, 1.0f);\n    scale(m, s, s, 1.0f);\n".to_string()));
        assert!(out.contains(&"    scale(m, p->x, p->y, 1.0f);\n    scale(m, t, s, s);\n".to_string()));
    }

    #[test]
    fn calls_that_cannot_be_paired_or_read_are_left_alone() {
        let two = "    scale(m, 1.0f, p->x, p->y);\n    scale(m, 1.0f, p->x, p->y);\n";
        assert!(run(two, MEMBERS).is_empty()); // (the target has one call)
        assert!(run("    scale(m, 1.0, p->x, p->y);\n", MEMBERS).is_empty()); // (a double)
        assert!(run("    scale(1.0f, 2.0f, p->x, p->y);\n", MEMBERS).is_empty()); // (floats in $f12 and $f14)
        let pool = "  lwc1 $f4, %lo(D_1)($at)\n  mfc1 $a1, $f4\n  mfc1 $a2, $f4\n  jal scale\n  mfc1 $a3, $f4\n";
        assert!(run("    scale(m, 0.95f, 0.95f, 0.95f);\n", pool).is_empty()); // (a constant the listing doesn't show)
    }

    #[test]
    fn a_leftover_of_a_branch_likely_is_not_what_the_register_holds() {
        let asm = "  lui $at, 0x40A0\n  bc1fl .L2\n  mtc1 $at, $f14\n  mtc1 $at, $f14\n  b .L3\n  lui $at, 0x3F80\n  \
                   mtc1 $at, $f14\n.L2:\n  lui $at, 0x3F80\n.L3:\n  mfc1 $a1, $f14\n  jal scale\n  mfc1 $a2, $f2\n";
        assert_eq!(run("    scale(m, s, 5.0f);\n", asm), ["    scale(m, 5.0f, s);\n"]);
    }

    #[test]
    fn integer_arguments_are_not_floats() {
        let asm = "  lw $a1, 0x4($s0)\n  move $a2, $zero\n  jal set\n  addiu $a3, $zero, 0x3\n";
        assert!(run("    set(p, 3, p->n, 0);\n", asm).is_empty());
    }
}
