//! compare_tree_arm_order.py: a large switch's arms laid out in the order of the blocks the target's compare tree jumps to.
//! Complete. `variants` answers `None` (ni) where Python's `int(text, 0)` raises (a decimal with a leading zero) or a
//! constant does not fit 127 bits.
use super::csource::{blank, find, grp, splitlines};
use super::pattern_repairs::{close, finditer, lstrip, re, rstrip, slice, slice_from};
use crate::pyre::Regex;
use crate::scan::py_isspace;
use std::collections::HashMap;
use std::sync::OnceLock;

type Text = Vec<char>;

const FAMILY: &str = "compare_tree_arm_order";

struct Pats {
    label: Regex,
    li: Regex,
    slti: Regex,
    beq: Regex,
    bz: Regex,
    jump: Regex,
    comment: Regex,
    mark: Regex,
    skip: Regex,
    every: Regex,
    terminal: Regex,
    decl: Regex,
    switch: Regex,
    brk: Regex,
}

fn pats() -> &'static Pats {
    static P: OnceLock<Pats> = OnceLock::new();
    P.get_or_init(|| {
        let reg = r"\$(\w+)";
        let num = r"(-?(?:0[xX][0-9a-fA-F]+|\d+))";
        Pats {
            label: re(r"\bcase\s+(-?(?:0[xX][0-9a-fA-F]+|\d+))[uUlL]*\s*:|\bdefault\s*:"),
            li: re(&format!(r"(?:addiu|ori)\s+{reg},\s*\$zero,\s*{num}$|li\s+{reg},\s*{num}$")),
            slti: re(&format!(r"(slti|sltiu)\s+{reg},\s*{reg},\s*{num}$")),
            beq: re(&format!(r"(beq|bne)l?\s+{reg},\s*{reg},\s*([\w.$]+)$")),
            bz: re(&format!(r"(beqz|bnez|blez|bgtz|bltz|bgez)l?\s+{reg},\s*([\w.$]+)$")),
            jump: re(r"(?:j|b)\s+([\w.$]+)$"),
            comment: re(r"/\*.*?\*/"),
            mark: re(r"([.\w$]+):"),
            skip: re(r"(?:glabel|endlabel|\.\w+\s)"),
            every: re(r"\b(?:case|default)\b"),
            terminal: re(r"\b(?:goto\s+\w+|break|continue|return(?:\s+[^;{}]+)?)\s*;\s*\}?\s*$"),
            decl: re(r"\b(?:char|int|short|long|float|double|[su]\d+)\s+\**\w+\s*(?:[=;\[])"),
            switch: re(r"\bswitch\s*\("),
            brk: re(r"break\s*;"),
        }
    })
}

/// Python raised (`int(text, 0)` on a leading-zero decimal) or the number is too large: keep the Python.
struct Ni;

/// `_number(text)`: `int(text, 0)`.
fn number(t: &[char]) -> Result<i128, Ni> {
    let (neg, body) = match t.first() {
        Some('-') => (true, &t[1..]),
        _ => (false, t),
    };
    let st: String = body.iter().collect();
    let v = if let Some(h) = st.strip_prefix("0x").or_else(|| st.strip_prefix("0X")) {
        i128::from_str_radix(h, 16).map_err(|_| Ni)?
    } else {
        if st.len() > 1 && st.starts_with('0') && st.chars().any(|c| c != '0') {
            return Err(Ni);
        }
        st.parse::<i128>().map_err(|_| Ni)?
    };
    Ok(if neg { -v } else { v })
}

fn s(t: &[char]) -> String {
    t.iter().collect()
}

/// `or`: the first of two optional groups (an `or` of two non-empty texts).
fn either<'a>(t: &'a [char], m: &[Option<usize>], a: usize, b: usize) -> &'a [char] {
    grp(t, m, a).filter(|x| !x.is_empty()).or_else(|| grp(t, m, b)).unwrap()
}

/// `_rows(asm)`: instruction texts and `{label: index of the instruction it names}`.
fn rows(asm: &[char]) -> (Vec<Text>, HashMap<String, usize>) {
    let p = pats();
    let (mut out, mut labels): (Vec<Text>, HashMap<String, usize>) = (vec![], HashMap::new());
    for line in splitlines(asm) {
        let mut stripped = vec![];
        let mut last = 0;
        for m in p.comment.find_all(line) {
            stripped.extend_from_slice(&line[last..m[0].unwrap()]);
            last = m[1].unwrap();
        }
        stripped.extend_from_slice(&line[last..]);
        let upto = stripped.iter().position(|&c| c == '#').unwrap_or(stripped.len());
        let text = super::csource::strip(&stripped[..upto]).to_vec();
        if text.is_empty() {
            continue;
        }
        if let Some(m) = p.mark.match_at(&text, 0).filter(|m| m[1] == Some(text.len())) {
            labels.insert(s(grp(&text, &m, 1).unwrap()), out.len());
        } else if p.skip.match_at(&text, 0).is_none() {
            let mut joined = vec![];
            for w in text.split(|&c| py_isspace(c)).filter(|w| !w.is_empty()) {
                if !joined.is_empty() {
                    joined.push(' ');
                }
                joined.extend_from_slice(w);
            }
            out.push(joined);
        }
    }
    (out, labels)
}

/// `_land(rows, labels, start, selector, value)`: the instruction index the dispatch reaches for `value`.
fn land(rows: &[Text], labels: &HashMap<String, usize>, start: usize, selector: &str, value: i128) -> Result<Option<usize>, Ni> {
    let p = pats();
    let mut regs: HashMap<String, i128> = HashMap::new();
    regs.insert(selector.to_string(), value);
    regs.insert("zero".to_string(), 0);
    let mut at = start as i64;
    for _ in 0..200 {
        if !(0 <= at && (at as usize) < rows.len()) {
            return Ok(None);
        }
        let row = &rows[at as usize];
        if let Some(h) = p.li.match_at(row, 0) {
            regs.insert(s(either(row, &h, 1, 3)), number(either(row, &h, 2, 4))?);
            at += 1;
            continue;
        }
        if let Some(h) = p.slti.match_at(row, 0) {
            if s(grp(row, &h, 3).unwrap()) == selector {
                let limit = number(grp(row, &h, 4).unwrap())?;
                let unsigned = grp(row, &h, 1).unwrap() == &['s', 'l', 't', 'i', 'u'][..];
                let n = if unsigned { value & 0xFFFFFFFF } else { value };
                let lim = if unsigned { limit & 0xFFFFFFFF } else { limit };
                regs.insert(s(grp(row, &h, 2).unwrap()), (n < lim) as i128);
                at += 1;
                continue;
            }
        }
        if s(row) == "nop" {
            at += 1;
            continue;
        }
        let (taken, target);
        if let Some(h) = p.beq.match_at(row, 0) {
            let (a, b) = (s(grp(row, &h, 2).unwrap()), s(grp(row, &h, 3).unwrap()));
            let (Some(x), Some(y)) = (regs.get(&a), regs.get(&b)) else { return Ok(None) };
            taken = (x == y) == (grp(row, &h, 1).unwrap() == &['b', 'e', 'q'][..]);
            target = s(grp(row, &h, 4).unwrap());
        } else if let Some(h) = p.bz.match_at(row, 0) {
            let Some(&x) = regs.get(&s(grp(row, &h, 2).unwrap())) else { return Ok(None) };
            taken = match s(grp(row, &h, 1).unwrap()).as_str() {
                "beqz" => x == 0,
                "bnez" => x != 0,
                "blez" => x <= 0,
                "bgtz" => x > 0,
                "bltz" => x < 0,
                _ => x >= 0,
            };
            target = s(grp(row, &h, 3).unwrap());
        } else if let Some(h) = p.jump.match_at(row, 0) {
            taken = true;
            target = s(grp(row, &h, 1).unwrap());
        } else {
            return Ok(Some(at as usize));
        }
        let nop: Text = "nop".chars().collect();
        let slot = rows.get(at as usize + 1).unwrap_or(&nop);
        let first_end = row.iter().position(|&c| py_isspace(c)).unwrap_or(row.len());
        let likely = row[..first_end].last() == Some(&'l');
        if taken || !likely {
            if let Some(li) = p.li.match_at(slot, 0) {
                regs.insert(s(either(slot, &li, 1, 3)), number(either(slot, &li, 2, 4))?);
            } else if let Some(c) = p.slti.match_at(slot, 0) {
                if s(grp(slot, &c, 3).unwrap()) == selector {
                    regs.insert(s(grp(slot, &c, 2).unwrap()), (value < number(grp(slot, &c, 4).unwrap())?) as i128);
                }
            }
        }
        if taken {
            match labels.get(&target) {
                Some(&i) => at = i as i64,
                None => return Ok(None),
            }
        } else {
            at += 2;
        }
    }
    Ok(None)
}

/// Whether a delay slot's instruction has nothing to do with the dispatch: it is no branch and writes none of `regs`.
/// The first register operand is taken as the one written; a store writes none.
fn unrelated(row: &[char], regs: &[&str]) -> bool {
    let row = s(row);
    let (op, operands) = row.split_once(' ').unwrap_or((row.as_str(), ""));
    if op.starts_with('b') || op.starts_with('j') {
        return false;
    }
    if matches!(op, "sb" | "sh" | "sw" | "sd" | "swl" | "swr" | "sdl" | "sdr" | "swc1" | "sdc1") {
        return true;
    }
    let written = operands.split(',').next().unwrap_or("").trim().trim_start_matches('$');
    !regs.contains(&written)
}

/// `_dispatches(rows)`: `(start index, selector register)` of every compare tree that could dispatch a switch.
fn dispatches(rows: &[Text]) -> Vec<(usize, String)> {
    let p = pats();
    let mut out = vec![];
    for i in 0..rows.len().saturating_sub(1) {
        let row = &rows[i];
        let Some(hit) = p.beq.match_at(row, 0) else { continue };
        if i == 0 {
            continue;
        }
        let Some(constant) = p.li.match_at(&rows[i - 1], 0) else { continue };
        let register = s(either(&rows[i - 1], &constant, 1, 3));
        let (a, b) = (s(grp(row, &hit, 2).unwrap()), s(grp(row, &hit, 3).unwrap()));
        let selector = if a == register { Some(b) } else if b == register { Some(a) } else { None };
        // The pivot test on the selector: in the first branch's slot, or right after it when the compiler filled the
        // slot with an unrelated instruction (a copy made before the switch), which then runs on both paths.
        let Some(sel) = selector.filter(|sel| !sel.is_empty()) else { continue };
        let tests = |row: &[char]| p.slti.match_at(row, 0).is_some_and(|hit| s(grp(row, &hit, 3).unwrap()) == sel);
        let after_filler = unrelated(&rows[i + 1], &[&sel, &register]) && rows.get(i + 2).is_some_and(|row| tests(row));
        if tests(&rows[i + 1]) || after_filler {
            out.push((i - 1, sel));
        }
    }
    out.truncate(4);
    out
}

fn balanced(t: &[char]) -> bool {
    t.iter().filter(|&&c| c == '{').count() == t.iter().filter(|&&c| c == '}').count()
}

type Group = (usize, usize, Vec<i128>, Text);

/// `_groups(source, clean, brace, end)`: the switch body's groups, `None` when a group could not be moved.
fn groups(source: &[char], clean: &[char], brace: usize, end: usize) -> Result<Option<Vec<Group>>, Ni> {
    let p = pats();
    let labels: Vec<Vec<Option<usize>>> = finditer(&p.label, source, brace + 1, end - 1)
        .into_iter()
        .filter(|m| {
            let st = m[0].unwrap();
            balanced(slice(clean, brace + 1, st)) && {
                let w: Text = slice(clean, st, st + 4).to_vec();
                w == ['c', 'a', 's', 'e'] || w == ['d', 'e', 'f', 'a']
            }
        })
        .collect();
    let inside = slice(clean, brace + 1, end - 1);
    let every = p.every.find_all(inside).into_iter().filter(|m| balanced(&inside[..m[0].unwrap()])).count();
    if labels.len() != every
        || !(3 <= labels.len() && labels.len() <= 256)
        || !slice(clean, brace + 1, labels[0][0].unwrap()).iter().all(|&c| py_isspace(c))
    {
        return Ok(None);
    }
    let mut out: Vec<Group> = vec![];
    let (mut start, mut values) = (labels[0][0].unwrap(), vec![]);
    for (i, label) in labels.iter().enumerate() {
        let stop = if i + 1 < labels.len() { labels[i + 1][0].unwrap() } else { end - 1 };
        if let Some(g) = grp(source, label, 1) {
            values.push(number(g)?);
        }
        let body = super::csource::strip(slice(clean, label[1].unwrap(), stop)).to_vec();
        if body.is_empty() {
            continue;
        }
        let terminal = p.terminal.search(&body, 0);
        let prefix = terminal.as_ref().map(|t| rstrip(&body[..t[0].unwrap()]).to_vec()).unwrap_or_default();
        if terminal.is_some() && (prefix.is_empty() || ";{}".contains(*prefix.last().unwrap())) && balanced(&body) {
            out.push((start, stop, std::mem::take(&mut values), body));
            start = stop;
        }
    }
    if start != end - 1 || out.len() < 3 {
        return Ok(None);
    }
    for (a, b, _, _) in &out {
        let text = slice(clean, *a, *b);
        for hit in p.decl.find_all(text) {
            if balanced(slice(clean, *a, a + hit[0].unwrap())) {
                return Ok(None);
            }
        }
    }
    Ok(Some(out))
}

/// `variants(source, name, asm='')`: `(family, new source)` pairs; `None`: keep the Python (see the module doc).
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Option<Vec<(&'static str, Text)>> {
    run(source, name, asm).ok()
}

fn run(source: &[char], name: &[char], asm: &[char]) -> Result<Vec<(&'static str, Text)>, Ni> {
    let p = pats();
    let Some(span) = find(source, name) else { return Ok(vec![]) };
    if asm.is_empty() {
        return Ok(vec![]);
    }
    let (rws, labels) = rows(asm);
    let disp = dispatches(&rws);
    if disp.is_empty() {
        return Ok(vec![]);
    }
    let clean = blank(source);
    let mut out: Vec<(&'static str, Text)> = vec![];
    let region = slice(&clean, span.0, span.1);
    for sw in p.switch.find_all(region) {
        let Some(cond) = close(&clean, span.0 + sw[1].unwrap() - 1, '(', ')').filter(|&c| c != 0) else { continue };
        let rest = slice_from(&clean, cond);
        let brace = cond + rest.len() - lstrip(rest).len();
        if clean.get(brace) != Some(&'{') {
            continue;
        }
        let Some(end) = close(&clean, brace, '{', '}').filter(|&e| e != 0) else { continue };
        let Some(gs) = groups(source, &clean, brace, end)? else { continue };
        for (start, selector) in &disp {
            let mut places: Vec<Option<usize>> = vec![];
            for (_, _, values, body) in &gs {
                if values.is_empty() || p.brk.match_at(body, 0).map_or(false, |m| m[1] == Some(body.len())) {
                    places.push(None);
                    continue;
                }
                let mut reached = vec![];
                for &v in values {
                    reached.push(land(&rws, &labels, *start, selector, v)?);
                }
                places.push(if reached.contains(&None) { None } else { reached.iter().map(|x| x.unwrap()).min() });
            }
            let placed: Vec<usize> = places.iter().flatten().copied().collect();
            let mut uniq = placed.clone();
            uniq.sort();
            uniq.dedup();
            if placed.len() < 3 || uniq.len() != placed.len() {
                continue;
            }
            let mut idx: Vec<usize> = (0..places.len()).filter(|&i| places[i].is_some()).collect();
            idx.sort_by_key(|&i| places[i]);
            let mut movable = idx.into_iter();
            let order: Vec<usize> = places.iter().enumerate().map(|(i, p)| if p.is_some() { movable.next().unwrap() } else { i }).collect();
            if order.iter().enumerate().all(|(i, &j)| i == j) {
                continue;
            }
            let texts: Vec<&[char]> = gs.iter().map(|(a, b, _, _)| rstrip(slice(source, *a, *b))).collect();
            let gaps: Vec<&[char]> = gs.iter().enumerate().map(|(i, (a, b, _, _))| slice(source, a + texts[i].len(), *b)).collect();
            let mut body = vec![];
            for (i, &j) in order.iter().enumerate() {
                body.extend_from_slice(texts[j]);
                body.extend_from_slice(gaps[i]);
            }
            let mut new = slice(source, 0, gs[0].0).to_vec();
            new.extend(body);
            new.extend_from_slice(slice_from(source, gs.last().unwrap().1));
            let item = (FAMILY, new);
            if !out.contains(&item) {
                out.push(item);
            }
        }
    }
    out.truncate(3);
    Ok(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "compare_tree_arm_order.variants" => {
            let asm = a.get(2).map(|x| text(x)).unwrap_or_default();
            let Some(r) = variants(&text(a[0]), &text(a[1]), &asm) else { return Some("ni".to_string()) };
            Some(list(&r, |(f, t)| tuple(&[s_(f), super::fmt::s(t)])))
        }
        _ => None,
    }
}

fn s_(f: &str) -> String {
    super::fmt::s(&f.chars().collect::<Vec<_>>())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "void f(s32 v, s32 a) {\n    s32 b;\n    b = a;\n    switch (v) {\n    case 0x200:\n        g(b);\n        break;\n    case 0x380:\n        h(b);\n        break;\n    case 0x7FE0:\n        i(b);\n        break;\n    }\n}\n";

    fn listing(slot: &str) -> String {
        format!(
            "addiu $v0, $zero, 0x380\nbeq $v1, $v0, .L3\n {slot}\nslti $v0, $v1, 0x381\nbeqz $v0, .L1\n addiu $v0, $zero, 0x200\n\
             beq $v1, $v0, .L2\n nop\nj .L9\n nop\n.L1:\naddiu $v0, $zero, 0x7FE0\nbeq $v1, $v0, .L4\n nop\nj .L9\n nop\n\
             .L4:\njal i\n move $a0, $s6\nj .L9\n nop\n.L2:\njal g\n move $a0, $s6\nj .L9\n nop\n\
             .L3:\njal h\n move $a0, $s6\n.L9:\njr $ra\n nop\n"
        )
    }

    fn children(slot: &str) -> Vec<String> {
        let chars = |t: &str| t.chars().collect::<Vec<_>>();
        variants(&chars(SOURCE), &chars("f"), &chars(&listing(slot))).unwrap().iter().map(|(_, t)| s(t)).collect()
    }

    #[test]
    fn a_pivot_test_after_an_unrelated_slot_is_a_dispatch() {
        let out = children("addu $s6, $s0, $zero");
        assert_eq!(out.len(), 1);
        let at = |label: &str| out[0].find(label).unwrap();
        assert!(at("case 0x7FE0") < at("case 0x200") && at("case 0x200") < at("case 0x380"));
    }

    #[test]
    fn a_slot_that_writes_the_selector_or_the_constant_declines() {
        assert!(children("addu $v1, $s0, $zero").is_empty());
        assert!(children("lw $v0, 0x10($sp)").is_empty());
    }
}
