//! `target_edge_diff_repairs.proposals`: decompdecomp's measured MIPS witnesses for `target_edge_repairs`
//! (app/target_edge_diff_repairs.py), the second app-side sub-router of the KMC GCC path of its `diff_gated_repairs.proposals`
//! to move here (the first: `target_schedule_diff_repairs`). It reads the difference rows, both instruction lists and the
//! target's assembly, decides which of `target_edge_repairs`' rewrites the measurement supports and asks that module for them,
//! in the Python's order.
//!
//! Only the passes' inputs: no symbol resolver. The Python's `adjacent_call` witness needs one (it compares the addresses of
//! two declared symbols), and the saved-draft and draft-restart passes give none, so here it never fires, as there.
//! decompdecomp's tests/test_target_edge_diff_rust.py compares the answers with the Python's. `None` (`ni`) where the Python
//! would raise or work with an integer wider than 128 bits.
use super::target_call_constant_repairs::code_of;
use super::target_edge_repairs::{self as repairs, Evidence};
use super::target_schedule_diff_repairs::{
    add, branch_like, fm, int, is_num, memory, registers, sext16, starts, three, written, Code, Row, M, REG,
};
use std::collections::{BTreeMap, BTreeSet};

type Text = Vec<char>;

const SAVED_FP: &str = r"\$(?:f(?:2[0-9]|3[01])|fs[0-9]+)";
const LIKELY: [&str; 4] = ["beql", "bnel", "beqzl", "bnezl"];

pub(crate) fn call(line: &str) -> Option<M> {
    fm(&format!(r"jal\s+({})", super::target_schedule_diff_repairs::SYMBOL), line)
}

fn opcode(line: &str) -> &str {
    line.split_once(' ').map_or(line, |(op, _)| op)
}

/// `text.rsplit(',', 1)[-1].strip()`: a branch's label.
pub(crate) fn last_operand(text: &str) -> &str {
    text.rsplit(',').next().unwrap_or("").trim()
}

/// `int(offset or '0', 0)` of a memory operand.
pub(crate) fn offset(m: &M) -> Option<i128> {
    int(&m.opt(3).unwrap_or_else(|| "0".into()))
}

fn changed(row: &Row) -> bool {
    row[0] != " "
}

/// The target's assembly as `(op, args)` and its labels (`target_call_constant_repairs._code`).
pub(crate) fn labelled(asm: &str) -> (Vec<(String, String)>, BTreeMap<String, usize>) {
    let (code, labels) = code_of(&asm.chars().collect::<Text>());
    (code.into_iter().map(|(op, args)| (op, args.iter().collect())).collect(), labels.into_iter().map(|(k, v)| (k.iter().collect(), v)).collect())
}

fn edges(rows: &[Row], asm: &str) -> Option<bool> {
    let (instructions, labels) = labelled(asm);
    if instructions.is_empty() || rows.is_empty() {
        return Some(false);
    }
    for (i, row) in rows[..rows.len() - 1].iter().enumerate() {
        if !changed(row) || !LIKELY.contains(&opcode(&row[1])) || !["beq", "bne", "beqz", "bnez"].contains(&opcode(&row[2])) {
            continue;
        }
        let (slot, other) = (&rows[i + 1][1], &rows[i + 1][2]);
        let Some(step) = add(slot) else { continue };
        if step.g(1) != step.g(2) || sext16(&step.g(3))? != 1 || !["andi ", "sltu ", "move "].iter().any(|p| other.starts_with(p)) {
            continue;
        }
        let Some(&start) = labels.get(last_operand(&row[1])) else { continue };
        let mut compared: BTreeSet<String> = [step.g(1)].into();
        for (mnemonic, operand) in &instructions[start.min(instructions.len())..(start + 5).min(instructions.len())] {
            let used = registers(operand);
            if ["slt", "sltu", "slti", "sltiu"].contains(&mnemonic.as_str()) && used.iter().skip(1).any(|r| *r == step.g(1)) {
                compared.insert(operand.split(',').next().unwrap_or("").trim().to_string());
            }
            if branch_like(&format!("{mnemonic} ")) && labels.get(last_operand(operand)).copied().unwrap_or(start) < start
                && used.iter().any(|r| compared.contains(r))
            {
                return Some(true);
            }
        }
    }
    Some(false)
}

fn float_calls(rows: &[Row], target: &[Code], candidate: &[Code]) -> BTreeSet<(Text, Text)> {
    type Pair = (String, String);
    fn sites(code: &[Code]) -> Vec<(Pair, BTreeSet<String>)> {
        let calls: Vec<(usize, String)> = code.iter().enumerate().filter_map(|(i, (_, line))| call(line).map(|m| (i, m.g(1)))).collect();
        let saved: BTreeSet<String> = code.iter().filter_map(|(_, line)| memory(line))
            .filter(|m| m.g(4) == "$sp" && m.g(1) == "sdc1" && fm(SAVED_FP, &m.g(2)).is_some()).map(|m| m.g(2)).collect();
        let mut out = vec![];
        for pair in calls.windows(2) {
            let ((i, first), (j, second)) = (&pair[0], &pair[1]);
            if !(2 < j - i && j - i <= 16) {
                continue;
            }
            let before = &code[(i + 2).min(code.len())..(j + 1).min(code.len())];
            let after = &code[(j + 2).min(code.len())..(j + 22).min(code.len())];
            let live: BTreeSet<String> = before.iter()
                .filter_map(|(_, line)| fm(&format!(r"mov\.s\s+({REG}),\s*{REG}"), line).map(|m| m.g(1)))
                .filter(|r| saved.contains(r)).collect();
            let read: BTreeSet<String> = after.iter()
                .filter(|(_, line)| ["mov.s ", "add.s ", "mul.s ", "sub.s "].iter().any(|p| line.starts_with(p)))
                .flat_map(|(_, line)| registers(line).into_iter().skip(1)).collect();
            if after.iter().any(|(_, line)| branch_like(line) || line.starts_with("bc1")) {
                out.push(((first.clone(), second.clone()), live.intersection(&read).cloned().collect()));
            }
        }
        out
    }
    // (a dict: a pair seen twice keeps its last sites' registers)
    let other: BTreeMap<Pair, BTreeSet<String>> = sites(candidate).into_iter().collect();
    sites(target).into_iter().filter(|(pair, live)| {
        live.len() == 2 && other.get(pair).map_or(0, BTreeSet::len) == 1
            && rows.iter().any(|r| changed(r) && registers(&r[1]).iter().any(|x| live.contains(x)))
    }).map(|((a, b), _)| (a.chars().collect(), b.chars().collect())).collect()
}

fn narrow_mult(rows: &[Row]) -> bool {
    let changed_rows: Vec<(usize, &Row)> = rows.iter().enumerate().filter(|(_, r)| changed(r)).collect();
    let [(i, row)] = changed_rows.as_slice() else { return false };
    let shape = format!(r"(multu?)\s+({REG}),\s*({REG})");
    let (Some(x), Some(y)) = (fm(&shape, &row[1]), fm(&shape, &row[2])) else { return false };
    if x.g(1) != y.g(1) || (x.g(2), x.g(3)) != (y.g(3), y.g(2)) || x.g(2) == x.g(3) {
        return false;
    }
    let half = rows[i.saturating_sub(9)..*i].iter().any(|r| {
        r[1].starts_with("lhu ") && written(&r[1]).is_some_and(|w| w == x.g(2) || w == x.g(3))
    });
    half && rows[(i + 1).min(rows.len())..(i + 5).min(rows.len())].iter().any(|r| r[1].starts_with("mflo "))
}

fn bias(target: &[Code], candidate: &[Code]) -> bool {
    fn corrections(code: &[Code]) -> Vec<(usize, bool)> {
        let mut out = vec![];
        for (i, (changed, line)) in code.iter().enumerate() {
            let Some(cvt) = fm(&format!(r"cvt\.d\.w\s+({REG}),\s*{REG}"), line) else { continue };
            let window = &code[i.saturating_sub(5)..(i + 14).min(code.len())];
            if !window.iter().any(|(_, op)| starts(r"b(?:ltz|gez|lez|gtz)l?\s", op)) {
                continue;
            }
            let constant = |op: &str| {
                let text: Text = op.chars().collect();
                super::helpers::rx(&[&r"\b(?:0x41f0|16880)\b".chars().collect::<Text>()], 0).search(&text, 0).is_some()
            };
            let pairs: Vec<&Code> = window.iter().enumerate()
                .filter(|(_, (_, op))| three(op).is_some_and(|m| m.g(1) == "add.d" && (m.g(3) == cvt.g(1) || m.g(4) == cvt.g(1))))
                .filter(|(j, _)| window[j.saturating_sub(4)..*j].iter().any(|(_, op)| op.starts_with("ldc1 ") || constant(op)))
                .map(|(_, item)| item).collect();
            if !pairs.is_empty() {
                out.push((pairs.len(), *changed || pairs.iter().any(|(flag, _)| *flag)));
            }
        }
        out
    }
    corrections(target).iter().any(|(n, _)| *n == 1) && corrections(candidate).iter().any(|(n, diff)| *n >= 2 && *diff)
}

fn packed(target: &[Code], candidate: &[Code], big_endian: bool) -> Option<bool> {
    let stride = if big_endian { 3 } else { -3 };
    let blocks = |code: &[Code], left: &str, right: &str| -> Option<Vec<usize>> {
        let mut out = vec![];
        for (i, (_, line)) in code.iter().enumerate() {
            let Some(a) = memory(line).filter(|m| m.g(1) == left) else { continue };
            let start = offset(&a)?;
            let mut pairs = BTreeSet::new();
            for (j, (_, text)) in code.iter().enumerate().skip(i).take(17) {
                let Some(b) = memory(text).filter(|b| b.g(1) == left && b.g(4) == a.g(4)) else { continue };
                let point = offset(&b)?;
                if ![start, start + 4, start + 8].contains(&point) {
                    continue;
                }
                for (_, op) in &code[(j + 1).min(code.len())..(j + 4).min(code.len())] {
                    if let Some(m) = memory(op).filter(|m| m.g(1) == right && m.g(2) == b.g(2) && m.g(4) == b.g(4)) {
                        if offset(&m)? == point + stride {
                            pairs.insert(point);
                            break;
                        }
                    }
                }
            }
            if pairs.len() == 3 {
                out.push(i);
            }
        }
        Some(out)
    };
    let found = |code: &[Code]| -> Option<bool> {
        let stores = blocks(code, "swl", "swr")?;
        Some(blocks(code, "lwl", "lwr")?.iter().any(|a| stores.iter().any(|b| *b >= *a && b - a <= 25)))
    };
    let touched = target.iter().any(|(flag, line)| *flag && ["lwl ", "lwr ", "swl ", "swr "].iter().any(|p| line.starts_with(p)));
    Some(touched && found(target)? && !found(candidate)?)
}

fn zero_calls(target: &[Code], candidate: &[Code]) -> BTreeSet<Text> {
    let mut result = BTreeSet::new();
    for (i, (_, line)) in target.iter().enumerate() {
        let Some(hit) = fm(&format!(r"mtc1\s+\$zero,\s*({REG})"), line) else { continue };
        if fm(SAVED_FP, &hit.g(1)).is_none() {
            continue;
        }
        let region = &target[(i + 1).min(target.len())..(i + 100).min(target.len())];
        for (j, (_, op)) in region.iter().enumerate() {
            let Some(callee) = call(op) else { continue };
            let stores: Vec<M> = region[..(j + 2).min(region.len())].iter().filter_map(|(_, text)| memory(text))
                .filter(|m| m.g(1) == "swc1" && m.g(2) == hit.g(1)).collect();
            let stack: Vec<&M> = stores.iter().filter(|m| m.g(4) == "$sp").collect();
            if stores.len() - stack.len() < 2 || stack.is_empty() || !region[..j].iter().any(|(_, text)| branch_like(text)) {
                continue;
            }
            for (k, (_, peer)) in candidate.iter().enumerate() {
                if peer != op {
                    continue;
                }
                let zeroed = candidate[k.saturating_sub(7)..(k + 2).min(candidate.len())].iter().any(|(flag, text)| {
                    *flag && memory(text).is_some_and(|s| {
                        s.g(1) == "sw" && s.g(2) == "$zero" && s.g(4) == "$sp" && stack.iter().any(|m| m.opt(3) == s.opt(3))
                    })
                });
                if zeroed {
                    result.insert(callee.g(1).chars().collect());
                }
            }
        }
    }
    result
}

fn store_polarity(rows: &[Row], asm: &str) -> bool {
    let (code, labels) = labelled(asm);
    if rows.is_empty() {
        return false;
    }
    for (i, row) in rows[..rows.len() - 1].iter().enumerate() {
        let (a, args) = row[1].split_once(' ').unwrap_or((&row[1], ""));
        let ops: BTreeSet<&str> = [a, opcode(&row[2])].into();
        if !changed(row) || ops != BTreeSet::from(["beql", "bnel"]) || registers(&row[1]) != registers(&row[2]) {
            continue;
        }
        let (Some(lp), Some(rp)) = (three(&rows[i + 1][1]), three(&rows[i + 1][2])) else { continue };
        if lp.g(1) != rp.g(1) || !["andi", "sll", "sra"].contains(&lp.g(1).as_str()) || lp.g(3) == rp.g(3) {
            continue;
        }
        let Some(&entry) = labels.get(last_operand(args)) else { continue };
        if code[entry.min(code.len())..(entry + 12).min(code.len())].iter()
            .any(|(op, values)| (op == "sw" || op == "sh") && registers(values).first() == Some(&lp.g(2)))
        {
            return true;
        }
    }
    false
}

fn key_stages(target: &[Code], candidate: &[Code]) -> Option<BTreeSet<[i128; 5]>> {
    fn sites(code: &[Code], interleaved: bool) -> Option<BTreeSet<[i128; 5]>> {
        let mut out = BTreeSet::new();
        for (i, (_, line)) in code.iter().enumerate() {
            let Some(shift) = three(line).filter(|m| m.g(1) == "srl" && is_num(&m.g(4))) else { continue };
            let region = &code[i.saturating_sub(5)..(i + 15).min(code.len())];
            let loads: Vec<(usize, M)> = region.iter().enumerate().filter_map(|(j, (_, text))| memory(text).filter(|m| m.g(1) == "lbu").map(|m| (j, m))).collect();
            if loads.len() != 2 || loads[0].1.g(4) != loads[1].1.g(4) {
                continue;
            }
            let mut shifts = vec![];
            for (j, m) in &loads {
                let matched = region.iter().enumerate().skip(j + 1)
                    .find_map(|(k, (_, text))| three(text).filter(|s| s.g(1) == "sll" && s.g(3) == m.g(2) && is_num(&s.g(4))).map(|s| (k, s.g(4))));
                if let Some((k, by)) = matched {
                    shifts.push((k, int(&by)?));
                }
            }
            if shifts.len() == 2 && shifts[0].0 != shifts[1].0 && (shifts[0].0 < loads[1].0) == interleaved
                && region.iter().filter(|(_, text)| text.starts_with("or ")).count() >= 2
            {
                out.insert([int(&shift.g(4))?, offset(&loads[0].1)?, shifts[0].1, offset(&loads[1].1)?, shifts[1].1]);
            }
        }
        Some(out)
    }
    Some(sites(target, true)?.intersection(&sites(candidate, false)?).copied().collect())
}

fn float_stores(target: &[Code], candidate: &[Code]) -> bool {
    type Site = (Option<String>, Vec<Option<String>>);
    fn sites(code: &[Code], interleaved: bool) -> BTreeSet<Site> {
        let mut out = BTreeSet::new();
        for (i, (_, line)) in code.iter().enumerate() {
            let Some(load) = memory(line).filter(|m| m.g(1) == "lwc1") else { continue };
            let region = &code[(i + 1).min(code.len())..(i + 16).min(code.len())];
            let Some((j, op)) = region.iter().enumerate().find_map(|(j, (_, text))| three(text).filter(|m| m.g(1) == "sub.s" && m.g(3) == load.g(2)).map(|m| (j, m))) else { continue };
            let stores: Vec<(usize, M)> = region.iter().enumerate().filter_map(|(k, (_, text))| memory(text).filter(|m| m.g(4) == load.g(4)).map(|m| (k, m))).collect();
            let out_store = stores.iter().find(|(_, m)| m.g(1) == "swc1" && m.g(2) == op.g(2) && m.opt(3) == load.opt(3)).map(|(k, _)| *k);
            let half: Vec<(usize, Option<String>)> = stores.iter().filter(|(_, m)| m.g(1) == "sh" && m.opt(3) != load.opt(3)).map(|(k, m)| (*k, m.opt(3))).collect();
            let Some(stored) = out_store else { continue };
            if half.len() == 2 && j < stored && (if interleaved { half.iter().all(|(k, _)| *k < j) } else { j < half[0].0 }) {
                out.insert((load.opt(3), half.into_iter().map(|(_, o)| o).collect()));
            }
        }
        out
    }
    sites(target, true).intersection(&sites(candidate, false)).next().is_some()
}

/// What the measurement supports, in the order `proposals` asks for the rewrites (the Python's `evidence` tuple, the
/// resolver-only `adjacent_call` left out).
pub fn evidence(rows: &[Row], target: &[Code], candidate: &[Code], asm: &str, big_endian: bool, flags: &[String]) -> Option<Vec<Evidence>> {
    let mut found = vec![];
    if edges(rows, asm)? {
        found.push(Evidence::IncrementEdge);
    }
    let calls = float_calls(rows, target, candidate);
    if !calls.is_empty() {
        found.push(Evidence::FloatCallReuse(calls));
    }
    if narrow_mult(rows) {
        found.push(Evidence::NarrowMultiply);
    }
    if bias(target, candidate) {
        found.push(Evidence::DuplicateBias);
    }
    if !flags.iter().any(|flag| flag == "-fstrict-aliasing") && packed(target, candidate, big_endian)? {
        found.push(Evidence::PackedCopy);
    }
    let zeros = zero_calls(target, candidate);
    if !zeros.is_empty() {
        found.push(Evidence::SavedFloatZero(zeros));
    }
    if store_polarity(rows, asm) {
        found.push(Evidence::ExchangeStoreArms);
    }
    let keys = key_stages(target, candidate)?;
    if !keys.is_empty() {
        found.push(Evidence::PackedKey(keys));
    }
    if float_stores(target, candidate) {
        found.push(Evidence::InterleavedField);
    }
    Some(found)
}

/// `proposals(source, name, header, rows, target, candidate, asm, big_endian=, flags=)` with no resolver.
#[allow(clippy::too_many_arguments)]
pub fn proposals(source: &str, name: &str, header: &str, rows: &[Row], target: &[Code], candidate: &[Code], asm: &str, big_endian: bool,
                 flags: &[String]) -> Option<Vec<(String, Text)>> {
    let found = evidence(rows, target, candidate, asm, big_endian, flags)?;
    let chars = |t: &str| -> Text { t.chars().collect() };
    repairs::variants(&chars(source), &chars(name), &chars(header), &found)
}

fn describe(evidence: &Evidence) -> String {
    use super::fmt::{list, s};
    let t = |x: &str| s(&x.chars().collect::<Text>());
    let (name, values) = match evidence {
        Evidence::IncrementEdge => ("increment_edge", "[]".into()),
        Evidence::FloatCallReuse(v) => ("float_call_reuse", list(&v.iter().collect::<Vec<_>>(), |(a, b)| format!("[{},{}]", s(a), s(b)))),
        Evidence::NarrowMultiply => ("narrow_multiply", "[]".into()),
        Evidence::DuplicateBias => ("duplicate_bias", "[]".into()),
        Evidence::PackedCopy => ("packed_copy", "[]".into()),
        Evidence::SavedFloatZero(v) => ("saved_float_zero", list(&v.iter().collect::<Vec<_>>(), |x| s(x))),
        Evidence::ExchangeStoreArms => ("exchange_store_arms", "[]".into()),
        Evidence::PackedKey(v) => ("packed_key", list(&v.iter().collect::<Vec<_>>(), |k| format!("[{}]", k.iter().map(i128::to_string).collect::<Vec<_>>().join(",")))),
        Evidence::InterleavedField => ("interleaved_field", "[]".into()),
        Evidence::AdjacentCall(_) => ("adjacent_call", "[]".into()),
    };
    format!("[{},{values}]", t(name))
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::cs;
    use super::fmt::{items, list, s, text, tuple};
    let function = name.strip_prefix("target_edge_diff_repairs.")?;
    if function != "proposals" && function != "evidence" {
        return None;
    }
    // (source, name, header, rows, target, candidate, asm, big_endian, flags)
    let ni = || Some("ni".to_string());
    if a.len() != 9 || a[..6].iter().any(|x| *x == "none") {
        return ni();
    }
    let string = |x: &str| -> String { text(x).iter().collect() };
    let mut rows = vec![];
    for row in items(a[3]) {
        let cells = items(row);
        if cells.len() != 3 || cells.iter().any(|c| *c == "none" || c.starts_with('[')) {
            return ni();
        }
        rows.push([string(cells[0]), string(cells[1]), string(cells[2])]);
    }
    let code = |x: &str| -> Option<Vec<Code>> {
        items(x).into_iter().map(|pair| {
            let cells = items(pair);
            let flag = match *cells.first()? { "1" | "true" | "b:1" => true, "0" | "false" | "b:0" => false, _ => return None };
            (cells.len() == 2 && !cells[1].starts_with('[') && cells[1] != "none").then(|| (flag, string(cells[1])))
        }).collect()
    };
    let (Some(target), Some(candidate)) = (code(a[4]), code(a[5])) else { return ni() };
    let asm = if a[6] == "none" { String::new() } else { string(a[6]) };
    let big_endian = matches!(a[7], "1" | "true" | "b:1");
    let flags: Vec<String> = if a[8] == "none" { vec![] } else { items(a[8]).into_iter().map(string).collect() };
    if function == "evidence" {
        return Some(match evidence(&rows, &target, &candidate, &asm, big_endian, &flags) {
            Some(found) => format!("[{}]", found.iter().map(describe).collect::<Vec<_>>().join(",")),
            None => "ni".into(),
        });
    }
    Some(match proposals(&string(a[0]), &string(a[1]), &string(a[2]), &rows, &target, &candidate, &asm, big_endian, &flags) {
        Some(pairs) => list(&pairs, |(family, source)| tuple(&[s(&cs(family)), s(source)])),
        None => "ni".into(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(marker: &str, left: &str, right: &str) -> Row {
        [marker.into(), left.into(), right.into()]
    }

    fn code(rows: &[Row], side: usize) -> Vec<Code> {
        rows.iter().filter(|r| !r[side].is_empty()).map(|r| (r[0] != " ", r[side].clone())).collect()
    }

    fn names(rows: &[Row], asm: &str) -> Vec<&'static str> {
        evidence(rows, &code(rows, 1), &code(rows, 2), asm, true, &["-O2".into()]).unwrap().iter().map(|e| match e {
            Evidence::IncrementEdge => "increment_edge",
            Evidence::FloatCallReuse(_) => "float_call_reuse",
            Evidence::NarrowMultiply => "narrow_multiply",
            Evidence::DuplicateBias => "duplicate_bias",
            Evidence::PackedCopy => "packed_copy",
            Evidence::SavedFloatZero(_) => "saved_float_zero",
            Evidence::ExchangeStoreArms => "exchange_store_arms",
            Evidence::PackedKey(_) => "packed_key",
            Evidence::InterleavedField => "interleaved_field",
            Evidence::AdjacentCall(_) => "adjacent_call",
        }).collect()
    }

    #[test]
    fn a_swapped_multiply_of_a_halfword_is_narrow_multiply_evidence() {
        let rows = [row(" ", "lhu $a0, 0($a1)", "lhu $a0, 0($a1)"), row("r", "multu $a0, $a2", "multu $a2, $a0"),
                    row(" ", "mflo $v0", "mflo $v0")];
        assert_eq!(names(&rows, ""), vec!["narrow_multiply"]);
    }

    #[test]
    fn a_likely_branch_back_to_a_compare_of_the_counter_is_increment_edge_evidence() {
        let rows = [row("r", "bnel $a0, $a1, .L1", "bne $a0, $a1, .L1"), row(" ", "addiu $a0, $a0, 1", "andi $v0, $a0, 255")];
        let asm = ".L0:\n    nop\n.L1:\n    slt $v1, $a2, $a0\n    bnez $v1, .L0\n";
        assert_eq!(names(&rows, asm), vec!["increment_edge"]);
        assert_eq!(names(&rows, ""), Vec::<&str>::new());
    }

    #[test]
    fn odd_shapes_hand_back() {
        assert_eq!(dispatch("target_edge_diff_repairs.proposals", &["u:x"]), Some("ni".into()));
        assert_eq!(dispatch("target_edge_diff_repairs.other", &[]), None);
    }
}
