//! mips_runtime.py: instruction evidence for small O32 runtime helpers and compiler-specialized MIPS calls.
//! Where the Python can raise (`IndexError` on an instruction row that is empty after the comment is cut off, or
//! `ValueError` from `int(text, 0)` on `007`), the Rust returns `Err(())`: keep the Python.
use super::mips::{py_int, PyInt};
use super::mips_compare::{splitlines, strip};
use super::{cs, escape, rx};
use crate::pyre::Regex;
use std::collections::BTreeSet;
use std::sync::OnceLock;

macro_rules! regex {
    ($name:ident, $pat:expr) => {
        fn $name() -> &'static Regex {
            static R: OnceLock<Regex> = OnceLock::new();
            R.get_or_init(|| rx(&[&cs($pat)], 0))
        }
    };
}
regex!(re_row, r"^(?:/\*.*?\*/\s*)?[a-z][a-z0-9.]*(?:\s|$)");
regex!(re_jal, r"jal\s+");
regex!(re_generic_def, r"[a-z][a-z0-9.]*\s+");
regex!(re_op_args_dot, r"(\w+(?:\.\w+)?)\s+(.+)");
regex!(re_op_args, r"([a-z][a-z0-9.]*)\s+(.+)");
regex!(re_regs, r"\$[a-z][a-z0-9]*");
regex!(re_saved, r"\$s[0-7]\Z");
regex!(re_temp, r"\$t[0-8]\Z");
regex!(re_a_reg, r"\$a[0-3]\Z");
regex!(re_alias, r"\$(\w+)");
regex!(re_frame, r"addiu\s+\$sp,\s*\$sp,\s*(-0x[\da-fA-F]+|-\d+)\Z");
regex!(re_slot, r"(-?0x[\da-fA-F]+|-?\d+)\(\$sp\)");
regex!(re_jal_name, r"jal\s+([A-Za-z_]\w*)\Z");
regex!(re_arg_write, r"([a-z][a-z0-9.]*)\s+(\$a[0-3]),");
regex!(re_arg_load, r"lw\s+(\$a[0-3]),\s*(-?0x[0-9a-fA-F]+|-?\d+)\((\$\w+)\)\Z");
regex!(re_dsra_v0, r"dsra32\s+\$v0,");
regex!(re_dsra_v1, r"dsra32\s+\$v1,");
regex!(re_identifier, r"[A-Za-z_]\w*\Z");

fn sw(s: &str) -> Vec<char> {
    cs(s)
}
fn starts(line: &[char], prefixes: &[&str]) -> bool {
    prefixes.iter().any(|p| {
        let p = sw(p);
        line.len() >= p.len() && line[..p.len()] == p[..]
    })
}
fn grp(t: &[char], m: &[Option<usize>], g: usize) -> Vec<char> {
    t[m[2 * g].unwrap()..m[2 * g + 1].unwrap()].to_vec()
}
fn string(t: &[char]) -> String {
    t.iter().collect()
}
fn in_set(set: &[&str], x: &str) -> bool {
    set.contains(&x)
}
fn int_base0(t: &[char]) -> Result<i128, ()> {
    match py_int(t, 0) {
        PyInt::Value(v) => Ok(v),
        _ => Err(()),
    }
}
const STORE_OPS: [&str; 6] = ["sw", "sd", "sh", "sb", "swc1", "sdc1"];

/// `instructions(asm)`: the instruction text of each line that starts with an optional `/* ... */` comment and a mnemonic.
pub fn instructions(asm: &[char]) -> Vec<Vec<char>> {
    let mut out = vec![];
    for line in splitlines(asm) {
        if re_row().match_at(strip(&line), 0).is_none() {
            continue;
        }
        let after: &[char] = match line.windows(2).position(|w| w == ['*', '/']) {
            Some(p) => &line[p + 2..],
            None => &line,
        };
        out.push(strip(after).to_vec());
    }
    out
}

/// `helper(asm)`: `Some("signed_mod64")` / `Some("double_to_unsigned64")` for the two runtime helpers it knows, else `None`.
/// `Err(())`: an instruction row empty after its comment (Python's `IndexError`).
pub fn helper(asm: &[char]) -> Result<Option<&'static str>, ()> {
    let code = instructions(asm);
    let mut ops: BTreeSet<String> = BTreeSet::new();
    for line in &code {
        let first = line.iter().position(|&c| !crate::scan::py_isspace(c)).ok_or(())?;
        let end = line[first..].iter().position(|&c| crate::scan::py_isspace(c)).map_or(line.len(), |p| first + p);
        ops.insert(string(&line[first..end]));
    }
    if code.len() > 64 || ["jal", "jalr", "bal"].iter().any(|o| ops.contains(*o)) {
        return Ok(None);
    }
    let has = |names: &[&str]| names.iter().all(|n| ops.contains(*n));
    if has(&["ddiv", "mfhi", "daddu", "bgez", "bgtz", "blez", "ld", "sd"]) {
        let all_saved = ["a0", "a1", "a2", "a3"].iter().all(|reg| rx(&[&cs(r"\bsw\s+\$"), &cs(reg), &cs(",")], 0).search(asm, 0).is_some());
        if all_saved {
            return Ok(Some("signed_mod64"));
        }
    }
    if has(&["cvt.l.d", "ctc1", "cfc1", "dmfc1", "dsll32", "dsra32"])
        && code.iter().any(|l| re_dsra_v0().match_at(l, 0).is_some())
        && code.iter().any(|l| re_dsra_v1().match_at(l, 0).is_some())
    {
        return Ok(Some("double_to_unsigned64"));
    }
    Ok(None)
}

/// `specialized_calls(asm)`: whether a `$t` temporary is defined before a `jal`, not touched by the call's delay slot, and
/// read after it before being redefined.
pub fn specialized_calls(asm: &[char]) -> bool {
    let code = instructions(asm);
    let regs: Vec<Vec<char>> = (0..10).map(|n| cs(&format!("$t{n}"))).collect();
    let store_re: Vec<Regex> = regs.iter().map(|r| rx(&[&cs(r"s[wd]\s+"), &escape(r), &cs(",")], 0)).collect();
    let def_re: Vec<Regex> = regs.iter().map(|r| rx(&[&cs(r"[a-z][a-z0-9.]*\s+"), &escape(r), &cs(",")], 0)).collect();
    let use_re: Vec<Regex> = regs.iter().map(|r| rx(&[&escape(r), &cs(r"\b")], 0)).collect();
    let no_store = |x: &[char]| !starts(x, &["sw ", "sd ", "sb ", "sh "]);
    for (i, line) in code.iter().enumerate() {
        if re_jal().match_at(line, 0).is_none() {
            continue;
        }
        for k in 0..10 {
            let before_all = &code[i.saturating_sub(32)..i];
            let last_call = before_all.iter().rposition(|x| starts(x, &["jal ", "jalr "]));
            let before = &before_all[last_call.map_or(0, |p| p + 1)..];
            if before.iter().any(|x| store_re[k].match_at(x, 0).is_some()) {
                continue;
            }
            if !before.iter().any(|x| def_re[k].match_at(x, 0).is_some() && no_store(x)) {
                continue;
            }
            if i + 1 < code.len() && use_re[k].search(&code[i + 1], 0).is_some() {
                continue;
            }
            let hi = (i + 12).min(code.len());
            for after in code.iter().take(hi).skip(i + 2) {
                if starts(after, &["jal ", "jalr ", "jr "]) {
                    break;
                }
                if def_re[k].match_at(after, 0).is_some() && no_store(after) {
                    break;
                }
                if use_re[k].search(after, 0).is_some() {
                    return true;
                }
            }
        }
    }
    false
}

/// `candidate(asm, name)`: a C source for a runtime helper, or `None`. `Err(())` as for `helper`.
pub fn candidate(asm: &[char], name: &[char]) -> Result<Option<String>, ()> {
    if re_identifier().match_at(name, 0).is_none() {
        return Ok(None);
    }
    let n = string(name);
    Ok(match helper(asm)? {
        Some("signed_mod64") => Some(format!("long long {n}(long long a, long long b)\n{{\n long long r;\n r=a%b;\n if((r<0 && b>0)||(r>0 && b<0)) r+=b;\n return r;\n}}\n")),
        Some("double_to_unsigned64") => Some(format!("unsigned long long {n}(double value)\n{{\n return (unsigned long long)value;\n}}\n")),
        _ => None,
    })
}

fn find_regs(args: &[char]) -> Vec<String> {
    re_regs().find_all(args).iter().map(|m| string(&args[m[0].unwrap()..m[1].unwrap()])).collect()
}

/// `entry_context(asm)`: (the `$s0`-`$s7` registers read before they are set, sorted; whether a float `$f12` and a pointer `$a0` are read first).
pub fn entry_context(asm: &[char]) -> (Vec<String>, bool) {
    let mut defined: BTreeSet<String> = BTreeSet::new();
    let mut saved: BTreeSet<String> = BTreeSet::new();
    let (mut floating, mut pointer) = (false, false);
    for line in instructions(asm).iter().take(48) {
        if starts(line, &["jal ", "jalr ", "jr "]) {
            break;
        }
        let m = match re_op_args_dot().match_at(line, 0) {
            Some(m) => m,
            None => continue,
        };
        let (op, args) = (string(&grp(line, &m, 1)), grp(line, &m, 2));
        let regs = find_regs(&args);
        if regs.is_empty() {
            continue;
        }
        let store = in_set(&STORE_OPS, &op);
        let branch = op.starts_with('b');
        let mut reads: Vec<String> = if store || branch { regs.clone() } else { regs[1..].to_vec() };
        if store && regs.len() > 1 && regs[regs.len() - 1] == "$sp" {
            reads.clear();
        }
        for r in &reads {
            if re_saved().match_at(&cs(r), 0).is_some() && !defined.contains(r) {
                saved.insert(r.clone());
            }
        }
        floating |= reads.iter().any(|r| r == "$f12") && !defined.contains("$f12");
        pointer |= reads.iter().any(|r| r == "$a0") && !defined.contains("$a0") && args.contains(&'(');
        if !store && !branch {
            defined.insert(regs[0].clone());
        }
    }
    (saved.into_iter().collect(), floating && pointer)
}

/// What `incoming_arguments` returns, key by key.
#[derive(Debug, PartialEq)]
pub struct Incoming {
    pub integer: Vec<String>,
    pub floating: Vec<String>,
    pub mixed: bool,
    pub incoming_stack_slots: Vec<i128>,
}

fn alias(name: &str) -> Option<&'static str> {
    Some(match name {
        "fa0" => "f12",
        "fa1" => "f14",
        "fv0" => "f0",
        "fv1" => "f2",
        "ft0" => "f4",
        "ft1" => "f6",
        "ft2" => "f8",
        "ft3" => "f10",
        "ft4" => "f16",
        "ft5" => "f18",
        "fs0" => "f20",
        "fs1" => "f22",
        "fs2" => "f24",
        "fs3" => "f26",
        "fs4" => "f28",
        "fs5" => "f30",
        _ => return None,
    })
}

/// `incoming_arguments(asm)`. `Err(())`: Python raises (`int('-007', 0)` and similar).
pub fn incoming_arguments(asm: &[char]) -> Result<Incoming, ()> {
    let mut seen: BTreeSet<String> = BTreeSet::new();
    let (mut integer, mut floating, mut stack_slots, mut written): (BTreeSet<String>, BTreeSet<String>, BTreeSet<i128>, BTreeSet<i128>) = Default::default();
    let mut frame: i128 = 0;
    for original in instructions(asm).iter().take(64) {
        let mut line: Vec<char> = vec![];
        let mut last = 0;
        for m in re_alias().find_all(original) {
            let (s, e) = (m[0].unwrap(), m[1].unwrap());
            let word = string(&original[m[2].unwrap()..m[3].unwrap()]);
            line.extend_from_slice(&original[last..s]);
            line.push('$');
            line.extend(alias(&word).map_or_else(|| word.clone(), |a| a.to_string()).chars());
            last = e;
        }
        line.extend_from_slice(&original[last..]);
        if starts(&line, &["jal ", "jalr ", "jr "]) {
            break;
        }
        let m = match re_op_args_dot().match_at(&line, 0) {
            Some(m) => m,
            None => continue,
        };
        let (op, args) = (string(&grp(&line, &m, 1)), grp(&line, &m, 2));
        let regs = find_regs(&args);
        if regs.is_empty() {
            continue;
        }
        if let Some(f) = re_frame().match_at(&line, 0) {
            frame = -int_base0(&grp(&line, &f, 1))?;
        }
        let slot = re_slot().search(&args, 0);
        let store = in_set(&STORE_OPS, &op);
        let branch = op.starts_with('b') || op.starts_with("c.");
        let to_float = matches!(op.as_str(), "mtc1" | "dmtc1" | "ctc1");
        let reads: Vec<String> = if to_float { regs[..1].to_vec() } else if store || branch { regs.clone() } else { regs[1..].to_vec() };
        for reg in &reads {
            if seen.contains(reg) {
                continue;
            }
            if re_a_reg().match_at(&cs(reg), 0).is_some() {
                integer.insert(reg.clone());
            }
            if reg == "$f12" || reg == "$f14" {
                floating.insert(reg.clone());
            }
        }
        if let Some(sl) = slot {
            let offset = int_base0(&grp(&args, &sl, 1))?;
            if store {
                written.insert(offset);
            } else if offset >= frame + 16 && !written.contains(&offset) {
                stack_slots.insert((offset - frame).div_euclid(4) + 1);
            }
        }
        if !store && !branch {
            seen.insert(if to_float { regs[regs.len() - 1].clone() } else { regs[0].clone() });
        }
    }
    let mixed = !floating.is_empty() && integer.contains("$a0");
    Ok(Incoming { integer: integer.into_iter().collect(), floating: floating.into_iter().collect(), mixed, incoming_stack_slots: stack_slots.into_iter().collect() })
}

/// `temporary_arguments(asm)`: the `$t0`-`$t8` registers read before they are written, sorted.
pub fn temporary_arguments(asm: &[char]) -> Vec<String> {
    let mut defined: BTreeSet<String> = BTreeSet::new();
    let mut incoming: BTreeSet<String> = BTreeSet::new();
    for line in instructions(asm).iter().take(64) {
        if starts(line, &["jal ", "jalr ", "jr ", "b ", "j "]) {
            break;
        }
        let m = match re_op_args().match_at(line, 0) {
            Some(m) => m,
            None => continue,
        };
        let (op, args) = (string(&grp(line, &m, 1)), grp(line, &m, 2));
        let regs = find_regs(&args);
        if regs.is_empty() {
            continue;
        }
        let store = in_set(&STORE_OPS, &op);
        let branchy = op.starts_with('b') || op.starts_with("c.");
        let mut reads: Vec<String> = if store || branchy { regs.clone() } else { regs[1..].to_vec() };
        if store && regs.len() > 1 && regs[regs.len() - 1] == "$sp" {
            reads.clear();
        }
        for r in &reads {
            if re_temp().match_at(&cs(r), 0).is_some() && !defined.contains(r) {
                incoming.insert(r.clone());
            }
        }
        if !store && !branchy {
            defined.insert(regs[0].clone());
        }
    }
    incoming.into_iter().collect()
}

/// The dict `specialized_argument_setup` returns.
#[derive(Debug, PartialEq)]
pub struct ArgumentSetup {
    pub registers: Vec<String>,
    pub setup: Vec<Vec<char>>,
    pub call: Vec<char>,
}

/// `specialized_argument_setup(callee, caller, name)`.
pub fn specialized_argument_setup(callee: &[char], caller: &[char], name: &[char]) -> Option<ArgumentSetup> {
    let incoming = temporary_arguments(callee);
    if incoming.len() < 2 {
        return None;
    }
    let code = instructions(caller);
    let call = rx(&[&cs(r"jal\s+"), &escape(name), &cs(r"\Z")], 0);
    let setup_re: Vec<Regex> = incoming.iter().map(|r| rx(&[&cs(r"(?:or|addu|addiu|move|lw|li|lui)\s+"), &escape(&cs(r)), &cs(",")], 0)).collect();
    let proof_re: Vec<Regex> = incoming.iter().map(|r| rx(&[&cs(r"\w+\s+"), &escape(&cs(r)), &cs(",")], 0)).collect();
    for (index, line) in code.iter().enumerate() {
        if call.match_at(line, 0).is_none() {
            continue;
        }
        let before = &code[index.saturating_sub(12)..index];
        let last = before.iter().rposition(|x| starts(x, &["jal ", "jalr ", "b ", "j "]));
        let mut window: Vec<&Vec<char>> = before[last.map_or(0, |p| p + 1)..].iter().collect();
        if index + 1 < code.len() {
            window.push(&code[index + 1]);
        }
        let setup: Vec<&Vec<char>> = window.into_iter().filter(|t| setup_re.iter().any(|r| r.match_at(t, 0).is_some())).collect();
        let proven: Vec<String> = incoming.iter().enumerate().filter(|(k, _)| setup.iter().any(|t| proof_re[*k].match_at(t, 0).is_some())).map(|(_, r)| r.clone()).collect();
        if proven.len() >= 2 {
            return Some(ArgumentSetup { registers: proven, setup: setup.into_iter().cloned().collect(), call: line.clone() });
        }
    }
    None
}

/// One element of `word_argument_pairs`: `{'function', 'registers', 'loads'}`.
#[derive(Debug, PartialEq)]
pub struct WordPair {
    pub function: String,
    pub registers: (&'static str, &'static str),
    /// (offset, base register) of each load
    pub loads: [(i128, String); 2],
}

/// `word_argument_pairs(asm)`. `Err(())`: Python raises (`int('01', 0)`).
pub fn word_argument_pairs(asm: &[char]) -> Result<Vec<WordPair>, ()> {
    let code = instructions(asm);
    let mut result = vec![];
    for (index, line) in code.iter().enumerate() {
        let m = match re_jal_name().match_at(line, 0) {
            Some(m) => m,
            None => continue,
        };
        let function = string(&grp(line, &m, 1));
        let before = &code[index.saturating_sub(12)..index];
        let last = before.iter().rposition(|x| starts(x, &["jal ", "jalr "]));
        let mut window: Vec<&Vec<char>> = before[last.map_or(0, |p| p + 1)..].iter().collect();
        if index + 1 < code.len() {
            window.push(&code[index + 1]);
        }
        let mut loads: Vec<(String, (i128, String))> = vec![];
        for text in window {
            let w = match re_arg_write().match_at(text, 0) {
                Some(w) => w,
                None => continue,
            };
            if matches!(string(&grp(text, &w, 1)).as_str(), "sw" | "sd" | "sh" | "sb") {
                continue;
            }
            let reg = string(&grp(text, &w, 2));
            loads.retain(|(r, _)| *r != reg);
            if let Some(l) = re_arg_load().match_at(text, 0) {
                let value = (int_base0(&grp(text, &l, 2))?, string(&grp(text, &l, 3)));
                loads.retain(|(r, _)| *r != string(&grp(text, &l, 1)));
                loads.push((string(&grp(text, &l, 1)), value));
            }
        }
        let get = |r: &str| loads.iter().find(|(k, _)| k == r).map(|(_, v)| v.clone());
        for pair in [("$a0", "$a1"), ("$a2", "$a3")] {
            if let (Some(x), Some(y)) = (get(pair.0), get(pair.1)) {
                if x.1 == y.1 && y.0 == x.0 + 4 {
                    result.push(WordPair { function: function.clone(), registers: pair, loads: [x, y] });
                }
            }
        }
    }
    Ok(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let strs = |v: &[String]| list(v, |x| s(&cs(x)));
    let key = |k: &str| s(&cs(k));
    match name {
        "mips_runtime.instructions" => Some(list(&instructions(&text(a[0])), |v| s(v))),
        "mips_runtime.helper" => Some(helper(&text(a[0])).map_or("ni".into(), |r| opt(r, |v| s(&cs(v))))),
        "mips_runtime.specialized_calls" => Some(b(specialized_calls(&text(a[0])))),
        "mips_runtime.candidate" => Some(candidate(&text(a[0]), &text(a[1])).map_or("ni".into(), |r| opt(r, |v| s(&cs(&v))))),
        "mips_runtime.entry_context" => {
            let (saved, flag) = entry_context(&text(a[0]));
            Some(format!("({},{})", wire_set(&saved, |x| s(&cs(x))), b(flag)))
        }
        "mips_runtime.incoming_arguments" => Some(match incoming_arguments(&text(a[0])) {
            Err(()) => "ni".into(),
            Ok(r) => format!(
                "[[{},{}],[{},{}],[{},{}],[{},[{}]]]",
                key("integer"), strs(&r.integer), key("floating"), strs(&r.floating), key("mixed"), b(r.mixed), key("incoming_stack_slots"),
                r.incoming_stack_slots.iter().map(|x| x.to_string()).collect::<Vec<_>>().join(",")
            ),
        }),
        "mips_runtime.temporary_arguments" => Some(strs(&temporary_arguments(&text(a[0])))),
        "mips_runtime.specialized_argument_setup" => Some(opt(specialized_argument_setup(&text(a[0]), &text(a[1]), &text(a[2])), |r| {
            format!("[[{},{}],[{},{}],[{},{}]]", key("registers"), strs(&r.registers), key("setup"), list(&r.setup, |x| s(x)), key("call"), s(&r.call))
        })),
        "mips_runtime.word_argument_pairs" => Some(match word_argument_pairs(&text(a[0])) {
            Err(()) => "ni".into(),
            Ok(v) => list(&v, |p| {
                format!(
                    "[[{},{}],[{},({},{})],[{},[({},{}),({},{})]]]",
                    key("function"), s(&cs(&p.function)), key("registers"), s(&cs(p.registers.0)), s(&cs(p.registers.1)), key("loads"),
                    p.loads[0].0, s(&cs(&p.loads[0].1)), p.loads[1].0, s(&cs(&p.loads[1].1))
                )
            }),
        }),
        _ => None,
    }
}
