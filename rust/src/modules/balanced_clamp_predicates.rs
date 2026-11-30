//! balanced_clamp_predicates.py: pair target clamp input scheduling with later first-flag stages.
//! Public: [`variants`]`(source, name, rows, header, max_bytes)`, [`split_register_variants`]`(source, name, rows, header)` and the
//! helpers other modules import from the Python ([`bits`], [`constant`], [`clamp_sites`], [`clamp_edit`], [`source_within_limit`]).
//! `rows` are `[marker, left, right]` triples. Complete; a row that is not three strings, a literal Python's `int` rejects, a
//! float literal with non-ASCII digits and a function nested too deeply for the flow analysis are handed back (`None`, `ni`).
use super::clamp_return_local::field;
use super::compiler_phase_repairs::fresh;
use super::csource::sub;
use super::integer_repair_support::{edit, integer, IDENT, NUMBER};
use super::operand_lifetime_repairs::{escaped, in_scope, local, typed_locals, visible};
use super::pattern_repairs::{finditer, group, re, re_m, rstrip, slice, span, Edit};
use super::wave21a_util::encode;
use super::wave3_m_util::{fullmatch, strip};
use super::{cs, escape};
use std::collections::{BTreeMap, BTreeSet};

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;
type Target<'a> = Vec<(usize, &'a Text)>;

pub const FAMILY: &str = "balanced_clamp_predicates";
pub const REGISTER_CLAMP: &str = "split_bound_register_roles";
const FPR: &str = r"\$f(?:[12]?[0-9]|3[01])";
const LITERAL: &str = r"\d+\.\d+[fF]";
const FIELD: &str = r"\*[^;={}\n]+?";

fn full(p: &str, t: &[char]) -> Option<Caps> {
    fullmatch(&[&cs(p)], 0, t)
}
fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn lui(t: &[char]) -> Option<Caps> {
    full(&format!(r"lui \$at, ({NUMBER})"), t)
}
fn ori(t: &[char]) -> Option<Caps> {
    full(&format!(r"ori \$at, \$at, ({NUMBER})"), t)
}
fn load_of(t: &[char]) -> Option<Caps> {
    full(&format!(r"lwc1 ({FPR}), ({NUMBER})(\(\$\w+\))"), t)
}
fn compare_of(t: &[char]) -> Option<Caps> {
    full(&format!(r"c\.le\.s ({FPR}), ({FPR})"), t)
}
fn idents(t: &[char]) -> Vec<Text> {
    re(IDENT).find_all(t).iter().map(|m| group(t, m, 0).to_vec()).collect()
}
/// `(high << 16) | low`; `None` where Python raises (or the constant is beyond 2^100).
fn join16(high: &[char], low: &[char]) -> Option<i128> {
    let (h, l) = (integer(high)?, integer(low)?);
    if !(0..1i128 << 100).contains(&h) || l < 0 {
        return None;
    }
    Some((h << 16) | l)
}

/// `_bits(literal)`: the single-precision bits of a float literal; outer `None` where Python raises (or the digits are not ASCII),
/// inner `None` for an `OverflowError`.
pub fn bits(literal: &[char]) -> Option<Option<i128>> {
    if !literal.iter().all(|c| c.is_ascii()) || literal.is_empty() {
        return None;
    }
    let value: f64 = st(&literal[..literal.len() - 1]).parse().ok()?;
    let narrow = value as f32;
    if narrow.is_infinite() && !value.is_infinite() {
        return Some(None);
    }
    Some(Some(narrow.to_bits() as i128))
}

/// `_constant(target, at, register)`; outer `None` where Python raises.
pub fn constant(target: &[(usize, &Text)], at: usize, register: &[char]) -> Option<Option<i128>> {
    let esc = st(&escape(register));
    let mtc = cs(&format!("mtc1 $at, {}", st(register)));
    let load_re = re(&format!(r"(?:l[wd]c1|\w+\.[sd]) {esc}, "));
    let move_re = re(&format!(r"(?:mtc1|dmtc1) \$\w+, {esc}$"));
    let number: i64 = st(&register[2..]).parse().ok()?;
    let stop = 1.max(at as isize - 90);
    let mut i = at as isize - 1;
    while i > stop {
        let line = target[i as usize].1;
        if *line == mtc {
            let (h, l) = (lui(target[i as usize - 2].1), ori(target[i as usize - 1].1));
            return match (h, l) {
                (Some(h), Some(l)) => Some(Some(join16(group(target[i as usize - 2].1, &h, 1), group(target[i as usize - 1].1, &l, 1))?)),
                _ => Some(None),
            };
        }
        if load_re.match_at(line, 0).is_some() || move_re.match_at(line, 0).is_some() || (line.starts_with(&cs("jal ")) && number < 20) {
            return Some(None);
        }
        i -= 1;
    }
    Some(None)
}

/// `_clamp_sites(rows, target)` as `(index, offset, bits)`.
pub fn clamp_sites(rows: &[[Text; 3]], target: &[(usize, &Text)]) -> Option<Vec<(usize, i128, i128)>> {
    let mut sites = vec![];
    for i in 0..target.len().saturating_sub(9) {
        let (start, line) = target[i];
        let Some(load) = load_of(line) else { continue };
        let compare = full(&format!(r"c\.lt\.s {}, ({FPR})", st(&escape(group(line, &load, 1)))), target[i + 5].1);
        let (high, low) = (lui(target[i + 1].1), ori(target[i + 2].1));
        let (Some(compare), Some(high), Some(low)) = (compare, high, low) else { continue };
        let group10: Vec<&Text> = target[i..i + 10].iter().map(|t| t.1).collect();
        let bound = st(group(target[i + 5].1, &compare, 1));
        if *group10[3] != cs(&format!("mtc1 $at, {bound}")) || *group10[4] != cs("nop") || !group10[8].starts_with(&cs("bc1tl ")) {
            continue;
        }
        if *group10[9] != cs(&format!("swc1 {bound}, {}{}", st(group(line, &load, 2)), st(group(line, &load, 3)))) {
            continue;
        }
        let end = target[i + 5].0;
        let candidate: Vec<&Text> = rows[start..(end + 1).min(rows.len())].iter().map(|r| &r[2]).filter(|r| !r.is_empty()).collect();
        let expected = [group10[1], group10[2], group10[3], group10[0], group10[5]];
        if candidate.len() != 5 || candidate.iter().zip(expected.iter()).any(|(a, b)| a != b) {
            continue;
        }
        let value = join16(group(target[i + 1].1, &high, 1), group(target[i + 2].1, &low, 1))?;
        if value & 0x80000000 != 0 {
            sites.push((i, integer(group(line, &load, 2))?, value ^ 0x80000000));
        }
    }
    Some(sites)
}

/// `_predicate_sites(rows, target, after)` as `(index, bits)`.
fn predicate_sites(rows: &[[Text; 3]], target: &[(usize, &Text)], after: usize) -> Option<Vec<(usize, i128)>> {
    let mut out = vec![];
    for i in 10.max(after + 1)..target.len().saturating_sub(7) {
        let (index, op) = target[i];
        let (Some(low), Some(other_low)) = (compare_of(op), compare_of(&rows[index][2])) else { continue };
        let following: Vec<&Text> = target[i + 1..i + 8].iter().map(|t| t.1).collect();
        let tail = ["xori $v1, $v1, 1", "move $v0, $zero", "xori $v0, $v0, 1", "or $v0, $v1, $v0"];
        if *following[0] != cs("addiu $v0, $zero, 1") || *following[1] != cs("nop") || !following[2].starts_with(&cs("bc1t ")) || (3..7).any(|k| *following[k] != cs(tail[k - 3])) {
            continue;
        }
        let nearby: Vec<&Text> = rows[index..(target[i + 7].0 + 1).min(rows.len())].iter().map(|r| &r[2]).filter(|r| !r.is_empty()).collect();
        if nearby.len() < 6 || *nearby[1] != cs("nop") || *nearby[2] != cs("nop") || !nearby[3].starts_with(&cs("bc1t ")) || *nearby[4] != cs("addiu $v0, $zero, 1") {
            continue;
        }
        let negative = match constant(target, i, group(op, &low, 1))? {
            Some(n) if n != 0 && n & 0x80000000 != 0 => n,
            _ => continue,
        };
        let stop = 2.max(i as isize - 14);
        let mut j = i as isize - 5;
        while j > stop {
            let (before, line) = target[j as usize];
            let ju = j as usize;
            j -= 1;
            let (Some(high), Some(other_high)) = (compare_of(line), compare_of(&rows[before][2])) else { continue };
            if group(line, &high, 1) != group(op, &low, 2) || group(&rows[before][2], &other_high, 1) != group(&rows[index][2], &other_low, 2) {
                continue;
            }
            if constant(target, ju, group(line, &high, 2))? == Some(negative ^ 0x80000000) {
                out.push((i, negative ^ 0x80000000));
                break;
            }
        }
    }
    Some(out)
}

/// `_predicate_groups(predicates, size)`.
fn predicate_groups(predicates: &[(usize, i128)], size: usize) -> Vec<i128> {
    let mut out = vec![];
    if predicates.len() + 1 <= size {
        return out;
    }
    for start in 0..=predicates.len() - size {
        let block = &predicates[start..start + size];
        if block.iter().all(|b| b.1 == block[0].1) && block.windows(2).all(|w| w[1].0 as isize - w[0].0 as isize <= 40) {
            out.push(block[0].1);
        }
    }
    out
}

/// `_clamp_edit(m)`.
pub fn clamp_edit(c: &[char], m: &Caps) -> Text {
    let (pad, value, limit, fld) = (st(group(c, m, 3)), st(group(c, m, 1)), st(group(c, m, 5)), st(group(c, m, 6)));
    cs(&format!(
        "{pad}if ({value} < (-{limit}))\n{pad}{{\n{pad}  {fld} = -{limit};\n{pad}}}\n{pad}else if ({value} > {limit})\n{pad}{{\n{pad}  {fld} = {limit};\n{pad}}}"
    ))
}

fn clamp_re() -> crate::pyre::Regex {
    re_m(&format!(
        r"^[ \t]*({IDENT})\s*=\s*({FIELD})\s*;\s*^([ \t]*)({IDENT})\s*=\s*-({LITERAL})\s*;\s*if\s*\(\(\s*\1\s*<\s*\(-\5\)\s*\)\s*\|\|\s*\(\(\s*\4\s*=\s*\5\s*,\s*\1\s*>\s*\5\s*\)\s*\)\s*\)\s*\{{\s*({FIELD})\s*=\s*\4\s*;\s*\}}"
    ))
}

/// `_clamp_sources(part, locals_, macros, sites)`.
pub fn clamp_sources(part: &super::integer_repair_support::View, locals_: &[(Text, (Text, usize))], macros: &BTreeSet<Text>, sites: &BTreeSet<(i128, i128)>) -> Option<Vec<Caps>> {
    let c = &part.clean;
    let prefix = slice(c, 0, part.opening);
    let mut out = vec![];
    for m in finditer(&clamp_re(), c, part.opening + 1, part.end) {
        let (value, bound) = (group(c, &m, 1), group(c, &m, 4));
        let start = m[0].unwrap();
        if value == bound {
            continue;
        }
        let mut bad = false;
        for l in [value, bound] {
            match local(locals_, l) {
                None => bad = true,
                Some(d) => {
                    if !in_scope(part, d.1, start) || escaped(part.body(), l) {
                        bad = true;
                    }
                }
            }
        }
        if bad {
            continue;
        }
        let whole = slice(c, start, m[1].unwrap());
        if re(&format!(r"\b{}\b", st(bound))).find_all(part.body()).len() != 4 || idents(whole).iter().any(|i| macros.contains(i)) {
            continue;
        }
        let Some(f) = field(group(c, &m, 2), prefix)? else { continue };
        if field(group(c, &m, 6), prefix)? != Some(f.clone()) {
            continue;
        }
        let Some(b) = bits(group(c, &m, 5))? else { continue };
        if !sites.contains(&(f.1, b)) {
            continue;
        }
        out.push(m);
    }
    Some(out)
}

/// `_source_within_limit(source, max_bytes)`.
pub fn source_within_limit(source: &[char], max_bytes: Option<isize>) -> Option<Text> {
    let size = |t: &[char]| t.iter().map(|c| c.len_utf8()).sum::<usize>() as isize;
    let Some(limit) = max_bytes else { return Some(source.to_vec()) };
    if size(source) <= limit {
        return Some(source.to_vec());
    }
    if re_m(r#"^\s*#|["']|\\\r?\n"#).search(source, 0).is_some() {
        return None;
    }
    let squeezed = sub(&re_m(r"^ (?= {3})"), source, &[]);
    if size(&squeezed) <= limit { Some(squeezed) } else { None }
}

fn combinations(n: usize, k: usize) -> Vec<Vec<usize>> {
    fn go(start: usize, n: usize, k: usize, cur: &mut Vec<usize>, out: &mut Vec<Vec<usize>>) {
        if cur.len() == k {
            out.push(cur.clone());
            return;
        }
        for i in start..n {
            cur.push(i);
            go(i + 1, n, k, cur, out);
            cur.pop();
        }
    }
    let mut out = vec![];
    go(0, n, k, &mut vec![], &mut out);
    out
}

fn predicates_re() -> crate::pyre::Regex {
    re_m(&format!(
        r"^[ \t]*({IDENT})\s*=\s*1\s*;\s*if\s*\(!\(({IDENT})\s*<=\s*({LITERAL})\)\)\s*\{{\s*\1\s*=\s*(?:\(unsigned\s+int\)\s*)?0\s*;\s*\}}\s*^([ \t]*)({IDENT})\s*=\s*1\s*;\s*if\s*\(!\(\2\s*>=\s*\(-\3\)\)\)\s*\{{\s*\5\s*=\s*0\s*;\s*\}}\s*if\s*\(\(\(\s*\5\s*\^\s*1\)\s*\|\s*(\(\s*\1\s*\^\s*1\))\s*\)\s*[!=]=\s*0\s*\)"
    ))
}

/// `variants(source, name, rows, *, header='', max_bytes=None)`.
pub fn variants(source: &[char], name: &[char], rows: &[[Text; 3]], header: &[char], max_bytes: Option<isize>) -> Option<Vec<(String, Text)>> {
    let target: Target = rows.iter().enumerate().filter(|(_, r)| !r[1].is_empty()).map(|(i, r)| (i, &r[1])).collect();
    let clamps = clamp_sites(rows, &target)?;
    if !(1..=4).contains(&clamps.len()) {
        return Some(vec![]);
    }
    let after = clamps.iter().map(|c| c.0).max().unwrap();
    let observed = predicate_sites(rows, &target, after)?;
    let mut groups: BTreeSet<(i128, usize)> = BTreeSet::new();
    for size in 1..=clamps.len() {
        for bound in predicate_groups(&observed, size) {
            groups.insert((bound, size));
        }
    }
    let vis = if !groups.is_empty() { visible(source, name, header) } else { None };
    let Some((part, context)) = vis else { return Some(vec![]) };
    if re(r"\btypedef\b[^;\n]*\b(?:volatile|_Atomic)\b[^;\n]*\b(?:f32|s32)\s*;").search(&context, 0).is_some() {
        return Some(vec![]);
    }
    let floats = typed_locals(&part, r"(?:f32|float)");
    let ints = typed_locals(&part, r"(?:s32|int)");
    let macros: BTreeSet<Text> = re_m(&format!(r"^[ \t]*#\s*(?:define|undef)\s+({IDENT})")).find_all(&context).iter().map(|m| group(&context, m, 1).to_vec()).collect();
    let sites: BTreeSet<(i128, i128)> = clamps.iter().map(|c| (c.1, c.2)).collect();
    let candidates = clamp_sources(&part, &floats, &macros, &sites)?;
    if candidates.len() != clamps.len() {
        return Some(vec![]);
    }
    let c = &part.clean;
    let changes: Vec<Edit> = candidates.iter().map(|m| (span(m, 3).0, m[1].unwrap(), clamp_edit(c, m))).collect();
    let mut guards: BTreeMap<i128, Vec<Caps>> = groups.iter().map(|g| (g.0, vec![])).collect();
    for m in finditer(&predicates_re(), c, candidates.last().unwrap()[1].unwrap(), part.end) {
        if let Some(b) = bits(group(c, &m, 3))? {
            if let Some(list) = guards.get_mut(&b) {
                list.push(m);
            }
        }
    }
    let mut proposals: Vec<(String, Text)> = vec![];
    for (bound, size) in &groups {
        if guards[bound].len() != *size {
            continue;
        }
        let mut flag_changes: Vec<Edit> = vec![];
        let mut broke = false;
        for m in &guards[bound] {
            let (first, second) = (group(c, m, 1), group(c, m, 5));
            let (ms, me) = (m[0].unwrap(), m[1].unwrap());
            let mut bad = first == second;
            for flag in [first, second] {
                match local(&ints, flag) {
                    None => bad = true,
                    Some(d) => {
                        if !in_scope(&part, d.1, ms) || escaped(part.body(), flag) {
                            bad = true;
                        }
                    }
                }
            }
            if bad || idents(slice(c, ms, me)).iter().any(|i| macros.contains(i)) {
                broke = true;
                break;
            }
            let (ftype, position) = local(&ints, first).unwrap().clone();
            let line = source[..position].iter().rposition(|&ch| ch == '\n').map_or(0, |p| p + 1);
            let indent = &source[line..position];
            let inv = span(m, 6);
            let window = slice(c, ms, inv.1);
            let gate = re(&format!(r"\(\s*{}\s*\^\s*1\s*\)\s*\|\s*{}$", st(second), st(&escape(group(c, m, 6))))).search(window, 0);
            let Some(gate) = gate else { broke = true; break };
            if !strip(indent).is_empty() {
                broke = true;
                break;
            }
            let flag = fresh(source, header, &format!("repair_late_{}", st(first)));
            let gtext = slice(window, gate[0].unwrap(), gate[1].unwrap());
            let bar = gtext.iter().position(|&ch| ch == '|').unwrap();
            let inverted = rstrip(&gtext[..bar]);
            let mut r1 = ftype.clone();
            r1.push(' ');
            r1.extend(cs(&flag));
            r1.extend(cs(";\n"));
            r1.extend_from_slice(indent);
            let mut r2 = group(c, m, 4).to_vec();
            r2.extend(cs(&flag));
            r2.extend(cs(" = "));
            r2.extend_from_slice(first);
            r2.extend(cs(" ^ 1;\n"));
            let mut r3 = cs(&flag);
            r3.extend(cs(" | "));
            r3.extend_from_slice(inverted);
            flag_changes.push((position, position, r1));
            flag_changes.push((span(m, 4).0, span(m, 4).0, r2));
            flag_changes.push((ms + gate[0].unwrap(), inv.1, r3));
        }
        if broke {
            continue;
        }
        for selected in combinations(changes.len(), *size) {
            let mut all: Vec<Edit> = selected.iter().map(|&k| changes[k].clone()).collect();
            all.extend(flag_changes.iter().cloned());
            if let Some(candidate) = source_within_limit(&edit(source, &all), max_bytes) {
                if !candidate.is_empty() {
                    proposals.push((FAMILY.to_string(), candidate));
                }
            }
            if proposals.len() == 4 {
                return Some(proposals);
            }
        }
    }
    Some(proposals)
}

/// `_swapped_bounds(rows)` as `(offset, lower bits, upper bits)`.
fn swapped_bounds(rows: &[[Text; 3]]) -> Option<BTreeSet<(i128, i128, i128)>> {
    let mut out = BTreeSet::new();
    for index in 0..rows.len().saturating_sub(18) {
        let window = &rows[index..index + 19];
        let left: Vec<&Text> = window.iter().map(|r| &r[1]).collect();
        let (high, low, nh, nl) = (lui(left[0]), ori(left[1]), lui(left[9]), ori(left[10]));
        let load = load_of(left[3]);
        let lower = full(&format!(r"mtc1 \$at, ({FPR})"), left[2]);
        let (Some(high), Some(low), Some(nh), Some(nl), Some(load), Some(lower)) = (high, low, nh, nl, load, lower) else { continue };
        let (value, offset, base) = (st(group(left[3], &load, 1)), st(group(left[3], &load, 2)), st(group(left[3], &load, 3)));
        let bound = st(group(left[2], &lower, 1));
        let store = format!("swc1 {bound}, {offset}{base}");
        let t = |s: String| cs(&s);
        let line2 = left[2].clone();
        if value == bound || !left[7].starts_with(&cs("bc1tl ")) || !left[16].starts_with(&cs("bc1f ")) {
            continue;
        }
        if *left[4] != t(format!("c.lt.s {value}, {bound}")) || *left[5] != cs("nop") || *left[6] != cs("nop") || *left[8] != t(store.clone()) {
            continue;
        }
        if *left[11] != line2 || *left[12] != cs("nop") || *left[13] != t(format!("c.lt.s {bound}, {value}")) || *left[14] != cs("nop") || *left[15] != cs("nop") || *left[18] != t(store.clone()) {
            continue;
        }
        let mut swapped: Vec<Text> = left.iter().map(|x| (*x).clone()).collect();
        swapped[2] = t(format!("mtc1 $at, {value}"));
        swapped[3] = t(format!("lwc1 {bound}, {offset}{base}"));
        swapped[4] = t(format!("c.lt.s {bound}, {value}"));
        swapped[8] = t(format!("swc1 {value}, {offset}{base}"));
        swapped[18] = swapped[8].clone();
        swapped[11] = swapped[2].clone();
        swapped[13] = t(format!("c.lt.s {value}, {bound}"));
        if swapped.iter().zip(window.iter()).all(|(s, r)| *s == r[2]) {
            out.insert((
                integer(group(left[3], &load, 2))?,
                join16(group(left[0], &high, 1), group(left[1], &low, 1))?,
                join16(group(left[9], &nh, 1), group(left[10], &nl, 1))?,
            ));
        }
    }
    Some(out)
}

/// `split_register_variants(source, name, rows, *, header='')`.
pub fn split_register_variants(source: &[char], name: &[char], rows: &[[Text; 3]], header: &[char]) -> Option<Vec<(String, Text)>> {
    let witnesses = swapped_bounds(rows)?;
    let vis = if !witnesses.is_empty() { visible(source, name, header) } else { None };
    let Some((part, context)) = vis else { return Some(vec![]) };
    for m in re(r"\btypedef\s+([^;{}]+?)\s+f32\s*;").find_all(&context) {
        if strip(group(&context, &m, 1)) != cs("float").as_slice() {
            return Some(vec![]);
        }
    }
    let macros: BTreeSet<Text> = re_m(&format!(r"^[ \t]*#\s*(?:define|undef)\s+({IDENT})")).find_all(&context).iter().map(|m| group(&context, m, 1).to_vec()).collect();
    let floats = typed_locals(&part, r"(?:f32|float)");
    let c = &part.clean;
    let pattern = re_m(&format!(
        r"^([ \t]*)({IDENT})\s*=\s*({LITERAL})\s*;\s*({IDENT})\s*=\s*({FIELD})\s*;\s*if\s*\(\(\s*\4\s*<\s*\3\s*\)\s*\|\|\s*\(\(\s*\2\s*=\s*({LITERAL})\s*,\s*\4\s*>\s*\6\s*\)\s*\)\s*\)\s*\{{\s*({FIELD})\s*=\s*\2\s*;\s*\}}"
    ));
    let prefix = slice(c, 0, part.opening);
    let mut proposals: Vec<(String, Text)> = vec![];
    for m in finditer(&pattern, c, part.opening + 1, part.end) {
        let (ms, me) = (m[0].unwrap(), m[1].unwrap());
        let (pad, bound, lower, value, upper) = (group(c, &m, 1), group(c, &m, 2), group(c, &m, 3), group(c, &m, 4), group(c, &m, 6));
        if value == bound {
            continue;
        }
        let mut bad = false;
        for l in [value, bound] {
            match local(&floats, l) {
                None => bad = true,
                Some(d) => {
                    if !in_scope(&part, d.1, ms) || escaped(part.body(), l) || macros.contains(&d.0) {
                        bad = true;
                    }
                }
            }
        }
        if bad {
            continue;
        }
        let before = rstrip(slice(c, part.opening + 1, ms));
        if before.last().is_some_and(|l| !";{}:".contains(*l)) || idents(slice(c, ms, me)).iter().any(|i| macros.contains(i)) {
            continue;
        }
        if re(&format!(r"\b{}\b", st(bound))).find_all(part.body()).len() != 4 {
            continue;
        }
        let Some(f) = field(group(c, &m, 5), prefix)? else { continue };
        if field(group(c, &m, 7), prefix)? != Some(f.clone()) {
            continue;
        }
        let (Some(bl), Some(bu)) = (bits(lower)?, bits(upper)?) else { continue };
        if !witnesses.contains(&(f.1, bl, bu)) {
            continue;
        }
        let load = st(&source[span(&m, 5).0..span(&m, 5).1]);
        let store = st(&source[span(&m, 7).0..span(&m, 7).1]);
        let (pad, value, lower, upper) = (st(pad), st(value), st(lower), st(upper));
        let changed = format!(
            "{pad}{value} = {load};\n{pad}if ({value} < {lower}) {{\n{pad}  {store} = {lower};\n{pad}}} else if ({value} > {upper}) {{\n{pad}  {store} = {upper};\n{pad}}}"
        );
        proposals.push((REGISTER_CLAMP.to_string(), edit(source, &[(ms, me, cs(&changed))])));
        if proposals.len() == 4 {
            break;
        }
    }
    Some(proposals)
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
    let answer = |r: Option<Vec<(String, Text)>>| match r {
        Some(r) => encode(&r.iter().map(|(f, t)| (f.as_str(), t.clone())).collect::<Vec<_>>()),
        None => "ni".into(),
    };
    match name {
        "balanced_clamp_predicates.variants" => {
            if a.len() < 3 || a.len() > 5 || a[..a.len().min(4)].iter().any(|x| *x == "none") {
                return Some("ni".into());
            }
            let Some(rows) = rows_of(a[2]) else { return Some("ni".into()) };
            let header = if a.len() >= 4 { text(a[3]) } else { vec![] };
            let max_bytes = if a.len() == 5 && a[4] != "none" { match a[4].parse::<isize>() { Ok(v) => Some(v), Err(_) => return Some("ni".into()) } } else { None };
            Some(answer(variants(&text(a[0]), &text(a[1]), &rows, &header, max_bytes)))
        }
        "balanced_clamp_predicates.split_register_variants" => {
            if a.len() < 3 || a.len() > 4 || a.iter().any(|x| *x == "none") {
                return Some("ni".into());
            }
            let Some(rows) = rows_of(a[2]) else { return Some("ni".into()) };
            let header = if a.len() == 4 { text(a[3]) } else { vec![] };
            Some(answer(split_register_variants(&text(a[0]), &text(a[1]), &rows, &header)))
        }
        _ => None,
    }
}
