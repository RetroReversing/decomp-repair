//! `target_schedule_diff_repairs.proposals`: decompdecomp's measured MIPS witnesses for the targeted scheduling repairs
//! (app/target_schedule_diff_repairs.py), the first of the app-side sub-routers its `diff_gated_repairs.proposals` runs for KMC GCC
//! after the measured prefix. It reads the difference rows and the target's and the candidate's instructions, decides which of
//! `target_schedule_repairs`' rewrites the measurement supports, and asks that module for them, in the Python's order.
//!
//! Moved so the gateway's Rust search can run the saved-draft and draft-restart passes for KMC GCC (decompdecomp's ROADMAP, the
//! sub-routers moved one at a time). decompdecomp's tests/test_target_schedule_diff_rust.py compares its answers with the Python's.
//! `None` (`ni`) where the Python would raise or work with an integer wider than 128 bits.
use super::helpers::rx;
use super::pattern_repairs::group;
use super::target_schedule_repairs::{self as source_repairs, Evidence};
use std::collections::{BTreeMap, BTreeSet};

type Text = Vec<char>;
/// (marker, target line, candidate line), as `permuter_focus.normalized` leaves the rows.
pub type Row = [String; 3];
/// (changed, line): the router's `_instructions(rows, side)`.
pub type Code = (bool, String);
type Caps = Vec<Option<usize>>;

pub(crate) const REG: &str = r"\$[a-z0-9]+";
pub(crate) const NUM: &str = r"-?(?:0[xX][0-9a-fA-F]+|0|[1-9][0-9]*)";
pub(crate) const SYMBOL: &str = r"[A-Za-z_]\w*";

/// A compiled pattern matched against all of `text` (`re.fullmatch`).
pub(crate) struct M {
    pub(crate) text: Text,
    pub(crate) caps: Caps,
}

impl M {
    pub(crate) fn g(&self, k: usize) -> String {
        group(&self.text, &self.caps, k).iter().collect()
    }
    /// An optional group: `None` when it did not take part.
    pub(crate) fn opt(&self, k: usize) -> Option<String> {
        self.caps.get(2 * k).copied().flatten().map(|_| self.g(k))
    }
}

fn wrap(pattern: &str, whole: bool) -> String {
    if whole { format!(r"(?:{pattern})\Z") } else { pattern.to_string() }
}

pub(crate) fn fm(pattern: &str, line: &str) -> Option<M> {
    let text: Text = line.chars().collect();
    let caps = rx(&[&wrap(pattern, true).chars().collect::<Text>()], 0).match_at(&text, 0)?;
    Some(M { text, caps })
}

/// `re.match`: anchored at the start only.
pub(crate) fn starts(pattern: &str, line: &str) -> bool {
    let text: Text = line.chars().collect();
    rx(&[&pattern.chars().collect::<Text>()], 0).match_at(&text, 0).is_some()
}

pub(crate) fn registers(line: &str) -> Vec<String> {
    let text: Text = line.chars().collect();
    rx(&[&REG.chars().collect::<Text>()], 0).find_all(&text).iter().map(|m| group(&text, m, 0).iter().collect()).collect()
}

pub(crate) fn three(line: &str) -> Option<M> {
    fm(&format!(r"(\S+)\s+({REG}),\s*({REG}),\s*({REG}|{NUM})"), line)
}
pub(crate) fn memory(line: &str) -> Option<M> {
    fm(&format!(r"(\w+)\s+({REG}),\s*({NUM})?\(({REG})\)"), line)
}
pub(crate) fn add(line: &str) -> Option<M> {
    fm(&format!(r"addiu\s+({REG}),\s*({REG}),\s*({NUM})"), line)
}
fn mfc(line: &str) -> Option<M> {
    fm(&format!(r"mfc1\s+({REG}),\s*({REG})"), line)
}
fn global_load(line: &str) -> Option<M> {
    fm(&format!(r"(lbu|lb|lhu|lh|lw)\s+({REG}),\s*%lo\(({SYMBOL})\)\(({REG})\)"), line)
}
fn float_store(line: &str) -> Option<M> {
    fm(&format!(r"swc1\s+({REG}),\s*(.+)"), line)
}
fn word_store(line: &str) -> Option<M> {
    fm(&format!(r"sw\s+({REG}),\s*(.+)"), line)
}
pub(crate) fn branch_like(line: &str) -> bool {
    starts(r"b(?:eq|ne|gez|gtz|lez|ltz)(?:z|l|zl)?\s", line)
}
pub(crate) fn is_num(text: &str) -> bool {
    fm(NUM, text).is_some()
}

/// `int(text, 0)` of a `NUM`; `None` past 128 bits.
pub(crate) fn int(text: &str) -> Option<i128> {
    let (negative, digits) = match text.strip_prefix('-') { Some(rest) => (true, rest), None => (false, text) };
    let value = match digits.strip_prefix("0x").or_else(|| digits.strip_prefix("0X")) {
        Some(hex) => i128::from_str_radix(hex, 16).ok()?,
        None => digits.parse::<i128>().ok()?,
    };
    Some(if negative { -value } else { value })
}

pub(crate) fn sext16(text: &str) -> Option<i128> {
    let value = int(text)?;
    Some(if (0x8000..=0xffff).contains(&value) { value - 0x10000 } else { value })
}

/// measured_mips_repairs._move
fn moved(line: &str) -> Option<(String, String)> {
    let m = fm(&format!(r"move\s+({REG}),\s*({REG})|addu\s+({REG}),\s*({REG}),\s*\$zero"), line)?;
    Some((m.opt(1).or_else(|| m.opt(3))?, m.opt(2).or_else(|| m.opt(4))?))
}

/// measured_mips_repairs._value: the register a line sets to a constant, and the constant.
pub(crate) fn value(line: &str) -> Result<Option<(String, i128)>, ()> {
    if let Some(m) = fm(&format!(r"(addiu|ori)\s+({REG}),\s*\$zero,\s*({NUM})"), line) {
        let number = if m.g(1) == "addiu" { sext16(&m.g(3)) } else { int(&m.g(3)) };
        return number.map(|n| Some((m.g(2), n))).ok_or(());
    }
    if let Some(m) = fm(&format!(r"li\s+({REG}),\s*({NUM})"), line) {
        return int(&m.g(2)).map(|n| Some((m.g(1), n))).ok_or(());
    }
    Ok(moved(line).filter(|(_, from)| from == "$zero").map(|(to, _)| (to, 0)))
}

/// measured_mips_repairs._written: the register an instruction writes, if it writes one.
pub(crate) fn written(text: &str) -> Option<String> {
    let (opcode, rest) = text.split_once(' ').unwrap_or((text, ""));
    if ["sw", "sh", "sb", "swc1", "sdc1", "mult", "multu", "div", "divu"].contains(&opcode) || starts(r"(?:b\w*|j\w*)\s", text) {
        return None;
    }
    let dest = rest.split(',').next().unwrap_or("").trim();
    fm(REG, dest).map(|_| dest.to_string())
}

fn first_word(text: &str) -> Option<&str> {
    text.split_whitespace().next()
}

fn changed(row: &Row) -> bool {
    row[0] != " "
}

fn offset_initializer(rows: &[Row]) -> Option<BTreeSet<i128>> {
    let blank = |t: &str| -> String {
        let text: Text = t.chars().collect();
        let regex = rx(&[&REG.chars().collect::<Text>()], 0);
        let mut out = String::new();
        let mut at = 0;
        for m in regex.find_all(&text) {
            let (start, end) = (m[0].unwrap(), m[1].unwrap());
            out.extend(&text[at..start]);
            out.push('_');
            at = end;
        }
        out.extend(&text[at..]);
        out
    };
    if rows.iter().any(|r| r[1].is_empty() || r[2].is_empty() || blank(&r[1]) != blank(&r[2])) {
        return Some(BTreeSet::new());
    }
    let mut counts = BTreeSet::new();
    for (i, row) in rows.iter().enumerate() {
        let Some(shift) = three(&row[1]) else { continue };
        if shift.g(1) != "sll" || !is_num(&shift.g(4)) {
            continue;
        }
        let scale = rows[i.saturating_sub(4)..i].iter().any(|r| {
            three(&r[1]).is_some_and(|op| op.g(2) == shift.g(3) && (op.g(1) == "addu" || op.g(1) == "sll"))
        });
        if !scale {
            continue;
        }
        let end = (i + 7).min(rows.len().saturating_sub(1));
        for j in (i + 2)..end {
            let step = add(&rows[j][1]);
            let load = rows[i + 1..j].iter().find_map(|r| memory(&r[1]).filter(|m| m.g(1) == "lw" && m.g(4) != "$sp"));
            let address = three(&rows[j + 1][1]);
            let Some(step) = step else { continue };
            if step.g(2) != shift.g(2) || sext16(&step.g(3))? >= 0 {
                continue;
            }
            let (Some(load), Some(address)) = (load, address) else { continue };
            let pair: BTreeSet<String> = [address.g(3), address.g(4)].into();
            let wanted: BTreeSet<String> = [step.g(1), load.g(2)].into();
            if address.g(1) == "addu" && pair == wanted && rows[i..j + 2].iter().any(changed) {
                counts.insert(int(&shift.g(4))?);
            }
        }
    }
    Some(counts)
}

fn clamp_fallback(rows: &[Row]) -> Option<BTreeSet<i128>> {
    let mut result = BTreeSet::new();
    for (i, row) in rows.iter().enumerate() {
        let (Some(a), Some(b)) = (word_store(&row[1]), word_store(&row[2])) else { continue };
        if !changed(row) || a.g(2) != b.g(2) || a.g(1) == b.g(1) {
            continue;
        }
        let region = &rows[i.saturating_sub(22)..i];
        let mut branches = false;
        for r in region.iter().filter(|r| !r[2].is_empty()) {
            if ["bc1", "bgez", "bltz", "beq", "bne"].iter().any(|p| r[1].starts_with(p)) {
                // (Python's `y.split()[0]` raises on a blank candidate line)
                if first_word(&r[1]) == Some(first_word(&r[2])?) {
                    branches = true;
                    break;
                }
            }
        }
        if !branches || !region.iter().any(|r| mfc(&r[1]).is_some_and(|m| m.g(1) == a.g(1))) {
            continue;
        }
        for r in region {
            let (p, q) = (value(&r[1]).ok()?, value(&r[2]).ok()?);
            if let (true, Some(p), Some(q)) = (changed(r), p, q) {
                if p.0 == a.g(1) && q.0 == b.g(1) && p.1 == q.1 && (p.1 == 0 || p.1 == 1) {
                    result.insert(p.1);
                }
            }
        }
    }
    Some(result)
}

/// `_branch`: an equality branch with its implicit `$zero` spelled out.
pub(crate) fn branch(text: &str) -> (String, Vec<String>) {
    let (op, args) = text.split_once(' ').unwrap_or((text, ""));
    let mut operands: Vec<String> = args.split(',').map(|part| part.trim().to_string()).collect();
    let op = match op { "beqz" => "beq", "bnez" => "bne", "beqzl" => "beql", "bnezl" => "bnel", other => other }.to_string();
    if operands.len() == 2 && ["beq", "bne", "beql", "bnel"].contains(&op.as_str()) {
        operands.insert(1, "$zero".into());
    }
    (op, operands)
}

fn shared_zero(rows: &[Row]) -> Option<bool> {
    const PAIRS: [(&str, &str); 4] = [("beql", "beq"), ("beq", "beql"), ("bnel", "bne"), ("bne", "bnel")];
    if rows.is_empty() {
        return Some(false);
    }
    for (i, row) in rows[..rows.len() - 1].iter().enumerate() {
        if !changed(row) {
            continue;
        }
        let (left, x) = branch(&row[1]);
        let (right, y) = branch(&row[2]);
        if x.len() != 3 || y.len() != 3 || !PAIRS.contains(&(left.as_str(), right.as_str())) {
            continue;
        }
        let xs: BTreeSet<&String> = x[..2].iter().collect();
        let ys: BTreeSet<&String> = y[..2].iter().collect();
        if xs != ys {
            continue;
        }
        let next = &rows[i + 1];
        let Some(found) = value(&next[1]).ok()? else { continue };
        if Some(&found) != value(&next[2]).ok()?.as_ref() || found.1 != 0 {
            continue;
        }
        let before = &rows[i.saturating_sub(5)..i];
        let after = &rows[(i + 2).min(rows.len())..(i + 12).min(rows.len())];
        let compared = before.iter().any(|r| {
            ["slt ", "sltu ", "slti ", "sltiu "].iter().any(|p| r[1].starts_with(p)) && written(&r[1]).is_some_and(|w| x[..2].contains(&w))
        });
        let tested = after.iter().any(|r| {
            let (op, operands) = branch(&r[1]);
            ["beq", "bne", "beql", "bnel"].contains(&op.as_str()) && operands.iter().take(2).any(|o| o == "$zero") && r[1] != row[1]
        });
        let returned = found.0 == "$v0" || after.iter().any(|r| r[1] == format!("move $v0, {}", found.0));
        if compared && tested && returned {
            return Some(true);
        }
    }
    Some(false)
}

fn selector_byte(target: &[Code], candidate: &[Code]) -> BTreeSet<Text> {
    type Site = (String, String, Option<String>);
    fn sites(code: &[Code], wanted: bool) -> Vec<(Site, bool)> {
        let mut out = vec![];
        for (i, (changed, line)) in code.iter().enumerate() {
            let Some(byte) = global_load(line).filter(|m| m.g(1) == "lbu") else { continue };
            for j in i.saturating_sub(5)..(i + 6).min(code.len()) {
                let (flag, text) = &code[j];
                let Some(half) = memory(text) else { continue };
                if !(half.g(1) == "lh" || half.g(1) == "lhu") || (i < j) != wanted {
                    continue;
                }
                let from = i.max(j) + 1;
                let region = &code[from.min(code.len())..(from + 10).min(code.len())];
                let tests = region.iter().any(|(_, op)| branch_like(op) && registers(op).contains(&byte.g(2)));
                let combines: Vec<M> = region.iter().filter_map(|(_, op)| three(op))
                    .filter(|m| (m.g(1) == "or" || m.g(1) == "ori") && (half.g(2) == m.g(3) || half.g(2) == m.g(4))).collect();
                if tests && !combines.is_empty() && (!wanted || combines.iter().any(|m| m.g(2) == byte.g(2))) {
                    out.push(((byte.g(3), half.g(1), half.opt(3)), *changed || *flag));
                }
            }
        }
        out
    }
    let flipped: BTreeSet<Site> = sites(candidate, false).into_iter().map(|(site, _)| site).collect();
    sites(target, true).into_iter().filter(|(site, changed)| *changed && flipped.contains(site)).map(|(site, _)| site.0.chars().collect()).collect()
}

fn float_boundary(target: &[Code], candidate: &[Code]) -> bool {
    if target.len() != candidate.len() {
        return false;
    }
    let stores = |code: &[Code]| -> Vec<(usize, String, String)> {
        code.iter().enumerate().filter_map(|(i, (_, line))| float_store(line).map(|m| (i, m.g(1), m.g(2)))).collect()
    };
    let (left, right) = (stores(target), stores(candidate));
    let count = |s: &[(usize, String, String)]| -> BTreeMap<String, usize> {
        let mut map = BTreeMap::new();
        for (_, _, address) in s {
            *map.entry(address.clone()).or_insert(0) += 1;
        }
        map
    };
    if left.len() < 2 || count(&left) != count(&right) {
        return false;
    }
    left[0].2 == right[0].2 && left[0].0 > right[0].0 && left[0].1 != right[0].1 && target[left[0].0].0 && candidate[right[0].0].0
}

fn signed_mask(rows: &[Row]) -> Option<bool> {
    if rows.is_empty() {
        return Some(false);
    }
    for (i, row) in rows[..rows.len() - 1].iter().enumerate() {
        let (Some(a), Some(b)) = (three(&row[1]), three(&row[2])) else { continue };
        if !changed(row) || a.g(1) != "slt" || b.g(1) != "sltu" || (a.g(2), a.g(3), a.g(4)) != (b.g(2), b.g(3), b.g(4)) {
            continue;
        }
        let mut mask = false;
        for r in &rows[i.saturating_sub(8)..i] {
            let Some(m) = three(&r[1]) else { continue };
            if m.g(1) != "andi" || m.g(2) != a.g(3) || !is_num(&m.g(4)) || int(&m.g(4))? != 65535 {
                continue;
            }
            if three(&r[2]).is_some_and(|n| n.g(1) == "andi" && n.g(4) == m.g(4)) {
                mask = true;
                break;
            }
        }
        let next = &rows[i + 1][1];
        if mask && branch_like(next) && registers(next).contains(&a.g(2)) {
            return Some(true);
        }
    }
    Some(false)
}

/// `_previous_strides.scales`: the registers that hold `source` times a constant, as each is computed.
fn scales(code: &[Code], source: &str) -> Option<Vec<(String, i128, bool)>> {
    let mut values: BTreeMap<String, i128> = BTreeMap::from([(source.to_string(), 1)]);
    let mut out = vec![];
    for (flag, line) in code {
        let Some(op) = three(line) else {
            if let Some(out) = written(line) {
                values.remove(&out);
            }
            continue;
        };
        let (dst, a, b) = (op.g(2), op.g(3), op.g(4));
        let mut coefficient = None;
        if op.g(1) == "sll" && values.contains_key(&a) && is_num(&b) {
            let by = int(&b)?;
            if 0 < by && by < 12 {
                coefficient = Some(values[&a].checked_mul(1 << by)?);
            }
        }
        if op.g(1) == "addu" && values.contains_key(&a) && values.contains_key(&b) {
            coefficient = Some(values[&a].checked_add(values[&b])?);
        }
        values.remove(&dst);
        if let Some(c) = coefficient.filter(|c| *c != 0) {
            values.insert(dst.clone(), c);
            out.push((dst, c, *flag));
        }
    }
    Some(out)
}

fn previous_strides(target: &[Code], candidate: &[Code]) -> Option<BTreeSet<i128>> {
    let mut sizes = BTreeSet::new();
    for (i, (_, line)) in candidate.iter().enumerate() {
        let Some(step) = add(line) else { continue };
        let stride = -sext16(&step.g(3))?;
        if !(2..=4096).contains(&stride) {
            continue;
        }
        let prefix = &candidate[i.saturating_sub(7)..i];
        for (_, text) in prefix {
            let Some(shift) = three(text).filter(|m| m.g(1) == "sll") else { continue };
            if scales(prefix, &shift.g(3))?.iter().any(|(dst, n, _)| *dst == step.g(2) && *n == stride) {
                sizes.insert(stride);
            }
        }
    }
    let mut proven = BTreeSet::new();
    for (i, (changed, line)) in target.iter().enumerate() {
        let Some(step) = add(line) else { continue };
        if sext16(&step.g(3))? != -1 {
            continue;
        }
        let window = &target[(i + 1).min(target.len())..(i + 7).min(target.len())];
        for (dest, n, flag) in scales(window, &step.g(1))? {
            let used = target[(i + 2).min(target.len())..(i + 10).min(target.len())]
                .iter()
                .any(|(_, text)| three(text).is_some_and(|op| op.g(1) == "addu" && (op.g(3) == dest || op.g(4) == dest)));
            if sizes.contains(&n) && (flag || *changed) && used {
                proven.insert(n);
            }
        }
    }
    Some(proven)
}

fn guarded_numerator(target: &[Code], candidate: &[Code]) -> bool {
    fn sites(code: &[Code], early: bool) -> bool {
        for (i, (_, line)) in code.iter().enumerate() {
            let Some(one) = fm(&format!(r"lui\s+({REG}),\s*(?:0x3f80|16256)"), line) else { continue };
            let window = &code[i.saturating_sub(9)..(i + 16).min(code.len())];
            let transfer = window.iter().enumerate().find_map(|(j, (_, text))| {
                fm(&format!(r"mtc1\s+({REG}),\s*({REG})"), text).filter(|m| m.g(1) == one.g(1)).map(|m| (j, m.g(2)))
            });
            let Some((pos, register)) = transfer else { continue };
            let guards: Vec<usize> = window[..pos].iter().enumerate()
                .filter(|(_, (_, text))| text.starts_with("blez ") || text.starts_with("bgtz ")).map(|(j, _)| j).collect();
            let Some(last) = guards.last() else { continue };
            let pointers: Vec<usize> = window.iter().enumerate()
                .filter(|(j, (_, text))| j > last && ["lw ", "addu ", "addiu "].iter().any(|p| text.starts_with(p))).map(|(j, _)| j).collect();
            let uses: Vec<usize> = window.iter().enumerate()
                .filter(|(_, (_, text))| three(text).is_some_and(|m| m.g(1) == "div.s" && m.g(3) == register)).map(|(j, _)| j).collect();
            if let Some(first) = uses.first() {
                if pointers.iter().any(|j| (pos < *j) == early && j < first)
                    && (code[i].0 || window[pos].0 || pointers.iter().any(|j| window[*j].0))
                {
                    return true;
                }
            }
        }
        false
    }
    sites(target, true) && sites(candidate, false)
}

fn float_word(rows: &[Row]) -> bool {
    for (i, row) in rows.iter().enumerate() {
        let (Some(store), Some(other)) = (word_store(&row[1]), float_store(&row[2])) else { continue };
        if !changed(row) || store.g(2) != other.g(2) {
            continue;
        }
        let before = &rows[i.saturating_sub(8)..i];
        let Some(transfer) = before.iter().rev().find_map(|r| mfc(&r[1]).filter(|m| m.g(1) == store.g(1))) else { continue };
        if before.iter().any(|r| match (three(&r[1]), three(&r[2])) {
            (Some(p), Some(q)) => p.g(1) == "mul.s" && q.g(1) == "mul.s" && p.g(2) == transfer.g(2) && q.g(2) == other.g(1),
            _ => false,
        }) {
            return true;
        }
    }
    false
}

fn volatile_record(rows: &[Row], target: &[Code], candidate: &[Code]) -> BTreeSet<Text> {
    fn sites(code: &[Code]) -> Vec<(String, bool, bool)> {
        let mut totals: BTreeMap<String, usize> = BTreeMap::new();
        for (_, line) in code {
            if let Some(m) = global_load(line).filter(|m| m.g(1) == "lw") {
                *totals.entry(m.g(3)).or_insert(0) += 1;
            }
        }
        let mut matches = vec![];
        for (i, (changed, line)) in code.iter().enumerate() {
            let Some(glob) = global_load(line).filter(|m| m.g(1) == "lw" && totals.get(&m.g(3)) == Some(&1)) else { continue };
            for (flag, text) in &code[(i + 1).min(code.len())..(i + 9).min(code.len())] {
                if let Some(op) = three(text).filter(|op| op.g(1) == "addu" && (glob.g(2) == op.g(3) || glob.g(2) == op.g(4))) {
                    matches.push((glob.g(3), *changed || *flag, glob.g(2) == op.g(4)));
                    break;
                }
            }
        }
        matches
    }
    if !rows.iter().any(|r| changed(r) && (r[1].starts_with("sll ") || r[2].starts_with("sll "))) {
        return BTreeSet::new();
    }
    let peers: BTreeSet<String> = sites(candidate).into_iter().map(|(symbol, _, _)| symbol).collect();
    sites(target).into_iter().filter(|(symbol, changed, first)| *changed && *first && peers.contains(symbol)).map(|(symbol, _, _)| symbol.chars().collect()).collect()
}

/// `proposals(source, name, header, rows, target, candidate, flags)`, `None` where the Python raises.
pub fn proposals(source: &str, name: &str, header: &str, rows: &[Row], target: &[Code], candidate: &[Code], flags: &[String]) -> Option<Vec<(String, Text)>> {
    let evidence = evidence(rows, target, candidate, flags)?;
    let chars = |t: &str| -> Text { t.chars().collect() };
    source_repairs::variants(&chars(source), &chars(name), &chars(header), &evidence)
}

/// What the measurement supports, in the order `proposals` asks for the rewrites (the Python's `evidence` list).
pub fn evidence(rows: &[Row], target: &[Code], candidate: &[Code], flags: &[String]) -> Option<Vec<Evidence>> {
    let mut evidence = vec![];
    let offsets = offset_initializer(rows)?;
    if !offsets.is_empty() {
        evidence.push(Evidence::OffsetShift(offsets));
    }
    let clamps = clamp_fallback(rows)?;
    if !clamps.is_empty() {
        evidence.push(Evidence::ClampFallback(clamps));
    }
    if shared_zero(rows)? {
        evidence.push(Evidence::SharedZero);
    }
    let selectors = selector_byte(target, candidate);
    if !selectors.is_empty() {
        evidence.push(Evidence::Selector(selectors));
    }
    if float_boundary(target, candidate) {
        evidence.push(Evidence::FloatStoreBoundary);
    }
    if signed_mask(rows)? {
        evidence.push(Evidence::SignedMask);
    }
    if !previous_strides(target, candidate)?.is_empty() {
        evidence.push(Evidence::PreviousRecord(true));
    }
    if guarded_numerator(target, candidate) {
        evidence.push(Evidence::Numerator);
    }
    if !flags.iter().any(|flag| flag == "-fstrict-aliasing") && float_word(rows) {
        evidence.push(Evidence::FloatWord);
    }
    let records = volatile_record(rows, target, candidate);
    if !records.is_empty() {
        evidence.push(Evidence::VolatileRecord(records));
    }
    Some(evidence)
}

/// One piece of evidence as `[rewrite name, sorted values]`: what `evidence` answers on the wire, for the differential tests.
fn describe(evidence: &Evidence) -> String {
    use super::fmt::{list, s};
    let ints = |v: &BTreeSet<i128>| list(&v.iter().collect::<Vec<_>>(), |n| n.to_string());
    let texts = |v: &BTreeSet<Text>| list(&v.iter().collect::<Vec<_>>(), |t| s(t));
    let (name, values) = match evidence {
        Evidence::OffsetShift(v) => ("offset_shift", ints(v)),
        Evidence::ClampFallback(v) => ("clamp_fallback", ints(v)),
        Evidence::SharedZero => ("shared_zero", "[]".into()),
        Evidence::Selector(v) => ("selector", texts(v)),
        Evidence::FloatStoreBoundary => ("float_store_boundary", "[]".into()),
        Evidence::SignedMask => ("signed_mask", "[]".into()),
        Evidence::PreviousRecord(_) => ("previous_record", "[]".into()),
        Evidence::Numerator => ("numerator", "[]".into()),
        Evidence::FloatWord => ("float_word", "[]".into()),
        Evidence::VolatileRecord(v) => ("volatile_record", texts(v)),
    };
    format!("[{},{values}]", s(&name.chars().collect::<Text>()))
}

/// Decoded arguments: `(source, name, header, rows, target, candidate, flags)`; `None` for a shape the Python would not take.
fn decode(a: &[&str]) -> Option<(String, String, String, Vec<Row>, Vec<Code>, Vec<Code>, Vec<String>)> {
    use super::fmt::{items, text};
    if a.len() != 7 || a[..6].iter().any(|x| *x == "none") {
        return None;
    }
    let string = |x: &str| -> String { text(x).iter().collect() };
    let mut rows = vec![];
    for row in items(a[3]) {
        let cells = items(row);
        if cells.len() != 3 || cells.iter().any(|c| *c == "none" || c.starts_with('[')) {
            return None;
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
    let flags = if a[6] == "none" { vec![] } else { items(a[6]).into_iter().map(string).collect() };
    Some((string(a[0]), string(a[1]), string(a[2]), rows, code(a[4])?, code(a[5])?, flags))
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::cs;
    use super::fmt::{list, s, tuple};
    let function = name.strip_prefix("target_schedule_diff_repairs.")?;
    if function != "proposals" && function != "evidence" {
        return None;
    }
    let Some((source, nm, header, rows, target, candidate, flags)) = decode(a) else { return Some("ni".into()) };
    if function == "evidence" {
        return Some(match evidence(&rows, &target, &candidate, &flags) {
            Some(found) => format!("[{}]", found.iter().map(describe).collect::<Vec<_>>().join(",")),
            None => "ni".into(),
        });
    }
    Some(match proposals(&source, &nm, &header, &rows, &target, &candidate, &flags) {
        Some(pairs) => list(&pairs, |(family, text)| tuple(&[s(&cs(family)), s(text)])),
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

    fn names(rows: &[Row]) -> Vec<&'static str> {
        let found = evidence(rows, &code(rows, 1), &code(rows, 2), &["-O2".into()]).unwrap();
        found.iter().map(|e| match e {
            Evidence::OffsetShift(_) => "offset_shift",
            Evidence::ClampFallback(_) => "clamp_fallback",
            Evidence::SharedZero => "shared_zero",
            Evidence::Selector(_) => "selector",
            Evidence::FloatStoreBoundary => "float_store_boundary",
            Evidence::SignedMask => "signed_mask",
            Evidence::PreviousRecord(_) => "previous_record",
            Evidence::Numerator => "numerator",
            Evidence::FloatWord => "float_word",
            Evidence::VolatileRecord(_) => "volatile_record",
        }).collect()
    }

    /// One made-up measurement per detector, each checked against the Python router by decompdecomp's differential test.
    #[test]
    fn each_detector_reads_its_witness() {
        let cases: [(&str, Vec<Row>); 10] = [
            ("offset_shift", vec![row(" ", "addu $v0, $a0, $a1", "addu $v0, $a0, $a1"), row(" ", "sll $v1, $v0, 2", "sll $v1, $v0, 2"),
                row("r", "lw $t0, 0($a2)", "lw $t0, 0($a3)"), row(" ", "addiu $t1, $v1, -4", "addiu $t1, $v1, -4"),
                row(" ", "addu $t2, $t1, $t0", "addu $t2, $t1, $t0"), row(" ", "nop", "nop")]),
            ("clamp_fallback", vec![row(" ", "bc1f .L1", "bc1f .L1"), row(" ", "mfc1 $a0, $f0", "mfc1 $a0, $f0"),
                row("r", "addiu $a0, $zero, 1", "addiu $a1, $zero, 1"), row("r", "sw $a0, 0($s0)", "sw $a1, 0($s0)")]),
            ("shared_zero", vec![row(" ", "slt $v0, $a0, $a1", "slt $v0, $a0, $a1"), row("r", "beql $v0, $zero, .L1", "beq $v0, $zero, .L1"),
                row(" ", "addiu $v0, $zero, 0", "addiu $v0, $zero, 0"), row(" ", "bnez $a2, .L2", "bnez $a2, .L2")]),
            ("selector", vec![row("r", "lbu $v0, %lo(sel)($at)", "lhu $v1, 4($a0)"), row("r", "lhu $v1, 4($a0)", "lbu $v0, %lo(sel)($at)"),
                row(" ", "or $v0, $v0, $v1", "or $v0, $v0, $v1"), row(" ", "bnez $v0, .L1", "bnez $v0, .L1")]),
            ("float_store_boundary", vec![row("r", "nop", "swc1 $f2, 0($a0)"), row("r", "swc1 $f0, 0($a0)", "nop"),
                row(" ", "swc1 $f4, 4($a0)", "swc1 $f4, 4($a0)")]),
            ("signed_mask", vec![row(" ", "andi $a0, $a0, 65535", "andi $a0, $a0, 65535"), row("r", "slt $v0, $a0, $a1", "sltu $v0, $a0, $a1"),
                row(" ", "beqz $v0, .L1", "beqz $v0, .L1")]),
            ("previous_record", vec![row("r", "addiu $a1, $a0, -1", "sll $v0, $a0, 3"), row("r", "sll $v0, $a1, 3", "addiu $v1, $v0, -8"),
                row(" ", "addu $t0, $v0, $a2", "addu $t0, $v0, $a2")]),
            ("numerator", vec![row(" ", "blez $a0, .L1", "blez $a0, .L1"), row("r", "lui $at, 0x3f80", "lui $at, 0x3f80"),
                row("r", "mtc1 $at, $f0", "lw $t0, 0($a1)"), row("r", "lw $t0, 0($a1)", "mtc1 $at, $f0"), row(" ", "div.s $f2, $f0, $f4", "div.s $f2, $f0, $f4")]),
            ("float_word", vec![row(" ", "mul.s $f0, $f2, $f4", "mul.s $f6, $f2, $f4"), row(" ", "mfc1 $a0, $f0", "nop"),
                row("r", "sw $a0, 4($s0)", "swc1 $f6, 4($s0)")]),
            ("volatile_record", vec![row("r", "lw $v0, %lo(rec)($at)", "lw $v0, %lo(rec)($at)"), row(" ", "addu $v1, $a0, $v0", "addu $v1, $v0, $a0"),
                row("r", "sll $a0, $a0, 2", "sll $a0, $a0, 3")]),
        ];
        for (expected, rows) in &cases {
            assert_eq!(names(rows), vec![*expected], "{expected}");
        }
    }

    #[test]
    fn integers_follow_python_int_with_base_zero() {
        assert_eq!(int("-0x10"), Some(-16));
        assert_eq!(int("0"), Some(0));
        assert_eq!(sext16("0xffff"), Some(-1));
        assert_eq!(sext16("65535"), Some(-1));
        assert_eq!(value("addiu $v0, $zero, 1"), Ok(Some(("$v0".into(), 1))));
        assert_eq!(value("move $a0, $zero"), Ok(Some(("$a0".into(), 0))));
        assert_eq!(written("sw $a0, 0($sp)"), None);
        assert_eq!(written("addu $v0, $a0, $a1").as_deref(), Some("$v0"));
    }

    #[test]
    fn a_signed_compare_of_masked_halfwords_is_signed_mask_evidence() {
        let rows = [
            row(" ", "andi $a0, $a0, 65535", "andi $a0, $a0, 65535"),
            row("r", "slt $v0, $a0, $a1", "sltu $v0, $a0, $a1"),
            row(" ", "beqz $v0, .L1", "beqz $v0, .L1"),
        ];
        assert_eq!(signed_mask(&rows), Some(true));
        assert_eq!(signed_mask(&rows[1..]), Some(false));
    }

    #[test]
    fn a_word_store_of_a_float_product_is_float_word_evidence() {
        let rows = [
            row(" ", "mul.s $f0, $f2, $f4", "mul.s $f6, $f2, $f4"),
            row(" ", "mfc1 $a0, $f0", "nop"),
            row("r", "sw $a0, 4($s0)", "swc1 $f6, 4($s0)"),
        ];
        assert!(float_word(&rows));
        let source = "void f(float *p, float a, float b) {\n    p[1] = a * b;\n}\n";
        let strict = proposals(source, "f", "", &rows, &code(&rows, 1), &code(&rows, 2), &["-fstrict-aliasing".into()]).unwrap();
        assert!(strict.is_empty());
    }

    #[test]
    fn rows_without_evidence_make_nothing_and_odd_shapes_hand_back() {
        let rows = [row("r", "addu $v0, $a0, $a1", "addu $v0, $a1, $a0")];
        let source = "int f(int a, int b) {\n    return a + b;\n}\n";
        assert_eq!(proposals(source, "f", "", &rows, &code(&rows, 1), &code(&rows, 2), &[]), Some(vec![]));
        assert_eq!(dispatch("target_schedule_diff_repairs.proposals", &["u:x"]), Some("ni".into()));
        assert_eq!(dispatch("target_schedule_diff_repairs.other", &[]), None);
    }
}
