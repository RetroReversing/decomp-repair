//! targeted_switch_labels.py: relabel explicit cases using a closed permutation of linked destinations.
//! A row of `differences` travels as `(table, target, candidate, case)`; the Python rows are dicts with those keys.
//! Every function answers `Err(())` where the Python raises (`int(literal, 0)` past 128 bits).
use super::pattern_repairs::blank_tail;
use super::call_lifetime_repairs::block_path;
use super::csource::{splitlines, strip};
use super::integer_repair_support::{edit, view, View};
use super::pattern_repairs::{close, finditer, re};
use super::wave3_m_util::sub;
use super::{cs, escape};

type Text = Vec<char>;
type R<T> = Result<T, ()>;
type Caps = Vec<Option<usize>>;
pub type Row = (Text, Text, Text, i128);
const FAMILY: &str = "linked_switch_labels";
const EMPTY_ARM: &str = "linked_switch_empty_arm";
const DEFAULT_SWAP: &str = "linked_switch_default_swap";
const CASE: &str = r"\bcase\s+(-?(?:0[xX][0-9a-fA-F]+|0|[1-9][0-9]*))\s*:";

fn sl(t: &[char], a: usize, b: usize) -> &[char] {
    let (a, b) = (a.min(t.len()), b.min(t.len()));
    if a >= b { &t[0..0] } else { &t[a..b] }
}
fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn g<'a>(t: &'a [char], m: &[Option<usize>], k: usize) -> &'a [char] {
    &t[m[2 * k].unwrap()..m[2 * k + 1].unwrap()]
}
/// `int(text, 0)` for a `CASE` literal.
fn literal(t: &[char]) -> R<i128> {
    let s = st(t);
    let (neg, rest) = match s.strip_prefix('-') {
        Some(r) => (true, r),
        None => (false, s.as_str()),
    };
    let v = if let Some(h) = rest.strip_prefix("0x").or_else(|| rest.strip_prefix("0X")) {
        i128::from_str_radix(h, 16).map_err(|_| ())?
    } else {
        rest.parse::<i128>().map_err(|_| ())?
    };
    Ok(if neg { -v } else { v })
}
fn spell(v: i128, hex: bool) -> String {
    if !hex {
        v.to_string()
    } else if v < 0 {
        format!("-{:#x}", -v)
    } else {
        format!("{v:#x}")
    }
}
fn has_asm(part: &View) -> bool {
    re(r"\b(?:asm|__asm__)\b").search(part.body(), 0).is_some()
}

/// The `switch` statements of a function: (brace, end) of each braced one.
fn switches(part: &View) -> Vec<(usize, usize)> {
    let clean = &part.clean;
    let mut out = vec![];
    for switch in finditer(&re(r"\bswitch\s*\("), clean, part.opening + 1, part.end.saturating_sub(1)) {
        let Some(after) = close(clean, switch[1].unwrap() - 1, '(', ')') else { continue };
        let Some(opening) = re(r"\s*\{").match_at(sl(clean, after, part.end), 0) else { continue };
        let brace = after + opening[1].unwrap() - 1;
        let Some(end) = close(clean, brace, '{', '}') else { continue };
        out.push((brace, end));
    }
    out
}

fn scope_of(part: &View, brace: usize) -> Vec<usize> {
    let mut s = block_path(part, brace);
    s.push(brace);
    s
}

fn relabel(source: &[char], name: &[char], rows: &[Row]) -> R<Vec<(String, Text)>> {
    if !(2..=32).contains(&rows.len()) {
        return Ok(vec![]);
    }
    let mut tables: Vec<&Text> = rows.iter().map(|r| &r.0).collect();
    tables.sort();
    tables.dedup();
    if tables.len() != 1 {
        return Ok(vec![]);
    }
    let (mut a, mut b): (Vec<&Text>, Vec<&Text>) = (rows.iter().map(|r| &r.1).collect(), rows.iter().map(|r| &r.2).collect());
    a.sort();
    b.sort();
    if a != b {
        return Ok(vec![]);
    }
    let mut sorted: Vec<&Row> = rows.iter().collect();
    sorted.sort_by_key(|r| r.3);
    let mut desired: Vec<(Text, Vec<i128>)> = vec![];
    let mut current: Vec<(Text, Vec<i128>)> = vec![];
    let push = |m: &mut Vec<(Text, Vec<i128>)>, k: &Text, v: i128| match m.iter_mut().find(|e| e.0 == *k) {
        Some(e) => e.1.push(v),
        None => m.push((k.clone(), vec![v])),
    };
    for r in &sorted {
        push(&mut desired, &r.1, r.3);
        push(&mut current, &r.2, r.3);
    }
    let mut mapping: Vec<(i128, i128)> = vec![];
    for (address, cases) in &current {
        let want: &[i128] = desired.iter().find(|e| e.0 == *address).map_or(&[], |e| &e.1);
        for (old, new) in cases.iter().zip(want.iter()) {
            match mapping.iter_mut().find(|m| m.0 == *old) {
                Some(m) => m.1 = *new,
                None => mapping.push((*old, *new)),
            }
        }
    }
    let mut keys: Vec<i128> = mapping.iter().map(|m| m.0).collect();
    let mut vals: Vec<i128> = mapping.iter().map(|m| m.1).collect();
    keys.sort();
    vals.sort();
    vals.dedup();
    if mapping.len() != rows.len() || keys != vals {
        return Ok(vec![]);
    }
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    if has_asm(&part) {
        return Ok(vec![]);
    }
    let clean = &part.clean;
    let mut candidates: Vec<Text> = vec![];
    for (brace, end) in switches(&part) {
        let scope = scope_of(&part, brace);
        let mut literals: Vec<(i128, Caps)> = vec![];
        for hit in finditer(&re(CASE), clean, brace + 1, end - 1) {
            if block_path(&part, hit[0].unwrap()) == scope {
                let v = literal(g(clean, &hit, 1))?;
                match literals.iter_mut().find(|l| l.0 == v) {
                    Some(l) => l.1 = hit,
                    None => literals.push((v, hit)),
                }
            }
        }
        let label_count = finditer(&re(r"\bcase\b"), clean, brace + 1, end - 1).iter().filter(|h| block_path(&part, h[0].unwrap()) == scope).count();
        if literals.len() != label_count || !mapping.iter().all(|m| literals.iter().any(|l| l.0 == m.0)) {
            continue;
        }
        let find = |v: i128| &literals.iter().find(|l| l.0 == v).unwrap().1;
        let edits: Vec<(usize, usize, Text)> = mapping
            .iter()
            .map(|&(old, new)| (find(old)[2].unwrap(), find(old)[3].unwrap(), g(clean, find(new), 1).to_vec()))
            .collect();
        candidates.push(edit(source, &edits));
        if candidates.len() > 1 {
            return Ok(vec![]);
        }
    }
    Ok(candidates.into_iter().filter(|c| c != source).map(|c| (FAMILY.to_string(), c)).collect())
}

fn lead_before(source: &[char], at: usize) -> Text {
    let head = sl(source, 0, at);
    let m = blank_tail(head);
    head[m[0].unwrap()..m[1].unwrap()].to_vec()
}

fn dedup(out: Vec<(String, Text)>) -> Vec<(String, Text)> {
    let mut r: Vec<(String, Text)> = vec![];
    for o in out {
        if !r.contains(&o) {
            r.push(o);
        }
    }
    r.truncate(2);
    r
}

/// `empty_arm_variants`.
pub fn empty_arm_variants(source: &[char], name: &[char], rows: &[Row]) -> R<Vec<(String, Text)>> {
    let mut tables: Vec<&Text> = rows.iter().map(|r| &r.0).collect();
    tables.sort();
    tables.dedup();
    if !(1..=64).contains(&rows.len()) || tables.len() != 1 {
        return Ok(vec![]);
    }
    let mut targets: Vec<&Text> = rows.iter().map(|r| &r.1).collect();
    targets.sort();
    targets.dedup();
    if targets.len() != 1 || rows.iter().any(|r| r.2 == *targets[0]) {
        return Ok(vec![]);
    }
    let mut moved: Vec<i128> = rows.iter().map(|r| r.3).collect();
    moved.sort();
    moved.dedup();
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    if has_asm(&part) {
        return Ok(vec![]);
    }
    let clean = &part.clean;
    let mut out = vec![];
    for (brace, end) in switches(&part) {
        let scope = scope_of(&part, brace);
        let marks: Vec<Caps> = finditer(&re(r"\b(?:case|default)\b"), clean, brace + 1, end - 1).into_iter().filter(|h| block_path(&part, h[0].unwrap()) == scope).collect();
        let mut spans: Vec<(usize, usize, Option<i128>)> = vec![];
        for hit in &marks {
            let at = hit[0].unwrap();
            if let Some(l) = re(CASE).match_at(clean, at) {
                spans.push((l[0].unwrap(), l[1].unwrap(), Some(literal(g(clean, &l, 1))?)));
            } else if let Some(d) = re(r"default\s*:").match_at(clean, at) {
                spans.push((d[0].unwrap(), d[1].unwrap(), None));
            }
        }
        if spans.is_empty() || spans.len() != marks.len() || spans.iter().filter(|s| s.2.is_none()).count() > 1 {
            continue;
        }
        let mut groups: Vec<Vec<(usize, usize, Option<i128>)>> = vec![];
        let mut group = vec![];
        for (number, span) in spans.iter().enumerate() {
            group.push(*span);
            let stop = if number + 1 < spans.len() { spans[number + 1].0 } else { end - 1 };
            if !strip(sl(clean, span.1, stop)).is_empty() {
                groups.push(std::mem::take(&mut group));
            }
        }
        if !group.is_empty() {
            continue;
        }
        let values: Vec<i128> = spans.iter().filter_map(|s| s.2).collect();
        let mut removals: Vec<(usize, usize)> = vec![];
        let mut bad = false;
        for value in &moved {
            if !values.contains(value) {
                continue;
            }
            let Some(owner) = groups.iter().find(|gr| gr.iter().any(|s| s.2 == Some(*value))) else { return Err(()) };
            if owner.len() < 2 {
                bad = true;
                break;
            }
            let s = owner.iter().find(|s| s.2 == Some(*value)).unwrap();
            removals.push((s.0, s.1));
        }
        if bad {
            continue;
        }
        let holder = groups.iter().find(|gr| gr.iter().any(|s| s.2.is_none()));
        if holder.is_none() && !moved.iter().all(|v| values.contains(v)) {
            continue;
        }
        let mut at = holder.map_or(end - 1, |h| h[0].0);
        let lead = if holder.is_some() { lead_before(source, at) } else { vec![] };
        at -= lead.len();
        let hexed = spans.iter().filter(|s| s.2.is_some()).any(|s| sl(source, s.0, s.1).iter().any(|c| c.to_lowercase().next() == Some('x')));
        let mut text = moved.iter().map(|&v| format!("case {}:", spell(v, hexed))).collect::<Vec<_>>().join(" ");
        text.push_str(" break;\n");
        let mut edits: Vec<(usize, usize, Text)> = removals.iter().map(|&(a, b)| (a, b, vec![])).collect();
        let mut ins = lead;
        ins.extend(cs(&text));
        edits.push((at, at, ins));
        out.push((EMPTY_ARM.to_string(), edit(source, &edits)));
    }
    Ok(dedup(out))
}

/// `default_swap_variants`.
pub fn default_swap_variants(source: &[char], name: &[char], rows: &[Row]) -> R<Vec<(String, Text)>> {
    if rows.len() != 2 || rows[0].0 != rows[1].0 {
        return Ok(vec![]);
    }
    let (first, second) = (&rows[0], &rows[1]);
    if first.3 == second.3 || first.1 != second.2 || second.1 != first.2 {
        return Ok(vec![]);
    }
    let cases = [first.3, second.3];
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    if has_asm(&part) {
        return Ok(vec![]);
    }
    let clean = &part.clean;
    let mut out = vec![];
    for (brace, end) in switches(&part) {
        let scope = scope_of(&part, brace);
        let marks: Vec<Caps> = finditer(&re(r"\b(?:case|default)\b"), clean, brace + 1, end - 1).into_iter().filter(|h| block_path(&part, h[0].unwrap()) == scope).collect();
        let mut labels: Vec<(i128, Caps)> = vec![];
        let mut default: Option<Caps> = None;
        for hit in &marks {
            let at = hit[0].unwrap();
            if let Some(l) = re(CASE).match_at(clean, at) {
                let v = literal(g(clean, &l, 1))?;
                match labels.iter_mut().find(|e| e.0 == v) {
                    Some(e) => e.1 = l,
                    None => labels.push((v, l)),
                }
            } else if re(r"default\s*:").match_at(clean, at).is_some() {
                default = Some(hit.clone());
            }
        }
        let Some(default) = default else { continue };
        if labels.len() + 1 != marks.len() {
            continue;
        }
        let written: Vec<i128> = cases.iter().copied().filter(|c| labels.iter().any(|l| l.0 == *c)).collect();
        let missing: Vec<i128> = cases.iter().copied().filter(|c| !labels.iter().any(|l| l.0 == *c)).collect();
        if written.len() != 1 {
            continue;
        }
        let (old, new) = (written[0], missing[0]);
        let label = &labels.iter().find(|l| l.0 == old).unwrap().1;
        let hex = g(clean, label, 1).iter().any(|c| c.to_lowercase().next() == Some('x'));
        let ds = default[0].unwrap();
        let lead = lead_before(source, ds);
        let mut nl_lead = vec!['\n'];
        nl_lead.extend_from_slice(&lead);
        let indent = if sl(source, 0, ds).ends_with(&nl_lead) { lead } else { vec![] };
        let mut ins = cs(&format!("case {}:\n", spell(old, hex)));
        ins.extend(indent);
        out.push((DEFAULT_SWAP.to_string(), edit(source, &[(label[2].unwrap(), label[3].unwrap(), cs(&spell(new, hex))), (ds, ds, ins)])));
    }
    Ok(dedup(out))
}

/// `variants(source, name, differences)`.
pub fn variants(source: &[char], name: &[char], rows: &[Row]) -> R<Vec<(String, Text)>> {
    let mut out = relabel(source, name, rows)?;
    out.extend(empty_arm_variants(source, name, rows)?);
    out.extend(default_swap_variants(source, name, rows)?);
    Ok(out)
}

/// `zero_bound_variants(source, name, asm)`.
pub fn zero_bound_variants(source: &[char], name: &[char], asm: &[char]) -> R<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    if !asm.windows(5).any(|w| w == ['s', 'l', 't', 'i', 'u']) {
        return Ok(vec![]);
    }
    let assembly = sub(&re(r"/\*[^\n]*?\*/"), &[], asm, 0);
    let prefix: Vec<Text> = splitlines(&assembly)
        .iter()
        .map(|l| l.split(|&c| crate::scan::py_isspace(c)).filter(|w| !w.is_empty()).map(st).collect::<Vec<_>>().join(" ").chars().collect::<Text>())
        .filter(|l| re(r"[a-z][a-z0-9.]* \$").match_at(l, 0).is_some())
        .collect();
    let prefix: Text = prefix.join(&'\n');
    let zero_bound = re(concat!(
        r"lui (\$\w+), %hi\(([A-Za-z_]\w*)\)\n",
        r"lw \1, %lo\(\2\)\(\1\)\n",
        r"addiu \$sp, \$sp, -\w+\n",
        r"addiu (\$\w+), \1, -(?:0x)?1\n",
        r"sltiu (\$\w+), \3, (0x[0-9a-fA-F]+|[1-9][0-9]*)\n",
        r"beqz \4, \.L\w+\n",
        r"sw \$ra, \w+\(\$sp\)\n",
        r"sll (\$\w+), \3, (?:0x)?2\n",
        r"lui (\$\w+), %hi\(([A-Za-z_]\w*)\)\n",
        r"addu \7, \7, \6\n",
        r"lw (\$\w+), %lo\(\8\)\(\7\)\n",
        r"jr \9\b"
    ));
    let Some(target) = zero_bound.match_at(&prefix, 0) else { return Ok(vec![]) };
    let selector = st(g(&prefix, &target, 2));
    let body = part.body();
    let switch = re(&format!(r"(?:\s*(?:unsigned\s+(?:int|long)|long|int|[su](?:8|16|32))\s+\w+\s*;)*\s*switch\s*\(\s*{selector}\s*\)\s*\{{")).match_at(body, 0);
    let count = {
        let c = st(g(&prefix, &target, 5));
        match c.strip_prefix("0x") {
            Some(h) => i128::from_str_radix(h, 16).map_err(|_| ())?,
            None => c.parse::<i128>().map_err(|_| ())?,
        }
    };
    let Some(switch) = switch else { return Ok(vec![]) };
    if count < 3 {
        return Ok(vec![]);
    }
    let clean = &part.clean;
    let brace = part.opening + switch[1].unwrap();
    let Some(end) = close(clean, brace, '{', '}') else { return Ok(vec![]) };
    let Some(zero) = re(r"\s*case\s+(?:0|0[xX]0+)\s*:\s*break\s*;").match_at(sl(clean, 0, end), brace + 1) else { return Ok(vec![]) };
    let scope = scope_of(&part, brace);
    let outer: Vec<Caps> = finditer(&re(r"\b(?:case|default)\b"), clean, zero[1].unwrap(), end).into_iter().filter(|h| block_path(&part, h[0].unwrap()) == scope).collect();
    let mut values: Vec<i128> = vec![];
    for hit in &outer {
        match re(CASE).match_at(clean, hit[0].unwrap()) {
            Some(c) => values.push(literal(g(clean, &c, 1))?),
            None => return Ok(vec![]),
        }
    }
    if values.is_empty() || *values.iter().min().unwrap() != 1 || *values.iter().max().unwrap() != count {
        return Ok(vec![]);
    }
    let definition = re(&format!(r"\b{}\s*\(\s*(volatile\s+)(?:unsigned\s+int|u32)\s+([A-Za-z_]\w*)\s*,", st(&escape(name))));
    let parameter = finditer(&definition, clean, 0, part.opening);
    if parameter.len() != 1 || re(&format!(r"\b{}\b", st(g(clean, &parameter[0], 2)))).search(body, 0).is_some() {
        return Ok(vec![]);
    }
    let candidate = edit(source, &[(zero[0].unwrap(), zero[1].unwrap(), vec![]), (parameter[0][2].unwrap(), parameter[0][3].unwrap(), vec![])]);
    Ok(vec![("switch_zero_bound".to_string(), candidate)])
}

fn rows_of(a: &str) -> Vec<Row> {
    use super::fmt::*;
    items(a)
        .iter()
        .map(|r| {
            let p = items(r);
            (text(p[0]), text(p[1]), text(p[2]), p[3].parse::<i128>().unwrap())
        })
        .collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let show = |r: R<Vec<(String, Text)>>| match r {
        Err(()) => "ni".to_string(),
        Ok(v) => list(&v, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])),
    };
    match name {
        "targeted_switch_labels.variants" => Some(show(variants(&text(a[0]), &text(a[1]), &rows_of(a[2])))),
        "targeted_switch_labels.empty_arm_variants" => Some(show(empty_arm_variants(&text(a[0]), &text(a[1]), &rows_of(a[2])))),
        "targeted_switch_labels.default_swap_variants" => Some(show(default_swap_variants(&text(a[0]), &text(a[1]), &rows_of(a[2])))),
        "targeted_switch_labels.zero_bound_variants" => Some(show(zero_bound_variants(&text(a[0]), &text(a[1]), &text(a[2])))),
        _ => None,
    }
}
