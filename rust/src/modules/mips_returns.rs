//! mips_returns.py: conservative straight-line MIPS result and stack delay-slot witnesses.
//! Hub-style API: `instructions(asm)`, `result(asm, caller, name)` and `stack_call_store(asm)`.
use super::mips_compare::{splitlines, strip};
use super::{cs, escape, rx};
use crate::pyre::Regex;
use std::sync::OnceLock;

const CONDITIONAL: &str = "beq bne beqz bnez bgtz blez bltz bgez beql bnel beqzl bnezl bgtzl blezl bltzl bgezl bc1t bc1f bc1tl bc1fl";
const CALLS: &str = "jal jalr bal bgezal bltzal bgezall bltzall";
const JUMPS: &str = "b j jr";
const LOADS: &str = "lb lbu lh lhu lw lwu ld lwc1 ldc1 lui li la";
const STORES: &str = "sb sh sw sd swc1 sdc1";
const ALU: &str = "move addu addiu add subu sub slt sltu slti sltiu and andi or ori xor xori nor sll sllv srl srlv sra srav dsll dsrl dsra mfhi mflo negu neg not";

fn inn(set: &str, op: &str) -> bool {
    set.split(' ').any(|x| x == op)
}

fn re_listing_line() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| rx(&[&cs(r"/\*\s*[0-9A-Fa-f]+\s+[0-9A-Fa-f]{8}\s+[0-9A-Fa-f]{8}\s*\*/")], 0))
}
fn re_registers() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| rx(&[&cs(r"\$(\w+)")], 0))
}
fn re_stack_store() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| rx(&[&cs(r"swc1\s+\$\w+,\s*(?:0x[0-9a-fA-F]+|\d+)\(\$sp\)\Z")], 0))
}
fn re_call_word() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| rx(&[&cs(r"(?:jal|jalr|bal)\b")], 0))
}

/// `str.split(None, 1)`: (first word, rest after the whitespace run); `None` for no word at all (Python's empty list).
fn split_first(t: &[char]) -> Option<(Vec<char>, Vec<char>)> {
    let t0 = t.iter().position(|&c| !crate::scan::py_isspace(c))?;
    let t = &t[t0..];
    let end = t.iter().position(|&c| crate::scan::py_isspace(c)).unwrap_or(t.len());
    let rest = if end < t.len() { t[end + t[end..].iter().position(|&c| !crate::scan::py_isspace(c)).unwrap_or(t.len() - end)..].to_vec() } else { vec![] };
    Some((t[..end].to_vec(), rest))
}

/// `instructions(asm)`: the instruction text of each spimdisasm line (`/* rom vram word */ text`), comments removed.
pub fn instructions(asm: &[char]) -> Vec<Vec<char>> {
    let mut out = vec![];
    for line in splitlines(asm) {
        if re_listing_line().search(&line, 0).is_none() {
            continue;
        }
        let after: &[char] = match line.windows(2).position(|w| w == ['*', '/']) {
            Some(p) => &line[p + 2..],
            None => &line,
        };
        let t = strip(after);
        let t = match t.iter().position(|&c| c == '#') {
            Some(p) => &t[..p],
            None => t,
        };
        out.push(strip(t).to_vec());
    }
    out
}

fn registers(args: &[char]) -> Vec<String> {
    re_registers().find_all(args).iter().map(|m| args[m[2].unwrap()..m[3].unwrap()].iter().collect()).collect()
}

/// The dict `result` returns: `{'bits': 32, 'register': 'v0', 'caller_consumes': ..., ['requires_caller': True]}`.
#[derive(Debug, PartialEq)]
pub struct Proof {
    pub caller_consumes: bool,
    /// present (True) only when the result comes from a load
    pub requires_caller: bool,
}

/// `result(asm, caller='', name='')`. `Ok(None)` is Python `None`; `Err(())` where Python raises (an empty instruction
/// row in the caller's scan window, `IndexError`): keep the Python.
pub fn result(asm: &[char], caller: &[char], name: &[char]) -> Result<Option<Proof>, ()> {
    let text = instructions(asm);
    if text.is_empty() || text.len() > 8192 {
        return Ok(None);
    }
    let mut last: Option<(usize, String, Vec<String>)> = None;
    let mut returns = 0;
    for (i, line) in text.iter().enumerate() {
        let (op, args) = match split_first(line) {
            None => return Ok(None),
            Some((o, a)) => (o.iter().collect::<String>(), a),
        };
        let regs = registers(&args);
        if inn(CONDITIONAL, &op) || op == "j" || op == "b" || op == "jalr" {
            return Ok(None);
        }
        if op == "jr" {
            if regs != ["ra"] || i != text.len() - 2 {
                return Ok(None);
            }
            returns += 1;
        }
        if inn(CALLS, &op) {
            last = None;
        } else if inn(ALU, &op) || inn(LOADS, &op) || matches!(op.as_str(), "mfc1" | "dmfc1" | "cfc1") {
            if !regs.is_empty() && regs[0] == "v0" {
                let previous: String = if i > 0 {
                    split_first(&text[i - 1]).map(|p| p.0.iter().collect()).ok_or(())?
                } else {
                    String::new()
                };
                last = if inn(CALLS, &previous) { None } else { Some((i, op.clone(), regs.clone())) };
            }
        } else if !(inn(STORES, &op) || matches!(op.as_str(), "jr" | "nop" | "mtc1" | "dmtc1" | "ctc1")) {
            last = None;
        }
    }
    let last = match last {
        Some(l) if returns == 1 => l,
        _ => return Ok(None),
    };
    let loaded = last.1 == "lw";
    if !loaded {
        if !matches!(last.1.as_str(), "move" | "addu" | "or") {
            return Ok(None);
        }
        let regs = &last.2;
        if regs.len() < 2 || matches!(regs[1].as_str(), "zero" | "ra" | "sp" | "v0") || (regs.len() == 3 && regs[2] != "zero") {
            return Ok(None);
        }
    }
    let mut consumed = false;
    if !caller.is_empty() && !name.is_empty() {
        let rows = instructions(caller);
        let call = rx(&[&cs(r"jal\s+"), &escape(name), &cs(r"\Z")], 0);
        for (i, line) in rows.iter().enumerate() {
            if call.match_at(line, 0).is_none() {
                continue;
            }
            let hi = (i + 10).min(rows.len());
            for use_ in rows.iter().take(hi).skip(i + 2) {
                let (op, rest) = split_first(use_).ok_or(())?;
                let op: String = op.iter().collect();
                let r = registers(&rest);
                if inn(CALLS, &op) || inn(CONDITIONAL, &op) || inn(JUMPS, &op) {
                    break;
                }
                if inn(ALU, &op) || inn(LOADS, &op) || op == "mfc1" {
                    if r.iter().skip(1).any(|x| x == "v0") {
                        consumed = true;
                        break;
                    }
                    if !r.is_empty() && r[0] == "v0" {
                        break;
                    }
                } else if inn(STORES, &op) || op == "mtc1" {
                    if r.iter().any(|x| x == "v0") {
                        consumed = true;
                        break;
                    }
                } else if op != "nop" {
                    break;
                }
            }
        }
    }
    Ok(Some(Proof { caller_consumes: consumed, requires_caller: loaded }))
}

/// `stack_call_store(asm)`: a call directly followed by `swc1 $f, N($sp)`.
pub fn stack_call_store(asm: &[char]) -> bool {
    let rows = instructions(asm);
    rows.windows(2).any(|w| re_call_word().match_at(&w[0], 0).is_some() && re_stack_store().match_at(&w[1], 0).is_some())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "mips_returns.instructions" => Some(list(&instructions(&text(a[0])), |v| s(v))),
        "mips_returns.result" => Some(match result(&text(a[0]), &text(a[1]), &text(a[2])) {
            Err(()) => "ni".into(),
            Ok(None) => "none".into(),
            Ok(Some(p)) => {
                let mut v = vec![
                    format!("[{},32]", s(&cs("bits"))),
                    format!("[{},{}]", s(&cs("register")), s(&cs("v0"))),
                    format!("[{},{}]", s(&cs("caller_consumes")), b(p.caller_consumes)),
                ];
                if p.requires_caller {
                    v.push(format!("[{},{}]", s(&cs("requires_caller")), b(true)));
                }
                format!("[{}]", v.join(","))
            }
        }),
        "mips_returns.stack_call_store" => Some(b(stack_call_store(&text(a[0])))),
        _ => None,
    }
}
