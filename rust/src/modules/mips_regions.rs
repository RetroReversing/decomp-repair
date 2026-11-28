//! mips_regions.py: target-text MIPS control-flow partitions and explicit within-block register dependencies.
use super::{cs, escape, rx};
use crate::scan::py_isspace;
use std::collections::{BTreeMap, BTreeSet, HashMap};

const CONDITIONAL: &str = "beq bne beqz bnez bgtz blez bltz bgez beql bnel beqzl bnezl bgtzl blezl bltzl bgezl bc1t bc1f bc1tl bc1fl";
const CALLS: [&str; 5] = ["jal", "jalr", "bal", "bgezal", "bltzal"];
const CALLS_LIKELY: [&str; 2] = ["bgezall", "bltzall"];
const JUMPS: [&str; 3] = ["b", "j", "jr"];
const LOADS: &str = "lb lbu lh lhu lw lwu ld lwc1 ldc1 lui li la";
const STORES: &str = "sb sh sw sd swc1 sdc1";
const ALU: &str = "move addu addiu add subu sub slt sltu slti sltiu and andi or ori xor xori nor sll sllv srl srlv sra srav dsll dsrl dsra mfhi mflo negu neg not";

fn is_cond(op: &str) -> bool {
    CONDITIONAL.split(' ').any(|x| x == op)
}
fn is_call(op: &str) -> bool {
    CALLS.contains(&op) || CALLS_LIKELY.contains(&op)
}
fn in_words(set: &str, op: &str) -> bool {
    set.split(' ').any(|x| x == op)
}

pub struct Regions {
    pub block_for: Vec<usize>,
    pub successors: Vec<(String, Vec<usize>)>,
    pub dependencies: Vec<(usize, usize, String)>,
}

fn strip(t: &[char]) -> &[char] {
    let a = t.iter().position(|&c| !py_isspace(c)).unwrap_or(t.len());
    let b = t.iter().rposition(|&c| !py_isspace(c)).map_or(a, |p| p + 1);
    &t[a..b]
}

/// `read(targets, *, symbol=None)`. `Ok(None)`: the reader declines. `Err(())`: Python reads the text its own way
/// (an operand with a non-ASCII digit, which `int` would accept): keep the Python.
pub fn read(targets: &[Vec<char>], symbol: Option<&[char]>) -> Result<Option<Regions>, ()> {
    let n = targets.len();
    if n == 0 || n > 8192 {
        return Ok(None);
    }
    let mut instructions: Vec<(String, Vec<char>)> = vec![];
    let mut leaders: BTreeSet<usize> = BTreeSet::from([0]);
    let mut transfers: HashMap<usize, (String, Option<usize>)> = HashMap::new();
    let mut delay: BTreeSet<usize> = BTreeSet::new();
    let strip_bytes = rx(&[&cs(r"\s+\[bytes [0-9a-fA-F]+\]$")], 0);
    let full_num = rx(&[&cs(r"(?:0x[0-9a-fA-F]+|\d+)\Z")], 0);
    let full_label = rx(&[&cs(r"\.L[0-9a-fA-F]+\Z")], 0);
    let symbol_re = symbol.filter(|s| !s.is_empty()).map(|s| rx(&[&escape(s), &cs(r"\+0x[0-9a-fA-F]+\Z")], 0));
    for (i, text) in targets.iter().enumerate() {
        let t = strip(text);
        if t.is_empty() {
            return Ok(None);
        }
        let end = t.iter().position(|&c| py_isspace(c)).unwrap_or(t.len());
        let op: String = t[..end].iter().collect();
        let args: Vec<char> = if end < t.len() {
            let a = end + t[end..].iter().position(|&c| !py_isspace(c)).unwrap();
            t[a..].to_vec()
        } else {
            vec![]
        };
        instructions.push((op.clone(), args.clone()));
        let known = is_cond(&op) || is_call(&op) || JUMPS.contains(&op.as_str());
        if ((op.starts_with('b') || op.starts_with('j')) && !known)
            || op.starts_with('.')
            || matches!(op.as_str(), "eret" | "deret" | "syscall" | "break" | "invalid" | "teq" | "tne" | "tge" | "tlt")
        {
            return Ok(None);
        }
        if !known {
            continue;
        }
        if i + 1 >= n || delay.contains(&i) {
            return Ok(None);
        }
        delay.insert(i + 1);
        if i + 2 < n {
            leaders.insert(i + 2);
        }
        let mut destination = None;
        if op != "jr" && !is_call(&op) {
            let mut a2 = vec![];
            let mut last = 0;
            for m in strip_bytes.find_all(&args) {
                a2.extend_from_slice(&args[last..m[0].unwrap()]);
                last = m[1].unwrap();
            }
            a2.extend_from_slice(&args[last..]);
            let tail = match a2.iter().rposition(|&c| c == ',') {
                Some(p) => &a2[p + 1..],
                None => &a2[..],
            };
            let operand = strip(tail);
            let hex = |s: &[char]| -> u128 { u128::from_str_radix(&s.iter().collect::<String>(), 16).unwrap_or(u128::MAX) };
            let address: u128;
            if full_num.match_at(operand, 0).is_some() {
                if operand.starts_with(&cs("0x")) {
                    address = hex(&operand[2..]);
                } else {
                    if operand.iter().any(|c| !c.is_ascii()) {
                        return Err(());
                    }
                    address = operand.iter().collect::<String>().parse::<u128>().unwrap_or(u128::MAX);
                }
            } else if full_label.match_at(operand, 0).is_some() {
                address = hex(&operand[2..]);
            } else if symbol_re.as_ref().is_some_and(|r| r.match_at(operand, 0).is_some()) {
                let p = operand.windows(3).rposition(|w| w == ['+', '0', 'x']).unwrap();
                address = hex(&operand[p + 3..]);
            } else {
                return Ok(None);
            }
            if address % 4 != 0 || address / 4 >= n as u128 {
                return Ok(None);
            }
            destination = Some((address / 4) as usize);
            leaders.insert((address / 4) as usize);
        }
        transfers.insert(i, (op, destination));
    }
    if leaders.intersection(&delay).next().is_some() {
        return Ok(None);
    }
    let starts: Vec<usize> = leaders.iter().copied().collect();
    let mut block_for = vec![];
    for (index, &start) in starts.iter().enumerate() {
        let end = if index + 1 < starts.len() { starts[index + 1] } else { n };
        block_for.extend(std::iter::repeat(start).take(end - start));
    }
    let mut successors = vec![];
    let mut dependencies = vec![];
    let reg = |a: &[char]| -> Vec<String> {
        let mut out = vec![];
        let mut i = 0;
        while i < a.len() {
            if a[i] == '$' {
                let mut j = i + 1;
                while j < a.len() && a[j].is_ascii_alphanumeric() {
                    j += 1;
                }
                if j > i + 1 {
                    out.push(a[i + 1..j].iter().collect());
                    i = j;
                    continue;
                }
            }
            i += 1;
        }
        out
    };
    for (index, &start) in starts.iter().enumerate() {
        let end = if index + 1 < starts.len() { starts[index + 1] } else { n };
        let transfer = if end >= 2 { transfers.get(&(end - 2)) } else { None };
        let mut out: Vec<usize> = vec![];
        if let Some((op, dest)) = transfer {
            if let Some(d) = dest {
                out.push(*d);
            }
            if (is_cond(op) || is_call(op)) && end < n {
                out.push(end);
            }
        } else if end < n {
            out.push(end);
        }
        let set: BTreeSet<usize> = out.into_iter().collect();
        successors.push((start.to_string(), set.into_iter().collect()));
        let mut definitions: BTreeMap<String, usize> = BTreeMap::new();
        for i in start..end {
            let (op, args) = &instructions[i];
            let regs = reg(args);
            if is_call(op) {
                definitions.clear();
                continue;
            }
            let (written, used): (Vec<String>, Vec<String>);
            if in_words(LOADS, op) || in_words(ALU, op) {
                if regs.is_empty() {
                    definitions.clear();
                    continue;
                }
                written = regs[..1].to_vec();
                used = regs[1..].to_vec();
            } else if in_words(STORES, op) || is_cond(op) || JUMPS.contains(&op.as_str()) {
                written = vec![];
                used = regs;
            } else if op == "nop" {
                continue;
            } else {
                definitions.clear();
                continue;
            }
            for r in used {
                if let Some(&d) = definitions.get(&r) {
                    dependencies.push((d, i, r));
                }
            }
            for r in written {
                if r != "zero" {
                    definitions.insert(r, i);
                }
            }
        }
    }
    Ok(Some(Regions { block_for, successors, dependencies }))
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "mips_regions.read" => {
            let targets: Vec<Vec<char>> = items(a[0]).iter().map(|t| text(t)).collect();
            let symbol = if a[1] == "none" { None } else { Some(text(a[1])) };
            Some(match read(&targets, symbol.as_deref()) {
                Err(()) => "ni".into(),
                Ok(None) => "none".into(),
                Ok(Some(r)) => {
                    // a dict travels as a list of [key, value] pairs (tests/module_diff.py)
                    let pair = |k: &str, v: String| format!("[{},{}]", s(&cs(k)), v);
                    let succ = list(&r.successors, |(k, v)| format!("[{},{}]", s(&cs(k)), list(v, |x| x.to_string())));
                    format!(
                        "[{},{},{}]",
                        pair("block_for", list(&r.block_for, |x| x.to_string())),
                        pair("successors", succ),
                        pair("dependencies", list(&r.dependencies, |(d, i, r)| tuple(&[d.to_string(), i.to_string(), s(&cs(r))])))
                    )
                }
            })
        }
        _ => None,
    }
}
