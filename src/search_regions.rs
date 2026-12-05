//! `app/region_repairs.py`'s recovered-region snapshots (`snapshot`, `gain`, `damage`): which blocks of the target a candidate's
//! difference touches, so a frontier can keep a candidate that repaired a block even when its score is no better.
//!
//! A snapshot is taken of the judge's difference rows against the complete target stream. MIPS targets are read as control-flow
//! blocks plus the register dependencies inside them (`mips_regions`); anything else is cut into windows of `REGION_INSNS` target
//! instructions. Advisory only: it ranks already-judged candidates, it never says one is right.
use crate::modules::mips_regions;
use crate::search_rows::{normalized, Row};
use std::collections::BTreeMap;

/// `region_repairs.REGION_INSNS`: target instructions per fixed window.
pub const REGION_INSNS: usize = 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scheme {
    Fixed,
    ControlFlow,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Snapshot {
    /// the complete target instruction stream
    pub target: Vec<String>,
    /// differing rows per region (block number or window number, as text)
    pub losses: BTreeMap<String, i64>,
    pub scheme: Scheme,
    /// control-flow only: per register dependency, how many of its two ends differ
    pub chain_losses: BTreeMap<String, i64>,
}

impl Snapshot {
    /// `tuple(sorted(regions['losses'].items()))`, as text: what two snapshots must share to count as the same region shape.
    pub fn shape(&self) -> String {
        self.losses.iter().map(|(k, v)| format!("{k}:{v}")).collect::<Vec<_>>().join(",")
    }
}

/// `region_repairs.snapshot(rows, arch)`: None when the rows are not a complete comparison or the target is too short to cut up.
pub fn snapshot(rows: &[Row], arch: Option<&str>) -> Option<Snapshot> {
    let rows = normalized(rows);
    let mut targets: Vec<String> = vec![];
    let mut losses: BTreeMap<usize, i64> = BTreeMap::new();
    let mut positions: Vec<usize> = vec![];
    let mut changed: Vec<bool> = vec![];
    for [marker, target, _] in &rows {
        let mut index = targets.len();
        if !target.is_empty() {
            targets.push(target.clone());
        } else {
            index = index.saturating_sub(1);
        }
        positions.push(index);
        changed.push(marker != " ");
        if marker != " " {
            *losses.entry(index / REGION_INSNS).or_insert(0) += 1;
        }
    }
    if arch == Some("mips") && targets.len() >= 2 {
        let chars: Vec<Vec<char>> = targets.iter().map(|t| t.chars().collect()).collect();
        if let Ok(Some(graph)) = mips_regions::read(&chars, None) {
            let mut loss: BTreeMap<String, i64> = BTreeMap::new();
            let mut bad: std::collections::BTreeSet<usize> = std::collections::BTreeSet::new();
            for (&position, &mismatch) in positions.iter().zip(&changed) {
                if mismatch {
                    if let Some(block) = graph.block_for.get(position) {
                        *loss.entry(block.to_string()).or_insert(0) += 1;
                    }
                    bad.insert(position);
                }
            }
            let chains = graph
                .dependencies
                .iter()
                .map(|(a, b, r)| (format!("({a}, {b}, '{r}')"), i64::from(bad.contains(a)) + i64::from(bad.contains(b))))
                .collect();
            return Some(Snapshot { target: targets, losses: loss, scheme: Scheme::ControlFlow, chain_losses: chains });
        }
    }
    if targets.len() < REGION_INSNS {
        return None;
    }
    Some(Snapshot { target: targets, losses: losses.into_iter().map(|(k, v)| (k.to_string(), v)).collect(), scheme: Scheme::Fixed, chain_losses: BTreeMap::new() })
}

fn comparable(before: &Option<Snapshot>, after: &Option<Snapshot>) -> bool {
    matches!((before, after), (Some(b), Some(a)) if b.target == a.target && b.scheme == a.scheme)
}

/// `region_repairs.gain`: mismatches recovered in the same target stream (a block's or a dependency's), whatever the total score did.
pub fn gain(before: &Option<Snapshot>, after: &Option<Snapshot>) -> i64 {
    if !comparable(before, after) {
        return 0;
    }
    let (before, after) = (before.as_ref().unwrap(), after.as_ref().unwrap());
    let blocks: i64 = before.losses.iter().map(|(region, &old)| (old - after.losses.get(region).copied().unwrap_or(0)).max(0)).sum();
    let chains: i64 = before.chain_losses.iter().map(|(edge, &old)| (old - after.chain_losses.get(edge).copied().unwrap_or(old)).max(0)).sum();
    blocks + chains
}

/// `region_repairs.damage`: new mismatches in blocks (and dependencies) that were correct before; advisory, never a veto.
pub fn damage(before: &Option<Snapshot>, after: &Option<Snapshot>) -> i64 {
    if !comparable(before, after) {
        return 0;
    }
    let (before, after) = (before.as_ref().unwrap(), after.as_ref().unwrap());
    let blocks: i64 = after.losses.iter().filter(|(region, _)| before.losses.get(*region).copied().unwrap_or(0) == 0).map(|(_, &loss)| loss).sum();
    let chains: i64 = after.chain_losses.iter().filter(|(edge, _)| before.chain_losses.get(*edge).copied().unwrap_or(0) == 0).map(|(_, &loss)| loss).sum();
    blocks + chains
}
