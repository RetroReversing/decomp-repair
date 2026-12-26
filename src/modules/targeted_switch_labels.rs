//! targeted_switch_labels.py: relabel explicit cases using a closed permutation of linked destinations.
//! A row of `differences` travels as `(table, target, candidate, case)`; the Python rows are dicts with those keys.
//! Every function answers `Err(())` where the Python raises (`int(literal, 0)` past 128 bits).
use super::pattern_repairs::blank_tail;
use super::call_lifetime_repairs::block_path;
use super::csource::{splitlines, strip};
use super::integer_repair_support::{edit, view, view_with_defines, View};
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
    if out.is_empty() {
        out = placed_variants(source, name, rows)?;
    }
    Ok(out)
}

/// The labels in front of one arm, and the arm.
struct Arm {
    cases: Vec<i128>,
    default: bool,
    /// First label's `case`, end of the last label's colon, end of the arm.
    at: usize,
    body: usize,
    end: usize,
    /// Where the candidate has it, when a differing case says so.
    address: Option<i128>,
}

/// One switch as one table's differing cases see it.
struct Placed {
    brace: usize,
    close: usize,
    arms: Vec<Arm>,
    /// Where a case without a label goes: past the switch, or to its default arm.
    rest: Option<i128>,
    /// Where an arm that only breaks goes: behind the switch.
    out: Option<i128>,
    hex: bool,
}

/// What a case is to run.
#[derive(Clone, PartialEq)]
enum Place {
    /// An arm the switch has.
    Arm(usize),
    /// The statement that starts here, inside an arm.
    Middle(usize),
    /// An arm of its own with this text.
    New(String),
    /// Nothing: without a label it goes there.
    Rest,
}

const PLACED: usize = 8;

fn arms_of(part: &View, brace: usize, end: usize) -> R<Vec<Arm>> {
    let clean = &part.clean;
    let scope = scope_of(part, brace);
    let mut arms: Vec<Arm> = vec![];
    for hit in finditer(&re(r"\b(?:case\b[^:;{}]*|default\s*):"), clean, brace + 1, end - 1) {
        let (a, b) = (hit[0].unwrap(), hit[1].unwrap());
        if block_path(part, a) != scope {
            continue;
        }
        let value = match re(CASE).match_at(clean, a) {
            Some(c) => Some(literal(g(clean, &c, 1))?),
            None if clean[a] == 'd' => None,
            None => return Err(()),
        };
        let joined = arms.last().is_some_and(|l| sl(clean, l.body, a).iter().all(|c| c.is_whitespace()));
        if !joined {
            if let Some(l) = arms.last_mut() {
                l.end = a;
            }
            arms.push(Arm { cases: vec![], default: false, at: a, body: b, end: end - 1, address: None });
        }
        let arm = arms.last_mut().unwrap();
        arm.body = b;
        match value {
            Some(v) => arm.cases.push(v),
            None => arm.default = true,
        }
    }
    Ok(arms)
}

/// The switch with the addresses the rows give its arms; `None` when the rows can't be this switch's.
fn placed(part: &View, brace: usize, close: usize, rows: &[(i128, i128, i128)]) -> R<Option<Placed>> {
    let mut arms = arms_of(part, brace, close)?;
    let mut rest = None;
    for &(_, have, case) in rows {
        let slot = match arms.iter_mut().find(|a| a.cases.contains(&case)) {
            Some(a) => &mut a.address,
            None => &mut rest,
        };
        if slot.is_some_and(|x| x != have) {
            return Ok(None);
        }
        *slot = Some(have);
    }
    if let Some(d) = arms.iter_mut().find(|a| a.default) {
        match (d.address, rest) {
            (Some(a), Some(b)) if a != b => return Ok(None),
            (a, b) => d.address = a.or(b),
        }
        rest = d.address;
    } else if let Some(r) = rest {
        // `case 5: break;` compiles to the address behind the switch
        for a in arms.iter_mut().filter(|a| a.address.is_none()) {
            if re(r"\s*break\s*;\s*\Z").match_at(sl(&part.clean, a.body, a.end), 0).is_some() {
                a.address = Some(r);
            }
        }
    }
    let out = arms.iter().filter(|a| a.address.is_some()).find(|a| re(r"\s*break\s*;\s*\Z").match_at(sl(&part.clean, a.body, a.end), 0).is_some()).and_then(|a| a.address);
    let hex = !arms.is_empty() && re(r"\bcase\s+-?0[xX]").search(sl(&part.clean, brace, close), 0).is_some();
    let some = !arms.is_empty() && rows.iter().any(|r| arms.iter().any(|a| a.cases.contains(&r.2)));
    Ok(some.then_some(Placed { brace, close, arms, rest, out, hex }))
}

/// Control never runs off the end of this text.
fn leaves(clean: &[char], a: usize, b: usize) -> bool {
    re(r"(?:\A|[;{}:])\s*(?:break|continue|goto\s+\w+|return\b[^;]*);\s*\Z").search(sl(clean, a, b), 0).is_some()
}

/// Where a statement of the arm starts behind another.
fn statements(clean: &[char], a: usize, b: usize) -> Vec<usize> {
    let mut depth = 0;
    let mut out = vec![];
    for i in a..b {
        match clean[i] {
            '(' | '{' | '[' => depth += 1,
            ')' | '}' | ']' => depth -= 1,
            _ => {}
        }
        if depth == 0 && matches!(clean[i], ';' | '}') {
            let next = (i + 1..b).find(|&k| !clean[k].is_whitespace());
            if let Some(n) = next.filter(|&n| re(r"(?:else|while)\b").match_at(clean, n).is_none()) {
                out.push(n);
            }
        }
    }
    out
}

/// The places an address no arm is known to have may be, likeliest first. Arms are laid out in source order.
fn guesses(part: &View, s: &Placed, all: &[Placed], address: i128) -> Vec<Place> {
    let clean = &part.clean;
    let mut out = vec![];
    // an arm of another switch the rows place there
    for other in all.iter().filter(|o| o.brace != s.brace) {
        for a in other.arms.iter().filter(|a| a.address == Some(address)) {
            let text = sl(clean, a.body, a.end);
            if re(r"\b(?:break|continue)\b|\w\s*:").search(text, 0).is_none() && !strip(text).is_empty() {
                out.push(Place::New(st(strip(text))));
            }
        }
    }
    let before = |k: usize| s.arms[..k].iter().rev().find_map(|a| a.address.filter(|x| Some(*x) != s.rest && Some(*x) != s.out));
    let after = |k: usize| s.arms[k + 1..].iter().find_map(|a| a.address.filter(|x| Some(*x) != s.rest && Some(*x) != s.out));
    let fits = |k: usize| before(k).is_none_or(|x| x < address) && after(k).is_none_or(|x| address < x);
    for (k, a) in s.arms.iter().enumerate() {
        if a.address.is_none() && fits(k) {
            out.push(Place::Arm(k));
        }
    }
    let past = s.rest.or(s.out).is_some_and(|r| address > r);
    let last = s.arms.iter().filter_map(|a| a.address).max().is_none_or(|x| address > x);
    let own = |t: &str| Place::New(t.to_string());
    if !s.arms.iter().any(|a| a.default) && past {
        out.push(own("return;"));
    } else if s.arms.iter().any(|a| a.default) && last {
        out.extend([own("break;"), own("return;")]);
    }
    for (k, a) in s.arms.iter().enumerate() {
        if a.address.is_some_and(|x| x < address) && after(k).is_none_or(|x| address < x) && fits(k) {
            out.extend(statements(clean, a.body, a.end).into_iter().map(Place::Middle));
        }
    }
    if s.arms.iter().any(|a| a.default) && !last {
        out.push(own("break;"));
    }
    out.truncate(PLACED);
    out
}

/// The switch with every differing case in front of the code its address has.
fn rewritten(source: &[char], part: &View, s: &Placed, rows: &[(i128, i128, i128)], map: &[(i128, Place)]) -> Vec<(usize, usize, Text)> {
    let clean = &part.clean;
    let moved = |c: &i128| rows.iter().any(|r| r.2 == *c);
    let sent = |p: &Place| -> Vec<i128> { rows.iter().filter(|r| map.iter().any(|(a, q)| *a == r.0 && q == p)).map(|r| r.2).collect() };
    let labels = |cases: &[i128], lead: &str, lines: bool| -> String {
        cases.iter().map(|c| format!("case {}:", spell(*c, s.hex))).collect::<Vec<_>>().join(if lines { lead } else { " " })
    };
    let mut edits: Vec<(usize, usize, Text)> = vec![];
    let lead_of = |at: usize| {
        let l = lead_before(source, at);
        let from = at - l.len();
        (from == 0 || source[from - 1] == '\n').then(|| format!("\n{}", st(&l)))
    };
    for (k, a) in s.arms.iter().enumerate() {
        let lead = lead_of(a.at);
        let mut cases: Vec<i128> = a.cases.iter().copied().filter(|c| !moved(c)).collect();
        // the default takes a case without a label, but the table's first and last
        let ends = |c: &i128| s.arms.iter().flat_map(|a| &a.cases).all(|x| x <= c) || s.arms.iter().flat_map(|a| &a.cases).all(|x| x >= c);
        cases.extend(sent(&Place::Arm(k)).into_iter().filter(|c| !a.default || ends(c)));
        cases.sort();
        let mut old = a.cases.clone();
        old.sort();
        if cases == old {
            continue;
        }
        let text = sl(clean, a.at, a.body);
        // one label a line, unless they shared a line
        let lines = lead.is_some() && (a.cases.len() < 2 && cases.len() < 5 || text.contains(&'\n') && st(text).matches('\n').count() + 1 >= a.cases.len());
        let mut new = labels(&cases, lead.as_deref().unwrap_or(" "), lines);
        if a.default {
            new = if new.is_empty() { "default:".into() } else { format!("{new}{}default:", if lines { lead.clone().unwrap() } else { " ".into() }) };
        }
        let reached = k > 0 && !leaves(clean, s.arms[k - 1].body, s.arms[k - 1].end);
        if new.is_empty() && !reached && (leaves(clean, a.body, a.end) || k + 1 == s.arms.len()) && re(r"\w\s*:(?!:)").search(sl(clean, a.body, a.end), 0).is_none() {
            // nothing runs it any more
            edits.push((a.at, a.end, vec![]));
        } else {
            edits.push((a.at, a.body, new.chars().collect()));
        }
    }
    let first = s.arms[0].at;
    let lead = lead_of(first);
    for (_, p) in map {
        let cases = sent(p);
        match p {
            Place::Middle(at) => {
                let label = labels(&cases, " ", false);
                let deep = lead_of(*at);
                match (&lead, deep) {
                    // a line of its own, as deep as the switch's labels
                    (Some(l), Some(d)) => {
                        let line = *at + 1 - d.len();
                        edits.push((line, line, format!("{}{label}\n", &l[1..]).chars().collect()));
                    }
                    _ => edits.push((*at, *at, format!("{label} ").chars().collect())),
                }
            }
            Place::New(t) => {
                let label = labels(&cases, " ", false);
                let gap = lead.clone().map_or(" ".to_string(), |l| format!("{l}    "));
                let end = lead.clone().unwrap_or(" ".to_string());
                // an arm that only leaves is no code: it stands first, where nothing falls into it
                edits.push((first, first, format!("{label}{gap}{t}{end}").chars().collect()));
            }
            _ => {}
        }
    }
    edits.sort_by_key(|e| (e.0, e.1));
    // two arms sent to one new text would insert it twice
    edits.dedup();
    edits
}

fn shifted(rows: &[(i128, i128, i128)], by: i128) -> Vec<(i128, i128, i128)> {
    rows.iter().map(|r| (r.0, r.1, r.2 + by)).collect()
}

/// `placed_variants(source, name, differences)`: each arm labelled with the cases whose table entry goes to it. The compiled
/// address of an arm is known from its own differing labels; what a case without a label compiles to is the way past the
/// switch. An address no arm is known to have is tried in the few places the order of the arms leaves.
pub fn placed_variants(source: &[char], name: &[char], rows: &[Row]) -> R<Vec<(String, Text)>> {
    if !(1..=256).contains(&rows.len()) {
        return Ok(vec![]);
    }
    let Some(part) = view(source, name).or_else(|| view_with_defines(source, name).map(|v| v.0)) else { return Ok(vec![]) };
    if has_asm(&part) {
        return Ok(vec![]);
    }
    let mut tables: Vec<(i128, Vec<(i128, i128, i128)>)> = vec![];
    for r in rows {
        let [Ok(table), Ok(target), Ok(have)] = [&r.0, &r.1, &r.2].map(|t| literal(t)) else { return Ok(vec![]) };
        match tables.iter_mut().find(|t| t.0 == table) {
            Some(t) => t.1.push((target, have, r.3)),
            None => tables.push((table, vec![(target, have, r.3)])),
        }
    }
    tables.sort();
    let found = switches(&part);
    // tables stand in the order of their switches; the caller may count a table's cases from 0 where `x - 26` picks the entry
    let mut choices: Vec<Vec<(usize, i128)>> = vec![vec![]];
    for (_, t) in &tables {
        let mut fits = vec![];
        for (k, (brace, end)) in found.iter().enumerate() {
            let first = arms_of(&part, *brace, *end).ok().and_then(|a| a.iter().flat_map(|a| a.cases.clone()).min()).unwrap_or(0);
            let by = [0, first].into_iter().find(|by| matches!(placed(&part, *brace, *end, &shifted(t, *by)), Ok(Some(_))));
            fits.extend(by.map(|by| (k, by)));
        }
        choices = choices.iter().flat_map(|c| fits.iter().filter(|f| c.last().is_none_or(|l| l.0 < f.0)).map(|f| [&c[..], &[*f]].concat()).collect::<Vec<_>>()).take(PLACED).collect();
    }
    let mut out: Vec<(String, Text)> = vec![];
    for choice in choices.iter().filter(|c| !c.is_empty()) {
        let mut all = vec![];
        let tables: Vec<Vec<(i128, i128, i128)>> = choice.iter().zip(&tables).map(|(c, t)| shifted(&t.1, c.1)).collect();
        for ((k, _), t) in choice.iter().zip(&tables) {
            let (brace, end) = found[*k];
            all.push(placed(&part, brace, end, t)?.unwrap());
        }
        // a switch inside another's arm can't be rewritten with it
        if all.iter().any(|a| all.iter().any(|b| a.brace < b.brace && b.brace < a.close)) {
            continue;
        }
        let mut made: Vec<Vec<(usize, usize, Text)>> = vec![vec![]];
        for (s, t) in all.iter().zip(&tables) {
            let mut addresses: Vec<i128> = t.iter().map(|r| r.0).collect();
            addresses.sort();
            addresses.dedup();
            let mut maps: Vec<Vec<(i128, Place)>> = vec![vec![]];
            for address in addresses {
                let places = match s.arms.iter().position(|a| a.address == Some(address)) {
                    _ if s.rest == Some(address) => vec![Place::Rest],
                    Some(k) => vec![Place::Arm(k)],
                    None => guesses(&part, s, &all, address),
                };
                maps = maps.iter().flat_map(|m| places.iter().filter(|p| **p == Place::Rest || !m.iter().any(|(_, q)| q == *p)).map(|p| [&m[..], &[(address, p.clone())]].concat()).collect::<Vec<_>>()).take(PLACED).collect();
            }
            let edits: Vec<_> = maps.iter().map(|m| rewritten(source, &part, s, t, m)).collect();
            made = made.iter().flat_map(|e| edits.iter().map(|f| [&e[..], &f[..]].concat()).collect::<Vec<_>>()).take(PLACED).collect();
        }
        for mut edits in made {
            edits.sort_by_key(|e| (e.0, e.1));
            // a case can't enter an arm that is gone
            if edits.windows(2).any(|w| w[0].1 > w[1].0) {
                continue;
            }
            let text = edit(source, &edits);
            if text != source && !out.iter().any(|o| o.1 == text) && out.len() < 2 * PLACED {
                out.push((FAMILY.to_string(), text));
            }
        }
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    fn run(source: &str, rows: &[(i128, i128, i128)]) -> Vec<String> {
        let rows: Vec<Row> = rows.iter().map(|r| (cs("900"), cs(&r.0.to_string()), cs(&r.1.to_string()), r.2)).collect();
        variants(&cs(source), &cs("f"), &rows).unwrap().iter().map(|(_, t)| st(t)).collect()
    }

    const SRC: &str = "void f(s32 a) {\n    switch (a) {\n    case 0:\n        g(1);\n        break;\n    case 1:\n        g(2);\n        h(3);\n        break;\n    case 2:\n        break;\n    }\n    k();\n}\n";

    #[test]
    fn each_arm_gets_the_cases_its_address_has() {
        // 0 and 1 swapped, and 4 to the first arm; 2 has to stay as the label of nothing
        let out = run(SRC, &[(120, 100, 0), (100, 120, 1), (100, 140, 4)]);
        assert_eq!(out[0], SRC.replace("case 0:", "case X:").replace("case 1:", "case 0:").replace("case X:", "case 1:\n    case 4:"));
    }

    #[test]
    fn a_case_that_enters_an_arm_past_its_first_statement() {
        let out = run(SRC, &[(120, 100, 0), (100, 120, 1), (128, 140, 2)]);
        assert!(out.iter().any(|t| t.contains("        g(2);\n    case 2:\n        h(3);\n") && !t.contains("case 2:\n        break;")), "{out:?}");
    }

    #[test]
    fn a_case_past_the_end_leaves_the_function() {
        let out = run(SRC, &[(100, 120, 1), (180, 140, 2)]);
        assert!(out.iter().any(|t| t.contains("    case 2:\n        return;\n    case 0:\n    case 1:\n        g(1);\n")), "{out:?}");
    }

    #[test]
    fn a_table_counted_from_zero_and_the_default_arm() {
        let src = "void f(s32 a) {\n    switch (a) {\n    case 10:\n        g(1);\n        break;\n    case 11:\n    case 12:\n        g(2);\n        break;\n    case 13:\n        g(4);\n        break;\n    default:\n        g(3);\n        break;\n    }\n}\n";
        let out = run(src, &[(140, 120, 1), (120, 140, 4)]);
        assert_eq!(out, [src.replace("    case 11:\n    case 12:\n", "    case 12:\n    case 14:\n")]);
    }

    #[test]
    fn rows_that_are_no_switch_of_the_function_change_nothing() {
        assert!(run(SRC, &[(120, 100, 0), (100, 101, 0)]).is_empty());
        assert!(run(SRC, &[(120, 100, 7)]).is_empty());
    }
}
