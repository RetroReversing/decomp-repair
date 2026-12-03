//! quadratic_sign_holder.py: reuse a witnessed saved float for an unchanged sampled value.
//! Public: [`variants`] and [`arm_variants`] `(source, name, rows, header)`, `rows` being `[marker, left, right]` triples.
//! Complete; a row that is not three strings, a literal Python's `int` rejects (or beyond `i128`), a float literal with non-ASCII
//! digits and a function nested too deeply for the flow analysis are handed back (`None`, `ni`).
use super::balanced_clamp_predicates::bits;
use super::balanced_sign_field_clamp::rows_of;
use super::integer_repair_support::{edit, integer, Decl, IDENT, NUMBER};
use super::local_flow::Flow;
use super::operand_lifetime_repairs::{in_scope, local, typed_locals, visible};
use super::pattern_repairs::{finditer, group, re, re_m, rstrip, slice, span, Edit};
use super::wave21a_util::encode;
use super::wave3_m_util::{fullmatch, strip};
use super::cs;
use std::collections::{BTreeMap, BTreeSet};

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;
type Row = [Text; 3];

pub const FAMILY: &str = "saved_quadratic_sign_holder";
pub const CALL_AXIS: &str = "saved_argument_sample_holder";
pub const ARMS: &str = "signed_quadratic_arm_squares";
const SAVED: &str = r"\$f(?:20|22|24|26|28|30)";
const LITERAL: &str = r"\d+\.\d+[fF]";

fn full(p: &str, t: &[char]) -> Option<Caps> {
    fullmatch(&[&cs(p)], 0, t)
}
fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn call_source() -> String {
    format!(r"({IDENT})\(\s*{IDENT}\s*,\s*({NUMBER})\s*,\s*({NUMBER})\s*\)")
}
/// `(high << 16) | low`; `None` where Python raises (or the constant is beyond 2^100).
fn join16(high: &[char], low: &[char]) -> Option<i128> {
    let (h, l) = (integer(high)?, integer(low)?);
    if !(0..1i128 << 100).contains(&h) || l < 0 {
        return None;
    }
    Some((h << 16) | l)
}
fn lui(t: &[char]) -> Option<Caps> {
    full(&format!(r"lui \$at, ({NUMBER})"), t)
}
fn ori(t: &[char]) -> Option<Caps> {
    full(&format!(r"ori \$at, \$at, ({NUMBER})"), t)
}

/// `_selector(pattern, text, register)`; outer `None` where Python raises.
fn selector(pattern: &str, text: &[char], register: &str) -> Option<Option<i128>> {
    if *text == cs(&format!("move {register}, $zero")) {
        return Some(Some(0));
    }
    match full(pattern, text) {
        Some(m) => Some(Some(integer(group(text, &m, 1))?)),
        None => Some(None),
    }
}

/// `_outgoing_sample(rows, index)`.
fn outgoing_sample(rows: &[Row], index: usize) -> Vec<(Text, BTreeSet<Text>)> {
    let call_p = format!(r"jal ({IDENT})");
    let saved_copy = format!(r"mov\.s ({SAVED}), ({SAVED})");
    let lead = &rows[(index + 2).min(rows.len())..(index + 12).min(rows.len())];
    let anchors: Vec<&Row> = lead.iter().filter(|r| r[1] == r[2] && full(&format!(r"mov\.s {SAVED}, \$f0"), &r[1]).is_some()).collect();
    if anchors.len() != 1 {
        return vec![];
    }
    let axis: Text = {
        let second = anchors[0][1].split(|&c| c == ' ').nth(1).unwrap_or(&[]);
        let mut t = second.to_vec();
        while t.last() == Some(&',') {
            t.pop();
        }
        t
    };
    for r in lead {
        let (copy, other) = (full(&saved_copy, &r[1]), full(&saved_copy, &r[2]));
        let (Some(copy), Some(other)) = (copy, other) else { continue };
        if group(&r[1], &copy, 2) != &axis[..] || group(&r[2], &other, 2) != &axis[..] || group(&r[1], &copy, 1) == group(&r[2], &other, 1) {
            continue;
        }
        let (old, new) = (st(group(&r[1], &copy, 1)), st(group(&r[2], &other, 1)));
        let nearby = &rows[(index + 12).min(rows.len())..(index + 160).min(rows.len())];
        let word = (cs(&format!("mfc1 $a1, {old}")), cs(&format!("mfc1 $a1, {new}")));
        let float_arg = (cs(&format!("mov.s $f12, {old}")), cs(&format!("mov.s $f12, {new}")));
        if nearby.iter().filter(|r| r[1] == word.0 && r[2] == word.1).count() < 2 {
            continue;
        }
        let mut consumers: BTreeSet<Text> = BTreeSet::new();
        for (at, r) in nearby.iter().enumerate() {
            if at > 0 && r[1] == float_arg.0 && r[2] == float_arg.1 {
                let (previous, alternate) = (&nearby[at - 1][1], &nearby[at - 1][2]);
                if previous == alternate {
                    if let Some(call) = full(&call_p, previous) {
                        consumers.insert(group(previous, &call, 1).to_vec());
                    }
                }
            }
            if r[1] == word.0 && r[2] == word.1 {
                let after = &nearby[(at + 1).min(nearby.len())..(at + 8).min(nearby.len())];
                let call = after.iter().find_map(|x| if x[1] == x[2] { full(&call_p, &x[1]).map(|m| group(&x[1], &m, 1).to_vec()) } else { None });
                if let Some(call) = call {
                    consumers.insert(call);
                }
            }
        }
        if consumers.len() >= 2 && nearby.iter().any(|r| r[1] == float_arg.0 && r[2] == float_arg.1) {
            return vec![(cs(&old), consumers)];
        }
    }
    vec![]
}

type Call = (Text, i128, i128);
type Samples = BTreeMap<(Text, i128, i128, Text), Vec<BTreeSet<Text>>>;

/// `_witnesses(rows)`; `None` where Python raises.
pub fn witnesses(rows: &[Row]) -> Option<(BTreeMap<(Text, i128, i128, Text), usize>, BTreeSet<(Text, i128, i128, i128, Text)>, Samples)> {
    let (mut signed, mut donors, mut samples): (BTreeMap<_, usize>, BTreeSet<_>, Samples) = (BTreeMap::new(), BTreeSet::new(), BTreeMap::new());
    let call_p = format!(r"jal ({IDENT})");
    let (a1_p, a2_p) = (format!(r"addiu \$a1, \$zero, ({NUMBER})"), format!(r"addiu \$a2, \$zero, ({NUMBER})"));
    let sign_test = format!(r"c\.lt\.s ({SAVED}), \$f0");
    let other_test = r"c\.lt\.s (\$f[1-9]\d*), \$f0";
    let scaled_p = format!(r"mul\.s ({SAVED}), \$f0, (\$f\d+)");
    for index in 1..rows.len().saturating_sub(14) {
        let callee = full(&call_p, &rows[index][1]);
        let a1 = selector(&a1_p, &rows[index - 1][1], "$a1")?;
        let a2 = selector(&a2_p, &rows[index + 1][1], "$a2")?;
        let (Some(callee), Some(a1), Some(a2)) = (callee, a1, a2) else { continue };
        if rows[index - 1..index + 2].iter().any(|r| r[1] != r[2]) {
            continue;
        }
        let name = group(&rows[index][1], &callee, 1).to_vec();
        for (register, consumers) in outgoing_sample(rows, index) {
            samples.entry((name.clone(), a1, a2, register)).or_default().push(consumers);
        }
        let window = &rows[index + 2..index + 15];
        let left: Vec<&Text> = window.iter().map(|r| &r[1]).collect();
        let right: Vec<&Text> = window.iter().map(|r| &r[2]).collect();
        let source_axis = full(&format!(r"mov\.s ({SAVED}), \$f0"), left[0]);
        if let Some(source_axis) = source_axis.filter(|_| left[0] == right[0]) {
            for step in 2..8 {
                let (m, o) = (full(&sign_test, left[step]), full(other_test, right[step]));
                let (Some(m), Some(o)) = (m, o) else { continue };
                if group(left[step], &m, 1) == group(right[step], &o, 1) {
                    continue;
                }
                let (target, current) = (st(group(left[step], &m, 1)), st(group(right[step], &o, 1)));
                let axis = st(group(left[0], &source_axis, 1));
                let (move_target, move_current) = (cs(&format!("mov.s {target}, {axis}")), cs(&format!("mov.s {current}, {axis}")));
                let neg = cs(&format!("neg.s {axis}, {axis}"));
                if target != axis
                    && left[1..step].iter().any(|x| **x == move_target)
                    && right[1..step].iter().any(|x| **x == move_current)
                    && *left[step + 1] == cs("nop") && *left[step + 2] == cs("nop")
                    && left[step + 3].starts_with(&cs("bc1f ")) && left[step + 3] == right[step + 3]
                    && *left[step + 5] == neg && *right[step + 5] == neg
                {
                    *signed.entry((name.clone(), a1, a2, cs(&target))).or_insert(0) += 1;
                }
            }
        }
        let (high, low) = (lui(left[0]), ori(left[1]));
        let scaled = full(&scaled_p, left[4]);
        if let (Some(high), Some(low), Some(scaled)) = (high, low, scaled) {
            if (0..5).all(|i| left[i] == right[i]) && *left[2] == cs(&format!("mtc1 $at, {}", st(group(left[4], &scaled, 2)))) && *left[3] == cs("nop") {
                donors.insert((name.clone(), a1, a2, join16(group(left[0], &high, 1), group(left[1], &low, 1))?, group(left[4], &scaled, 1).to_vec()));
            }
        }
    }
    Some((signed, donors, samples))
}

pub fn call_of(c: &[char], m: &Caps, o: usize) -> Option<Call> {
    Some((group(c, m, o).to_vec(), integer(group(c, m, o + 1))?, integer(group(c, m, o + 2))?))
}

pub fn prepare(part: &super::integer_repair_support::View, floats: &[(Text, (Text, usize))]) -> Option<Option<(Vec<(Text, Decl)>, Flow)>> {
    let c = &part.clean;
    let mut declarations: Vec<(Text, Decl)> = vec![];
    for m in finditer(&re(&format!(r"\b(f32|float)\s+({IDENT})\s*;")), c, part.opening + 1, part.end) {
        let n = group(c, &m, 2).to_vec();
        if local(floats, &n).is_some_and(|o| m[0].unwrap() == o.1) {
            let d = Decl { start: m[0].unwrap(), end: m[1].unwrap(), type_span: span(&m, 1), name_span: span(&m, 2) };
            match declarations.iter_mut().find(|(k, _)| *k == n) {
                Some(slot) => slot.1 = d,
                None => declarations.push((n, d)),
            }
        }
    }
    let decls: Vec<Decl> = declarations.iter().map(|(_, d)| d.clone()).collect();
    match Flow::build(part.clone(), &decls) {
        Ok(Some(f)) => Some(Some((declarations, f))),
        Ok(None) => Some(None),
        Err(_) => None,
    }
}

pub fn macros_of(context: &[char]) -> BTreeSet<Text> {
    re_m(&format!(r"^[ \t]*#\s*(?:define|undef)\s+({IDENT})")).find_all(context).iter().map(|m| group(context, m, 1).to_vec()).collect()
}
pub fn aliased(context: &[char]) -> bool {
    re(r"\btypedef\s+([^;{}]+?)\s+f32\s*;").find_all(context).iter().any(|m| strip(group(context, m, 1)) != cs("float"))
}

/// `_sample_edits(...)`: the edits Python's generator yields in order, and whether it then raised.
#[allow(clippy::too_many_arguments)]
fn sample_edits(
    source: &[char], part: &super::integer_repair_support::View, flow: &Flow, declarations: &[(Text, Decl)], holder: &[char], callee: &[char],
    register: &[char], samples: &Samples, macros: &BTreeSet<Text>,
) -> (Vec<Text>, bool) {
    let c = &part.clean;
    let mut out = vec![];
    let pattern = re_m(&format!(
        r"^[ \t]*({IDENT})\s*=\s*{}\s*;\s*({IDENT})\s*=\s*\1\s*;\s*\1\s*=\s*\1\s*\*\s*{LITERAL}\s*;",
        call_source()
    ));
    let argument = re(&format!(r"\b({IDENT})\s*\(([^();{{}}\n]+)\)"));
    for hit in finditer(&pattern, c, part.opening + 1, part.end) {
        if group(c, &hit, 2) != callee {
            continue;
        }
        let Some(call) = call_of(c, &hit, 2) else { return (out, true) };
        let key = (call.0, call.1, call.2, register.to_vec());
        let Some(groups) = samples.get(&key).filter(|g| g.len() == 1) else { continue };
        let (sample, axis, hs) = (group(c, &hit, 5), group(c, &hit, 1), hit[0].unwrap());
        let copy_start = span(&hit, 5).0;
        let whole = slice(c, hs, hit[1].unwrap());
        let sample_decl = declarations.iter().find(|(k, _)| k == sample).map(|(_, d)| d);
        let holder_decl = declarations.iter().find(|(k, _)| k == holder).map(|(_, d)| d);
        let (Some(holder_decl), true) = (holder_decl, flow.names.contains(sample)) else { continue };
        if holder == sample || holder == axis
            || re(IDENT).find_all(whole).iter().any(|m| macros.contains(group(whole, m, 0)))
            || !flow.dead(holder, copy_start)
            || !in_scope(part, holder_decl.start, copy_start)
        {
            continue;
        }
        let Some(sample_decl) = sample_decl else { continue };
        let spans: Vec<(usize, usize)> = re_m(&format!(r"\b{}\b", st(sample)))
            .find_all(c)
            .iter()
            .filter(|m| part.opening < m[0].unwrap() && m[0].unwrap() < part.end && m[0].unwrap() != sample_decl.name_span.0)
            .map(|m| (m[0].unwrap(), m[1].unwrap()))
            .collect();
        if !(3..=6).contains(&spans.len()) || spans[0] != span(&hit, 5) {
            continue;
        }
        let last = spans.last().unwrap().1;
        let region = slice(c, hs, last);
        if re(&format!(r"\b(?:goto|case|default|{})\b", st(holder))).search(region, 0).is_some()
            || re_m(&format!(r"^[ \t]*{IDENT}\s*:")).search(region, 0).is_some()
            || !in_scope(part, holder_decl.start, last)
        {
            continue;
        }
        let mut reads: BTreeMap<(usize, usize), Text> = BTreeMap::new();
        for call in finditer(&argument, c, hit[1].unwrap(), (last + 120).min(part.end)) {
            let name = group(c, &call, 1);
            if !groups[0].contains(name) || macros.contains(name) {
                continue;
            }
            let args = group(c, &call, 2);
            let value = re(&format!(r"(?:^|,)\s*({})\s*(?=,|$)", st(sample)));
            for arg in value.find_all(args) {
                let base = span(&call, 2).0;
                reads.insert((base + span(&arg, 1).0, base + span(&arg, 1).1), name.to_vec());
            }
        }
        let wanted: BTreeSet<Text> = spans[1..].iter().filter_map(|s| reads.get(s).cloned()).collect();
        if !spans[1..].iter().all(|s| reads.contains_key(s)) || !groups[0].is_subset(&wanted) {
            continue;
        }
        let edits: Vec<Edit> = spans.iter().map(|&(a, b)| (a, b, holder.to_vec())).collect();
        out.push(edit(source, &edits));
    }
    (out, false)
}

/// `variants(source, name, rows, *, header='')`.
pub fn variants(source: &[char], name: &[char], rows: &[Row], header: &[char]) -> Option<Vec<(String, Text)>> {
    let (signed, donors, samples) = witnesses(rows)?;
    let vis = if (!signed.is_empty() || !samples.is_empty()) && !donors.is_empty() { visible(source, name, header) } else { None };
    let Some((part, context)) = vis else { return Some(vec![]) };
    if aliased(&context) {
        return Some(vec![]);
    }
    let types = typed_locals(&part, r"(?:f32|float)");
    let Some((declarations, flow)) = prepare(&part, &types)? else { return Some(vec![]) };
    let macros = macros_of(&context);
    let c = &part.clean;
    let signed_re = re_m(&format!(
        r"^\s*({IDENT})\s*=\s*{}\s*;\s*({IDENT})\s*=\s*\1\s*;\s*\1\s*=\s*(\()?\s*\1\s*\*\s*\1\s*(?(6)\))(?:\s*\*\s*{LITERAL})?\s*;\s*if\s*\(\s*(\5)\s*<\s*0\.0[fF]\s*\)\s*\{{\s*\1\s*=\s*-\1\s*;\s*\}}",
        call_source()
    ));
    let hits = finditer(&signed_re, c, part.opening + 1, part.end);
    let donor_re = re_m(&format!(r"^[ \t]*({IDENT})\s*=\s*{}\s*\*\s*({LITERAL})\s*;", call_source()));
    let mut proposals: Vec<(String, Text)> = vec![];
    for m in finditer(&donor_re, c, part.opening + 1, part.end) {
        let holder = group(c, &m, 1);
        let mut regs: BTreeSet<Text> = BTreeSet::new();
        for d in &donors {
            let mine = call_of(c, &m, 2)?;
            if (d.0.clone(), d.1, d.2) == mine && bits(group(c, &m, 5))? == Some(d.3) {
                regs.insert(d.4.clone());
            }
        }
        let (ms, me) = (m[0].unwrap(), m[1].unwrap());
        let whole = slice(c, ms, me);
        let held_type = if flow.names.contains(holder) { local(&types, holder).map(|d| d.0.clone()) } else { None };
        if regs.is_empty() || !flow.names.contains(holder) || macros.contains(&held_type?)
            || re(IDENT).find_all(whole).iter().any(|k| macros.contains(group(whole, k, 0)))
        {
            continue;
        }
        let callee = group(c, &m, 2);
        for reg in &regs {
            let (edits, raised) = sample_edits(source, &part, &flow, &declarations, holder, callee, reg, &samples, &macros);
            for changed in edits {
                let item = (CALL_AXIS.to_string(), changed);
                if !proposals.contains(&item) {
                    proposals.push(item);
                }
                if proposals.len() == 4 {
                    return Some(proposals);
                }
            }
            if raised {
                return None;
            }
            let wanted: BTreeMap<Call, usize> =
                signed.iter().filter(|(k, _)| k.3 == *reg && k.0 == callee).map(|(k, v)| ((k.0.clone(), k.1, k.2), *v)).collect();
            let mut keyed = vec![];
            for h in &hits {
                keyed.push((call_of(c, h, 2)?, h));
            }
            let selected: Vec<&(Call, &Caps)> = keyed.iter().filter(|(k, _)| wanted.contains_key(k)).collect();
            let mut counted: BTreeMap<Call, usize> = BTreeMap::new();
            for (k, _) in &selected {
                *counted.entry(k.clone()).or_insert(0) += 1;
            }
            if !(1..=4).contains(&selected.len()) || counted != wanted {
                continue;
            }
            let holder_decl = &declarations.iter().find(|(k, _)| k == holder)?.1;
            let mut changes: Vec<Edit> = vec![];
            let mut broke = false;
            for (_, h) in &selected {
                let (axis, sign) = (group(c, h, 1), group(c, h, 5));
                let test_start = span(h, 7).0;
                let last = flow.at(test_start);
                let whole = slice(c, h[0].unwrap(), h[1].unwrap());
                let sign_start = span(h, 5).0;
                if axis == sign || holder == axis || holder == sign || !flow.names.contains(sign) || last.is_none()
                    || last.unwrap().successors.iter().any(|n| flow.nodes[*n].live.contains(sign))
                    || !in_scope(&part, holder_decl.start, sign_start)
                    || !flow.dead(holder, sign_start)
                    || re(IDENT).find_all(whole).iter().any(|k| macros.contains(group(whole, k, 0)))
                {
                    broke = true;
                    break;
                }
                changes.push((sign_start, span(h, 5).1, holder.to_vec()));
                changes.push((test_start, span(h, 7).1, holder.to_vec()));
            }
            if !broke {
                let variant = (FAMILY.to_string(), edit(source, &changes));
                if !proposals.contains(&variant) {
                    proposals.push(variant);
                }
                if proposals.len() == 4 {
                    return Some(proposals);
                }
            }
        }
    }
    Some(proposals)
}

/// `_arm_witnesses(rows)` as `(positive, negative, bias)`; `None` where Python raises.
fn arm_witnesses(rows: &[Row]) -> Option<BTreeSet<(i128, i128, i128)>> {
    let mut out = BTreeSet::new();
    let compare = format!(r"c\.lt\.s \$f0, ({SAVED})");
    for index in 0..rows.len() {
        let Some(test) = full(&compare, &rows[index][1]) else { continue };
        if rows[index][1] != rows[index][2] || index + 26 > rows.len() {
            continue;
        }
        let window = &rows[index..index + 26];
        let target: Vec<&Text> = window.iter().map(|r| &r[1]).collect();
        let axis = st(group(&rows[index][1], &test, 1));
        let eq = |i: usize, s: &str| *target[i] == cs(s);
        if !target[3].starts_with(&cs("bc1f ")) || !target[14].starts_with(&cs("j "))
            || !eq(4, &format!("mul.s $f0, {axis}, {axis}")) || !eq(15, &format!("add.s {axis}, $f0, $f2"))
            || !eq(25, &format!("sub.s {axis}, $f0, $f2")) || !eq(1, "nop") || !eq(2, "nop")
        {
            continue;
        }
        if [7, 18].iter().any(|&i| !(eq(i, "mtc1 $at, $f2") && eq(i + 1, "nop") && eq(i + 2, "mul.s $f0, $f0, $f2"))) {
            continue;
        }
        if [12, 23].iter().any(|&i| !(eq(i, "mtc1 $at, $f2") && eq(i + 1, "nop"))) {
            continue;
        }
        let mut altered: Vec<Text> = target.iter().map(|t| (*t).clone()).collect();
        altered[4] = cs(&format!("mul.s $f2, {axis}, {axis}"));
        for i in [7, 18] {
            altered[i] = cs("mtc1 $at, $f0");
            altered[i + 2] = cs("mul.s $f0, $f2, $f0");
        }
        if altered.iter().zip(window.iter()).any(|(a, r)| *a != r[2]) {
            continue;
        }
        let words: Vec<(Option<Caps>, Option<Caps>)> = [5, 10, 16, 21].iter().map(|&i| (lui(target[i]), ori(target[i + 1]))).collect();
        if words.iter().all(|(h, l)| h.is_some() && l.is_some()) {
            let mut vals = vec![];
            for (k, i) in [5usize, 10, 16, 21].iter().enumerate() {
                let (h, l) = (words[k].0.as_ref().unwrap(), words[k].1.as_ref().unwrap());
                vals.push(join16(group(target[*i], h, 1), group(target[*i + 1], l, 1))?);
            }
            if vals[1] == vals[3] {
                out.insert((vals[0], vals[2], vals[1]));
            }
        }
    }
    Some(out)
}

/// `arm_variants(source, name, rows, *, header='')`.
pub fn arm_variants(source: &[char], name: &[char], rows: &[Row], header: &[char]) -> Option<Vec<(String, Text)>> {
    let witnessed = arm_witnesses(rows)?;
    let vis = if !witnessed.is_empty() { visible(source, name, header) } else { None };
    let Some((part, context)) = vis else { return Some(vec![]) };
    if aliased(&context) {
        return Some(vec![]);
    }
    let floats = typed_locals(&part, r"(?:f32|float)");
    let macros = macros_of(&context);
    let c = &part.clean;
    let pattern = re_m(&format!(
        r"^([ \t]*({IDENT})\s*=\s*({IDENT})\s*\*\s*\3\s*;[ \t]*\n)[ \t]*if\s*\(\s*\3\s*>\s*0\.0[fF]\s*\)\s*\{{\s*\3\s*=\s*\(\s*(\2)\s*\*\s*({LITERAL})\s*\)\s*\+\s*({LITERAL})\s*;\s*\}}\s*else\s*\{{\s*\3\s*=\s*\(\s*(\2)\s*\*\s*\(\s*-({LITERAL})\s*\)\s*\)\s*-\s*\6\s*;\s*\}}"
    ));
    let mut alternatives: Vec<((Option<i128>, Option<i128>, Option<i128>), Vec<Edit>)> = vec![];
    for hit in finditer(&pattern, c, part.opening + 1, part.end) {
        let (axis, temporary) = (group(c, &hit, 3), group(c, &hit, 2));
        let hs = hit[0].unwrap();
        let before = rstrip(slice(c, part.opening + 1, hs));
        let mut neg = cs("-");
        neg.extend_from_slice(group(c, &hit, 8));
        let key = (bits(group(c, &hit, 5))?, bits(&neg)?, bits(group(c, &hit, 6))?);
        let whole = slice(c, hs, hit[1].unwrap());
        let known = match key {
            (Some(p), Some(n), Some(b)) => witnessed.contains(&(p, n, b)),
            _ => false,
        };
        if !known || axis == temporary || before.last().is_some_and(|l| !";{}:".contains(*l))
            || re(IDENT).find_all(whole).iter().any(|k| macros.contains(group(whole, k, 0)))
            || re(&format!(r"\b{}\b", st(temporary))).find_all(part.body()).len() != 4
            || [axis, temporary].iter().any(|l| match local(&floats, l) {
                None => true,
                Some(d) => macros.contains(&d.0) || !in_scope(&part, d.1, hs),
            })
        {
            continue;
        }
        let inline = cs(&format!("({} * {})", st(axis), st(axis)));
        let (b, p, n) = (span(&hit, 1), span(&hit, 4), span(&hit, 7));
        alternatives.push((key, vec![(b.0, b.1, vec![]), (p.0, p.1, inline.clone()), (n.0, n.1, inline)]));
        if alternatives.len() == 4 {
            break;
        }
    }
    let proposals: Vec<(String, Text)> = alternatives.iter().map(|(_, ch)| (ARMS.to_string(), edit(source, ch))).collect();
    let distinct: BTreeSet<_> = alternatives.iter().map(|(k, _)| *k).collect();
    if alternatives.len() > 1 && distinct.len() == alternatives.len() {
        let all: Vec<Edit> = alternatives.iter().flat_map(|(_, ch)| ch.iter().cloned()).collect();
        let mut out = vec![(ARMS.to_string(), edit(source, &all))];
        out.extend(proposals.into_iter().take(3));
        return Some(out);
    }
    Some(proposals)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::text;
    let which = match name {
        "quadratic_sign_holder.variants" => 0,
        "quadratic_sign_holder.arm_variants" => 1,
        _ => return None,
    };
    if a.len() < 3 || a.len() > 4 || a.iter().any(|x| *x == "none") {
        return Some("ni".into());
    }
    let Some(rows) = rows_of(a[2]) else { return Some("ni".into()) };
    let header = if a.len() == 4 { text(a[3]) } else { vec![] };
    let (s, n) = (text(a[0]), text(a[1]));
    let r = if which == 0 { variants(&s, &n, &rows, &header) } else { arm_variants(&s, &n, &rows, &header) };
    Some(match r {
        Some(r) => encode(&r.iter().map(|(f, t)| (f.as_str(), t.clone())).collect::<Vec<_>>()),
        None => "ni".into(),
    })
}
