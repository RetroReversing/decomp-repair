//! mips_return_paths.py: bounded MIPS return-register paths, including delay slots.
//! Public Python-named functions: `switch_edges`, `graph`, `transfer`, `read`, `caller_use`, `contract`. A function
//! answers `Err(())` where Python raises (an instruction row that is empty after its comment, `IndexError` on
//! `row.split()[0]`): the caller keeps the Python. `switch_edges` takes `read_data` as a closure
//! `(table name, byte count) -> Option<bytes>` (a Python callable); the test wrapper passes one that ignores its arguments.
use super::cs;
use super::integer_repair_support::{integer, NUMBER};
use super::mips_compare::splitlines;
use super::mips_returns::instructions;
use super::pattern_repairs::{re, re_m};
use super::wave10_p_util::{fm, gn, st};
use super::{escape, rx};
use crate::scan::py_isspace;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};

type Text = Vec<char>;
const LIMIT: usize = 4096;
const CONDITIONAL: &str = "beq bne beqz bnez bgtz blez bltz bgez beql bnel beqzl bnezl bgtzl blezl bltzl bgezl bc1t bc1f bc1tl bc1fl";
const CALLS: &str = "jal jalr bal bgezal bltzal bgezall bltzall";
const JUMPS: &str = "b j jr";
const LOADS: &str = "lb lbu lh lhu lw lwu ld lwc1 ldc1 lui li la";
const STORES: &str = "sb sh sw sd swc1 sdc1";
const ALU: &str = "move addu addiu add subu sub slt sltu slti sltiu and andi or ori xor xori nor sll sllv srl srlv sra srav dsll dsrl dsra mfhi mflo negu neg not";

fn inn(set: &str, op: &str) -> bool {
    set.split(' ').any(|x| x == op)
}
fn flow(op: &str) -> bool {
    inn(CONDITIONAL, op) || inn(CALLS, op) || inn(JUMPS, op)
}

/// `str.split()`.
fn words(t: &[char]) -> Vec<String> {
    t.split(|&c| py_isspace(c)).filter(|w| !w.is_empty()).map(|w| w.iter().collect()).collect()
}
/// `row.split()[0]`; `Err` is Python's `IndexError`.
fn op_of(row: &[char]) -> Result<String, ()> {
    words(row).into_iter().next().ok_or(())
}
/// `re.findall(r'\$(\w+)', row)`.
fn regs(row: &[char]) -> Vec<String> {
    let r = re(r"\$(\w+)");
    r.find_all(row).iter().map(|m| row[m[2].unwrap()..m[3].unwrap()].iter().collect()).collect()
}

/// `int(text, 0)` as far as an address lookup needs it: `None` for text Python rejects (`ValueError`), else the value
/// (`i128::MAX` stands for a value too large to be a key).
fn int0(text: &str) -> Option<i128> {
    let (neg, t) = match text.strip_prefix('-') {
        Some(r) => (true, r),
        None => (false, text.strip_prefix('+').unwrap_or(text)),
    };
    let lower = t.to_ascii_lowercase();
    let (radix, digits) = if let Some(r) = lower.strip_prefix("0x") {
        (16, r.to_string())
    } else if let Some(r) = lower.strip_prefix("0o") {
        (8, r.to_string())
    } else if let Some(r) = lower.strip_prefix("0b") {
        (2, r.to_string())
    } else {
        (10, lower.clone())
    };
    // single underscores between digits are allowed (also right after a prefix)
    if digits.is_empty() || digits.starts_with('_') && radix == 10 || digits.ends_with('_') || digits.contains("__") {
        return None;
    }
    let plain: String = digits.chars().filter(|&c| c != '_').collect();
    if radix == 10 && plain.len() > 1 && plain.starts_with('0') && plain.chars().any(|c| c != '0') {
        return None;
    }
    if radix == 10 && digits.starts_with('0') && digits.len() > 1 && plain.chars().any(|c| c != '0') {
        return None;
    }
    if plain.starts_with('+') || plain.starts_with('-') {
        return None;
    }
    let v = match i128::from_str_radix(&plain, radix) {
        Ok(v) => v,
        Err(e) if *e.kind() == std::num::IntErrorKind::PosOverflow => i128::MAX,
        Err(_) => return None,
    };
    Some(if neg { -v } else { v })
}

/// `switch_edges(asm, read_data, big_endian)`: `Some((jump, sorted targets))` for a guarded MIPS address table.
pub fn switch_edges(asm: &[char], read_data: &dyn Fn(&[char], usize) -> Option<Vec<u8>>, big_endian: bool) -> Option<(usize, Vec<isize>)> {
    let rows: Vec<Text> = instructions(asm).iter().map(|op| cs(&words(op).join(" "))).collect();
    let prefix = fm(
        &format!(
            r"sltiu (?P<check>\$\w+), (?P<selector>\$\w+), (?P<count>{NUMBER})\nbeqz (?P=check), [^\s]+\nsll (?P<index>\$\w+), (?P=selector), (?:2|0x2)\nlui \$at, %hi\((?P<table>jtbl_[0-9A-Fa-f]{{8}})\)\naddu \$at, \$at, (?P=index)\nlw (?P=index), %lo\((?P=table)\)\(\$at\)\njr (?P=index)\nnop"
        ),
        0,
    );
    let dispatches: Vec<usize> = rows
        .iter()
        .enumerate()
        .filter(|(_, r)| r.starts_with(&cs("jr ")) && **r != cs("jr $ra"))
        .map(|(i, _)| i)
        .collect();
    if dispatches.len() != 1 || dispatches[0] < 6 {
        return None;
    }
    let jump = dispatches[0];
    let first = jump - 6;
    let joined: Text = rows[first..(jump + 2).min(rows.len())].join(&'\n');
    let shape = prefix.match_at(&joined, 0)?;
    let (selector, check) = (gn(&joined, &shape, &prefix, "selector"), gn(&joined, &shape, &prefix, "check"));
    if selector == check {
        return None;
    }
    let count = integer(&gn(&joined, &shape, &prefix, "count"))?;
    if !(2..=256).contains(&count) {
        return None;
    }
    let count = count as usize;
    let listing = re_m(r"^\s*/\*\s*[0-9A-Fa-f]+\s+([0-9A-Fa-f]{8})\s+[0-9A-Fa-f]{8}\s*\*/");
    let addresses: Vec<u64> =
        listing.find_all(asm).iter().map(|m| u64::from_str_radix(&st(&asm[m[2].unwrap()..m[3].unwrap()]), 16).unwrap()).collect();
    let distinct: HashSet<u64> = addresses.iter().copied().collect();
    if addresses.len() != rows.len() || distinct.len() != rows.len() {
        return None;
    }
    let indices: HashMap<u64, usize> = addresses.iter().enumerate().map(|(i, &a)| (a, i)).collect();
    let data = read_data(&gn(&joined, &shape, &prefix, "table"), 4 * count)?;
    if data.len() != 4 * count {
        return None;
    }
    let mut targets: BTreeSet<isize> = BTreeSet::new();
    for chunk in data.chunks(4) {
        let b = [chunk[0], chunk[1], chunk[2], chunk[3]];
        let word = if big_endian { u32::from_be_bytes(b) } else { u32::from_le_bytes(b) };
        targets.insert(indices.get(&(word as u64)).map_or(-1, |&i| i as isize));
    }
    if targets.iter().any(|&t| t <= jump as isize + 1) {
        return None;
    }
    Some((jump, targets.into_iter().collect()))
}

/// What `graph` returns: the rows and each branch's target row.
pub type Graph = (Vec<Text>, Vec<(usize, usize)>);

/// `graph(asm, indirect=...)`. `indirect` maps a `jr` row to its table targets. `Ok(None)` is Python `None`.
pub fn graph(asm: &[char], indirect: &[(usize, Vec<isize>)]) -> Result<Option<Graph>, ()> {
    let rows = instructions(asm);
    if rows.is_empty() || rows.len() > 8192 {
        return Ok(None);
    }
    let label_re = fm(r"\s*([.$\w]+):\s*", 0);
    let addr_re = re(r"/\*\s*[0-9A-Fa-f]+\s+([0-9A-Fa-f]{8})\s+[0-9A-Fa-f]{8}\s*\*/");
    let (mut labels, mut addresses): (HashMap<Text, usize>, HashMap<u64, usize>) = (HashMap::new(), HashMap::new());
    let mut index = 0;
    for line in splitlines(asm) {
        if let Some(m) = label_re.match_at(&line, 0) {
            labels.insert(line[m[2].unwrap()..m[3].unwrap()].to_vec(), index);
        }
        if let Some(m) = addr_re.search(&line, 0) {
            addresses.insert(u64::from_str_radix(&st(&line[m[2].unwrap()..m[3].unwrap()]), 16).unwrap(), index);
            index += 1;
        }
    }
    let mut destinations: Vec<(usize, usize)> = vec![];
    let mut delays: BTreeSet<usize> = BTreeSet::new();
    let jr_ra = fm(r"jr\s+\$ra", 0);
    for (i, row) in rows.iter().enumerate() {
        let op = op_of(row)?;
        if matches!(op.as_str(), "eret" | "deret" | "syscall" | "teq" | "tne" | "tge" | "tlt") {
            return Ok(None);
        }
        if op == "jr" && jr_ra.match_at(row, 0).is_none() && !indirect.iter().any(|(k, _)| *k == i) {
            return Ok(None);
        }
        if flow(&op) {
            if i + 1 >= rows.len() {
                return Ok(None);
            }
            delays.insert(i + 1);
        }
        if inn(CONDITIONAL, &op) || op == "b" || op == "j" {
            let replaced: Text = row.iter().map(|&c| if c == ',' { ' ' } else { c }).collect();
            let dest = words(&replaced).pop().ok_or(())?;
            let target = match labels.get(&cs(&dest)) {
                Some(&t) => Some(t),
                None => match int0(&dest) {
                    None => return Ok(None),
                    Some(v) => u64::try_from(v).ok().and_then(|a| addresses.get(&a).copied()),
                },
            };
            match target {
                Some(t) if t < rows.len() => destinations.push((i, t)),
                _ => return Ok(None),
            }
        } else if (op.starts_with('b') || op.starts_with('j')) && !(inn(CALLS, &op) || inn(JUMPS, &op) || op == "break") {
            return Ok(None);
        }
        if inn(CALLS, &op) && !matches!(op.as_str(), "jal" | "jalr" | "bal") {
            return Ok(None);
        }
    }
    if destinations.iter().any(|(_, t)| delays.contains(t)) {
        return Ok(None);
    }
    for (jump, targets) in indirect {
        if targets.iter().any(|&t| t >= 0 && delays.contains(&(t as usize)))
            || destinations.iter().any(|&(_, dest)| (*jump as isize - 6) < dest as isize && dest <= *jump)
        {
            return Ok(None);
        }
    }
    for &i in &delays {
        if i < rows.len() {
            let op = op_of(&rows[i])?;
            if flow(&op) || op == "break" {
                return Ok(None);
            }
        }
    }
    Ok(Some((rows, destinations)))
}

/// `transfer(origin, row, index)`: the origin of `$v0` after the row (`index` when it writes it, -1 for an unknown clobber).
pub fn transfer(origin: i64, row: &[char], index: usize) -> Result<i64, ()> {
    let op = op_of(row)?;
    let r = regs(row);
    if inn(ALU, &op) || inn(LOADS, &op) || op == "mfc1" || op == "cfc1" {
        if !r.is_empty() && r[0] == "v0" {
            return Ok(index as i64);
        }
    } else if !(flow(&op)
        || inn(STORES, &op)
        || matches!(op.as_str(), "nop" | "mtc1" | "mult" | "multu" | "div" | "divu" | "mthi" | "mtlo"))
    {
        return Ok(-1);
    }
    Ok(origin)
}

/// One exit of `read`.
#[derive(Debug, PartialEq)]
pub struct Exit {
    pub instruction: usize,
    pub definitions: Vec<i64>,
    pub ambiguous: bool,
}
#[derive(Debug, PartialEq)]
pub struct Guarded {
    pub instruction: usize,
    pub condition: &'static str,
    pub exit: usize,
}
#[derive(Debug, PartialEq)]
pub struct Paths {
    pub truncated: bool,
    pub exits: Vec<Exit>,
    pub guarded_exits: Vec<Guarded>,
    pub caller_uses: Vec<(usize, &'static str)>,
}

fn dest_of(destinations: &[(usize, usize)], at: usize) -> Result<usize, ()> {
    destinations.iter().find(|(k, _)| *k == at).map(|d| d.1).ok_or(())
}

/// `read(asm, caller='', name='')`.
pub fn read(asm: &[char], caller: &[char], name: &[char]) -> Result<Option<Paths>, ()> {
    let Some((rows, destinations)) = graph(asm, &[])? else { return Ok(None) };
    let mut queue: VecDeque<(usize, i64)> = VecDeque::from([(0, -1)]);
    let mut seen: HashSet<(usize, i64)> = HashSet::new();
    let mut exits: BTreeMap<usize, BTreeSet<i64>> = BTreeMap::new();
    let mut branch_values: HashMap<usize, BTreeSet<i64>> = HashMap::new();
    while let Some((position, origin)) = queue.pop_front() {
        if !seen.insert((position, origin)) {
            continue;
        }
        if seen.len() > LIMIT || position >= rows.len() {
            return Ok(None);
        }
        let op = op_of(&rows[position])?;
        if op == "break" {
            continue;
        }
        if flow(&op) {
            let delayed = transfer(origin, &rows[position + 1], position + 1)?;
            if op == "jr" {
                exits.entry(position).or_default().insert(delayed);
            } else if inn(CALLS, &op) {
                queue.push_back((position + 2, -1));
            } else if op == "b" || op == "j" {
                queue.push_back((dest_of(&destinations, position)?, delayed));
            } else {
                branch_values.entry(position).or_default().insert(origin);
                queue.push_back((dest_of(&destinations, position)?, delayed));
                let likely = op.ends_with('l');
                queue.push_back((position + 2, if likely { origin } else { delayed }));
            }
        } else {
            queue.push_back((position + 1, transfer(origin, &rows[position], position)?));
        }
    }
    if exits.is_empty() {
        return Ok(None);
    }
    let mut guarded: Vec<Guarded> = vec![];
    let guard_re = fm(r"(bgtz|blez)\s+\$v0,\s*(\S+)", 0);
    for &(branch, target) in &destinations {
        let Some(m) = guard_re.match_at(&rows[branch], 0) else { continue };
        let values = branch_values.get(&branch);
        if target <= branch || values.map_or(true, |v| v.is_empty()) || values.unwrap().contains(&-1) {
            continue;
        }
        if transfer(branch as i64, &rows[branch + 1], branch + 1)? != branch as i64 {
            continue;
        }
        let mut position = target;
        let mut valid = false;
        for _ in 0..64 {
            if position >= rows.len() {
                break;
            }
            let op = op_of(&rows[position])?;
            if op == "jr" {
                valid = transfer(branch as i64, &rows[position + 1], position + 1)? == branch as i64;
                break;
            }
            if flow(&op) || op == "break" {
                break;
            }
            if transfer(branch as i64, &rows[position], position)? != branch as i64 {
                break;
            }
            position += 1;
        }
        if valid {
            let which = &rows[branch][m[2].unwrap()..m[3].unwrap()];
            guarded.push(Guarded { instruction: branch, condition: if st(which) == "bgtz" { "> 0" } else { "<= 0" }, exit: position });
        }
    }
    let truncated = exits.len() > 8 || exits.values().any(|v| v.len() > 8);
    let listed: Vec<Exit> = exits
        .iter()
        .map(|(&i, v)| Exit { instruction: i, definitions: v.iter().copied().take(8).collect(), ambiguous: v.len() > 1 })
        .take(8)
        .collect();
    guarded.truncate(4);
    let caller_uses = if !caller.is_empty() && !name.is_empty() { caller_use(caller, name)? } else { vec![] };
    Ok(Some(Paths { truncated, exits: listed, guarded_exits: guarded, caller_uses }))
}

/// `caller_use(asm, name)`: for each `jal name`, whether `$v0` is consumed, discarded or unknown (at most 8).
pub fn caller_use(asm: &[char], name: &[char]) -> Result<Vec<(usize, &'static str)>, ()> {
    let rows = instructions(asm);
    let call = rx(&[&cs(r"jal\s+"), &escape(name), &cs(r"\Z")], 0);
    let mut out = vec![];
    for (i, row) in rows.iter().enumerate() {
        if call.match_at(row, 0).is_none() {
            continue;
        }
        let mut status = "unknown";
        for at in (i + 2)..(i + 66).min(rows.len()) {
            let after = &rows[at];
            let op = op_of(after)?;
            let r = regs(after);
            if inn(CALLS, &op) {
                let slot: &[char] = if at + 1 < rows.len() { &rows[at + 1] } else { &[] };
                let parts = words(slot);
                let registers = regs(slot);
                let ok = parts.first().map_or(false, |p| inn(ALU, p) || inn(LOADS, p) || inn(STORES, p) || p == "nop" || p == "mtc1");
                if !ok {
                    break;
                }
                let reads: &[String] = if inn(ALU, &parts[0]) || inn(LOADS, &parts[0]) { registers.get(1..).unwrap_or(&[]) } else { &registers };
                status = if reads.iter().any(|x| x == "v0") { "consumed" } else { "discarded" };
                break;
            }
            if (inn(CONDITIONAL, &op) || inn(STORES, &op) || op == "mtc1") && r.iter().any(|x| x == "v0") {
                status = "consumed";
                break;
            }
            if inn(ALU, &op) || inn(LOADS, &op) {
                if r.iter().skip(1).any(|x| x == "v0") {
                    status = "consumed";
                    break;
                }
                if !r.is_empty() && r[0] == "v0" {
                    status = "discarded";
                    break;
                }
            } else if inn(JUMPS, &op) || inn(CONDITIONAL, &op) {
                break;
            } else if !(inn(STORES, &op) || op == "nop" || op == "mtc1") {
                break;
            }
        }
        out.push((i, status));
    }
    out.truncate(8);
    Ok(out)
}

/// `_reads(row)`: the registers an instruction reads, as the bounded readers here count them.
fn reads(row: &[char]) -> Result<BTreeSet<String>, ()> {
    let op = op_of(row)?;
    let r = regs(row);
    Ok(if inn(ALU, &op) || inn(LOADS, &op) || matches!(op.as_str(), "mfc1" | "cfc1" | "dmfc1") {
        r.into_iter().skip(1).collect()
    } else if inn(CALLS, &op) {
        if op == "jalr" { r.into_iter().collect() } else { BTreeSet::new() }
    } else if op == "jr" {
        r.into_iter().filter(|x| x != "ra").collect()
    } else {
        r.into_iter().collect()
    })
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
enum Origin {
    Entry,
    Unknown,
    Def(usize),
    Call(usize),
}

/// `contract(asm)`: `Some("void" | "value" | "tested")` or `None`.
pub fn contract(asm: &[char]) -> Result<Option<&'static str>, ()> {
    let Some((rows, destinations)) = graph(asm, &[])? else { return Ok(None) };
    let mut queue: VecDeque<(usize, Origin)> = VecDeque::from([(0, Origin::Entry)]);
    let mut seen: HashSet<(usize, Origin)> = HashSet::new();
    let mut exits: BTreeSet<Origin> = BTreeSet::new();
    let mut readers: HashMap<usize, BTreeSet<String>> = HashMap::new();
    // `step(origin, row, index)`: the origin after the row, noting the readers of a definition.
    fn step(readers: &mut HashMap<usize, BTreeSet<String>>, origin: Origin, row: &[char], index: usize) -> Result<Origin, ()> {
        let op = op_of(row)?;
        if let Origin::Def(d) = origin {
            if reads(row)?.contains("v0") {
                readers.entry(d).or_default().insert(op.clone());
            }
        }
        if inn(CALLS, &op) {
            return Ok(Origin::Call(index));
        }
        let basis = match origin {
            Origin::Def(d) => d as i64,
            _ => -2,
        };
        let changed = transfer(basis, row, index)?;
        Ok(if changed == -1 {
            Origin::Unknown
        } else if changed == -2 {
            origin
        } else if changed == basis && basis >= 0 {
            origin
        } else {
            Origin::Def(changed as usize)
        })
    }
    while let Some((position, origin)) = queue.pop_front() {
        if !seen.insert((position, origin)) {
            continue;
        }
        if seen.len() > LIMIT || position >= rows.len() {
            return Ok(None);
        }
        let op = op_of(&rows[position])?;
        if op == "break" {
            continue;
        }
        if flow(&op) {
            if let Origin::Def(d) = origin {
                if reads(&rows[position])?.contains("v0") {
                    readers.entry(d).or_default().insert(op.clone());
                }
            }
            let delayed = step(&mut readers, origin, &rows[position + 1], position + 1)?;
            if op == "jr" {
                exits.insert(delayed);
            } else if inn(CALLS, &op) {
                queue.push_back((position + 2, Origin::Call(position)));
            } else if op == "b" || op == "j" {
                queue.push_back((dest_of(&destinations, position)?, delayed));
            } else {
                queue.push_back((dest_of(&destinations, position)?, delayed));
                queue.push_back((position + 2, if op.ends_with('l') { origin } else { delayed }));
            }
        } else {
            let next = step(&mut readers, origin, &rows[position], position)?;
            queue.push_back((position + 1, next));
        }
    }
    if exits.is_empty() || exits.contains(&Origin::Unknown) {
        return Ok(None);
    }
    if exits.len() == 1 && exits.contains(&Origin::Entry) {
        return Ok(Some("void"));
    }
    if exits.contains(&Origin::Entry) {
        return Ok(None);
    }
    for o in &exits {
        if let Origin::Def(d) = o {
            if readers.get(d).map_or(true, |u| u.is_empty()) {
                return Ok(Some("value"));
            }
        }
    }
    let tested = exits.iter().any(|o| matches!(o, Origin::Def(_)));
    if tested
        && exits.iter().all(|o| match o {
            Origin::Def(d) => readers.get(d).map_or(true, |u| u.iter().all(|x| inn(CONDITIONAL, x))),
            _ => true,
        })
    {
        return Ok(Some("tested"));
    }
    Ok(None)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let sv = |v: &str| s(&cs(v));
    let pair = |k: &str, v: String| format!("[{},{}]", sv(k), v);
    match name {
        "mips_return_paths.switch_edges" => {
            // args: asm, the bytes `read_data` returns (`none` for None), big_endian
            let blob: Option<Vec<u8>> = if a[1] == "none" { None } else { Some(items(a[1]).iter().map(|x| x.parse().unwrap()).collect()) };
            let got = switch_edges(&text(a[0]), &|_, _| blob.clone(), boolean(a[2]));
            Some(match got {
                None => "none".into(),
                Some((jump, targets)) => format!("[[{},({})]]", jump, targets.iter().map(|t| t.to_string()).collect::<Vec<_>>().join(",")),
            })
        }
        "mips_return_paths.graph" => {
            // args: asm, indirect as [[jump,[targets]],...]
            let indirect: Vec<(usize, Vec<isize>)> = items(a[1])
                .iter()
                .map(|p| {
                    let kv = items(p);
                    (kv[0].parse().unwrap(), items(kv[1]).iter().map(|x| x.parse().unwrap()).collect())
                })
                .collect();
            Some(match graph(&text(a[0]), &indirect) {
                Err(()) => "ni".into(),
                Ok(None) => "none".into(),
                Ok(Some((rows, dest))) => format!(
                    "({},{})",
                    list(&rows, |r| s(r)),
                    list(&dest, |(k, v)| format!("[{k},{v}]"))
                ),
            })
        }
        "mips_return_paths.transfer" => Some(match transfer(a[0].parse().unwrap(), &text(a[1]), a[2].parse().unwrap()) {
            Ok(v) => i(v),
            Err(()) => "ni".into(),
        }),
        "mips_return_paths.read" => Some(match read(&text(a[0]), &text(a[1]), &text(a[2])) {
            Err(()) => "ni".into(),
            Ok(None) => "none".into(),
            Ok(Some(p)) => {
                let exits = list(&p.exits, |e| {
                    format!(
                        "[{},{},{}]",
                        pair("instruction", e.instruction.to_string()),
                        pair("definitions", list(&e.definitions, |d| d.to_string())),
                        pair("ambiguous", b(e.ambiguous))
                    )
                });
                let guarded = list(&p.guarded_exits, |g| {
                    format!(
                        "[{},{},{}]",
                        pair("instruction", g.instruction.to_string()),
                        pair("condition", sv(g.condition)),
                        pair("exit", g.exit.to_string())
                    )
                });
                let uses = list(&p.caller_uses, |(c, u)| format!("[{},{}]", pair("call", c.to_string()), pair("use", sv(u))));
                format!(
                    "[{},{},{},{},{},{},{}]",
                    pair("register", sv("v0")),
                    pair("bits", "32".into()),
                    pair("truncated", b(p.truncated)),
                    pair("exits", exits),
                    pair("guarded_exits", guarded),
                    pair("caller_uses", uses),
                    pair("note", sv("Reaching definitions and observed direct calls only; scratch results and indirect callers do not establish a defined C return on every path."))
                )
            }
        }),
        "mips_return_paths.caller_use" => Some(match caller_use(&text(a[0]), &text(a[1])) {
            Err(()) => "ni".into(),
            Ok(v) => list(&v, |(c, u)| format!("[{},{}]", pair("call", c.to_string()), pair("use", sv(u)))),
        }),
        "mips_return_paths.contract" => Some(match contract(&text(a[0])) {
            Err(()) => "ni".into(),
            Ok(None) => "none".into(),
            Ok(Some(v)) => sv(v),
        }),
        _ => None,
    }
}
