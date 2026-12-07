//! `measured_mips_repairs.proposals`: source shapes selected from measured MIPS instruction differences
//! (`app/measured_mips_repairs.py`), ported to Rust for the KMC GCC diff-gated router.
use super::cs;
use super::diff_gated_repairs::floating_only;
use super::measured_arithmetic_repairs as arithmetic;
use super::measured_control_repairs as control;
use super::measured_storage_repairs as storage;
use super::mips_stack::Repair;
use super::target_edge_diff_repairs::{call, labelled, offset};
use super::target_schedule_diff_repairs::{
    add, branch_like, fm, int, is_num, memory, registers, sext16, starts, value, written, Code, Row, M, NUM, REG, SYMBOL,
};
use std::collections::{BTreeMap, BTreeSet};

type Text = Vec<char>;

fn transfer(line: &str) -> bool {
    starts(r"(?:b\w*|j\w*)\s", line)
}

pub(crate) fn move_insn(line: &str) -> Option<(String, String)> {
    let m = fm(&format!(r"(?:move\s+({REG}),\s*({REG})|addu\s+({REG}),\s*({REG}),\s*\$zero)"), line)?;
    if let Some(a) = m.opt(1) {
        Some((a, m.g(2)))
    } else {
        Some((m.g(3), m.g(4)))
    }
}

fn load_width(op: &str) -> Option<i128> {
    match op {
        "lb" | "lbu" => Some(1),
        "lh" | "lhu" => Some(2),
        "lw" | "lwc1" => Some(4),
        _ => None,
    }
}

fn re_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    for ch in s.chars() {
        if matches!(ch, '$' | '.' | '+' | '*' | '?' | '(' | ')' | '[' | ']' | '{' | '}' | '|' | '^' | '\\') {
            out.push('\\');
        }
        out.push(ch);
    }
    out
}

fn call_init(code: &[Code], before: bool) -> Option<Vec<(String, i128, String)>> {
    let mut out = vec![];
    for (i, (_, text)) in code.iter().enumerate() {
        let Some(c) = call(text) else { continue };
        let callee = c.g(1);
        if before {
            for (changed, line) in code[i.saturating_sub(8)..i].iter().rev() {
                if transfer(line) {
                    break;
                }
                if *changed {
                    if let Some((reg, imm)) = value(line).ok()? {
                        out.push((callee.clone(), imm, reg));
                    }
                }
            }
        } else {
            for (changed, line) in &code[(i + 2).min(code.len())..(i + 10).min(code.len())] {
                if transfer(line) {
                    break;
                }
                if *changed {
                    if let Some((reg, imm)) = value(line).ok()? {
                        out.push((callee.clone(), imm, reg));
                    }
                }
            }
        }
    }
    Some(out)
}

fn selectors(target: &[Code], candidate: &[Code]) -> Option<Vec<(Text, i128)>> {
    let target_after: BTreeSet<(String, i128)> = call_init(target, false)?.into_iter().map(|(c, v, _)| (c, v)).collect();
    let saves = |code: &[Code]| -> BTreeSet<String> {
        code.iter()
            .filter_map(|(_, line)| {
                memory(line)
                    .filter(|m| m.g(1) == "sw" && m.g(4) == "$sp" && fm(r"\$s[0-7]", &m.g(2)).is_some())
                    .map(|m| m.g(2))
            })
            .collect()
    };
    let removed: BTreeSet<String> = saves(candidate).difference(&saves(target)).cloned().collect();
    let found: BTreeSet<(Text, i128)> = call_init(candidate, true)?
        .into_iter()
        .filter(|(c, v, reg)| removed.contains(reg) && target_after.contains(&(c.clone(), *v)))
        .map(|(c, v, _)| (cs(&c), v))
        .collect();
    Some(found.into_iter().collect())
}

fn field_first(target: &[Code], candidate: &[Code]) -> Option<Vec<i128>> {
    if !candidate.iter().any(|(c, t)| *c && starts(r"(?:xor|sltu|sltiu|and|or)\s", t)) {
        return Some(vec![]);
    }
    let mut offsets: BTreeSet<i128> = BTreeSet::new();
    for (i, (changed, text)) in target.iter().enumerate() {
        let Some(load) = memory(text) else { continue };
        if load_width(&load.g(1)).is_none() || load.g(4) == "$sp" {
            continue;
        }
        let Some(branch) = ((i + 1)..(i + 5).min(target.len())).find(|&j| transfer(&target[j].1)) else { continue };
        let load_reg = load.g(2);
        if !branch_like(&target[branch].1) || !registers(&target[branch].1).contains(&load_reg) {
            continue;
        }
        let later = target[(branch + 2).min(target.len())..(branch + 8).min(target.len())]
            .iter()
            .find(|(_, line)| transfer(line));
        if let Some((lflag, ltext)) = later {
            if starts(r"b(?:eq|ne)l?\s", ltext) && !registers(ltext).contains(&load_reg) && (*changed || target[branch].0 || *lflag) {
                offsets.insert(offset(&load)?);
            }
        }
    }
    Some(offsets.into_iter().collect())
}

fn tail_bounds(target: &[Code], candidate: &[Code], asm: &str) -> Option<Vec<i128>> {
    let mut changed_terms: BTreeSet<(String, i128)> = BTreeSet::new();
    for (diff, text) in target {
        if *diff {
            if let Some(a) = add(text) {
                changed_terms.insert((a.g(1), sext16(&a.g(3))?));
            }
        }
    }
    let mut candidate_terms: BTreeSet<i128> = BTreeSet::new();
    for (diff, text) in candidate {
        if *diff {
            if let Some(a) = add(text) {
                candidate_terms.insert(sext16(&a.g(3))?);
            }
        }
    }
    let changed_moves: BTreeSet<(String, String)> = target.iter().filter(|(d, _)| *d).filter_map(|(_, t)| move_insn(t)).collect();
    let candidate_moves: Vec<(String, String)> = candidate.iter().filter(|(d, _)| *d).filter_map(|(_, t)| move_insn(t)).collect();
    if asm.is_empty() || (changed_terms.is_empty() && changed_moves.is_empty()) {
        return Some(vec![]);
    }
    let (instructions, labels) = labelled(asm);
    let code: Vec<String> = instructions.iter().map(|(op, args)| format!("{op} {args}")).collect();
    let mut result: BTreeSet<i128> = BTreeSet::new();
    for (i, (op, args)) in instructions.iter().enumerate() {
        if !branch_like(&format!("{op} ")) {
            continue;
        }
        let fields: Vec<&str> = args.split(',').map(str::trim).collect();
        let start = labels.get(*fields.last().unwrap_or(&"")).copied().unwrap_or(i);
        if start >= i {
            continue;
        }
        let mut tested: BTreeSet<String> = fields[..fields.len().saturating_sub(1)].iter().map(|s| s.to_string()).collect();
        if i > 0 {
            if let Some(cmp) = fm(&format!(r"sltu?\s+({REG}),\s*({REG}),\s*({REG})"), &code[i - 1]) {
                if tested.contains(&cmp.g(1)) {
                    tested.insert(cmp.g(2));
                    tested.insert(cmp.g(3));
                }
            }
        }
        for j in start.max(i.saturating_sub(4))..i {
            if let Some(a) = add(&code[j]) {
                if tested.contains(&a.g(1)) && a.g(1) != "$sp" && a.g(2) != "$sp" && a.g(3) != "$sp" {
                    let bound = sext16(&a.g(3))?;
                    if changed_terms.contains(&(a.g(1), bound)) && candidate_terms.contains(&bound) {
                        result.insert(bound);
                    }
                }
            }
        }
        for j in start.saturating_sub(10)..(start + 2).min(i) {
            let Some(mv) = move_insn(&code[j]) else { continue };
            if !changed_moves.contains(&mv) || !tested.contains(&mv.0) || !candidate_moves.iter().any(|(_, src)| src == &mv.1) {
                continue;
            }
            if code[j + 1..i].iter().any(|text| written(text).as_deref() == Some(mv.0.as_str())) {
                continue;
            }
            for prior in code[j.saturating_sub(18)..j].iter().rev() {
                if written(prior).as_deref() != Some(mv.1.as_str()) {
                    continue;
                }
                if let Some(a) = add(prior) {
                    if a.g(1) != "$sp" && a.g(2) != "$sp" && a.g(3) != "$sp" {
                        result.insert(sext16(&a.g(3))?);
                    }
                }
                break;
            }
        }
    }
    Some(result.into_iter().collect())
}

fn scaled_stores(code: &[Code], early: bool) -> Option<BTreeSet<(i128, String, i128)>> {
    let mut out = BTreeSet::new();
    for (i, (shift_diff, shift)) in code.iter().enumerate() {
        let Some(m) = fm(&format!(r"sll\s+({REG}),\s*{REG},\s*({NUM})"), shift) else { continue };
        let sh = int(&m.g(2))?;
        if !(1 <= sh && sh <= 5) {
            continue;
        }
        let m1 = m.g(1);
        let window = &code[(i + 1).min(code.len())..(i + 6).min(code.len())];
        let adds: Vec<(usize, &str)> = window
            .iter()
            .enumerate()
            .filter(|(_, (_, line))| (line.starts_with("addu ") || line.starts_with("daddu ")) && registers(line).iter().skip(1).any(|r| r == &m1))
            .map(|(j, (_, line))| (j, line.as_str()))
            .collect();
        let Some(&(j, line)) = adds.first() else { continue };
        let dest = registers(line)[0].clone();
        let store: Option<M> = if early {
            window[j + 1..].iter().find_map(|(_, text)| memory(text).filter(|mm| matches!(mm.g(1).as_str(), "sb" | "sh" | "sw")))
        } else {
            code[i.saturating_sub(4)..i].iter().rev().find_map(|(_, text)| memory(text).filter(|mm| matches!(mm.g(1).as_str(), "sb" | "sh" | "sw")))
        };
        let read: Option<M> = window[j + 1..].iter().find_map(|(_, text)| memory(text).filter(|mm| mm.g(1) == "lw" && mm.g(4) == dest));
        if let (Some(st), Some(_)) = (store, read) {
            if (*shift_diff || window.iter().any(|(f, _)| *f)) && st.g(4) != dest {
                out.insert((1i128 << sh, st.g(1), offset(&st)?));
            }
        }
    }
    Some(out)
}

fn guard_globals(target: &[Code], candidate: &[Code]) -> Option<Vec<Text>> {
    let mut result: BTreeSet<Text> = BTreeSet::new();
    for (i, (changed, line)) in target.iter().enumerate() {
        let Some(high) = fm(&format!(r"lui\s+({REG}),\s*%hi\(({SYMBOL})\)"), line) else { continue };
        let symbol = high.g(2);
        let low_pat = format!(r"addiu\s+({REG}),\s*{},\s*%lo\({symbol}\)", re_escape(&high.g(1)));
        for j in (i + 1)..(i + 5).min(target.len()) {
            let Some(low) = fm(&low_pat, &target[j].1) else { continue };
            let low_reg = low.g(1);
            let mut load_pos = None;
            for k in (j + 1)..(j + 6).min(target.len()) {
                if let Some(load) = memory(&target[k].1) {
                    if load.g(1) == "lw" && load.g(4) == low_reg && offset(&load)? == 0 {
                        load_pos = Some((k, load.g(2)));
                        break;
                    }
                }
            }
            let Some((load_pos, reg)) = load_pos else { continue };
            let mut compares: BTreeSet<String> = [reg].into();
            let mut tested = false;
            let lo_needle = format!("%lo({symbol})");
            for k in (load_pos + 1)..(load_pos + 8).min(target.len().saturating_sub(1)) {
                let (flag, branch) = &target[k];
                let store = memory(&target[k + 1].1);
                let operands = registers(branch);
                if branch_like(branch) && operands.iter().any(|r| compares.contains(r)) {
                    tested = true;
                }
                if starts(r"b(?:eq|ne)(?:z)?l\s", branch) && tested {
                    if let Some(st) = &store {
                        if st.g(1) == "sw" && st.g(4) == low_reg && offset(st)? == 0
                            && (*changed || *flag || target[j].0 || target[k + 1].0)
                        {
                            let direct: Vec<&str> = candidate.iter().filter(|(_, t)| t.contains(&lo_needle)).map(|(_, t)| t.as_str()).collect();
                            if direct.iter().any(|t| t.starts_with("lw "))
                                && direct.iter().any(|t| t.starts_with("sw "))
                                && candidate.iter().any(|(diff, t)| *diff && t.contains(&lo_needle))
                            {
                                result.insert(cs(&symbol));
                            }
                        }
                    }
                }
                if written(branch).as_deref() == Some(low_reg.as_str()) || starts(r"j\w*\s", branch) {
                    break;
                }
                if (branch.starts_with("slt ") || branch.starts_with("sltu ")) && operands.iter().skip(1).any(|r| compares.contains(r)) {
                    compares.insert(operands[0].clone());
                }
            }
        }
    }
    Some(result.into_iter().collect())
}

fn copy_order(code: &[Code], early: bool) -> Option<BTreeSet<i128>> {
    let mut out = BTreeSet::new();
    for (i, (changed, line)) in code.iter().enumerate() {
        let Some(tail) = memory(line) else { continue };
        if tail.g(1) != "swc1" || tail.g(4) == "$sp" {
            continue;
        }
        let off = offset(&tail)?;
        let tail_base = tail.g(4);
        let region = if early {
            &code[(i + 1).min(code.len())..(i + 8).min(code.len())]
        } else {
            &code[i.saturating_sub(7)..i]
        };
        let mut words = vec![];
        for (_, text) in region {
            if let Some(m) = memory(text) {
                if m.g(1) == "sw" && m.g(4) == tail_base {
                    words.push(offset(&m)?);
                }
            }
        }
        if !*changed && !region.iter().any(|(f, _)| *f) {
            continue;
        }
        if words.windows(3).any(|b| b[1] == b[0] + 4 && b[2] == b[0] + 8 && 12 <= off - b[0] && off - b[0] <= 24) {
            out.insert(off);
        }
    }
    Some(out)
}

fn changed_stack_offsets(rows: &[Row]) -> Option<BTreeSet<i128>> {
    let mut out = BTreeSet::new();
    for row in rows {
        let (changed, left, right) = (&row[0], &row[1], &row[2]);
        if changed == " " {
            continue;
        }
        if let (Some(a), Some(b)) = (memory(left), memory(right)) {
            if a.g(1) == b.g(1) && a.g(4) == "$sp" && b.g(4) == "$sp" {
                if fm(r"\$(?:ra|gp|fp|s[0-7])", &a.g(2)).is_some() || fm(r"\$(?:ra|gp|fp|s[0-7])", &b.g(2)).is_some() {
                    continue;
                }
                let (t, c) = (offset(&a)?, offset(&b)?);
                if t != c {
                    out.insert(t);
                }
            }
        }
        if let (Some(a), Some(b)) = (add(left), add(right)) {
            if a.g(2) == "$sp" && b.g(2) == "$sp" && a.g(1) == b.g(1) && a.g(1) != "$sp" && a.g(3) != b.g(3) {
                out.insert(sext16(&a.g(3))?);
            }
        }
    }
    Some(out)
}

fn stack_slots(code: &[Code]) -> Option<Vec<i128>> {
    let mut slots: BTreeSet<i128> = BTreeSet::new();
    for (_, text) in code {
        if let Some(access) = memory(text) {
            if access.g(4) == "$sp" && !matches!(access.g(2).as_str(), "$ra" | "$gp" | "$fp") {
                slots.insert(offset(&access)?);
            }
        } else if let Some(a) = add(text) {
            if a.g(1) != "$sp" && a.g(2) == "$sp" {
                slots.insert(int(&a.g(3))?);
            }
        }
    }
    Some(slots.into_iter().collect())
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Root {
    Reg(String),
    Def(String, usize),
}

pub(crate) type IndexedKey = (Root, i128);

pub(crate) fn indexed_fields(
    code: &[Code],
    width_of: impl Fn(&str) -> Option<i128>,
) -> Option<(BTreeMap<IndexedKey, BTreeMap<String, i128>>, BTreeSet<IndexedKey>)> {
    let mut groups: BTreeMap<IndexedKey, BTreeMap<String, i128>> = BTreeMap::new();
    let mut changed: BTreeSet<IndexedKey> = BTreeSet::new();
    let mut high: BTreeMap<String, String> = BTreeMap::new();
    let mut linear: BTreeMap<String, (Root, i128)> = BTreeMap::new();
    let mut indexed: BTreeMap<String, (String, Root, i128)> = BTreeMap::new();
    for (position, (diff, text)) in code.iter().enumerate() {
        let (op, rest) = text.split_once(' ').unwrap_or((text.as_str(), ""));
        let args: Vec<&str> = rest.split(',').map(str::trim).collect();
        let dst = args[0];
        if op == "jal" || op == "jalr" {
            high.retain(|r, _| fm(r"\$s[0-7]", r).is_some());
            linear.retain(|r, _| fm(r"\$s[0-7]", r).is_some());
            indexed.retain(|r, _| fm(r"\$s[0-7]", r).is_some());
            continue;
        }
        if transfer(text) {
            high.clear();
            linear.clear();
            indexed.clear();
            continue;
        }
        if let Some(m) = fm(&format!(r"({REG}),\s*%lo\(({SYMBOL})\)\(({REG})\)"), rest) {
            if let (Some(w), Some(addr)) = (width_of(op), indexed.get(&m.g(3))) {
                if addr.0 == m.g(2) {
                    let key = (addr.1.clone(), addr.2);
                    groups.entry(key.clone()).or_default().insert(m.g(2), w);
                    if *diff {
                        changed.insert(key);
                    }
                }
            }
        }
        if fm(REG, dst).is_none() || matches!(op, "sb" | "sh" | "sw" | "swc1" | "mult" | "multu" | "div" | "divu") {
            continue;
        }
        let mut added_high: Option<String> = None;
        let mut added_linear: Option<(Root, i128)> = None;
        let mut added_indexed: Option<(String, Root, i128)> = None;
        if op == "lui" {
            if let Some(m) = fm(&format!(r"{REG},\s*%hi\(({SYMBOL})\)"), rest) {
                added_high = Some(m.g(1));
            }
        } else if op == "sll" && args.len() == 3 && is_num(args[2]) {
            let sh = int(args[2])?;
            if 1 <= sh && sh <= 5 {
                let (root, factor) = linear.get(args[1]).cloned().unwrap_or_else(|| (Root::Reg(args[1].to_string()), 1));
                added_linear = Some((root, factor << sh));
            }
        } else if (op == "addu" || op == "subu") && args.len() == 3 {
            let (left, right) = (args[1], args[2]);
            let a = linear.get(left).cloned().unwrap_or_else(|| (Root::Reg(left.to_string()), 1));
            let b = linear.get(right).cloned().unwrap_or_else(|| (Root::Reg(right.to_string()), 1));
            if op == "addu" && high.contains_key(left) && 4 <= b.1 && b.1 <= 128 {
                added_indexed = Some((high[left].clone(), b.0, b.1));
            } else if op == "addu" && high.contains_key(right) && 4 <= a.1 && a.1 <= 128 {
                added_indexed = Some((high[right].clone(), a.0, a.1));
            } else if a.0 == b.0 {
                added_linear = Some((a.0, if op == "addu" { a.1 + b.1 } else { a.1 - b.1 }));
            }
        }
        let any_added = added_high.is_some() || added_linear.is_some() || added_indexed.is_some();
        high.remove(dst);
        linear.remove(dst);
        indexed.remove(dst);
        if let Some(v) = added_high {
            high.insert(dst.to_string(), v);
        }
        if let Some(v) = added_linear {
            linear.insert(dst.to_string(), v);
        }
        if let Some(v) = added_indexed {
            indexed.insert(dst.to_string(), v);
        }
        if !any_added {
            linear.insert(dst.to_string(), (Root::Def(dst.to_string(), position), 1));
        }
    }
    Some((groups, changed))
}

fn relocated_views(code: &[Code], other: &[Code]) -> Option<Vec<(i128, Vec<(Text, i128)>)>> {
    let (groups, changed) = indexed_fields(code, load_width)?;
    let (cand, _) = indexed_fields(other, load_width)?;
    let mut out = vec![];
    for (key, widths) in &groups {
        if !changed.contains(key) || widths.len() < 2 {
            continue;
        }
        let covered = cand.iter().any(|(other_key, other_widths)| {
            other_key.1 == key.1 && widths.iter().all(|(k, v)| other_widths.get(k) == Some(v))
        });
        if !covered {
            let pairs: Vec<(Text, i128)> = widths.iter().map(|(k, v)| (cs(k), *v)).collect();
            out.push((key.1, pairs));
        }
    }
    Some(out)
}

fn halfword_masks(target: &[Code], candidate: &[Code]) -> Option<Vec<i128>> {
    if !target.iter().any(|(f, l)| *f && starts(r"(?:lh|andi)\s", l)) {
        return Some(vec![]);
    }
    if !candidate.iter().any(|(f, l)| *f && starts(r"(?:lhu|and|andi|lui|addiu)\s", l)) {
        return Some(vec![]);
    }
    let mut masks: BTreeSet<i128> = BTreeSet::new();
    for (i, (_, text)) in target.iter().enumerate() {
        if !text.starts_with("lh ") {
            continue;
        }
        let regs = registers(text);
        let Some(reg) = regs.first() else { continue };
        let mask_pat = format!(r"andi\s+({REG}),\s*{},\s*({NUM})", re_escape(reg));
        for (off, (changed, line)) in target[(i + 1).min(target.len())..(i + 19).min(target.len())].iter().enumerate() {
            let j = i + 1 + off;
            let Some(m) = fm(&mask_pat, line) else { continue };
            let val = int(&m.g(2))?;
            if !*changed || !(0x8000 <= val && val <= 0xffff) {
                continue;
            }
            let mut carried: BTreeSet<String> = [m.g(1)].into();
            for (_, use_line) in &target[(j + 1).min(target.len())..(j + 6).min(target.len())] {
                let uregs = registers(use_line);
                if use_line.starts_with("sh ") && uregs.first().is_some_and(|r| carried.contains(r)) {
                    masks.insert(val);
                    break;
                }
                if (use_line.starts_with("addu ") || use_line.starts_with("or ")) && uregs.iter().skip(1).any(|r| carried.contains(r)) {
                    carried.insert(uregs[0].clone());
                }
            }
        }
    }
    Some(masks.into_iter().collect())
}

pub fn proposals(
    source: &str,
    name: &str,
    header: &str,
    rows: &[Row],
    asm: &str,
    target: &[Code],
    candidate: &[Code],
    frame: Option<&Repair>,
) -> Option<Vec<(String, Text)>> {
    let (src, nm, hdr) = (cs(source), cs(name), cs(header));
    let mut out = vec![];
    let sites = selectors(target, candidate)?;
    if !sites.is_empty() {
        for (f, t) in control::selector_after_call(&src, &nm, &hdr, &sites)? {
            out.push((f.into_iter().collect(), t));
        }
    }
    let fields = field_first(target, candidate)?;
    if !fields.is_empty() {
        for (f, t) in control::field_first(&src, &nm, &hdr, &fields)? {
            out.push((f.into_iter().collect(), t));
        }
    }
    let bounds = tail_bounds(target, candidate, asm)?;
    if !bounds.is_empty() {
        for (f, t) in control::loop_tail_bound(&src, &nm, &hdr, &bounds)? {
            out.push((f.into_iter().collect(), t));
        }
    }
    let st_t = scaled_stores(target, false)?;
    let st_c = scaled_stores(candidate, true)?;
    let scales: Vec<i128> = st_t.intersection(&st_c).map(|(s, _, _)| *s).collect::<BTreeSet<_>>().into_iter().collect();
    if !scales.is_empty() {
        for (f, t) in storage::delayed_pointer(&src, &nm, &hdr, &scales)? {
            out.push((f.to_string(), t));
        }
    }
    let globals = guard_globals(target, candidate)?;
    if !globals.is_empty() {
        for (f, t) in storage::guarded_global_address(&src, &nm, &hdr, &globals)? {
            out.push((f.to_string(), t));
        }
    }
    let co_t = copy_order(target, false)?;
    let co_c = copy_order(candidate, true)?;
    let offsets: Vec<i128> = co_t.intersection(&co_c).copied().collect();
    if !offsets.is_empty() {
        for (f, t) in storage::post_copy_store(&src, &nm, &hdr, &offsets)? {
            out.push((f.to_string(), t));
        }
    }
    let mut moved: BTreeSet<i128> = BTreeSet::new();
    if let Some(f) = frame {
        for slot in &f.layout.local_operands {
            if slot.delta != 0 {
                moved.insert(slot.target);
            }
        }
    }
    moved.extend(changed_stack_offsets(rows)?);
    if moved.len() >= 2 {
        let slots = stack_slots(target)?;
        let moved_vec: Vec<i128> = moved.into_iter().collect();
        for (f, t) in storage::stack_array_record(&src, &nm, &hdr, &slots, &moved_vec)? {
            out.push((f.to_string(), t));
        }
    }
    let views = relocated_views(target, candidate)?;
    if !views.is_empty() {
        for (f, t) in storage::strided_fields(&src, &nm, &hdr, &views, 2)? {
            out.push((f.to_string(), t));
        }
    }
    let masks = halfword_masks(target, candidate)?;
    if !masks.is_empty() {
        out.extend(arithmetic::halfword_use(&src, &nm, &hdr, &masks)?);
    }
    if floating_only(rows).ok()?
        && target.iter().any(|(_, t)| call(t).is_some())
        && target
            .iter()
            .any(|(c, t)| *c && (t.starts_with("mul.d ") || t.starts_with("mul.s ") || t.starts_with("div.d ") || t.starts_with("div.s ")))
    {
        out.extend(arithmetic::reused_float(&src, &nm, &hdr));
    }
    Some(out)
}
