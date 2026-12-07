//! `target_memory_schedule_diff_repairs.proposals`: measured MIPS memory and scheduling witnesses
//! (`app/target_memory_schedule_diff_repairs.py`), ported to Rust for the KMC GCC diff-gated router.
use super::balanced_switch_tail;
use super::cs;
use super::helpers::rx;
use super::target_edge_diff_repairs::{labelled, offset};
use super::target_memory_schedule_repairs as repairs;
use super::target_schedule_diff_repairs::{
    branch_like, fm, int, is_num, memory, starts, three, value, Code, Row, M, NUM, REG, SYMBOL,
};
use crate::registry;
use crate::value::Value;
use std::collections::{BTreeMap, BTreeSet};

type Text = Vec<char>;

fn global(line: &str) -> Option<M> {
    fm(&format!(r"lw\s+({REG}),\s*%lo\(({SYMBOL})\)\(({REG})\)"), line)
}

fn transfer(line: &str) -> bool {
    starts(r"(?:b\w*|j\w*)\s", line)
}

fn sub_reg_underscore(line: &str) -> String {
    let text: Text = line.chars().collect();
    let re = rx(&[&REG.chars().collect::<Text>()], 0);
    let mut out = String::new();
    let mut last = 0;
    for m in re.find_all(&text) {
        out.extend(&text[last..m[0].unwrap()]);
        out.push('_');
        last = m[1].unwrap();
    }
    out.extend(&text[last..]);
    out
}

fn middle_reload(rows: &[Row], target: &[Code], candidate: &[Code]) -> Option<BTreeSet<(Text, i128)>> {
    let differences: Vec<usize> = rows.iter().enumerate().filter(|(_, r)| r[0] != " ").map(|(i, _)| i).collect();
    if differences.is_empty()
        || rows.iter().any(|r| r[0] != " " && (r[1].is_empty() || r[2].is_empty() || sub_reg_underscore(&r[1]) != sub_reg_underscore(&r[2])))
    {
        return Some(BTreeSet::new());
    }
    if target.len() != candidate.len() {
        return Some(BTreeSet::new());
    }
    let mut loads: BTreeMap<String, Vec<(usize, String)>> = BTreeMap::new();
    for (i, (_, line)) in target.iter().enumerate() {
        if let Some(hit) = global(line) {
            loads.entry(hit.g(2)).or_default().push((i, hit.g(1)));
        }
    }
    let mut result = BTreeSet::new();
    for (symbol, sites) in loads {
        if sites.len() != 3 {
            continue;
        }
        let ((first, _), (middle, reg), (last, _)) = (&sites[0], &sites[1], &sites[2]);
        if !differences.iter().all(|i| first <= i && i < middle) {
            continue;
        }
        let region: Vec<&str> = target[middle + 1..*last].iter().map(|(_, line)| line.as_str()).collect();
        for (j, text) in region.iter().enumerate() {
            let Some(word) = memory(text) else { continue };
            if word.g(1) != "lw" || word.g(4) != *reg {
                continue;
            }
            let word_off = offset(&word)?;
            let word_reg = word.g(2);
            let k_end = (j + 4).min(region.len());
            for (k, after) in region[j + 1..k_end].iter().enumerate().map(|(o, t)| (j + 1 + o, *t)) {
                let Some(mask) = three(after) else { continue };
                if mask.g(1) != "ori" || mask.g(3) != word_reg {
                    continue;
                }
                let mask_dst = mask.g(2);
                let op_end = (k + 4).min(region.len());
                let mut matched = false;
                for op in &region[k + 1..op_end] {
                    if let Some(m) = memory(op) {
                        if m.g(1) == "sw" && m.g(4) == *reg && m.g(2) == mask_dst && offset(&m)? == word_off {
                            matched = true;
                            break;
                        }
                    }
                }
                if matched {
                    result.insert((cs(&symbol), word_off));
                }
            }
        }
    }
    Some(result)
}

fn stack_masks(target: &[Code], candidate: &[Code]) -> Option<BTreeSet<i128>> {
    let sites = |code: &[Code], loads_first: bool| -> Option<Vec<((i128, i128), bool)>> {
        let mut out = vec![];
        for (i, (flag, line)) in code.iter().enumerate() {
            let Some(high) = fm(&format!(r"lui\s+({REG}),\s*({NUM})"), line) else { continue };
            let hi_val = int(&high.g(2))?;
            let hi_reg = high.g(1);
            for j in (i + 1)..(i + 4).min(code.len()) {
                let Some(low) = three(&code[j].1) else { continue };
                if low.g(1) != "ori" || low.g(3) != hi_reg || !is_num(&low.g(4)) {
                    continue;
                }
                let val = ((hi_val & 65535) << 16) | (int(&low.g(4))? & 65535);
                if val <= 65535 {
                    continue;
                }
                let low_dst = low.g(2);
                let k_range = if loads_first { i.saturating_sub(4)..i } else { (j + 1)..(j + 5).min(code.len()) };
                for k in k_range {
                    let Some(load) = memory(&code[k].1) else { continue };
                    if load.g(1) != "lw" || load.g(4) != "$sp" {
                        continue;
                    }
                    let load_off = offset(&load)?;
                    let load_reg = load.g(2);
                    let start = j.max(k) + 1;
                    let end = (j.max(k) + 5).min(code.len());
                    for (changed, text) in &code[start..end] {
                        if let Some(m) = three(text) {
                            if m.g(1) == "and" {
                                let pair = BTreeSet::from([m.g(3), m.g(4)]);
                                let want = BTreeSet::from([low_dst.clone(), load_reg.clone()]);
                                if pair == want {
                                    out.push(((val, load_off), *flag || *changed || code[k].0));
                                }
                            }
                        }
                    }
                }
            }
        }
        Some(out)
    };
    let peer: BTreeSet<(i128, i128)> = sites(candidate, false)?.into_iter().map(|(k, _)| k).collect();
    Ok::<_, ()>(sites(target, true)?.into_iter().filter(|(k, c)| *c && peer.contains(k)).map(|(k, _)| k.0).collect()).ok()
}

fn float_loads(target: &[Code], candidate: &[Code]) -> Option<bool> {
    let sites = |code: &[Code], first: bool| -> Option<Vec<((String, i128, i128, (String, String)), bool)>> {
        let mut out = vec![];
        for (i, (flag, line)) in code.iter().enumerate() {
            let Some(load) = memory(line) else { continue };
            if load.g(1) != "lwc1" {
                continue;
            }
            let load_base = load.g(4);
            let load_off = offset(&load)?;
            let load_reg = load.g(2);
            let region = &code[i + 1..(i + 9).min(code.len())];
            let mut other = None;
            for (j, (_, text)) in region.iter().enumerate() {
                if let Some(m) = memory(text) {
                    if m.g(1) == "lwc1" && m.g(4) == load_base && offset(&m)? != load_off {
                        other = Some((j, m));
                        break;
                    }
                }
            }
            let Some((j, second)) = other else { continue };
            let second_off = offset(&second)?;
            let second_reg = second.g(2);
            let adds: Vec<(usize, M)> = region
                .iter()
                .enumerate()
                .filter_map(|(k, (_, text))| three(text).filter(|m| m.g(1) == "add.s").map(|m| (k, m)))
                .collect();
            for (k, a) in &adds {
                if (*k > j) != first || (a.g(3) != load_reg && a.g(4) != load_reg) {
                    continue;
                }
                for (z, b) in &adds {
                    if *z <= (*k).max(j) || (b.g(3) != second_reg && b.g(4) != second_reg) {
                        continue;
                    }
                    let op_a: BTreeSet<String> = [a.g(3), a.g(4)].into_iter().filter(|r| *r != load_reg).collect();
                    let op_b: BTreeSet<String> = [b.g(3), b.g(4)].into_iter().filter(|r| *r != second_reg).collect();
                    if op_a.len() != 1 || op_b.len() != 1 {
                        continue;
                    }
                    let constants = (op_a.into_iter().next().unwrap(), op_b.into_iter().next().unwrap());
                    if first || region[..=j].iter().any(|(_, t)| t == "nop") {
                        let key = (load_base.clone(), load_off, second_off, constants);
                        let changed = *flag || region[..=*z].iter().any(|(c, _)| *c);
                        out.push((key, changed));
                    }
                }
            }
        }
        Some(out)
    };
    let left: BTreeSet<_> = sites(target, true)?.into_iter().filter(|(_, c)| *c).map(|(k, _)| k).collect();
    let right: BTreeSet<_> = sites(candidate, false)?.into_iter().map(|(k, _)| k).collect();
    Some(left.iter().any(|k| right.contains(k)))
}

fn separate_stores(target: &[Code], candidate: &[Code]) -> Option<bool> {
    let sites = |code: &[Code], ordered: bool| -> Option<Vec<(Vec<(String, i128, String)>, bool)>> {
        let mut out = vec![];
        for (i, (flag, line)) in code.iter().enumerate() {
            let Some(first) = memory(line) else { continue };
            if !matches!(first.g(1).as_str(), "sb" | "sh" | "sw") || first.g(4) == "$sp" {
                continue;
            }
            let first_base = first.g(4);
            let first_off = offset(&first)?;
            let items = &code[i.saturating_sub(2)..(i + 10).min(code.len())];
            let stores: Vec<(usize, M)> = items
                .iter()
                .enumerate()
                .filter_map(|(j, (_, text))| {
                    memory(text).filter(|m| matches!(m.g(1).as_str(), "sb" | "sh" | "sw") && m.g(4) == first_base).map(|m| (j, m))
                })
                .collect();
            if stores.len() != 3 {
                continue;
            }
            let mut offs = Vec::with_capacity(3);
            for (_, m) in &stores {
                offs.push(offset(m)?);
            }
            let uniq: BTreeSet<i128> = offs.iter().copied().collect();
            if offs[0] != first_off || uniq.len() != 3 {
                continue;
            }
            let math: Vec<usize> = items
                .iter()
                .enumerate()
                .filter(|(_, (_, text))| text.starts_with("addiu ") || text.starts_with("addu ") || text.starts_with("subu "))
                .map(|(j, _)| j)
                .collect();
            let interior = math.iter().any(|&j| stores[0].0 < j && j < stores[1].0);
            let ok = if ordered {
                interior && stores[2].0 == stores[1].0 + 1
            } else {
                math.iter().any(|&j| j < stores[0].0 || (stores[1].0 < j && j < stores[2].0))
            };
            if ok {
                let key: Vec<(String, i128, String)> = stores.iter().zip(offs).map(|((_, m), o)| (m.g(1), o, m.g(2))).collect();
                let changed = *flag || items.iter().any(|(x, _)| *x);
                out.push((key, changed));
            }
        }
        Some(out)
    };
    let left: BTreeSet<_> = sites(target, true)?.into_iter().filter(|(_, c)| *c).map(|(k, _)| k).collect();
    let right: BTreeSet<_> = sites(candidate, false)?.into_iter().map(|(k, _)| k).collect();
    Some(left.iter().any(|k| right.contains(k)))
}

fn post_copy(target: &[Code], candidate: &[Code]) -> Option<bool> {
    let sites = |code: &[Code], after: bool| -> Option<Vec<((String, String, i128, i128), bool)>> {
        let mut out = vec![];
        for (i, (flag, line)) in code.iter().enumerate() {
            let Some(m) = three(line) else { continue };
            if m.g(1) != "andi" || !matches!(m.g(4).as_str(), "0xffff" | "65535") {
                continue;
            }
            let region = if after {
                &code[i.saturating_sub(16)..i]
            } else {
                &code[(i + 1).min(code.len())..(i + 17).min(code.len())]
            };
            let copies: Vec<M> = region
                .iter()
                .filter_map(|(_, text)| memory(text).filter(|l| matches!(l.g(1).as_str(), "lw" | "sw")))
                .collect();
            for win in copies.windows(4) {
                let (a, b, c, d) = (&win[0], &win[1], &win[2], &win[3]);
                if a.g(1) == "lw" && b.g(1) == "lw" && c.g(1) == "sw" && d.g(1) == "sw"
                    && BTreeSet::from([a.g(2), b.g(2)]) == BTreeSet::from([c.g(2), d.g(2)])
                    && a.g(4) == b.g(4) && c.g(4) == d.g(4)
                    && (offset(a)? - offset(b)?).abs() == 4
                    && (offset(c)? - offset(d)?).abs() == 4
                {
                    out.push(((a.g(4), c.g(4), offset(a)?, offset(c)?), *flag));
                }
            }
        }
        Some(out)
    };
    let left: BTreeSet<_> = sites(target, true)?.into_iter().filter(|(_, c)| *c).map(|(k, _)| k).collect();
    let right: BTreeSet<_> = sites(candidate, false)?.into_iter().map(|(k, _)| k).collect();
    Some(left.iter().any(|k| right.contains(k)))
}

fn default_shift(rows: &[Row], asm: &str) -> Option<BTreeSet<i128>> {
    let (code, labels) = labelled(asm);
    let mut choices = BTreeSet::new();
    if rows.len() < 2 {
        return Some(choices);
    }
    for i in 0..rows.len() - 1 {
        let (_, first, second) = (&rows[i][0], &rows[i][1], &rows[i][2]);
        let Some(m) = fm(r"(?:j|b)\s+(\S+)", first) else { continue };
        if (!second.starts_with("j ") && !second.starts_with("b ")) || !labels.contains_key(&m.g(1)) {
            continue;
        }
        let (changed, delay, other) = (&rows[i + 1][0], &rows[i + 1][1], &rows[i + 1][2]);
        let Some(shift) = three(delay) else { continue };
        if changed == " " || shift.g(1) != "sll" || !is_num(&shift.g(4)) || other.starts_with("sll ") {
            continue;
        }
        let amount = int(&shift.g(4))?;
        if !(0 < amount && amount < 32) {
            continue;
        }
        let actual = (0..code.len().saturating_sub(1)).find(|&j| {
            format!("{} {}", code[j].0, code[j].1) == *first && format!("{} {}", code[j + 1].0, code[j + 1].1) == *delay
        });
        let Some(actual) = actual else { continue };
        let shift_a = shift.g(3);
        let mut has_zero = false;
        for pair in &code[actual.saturating_sub(4)..actual] {
            let joined = format!("{} {}", pair.0, pair.1);
            if value(&joined).ok()? == Some((shift_a.clone(), 0)) {
                has_zero = true;
                break;
            }
        }
        if !has_zero {
            continue;
        }
        if rows[..i].iter().chain(&rows[i + 2..]).any(|r| r[1] == *delay) {
            choices.insert(amount);
        }
    }
    Some(choices)
}

fn packed_word(target: &[Code], candidate: &[Code], big_endian: bool) -> Option<BTreeSet<(i128, i128)>> {
    let mut groups = vec![];
    for i in 0..target.len().saturating_sub(3) {
        let Some(a) = memory(&target[i].1) else { continue };
        let Some(b) = memory(&target[i + 1].1) else { continue };
        let Some(c) = memory(&target[i + 2].1) else { continue };
        let Some(d) = memory(&target[i + 3].1) else { continue };
        if (a.g(1).as_str(), b.g(1).as_str(), c.g(1).as_str(), d.g(1).as_str()) != ("lwl", "lwr", "swl", "swr") {
            continue;
        }
        let delta: i128 = if big_endian { 3 } else { -3 };
        let (oa, ob, oc, od) = (offset(&a)?, offset(&b)?, offset(&c)?, offset(&d)?);
        let regs: BTreeSet<String> = [a.g(2), b.g(2), c.g(2), d.g(2)].into_iter().collect();
        if regs.len() != 1 || a.g(4) != b.g(4) || c.g(4) != d.g(4)
            || ob - oa != delta || od - oc != delta
            || !target[i..i + 4].iter().any(|(f, _)| *f)
        {
            continue;
        }
        groups.push((a.g(4), oa.min(ob), c.g(4), oc.min(od)));
    }
    let mut result = BTreeSet::new();
    for (a, x, b, y) in &groups {
        if groups.iter().any(|g| g.0 == *a && g.2 == *b && ((g.1 == x - 4 && g.3 == y - 4) || (g.1 == x + 4 && g.3 == y + 4))) {
            continue;
        }
        for i in 0..candidate.len().saturating_sub(1) {
            let (Some(left), Some(right)) = (memory(&candidate[i].1), memory(&candidate[i + 1].1)) else { continue };
            if left.g(1) == "lw" && right.g(1) == "sw" && left.g(2) == right.g(2)
                && left.g(4) == *a && offset(&left)? == *x && right.g(4) == *b && offset(&right)? == *y
            {
                result.insert((*x, *y));
            }
        }
    }
    Some(result)
}

fn inline_order(rows: &[Row], asm: &str) -> Option<Vec<Vec<Option<i128>>>> {
    let (code, labels) = labelled(asm);
    let has_backedge = code.iter().enumerate().any(|(i, (op, args))| {
        branch_like(&format!("{op} ")) && labels.get(args.rsplit(',').next().unwrap_or("").trim()).copied().unwrap_or(i) < i
    });
    if !has_backedge || rows.iter().any(|r| r[1].starts_with("jal ") || r[1].starts_with("jalr ")) {
        return Some(vec![]);
    }
    let changes: Vec<usize> = rows.iter().enumerate().filter(|(_, r)| r[0] != " ").map(|(i, _)| i).collect();
    if changes.is_empty() || *changes.last().unwrap() > 18 {
        return Some(vec![]);
    }
    let stop = rows.iter().position(|r| memory(&r[1]).is_some()).unwrap_or(rows.len());
    if *changes.last().unwrap() >= stop {
        return Some(vec![]);
    }
    let preheader = |side: usize| -> Option<(Option<String>, Vec<Option<i128>>)> {
        let mut values = vec![];
        let mut addr = None;
        for row in &rows[..stop] {
            let text = &row[side];
            if fm(&format!(r"lui\s+{REG},\s*%hi\({SYMBOL}\)"), text).is_some() {
                continue;
            }
            if let Some(m) = fm(&format!(r"addiu\s+{REG},\s*{REG},\s*%lo\(({SYMBOL})\)"), text) {
                if addr.is_some() {
                    return Some((None, vec![]));
                }
                addr = Some(m.g(1));
                values.push(None);
            } else if let Some((_, lit)) = value(text).ok()? {
                values.push(Some(lit));
            } else if !text.is_empty() && text != "nop" {
                return Some((None, vec![]));
            }
        }
        Some((addr, values))
    };
    let (a, x) = preheader(1)?;
    let (b, y) = preheader(2)?;
    let sx: BTreeSet<Option<i128>> = x.iter().copied().collect();
    let sy: BTreeSet<Option<i128>> = y.iter().copied().collect();
    if a.is_some() && a == b && x.len() == 4 && x != y && sx.len() == 4 && sx == sy {
        return Some(vec![x]);
    }
    Some(vec![])
}

fn null_epilogue(rows: &[Row], asm: &str) -> Option<bool> {
    let (code, labels) = labelled(asm);
    for (i, row) in rows.iter().enumerate() {
        let (flag, left, right) = (&row[0], &row[1], &row[2]);
        if flag == " " || !left.starts_with("bnez ") || !right.starts_with("beql ") {
            continue;
        }
        let branch = left.rsplit(',').next().unwrap_or("").trim();
        let Some(&success) = labels.get(branch) else { continue };
        let Some(assembly_row) = code.iter().position(|(op, args)| format!("{op} {args}") == *left) else { continue };
        if !(assembly_row + 3 < success && success <= assembly_row + 8) {
            continue;
        }
        for j in (assembly_row + 2)..success.saturating_sub(1) {
            let (op, label) = &code[j];
            let Some(&exit_) = labels.get(label) else { continue };
            let delay = format!("{} {}", code[j + 1].0, code[j + 1].1);
            if !matches!(op.as_str(), "b" | "j") || exit_ <= success || !(i + 1 < rows.len())
                || value(&delay).ok()? != Some(("$v0".to_string(), 0))
            {
                continue;
            }
            let exit_slice = &code[exit_.min(code.len())..(exit_ + 7).min(code.len())];
            let mid_slice = &code[success.min(code.len())..exit_.min(code.len())];
            if exit_slice.iter().any(|(name, args)| name == "jr" && args == "$ra")
                && !mid_slice.iter().any(|(name, args)| transfer(&format!("{name} {args}")))
            {
                return Some(true);
            }
        }
    }
    Some(false)
}

fn indexed_load_order(rows: &[Row]) -> bool {
    let left: Vec<(usize, M)> = rows.iter().enumerate().filter(|(_, r)| r[0] != " ").filter_map(|(i, r)| memory(&r[1]).map(|m| (i, m))).collect();
    let right: Vec<(usize, M)> = rows.iter().enumerate().filter(|(_, r)| r[0] != " ").filter_map(|(i, r)| global(&r[2]).map(|m| (i, m))).collect();
    for (i, a) in &left {
        if a.g(1) != "lw" || a.g(4) == "$sp" {
            continue;
        }
        let (areg, abase) = (a.g(2), a.g(4));
        for (j, b) in &right {
            if areg != b.g(1) || abase != b.g(3) || i >= j {
                continue;
            }
            if rows[i + 1..*j].iter().any(|r| r[0] == " " && starts(r"(?:sll|addu|subu)\s", &r[1])) {
                return true;
            }
        }
    }
    false
}

fn call_repairs(method: &str, source: &str, name: &str, header: &str, extra: Option<Value>, out: &mut Vec<(String, Text)>) -> Option<()> {
    let mut args = vec![Value::str(source).to_wire(), Value::str(name).to_wire(), Value::str(header).to_wire()];
    if let Some(v) = extra {
        args.push(v.to_wire());
    }
    let answer = registry::call(&format!("target_memory_schedule_repairs.{method}"), &args).ok()?;
    for item in answer.items()? {
        match item.items() {
            Some([Value::Str(family), Value::Str(text)]) => out.push((family.clone(), cs(text))),
            _ => return None,
        }
    }
    Some(())
}

pub fn proposals(
    source: &str,
    name: &str,
    header: &str,
    toolchain: &str,
    rows: &[Row],
    target: &[Code],
    candidate: &[Code],
    asm: &str,
    big_endian: bool,
    flags: &[String],
) -> Option<Vec<(String, Text)>> {
    let mut out = vec![];
    if toolchain.starts_with("ido-5.3") {
        let chains = super::ido53_diff_witnesses::zero_chain(target, candidate)?;
        if !chains.is_empty() {
            let items: Vec<Value> = chains
                .iter()
                .map(|(a, b, c)| Some(Value::Tuple(vec![Value::Int(i64::try_from(*a).ok()?), Value::Int(i64::try_from(*b).ok()?), Value::Int(i64::try_from(*c).ok()?)])))
                .collect::<Option<_>>()?;
            call_repairs("zero_chain", source, name, header, Some(Value::List(items)), &mut out)?;
        }
        return Some(out);
    }
    let mr = middle_reload(rows, target, candidate)?;
    if !mr.is_empty() {
        out.extend(repairs::middle_reload(&cs(source), &cs(name), &cs(header), &mr)?);
    }
    let sm = stack_masks(target, candidate)?;
    let fl = float_loads(target, candidate)?;
    let ss = separate_stores(target, candidate)?;
    let pc = post_copy(target, candidate)?;
    let ds = default_shift(rows, asm)?;
    let pw = if flags.iter().any(|f| f == "-fstrict-aliasing") { BTreeSet::new() } else { packed_word(target, candidate, big_endian)? };
    let io = inline_order(rows, asm)?;
    let ne = null_epilogue(rows, asm)?;
    let ilo = toolchain.starts_with("gcc-2.7.2-kmc") && indexed_load_order(rows);
    let any_witness = !sm.is_empty() || fl || ss || pc || !ds.is_empty() || !pw.is_empty() || !io.is_empty() || ne || ilo;
    if any_witness {
        if !sm.is_empty() {
            let items: Vec<Value> = sm.iter().map(|v| i64::try_from(*v).ok().map(Value::Int)).collect::<Option<_>>()?;
            call_repairs("stack_mask", source, name, header, Some(Value::List(items)), &mut out)?;
        }
        if fl {
            call_repairs("float_loads", source, name, header, None, &mut out)?;
        }
        if ss {
            call_repairs("store_scopes", source, name, header, None, &mut out)?;
        }
        if pc {
            call_repairs("post_copy_narrow", source, name, header, None, &mut out)?;
        }
        if !ds.is_empty() {
            let items: Vec<Value> = ds.iter().map(|v| i64::try_from(*v).ok().map(Value::Int)).collect::<Option<_>>()?;
            call_repairs("default_scale", source, name, header, Some(Value::List(items)), &mut out)?;
        }
        if !pw.is_empty() {
            let items: Vec<Value> = pw
                .iter()
                .map(|(x, y)| Some(Value::Tuple(vec![Value::Int(i64::try_from(*x).ok()?), Value::Int(i64::try_from(*y).ok()?)])))
                .collect::<Option<_>>()?;
            call_repairs("packed_word", source, name, header, Some(Value::List(items)), &mut out)?;
        }
        if !io.is_empty() {
            out.extend(repairs::inline_invariants(&cs(source), &cs(name), &cs(header), &io)?);
        }
        if ne {
            call_repairs("null_epilogue", source, name, header, None, &mut out)?;
        }
        if ilo {
            call_repairs("indexed_load_before_arithmetic", source, name, header, None, &mut out)?;
        }
    }
    if toolchain.starts_with("gcc-2.7.2-kmc") {
        let crow: Vec<(Text, Text, Text)> = rows.iter().map(|r| (cs(&r[0]), cs(&r[1]), cs(&r[2]))).collect();
        out.extend(balanced_switch_tail::variants(&cs(source), &cs(name), &crow, &cs(header))?);
    }
    Some(out)
}
