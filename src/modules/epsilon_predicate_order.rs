//! epsilon_predicate_order.py: swap the inverted integer predicates materialized from a float tolerance test.
//! Public: [`variants`]`(source, name, asm)` and [`staged_variants`]`(source, name, rows, header)` (`rows` being
//! `[marker, left, right]` triples). Complete; a row that is not three strings, a literal Python's `int` rejects, a limit with
//! non-ASCII digits and a function nested too deeply for the flow analysis are handed back (`None`, `ni`).
use super::integer_repair_support::{edit, integer, view, IDENT, NUMBER};
use super::mips_returns::instructions;
use super::operand_lifetime_repairs::{escaped, in_scope, local, typed_locals, visible};
use super::pattern_repairs::{finditer, group, re, re_m, slice, span, Edit};
use super::wave21a_util::encode;
use super::wave3_m_util::fullmatch;
use super::cs;
use std::collections::BTreeSet;

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;

pub const FAMILY: &str = "epsilon_predicate_order";
pub const STAGED: &str = "staged_epsilon_predicate_order";
const FLAG1: &str = r"var_v1(?:_\d+)?";
const FLAG0: &str = r"var_v0(?:_\d+)?";
const EPSILON: &str = r"\d+\.\d+[fF]";

fn full(p: &str, t: &[char]) -> Option<Caps> {
    fullmatch(&[&cs(p)], 0, t)
}
fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// `_target_sites(rows)`.
fn target_sites(rows: &[Text]) -> usize {
    let mut count = 0;
    for (i, op) in rows.iter().enumerate() {
        if full(r"or\s+\$v0,\s*\$v1,\s*\$v0", op).is_none() {
            continue;
        }
        let preceding = &rows[i.saturating_sub(4)..i];
        if preceding.len() >= 2
            && full(r"xori\s+\$v0,\s*\$v0,\s*(?:1|0x1)", &preceding[preceding.len() - 1]).is_some()
            && preceding[..preceding.len() - 1].iter().any(|r| full(r"xori\s+\$v1,\s*\$v1,\s*(?:1|0x1)", r).is_some())
            && rows[i.saturating_sub(30)..i].iter().filter(|r| r.starts_with(&cs("c.le.s "))).count() >= 2
        {
            count += 1;
        }
    }
    count
}

/// `variants(source, name, asm)`; `asm` of `none` is read as empty.
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(String, Text)> {
    let has = |needle: &str| {
        let n = cs(needle);
        asm.windows(n.len()).any(|w| w == n.as_slice())
    };
    let part = if !asm.is_empty() && has("xori") && has("c.le.s") { view(source, name) } else { None };
    let Some(part) = part else { return vec![] };
    let target_count = target_sites(&instructions(asm));
    let pair = re(&format!(
        r"\b({FLAG1})\s*=\s*1\s*;\s*if\s*\(\s*!\s*\(\s*({IDENT})\s*<=\s*({EPSILON})\s*\)\s*\)\s*\{{\s*\1\s*=\s*0\s*;\s*\}}\s*({FLAG0})\s*=\s*1\s*;\s*if\s*\(\s*!\s*\(\s*\2\s*>=\s*\(\s*-\s*\3\s*\)\s*\)\s*\)\s*\{{\s*\4\s*=\s*0\s*;\s*\}}\s*if\s*\(\s*\(\s*\(\s*(\1)\s*\^\s*1\s*\)\s*\|\s*\(\s*(\4)\s*\^\s*1\s*\)\s*\)\s*[!=]=\s*0\s*\)"
    ));
    let c = &part.clean;
    let body = part.body();
    let mut choices: Vec<Vec<Edit>> = vec![];
    for hit in finditer(&pair, c, part.opening + 1, part.end) {
        let mut skip = false;
        for k in [1, 4] {
            let flag = st(group(c, &hit, k));
            let decl = re_m(&format!(r"^[ \t]*(?:s32|u32|unsigned\s+int|int)\s+{flag}\s*;"));
            if decl.find_all(body).len() != 1 || re(&format!(r"(?&)\s*\(*\s*{flag}\b")).search(body, 0).is_some() {
                skip = true;
            }
        }
        if skip {
            continue;
        }
        let (l, r) = (span(&hit, 5), span(&hit, 6));
        choices.push(vec![(l.0, l.1, group(c, &hit, 6).to_vec()), (r.0, r.1, group(c, &hit, 5).to_vec())]);
    }
    if choices.is_empty() || choices.len() > target_count {
        return vec![];
    }
    let mut proposals: Vec<Vec<Edit>> = choices.iter().take(4).cloned().collect();
    if choices.len() > 1 {
        proposals.insert(0, choices.iter().flatten().cloned().collect());
    }
    proposals.iter().map(|changes| (FAMILY.to_string(), edit(source, changes))).collect()
}

/// `_bits(target, index, register)`; outer `None` where Python raises (or the constant is beyond 2^100).
fn bits(target: &[(usize, &Text)], index: usize, register: &str) -> Option<Option<i128>> {
    if index < 4 || *target[index - 2].1 != cs(&format!("mtc1 $at, {register}")) || *target[index - 1].1 != cs("nop") {
        return Some(None);
    }
    let (hi, lo) = (target[index - 4].1, target[index - 3].1);
    let (Some(u), Some(l)) = (full(&format!(r"lui \$at, ({NUMBER})"), hi), full(&format!(r"ori \$at, \$at, ({NUMBER})"), lo)) else { return Some(None) };
    let (u, l) = (integer(group(hi, &u, 1))?, integer(group(lo, &l, 1))?);
    if !(0..1i128 << 100).contains(&u) {
        return None;
    }
    Some(Some((u << 16) | l))
}

/// `_staged_sites(rows)` as `(bits, count)` in first-seen order; `None` where Python raises.
fn staged_sites(rows: &[[Text; 3]]) -> Option<Vec<(i128, usize)>> {
    let targets: Vec<(usize, &Text)> = rows.iter().enumerate().filter(|(_, r)| !r[1].is_empty()).map(|(i, r)| (i, &r[1])).collect();
    let mut counts: Vec<(i128, usize)> = vec![];
    let reversed = cs("or $v0, $v0, $v1");
    for i in 14..targets.len() {
        let (index, op) = targets[i];
        if full(r"or\s+\$v0,\s*\$v1,\s*\$v0", op).is_none() || rows[index][2] != reversed {
            continue;
        }
        let prior = &targets[i - 3..i];
        if !(full(r"xori\s+\$v1,\s*\$v1,\s*(?:1|0x1)", prior[0].1).is_some()
            && *prior[1].1 == cs("move $v0, $zero")
            && full(r"xori\s+\$v0,\s*\$v0,\s*(?:1|0x1)", prior[2].1).is_some()
            && prior.iter().all(|(p, line)| rows[*p][2] == **line))
        {
            continue;
        }
        let (after, comparison) = targets[i - 7];
        let cmp = r"c\.le\.s (\$f\d+), (\$f\d+)";
        let Some(low) = full(cmp, comparison) else { continue };
        if rows[after][2] != *comparison {
            continue;
        }
        let lower = match bits(&targets, i - 7, &st(group(comparison, &low, 1)))? {
            Some(b) if b != 0 && b & 0x80000000 != 0 => b,
            _ => continue,
        };
        let low2 = group(comparison, &low, 2).to_vec();
        let stop = 3.max(i.saturating_sub(27));
        let mut j = i as isize - 12;
        while j > stop as isize {
            let (before, line) = targets[j as usize];
            let ju = j as usize;
            j -= 1;
            let Some(high) = full(cmp, line) else { continue };
            if group(line, &high, 1) != low2.as_slice() || rows[before][2] != *line {
                continue;
            }
            if bits(&targets, ju, &st(group(line, &high, 2)))? == Some(lower ^ 0x80000000) {
                let key = lower ^ 0x80000000;
                match counts.iter_mut().find(|(k, _)| *k == key) {
                    Some(slot) => slot.1 += 1,
                    None => counts.push((key, 1)),
                }
                break;
            }
        }
    }
    Some(counts)
}

/// `staged_variants(source, name, rows, *, header='')`.
pub fn staged_variants(source: &[char], name: &[char], rows: &[[Text; 3]], header: &[char]) -> Option<Vec<(String, Text)>> {
    let counts = staged_sites(rows)?;
    let vis = if !counts.is_empty() { visible(source, name, header) } else { None };
    let Some((part, context)) = vis else { return Some(vec![]) };
    if re(r"\btypedef\b[^;\n]*\b(?:volatile|_Atomic)\b[^;\n]*\b(?:s32|u32)\s*;").search(&context, 0).is_some() {
        return Some(vec![]);
    }
    let locals = typed_locals(&part, r"(?:s32|u32|unsigned\s+int|int)");
    let c = &part.clean;
    let macros: BTreeSet<Text> = re_m(&format!(r"^[ \t]*#\s*(?:define|undef)\s+({IDENT})")).find_all(&context).iter().map(|m| group(&context, m, 1).to_vec()).collect();
    let staged = re_m(&format!(
        r"^[ \t]*({IDENT})\s*=\s*1\s*;\s*if\s*\(!\(({IDENT})\s*<=\s*({EPSILON})\)\)\s*\{{\s*\1\s*=\s*(?:\(unsigned\s+int\)\s*)?0\s*;\s*\}}\s*({IDENT})\s*=\s*\1\s*\^\s*1\s*;\s*({IDENT})\s*=\s*1\s*;\s*if\s*\(!\(\2\s*>=\s*\(-\3\)\)\)\s*\{{\s*\5\s*=\s*0\s*;\s*\}}\s*if\s*\(\s*\(\s*(\(\s*\5\s*\^\s*1\s*\))\s*\|\s*(\4)\s*\)\s*[!=]=\s*0\s*\)"
    ));
    let mut choices: Vec<(i128, Vec<[Edit; 2]>)> = vec![];
    for hit in finditer(&staged, c, part.opening + 1, part.end) {
        let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
        let flags = [group(c, &hit, 1), group(c, &hit, 5), group(c, &hit, 4)];
        if flags[0] == flags[1] || flags[0] == flags[2] || flags[1] == flags[2] {
            continue;
        }
        let w = slice(c, hs, he);
        if re(IDENT).find_all(w).iter().any(|id| macros.contains(group(w, id, 0))) {
            continue;
        }
        let mut skip = false;
        for flag in flags {
            match local(&locals, flag) {
                None => skip = true,
                Some(l) => {
                    if !in_scope(&part, l.1, hs) || escaped(part.body(), flag) {
                        skip = true;
                    }
                }
            }
        }
        if skip {
            continue;
        }
        let limit = group(c, &hit, 3);
        if !limit.iter().all(|ch| ch.is_ascii()) {
            return None;
        }
        let value: f64 = st(&limit[..limit.len() - 1]).parse().ok()?;
        let narrow = value as f32;
        if narrow.is_infinite() && !value.is_infinite() {
            continue;
        }
        let key = narrow.to_bits() as i128;
        if counts.iter().any(|(k, _)| *k == key) {
            let (l, r) = (span(&hit, 6), span(&hit, 7));
            let pair = [(l.0, l.1, group(c, &hit, 7).to_vec()), (r.0, r.1, group(c, &hit, 6).to_vec())];
            match choices.iter_mut().find(|(k, _)| *k == key) {
                Some(slot) => slot.1.push(pair),
                None => choices.push((key, vec![pair])),
            }
        }
    }
    let mut changes: Vec<Edit> = vec![];
    for (key, groups) in &choices {
        let wanted = counts.iter().find(|(k, _)| k == key).map(|c| c.1).unwrap_or(0);
        if groups.len() == wanted {
            for pair in groups {
                changes.extend(pair.iter().cloned());
            }
        }
    }
    Some(if changes.is_empty() { vec![] } else { vec![(STAGED.to_string(), edit(source, &changes))] })
}

fn rows_of(arg: &str) -> Option<Vec<[Text; 3]>> {
    use super::fmt::{items, text};
    if !arg.starts_with('[') {
        return None;
    }
    let mut rows: Vec<[Text; 3]> = vec![];
    for item in items(arg) {
        if !item.starts_with('[') {
            return None;
        }
        let parts = items(item);
        if parts.len() != 3 || parts.iter().any(|p| p.starts_with('[')) {
            return None;
        }
        rows.push([text(parts[0]), text(parts[1]), text(parts[2])]);
    }
    Some(rows)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::text;
    match name {
        "epsilon_predicate_order.variants" => {
            if a.len() != 3 || a[0] == "none" || a[1] == "none" || a[2].starts_with('[') {
                return Some("ni".into());
            }
            let asm = if a[2] == "none" { vec![] } else { text(a[2]) };
            let r = variants(&text(a[0]), &text(a[1]), &asm);
            Some(encode(&r.iter().map(|(f, t)| (f.as_str(), t.clone())).collect::<Vec<_>>()))
        }
        "epsilon_predicate_order.staged_variants" => {
            if a.len() < 3 || a.len() > 4 || a.iter().any(|x| *x == "none") {
                return Some("ni".into());
            }
            let Some(rows) = rows_of(a[2]) else { return Some("ni".into()) };
            let header = if a.len() == 4 { text(a[3]) } else { vec![] };
            Some(match staged_variants(&text(a[0]), &text(a[1]), &rows, &header) {
                Some(r) => encode(&r.iter().map(|(f, t)| (f.as_str(), t.clone())).collect::<Vec<_>>()),
                None => "ni".into(),
            })
        }
        _ => None,
    }
}
