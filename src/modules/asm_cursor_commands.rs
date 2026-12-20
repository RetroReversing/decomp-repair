//! asm_cursor_commands.py: a global command cursor's run, rebuilt from the target's own stores when the draft's version of it
//! is scrambled. Complete for `variants`; `commands` and `repeated_commands` are public Rust functions that `dispatch` does
//! not answer (their values are nested tuples). `Err` (answered `ni`) where the Python raises (an oversized number, a
//! missing free local name, a run past the end of the source).
use super::csource::{blank, splitlines, sub};
use super::arm_block_support::statements;
use super::hand_found_support::{blocks, calls_in, instructions, mentions_of, number};
use super::integer_repair_support::{edit, view, View, IDENT};
use super::pattern_repairs::{re, re_m, Edit};
use super::wave3_m_util::{fullmatch, grp, strip};
use super::{cs, escape};
use crate::scan::py_isspace;
use std::collections::{BTreeMap, BTreeSet};

type Text = Vec<char>;
type R<T> = Result<T, ()>;

const FAMILY: &str = "asm_cursor_commands";
const TAILS_FAMILY: &str = "asm_cursor_command_tails";
const TYPE: &str = "CursorCommand";
const STORES: [&str; 8] = ["sw", "sh", "sb", "swc1", "sdc1", "sd", "swl", "swr"];
const NUMBER_RE: &str = r"(?:0[xX][0-9a-fA-F]+|[0-9]+)[uUlL]*";

#[derive(Clone, PartialEq, Debug)]
pub enum Val {
    Const(i128),
    Addr(Text, i128),
    Load(Text, i128),
    Hi(Text),
}

type Cmd = (Val, Val);

fn g(t: &[char]) -> String {
    t.iter().collect()
}

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn full(p: &str, t: &[char]) -> Option<Vec<Option<usize>>> {
    fullmatch(&[&cs(p)], 0, t)
}

fn is(t: &[char], s: &str) -> bool {
    t == &cs(s)[..]
}

fn relocated() -> String {
    format!(r"%lo\(\s*({IDENT})\s*(?:\+\s*({NUMBER_RE}))?[^)]*\)\((\$\w+)\)")
}

type Op = (Text, Vec<Text>);

/// `_stretches`.
fn stretches(asm: &[char]) -> Vec<Vec<Op>> {
    let comment = re(r"/\*.*?\*/");
    let branch = r"(?:b|j)[a-z0-9]*|bc1[tf]l?";
    let (mut found, mut current, mut slot): (Vec<Vec<Op>>, Vec<Op>, bool) = (vec![], vec![], false);
    for line in splitlines(asm) {
        let t = sub(&comment, line, &[' ']);
        let text = strip(&t);
        if text.last() == Some(&':') || ["glabel", "endlabel", "dlabel", "jlabel", "alabel"].iter().any(|p| text.starts_with(&cs(p)[..])) {
            if !current.is_empty() {
                found.push(std::mem::take(&mut current));
            }
            slot = false;
            continue;
        }
        for (op, args) in instructions(text) {
            if full(branch, &op).is_some() && !is(&op, "break") {
                slot = true;
                if op.last() == Some(&'l') && !is(&op, "jal") {
                    current.push((cs("branch-likely"), vec![]));
                }
                continue;
            }
            current.push((op, args));
            if slot {
                found.push(std::mem::take(&mut current));
                slot = false;
            }
        }
    }
    if !current.is_empty() {
        found.push(current);
    }
    found
}

fn half(text: &[char]) -> Option<Vec<Option<usize>>> {
    full(r"\(\s*(-?(?:0[xX][0-9a-fA-F]+|\d+))\s*(>>\s*16|&\s*0[xX][fF]{4})\s*\)", text)
}

/// `_immediate`.
fn immediate(text: &[char]) -> R<Option<i128>> {
    if let Some(h) = half(text) {
        let value = number(grp(text, &h, 1).unwrap())? & 0xFFFF_FFFF;
        return Ok(Some(if grp(text, &h, 2).unwrap()[0] == '>' { (value >> 16) << 16 } else { value & 0xFFFF }));
    }
    if full(r"-?(?:0[xX][0-9a-fA-F]+|\d+)", text).is_some() {
        return Ok(Some(number(text)?));
    }
    Ok(None)
}

type Globals = Vec<(Text, Option<Val>)>;
type Writes = Vec<(Text, Vec<(i128, i128, Option<Val>)>)>;

fn set_global(g_: &mut Globals, k: &[char], v: Option<Val>) {
    match g_.iter_mut().find(|(n, _)| n == k) {
        Some(e) => e.1 = v,
        None => g_.push((k.to_vec(), v)),
    }
}

/// `_follow`.
fn follow(ops: &[Op]) -> R<(Globals, Writes)> {
    let mut regs: BTreeMap<Text, Option<Val>> = BTreeMap::new();
    regs.insert(cs("$zero"), Some(Val::Const(0)));
    regs.insert(cs("$0"), Some(Val::Const(0)));
    let mut globals_: Globals = vec![];
    let mut writes: Writes = vec![];
    let get = |regs: &BTreeMap<Text, Option<Val>>, k: &[char]| -> Option<Val> { regs.get(k).cloned().flatten() };
    for (op, args) in ops {
        if is(op, "branch-likely") {
            return Ok((vec![], vec![]));
        }
        if STORES.iter().any(|s| is(op, s)) && args.len() == 2 {
            let value = get(&regs, &args[0]);
            if let Some(hit) = full(&relocated(), &args[1]) {
                let symbol = grp(&args[1], &hit, 1).unwrap();
                let no_add = grp(&args[1], &hit, 2).is_none();
                set_global(&mut globals_, symbol, if is(op, "sw") && no_add { value } else { None });
                continue;
            }
            if let Some(plain) = full(r"(-?(?:0[xX][0-9a-fA-F]+|\d+))?\((\$\w+)\)", &args[1]) {
                let base = get(&regs, grp(&args[1], &plain, 2).unwrap());
                if let Some(Val::Load(sym, k)) = base {
                    let off = match grp(&args[1], &plain, 1) {
                        Some(o) => number(o)?,
                        None => 0,
                    };
                    let at = k + off;
                    let size = if is(op, "sw") { 4 } else { 0 };
                    match writes.iter_mut().find(|(n, _)| *n == sym) {
                        Some(e) => e.1.push((at, size, value)),
                        None => writes.push((sym, vec![(at, size, value)])),
                    }
                }
            }
            continue;
        }
        if args.is_empty() || args[0].first() != Some(&'$') {
            continue;
        }
        let to = args[0].clone();
        let mut found: Option<Val> = None;
        if is(op, "lui") && args.len() == 2 {
            if let Some(h) = re(&format!(r"%hi\(\s*({IDENT})")).match_at(&args[1], 0) {
                found = Some(Val::Hi(args[1][h[2].unwrap()..h[3].unwrap()].to_vec()));
            } else if let Some(value) = immediate(&args[1])? {
                let shifted = if half(&args[1]).is_some() { value } else { (value & 0xFFFF) << 16 };
                found = Some(Val::Const(shifted));
            }
        } else if is(op, "lw") && args.len() == 2 {
            if let Some(hit) = full(&relocated(), &args[1]) {
                if grp(&args[1], &hit, 2).is_none() {
                    let symbol = grp(&args[1], &hit, 1).unwrap().to_vec();
                    found = match globals_.iter().find(|(n, _)| *n == symbol) {
                        Some((_, v)) => v.clone(),
                        None => Some(Val::Load(symbol, 0)),
                    };
                }
            }
        } else if (is(op, "move") || is(op, "or") || is(op, "addu"))
            && (args.len() == 2 || (args.len() == 3 && (is(&args[2], "$zero") || is(&args[2], "$0"))))
        {
            found = get(&regs, &args[1]);
        } else if (is(op, "addiu") || is(op, "ori")) && args.len() == 3 {
            let source = get(&regs, &args[1]);
            let address = full(&format!(r"%lo\(\s*({IDENT})\s*(?:\+\s*(0[xX][0-9a-fA-F]+|\d+))?\s*\)"), &args[2]);
            let value = immediate(&args[2])?;
            let mut done = false;
            if let (Some(a), Some(Val::Hi(sym))) = (&address, &source) {
                if grp(&args[2], a, 1).unwrap() == &sym[..] && is(op, "addiu") {
                    let add = match grp(&args[2], a, 2) {
                        Some(x) => number(x)?,
                        None => 0,
                    };
                    found = Some(Val::Addr(sym.clone(), add));
                    done = true;
                }
            }
            if !done {
                if let (Some(v), Some(src)) = (value, &source) {
                    match src {
                        Val::Const(c) => {
                            let word = if is(op, "ori") { c | v } else { c + v };
                            found = Some(Val::Const(word & 0xFFFF_FFFF));
                        }
                        Val::Load(s, k) if is(op, "addiu") => found = Some(Val::Load(s.clone(), k + v)),
                        Val::Addr(s, k) if is(op, "addiu") => found = Some(Val::Addr(s.clone(), k + v)),
                        _ => {}
                    }
                }
            }
        }
        regs.insert(to, found);
    }
    Ok((globals_, writes))
}

/// `_complete`: per cursor symbol, the command list of each stretch that advances it (`None` where a word is not shown).
fn complete(asm: &[char]) -> R<Vec<(Text, Vec<Option<Vec<Cmd>>>)>> {
    let mut found: Vec<(Text, Vec<Option<Vec<Cmd>>>)> = vec![];
    fn push(found: &mut Vec<(Text, Vec<Option<Vec<Cmd>>>)>, s: &[char], v: Option<Vec<Cmd>>) {
        match found.iter_mut().find(|(n, _)| n == s) {
            Some(e) => e.1.push(v),
            None => found.push((s.to_vec(), vec![v])),
        }
    }
    for ops in stretches(asm) {
        let (globals_, writes) = follow(&ops)?;
        for (symbol, value) in &globals_ {
            let Some(Val::Load(vs, vk)) = value else { continue };
            if vs != symbol || *vk <= 0 || vk % 8 != 0 {
                continue;
            }
            let mut words: BTreeMap<i128, Val> = BTreeMap::new();
            let mut broke = false;
            if let Some((_, list)) = writes.iter().find(|(n, _)| n == symbol) {
                for (at, size, stored) in list {
                    let Some(stored) = stored else { broke = true; break };
                    if *size != 4 || at % 4 != 0 || words.contains_key(at) || !(0 <= *at && *at < *vk) {
                        broke = true;
                        break;
                    }
                    let bad = match stored {
                        Val::Hi(_) => true,
                        Val::Load(s, _) => s == symbol || globals_.iter().any(|(n, _)| n == s),
                        _ => false,
                    };
                    if bad {
                        broke = true;
                        break;
                    }
                    words.insert(*at, stored.clone());
                }
            }
            if !broke && words.len() as i128 == vk / 4 {
                let cmds: Vec<Cmd> = (0..*vk).step_by(8).map(|at| (words[&at].clone(), words[&(at + 4)].clone())).collect();
                push(&mut found, symbol, Some(cmds));
                continue;
            }
            push(&mut found, symbol, None);
        }
    }
    Ok(found)
}

/// `commands(asm)`.
pub fn commands(asm: &[char]) -> R<Vec<(Text, Vec<Cmd>)>> {
    Ok(complete(asm)?
        .into_iter()
        .filter_map(|(s, mut l)| if l.len() == 1 { l.remove(0).filter(|x| !x.is_empty()).map(|x| (s, x)) } else { None })
        .collect())
}

/// Per stretch of the target, every constant word it stores through a cursor global: (cursor, offset from the
/// cursor's value at the stretch's start, word). Unlike `commands`, a stretch whose other words are computed still
/// shows its constants, so a family can read the order the game built its commands in.
pub fn constant_words(asm: &[char]) -> R<Vec<Vec<(Text, i128, i128)>>> {
    let mut out = vec![];
    for ops in stretches(asm) {
        let (_, writes) = follow(&ops)?;
        let mut found = vec![];
        for (symbol, list) in writes {
            for (at, size, stored) in list {
                if let (4, Some(Val::Const(word))) = (size, stored) {
                    found.push((symbol.clone(), at, word & 0xFFFF_FFFF));
                }
            }
        }
        if !found.is_empty() {
            out.push(found);
        }
    }
    Ok(out)
}

/// `repeated_commands(asm)`.
pub fn repeated_commands(asm: &[char]) -> R<Vec<(Text, Vec<Cmd>)>> {
    let mut out = vec![];
    for (symbol, lists) in complete(asm)? {
        let shown: Vec<&Vec<Cmd>> = lists.iter().flatten().filter(|w| !w.is_empty()).collect();
        if !shown.is_empty() && shown.iter().all(|w| **w == *shown[0]) {
            out.push((symbol, shown[0].clone()));
        }
    }
    Ok(out)
}

/// `_spell`.
fn spell(value: &Val) -> String {
    match value {
        Val::Const(n) => {
            if *n > 9 { format!("0x{:X}", n) } else { n.to_string() }
        }
        Val::Addr(s, add) | Val::Load(s, add) => {
            let symbol = g(s);
            let addr = matches!(value, Val::Addr(..));
            let base = if addr {
                format!("(char *)&{symbol}")
            } else if *add != 0 {
                format!("(char *){symbol}")
            } else {
                return format!("(unsigned int){symbol}");
            };
            if *add == 0 {
                return format!("(unsigned int){base}");
            }
            format!("(unsigned int)({base} {} 0x{:X})", if *add < 0 { "-" } else { "+" }, add.abs())
        }
        Val::Hi(_) => String::new(),
    }
}

/// `stmts(part, lo, hi)`.
fn stmts_of(part: &View, lo: usize, hi: usize) -> R<Vec<(usize, usize)>> {
    statements(&part.clean, lo as isize, hi as isize).ok_or(())
}

/// `_written_globals`: the declared globals the function itself assigns.
fn written_globals(part: &View, header: &[char]) -> BTreeSet<Text> {
    let mut context = part.clean[..part.opening].to_vec();
    context.push('\n');
    context.extend(blank(header));
    let mut declared: BTreeSet<Text> = BTreeSet::new();
    for m in re_m(&format!(r"^[ \t]*extern\s+[^;()\[\]]*?\b({IDENT})\s*;")).find_all(&context) {
        declared.insert(context[m[2].unwrap()..m[3].unwrap()].to_vec());
    }
    let body = part.body();
    let mut found = BTreeSet::new();
    for symbol in declared {
        let word = esc(&symbol);
        let mut targets = vec![format!(r"(?<![\w.>*]){word}")];
        for m in re(&format!(r"\b({IDENT})\s*=\s*&\s*{word}\s*;")).find_all(body) {
            targets.push(format!(r"\(?\*\s*{}\)?", esc(&body[m[2].unwrap()..m[3].unwrap()])));
        }
        if targets.iter().any(|t| re(&format!(r"(?:^|[;{{}}])\s*{t}\s*=(?!=)")).search(body, 0).is_some()) {
            found.insert(symbol);
        }
    }
    found
}

fn last_stmt_start(before: &[char]) -> usize {
    [';', '{', '}'].iter().filter_map(|c| before.iter().rposition(|x| x == c).map(|p| p as isize)).max().map_or(0, |p| (p + 1) as usize)
}

/// The shared tail of `_run` and `_runs`: every mention of a local in `rest` is in its own declaration.
fn only_declared(rest: &[char], names: &BTreeSet<Text>, cursor: &[char]) -> bool {
    for name in names {
        if name == cursor {
            continue;
        }
        for at in mentions_of(rest, name) {
            let before = &rest[..at];
            let before = &before[last_stmt_start(before)..];
            if full(&format!(r"\s*(?:{IDENT}\s+)+\**\s*"), before).is_none() {
                return false;
            }
        }
    }
    true
}

fn local_declared(part: &View, lhs: &[char]) -> bool {
    re(&format!(r"(?:{IDENT}\s+)+\**\s*{}\s*;", g(lhs))).search(part.body(), 0).is_some()
}

/// `_run`: `(start, end)` of the consecutive plain assignments that use `cursor`.
fn run(part: &View, cursor: &[char]) -> R<Option<(usize, usize)>> {
    let clean = &part.clean;
    for (lo, hi) in blocks(part).ok_or(())? {
        let spans = stmts_of(part, lo, hi)?;
        let mut names: BTreeSet<Text> = BTreeSet::new();
        names.insert(cursor.to_vec());
        let mut related: Vec<usize> = vec![];
        for (index, &(start, end)) in spans.iter().enumerate() {
            let text = &clean[start..end];
            if !names.iter().any(|n| !mentions_of(text, n).is_empty()) {
                continue;
            }
            let Some(hit) = full(r"([^=;{}]+?)\s*=(?!=)\s*([^;{}]*);", text) else { return Ok(None) };
            if !calls(text).is_empty() {
                return Ok(None);
            }
            let lhs = strip(grp(text, &hit, 1).unwrap());
            if full(IDENT, lhs).is_some() {
                if lhs != cursor && !local_declared(part, lhs) {
                    return Ok(None);
                }
                names.insert(lhs.to_vec());
            } else if !names.iter().any(|n| !mentions_of(lhs, n).is_empty()) {
                return Ok(None);
            }
            related.push(index);
        }
        if related.is_empty() {
            continue;
        }
        if related != (related[0]..=related[related.len() - 1]).collect::<Vec<_>>() {
            return Ok(None);
        }
        let (first, last) = (spans[related[0]].0, spans[related[related.len() - 1]].1);
        let mut rest = clean[part.opening + 1..first].to_vec();
        rest.extend_from_slice(&clean[last..part.end]);
        if !only_declared(&rest, &names, cursor) {
            return Ok(None);
        }
        if !mentions_of(&rest, cursor).is_empty() {
            return Ok(None);
        }
        return Ok(Some((first, last)));
    }
    Ok(None)
}

fn calls(text: &[char]) -> Vec<Text> {
    calls_in(text, &[cs("M2C_FIELD"), cs("sizeof")])
}

/// `_runs`.
fn runs(part: &View, cursor: &[char], words: &[Cmd]) -> R<Vec<(usize, usize)>> {
    let clean = &part.clean;
    let mut wanted: BTreeSet<i128> = BTreeSet::new();
    for pair in words {
        for v in [&pair.0, &pair.1] {
            if let Val::Const(n) = v {
                if *n > 0xFFFF {
                    wanted.insert(*n);
                }
            }
        }
    }
    let keyword = re(r"\s*(?:if|else|for|while|do|switch|return|goto|case|default)\b");
    let mut out: Vec<(usize, usize)> = vec![];
    let mut used: BTreeSet<Text> = BTreeSet::new();
    for (lo, hi) in blocks(part).ok_or(())? {
        let spans = stmts_of(part, lo, hi)?;
        let mut names: BTreeSet<Text> = BTreeSet::new();
        names.insert(cursor.to_vec());
        let mut related: Vec<usize> = vec![];
        for (index, &(start, end)) in spans.iter().enumerate() {
            let text = &clean[start..end];
            if let Some(b) = text.iter().position(|&c| c == '{') {
                if !mentions_of(&text[..b], cursor).is_empty() {
                    return Ok(vec![]);
                }
                continue;
            }
            if !names.iter().any(|n| !mentions_of(text, n).is_empty()) {
                continue;
            }
            let hit = full(r"\s*([^=;{}]+?)\s*=(?!=)\s*([^;{}]*);\s*", text);
            let Some(hit) = hit else { return Ok(vec![]) };
            if keyword.match_at(text, 0).is_some() || !calls(text).is_empty() {
                return Ok(vec![]);
            }
            let lhs = strip(grp(text, &hit, 1).unwrap());
            if full(IDENT, lhs).is_some() {
                if lhs != cursor && !local_declared(part, lhs) {
                    return Ok(vec![]);
                }
                names.insert(lhs.to_vec());
            } else if !names.iter().any(|n| !mentions_of(lhs, n).is_empty()) {
                return Ok(vec![]);
            }
            related.push(index);
        }
        if related.is_empty() {
            continue;
        }
        if related != (related[0]..=related[related.len() - 1]).collect::<Vec<_>>() {
            return Ok(vec![]);
        }
        let (first, last) = (spans[related[0]].0, spans[related[related.len() - 1]].1);
        let mut large: BTreeSet<i128> = BTreeSet::new();
        for m in re(r"\b0[xX]([0-9a-fA-F]{5,8})\b").find_all(&clean[first..last]) {
            let digits = g(&clean[first + m[2].unwrap()..first + m[3].unwrap()]);
            large.insert(i128::from_str_radix(&digits, 16).map_err(|_| ())?);
        }
        if large.is_empty() || !large.is_subset(&wanted) {
            return Ok(vec![]);
        }
        out.push((first, last));
        used.extend(names);
    }
    if out.len() < 2 {
        return Ok(vec![]);
    }
    out.sort();
    let mut pieces: Vec<Text> = vec![];
    let mut at = part.opening + 1;
    for &(first, last) in &out {
        pieces.push(clean[at..first].to_vec());
        at = last;
    }
    pieces.push(clean[at..part.end].to_vec());
    let rest: Text = pieces.join(&';');
    if !mentions_of(&rest, cursor).is_empty() {
        return Ok(vec![]);
    }
    if !only_declared(&rest, &used, cursor) {
        return Ok(vec![]);
    }
    Ok(out)
}

fn word_in(word: &[char], text: &[char]) -> bool {
    re(&format!(r"\b{}\b", esc(word))).search(text, 0).is_some()
}

/// `_written`.
fn written(source: &[char], name: &[char], header: &[char], part: &View, cursor: &[char], words: &[Cmd], spans: &[(usize, usize)]) -> R<Text> {
    let mut outside = part.clean[..part.opening].to_vec();
    outside.push('\n');
    outside.extend(blank(header));
    let mut kind = cs(TYPE);
    let mut all = source.to_vec();
    all.push('\n');
    all.extend_from_slice(header);
    while word_in(&kind, &all) {
        kind.push('_');
    }
    let local = ["cmd", "gcmd", "repair_cmd"].iter().find(|n| !word_in(&cs(n), source)).ok_or(())?;
    let (kind_s, local_s, cursor_s) = (g(&kind), local.to_string(), g(cursor));
    let mut edits: Vec<Edit> = vec![];
    let head = &part.clean[..part.opening];
    let declared = re_m(&format!(r"^[ \t]*extern\s+[^;()\[\]]*?\*\s*{}\s*;", esc(cursor))).find_all(head);
    let elsewhere = &part.clean[part.end..];
    let typedef = format!("typedef struct {{ unsigned int w0; unsigned int w1; }} {kind_s};\n");
    let advance;
    if word_in(cursor, &outside) && declared.len() == 1 && mentions_of(elsewhere, cursor).is_empty() {
        let line = &declared[0];
        edits.push((line[0].unwrap(), line[1].unwrap(), cs(&format!("{typedef}extern {kind_s} *{cursor_s};"))));
        advance = format!("{cursor_s}++");
    } else {
        let nat = (0..=part.opening.saturating_sub(name.len())).rev().find(|&i| i + name.len() <= part.opening && source[i..i + name.len()] == name[..]).ok_or(())?;
        let at = source[..nat].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
        edits.push((at, at, cs(&typedef)));
        advance = format!("(*({kind_s} **)&{cursor_s})++");
    }
    for &(first, last) in spans {
        let mut first = first;
        while py_isspace(*source.get(first).ok_or(())?) {
            first += 1;
        }
        let ls = source[..first].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
        let indent: String = source[ls..first].iter().take_while(|&&c| c == ' ' || c == '\t').collect();
        let blocks_: Vec<String> = words
            .iter()
            .map(|(w0, w1)| {
                format!(
                    "{{\n{indent}    {kind_s} *{local_s} = {advance};\n{indent}    {local_s}->w0 = {};\n{indent}    {local_s}->w1 = {};\n{indent}}}",
                    spell(w0),
                    spell(w1)
                )
            })
            .collect();
        edits.push((first, last, cs(&blocks_.join(&format!("\n{indent}")))));
    }
    Ok(edit(source, &edits))
}

/// `variants(source, name, header='', arch='mips', asm='')`.
pub fn variants(source: &[char], name: &[char], header: &[char], arch: &[char], asm: &[char]) -> R<Vec<(String, Text)>> {
    if !is(arch, "mips") {
        return Ok(vec![]);
    }
    let found = repeated_commands(asm)?;
    if found.is_empty() {
        return Ok(vec![]);
    }
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    let once = commands(asm)?;
    let mut outside = part.clean[..part.opening].to_vec();
    outside.push('\n');
    outside.extend(blank(header));
    let mut all = source.to_vec();
    all.push('\n');
    all.extend_from_slice(header);
    let mut children = vec![];
    for (symbol, words) in &found {
        let mut cursor = symbol.clone();
        if !word_in(symbol, &all) {
            let mut w = written_globals(&part, header);
            if full(r"D_[0-9A-Fa-f]{8}", symbol).is_none() || w.len() != 1 {
                continue;
            }
            cursor = w.pop_first().unwrap();
        }
        if !word_in(&cursor, &outside) {
            continue;
        }
        let mut used: BTreeSet<Text> = BTreeSet::new();
        for pair in words {
            for v in [&pair.0, &pair.1] {
                match v {
                    Val::Addr(s, _) | Val::Load(s, _) => {
                        used.insert(s.clone());
                    }
                    _ => {}
                }
            }
        }
        if !used.iter().all(|s| word_in(s, &all)) {
            continue;
        }
        let span = if once.iter().any(|(s, _)| s == symbol) { run(&part, &cursor)? } else { None };
        if let Some(span) = span {
            children.push((FAMILY.to_string(), written(source, name, header, &part, &cursor, words, &[span])?));
        } else {
            let r = runs(&part, &cursor, words)?;
            if !r.is_empty() {
                children.push((TAILS_FAMILY.to_string(), written(source, name, header, &part, &cursor, words, &r)?));
            }
        }
    }
    Ok(children)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "asm_cursor_commands.variants" => Some(
            variants(&text(a[0]), &text(a[1]), &text(a[2]), &text(a[3]), &text(a[4])).map_or("ni".into(), |r| list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
        ),
        _ => None,
    }
}
