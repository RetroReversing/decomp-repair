//! adapted_body_refresh.py: a body adapted from another game's twin, brought to this target (its globals, its calls and
//! what it never had). `variants` answers `None` (keep the Python) where Python raises: `int(text, 0)` on a constant
//! with a leading zero or beyond 128 bits, an instruction missing an operand the code indexes, or a `view` that
//! disappears after an edit.
use super::csource::{blank, find, sl, splitlines, strip, sub_with};
use super::integer_repair_support::{view, View};
use super::pattern_repairs::{close, re};
use super::renamed_callee_refresh;
use super::wave3_m_util::{fullmatch, grp, int0, rfind_ch, span};
use super::{cs, escape, rx};
use crate::pyre::MULTILINE;
use crate::scan::py_isspace;
use std::collections::{BTreeMap, BTreeSet, HashMap};

type Text = Vec<char>;
type R<T> = Result<T, ()>;
type Code = Vec<(String, Vec<String>)>;

const FAMILY: &str = "adapted_body_refresh";
const FAMILY_GLOBAL: &str = "stale_global_refresh";
const FAMILY_CALL: &str = "constant_call_retarget";
const FAMILY_EXIT: &str = "missing_exit_call";
const NUMBER: &str = r"-?(?:0x[0-9A-Fa-f]+|\d+)";
const ARGUMENTS: [&str; 4] = ["$a0", "$a1", "$a2", "$a3"];

fn st(t: &[char]) -> String { t.iter().collect() }
fn width_of(op: &str) -> Option<i128> {
    Some(match op { "lb" | "lbu" | "sb" => 1, "lh" | "lhu" | "sh" => 2, "lw" | "sw" | "lwc1" | "swc1" => 4, _ => return None })
}
fn type_size(t: &str) -> Option<i128> {
    Some(match t { "s8" | "u8" | "char" => 1, "s16" | "u16" | "short" => 2, "s32" | "u32" | "int" | "f32" | "float" => 4, _ => return None })
}
fn is_branch(op: &str) -> bool {
    ["b", "beq", "bne", "blez", "bgtz", "bltz", "bgez", "beqz", "bnez", "beql", "bnel", "beqzl", "bnezl", "j"].contains(&op)
}

/// `int(text, 0)` (a leading `-` allowed), `Err` where Python raises or the value passes 127 bits.
fn number(text: &str) -> R<i128> {
    let (neg, rest) = match text.strip_prefix('-') { Some(r) => (true, r), None => (false, text) };
    let v = match int0(&cs(rest)) { Ok(Some(v)) if v <= i128::MAX as u128 => v as i128, _ => return Err(()) };
    Ok(if neg { -v } else { v })
}

fn arg(args: &[String], i: usize) -> R<&String> { args.get(i).ok_or(()) }

fn instructions(asm: &[char]) -> (Code, HashMap<String, usize>) {
    let (mut found, mut labels): (Code, HashMap<String, usize>) = (vec![], HashMap::new());
    let comment = re(r"/\*.*?\*/");
    let label_re = cs(r"(?:alabel\s+|dlabel\s+)?([.\w$]+):|(?:alabel|dlabel)\s+([.\w$]+)");
    for line in splitlines(asm) {
        let no_comment = super::csource::sub(&comment, line, &[]);
        let upto: &[char] = match no_comment.iter().position(|&c| c == '#') { Some(p) => &no_comment[..p], None => &no_comment };
        let text = strip(upto).to_vec();
        if text.is_empty() { continue; }
        if let Some(l) = fullmatch(&[&label_re], 0, &text) {
            let name = grp(&text, &l, 1).or_else(|| grp(&text, &l, 2)).filter(|g| !g.is_empty()).or_else(|| grp(&text, &l, 2)).unwrap();
            labels.insert(st(name), found.len());
            continue;
        }
        let first_end = text.iter().position(|&c| py_isspace(c)).unwrap_or(text.len());
        let first = st(&text[..first_end]);
        if ["glabel", "endlabel", "nonmatching", "enddlabel"].contains(&first.as_str()) || text[0] == '.' { continue; }
        let rest = &text[first_end..];
        let rest_start = rest.iter().position(|&c| !py_isspace(c));
        match rest_start {
            None => found.push((first, vec![])),
            Some(p) => found.push((first, rest[p..].split(|&c| c == ',').map(|i| st(strip(i))).collect())),
        }
    }
    (found, labels)
}

fn upper(operand: &str) -> R<Option<i128>> {
    let o = cs(operand);
    if let Some(h) = fullmatch(&[&cs(r"\(\s*(0x[0-9A-Fa-f]+)\s*>>\s*16\s*\)")], 0, &o) {
        return Ok(Some(number(&st(grp(&o, &h, 1).unwrap()))? >> 16));
    }
    if let Some(h) = fullmatch(&[&cs(r"%hi\(D_([0-9A-F]{8})\)")], 0, &o) {
        return Ok(Some((i128::from_str_radix(&st(grp(&o, &h, 1).unwrap()), 16).map_err(|_| ())? + 0x8000) >> 16));
    }
    if fullmatch(&[&cs(r"0x[0-9A-Fa-f]+|\d+")], 0, &o).is_some() { return Ok(Some(number(operand)?)); }
    Ok(None)
}

fn accesses(code: &Code) -> R<BTreeMap<i128, i128>> {
    let mut writes: Vec<(String, Vec<(String, Vec<String>)>)> = vec![];
    for (op, args) in code {
        if args.is_empty() || (op.starts_with('s') && width_of(op).is_some()) || is_branch(op) || op == "jr" || op == "jal" { continue; }
        if op == "lw" && args.last().unwrap().ends_with("($sp)") { continue; }
        match writes.iter_mut().find(|(r, _)| *r == args[0]) { Some(s) => s.1.push((op.clone(), args.clone())), None => writes.push((args[0].clone(), vec![(op.clone(), args.clone())])) }
    }
    let mut held: HashMap<String, i128> = HashMap::new();
    for (reg, made) in &writes {
        if made.len() == 1 && made[0].0 == "lui" {
            if let Some(u) = upper(arg(&made[0].1, 1)?)? { held.insert(reg.clone(), u); }
        }
    }
    let mut found = BTreeMap::new();
    let lo = cs(&format!(r"%lo\(D_([0-9A-F]{{8}})(?:\s*\+\s*({NUMBER}))?\)\(\$\w+\)"));
    let off = cs(&format!(r"({NUMBER})\((\$\w+)\)"));
    for (op, args) in code {
        let Some(w) = width_of(op) else { continue };
        if args.len() != 2 { continue; }
        let a1 = cs(&args[1]);
        let address: i128 = if let Some(h) = fullmatch(&[&lo], 0, &a1) {
            let base = i128::from_str_radix(&st(grp(&a1, &h, 1).unwrap()), 16).map_err(|_| ())?;
            base + match grp(&a1, &h, 2) { Some(n) => number(&st(n))?, None => 0 }
        } else if let Some(h) = fullmatch(&[&off], 0, &a1) {
            let reg = st(grp(&a1, &h, 2).unwrap());
            match held.get(&reg) { Some(u) => ((u << 16) + number(&st(grp(&a1, &h, 1).unwrap()))?) & 0xFFFF_FFFF, None => continue }
        } else { continue };
        found.insert(address, w);
    }
    Ok(found)
}

fn stale_globals(source: &[char], asm: &[char], code: &Code) -> R<Vec<(String, String)>> {
    let accessed: BTreeMap<i128, i128> = accesses(code)?.into_iter().filter(|(a, _)| (0x80000000..0x80800000).contains(a)).collect();
    let clean = blank(source);
    let used: BTreeSet<i128> = re(r"\bD_([0-9A-F]{8})\b").find_all(&clean).iter()
        .map(|h| i128::from_str_radix(&st(grp(&clean, h, 1).unwrap()), 16).unwrap()).collect();
    let mut declared: BTreeMap<String, i128> = BTreeMap::new();
    let decl = rx(&[&cs(r"^[ \t]*extern[ \t]+(\w+)[ \t]+(D_([0-9A-F]{8}))[ \t]*;")], MULTILINE);
    for h in decl.find_all(&clean) {
        let address = i128::from_str_radix(&st(grp(&clean, &h, 3).unwrap()), 16).unwrap();
        let ty = st(grp(&clean, &h, 1).unwrap());
        let nm = grp(&clean, &h, 2).unwrap();
        let in_asm = (0..asm.len()).any(|i| asm[i..].starts_with(nm));
        if let Some(sz) = type_size(&ty) {
            if !accessed.contains_key(&address) && !in_asm { declared.insert(st(nm), sz); }
        }
    }
    let free: BTreeMap<i128, i128> = accessed.iter().filter(|(a, _)| !used.contains(a)).map(|(a, w)| (*a, *w)).collect();
    let mut pairs = vec![];
    let widths: BTreeSet<i128> = declared.values().copied().collect();
    for w in widths {
        let old: Vec<&String> = declared.iter().filter(|(_, s)| **s == w).map(|(n, _)| n).collect();
        let new: Vec<i128> = free.iter().filter(|(_, s)| **s == w).map(|(a, _)| *a).collect();
        if old.len() == new.len() {
            for (n, a) in old.iter().zip(new.iter()) { pairs.push(((*n).clone(), format!("D_{a:08X}"))); }
        }
    }
    Ok(pairs)
}

fn rename(source: &[char], pairs: &[(String, String)]) -> Text {
    if pairs.is_empty() { return source.to_vec(); }
    let alt: Vec<String> = pairs.iter().map(|(n, _)| escape(&cs(n)).iter().collect()).collect();
    let pat = re(&format!(r"\b(?:{})\b", alt.join("|")));
    sub_with(&pat, source, |t, m| {
        let hit = st(&t[m[0].unwrap()..m[1].unwrap()]);
        cs(&pairs.iter().rev().find(|(n, _)| *n == hit).map(|(_, v)| v.clone()).unwrap_or(hit))
    })
}

fn constant(code: &Code, index: isize, register: &str) -> R<Option<i128>> {
    if index < 0 || index as usize >= code.len() { return Ok(None); }
    let (op, args) = &code[index as usize];
    if args.is_empty() || args[0] != register { return Ok(None); }
    if ["move", "addu", "or"].contains(&op.as_str()) && args[1..].iter().all(|i| i == "$zero") { return Ok(Some(0)); }
    let num = cs(NUMBER);
    if op == "li" && fullmatch(&[&num], 0, &cs(arg(args, 1)?)).is_some() { return Ok(Some(number(&args[1])?)); }
    if (op == "addiu" || op == "ori") && args.len() == 3 && args[1] == "$zero" && fullmatch(&[&num], 0, &cs(&args[2])).is_some() { return Ok(Some(number(&args[2])?)); }
    Ok(None)
}

fn calls(code: &Code) -> R<Vec<(String, Option<i128>)>> {
    let mut found = vec![];
    for (index, (op, args)) in code.iter().enumerate() {
        if op != "jal" || args.is_empty() { continue; }
        let value = constant(code, index as isize + 1, "$a0")?;
        let v = match value { None => constant(code, index as isize - 1, "$a0")?, v => v };
        found.push((args[0].clone(), v));
    }
    Ok(found)
}

fn site(name: &str) -> crate::pyre::Regex {
    re(&format!(r"(?<![\w.>]){}\((\s*)(0x[0-9A-Fa-f]+|\d+)(\s*)\)(?=\s*;)", escape(&cs(name)).iter().collect::<String>()))
}

fn definition(part: &View) -> usize {
    let head = &part.clean[..part.opening];
    let at = [rfind_ch(head, ';', 0, head.len()), rfind_ch(head, '}', 0, head.len())].iter().filter_map(|x| *x).max().map_or(0, |p| p + 1);
    at + (head.len() - at) - super::pattern_repairs::lstrip(&head[at..]).len()
}

fn declare(source: &[char], part: &View, callee: &str, header: &[char], argument: &str) -> Text {
    let c: String = escape(&cs(callee)).iter().collect();
    if re(&format!(r"\b{c}\s*\(")).search(&blank(header), 0).is_some() { return source.to_vec(); }
    let upto = blank(source)[..part.opening].to_vec();
    if rx(&[&cs(&format!(r"^[^\n=]*\b{c}\s*\([^;{{}}()]*\)\s*;"))], MULTILINE).search(&upto, 0).is_some() { return source.to_vec(); }
    let start = rfind_ch(source, '\n', 0, definition(part)).map_or(0, |p| p + 1);
    [source[..start].to_vec(), cs(&format!("void {callee}({argument});\n")), source[start..].to_vec()].concat()
}

fn site_has(body: &[char], callee: &str, value: i128) -> R<bool> {
    for h in site(callee).find_all(body) { if number(&st(grp(body, &h, 2).unwrap()))? == value { return Ok(true); } }
    Ok(false)
}

fn bounds(code: &Code) -> R<Option<(i128, i128)>> {
    let mut found = vec![];
    let num = cs(NUMBER);
    for (index, (op, args)) in code.iter().enumerate() {
        if op != "sltiu" || args.len() != 3 || fullmatch(&[&num], 0, &cs(&args[2])).is_none() { continue; }
        let mut base = 0;
        for (earlier, operands) in code[index.saturating_sub(16)..index].iter().rev() {
            if !operands.is_empty() && operands[0] == args[1] {
                if earlier == "addiu" && operands.len() == 3 && fullmatch(&[&num], 0, &cs(&operands[2])).is_some() { base = -number(&operands[2])?; }
                break;
            }
        }
        if code[index..(index + 9).min(code.len())].iter().any(|(later, operands)| later == "jr" && *operands != ["$ra".to_string()]) {
            found.push((base, number(&args[2])?));
        }
    }
    Ok(if found.len() == 1 { Some(found[0]) } else { None })
}

fn missing_case(source: &[char], name: &[char], code: &Code, callee: &str) -> R<Text> {
    let b = bounds(code)?;
    let part = view(source, name);
    let (Some(b), Some(part)) = (b, part) else { return Ok(source.to_vec()) };
    let body = sl(&part.clean, part.opening, part.end).to_vec();
    let switches = re(r"\bswitch\s*\([^{};]*\)\s*\{").find_all(&body);
    if switches.len() != 1 { return Ok(source.to_vec()); }
    let opening = part.opening + switches[0][1].unwrap() - 1;
    let Some(stop) = close(&part.clean, opening, '{', '}') else { return Ok(source.to_vec()) };
    let inside = sl(&part.clean, opening, stop).to_vec();
    let mut cases = vec![];
    for h in re(r"\bcase\s+(0x[0-9A-Fa-f]+|\d+)\s*:").find_all(&inside) { cases.push(number(&st(grp(&inside, &h, 1).unwrap()))?); }
    let last = b.0 + b.1 - 1;
    if cases.is_empty() || *cases.iter().max().unwrap() != last - 1 || re(r"\bdefault\s*:").search(&inside, 0).is_some() { return Ok(source.to_vec()); }
    let brace = stop - 1;
    if re(r"\bbreak\s*;\s*$").search(sl(&part.clean, opening, brace), 0).is_none() { return Ok(source.to_vec()); }
    let at = rfind_ch(source, '\n', 0, brace).map_or(0, |p| p + 1);
    let seg = sl(source, opening, brace).to_vec();
    let labels = rx(&[&cs(r"^([ \t]*)case\b")], MULTILINE).find_all(&seg);
    let indent: Text = match labels.last() { Some(l) => grp(&seg, l, 1).unwrap().to_vec(), None => cs("    ") };
    let i = st(&indent);
    Ok([source[..at].to_vec(), cs(&format!("{i}case {last}:\n{i}    {callee}();\n{i}    break;\n")), source[at..].to_vec()].concat())
}

fn retarget(source: &[char], name: &[char], code: &Code, header: &[char]) -> R<Text> {
    let calls = calls(code)?;
    let Some(part) = view(source, name) else { return Ok(source.to_vec()) };
    let given: BTreeSet<(String, i128)> = calls.iter().filter_map(|(c, v)| v.map(|v| (c.clone(), v))).collect();
    let targets: BTreeSet<String> = calls.iter().map(|(c, _)| c.clone()).collect();
    let body = sl(&part.clean, part.opening, part.end).to_vec();
    let mut edits: Vec<(usize, usize, Text)> = vec![];
    let mut moved: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for callee in &targets {
        for hit in site(callee).find_all(&body) {
            let value = number(&st(grp(&body, &hit, 2).unwrap()))?;
            if given.contains(&(callee.clone(), value)) { continue; }
            let mut others = vec![];
            for (other, got) in &given { if *got == value && !site_has(&body, other, value)? { others.push(other.clone()); } }
            if others.len() != 1 { continue; }
            let start = part.opening + span(&hit, 0).0;
            edits.push((start, start + callee.chars().count(), cs(&others[0])));
            moved.entry(callee.clone()).or_default().insert(others[0].clone());
        }
    }
    if edits.is_empty() { return Ok(source.to_vec()); }
    let mut result = source.to_vec();
    edits.sort();
    for (start, end, text) in edits.into_iter().rev() {
        result = [sl(&result, 0, start).to_vec(), text, if end >= result.len() { vec![] } else { result[end..].to_vec() }].concat();
    }
    for (callee, others) in &moved {
        let left = view(&result, name).ok_or(())?;
        let c: String = escape(&cs(callee)).iter().collect();
        let remaining = re(&format!(r"(?<![\w.>]){c}\s*\(")).search(sl(&left.clean, left.opening, left.end), 0).is_some();
        let bare: Vec<Option<i128>> = calls_filter(&calls, callee);
        if !remaining && !bare.is_empty() && bare.iter().all(|v| v.is_none()) {
            let pat = rx(&[&cs(&format!(r"^([^\n=]*\b{c}\s*\()\s*[su](?:8|16|32)\s*(\)\s*;)"))], MULTILINE);
            result = sub_with(&pat, &result, |t, m| [grp(t, &m.to_vec(), 1).unwrap().to_vec(), cs("void"), grp(t, &m.to_vec(), 2).unwrap().to_vec()].concat());
            if bare.len() == 1 { result = missing_case(&result, name, code, callee)?; }
        }
        for other in others {
            let p = view(&result, name).ok_or(())?;
            result = declare(&result, &p, other, header, "s32");
        }
    }
    Ok(result)
}

fn calls_filter(calls: &[(String, Option<i128>)], callee: &str) -> Vec<Option<i128>> {
    calls.iter().filter(|(o, _)| o == callee).map(|(_, v)| *v).collect()
}

fn exit_call(code: &Code, labels: &HashMap<String, usize>) -> R<Option<(String, Vec<i128>)>> {
    let back: Vec<usize> = code.iter().enumerate()
        .filter(|(index, (op, args))| is_branch(op) && !args.is_empty() && labels.get(args.last().unwrap()).copied().unwrap_or(code.len()) <= *index)
        .map(|(i, _)| i).collect();
    let Some(&lastback) = back.last() else { return Ok(None) };
    let mut values: BTreeMap<String, i128> = BTreeMap::new();
    let (mut call, mut finished) = (None::<String>, false);
    let mut index = lastback + 1;
    let num = cs(NUMBER);
    while index < code.len() {
        let (op, args) = &code[index];
        if op == "jr" || (op == "lw" && !args.is_empty() && args[0] == "$ra") { break; }
        if op == "jal" {
            if call.is_some() || index + 1 >= code.len() { return Ok(None); }
            call = Some(arg(args, 0)?.clone());
            let slot = &code[index + 1];
            if !slot.1.is_empty() && ARGUMENTS.contains(&slot.1[0].as_str()) {
                let Some(v) = constant(code, index as isize + 1, &slot.1[0])? else { return Ok(None) };
                values.insert(slot.1[0].clone(), v);
            }
            index += 2;
            finished = true;
            continue;
        }
        if finished || args.is_empty() {
            if op != "nop" { return Ok(None); }
        } else if ARGUMENTS.contains(&args[0].as_str()) {
            let up = if op == "lui" { upper(arg(args, 1)?)? } else { None };
            if let Some(u) = up {
                values.insert(args[0].clone(), u << 16);
            } else if (op == "ori" || op == "addiu") && arg(args, 1)? == &args[0] && values.contains_key(&args[0]) {
                let a2 = cs(arg(args, 2)?);
                if let Some(low) = fullmatch(&[&cs(r"\(\s*(0x[0-9A-Fa-f]+)\s*&\s*0xFFFF\s*\)")], 0, &a2) {
                    let v = number(&st(grp(&a2, &low, 1).unwrap()))? & 0xFFFF;
                    *values.get_mut(&args[0]).unwrap() |= v;
                } else if fullmatch(&[&num], 0, &a2).is_some() {
                    *values.get_mut(&args[0]).unwrap() += number(&args[2])?;
                } else { return Ok(None); }
            } else if let Some(v) = constant(code, index as isize, &args[0])? {
                values.insert(args[0].clone(), v);
            } else { return Ok(None); }
        }
        index += 1;
    }
    let Some(call) = call else { return Ok(None) };
    let keys: Vec<&String> = values.keys().collect();
    let want: Vec<String> = ARGUMENTS[..values.len()].iter().map(|s| s.to_string()).collect();
    if keys.iter().map(|k| (*k).clone()).collect::<Vec<_>>() != want { return Ok(None); }
    Ok(Some((call, want.iter().map(|r| values[r]).collect())))
}

fn append_exit_call(source: &[char], name: &[char], code: &Code, labels: &HashMap<String, usize>) -> R<Text> {
    let found = exit_call(code, labels)?;
    let part = view(source, name);
    let n: String = escape(name).iter().collect();
    let (Some((callee, values)), Some(part)) = (found, part) else { return Ok(source.to_vec()) };
    if re(&format!(r"\bvoid\s+{n}\s*\(")).search(&part.clean[..part.opening], 0).is_none() { return Ok(source.to_vec()); }
    let brace = rfind_ch(&part.clean, '}', part.opening, part.end).ok_or(())?;
    let tail = super::pattern_repairs::rstrip(sl(&part.clean, part.opening, brace)).to_vec();
    if re(r"(?:\}\s*while\s*\(.*\)\s*;|\})$").search(&tail, 0).is_none() { return Ok(source.to_vec()); }
    if re(r"\breturn\b").search(&tail, 0).is_some() { return Ok(source.to_vec()); }
    // the call may already be there, inside the block the body ends with
    let written = re(&format!(r"\b{}\s*\(", st(&escape(&cs(&callee))))).find_all(sl(&part.clean, part.opening, part.end)).len();
    if written >= code.iter().filter(|(op, args)| op == "jal" && args.first() == Some(&callee)).count() {
        return Ok(source.to_vec());
    }
    let arguments: Vec<String> = values.iter().map(|&v| if v > 0xFFFF { format!("0x{v:08X}") } else { v.to_string() }).collect();
    let seg = sl(source, part.opening, brace).to_vec();
    let indent = match re(r"\n([ \t]+)\S").search(&seg, 0) { Some(m) => st(grp(&seg, &m, 1).unwrap()), None => "    ".into() };
    let at = part.opening + tail.len();
    Ok([source[..at].to_vec(), cs(&format!("\n{indent}{callee}({});", arguments.join(", "))), source[at..].to_vec()].concat())
}

fn variants_inner(source: &[char], name: &[char], asm: &[char], header: &[char]) -> R<Vec<(String, Text)>> {
    let Some(_) = view(source, name) else { return Ok(vec![]) };
    if asm.is_empty() { return Ok(vec![]); }
    let (code, labels) = instructions(asm);
    if code.is_empty() || code.len() > 4096 { return Ok(vec![]); }
    let singles_all = [
        (FAMILY_GLOBAL, rename(source, &stale_globals(source, asm, &code)?)),
        (FAMILY_CALL, retarget(source, name, &code, header)?),
        (FAMILY_EXIT, append_exit_call(source, name, &code, &labels)?),
    ];
    let singles: Vec<(String, Text)> = singles_all.into_iter().filter(|(_, c)| c != source).map(|(f, c)| (f.to_string(), c)).collect();
    if singles.is_empty() { return Ok(vec![]); }
    let mut whole = retarget(source, name, &code, header)?;
    for (_, child) in renamed_callee_refresh::variants(&whole.clone(), name, asm) { whole = child; }
    whole = rename(&whole, &stale_globals(&whole, asm, &code)?);
    whole = append_exit_call(&whole, name, &code, &labels)?;
    let mut out = vec![];
    if !singles.iter().any(|(_, c)| *c == whole) { out.push((FAMILY.to_string(), whole)); }
    out.extend(singles);
    let _ = find;
    Ok(out)
}

/// `variants(source, name, asm, header)`; `None` where Python raises.
pub fn variants(source: &[char], name: &[char], asm: &[char], header: &[char]) -> Option<Vec<(String, Text)>> {
    variants_inner(source, name, asm, header).ok()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "adapted_body_refresh.variants" => Some(match variants(&text(a[0]), &text(a[1]), &text(a[2]), &text(a[3])) {
            Some(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
            None => "ni".into(),
        }),
        _ => None,
    }
}
