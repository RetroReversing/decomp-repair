//! smoothing_call_before_read.py: stage a float sample before reading the old smoothing field.
//! Public: [`variants`]`(source, name, rows, header)`, `rows` being `[marker, left, right]` triples. Complete; a row that is not
//! three strings, a literal Python's `int` rejects and a code constant beyond 2^100 are handed back (`None`, `ni`).
use super::clamp_return_local::field;
use super::integer_repair_support::{edit, integer, View, IDENT, NUMBER};
use super::operand_lifetime_repairs::{escaped, in_scope, local, typed_locals, visible};
use super::pattern_repairs::{close_paren, finditer, group, re, re_m, rstrip, slice, span};
use super::pointer_pair_repairs::declarations;
use super::wave21a_util::encode;
use super::wave3_m_util::fullmatch;
use super::{cs, escape};
use std::collections::BTreeSet;

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;

pub const FAMILY: &str = "smoothing_call_before_read";
pub const RECORD: &str = "record_read_after_projection";
const FPR: &str = r"\$f(?:[12]?[0-9]|3[01])";
const SAVED: &str = r"\$f(?:20|22|24|26|28|30)";

fn full(p: &str, t: &[char]) -> Option<Caps> {
    fullmatch(&[&cs(p)], 0, t)
}
fn st(t: &[char]) -> String { t.iter().collect() }
fn esc(t: &[char]) -> String { st(&escape(t)) }

type RecordW = BTreeSet<(Text, i128, i128, i128)>;

/// `_record_evidence(rows)`; `None` where Python raises.
fn record_evidence(rows: &[[Text; 3]]) -> Option<RecordW> {
    let pointer_p = format!(r"lw (\$\w+), ({NUMBER})\((\$\w+)\)");
    let flag_p = format!(r"lhu (\$\w+), ({NUMBER})\((\$\w+)\)");
    let call_p = format!(r"jal ({IDENT})");
    let targets: Vec<(usize, &Text)> = rows.iter().enumerate().filter(|(_, r)| !r[1].is_empty()).map(|(i, r)| (i, &r[1])).collect();
    let mut out = RecordW::new();
    if targets.len() < 10 { return Some(out); }
    for j in 4..targets.len() - 5 {
        let (index, op) = targets[j];
        let Some(pointer) = full(&pointer_p, op) else { continue };
        if full(r"\$a[0-3]", group(op, &pointer, 1)).is_none() || !rows[index][2].is_empty() { continue; }
        if full(&format!(r"mul\.s \$f0, {SAVED}, \$f0"), targets[j - 1].1).is_none() { continue; }
        let (call_index, call_line) = targets[j - 4];
        let Some(call) = full(&call_p, call_line) else { continue };
        if rows[call_index][2] != *call_line { continue; }
        let region = &targets[j + 1..j + 6];
        let p1 = group(op, &pointer, 1);
        let flag = region[..3].iter().find_map(|(row, line)| full(&flag_p, line).filter(|m| group(line, m, 3) == p1).map(|m| (*row, *line, m)));
        let Some((flag_index, fline, load)) = flag else { continue };
        let l1 = group(fline, &load, 1);
        let mask_p = format!(r"andi {}, {}, ({NUMBER})", esc(l1), esc(l1));
        let mask = region.iter().find_map(|(row, line)| {
            if *row > flag_index && rows[*row][2] == **line { full(&mask_p, line).map(|m| group(line, &m, 1).to_vec()) } else { None }
        });
        let Some(mask) = mask else { continue };
        let from = targets[j.saturating_sub(8)].0;
        let before: Vec<&Text> = if from < call_index { rows[from..call_index].iter().map(|r| &r[2]).filter(|r| !r.is_empty()).collect() } else { vec![] };
        for entry in before {
            let Some(early) = full(&pointer_p, entry) else { continue };
            if full(r"\$s[0-7]|\$fp", group(entry, &early, 1)).is_none() { continue; }
            if group(entry, &early, 2) != group(op, &pointer, 2) || group(entry, &early, 3) != group(op, &pointer, 3) { continue; }
            let want = cs(&format!("lhu {}, {}({})", st(l1), st(group(fline, &load, 2)), st(group(entry, &early, 1))));
            if rows[flag_index][2] == want {
                out.insert((group(call_line, &call, 1).to_vec(), integer(group(op, &pointer, 2))?, integer(group(fline, &load, 2))?, integer(&mask)?));
            }
        }
    }
    Some(out)
}

/// `_record_proposals(...)`, stopping after `limit` proposals.
fn record_proposals(source: &[char], part: &View, context: &[char], macros: &BTreeSet<Text>, witnesses: &RecordW, limit: usize) -> Option<Vec<(String, Text)>> {
    let mut out = vec![];
    let c = &part.clean;
    let mut available: Vec<(Text, usize)> = vec![];
    for d in declarations(part, true) {
        let n = d.name(part).to_vec();
        match available.iter_mut().find(|(k, _)| *k == n) { Some(s) => s.1 = d.start, None => available.push((n, d.start)) }
    }
    let floats = typed_locals(part, r"(?:f32|float)");
    if re(r"\btypedef\b[^;\n]*\b(?:volatile|_Atomic)\b[^;\n]*\bu16\s*;").search(context, 0).is_some() { return Some(out); }
    let pr = re_m(&format!(
        r"^(([ \t]*)({IDENT})\s*=\s*\*\(\s*\(\s*void\s*\*\s*\*\s*\)\s*\(\s*\(\s*\(\s*char\s*\*\s*\)\s*({IDENT})\s*\)\s*\+\s*({NUMBER})\s*\)\s*\)\s*;[ \t]*\n)(\2({IDENT})\s*\+=\s*{IDENT}\s*\*\s*({IDENT})\(([^;{{}}\n]+)\)\s*;[ \t]*\n)\2if\s*\("
    ));
    for m in finditer(&pr, c, part.opening + 1, part.end) {
        if out.len() >= limit { break; }
        let (ms, me) = (m[0].unwrap(), m[1].unwrap());
        let (record, base, call, acc) = (group(c, &m, 3), group(c, &m, 4), group(c, &m, 8), group(c, &m, 7));
        let args = group(c, &m, 9);
        let arguments: BTreeSet<Text> = re(IDENT).find_all(args).iter().map(|x| group(args, x, 0).to_vec()).collect();
        let Some(av) = available.iter().find(|(k, _)| k == record) else { continue };
        let Some(fl) = local(&floats, acc) else { continue };
        if !in_scope(part, av.1, ms) || !in_scope(part, fl.1, ms) || record == base || arguments.contains(record) || !arguments.contains(base)
            || escaped(part.body(), base) || re(r"=|\+\+|--").search(args, 0).is_some()
            || re(&format!(r"\b(?:f32|float)\s+{}\s*\(", st(call))).search(context, 0).is_none() { continue; }
        let Some(end) = close_paren(c, me - 1) else { continue };
        if end == 0 || re(r"/[*/]|#").search(slice(source, ms, end), 0).is_some() { continue; }
        let w = slice(c, ms, end);
        if re(IDENT).find_all(w).iter().any(|id| macros.contains(group(w, id, 0))) { continue; }
        let prefix = rstrip(slice(c, part.opening + 1, ms));
        if let Some(l) = prefix.last() { if !";{}:".contains(*l) { continue; } }
        let condition = slice(c, me, end);
        let fp = format!(
            r"\*\s*\(\s*\(\s*(?:u16|unsigned\s+short)\s*\*\s*\)\s*\(\s*\(\s*\(\s*char\s*\*\s*\)\s*{}\s*\)\s*\+\s*({NUMBER})\s*\)\s*\)\s*\)*\s*&\s*({NUMBER})",
            st(record)
        );
        let Some(flag) = re(&fp).search(condition, 0) else { continue };
        if re(r"[^\s(!]").search(&condition[..flag[0].unwrap()], 0).is_some() { continue; }
        let key = (call.to_vec(), integer(group(c, &m, 5))?, integer(group(condition, &flag, 1))?, integer(group(condition, &flag, 2))?);
        if witnesses.contains(&key) {
            let (cap, proj) = (span(&m, 1), span(&m, 6));
            let mut text = slice(source, proj.0, proj.1).to_vec();
            text.extend_from_slice(slice(source, cap.0, cap.1));
            out.push((RECORD.to_string(), edit(source, &[(ms, proj.1, text)])));
        }
    }
    Some(out)
}

type Wit = BTreeSet<(Text, i128, i128)>;

/// `_evidence(rows)`; `None` where Python raises.
fn evidence(rows: &[[Text; 3]]) -> Option<Wit> {
    let mul_p = format!(r"mul\.s ({SAVED}), \$f0, ({FPR})");
    let load_p = format!(r"lwc1 ({FPR}), ({NUMBER})(\(\$\w+\))");
    let target: Vec<(usize, &Text)> = rows.iter().enumerate().filter(|(_, r)| !r[1].is_empty()).map(|(i, r)| (i, &r[1])).collect();
    let mut out = Wit::new();
    if target.len() < 9 { return Some(out); }
    for j in 6..target.len() - 2 {
        let op = target[j].1;
        let (Some(mul), Some(load)) = (full(&mul_p, op), full(&load_p, target[j + 1].1)) else { continue };
        let ld = target[j + 1].1;
        if *target[j + 2].1 != cs(&format!("sub.s $f2, {}, {}", st(group(op, &mul, 1)), st(group(ld, &load, 1)))) { continue; }
        let before: Vec<&Text> = target[j - 6..j].iter().map(|t| t.1).collect();
        let (Some(call), Some(upper), Some(lower)) = (full(&format!(r"jal ({IDENT})"), before[0]), full(&format!(r"lui \$at, ({NUMBER})"), before[2]), full(&format!(r"ori \$at, \$at, ({NUMBER})"), before[3])) else { continue };
        if *before[4] != cs(&format!("mtc1 $at, {}", st(group(op, &mul, 2)))) || *before[5] != cs("nop") { continue; }
        let from = target[j - 6].0.saturating_sub(1);
        let candidates: Vec<&Text> = rows[from..=target[j + 2].0].iter().map(|r| &r[2]).filter(|r| !r.is_empty()).collect();
        let Some(call_at) = candidates.iter().position(|l| **l == *before[0]) else { continue };
        let same = |t: &Text| full(&load_p, t).is_some_and(|m| group(t, &m, 2) == group(ld, &load, 2) && group(t, &m, 3) == group(ld, &load, 3));
        if candidates[call_at + 1..].iter().any(|t| same(t)) { continue; }
        if candidates[..call_at].iter().any(|t| same(t)) {
            let (u, l) = (integer(group(before[2], &upper, 1))?, integer(group(before[3], &lower, 1))?);
            if !(0..1i128 << 100).contains(&u) { return None; }
            out.insert((group(before[0], &call, 1).to_vec(), integer(group(ld, &load, 2))?, (u << 16) | l));
        }
    }
    Some(out)
}

/// `variants(source, name, rows, *, header='')`.
pub fn variants(source: &[char], name: &[char], rows: &[[Text; 3]], header: &[char]) -> Option<Vec<(String, Text)>> {
    let witnesses = evidence(rows)?;
    let records = record_evidence(rows)?;
    let vis = if !witnesses.is_empty() || !records.is_empty() { visible(source, name, header) } else { None };
    let Some((part, context)) = vis else { return Some(vec![]) };
    if re(r"\btypedef\b[^;\n]*\b(?:volatile|_Atomic)\b[^;\n]*\bf32\s*;").search(&context, 0).is_some() { return Some(vec![]); }
    let available = typed_locals(&part, r"(?:f32|float)");
    let macros: BTreeSet<Text> = re_m(&format!(r"^[ \t]*#\s*(?:define|undef)\s+({IDENT})")).find_all(&context).iter().map(|m| group(&context, m, 1).to_vec()).collect();
    let c = &part.clean;
    let prefix = slice(c, 0, part.opening);
    let lit = r"\d+\.\d+[fF]";
    let arg = format!(r"(?:{IDENT}|-?{NUMBER})");
    let src = re_m(&format!(
        r"^([ \t]*)({IDENT})\s*=\s*(\*[^;={{}}\n]+?)\s*;\s*({IDENT})\s*=\s*\(\(\s*(\(\s*(({IDENT})\(\s*(?:{arg}\s*(?:,\s*{arg}\s*)*)?\)\s*\*\s*({lit}))\s*\))\s*-\s*\2\)\s*\*\s*{lit}\)\s*\+\s*\2\s*;\s*\3\s*=\s*\4\s*;\s*if\s*\(\s*\4\s*<\s*\(-{lit}\)\s*\)"
    ));
    let mut proposals: Vec<(String, Text)> = vec![];
    for m in finditer(&src, c, part.opening + 1, part.end) {
        let (ms, me) = (m[0].unwrap(), m[1].unwrap());
        let (pad, old, result, call) = (group(c, &m, 1), group(c, &m, 2), group(c, &m, 4), group(c, &m, 7));
        let Some(f) = field(group(c, &m, 3), prefix)? else { continue };
        if result == old || result == &f.0[..] { continue; }
        if re(&format!(r"\b(?:f32|float)\s+{}\s*\(", st(call))).search(&context, 0).is_none() { continue; }
        if [result, old].iter().any(|l| local(&available, l).map_or(true, |d| !in_scope(&part, d.1, ms)) || escaped(part.body(), l)) { continue; }
        if [result, old, &f.0[..]].iter().any(|l| re(&format!(r"\b(?:volatile|_Atomic)\b[^;{{}}\n]*\b{}\b", st(l))).search(&context, 0).is_some()) { continue; }
        let expr = group(c, &m, 6);
        let whole = slice(c, ms, me);
        if re(IDENT).find_all(expr).iter().any(|id| group(expr, id, 0) == old)
            || re(IDENT).find_all(whole).iter().any(|id| macros.contains(group(whole, id, 0))) { continue; }
        if re(r"/[*/]|#").search(slice(source, ms, me), 0).is_some() { continue; }
        let before = rstrip(slice(c, part.opening + 1, ms));
        if let Some(l) = before.last() { if !";{}:".contains(*l) { continue; } }
        let scale = group(c, &m, 8);
        let digits = st(&scale[..scale.len() - 1]);
        if !digits.is_ascii() { return None; }
        let x: f64 = digits.parse().ok()?;
        if x.is_finite() && (x as f32).is_infinite() { continue; }
        let bits = (x as f32).to_bits() as i128;
        if !witnesses.contains(&(call.to_vec(), f.1, bits)) { continue; }
        let es = span(&m, 6);
        let ms_span = span(&m, 5);
        let intro = format!("{}{} = {};\n", st(pad), st(result), st(slice(source, es.0, es.1)));
        proposals.push((FAMILY.to_string(), edit(source, &[(ms, ms, cs(&intro)), (ms_span.0, ms_span.1, result.to_vec())])));
        if proposals.len() == 4 { break; }
    }
    if !records.is_empty() && proposals.len() < 4 {
        let more = record_proposals(source, &part, &context, &macros, &records, 4 - proposals.len())?;
        proposals.extend(more);
    }
    Some(proposals)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{items, text};
    match name {
        "smoothing_call_before_read.variants" => {
            if a.len() < 3 || a.len() > 4 || a.iter().any(|x| *x == "none") || !a[2].starts_with('[') { return Some("ni".into()); }
            let header = if a.len() == 4 { text(a[3]) } else { vec![] };
            let mut rows: Vec<[Text; 3]> = vec![];
            for item in items(a[2]) {
                if !item.starts_with('[') { return Some("ni".into()); }
                let parts = items(item);
                if parts.len() != 3 || parts.iter().any(|p| p.starts_with('[')) { return Some("ni".into()); }
                rows.push([text(parts[0]), text(parts[1]), text(parts[2])]);
            }
            Some(match variants(&text(a[0]), &text(a[1]), &rows, &header) {
                Some(r) => encode(&r.iter().map(|(f, t)| (f.as_str(), t.clone())).collect::<Vec<_>>()),
                None => "ni".into(),
            })
        }
        _ => None,
    }
}
