//! `operand_and_edge_search.proposals`: diff gates for computed operands, loop edges and verified object stores
//! (`app/operand_and_edge_search.py`), ported to Rust for the KMC GCC diff-gated router.
use super::cs;
use super::loop_edge_repairs;
use super::measured_mips_repairs::{indexed_fields, move_insn};
use super::operand_lifetime_repairs;
use super::packed_layout_repairs;
use super::target_edge_diff_repairs::{call, labelled, offset};
use super::target_schedule_diff_repairs::{
    add, branch_like, fm, int, memory, registers, sext16, starts, value, Code, M, NUM, REG,
};
use std::collections::{BTreeMap, BTreeSet};

type Text = Vec<char>;

const FPR: &str = r"\$(?:f\d+|f[astv]\d+)";

fn fp_op(line: &str) -> Option<M> {
    fm(&format!(r"(?:add|sub|mul|div)\.([sd])\s+({FPR}),\s*({FPR}),\s*({FPR})"), line)
}

fn likely(line: &str) -> bool {
    starts(r"b(?:eq|ne)(?:z)?l\s", line)
}

fn transfer(line: &str) -> bool {
    starts(r"(?:b\w*|j\w*)\s", line)
}

fn word_store_width(op: &str) -> Option<i128> {
    match op {
        "sb" => Some(1),
        "sh" => Some(2),
        "sw" => Some(4),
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

fn call_slots(code: &[Code]) -> Option<BTreeMap<String, BTreeMap<isize, (usize, bool)>>> {
    let mut result: BTreeMap<String, BTreeMap<isize, (usize, bool)>> = BTreeMap::new();
    let mut duplicates: BTreeSet<String> = BTreeSet::new();
    for (call_at, (_, instruction)) in code.iter().enumerate() {
        let Some(c) = call(instruction) else { continue };
        let callee = c.g(1);
        if result.contains_key(&callee) {
            duplicates.insert(callee.clone());
        }
        let mut region: Vec<&Code> = vec![];
        for item in code[call_at.saturating_sub(28)..call_at].iter().rev() {
            if transfer(&item.1) {
                break;
            }
            region.push(item);
        }
        region.reverse();
        if call_at + 1 < code.len() {
            region.push(&code[call_at + 1]);
        }
        let mut definitions: BTreeMap<String, (usize, bool)> = BTreeMap::new();
        let mut arguments: BTreeMap<isize, (usize, bool)> = BTreeMap::new();
        for (position, (changed, line)) in region.into_iter().enumerate() {
            if let Some(store) = memory(line) {
                let off = offset(&store)?;
                if store.g(4) == "$sp" && 16 <= off && off <= 128 && off % 4 == 0 {
                    let index = (off / 4) as isize;
                    let arg = if store.g(1) == "swc1" { definitions.get(&store.g(2)).copied() } else { None };
                    if let Some((pos, flag)) = arg {
                        arguments.insert(index, (pos, flag || *changed));
                    } else if word_store_width(&store.g(1)).is_some() || store.g(1) == "swc1" {
                        arguments.remove(&index);
                    }
                }
            }
            if let Some(def) = fp_op(line) {
                if def.g(1) == "s" {
                    definitions.insert(def.g(2), (position, *changed));
                    continue;
                }
            }
            if let Some(copy) = fm(&format!(r"mov\.s\s+({FPR}),\s*({FPR})"), line) {
                if let Some(&(pos, flag)) = definitions.get(&copy.g(2)) {
                    definitions.insert(copy.g(1), (pos, flag || *changed));
                } else {
                    definitions.remove(&copy.g(1));
                }
            } else if let Some(dest) = fm(&format!(r"(?:lwc1|mtc1|cvt\.s\.\w+)\s+({FPR}),.*"), line) {
                definitions.remove(&dest.g(1));
            } else if let Some(tr) = fm(&format!(r"mtc1\s+{REG},\s*({FPR})"), line) {
                definitions.remove(&tr.g(1));
            }
        }
        for (index, regs) in [(0isize, ["$f12", "$fa0"]), (1isize, ["$f14", "$fa1"])] {
            if let Some(&slot) = regs.iter().find_map(|&r| definitions.get(r)) {
                arguments.insert(index, slot);
            }
        }
        result.insert(callee, arguments);
    }
    result.retain(|name, _| !duplicates.contains(name));
    Some(result)
}

fn float_argument_sites(target: &[Code], candidate: &[Code]) -> Option<Vec<(Text, Vec<isize>)>> {
    let left = call_slots(target)?;
    let right = call_slots(candidate)?;
    let mut output: BTreeSet<(Text, Vec<isize>)> = BTreeSet::new();
    for (callee, slots) in &left {
        let empty = BTreeMap::new();
        let before = right.get(callee).unwrap_or(&empty);
        let indexes: Vec<isize> = slots.keys().filter(|k| before.contains_key(*k)).copied().collect();
        let mut pairs = vec![];
        for (i, &index) in indexes.iter().enumerate() {
            for &other in &indexes[i + 1..] {
                let (a, b) = (slots[&index], slots[&other]);
                let (c, d) = (before[&index], before[&other]);
                let da = a.0 as isize - b.0 as isize;
                let dc = c.0 as isize - d.0 as isize;
                if da * dc < 0 && (a.1 || b.1 || c.1 || d.1) {
                    pairs.push(vec![index, other]);
                }
            }
        }
        if pairs.len() == 1 {
            output.insert((cs(callee), pairs.pop().unwrap()));
        }
    }
    Some(output.into_iter().collect())
}

fn square_chains(code: &[Code]) -> Vec<(char, bool, bool)> {
    let mut out = vec![];
    for (i, (changed, text)) in code.iter().enumerate() {
        let Some(div) = fp_op(text) else { continue };
        if !text.starts_with("div.") {
            continue;
        }
        for (flag, line) in &code[(i + 1).min(code.len())..(i + 5).min(code.len())] {
            if let Some(sq) = fp_op(line) {
                if line.starts_with("mul.") && sq.g(1) == div.g(1) && sq.g(3) == div.g(2) && sq.g(4) == div.g(2) {
                    let w = div.g(1).chars().next().unwrap();
                    let in_place = div.g(2) == div.g(3) && div.g(2) == sq.g(2);
                    out.push((w, in_place, *changed || *flag));
                    break;
                }
            }
            if transfer(line) {
                break;
            }
        }
    }
    out
}

fn indexed_store_strides(target: &[Code], candidate: &[Code]) -> Option<Vec<i128>> {
    let (target_groups, changed) = indexed_fields(target, word_store_width)?;
    let (candidate_groups, changed_candidate) = indexed_fields(candidate, word_store_width)?;
    let mut out: BTreeSet<i128> = BTreeSet::new();
    for (key, fields) in &target_groups {
        if !changed.contains(key) || fields.len() < 3 {
            continue;
        }
        let has_peer = candidate_groups.iter().any(|(other, matched)| {
            other.1 == key.1
                && changed_candidate.contains(other)
                && fields.iter().filter(|(k, v)| matched.get(*k) == Some(*v)).count() >= 3
        });
        if has_peer {
            out.insert(key.1);
        }
    }
    Some(out.into_iter().collect())
}

fn saves_before_branch(code: &[Code]) -> Option<BTreeSet<String>> {
    let mut out = BTreeSet::new();
    for (i, (branch_changed, branch)) in code.iter().enumerate() {
        if !branch_like(branch) {
            continue;
        }
        let before = &code[i.saturating_sub(10)..i];
        let saves: BTreeSet<String> = before
            .iter()
            .filter_map(|(_, line)| memory(line).filter(|m| m.g(1) == "sw" && m.g(4) == "$sp").map(|m| m.g(2)))
            .collect();
        for (changed, text) in before {
            if let Some((reg, val)) = value(text).ok()? {
                if val == 0 && saves.contains(&reg) && (*changed || *branch_changed) {
                    out.insert(reg);
                }
            }
        }
    }
    Some(out)
}

fn guard_steps(target: &[Code], candidate: &[Code]) -> Option<BTreeSet<i128>> {
    let early = saves_before_branch(candidate)?;
    let mut out = BTreeSet::new();
    for i in 0..target.len().saturating_sub(2) {
        let (branch_changed, branch) = &target[i];
        if !branch_like(branch) {
            continue;
        }
        let (delay_changed, delay) = &target[i + 1];
        let Some(save) = memory(delay) else { continue };
        if save.g(1) != "sw" || save.g(4) != "$sp" || fm(r"\$s[0-7]", &save.g(2)).is_none() {
            continue;
        }
        let register = save.g(2);
        let after = &target[(i + 2).min(target.len())..(i + 7).min(target.len())];
        if !early.contains(&register) {
            continue;
        }
        let mut has_zero = false;
        for (_, text) in after {
            if value(text).ok()? == Some((register.clone(), 0)) {
                has_zero = true;
                break;
            }
        }
        if !has_zero || !(*branch_changed || *delay_changed || after.iter().any(|(c, _)| *c)) {
            continue;
        }
        for (_, text) in &target[(i + 2).min(target.len())..(i + 65).min(target.len())] {
            if let Some(a) = add(text) {
                if a.g(1) == register && a.g(2) == register {
                    let step = sext16(&a.g(3))?;
                    if 1 <= step && step <= 4096 {
                        out.insert(step);
                    }
                }
            }
        }
    }
    Some(out)
}

fn retry_stride(target: &[Code], candidate: &[Code], code: &[String], labels: &BTreeMap<String, usize>) -> Option<BTreeSet<i128>> {
    let mut moved: BTreeSet<String> = BTreeSet::new();
    for (changed, line) in candidate {
        if *changed {
            if let Some((reg, 0)) = value(line).ok()? {
                moved.insert(reg);
            }
        }
    }
    let branch_changed: BTreeSet<&str> = target.iter().filter(|(c, l)| *c && branch_like(l)).map(|(_, l)| l.as_str()).collect();
    let mut target_zeros: BTreeSet<String> = BTreeSet::new();
    for (changed, line) in target {
        if *changed {
            if let Some((reg, 0)) = value(line).ok()? {
                target_zeros.insert(reg);
            }
        }
    }
    if moved.is_empty() || (branch_changed.is_empty() && target_zeros.is_empty()) {
        return Some(BTreeSet::new());
    }
    let mut steps = BTreeSet::new();
    for i in 0..code.len().saturating_sub(1) {
        let branch = &code[i];
        let Some(m) = fm(&format!(r"bne\s+({REG}),\s*{REG},\s*(\.\w+)"), branch) else { continue };
        let m1 = m.g(1);
        if value(&code[i + 1]).ok()? != Some((m1.clone(), 0)) {
            continue;
        }
        if !branch_changed.contains(branch.as_str()) && !target_zeros.contains(&m1) {
            continue;
        }
        let entry = labels.get(&m.g(2)).copied().unwrap_or(i);
        if !(i.saturating_sub(30) <= entry && entry < i) {
            continue;
        }
        let Some((reset_reg, 0)) = value(&code[entry]).ok()? else { continue };
        if reset_reg == m1 || (!moved.contains(&m1) && !moved.contains(&reset_reg)) {
            continue;
        }
        let body = &code[entry..i];
        if !body.iter().any(|t| t.starts_with("lbu ")) {
            continue;
        }
        let mut has_inc = false;
        for t in body {
            if let Some(a) = add(t) {
                if a.g(1) == m1 && a.g(2) == m1 && sext16(&a.g(3))? == 1 {
                    has_inc = true;
                    break;
                }
            }
        }
        if !has_inc {
            continue;
        }
        for t in body {
            if let Some(a) = add(t) {
                if a.g(1) == reset_reg && a.g(2) == reset_reg {
                    let s = sext16(&a.g(3))?;
                    if 1 < s && s <= 32767 {
                        steps.insert(s);
                    }
                }
            }
        }
    }
    Some(steps)
}

fn ordinary_byte_loop(target: &[Code], candidate: &[Code], code: &[String], labels: &BTreeMap<String, usize>) -> Option<bool> {
    let mut reads: BTreeMap<(String, i128), usize> = BTreeMap::new();
    for (_, line) in candidate {
        if let Some(m) = memory(line) {
            if m.g(1) == "lbu" {
                *reads.entry((m.g(4), offset(&m)?)).or_insert(0) += 1;
            }
        }
    }
    let candidate_bytes: BTreeSet<i128> = reads.into_iter().filter(|(_, c)| *c >= 2).map(|((_, off), _)| off).collect();
    if !target.iter().any(|(c, l)| *c && (likely(l) || add(l).is_some())) {
        return Some(false);
    }
    if !candidate.iter().any(|(c, l)| *c && branch_like(l)) {
        return Some(false);
    }
    for i in 0..code.len().saturating_sub(1) {
        let branch = &code[i];
        if !likely(branch) {
            continue;
        }
        let dest = labels.get(branch.split(',').next_back().unwrap_or("").trim()).copied().unwrap_or(i);
        let Some(a) = add(&code[i + 1]) else { continue };
        if !(i.saturating_sub(22) <= dest && dest < i) || a.g(1) != a.g(2) || sext16(&a.g(3))? != 1 {
            continue;
        }
        let mut related: BTreeSet<(String, i128)> = BTreeSet::new();
        for line in &code[dest..i] {
            if let Some(m) = memory(line) {
                if m.g(1) == "lbu" {
                    related.insert((m.g(4), offset(&m)?));
                }
            }
        }
        let mut initial: BTreeSet<(String, i128)> = BTreeSet::new();
        for line in &code[dest.saturating_sub(12)..dest] {
            if let Some(m) = memory(line) {
                if m.g(1) == "lbu" {
                    initial.insert((m.g(4), offset(&m)?));
                }
            }
        }
        if related.intersection(&initial).any(|(_, off)| candidate_bytes.contains(off)) {
            return Some(true);
        }
    }
    Some(false)
}

fn clamp_bounds(target: &[Code], candidate: &[Code], code: &[String], labels: &BTreeMap<String, usize>) -> Option<BTreeSet<(i128, i128)>> {
    if !target.iter().any(|(d, l)| *d && likely(l)) || !candidate.iter().any(|(d, l)| *d && branch_like(l)) {
        return Some(BTreeSet::new());
    }
    let mut bounds = BTreeSet::new();
    let cmp_pat = format!(r"sltiu?\s+({REG}),\s*({REG}),\s*({NUM})");
    for i in 0..code.len().saturating_sub(8) {
        let (Some(a), Some(b)) = (fm(&cmp_pat, &code[i]), fm(&cmp_pat, &code[i + 3])) else { continue };
        if a.g(2) != b.g(2) {
            continue;
        }
        let (first, second) = (&code[i + 1], &code[i + 4]);
        if (!first.starts_with("bnel ") && !first.starts_with("bnezl ")) || (!second.starts_with("beql ") && !second.starts_with("beqzl ")) {
            continue;
        }
        if !registers(first).contains(&a.g(1)) || !registers(second).contains(&b.g(1)) {
            continue;
        }
        let Some(&join) = labels.get(first.split(',').next_back().unwrap_or("").trim()) else { continue };
        if labels.get(second.split(',').next_back().unwrap_or("").trim()) != Some(&join) || !(i + 6 < join && join < code.len()) {
            continue;
        }
        let (low, high) = (int(&a.g(3))?, int(&b.g(3))?);
        let (Some(x), Some(y)) = (value(&code[i + 2]).ok()?, value(&code[i + 5]).ok()?) else { continue };
        if x.0 != y.0 || (x.1, y.1) != (low, high - 1) {
            continue;
        }
        if code[i + 6].starts_with("j ")
            && labels.get(&code[i + 6][2..]).is_some_and(|&dst| dst > join)
            && fm(&format!(r"andi\s+{REG},\s*{},\s*(?:0[xX][fF]{{4}}|65535)", re_escape(&x.0)), &code[join]).is_some()
        {
            bounds.insert((low, high));
        }
    }
    Some(bounds)
}

fn decoder_sites(code: &[Code]) -> Option<Vec<(bool, bool)>> {
    let mut out = vec![];
    for (i, (flag, line)) in code.iter().enumerate() {
        let Some(load) = memory(line) else { continue };
        if load.g(1) != "lbu" || offset(&load)? != 1 {
            continue;
        }
        let reg = load.g(2);
        let window = &code[(i + 1).min(code.len())..(i + 19).min(code.len())];
        for (j, (changed, operation)) in window.iter().enumerate() {
            if !operation.starts_with("or ") {
                continue;
            }
            let regs = registers(operation);
            if regs.len() != 3 || !regs[1..].contains(&reg) {
                continue;
            }
            if window[..j]
                .iter()
                .any(|(_, t)| t.starts_with("sll ") && matches!(t.rsplit(',').next().map(str::trim), Some("8" | "0x8")))
            {
                let tail = &window[(j + 1).min(window.len())..(j + 4).min(window.len())];
                let signed = tail.iter().find(|(_, t)| t.starts_with("sra ")).map(|(_, t)| registers(t));
                let dest = signed.as_ref().and_then(|v| v.first()).unwrap_or(&regs[0]);
                out.push((*dest == reg, *flag || *changed || tail.iter().any(|(f, _)| *f)));
                break;
            }
        }
    }
    Some(out)
}

fn allocation_guards(code: &[Code]) -> Option<Vec<(String, usize, bool, Option<(String, i128)>)>> {
    let mut out = vec![];
    for i in 0..code.len().saturating_sub(2) {
        let (changed, branch) = &code[i];
        let Some(test) = fm(&format!(r"b(?:eq|ne)z\s+({REG}),\s*\S+"), branch) else { continue };
        let t1 = test.g(1);
        if t1 != "$v0" && !code[i.saturating_sub(2)..i].iter().any(|(_, text)| move_insn(text) == Some((t1.clone(), "$v0".to_string()))) {
            continue;
        }
        let callee = code[i.saturating_sub(5)..i].iter().rev().find_map(|(_, line)| call(line).map(|c| c.g(1)));
        if let Some(callee) = callee {
            let val = value(&code[i + 1].1).ok()?;
            out.push((callee, i, *changed || code[i + 1].0, val));
        }
    }
    Some(out)
}

fn guard_constants(target: &[Code], candidate: &[Code]) -> Option<Vec<(i128, BTreeSet<i128>)>> {
    let mut candidate_sites: BTreeMap<String, Vec<(bool, Option<(String, i128)>)>> = BTreeMap::new();
    for (callee, _, changed, val) in allocation_guards(candidate)? {
        candidate_sites.entry(callee).or_default().push((changed, val));
    }
    let mut results = vec![];
    for (callee, i, changed, val) in allocation_guards(target)? {
        let Some((register, constant)) = val else { continue };
        if !(0 <= constant && constant <= 255) || !target[i].1.starts_with("beqz ") {
            continue;
        }
        let Some(old) = candidate_sites.get(&callee) else { continue };
        if old.len() != 1 || !(changed || old[0].0) || old[0].1.as_ref().is_some_and(|(_, v)| *v == constant) {
            continue;
        }
        let mut offsets = BTreeSet::new();
        for (_, line) in &target[(i + 2).min(target.len())..(i + 15).min(target.len())] {
            if transfer(line) {
                break;
            }
            if let Some(store) = memory(line) {
                if store.g(1) == "sb" && store.g(2) == register && store.g(4) != "$sp" {
                    offsets.insert(offset(&store)?);
                }
            }
        }
        if offsets.len() >= 2 {
            results.push((constant, offsets));
            if results.len() == 4 {
                break;
            }
        }
    }
    Some(results)
}

pub fn proposals(
    source: &str,
    name: &str,
    header: &str,
    asm: &str,
    target: &[Code],
    candidate: &[Code],
    flags: &[String],
) -> Option<Vec<(String, Text)>> {
    let (src, nm, hdr) = (cs(source), cs(name), cs(header));
    let mut out = vec![];
    if !flags.iter().any(|f| f == "-mgp64")
        && target
            .iter()
            .chain(candidate)
            .any(|(diff, line)| *diff && (fp_op(line).is_some() || line.starts_with("swc1 ") || line.starts_with("mov.s ")))
    {
        let sites = float_argument_sites(target, candidate)?;
        if !sites.is_empty() {
            out.extend(operand_lifetime_repairs::float_argument_order(&src, &nm, &hdr, &sites)?);
        }
    }
    let w_t: BTreeSet<char> = square_chains(target).into_iter().filter(|(_, ip, ch)| *ip && *ch).map(|(w, _, _)| w).collect();
    let w_c: BTreeSet<char> = square_chains(candidate).into_iter().filter(|(_, ip, _)| !*ip).map(|(w, _, _)| w).collect();
    let widths: Vec<char> = w_t.intersection(&w_c).copied().collect();
    if !widths.is_empty() {
        out.extend(operand_lifetime_repairs::divide_square(&src, &nm, &hdr, &widths));
    }
    if target
        .iter()
        .any(|(diff, line)| *diff && (line.starts_with("sw ") || line.starts_with("sh ") || line.starts_with("sb ")) && line.contains("%lo("))
    {
        let strides = indexed_store_strides(target, candidate)?;
        if !strides.is_empty() {
            out.extend(operand_lifetime_repairs::final_offset(&src, &nm, &hdr, &strides));
        }
    }
    let steps = guard_steps(target, candidate)?;
    if !steps.is_empty() {
        out.extend(loop_edge_repairs::sink_entry_initializer(&src, &nm, &hdr, &steps)?);
    }
    if !asm.is_empty() && target.iter().chain(candidate).any(|(diff, line)| *diff && branch_like(line)) {
        let (instructions, labels) = labelled(asm);
        let code: Vec<String> = instructions.iter().map(|(op, args)| format!("{op} {args}").trim().to_string()).collect();
        let steps = retry_stride(target, candidate, &code, &labels)?;
        if !steps.is_empty() {
            out.extend(loop_edge_repairs::reset_retry_counter(&src, &nm, &hdr, &steps)?);
        }
        if ordinary_byte_loop(target, candidate, &code, &labels)? {
            out.extend(loop_edge_repairs::ordinary_backedge_read(&src, &nm, &hdr));
        }
        let bounds = clamp_bounds(target, candidate, &code, &labels)?;
        if !bounds.is_empty() {
            out.extend(loop_edge_repairs::shared_remask(&src, &nm, &hdr, &bounds)?);
        }
    }
    let shapes = decoder_sites(target)?;
    if shapes.len() == 2
        && shapes.iter().all(|(same, _)| *same)
        && shapes.iter().any(|(_, changed)| *changed)
        && decoder_sites(candidate)?.iter().any(|(same, _)| !*same)
    {
        out.extend(packed_layout_repairs::paired_decoders(&src, &nm, &hdr)?);
    }
    // aligned_clear requires resolve, which is None in these passes
    let evidence = guard_constants(target, candidate)?;
    if !evidence.is_empty() {
        out.extend(loop_edge_repairs::null_guard_constant(&src, &nm, &hdr, &evidence)?);
    }
    Some(out)
}
