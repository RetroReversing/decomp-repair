//! `target_inline_storage_diff_repairs.proposals`: measured KMC inline and storage witnesses
//! (`app/target_inline_storage_diff_repairs.py`), ported to Rust for the KMC GCC diff-gated router.
use super::cs;
use super::helpers::rx;
use super::target_conversion_order_repairs::context;
use super::target_edge_diff_repairs::{call, labelled, offset};
use super::target_inline_storage_repairs as repairs;
use super::target_schedule_diff_repairs::{
    branch, branch_like, fm, int, is_num, memory, registers, starts, three, value, written, Code, Row, M, NUM, REG, SYMBOL,
};
use std::collections::{BTreeMap, BTreeSet};

type Text = Vec<char>;

const SAVED_FLOAT: &str = r"\$(?:f(?:2[0-9]|3[01])|fs\d+)";

fn move_insn(line: &str) -> Option<M> {
    fm(&format!(r"move\s+({REG}),\s*({REG})"), line)
}

fn half_shift(line: &str) -> Option<M> {
    fm(&format!(r"(sll|sra)\s+({REG}),\s*({REG}),\s*(?:16|0x10)"), line)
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

fn short_return(target: &[Code], candidate: &[Code], asm: &str) -> Option<bool> {
    if asm.is_empty() {
        return Some(false);
    }
    let (code, labels) = labelled(asm);
    for i in 0..target.len().saturating_sub(1) {
        let (Some(left), Some(right)) = (half_shift(&target[i].1), half_shift(&target[i + 1].1)) else { continue };
        if left.g(1) != "sll" || right.g(1) != "sra" || left.g(2) != right.g(3) {
            continue;
        }
        let target_reg = left.g(3);
        let mut has_zero = false;
        for (_, text) in &target[i.saturating_sub(18)..i] {
            if value(text).ok()? == Some((target_reg.clone(), 0)) {
                has_zero = true;
                break;
            }
        }
        if !has_zero {
            continue;
        }
        let mut joins: BTreeMap<String, usize> = BTreeMap::new();
        for j in 0..code.len().saturating_sub(1) {
            let (op, args) = &code[j];
            let label = args.rsplit(',').next().unwrap_or("").trim();
            let Some(&dest) = labels.get(label) else { continue };
            let next_line = format!("{} {}", code[j + 1].0, code[j + 1].1);
            let Some(copy) = move_insn(&next_line) else { continue };
            if branch_like(&format!("{op} ")) && copy.g(2) == target_reg
                && code[dest.min(code.len())..(dest + 5).min(code.len())].iter().any(|(m, _)| m == "sll" || m == "sra")
            {
                *joins.entry(label.to_string()).or_insert(0) += 1;
            }
        }
        if joins.values().any(|&c| c >= 2) {
            let mut cand_zeros = 0usize;
            for (flag, text) in candidate {
                if *flag && value(text).ok()?.is_some_and(|(_, v)| v == 0) {
                    cand_zeros += 1;
                }
            }
            if cand_zeros >= 2 {
                return Some(true);
            }
        }
    }
    Some(false)
}

fn byte_address(rows: &[Row]) -> bool {
    let changed: Vec<(usize, &str, &str)> = rows
        .iter()
        .enumerate()
        .filter(|(_, r)| r[0] != " ")
        .map(|(i, r)| (i, r[1].as_str(), r[2].as_str()))
        .collect();
    if changed.len() != 1 {
        return false;
    }
    let (i, left, right) = changed[0];
    let (Some(a), Some(b)) = (three(left), three(right)) else { return false };
    if a.g(1) != b.g(1) || a.g(1) != "addu" || a.g(2) != b.g(2)
        || (a.g(3), a.g(4)) != (b.g(4), b.g(3)) || a.g(3) == a.g(4)
    {
        return false;
    }
    let dst = a.g(2);
    let (aa, ab) = (a.g(3), a.g(4));
    rows[(i + 1).min(rows.len())..(i + 4).min(rows.len())]
        .iter()
        .any(|r| memory(&r[1]).is_some_and(|m| matches!(m.g(1).as_str(), "lb" | "lbu") && m.g(4) == dst))
        && rows[i.saturating_sub(6)..i]
            .iter()
            .any(|r| three(&r[1]).is_some_and(|m| matches!(m.g(1).as_str(), "sll" | "addu") && (m.g(2) == aa || m.g(2) == ab)))
}

fn float_reuse(rows: &[Row], target: &[Code], candidate: &[Code]) -> BTreeSet<Text> {
    let changed: Vec<(&str, &str)> = rows.iter().filter(|r| r[0] != " ").map(|r| (r[1].as_str(), r[2].as_str())).collect();
    if changed.is_empty()
        || changed.iter().any(|(a, b)| {
            a.is_empty()
                || b.is_empty()
                || sub_reg_underscore(a) != sub_reg_underscore(b)
                || registers(a)
                    .into_iter()
                    .zip(registers(b))
                    .any(|(x, y)| x != y && (fm(SAVED_FLOAT, &x).is_none() || fm(SAVED_FLOAT, &y).is_none()))
        })
    {
        return BTreeSet::new();
    }
    let live = |code: &[Code]| -> Vec<(String, BTreeSet<String>)> {
        let mut out = vec![];
        for (i, (_, line)) in code.iter().enumerate() {
            let Some(callee) = call(line) else { continue };
            let mut before = BTreeSet::new();
            for (_, op) in &code[i.saturating_sub(10)..i] {
                if op.starts_with("lwc1 ") || op.starts_with("mov.s ") || op.starts_with("add.s ")
                    || op.starts_with("mul.s ") || op.starts_with("sub.s ")
                {
                    let regs = registers(op);
                    if let Some(r) = regs.first() {
                        if fm(SAVED_FLOAT, r).is_some() {
                            before.insert(r.clone());
                        }
                    }
                }
            }
            let mut after = BTreeSet::new();
            for (_, op) in &code[(i + 2).min(code.len())..(i + 14).min(code.len())] {
                if op.starts_with("mov.s ") || op.starts_with("add.s ") || op.starts_with("mul.s ")
                    || op.starts_with("sub.s ") || op.starts_with("c.")
                {
                    let skip = if op.starts_with("c.") { 0 } else { 1 };
                    for r in registers(op).into_iter().skip(skip) {
                        after.insert(r);
                    }
                }
            }
            let shared: BTreeSet<String> = before.intersection(&after).cloned().collect();
            out.push((callee.g(1), shared));
        }
        out
    };
    let mut peers: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for (name, regs) in live(candidate) {
        peers.entry(name).or_default().extend(regs);
    }
    live(target)
        .into_iter()
        .filter(|(name, regs)| !regs.is_empty() && peers.get(name).is_some_and(|p| !p.is_empty() && p != regs))
        .map(|(name, _)| cs(&name))
        .collect()
}

fn unsigned_entry(rows: &[Row]) -> bool {
    if rows.len() < 2 {
        return false;
    }
    for i in 0..rows.len() - 1 {
        let (Some(a), Some(b)) = (memory(&rows[i][1]), memory(&rows[i][2])) else { continue };
        if a.g(1) != "lbu" || !matches!(b.g(1).as_str(), "lbu" | "lb")
            || a.opt(3) != b.opt(3) || a.g(4) != b.g(4)
        {
            continue;
        }
        let (flag, x, y) = (&rows[i + 1][0], &rows[i + 1][1], &rows[i + 1][2]);
        if flag != " "
            && x.starts_with("blez ")
            && registers(x).contains(&a.g(2))
            && (y.starts_with("beqz ") || y.starts_with("beql ") || y.starts_with("blez "))
            && registers(y).contains(&b.g(2))
            && x.rsplit(',').next().unwrap_or("").trim() == y.rsplit(',').next().unwrap_or("").trim()
            && rows[(i + 2).min(rows.len())..(i + 17).min(rows.len())].iter().any(|r| r[1].starts_with("addiu "))
        {
            return true;
        }
    }
    false
}

fn coordinates(target: &[Code], candidate: &[Code]) -> bool {
    let sites = |code: &[Code], grouped: bool| -> Vec<(Vec<(String, usize)>, bool)> {
        let ops: Vec<(bool, &str)> = code
            .iter()
            .filter(|(_, line)| line.starts_with("lwc1 ") || line.starts_with("sub.s "))
            .map(|(f, l)| (*f, l.as_str()))
            .collect();
        let recipe = ["lwc1", "lwc1", "sub.s", "lwc1", "lwc1", "sub.s", "lwc1", "lwc1", "sub.s"];
        let mut out = vec![];
        for win in ops.windows(9) {
            let kinds: Vec<&str> = win.iter().map(|(_, op)| op.split_once(' ').map_or(*op, |(k, _)| k)).collect();
            let same_order = kinds == recipe;
            if same_order != grouped {
                continue;
            }
            let lwc_count = kinds.iter().filter(|&&k| k == "lwc1").count();
            let sub_count = kinds.iter().filter(|&&k| k == "sub.s").count();
            if lwc_count != 6 || sub_count != 3 {
                continue;
            }
            if grouped {
                let ok = [0, 3, 6].into_iter().all(|j| {
                    let sub_regs: BTreeSet<String> = registers(win[j + 2].1).into_iter().skip(1).collect();
                    let r0 = registers(win[j].1);
                    let r1 = registers(win[j + 1].1);
                    r0.first().zip(r1.first()).is_some_and(|(a, b)| sub_regs == BTreeSet::from([a.clone(), b.clone()]))
                });
                if !ok {
                    continue;
                }
            }
            let mut loads: BTreeMap<String, usize> = BTreeMap::new();
            for (_, op) in win {
                if op.starts_with("lwc1 ") {
                    if let Some((_, rest)) = op.split_once(',') {
                        *loads.entry(rest.trim().to_string()).or_insert(0) += 1;
                    }
                }
            }
            out.push((loads.into_iter().collect(), win.iter().any(|(f, _)| *f)));
        }
        out
    };
    let others: BTreeSet<Vec<(String, usize)>> = sites(candidate, false).into_iter().map(|(s, _)| s).collect();
    sites(target, true).into_iter().any(|(s, changed)| changed && others.contains(&s))
}

fn volatile_pointers(target: &[Code], candidate: &[Code]) -> BTreeSet<Text> {
    let mut direct: BTreeMap<String, usize> = BTreeMap::new();
    let mut indirect: BTreeMap<String, usize> = BTreeMap::new();
    let mut changed: BTreeSet<String> = BTreeSet::new();
    for (flag, line) in target {
        if let Some(m) = fm(&format!(r"lw\s+{REG},\s*%lo\(({SYMBOL})\)\({REG}\)"), line) {
            let sym = m.g(1);
            *direct.entry(sym.clone()).or_insert(0) += 1;
            if *flag {
                changed.insert(sym);
            }
        }
    }
    let mut addresses: BTreeMap<String, (String, bool)> = BTreeMap::new();
    for (flag, line) in candidate {
        if transfer(line) {
            addresses.clear();
        } else if let Some(m) = fm(&format!(r"addiu\s+({REG}),\s*{REG},\s*%lo\(({SYMBOL})\)"), line) {
            addresses.insert(m.g(1), (m.g(2), *flag));
        } else {
            if let Some(load) = memory(line) {
                if load.g(1) == "lw" && matches!(load.opt(3).as_deref(), None | Some("0") | Some("0x0")) {
                    if let Some((symbol, relocated)) = addresses.get(&load.g(4)) {
                        *indirect.entry(symbol.clone()).or_insert(0) += 1;
                        if *flag || *relocated {
                            changed.insert(symbol.clone());
                        }
                    }
                }
            }
            if let Some(w) = written(line) {
                addresses.remove(&w);
            }
        }
    }
    direct
        .into_iter()
        .filter(|(s, n)| *n >= 2 && indirect.get(s).copied().unwrap_or(0) == *n && changed.contains(s))
        .map(|(s, _)| cs(&s))
        .collect()
}

fn narrow_calls(target: &[Code], candidate: &[Code]) -> Option<BTreeMap<i128, BTreeSet<(Text, i128)>>> {
    let mut out: BTreeMap<i128, BTreeSet<(Text, i128)>> = BTreeMap::new();
    let mut candidate_calls: BTreeMap<String, usize> = BTreeMap::new();
    for (_, line) in candidate {
        if let Some(m) = call(line) {
            *candidate_calls.entry(m.g(1)).or_insert(0) += 1;
        }
    }
    let has_branch_diff = target.iter().any(|(f, l)| *f && branch_like(l));
    for (width, mask) in [(8i128, 255i128), (16, 65535)] {
        let mut calls: BTreeMap<(String, i128), usize> = BTreeMap::new();
        let mut disturbed = false;
        for (i, (_, line)) in target.iter().enumerate() {
            let Some(c) = call(line) else { continue };
            for (flag, text) in &target[i.saturating_sub(4)..(i + 2).min(target.len())] {
                let Some(m) = three(text) else { continue };
                if m.g(1) == "andi" && fm(r"\$a[0-3]", &m.g(2)).is_some() && is_num(&m.g(4)) && int(&m.g(4))? == mask {
                    let arg_idx = m.g(2).chars().last().unwrap().to_digit(10).unwrap() as i128;
                    *calls.entry((c.g(1), arg_idx)).or_insert(0) += 1;
                    disturbed |= *flag;
                    break;
                }
            }
        }
        if disturbed && has_branch_diff {
            let matched: BTreeSet<(Text, i128)> = calls
                .into_iter()
                .filter(|((name, _), count)| *count >= 2 && candidate_calls.get(name).copied().unwrap_or(0) == *count)
                .map(|((name, idx), _)| (cs(&name), idx))
                .collect();
            if !matched.is_empty() {
                out.insert(width, matched);
            }
        }
    }
    Some(out)
}

fn noop_cases(rows: &[Row], asm: &str) -> Option<BTreeSet<i128>> {
    let (code, labels) = labelled(asm);
    let changed: BTreeSet<&str> = rows.iter().filter(|r| r[0] != " ").map(|r| r[1].as_str()).collect();
    let destination = |start: usize, register: &str, selector: i128, limit: usize| -> Result<Option<usize>, ()> {
        let mut values: BTreeMap<String, i128> = BTreeMap::from([("$zero".to_string(), 0), (register.to_string(), selector)]);
        let mut pc = start;
        let mut visited: BTreeSet<usize> = BTreeSet::new();
        while start <= pc && pc < limit && !visited.contains(&pc) {
            visited.insert(pc);
            let (op, args) = &code[pc];
            let text = format!("{op} {args}");
            if matches!(op.as_str(), "j" | "b" | "beq" | "beqz" | "bne" | "bnez") {
                let (br, operands) = branch(&text);
                let Some(&dest_val) = operands.last().and_then(|l| labels.get(l)) else { return Ok(None) };
                if pc + 1 >= code.len() || code[pc + 1].0 != "nop" {
                    return Ok(None);
                }
                let mut dest = dest_val;
                if br == "beq" || br == "bne" {
                    if operands.len() != 3 || !values.contains_key(&operands[0]) || !values.contains_key(&operands[1]) {
                        return Ok(None);
                    }
                    let equal = values[&operands[0]] == values[&operands[1]];
                    if equal != (br == "beq") {
                        dest = pc + 2;
                    }
                }
                pc = dest;
                continue;
            }
            if let Some((reg, val)) = value(&text)? {
                values.insert(reg, val);
            } else if matches!(op.as_str(), "slti" | "sltiu") {
                if let Some(cmp) = three(&text) {
                    if let Some(&lhs) = values.get(&cmp.g(3)) {
                        if is_num(&cmp.g(4)) {
                            let rhs = int(&cmp.g(4)).ok_or(())?;
                            values.insert(cmp.g(2), i128::from(lhs < rhs));
                            pc += 1;
                            continue;
                        }
                    }
                }
                return Ok(Some(pc));
            } else if op != "nop" {
                return Ok(Some(pc));
            }
            pc += 1;
        }
        Ok(None)
    };
    let mut result = BTreeSet::new();
    for i in 0..code.len().saturating_sub(1) {
        let (op, args) = &code[i];
        let text = format!("{op} {args}");
        if !matches!(op.as_str(), "slti" | "sltiu") || !changed.contains(text.as_str()) {
            continue;
        }
        let Some(cmp) = three(&text) else { continue };
        if !is_num(&cmp.g(4)) {
            continue;
        }
        let cutoff = int(&cmp.g(4))?;
        let cmp_a = cmp.g(3);
        let end = (i + 20).min(code.len());
        let mut tests: BTreeSet<i128> = BTreeSet::new();
        for j in (i + 3)..end {
            let (mnemonic, arguments) = &code[j];
            let (br, operands) = branch(&format!("{mnemonic} {arguments}"));
            if !matches!(br.as_str(), "beq" | "bne") || operands.len() != 3 || !operands[..2].contains(&cmp_a) {
                continue;
            }
            let Some(peer) = operands[..2].iter().find(|r| *r != &cmp_a) else { continue };
            for p in code[i.max(j.saturating_sub(3))..j].iter().rev() {
                if let Some((reg, val)) = value(&format!("{} {}", p.0, p.1)).ok()? {
                    if reg == *peer {
                        tests.insert(val);
                        break;
                    }
                }
            }
        }
        for &low in &tests {
            if !(0 < low && low <= 255) || !tests.contains(&(low + 1)) || (cutoff != low && cutoff != low + 1) {
                continue;
            }
            let absent = destination(i, &cmp_a, low - 1, end).ok()?;
            let neighbor = destination(i, &cmp_a, low, end).ok()?;
            let active = destination(i, &cmp_a, low + 1, end).ok()?;
            if absent.is_some() && absent == neighbor && active.is_some() && absent != active {
                result.insert(low - 1);
            }
        }
    }
    Some(result)
}

fn multipliers(target: &[Code], candidate: &[Code]) -> Option<BTreeSet<i128>> {
    let mut values: BTreeMap<String, i128> = BTreeMap::new();
    let mut uses: BTreeMap<i128, usize> = BTreeMap::new();
    for (flag, line) in target {
        let immediate = value(line).ok()?;
        let insn = fm(&format!(r"(?:mult|multu)\s+({REG}),\s*({REG}).*"), line);
        if let Some(m) = insn {
            if *flag {
                for reg in [m.g(1), m.g(2)] {
                    if let Some(&v) = values.get(&reg) {
                        *uses.entry(v).or_insert(0) += 1;
                    }
                }
                continue;
            }
        }
        if let Some((reg, val)) = immediate {
            values.insert(reg, val);
        } else if transfer(line) {
            values.clear();
        } else if let Some(m) = three(line) {
            values.remove(&m.g(2));
        }
    }
    let mut witnesses: BTreeMap<String, (String, i128, bool, bool, bool)> = BTreeMap::new();
    let mut expanded: BTreeMap<i128, usize> = BTreeMap::new();
    for (flag, line) in candidate {
        if transfer(line) {
            witnesses.clear();
            continue;
        }
        let Some(insn) = three(line) else {
            if let Some(w) = written(line) {
                witnesses.remove(&w);
            }
            continue;
        };
        let (dst, left, right) = (insn.g(2), insn.g(3), insn.g(4));
        let (base, factor, shifted, combined, measured) =
            witnesses.get(&left).cloned().unwrap_or_else(|| (left.clone(), 1, false, false, false));
        let previous = witnesses.get(&right).cloned().unwrap_or_else(|| (right.clone(), 1, false, false, false));
        witnesses.remove(&dst);
        let current = if insn.g(1) == "sll" && is_num(&right) {
            let sh = int(&right)?;
            if !(0 < sh && sh < 32) {
                continue;
            }
            (base, (factor << sh) & 0xffffffff, true, combined, measured || *flag)
        } else if matches!(insn.g(1).as_str(), "addu" | "subu") && previous.0 == base {
            let coeff = factor + if insn.g(1) == "addu" { previous.1 } else { -previous.1 };
            (base, coeff & 0xffffffff, shifted || previous.2, true, measured || *flag || previous.4)
        } else {
            continue;
        };
        if current.2 && current.3 && current.4 && uses.contains_key(&current.1) {
            *expanded.entry(current.1).or_insert(0) += 1;
        }
        witnesses.insert(dst, current);
    }
    Some(
        uses.into_iter()
            .filter(|(val, n)| *n >= 3 && 2 < *val && *val <= 65535 && expanded.get(val).copied().unwrap_or(0) >= *n)
            .map(|(val, _)| val)
            .collect(),
    )
}

fn stored_float_bits(target: &[Code], candidate: &[Code]) -> Option<BTreeSet<i128>> {
    let stores = |code: &[Code], wanted: &str| -> Option<Vec<((String, Option<String>, i128), bool)>> {
        let mut words: BTreeMap<String, i128> = BTreeMap::from([("$zero".to_string(), 0)]);
        let mut floats: BTreeMap<String, i128> = BTreeMap::new();
        let mut out = vec![];
        for (flag, line) in code {
            if transfer(line) {
                words = BTreeMap::from([("$zero".to_string(), 0)]);
                floats.clear();
                continue;
            }
            if let Some(hit) = memory(line) {
                if hit.g(1) == wanted {
                    let regs = if wanted == "swc1" { &floats } else { &words };
                    if let Some(&val) = regs.get(&hit.g(2)) {
                        out.push(((hit.g(4), hit.opt(3), val), *flag));
                    }
                } else if hit.g(1).starts_with('l') {
                    if hit.g(1).ends_with("c1") {
                        floats.remove(&hit.g(2));
                    } else {
                        words.remove(&hit.g(2));
                    }
                }
                continue;
            }
            if let Some(m) = fm(&format!(r"mtc1\s+({REG}),\s*({REG})"), line) {
                floats.remove(&m.g(2));
                if let Some(&val) = words.get(&m.g(1)) {
                    floats.insert(m.g(2), val);
                }
                continue;
            }
            if let Some(m) = fm(&format!(r"lwc1\s+({REG}),\s*%lo\(({SYMBOL})\)\({REG}\)"), line) {
                floats.remove(&m.g(1));
                // read_data is None in the passes
                continue;
            }
            if let Some(m) = fm(&format!(r"lui\s+({REG}),\s*({NUM})"), line) {
                words.insert(m.g(1), (int(&m.g(2))? & 65535) << 16);
            } else if let Some((reg, val)) = value(line).ok()? {
                words.insert(reg, val & 0xffffffff);
            } else if let Some(m) = three(line) {
                let known = words.get(&m.g(3)).copied();
                words.remove(&m.g(2));
                floats.remove(&m.g(2));
                if m.g(1) == "ori" && is_num(&m.g(4)) {
                    if let Some(k) = known {
                        words.insert(m.g(2), k | (int(&m.g(4))? & 65535));
                    }
                }
            } else if let Some(w) = written(line) {
                words.remove(&w);
                floats.remove(&w);
            }
        }
        Some(out)
    };
    let ints: BTreeSet<(String, Option<String>, i128)> = stores(candidate, "sw")?.into_iter().map(|(item, _)| item).collect();
    if ints.is_empty() {
        return Some(BTreeSet::new());
    }
    Some(stores(target, "swc1")?.into_iter().filter(|(item, changed)| *changed && ints.contains(item)).map(|(item, _)| item.2).collect())
}

pub fn proposals(source: &str, name: &str, header: &str, rows: &[Row], target: &[Code], candidate: &[Code], asm: &str) -> Option<Vec<(String, Text)>> {
    let e_short = short_return(target, candidate, asm)?;
    let e_byte = byte_address(rows);
    let e_float = float_reuse(rows, target, candidate);
    let e_unsigned = unsigned_entry(rows);
    let e_coord = coordinates(target, candidate);
    let e_volatile = volatile_pointers(target, candidate);
    let e_narrow = narrow_calls(target, candidate)?;
    let e_noop = noop_cases(rows, asm)?;
    let e_mult = multipliers(target, candidate)?;
    let e_bits = stored_float_bits(target, candidate)?;
    let any_witness = e_short || e_byte || !e_float.is_empty() || e_unsigned || e_coord || !e_volatile.is_empty()
        || !e_narrow.is_empty() || !e_noop.is_empty() || !e_mult.is_empty() || !e_bits.is_empty();
    if !any_witness {
        return Some(vec![]);
    }
    let (src, nm, hdr) = (cs(source), cs(name), cs(header));
    let data = context(&src, &nm, &hdr);
    let mut out = vec![];
    if e_short {
        if let Some(d) = &data { out.extend(repairs::shared_signed_return(d)); }
    }
    if e_byte {
        if let Some(d) = &data { out.extend(repairs::split_byte_address(d)); }
    }
    if !e_float.is_empty() {
        if let Some(d) = &data { out.extend(repairs::reuse_dead_float(d, &e_float)); }
    }
    if e_unsigned {
        if let Some(d) = &data { out.extend(repairs::unsigned_byte_entry(d)); }
    }
    if e_coord {
        if let Some(d) = &data { out.extend(repairs::coordinate_blocks(d)); }
    }
    if !e_volatile.is_empty() {
        out.extend(repairs::pointer_volatile(&src, &nm, &hdr, &e_volatile)?);
    }
    if !e_narrow.is_empty() {
        if let Some(d) = &data { out.extend(repairs::narrow_arm_calls(d, &e_narrow)); }
    }
    if !e_noop.is_empty() {
        if let Some(d) = &data { out.extend(repairs::missing_noop_case(d, &e_noop)?); }
    }
    if !e_mult.is_empty() {
        if let Some(d) = &data { out.extend(repairs::multiply_constant(d, &e_mult)?); }
    }
    if !e_bits.is_empty() {
        if let Some(d) = &data { out.extend(repairs::float_bits(d, &e_bits)?); }
    }
    Some(out)
}
