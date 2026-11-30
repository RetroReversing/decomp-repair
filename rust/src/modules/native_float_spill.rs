//! native_float_spill.py: recover a natural single-precision spill and keep its late reset in the saved word.
//! Public Python-named functions: `variants(source, name, rows, header='', max_bytes=65536)` and
//! `setup_copy_variants(...)`; `rows` are `(mark, left, right)` triples.
//! `None` (ni) where a hex or numeric literal does not fit 128 bits (Python has big integers).
use super::call_lifetime_repairs::block_path;
use super::compiler_phase_repairs::fresh;
use super::csource::blank;
use super::integer_repair_support::{edit, integer, View, IDENT};
use super::measured_staged_float_order::{plain_scalar, split_field_updates};
use super::natural_pointer_spill::{pointer_read, word_float};
use super::operand_lifetime_repairs::{escaped, visible};
use super::pattern_repairs::{close, finditer, group, re, re_m, rstrip, slice};
use super::{cs, escape};
use crate::pyre::Regex;
use std::collections::{BTreeMap, BTreeSet};

type Text = Vec<char>;
type Row = (Text, Text, Text);
type Caps = Vec<Option<usize>>;
type R<T> = Result<T, ()>;

const FAMILY: &str = "native_float_spill";
const SETUP_COPY: &str = "native_float_setup_copy";
const SAVED: &str = r"\$(?:s[0-7]|fp)";

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn esc(t: &str) -> String {
    escape(&t.chars().collect::<Vec<_>>()).iter().collect()
}

fn fm(pattern: &str, text: &str) -> Option<Vec<String>> {
    let t: Text = text.chars().collect();
    let m = re(&format!(r"(?:{pattern})\Z")).match_at(&t, 0)?;
    Some((0..m.len() / 2).map(|k| match (m[2 * k], m[2 * k + 1]) { (Some(a), Some(b)) => st(&t[a..b]), _ => String::new() }).collect())
}

fn hex(t: &str) -> R<i128> {
    i128::from_str_radix(t.trim_start_matches("0x"), 16).map_err(|_| ())
}

fn count(pattern: &str, t: &[char]) -> usize {
    re(pattern).find_all(t).len()
}

fn named(clean: &[char], r: &Regex, m: &Caps, name: &str) -> Text {
    group(clean, m, r.names[name]).to_vec()
}

fn named_span(r: &Regex, m: &Caps, name: &str) -> (usize, usize) {
    let k = r.names[name];
    (m[2 * k].unwrap(), m[2 * k + 1].unwrap())
}

fn macros_in(context: &[char]) -> BTreeSet<Text> {
    re_m(&format!(r"^\s*#\s*(?:define|undef)\s+({IDENT})")).find_all(context).iter().map(|m| group(context, m, 1).to_vec()).collect()
}

fn has_ident(macros: &BTreeSet<Text>, text: &[char]) -> bool {
    re(IDENT).find_all(text).iter().any(|m| macros.contains(&text[m[0].unwrap()..m[1].unwrap()].to_vec()))
}

fn norm(t: &[char]) -> String {
    t.split(|c| crate::scan::py_isspace(*c)).filter(|x| !x.is_empty()).map(st).collect::<Vec<_>>().join(" ")
}

fn signature_of(part: &View) -> Text {
    let from = part.clean[..part.opening].iter().rposition(|&c| c == '}').map_or(0, |p| p + 1);
    part.clean[from..part.opening].to_vec()
}

fn start_re() -> Regex {
    re_m(&format!(
        r"^(?P<pad>[ \t]*)\{{[ \t]*\n[ \t]*(?P<kind>f32|float)\s+(?P<x>{IDENT})\s*;[ \t]*\n[ \t]*(?P<owner>{IDENT})\.(?P<bits>{IDENT})\s*=\s*(?P<zero>\((?P<word>u32|unsigned\s+int)\)\s*(?P<arg>{IDENT})\s*&\s*~\((?P=word)\)\s*(?P=arg))\s*;[ \t]*\n[ \t]*(?P<setup>{IDENT})\(\(\s*(?P<record>{IDENT})\.(?P<member>{IDENT})\s*=\s*(?P<view>(?P=owner)\.(?P<number>{IDENT}))\s*,\s*(?P<global>{IDENT})\s*=\s*(?P=view)\s*,\s*(?P=arg)\s*\)\)\s*;[ \t]*\n[ \t]*(?P=x)\s*=\s*0\.0f\s*;[ \t]*\n[ \t]*(?P<y>{IDENT})\s*=\s*(?P=view)\s*;[ \t]*\n[ \t]*(?P<z>{IDENT})\s*=\s*0\.0f\s*;[ \t]*\n"
    ))
}

fn setup_copy_re() -> Regex {
    re_m(&format!(
        r"^[ \t]*(?P<owner>{IDENT})\.(?P<bits>{IDENT})\s*=\s*\((?P<word>u32|unsigned\s+int)\)\s*(?P<arg>{IDENT})\s*&\s*~\((?P=word)\)\s*(?P=arg)\s*;[ \t]*\n[ \t]*\{{[ \t]*\n[ \t]*(?P<kind>float|f32)\s+(?P<x>{IDENT})\s*=\s*0\.0f\s*;[ \t]*\n[ \t]*(?P<speed>{IDENT})\s*=\s*(?P<view>(?P=owner)\.(?P<number>{IDENT}))\s*;[ \t]*\n[ \t]*(?P<global>{IDENT})\s*=\s*0\.0f\s*;[ \t]*\n(?P<copy>(?P<pad>[ \t]*)(?P<y>{IDENT})\s*=\s*0\.0f\s*;[ \t]*\n)[ \t]*(?P<z>{IDENT})\s*=\s*0\.0f\s*;[ \t]*\n[ \t]*(?P<setup>{IDENT})\(\s*(?P=arg)\s*\)\s*;[ \t]*\n(?=[ \t]*if\s*\()"
    ))
}

/// `_setup_copy_witnesses(rows)`: `(callee, global)` pairs.
fn setup_copy_witnesses(rows: &[(String, String, String)]) -> Vec<(String, String)> {
    let mut reloads: BTreeMap<String, usize> = BTreeMap::new();
    for (_, target, candidate) in rows {
        if target == candidate {
            if let Some(hit) = fm(r"lwc1 (\$f\d+), (0x[\da-f]+)\(\$sp\)", target) {
                if hit[1] == "$f16" {
                    *reloads.entry(hit[2].clone()).or_default() += 1;
                }
            }
        }
    }
    let mut out = vec![];
    let end = rows.len().saturating_sub(5);
    for i in 4..end {
        let (_, target, candidate) = &rows[i];
        if target != candidate {
            continue;
        }
        let Some(call) = fm(&format!(r"jal ({IDENT})"), target) else { continue };
        let Some(store) = fm(&format!(r"sw ({SAVED}), (0x[\da-f]+)\(\$sp\)"), &rows[i - 3].1) else { continue };
        if reloads.get(&store[2]).copied().unwrap_or(0) < 2 || rows[i - 3].1 != rows[i - 3].2 {
            continue;
        }
        let copied = fm(&format!(r"move ({SAVED}), {}", esc(&store[1])), &rows[i + 4].1);
        let other = fm(&format!(r"move ({SAVED}), ({SAVED})"), &rows[i + 4].2);
        let global_store = fm(&format!(r"sw {}, %lo\(({IDENT})\)\(\$at\)", esc(&store[1])), &rows[i - 1].1);
        let (Some(copied), Some(other), Some(global_store)) = (copied, other, global_store) else { continue };
        let zero = format!("move {}, $zero", store[1]);
        if copied[1] != other[1]
            && other[2] != store[1]
            && rows[i + 3].1 == rows[i + 3].2
            && rows[i + 3].1.starts_with("lbu $v0, ")
            && rows[i.saturating_sub(7)..i - 3].iter().any(|(_, a, b)| *a == zero && *b == zero)
        {
            out.push((call[1].clone(), global_store[1].clone()));
        }
    }
    out
}

fn kind_ok(context: &[char], alias: &str, want: &str) -> bool {
    re(&format!(r"\btypedef\s+([^;{{}}]+?)\s+{alias}\s*;")).find_all(context).iter().all(|m| norm(group(context, m, 1)) == want)
}

fn word_declarations(part: &View, owner: &[char], bits: &[char], number: &[char], kind: &[char], word: &[char], until: usize) -> Vec<usize> {
    let wf = word_float();
    finditer(&wf, &part.clean, part.opening + 1, until)
        .into_iter()
        .filter(|d| {
            let g = |k: usize| group(&part.clean, d, k);
            g(5) == owner && g(2) == bits && g(4) == number && g(3) == kind && g(1) == word
        })
        .map(|d| d[0].unwrap())
        .collect()
}

/// `setup_copy_variants(source, name, rows, header='', max_bytes=65536)`.
pub fn setup_copy_variants(source: &[char], name: &[char], rows: &[Row], header: &[char], max_bytes: i128) -> Option<Vec<(String, Text)>> {
    let srows: Vec<(String, String, String)> = rows.iter().map(|r| (st(&r.0), st(&r.1), st(&r.2))).collect();
    let witnesses = setup_copy_witnesses(&srows);
    let vis = if witnesses.is_empty() { None } else { visible(source, name, header) };
    let Some((part, context)) = vis else { return Some(vec![]) };
    let clean = &part.clean;
    let macros = macros_in(&context);
    let signature = signature_of(&part);
    if !kind_ok(&context, "f32", "float") || !kind_ok(&context, "u32", "unsigned int") {
        return Some(vec![]);
    }
    let r = setup_copy_re();
    let body = part.body();
    for hit in finditer(&r, clean, part.opening + 1, part.end) {
        let n = |k: &str| named(clean, &r, &hit, k);
        let names: BTreeSet<Text> = ["owner", "arg", "x", "y", "z", "global", "speed"].iter().map(|k| n(k)).collect();
        let whole = group(clean, &hit, 0);
        let (setup, global, arg, y, kind) = (st(&n("setup")), st(&n("global")), st(&n("arg")), n("y"), n("kind"));
        if names.len() != 7
            || !witnesses.contains(&(setup.clone(), global.clone()))
            || has_ident(&macros, whole)
            || ["owner", "arg", "y"].iter().any(|k| escaped(body, &n(k)))
            || !plain_scalar(&part, &y, &kind, hit[0].unwrap())
            || re(&format!(r"[(,]\s*void\s*\*\s*{arg}\s*[,)]")).search(&signature, 0).is_none()
            || re(&format!(r"\b{IDENT}\s+\**\s*{arg}\s*[,;=\[]")).search(body, 0).is_some()
        {
            continue;
        }
        let owner = n("owner");
        let declarations = word_declarations(&part, &owner, &n("bits"), &n("number"), &kind, &n("word"), hit[0].unwrap());
        if declarations.len() != 1
            || block_path(&part, declarations[0]) != vec![part.opening]
            || count(&format!(r"\}}\s*{}\b", st(&owner)), body) != 1
        {
            continue;
        }
        let raw = format!("{}.{}", st(&owner), st(&n("bits")));
        let pad = st(&n("pad"));
        let insert = format!("{pad}{raw} = ({raw} >> 16) << 16;\n{pad}{} = {};\n", st(&y), st(&n("view")));
        let (a, b) = named_span(&r, &hit, "copy");
        let e = hit[1].unwrap();
        let trial = edit(source, &[(a, b, vec![]), (e, e, insert.chars().collect())]);
        if (trial.iter().map(|c| c.len_utf8()).sum::<usize>() as i128) <= max_bytes {
            return Some(vec![(SETUP_COPY.to_string(), trial)]);
        }
    }
    Some(vec![])
}

/// `_stack_reload_witnesses(rows)`: `(slot, field)` pairs seen at least twice.
fn stack_reload_witnesses(rows: &[(String, String, String)]) -> R<BTreeSet<(String, i128)>> {
    let load = r"lwc1 (\$f\d+), (0x[\da-f]+)\(\$sp\)";
    let store = r"swc1 (\$f\d+), (0x[\da-f]+)\((\$\w+)\)";
    let mut counts: BTreeMap<(String, i128), usize> = BTreeMap::new();
    for (i, (_, target, candidate)) in rows.iter().enumerate() {
        let (Some(a), Some(b)) = (fm(load, target), fm(load, candidate)) else { continue };
        if a[1] != "$f16" || a[1] == b[1] || a[2] != b[2] {
            continue;
        }
        for (_, t, c) in &rows[(i + 1).min(rows.len())..(i + 4).min(rows.len())] {
            let (lhs, rhs) = (fm(store, t), fm(store, c));
            if let (Some(l), Some(r)) = (lhs, rhs) {
                if l[1] == a[1] && r[1] == b[1] && l[2..] == r[2..] && l[3] != "$sp" {
                    *counts.entry((a[2].clone(), hex(&l[2])?)).or_default() += 1;
                    break;
                }
            }
        }
    }
    Ok(counts.into_iter().filter(|(_, c)| *c >= 2).map(|(k, _)| k).collect())
}

/// `_matched_reset_slot(rows, symbol, reloads)`.
fn matched_reset_slot(rows: &[(String, String, String)], symbol: &[char], reloads: &BTreeSet<(String, i128)>) -> bool {
    let pattern = format!(r"sw ({SAVED}), %lo\({}\)\(\$\w+\)", st(symbol));
    let slots: BTreeSet<&String> = reloads.iter().map(|(s, _)| s).collect();
    for i in 0..rows.len().saturating_sub(1) {
        let (_, target, candidate) = &rows[i];
        if target != candidate {
            continue;
        }
        let Some(store) = fm(&pattern, target) else { continue };
        if slots.iter().any(|slot| {
            let want = format!("sw {}, {}($sp)", store[1], slot);
            rows[i + 1].1 == want && rows[i + 1].2 == want
        }) {
            return true;
        }
    }
    false
}

/// `_pointer_declaration(part, setup, rows)`: `Ok(None)` is Python's `None`.
fn pointer_declaration(part: &View, setup_arg: &[char], setup_start: usize, rows: &[(String, String, String)]) -> R<Option<usize>> {
    let clean = &part.clean;
    let mut offsets: BTreeSet<i128> = BTreeSet::new();
    for (i, (_, target, candidate)) in rows.iter().take(60).enumerate() {
        if target != candidate {
            continue;
        }
        let Some(m) = fm(r"lw (\$t\d+), (0x[\da-f]+)\((\$s\d+)\)", target) else { continue };
        let want = format!(r"sw {}, 0x[\da-f]+\(\$sp\)", esc(&m[1]));
        if rows[(i + 1).min(rows.len())..(i + 8).min(rows.len())].iter().any(|(_, a, b)| a == b && fm(&want, a).is_some()) {
            offsets.insert(hex(&m[2])?);
        }
    }
    let pr = pointer_read();
    for read in finditer(&pr, clean, part.opening + 1, setup_start) {
        if group(clean, &read, 2) != setup_arg {
            continue;
        }
        let off = integer(group(clean, &read, 3)).ok_or(())?;
        if !offsets.contains(&off) || block_path(part, read[0].unwrap()) != vec![part.opening] {
            continue;
        }
        let decl = re_m(&format!(r"^[ \t]*void\s*\*\s*{}\s*;", st(group(clean, &read, 1))));
        let found = finditer(&decl, clean, part.opening + 1, read[0].unwrap());
        if found.len() == 1 && block_path(part, found[0][0].unwrap()) == vec![part.opening] {
            return Ok(Some(found[0][0].unwrap()));
        }
    }
    Ok(None)
}

/// `_frame_tail(part, setup, macros)`: the `(start, end)` of the whole tail match.
fn frame_tail(part: &View, record: &[char], member: &[char], kind: &[char], setup_start: usize, macros: &BTreeSet<Text>) -> Option<(usize, usize)> {
    let clean = &part.clean;
    let (record_s, member_s, kind_s) = (st(record), st(member), st(kind));
    let tail = re_m(&format!(
        r"^[ \t]*(?:u32|unsigned\s+int)\s+({IDENT})\s*\[\s*2\s*\]\s*;[ \t]*\n[ \t]*volatile\s+{kind_s}\s+{member_s}\s*;[ \t]*\n(?=\s*$)"
    ));
    for start in finditer(&re_m(r"^[ \t]*struct\s*\{"), clean, part.opening + 1, setup_start) {
        let Some(end) = close(clean, start[1].unwrap() - 1, '{', '}').filter(|&e| e != 0) else { continue };
        if block_path(part, start[0].unwrap()) != vec![part.opening] {
            continue;
        }
        let Some(declaration) = re(&format!(r"\s*{record_s}\s*;")).match_at(&clean[end..setup_start.max(end)], 0) else { continue };
        if !matches!(rstrip(&clean[part.opening..start[0].unwrap()]).last(), Some('{' | '}' | ';')) {
            continue;
        }
        if start[1].unwrap() > end - 1 {
            continue;
        }
        let region = &clean[..end - 1];
        let Some(t) = tail.search(region, start[1].unwrap()) else { continue };
        let unused = group(clean, &t, 1);
        if macros.contains(&unused.to_vec())
            || re(&format!(r"\b{}\b", st(unused))).search(&clean[end..part.end], 0).is_some()
            || count(&format!(r"\}}\s*{record_s}\b"), part.body()) != 1
        {
            continue;
        }
        let after = (end + declaration[1].unwrap()).min(part.end);
        if re(&format!(r"\b{record_s}\b(?!\s*\.)")).search(&clean[after.min(part.end)..part.end], 0).is_some() {
            continue;
        }
        return Some((t[0].unwrap(), t[1].unwrap()));
    }
    None
}

/// `_reset_sites(part, setup, slot, macros)`: the late reset match and the uses of the slot.
#[allow(clippy::type_complexity)]
fn reset_sites(part: &View, r: &Regex, setup: &Caps, slot: &str, macros: &BTreeSet<Text>) -> Option<((usize, usize, usize, usize), Vec<(usize, usize)>)> {
    let clean = &part.clean;
    let n = |k: &str| named(clean, r, setup, k);
    let (setup_start, setup_end) = (setup[0].unwrap(), setup[1].unwrap());
    let late_pattern = format!(
        r"^[ \t]*{}\.{}\s*=\s*{}\s*;[ \t]*\n[ \t]*{}\s*=\s*{}\s*;[ \t]*\n([ \t]*){slot}\s*=\s*{}\s*;[ \t]*\n",
        st(&n("owner")), st(&n("bits")), esc(&st(&n("zero"))), st(&n("global")), st(&n("view")), st(&n("view"))
    );
    let late = finditer(&re_m(&late_pattern), clean, setup_end, part.end);
    if late.len() != 1 || [n("arg"), n("record"), n("member")].iter().any(|k| macros.contains(k)) {
        return None;
    }
    if re(&format!(r"(?<!&)&(?!&)\s*\(*\s*{slot}\b")).search(part.body(), 0).is_some() {
        return None;
    }
    let uses: Vec<(usize, usize)> = finditer(&re(&format!(r"\b{slot}\b")), clean, part.opening + 1, part.end).iter().map(|m| (m[0].unwrap(), m[1].unwrap())).collect();
    if uses.len() != 7 || uses.iter().any(|u| u.0 < setup_start) {
        return None;
    }
    let assign = re(r"\s*=(?!=)");
    let zeroed = re(r"\s*=\s*0\.0f\s*;");
    let assignments: Vec<&(usize, usize)> = uses.iter().filter(|u| assign.match_at(&clean[u.1..part.end], 0).is_some()).collect();
    let l = &late[0];
    if assignments.len() != 4
        || assignments.iter().any(|u| {
            !(setup_start <= u.0 && u.0 < setup_end) && !(l[0].unwrap() <= u.0 && u.0 < l[1].unwrap()) && zeroed.match_at(&clean[u.1..part.end], 0).is_none()
        })
    {
        return None;
    }
    Some(((l[0].unwrap(), l[1].unwrap(), l[2].unwrap(), l[3].unwrap()), uses))
}

#[allow(clippy::too_many_arguments)]
fn scalar_copies(part: &View, kind: &[char], arg: &[char], slot: &str, uses: &[(usize, usize)], writeback: (usize, usize), fields: &BTreeSet<i128>) -> R<bool> {
    let clean = &part.clean;
    let copies = re(&format!(
        r"(?:[ \t]*\*\(\({}\s*\*\)\s*\(\(\(char\s*\*\)\s*{}\)\s*\+\s*(0x[\da-fA-F]+)\)\)\s*=\s*{slot}\s*;[ \t]*)\Z",
        st(kind), st(arg)
    ));
    let assign = re(r"\s*=(?!=)");
    let mut matched = 0;
    for hit in uses {
        if (writeback.0 <= hit.0 && hit.0 < writeback.1) || assign.match_at(&clean[hit.1..part.end], 0).is_some() {
            continue;
        }
        let start = clean[part.opening..hit.0].iter().rposition(|&c| c == '\n').map_or(0, |p| p + part.opening + 1);
        let Some(end) = clean[hit.1..part.end].iter().position(|&c| c == '\n').map(|p| p + hit.1) else { return Ok(false) };
        let Some(copy) = copies.match_at(&clean[..end], start) else { return Ok(false) };
        if !fields.contains(&hex(&st(group(clean, &copy, 1)))?) {
            return Ok(false);
        }
        matched += 1;
    }
    Ok(matched == 2)
}

type Change = (usize, usize, Text);

fn writeback_edits(source: &[char], part: &View, r: &Regex, setup: &Caps, local: &str, macros: &BTreeSet<Text>, fields: &BTreeSet<i128>) -> R<Vec<Change>> {
    let clean = &part.clean;
    let n = |k: &str| named(clean, r, setup, k);
    let key: Text = format!("{}.{}", st(&n("record")), st(&n("member"))).chars().collect();
    let order: Vec<Text> = vec![n("x"), n("y"), n("z"), n("global"), key.clone(), n("view")];
    let setup_end = setup[1].unwrap();
    for (reads, additions, stores) in split_field_updates(part, macros).ok_or(())? {
        if reads.len() != order.len() || reads[0].start < setup_end {
            continue;
        }
        let mut by_value: Vec<(Text, usize)> = vec![];
        for (i, a) in additions.iter().enumerate() {
            by_value.retain(|(k, _)| *k != a.delta);
            by_value.push((a.delta.clone(), i));
        }
        let lookup = |v: &Text| by_value.iter().find(|(k, _)| k == v).map(|(_, i)| *i);
        let have: BTreeSet<&Text> = by_value.iter().map(|(k, _)| k).collect();
        let want: BTreeSet<&Text> = order.iter().collect();
        if have != want || order.iter().any(|o| macros.contains(o)) {
            continue;
        }
        let key_idx = lookup(&key).ok_or(())?;
        if !fields.contains(&hex(&st(&reads[key_idx].offset))?) || reads[0].base != n("arg") {
            continue;
        }
        let mut update: Text = vec![];
        for op in &order {
            let i = lookup(op).ok_or(())?;
            update.extend_from_slice(&source[reads[i].start..additions[i].end]);
        }
        let update = replace_all(&update, &key, &local.chars().collect::<Vec<_>>());
        let mut store_spans: Vec<Text> = vec![];
        for op in &order {
            let i = lookup(op).ok_or(())?;
            let store = stores.iter().rev().find(|s| s.local == reads[i].local).ok_or(())?;
            store_spans.push(source[store.start..store.end].to_vec());
        }
        let last = stores.last().unwrap().end;
        return Ok([[5usize, 4, 1, 0, 2, 3], [5, 4, 0, 1, 3, 2]]
            .iter()
            .map(|o| {
                let mut text = update.clone();
                for &index in o {
                    text.extend_from_slice(&store_spans[index]);
                }
                (reads[0].start, last, text)
            })
            .collect());
    }
    Ok(vec![])
}

fn replace_all(text: &[char], old: &[char], new: &[char]) -> Text {
    let mut out = vec![];
    let mut i = 0;
    while i < text.len() {
        if !old.is_empty() && text[i..].starts_with(old) {
            out.extend_from_slice(new);
            i += old.len();
        } else {
            out.push(text[i]);
            i += 1;
        }
    }
    out
}

fn run(source: &[char], name: &[char], rows: &[Row], header: &[char], max_bytes: i128) -> R<Vec<(String, Text)>> {
    let srows: Vec<(String, String, String)> = rows.iter().map(|r| (st(&r.0), st(&r.1), st(&r.2))).collect();
    let reloads = stack_reload_witnesses(&srows)?;
    let vis = if reloads.is_empty() { None } else { visible(source, name, header) };
    let Some((part, context)) = vis else { return Ok(vec![]) };
    let clean = &part.clean;
    let fields: BTreeSet<i128> = reloads.iter().map(|(_, f)| *f).collect();
    let macros = macros_in(&context);
    if re_m(r"^\s*#\s*pragma\s+STDC\s+FENV_ACCESS\s+ON").search(&context, 0).is_some() || !kind_ok(&context, "f32", "float") {
        return Ok(vec![]);
    }
    let signature = signature_of(&part);
    let body = part.body();
    let r = start_re();
    for setup in finditer(&r, clean, part.opening + 1, part.end) {
        let n = |k: &str| named(clean, &r, &setup, k);
        let (arg, global, kind, owner) = (st(&n("arg")), n("global"), n("kind"), n("owner"));
        let s0 = setup[0].unwrap();
        let (x, y, z) = (n("x"), n("y"), n("z"));
        let distinct: BTreeSet<&Text> = [&x, &y, &z].into_iter().collect();
        if has_ident(&macros, group(clean, &setup, 0))
            || !matched_reset_slot(&srows, &global, &reloads)
            || re(&format!(r"[(,]\s*void\s*\*\s*{arg}\s*[,)]")).search(&signature, 0).is_none()
            || re(&format!(r"\b{IDENT}\s+\**\s*{arg}\s*[,;=\[]")).search(body, 0).is_some()
            || count_m(&format!(r"^[ \t]*extern\s+{}\s+{}\s*;", st(&kind), st(&global)), &context) != 1
            || count(&format!(r"\b(?:f32|float)\s+{}\b", st(&global)), &context) != 1
            || !(plain_scalar(&part, &y, &kind, s0) && plain_scalar(&part, &z, &kind, s0))
            || escaped(body, &owner)
            || escaped(body, &x)
            || escaped(body, &n("arg"))
            || distinct.len() != 3
        {
            continue;
        }
        let declarations = word_declarations(&part, &owner, &n("bits"), &n("number"), &kind, &n("word"), s0);
        if declarations.len() != 1
            || block_path(&part, declarations[0]) != vec![part.opening]
            || !matches!(rstrip(&clean[part.opening..declarations[0]]).last(), Some('{' | '}' | ';'))
            || count(&format!(r"\}}\s*{}\b", st(&owner)), body) != 1
        {
            continue;
        }
        let pointer = pointer_declaration(&part, &n("arg"), s0, &srows)?;
        let tail = frame_tail(&part, &n("record"), &n("member"), &kind, s0, &macros);
        let slot = esc(&format!("{}.{}", st(&n("record")), st(&n("member"))));
        let sites = reset_sites(&part, &r, &setup, &slot, &macros);
        let (Some(pointer), Some(tail), Some((late, uses))) = (pointer, tail, sites) else { continue };
        let pad = st(&n("pad"));
        let local = fresh(source, header, "speed_delta");
        let writebacks = writeback_edits(source, &part, &r, &setup, &local, &macros, &fields)?;
        if writebacks.is_empty() || !scalar_copies(&part, &kind, &n("arg"), &slot, &uses, (writebacks[0].0, writebacks[0].1), &fields)? {
            continue;
        }
        let (kind_s, view_s) = (st(&kind), st(&n("view")));
        let raw = format!("{}.{}", st(&owner), st(&n("bits")));
        let mut before = format!("{pad}{raw} = {};\n{pad}{{\n", st(&n("zero")));
        before += &format!("{pad}{kind_s} {} = 0.0f;\n{pad}{local} = {view_s};\n", st(&x));
        before += &format!("{pad}{} = 0.0f;\n{pad}{} = 0.0f;\n{pad}{} = 0.0f;\n", st(&global), st(&y), st(&z));
        before += &format!("{pad}{}({});\n", st(&n("setup")), st(&n("arg")));
        let initialize: Change = (s0, setup[1].unwrap(), before.chars().collect());
        let insert_at = late.2;
        let insert_text = st(&clean[late.2..late.3]);
        let redefine: Change = (insert_at, insert_at, format!("{insert_text}{raw} = ({raw} >> 16) << 16;\n").chars().collect());
        let separate: Vec<Change> = vec![(pointer, pointer, format!("  {kind_s} {local};\n").chars().collect()), (tail.0, tail.1, vec![])];
        let (wb_start, wb_end) = (writebacks[0].0, writebacks[0].1);
        let accesses: Vec<Change> = uses
            .iter()
            .filter(|u| !(s0 <= u.0 && u.0 < setup[1].unwrap()) && !(wb_start <= u.0 && u.0 < wb_end))
            .map(|u| (u.0, u.1, local.chars().collect()))
            .collect();
        let mut allowed = vec![];
        for writeback in &writebacks {
            let mut edits: Vec<Change> = separate.clone();
            edits.push(initialize.clone());
            edits.push(redefine.clone());
            edits.push(writeback.clone());
            edits.extend(accesses.iter().cloned());
            let trial = edit(source, &edits);
            if (trial.iter().map(|c| c.len_utf8()).sum::<usize>() as i128) <= max_bytes {
                allowed.push((FAMILY.to_string(), trial));
            }
        }
        if !allowed.is_empty() {
            return Ok(allowed);
        }
    }
    Ok(vec![])
}

fn count_m(pattern: &str, t: &[char]) -> usize {
    re_m(pattern).find_all(t).len()
}

/// `variants(source, name, rows, header='', max_bytes=65536)`; `None` where a number does not fit 128 bits.
pub fn variants(source: &[char], name: &[char], rows: &[Row], header: &[char], max_bytes: i128) -> Option<Vec<(String, Text)>> {
    run(source, name, rows, header, max_bytes).ok()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let rows = |x: &str| -> Vec<Row> { items(x).iter().map(|r| { let p = items(r); (text(p[0]), text(p[1]), text(p[2])) }).collect() };
    let answer = |v: Option<Vec<(String, Text)>>| match v {
        Some(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
        None => "ni".to_string(),
    };
    match name {
        "native_float_spill.variants" => Some(answer(variants(&text(a[0]), &text(a[1]), &rows(a[2]), &text(a[3]), a[4].parse().unwrap()))),
        "native_float_spill.setup_copy_variants" => Some(answer(setup_copy_variants(&text(a[0]), &text(a[1]), &rows(a[2]), &text(a[3]), a[4].parse().unwrap()))),
        _ => None,
    }
}
