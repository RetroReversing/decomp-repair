//! `target_conversion_diff_repairs.proposals`: conversion and scheduling witnesses from measured MIPS differences
//! (`app/target_conversion_diff_repairs.py`), ported to Rust for the KMC GCC diff-gated router.
use super::cs;
use super::helpers::rx;
use super::pattern_repairs::group;
use super::target_conversion_order_repairs::{self as repairs, Evidence};
use super::target_edge_diff_repairs::{call, labelled};
use super::target_schedule_diff_repairs::{
    branch_like, fm, int, is_num, memory, registers, starts, value, Code, Row, M, NUM, REG, SYMBOL,
};
use std::collections::{BTreeMap, BTreeSet};

type Text = Vec<char>;

const FPR: &str = r"\$(?:f\d+|f[astv]\d+)";
const SAVED_FP: &str = r"\$(?:fs\d+|f(?:2[0-9]|3[01]))";

fn transfer(line: &str) -> bool {
    starts(r"(?:b\w*|j\w*)\s", line)
}

fn xor_insn(line: &str) -> Option<M> {
    fm(&format!(r"xori\s+({REG}),\s*({REG}),\s*({NUM})"), line)
}

fn nonzero_insn(line: &str) -> Option<M> {
    fm(&format!(r"sltu\s+({REG}),\s*\$zero,\s*({REG})"), line)
}

fn convert_insn(line: &str) -> Option<M> {
    fm(&format!(r"trunc\.w\.s\s+({FPR}),\s*({FPR})"), line)
}

fn mfc_insn(line: &str) -> Option<M> {
    fm(&format!(r"mfc1\s+({REG}),\s*({FPR})"), line)
}

fn fop_insn(line: &str) -> Option<M> {
    fm(&format!(r"(?:mul|div)\.([sd])\s+({FPR}),\s*({FPR}),\s*({FPR})"), line)
}

fn shift_insn(line: &str) -> Option<M> {
    fm(&format!(r"srl\s+({REG}),\s*({REG}),\s*({NUM})"), line)
}

fn reloc_insn(line: &str) -> Option<M> {
    fm(&format!(r"(?:ldc1|lb|lbu|addiu)\s+({REG}),\s*%lo\(({SYMBOL})\)\(({REG})\)"), line)
}

fn fprs(line: &str) -> Vec<String> {
    let text: Text = line.chars().collect();
    rx(&[&FPR.chars().collect::<Text>()], 0)
        .find_all(&text)
        .iter()
        .map(|m| group(&text, m, 0).iter().collect())
        .collect()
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

fn inequalities(target: &[Code], candidate: &[Code], asm: &str) -> Option<BTreeSet<(Text, i128)>> {
    if asm.is_empty() {
        return Some(BTreeSet::new());
    }
    let mut has_cand = false;
    for (changed, line) in candidate {
        if *changed && (xor_insn(line).is_some() || nonzero_insn(line).is_some() || value(line).ok()?.is_some()) {
            has_cand = true;
            break;
        }
    }
    if !has_cand {
        return Some(BTreeSet::new());
    }
    let (instructions, labels) = labelled(asm);
    let code: Vec<String> = instructions.iter().map(|(op, args)| format!("{op} {args}").trim().to_string()).collect();
    let changed: BTreeSet<&str> = target.iter().filter(|(f, _)| *f).map(|(_, l)| l.as_str()).collect();
    let boolean = |start: usize, end: usize| -> Option<BTreeMap<(String, i128), bool>> {
        let mut out = BTreeMap::new();
        if end < 2 || start >= end - 1 {
            return Some(out);
        }
        for index in start..end - 1 {
            let Some(xor) = xor_insn(&code[index]) else { continue };
            let mut test_index = index + 1;
            if code[test_index].starts_with("b ") || code[test_index].starts_with("j ") {
                test_index += 1;
            }
            if test_index >= end {
                continue;
            }
            if let Some(test) = nonzero_insn(&code[test_index]) {
                if xor.g(1) == test.g(2) {
                    let hit = changed.contains(code[index].as_str()) || changed.contains(code[test_index].as_str());
                    out.insert((xor.g(2), int(&xor.g(3))?), hit);
                }
            }
        }
        Some(out)
    };
    let mut result = BTreeSet::new();
    for (i, line) in code.iter().enumerate() {
        if !branch_like(line) {
            continue;
        }
        let Some(&alternative) = labels.get(line.rsplit(',').next().unwrap_or("").trim()) else { continue };
        if !(i + 3 < alternative && alternative <= (i + 20).min(code.len())) {
            continue;
        }
        for j in (i + 2)..alternative {
            let Some(callee) = call(&code[j]) else { continue };
            if !candidate.iter().any(|(_, l)| l == &code[j]) {
                continue;
            }
            let join = instructions[(j + 2).min(alternative)..alternative]
                .iter()
                .find(|(op, _)| op == "b" || op == "j")
                .and_then(|(_, dest)| labels.get(dest).copied());
            let Some(join) = join else { continue };
            if !(alternative + 1 < join && join <= (alternative + 12).min(code.len())) {
                continue;
            }
            let first = boolean(i + 2, alternative)?;
            let other = boolean(alternative, join)?;
            for (key, &f1) in &first {
                if let Some(&f2) = other.get(key) {
                    if f1 || f2 {
                        result.insert((cs(&callee.g(1)), key.1));
                    }
                }
            }
        }
    }
    Some(result)
}

fn argument_positions(rows: &[Row]) -> Vec<usize> {
    let mut positions: BTreeSet<usize> = BTreeSet::new();
    let mut conversions: BTreeSet<(String, String)> = BTreeSet::new();
    for row in rows {
        let (marker, left, right) = (&row[0], &row[1], &row[2]);
        if let (Some(first), Some(second)) = (convert_insn(left), convert_insn(right)) {
            conversions.insert((first.g(1), second.g(1)));
        }
        if let (Some(a), Some(b)) = (mfc_insn(left), mfc_insn(right)) {
            let pair = (a.g(2), b.g(2));
            if !conversions.remove(&pair) {
                continue;
            }
            if marker != " " && fm(r"\$a[0-3]", &a.g(1)).is_some() && fm(r"\$a[0-3]", &b.g(1)).is_none() {
                positions.insert(a.g(1).chars().last().unwrap().to_digit(10).unwrap() as usize);
            }
        }
    }
    if positions.len() >= 2
        && rows.iter().any(|r| {
            r[0] != " "
                && !r[2].is_empty()
                && (r[1].starts_with("sll ") || r[1].starts_with("or "))
                && r[1].split_whitespace().next() == r[2].split_whitespace().next()
        })
    {
        positions.into_iter().collect()
    } else {
        vec![]
    }
}

fn product_precision(rows: &[Row]) -> Option<Text> {
    let mut pairs: BTreeSet<(String, String)> = BTreeSet::new();
    let mut products: Vec<(String, String, String, String)> = vec![];
    for row in rows {
        let (marker, left, right) = (&row[0], &row[1], &row[2]);
        if marker == " " {
            continue;
        }
        let (x, y) = (registers(left), registers(right));
        if x.len() != y.len() || left.is_empty() || right.is_empty() || sub_reg_underscore(left) != sub_reg_underscore(right) {
            return None;
        }
        for (a, b) in x.iter().zip(&y) {
            if a != b {
                pairs.insert((a.clone(), b.clone()));
            }
        }
        if left.starts_with("mul.") {
            if let Some(m) = fop_insn(left) {
                if x[0] != y[0] {
                    products.push((m.g(1), m.g(2), m.g(3), m.g(4)));
                }
            }
        }
    }
    let regs: BTreeSet<String> = pairs.iter().flat_map(|(a, b)| [a.clone(), b.clone()]).collect();
    let expected: BTreeSet<(String, String)> =
        regs.iter().flat_map(|a| regs.iter().filter(move |b| *b != a).map(move |b| (a.clone(), b.clone()))).collect();
    if regs.len() != 2 || pairs != expected || !regs.iter().all(|r| fm(FPR, r).is_some()) || products.len() != 2 {
        return None;
    }
    let (first, second) = (&products[0], &products[1]);
    let prod_dsts = BTreeSet::from([first.1.clone(), second.1.clone()]);
    let first_ops = BTreeSet::from([first.2.clone(), first.3.clone()]);
    let second_ops = BTreeSet::from([second.2.clone(), second.3.clone()]);
    if first.0 == second.0 && prod_dsts == regs && first_ops.intersection(&second_ops).next().is_some() {
        Some(cs(&first.0))
    } else {
        None
    }
}

fn scale_constants(region: &[Code], source: &str) -> Option<BTreeMap<String, i128>> {
    let mut values: BTreeMap<String, i128> = BTreeMap::from([(source.to_string(), 1)]);
    let mut literals: BTreeMap<String, i128> = BTreeMap::new();
    let mut out = BTreeMap::new();
    for (_, line) in region {
        let (op, operands) = line.split_once(' ').unwrap_or((line.as_str(), ""));
        let args: Vec<&str> = operands.split(',').map(str::trim).collect();
        let dst = args[0];
        let mut val: Option<i128> = None;
        if transfer(line) {
            break;
        }
        if let Some((reg, lit)) = value(line).ok()? {
            literals.insert(reg, lit);
        }
        if args.len() == 3 {
            let (a, b) = (args[1], args[2]);
            if op == "subu" && values.contains_key(b) && !values.contains_key(a) {
                out.insert(dst.to_string(), values[b]);
            }
            if op == "sll" && values.contains_key(a) && is_num(b) {
                let sh = int(b)?;
                if 0 <= sh && sh < 16 {
                    val = Some(values[a] << sh);
                }
            }
            if (op == "addu" || op == "subu") && values.contains_key(a) && values.contains_key(b) {
                val = Some(values[a] + if op == "addu" { values[b] } else { -values[b] });
            }
            if op == "mul" && values.contains_key(a) && literals.contains_key(b) {
                val = Some(values[a].checked_mul(literals[b])?);
            }
        }
        values.remove(dst);
        if let Some(v) = val {
            values.insert(dst.to_string(), v);
        }
    }
    Some(out)
}

fn switch_remainder(target: &[Code], candidate: &[Code]) -> Option<BTreeSet<i128>> {
    let sites = |code: &[Code]| -> Option<Vec<(i128, i128, String, bool)>> {
        let mut out = vec![];
        for (i, (_, line)) in code.iter().enumerate() {
            let Some(high) = fm(&format!(r"mfhi\s+({REG})"), line) else { continue };
            if !code[i.saturating_sub(8)..i].iter().any(|(_, t)| t.starts_with("mult ") || t.starts_with("multu ")) {
                continue;
            }
            let region = &code[(i + 1).min(code.len())..(i + 14).min(code.len())];
            let divisors = scale_constants(region, &high.g(1))?;
            for (j, (changed, text)) in region.iter().enumerate() {
                let Some(sub) = fm(&format!(r"subu\s+({REG}),\s*({REG}),\s*({REG})"), text) else { continue };
                let rem = sub.g(1);
                let Some(&div) = divisors.get(&rem) else { continue };
                let rem_esc = re_escape(&rem);
                let bound_pat = format!(r"sltiu\s+{REG},\s*{rem_esc},\s*({NUM})");
                let mut bound = None;
                for (flag, op) in &region[(j + 1).min(region.len())..(j + 4).min(region.len())] {
                    if let Some(m) = fm(&bound_pat, op) {
                        bound = Some((*flag, int(&m.g(1))?));
                        break;
                    }
                }
                let index_pat = format!(r"sll\s+{REG},\s*{rem_esc},\s*(?:2|0x2)");
                let index = region[(j + 2).min(region.len())..(j + 8).min(region.len())]
                    .iter()
                    .any(|(_, op)| fm(&index_pat, op).is_some());
                if let Some((bflag, bval)) = bound {
                    if index {
                        out.push((div, bval, rem, *changed || bflag));
                    }
                }
            }
        }
        Some(out)
    };
    let mut other: BTreeMap<(i128, i128), String> = BTreeMap::new();
    for (d, n, reg, _) in sites(candidate)? {
        other.insert((d, n), reg);
    }
    Ok::<_, ()>(
        sites(target)?
            .into_iter()
            .filter(|(d, n, reg, changed)| *changed && 1 < *d && *d <= 65535 && other.get(&(*d, *n)).is_some_and(|r| r != reg))
            .map(|(d, _, _, _)| d)
            .collect(),
    )
    .ok()
}

fn reciprocal(rows: &[Row]) -> bool {
    for (i, row) in rows.iter().enumerate() {
        let (marker, left, right) = (&row[0], &row[1], &row[2]);
        let (Some(a), Some(b)) = (fop_insn(left), fop_insn(right)) else { continue };
        if marker == " " || !left.starts_with("div.s ") || !right.starts_with("div.s ") {
            continue;
        }
        if a.g(1) == "s" && a.g(2) == a.g(4) && fm(SAVED_FP, &a.g(2)).is_some() && fm(SAVED_FP, &b.g(2)).is_none() {
            let (a2, b2) = (a.g(2), b.g(2));
            if rows[(i + 1).min(rows.len())..(i + 35).min(rows.len())].iter().any(|r| {
                r[1].starts_with("mul.s ")
                    && fprs(&r[1]).iter().skip(1).any(|f| f == &a2)
                    && r[2].starts_with("mul.s ")
                    && fprs(&r[2]).iter().skip(1).any(|f| f == &b2)
            }) {
                return true;
            }
        }
    }
    false
}

fn conversion_index(target: &[Code], candidate: &[Code]) -> Option<BTreeSet<i128>> {
    let sites = |code: &[Code], before: bool| -> Option<Vec<(i128, bool)>> {
        let mut out = vec![];
        for (i, (_, line)) in code.iter().enumerate() {
            let Some(conv) = fm(&format!(r"cvt\.s\.w\s+({FPR}),\s*{FPR}"), line) else { continue };
            let region = &code[i.saturating_sub(4)..(i + 9).min(code.len())];
            let conv_reg = conv.g(1);
            let Some(correction) = region.iter().position(|(_, t)| t.starts_with("add.s ") && fprs(t).contains(&conv_reg)) else {
                continue;
            };
            for j in 1..region.len() {
                let (flag, text) = &region[j];
                let Some(shift) = shift_insn(text) else { continue };
                let ok = if before { j < correction && branch_like(&region[j - 1].1) } else { j > correction };
                if !ok {
                    continue;
                }
                let shift_dst = shift.g(1);
                let after = region[j + 1..].iter().chain(&code[(i + 9).min(code.len())..(i + 20).min(code.len())]);
                if after.clone().any(|(_, next_)| {
                    (next_.starts_with("sll ") || next_.starts_with("addu ")) && registers(next_).iter().skip(1).any(|r| r == &shift_dst)
                }) {
                    out.push((int(&shift.g(3))?, *flag || region[j - 1].0));
                }
            }
        }
        Some(out)
    };
    let late: BTreeSet<i128> = sites(candidate, false)?.into_iter().map(|(n, _)| n).collect();
    Some(sites(target, true)?.into_iter().filter(|(n, c)| *c && late.contains(n)).map(|(n, _)| n).collect())
}

fn strided_table(target: &[Code], candidate: &[Code]) -> BTreeSet<Text> {
    let saved = |code: &[Code]| -> BTreeSet<String> {
        code.iter()
            .filter_map(|(_, text)| {
                memory(text)
                    .filter(|m| m.g(1) == "sw" && m.g(4) == "$sp" && fm(r"\$s[0-7]", &m.g(2)).is_some())
                    .map(|m| m.g(2))
            })
            .collect()
    };
    let extra: BTreeSet<String> = saved(candidate).difference(&saved(target)).cloned().collect();
    if extra.is_empty() {
        return BTreeSet::new();
    }
    let mut indexed: BTreeMap<String, usize> = BTreeMap::new();
    let mut carried: BTreeSet<String> = BTreeSet::new();
    for (is_target, code) in [(true, target), (false, candidate)] {
        for (i, (_, line)) in code.iter().enumerate() {
            let Some(load) = reloc_insn(line) else { continue };
            if line.starts_with("lb ") {
                let load_base = load.g(3);
                if code[i.saturating_sub(4)..i]
                    .iter()
                    .any(|(_, text)| fm(&format!(r"addu\s+({REG}),\s*{REG},\s*{REG}"), text).is_some_and(|j| j.g(1) == load_base))
                {
                    if is_target {
                        *indexed.entry(load.g(2)).or_insert(0) += 1;
                    }
                }
            } else if line.starts_with("addiu ") && extra.contains(&load.g(1)) && !is_target {
                let load_reg = load.g(1);
                let slice = &code[(i + 1).min(code.len())..(i + 40).min(code.len())];
                if slice.iter().any(|(_, t)| memory(t).is_some_and(|m| m.g(1) == "lb" && m.g(4) == load_reg))
                    && slice.iter().any(|(flag, op)| *flag && branch_like(op))
                {
                    carried.insert(load.g(2));
                }
            }
        }
    }
    indexed.into_iter().filter(|(s, n)| *n == 2 && carried.contains(s)).map(|(s, _)| cs(&s)).collect()
}

fn signed_high_word(rows: &[Row]) -> bool {
    for (i, row) in rows.iter().enumerate() {
        let (marker, left, right) = (&row[0], &row[1], &row[2]);
        if marker == " " || !left.starts_with("slt ") || !right.starts_with("sltu ") {
            continue;
        }
        let reg = registers(left);
        if reg.len() != 3 || reg != registers(right) {
            continue;
        }
        let before = &rows[i.saturating_sub(9)..i];
        let after = &rows[(i + 1).min(rows.len())..(i + 8).min(rows.len())];
        let subu_count = before.iter().filter(|r| r[1].starts_with("subu ")).count();
        let has_sltu_before = before.iter().any(|r| r[1].starts_with("sltu "));
        let has_sltu_after = after
            .iter()
            .any(|r| r[1].starts_with("sltu ") && r[1].split_whitespace().nth(1).map(|s| s.trim_end_matches(',')) == Some(reg[0].as_str()));
        let want: BTreeSet<&str> = reg[1..].iter().map(String::as_str).collect();
        let has_branch_after = after.iter().any(|r| {
            if !branch_like(&r[1]) {
                return false;
            }
            let got = registers(&r[1]);
            want.iter().all(|w| got.iter().any(|g| g == w))
        });
        if subu_count >= 2 && has_sltu_before && has_sltu_after && has_branch_after {
            return true;
        }
    }
    false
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
) -> Option<Vec<(String, Text)>> {
    let mut evidence = vec![];
    if toolchain.starts_with("ido-5.3") {
        let callees: BTreeSet<Text> = super::ido53_diff_witnesses::ido_reload(target, candidate).into_iter().map(|s| cs(&s)).collect();
        if !callees.is_empty() {
            evidence.push(Evidence::IdoStore(callees));
        }
    } else {
        let ineq = inequalities(target, candidate, asm)?;
        if !ineq.is_empty() {
            evidence.push(Evidence::Inequality(ineq));
        }
        let pos = argument_positions(rows);
        if !pos.is_empty() {
            evidence.push(Evidence::ArgumentCarriers(pos));
        }
        if let Some(prec) = product_precision(rows) {
            evidence.push(Evidence::FloatProducts(prec));
        }
        let rem = switch_remainder(target, candidate)?;
        if !rem.is_empty() {
            evidence.push(Evidence::ModuloSelector(rem));
        }
        let idx = conversion_index(target, candidate)?;
        if !idx.is_empty() {
            evidence.push(Evidence::EarlyIndex(idx));
        }
        let tbl = strided_table(target, candidate);
        if !tbl.is_empty() {
            evidence.push(Evidence::TableOffset(tbl));
        }
        // named_bias requires read_data, which is None in these passes
        if reciprocal(rows) {
            evidence.push(Evidence::Reciprocal);
        }
        if signed_high_word(rows) {
            evidence.push(Evidence::SignedBound);
        }
    }
    repairs::variants(&cs(source), &cs(name), &cs(header), &evidence)
}
