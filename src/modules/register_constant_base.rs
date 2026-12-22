//! register_constant_base.py: literals the target computes from one saved register, written as `base + k` off a variable.
//! Public Python-named functions: `register_constants(asm)` and `variants(source, name, asm='')`. Both answer `Err(())`
//! where Python raises (`int(text, 0)` on a decimal with a leading zero, `max()` of nothing, `next()` of nothing):
//! the caller keeps the Python.
use super::c_scan::{header_before, loop_header};
use super::cs;
use super::integer_repair_support::{edit, view, View, IDENT};
use super::mips_compare::splitlines;
use super::pattern_repairs::{close, finditer, re, re_m, slice, slice_from, Edit};
use super::wave3_m_util::{lstrip, rstrip, strip};
use crate::pyre::Regex;
use std::collections::BTreeSet;

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;
const FAMILY: &str = "register_constant_base";
const PER_VALUE: &str = "register_constant_base_per_value";
const CHOICES: [(usize, usize); 6] = [(0, 0), (1, 0), (0, 1), (1, 1), (0, 2), (1, 2)];
const SAVED: &str = r"\$(?:s[0-8]|fp)";
const NUM: &str = r"-?(?:0[xX][0-9a-fA-F]+|\d+)";
type Block = (usize, usize);
/// Where a literal stands, what is added to its base, and whether the target `ori`s it in instead.
type Use = (usize, usize, i128, bool);
/// A saved register: the constants loaded into it, what `addiu` adds to it and what `ori` sets on top of it.
type Register = (Text, Vec<i128>, BTreeSet<i128>, BTreeSet<i128>);
type Plan = Vec<(i128, Vec<Use>)>;

fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn full(p: &str) -> Regex {
    re(&format!("(?:{p})\\Z"))
}
fn hex(v: i128) -> String {
    if v < 0 { format!("-{:#x}", -v) } else { format!("{:#x}", v) }
}
fn join(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

/// `int(text, 0)` for text matching `NUM`: `Err` where Python raises (leading zeros) or the value exceeds 128 bits.
fn int0(text: &[char]) -> Result<i128, ()> {
    let s = st(text);
    let (neg, t) = match s.strip_prefix('-') {
        Some(r) => (true, r.to_string()),
        None => (false, s.clone()),
    };
    let v = if t.len() > 2 && (t.starts_with("0x") || t.starts_with("0X")) {
        i128::from_str_radix(&t[2..], 16).map_err(|_| ())?
    } else {
        if t.len() > 1 && t.starts_with('0') && t.chars().any(|c| c != '0') {
            return Err(());
        }
        t.parse::<i128>().map_err(|_| ())?
    };
    Ok(if neg { -v } else { v })
}

/// `register_constants(asm)`: `(register, constants in load order, offsets added to it)` for each saved register that
/// holds constants.
pub fn register_constants(asm: &[char]) -> Result<Vec<Register>, ()> {
    let mut loads: Vec<(Text, Vec<i128>)> = vec![];
    let mut offsets: Vec<(Text, BTreeSet<i128>)> = vec![];
    let mut ored: Vec<(Text, BTreeSet<i128>)> = vec![];
    let mut dirty: Vec<Text> = vec![];
    let (saved, num) = (full(SAVED), full(NUM));
    let comment = re(r"/\*.*?\*/");
    let prefix = re(r"(?:s[bhwd]|sdc1|b|j|mt)");
    for raw in splitlines(asm) {
        let line = strip(&super::csource::sub(&comment, &raw, &[])).to_vec();
        let ws = |c: char| crate::scan::py_isspace(c);
        let first_end = line.iter().position(|&c| ws(c)).unwrap_or(line.len());
        if first_end >= line.len() {
            continue;
        }
        let (op, rest) = (st(&line[..first_end]), lstrip(&line[first_end..]).to_vec());
        if rest.is_empty() {
            continue;
        }
        let args: Vec<Text> = rest.split(|&c| c == ',').map(|a| strip(a).to_vec()).collect();
        let is = |t: &Text, r: &Regex| r.match_at(t, 0).is_some();
        if args.len() == 3 && ["addiu", "ori", "daddiu"].contains(&op.as_str()) && args[1] == cs("$zero") && is(&args[2], &num) {
            if is(&args[0], &saved) {
                let v = int0(&args[2])?;
                match loads.iter_mut().find(|(k, _)| *k == args[0]) {
                    Some(s) => s.1.push(v),
                    None => loads.push((args[0].clone(), vec![v])),
                }
            }
            continue;
        }
        if args.len() == 2 && op == "li" && is(&args[0], &saved) && is(&args[1], &num) {
            let v = int0(&args[1])?;
            match loads.iter_mut().find(|(k, _)| *k == args[0]) {
                Some(s) => s.1.push(v),
                None => loads.push((args[0].clone(), vec![v])),
            }
            continue;
        }
        if args.len() == 3 && (op == "addiu" || op == "ori") && is(&args[1], &saved) && is(&args[2], &num) && args[0] != args[1] {
            let v = int0(&args[2])?;
            let offsets = if op == "ori" { &mut ored } else { &mut offsets };
            match offsets.iter_mut().find(|(k, _)| *k == args[1]) {
                Some(s) => {
                    s.1.insert(v);
                }
                None => offsets.push((args[1].clone(), BTreeSet::from([v]))),
            }
        }
        if is(&args[0], &saved)
            && prefix.match_at(&cs(&op), 0).is_none()
            && !((op == "lw" || op == "ld") && args.last().unwrap().ends_with(&cs("($sp)")))
            && !dirty.contains(&args[0])
        {
            dirty.push(args[0].clone());
        }
    }
    Ok(loads
        .into_iter()
        .filter_map(|(reg, values)| {
            let of = |found: &[(Text, BTreeSet<i128>)]| found.iter().find(|(k, _)| *k == reg).map_or_else(BTreeSet::new, |s| s.1.clone());
            let (off, ors) = (of(&offsets), of(&ored));
            if dirty.contains(&reg) || off.is_empty() && ors.is_empty() { None } else { Some((reg, values, off, ors)) }
        })
        .collect())
}

fn blocks_of(clean: &[char], opening: usize, end: usize) -> Vec<Block> {
    let (mut stack, mut out) = (vec![], vec![]);
    for hit in finditer(&re(r"[{}]"), clean, opening, end) {
        let at = hit[0].unwrap();
        if clean[at] == '{' {
            stack.push(at);
        } else if let Some(open) = stack.pop() {
            out.push((open, at + 1));
        }
    }
    out
}

fn call_argument(clean: &[char], start: usize, stop: usize) -> bool {
    let before = rstrip(&clean[..start]);
    let after = lstrip(&clean[stop..]);
    if !matches!(before.last(), Some('(') | Some(',')) || !matches!(after.first(), Some(')') | Some(',')) {
        return false;
    }
    let mut depth = 0;
    let punct = re(r"[{}();]");
    let hits = finditer(&punct, before, before.len().saturating_sub(400), before.len());
    for hit in hits.iter().rev() {
        let at = hit[0].unwrap();
        if before[at] == ')' {
            depth += 1;
        } else if before[at] != '(' {
            return false;
        } else if depth > 0 {
            depth -= 1;
        } else {
            let callee = re(&format!(r"({IDENT})\s*\Z")).search(&before[..at], 0);
            return match callee {
                Some(c) => !["if", "while", "for", "switch", "return", "sizeof"].contains(&st(&before[c[2].unwrap()..c[3].unwrap()]).as_str()),
                None => false,
            };
        }
    }
    false
}

fn used_as_value(clean: &[char], start: usize, stop: usize) -> bool {
    if call_argument(clean, start, stop) {
        return true;
    }
    let before = rstrip(&clean[..start]);
    let ends = lstrip(&clean[stop..]).first() == Some(&';');
    if ends && re(r"\(\s*(?:f32|f64|float|double)\s*\)\s*\Z").search(before, 0).is_some() {
        return true;
    }
    if ends && re(r"(?<![=!<>+\-*/&|^%])=\Z").search(before, 0).is_some() {
        let mark = ['{', ';', '}'].iter().filter_map(|&m| before.iter().rposition(|&c| c == m).map(|p| p as isize)).max().unwrap_or(-1);
        let statement = slice(before, (mark + 1) as usize, before.len() - 1);
        return re(r"[.\[]|->|^\s*\*|\b[A-Z]?D_[0-9A-Fa-f]{6,}|\bsp[0-9A-F]+\b").search(strip(statement), 0).is_some();
    }
    false
}

fn plan_of(part: &View, values: &[i128], offsets: &BTreeSet<i128>, ors: &BTreeSet<i128>) -> Result<Option<Plan>, ()> {
    let clean = &part.clean;
    let mut constants: Vec<i128> = vec![];
    for v in values {
        if !constants.contains(v) {
            constants.push(*v);
        }
    }
    let mut found: Plan = constants.iter().map(|&k| (k, vec![])).collect();
    let mut exact: Vec<(i128, Use)> = vec![];
    let lit = re(r"(?<![\w.])(-?)(0[xX][0-9a-fA-F]+|\d+)(?![\w.])");
    for hit in finditer(&lit, clean, part.opening + 1, part.end) {
        let (start, stop) = (hit[0].unwrap(), hit[1].unwrap());
        let minus = hit[3].unwrap() > hit[2].unwrap();
        if minus && !matches!(rstrip(&clean[..start]).last(), Some('(') | Some(',') | Some('=') | Some(')')) {
            continue;
        }
        if !used_as_value(clean, start, stop) {
            continue;
        }
        let digits = clean[hit[4].unwrap()..hit[5].unwrap()].to_vec();
        let value = int0(&digits)? * if minus { -1 } else { 1 };
        let sums: Vec<(i128, i128)> = constants.iter().filter(|&&k| offsets.contains(&(value - k))).map(|&k| ((value - k).abs(), k)).collect();
        if let Some(&(_, k)) = sums.iter().min() {
            found.iter_mut().find(|(c, _)| *c == k).unwrap().1.push((start, stop, value - k, false));
        } else if found.iter().any(|(c, _)| *c == value) {
            exact.push((value, (start, stop, 0, false)));
        } else if let Some((bits, k)) = constants.iter().flat_map(|&k| ors.iter().filter(move |&&m| k | m == value).map(move |&m| (m, k))).min() {
            found.iter_mut().find(|(c, _)| *c == k).unwrap().1.push((start, stop, bits, true));
        }
    }
    found.retain(|(_, uses)| !uses.is_empty());
    for (value, u) in exact {
        if let Some(slot) = found.iter_mut().find(|(c, _)| *c == value) {
            slot.1.push(u);
        }
    }
    for (_, uses) in found.iter_mut() {
        uses.sort();
    }
    Ok(if found.is_empty() { None } else { Some(found) })
}

fn statements(clean: &[char], block: Block) -> Vec<usize> {
    let mut ends = vec![block.0 + 1];
    let mut depth = 0i64;
    let else_re = re(r"\s*(?:else\b|while\b)");
    for hit in finditer(&re(r"[{}();]"), clean, block.0 + 1, block.1 - 1) {
        let at = hit[0].unwrap();
        let mark = clean[at];
        if mark == '{' || mark == '(' {
            depth += 1;
            continue;
        }
        if mark == '}' || mark == ')' {
            depth -= 1;
        }
        if (mark == '}' || mark == ';') && depth == 0 && else_re.match_at(clean, hit[1].unwrap()).is_none() {
            ends.push(hit[1].unwrap());
        }
    }
    ends.iter()
        .map(|&at| {
            let rest = slice(clean, at, block.1 - 1);
            at + rest.len() - lstrip(rest).len()
        })
        .filter(|&at| at < block.1 - 1)
        .collect()
}

fn statement_start(clean: &[char], block: Block, at: usize) -> Result<usize, ()> {
    statements(clean, block).into_iter().filter(|&s| s <= at).max().ok_or(())
}

fn is_loop_body(clean: &[char], opening: usize) -> Result<bool, ()> {
    let h = header_before(clean, opening as isize).ok_or(())?;
    Ok(loop_header().search(&h, 0).is_some())
}

fn home(clean: &[char], blocks: &[Block], body: Block, uses: &[Use], others: &[Use]) -> Result<Option<Block>, ()> {
    let mut holding: Vec<Block> = blocks.iter().copied().filter(|b| uses.iter().all(|u| b.0 < u.0 && u.0 < b.1)).collect();
    holding.sort_by_key(|b| b.1 - b.0);
    for block in holding {
        if others.iter().any(|u| block.0 < u.0 && u.0 < block.1) {
            return Ok(None);
        }
        if is_loop_body(clean, block.0)? {
            continue;
        }
        for b in blocks {
            if b.0 < block.0 && block.1 <= b.1 && is_loop_body(clean, b.0)? {
                return Ok(None);
            }
        }
        let parent = blocks.iter().filter(|b| b.0 < block.0 && block.1 <= b.1).min_by_key(|b| b.1 - b.0);
        return Ok(if parent.is_some() { Some(block) } else if block != body { Some(block) } else { None });
    }
    Ok(None)
}

fn safe(clean: &[char], block: Block, first_uses: &[Use]) -> bool {
    let later: Vec<usize> = first_uses.iter().map(|u| u.0).filter(|&s| s > block.0).collect();
    if later.is_empty() {
        return true;
    }
    let inside = rstrip(slice(clean, block.0 + 1, block.1 - 1));
    if re(r"\breturn\b[^;{}]*;\Z").search(inside, 0).is_some() {
        return true;
    }
    if let Some(o) = re(r"\s*else\s*\{").match_at(clean, block.1) {
        return match close(clean, o[1].unwrap() - 1, '{', '}') {
            Some(end) => later.iter().all(|&s| s < end),
            None => false,
        };
    }
    false
}

fn line_insert(source: &[char], at: usize, text: &[char]) -> Edit {
    let line = source[..at].iter().rposition(|&c| c == '\n').map_or(0, |n| n + 1);
    let indent = &source[line..at];
    if !strip(indent).is_empty() {
        return (at, at, join(&[text, &cs(" ")]));
    }
    (line, line, join(&[indent, text, &cs("\n")]))
}

fn sum(name: &str, offset: i128) -> String {
    if offset == 0 {
        name.to_string()
    } else if offset > 0 {
        format!("({name} + {})", hex(offset))
    } else {
        format!("({name} - {})", hex(-offset))
    }
}

fn first_statement(clean: &[char], body: Block) -> usize {
    let mut at = body.0 + 1;
    let decl = re(r"\s*(?!return\b|goto\b|else\b)(?:[A-Za-z_]\w*[\s*]+)+[A-Za-z_]\w*\s*(?:\[[^\]]*\]\s*)?(?:=[^;{}]*)?;");
    loop {
        match decl.match_at(clean, at.min(clean.len())) {
            None => {
                let rest = slice_from(clean, at);
                return at + rest.len() - lstrip(rest).len();
            }
            Some(h) => at = h[1].unwrap(),
        }
    }
}

fn children(clean: &[char], block: Block) -> Vec<usize> {
    let first = first_statement(clean, block);
    statements(clean, block).into_iter().filter(|&at| at >= first).collect()
}

fn places(clean: &[char], block: Block, use_at: Option<usize>, first: bool) -> Result<Vec<usize>, ()> {
    let starts = children(clean, block);
    let set_re = re(&format!(r"[A-Za-z_]\w*\s*=\s*{NUM}\s*;"));
    let sets: Vec<usize> = starts.iter().copied().filter(|&at| set_re.match_at(clean, at).is_some()).collect();
    let mut out: Vec<usize>;
    if first {
        out = vec![starts.first().copied().unwrap_or_else(|| first_statement(clean, block))];
        if let Some(&s0) = sets.first() {
            let index = starts.iter().position(|&x| x == s0).unwrap();
            if index + 1 < starts.len() {
                out.push(starts[index + 1]);
            }
        }
    } else {
        let lp = statement_start(clean, block, use_at.ok_or(())?)?;
        out = vec![lp, first_statement(clean, block)];
        if let Some(&e) = sets.iter().filter(|&&at| at < lp).last() {
            out.push(e);
        }
    }
    let mut dedup: Vec<usize> = vec![];
    for p in out {
        if !dedup.contains(&p) {
            dedup.push(p);
        }
    }
    Ok(dedup)
}

fn build(source: &[char], part: &View, plan: &Plan, first: i128, per_value: bool, serial: usize, choice: (usize, usize)) -> Result<Option<Text>, ()> {
    let clean = &part.clean;
    let blocks = blocks_of(clean, part.opening, part.end);
    let body = *blocks.iter().find(|b| b.0 == part.opening).ok_or(())?;
    let mut order: Vec<i128> = if plan.iter().any(|(k, _)| *k == first) { vec![first] } else { vec![] };
    order.extend(plan.iter().map(|(k, _)| *k).filter(|&k| k != first));
    let mut names: Vec<(i128, String)> = vec![];
    for (index, &k) in order.iter().enumerate() {
        let serial_s = if serial == 0 { String::new() } else { serial.to_string() };
        let stem = if !per_value { format!("reg_base{serial_s}") } else { format!("reg_base{serial_s}_{index}") };
        if re(&format!(r"\b{}\b", stem)).search(clean, 0).is_some() {
            return Ok(None);
        }
        names.push((k, stem));
    }
    let name_of = |k: i128| names.iter().find(|(c, _)| *c == k).unwrap().1.clone();
    let mut edits: Vec<Edit> = vec![];
    for (k, uses) in plan {
        for &(s, e, off, or) in uses {
            let text = if or { format!("({} | {})", name_of(*k), hex(off)) } else { sum(&name_of(*k), off) };
            edits.push((s, e, cs(&text)));
        }
    }
    let mut declared: Vec<String> = vec![];
    for &k in &order {
        let n = name_of(k);
        if !declared.contains(&n) {
            declared.push(n);
        }
    }
    let head: String = declared.iter().map(|n| format!("\n    s32 {n};")).collect();
    edits.push((part.opening + 1, part.opening + 1, cs(&head)));
    let pl = places(clean, body, None, true)?;
    if choice.0 >= pl.len() {
        return Ok(None);
    }
    let mut inserts: Vec<(usize, Vec<String>)> = vec![(pl[choice.0], vec![format!("{} = {};", name_of(order[0]), hex(order[0]))])];
    for &k in &order[1..] {
        let uses = &plan.iter().find(|(c, _)| *c == k).unwrap().1;
        let others: Vec<Use> = plan.iter().filter(|(j, _)| *j != k).flat_map(|(_, u)| u.iter().copied()).collect();
        let Some(block) = home(clean, &blocks, body, uses, &others)? else { return Ok(None) };
        let first_uses: Vec<Use> = if per_value { vec![] } else { plan.iter().find(|(c, _)| *c == order[0]).unwrap().1.clone() };
        if block == body || !safe(clean, block, &first_uses) {
            return Ok(None);
        }
        let pl = places(clean, block, Some(uses[0].0), false)?;
        let at = pl[choice.1.min(pl.len() - 1)];
        let line = format!("{} = {};", name_of(k), hex(k));
        match inserts.iter_mut().find(|(a, _)| *a == at) {
            Some(slot) => slot.1.push(line),
            None => inserts.push((at, vec![line])),
        }
    }
    for (at, lines) in &inserts {
        let line = source[..*at].iter().rposition(|&c| c == '\n').map_or(0, |n| n + 1);
        let between = &source[line..*at];
        let indent = if strip(between).is_empty() { st(between) } else { " ".to_string() };
        edits.push(line_insert(source, *at, &cs(&lines.join(&format!("\n{indent}")))));
    }
    Ok(Some(edit(source, &edits)))
}

/// `variants(source, name, asm='')`.
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Result<Vec<(String, Text)>, ()> {
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    let mut out: Vec<(String, Text)> = vec![];
    for (serial, (_, values, offsets, ors)) in register_constants(asm)?.into_iter().take(3).enumerate() {
        let Some(plan) = plan_of(&part, &values, &offsets, &ors)? else { continue };
        let first = if plan.iter().any(|(k, _)| *k == values[0]) { values[0] } else { plan[0].0 };
        for (family, per_value) in [(FAMILY, false), (PER_VALUE, true)] {
            if per_value && plan.len() < 2 {
                continue;
            }
            for choice in CHOICES {
                if let Some(child) = build(source, &part, &plan, first, per_value, serial, choice)? {
                    if !child.is_empty() && child != source && !out.iter().any(|(f, c)| f == family && *c == child) {
                        out.push((family.to_string(), child));
                    }
                }
            }
        }
    }
    Ok(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "register_constant_base.variants" => Some(match variants(&text(a[0]), &text(a[1]), &text(a[2])) {
            Ok(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
            Err(()) => "ni".to_string(),
        }),
        "register_constant_base.register_constants" => Some(match register_constants(&text(a[0])) {
            Ok(v) => list(&v, |(r, vals, offs, _)| {
                tuple(&[s(r), list(vals, |x| x.to_string()), list(&offs.iter().copied().collect::<Vec<_>>(), |x| x.to_string())])
            }),
            Err(()) => "ni".to_string(),
        }),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_ori_off_the_base_register_is_written_as_an_or() {
        let asm = cs("addiu $s4, $zero, 0xA5\naddiu $a1, $s4, -0xA\nori $a0, $s4, 0xA\njal f\n");
        let src = cs("void g(void) {\n    f(0x9B);\n    f(0xA5);\n    f(0xAF);\n}\n");
        let out: Vec<String> = variants(&src, &cs("g"), &asm).unwrap().into_iter().map(|(_, c)| st(&c)).collect();
        assert!(out.iter().any(|c| c.contains("f((reg_base - 0xa));") && c.contains("f((reg_base | 0xa));")), "{out:?}");
    }
}
