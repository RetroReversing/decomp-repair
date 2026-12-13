//! measured_forwarded_counter.py: a guarded counter increment sunk, and a measured incoming argument forwarded.
//! `variants(source, name, header, rows, asm)`; `rows` are (marker, left, right) triples of str. `None` (`ni`): Python raises
//! (a hexadecimal operand with a non-ASCII digit in `normalized_integer_lines`, a non-ASCII digit after `$` in `asm`).
//! `_missing_caller_argument` (without its `memory_wrapper` form, which this module never asks for) is ported here.
use super::csource::{blank, find, strip};
use super::integer_repair_support::{calls, edit, locals_for, view, IDENT};
use super::jutil::named;
use super::m2cfix::split_top_level;
use super::mips::normalized_integer_lines;
use super::passthrough_argument_repairs::entry_a0_reaches;
use super::pattern_repairs::{close, close_paren, contains, finditer, group, re, re_m, rstrip, slice};
use super::{cs, escape};
use std::collections::BTreeSet;

type Text = Vec<char>;
type Row = (Text, Text, Text);

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}
fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn fullmatch(p: &str, t: &[char]) -> Option<Vec<Option<usize>>> {
    re(&format!(r"(?:{p})\Z")).match_at(t, 0)
}

/// `passthrough_argument_repairs._missing_caller_argument(source, name, header, asm, callee)` (no memory wrapper).
/// `Err(())`: the Python raises.
fn missing_caller_argument(source: &[char], name: &[char], header: &[char], asm: &[char], callee: &[char]) -> Result<Option<Text>, ()> {
    let added = cs("__repair_incoming");
    let mut both = source.to_vec();
    both.extend_from_slice(header);
    if contains(&both, "__repair_incoming") {
        return Ok(None);
    }
    let c = st(callee);
    if re(&format!(r"\b{c}\s*\(")).search(&blank(header), 0).is_some() {
        return Ok(None);
    }
    if !entry_a0_reaches(asm, callee, &[])? {
        return Ok(None);
    }
    let Some(part) = view(source, name) else { return Ok(None) };
    let head = slice(&part.clean, 0, part.opening);
    let sig_re = re(&format!(r"\b(?:void|s32|u32|M2C_UNK)\s+{}\s*\((?P<args>void)\)\s*$", esc(name)));
    let Some(sig) = sig_re.search(head, 0) else { return Ok(None) };
    let sites = calls(&part, callee);
    if sites.len() != 1 {
        return Ok(None);
    }
    let (start, end) = sites[0];
    let args = slice(&part.clean, start, end);
    let count = split_top_level(args).len();
    if strip(args).is_empty() || !(1..=3).contains(&count) {
        return Ok(None);
    }
    let proto_re = re_m(&format!(r"^[ \t]*(?:M2C_UNK|void|s32|u32)\s+{c}\((?P<types>[^()]+)\);[ \t]*/\* extern \*/"));
    let before = slice(source, 0, part.opening);
    let protos = finditer(&proto_re, before, 0, before.len());
    if protos.len() != 1 {
        return Ok(None);
    }
    let types = strip(named(&proto_re, before, &protos[0], "types").unwrap()).to_vec();
    if types == cs("void") || types == cs("...") || contains(&types, "...") || split_top_level(&types).len() != count {
        return Ok(None);
    }
    let (a0, a1) = (sig[2 * sig_re.names["args"]].unwrap(), sig[2 * sig_re.names["args"] + 1].unwrap());
    let t0 = protos[0][2 * proto_re.names["types"]].unwrap();
    let mut formal = cs("s32 ");
    formal.extend_from_slice(&added);
    let mut call_arg = added.clone();
    call_arg.extend(cs(", "));
    Ok(Some(edit(source, &[(a0, a1, formal), (t0, t0, cs("s32, ")), (start, start, call_arg)])))
}

/// `variants(source, name, header, rows, asm)`.
pub fn variants(source: &[char], name: &[char], header: &[char], rows: &[Row], asm: &[char]) -> Result<Vec<(String, Text)>, ()> {
    let none = Ok(vec![]);
    let part = view(source, name);
    let mut context = source.to_vec();
    context.push('\n');
    context.extend_from_slice(header);
    let Some(part) = part else { return none };
    if re(r"\b(?:volatile|asm|__asm__|goto|setjmp|longjmp)\b").search(&part.clean, 0).is_some()
        || re(r"\btypedef\b[^;]*\bvolatile\b[^;]*\bu16\s*;").search(header, 0).is_some()
    {
        return none;
    }
    let lefts: Vec<Text> = rows.iter().filter(|r| !r.1.is_empty()).map(|r| r.1.clone()).collect();
    let rights: Vec<Text> = rows.iter().filter(|r| !r.2.is_empty()).map(|r| r.2.clone()).collect();
    let target = normalized_integer_lines(&lefts).ok_or(())?;
    let prior = normalized_integer_lines(&rights).ok_or(())?;
    let beqz = re(r"(?:beqz \$v0, \d+)\Z");
    let found = (0..target.len().saturating_sub(1)).any(|i| beqz.match_at(&target[i], 0).is_some() && target[i + 1] == cs("addiu $a1, $a1, 1"));
    if !found {
        return none;
    }
    let jal = re(&format!(r"(?:jal ({IDENT}))\Z"));
    let mut callees: Vec<Text> = vec![];
    for i in 0..target.len().saturating_sub(1) {
        if let Some(m) = jal.match_at(&target[i], 0) {
            if target[i + 1] == cs("addiu $a1, $a1, -1") {
                callees.push(group(&target[i], &m, 1).to_vec());
            }
        }
    }
    if callees.len() != 1 || !prior.iter().any(|l| l[..] == cs("addiu $a0, $a0, -1")[..]) {
        return none;
    }
    let mut decls: Vec<(Text, Text)> = vec![];
    for d in locals_for(&part) {
        let (n, t) = (d.name(&part).to_vec(), d.type_(&part).to_vec());
        match decls.iter_mut().find(|(k, _)| *k == n) {
            Some(e) => e.1 = t,
            None => decls.push((n, t)),
        }
    }
    let get = |n: &[char]| decls.iter().find(|(k, _)| k == n).map(|(_, t)| t.clone());
    let pattern = re(&format!(r"\b(?P<next>{IDENT})\s*=\s*(?P<current>{IDENT})\s*\+\s*1\s*;\s*if\s*\("));
    let matches = finditer(&pattern, &part.clean, part.opening + 1, part.end);
    if matches.len() != 1 {
        return none;
    }
    let hit = &matches[0];
    let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
    let next_ = named(&pattern, &part.clean, hit, "next").unwrap().to_vec();
    let current = named(&pattern, &part.clean, hit, "current").unwrap().to_vec();
    let u16t = Some(cs("u16"));
    if next_ == current || get(&next_) != u16t || get(&current) != u16t {
        return none;
    }
    let prefix = rstrip(slice(&part.clean, part.opening + 1, hs));
    let cond_end = match close_paren(&part.clean, he - 1) {
        Some(e) if e != 0 => e,
        _ => return none,
    };
    if let Some(&l) = prefix.last() {
        if !";{}".contains(l) {
            return none;
        }
    }
    let arm = re(r"\s*\{").match_at(&part.clean[cond_end..], 0);
    let opening: isize = arm.as_ref().map_or(-1, |a| (cond_end + a[1].unwrap()) as isize - 1);
    let end = if opening >= 0 { close(&part.clean, opening as usize, '{', '}') } else { None };
    let Some(end) = end.filter(|e| *e != 0) else { return none };
    let opening = opening as usize;
    let condition = slice(&part.clean, he, cond_end - 1);
    let nx = esc(&next_);
    let bound = |n: &str, t: &[char]| re(&format!(r"\b{n}\b")).search(t, 0).is_some();
    if re(r"\+\+|--|(?<![=!<>])=(?!=)").search(condition, 0).is_some()
        || bound(&nx, condition)
        || bound(&nx, slice(&part.clean, end, part.end))
        || !bound(&nx, slice(&part.clean, opening + 1, end - 1))
        || [&next_, &current].iter().any(|n| re(&format!(r"(?&)\s*{}\b", esc(n))).search(part.body(), 0).is_some())
        || re(r"/[*/]|#").search(slice(source, hs, opening + 1), 0).is_some()
    {
        return none;
    }
    let call_re = re(&format!(r"\b({IDENT})\s*\("));
    let called: BTreeSet<Text> = finditer(&call_re, condition, 0, condition.len()).iter().map(|m| group(condition, m, 1).to_vec()).collect();
    if called.iter().any(|c| c[..] != cs("M2C_FIELD")[..]) {
        return none;
    }
    let macro_lines: Vec<Text> = finditer(&re_m(r"^\s*#\s*define[^\n]*"), &context, 0, context.len()).iter().map(|m| context[m[0].unwrap()..m[1].unwrap()].to_vec()).collect();
    for n in [&next_, &current] {
        let r = re(&format!(r"\b{}\b", esc(n)));
        if macro_lines.iter().any(|l| r.search(l, 0).is_some()) {
            return none;
        }
    }
    let defs: Vec<Text> = finditer(&re_m(r"^\s*#\s*(?:define|undef)\s+M2C_FIELD\b[^\n]*"), &context, 0, context.len()).iter().map(|m| context[m[0].unwrap()..m[1].unwrap()].to_vec()).collect();
    if !defs.is_empty()
        && (defs.len() != 1
            || fullmatch(r"\s*#\s*define\s+M2C_FIELD\(expr,\s*type_ptr,\s*offset\)\s*\(\*\(type_ptr\)\(\(s8\s*\*\)\(expr\)\s*\+\s*\(offset\)\)\)\s*", &defs[0]).is_none())
    {
        return none;
    }
    let assign_end = part.clean[hs..he].iter().position(|&c| c == ';').map_or(0, |p| hs + p + 1);
    let statement = slice(source, hs, assign_end).to_vec();
    let mut ins = cs("\n        ");
    ins.extend(statement);
    let moved = edit(source, &[(hs, assign_end, vec![]), (opening + 1, opening + 1, ins)]);
    let mut result = vec![("guarded_counter_increment".to_string(), moved.clone())];
    let sp = find(source, name);
    let outside: Text = match sp {
        Some((a, b)) => {
            let mut o = part.clean[..a].to_vec();
            o.extend_from_slice(&part.clean[b.min(part.clean.len())..]);
            o
        }
        None => part.clean.clone(),
    };
    let mut hay = blank(header);
    hay.extend(outside);
    if re(&format!(r"\b{}\s*\(", esc(name))).search(&hay, 0).is_none() {
        if let Some(combined) = missing_caller_argument(&moved, name, header, asm, &callees[0])? {
            result.push(("forwarded_guard_counter".to_string(), combined));
        }
    }
    Ok(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_forwarded_counter.variants" => {
            if a.len() != 5 || a.iter().any(|x| *x == "none") {
                return Some("ni".into());
            }
            let rows: Vec<Row> = items(a[3]).iter().map(|r| { let p = items(r); (text(p[0]), text(p[1]), text(p[2])) }).collect();
            let Ok(r) = variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows, &text(a[4])) else { return Some("ni".into()) };
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
