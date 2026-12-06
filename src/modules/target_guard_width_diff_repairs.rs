//! `target_guard_width_diff_repairs.proposals`: decompdecomp's measured MIPS witnesses for `target_guard_width_repairs`
//! (app/target_guard_width_diff_repairs.py), the third app-side sub-router of the KMC GCC path of its
//! `diff_gated_repairs.proposals` to move here (after `target_schedule_diff_repairs` and `target_edge_diff_repairs`). It reads
//! the difference rows, both instruction lists and the target's assembly, decides which of `target_guard_width_repairs`'
//! rewrites the measurement supports and asks that module for them, in the Python's order.
//!
//! Only the passes' inputs: no symbol resolver. The Python's `mask_literal` witness needs one (a `%lo` symbol's address), and the
//! saved-draft and draft-restart passes give none, so here it never fires, as there. decompdecomp's
//! tests/test_target_guard_width_diff_rust.py compares the answers with the Python's. `None` (`ni`) where the Python would
//! raise or work with an integer wider than 128 bits.
use super::target_edge_diff_repairs::{call, labelled, last_operand, offset};
use super::target_guard_width_repairs::{self as repairs, Evidence};
use super::target_schedule_diff_repairs::{
    add, branch, branch_like, fm, int, is_num, memory, registers, sext16, three, value, Code, Row, REG,
};
use std::collections::{BTreeMap, BTreeSet};

type Text = Vec<char>;

fn moved(line: &str) -> Option<super::target_schedule_diff_repairs::M> {
    fm(&format!(r"move\s+({REG}),\s*({REG})"), line)
}

fn changed(row: &Row) -> bool {
    row[0] != " "
}

fn nonnull(target: &[Code], candidate: &[Code]) -> bool {
    for i in 0..target.len().saturating_sub(2) {
        let load = memory(&target[i].1);
        let (op, args) = branch(&target[i + 1].1);
        let copy = moved(&target[i + 2].1);
        let (Some(load), Some(copy)) = (load.filter(|m| m.g(1) == "lw"), copy) else { continue };
        let pair: BTreeSet<&str> = args.iter().take(2).map(String::as_str).collect();
        let register = load.g(2);
        let wanted: BTreeSet<&str> = [register.as_str(), "$zero"].into();
        if !(op == "beq" || op == "bne") || args.len() != 3 || pair != wanted
            || copy.g(2) != load.g(2) || copy.g(1) == copy.g(2)
        {
            continue;
        }
        let uses = target[(i + 3).min(target.len())..(i + 12).min(target.len())].iter()
            .filter(|(_, text)| memory(text).is_some_and(|m| m.g(4) == copy.g(1))).count();
        if uses < 2 {
            continue;
        }
        for j in 0..candidate.len().saturating_sub(2) {
            let (flag, text) = &candidate[j];
            let Some(peer) = memory(text) else { continue };
            let next = &candidate[j + 1].1;
            if peer.g(1) == "lw" && peer.g(2) == copy.g(1) && (peer.g(4), peer.opt(3)) == (load.g(4), load.opt(3))
                && (next.starts_with("beq") || next.starts_with("bne")) && registers(next).contains(&copy.g(1))
                && (*flag || target[i + 1..i + 3].iter().any(|(f, _)| *f))
            {
                return true;
            }
        }
    }
    false
}

fn fallthrough(rows: &[Row], asm: &str) -> bool {
    if asm.is_empty() {
        return false;
    }
    let (code, labels) = labelled(asm);
    let changed_lines: BTreeSet<&str> = rows.iter().filter(|r| changed(r)).map(|r| r[1].as_str()).collect();
    for (i, (op, args)) in code.iter().enumerate() {
        if !["bc1t", "bc1f", "bc1tl", "bc1fl"].contains(&op.as_str()) {
            continue;
        }
        let join = labels.get(args).map_or(-1, |&j| j as isize);
        if !((i as isize) + 2 < join && join <= ((i + 7).min(code.len())) as isize) {
            continue;
        }
        let join = join as usize;
        for j in (i + 2)..join {
            let line = format!("{} {}", code[j].0, code[j].1);
            let Some(load) = memory(&line).filter(|m| m.g(1) == "lwc1") else { continue };
            let compare = code[join..(join + 4).min(code.len())].iter()
                .any(|(name, operands)| name.starts_with("c.") && name.ends_with(".s") && registers(operands).contains(&load.g(2)));
            let prior = code[i.saturating_sub(8)..i].iter().any(|(a, b)| format!("{a} {b}") == line);
            if compare && prior && (changed_lines.contains(line.as_str()) || changed_lines.contains(format!("{op} {args}").as_str())) {
                return true;
            }
        }
    }
    false
}

fn mask_or(target: &[Code], candidate: &[Code]) -> Option<BTreeSet<(i128, i128)>> {
    type Site = ((i128, i128), bool);
    fn sites(code: &[Code], normalized: bool) -> Option<Vec<Site>> {
        let mut out = vec![];
        for (i, (_, line)) in code.iter().enumerate() {
            let Some(combine) = three(line).filter(|m| m.g(1) == "or" && m.g(3) != m.g(4)) else { continue };
            let mut masks: BTreeMap<String, (i128, bool, bool)> = BTreeMap::new();
            for (changed, op) in &code[i.saturating_sub(5)..i] {
                let Some(m) = three(op) else { continue };
                let previous = masks.get(&m.g(4)).copied();
                if m.g(1) == "andi" && is_num(&m.g(4)) {
                    masks.insert(m.g(2), (int(&m.g(4))?, false, *changed));
                } else if m.g(1) == "sltu" && m.g(3) == "$zero" && previous.is_some() {
                    let p = previous.unwrap();
                    masks.insert(m.g(2), (p.0, true, p.2 || *changed));
                } else {
                    masks.remove(&m.g(2));
                }
            }
            let (Some(a), Some(b)) = (masks.get(&combine.g(3)), masks.get(&combine.g(4))) else { continue };
            let tested = code[(i + 1).min(code.len())..(i + 4).min(code.len())].iter()
                .any(|(_, op)| branch_like(op) && registers(op).contains(&combine.g(2)));
            if a.1 == normalized && b.1 == normalized && tested {
                out.push(((a.0, b.0), a.2 || b.2));
            }
        }
        Some(out)
    }
    let plain: BTreeSet<(i128, i128)> = sites(candidate, false)?.into_iter().map(|(m, _)| m).collect();
    Some(sites(target, true)?.into_iter().filter(|(m, changed)| *changed && plain.contains(m)).map(|(m, _)| m).collect())
}

fn unbiased(target: &[Code], candidate: &[Code], asm: &str) -> Option<bool> {
    if asm.is_empty() {
        return Some(false);
    }
    let (code, labels) = labelled(asm);
    if !code.iter().enumerate().any(|(i, (op, args))| branch_like(&format!("{op} ")) && labels.get(last_operand(args)).copied().unwrap_or(i) < i) {
        return Some(false);
    }
    let stores = |code: &[Code]| -> Option<Vec<(usize, String, String, i128)>> {
        code.iter().enumerate().filter_map(|(i, (_, line))| memory(line).filter(|m| ["sb", "sh", "sw"].contains(&m.g(1).as_str()) && m.g(4) != "$sp").map(|m| (i, m)))
            .map(|(i, m)| Some((i, m.g(1), m.g(4), offset(&m)?))).collect()
    };
    let (left, right) = (stores(target)?, stores(candidate)?);
    for pair in left.windows(2) {
        let (a, b) = (&pair[0], &pair[1]);
        if a.2 != b.2 || a.3 == b.3 || b.0 - a.0 > 10 {
            continue;
        }
        let mut stride = BTreeSet::new();
        for (_, line) in &target[(b.0 + 1).min(target.len())..(b.0 + 6).min(target.len())] {
            if let Some(m) = add(line).filter(|m| m.g(1) == m.g(2) && m.g(1) == a.2) {
                let step = sext16(&m.g(3))?;
                if step > 0 {
                    stride.insert(step);
                }
            }
        }
        if stride.is_empty() {
            continue;
        }
        for other in right.windows(2) {
            let (x, y) = (&other[0], &other[1]);
            let n = a.3 - x.3;
            if !(0 < n && n <= 4096) || (&a.1, &b.1) != (&x.1, &y.1) || x.2 != y.2 || b.3 - y.3 != n || !target[a.0..=b.0].iter().any(|(f, _)| *f) {
                continue;
            }
            let mut setup = false;
            for (_, line) in &candidate[x.0.saturating_sub(20)..x.0] {
                if let Some(m) = add(line).filter(|m| m.g(1) == x.2) {
                    if sext16(&m.g(3))? == n {
                        setup = true;
                        break;
                    }
                }
            }
            let mut moves = false;
            for (_, line) in &candidate[(y.0 + 1).min(candidate.len())..(y.0 + 6).min(candidate.len())] {
                if let Some(m) = add(line).filter(|m| m.g(1) == m.g(2) && m.g(1) == x.2) {
                    if stride.contains(&sext16(&m.g(3))?) {
                        moves = true;
                        break;
                    }
                }
            }
            if setup && moves {
                return Some(true);
            }
        }
    }
    Some(false)
}

fn byte_flag(rows: &[Row]) -> bool {
    for i in 0..rows.len().saturating_sub(3) {
        let row = &rows[i];
        let (Some(a), Some(b)) = (three(&row[1]), three(&row[2])) else { continue };
        if !changed(row) || a.g(1) != b.g(1) || a.g(1) != "andi" || !(a.g(4) == "1" || a.g(4) == "0x1") || a.g(4) != b.g(4) {
            continue;
        }
        let after: Vec<&str> = rows[i + 1..i + 4].iter().map(|r| r[1].as_str()).collect();
        let (Some(copy), Some(mask)) = (moved(after[0]), three(after[1])) else { continue };
        if fm(r"\$s[0-7]", &copy.g(1)).is_some() && copy.g(1) == b.g(2) && copy.g(2) == a.g(2) && mask.g(1) == "andi" && mask.g(3) == a.g(2)
            && (mask.g(4) == "255" || mask.g(4) == "0xff") && branch_like(after[2]) && registers(after[2]).contains(&mask.g(2))
        {
            return true;
        }
    }
    false
}

fn guard_immediate(target: &[Code], candidate: &[Code]) -> Option<BTreeSet<i128>> {
    let mut values = BTreeSet::new();
    for i in 0..target.len().saturating_sub(4) {
        let (op, args) = branch(&target[i].1);
        if op != "beq" || args.len() != 3 || !args[..2].iter().any(|a| a == "$zero") {
            continue;
        }
        let found = value(&target[i + 1].1).ok()?;
        let callee = target[i.saturating_sub(5)..i].iter().rev().find_map(|(_, text)| call(text).map(|m| m.g(1)));
        let (Some(found), Some(callee)) = (found, callee) else { continue };
        if !(0 < found.1 && found.1 < 256) {
            continue;
        }
        let stores: Vec<_> = target[i + 2..(i + 10).min(target.len())].iter().filter_map(|(_, text)| memory(text))
            .filter(|m| m.g(1) == "sh" || m.g(1) == "sb").collect();
        if stores.first().is_none_or(|m| m.g(1) != "sh") || stores.iter().filter(|m| m.g(1) == "sb" && m.g(2) == found.0).count() < 2 {
            continue;
        }
        for j in 0..candidate.len().saturating_sub(1) {
            if candidate[j].1 != format!("jal {callee}") {
                continue;
            }
            for k in (j + 2)..(j + 7).min(candidate.len() - 1) {
                let (flag, text) = &candidate[k];
                if ["beq", "beql"].contains(&branch(text).0.as_str()) && candidate[k + 1].1 != target[i + 1].1
                    && (*flag || candidate[k + 1].0 || target[i + 1].0)
                {
                    values.insert(found.1);
                }
            }
        }
    }
    Some(values)
}

fn entry_seed(target: &[Code], candidate: &[Code]) -> Option<BTreeSet<i128>> {
    let mut values = BTreeSet::new();
    for i in 0..target.len().saturating_sub(2) {
        let Some(cmp) = three(&target[i].1).filter(|m| m.g(1) == "sltu") else { continue };
        if !branch_like(&target[i + 1].1) {
            continue;
        }
        let mut first = None;
        for (_, text) in target[i.saturating_sub(5)..i].iter().rev() {
            if let Some(v) = value(text).ok()?.filter(|v| v.0 == cmp.g(3)) {
                first = Some(v);
                break;
            }
        }
        let second = value(&target[i + 2].1).ok()?;
        let (Some(first), Some(second)) = (first, second) else { continue };
        if !(0 < first.1 && first.1 < 256) || first.1 != second.1 || first.0 == second.0 {
            continue;
        }
        if !registers(&target[i + 1].1).contains(&cmp.g(2)) || !target[i + 2].0 {
            continue;
        }
        let mut counted = false;
        for (_, text) in &target[(i + 3).min(target.len())..(i + 30).min(target.len())] {
            if let Some(m) = add(text).filter(|m| m.g(1) == m.g(2) && m.g(1) == second.0) {
                if sext16(&m.g(3))? == 1 {
                    counted = true;
                    break;
                }
            }
        }
        if !counted {
            continue;
        }
        for (j, (_, text)) in candidate.iter().enumerate() {
            if three(text).is_none_or(|p| p.g(1) != "sltu") {
                continue;
            }
            let mut seen = 0;
            for (_, x) in &candidate[j.saturating_sub(5)..(j + 3).min(candidate.len())] {
                if value(x).ok()?.is_some_and(|v| v.1 == first.1) {
                    seen += 1;
                }
            }
            if seen == 1 {
                values.insert(first.1);
            }
        }
    }
    Some(values)
}

fn ordinary_word(rows: &[Row]) -> bool {
    for i in 0..rows.len().saturating_sub(1) {
        let (Some(a), Some(b)) = (memory(&rows[i][1]), memory(&rows[i][2])) else { continue };
        if a.g(1) != b.g(1) || a.g(1) != "lhu" || a.g(4) != "$sp" || (a.g(4), a.opt(3)) != (b.g(4), b.opt(3)) {
            continue;
        }
        let next = &rows[i + 1];
        if changed(next) && !next[1].starts_with("andi ")
            && three(&next[2]).is_some_and(|m| m.g(1) == "andi" && m.g(3) == b.g(2) && (m.g(4) == "65535" || m.g(4) == "0xffff"))
        {
            return true;
        }
    }
    false
}

fn signed_adjust(rows: &[Row]) -> Option<bool> {
    for (i, row) in rows.iter().enumerate() {
        if !(row[1].starts_with("bltz ") || row[1].starts_with("bgez ")) || row[1] != row[2] {
            continue;
        }
        let region = &rows[(i + 1).min(rows.len())..(i + 10).min(rows.len())];
        for (j, r) in region.iter().enumerate() {
            let (Some(a), Some(b)) = (add(&r[1]), add(&r[2])) else { continue };
            if !changed(r) || a.g(1) != a.g(2) || b.g(1) == b.g(2) || sext16(&a.g(3))? != -1 || sext16(&b.g(3))? != -1 {
                continue;
            }
            let negation = region[(j + 1).min(region.len())..(j + 4).min(region.len())].iter().any(|r| {
                three(&r[1]).is_some_and(|m| m.g(1) == "subu" && m.g(3) == "$zero" && m.g(4) == m.g(2) && m.g(2) == a.g(1))
                    && r[2].starts_with("subu ")
            });
            let store = region[(j + 1).min(region.len())..].iter().any(|r| match (memory(&r[1]), memory(&r[2])) {
                (Some(m), Some(n)) => m.g(1) == "sb" && n.g(1) == "sb" && m.g(2) == a.g(1) && (m.opt(3), m.g(4)) == (n.opt(3), n.g(4)),
                _ => false,
            });
            if negation && store {
                return Some(true);
            }
        }
    }
    Some(false)
}

/// What the measurement supports, in the order `proposals` asks for the rewrites (the Python's `evidence` tuple, the
/// resolver-only `mask_literal` left out).
pub fn evidence(rows: &[Row], target: &[Code], candidate: &[Code], asm: &str) -> Option<Vec<Evidence>> {
    let mut found = vec![];
    if nonnull(target, candidate) {
        found.push(Evidence::NonnullPointer);
    }
    if fallthrough(rows, asm) {
        found.push(Evidence::FallthroughFloat);
    }
    let masks = mask_or(target, candidate)?;
    if !masks.is_empty() {
        found.push(Evidence::NormalizedMaskOr(masks));
    }
    if unbiased(target, candidate, asm)? {
        found.push(Evidence::UnbiasedCursor);
    }
    if byte_flag(rows) {
        found.push(Evidence::EmbeddedFlag);
    }
    let immediates = guard_immediate(target, candidate)?;
    if !immediates.is_empty() {
        found.push(Evidence::NullImmediate(immediates));
    }
    let seeds = entry_seed(target, candidate)?;
    if !seeds.is_empty() {
        found.push(Evidence::SplitSeed(seeds));
    }
    if ordinary_word(rows) {
        found.push(Evidence::OrdinaryHalfword);
    }
    if signed_adjust(rows)? {
        found.push(Evidence::SignedAdjust);
    }
    Some(found)
}

/// `proposals(source, name, header, rows, target, candidate, asm)` with no resolver.
pub fn proposals(source: &str, name: &str, header: &str, rows: &[Row], target: &[Code], candidate: &[Code], asm: &str) -> Option<Vec<(String, Text)>> {
    let found = evidence(rows, target, candidate, asm)?;
    let chars = |t: &str| -> Text { t.chars().collect() };
    repairs::variants(&chars(source), &chars(name), &chars(header), &found)
}

fn describe(evidence: &Evidence) -> String {
    use super::fmt::{list, s};
    let ints = |v: &BTreeSet<i128>| list(&v.iter().collect::<Vec<_>>(), |n| n.to_string());
    let (name, values) = match evidence {
        Evidence::NonnullPointer => ("nonnull_pointer", "[]".into()),
        Evidence::FallthroughFloat => ("fallthrough_float", "[]".into()),
        Evidence::MaskLiteral(_) => ("mask_literal", "[]".into()),
        Evidence::NormalizedMaskOr(v) => ("normalized_mask_or", list(&v.iter().collect::<Vec<_>>(), |(a, b)| format!("[{a},{b}]"))),
        Evidence::UnbiasedCursor => ("unbiased_cursor", "[]".into()),
        Evidence::EmbeddedFlag => ("embedded_flag", "[]".into()),
        Evidence::NullImmediate(v) => ("null_immediate", ints(v)),
        Evidence::SplitSeed(v) => ("split_seed", ints(v)),
        Evidence::OrdinaryHalfword => ("ordinary_halfword", "[]".into()),
        Evidence::SignedAdjust => ("signed_adjust", "[]".into()),
    };
    format!("[{},{values}]", s(&name.chars().collect::<Text>()))
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::cs;
    use super::fmt::{items, list, s, text, tuple};
    let function = name.strip_prefix("target_guard_width_diff_repairs.")?;
    if function != "proposals" && function != "evidence" {
        return None;
    }
    // (source, name, header, rows, target, candidate, asm)
    let ni = || Some("ni".to_string());
    if a.len() != 7 || a[..6].iter().any(|x| *x == "none") {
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
    if function == "evidence" {
        return Some(match evidence(&rows, &target, &candidate, &asm) {
            Some(found) => format!("[{}]", found.iter().map(describe).collect::<Vec<_>>().join(",")),
            None => "ni".into(),
        });
    }
    Some(match proposals(&string(a[0]), &string(a[1]), &string(a[2]), &rows, &target, &candidate, &asm) {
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

    #[test]
    fn a_masked_stack_halfword_the_target_reads_plainly_is_ordinary_halfword_evidence() {
        let rows = [row(" ", "lhu $a0, 16($sp)", "lhu $a0, 16($sp)"), row("r", "addu $v0, $a0, $a1", "andi $a0, $a0, 65535")];
        let found = evidence(&rows, &code(&rows, 1), &code(&rows, 2), "").unwrap();
        assert!(matches!(found.as_slice(), [Evidence::OrdinaryHalfword]));
    }

    #[test]
    fn odd_shapes_hand_back() {
        assert_eq!(dispatch("target_guard_width_diff_repairs.proposals", &["u:x"]), Some("ni".into()));
        assert_eq!(dispatch("target_guard_width_diff_repairs.other", &[]), None);
    }
}
