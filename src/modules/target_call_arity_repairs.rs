//! target_call_arity_repairs.py: a call's argument count from the target's own setup of the argument registers before it.
//! Public: [`calls`]`(asm, consumed, through)`, [`variants`]`(source, name, asm)` and [`measured_variants`]`(source, name, asm,
//! rows, header)`. Complete. `None` (`ni`) only where the Python raises (an `int` it rejects or beyond `i128`, a call whose
//! parenthesis `close` never finds). `calls` answers `[(callee, [[register, value]...])]` (the dict in insertion order; a
//! value is `none`, an integer or a symbol name).
use super::csource::{blank, find, splitlines, sub};
use super::m2cfix::split_top_level;
use super::pattern_repairs::{close, close_paren, finditer, group, lstrip, re, re_m, rstrip, slice, span, find_text};
use super::wave3_m_util::{fullmatch, int0, strip};
use super::{cs, escape};
use std::collections::BTreeSet;

type Text = Vec<char>;
type Out = Vec<(String, Text)>;
type R<T> = Option<T>;

const FAMILY: &str = "target_call_arity";
const IDENT: &str = r"[A-Za-z_]\w*";
const ARGREG: [&str; 4] = ["a0", "a1", "a2", "a3"];
const STORES: [&str; 16] = ["sb", "sh", "sw", "sd", "sc", "scd", "swl", "swr", "sdl", "sdr", "swc1", "sdc1", "swc2", "sdc2", "s.s", "s.d"];
const COPIES: [&str; 4] = ["move", "addu", "or", "daddu"];
const NOT_CALLS: [&str; 9] = ["if", "while", "for", "switch", "return", "sizeof", "M2C_FIELD", "M2C_ERROR", "M2C_BITWISE"];

#[derive(Clone, PartialEq, Debug)]
pub enum V {
    Int(i128),
    Sym(Text),
}
pub type Written = Vec<(Text, Option<V>)>;

fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn full(p: &str, t: &[char]) -> Option<Vec<Option<usize>>> {
    fullmatch(&[&cs(p)], 0, t)
}
fn has(p: &str, t: &[char]) -> bool {
    re(p).search(t, 0).is_some()
}
fn gt(t: &[char], m: &[Option<usize>], k: usize) -> Option<Text> {
    match (m[2 * k], m[2 * k + 1]) {
        (Some(a), Some(b)) => Some(t[a..b].to_vec()),
        _ => None,
    }
}
fn starts_any(op: &str, prefixes: &[&str]) -> bool {
    prefixes.iter().any(|p| op.starts_with(p))
}
fn int_auto(t: &[char]) -> R<i128> {
    let (neg, rest) = match t.first() {
        Some('-') => (true, &t[1..]),
        _ => (false, t),
    };
    let v = i128::try_from(int0(rest).ok()??).ok()?;
    Some(if neg { -v } else { v })
}
fn argreg_index(r: &str) -> Option<usize> {
    ARGREG.iter().position(|x| *x == r)
}
fn wset(w: &mut Written, k: &str, v: Option<V>) {
    match w.iter_mut().find(|(n, _)| st(n) == k) {
        Some(e) => e.1 = v,
        None => w.push((cs(k), v)),
    }
}
fn wpop(w: &mut Written, k: &str) {
    w.retain(|(n, _)| st(n) != k);
}
fn wget<'a>(w: &'a Written, k: &str) -> Option<&'a Option<V>> {
    w.iter().find(|(n, _)| st(n) == k).map(|(_, v)| v)
}
fn max_count(w: &Written) -> usize {
    w.iter().filter_map(|(n, _)| argreg_index(&st(n)).map(|i| i + 1)).max().unwrap_or(0)
}

/// `_instructions(asm)`: `(op, args)` of each instruction line.
pub fn instructions(asm: &[char]) -> Vec<(String, Text)> {
    let line_re = re(r"^\s*(?:/\*.*?\*/)?\s*([a-z][\w.]*)\s*([^\n]*)$");
    let mut out = vec![];
    for line in splitlines(asm) {
        let Some(m) = line_re.match_at(line, 0) else { continue };
        let stripped = strip(line);
        let skip = stripped.starts_with(&cs(".")) || stripped.starts_with(&cs("glabel")) || stripped.starts_with(&cs("endlabel"));
        let op = st(&gt(line, &m, 1).unwrap());
        if !skip && !op.ends_with(':') {
            out.push((op, strip(&gt(line, &m, 2).unwrap()).to_vec()));
        }
    }
    out
}

fn writes(op: &str) -> bool {
    !STORES.contains(&op) && !starts_any(op, &["b", "j"])
}

fn regs_of(args: &[char]) -> Vec<String> {
    re(r"\$(\w+)").find_all(args).iter().map(|m| st(&args[m[2].unwrap()..m[3].unwrap()])).collect()
}

fn scratch(op: &str, args: &[char], written: &mut Written) {
    let registers = regs_of(args);
    if registers.len() < 2 || !ARGREG.contains(&registers[0].as_str()) || !writes(op) || starts_any(op, &["l", "m"]) {
        return;
    }
    if op == "move" || (COPIES.contains(&op) && registers[1..].iter().any(|r| r == "zero")) {
        return;
    }
    let first = argreg_index(&registers[0]).unwrap();
    for read in &registers[1..] {
        if let Some(i) = argreg_index(read) {
            if i > first {
                wpop(written, read);
            }
        }
    }
}

fn constant(op: &str, args: &[char], bases: &[(Text, Text)]) -> R<Option<V>> {
    if ["lb", "lbu", "lh", "lhu", "lw"].contains(&op) {
        if let Some(load) = full(r"\$\w+\s*,\s*(?:%lo\(\s*(\w+)\s*\)|(?:0x0|0)?)\(\$(\w+)\)", args) {
            if let Some(sym) = gt(args, &load, 1) {
                return Some(Some(V::Sym(sym)));
            }
            let base = gt(args, &load, 2).unwrap();
            return Some(bases.iter().find(|(k, _)| *k == base).map(|(_, v)| V::Sym(v.clone())));
        }
    }
    if ["addiu", "ori", "daddiu"].contains(&op) {
        if let Some(m) = full(r"\$\w+\s*,\s*\$zero\s*,\s*(-?(?:0x[0-9a-fA-F]+|\d+))", args) {
            return Some(Some(V::Int(int_auto(&gt(args, &m, 1).unwrap())?)));
        }
    }
    if op == "move" && full(r"\$\w+\s*,\s*\$zero", args).is_some() {
        return Some(Some(V::Int(0)));
    }
    if ["addu", "or", "daddu"].contains(&op) && full(r"\$\w+\s*,\s*\$zero\s*,\s*\$zero", args).is_some() {
        return Some(Some(V::Int(0)));
    }
    Some(None)
}

fn argument(op: &str, args: &[char], bases: &[(Text, Text)], written: &Written) -> R<Option<V>> {
    let mut value = constant(op, args, bases)?;
    let copied = if ["addu", "or", "daddu", "move"].contains(&op) { full(r"\$\w+\s*,\s*\$(a[0-3])(?:\s*,\s*\$zero)?", args) } else { None };
    if value.is_none() {
        if let Some(c) = copied {
            let dollars = args.iter().filter(|x| **x == '$').count();
            if (op == "move") == (dollars == 2) {
                let reg = st(&gt(args, &c, 1).unwrap());
                value = match wget(written, &reg) {
                    Some(Some(V::Int(i))) => Some(V::Int(*i)),
                    _ => None,
                };
            }
        }
    }
    Some(value)
}

/// `calls(asm, consumed=False, through=False)`.
pub fn calls(asm: &[char], consumed: bool, through: bool) -> R<Vec<(Text, Written)>> {
    let mut found: Vec<(Text, Written)> = vec![];
    let mut written: Written = vec![];
    let mut pending: Option<Text> = None;
    let mut bases: Vec<(Text, Text)> = vec![];
    let dest_re = re(r"\$(\w+)");
    for (op, args) in instructions(asm) {
        let dest: Option<String> = dest_re.match_at(&args, 0).map(|m| st(&gt(&args, &m, 1).unwrap()));
        let mut float_dest: Option<String> = if dest.is_some() && op != "swc1" && op != "sdc1" && !starts_any(&op, &["b", "j"]) { dest.clone() } else { None };
        if op == "mtc1" || op == "dmtc1" {
            float_dest = full(r"\$\w+\s*,\s*\$(\w+)", &args).map(|m| st(&gt(&args, &m, 1).unwrap()));
        }
        if let Some(fd) = &float_dest {
            let target = match fd.as_str() {
                "f12" | "fa0" => Some("a0"),
                "f14" | "fa1" => Some("a1"),
                _ => None,
            };
            if let Some(t) = target {
                wset(&mut written, t, None);
            }
        }
        if (dest.is_some() && writes(&op)) || op == "jal" {
            let held = if op == "addiu" { full(r"\$(\w+)\s*,\s*\$\1\s*,\s*%lo\(\s*(\w+)\s*\)", &args) } else { None };
            if let Some(h) = held {
                let (k, v) = (gt(&args, &h, 1).unwrap(), gt(&args, &h, 2).unwrap());
                match bases.iter_mut().find(|(a, _)| *a == k) {
                    Some(e) => e.1 = v,
                    None => bases.push((k, v)),
                }
            } else if let Some(d) = &dest {
                if op != "lui" {
                    bases.retain(|(a, _)| st(a) != *d);
                }
            }
        }
        if let Some(p) = pending.take() {
            if consumed {
                scratch(&op, &args, &mut written);
            }
            if let Some(d) = &dest {
                if ARGREG.contains(&d.as_str()) && writes(&op) {
                    let v = argument(&op, &args, &bases, &written)?;
                    wset(&mut written, d, v);
                }
            }
            found.push((p, std::mem::take(&mut written)));
            continue;
        }
        if op == "jal" {
            let head: Text = args.split(|c| *c == '+').next().unwrap_or(&[]).to_vec();
            pending = Some(strip(&head).to_vec());
            continue;
        }
        let store = starts_any(&op, &["sw", "sh", "sb", "sd", "swc1", "sdc1"]);
        if through && starts_any(&op, &["lw", "lh", "lb", "sw", "sh", "sb", "ld", "sd"]) {
            if let Some(b) = re(r"\(\$(\w+)\)\s*$").search(&args, 0) {
                let base = st(&gt(&args, &b, 1).unwrap());
                if ARGREG.contains(&base.as_str()) {
                    wpop(&mut written, &base);
                }
            }
        }
        if consumed {
            scratch(&op, &args, &mut written);
            let operands = regs_of(&args);
            if store && !operands.is_empty() && op != "swc1" && op != "sdc1" {
                wpop(&mut written, &operands[0]);
            } else if op.starts_with('b') && op != "b" {
                for read in operands.iter().take(2) {
                    wpop(&mut written, read);
                }
            }
        }
        if let Some(d) = &dest {
            if !store && !ARGREG.contains(&d.as_str()) && !starts_any(&op, &["b", "j"]) {
                for read in regs_of(&args).iter().skip(1) {
                    if ARGREG.contains(&read.as_str()) && read != d {
                        wpop(&mut written, read);
                    }
                }
            }
            if ARGREG.contains(&d.as_str()) && !store && !(consumed && starts_any(&op, &["b", "j"])) {
                let v = argument(&op, &args, &bases, &written)?;
                wset(&mut written, d, v);
            }
        }
    }
    Some(found)
}

fn number(v: &V) -> String {
    match v {
        V::Sym(s) => st(s),
        V::Int(i) => {
            if *i > 9 { format!("0x{i:X}") } else { i.to_string() }
        }
    }
}

/// `_offset(inner, count)`.
fn offset(inner: &[char], count: usize) -> usize {
    let (mut depth, mut seen) = (0i64, 0usize);
    for (i, ch) in inner.iter().enumerate() {
        depth += "([{".contains(*ch) as i64 - ")]}".contains(*ch) as i64;
        if depth == 0 && *ch == ',' {
            seen += 1;
            if seen == count {
                return if count > 0 { i } else { 0 };
            }
        }
    }
    if count == 0 { 0 } else { inner.len() }
}

fn split_args(inner: &[char]) -> Vec<Text> {
    if strip(inner).is_empty() { vec![] } else { split_top_level(inner) }
}

fn float_parameters(clean: &[char], callee: &[char], opening: usize) -> BTreeSet<usize> {
    let pattern = format!(r"^[^\n;{{}}]*\b{}\s*\(([^()]*)\)\s*;", st(&escape(callee)));
    let region = slice(clean, 0, opening);
    let Some(proto) = re_m(&pattern).search(region, 0) else { return BTreeSet::new() };
    let params = group(region, &proto, 1);
    params
        .split(|c| *c == ',')
        .enumerate()
        .filter(|(_, p)| !p.contains(&'*') && has(r"\b(?:float|double|f32|f64)\b", p))
        .map(|(i, _)| i)
        .collect()
}

fn plain_locals(body: &[char]) -> BTreeSet<Text> {
    let mut found = BTreeSet::new();
    let pat = re_m(&format!(
        r"^[ \t]*((?:(?:unsigned|signed|struct|const|volatile|register)\s+)*{IDENT})[ \t]+\**[ \t]*({IDENT})\s*;"
    ));
    for m in pat.find_all(body) {
        let t = group(body, &m, 1);
        let ts = st(t);
        if !["return", "goto", "else"].contains(&ts.as_str()) && !ts.starts_with("volatile") && !ts.contains(" volatile") {
            found.insert(group(body, &m, 2).to_vec());
        }
    }
    found
}

fn mixed_drop_safe(clean: &[char], shapes: &[(usize, Vec<Text>)], dropped: usize, plain: &BTreeSet<Text>) -> bool {
    let counts: BTreeSet<usize> = shapes.iter().map(|s| s.0).collect();
    if counts.len() != 1 || dropped == 0 || dropped == shapes.len() {
        return false;
    }
    let count = *counts.iter().next().unwrap();
    if count == 0 || shapes.iter().any(|(_, a)| a.len() < count || a.len() > count + 1) {
        return false;
    }
    for (_, args) in shapes {
        if args.len() == count {
            continue;
        }
        let extra = strip(args.last().unwrap()).to_vec();
        if plain.contains(&extra) {
            continue;
        }
        let es = st(&escape(&extra));
        if full(IDENT, &extra).is_none()
            || !has(&format!(r"\bextern\s+void\s*\*\s*{es}\s*;"), clean)
            || has(&format!(r"\bvolatile\b[^;]*\b{es}\b"), clean)
            || re_m(&format!(r"^\s*#\s*define\s+{es}\b")).search(clean, 0).is_some()
        {
            return false;
        }
    }
    true
}

fn prototype(text: &[char], callee: &[char], name: &[char], change: &str) -> R<Text> {
    let clean = blank(text);
    let sp = find(text, name);
    let outside_end = sp.map_or(text.len(), |s| s.0);
    let ce = st(&escape(callee));
    let region = slice(&clean, 0, outside_end);
    let Some(proto) = re_m(&format!(r"^[^\n;{{}}]*\b{ce}\s*\(([^()]*)\)\s*;")).search(region, 0) else { return Some(text.to_vec()) };
    let pt = group(region, &proto, 1);
    if strip(pt).is_empty() || strip(pt) == cs("...").as_slice() || super::pattern_repairs::contains(pt, "...") {
        return Some(text.to_vec());
    }
    let mut params: Vec<Text> = if strip(pt) != cs("void").as_slice() { pt.split(|c| *c == ',').map(|p| strip(p).to_vec()).collect() } else { vec![] };
    let after = sp.map_or(&clean[0..0], |s| &clean[s.0.min(clean.len())..]);
    let Some(call) = re(&format!(r"\b{ce}\s*\(")).search(after, 0) else { return Some(text.to_vec()) };
    let at = sp.unwrap().0 + call[1].unwrap() - 1;
    let end = close_paren(&clean, at)?;
    let inner = slice(&clean, at + 1, end.checked_sub(1)?);
    let count = split_args(inner).len();
    if change == "add" {
        while params.len() < count {
            params.push(cs("s32"));
        }
    } else {
        params.truncate(count);
    }
    let new: Text = if params.is_empty() { cs("void") } else { params.join(&cs(", ")[..]) };
    let (a, b) = span(&proto, 1);
    let mut out = text[..a].to_vec();
    out.extend(new);
    out.extend_from_slice(&text[b..]);
    Some(out)
}

fn declared_arguments(text: &[char], name: &[char], clean: &[char], edits: &[(usize, usize, Text)], asm: &[char]) -> Option<Text> {
    let mut lines: Vec<String> = vec![];
    for (_, _, added) in edits {
        for m in re(r"(?<![\w.])[A-Za-z_]\w*").find_all(added) {
            let symbol = st(&added[m[0].unwrap()..m[1].unwrap()]);
            let load = re(&format!(r"\b(lb|lbu|lh|lhu|lw)\s+\$\w+\s*,\s*%lo\(\s*{symbol}\s*\)")).search(asm, 0);
            if let Some(l) = load {
                if !has(&format!(r"(?<![\w.>]){symbol}(?!\w)"), clean) {
                    let kind = match st(group(asm, &l, 1)).as_str() {
                        "lb" => "s8",
                        "lbu" => "u8",
                        "lh" => "s16",
                        "lhu" => "u16",
                        _ => "s32",
                    };
                    let line = format!("extern {kind} {symbol};\n");
                    if !lines.contains(&line) {
                        lines.push(line);
                    }
                }
            }
        }
    }
    let sp = find(text, name)?;
    if lines.is_empty() {
        return None;
    }
    let at = text[..sp.0].iter().rposition(|c| *c == '\n').map_or(0, |p| p + 1);
    let mut out = text[..at].to_vec();
    out.extend(cs(&lines.concat()));
    out.extend_from_slice(&text[at..]);
    Some(out)
}

fn tail_merged(source: &[char], name: &[char], clean: &[char], callee: &[char], parens: &[usize], wanted: &[Written]) -> R<Option<Text>> {
    if parens.len() < wanted.len() || wanted.is_empty() {
        return Some(None);
    }
    let counts: BTreeSet<usize> = wanted.iter().map(max_count).collect();
    if counts.len() != 1 {
        return Some(None);
    }
    let count = *counts.iter().next().unwrap();
    if count == 0 {
        return Some(None);
    }
    let mut edits: Vec<(usize, usize)> = vec![];
    let mut extras: BTreeSet<Vec<Text>> = BTreeSet::new();
    for paren in parens {
        let closing = close_paren(clean, *paren)?;
        let inner = slice(clean, paren + 1, closing.checked_sub(1)?);
        let args = split_args(inner);
        if !(count < args.len() && args.len() <= 4) {
            return Some(None);
        }
        extras.insert(args[count..].iter().map(|a| strip(a).to_vec()).collect());
        edits.push((paren + 1 + offset(inner, count), closing - 1));
    }
    if extras.len() != 1 {
        return Some(None);
    }
    let first = extras.iter().next().unwrap();
    if first.iter().any(|a| full(r"(?&)?\s*[A-Za-z_][\w.]*|-?(?:0[xX][0-9A-Fa-f]+|\d+)", a).is_none()) {
        return Some(None);
    }
    let start = find(source, name)?.0;
    let opening = clean[start.min(clean.len())..].iter().position(|c| *c == '{').map(|p| start + p);
    let Some(opening) = opening else { return Some(None) };
    if !float_parameters(clean, callee, opening).is_empty() {
        return Some(None);
    }
    let mut text = source.to_vec();
    let mut sorted = edits.clone();
    sorted.sort();
    sorted.reverse();
    for (a, b) in sorted {
        text = [&text[..a], &text[b..]].concat();
    }
    Some(Some(prototype(&text, callee, name, "drop")?))
}

type Edits = Vec<(usize, usize, Text)>;

fn variants_inner(source: &[char], name: &[char], asm: &[char], clean: &[char], opening: usize, end: usize, jals: &[(Text, Written)]) -> R<Out> {
    let mut targets: Vec<(Text, Vec<Written>)> = vec![];
    for (callee, regs) in jals {
        match targets.iter_mut().find(|(k, _)| k == callee) {
            Some(e) => e.1.push(regs.clone()),
            None => targets.push((callee.clone(), vec![regs.clone()])),
        }
    }
    let region = slice(clean, opening, end);
    let mut every: Vec<(Text, usize, usize)> = vec![];
    for m in re(&format!(r"\b({IDENT})\s*\(")).find_all(region) {
        let n = region[m[2].unwrap()..m[3].unwrap()].to_vec();
        if !NOT_CALLS.contains(&st(&n).as_str()) && st(&n) != "do" {
            every.push((n, opening + m[0].unwrap(), opening + m[1].unwrap()));
        }
    }
    let key = |e: &(Text, usize, usize)| close_paren(clean, e.2 - 1).unwrap_or(0);
    every.sort_by_key(key);
    let has_target = |t: &Vec<(Text, Vec<Written>)>, n: &Text| t.iter().any(|(k, _)| k == n);
    let by_order = every.len() == jals.len() && every.iter().zip(jals).all(|(m, j)| !has_target(&targets, &m.0) || m.0 == j.0);
    let mut sites: Vec<(Text, Vec<usize>)> = vec![];
    let mut order_extra: Vec<(Text, Vec<Written>)> = vec![];
    for (k, m) in every.iter().enumerate() {
        if has_target(&targets, &m.0) || by_order {
            let paren = m.2 - 1;
            match sites.iter_mut().find(|(n, _)| *n == m.0) {
                Some(e) => e.1.push(paren),
                None => sites.push((m.0.clone(), vec![paren])),
            }
            if by_order && !has_target(&targets, &m.0) {
                match order_extra.iter_mut().find(|(n, _)| *n == m.0) {
                    Some(e) => e.1.push(jals[k].1.clone()),
                    None => order_extra.push((m.0.clone(), vec![jals[k].1.clone()])),
                }
            }
        }
    }
    for (n, v) in order_extra {
        match targets.iter_mut().find(|(k, _)| *k == n) {
            Some(e) => e.1.extend(v),
            None => targets.push((n, v)),
        }
    }
    let mut result: Out = vec![];
    let known = |r: &Out, t: &Text| r.iter().any(|(_, x)| x == t);
    for (callee, parens) in &sites {
        let wanted = &targets.iter().find(|(k, _)| k == callee).unwrap().1;
        if parens.len() != wanted.len() {
            if let Some(text) = tail_merged(source, name, clean, callee, parens, wanted)? {
                if !text.is_empty() && !known(&result, &text) {
                    result.push((FAMILY.to_string(), text));
                }
            }
            continue;
        }
        let mut add: Option<Edits> = Some(vec![]);
        let mut drop: Edits = vec![];
        let mut call_shapes: Vec<(usize, Vec<Text>)> = vec![];
        for (paren, regs) in parens.iter().zip(wanted) {
            let closing = close_paren(clean, *paren)?;
            let inner = slice(clean, paren + 1, closing.checked_sub(1)?);
            let args = split_args(inner);
            let count = max_count(regs);
            call_shapes.push((count, args.clone()));
            if args.len() < count && count <= 4 {
                let missing: Vec<Option<V>> = (args.len()..count).map(|i| wget(regs, ARGREG[i]).cloned().flatten()).collect();
                if missing.iter().any(|v| v.is_none()) {
                    add = None;
                } else if let Some(a) = add.as_mut() {
                    let text: String = missing
                        .iter()
                        .enumerate()
                        .map(|(k, v)| format!("{}{}", if !args.is_empty() || k > 0 { ", " } else { "" }, number(v.as_ref().unwrap())))
                        .collect();
                    a.push((closing - 1, closing - 1, cs(&text)));
                }
            } else if count < args.len() && args.len() <= 4 && matches!(&add, Some(a) if a.is_empty()) {
                drop.push((paren + 1 + offset(inner, count), closing - 1, vec![]));
            }
        }
        let float_params = float_parameters(clean, callee, opening);
        if call_shapes.iter().any(|(count, args)| float_params.iter().any(|i| *i >= *count && *i < args.len())) {
            drop = vec![];
        }
        let mixed = mixed_drop_safe(clean, &call_shapes, drop.len(), &plain_locals(slice(clean, opening, end)));
        let drop_edits: Option<Edits> = if drop.len() == parens.len() || mixed { Some(drop.clone()) } else { None };
        for (edits, change) in [(add.clone(), "add"), (drop_edits, "drop")] {
            let Some(edits) = edits.filter(|e| !e.is_empty()) else { continue };
            let mut text = source.to_vec();
            let mut ordered = edits.clone();
            ordered.sort_by_key(|e| e.0);
            ordered.reverse();
            // `sorted(edits, reverse=True, key=first)` keeps equal keys in their original order; positions are distinct here
            for (a, b, t) in &ordered {
                text = if change == "add" { [&text[..*a], &t[..], &text[*a..]].concat() } else { [&text[..*a], &text[*b..]].concat() };
            }
            let text = prototype(&text, callee, name, change)?;
            if !text.is_empty() && text != source && !known(&result, &text) {
                result.push((FAMILY.to_string(), text.clone()));
                let declared = if change == "add" { declared_arguments(&text, name, clean, &edits, asm) } else { None };
                if let Some(d) = declared {
                    if !known(&result, &d) {
                        result.push((FAMILY.to_string(), d));
                    }
                }
                let symbols: BTreeSet<Text> = re(r"\baddiu\s+\$(\w+)\s*,\s*\$\1\s*,\s*%lo\(\s*(\w+)\s*\)")
                    .find_all(asm)
                    .iter()
                    .map(|m| group(asm, m, 2).to_vec())
                    .collect();
                let hit = edits.iter().any(|(_, _, t)| symbols.iter().any(|s| super::pattern_repairs::find_text(t, s, 0).is_some()));
                if change == "add" && hit {
                    let both = super::symbol_base_repairs::variants(&text, name, &[]).ok()?;
                    for (_, b) in both.into_iter().take(3) {
                        if !known(&result, &b) {
                            result.push((FAMILY.to_string(), b));
                        }
                    }
                }
            }
        }
    }
    Some(result)
}

/// The most argument registers any call of `name` sets in its own block (the delay slot included): a self-call often
/// stands after loops that used `$a2` and `$a3` as scratch, which counting every write since the last call takes for
/// arguments.
fn block_arguments(asm: &[char], name: &[char]) -> usize {
    let text: String = asm.iter().collect();
    let lines: Vec<&str> = text.lines().map(|l| l.rsplit("*/").next().unwrap_or("").trim()).filter(|l| !l.is_empty()).collect();
    let target: String = name.iter().collect();
    let sets = |line: &str| -> usize {
        let mut words = line.split_whitespace();
        let op = words.next().unwrap_or("");
        if op.starts_with('s') && matches!(op, "sw" | "sh" | "sb" | "sd" | "swc1" | "sdc1" | "swl" | "swr") {
            return 0;
        }
        match words.next().map(|w| w.trim_end_matches(',')) {
            Some("$a0") => 1,
            Some("$a1") => 2,
            Some("$a2") => 3,
            Some("$a3") => 4,
            _ => 0,
        }
    };
    let branch = |line: &str| line.starts_with('b') && !line.starts_with("break") || line.starts_with('j');
    let mut most = 0;
    for (at, line) in lines.iter().enumerate() {
        if line.split_whitespace().collect::<Vec<_>>() != ["jal", target.as_str()] {
            continue;
        }
        most = most.max(lines.get(at + 1).map_or(0, |l| sets(l)));
        for before in lines[..at].iter().rev() {
            if before.ends_with(':') || before.starts_with("glabel") || branch(before) {
                break;
            }
            most = most.max(sets(before));
        }
    }
    most
}

/// A call of the function to itself that passes more than the target sets: the definition loses the same parameters
/// as the calls, or the trimmed calls do not compile. The count is the most any self-call sets, as a register that
/// already holds its argument is not set again. A dropped parameter may only have been copied to a local that the
/// dropped arguments passed.
fn own_arity(source: &[char], name: &[char], clean: &[char], opening: usize, end: usize, asm: &[char]) -> Option<Text> {
    let count = block_arguments(asm, name);
    let head = re(&format!(r"\b{}\s*\(", st(&escape(name)))).find_all(&clean[..opening]).last()?[1]?;
    let shut = close_paren(clean, head - 1)?.checked_sub(1)?;
    let params = split_args(slice(clean, head, shut));
    if count == 0 || count > 4 || params.len() <= count || params.len() > 4 {
        return None;
    }
    let mut edits: Edits = vec![(head + offset(slice(clean, head, shut), count), shut, vec![])];
    let body = slice(clean, opening, end);
    let mut gone: Vec<(usize, usize)> = vec![];
    for m in re(&format!(r"\b{}\s*\(", st(&escape(name)))).find_all(body) {
        let from = opening + m[1]?;
        let to = close_paren(clean, from - 1)?.checked_sub(1)?;
        let args = split_args(slice(clean, from, to));
        if args.len() < count {
            return None;
        }
        if args.len() > count {
            let cut = from + offset(slice(clean, from, to), count);
            edits.push((cut, to, vec![]));
            gone.push((cut, to));
        }
    }
    let uses = |word: &[char], gone: &[(usize, usize)]| -> Vec<usize> {
        re(&format!(r"(?<![\w.>]){}\b", st(&escape(word))))
            .find_all(body)
            .iter()
            .filter_map(|m| Some(opening + m[0]?))
            .filter(|&at| !gone.iter().any(|&(a, b)| a <= at && at < b))
            .collect()
    };
    for param in &params[count..] {
        let parameter: Text = param.iter().rev().take_while(|c| c.is_alphanumeric() || **c == '_').copied().collect::<Vec<_>>().into_iter().rev().collect();
        let mut copies: Vec<Text> = vec![];
        for at in uses(&parameter, &gone) {
            let line = clean[..at].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
            let stop = clean[at..].iter().position(|&c| c == '\n').map_or(clean.len(), |p| at + p + 1);
            let text = slice(clean, line, stop);
            let copy = full(&format!(r"\s*({IDENT})\s*=\s*{}\s*;\s*", st(&escape(&parameter))), text)?;
            copies.push(group(text, &copy, 1).to_vec());
            edits.push((line, stop, vec![]));
            gone.push((line, stop));
        }
        for copy in copies {
            let left = uses(&copy, &gone);
            let [declared] = left[..] else { return None };
            let line = clean[..declared].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
            let stop = clean[declared..].iter().position(|&c| c == '\n').map_or(clean.len(), |p| declared + p + 1);
            full(&format!(r"\s*{IDENT}[\w \t*]*[ \t*]{}\s*;\s*", st(&escape(&copy))), slice(clean, line, stop))?;
            edits.push((line, stop, vec![]));
        }
    }
    // A prototype above the definition says the same.
    for m in re(&format!(r"\b{}\s*\(", st(&escape(name)))).find_all(&clean[..head - 1]) {
        let from = m[1]?;
        let to = close_paren(clean, from - 1)?.checked_sub(1)?;
        if split_args(slice(clean, from, to)).len() > count {
            edits.push((from + offset(slice(clean, from, to), count), to, vec![]));
        }
    }
    edits.sort_by_key(|e| e.0);
    let mut text = source.to_vec();
    for (a, b, _) in edits.iter().rev() {
        text.drain(*a..*b);
    }
    Some(text)
}

fn leading_pointer(source: &[char], name: &[char], clean: &[char], opening: usize, end: usize, prepared: &[(Text, Written)]) -> R<Out> {
    let sp = find(source, name)?;
    let region = slice(clean, sp.0, opening);
    let Some(signature) = re(&format!(r"\b{}\s*\(([^()]*)\)", st(&escape(name)))).search(region, 0) else { return Some(vec![]) };
    let sig = group(region, &signature, 1);
    let pointers: BTreeSet<Text> = re(&format!(r"\bvoid\s*\*\s*({IDENT})\s*(?=,|$)")).find_all(sig).iter().map(|m| group(sig, m, 1).to_vec()).collect();
    if pointers.is_empty() {
        return Some(vec![]);
    }
    let mut result: Out = vec![];
    let body = slice(clean, opening, end);
    for (callee, registers) in prepared {
        let keys: BTreeSet<String> = registers.iter().map(|(k, _)| st(k)).collect();
        let want: BTreeSet<String> = ARGREG[..3].iter().map(|s| s.to_string()).collect();
        if keys != want || prepared.iter().filter(|(o, _)| o == callee).count() != 1 {
            continue;
        }
        let pattern = format!(r"\b{}\s*\(", st(&escape(callee)));
        let sites = re(&pattern).find_all(body);
        let head = slice(clean, 0, sp.0);
        let declarations = re(&format!(r"{pattern}([^()]*)\)\s*;")).find_all(head);
        if sites.len() != 1 || declarations.len() != 1 || re(&pattern).find_all(clean).len() != 2 {
            continue;
        }
        let proto = &declarations[0];
        let pt = group(head, proto, 1);
        let params: Vec<Text> = pt.split(|c| *c == ',').map(|p| strip(p).to_vec()).collect();
        if params.len() != 4 || full(&format!(r"void\s*\*\s*(?:{IDENT})?"), &params[0]).is_none() {
            continue;
        }
        let widths: Vec<Option<Vec<Option<usize>>>> = params[1..].iter().map(|p| full(&format!(r"([su](?:8|16|32))(?:\s+{IDENT})?"), p)).collect();
        if !widths.iter().all(|w| w.is_some()) {
            continue;
        }
        let ws: BTreeSet<Text> = widths.iter().zip(&params[1..]).map(|(w, p)| gt(p, w.as_ref().unwrap(), 1).unwrap()).collect();
        if ws.len() != 1 {
            continue;
        }
        let start = opening + sites[0][1].unwrap();
        let Some(closing) = close_paren(clean, start - 1) else { continue };
        let inner = slice(clean, start, closing - 1);
        let args = split_top_level(inner);
        if args.len() != 4 || !pointers.contains(strip(&args[0])) || !args[1..].iter().all(|a| full(IDENT, strip(a)).is_some()) {
            continue;
        }
        let call_start = start + offset(inner, 1) + 1;
        let pstart = span(proto, 1).0;
        let proto_start = pstart + pt.iter().position(|c| *c == ',').unwrap() + 1;
        let trim = |t: &[char]| -> Text { t.iter().copied().skip_while(|c| *c == ' ' || *c == '\t').collect() };
        let mut repaired = source[..start.min(source.len())].to_vec();
        repaired.extend(trim(slice(source, call_start, source.len())));
        let mut second = repaired[..pstart.min(repaired.len())].to_vec();
        second.extend(trim(slice(&repaired, proto_start, repaired.len())));
        result.push((FAMILY.to_string(), second));
    }
    Some(result)
}

fn merged(source: &[char], name: &[char], asm: &[char], consumed: bool, through: bool) -> R<Option<Text>> {
    let mut text = source.to_vec();
    let mut changed = 0;
    for _ in 0..8 {
        let Some(sp) = find(&text, name) else { break };
        let clean = blank(&text);
        let opening = clean[sp.0.min(clean.len())..sp.1.min(clean.len())].iter().position(|c| *c == '{').map(|p| sp.0 + p);
        let end = opening.and_then(|o| close(&clean, o, '{', '}')).filter(|e| *e != 0);
        let (Some(opening), Some(end)) = (opening, end) else { break };
        let steps: Vec<Text> = variants_inner(&text, name, asm, &clean, opening, end, &calls(asm, consumed, through)?)?
            .into_iter()
            .map(|(_, t)| t)
            .filter(|t| t.len() < text.len())
            .collect();
        let Some(first) = steps.into_iter().next() else { break };
        text = first;
        changed += 1;
    }
    Some(if changed > 1 { Some(text) } else { None })
}

/// `variants(source, name, asm)`.
/// `unguarded`, without the children that pass a call an argument the target never sets (`call_slots::gains_fit`).
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> R<Out> {
    let mut out = unguarded(source, name, asm)?;
    out.retain(|(_, child)| super::call_slots::gains_fit(source, child, name, asm));
    Some(out)
}

fn unguarded(source: &[char], name: &[char], asm: &[char]) -> R<Out> {
    let Some(sp) = find(source, name) else { return Some(vec![]) };
    if asm.is_empty() {
        return Some(vec![]);
    }
    let clean = blank(source);
    let opening = clean[sp.0.min(clean.len())..sp.1.min(clean.len())].iter().position(|c| *c == '{').map(|p| sp.0 + p);
    let end = opening.and_then(|o| close(&clean, o, '{', '}')).filter(|e| *e != 0);
    let (Some(opening), Some(end)) = (opening, end) else { return Some(vec![]) };
    let prepared = calls(asm, false, false)?;
    let mut result = leading_pointer(source, name, &clean, opening, end, &prepared)?;
    if let Some(text) = own_arity(source, name, &clean, opening, end, asm) {
        result.insert(0, (FAMILY.to_string(), text));
    }
    result.extend(variants_inner(source, name, asm, &clean, opening, end, &prepared)?);
    for (consumed, through) in [(true, false), (false, true)] {
        for item in variants_inner(source, name, asm, &clean, opening, end, &calls(asm, consumed, through)?)? {
            if !result.contains(&item) {
                result.push(item);
            }
        }
    }
    for (consumed, through) in [(false, false), (true, false), (false, true), (true, true)] {
        if let Some(m) = merged(source, name, asm, consumed, through)? {
            if !m.is_empty() && !result.iter().any(|(_, t)| *t == m) {
                result.push((FAMILY.to_string(), m));
            }
        }
    }
    result.truncate(10);
    Some(result)
}

/// `measured_variants(source, name, asm, rows, header='')`.
pub fn measured_variants(source: &[char], name: &[char], asm: &[char], rows: &[(Text, Text, Text)], header: &[char]) -> R<Out> {
    let target = calls(asm, true, true && false)?;
    let joined: Text = rows.iter().filter(|r| !r.2.is_empty()).map(|r| r.2.clone()).collect::<Vec<_>>().join(&'\n');
    let candidate = calls(&joined, true, false)?;
    if target.len() != candidate.len() || target.is_empty() {
        return Some(vec![]);
    }
    let clean = blank(source);
    let Some(sp) = find(source, name) else { return Some(vec![]) };
    let found = clean[sp.0.min(clean.len())..sp.1.min(clean.len())].iter().position(|c| *c == '{').map(|p| (sp.0 + p) as isize);
    let opening = found.unwrap_or(-1);
    let body: Text = if opening < 0 {
        let n = clean.len();
        if n >= 1 && n - 1 < sp.1 { clean[n - 1..sp.1.min(n)].to_vec() } else { vec![] }
    } else {
        slice(&clean, opening as usize, sp.1).to_vec()
    };
    let mut wanted: Vec<(Text, BTreeSet<usize>)> = vec![];
    for ((callee, target_regs), (other, candidate_regs)) in target.iter().zip(&candidate) {
        if callee != other {
            return Some(vec![]);
        }
        let (count, actual) = (max_count(target_regs), max_count(candidate_regs));
        if count > 0 && actual > count {
            match wanted.iter_mut().find(|(k, _)| k == callee) {
                Some(e) => {
                    e.1.insert(count);
                }
                None => wanted.push((callee.clone(), [count].into_iter().collect())),
            }
        }
    }
    if wanted.is_empty() {
        return Some(vec![]);
    }
    let mut safe: Vec<(Text, usize)> = vec![];
    for (callee, counts) in &wanted {
        if counts.len() != 1 {
            continue;
        }
        let count = *counts.iter().next().unwrap();
        let ce = st(&escape(callee));
        let sites = re(&format!(r"\b{ce}\s*\(")).find_all(&body);
        if sites.is_empty() {
            continue;
        }
        let mut shapes: Vec<(usize, Vec<Text>)> = vec![];
        let mut broke = false;
        for site in &sites {
            let start = site[1].unwrap() - 1;
            let args = match close_paren(&body, start) {
                Some(e) if e != 0 => split_top_level(slice(&body, start + 1, e - 1)),
                _ => vec![],
            };
            if args.len() < count {
                broke = true;
                break;
            }
            shapes.push((count, args));
        }
        if broke {
            continue;
        }
        let extras: Vec<Text> = shapes.iter().flat_map(|(_, a)| a.iter().skip(count).map(|x| strip(x).to_vec())).collect();
        let literal = |a: &Text| full(r"(?:0[xX][0-9a-fA-F]+|\d+)[uUlL]*", a).is_some();
        if !extras.is_empty() && extras.iter().all(literal) {
            safe.push((callee.clone(), count));
        } else {
            let mut hay = header.to_vec();
            hay.push('\n');
            hay.extend_from_slice(source);
            let dropped = shapes.iter().filter(|(_, a)| a.len() > count).count();
            if mixed_drop_safe(&blank(&hay), &shapes, dropped, &BTreeSet::new()) {
                let fun = slice(&clean, sp.0, sp.1);
                let local = extras.iter().any(|arg| has(&format!(r"\b{IDENT}\s+\**\s*{}\s*(?:[;,=)\[])", st(&escape(arg))), fun));
                if !local {
                    safe.push((callee.clone(), count));
                }
            }
        }
    }
    if safe.is_empty() {
        return Some(vec![]);
    }
    let mut result: Out = vec![];
    for (family, proposed) in variants(source, name, asm)? {
        let cp = blank(&proposed);
        let Some(ns) = find(&proposed, name) else { continue };
        let at = cp[ns.0.min(cp.len())..ns.1.min(cp.len())].iter().position(|c| *c == '{').map(|p| (ns.0 + p) as isize).unwrap_or(-1);
        let new_body: Text = if at < 0 {
            let n = cp.len();
            if n >= 1 && n - 1 < ns.1 { cp[n - 1..ns.1.min(n)].to_vec() } else { vec![] }
        } else {
            slice(&cp, at as usize, ns.1).to_vec()
        };
        for (callee, count) in &safe {
            let ce = st(&escape(callee));
            let sites = re(&format!(r"\b{ce}\s*\(")).find_all(&new_body);
            let ok = !sites.is_empty()
                && sites.iter().all(|s| match close_paren(&new_body, s[1].unwrap() - 1) {
                    Some(e) if e != 0 => split_top_level(slice(&new_body, s[1].unwrap(), e - 1)).len() == *count,
                    _ => false,
                });
            if ok {
                result.push((family.clone(), proposed.clone()));
                break;
            }
        }
    }
    Some(result)
}

fn fmt_written(w: &Written) -> String {
    use super::fmt::s;
    let items: Vec<String> = w
        .iter()
        .map(|(k, v)| {
            let val = match v {
                None => "none".to_string(),
                Some(V::Int(i)) => i.to_string(),
                Some(V::Sym(t)) => s(t),
            };
            format!("[{},{}]", s(k), val)
        })
        .collect();
    format!("[{}]", items.join(","))
}

/// `variants` as dispatched: every child held to what the target may pass (`call_slots`).
pub(crate) fn held_variants(source: &[char], name: &[char], asm: &[char]) -> Out {
    let mut found = variants(source, name, asm).unwrap_or_default();
    found.retain(|(_, child)| super::call_slots::keeps(source, child, name, asm));
    found
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let enc = |r: Out| list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)]));
    match name {
        "target_call_arity_repairs.calls" => {
            if a.len() != 3 || a[0] == "none" {
                return Some("ni".into());
            }
            Some(match calls(&text(a[0]), boolean(a[1]), boolean(a[2])) {
                Some(r) => list(&r, |(c, w)| tuple(&[s(c), fmt_written(w)])),
                None => "ni".into(),
            })
        }
        "target_call_arity_repairs.variants" => {
            if a.len() != 3 || a.iter().any(|x| *x == "none") {
                return Some("ni".into());
            }
            let (source, name, asm) = (text(a[0]), text(a[1]), text(a[2]));
            Some(variants(&source, &name, &asm).map_or("ni".into(), |mut r| {
                r.retain(|(_, child)| super::call_slots::keeps(&source, child, &name, &asm));
                enc(r)
            }))
        }
        "target_call_arity_repairs.measured_variants" => {
            if a.len() != 5 || a.iter().any(|x| *x == "none") || !a[3].starts_with('[') {
                return Some("ni".into());
            }
            let mut rows = vec![];
            for r in items(a[3]) {
                if !r.starts_with('[') {
                    return Some("ni".into());
                }
                let p = items(r);
                if p.len() != 3 {
                    return Some("ni".into());
                }
                rows.push((text(p[0]), text(p[1]), text(p[2])));
            }
            let (source, name, asm) = (text(a[0]), text(a[1]), text(a[2]));
            Some(measured_variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows, &text(a[4])).map_or("ni".into(), |mut r| {
                r.retain(|(_, child)| super::call_slots::keeps(&source, child, &name, &asm));
                enc(r)
            }))
        }
        _ => None,
    }
}

#[allow(dead_code)]
fn unused() {
    let _ = (sub, finditer, lstrip, rstrip, find_text);
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_self_call_trims_the_definition_too() {
        let c = |s: &str| s.chars().collect::<Vec<char>>();
        let source = "int f(int *a, int *b, int n) {\n    int held;\n    held = n;\n    if (*a) {\n        f(a, b + 1, held);\n    }\n    return f(a, b, n);\n}\n";
        let asm = "addiu $a3, $zero, 0x20\n.L1:\nlw $a0, 0($s0)\njal f\naddiu $a1, $a1, 0x1\njal f\nlw $a0, 0($s0)\n";
        let out = super::variants(&c(source), &c("f"), &c(asm)).unwrap();
        let text: String = out[0].1.iter().collect();
        assert_eq!(text, "int f(int *a, int *b) {\n    if (*a) {\n        f(a, b + 1);\n    }\n    return f(a, b);\n}\n");
    }
}
