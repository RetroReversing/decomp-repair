//! `Feedback.order` of decompdecomp's one-function deep search (`deep_repair_feedback.Feedback`, with `repair_effects` and
//! `repair_diversity`): the search learns from what each candidate COMPILED TO.
//!
//! The caller gives every judged candidate an opaque output token (a fingerprint of what it compiled to; the search only compares
//! tokens for equality, and a candidate with none is unknown, as in the Python, which never lets a score stand in for one). A repair
//! family whose child leaves its parent's output unchanged is inert: its remaining siblings are deferred behind other families (one
//! deferred slot in eight, a history of 256), and one whose child changed the output and improved the score is productive: the
//! diversity layer prefers measured progress, keeps a probe of an untried family every fourth slot, and, once a parent's output has
//! stalled, moves the structural families to the front. Nothing is discarded: a deferred sibling is still tried, later.
//!
//! The tables (`COMPLEMENTS`, `STRUCTURAL`) are written by tools/gen_feedback_golden.py from the Python, and the whole module is
//! checked against recorded Python behaviour (tests/golden/search/feedback.json, tests/search_feedback.rs).
//!
//! Not here (they need what the library does not have): `eligible`/`continuation` (the sequence lane reads `repair_sequences`, which
//! the app learns into its database), `pairs` (`inert_pair_search` needs `paired_local_repairs`) and `prioritize_siblings` (only the
//! all-repairs profile uses it; the engine's `prefer_siblings` is its cheap form).
use crate::search_regions;
use crate::search_rows::Row;
use std::collections::{HashMap, VecDeque};

include!("search_feedback_tables.rs");

/// After this many unchanged builds in a row a family is deferred (`repair_effects.ineffective`).
pub const DEFER_INTERVAL: i64 = 8;
/// Entries each feedback history keeps (`repair_effects.HISTORY_LIMIT`).
pub const HISTORY_LIMIT: usize = 256;
/// Parent outputs the diversity layer keeps (`repair_diversity.LIMIT`).
pub const DIVERSITY_LIMIT: usize = 128;
/// Families a stalled parent is redirected away from (`repair_effects.REDIRECT`).
const REDIRECT: [&str; 3] = ["return_contract", "plain_float_slots", "narrow_expression_inline"];

/// A Python dict that deletes its oldest key first: assigning an existing key keeps its place.
#[derive(Clone, Debug)]
struct OMap<V> {
    map: HashMap<String, V>,
    order: VecDeque<String>,
}

impl<V> Default for OMap<V> {
    fn default() -> Self {
        OMap { map: HashMap::new(), order: VecDeque::new() }
    }
}

impl<V> OMap<V> {
    fn get(&self, key: &str) -> Option<&V> {
        self.map.get(key)
    }
    /// `dict.setdefault(key, make())`.
    fn entry(&mut self, key: &str, make: impl FnOnce() -> V) -> &mut V {
        if !self.map.contains_key(key) {
            self.order.push_back(key.to_string());
            self.map.insert(key.to_string(), make());
        }
        self.map.get_mut(key).unwrap()
    }
    fn set(&mut self, key: &str, value: V) {
        if self.map.insert(key.to_string(), value).is_none() {
            self.order.push_back(key.to_string());
        }
    }
    /// `while len(d) > limit: del d[next(iter(d))]`.
    fn trim(&mut self, limit: usize) {
        while self.map.len() > limit {
            let Some(oldest) = self.order.pop_front() else { break };
            self.map.remove(&oldest);
        }
    }
    fn len(&self) -> usize {
        self.map.len()
    }
}

#[derive(Clone, Debug, Default)]
struct Stat {
    trials: i64,
    discoveries: i64,
    judged: i64,
    useful: i64,
    regressed: i64,
}

#[derive(Clone, Debug, Default)]
struct DiversityRow {
    streak: i64,
    families: Vec<String>,
    yields: OMap<Vec<String>>,
    seen: Vec<String>,
    stats: OMap<Stat>,
    progress_streak: i64,
    progress_families: Vec<String>,
}

/// What a judged candidate taught: the score and output it reached, the rows the judge gave and the chain of repairs that made it.
#[derive(Clone, Debug)]
pub struct Proof {
    pub score: i64,
    pub output: Option<String>,
    pub rows: Option<Vec<Row>>,
    pub path: Vec<String>,
}

/// `repair_effects.summary`: how the candidates with a known output compared with their parent's.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Summary {
    pub identical: i64,
    pub changed_improved: i64,
    pub changed_unimproved: i64,
    pub changed_unknown_score: i64,
    pub unknown: i64,
}

/// A candidate waiting to be tried: the source it was made from and the repair family that made it.
#[derive(Clone, Debug)]
pub struct Waiting {
    pub parent: u64,
    pub family: String,
}

#[derive(Clone, Debug)]
struct Node {
    index: usize,
    parent_output: Option<String>,
    path: Vec<String>,
    /// `repair_effects.key`: this parent and this family
    key: String,
    /// `repair_effects.output_scope`: this parent output and this family
    scope: Option<String>,
    /// `repair_effects.parent_key`: the parent output
    parent_key: String,
}

#[derive(Clone, Debug, Default)]
pub struct Feedback {
    proofs: HashMap<u64, Proof>,
    scored: i64,
    compile_failed: i64,
    totals: Summary,
    stalls: OMap<i64>,
    family_no_effect: OMap<i64>,
    output_no_effect: OMap<i64>,
    diversity: OMap<DiversityRow>,
}

fn output_key(output: Option<&str>) -> String {
    match output {
        Some(token) => format!("o:{token}"),
        None => "n:".to_string(),
    }
}

fn plateau(row: &DiversityRow) -> bool {
    (row.streak >= 6 && row.families.len() >= 3) || (row.progress_streak >= 6 && row.progress_families.len() >= 3)
}

fn finite_score(value: Option<i64>) -> Option<i64> {
    value.filter(|v| *v >= 0)
}

impl Feedback {
    /// `Feedback(source, score, rows, output)`: the source the search starts from, as measured.
    pub fn new(root: u64, score: Option<i64>, rows: Option<Vec<Row>>, output: Option<String>) -> Feedback {
        let mut feedback = Feedback::default();
        feedback.set_root(root, score, rows, output);
        feedback
    }

    pub fn set_root(&mut self, root: u64, score: Option<i64>, rows: Option<Vec<Row>>, output: Option<String>) {
        if let Some(score) = score {
            self.proofs.insert(root, Proof { score, output, rows, path: vec![] });
        }
    }

    pub fn proof(&self, source: u64) -> Option<&Proof> {
        self.proofs.get(&source)
    }

    pub fn summary(&self) -> Summary {
        self.totals
    }

    /// `Feedback.record`: a judged candidate (`score` None: it did not compile). `parent_path` is the parent's own chain of repairs.
    #[allow(clippy::too_many_arguments)]
    pub fn record(&mut self, parent: u64, candidate: u64, family: &str, parent_path: &[String], score: Option<i64>, rows: Option<&[Row]>, output: Option<&str>, reused: bool) {
        let (parent_output, parent_score, baseline_rows) = match self.proofs.get(&parent) {
            Some(before) => (before.output.clone(), Some(before.score), before.rows.clone()),
            None => (None, None, None),
        };
        let mut path = parent_path.to_vec();
        path.push(family.to_string());
        if !reused {
            let seen_output = if score.is_some() { output } else { None };
            self.observe(parent, family, parent_output.as_deref(), seen_output, score, parent_score, baseline_rows.as_deref(), rows);
            if score.is_some() {
                self.scored += 1;
            } else {
                self.compile_failed += 1;
            }
        }
        if let Some(score) = score {
            self.proofs.insert(candidate, Proof { score, output: output.map(str::to_string), rows: rows.map(<[Row]>::to_vec), path });
        }
    }

    /// `repair_effects.observe` (and `repair_diversity.observe` through it).
    #[allow(clippy::too_many_arguments)]
    fn observe(&mut self, parent: u64, family: &str, parent_output: Option<&str>, output: Option<&str>, score: Option<i64>, parent_score: Option<i64>, baseline_rows: Option<&[Row]>, rows: Option<&[Row]>) {
        let scope = format!("{parent:016x}\u{0}{family}");
        let (Some(output), Some(parent_output)) = (output, parent_output) else {
            self.totals.unknown += 1;
            return;
        };
        let useful = self.diversity_observe(parent_output, output, family, score, parent_score, baseline_rows, rows);
        let same = output == parent_output;
        match (same, score, parent_score) {
            (true, _, _) => self.totals.identical += 1,
            (false, Some(s), Some(p)) if s < p => self.totals.changed_improved += 1,
            (false, Some(_), Some(_)) => self.totals.changed_unimproved += 1,
            _ => self.totals.changed_unknown_score += 1,
        }
        let parent_token = output_key(Some(parent_output));
        let stalled = useful == Some(false) || (useful.is_none() && same);
        let stall = self.stalls.get(&parent_token).copied().unwrap_or(0);
        self.stalls.set(&parent_token, if stalled { stall + 1 } else { 0 });
        self.stalls.trim(HISTORY_LIMIT);
        let local = self.family_no_effect.get(&scope).copied().unwrap_or(0);
        self.family_no_effect.set(&scope, if same { local + 1 } else { 0 });
        let shared_scope = format!("{}\u{0}{family}", output_key(Some(parent_output)));
        let shared = self.output_no_effect.get(&shared_scope).copied().unwrap_or(0);
        self.output_no_effect.set(&shared_scope, if same { shared + 1 } else { 0 });
        self.output_no_effect.trim(HISTORY_LIMIT);
        self.family_no_effect.trim(HISTORY_LIMIT);
    }

    /// `repair_diversity.observe`: None when there is no output to compare, else whether the change was useful (it changed the output
    /// and lowered the score or repaired a block of the target without damaging another).
    #[allow(clippy::too_many_arguments)]
    fn diversity_observe(&mut self, parent_output: &str, output: &str, family: &str, score: Option<i64>, parent_score: Option<i64>, baseline_rows: Option<&[Row]>, rows: Option<&[Row]>) -> Option<bool> {
        let key = output_key(Some(parent_output));
        let row = self.diversity.entry(&key, DiversityRow::default);
        let inert = parent_output == output;
        row.streak = if inert { row.streak + 1 } else { 0 };
        if inert && !row.families.iter().any(|f| f == family) {
            row.families.push(family.to_string());
            let cut = row.families.len().saturating_sub(16);
            row.families.drain(..cut);
        } else if !inert {
            row.families.clear();
        }
        let comparable = finite_score(score).zip(finite_score(parent_score));
        let mut useful = None;
        let mut regional = false;
        if let Some((score, parent_score)) = comparable {
            let before = search_regions::snapshot(baseline_rows.unwrap_or(&[]), None);
            let after = search_regions::snapshot(rows.unwrap_or(&[]), None);
            regional = search_regions::gain(&before, &after) > 0 && search_regions::damage(&before, &after) == 0 && (score as f64) <= (parent_score as f64) * 1.25;
            let is_useful = !inert && (score < parent_score || regional);
            useful = Some(is_useful);
            row.progress_streak = if is_useful { 0 } else { row.progress_streak + 1 };
            if is_useful {
                row.progress_families.clear();
            } else if !row.progress_families.iter().any(|f| f == family) {
                row.progress_families.push(family.to_string());
                let cut = row.progress_families.len().saturating_sub(16);
                row.progress_families.drain(..cut);
            }
        }
        let stats = row.stats.entry(family, Stat::default);
        if let Some((score, parent_score)) = comparable {
            stats.judged += 1;
            stats.useful += i64::from(useful == Some(true));
            stats.regressed += i64::from(score > parent_score && !regional);
        }
        stats.trials += 1;
        stats.discoveries += i64::from(output != parent_output && !row.seen.iter().any(|s| s == output));
        if !row.seen.iter().any(|s| s == output) {
            row.seen.push(output.to_string());
        }
        let cut = row.seen.len().saturating_sub(64);
        row.seen.drain(..cut);
        row.stats.trim(32);
        let outcomes = row.yields.entry(family, Vec::new);
        if !outcomes.iter().any(|o| o == output) {
            outcomes.push(output.to_string());
        }
        let cut = outcomes.len().saturating_sub(8);
        outcomes.drain(..cut);
        row.yields.trim(32);
        self.diversity.trim(DIVERSITY_LIMIT);
        useful
    }

    /// `repair_effects.ineffective`.
    fn ineffective(&self, node: &Node) -> bool {
        let local = self.family_no_effect.get(&node.key).copied().unwrap_or(0);
        let shared = node.scope.as_ref().and_then(|s| self.output_no_effect.get(s)).copied().unwrap_or(0);
        if local == 2 && shared < 4 {
            return false;
        }
        local >= 3 || shared >= 2
    }

    /// `Feedback.order`: the order the waiting candidates should be tried in, as indexes into `waiting`.
    pub fn order(&self, waiting: &[Waiting]) -> Vec<usize> {
        let nodes: Vec<Node> = waiting
            .iter()
            .enumerate()
            .map(|(index, item)| {
                let proof = self.proofs.get(&item.parent);
                let parent_output = proof.and_then(|p| p.output.clone());
                let mut path = proof.map(|p| p.path.clone()).unwrap_or_default();
                path.push(item.family.clone());
                Node {
                    index,
                    key: format!("{:016x}\u{0}{}", item.parent, item.family),
                    scope: parent_output.as_ref().map(|o| format!("{}\u{0}{}", output_key(Some(o)), item.family)),
                    parent_key: output_key(parent_output.as_deref()),
                    parent_output,
                    path,
                }
            })
            .collect();
        self.rotate(nodes).into_iter().map(|n| n.index).collect()
    }

    /// `repair_effects.rotate`.
    fn rotate(&self, pending: Vec<Node>) -> Vec<Node> {
        let (mut ordinary, deferred): (Vec<Node>, Vec<Node>) = pending.iter().cloned().partition(|n| !self.ineffective(n));
        let slot = self.scored + self.compile_failed;
        let history = |node: &Node| self.family_no_effect.get(&node.key).copied().unwrap_or(0);
        let redirect = |node: &Node| {
            node.parent_output.is_some()
                && node.path.last().is_some_and(|f| REDIRECT.contains(&f.as_str()))
                && self.stalls.get(&node.parent_key).copied().unwrap_or(0) >= 3
        };
        // Preserve the third direct sibling and one ordinary slot in four.
        if !ordinary.is_empty() && history(&ordinary[0]) != 2 && slot % 4 != 3 {
            let (first, rest): (Vec<Node>, Vec<Node>) = ordinary.into_iter().partition(|n| redirect(n));
            ordinary = [first, rest].concat();
        }
        let complementary = |node: &Node| {
            node.path.len() > 1 && COMPLEMENTS.iter().find(|entry| entry.0 == node.path[node.path.len() - 2]).is_some_and(|entry| entry.1.contains(&node.path[node.path.len() - 1].as_str()))
        };
        // Reserve one slot in four for a useful pair, without deleting inert parents.
        if slot % 4 == 2 {
            let (first, rest): (Vec<Node>, Vec<Node>) = ordinary.into_iter().partition(|n| complementary(n));
            ordinary = [first, rest].concat();
        }
        if ordinary.is_empty() || !matches!(history(&ordinary[0]), 1 | 2) {
            ordinary = self.diversity_order(ordinary, slot);
        }
        if deferred.is_empty() {
            return ordinary;
        }
        if ordinary.is_empty() {
            return pending;
        }
        // Advance fairness only for measured trials, not repeated proposal generation.
        if slot % DEFER_INTERVAL == DEFER_INTERVAL - 1 {
            let mut out = vec![deferred[0].clone()];
            out.extend(ordinary);
            out.extend(deferred.into_iter().skip(1));
            out
        } else {
            [ordinary, deferred].concat()
        }
    }

    /// `repair_diversity.order`: prefer measured useful changes; keep novelty and an untried-family probe every fourth slot.
    fn diversity_order(&self, mut nodes: Vec<Node>, slot: i64) -> Vec<Node> {
        type Key = (i64, i64, f64, i64);
        let priority = |node: &Node| -> Key {
            let family = node.path.last().cloned().unwrap_or_default();
            let row = if node.parent_output.is_some() { self.diversity.get(&node.parent_key) } else { None };
            let stalled = row.is_some_and(plateau);
            let values = row.and_then(|r| r.yields.get(&family)).map_or(0, Vec::len);
            let stats = row.and_then(|r| r.stats.get(&family)).cloned().unwrap_or_default();
            let novel = (stats.discoveries as f64) / (stats.trials.max(1) as f64) >= 0.25;
            if slot % 4 == 3 {
                return (i64::from(values > 0), 0, 0.0, 0);
            }
            let useful = (stats.useful as f64) / (stats.judged.max(1) as f64);
            let bad = stats.judged >= 2 && stats.regressed * 2 >= stats.judged;
            let tier = if useful != 0.0 {
                0
            } else if novel && stats.judged == 0 {
                1
            } else if values == 0 {
                2
            } else if bad {
                4
            } else {
                3
            };
            (i64::from(!(stalled && STRUCTURAL.contains(&family.as_str()))), tier, -useful, -i64::from(novel))
        };
        let keys: Vec<Key> = nodes.iter().map(&priority).collect();
        let mut order: Vec<usize> = (0..nodes.len()).collect();
        order.sort_by(|&a, &b| {
            let (x, y) = (&keys[a], &keys[b]);
            x.0.cmp(&y.0).then(x.1.cmp(&y.1)).then(x.2.partial_cmp(&y.2).unwrap_or(std::cmp::Ordering::Equal)).then(x.3.cmp(&y.3))
        });
        let mut slots: Vec<Option<Node>> = nodes.drain(..).map(Some).collect();
        order.into_iter().map(|i| slots[i].take().unwrap()).collect()
    }

    /// How many parent outputs the diversity layer holds (a test hook for the history limits).
    pub fn diversity_len(&self) -> usize {
        self.diversity.len()
    }
}
