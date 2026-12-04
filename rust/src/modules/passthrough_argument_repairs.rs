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
        None if sites.len() != 1 => return Ok(false),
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
    let none: Vec<(String, Text)> = vec![];
    let asm: &[char] = asm.unwrap_or(&[]);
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
