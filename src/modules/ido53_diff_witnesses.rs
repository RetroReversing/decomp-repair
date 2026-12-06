//! The IDO 5.3 witnesses of decompdecomp's diff-gated router (app/diff_gated_repairs.py): after the measured prefix, IDO 5.3
//! runs three of the app's sub-routers, each down its own IDO 5.3 branch, and stops. Each reads the target's and the candidate's
//! instructions (`(changed, line)`, the router's `_instructions`) and names what one source repair needs:
//! - `target_memory_schedule_diff_repairs._zero_chain`: a halfword, word, halfword zeroing run the target stores from a masked
//!   zero where the candidate reloads the first halfword (`target_memory_schedule_repairs.zero_chain`);
//! - `target_conversion_diff_repairs._ido_reload`: the callees whose result the target stores straight after the call, after
//!   clearing a neighbouring field, where the candidate stores it before (`target_conversion_order_repairs.ido_store`);
//! - `target_memory_diff_repairs._timer_fields`: a countdown field the target reloads, tests and stores in one run
//!   (`target_memory_repairs.direct_timer`).
//!
//! `diff_gated_repairs.proposals` calls these and asks the named repairs for their candidates, in the Python's order; decompdecomp's
//! tests/test_diff_gated_rust.py compares the answers with the Python router's. `None` where an offset is wider than 128 bits.
use super::helpers::rx;
use super::pattern_repairs::group;
use std::collections::BTreeSet;

type Text = Vec<char>;
/// (changed, line): the router's `_instructions(rows, side)`.
pub type Code = (bool, String);

const REG: &str = r"\$[a-z0-9]+";
const NUM: &str = r"-?(?:0[xX][0-9a-fA-F]+|0|[1-9][0-9]*)";
const SYMBOL: &str = r"[A-Za-z_]\w*";

struct M {
    text: Text,
    caps: Vec<Option<usize>>,
}

impl M {
    fn g(&self, k: usize) -> String {
        group(&self.text, &self.caps, k).iter().collect()
    }
    fn opt(&self, k: usize) -> Option<String> {
        self.caps.get(2 * k).copied().flatten().map(|_| self.g(k))
    }
}

/// `re.fullmatch(pattern, line)`.
fn fm(pattern: &str, line: &str) -> Option<M> {
    let text: Text = line.chars().collect();
    let caps = rx(&[&format!(r"(?:{pattern})\Z").chars().collect::<Text>()], 0).match_at(&text, 0)?;
    Some(M { text, caps })
}

/// measured_mips_repairs.MEMORY: op, reg, offset (optional), base.
#[derive(Clone)]
struct Memory {
    op: String,
    reg: String,
    offset: Option<String>,
    base: String,
}

fn memory(line: &str) -> Option<Memory> {
    let m = fm(&format!(r"(\w+)\s+({REG}),\s*({NUM})?\(({REG})\)"), line)?;
    Some(Memory { op: m.g(1), reg: m.g(2), offset: m.opt(3), base: m.g(4) })
}

/// `int(text, 0)` of a `NUM`; `None` past 128 bits.
fn int(text: &str) -> Option<i128> {
    let (negative, digits) = match text.strip_prefix('-') { Some(rest) => (true, rest), None => (false, text) };
    let value = match digits.strip_prefix("0x").or_else(|| digits.strip_prefix("0X")) {
        Some(hex) => i128::from_str_radix(hex, 16).ok()?,
        None => digits.parse::<i128>().ok()?,
    };
    Some(if negative { -value } else { value })
}

/// `_offset(memory)`: `int(memory['offset'] or '0', 0)`.
fn offset(m: &Memory) -> Option<i128> {
    int(m.offset.as_deref().unwrap_or("0"))
}

/// `BRANCH.match(line)`.
fn branch(line: &str) -> bool {
    let text: Text = line.chars().collect();
    rx(&[&r"b(?:eq|ne|gez|gtz|lez|ltz)(?:z|l|zl)?\s".chars().collect::<Text>()], 0).match_at(&text, 0).is_some()
}

type Run = ((i128, i128, i128), (usize, Memory), (usize, Memory), (usize, Memory));

/// `_zero_chain.runs(code)`: consecutive `sh`, `sw`, `sh` stores through one base, within 12 instructions, not overlapping.
fn runs(code: &[Code]) -> Option<Vec<Run>> {
    let stores: Vec<(usize, Memory)> =
        code.iter().enumerate().filter_map(|(i, (_, line))| memory(line).filter(|m| m.op == "sh" || m.op == "sw").map(|m| (i, m))).collect();
    let mut out = vec![];
    for w in stores.windows(3) {
        let (a, b, c) = (&w[0], &w[1], &w[2]);
        if (a.1.op.as_str(), b.1.op.as_str(), c.1.op.as_str()) != ("sh", "sw", "sh") || a.1.base != b.1.base
            || b.1.base != c.1.base || c.0 - a.0 > 12
        {
            continue;
        }
        let key = (offset(&a.1)?, offset(&b.1)?, offset(&c.1)?);
        let mut ranges = [(key.0, key.0 + 2), (key.1, key.1 + 4), (key.2, key.2 + 2)];
        ranges.sort();
        if ranges.windows(2).any(|r| r[0].1 > r[1].0) {
            continue;
        }
        out.push((key, a.clone(), b.clone(), c.clone()));
    }
    Some(out)
}

/// `target_memory_schedule_diff_repairs._zero_chain(target, candidate)`.
pub fn zero_chain(target: &[Code], candidate: &[Code]) -> Option<BTreeSet<(i128, i128, i128)>> {
    let mut restored = BTreeSet::new();
    let peers = runs(candidate)?;
    for (key, a, b, c) in runs(target)? {
        let zero = target[a.0.saturating_sub(3)..c.0].iter().find_map(|(flag, line)| {
            let m = fm(&format!(r"andi\s+({REG}),\s*\$zero,\s*(?:65535|0xffff)"), line)?;
            (m.g(1) == c.1.reg && *flag).then(|| m.g(1))
        });
        let Some(zero) = zero else { continue };
        if [&a, &b, &c].iter().any(|s| s.1.reg != zero && s.1.reg != "$zero") {
            continue;
        }
        for (peer, x, y, z) in &peers {
            if *peer != key {
                continue;
            }
            for (flag, line) in &candidate[x.0 + 1..z.0] {
                if !*flag {
                    continue;
                }
                if let Some(m) = memory(line) {
                    if m.op == "lh" && m.base == x.1.base && offset(&m)? == peer.0 && (m.reg == y.1.reg || m.reg == z.1.reg) {
                        restored.insert(key);
                        break;
                    }
                }
            }
        }
    }
    Some(restored)
}

/// `_ido_reload.sites(code, target_order)`: (callee, cleared offset, stored offset, reload offset) and whether it changed.
fn reload_sites(code: &[Code], target_order: bool) -> Vec<((String, Option<String>, Option<String>, Option<String>), bool)> {
    let mut out = vec![];
    for (i, (_, line)) in code.iter().enumerate() {
        let Some(call) = fm(&format!(r"jal\s+({SYMBOL})"), line) else { continue };
        let dependent = if target_order {
            let Some((_, next)) = code.get(i + 1) else { continue };
            match memory(next) {
                Some(m) if m.op == "sw" => m,
                _ => continue,
            }
        } else {
            let found = code[i.saturating_sub(4)..(i + 2).min(code.len())].iter().find_map(|(_, text)| {
                memory(text).filter(|m| m.op == "sw" && m.reg != "$zero" && m.base != "$sp")
            });
            match found {
                Some(m) => m,
                None => continue,
            }
        };
        let region = &code[i.saturating_sub(7)..i];
        for (j, (_, text)) in region.iter().enumerate() {
            let Some(reload) = memory(text) else { continue };
            if reload.op != "lw" || reload.reg != dependent.reg || reload.base != "$sp" {
                continue;
            }
            let others = if target_order { &region[j + 1..] } else { &region[..j] };
            for (flag, op) in others {
                let Some(clear) = memory(op) else { continue };
                if clear.op == "sw" && clear.reg == "$zero" && clear.base == dependent.base && clear.offset != dependent.offset {
                    out.push(((call.g(1), clear.offset.clone(), dependent.offset.clone(), reload.offset.clone()), *flag || region[j].0));
                }
            }
        }
    }
    out
}

/// `target_conversion_diff_repairs._ido_reload(target, candidate)`.
pub fn ido_reload(target: &[Code], candidate: &[Code]) -> BTreeSet<String> {
    let peers: BTreeSet<_> = reload_sites(candidate, false).into_iter().map(|(key, _)| key).collect();
    reload_sites(target, true).into_iter().filter(|(key, changed)| *changed && peers.contains(key)).map(|(key, _)| key.0).collect()
}

/// `target_memory_diff_repairs._timer_fields(target, candidate)`.
pub fn timer_fields(target: &[Code], candidate: &[Code]) -> Option<BTreeSet<i128>> {
    let mut offsets = BTreeSet::new();
    for i in 0..target.len().saturating_sub(4) {
        let (changed, text) = &target[i];
        let Some(load) = memory(text).filter(|m| m.op == "lw") else { continue };
        if !target[i + 1].1.starts_with("blez ") {
            continue;
        }
        let Some(sub) = fm(&format!(r"subu\s+({REG}),\s*({REG}),\s*{REG}"), &target[i + 2].1).filter(|m| m.g(2) == load.reg) else { continue };
        if !target[i + 3].1.starts_with(&format!("bgtz {},", sub.g(1))) {
            continue;
        }
        let Some(store) = memory(&target[i + 4].1) else { continue };
        if store.op != "sw" || store.reg != sub.g(1) || store.base != load.base || store.offset != load.offset {
            continue;
        }
        if (*changed || target[i + 1..i + 5].iter().any(|(flag, _)| *flag))
            && candidate.iter().any(|(_, line)| memory(line).is_some_and(|m| (m.op == "lw" || m.op == "sw") && m.offset == load.offset))
            && candidate.iter().any(|(flag, line)| {
                *flag && (branch(line) || line.starts_with("subu ") || line.starts_with("lw ") || line.starts_with("sw "))
            })
        {
            offsets.insert(offset(&load)?);
        }
    }
    Some(offsets)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn code(lines: &[(bool, &str)]) -> Vec<Code> {
        lines.iter().map(|(flag, line)| (*flag, line.to_string())).collect()
    }

    #[test]
    fn a_masked_zero_chain_the_candidate_reloads_is_named_by_its_offsets() {
        let target = code(&[(true, "andi $t0, $zero, 0xffff"), (false, "sh $t0, 0x10($a0)"), (false, "sw $zero, 0x12($a0)"),
                            (false, "sh $t0, 0x16($a0)")]);
        let candidate = code(&[(false, "sh $zero, 0x10($a0)"), (true, "lh $t1, 0x10($a0)"), (false, "sw $t1, 0x12($a0)"),
                               (false, "sh $t1, 0x16($a0)")]);
        assert_eq!(zero_chain(&target, &candidate), Some(BTreeSet::from([(0x10, 0x12, 0x16)])));
        assert_eq!(zero_chain(&target, &target), Some(BTreeSet::new()));
    }

    #[test]
    fn a_store_after_the_call_and_a_cleared_neighbour_name_the_callee() {
        let target = code(&[(true, "lw $a1, 0x18($sp)"), (false, "sw $zero, 4($a1)"), (false, "jal g"), (false, "sw $a1, 8($s0)")]);
        let candidate = code(&[(false, "sw $zero, 4($a1)"), (false, "lw $a1, 0x18($sp)"), (false, "sw $a1, 8($a1)"), (false, "jal g")]);
        assert_eq!(ido_reload(&target, &candidate), BTreeSet::new()); // the candidate's store goes through another base
        let candidate = code(&[(false, "sw $zero, 4($s0)"), (false, "lw $a1, 0x18($sp)"), (false, "sw $a1, 8($s0)"), (false, "jal g")]);
        let target = code(&[(true, "lw $a1, 0x18($sp)"), (false, "sw $zero, 4($s0)"), (false, "jal g"), (false, "sw $a1, 8($s0)")]);
        assert_eq!(ido_reload(&target, &candidate), BTreeSet::from(["g".to_string()]));
    }

    #[test]
    fn a_countdown_field_is_named_by_its_offset() {
        let target = code(&[(true, "lw $v0, 0x24($a0)"), (false, "blez $v0, .L1"), (false, "subu $v1, $v0, $a1"),
                            (false, "bgtz $v1, .L2"), (false, "sw $v1, 0x24($a0)")]);
        let candidate = code(&[(true, "lw $v0, 0x24($a0)"), (false, "nop")]);
        assert_eq!(timer_fields(&target, &candidate), Some(BTreeSet::from([0x24])));
        assert_eq!(timer_fields(&target, &code(&[(false, "lw $v0, 0x24($a0)")])), Some(BTreeSet::new()));
    }
}
