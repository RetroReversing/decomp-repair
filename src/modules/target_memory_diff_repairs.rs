//! `target_memory_diff_repairs.proposals`: storage, arithmetic and loop rewrites gated on measured MIPS evidence
//! (`app/target_memory_diff_repairs.py`), ported to Rust for the KMC GCC diff-gated router.
use super::byte_countdown_order;
use super::cs;
use super::diff_gated_repairs::floating_only;
use super::target_arithmetic_repairs as arithmetic;
use super::target_edge_diff_repairs::{call, labelled, offset};
use super::target_memory_repairs as memory_repairs;
use super::target_schedule_diff_repairs::{
    add, branch_like, fm, int, memory, registers, sext16, starts, value, written, Code, Row, M, NUM, REG, SYMBOL,
};
use std::collections::BTreeSet;

type Text = Vec<char>;

const FPR: &str = r"\$(?:f\d+|f[astv]\d+)";

fn reloc(line: &str) -> Option<M> {
    fm(&format!(r"(lbu|lh|lw|sb)\s+({REG}),\s*%lo\(({SYMBOL})\)\(({REG})\)"), line)
}

fn shift_mask(line: &str) -> Option<M> {
    fm(&format!(r"andi\s+({REG}),\s*({REG}),\s*({NUM})"), line)
}

fn fp_op(line: &str) -> Option<M> {
    fm(&format!(r"(?:add|sub|mul|div)\.([sd])\s+({FPR}),\s*({FPR}),\s*({FPR})"), line)
}

fn transfer(line: &str) -> bool {
    starts(r"(?:b\w*|j\w*)\s", line)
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

fn increment_sites(code: &[Code], reload: bool) -> Option<BTreeSet<String>> {
    let mut out = BTreeSet::new();
    for (i, (changed, line)) in code.iter().enumerate() {
        let Some(store) = reloc(line) else { continue };
        if store.g(1) != "sb" {
            continue;
        }
        let (symbol, reg) = (store.g(3), store.g(2));
        let before = &code[i.saturating_sub(6)..i];
        let mut increment = None;
        for j in (0..before.len()).rev() {
            if let Some(step) = add(&before[j].1) {
                if step.g(1) == reg && step.g(2) == reg && sext16(&step.g(3))? == 1 {
                    increment = Some(j);
                    break;
                }
            }
        }
        let Some(increment) = increment else { continue };
        if before[increment + 1..].iter().any(|(_, text)| written(text).as_deref() == Some(reg.as_str())) {
            continue;
        }
        if !before[..increment]
            .iter()
            .any(|(_, text)| reloc(text).is_some_and(|m| m.g(3) == symbol && m.g(1) == "lbu" && m.g(2) == reg))
        {
            continue;
        }
        let mut found: Option<bool> = None;
        for (j, (flag, text)) in code[(i + 1).min(code.len())..(i + 6).min(code.len())].iter().enumerate() {
            if let Some(m) = reloc(text) {
                if m.g(1) == "lbu" && m.g(3) == symbol {
                    found = Some(*flag);
                    break;
                }
            }
            if transfer(text) && call(text).is_none() {
                break;
            }
            if j > 0 && call(&code[i + j].1).is_some() {
                break;
            }
        }
        if reload && found.is_some() && (*changed || found.unwrap()) {
            out.insert(symbol);
        } else if !reload && found.is_none() {
            out.insert(symbol);
        }
    }
    Some(out)
}

fn one_arm(rows: &[Row], code: &[(String, String)], labels: &std::collections::BTreeMap<String, usize>) -> BTreeSet<Text> {
    let mut touched: BTreeSet<String> = BTreeSet::new();
    for (i, row) in rows.iter().enumerate() {
        let (marker, left, right) = (&row[0], &row[1], &row[2]);
        let (Some(a), Some(b)) = (reloc(left), reloc(right)) else { continue };
        if a.g(1) != b.g(1) || a.g(1) != "lbu" || a.g(3) != b.g(3) {
            continue;
        }
        if marker != " "
            || rows[i.saturating_sub(2)..i]
                .iter()
                .any(|r| r[0] != " " && (r[1].starts_with("addu ") || r[2].starts_with("addu ") || r[2].starts_with("move ")))
        {
            touched.insert(a.g(3));
        }
    }
    let mut result = BTreeSet::new();
    for (i, (op, args)) in code.iter().enumerate() {
        if !branch_like(&format!("{op} ")) {
            continue;
        }
        let alternative = labels.get(args.split(',').next_back().unwrap_or("").trim()).copied().unwrap_or(0);
        if !(i + 2 < alternative && alternative <= i + 14) {
            continue;
        }
        let Some(jump) = (i + 2..alternative.min(code.len())).find(|&j| code[j].0 == "j") else { continue };
        let join = labels.get(&code[jump].1).copied().unwrap_or(0);
        if !(alternative < join && join <= alternative + 12)
            || !code[join.min(code.len())..(join + 4).min(code.len())].iter().any(|(m, _)| m == "jal")
        {
            continue;
        }
        let arm_set = |region: &[(String, String)]| -> BTreeSet<(String, String)> {
            region
                .iter()
                .filter_map(|(m, ops)| {
                    if m == "lbu" {
                        reloc(&format!("lbu {ops}")).map(|hit| (hit.g(3), hit.g(2)))
                    } else {
                        None
                    }
                })
                .collect()
        };
        let arm0 = arm_set(&code[(i + 2).min(code.len())..jump.min(code.len())]);
        let arm1 = arm_set(&code[alternative.min(code.len())..join.min(code.len())]);
        if arm0.len() != 1 || arm1.len() != 1 {
            continue;
        }
        let p0 = arm0.into_iter().next().unwrap();
        let p1 = arm1.into_iter().next().unwrap();
        if p0.1 == p1.1 && p0.0 != p1.0 {
            let syms: Vec<String> = [p0.0, p1.0].into_iter().filter(|s| touched.contains(s)).collect();
            if syms.len() == 1 {
                result.insert(cs(&syms[0]));
            }
        }
    }
    result
}

fn decrements(code: &[Code], same_register: bool) -> Option<BTreeSet<String>> {
    let mut out = BTreeSet::new();
    for (i, (changed, text)) in code.iter().enumerate() {
        let Some(load) = reloc(text) else { continue };
        if !matches!(load.g(1).as_str(), "lw" | "lh") {
            continue;
        }
        let reg = load.g(2);
        for (flag, next_) in &code[(i + 1).min(code.len())..(i + 4).min(code.len())] {
            if let Some(step) = add(next_) {
                if step.g(2) == reg && sext16(&step.g(3))? == -1 {
                    if (step.g(1) == reg) == same_register && (*changed || *flag) {
                        let ok = if !same_register {
                            true
                        } else {
                            let mut has_prior = false;
                            for (_, prior) in &code[..i] {
                                if let Some(old) = add(prior) {
                                    if old.g(1) == reg && old.g(2) == reg && sext16(&old.g(3))? == -1 {
                                        has_prior = true;
                                        break;
                                    }
                                }
                            }
                            has_prior
                        };
                        if ok {
                            out.insert(load.g(3));
                        }
                    }
                    break;
                }
            }
            if written(next_).as_deref() == Some(reg.as_str()) || transfer(next_) {
                break;
            }
        }
    }
    Some(out)
}

fn float_literal_calls(target: &[Code], candidate: &[Code]) -> Option<BTreeSet<Text>> {
    let saved: BTreeSet<String> = candidate
        .iter()
        .filter_map(|(flag, text)| {
            if *flag {
                memory(text).filter(|m| m.g(1) == "sdc1" && m.g(4) == "$sp").map(|m| m.g(2))
            } else {
                None
            }
        })
        .collect();
    if saved.is_empty() {
        return Some(BTreeSet::new());
    }
    let mut result = BTreeSet::new();
    for (i, (_, text)) in target.iter().enumerate() {
        let Some(mv) = fm(&format!(r"mtc1\s+{REG},\s*({FPR})"), text) else { continue };
        let mv_reg = mv.g(1);
        if fm(r"\$(?:fs\d+|f(?:2[0-9]|3[01]))", &mv_reg).is_some() {
            continue;
        }
        let stores: Vec<M> = target[(i + 1).min(target.len())..(i + 9).min(target.len())]
            .iter()
            .filter_map(|(_, line)| memory(line).filter(|m| m.g(1) == "swc1" && m.g(2) == mv_reg))
            .collect();
        if stores.len() < 2 || stores[0].g(4) != stores[1].g(4) {
            continue;
        }
        let offsets: BTreeSet<i128> = [offset(&stores[0])?, offset(&stores[1])?].into_iter().collect();
        if offsets.len() < 2 {
            continue;
        }
        let Some(callee) = target[..i].iter().rev().find_map(|(_, line)| call(line).map(|c| c.g(1))) else { continue };
        let jal_callee = format!("jal {callee}");
        for (j, (_, line)) in candidate.iter().enumerate() {
            if *line != jal_callee {
                continue;
            }
            let staged: BTreeSet<String> = candidate[j.saturating_sub(32)..j]
                .iter()
                .filter_map(|(_, earlier)| fm(&format!(r"mtc1\s+{REG},\s*({FPR})"), earlier).map(|m| m.g(1)))
                .filter(|r| saved.contains(r))
                .collect();
            for register in staged {
                let mut before = BTreeSet::new();
                for (_, later) in &candidate[(j + 2).min(candidate.len())..(j + 90).min(candidate.len())] {
                    if let Some(m) = memory(later) {
                        if m.g(1) == "swc1" && m.g(2) == register {
                            before.insert(offset(&m)?);
                        }
                    }
                }
                if offsets.is_subset(&before) {
                    result.insert(cs(&callee));
                }
            }
        }
    }
    Some(result)
}

fn reset_bounds(
    target: &[Code],
    candidate: &[Code],
    code: &[(String, String)],
    labels: &std::collections::BTreeMap<String, usize>,
) -> Option<(BTreeSet<i128>, BTreeSet<Text>)> {
    let empty_calls: BTreeSet<String> = candidate
        .windows(2)
        .filter_map(|w| {
            if w[1].0 && w[1].1 == "nop" {
                call(&w[0].1).map(|c| c.g(1))
            } else {
                None
            }
        })
        .collect();
    let mut target_moves: BTreeSet<(String, i128)> = BTreeSet::new();
    for (changed, text) in target {
        if *changed {
            if let Some(v) = value(text).ok()? {
                target_moves.insert(v);
            }
        }
    }
    let mut bounds = BTreeSet::new();
    let mut callees = BTreeSet::new();
    for i in 0..code.len().saturating_sub(4) {
        let (op, args) = &code[i];
        if op != "slti" && op != "sltiu" {
            continue;
        }
        let Some(test) = fm(&format!(r"({REG}),\s*({REG}),\s*({NUM})"), args) else { continue };
        let next_line = format!("{} {}", code[i + 1].0, code[i + 1].1);
        if fm(&format!(r"bnez\s+{},\s*\S+", re_escape(&test.g(1))), &next_line).is_none() {
            continue;
        }
        let entry = labels.get(code[i + 1].1.split(',').next_back().unwrap_or("").trim()).copied().unwrap_or(i);
        let callee = &code[i + 3].1;
        if !(i.saturating_sub(32) <= entry && entry < i) || code[i + 3].0 != "jal" || !empty_calls.contains(callee) {
            continue;
        }
        let delay = format!("{} {}", code[i + 4].0, code[i + 4].1);
        let want = (test.g(2), 0i128);
        if value(&delay).ok()? != Some(want.clone()) || !target_moves.contains(&want) {
            continue;
        }
        bounds.insert(int(&test.g(3))?);
        callees.insert(cs(callee));
    }
    Some((bounds, callees))
}

fn mult_high(target: &[Code], candidate: &[Code]) -> bool {
    if !candidate.iter().any(|(c, t)| *c && t.starts_with("mflo ")) {
        return false;
    }
    if !candidate.iter().any(|(c, t)| *c && starts(r"(?:sra|dsra|dsra32|sll)\s", t)) {
        return false;
    }
    for (i, (flag, text)) in target.iter().enumerate() {
        if !text.starts_with("mult ") {
            continue;
        }
        let region = &target[(i + 1).min(target.len())..(i + 8).min(target.len())];
        if region.iter().any(|(_, l)| l.starts_with("mfhi "))
            && !region.iter().any(|(_, l)| l.starts_with("mflo "))
            && (*flag || region.iter().any(|(c, _)| *c))
        {
            return true;
        }
    }
    false
}

fn float_chain(target: &[Code], candidate: &[Code]) -> BTreeSet<Text> {
    let chains = |code: &[Code], same: bool| -> BTreeSet<Text> {
        let mut out = BTreeSet::new();
        for w in code.windows(2) {
            let (a, b) = (&w[0].1, &w[1].1);
            let (Some(first), Some(second)) = (fp_op(a), fp_op(b)) else { continue };
            if a.starts_with("add.") && b.starts_with("add.") && first.g(1) == second.g(1)
                && (first.g(2) == second.g(3) || first.g(2) == second.g(4))
                && (first.g(2) == second.g(2)) == same
            {
                out.insert(cs(&first.g(1)));
            }
        }
        out
    };
    chains(target, true).intersection(&chains(candidate, false)).cloned().collect()
}

fn trim_pads(
    target: &[Code],
    candidate: &[Code],
    code: &[(String, String)],
    labels: &std::collections::BTreeMap<String, usize>,
) -> Option<BTreeSet<i128>> {
    if !target.iter().any(|(f, t)| *f && branch_like(t)) || !candidate.iter().any(|(f, t)| *f && branch_like(t)) {
        return Some(BTreeSet::new());
    }
    let mut pads = BTreeSet::new();
    for (i, (op, args)) in code.iter().enumerate() {
        let Some(load) = memory(&format!("{op} {args}")) else { continue };
        if !matches!(load.g(1).as_str(), "lb" | "lbu") || !matches!(load.opt(3).as_deref(), Some("-1") | Some("-0x1")) {
            continue;
        }
        let before = &code[i.saturating_sub(10)..i];
        let after = &code[(i + 1).min(code.len())..(i + 14).min(code.len())];
        let Some(match_args) = after[..after.len().min(2)].iter().find(|(o, _)| o == "bne").map(|(_, a)| a) else {
            continue;
        };
        let parts: Vec<&str> = match_args.split(',').map(str::trim).collect();
        let load_reg = load.g(2);
        if parts.len() != 3 || (parts[0] != load_reg && parts[1] != load_reg) {
            continue;
        }
        let Some(&other) = parts[..2].iter().find(|&&item| item != load_reg) else { continue };
        let mut pad = None;
        for (o, a) in before.iter().rev() {
            if let Some((reg, val)) = value(&format!("{o} {a}")).ok()? {
                if reg == other {
                    pad = Some(val);
                    break;
                }
            }
        }
        let back = after.iter().any(|(m, ops)| {
            m == "bnez" && labels.get(ops.split(',').next_back().unwrap_or("").trim()).copied().unwrap_or(i + 30) <= i
        });
        let mut masks = 0usize;
        for row in before.iter().chain(after) {
            if let Some(m) = shift_mask(&format!("{} {}", row.0, row.1)) {
                if int(&m.g(3))? == 255 {
                    masks += 1;
                }
            }
        }
        if let Some(p) = pad {
            if back && masks >= 2 && before.iter().chain(after).any(|(m, _)| m == "beqz") {
                pads.insert(p);
            }
        }
    }
    Some(pads)
}

fn packed_constants(target: &[Code], candidate: &[Code]) -> Option<Vec<(i128, i128)>> {
    let mut result: BTreeSet<(i128, i128)> = BTreeSet::new();
    let highs_pat = format!(r"lui\s+({REG}),\s*({NUM})");
    for (i, (flag, line)) in target.iter().enumerate() {
        let Some(high) = fm(&highs_pat, line) else { continue };
        let hi_val = int(&high.g(2))?;
        if !(0x1000 <= hi_val && hi_val <= 0xffff) {
            continue;
        }
        let before = &target[i.saturating_sub(5)..i];
        let combine_pat = format!(r"or\s+({REG}),\s*({REG}),\s*{}", re_escape(&high.g(1)));
        for (off, (diff, op)) in target[(i + 1).min(target.len())..(i + 9).min(target.len())].iter().enumerate() {
            let j = i + 1 + off;
            let Some(combine) = fm(&combine_pat, op) else { continue };
            if combine.g(1) != combine.g(2) {
                continue;
            }
            let c1 = combine.g(1);
            let mut mask = None;
            for (_, text) in before {
                if let Some(m) = shift_mask(text) {
                    if m.g(1) == c1 {
                        mask = Some(int(&m.g(3))?);
                        break;
                    }
                }
            }
            let Some(mask) = mask else { continue };
            if !(*flag || *diff) {
                continue;
            }
            let next_ = &target[(j + 1).min(target.len())..(j + 4).min(target.len())];
            if !next_.iter().any(|(_, text)| text.starts_with("or ") && registers(text).iter().skip(1).any(|r| r == &c1)) {
                continue;
            }
            let mut cand_ok = false;
            for (any_change, other) in candidate {
                if *any_change {
                    if other.starts_with("or ") {
                        cand_ok = true;
                        break;
                    }
                    if let Some(m) = fm(&highs_pat, other) {
                        if int(&m.g(2))? == hi_val {
                            cand_ok = true;
                            break;
                        }
                    }
                }
            }
            if !cand_ok {
                continue;
            }
            result.insert((hi_val << 16, mask));
        }
    }
    Some(result.into_iter().collect())
}

pub fn proposals(
    source: &str,
    name: &str,
    header: &str,
    rows: &[Row],
    asm: &str,
    target: &[Code],
    candidate: &[Code],
    toolchain: &str,
    big_endian: bool,
) -> Option<Vec<(String, Text)>> {
    let (src, nm, hdr) = (cs(source), cs(name), cs(header));
    if toolchain.starts_with("ido-5.3") {
        let offsets = super::ido53_diff_witnesses::timer_fields(target, candidate)?;
        return if offsets.is_empty() {
            Some(vec![])
        } else {
            memory_repairs::direct_timer(&src, &nm, &hdr, &offsets)
        };
    }
    let mut result = vec![];
    if toolchain.starts_with("gcc-2.7.2-kmc") {
        let crow: Vec<(Text, Text, Text)> = rows.iter().map(|r| (cs(&r[0]), cs(&r[1]), cs(&r[2]))).collect();
        result.extend(byte_countdown_order::variants(&src, &nm, &crow, &hdr)?);
    }
    let inc_t = increment_sites(target, true)?;
    let inc_c = increment_sites(candidate, false)?;
    let symbols: BTreeSet<Text> = inc_t.intersection(&inc_c).map(|s| cs(s)).collect();
    if !symbols.is_empty() {
        result.extend(memory_repairs::volatile_postfix(&src, &nm, &hdr, &symbols)?);
    }
    let need_labelled = !asm.is_empty()
        && target
            .iter()
            .chain(candidate)
            .any(|(c, t)| *c && (branch_like(t) || t.starts_with("lbu ") || t.starts_with("addu ") || t.starts_with("move ")));
    let labelled_opt = need_labelled.then(|| labelled(asm));
    if let Some((code, labels)) = &labelled_opt {
        let syms = one_arm(rows, code, labels);
        if !syms.is_empty() {
            result.extend(memory_repairs::branch_offset(&src, &nm, &hdr, &syms)?);
        }
    }
    let dec_t = decrements(target, true)?;
    let dec_c = decrements(candidate, false)?;
    let symbols: BTreeSet<Text> = dec_t.intersection(&dec_c).map(|s| cs(s)).collect();
    if !symbols.is_empty() {
        result.extend(memory_repairs::split_decrement(&src, &nm, &hdr, &symbols)?);
    }
    let calls = float_literal_calls(target, candidate)?;
    if !calls.is_empty() {
        result.extend(memory_repairs::post_call_float_literal(&src, &nm, &hdr, &calls)?);
    }
    if let Some((code, labels)) = &labelled_opt {
        let (bounds, calls) = reset_bounds(target, candidate, code, labels)?;
        if !bounds.is_empty() {
            result.extend(arithmetic::exit_reset(&src, &nm, &hdr, &bounds, &calls)?);
        }
    }
    if big_endian && mult_high(target, candidate) {
        result.extend(arithmetic::multiply_high(&src, &nm, &hdr)?);
    }
    if floating_only(rows).ok()? {
        let widths = float_chain(target, candidate);
        if !widths.is_empty() {
            result.extend(arithmetic::float_accumulator(&src, &nm, &hdr, &widths)?);
        }
    }
    if let Some((code, labels)) = &labelled_opt {
        let pads = trim_pads(target, candidate, code, labels)?;
        if !pads.is_empty() {
            result.extend(arithmetic::top_tested_trim(&src, &nm, &hdr, &pads)?);
        }
    }
    let constants = packed_constants(target, candidate)?;
    if !constants.is_empty() {
        result.extend(arithmetic::packed_opcode(&src, &nm, &hdr, &constants)?);
    }
    Some(result)
}
