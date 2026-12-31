//! passthrough_argument_repairs.py: an argument the caller passed on untouched in its own register, which m2c doesn't see.
//! Ported: `variants` (every keyword), `entry_wrapper_applies`, `missing_entry_argument`, and the helpers they need
//! (`_incoming_calls`, `_entry_a0_reaches`, `_allows`, `_integer_parameter`). `shifted_call_variants` and its row-based
//! helpers stay in Python (no dispatch arm: the caller keeps the Python). `resolve` is a closure (the generator's
//! stand-in is `dict(table).get`); `indirect` is a table of `[row, [targets]]`. A Python exception is `ni`.
use super::csource::{blank, find, strip};
use super::integer_repair_support::{edit, integer, IDENT, NUMBER};
use super::integer_abi::scalar;
use super::m2cfix::split_top_level;
use super::mips_return_paths::graph;
use super::pattern_repairs::{close, close_paren, finditer, re, re_m};
use super::target_call_arity_repairs::instructions;
use super::{cs, escape};
use crate::pyre::Regex;
use crate::scan::py_isspace;
use std::collections::BTreeSet;

type Text = Vec<char>;
type Hit = Vec<Option<usize>>;
type R<T> = Result<T, ()>;
const FAMILY: &str = "passthrough_argument";
const ARGUMENTS: [&str; 4] = ["a0", "a1", "a2", "a3"];
pub const CALLER_SAVED: [&str; 14] = ["a0", "a1", "a2", "a3", "at", "v0", "v1", "ra", "t0", "t1", "t2", "t3", "t4", "t5"];
pub const CALLER_SAVED_MORE: [&str; 4] = ["t6", "t7", "t8", "t9"];
pub const NO_GPR_WRITE: [&str; 14] = ["nop", "sw", "sb", "sh", "sd", "swc1", "sdc1", "mult", "multu", "div", "divu", "mtlo", "mthi", "mtc1"];
const GPR_WRITE: &str = "addiu addi addu daddiu daddu subu add sub and andi or ori xor xori nor lui sll srl sra sllv srlv srav slt slti sltu sltiu mflo mfhi mfc1 lb lbu lh lhu lw lwu ld lwl lwr move li la neg negu";
const CONDITIONAL: &str = "beq bne beqz bnez bgtz blez bltz bgez beql bnel beqzl bnezl bgtzl blezl bltzl bgezl bc1t bc1f bc1tl bc1fl";
const CALLS: &str = "jal jalr bal bgezal bltzal bgezall bltzall";
const JUMPS: &str = "b j jr";
const LIMIT: usize = 4096;

fn txt(t: &[char]) -> String {
    t.iter().collect()
}

fn esc(t: &[char]) -> String {
    txt(&escape(t))
}

fn inn(set: &str, op: &str) -> bool {
    set.split(' ').any(|x| x == op)
}

fn gt(t: &[char], m: &Hit, k: usize) -> Option<Text> {
    match (m[2 * k], m[2 * k + 1]) {
        (Some(a), Some(b)) => Some(t[a..b].to_vec()),
        _ => None,
    }
}

fn words(t: &[char]) -> Vec<Text> {
    t.split(|&c| py_isspace(c)).filter(|w| !w.is_empty()).map(|w| w.to_vec()).collect()
}

fn pat(p: &str) -> String {
    p.replace("@I", IDENT).replace("@N", NUMBER)
}

fn full(p: &str) -> Regex {
    re(&format!("(?:{})\\Z", pat(p)))
}

fn contains(hay: &[char], needle: &str) -> bool {
    let n = cs(needle);
    hay.windows(n.len()).any(|w| w == n.as_slice())
}

/// `_transfer(registers, op, operands)`: origins of the argument registers through one instruction.
pub fn transfer(registers: &mut Vec<(String, usize)>, op: &str, operands: &[char]) -> bool {
    if NO_GPR_WRITE.contains(&op) {
        return true;
    }
    if !inn(GPR_WRITE, op) {
        return false;
    }
    let args: Vec<Text> = operands.split(|&c| c == ',').map(|a| strip(a).to_vec()).collect();
    if full(r"\$[a-z][a-z0-9]*").match_at(&args[0], 0).is_none() {
        return false;
    }
    let dest = txt(&args[0][1..]);
    let zero = cs("$zero");
    let source: Option<&Text> = if op == "move" && args.len() == 2 {
        Some(&args[1])
    } else if ["addu", "daddu", "or"].contains(&op) && args.len() == 3 && args[1..].contains(&zero) {
        Some(if args[1] == zero { &args[2] } else { &args[1] })
    } else if ["addiu", "ori", "sll"].contains(&op) && args.len() == 3 && (args[2] == cs("0") || args[2] == cs("0x0")) {
        Some(&args[1])
    } else {
        None
    };
    let origin = source.filter(|s| s.first() == Some(&'$')).and_then(|s| registers.iter().find(|(r, _)| *r == txt(&s[1..])).map(|(_, o)| *o));
    registers.retain(|(r, _)| *r != dest);
    if let Some(o) = origin {
        if dest != "zero" {
            registers.push((dest, o));
        }
    }
    true
}

fn reg_get(registers: &[(String, usize)], k: &str) -> Option<usize> {
    registers.iter().find(|(r, _)| r == k).map(|(_, o)| *o)
}

/// `_incoming_calls(asm)`: callee -> the argument slots that still hold the caller's own at its only call.
pub fn incoming_calls(asm: &[char]) -> Vec<(Text, BTreeSet<usize>)> {
    let ins = instructions(asm);
    let count = |a: &Text| ins.iter().filter(|(op, args)| op == "jal" && args == a).count();
    let mut registers: Vec<(String, usize)> = ARGUMENTS.iter().enumerate().map(|(i, r)| (r.to_string(), i)).collect();
    let mut result: Vec<(Text, BTreeSet<usize>)> = vec![];
    let mut pc = 0;
    let ident = full("@I");
    while pc < ins.len() {
        let (op, operands) = &ins[pc];
        pc += 1;
        if op != "jal" {
            if !transfer(&mut registers, op, operands) {
                break;
            }
            continue;
        }
        registers.retain(|(r, _)| r != "ra");
        if pc == ins.len() || !transfer(&mut registers, &ins[pc].0, &ins[pc].1) {
            break;
        }
        if ident.match_at(operands, 0).is_some() && count(operands) == 1 {
            let set: BTreeSet<usize> = ARGUMENTS.iter().enumerate().filter(|(i, r)| reg_get(&registers, r) == Some(*i)).map(|(i, _)| i).collect();
            match result.iter_mut().find(|(k, _)| k == operands) {
                Some(e) => e.1 = set,
                None => result.push((operands.clone(), set)),
            }
        }
        registers.retain(|(r, _)| !(CALLER_SAVED.contains(&r.as_str()) || CALLER_SAVED_MORE.contains(&r.as_str())));
        pc += 1;
    }
    result
}

pub type Indirect<'a> = &'a [(usize, Vec<isize>)];

/// `_entry_arguments_reach(asm, callee, slots, first_only=False, indirect=None, site=None)` with `site=None`.
fn entry_arguments_reach(asm: &[char], callee: &[char], slots: &[usize], indirect: Indirect) -> R<bool> {
    entry_arguments_reach_site(asm, callee, slots, indirect, None)
}

/// `_entry_arguments_reach(asm, callee, slots, indirect=indirect, site=site)` (`first_only=False`): `site` selects the
/// callee's n-th `jal`, so a callee called from several places is proved one call at a time.
pub fn entry_arguments_reach_site(asm: &[char], callee: &[char], slots: &[usize], indirect: Indirect, site: Option<usize>) -> R<bool> {
    entry_arguments_reach_opts(asm, callee, slots, false, indirect, site)
}

fn entry_arguments_reach_opts(
    asm: &[char],
    callee: &[char],
    slots: &[usize],
    first_only: bool,
    indirect: Indirect,
    site: Option<usize>,
) -> R<bool> {
    let ins = instructions(asm);
    let incoming = incoming_calls(asm);
    let known: BTreeSet<usize> = incoming.iter().find(|(k, _)| k == callee).map(|(_, s)| s.clone()).unwrap_or_default();
    let slot_set: BTreeSet<usize> = slots.iter().cloned().collect();
    if site.is_none() && slot_set.is_subset(&known) && !ins.iter().any(|(op, _)| inn(CONDITIONAL, op) || op == "b" || op == "j") {
        return Ok(true);
    }
    let Some((rows, destinations)) = graph(asm, indirect)? else { return Ok(false) };
    let callee_s = txt(callee);
    let sites: Vec<usize> = rows
        .iter()
        .enumerate()
        .filter(|(_, row)| {
            let w = words(row);
            w.len() == 2 && txt(&w[0]) == "jal" && txt(&w[1]) == callee_s
        })
        .map(|(i, _)| i)
        .collect();
    match site {
        Some(n) if n >= sites.len() => return Ok(false),
        None if sites.is_empty() || (!first_only && sites.len() != 1) => return Ok(false),
        _ => {}
    }
    let call = sites[site.unwrap_or(0)];
    let expected: Vec<(String, usize)> = slots.iter().map(|&s| (ARGUMENTS[s].to_string(), s)).collect();
    let preserves = |row: &Text| -> bool {
        let mut registers = expected.clone();
        let w = words(row);
        let op = txt(&w[0]);
        // `row.split(None, 1)`: the operands are the rest of the row after the first whitespace run
        let start = row.iter().position(|&c| !py_isspace(c)).unwrap_or(0);
        let after_op = start + w[0].len();
        let rest_start = row[after_op..].iter().position(|&c| !py_isspace(c)).map_or(row.len(), |p| after_op + p);
        let operands: Text = row[rest_start..].to_vec();
        transfer(&mut registers, &op, &operands) && expected.iter().all(|(r, o)| reg_get(&registers, r) == Some(*o))
    };
    let mut pending: Vec<(isize, bool)> = vec![(0, true)];
    let mut seen: BTreeSet<(isize, bool)> = BTreeSet::new();
    let mut reached = false;
    while let Some((pc, incoming_ok)) = pending.pop() {
        if pc < 0 {
            return Err(());
        }
        let pcu = pc as usize;
        if pcu >= rows.len() || seen.contains(&(pc, incoming_ok)) {
            continue;
        }
        seen.insert((pc, incoming_ok));
        if seen.len() > LIMIT {
            return Ok(false);
        }
        let op = txt(&words(&rows[pcu]).first().cloned().ok_or(())?);
        if inn(CALLS, &op) || inn(CONDITIONAL, &op) || inn(JUMPS, &op) {
            let next = rows.get(pcu + 1).ok_or(())?;
            let delayed = incoming_ok && preserves(next);
            if pcu == call {
                if !delayed {
                    return Ok(false);
                }
                reached = true;
            }
            if inn(CALLS, &op) {
                pending.push((pc + 2, false));
            } else if !indirect.is_empty() && indirect.iter().any(|(k, _)| *k == pcu) {
                for t in &indirect.iter().find(|(k, _)| *k == pcu).unwrap().1 {
                    pending.push((*t, delayed));
                }
            } else if let Some((_, d)) = destinations.iter().find(|(k, _)| *k == pcu) {
                pending.push((*d as isize, delayed));
                if inn(CONDITIONAL, &op) {
                    pending.push((pc + 2, if op.ends_with('l') { incoming_ok } else { delayed }));
                }
            }
        } else if op != "break" {
            pending.push((pc + 1, incoming_ok && preserves(&rows[pcu])));
        }
    }
    Ok(reached)
}

/// `_entry_a0_reaches(asm, callee, indirect=...)`.
pub fn entry_a0_reaches(asm: &[char], callee: &[char], indirect: Indirect) -> R<bool> {
    entry_arguments_reach(asm, callee, &[0], indirect)
}

fn integer_parameter(kind: &[char], context: &[char]) -> bool {
    match scalar(kind, context, Some(&cs("mips")), &[]) {
        Some((bits, _)) if bits <= 32 => true,
        _ => full(r"[\w\s]+\*+[\w\s*]*").match_at(kind, 0).is_some(),
    }
}

fn allows(callee: &[char], positions: &[usize], count: usize, incoming: &[(Text, BTreeSet<usize>)], header: &[char], callees: &[char]) -> bool {
    let slots = incoming.iter().find(|(k, _)| k == callee).map(|(_, s)| s.clone()).unwrap_or_default();
    // `incoming[callee]` raises KeyError for a callee not in it; callers check membership first
    if !positions.iter().all(|p| slots.contains(p)) {
        return false;
    }
    let evidence = blank(&[header, &['\n'][..], callees].concat());
    let r = re_m(&format!(r"^\s*(?:extern\s+)?[\w *]+[\s*]+{}\s*\(([^()]*)\)\s*[;{{]", esc(callee)));
    for d in finditer(&r, &evidence, 0, evidence.len()) {
        let params = strip(&gt(&evidence, &d, 1).unwrap()).to_vec();
        if !params.is_empty() && (params == cs("void") || contains(&params, "...") || split_top_level(&params).len() != count) {
            return false;
        }
    }
    true
}

/// `_next_argument(text, start)`.
fn next_argument(text: &[char], start: usize) -> usize {
    let mut depth = 0i64;
    for i in start..text.len() {
        let ch = text[i];
        depth += "([{".contains(ch) as i64 - ")]}".contains(ch) as i64;
        if depth == 0 && ch == ',' {
            return i + 1;
        }
    }
    text.len()
}

fn absolute(span: (usize, usize), offset: usize) -> usize {
    if offset < span.0 { offset } else { offset + (span.1 - span.0) }
}

fn lstrip_len(t: &[char]) -> usize {
    t.iter().take_while(|&&c| py_isspace(c)).count()
}

/// `variants(source, name, *, asm, arch, header, callees, require_evidence, selected_call, selected_slot, resolve, indirect)`.
#[allow(clippy::too_many_arguments)]
/// `unguarded`, without the children that pass a call an argument the target never sets (`call_slots::gains_fit`).
pub fn variants(
    source: &[char],
    name: &[char],
    asm: Option<&[char]>,
    arch: Option<&[char]>,
    header: &[char],
    callees: &[char],
    require_evidence: bool,
    selected_call: Option<&[char]>,
    selected_slot: usize,
    resolve: Option<&dyn Fn(&[char]) -> Option<i128>>,
    indirect: Indirect,
) -> R<Vec<(String, Text)>> {
    let mut out = unguarded(source, name, asm, arch, header, callees, require_evidence, selected_call, selected_slot, resolve, indirect)?;
    out.retain(|(_, child)| super::call_slots::gains_fit(source, child, name, asm.unwrap_or(&[])));
    Ok(out)
}

fn unguarded(
    source: &[char],
    name: &[char],
    asm: Option<&[char]>,
    arch: Option<&[char]>,
    header: &[char],
    callees: &[char],
    require_evidence: bool,
    selected_call: Option<&[char]>,
    selected_slot: usize,
    resolve: Option<&dyn Fn(&[char]) -> Option<i128>>,
    indirect: Indirect,
) -> R<Vec<(String, Text)>> {
    let none: Vec<(String, Text)> = vec![];
    let asm: &[char] = asm.unwrap_or(&[]);
    // The registers are MIPS's: for another processor nothing here can tell whether the target passes the argument, and a
    // guess is another program (`setCmdByte(0)` became `setCmdByte(self, 0)` on a GBA game).
    if arch.is_some_and(|a| a != &cs("mips")[..]) {
        return Ok(none);
    }
    let Some(span) = find(source, name) else { return Ok(none) };
    let clean = blank(source);
    let Some(opening) = (span.0..span.1.min(clean.len())).find(|&i| clean[i] == '{') else { return Ok(none) };
    let end = close(&clean, opening, '{', '}');
    let Some(end) = end.filter(|&e| e != 0) else { return Ok(none) };
    let signature = &clean[span.0..opening];
    let definition = re(&format!(r"\b{}\s*\(", esc(name))).search(signature, 0);
    let Some(definition) = definition else { return Ok(none) };
    let Some(closing) = close_paren(signature, definition[1].unwrap() - 1) else { return Ok(none) };
    let params: Vec<Text> = split_top_level(&signature[definition[1].unwrap()..closing - 1]).iter().map(|p| strip(p).to_vec()).collect();
    let tail_ident = re(&pat(r"@I\s*$"));
    let names: Vec<Option<Text>> = params
        .iter()
        .map(|p| tail_ident.search(p, 0).map(|m| strip(&p[m[0].unwrap()..m[1].unwrap()]).to_vec()))
        .collect();
    if names.is_empty() || (names.len() == 1 && names[0].as_deref() == Some(&cs("void")[..])) {
        return Ok(none);
    }
    let mut incoming: Option<Vec<(Text, BTreeSet<usize>)>> = None;
    if require_evidence {
        let context: Text = [header, &['\n'][..], source].concat();
        let kinds: Vec<Text> = names
            .iter()
            .zip(params.iter())
            .map(|(n, p)| match n {
                Some(n) => strip(&re(&format!(r"\b{}\s*$", esc(n))).search(p, 0).map_or(p.clone(), |m| p[..m[0].unwrap()].to_vec())).to_vec(),
                None => vec![],
            })
            .collect();
        let checked: &[Text] = if selected_call.is_some() { &kinds[..(selected_slot + 1).min(kinds.len())] } else { &kinds[..kinds.len().min(4)] };
        if arch != Some(&cs("mips")[..]) || !checked.iter().all(|k| integer_parameter(k, &context)) {
            return Ok(none);
        }
        incoming = Some(match selected_call {
            None => incoming_calls(asm),
            Some(call) => {
                let address = resolve.and_then(|r| r(call));
                let raw: Text = match address {
                    Some(a) => cs(&format!("func_{:08X}", a)),
                    None => call.to_vec(),
                };
                let proven = if selected_slot == 0 {
                    entry_a0_reaches(asm, call, indirect)? || (raw != call && entry_a0_reaches(asm, &raw, indirect)?)
                } else {
                    let roots = incoming_calls(asm);
                    let found = roots.iter().find(|(k, _)| k == call).or_else(|| roots.iter().find(|(k, _)| *k == raw));
                    found.is_some_and(|(_, s)| s.contains(&selected_slot))
                };
                if proven { vec![(call.to_vec(), [selected_slot].into_iter().collect())] } else { vec![] }
            }
        });
        if incoming.as_ref().unwrap().is_empty() {
            return Ok(none);
        }
    }
    let outside: Text = [&clean[..span.0], &clean[span.1..]].concat();
    let unproto_re = re_m(&pat(r"^[ \t]*(?:extern\s+)?[\w ]+?[\s*]+(@I)\s*\(\s*\)\s*;"));
    let unprototyped: Vec<Text> = finditer(&unproto_re, &outside, 0, outside.len()).iter().map(|m| gt(&outside, m, 1).unwrap()).collect();
    let proto_re = re_m(&pat(r"^[ \t]*(?:extern\s+)?[\w ]+?[\s*]+(@I)\s*\((?P<params>[^()]*)\)\s*;"));
    let params_idx = proto_re.names["params"];
    let mut prototypes: Vec<(Text, Hit)> = vec![];
    for m in finditer(&proto_re, &outside, 0, outside.len()) {
        let p = gt(&outside, &m, params_idx).unwrap();
        let sp = strip(&p);
        if sp.is_empty() || sp == cs("void") {
            continue;
        }
        let key = gt(&outside, &m, 1).unwrap();
        match prototypes.iter_mut().find(|(k, _)| *k == key) {
            Some(e) => e.1 = m,
            None => prototypes.push((key, m)),
        }
    }
    let body = &clean[opening..end];
    let call_re = re(&pat(r"\b(@I)\s*\("));
    let call_hits = finditer(&call_re, body, 0, body.len());
    let count_of = |n: &Text| call_hits.iter().filter(|m| gt(body, m, 1).unwrap() == *n).count();
    let mut result: Vec<(String, Text)> = vec![];
    for call in &call_hits {
        let cname = gt(body, call, 1).unwrap();
        let prototype: Option<&Hit> = if count_of(&cname) == 1 { prototypes.iter().find(|(k, _)| *k == cname).map(|(_, m)| m) } else { None };
        if !unprototyped.contains(&cname) && prototype.is_none() {
            continue;
        }
        let paren = opening + call[1].unwrap() - 1;
        let Some(closing) = close_paren(&clean, paren).filter(|&c| c != 0) else { continue };
        let inner = &clean[paren + 1..closing - 1];
        let args: Vec<Text> = if strip(inner).is_empty() { vec![] } else { split_top_level(inner).iter().map(|a| strip(a).to_vec()).collect() };
        if selected_call.is_some_and(|s| cname != s) {
            continue;
        }
        if let Some(inc) = &incoming {
            if !inc.iter().any(|(k, _)| *k == cname) || count_of(&cname) != 1 {
                continue;
            }
        }
        if args.len() >= 8 {
            continue;
        }
        let first4: Vec<&Option<Text>> = names.iter().take(4).collect();
        if selected_call.is_none()
            && args.is_empty()
            && unprototyped.contains(&cname)
            && first4.iter().filter(|n| n.as_ref().is_some_and(|x| !x.is_empty())).count() > 1
            && first4.iter().all(|n| n.is_some())
        {
            let mut text = source[..closing - 1].to_vec();
            let joined: Vec<String> = first4.iter().map(|n| txt(n.as_ref().unwrap())).collect();
            text.extend(joined.join(", ").chars());
            text.extend_from_slice(&source[closing - 1..]);
            let ok = match &incoming {
                None => true,
                Some(inc) => allows(&cname, &(0..first4.len()).collect::<Vec<_>>(), first4.len(), inc, header, callees),
            };
            if ok {
                result.push((FAMILY.to_string(), text));
            }
        }
        for (k, param) in names.iter().take(4).enumerate() {
            if selected_call.is_some() && k != selected_slot {
                continue;
            }
            let Some(param) = param else { continue };
            if k > args.len() || (k < args.len() && args[k] == *param) || args.contains(param) {
                continue;
            }
            if let Some(inc) = &incoming {
                if !allows(&cname, &[k], args.len() + 1, inc, header, callees) {
                    continue;
                }
            }
            let (insert, at): (Text, usize) = if k < args.len() {
                let mut spot = paren + 1;
                for _ in 0..k {
                    spot = next_argument(&clean, spot);
                }
                let mut ins = param.clone();
                ins.extend(cs(", "));
                (ins, spot + lstrip_len(&clean[spot..]))
            } else {
                let mut ins: Text = if args.is_empty() { vec![] } else { cs(", ") };
                ins.extend_from_slice(param);
                (ins, closing - 1)
            };
            let mut text: Text = source[..at].to_vec();
            text.extend_from_slice(&insert);
            text.extend_from_slice(&source[at..]);
            if let Some(pm) = prototype {
                let pstart = pm[2 * params_idx].unwrap();
                let pend = pm[2 * params_idx + 1].unwrap();
                let pparams = outside[pstart..pend].to_vec();
                let mut types = split_top_level(&pparams);
                if types.len() != args.len() || contains(&pparams, "...") {
                    continue;
                }
                let kind = strip(&re(&format!(r"\b{}\s*$", txt(param))).search(&params[k], 0).map_or(params[k].clone(), |m| params[k][..m[0].unwrap()].to_vec())).to_vec();
                types.insert(k, kind);
                let begin = absolute(span, pstart);
                let stop = absolute(span, pend);
                if stop > at {
                    continue;
                }
                let joined: Vec<String> = types.iter().map(|t| txt(strip(t))).collect();
                let mut t2: Text = text[..begin].to_vec();
                t2.extend(joined.join(", ").chars());
                t2.extend_from_slice(&text[stop..]);
                text = t2;
            }
            if !result.iter().any(|(_, t)| *t == text) {
                result.push((FAMILY.to_string(), text));
            }
        }
        if result.len() >= 6 {
            break;
        }
    }
    let _ = edit;
    Ok(result)
}

struct Entry {
    callee: Text,
    arguments: String,
    prototype: String,
    literals: Vec<(&'static str, i128)>,
    followup: Option<Text>,
    incoming: &'static str,
}

fn literal_argument(text: &[char]) -> R<i128> {
    let neg = text.first() == Some(&'-');
    let v = integer(if neg { &text[1..] } else { text }).ok_or(())?;
    Ok(if neg { -v } else { v })
}

const FRAME: &str = "addiu \\$sp, \\$sp, -(?P<frame>@N)\nsw \\$ra, (?P<save>@N)\\(\\$sp\\)\n";
const CALL: &str = "jal (?P<callee>@I)\n";
const RESTORE: &str = "\nlw \\$ra, (?P=save)\\(\\$sp\\)\njr \\$ra\naddiu \\$sp, \\$sp, (?P=frame)";

fn named(r: &Regex, t: &[char], m: &Hit, k: &str) -> Option<Text> {
    gt(t, m, r.names[k])
}

fn entry_wrapper(asm: &[char]) -> R<Option<Entry>> {
    if !contains(asm, "jal") {
        return Ok(None);
    }
    let lines: Vec<Text> = instructions(asm)
        .into_iter()
        .map(|(op, args)| {
            let mut l = cs(&op);
            l.push(' ');
            let w = words(&args);
            for (i, x) in w.iter().enumerate() {
                if i > 0 {
                    l.push(' ');
                }
                l.extend_from_slice(x);
            }
            while l.last().is_some_and(|&c| py_isspace(c)) {
                l.pop();
            }
            l
        })
        .collect();
    let mut text: Text = vec![];
    for (i, l) in lines.iter().enumerate() {
        if i > 0 {
            text.push('\n');
        }
        text.extend_from_slice(l);
    }
    let word = "s32|M2C_UNK";
    let global = full(&format!("lui \\$a1, %hi\\((?P<global>@I)\\)\nlw \\$a1, %lo\\((?P=global)\\)\\(\\$a1\\)\n{FRAME}{CALL}nop{RESTORE}"));
    if let Some(m) = global.match_at(&text, 0) {
        return Ok(Some(Entry { callee: named(&global, &text, &m, "callee").unwrap(), arguments: txt(&named(&global, &text, &m, "global").unwrap()), prototype: word.into(), literals: vec![], followup: None, incoming: "s32" }));
    }
    let literal = full(&format!("{FRAME}{CALL}(?:addiu \\$a1, \\$zero, (?P<literal>-?@N)|addu \\$a1, \\$zero, \\$zero|move \\$a1, \\$zero){RESTORE}"));
    if let Some(m) = literal.match_at(&text, 0) {
        let lit = literal_argument(&named(&literal, &text, &m, "literal").unwrap_or_else(|| cs("0")))?;
        return Ok(Some(Entry { callee: named(&literal, &text, &m, "callee").unwrap(), arguments: format!("(?P<value>-?{NUMBER})"), prototype: word.into(), literals: vec![("value", lit)], followup: None, incoming: "s32" }));
    }
    let address = full(&format!("{FRAME}lui \\$a1, %hi\\((?P<address>@I)\\)\n{CALL}addiu \\$a1, \\$a1, %lo\\((?P=address)\\)(?:\njal (?P<followup>@I)\nnop)?{RESTORE}"));
    if let Some(m) = address.match_at(&text, 0) {
        return Ok(Some(Entry {
            callee: named(&address, &text, &m, "callee").unwrap(),
            arguments: format!("&{}", txt(&named(&address, &text, &m, "address").unwrap())),
            prototype: r"M2C_UNK \*".into(),
            literals: vec![],
            followup: named(&address, &text, &m, "followup"),
            incoming: "s32",
        }));
    }
    let field = full(&format!("lui \\$v0, %hi\\((?P<base>@I)\\)\nlw \\$v0, %lo\\((?P=base)\\)\\(\\$v0\\)\n{FRAME}{CALL}lw \\$a1, (?P<offset>@N)?\\(\\$v0\\){RESTORE}"));
    if let Some(m) = field.match_at(&text, 0) {
        let base = txt(&named(&field, &text, &m, "base").unwrap());
        let offset = match named(&field, &text, &m, "offset") {
            Some(o) if !o.is_empty() => integer(&o).ok_or(())?,
            _ => 0,
        };
        let mut f = format!(r"M2C_FIELD\({base}, s32 \*, (?P<offset>{NUMBER})\)");
        if offset == 0 {
            f = format!(r"(?:{f}|\*{base})");
        }
        return Ok(Some(Entry { callee: named(&field, &text, &m, "callee").unwrap(), arguments: f, prototype: word.into(), literals: vec![("offset", offset)], followup: None, incoming: "s32" }));
    }
    let fill = full(&format!("{FRAME}(?:addu \\$a1, \\$zero, \\$zero|move \\$a1, \\$zero)\njal (?P<callee>memset)\naddiu \\$a2, \\$zero, (?P<size>@N){RESTORE}"));
    if let Some(m) = fill.match_at(&text, 0) {
        let size = integer(&named(&fill, &text, &m, "size").unwrap()).ok_or(())?;
        return Ok(Some(Entry {
            callee: named(&fill, &text, &m, "callee").unwrap(),
            arguments: format!(r"(?P<fill>{NUMBER}),\s*(?P<size>{NUMBER})"),
            prototype: format!(r"(?:{word}),\s*(?:{word})"),
            literals: vec![("fill", 0), ("size", size)],
            followup: None,
            incoming: "void *",
        }));
    }
    Ok(None)
}

/// `entry_wrapper_applies(asm)`.
pub fn entry_wrapper_applies(asm: &[char]) -> R<bool> {
    Ok(entry_wrapper(asm)?.is_some())
}

/// `missing_entry_argument(source, name, asm, header='')`.
pub fn missing_entry_argument(source: &[char], name: &[char], asm: &[char], header: &[char]) -> R<Option<Text>> {
    let Some(target) = entry_wrapper(asm)? else { return Ok(None) };
    let Some(span) = find(source, name) else { return Ok(None) };
    let clean = blank(source);
    let callee = txt(&target.callee);
    if re(&format!(r"\b{callee}\s*\(|(?m:^[ \t]*#\s*define\s+arg0\b)")).search(&blank(header), 0).is_some()
        || re(r"\barg0\b").search(&clean[span.0..span.1], 0).is_some()
    {
        return Ok(None);
    }
    let tail = match &target.followup {
        Some(f) => format!(r"\s*{}\(\);", txt(f)),
        None => String::new(),
    };
    let wr = re(&format!(
        r"(?:\s*void\s+{}\((?P<params>void)\)\s*{{\s*{callee}\((?P<args>{})\);{tail}\s*}}\s*)\Z",
        esc(name),
        target.arguments
    ));
    let region = &clean[span.0..span.1];
    let Some(w) = wr.match_at(region, 0) else { return Ok(None) };
    for (key, value) in &target.literals {
        let v = gt(region, &w, wr.names[*key]).unwrap_or_else(|| cs("0"));
        let v = if v.is_empty() { cs("0") } else { v };
        if literal_argument(&v)? != *value {
            return Ok(None);
        }
    }
    let decl = re_m(&format!(r"^[ \t]*M2C_UNK {callee}\((?P<argtype>{})\);[ \t]*/\* extern \*/[ \t]*$", target.prototype));
    let pre = &source[..span.0];
    let declarations = finditer(&decl, pre, 0, pre.len());
    let n_calls = finditer(&re(&format!(r"\b{callee}\s*\(")), &clean, 0, clean.len()).len();
    if declarations.len() != 1 || n_calls != 2 {
        return Ok(None);
    }
    let at = declarations[0][2 * decl.names["argtype"]].unwrap();
    let space = if target.incoming.ends_with('*') { "" } else { " " };
    let (p0, p1) = (w[2 * wr.names["params"]].unwrap(), w[2 * wr.names["params"] + 1].unwrap());
    let a0 = w[2 * wr.names["args"]].unwrap();
    Ok(Some(edit(
        source,
        &[
            (at, at, cs(&format!("{}, ", target.incoming))),
            (span.0 + p0, span.0 + p1, cs(&format!("{}{space}arg0", target.incoming))),
            (span.0 + a0, span.0 + a0, cs("arg0, ")),
        ],
    )))
}

fn fm_str(pattern: &str, s: &str) -> Option<Vec<Option<String>>> {
    let text = cs(s);
    let r = full(pattern);
    let m = r.match_at(&text, 0)?;
    let n = m.len() / 2;
    let mut out = Vec::with_capacity(n);
    for k in 0..n {
        out.push(m[2 * k].zip(m[2 * k + 1]).map(|(a, b)| txt(&text[a..b])));
    }
    Some(out)
}

fn float_wrapper_output(source: &[char], name: &[char], header: &[char], asm: &[char], rows: &[[String; 3]], changes: &[usize]) -> R<Option<Text>> {
    if changes.len() != 2 || changes[1] != changes[0] + 3 {
        return Ok(None);
    }
    let (first, last) = (changes[0], changes[1]);
    let (earlier, later) = (&rows[first], &rows[last]);
    if earlier[0] != "o" || later[0] != "o" || !earlier[2].is_empty() || !later[1].is_empty() || earlier[1] != later[2] {
        return Ok(None);
    }
    let Some(save) = fm_str(&format!(r"sw (\$s[0-7]), {NUMBER}\(\$sp\)"), &earlier[1]) else { return Ok(None) };
    let save_reg = save[1].as_deref().unwrap();
    if first < 4 || last + 6 >= rows.len() {
        return Ok(None);
    }
    let mut fp_args = vec![];
    for (arg, row_idx) in [(1, first - 4), (2, first - 2), (3, first + 1)] {
        let Some(fp) = fm_str(&format!(r"sdc1 (\$f\d+), {NUMBER}\(\$sp\)"), &rows[row_idx][1]) else { return Ok(None) };
        let fp_reg = fp[1].as_deref().unwrap();
        if rows[row_idx + 1][1] != format!("mtc1 $a{arg}, {fp_reg}") {
            return Ok(None);
        }
        fp_args.push(fp_reg.to_string());
    }
    if fm_str(&format!(r"sw \$ra, {NUMBER}\(\$sp\)"), &rows[last + 1][1]).is_none() {
        return Ok(None);
    }
    let Some(callee_m) = fm_str(&format!(r"jal ({IDENT})"), &rows[last + 2][1]) else { return Ok(None) };
    let callee = callee_m[1].as_deref().unwrap();
    if rows[last + 3][1] != format!("move {save_reg}, $a0") {
        return Ok(None);
    }
    let mut store_start = last + 4;
    if let Some(cm) = fm_str(&format!(r"lui (\$\w+), {NUMBER}"), &rows[store_start][1]) {
        let creg = esc(&cs(cm[1].as_deref().unwrap()));
        if store_start + 1 < rows.len() && fm_str(&format!(r"mtc1 {creg}, \$f\d+"), &rows[store_start + 1][1]).is_some() {
            store_start += 2;
        }
    }
    if store_start + 3 > rows.len() {
        return Ok(None);
    }
    let base_esc = esc(&cs(save_reg));
    let mut store_offsets = vec![];
    for (reg, row) in fp_args.iter().zip(&rows[store_start..store_start + 3]) {
        let pat = format!(r"swc1 {}, ({NUMBER})?\({base_esc}\)", esc(&cs(reg)));
        let Some(m) = fm_str(&pat, &row[1]) else { return Ok(None) };
        let off = integer(&cs(m[1].as_deref().unwrap_or("0"))).ok_or(())?;
        store_offsets.push(off);
    }
    let callee_c = cs(callee);
    let incoming = incoming_calls(asm);
    if !incoming.iter().any(|(k, _)| k == &callee_c) || !allows(&callee_c, &[0], 1, &incoming, header, &[]) {
        return Ok(None);
    }
    let Some(part) = super::integer_repair_support::view(source, name) else { return Ok(None) };
    let sig_re = re(&format!(
        r"\bvoid\s+{}\s*\(\s*void\s*\*\s*({IDENT}),\s*f32 ({IDENT}),\s*f32 ({IDENT}),\s*f32 ({IDENT})\)\s*$",
        esc(name)
    ));
    let Some(sig) = sig_re.search(&part.clean[..part.opening], 0) else { return Ok(None) };
    let ext_re = re_m(&format!(r"^\s*M2C_UNK {callee}\(\);\s*/\* extern \*/"));
    if ext_re.search(&source[..part.opening], 0).is_none() {
        return Ok(None);
    }
    let out_var = gt(&part.clean[..part.opening], &sig, 1).unwrap();
    let arg_vars = [
        gt(&part.clean[..part.opening], &sig, 2).unwrap(),
        gt(&part.clean[..part.opening], &sig, 3).unwrap(),
        gt(&part.clean[..part.opening], &sig, 4).unwrap(),
    ];
    let call_re = re_m(&format!(r"^[ \t]*{callee}\(()\);"));
    let sites = finditer(&call_re, &part.clean, part.opening + 1, part.end);
    if sites.len() != 1 || full(r"\s*").match_at(&part.clean[part.opening + 1..sites[0][0].unwrap()], 0).is_none() {
        return Ok(None);
    }
    let field_re = re_m(&format!(r"^\s*M2C_FIELD\({}, f32 \*, ({NUMBER})\) = ({IDENT});", esc(&out_var)));
    let tail = &part.clean[sites[0][1].unwrap()..part.end];
    let mut got = vec![];
    for m in finditer(&field_re, tail, 0, tail.len()) {
        let off = integer(&gt(tail, &m, 1).unwrap()).ok_or(())?;
        let var = gt(tail, &m, 2).unwrap();
        got.push((off, var));
    }
    let expected: Vec<(i128, Text)> = store_offsets.into_iter().zip(arg_vars).collect();
    if got != expected {
        return Ok(None);
    }
    let (a0, a1) = (sites[0][2].unwrap(), sites[0][3].unwrap());
    Ok(Some(edit(source, &[(a0, a1, out_var)])))
}

fn missing_caller_argument(source: &[char], name: &[char], header: &[char], asm: &[char], callee: &str, memory_wrapper: bool) -> R<Option<Text>> {
    let added = "__repair_incoming";
    let both: Text = source.iter().chain(header).copied().collect();
    if contains(&both, added)
        || re(&format!(r"\b{callee}\s*\(")).search(&blank(header), 0).is_some()
        || !entry_a0_reaches(asm, &cs(callee), &[])?
    {
        return Ok(None);
    }
    let Some(part) = super::integer_repair_support::view(source, name) else { return Ok(None) };
    let params = if memory_wrapper { r"M2C_UNK arg1, M2C_UNK arg2" } else { "void" };
    let sig_re = re(&format!(r"\b(?:void|s32|u32|M2C_UNK)\s+{}\s*\(({params})\)\s*$", esc(name)));
    let Some(sig) = sig_re.search(&part.clean[..part.opening], 0) else { return Ok(None) };
    let sites = super::integer_repair_support::calls(&part, &cs(callee));
    if sites.len() != 1 {
        return Ok(None);
    }
    let (start, end) = sites[0];
    let args = &part.clean[start..end];
    let count = split_top_level(args).len();
    if strip(args).is_empty() || !(1..=3).contains(&count) {
        return Ok(None);
    }
    if memory_wrapper {
        let close_at = (end..part.end).rev().find(|&p| part.clean[p] == '}');
        let Some(close_at) = close_at else { return Ok(None) };
        if txt(args) != "arg2, arg1" || txt(strip(&part.clean[part.opening + 1..close_at])) != format!("{callee}(arg2, arg1);") {
            return Ok(None);
        }
    }
    let proto_re = re_m(&format!(r"^[ \t]*(?:M2C_UNK|void|s32|u32)\s+{callee}\(([^()]+)\);[ \t]*/\* extern \*/"));
    let prototypes = finditer(&proto_re, source, 0, part.opening);
    if prototypes.len() != 1 {
        return Ok(None);
    }
    let types = strip(&source[prototypes[0][2].unwrap()..prototypes[0][3].unwrap()]);
    let types_s = txt(types);
    if types_s == "void" || types_s.contains("...") || split_top_level(types).len() != count {
        return Ok(None);
    }
    let (ctype, formal) = if memory_wrapper {
        ("void *", format!("void *{added}, {params}"))
    } else {
        ("s32", format!("s32 {added}"))
    };
    let (s0, s1) = (sig[2].unwrap(), sig[3].unwrap());
    let p0 = prototypes[0][2].unwrap();
    Ok(Some(edit(
        source,
        &[
            (s0, s1, cs(&formal)),
            (p0, p0, cs(&format!("{ctype}, "))),
            (start, start, cs(&format!("{added}, "))),
        ],
    )))
}

fn forward_stack_output(source: &[char], name: &[char], header: &[char], asm: &[char], callee: &str) -> R<Option<Text>> {
    if !entry_a0_reaches(asm, &cs(callee), &[])? {
        return Ok(None);
    }
    let Some(part) = super::integer_repair_support::view(source, name) else { return Ok(None) };
    if re(&format!(r"\b{callee}\s*\(")).search(&blank(header), 0).is_some() {
        return Ok(None);
    }
    let gpr_type = r"(?:[su]32\b|(?:void|f32|[su](?:8|16|32))\s*\*)";
    let sig_re = re(&format!(
        r"\bvoid\s+{}\s*\((void|({gpr_type})[ \t]*({IDENT})(?:\s*,\s*{gpr_type}[ \t]*{IDENT}){{0,3}})\)\s*$",
        esc(name)
    ));
    let sites = super::integer_repair_support::calls(&part, &cs(callee));
    let proto_re = re_m(&format!(r"^[ \t]*f32\s+{callee}\(((?:M2C_UNK|[su](?:16|32))\s*\*)\);[ \t]*/\* extern \*/[ \t]*$"));
    let prototypes = finditer(&proto_re, source, 0, part.opening);
    let Some(sig) = sig_re.search(&part.clean[..part.opening], 0) else { return Ok(None) };
    if sites.len() != 1 || prototypes.len() != 1 {
        return Ok(None);
    }
    let (start, end) = sites[0];
    let arg_str = txt(strip(&part.clean[start..end]));
    let Some(local_m) = fm_str(&format!(r"(?&)({IDENT})"), &arg_str) else { return Ok(None) };
    let local_name = local_m[1].as_deref().unwrap();
    let kind_raw = txt(&source[prototypes[0][2].unwrap()..prototypes[0][3].unwrap()]);
    let kind = kind_raw.trim_end_matches(|c: char| c == '*' || c == ' ').trim();
    if re_m(&format!(r"^\s*{kind}\s+{local_name}\s*;")).search(&part.clean[part.opening + 1..start], 0).is_none() {
        return Ok(None);
    }
    let sig_arg = gt(&part.clean[..part.opening], &sig, 3);
    let sig_kind = gt(&part.clean[..part.opening], &sig, 2);
    let arg = sig_arg.as_ref().map(|t| txt(t)).unwrap_or_else(|| "__repair_incoming".to_string());
    let mut changes = vec![(start, start, cs(&format!("{arg}, ")))];
    if sig_arg.is_none() {
        let both: Text = part.clean.iter().chain(header).copied().collect();
        if re(&format!(r"\b{arg}\b")).search(&both, 0).is_some()
            || re(&format!(r"\b{}\s*\(", esc(name))).search(&blank(header), 0).is_some()
        {
            return Ok(None);
        }
        changes.push((sig[2].unwrap(), sig[3].unwrap(), cs(&format!("s32 {arg}"))));
    }
    let pos = prototypes[0][2].unwrap();
    let arg_type = sig_kind.map(|t| txt(&t)).unwrap_or_else(|| "s32".to_string());
    let mut all = vec![(pos, pos, cs(&format!("{arg_type}, ")))];
    all.extend(changes);
    Ok(Some(edit(source, &all)))
}

fn shifted_memory_wrapper(source: &[char], name: &[char], header: &[char], asm: &[char], rows: &[[String; 3]], changes: &[usize]) -> R<Option<Text>> {
    if changes != [2, 3, 5] || rows.len() != 9 || rows[4][1] != "jal memset" || rows[4][2] != "jal memset" {
        return Ok(None);
    }
    if (rows[2][1].as_str(), rows[2][2].as_str()) != ("move $v0, $a1", "move $v0, $a0")
        || (rows[3][1].as_str(), rows[3][2].as_str()) != ("move $a1, $a2", "move $a0, $a1")
        || (rows[5][1].as_str(), rows[5][2].as_str()) != ("move $a2, $v0", "move $a1, $v0")
    {
        return Ok(None);
    }
    missing_caller_argument(source, name, header, asm, "memset", true)
}

fn relocated_shift_count(rows: &[[String; 3]], changes: &[usize]) -> Option<usize> {
    let arg_pat = r"(lw|lhu|lb|lbu|andi|addiu|move|lui) \$a([0-3]), (.+)";
    let sym_re = re(&format!(r"%lo\(({IDENT}(?: [+-] {NUMBER})?)\)"));
    let mut relocations = 0usize;
    for &i in changes {
        let (Some(want), Some(have)) = (fm_str(arg_pat, &rows[i][1]), fm_str(arg_pat, &rows[i][2])) else { return None };
        let w_op = want[1].as_deref().unwrap();
        let h_op = have[1].as_deref().unwrap();
        let w_reg: usize = want[2].as_deref().unwrap().parse().ok()?;
        let h_reg: usize = have[2].as_deref().unwrap().parse().ok()?;
        let w_val = want[3].as_deref().unwrap();
        let h_val = have[3].as_deref().unwrap();
        if w_reg != h_reg + 1 || w_op != h_op {
            return None;
        }
        let w_val_c = cs(w_val);
        let sym = sym_re.search(&w_val_c, 0).and_then(|m| gt(&w_val_c, &m, 1)).map(|t| txt(&t));
        let paired = sym.as_ref().is_some_and(|s| {
            i > 0
                && changes.contains(&(i - 1))
                && rows[i - 1][1] == format!("lui $a{w_reg}, %hi({s})")
                && rows[i - 1][2] == format!("lui $a{h_reg}, %hi({s})")
        });
        if !paired && w_val == h_val {
            continue;
        }
        if !paired {
            return None;
        }
        let s = sym.unwrap();
        let ok = match w_op {
            "addiu" => w_val == format!("$a{w_reg}, %lo({s})") && h_val == format!("$a{h_reg}, %lo({s})"),
            "lw" => w_val == format!("%lo({s})($a{w_reg})") && h_val == format!("%lo({s})($a{h_reg})"),
            _ => false,
        };
        if !ok {
            return None;
        }
        relocations += 1;
    }
    (changes.len() - relocations <= 3).then_some(relocations)
}

fn repeated_first_call(
    source: &[char],
    name: &[char],
    header: &[char],
    asm: &[char],
    callee: &str,
    rows: &[[String; 3]],
    changes: &[usize],
    call_idx: usize,
) -> R<Option<Text>> {
    if changes.len() != 1 || rows[..call_idx].iter().any(|r| r[1] == format!("jal {callee}")) {
        return Ok(None);
    }
    let (_, target, candidate) = (&rows[changes[0]][0], &rows[changes[0]][1], &rows[changes[0]][2]);
    let Some(lit) = fm_str(&format!(r"addiu \$a1, \$zero, ({NUMBER})"), target) else { return Ok(None) };
    let lit_s = lit[1].as_deref().unwrap();
    if *candidate != format!("addiu $a0, $zero, {lit_s}")
        || re(&format!(r"\b{callee}\s*\(")).search(&blank(header), 0).is_some()
        || !entry_arguments_reach_opts(asm, &cs(callee), &[0], true, &[], None)?
    {
        return Ok(None);
    }
    let Some(part) = super::integer_repair_support::view(source, name) else { return Ok(None) };
    if re_m(&format!(r"^\s*(?:M2C_UNK|s32|u32)\s+{callee}\(\);[ \t]*/\* extern \*/")).search(&source[..part.opening], 0).is_none() {
        return Ok(None);
    }
    let sig_re = re(&format!(r"\b(?:s32|u32|void|M2C_UNK)\s+{}\s*\(\s*(?:s32|u32|M2C_UNK)\s+({IDENT})\)\s*$", esc(name)));
    let Some(sig) = sig_re.search(&part.clean[..part.opening], 0) else { return Ok(None) };
    let sites = super::integer_repair_support::calls(&part, &cs(callee));
    if sites.len() < 2 {
        return Ok(None);
    }
    let first = strip(&part.clean[sites[0].0..sites[0].1]);
    if full(NUMBER).match_at(first, 0).is_none() || integer(first).ok_or(())? != integer(&cs(lit_s)).ok_or(())? {
        return Ok(None);
    }
    let caller = gt(&part.clean[..part.opening], &sig, 1).unwrap();
    for &(s, e) in &sites[1..] {
        let args = split_top_level(&part.clean[s..e]);
        if args.len() != 2 || strip(&args[0]) != caller.as_slice() {
            return Ok(None);
        }
    }
    let mut ins = caller;
    ins.extend(", ".chars());
    Ok(Some(edit(source, &[(sites[0].0, sites[0].0, ins)])))
}

fn place_halfword_update(
    source: &[char],
    name: &[char],
    header: &[char],
    asm: &[char],
    callee: &str,
    offset: i128,
    condition: &str,
    limit: i128,
    delta: i128,
    subtract: bool,
) -> R<Option<Text>> {
    let Some(part) = super::integer_repair_support::view(source, name) else { return Ok(None) };
    let Some(closing) = close(&part.clean, part.opening, '{', '}') else { return Ok(None) };
    let masked = format!(r"\2\s*&\s*({NUMBER})");
    let arg = if subtract { format!(r"\(\s*{masked}\s*\)\s*-\s*1") } else { masked };
    let body_pat = format!(
        r"\s*u16\s+({IDENT});\s*u16\s+({IDENT});\s*(.+?)(if\s*\(\s*\1\s*{condition}\s*({NUMBER})\s*\)\s*\{{)(\n[ \t]+)(M2C_FIELD\([^;\n]+,\s*u16\s*\*,\s*({NUMBER})\))\s*=\s*\2;\s*{callee}\(\s*{arg}\s*\);\s*\}}\s*return\s+0;\s*"
    );
    let body_re = super::rx(&[&cs(&format!(r"(?:{body_pat})\Z"))], crate::pyre::DOTALL);
    let inner = &part.clean[part.opening + 1..closing - 1];
    let Some(body) = body_re.match_at(inner, 0) else { return Ok(None) };
    let old = gt(inner, &body, 1).unwrap();
    let updated = gt(inner, &body, 2).unwrap();
    let setup_t = gt(inner, &body, 3).unwrap();
    let lim_t = gt(inner, &body, 5).unwrap();
    let indent_t = gt(inner, &body, 6).unwrap();
    let field_t = gt(inner, &body, 7).unwrap();
    let off_t = gt(inner, &body, 8).unwrap();
    let mask_t = gt(inner, &body, 9).unwrap();
    if old == updated
        || integer(&off_t).ok_or(())? != offset
        || integer(&lim_t).ok_or(())? != limit
        || integer(&mask_t).ok_or(())? != 0xFFFF
    {
        return Ok(None);
    }
    let op_s = if delta > 0 { r"\+" } else { "-" };
    let update_pat = format!(r"{}\s*=\s*{}\s*{op_s}\s*1;", esc(&updated), esc(&old));
    let load_pat = format!(r"{}\s*=\s*{};", esc(&old), esc(&field_t));
    let setup_re = full(&format!(r"(?:({update_pat})\s*{load_pat}|{load_pat}\s*({update_pat}))\s*"));
    let Some(setup) = setup_re.match_at(&setup_t, 0) else { return Ok(None) };
    let (u0, u1) = if let (Some(a), Some(b)) = (setup[2], setup[3]) {
        (a, b)
    } else {
        (setup[4].unwrap(), setup[5].unwrap())
    };
    let beginning = part.opening + 1;
    let setup_start = body[6].unwrap();
    let update_start = beginning + setup_start + u0;
    let update_end = beginning + setup_start + u1;
    let guard_end = beginning + body[9].unwrap();
    let line_start = source[beginning..update_start].iter().rposition(|&c| c == '\n').map_or(beginning, |p| beginning + p + 1);
    let line_end = source[update_end..guard_end].iter().position(|&c| c == '\n').map(|p| update_end + p);
    let remove = match line_end {
        Some(le) if strip(&source[line_start..update_start]).is_empty() && strip(&source[update_end..le]).is_empty() => (line_start, le + 1),
        _ => (update_start, update_end),
    };
    let mut inserted = indent_t;
    inserted.extend_from_slice(&source[update_start..update_end]);
    let moved = edit(source, &[(remove.0, remove.1, vec![]), (guard_end, guard_end, inserted)]);
    missing_caller_argument(&moved, name, header, asm, callee, false)
}

fn conditional_halfword_update(source: &[char], name: &[char], header: &[char], asm: &[char], rows: &[[String; 3]]) -> R<Option<Text>> {
    let mut shifted: BTreeSet<String> = BTreeSet::new();
    for i in 0..rows.len().saturating_sub(1) {
        if rows[i][0] == " " && rows[i][1] == rows[i][2] && rows[i][1].starts_with("jal ") {
            let (m, ts, cs_row) = (&rows[i + 1][0], &rows[i + 1][1], &rows[i + 1][2]);
            if m != " "
                && (ts.starts_with("andi $a1, $a1, ") || ts.starts_with("addiu $a1, $a1, "))
                && *cs_row == ts.replace("$a1", "$a0")
            {
                shifted.insert(rows[i][1].strip_prefix("jal ").unwrap().to_string());
            }
        }
    }
    if shifted.is_empty() {
        return Ok(None);
    }
    let Some((ins, destinations)) = graph(asm, &[])? else { return Ok(None) };
    let hw_pat = format!(
        r"lhu \$a1, ({NUMBER})\((\$\w+)\)\n(?:sltiu (\$\w+), \$a1, ({NUMBER})\n)?(beqz|bnez) (\$\w+), \S+\naddiu \$a1, \$a1, (-?{NUMBER})\nsh \$a1, \1\(\2\)\n(?:(andi \$a1, \$a1, {NUMBER})\n)?jal ({IDENT})\n((?:andi|addiu) \$a1, \$a1, -?{NUMBER})"
    );
    let mut dest_vals: BTreeSet<usize> = BTreeSet::new();
    for &(_, d) in &destinations {
        dest_vals.insert(d);
    }
    for &(branch, exit_at) in &destinations {
        let has_limit = branch > 0 && txt(&ins[branch - 1]).starts_with("sltiu ");
        let start_i = branch as isize - 1 - isize::from(has_limit);
        if start_i < 0 {
            continue;
        }
        let start = start_i as usize;
        let exit_u = exit_at;
        if !(6..=8).contains(&(exit_u as isize - start as isize)) || exit_u > ins.len() {
            continue;
        }
        let block: String = ins[start..exit_u]
            .iter()
            .map(|line| words(line).into_iter().map(|w| txt(&w)).collect::<Vec<_>>().join(" "))
            .collect::<Vec<_>>()
            .join("\n");
        let Some(target) = fm_str(&hw_pat, &block) else { continue };
        let callee = target[9].as_deref().unwrap();
        if !shifted.contains(callee) {
            continue;
        }
        let base = target[2].as_deref().unwrap();
        let test = target[3].as_deref();
        let tested = target[6].as_deref().unwrap();
        if tested != test.unwrap_or("$a1") || base == "$a1" {
            continue;
        }
        if test.is_some_and(|t| t == "$zero" || t == "$a1" || t == base)
            || dest_vals.iter().any(|&d| start < d && d < exit_at)
        {
            continue;
        }
        let slot_s = target[10].as_deref().unwrap();
        let slot_value = literal_argument(&cs(slot_s.rsplit(' ').next().unwrap()))?;
        let mask = target[8].as_deref();
        if let Some(m) = mask {
            if integer(&cs(m.rsplit(' ').next().unwrap())).ok_or(())? != 0xFFFF || !slot_s.starts_with("addiu ") {
                continue;
            }
        } else if !slot_s.starts_with("andi ") || slot_value != 0xFFFF {
            continue;
        }
        let delta = literal_argument(&cs(target[7].as_deref().unwrap()))?;
        if delta.abs() != 1 || (mask.is_some() && slot_value != -1) {
            continue;
        }
        let br = target[5].as_deref().unwrap();
        let limit_s = target[4].as_deref();
        let condition = if limit_s.is_none() {
            if br == "beqz" { "!=" } else { "==" }
        } else if br == "beqz" {
            "<"
        } else {
            ">="
        };
        let off = integer(&cs(target[1].as_deref().unwrap())).ok_or(())?;
        let lim = integer(&cs(limit_s.unwrap_or("0"))).ok_or(())?;
        if let Some(cand) = place_halfword_update(source, name, header, asm, callee, off, condition, lim, delta, mask.is_some())? {
            return Ok(Some(cand));
        }
    }
    Ok(None)
}

fn pointer_call_reuse(source: &[char], name: &[char], header: &[char], asm: &[char], rows: &[[String; 3]], i: usize, callee: &str) -> R<Option<Text>> {
    if i < 4 || i + 4 >= rows.len() || rows[i - 1][1] != rows[i + 1][1] || rows[i + 1][1] != "nop" {
        return Ok(None);
    }
    let Some(load) = fm_str(&format!(r"lw \$a1, ({NUMBER})\((\$\w+)\)"), &rows[i - 3][1]) else { return Ok(None) };
    let Some(before) = fm_str(r"beqz \$a1, (\S+)", &rows[i - 2][1]) else { return Ok(None) };
    let Some(after) = fm_str(r"beqz \$a1, (\S+)", &rows[i + 3][1]) else { return Ok(None) };
    if before[1] != after[1]
        || rows[i - 3][2] != rows[i - 3][1].replacen("$a1,", "$a0,", 1)
        || rows[i - 2][2] != format!("beqz $a0, {}", before[1].as_deref().unwrap())
        || (rows[i + 2][1].as_str(), rows[i + 2][2].as_str()) != ("move $a1, $v0", "move $v1, $v0")
        || rows[i + 3][2] != format!("beqz $v1, {}", after[1].as_deref().unwrap())
    {
        return Ok(None);
    }
    let load_base = esc(&cs(load[2].as_deref().unwrap()));
    let Some(outer) = fm_str(&format!(r"lw {load_base}, ({NUMBER})\(\$s[0-7]\)"), &rows[i - 4][1]) else { return Ok(None) };
    let use_pat = format!(r"lw \$\w+, ({NUMBER})\(\$a1\)");
    let mut uses = vec![];
    let mut any_use_match = false;
    for row in &rows[i + 4..] {
        if let Some(u) = fm_str(&use_pat, &row[1]) {
            if row[2] == row[1].replace("($a1)", "($v1)") {
                any_use_match = true;
            }
            uses.push(integer(&cs(u[1].as_deref().unwrap())).ok_or(())?);
        }
    }
    if !any_use_match
        || !entry_a0_reaches(asm, &cs(callee), &[])?
        || re(&format!(r"\b{callee}\s*\(")).search(&blank(header), 0).is_some()
    {
        return Ok(None);
    }
    let Some(part) = super::integer_repair_support::view(source, name) else { return Ok(None) };
    let proto_re = re_m(&format!(r"^[ \t]*void\s*\*\s*{callee}\((s32|)\);([ \t]*/\* extern \*/)?"));
    let Some(proto) = proto_re.search(&source[..part.opening], 0) else { return Ok(None) };
    let proto_params = gt(&source[..part.opening], &proto, 1).unwrap();
    let proto_marker = gt(&source[..part.opening], &proto, 2);
    if !proto_params.is_empty() && proto_marker.is_none() {
        return Ok(None);
    }
    let sig_re = re(&format!(r"\bvoid\s+{}\(\s*void\s*\*\s*({IDENT})\s*\)\s*$", esc(name)));
    let Some(sig) = sig_re.search(&part.clean[..part.opening], 0) else { return Ok(None) };
    let incoming = txt(&gt(&part.clean[..part.opening], &sig, 1).unwrap());
    let lac_re = re(&format!(
        r"\s*(s32)\s+({IDENT});\n([ \t]*void\s*\*\s*({IDENT})\s*;[ \t]*\n)\s*\2\s*=\s*M2C_FIELD\(M2C_FIELD\({incoming},\s*void\s*\*\*,\s*({NUMBER})\),\s*(s32\s*\*),\s*({NUMBER})\);\s*if\s*\(\s*\2\s*!=\s*0\s*\)\s*\{{\s*(\4)\s*=\s*{callee}\(\s*(\2)\s*\);\s*if\s*\(\s*\4\s*!=\s*(?:NULL|0)\s*\)\s*\{{"
    ));
    let Some(site) = lac_re.match_at(part.body(), 0) else { return Ok(None) };
    let item = gt(part.body(), &site, 2).unwrap();
    let returned = gt(part.body(), &site, 4).unwrap();
    let outer_v = integer(&gt(part.body(), &site, 5).unwrap()).ok_or(())?;
    let inner_v = integer(&gt(part.body(), &site, 7).unwrap()).ok_or(())?;
    if item == returned
        || outer_v != integer(&cs(outer[1].as_deref().unwrap())).ok_or(())?
        || inner_v != integer(&cs(load[1].as_deref().unwrap())).ok_or(())?
        || super::integer_repair_support::calls(&part, &cs(callee)).len() != 1
    {
        return Ok(None);
    }
    let start = part.opening + 1;
    let tail_start = start + site[19].unwrap();
    let tail = &part.clean[tail_start..part.end];
    let field_re = re(&format!(r"M2C_FIELD\({},\s*void\s*\*\*,\s*({NUMBER})\)", esc(&returned)));
    let field_hits = finditer(&field_re, tail, 0, tail.len());
    let ref_re = re(&format!(r"\b{}\b", esc(&returned)));
    let references = finditer(&ref_re, tail, 0, tail.len());
    if field_hits.is_empty()
        || references.len() != field_hits.len() + 1
        || re(&format!(r"\b{}\b", esc(&item))).search(tail, 0).is_some()
    {
        return Ok(None);
    }
    let use_set: BTreeSet<i128> = uses.into_iter().collect();
    for m in &field_hits {
        let f = integer(&gt(tail, m, 1).unwrap()).ok_or(())?;
        if !use_set.contains(&f) {
            return Ok(None);
        }
    }
    let mut changes = vec![
        (start + site[2].unwrap(), start + site[3].unwrap(), cs("void *")),
        (start + site[6].unwrap(), start + site[7].unwrap(), vec![]),
        (start + site[12].unwrap(), start + site[13].unwrap(), cs("void **")),
        (start + site[16].unwrap(), start + site[17].unwrap(), item.clone()),
        (start + site[18].unwrap(), start + site[19].unwrap(), cs(&format!("{incoming}, {}", txt(&item)))),
    ];
    for m in references {
        changes.push((tail_start + m[0].unwrap(), tail_start + m[1].unwrap(), item.clone()));
    }
    if !proto_params.is_empty() {
        changes.push((proto[2].unwrap(), proto[3].unwrap(), cs("void *, void *")));
    }
    Ok(Some(edit(source, &changes)))
}

fn shifted_float_literal(source: &[char], name: &[char], header: &[char], asm: &[char], rows: &[[String; 3]], changes: &[usize]) -> R<Vec<(String, Text)>> {
    if changes.len() != 1 {
        return Ok(vec![]);
    }
    let start = changes[0];
    let (target, current) = (&rows[start][1], &rows[start][2]);
    let Some(val) = fm_str(&format!(r"lui \$a2, ({NUMBER})"), target) else { return Ok(vec![]) };
    let val_s = val[1].as_deref().unwrap();
    if *current != format!("lui $a1, {val_s}") {
        return Ok(vec![]);
    }
    let bits = integer(&cs(val_s)).ok_or(())?;
    if bits < 0 {
        return Ok(vec![]);
    }
    let Some(literal) = super::float_bit_argument_repairs::float_text((bits as u128) << 16) else { return Ok(vec![]) };
    for row in &rows[(start + 1).min(rows.len())..(start + 7).min(rows.len())] {
        if row[0] != " " || row[1] != row[2] {
            return Ok(vec![]);
        }
        if let Some(callee) = fm_str(&format!(r"jal ({IDENT})"), &row[1]) {
            let Some(part) = super::integer_repair_support::view(source, name) else { return Ok(vec![]) };
            let callee_c = cs(callee[1].as_deref().unwrap());
            let sites = super::integer_repair_support::calls(&part, &callee_c);
            if sites.len() != 1 {
                return Ok(vec![]);
            }
            let (first, last) = sites[0];
            if full(&format!(r"\s*0\s*,\s*{}\s*", esc(&cs(&literal)))).match_at(&part.clean[first..last], 0).is_none() {
                return Ok(vec![]);
            }
            return variants(source, name, Some(asm), Some(&cs("mips")), header, &[], true, Some(&callee_c), 1, None, &[]);
        }
        if fm_str(&format!(r"lw \$s[0-7], {NUMBER}\(\$s[0-7]\)"), &row[1]).is_none() {
            return Ok(vec![]);
        }
    }
    Ok(vec![])
}

fn saved_entry_forward(source: &[char], name: &[char], header: &[char], asm: &[char], rows: &[[String; 3]], changes: &[usize]) -> R<Vec<(String, Text)>> {
    if changes.len() != 5 {
        return Ok(vec![]);
    }
    let start = changes[0];
    if changes[..4] != [start, start + 1, start + 2, start + 3] {
        return Ok(vec![]);
    }
    let saved: Vec<&str> = rows[start..start + 4].iter().map(|e| e[1].as_str()).collect();
    let current: Vec<&str> = rows[start..start + 4].iter().map(|e| e[2].as_str()).collect();
    if current != [saved[2], saved[3], saved[0], saved[1]] {
        return Ok(vec![]);
    }
    for (slot, pair) in [(0, (saved[0], saved[1])), (1, (saved[2], saved[3]))] {
        let Some(spill) = fm_str(&format!(r"sw (\$s[0-7]), {NUMBER}\(\$sp\)"), pair.0) else { return Ok(vec![]) };
        if pair.1 != format!("move {}, $a{slot}", spill[1].as_deref().unwrap()) {
            return Ok(vec![]);
        }
    }
    let last = changes[4];
    let Some(arg) = fm_str(r"move \$a1, (\$s[0-7])", &rows[last][1]) else { return Ok(vec![]) };
    if rows[last][2] != format!("move $a0, {}", arg[1].as_deref().unwrap()) {
        return Ok(vec![]);
    }
    let mut callee_opt = None;
    for row in &rows[(last + 1).min(rows.len())..(last + 6).min(rows.len())] {
        if row[0] != " " || row[1] != row[2] {
            return Ok(vec![]);
        }
        if let Some(c) = fm_str(&format!(r"jal ({IDENT})"), &row[1]) {
            callee_opt = Some(cs(c[1].as_deref().unwrap()));
            break;
        }
        if fm_str(&format!(r"sw \$(?:ra|s[0-7]), {NUMBER}\(\$sp\)"), &row[1]).is_none() {
            return Ok(vec![]);
        }
    }
    let Some(callee_c) = callee_opt else { return Ok(vec![]) };
    let forwarded = variants(source, name, Some(asm), Some(&cs("mips")), header, &[], true, Some(&callee_c), 0, None, &[])?;
    if forwarded.len() != 1 {
        return Ok(vec![]);
    }
    let Some(part) = super::integer_repair_support::view(&forwarded[0].1, name) else { return Ok(vec![]) };
    let params_re = re(&format!(r"\b{}\s*\(\s*s32\s+({IDENT}),\s*s32\s+({IDENT}),", esc(name)));
    let Some(params) = params_re.search(&part.clean[..part.opening], 0) else { return Ok(vec![]) };
    let first = gt(&part.clean[..part.opening], &params, 1).unwrap();
    let second = gt(&part.clean[..part.opening], &params, 2).unwrap();
    let copy_re = re(&format!(
        r"((?:\s*{IDENT}\s+{IDENT}(?:\[{NUMBER}\])?;)+)\s*\n([ \t]*({IDENT}) = {};\n)([ \t]*({IDENT}) = {};\n)",
        esc(&second),
        esc(&first)
    ));
    let Some(copying) = copy_re.match_at(part.body(), 0) else { return Ok(vec![]) };
    let decls = gt(part.body(), &copying, 1).unwrap();
    let second_line = gt(part.body(), &copying, 2).unwrap();
    let right = gt(part.body(), &copying, 3).unwrap();
    let first_line = gt(part.body(), &copying, 4).unwrap();
    let left = gt(part.body(), &copying, 5).unwrap();
    if left == right || left == first || left == second || right == first || right == second {
        return Ok(vec![]);
    }
    if re(&format!(r"\bs32 {};", esc(&left))).search(&decls, 0).is_none()
        || re(&format!(r"\bs32 {};", esc(&right))).search(&decls, 0).is_none()
    {
        return Ok(vec![]);
    }
    let begin = part.opening + 1 + copying[4].unwrap();
    let end = part.opening + 1 + copying[9].unwrap();
    let expected: Text = second_line.iter().chain(&first_line).copied().collect();
    if part.source[begin..end] != expected[..] {
        return Ok(vec![]);
    }
    let swapped: Text = first_line.iter().chain(&second_line).copied().collect();
    Ok(vec![(FAMILY.to_string(), edit(&part.source, &[(begin, end, swapped)]))])
}

fn guarded_shifted_load(rows: &[[String; 3]], changes: &[usize], call_idx: usize) -> bool {
    if call_idx < 3 || call_idx + 1 >= rows.len() || changes != [call_idx - 3, call_idx - 2] {
        return false;
    }
    fm_str(&format!(r"(?:lb|lbu|lh|lhu|lw) \$a1, (?:{NUMBER})?\(\$\w+\)"), &rows[call_idx - 3][1]).is_some()
        && fm_str(&format!(r"beqz \$a1, {NUMBER}"), &rows[call_idx - 2][1]).is_some()
        && rows[call_idx - 1][1] == "nop"
        && rows[call_idx + 1][1] == "nop"
        && changes.iter().all(|&i| rows[i][0] == "r" && rows[i][2] == rows[i][1].replacen("$a1,", "$a0,", 1))
}

fn forward_middle_pair(source: &[char], name: &[char], header: &[char], asm: &[char], rows: &[[String; 3]], changes: &[usize]) -> R<Option<Text>> {
    if changes.len() != 1 || changes[0] < 2 {
        return Ok(None);
    }
    let slot = changes[0];
    let Some(delay) = fm_str(r"move \$a3, (\$s[0-7])", &rows[slot][1]) else { return Ok(None) };
    let Some(call_m) = fm_str(&format!(r"jal ({IDENT})"), &rows[slot - 1][1]) else { return Ok(None) };
    let dreg = delay[1].as_deref().unwrap();
    if rows[slot][2] != format!("move $a1, {dreg}")
        || fm_str(r"move \$a0, \$s[0-7]", &rows[slot - 2][1]).is_none()
        || !rows[..slot - 2].iter().any(|r| r[1] == format!("move {dreg}, $a3"))
    {
        return Ok(None);
    }
    let callee = call_m[1].as_deref().unwrap();
    let callee_c = cs(callee);
    if !entry_arguments_reach(asm, &callee_c, &[1, 2], &[])? {
        return Ok(None);
    }
    let incoming = vec![(callee_c.clone(), BTreeSet::from([1usize, 2usize]))];
    if !allows(&callee_c, &[1, 2], 4, &incoming, header, &[]) {
        return Ok(None);
    }
    let Some(part) = super::integer_repair_support::view(source, name) else { return Ok(None) };
    let sig_re = re(&format!(r"\b{}\s*\(([^()]*)\)\s*$", esc(name)));
    let Some(sig) = sig_re.search(&part.clean[..part.opening], 0) else { return Ok(None) };
    let params_t = gt(&part.clean[..part.opening], &sig, 1).unwrap();
    let params: Vec<String> = txt(&params_t).split(',').map(|s| s.to_string()).collect();
    if params.len() != 4 {
        return Ok(None);
    }
    let context: Text = header.iter().chain(['\n'].iter()).chain(source).copied().collect();
    let mut formals = vec![];
    for p in &params {
        let Some(fm_m) = fm_str(&format!(r"\s*([\w *]+?)\s*({IDENT})\s*"), p) else { return Ok(None) };
        let ty = fm_m[1].as_deref().unwrap().trim();
        let nm = fm_m[2].as_deref().unwrap();
        if !integer_parameter(&cs(ty), &context) {
            return Ok(None);
        }
        formals.push(nm.to_string());
    }
    let (a, b, c, d) = (&formals[0], &formals[1], &formals[2], &formals[3]);
    let uniq: BTreeSet<&str> = [a.as_str(), b.as_str(), c.as_str(), d.as_str()].into();
    if uniq.len() != 4 {
        return Ok(None);
    }
    let body_idents: BTreeSet<String> = finditer(&re(IDENT), part.body(), 0, part.body().len())
        .into_iter()
        .map(|m| txt(&part.body()[m[0].unwrap()..m[1].unwrap()]))
        .collect();
    if body_idents.contains(b) || body_idents.contains(c) {
        return Ok(None);
    }
    let proto_re = re_m(&format!(r"^[ \t]*(?:extern\s+)?{IDENT}\s+{callee}\(([^()]*)\)\s*;"));
    let prototypes = finditer(&proto_re, &part.clean, 0, part.opening);
    if prototypes.len() != 1 || !strip(&part.clean[prototypes[0][2].unwrap()..prototypes[0][3].unwrap()]).is_empty() {
        return Ok(None);
    }
    let hit_re = re(&format!(r"\b{callee}\s*\(\s*{a}\s*,\s*({d})\s*\)\s*;"));
    let hits = finditer(&hit_re, &part.clean, part.opening + 1, part.end);
    if hits.len() != 1 || finditer(&re(&format!(r"\b{callee}\b")), part.body(), 0, part.body().len()).len() != 1 {
        return Ok(None);
    }
    let def_ctx: Text = header.iter().chain(['\n'].iter()).chain(&part.clean).copied().collect();
    if re_m(&format!(r"^\s*#\s*define\s+(?:{callee}|{b}|{c})\b")).search(&def_ctx, 0).is_some() {
        return Ok(None);
    }
    let at = hits[0][2].unwrap();
    Ok(Some(edit(source, &[(at, at, cs(&format!("{b}, {c}, ")))])))
}

fn shifted_narrow_reload(rows: &[[String; 3]], changes: &[usize], slot: usize) -> bool {
    let Some(load) = fm_str(&format!(r"(lbu|lhu) \$a1, ({NUMBER})\((\$\w+)\)"), &rows[slot][1]) else { return false };
    if rows[slot][2] != rows[slot][1].replacen("$a1,", "$a0,", 1) {
        return false;
    }
    let op = load[1].as_deref().unwrap();
    let off = esc(&cs(load[2].as_deref().unwrap()));
    let pat = format!(r"{op} \$a1, {off}\(\$\w+\)");
    changes.iter().any(|&i| i + 1 < slot && fm_str(&pat, &rows[i][1]).is_some() && rows[i][2] == rows[i][1].replacen("$a1,", "$a0,", 1))
}

/// `shifted_call_variants(source, name, header, asm, rows)` with `resolve=None, read_data=None`.
pub fn shifted_call_variants(source: &str, name: &str, header: &str, asm: &str, rows: &[[String; 3]]) -> R<Vec<(String, Text)>> {
    let (src, nm, hdr, asm_c) = (cs(source), cs(name), cs(header), cs(asm));
    let changes: Vec<usize> = rows.iter().enumerate().filter(|(_, r)| r[0] != " ").map(|(i, _)| i).collect();
    if let Some(cand) = forward_middle_pair(&src, &nm, &hdr, &asm_c, rows, &changes)? {
        return Ok(vec![(FAMILY.to_string(), cand)]);
    }
    let forwarded = saved_entry_forward(&src, &nm, &hdr, &asm_c, rows, &changes)?;
    if !forwarded.is_empty() {
        return Ok(forwarded);
    }
    // _switch_byte_forward requires read_data, which is None in these passes
    let forwarded = shifted_float_literal(&src, &nm, &hdr, &asm_c, rows, &changes)?;
    if !forwarded.is_empty() {
        return Ok(forwarded);
    }
    if let Some(cand) = float_wrapper_output(&src, &nm, &hdr, &asm_c, rows, &changes)? {
        return Ok(vec![(FAMILY.to_string(), cand)]);
    }
    if !(1..=8).contains(&changes.len()) {
        return Ok(vec![]);
    }
    if let Some(cand) = conditional_halfword_update(&src, &nm, &hdr, &asm_c, rows)? {
        return Ok(vec![(FAMILY.to_string(), cand)]);
    }
    if let Some(cand) = shifted_memory_wrapper(&src, &nm, &hdr, &asm_c, rows, &changes)? {
        return Ok(vec![(FAMILY.to_string(), cand)]);
    }
    let mut nearby: Vec<(String, usize, Vec<usize>)> = vec![];
    let mut previous: isize = -2;
    for (i, row) in rows.iter().enumerate() {
        let (marker, target, candidate) = (&row[0], &row[1], &row[2]);
        if !target.starts_with("jal ") && !target.starts_with("jalr ") {
            continue;
        }
        let lo = (previous + 2).max(i as isize - 7);
        let local: Vec<usize> = changes.iter().copied().filter(|&j| (j as isize) >= lo && j <= i + 1).collect();
        previous = i as isize;
        let Some(call_m) = fm_str(&format!(r"jal ({IDENT})"), target) else { continue };
        if marker != " " || target != candidate || local.is_empty() {
            continue;
        }
        let callee = call_m[1].as_deref().unwrap();
        if i + 1 < rows.len() {
            if let Some(ss) = fm_str(&format!(r"addiu \$a1, \$sp, {NUMBER}"), &rows[i + 1][1]) {
                if rows[i + 1][2] == ss[0].as_deref().unwrap().replacen("$a1", "$a0", 1) {
                    if let Some(cand) = forward_stack_output(&src, &nm, &hdr, &asm_c, callee)? {
                        return Ok(vec![(FAMILY.to_string(), cand)]);
                    }
                }
            }
        }
        if let Some(cand) = pointer_call_reuse(&src, &nm, &hdr, &asm_c, rows, i, callee)? {
            return Ok(vec![(FAMILY.to_string(), cand)]);
        }
        if guarded_shifted_load(rows, &changes, i) {
            let forwarded = variants(&src, &nm, Some(&asm_c), Some(&cs("mips")), &hdr, &[], true, Some(&cs(callee)), 0, None, &[])?;
            if !forwarded.is_empty() {
                return Ok(forwarded);
            }
        }
        if let Some(relocations) = relocated_shift_count(rows, &local) {
            if i - local[0] <= 4 + relocations {
                nearby.push((callee.to_string(), i, local));
                continue;
            }
        }
        if local.contains(&(i + 1)) && shifted_narrow_reload(rows, &changes, i + 1) {
            if let Some(cand) = missing_caller_argument(&src, &nm, &hdr, &asm_c, callee, false)? {
                return Ok(vec![(FAMILY.to_string(), cand)]);
            }
        }
    }
    if nearby.len() != 1 {
        return Ok(vec![]);
    }
    let (selected, call_idx, local) = nearby.pop().unwrap();
    let forwarded = variants(&src, &nm, Some(&asm_c), Some(&cs("mips")), &hdr, &[], true, Some(&cs(&selected)), 0, None, &[])?;
    if !forwarded.is_empty() {
        return Ok(forwarded);
    }
    if let Some(cand) = missing_caller_argument(&src, &nm, &hdr, &asm_c, &selected, false)? {
        return Ok(vec![(FAMILY.to_string(), cand)]);
    }
    if let Some(cand) = repeated_first_call(&src, &nm, &hdr, &asm_c, &selected, rows, &local, call_idx)? {
        return Ok(vec![(FAMILY.to_string(), cand)]);
    }
    Ok(vec![])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let opt_text = |r: R<Option<Text>>| match r {
        Ok(v) => opt(v, |t| s(&t)),
        Err(()) => "ni".into(),
    };
    match name {
        "passthrough_argument_repairs.entry_wrapper_applies" => Some(entry_wrapper_applies(&text(a[0])).map_or("ni".into(), b)),
        "passthrough_argument_repairs.missing_entry_argument" => Some(opt_text(missing_entry_argument(
            &text(a[0]),
            &text(a[1]),
            &text(a[2]),
            &a.get(3).map(|x| text(x)).unwrap_or_default(),
        ))),
        "passthrough_argument_repairs.variants" => {
            // source, name, asm|none, arch|none, header, callees, require_evidence, selected_call|none, selected_slot, resolve table|none, indirect table
            let opt_t = |k: usize| if a[k] == "none" { None } else { Some(text(a[k])) };
            let asm = opt_t(2);
            let arch = opt_t(3);
            let selected = opt_t(7);
            let table: Vec<(Text, i128)> = if a[9] == "none" {
                vec![]
            } else {
                items(a[9]).iter().map(|p| { let it = items(p); (text(it[0]), int(it[1]) as i128) }).collect()
            };
            let resolve = |n: &[char]| table.iter().find(|(k, _)| k == n).map(|(_, v)| *v);
            let ind: Vec<(usize, Vec<isize>)> = if a[10] == "none" {
                vec![]
            } else {
                items(a[10]).iter().map(|p| { let it = items(p); (int(it[0]) as usize, items(it[1]).iter().map(|x| int(x)).collect()) }).collect()
            };
            let r = variants(
                &text(a[0]),
                &text(a[1]),
                asm.as_deref(),
                arch.as_deref(),
                &text(a[4]),
                &text(a[5]),
                boolean(a[6]),
                selected.as_deref(),
                int(a[8]) as usize,
                if a[9] == "none" { None } else { Some(&resolve) },
                &ind,
            );
            Some(match r {
                Ok(v) => list(&v, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])),
                Err(()) => "ni".into(),
            })
        }
        _ => None,
    }
}
