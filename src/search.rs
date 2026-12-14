//! The deep permuter's search strategy, as a state machine the caller drives.
//!
//! decompdecomp's `Search` (app/deep_permuter.py, app/pair_search.py, app/search_frontier.py, app/repair_ranking.py) interleaved
//! three jobs: deciding which candidate to try next, compiling and judging it, and keeping the project database. This module is
//! the first only. A caller asks `next_batch(n)` for candidates, compiles and judges them (as many at once as it has compile
//! slots for), and says what each scored with `report(id, score, matched)`; the library decides what to propose next from those
//! scores. It never compiles, never reads a clock, a file or a database, and the same configuration, the same seed and the same
//! reports always give the same candidates in the same order (the crate's determinism rule).
//!
//! What it does, in the order the Python did it for one function:
//!   1. `baseline`   the given source itself, unless the caller already knows its score (`baseline_score`).
//!   2. local        every repair family for the current source (the `propose` families, the declared repairs of the draft, beam and
//!                   local lanes, and the permuter's explicit list of local calls), one candidate per family in turn (`round_robin`),
//!                   the finite target-backed families first (`guarded_first`). A candidate that scores below the best becomes the
//!                   new source and the search starts again on it, with the budget granted again (`_grant`: the candidates spent
//!                   reaching an improvement are added back); one that compiled but did not improve is offered to a small frontier
//!                   of alternatives. A family whose child improved on its parent gets up to three siblings moved to the front.
//!   3. pairs        after the first `MAX_SINGLES` single children of a source are judged, the best of them from different
//!                   families are composed in pairs by a line-level three-way merge (`pair_search.compose`), and the second family's
//!                   repair is asked again on the first few children (`regenerate`).
//!   4. detours      when a source is exhausted, up to three retained frontier alternatives are expanded in turn ("a bounded repair
//!                   combination on a retained alternative"); the saved best is unchanged by them.
//!   5. plateau      score-neutral steps (`neutral_plateau_pass`): from every state that improved, children that score the same are
//!                   expanded for up to `NEUTRAL_DEPTH` levels, one per family first, to reach the step that pays off after them.
//!   6. hand-off     what the library cannot do (the random C rewriter and `LineGroups`, which need a C parser) is named in
//!                   `handoff()` for the caller to run on `best_source()` with the budget left over (`Stats::handoff_budget`).
//!
//! Differences from the Python, on purpose or by necessity (docs/INTERFACE.md, "Driving a search"): the Python ranks and prunes with
//! the judge's instruction-difference rows; a report may carry them (`search_rows`: `evidence_priority`, `weak_limits`, the frontier's
//! structural and recovered-region slots, `residual_followups`), and `layout_frontiers` follow-ups borrow a saved attempt's layout.
//! Not ported: `feedback.order` (it needs the compiled output of each candidate), the deep-switch loop, regional pairs, the profile and
//! compiler passes and saved-draft restarts. The Python's one `draft_repairs.variants` pool is this crate's `propose` families plus
//! the declared repairs, in this crate's module order.
use crate::modules::difflib::Matcher;
use crate::modules::layout_frontiers;
use crate::search_feedback::{Feedback, Waiting};
use crate::search_rows::{self, Row};
use crate::propose::{hash64, propose_excluding, Given};
use crate::registry::{self, Context};
use crate::value::Value;
use std::collections::{BinaryHeap, HashMap, HashSet, VecDeque};

/// `DECOMP_SEARCH_TRACE=<file>`: one line per decision (a report applied, an improvement, the frontier after an offer, a detour), appended to
/// the file, for finding out why a search did or did not reach a source. Nothing is read or written without it.
fn trace_file() -> Option<&'static str> {
    static FILE: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    FILE.get_or_init(|| std::env::var("DECOMP_SEARCH_TRACE").ok().filter(|p| !p.is_empty())).as_deref()
}

fn trace(line: impl FnOnce() -> String) {
    use std::io::Write;
    if let Some(path) = trace_file() {
        if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
            let _ = writeln!(file, "{}", line());
        }
    }
}

/// Longest chain of repairs applied to one source before it is not expanded further (`repair_sequences.MAX_STEPS`).
pub const MAX_STEPS: usize = 4;
/// Alternatives kept (`search_frontier.WIDTH`).
pub const WIDTH: usize = 6;
/// `Search.local_repairs`: layout follow-ups tried per round (`layout_probes`).
pub const LAYOUT_PROBES: usize = 6;
/// Retained alternatives that may be expanded in one round (`detours_used`).
pub const MAX_DETOURS: usize = 3;
/// `pair_search`: single children judged to make the list, how many of the best are paired, of them per family, pairs judged.
pub const MAX_SINGLES: usize = 150;
pub const TOP_K: usize = 30;
pub const PER_FAMILY: usize = 3;
pub const PAIR_BUDGET: usize = 120;
pub const REGEN_PARENTS: usize = 3;
/// `neutral_plateau_pass`: compiles for the whole pass, below one state, levels, neutral children expanded per level.
pub const NEUTRAL_BUDGET: usize = 240;
pub const NEUTRAL_STATE: usize = 64;
pub const NEUTRAL_DEPTH: usize = 3;
pub const NEUTRAL_WIDTH: usize = 6;
/// `Search.escalate`: each stalled earlier pass widens the pair search by this share, at most `STALL_MAX` passes' worth.
pub const STALL_STEP: f64 = 0.5;
pub const STALL_MAX: usize = 4;
/// `_run`: the trials kept back for the random rewrites when they are on.
pub const RANDOM_TRIAL_WINDOW: usize = 64;
/// A search with no stated limit (the Python's `ALL_REPAIRS_VARIANTS`).
pub const ALL_REPAIRS_VARIANTS: usize = 100_000_000;
const DEFAULT_VARIANTS: usize = 2000;
/// How many candidates' difference rows are kept for ranking before the oldest are dropped.
const MAX_ROWS_KEPT: usize = 4096;
/// The most memory those rows, and the judged sources, may each hold: a row per instruction made the rows of a
/// 7,700-instruction function about 1 MB a candidate, gigabytes at `MAX_ROWS_KEPT`.
const MAX_ROWS_BYTES: usize = 256 * 1024 * 1024;
const MAX_SOURCES_BYTES: usize = 64 * 1024 * 1024;

/// Values by candidate id, the oldest dropped first past `max_entries` or `max_bytes` (the sizes are the caller's
/// estimates). The newest is always kept: the caller reads it back at once.
struct Kept<V> {
    map: HashMap<u64, (V, usize)>,
    order: VecDeque<u64>,
    bytes: usize,
    max_entries: usize,
    max_bytes: usize,
}

impl<V> Kept<V> {
    fn new(max_entries: usize, max_bytes: usize) -> Self {
        Kept { map: HashMap::new(), order: VecDeque::new(), bytes: 0, max_entries, max_bytes }
    }

    fn get(&self, id: &u64) -> Option<&V> {
        self.map.get(id).map(|(value, _)| value)
    }

    fn insert(&mut self, id: u64, value: V, size: usize) {
        match self.map.insert(id, (value, size)) {
            Some((_, old)) => self.bytes -= old,
            None => self.order.push_back(id),
        }
        self.bytes += size;
        while self.order.len() > 1 && (self.order.len() > self.max_entries || self.bytes > self.max_bytes) {
            let Some(oldest) = self.order.pop_front() else { break };
            if let Some((_, size)) = self.map.remove(&oldest) {
                self.bytes -= size;
            }
        }
    }
}

/// About the memory rows hold: three small heap strings each, which the allocator rounds up to 16 bytes.
fn rows_bytes(rows: &[Row]) -> usize {
    std::mem::size_of_val(rows) + rows.iter().flatten().map(|text| text.capacity().next_multiple_of(16)).sum::<usize>()
}
/// `Config::window` when the caller names none.
pub const DEFAULT_WINDOW: usize = 8;
/// `repair_ranking.GUARDED`: finite target-backed proposals go before generic ones (the list lives with the row readers).
pub use crate::search_rows::GUARDED;
/// Lanes the library runs itself, and the ones it hands back to the caller (they need a C parser).
pub const OWN_LANES: [&str; 5] = ["local", "registry", "pairs", "plateau", "layouts"];
pub const EXTERNAL_LANES: [&str; 2] = ["random", "line_groups"];

// ---- configuration ---------------------------------------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct Config {
    /// the function, and what the families may read (as `propose`)
    pub given: Given,
    /// `{symbol: word}` of the function's float constants, and the jump-table evidence `[[low, [targets]]]`: what the declared repairs
    /// ask for beyond `propose`'s inputs (as `decomprepair_run_json`'s context)
    pub words: Value,
    pub tables: Value,
    /// kept for callers that want a stable per-search identity; the strategy has no random choices, so it changes nothing today
    pub seed: u64,
    /// judged candidates the search may ask for, before improvements add back what they cost
    pub max_candidates: usize,
    /// the caller's time budget in minutes: advisory, the library never reads a clock
    pub minutes_hint: f64,
    /// `local`, `registry`, `pairs`, `plateau` (run here); `random`, `line_groups` (named in `handoff()`)
    pub lanes: Vec<String>,
    /// `default`, or `all_repairs`: no random rewriting, no limit but `ALL_REPAIRS_VARIANTS`, every family before any family's second child
    pub profile: String,
    /// earlier passes that left this function unimproved (`stalled_passes`): widens the pair search
    pub stalled_passes: usize,
    /// the score of `given.source` when the caller already has it; else the first candidate is the source itself
    pub baseline_score: Option<i64>,
    /// `(index, count)`: of several searches on one function, this one tries only the candidates whose hash is `index` modulo `count`
    pub shard: Option<(usize, usize)>,
    /// How many candidates may be out at once, reported or not. Reports are applied in the order the candidates were handed out, and
    /// a new candidate is proposed only from the state after the reports `window` places back, so the candidates are the same
    /// whatever order the reports arrive in. Set it to the number of compile slots; the default suits a handful.
    pub window: usize,
    /// Select the frontier by what the rows say (`search_rows::select_frontier`, the Python's structural slots) as well as by score and
    /// layout (default; it needs the judge's rows, and without them the beam is the numeric one). With `frontier_numeric_first` the numeric
    /// beam's two first slots stay where they were, so rows only add alternatives: the Python-faithful order alone lost a three-repair
    /// detour the numeric beam finds (an `abs_s32` draft: 0 of 10 runs against 10 of 10), which the Python search also misses.
    pub frontier_rows: bool,
    /// With `frontier_rows`: pin the numeric beam's two first slots, and let the structural slots fill the rest (default).
    pub frontier_numeric_first: bool,
    /// Learn from what each candidate compiled to (`search_feedback`, the Python's `Feedback.order`): the caller gives every report an
    /// `output` token, and a family whose children leave their parent's output unchanged has its remaining siblings deferred. Off
    /// by default; without tokens it changes nothing. Not used by the `all_repairs` profile (the Python skips it there too).
    pub feedback: bool,
    /// Earlier attempts of the function whose layout may be borrowed (`layout_frontiers.saved`: at most 32 private attempts, read by the caller).
    pub saved_layouts: Vec<String>,
}

impl Config {
    pub fn new(source: &str, name: &str) -> Config {
        Config {
            given: Given::new(source, name),
            words: Value::Null,
            tables: Value::Null,
            seed: 0,
            max_candidates: DEFAULT_VARIANTS,
            minutes_hint: 0.0,
            lanes: ["local", "registry", "pairs", "plateau", "layouts", "random"].iter().map(|s| s.to_string()).collect(),
            profile: "default".into(),
            stalled_passes: 0,
            baseline_score: None,
            shard: None,
            window: DEFAULT_WINDOW,
            frontier_rows: true,
            frontier_numeric_first: true,
            saved_layouts: vec![],
            feedback: false,
        }
    }

    pub fn from_json(text: &str) -> Result<Config, String> {
        let value = Value::from_json(text).ok_or("the configuration is not valid JSON")?;
        let Value::Map(_) = value else { return Err("the configuration is a JSON object".into()) };
        let string = |key: &str| value.get(key).and_then(Value::as_str).map(String::from);
        let source = string("source").ok_or("a configuration needs a string `source`")?;
        let name = string("name").ok_or("a configuration needs a string `name`")?;
        let mut config = Config::new(&source, &name);
        config.given.header = string("header").unwrap_or_default();
        config.given.arch = string("arch");
        config.given.asm = string("asm");
        config.given.callees = string("callees");
        config.given.language = string("language");
        config.given.int_bits = value.get("int_bits").and_then(Value::as_int);
        if let Some(Value::List(flags)) = value.get("flags") {
            config.given.flags = Some(flags.iter().filter_map(|f| f.as_str().map(String::from)).collect());
        }
        config.words = match value.get("words") {
            Some(Value::Map(entries)) => Value::List(entries.iter().map(|(k, v)| Value::List(vec![Value::str(k.clone()), v.clone()])).collect()),
            Some(other) => other.clone(),
            None => Value::Null,
        };
        config.tables = value.get("tables").cloned().unwrap_or(Value::Null);
        config.seed = value.get("seed").and_then(Value::as_int).unwrap_or(0) as u64;
        if let Some(n) = value.get("max_candidates").and_then(Value::as_int) {
            config.max_candidates = n.max(0) as usize;
        }
        config.minutes_hint = match value.get("minutes_hint") {
            Some(Value::Int(n)) => *n as f64,
            Some(Value::Float(f)) => *f,
            _ => 0.0,
        };
        if let Some(Value::List(lanes)) = value.get("lanes") {
            let lanes: Vec<String> = lanes.iter().filter_map(|l| l.as_str().map(String::from)).collect();
            if let Some(bad) = lanes.iter().find(|l| !OWN_LANES.contains(&l.as_str()) && !EXTERNAL_LANES.contains(&l.as_str())) {
                return Err(format!("unknown lane `{bad}` (one of {OWN_LANES:?} or {EXTERNAL_LANES:?})"));
            }
            if !lanes.is_empty() {
                config.lanes = lanes;
            }
        }
        if let Some(profile) = string("profile") {
            if profile != "default" && profile != "all_repairs" {
                return Err(format!("unknown profile `{profile}` (default or all_repairs)"));
            }
            config.profile = profile;
        }
        if config.profile == "all_repairs" {
            config.lanes.retain(|l| !EXTERNAL_LANES.contains(&l.as_str()));
            if value.get("max_candidates").is_none() {
                config.max_candidates = ALL_REPAIRS_VARIANTS;
            }
        }
        config.stalled_passes = value.get("stalled_passes").and_then(Value::as_int).unwrap_or(0).max(0) as usize;
        config.baseline_score = value.get("baseline_score").and_then(Value::as_int);
        if let Some(window) = value.get("window").and_then(Value::as_int) {
            config.window = window.max(1) as usize;
        }
        config.frontier_rows = value.get("frontier_rows").and_then(Value::as_bool).unwrap_or(true);
        config.frontier_numeric_first = value.get("frontier_numeric_first").and_then(Value::as_bool).unwrap_or(true);
        config.feedback = value.get("feedback").and_then(Value::as_bool).unwrap_or(false);
        if let Some(Value::List(layouts)) = value.get("layouts") {
            config.saved_layouts = layouts.iter().filter_map(|l| l.as_str().map(String::from)).collect();
        }
        if let Some(Value::List(shard)) = value.get("shard") {
            if let [Value::Int(index), Value::Int(count)] = shard.as_slice() {
                if *count > 0 && *index >= 0 && index < count {
                    config.shard = Some((*index as usize, *count as usize));
                } else {
                    return Err("`shard` is [index, count] with 0 <= index < count".into());
                }
            }
        }
        Ok(config)
    }

    fn lane(&self, name: &str) -> bool {
        self.lanes.iter().any(|l| l == name)
    }

    fn all_repairs(&self) -> bool {
        self.profile == "all_repairs"
    }

    /// `escalation(stalled)`: x1 for a function never stalled, up to x3.
    pub fn pair_scale(&self) -> f64 {
        1.0 + STALL_STEP * self.stalled_passes.min(STALL_MAX) as f64
    }
}

// ---- what the caller sees --------------------------------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
pub struct Candidate {
    /// `propose::hash64` of the source: stable, and what `report` is told
    pub id: u64,
    pub family: String,
    pub source: String,
    /// the candidate this was made from (the source of its repair), none for the baseline
    pub parent: Option<u64>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Stats {
    /// candidates handed out
    pub tested: usize,
    /// candidates the search may still ask for (grows when an improvement is found)
    pub limit: usize,
    pub compile_failed: usize,
    pub improvements: usize,
    /// alternatives the frontier dropped
    pub frontier_pruned: usize,
    /// sources not expanded because their repair chain was `MAX_STEPS` long
    pub depth_limit: usize,
    /// sources expanded, and children generated in all
    pub expansions: usize,
    pub generated: usize,
    pub phase: String,
    pub best_score: Option<i64>,
    /// why the search ended, empty while it runs: `matched`, `exhausted`, `variant_limit`
    pub reason: String,
    /// candidates left for the hand-off lanes
    pub handoff_budget: usize,
    /// `repair_effects.summary` when `Config::feedback` is on: how the judged candidates' outputs compared with their parents'
    pub feedback: Option<crate::search_feedback::Summary>,
}

#[derive(Clone, Debug)]
struct Item {
    family: String,
    source: String,
    id: u64,
    parent: Option<u64>,
    /// the repair chain from the root the search started this expansion from
    path: Vec<String>,
    /// counts toward the singles the pair search waits for
    single: bool,
    epoch: u64,
    kind: Kind,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Baseline,
    Local,
    Plateau,
}

#[derive(Clone, Debug)]
struct Root {
    source: String,
    id: u64,
    path: Vec<String>,
}

#[derive(Clone, Debug)]
struct Node {
    source: String,
    id: u64,
    score: i64,
    path: Vec<String>,
    layout: [usize; 7],
    /// the row-derived features the structural slots select on (default when the judge gave no rows)
    features: search_rows::FrontierNode,
    /// the order nodes were first offered in (the detours of a structural frontier are taken in it)
    seq: u64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Phase {
    Baseline,
    Local,
    Plateau,
    Finished,
}

struct Plateau {
    /// min-heap of (score, order, source, path)
    states: BinaryHeap<std::cmp::Reverse<(i64, u64, String, Vec<String>)>>,
    order: u64,
    scored: HashMap<String, Option<i64>>,
    done: HashSet<String>,
    lowest: i64,
    budget: usize,
    /// the state being expanded: its score, the sources of the current level (with trails), neutral children found, level number, allowance
    level: Option<(i64, Vec<(String, Vec<String>)>, usize, usize)>,
    /// the current level's children in the order they are judged, and how many were handed out
    items: Vec<(String, String, Vec<String>)>,
    handed: usize,
    neutral: Vec<(String, (String, Vec<String>))>,
}

pub struct Searcher {
    cfg: Config,
    phase: Phase,
    seen: HashSet<u64>,
    scores: HashMap<u64, i64>,
    best: Option<(u64, i64)>,
    best_source: String,
    best_path: Vec<String>,
    root: Root,
    /// the current source's candidates: singles first (pairs are composed once they are judged), then the rest
    head: VecDeque<Item>,
    tail: VecDeque<Item>,
    pairs_done: HashSet<u64>,
    singles: Vec<(i64, String, String)>,
    head_out: usize,
    epoch: u64,
    need_expand: bool,
    pending: HashMap<u64, Item>,
    /// the ids handed out and not yet applied, oldest first; their reports are applied in this order
    order: VecDeque<u64>,
    /// reports that have come in and wait for their turn
    arrived: HashMap<u64, (Option<i64>, bool, Option<Vec<Row>>, Option<String>)>,
    /// `search_feedback`: what the judged candidates compiled to (when `Config::feedback`), and whether the queues need ordering again
    fb: Option<Feedback>,
    fb_dirty: bool,
    /// the judge's difference rows of the candidates judged so far (what the row readers rank with), by candidate id
    rows: Kept<Vec<Row>>,
    /// the rows of the source the search is expanding
    root_rows: Option<Vec<Row>>,
    /// `repair_ranking.weak_limits` of the root's rows, and the trials each family has had
    weak_limits: HashMap<String, usize>,
    weak_trials: HashMap<String, usize>,
    /// residual follow-up bursts so far (`residual_followups.BURSTS`)
    residual_bursts: usize,
    expanded: HashSet<u64>,
    frontier: Vec<Node>,
    detours_used: HashSet<u64>,
    node_seq: u64,
    /// `layout_frontiers`: the reservoir of source layouts to borrow, the follow-ups spent, and the source of every judged candidate (a parent's)
    layout_pool: Vec<Vec<char>>,
    layout_probes: usize,
    layout_seeded: bool,
    known_sources: Kept<String>,
    depth_stop: bool,
    tested: usize,
    limit: usize,
    base_limit: usize,
    local_reserve: usize,
    compile_failed: usize,
    improvements: usize,
    frontier_pruned: usize,
    depth_limit: usize,
    expansions: usize,
    generated: usize,
    baseline_out: bool,
    round_start: Option<i64>,
    plateau: Option<Plateau>,
    plateau_ran: bool,
    reason: String,
    handoff: Vec<String>,
}

impl Searcher {
    pub fn new(cfg: Config) -> Searcher {
        let source = cfg.given.source.clone();
        let id = hash64(&source);
        let limit = cfg.max_candidates;
        let fb = (cfg.feedback && !cfg.all_repairs()).then(Feedback::default);
        let mut searcher = Searcher {
            phase: Phase::Baseline,
            seen: HashSet::from([id]),
            scores: HashMap::new(),
            best: None,
            best_source: source.clone(),
            best_path: vec![],
            root: Root { source, id, path: vec![] },
            head: VecDeque::new(),
            tail: VecDeque::new(),
            pairs_done: HashSet::new(),
            singles: vec![],
            head_out: 0,
            epoch: 0,
            need_expand: true,
            pending: HashMap::new(),
            order: VecDeque::new(),
            arrived: HashMap::new(),
            fb,
            fb_dirty: false,
            rows: Kept::new(MAX_ROWS_KEPT, MAX_ROWS_BYTES),
            root_rows: None,
            weak_limits: HashMap::new(),
            weak_trials: HashMap::new(),
            residual_bursts: 0,
            expanded: HashSet::new(),
            frontier: vec![],
            detours_used: HashSet::new(),
            node_seq: 0,
            layout_pool: vec![],
            layout_probes: 0,
            layout_seeded: false,
            known_sources: Kept::new(MAX_ROWS_KEPT * 4, MAX_SOURCES_BYTES),
            depth_stop: false,
            tested: 0,
            limit,
            base_limit: limit,
            local_reserve: 0,
            compile_failed: 0,
            improvements: 0,
            frontier_pruned: 0,
            depth_limit: 0,
            expansions: 0,
            generated: 0,
            baseline_out: false,
            round_start: None,
            plateau: None,
            plateau_ran: false,
            reason: String::new(),
            handoff: vec![],
            cfg,
        };
        if let Some(score) = searcher.cfg.baseline_score {
            searcher.accept_baseline(score);
        }
        searcher
    }

    pub fn done(&self) -> bool {
        self.phase == Phase::Finished
    }

    pub fn best(&self) -> Option<(u64, i64)> {
        self.best
    }

    pub fn best_source(&self) -> &str {
        &self.best_source
    }

    /// The lanes the library cannot run, to run on `best_source()` with `stats().handoff_budget` candidates once `done()`.
    pub fn handoff(&self) -> &[String] {
        &self.handoff
    }

    pub fn stats(&self) -> Stats {
        Stats {
            tested: self.tested,
            limit: self.limit,
            compile_failed: self.compile_failed,
            improvements: self.improvements,
            frontier_pruned: self.frontier_pruned,
            depth_limit: self.depth_limit,
            expansions: self.expansions,
            generated: self.generated,
            phase: match self.phase {
                Phase::Baseline => "baseline",
                Phase::Local => "local repairs",
                Phase::Plateau => "neutral steps",
                Phase::Finished => "finished",
            }
            .into(),
            best_score: self.best.map(|b| b.1),
            reason: self.reason.clone(),
            handoff_budget: self.limit.saturating_sub(self.tested),
            feedback: self.fb.as_ref().map(Feedback::summary),
        }
    }

    fn pairs_pending(&self) -> bool {
        self.cfg.lane("pairs") && !self.pairs_done.contains(&self.root.id)
    }

    fn finish(&mut self, reason: &str) {
        self.phase = Phase::Finished;
        self.reason = reason.into();
        self.head.clear();
        self.tail.clear();
        if reason != "matched" {
            self.handoff = EXTERNAL_LANES.iter().filter(|l| self.cfg.lane(l)).map(|l| l.to_string()).collect();
        }
    }

    fn accept_baseline(&mut self, score: i64) {
        let id = self.root.id;
        self.scores.insert(id, score);
        self.best = Some((id, score));
        self.round_start = Some(score);
        if score <= 0 {
            self.best = Some((id, 0));
            self.finish("matched");
        } else {
            self.phase = Phase::Local;
            self.set_local_reserve();
        }
    }

    /// `_run`: when random rewriting follows, a quarter of what is left (at most `RANDOM_TRIAL_WINDOW`, at least one) is kept for it.
    fn set_local_reserve(&mut self) {
        self.local_reserve = if self.cfg.lane("random") && !self.cfg.all_repairs() {
            let remaining = self.limit.saturating_sub(self.tested);
            RANDOM_TRIAL_WINDOW.min((remaining / 4).max(1))
        } else {
            0
        };
    }

    fn local_cap(&self) -> usize {
        self.limit.saturating_sub(self.local_reserve)
    }

    /// `_grant`: an improvement earns the whole budget again from here.
    fn grant(&mut self) {
        let wanted = self.tested + self.base_limit;
        if wanted > self.limit {
            self.limit = wanted;
        }
        self.set_local_reserve();
    }

    // ---- handing out candidates --------------------------------------------------------------------------------------------

    /// Up to `n` candidates to compile and judge next. Fewer (or none) when the search needs reports before it can say more; none
    /// and `done()` when it has ended. Hand out as many as there are compile slots: more at once only costs what an improvement
    /// would have saved.
    pub fn next_batch(&mut self, n: usize) -> Vec<Candidate> {
        let mut out = vec![];
        while out.len() < n && !self.done() {
            // The window is full: nothing more is proposed until the oldest report has been applied.
            if self.order.len() >= self.cfg.window.max(1) {
                if self.commit_front() {
                    continue;
                }
                break;
            }
            if self.tested >= self.limit.min(self.local_cap_for_phase()) {
                // the end is decided on everything handed out: a report not yet applied may still improve the best and earn more
                if !self.pending.is_empty() {
                    if self.commit_front() {
                        continue;
                    }
                    break;
                }
                let reason = if self.tested >= self.limit { "variant_limit" } else { "exhausted" };
                self.finish(reason);
                break;
            }
            let item = match self.phase {
                Phase::Baseline => {
                    if self.baseline_out {
                        // the baseline's score decides everything after it: apply it as soon as it has come in
                        if self.commit_front() {
                            continue;
                        }
                        break;
                    }
                    self.baseline_out = true;
                    let source = self.cfg.given.source.clone();
                    Some(Item { family: "baseline".into(), id: hash64(&source), source, parent: None, path: vec![], single: false, epoch: self.epoch, kind: Kind::Baseline })
                }
                Phase::Local => self.next_local(),
                Phase::Plateau => self.next_plateau(),
                Phase::Finished => None,
            };
            let Some(item) = item else {
                if self.waiting() {
                    // the next step needs reports: apply the oldest one that has come in, or wait for it
                    if self.commit_front() {
                        continue;
                    }
                    break;
                }
                continue;
            };
            if let Some((index, count)) = self.cfg.shard {
                if item.kind != Kind::Baseline && (item.id % count as u64) as usize != index {
                    continue;
                }
            }
            self.seen.insert(item.id);
            self.tested += 1;
            if item.single && item.epoch == self.epoch {
                self.head_out += 1;
            }
            out.push(Candidate { id: item.id, family: item.family.clone(), source: item.source.clone(), parent: item.parent });
            self.order.push_back(item.id);
            self.pending.insert(item.id, item);
        }
        out
    }

    /// While in a local phase the budget for it excludes what is kept for the hand-off lanes.
    fn local_cap_for_phase(&self) -> usize {
        match self.phase {
            Phase::Local | Phase::Plateau => self.local_cap(),
            _ => self.limit,
        }
    }

    /// True when the next step needs reports that have not come in yet.
    fn waiting(&self) -> bool {
        !self.pending.is_empty() && !self.done()
    }

    /// `repair_ranking.weak_limits`: a family with an exploration allowance is skipped once it has had it. Counts the trial it allows.
    fn weak_spent(&mut self, item: &Item) -> bool {
        let Some(limit) = self.weak_limits.get(&item.family).copied() else { return false };
        let trials = self.weak_trials.entry(item.family.clone()).or_insert(0);
        if *trials >= limit {
            return true;
        }
        *trials += 1;
        false
    }

    fn next_local(&mut self) -> Option<Item> {
        loop {
            if self.need_expand {
                if !self.pending.is_empty() {
                    return None; // reports for the old source may still improve it: the new expansion waits for them
                }
                self.need_expand = false;
                self.expand_root();
            }
            self.feedback_order();
            if let Some(item) = self.head.pop_front() {
                if self.seen.contains(&item.id) || self.weak_spent(&item) {
                    continue;
                }
                return Some(item);
            }
            if self.head_out > 0 {
                return None; // the singles are still being judged: the pairs are composed from their scores
            }
            if self.pairs_pending() && self.compose_pairs() {
                continue;
            }
            if let Some(item) = self.tail.pop_front() {
                if self.seen.contains(&item.id) || self.weak_spent(&item) {
                    continue;
                }
                return Some(item);
            }
            // this source is exhausted: what is still being judged may yet improve it or join the frontier
            if !self.pending.is_empty() {
                return None;
            }
            if self.next_detour() {
                continue;
            }
            self.start_plateau();
            return None;
        }
    }

    /// `Search.local_repairs`' next source: the best one, else a retained alternative (at most three per round, one expansion each).
    fn next_detour(&mut self) -> bool {
        if self.depth_stop {
            return false;
        }
        let pick = self
            .frontier
            .iter()
            .find(|n| !self.detours_used.contains(&n.id) && !self.expanded.contains(&n.id) && !self.seen.contains(&n.id))
            .or_else(|| self.frontier.iter().find(|n| !self.detours_used.contains(&n.id) && !self.expanded.contains(&n.id)))
            .cloned();
        match pick {
            Some(node) if self.detours_used.len() < MAX_DETOURS => {
                trace(|| format!("DETOUR {:016x} score {} {}", node.id, node.score, node.path.join("+")));
                self.detours_used.insert(node.id);
                self.root = Root { source: node.source, id: node.id, path: node.path };
                self.bump_epoch();
                self.need_expand = true;
                true
            }
            _ => false,
        }
    }

    fn bump_epoch(&mut self) {
        self.epoch += 1;
        self.head.clear();
        self.tail.clear();
        self.singles.clear();
        self.head_out = 0;
    }

    fn start_plateau(&mut self) {
        if self.cfg.lane("plateau") && !self.plateau_ran && self.best.is_some_and(|b| b.1 > 0) {
            self.plateau_ran = true;
            let best = self.best.map_or(0, |b| b.1);
            let budget = NEUTRAL_BUDGET.min(self.local_cap().saturating_sub(self.tested) / 2);
            let mut plateau = Plateau {
                states: BinaryHeap::new(),
                order: 0,
                scored: HashMap::from([(self.best_source.clone(), Some(best))]),
                done: HashSet::new(),
                lowest: best,
                budget,
                level: None,
                items: vec![],
                handed: 0,
                neutral: vec![],
            };
            plateau.states.push(std::cmp::Reverse((best, 0, self.best_source.clone(), self.best_path.clone())));
            plateau.order = 1;
            self.plateau = Some(plateau);
            self.phase = Phase::Plateau;
            return;
        }
        self.end_round();
    }

    /// `next_round`: another round of every pass while the last one improved the best.
    fn end_round(&mut self) {
        let improved = matches!((self.round_start, self.best), (Some(start), Some((_, now))) if now < start);
        if improved && self.best.is_some_and(|b| b.1 > 0) && self.tested < self.local_cap() {
            self.round_start = self.best.map(|b| b.1);
            self.root = Root { source: self.best_source.clone(), id: hash64(&self.best_source), path: self.best_path.clone() };
            self.expanded.clear();
            self.detours_used.clear();
            self.frontier.clear();
            self.pairs_done.clear();
            self.layout_pool.clear();
            self.layout_probes = 0;
            self.layout_seeded = false;
            self.plateau = None;
            self.plateau_ran = false;
            self.depth_stop = false;
            self.phase = Phase::Local;
            self.need_expand = true;
            self.bump_epoch();
            return;
        }
        self.finish("exhausted");
    }

    // ---- generating -------------------------------------------------------------------------------------------------------

    fn expand_root(&mut self) {
        if !self.layout_seeded {
            self.seed_layouts();
        }
        self.expanded.insert(self.root.id);
        if self.root.path.len() >= MAX_STEPS {
            // the Python goes on only for a chain the output feedback proves worth a loan (`feedback.eligible`), which needs rows
            self.depth_limit += 1;
            self.depth_stop = true;
            return;
        }
        self.expansions += 1;
        let rows = self.root_rows.clone();
        self.weak_limits = match (&rows, self.cfg.all_repairs()) {
            (Some(rows), false) => search_rows::weak_limits(rows, self.cfg.given.arch.as_deref()).into_iter().map(|(f, n)| (f.to_string(), n)).collect(),
            _ => HashMap::new(),
        };
        let pairs = generate_ranked(&self.cfg, &self.root.source, &self.seen, rows.as_deref());
        self.generated += pairs.len();
        let singles_limit = (MAX_SINGLES as f64 * self.cfg.pair_scale()) as usize;
        let want_pairs = self.cfg.lane("pairs") && !self.pairs_done.contains(&self.root.id);
        for (index, (family, source)) in pairs.into_iter().enumerate() {
            let id = hash64(&source);
            let mut path = self.root.path.clone();
            path.push(family.clone());
            let single = want_pairs && index < singles_limit;
            let item = Item { family, source, id, parent: Some(self.root.id), path, single, epoch: self.epoch, kind: Kind::Local };
            if single {
                self.head.push_back(item);
            } else {
                self.tail.push_back(item);
            }
        }
        self.singles.clear();
        self.fb_dirty = true;
    }

    /// `Feedback.order` on the candidates waiting for this source (`Search.local_repairs` orders its queue each time a trial or a new
    /// batch of choices makes it dirty): the singles and the rest are ordered separately, so the singles still come first, and then
    /// `guarded_first` puts the guarded families ahead again, as the Python does after `order`.
    fn feedback_order(&mut self) {
        if !self.fb_dirty {
            return;
        }
        self.fb_dirty = false;
        let Some(feedback) = self.fb.as_ref() else { return };
        for queue in [&mut self.head, &mut self.tail] {
            if queue.len() < 2 {
                continue;
            }
            let waiting: Vec<Waiting> = queue.iter().map(|item| Waiting { parent: item.parent.unwrap_or(self.root.id), family: item.family.clone() }).collect();
            let mut items: Vec<Option<Item>> = queue.drain(..).map(Some).collect();
            let permutation = feedback.order(&waiting);
            let moved = permutation.iter().enumerate().filter(|(place, from)| place != *from).count();
            let mut ordered: Vec<Item> = permutation.into_iter().filter_map(|i| items[i].take()).collect();
            ordered.sort_by_key(|item| GUARDED.iter().position(|g| *g == item.family).unwrap_or(GUARDED.len()));
            trace(|| format!("feedback order {} candidates, {} moved, first {}", ordered.len(), moved, ordered.first().map_or("-", |item| item.family.as_str())));
            queue.extend(ordered);
        }
    }

    /// `pair_search.compose` on the singles judged so far: the pairs go in front of the rest of the source's candidates.
    fn compose_pairs(&mut self) -> bool {
        self.pairs_done.insert(self.root.id);
        let scale = self.cfg.pair_scale();
        let singles = std::mem::take(&mut self.singles);
        if singles.is_empty() {
            return false;
        }
        let root = self.root.clone();
        let cfg = self.cfg.clone();
        let seen = self.seen.clone();
        let rows = self.root_rows.clone();
        let regenerate = |parent: &str| generate_ranked(&cfg, parent, &seen, rows.as_deref());
        let composed = compose(&root.source, &singles, (TOP_K as f64 * scale) as usize, PER_FAMILY, (PAIR_BUDGET as f64 * scale) as usize, Some(&regenerate), &seen);
        let mut any = false;
        for (family, source) in composed {
            let id = hash64(&source);
            if self.seen.contains(&id) {
                continue;
            }
            let mut path = root.path.clone();
            path.push(family.clone());
            self.head.push_back(Item { family, source, id, parent: Some(root.id), path, single: true, epoch: self.epoch, kind: Kind::Local });
            self.fb_dirty = true;
            any = true;
        }
        any
    }

    // ---- the plateau -------------------------------------------------------------------------------------------------------

    /// `neutral_plateau_pass`, as a state machine: judge a level's children, then decide which become states and which are expanded.
    fn next_plateau(&mut self) -> Option<Item> {
        loop {
            let cfg = self.cfg.clone();
            let cap_left = self.local_cap().saturating_sub(self.tested);
            let plateau = self.plateau.as_mut()?;
            if plateau.level.is_none() {
                if plateau.budget == 0 || plateau.lowest == 0 {
                    break;
                }
                let Some(std::cmp::Reverse((score, _, source, path))) = plateau.states.pop() else { break };
                if plateau.done.contains(&source) {
                    continue;
                }
                plateau.done.insert(source.clone());
                let allowance = plateau.budget.min(NEUTRAL_STATE);
                plateau.level = Some((score, vec![(source, path)], 0, allowance));
                plateau.items.clear();
                plateau.handed = 0;
                plateau.neutral.clear();
                level_items(plateau, &cfg);
            }
            // hand out the level's children that have no score yet
            while plateau.handed < plateau.items.len() {
                let (family, child, trail) = plateau.items[plateau.handed].clone();
                plateau.handed += 1;
                if plateau.scored.contains_key(&child) {
                    continue;
                }
                let id = hash64(&child);
                if let Some(known) = self.scores.get(&id) {
                    plateau.scored.insert(child, Some(*known)); // judged earlier in this search: the same score, no compile
                    continue;
                }
                let allowance_left = plateau.level.as_ref().map_or(0, |l| l.3);
                if allowance_left == 0 || plateau.lowest == 0 || cap_left == 0 {
                    plateau.handed = plateau.items.len();
                    break;
                }
                if let Some(level) = plateau.level.as_mut() {
                    level.3 -= 1;
                }
                plateau.budget = plateau.budget.saturating_sub(1);
                plateau.scored.insert(child.clone(), None);
                if self.seen.contains(&id) {
                    continue; // judged earlier and did not compile
                }
                let mut path = trail.clone();
                path.push(family.clone());
                let label = path.join("+");
                return Some(Item { family: label, id, source: child, parent: None, path, single: false, epoch: self.epoch, kind: Kind::Plateau });
            }
            if !self.pending.is_empty() {
                return None; // wait for the level's reports
            }
            // classify the level
            let plateau = self.plateau.as_mut()?;
            let (level_score, _frontier, depth, allowance) = plateau.level.take()?;
            let mut neutral = vec![];
            let items = std::mem::take(&mut plateau.items);
            for (family, child, trail) in &items {
                let score = plateau.scored.get(child).copied().flatten();
                let Some(score) = score else { continue };
                if plateau.done.contains(child) {
                    continue;
                }
                let mut trail_with = trail.clone();
                trail_with.push(family.clone());
                if score < level_score {
                    plateau.states.push(std::cmp::Reverse((score, plateau.order, child.clone(), trail_with)));
                    plateau.order += 1;
                    plateau.lowest = plateau.lowest.min(score);
                } else if score == level_score {
                    neutral.push((family.clone(), (child.clone(), trail_with)));
                }
            }
            if allowance == 0 || plateau.lowest == 0 || neutral.is_empty() || depth + 1 >= NEUTRAL_DEPTH {
                continue;
            }
            let next = neutral_frontier(&neutral, NEUTRAL_WIDTH);
            plateau.level = Some((level_score, next.into_iter().map(|(_, item)| item).collect(), depth + 1, allowance));
            plateau.handed = 0;
            level_items(plateau, &cfg);
        }
        self.plateau = None;
        self.end_round();
        None
    }

    // ---- reports -----------------------------------------------------------------------------------------------------------

    /// What a candidate scored: `score` is the instruction difference (lower is better), none when it did not compile; `matched`
    /// says the judge found it byte-identical (a score of 0 means the same).
    pub fn report(&mut self, id: u64, score: Option<i64>, matched: bool) {
        self.report_rows(id, score, matched, None);
    }

    /// `report` with the judge's difference rows of the candidate (`[marker, target, candidate]` per instruction): the search ranks
    /// its next candidates by what the difference says (`search_rows`). A report without rows is as before.
    pub fn report_rows(&mut self, id: u64, score: Option<i64>, matched: bool, rows: Option<Vec<Row>>) {
        self.report_output(id, score, matched, rows, None);
    }

    /// `report_rows` with the candidate's output token: an opaque fingerprint of what it compiled to, compared for equality only
    /// (`Config::feedback`). None: unknown, as when the judge could not say.
    pub fn report_output(&mut self, id: u64, score: Option<i64>, matched: bool, rows: Option<Vec<Row>>, output: Option<String>) {
        if !self.pending.contains_key(&id) || self.arrived.contains_key(&id) {
            return;
        }
        self.arrived.insert(id, (score, matched, rows, output));
        // With the window full, the next thing `next_batch` does is apply the oldest report, so it is applied here and `best()` is
        // current; otherwise the report waits for `next_batch`, which applies it at the point the strategy needs it, whenever it came.
        while self.order.len() >= self.cfg.window.max(1) && self.commit_front() {}
    }

    /// Apply the oldest handed-out candidate's report, if it has come in. The reports are applied in hand-out order and the next
    /// candidates are proposed from the state after exactly the reports the window demands, so arrival order changes nothing.
    fn commit_front(&mut self) -> bool {
        let Some(&id) = self.order.front() else { return false };
        let Some((score, matched, rows, output)) = self.arrived.remove(&id) else { return false };
        self.order.pop_front();
        self.apply_report(id, score, matched, rows, output);
        true
    }

    fn apply_report(&mut self, id: u64, score: Option<i64>, matched: bool, rows: Option<Vec<Row>>, output: Option<String>) {
        let Some(item) = self.pending.remove(&id) else { return };
        let current = item.epoch == self.epoch;
        if let Some(feedback) = self.fb.as_mut() {
            // `Feedback.record` after every trial of a local source (a compile failure included): the baseline is the root's proof
            let measured = if matched { Some(0) } else { score };
            match (item.kind, item.parent) {
                (Kind::Baseline, _) => feedback.set_root(id, measured, rows.clone(), output.clone()),
                (Kind::Local, Some(parent)) => {
                    let parent_path = item.path[..item.path.len().saturating_sub(1)].to_vec();
                    feedback.record(parent, id, &item.family, &parent_path, measured, rows.as_deref(), output.as_deref(), false);
                    self.fb_dirty = true;
                }
                _ => {}
            }
        }
        if item.single && current && self.head_out > 0 {
            self.head_out -= 1;
        }
        if item.kind == Kind::Plateau {
            if let Some(plateau) = self.plateau.as_mut() {
                plateau.scored.insert(item.source.clone(), score);
            }
        }
        let score = match (score, matched) {
            (_, true) => Some(0),
            (other, false) => other,
        };
        let Some(score) = score else {
            self.compile_failed += 1;
            return;
        };
        trace(|| format!("report {:016x} {} score {} parent {:?} depth {} single {} kind {:?}", id, item.path.join("+"), score, item.parent.map(|p| format!("{p:016x}")), item.path.len(), item.single, item.kind));
        self.scores.insert(id, score);
        self.known_sources.insert(id, item.source.clone(), item.source.len());
        if let Some(rows) = rows {
            let size = rows_bytes(&rows);
            self.rows.insert(id, rows, size);
        }
        if item.kind == Kind::Baseline {
            self.root_rows = self.rows.get(&id).cloned();
            self.baseline_reported(&item, score);
            return;
        }
        if score == 0 {
            self.best = Some((id, 0));
            self.best_source = item.source;
            self.finish("matched");
            return;
        }
        let best = self.best.map_or(i64::MAX, |b| b.1);
        if score < best {
            self.improved(item, score);
            return;
        }
        if item.single && current && item.kind == Kind::Local {
            self.singles.push((score, item.family.clone(), item.source.clone()));
        }
        if item.kind == Kind::Local {
            self.offer(&item, score);
            self.prefer_siblings(&item, score);
            self.layout_followups(&item, score);
            self.residual_followups(&item, score, best);
        }
    }

    /// `Search.local_repairs`' residual burst: a candidate that repaired an original mismatch (at most twice the best, a chain still
    /// short of the limit) leaves a new difference of one kind; the repairs for that kind, up to `PROBES`, are tried next, behind
    /// the candidate's own family's next siblings. Needs the rows of the candidate and of its parent.
    fn residual_followups(&mut self, item: &Item, score: i64, best: i64) {
        if item.epoch != self.epoch || self.residual_bursts >= search_rows::RESIDUAL_BURSTS || item.path.len() >= MAX_STEPS || score > best.saturating_mul(2) {
            return;
        }
        let arch = self.cfg.given.arch.clone();
        let (Some(after), Some(parent)) = (self.rows.get(&item.id).cloned(), item.parent) else { return };
        let before = if parent == self.root.id { self.root_rows.clone() } else { self.rows.get(&parent).cloned() };
        let Some(before) = before else { return };
        if search_rows::residual_kind(&before, &after, arch.as_deref()).is_none() {
            return;
        }
        let children = generate(&self.cfg, &item.source, &self.seen);
        let queued: HashSet<u64> = self.head.iter().chain(self.tail.iter()).map(|i| i.id).collect();
        let fresh: Vec<(String, String)> = children.into_iter().filter(|(_, text)| !queued.contains(&hash64(text))).collect();
        let selected = search_rows::residual_select(&fresh, &before, &after, arch.as_deref());
        if selected.is_empty() {
            return;
        }
        self.residual_bursts += 1;
        let queue = if self.head.is_empty() { &mut self.tail } else { &mut self.head };
        let mut siblings = vec![];
        let mut index = 0;
        while index < queue.len() && siblings.len() < 3 {
            if queue[index].family == item.family && queue[index].parent == Some(self.root.id) {
                siblings.push(queue.remove(index).unwrap());
            } else {
                index += 1;
            }
        }
        let epoch = self.epoch;
        let followups: Vec<Item> = selected
            .into_iter()
            .map(|(family, source)| {
                let mut path = item.path.clone();
                path.push(family.clone());
                Item { id: hash64(&source), family, source, parent: Some(item.id), path, single: false, epoch, kind: Kind::Local }
            })
            .collect();
        for entry in siblings.into_iter().chain(followups).rev() {
            queue.push_front(entry);
        }
    }

    fn baseline_reported(&mut self, item: &Item, score: i64) {
        self.best_source = item.source.clone();
        self.accept_baseline(score);
    }

    fn improved(&mut self, item: Item, score: i64) {
        self.improvements += 1;
        trace(|| format!("IMPROVED {:016x} {} score {}", item.id, item.path.join("+"), score));
        if item.kind == Kind::Local && item.single && item.epoch == self.epoch {
            self.singles.push((score, item.family.clone(), item.source.clone()));
        }
        self.best = Some((item.id, score));
        self.best_source = item.source.clone();
        self.best_path = item.path.clone();
        self.grant();
        if self.phase == Phase::Local && item.kind == Kind::Local {
            // the search goes on from the new source; what was queued for the old one is dropped
            self.root_rows = self.rows.get(&item.id).cloned();
            self.root = Root { source: item.source, id: item.id, path: item.path };
            self.need_expand = true;
            self.bump_epoch();
        } else if self.phase == Phase::Plateau {
            if let Some(plateau) = self.plateau.as_mut() {
                plateau.lowest = plateau.lowest.min(score);
            }
        }
    }

    /// `Frontier.offer`: keep the numeric winner, an alternative layout, and what the rows say is worth keeping (a recovered frame,
    /// a repaired target location, a different kind of failure; `search_rows::select_frontier`). Without rows a node has no features
    /// and the beam is the numeric winner plus one candidate whose layout differs from it.
    fn offer(&mut self, item: &Item, score: i64) {
        let layout = source_layout(&item.source);
        let arch = self.cfg.given.arch.clone();
        let baseline_score = self.best.map(|b| b.1);
        let parent_rows = match item.parent {
            Some(parent) if parent == self.root.id => self.root_rows.clone(),
            Some(parent) => self.rows.get(&parent).cloned(),
            None => None,
        };
        let features = match (self.rows.get(&item.id).filter(|_| self.cfg.frontier_rows), &parent_rows) {
            (Some(rows), Some(baseline)) => match search_rows::frontier_node(layout, rows, baseline, score, baseline_score, arch.as_deref(), format!("{:016x}", hash64(&format!("{rows:?}")))) {
                Some(node) => node,
                None => return, // an unhelpful detour: not kept
            },
            _ => search_rows::FrontierNode { score, layout: layout.iter().map(|&n| n as i64).collect(), output: format!("{:016x}", item.id), ..Default::default() },
        };
        let seq = match self.frontier.iter().find(|n| n.id == item.id) {
            Some(known) => known.seq,
            None => {
                self.node_seq += 1;
                self.node_seq
            }
        };
        let node = Node { source: item.source.clone(), id: item.id, score, path: item.path.clone(), layout, features, seq };
        let mut pool: Vec<Node> = self.frontier.iter().filter(|n| n.id != node.id).cloned().collect();
        pool.push(node);
        let features: Vec<search_rows::FrontierNode> = pool.iter().map(|n| n.features.clone()).collect();
        let baseline_axes = parent_rows.as_deref().and_then(|rows| search_rows::shape_axes(rows, arch.as_deref()));
        let baseline_missing = parent_rows.as_deref().map_or(0, search_rows::missing_operations);
        // Rows add alternatives; they never reorder what the numeric beam would have kept. The beam's two first slots (the lowest score, earliest
        // found, and the lowest-scoring alternative layout) are pinned, and the structural slots (`select_frontier`) fill the rest of the width.
        // Without this the rows' structure tie-break put a structurally closer dead end ahead of an equal-score neutral step that led to
        // an improvement (`abs_s32`, a draft whose way down is two neutral detours in a row).
        let pinned: Vec<usize> = if self.cfg.frontier_rows && self.cfg.frontier_numeric_first && baseline_score.is_some() {
            let first = (0..pool.len()).min_by_key(|&i| (pool[i].score, pool[i].seq));
            let alternative = first.and_then(|f| {
                (0..pool.len())
                    .filter(|&i| pool[i].layout != pool[f].layout && baseline_score.is_some_and(|base| pool[i].score <= base * 4))
                    .min_by_key(|&i| (pool[i].score, pool[i].seq))
            });
            first.into_iter().chain(alternative).collect()
        } else {
            vec![]
        };
        let selected: Vec<usize> = if pinned.is_empty() {
            search_rows::select_frontier(&features, search_rows::FRONTIER_WIDTH, search_rows::REGIONAL_SLOTS, baseline_score.or(Some(score)), baseline_axes, baseline_missing)
        } else {
            let rest: Vec<usize> = (0..pool.len()).filter(|i| !pinned.contains(i)).collect();
            let rest_features: Vec<search_rows::FrontierNode> = rest.iter().map(|&i| features[i].clone()).collect();
            let chosen = search_rows::select_frontier(&rest_features, search_rows::FRONTIER_WIDTH - pinned.len(), search_rows::REGIONAL_SLOTS, baseline_score.or(Some(score)), baseline_axes, baseline_missing);
            pinned.iter().copied().chain(chosen.into_iter().map(|j| rest[j])).collect()
        };
        let kept: Vec<Node> = selected.iter().map(|&i| pool[i].clone()).collect();
        self.frontier_pruned += pool.len() - kept.len();
        self.frontier = kept;
        trace(|| format!("frontier [{}]", self.frontier.iter().map(|n| format!("{:08x}:{}:{}", n.id as u32, n.score, n.path.join("+"))).collect::<Vec<_>>().join(" | ")));
    }

    /// `local_repairs`' start: the function's saved layouts, then the source being repaired, offered to the reservoir (`layout_frontiers.offer`).
    fn seed_layouts(&mut self) {
        self.layout_seeded = true;
        if !self.cfg.lane("layouts") {
            return;
        }
        let header: Vec<char> = self.cfg.given.header.chars().collect();
        for saved in self.cfg.saved_layouts.clone().into_iter().chain([self.root.source.clone()]) {
            let source: Vec<char> = saved.chars().collect();
            self.layout_pool = layout_frontiers::offer(&self.layout_pool, &source, &header);
        }
    }

    /// A structural child that scored below its parent borrows the layout of a saved attempt (`layout_frontiers.followups`: at most three
    /// children, the donors newest first), tried at once at the front of the queue; at most `LAYOUT_PROBES` per round.
    fn layout_followups(&mut self, item: &Item, score: i64) {
        if item.epoch != self.epoch || self.layout_probes >= LAYOUT_PROBES || !self.cfg.lane("layouts") || score <= 0 || self.layout_pool.is_empty() {
            return;
        }
        let Some(parent) = item.parent else { return };
        if !self.scores.get(&parent).is_some_and(|&p| score < p) {
            return;
        }
        let parent_source = if parent == self.root.id { Some(self.root.source.clone()) } else { self.known_sources.get(&parent).cloned() };
        let Some(parent_source) = parent_source else { return };
        let (before, after, family, header): (Vec<char>, Vec<char>, Vec<char>, Vec<char>) =
            (parent_source.chars().collect(), item.source.chars().collect(), item.family.chars().collect(), self.cfg.given.header.chars().collect());
        let found = layout_frontiers::followups(&self.layout_pool, &before, &after, &family, &header);
        let queued: HashSet<u64> = self.head.iter().chain(self.tail.iter()).map(|i| i.id).collect();
        let epoch = self.epoch;
        for (family, child) in found {
            if self.layout_probes >= LAYOUT_PROBES {
                break;
            }
            let (family, source): (String, String) = (family.into_iter().collect(), child.into_iter().collect());
            let id = hash64(&source);
            if self.seen.contains(&id) || queued.contains(&id) {
                continue;
            }
            let mut path = item.path.clone();
            path.push(family.clone());
            let queue = if self.head.is_empty() { &mut self.tail } else { &mut self.head };
            queue.push_front(Item { id, family, source, parent: Some(item.id), path, single: false, epoch, kind: Kind::Local });
            self.layout_probes += 1;
        }
    }

    /// A family whose child scored below its parent's has its next siblings tried at once (the follow-up lane of the Python's
    /// residual search and `prioritize_siblings`, which also read the rows): at most three, at the front of the queue.
    fn prefer_siblings(&mut self, item: &Item, score: i64) {
        let parent = item.parent.and_then(|p| self.scores.get(&p)).copied();
        if !parent.is_some_and(|p| score < p) || item.epoch != self.epoch {
            return;
        }
        let queue = if self.head.is_empty() { &mut self.tail } else { &mut self.head };
        let mut moved = vec![];
        let mut index = 0;
        while index < queue.len() && moved.len() < 3 {
            if queue[index].family == item.family {
                moved.push(queue.remove(index).unwrap());
            } else {
                index += 1;
            }
        }
        for sibling in moved.into_iter().rev() {
            queue.push_front(sibling);
        }
    }
}

// ---- generation ------------------------------------------------------------------------------------------------------------

/// Calls the permuter makes by name for a local source: `(function, arguments)`, the arguments named as `propose` names its inputs.
const LOCAL_CALLS: &[(&str, &[&str])] = &[
    ("reused_temp_split_repairs.guarded_scope_variants", &["source", "name"]),
    ("integer_lifetime_repairs.masked_phase_reuse", &["source", "name"]),
    ("packed_word_scheduling.variants", &["source", "name", "arch", "asm", "header"]),
    ("float_zero_local_repairs.loop_variants", &["source", "name", "asm", "header"]),
    ("float_stack_call_reuse.variants", &["source", "name", "arch", "asm", "header"]),
    ("widen_scaled_local.variants", &["source", "name", "arch", "asm", "header"]),
    ("inline_float_vector_scale.variants", &["source", "name", "arch", "asm", "header"]),
    ("guard_xor_reuse.variants", &["source", "name", "arch", "asm", "header"]),
    ("scoped_cursor_entry.variants", &["source", "name", "arch", "asm"]),
    ("scoped_global_reset.variants", &["source", "name", "arch", "asm"]),
    ("word_byte_loop_carrier.variants", &["source", "name", "arch", "asm"]),
    ("counter_derived_loop_offset.masked_byte_stride_variants", &["source", "name", "arch", "asm"]),
    ("counter_derived_loop_offset.variants", &["source", "name", "arch", "asm"]),
    ("guarded_offset_index.variants", &["source", "name", "arch", "asm"]),
    ("record_init_shapes.variants", &["source", "name", "arch", "asm"]),
    ("global_store_forward.variants", &["source", "name"]),
    ("arm_store_sink.variants", &["source", "name"]),
    ("global_copy_forward.variants", &["source", "name"]),
    ("loop_symbol_base_block.variants", &["source", "name"]),
    ("float_constant_loop_pin.variants", &["source", "name"]),
    ("dead_local_constant_compare.variants", &["source", "name"]),
    ("temporary_hoist_repairs.variants", &["source", "name", "header"]),
    ("reassociation_repairs.variants", &["source", "name", "header"]),
    ("join_clamp_sum_repairs.variants", &["source", "name"]),
    ("crossing_scope_unwrap.variants", &["source", "name"]),
    ("caller_save_slot_drop.variants", &["source", "name"]),
    ("zero_guard_while.variants", &["source", "name"]),
    ("case_split_combinations.variants", &["source", "name"]),
    ("arm_local_return_fold.variants", &["source", "name"]),
    ("struct_store_raw_offsets.variants", &["source", "name", "header"]),
    ("float_sum_split.variants", &["source", "name", "arch", "asm", "header"]),
    ("stack_byte_loop_base.variants", &["source", "name", "arch", "asm", "header"]),
    ("unsigned_rate_division_scope.variants", &["source", "name", "arch", "asm", "header"]),
    ("join_initializer_sink_repairs.variants", &["source", "name"]),
    ("branch_polarity_repairs.variants", &["source", "name"]),
];

/// The calls made only for MIPS code that has `%lo(` relocations, the first two and the strided-loop chain before the rest.
const MIPS_CALLS: &[(&str, &[&str])] = &[
    ("load_store_order_repairs.component_before_resets", &["source", "name", "asm", "header"]),
    ("global_store_repairs.scoped_byte_updates", &["source", "name", "asm", "header"]),
    ("strided_table_loop.narrow_symbol_variants", &["source", "name", "arch", "asm"]),
    ("strided_table_loop.byte_offset_variants", &["source", "name", "arch", "asm"]),
    ("strided_table_loop.record_field_variants", &["source", "name", "arch", "asm"]),
    ("strided_table_loop.join_increment_variants", &["source", "name", "arch", "asm"]),
    ("strided_table_loop.sign_test_variants", &["source", "name", "arch", "asm"]),
    ("strided_table_loop.repeated_load_variants", &["source", "name", "arch", "asm"]),
    ("strided_table_loop.call_result_direct_variants", &["source", "name", "arch", "asm"]),
    ("strided_table_loop.loop_base_pointer_variants", &["source", "name", "arch", "asm"]),
    ("strided_table_loop.loop_init_order_variants", &["source", "name", "arch", "asm"]),
];
/// Linked-case zero-bound labels go before the rest of the proposals.
const MIPS_FIRST: &[(&str, &[&str])] = &[
    ("targeted_switch_labels.zero_bound_variants", &["source", "name", "asm"]),
    ("symbol_width_repairs.guarded_indexed_variants", &["source", "name", "asm"]),
];

const LOCAL_TAIL_CALLS: &[(&str, &[&str])] = &[
    ("arm_label_share_repairs.variants", &["source", "name"]),
    ("element_update_repairs.variants", &["source", "name"]),
    ("phase_storage_split_repairs.variants", &["source", "name"]),
    ("narrow_test_share_repairs.variants", &["source", "name"]),
    ("declaration_scope_sink_repairs.variants", &["source", "name"]),
    ("display_cursor_record_repairs.variants", &["source", "name"]),
    ("gbi_macro_commands.variants", &["source", "name"]),
    ("goto_loop_invariants.variants", &["source", "name"]),
    ("shared_copy_local_split.variants", &["source", "name"]),
    ("display_value_stage.variants", &["source", "name"]),
    ("narrow_quotient_local.variants", &["source", "name"]),
    ("selected_argument_call_split.variants", &["source", "name"]),
    ("triangle_arm_calls.variants", &["source", "name"]),
    ("guarded_increment_sink.variants", &["source", "name"]),
    ("argument_weight_scope.variants", &["source", "name"]),
    ("staged_sum_scope.variants", &["source", "name"]),
    ("arm_variable_share.variants", &["source", "name"]),
    ("member_alias_pair.variants", &["source", "name"]),
    ("ternary_clamp_split.variants", &["source", "name"]),
    ("loop_exit_value_block.variants", &["source", "name"]),
    ("argument_loop_split.variants", &["source", "name"]),
    ("entry_scheduling_scope.variants", &["source", "name"]),
    ("entry_scope_split.variants", &["source", "name"]),
    ("declaration_scope_hoist.variants", &["source", "name"]),
    ("compare_load_stage.variants", &["source", "name"]),
    ("allocation_lever_repairs.field_store_swaps", &["source", "name"]),
    ("narrow_param_clamp_repairs.variants", &["source", "name"]),
    ("search_loop_field_reload.variants", &["source", "name"]),
    ("frame_padding_repairs.shrink_variants", &["source", "name"]),
    ("accumulation_run_scope.variants", &["source", "name", "header"]),
    ("zero_exit_label_repairs.variants", &["source", "name"]),
    ("argument_spill_tail.variants", &["source", "name"]),
    ("flag_word_bitfield_repairs.variants", &["source", "name"]),
    ("float_pun_depun.variants", &["source", "name"]),
    ("field_scalar_stage.variants", &["source", "name"]),
    ("walk_shape_repairs.variants", &["source", "name"]),
    ("counted_loop_shapes.variants", &["source", "name"]),
    ("const_read_inline.variants", &["source", "name"]),
    ("const_read_repairs.variants", &["source", "name"]),
    ("loop_weight_set_repairs.variants", &["source", "name"]),
    ("scoped_byte_read_call.variants", &["source", "name", "arch", "asm", "header"]),
    ("reused_temp_split_repairs.variants", &["source", "name"]),
];

fn pairs_of(answer: Value, default_family: &str) -> Vec<(String, String)> {
    let Value::List(items) = answer else { return vec![] };
    items
        .iter()
        .filter_map(|item| match item.items() {
            Some([label, text]) => Some((label.as_str().map(String::from).unwrap_or_else(|| label.to_json(None)), text.as_str()?.to_string())),
            _ => item.as_str().map(|text| (default_family.to_string(), text.to_string())),
        })
        .collect()
}

fn named_call(given: &Given, function: &str, keys: &[&str]) -> Vec<(String, String)> {
    let mut args = vec![];
    for key in keys {
        match given.value(key) {
            Some(value) => args.push(value.to_wire()),
            None if *key == "header" => args.push(Value::str("").to_wire()),
            None => return vec![],
        }
    }
    let family = function.split('.').next().unwrap_or(function);
    registry::call(function, &args).map(|answer| pairs_of(answer, family)).unwrap_or_default()
}

fn context_for(cfg: &Config, given: &Given) -> Context {
    let mut ctx = Context::new(&given.source, &given.name);
    ctx.set("header", Value::str(&*given.header));
    if let Some(arch) = &given.arch {
        ctx.set("arch", Value::str(&**arch));
    }
    ctx.set("asm", Value::str(given.asm.as_deref().unwrap_or("")));
    ctx.set("flags", Value::strs(given.flags.as_deref().unwrap_or(&[])));
    if let Some(callees) = &given.callees {
        ctx.set("callees", Value::str(&**callees));
    }
    if !matches!(cfg.words, Value::Null) {
        ctx.set("words", cfg.words.clone());
    }
    if !matches!(cfg.tables, Value::Null) {
        ctx.set("tables", cfg.tables.clone());
    }
    ctx
}

/// Every candidate for `source`, in the order the search will try them: the `propose` families, the declared repairs, then the
/// permuter's explicit local calls, one source once (the first label wins), the unchanged source and what is already `seen` left
/// out, interleaved one per family (`round_robin_pairs`) and the finite target-backed families first (`guarded_first`).
pub fn generate(cfg: &Config, source: &str, seen: &HashSet<u64>) -> Vec<(String, String)> {
    generate_ranked(cfg, source, seen, None)
}

/// `generate`, ordered by what the judge's rows say about `source` when they are known (`search_rows::order`, `evidence_priority`):
/// the families the difference supports go first in each lap of the round robin, as `prepare_choices` does in the Python.
pub fn generate_ranked(cfg: &Config, source: &str, seen: &HashSet<u64>, rows: Option<&[Row]>) -> Vec<(String, String)> {
    let mut given = cfg.given.clone();
    given.source = source.to_string();
    let mut found: Vec<(String, String)> = vec![];
    let arch = given.arch.clone();
    if cfg.lane("local") {
        let exclude: HashSet<u64> = seen.clone();
        found.extend(propose_excluding(&given, None, &exclude).proposals.into_iter().map(|p| (p.family, p.source)));
    }
    if cfg.lane("registry") {
        let mut ctx = context_for(cfg, &given);
        if let Some(rows) = rows {
            ctx.set("rows", search_rows::rows_to_value(rows));
        }
        let repairs = registry::declared();
        for lanes in [&["draft", "beam"][..], &["local"][..]] {
            for repair in repairs.iter().filter(|r| {
                (rows.is_some() || !r.needs.iter().any(|need| need == "rows"))
                    && lanes.iter().any(|lane| r.runs_in(lane, arch.as_deref()))
            }) {
                if let Ok(children) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| registry::run_repair(repair, &ctx))) {
                    if let Ok(children) = children {
                        found.extend(children);
                    }
                }
            }
        }
    }
    if cfg.lane("local") {
        let mut restored = vec![];
        let mut first: Vec<(String, String)> = vec![];
        let mut rest: Vec<(String, String)> = vec![];
        let mips = arch.as_deref() == Some("mips") && given.asm.as_deref().is_some_and(|asm| asm.contains("%lo("));
        for (function, keys) in LOCAL_CALLS {
            rest.extend(named_call(&given, function, keys));
        }
        if mips {
            for (function, keys) in MIPS_CALLS {
                rest.extend(named_call(&given, function, keys));
            }
            for (function, keys) in MIPS_FIRST {
                first.extend(named_call(&given, function, keys));
            }
        }
        for (function, keys) in LOCAL_TAIL_CALLS {
            let children = named_call(&given, function, keys);
            if *function == "reused_temp_split_repairs.variants" {
                restored.extend(children.iter().filter(|(family, _)| family == crate::modules::reused_temp_split_repairs::RESTORE_FAMILY).cloned());
            }
            rest.extend(children);
        }
        found.extend(round_robin_pairs(&[restored, first, rest].concat()));
    }
    let mut unique = HashSet::from([hash64(source)]);
    let mut out = vec![];
    for (family, text) in found {
        let id = hash64(&text);
        if !seen.contains(&id) && unique.insert(id) {
            out.push((family, text));
        }
    }
    let mut out = out;
    if let Some(rows) = rows {
        // sort by family rank first, so the round robin visits the supported families first; then the evidence priority, then the guarded
        let mut families: Vec<String> = vec![];
        for (family, _) in &out {
            if !families.contains(family) {
                families.push(family.clone());
            }
        }
        let ranked = search_rows::order(&families, rows, None);
        let position: HashMap<&str, usize> = ranked.iter().enumerate().map(|(i, f)| (f.as_str(), i)).collect();
        out.sort_by_key(|(family, _)| position.get(family.as_str()).copied().unwrap_or(usize::MAX));
    }
    let mut out = round_robin_pairs(&out);
    if let Some(rows) = rows {
        let priority = search_rows::evidence_priority(rows);
        out.sort_by_key(|(family, _)| priority.get(family.as_str()).copied().unwrap_or(priority.len()));
    }
    let out = guarded_first(out);
    if cfg.all_repairs() {
        family_first(out, 4)
    } else {
        out
    }
}

// ---- the ranking helpers (app/repair_ranking.py) ---------------------------------------------------------------------------

/// `round_robin_pairs`: one candidate per family in turn, families in first-appearance order.
pub fn round_robin_pairs(pairs: &[(String, String)]) -> Vec<(String, String)> {
    let mut order: Vec<&str> = vec![];
    let mut groups: HashMap<&str, Vec<&(String, String)>> = HashMap::new();
    for pair in pairs {
        if !groups.contains_key(pair.0.as_str()) {
            order.push(&pair.0);
        }
        groups.entry(&pair.0).or_default().push(pair);
    }
    let longest = groups.values().map(|g| g.len()).max().unwrap_or(0);
    let mut out = vec![];
    for round in 0..longest {
        for family in &order {
            if let Some(pair) = groups[family].get(round) {
                out.push((*pair).clone());
            }
        }
    }
    out
}

/// `guarded_first`: a stable sort that puts `GUARDED` families first, in their listed order.
pub fn guarded_first(mut pairs: Vec<(String, String)>) -> Vec<(String, String)> {
    pairs.sort_by_key(|(family, _)| GUARDED.iter().position(|g| g == family).unwrap_or(GUARDED.len()));
    pairs
}

/// `family_first`: a short prefix, then the first of every other family before any family's remaining variants.
pub fn family_first(pairs: Vec<(String, String)>, fast: usize) -> Vec<(String, String)> {
    let prefix: Vec<_> = pairs.iter().take(fast).cloned().collect();
    let mut represented: HashSet<String> = prefix.iter().map(|p| p.0.clone()).collect();
    let (mut first, mut remaining) = (vec![], vec![]);
    for pair in pairs.into_iter().skip(fast) {
        if represented.contains(&pair.0) {
            remaining.push(pair);
        } else {
            represented.insert(pair.0.clone());
            first.push(pair);
        }
    }
    [prefix, first, remaining].concat()
}

// ---- the pair search (app/pair_search.py) ----------------------------------------------------------------------------------

/// Python's `str.splitlines(True)`.
pub fn splitlines_keep(text: &str) -> Vec<&str> {
    let mut out = vec![];
    let bytes = text.as_bytes();
    let (mut start, mut chars) = (0usize, text.char_indices().peekable());
    while let Some((at, c)) = chars.next() {
        let end = match c {
            '\r' => {
                if chars.peek().is_some_and(|&(_, next)| next == '\n') {
                    chars.next();
                    at + 2
                } else {
                    at + 1
                }
            }
            '\n' | '\x0b' | '\x0c' | '\x1c' | '\x1d' | '\x1e' | '\u{85}' | '\u{2028}' | '\u{2029}' => at + c.len_utf8(),
            _ => continue,
        };
        out.push(&text[start..end]);
        start = end;
    }
    let _ = bytes;
    if start < text.len() {
        out.push(&text[start..]);
    }
    out
}

/// `[(first line, end line, replacement lines)]` of `child` against `base`: the edits as line ranges of `base`.
pub fn hunks(base: &str, child: &str) -> Vec<(usize, usize, Vec<String>)> {
    let (old, new) = (splitlines_keep(base), splitlines_keep(child));
    let matcher = Matcher::new(&old, &new);
    matcher
        .opcodes()
        .into_iter()
        .filter(|op| op.0 != "equal")
        .map(|(_, i1, i2, j1, j2)| (i1, i2, new[j1..j2].iter().map(|s| s.to_string()).collect()))
        .collect()
}

fn clash(x: &(usize, usize, Vec<String>), y: &(usize, usize, Vec<String>)) -> bool {
    let ((x1, x2, _), (y1, y2, _)) = (x, y);
    if x1 == x2 && y1 == y2 {
        return x1 == y1; // two insertions at one place: which goes first is a guess
    }
    if x1 == x2 {
        return y1 < x1 && x1 < y2;
    }
    if y1 == y2 {
        return x1 < y1 && y1 < x2;
    }
    x1 < y2 && y1 < x2
}

/// `merge`: `base` with both children's edits, or none when one of them changes nothing or two edits touch the same lines.
pub fn merge(base: &str, first: &str, second: &str) -> Option<String> {
    let (one, two) = (hunks(base, first), hunks(base, second));
    if one.is_empty() || two.is_empty() || one.iter().any(|x| two.iter().any(|y| clash(x, y))) {
        return None;
    }
    let mut lines: Vec<String> = splitlines_keep(base).iter().map(|s| s.to_string()).collect();
    let mut all: Vec<(usize, usize, Vec<String>)> = one.into_iter().chain(two).collect();
    all.sort_by(|a, b| (b.0, b.1).cmp(&(a.0, a.1)));
    for (start, end, new) in all {
        lines.splice(start..end, new);
    }
    Some(lines.concat())
}

/// `select`: the best `top` singles (score, family, child), at most `per_family` of each family, best first.
pub fn select(singles: &[(i64, String, String)], top: usize, per_family: usize) -> Vec<(i64, String, String)> {
    let mut sorted: Vec<&(i64, String, String)> = singles.iter().collect();
    sorted.sort_by_key(|s| s.0);
    let mut taken: HashMap<&str, usize> = HashMap::new();
    let mut kept = vec![];
    for single in sorted {
        let count = taken.entry(&single.1).or_insert(0);
        if *count < per_family {
            *count += 1;
            kept.push(single.clone());
        }
    }
    kept.truncate(top);
    kept
}

type Regenerate<'a> = &'a (dyn Fn(&str) -> Vec<(String, String)> + Sync);

/// `items.iter().map(f).collect()`, each item on its own thread: for a few whole generation steps, which share nothing but the
/// read-only configuration. The results come back in the items' order; a panic is passed on as it would have been in the loop.
fn in_parallel<T: Sync, R: Send>(items: &[T], f: impl Fn(&T) -> R + Sync) -> Vec<R> {
    if items.len() < 2 {
        return items.iter().map(&f).collect();
    }
    // the caller's wire mode is per thread (`fmt::set_raw_utf8`) and changes how module answers decode: each thread takes it over
    let raw = crate::modules::fmt::set_raw_utf8(false);
    crate::modules::fmt::set_raw_utf8(raw);
    std::thread::scope(|scope| {
        let f = &f;
        let handles: Vec<_> = items
            .iter()
            .map(|item| {
                scope.spawn(move || {
                    crate::modules::fmt::set_raw_utf8(raw);
                    f(item)
                })
            })
            .collect();
        handles.into_iter().map(|h| h.join().unwrap_or_else(|e| std::panic::resume_unwind(e))).collect()
    })
}

/// `compose` without the row-coverage ranking: `[(label, source)]`, the pairs of the best singles from different families, the
/// likeliest (lowest summed score) first, at most `budget`, then the second family's repair asked again on the first
/// `REGEN_PARENTS` children where the two edits clash.
pub fn compose(base: &str, singles: &[(i64, String, String)], top: usize, per_family: usize, budget: usize, regenerate: Option<Regenerate>, skip: &HashSet<u64>) -> Vec<(String, String)> {
    let chosen = select(singles, top, per_family);
    let mut seen: HashSet<String> = HashSet::new();
    seen.insert(base.to_string());
    seen.extend(chosen.iter().map(|c| c.2.clone()));
    let skipped = |text: &str| skip.contains(&hash64(text));
    let mut out: Vec<(i64, String, String)> = vec![];
    for (at, (score_a, family_a, child_a)) in chosen.iter().enumerate() {
        for (score_b, family_b, child_b) in &chosen[at + 1..] {
            if family_a == family_b {
                continue;
            }
            if let Some(merged) = merge(base, child_a, child_b) {
                if !seen.contains(&merged) {
                    seen.insert(merged.clone());
                    out.push((score_a + score_b, format!("{family_a}+{family_b}"), merged));
                }
            }
        }
    }
    out.sort_by_key(|o| o.0); // stable
    let mut pairs: Vec<(String, String)> = out.into_iter().map(|(_, label, text)| (label, text)).collect();
    // The regenerated grandchildren only ever come after the merged pairs, and the list is cut at `budget` once the skipped texts
    // are gone: when the merged pairs alone fill it, regenerating (a whole generation step per parent) cannot change the answer.
    let filled = pairs.iter().filter(|(_, text)| !skipped(text)).count() >= budget;
    if let Some(regenerate) = regenerate.filter(|_| !filled) {
        let wanted: HashSet<&str> = chosen.iter().map(|c| c.1.as_str()).collect();
        let parents: Vec<&(i64, String, String)> = chosen.iter().take(REGEN_PARENTS).collect();
        // independent generation steps, run at once and read back in the parents' order
        let regenerated = in_parallel(&parents, |(_, _, child_a)| regenerate(child_a));
        for ((_, family_a, _), children) in parents.iter().map(|p| *p).zip(regenerated) {
            for (family_b, grandchild) in children {
                if &family_b != family_a && wanted.contains(family_b.as_str()) && !seen.contains(&grandchild) {
                    seen.insert(grandchild.clone());
                    pairs.push((format!("{family_a}+{family_b}"), grandchild));
                }
            }
        }
    }
    pairs.retain(|(_, text)| !skipped(text));
    pairs.truncate(budget);
    pairs
}

// ---- the plateau and the frontier ------------------------------------------------------------------------------------------

/// `neutral_frontier`: one child per family first, then the rest in the order they came, up to `width`.
pub fn neutral_frontier<T: Clone + PartialEq>(children: &[(String, T)], width: usize) -> Vec<(String, T)> {
    let mut picked: Vec<(String, T)> = vec![];
    let mut families: HashSet<&str> = HashSet::new();
    for (family, child) in children {
        if families.insert(family) {
            picked.push((family.clone(), child.clone()));
        }
    }
    for item in children {
        if !picked.contains(item) {
            picked.push(item.clone());
        }
    }
    picked.truncate(width);
    picked
}

/// The children of every source of the level, interleaved (`zip_longest` over the sources), in judging order.
fn level_items(plateau: &mut Plateau, cfg: &Config) {
    let Some((_, frontier, _, _)) = plateau.level.as_ref() else { return };
    let mut local = cfg.clone();
    local.lanes.retain(|l| l == "local" || l == "registry");
    // Each source's children are a whole generation step (every repair module, about a second on a 300-instruction function), and a
    // level has up to NEUTRAL_WIDTH sources: generated one after another they kept the lane from handing out anything for several
    // seconds while its compile slots idled. They are independent, so they run at once; the rows are the same and in the same order.
    let rows: Vec<Vec<(String, String, Vec<String>)>> = in_parallel(frontier, |(source, trail)| {
        generate(&local, source, &HashSet::new()).into_iter().map(|(family, child)| (family, child, trail.clone())).collect()
    });
    let longest = rows.iter().map(|r| r.len()).max().unwrap_or(0);
    let mut items = vec![];
    for index in 0..longest {
        for row in &rows {
            if let Some(item) = row.get(index) {
                items.push(item.clone());
            }
        }
    }
    plateau.items = items;
    plateau.handed = 0;
}

/// `search_frontier.source_layout`: how often each of a few structure-bearing keywords appears, comments and literals aside. Only
/// ever used to keep a structurally different alternative beside the numeric best.
pub fn source_layout(source: &str) -> [usize; 7] {
    const WORDS: [&str; 7] = ["goto", "if", "else", "do", "short", "s16", "u16"];
    let mut counts = [0usize; 7];
    let chars: Vec<char> = source.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '/' && chars.get(i + 1) == Some(&'*') {
            i += 2;
            while i + 1 < chars.len() && !(chars[i] == '*' && chars[i + 1] == '/') {
                i += 1;
            }
            i += 2;
        } else if c == '/' && chars.get(i + 1) == Some(&'/') {
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
        } else if c == '"' || c == '\'' {
            i += 1;
            while i < chars.len() && chars[i] != c {
                if chars[i] == '\\' {
                    i += 1;
                }
                i += 1;
            }
            i += 1;
        } else if c.is_ascii_alphabetic() || c == '_' {
            let start = i;
            while i < chars.len() && (chars[i].is_ascii_alphanumeric() || chars[i] == '_') {
                i += 1;
            }
            let word: String = chars[start..i].iter().collect();
            if let Some(index) = WORDS.iter().position(|w| *w == word) {
                counts[index] += 1;
            }
        } else {
            i += 1;
        }
    }
    counts
}

// ---- JSON ------------------------------------------------------------------------------------------------------------------

pub fn id_hex(id: u64) -> String {
    format!("{id:016x}")
}

pub fn parse_id(text: &str) -> Option<u64> {
    u64::from_str_radix(text, 16).ok()
}

pub fn stats_value(stats: &Stats) -> Value {
    let int = |n: usize| Value::Int(n as i64);
    Value::Map(vec![
        ("tested".into(), int(stats.tested)),
        ("limit".into(), int(stats.limit)),
        ("compile_failed".into(), int(stats.compile_failed)),
        ("improvements".into(), int(stats.improvements)),
        ("frontier_pruned".into(), int(stats.frontier_pruned)),
        ("depth_limit".into(), int(stats.depth_limit)),
        ("expansions".into(), int(stats.expansions)),
        ("generated".into(), int(stats.generated)),
        ("phase".into(), Value::str(&*stats.phase)),
        ("best_score".into(), stats.best_score.map_or(Value::Null, Value::Int)),
        ("reason".into(), Value::str(&*stats.reason)),
        ("handoff_budget".into(), int(stats.handoff_budget)),
    ])
    .with_feedback(stats)
}

trait WithFeedback {
    fn with_feedback(self, stats: &Stats) -> Value;
}

impl WithFeedback for Value {
    /// `output_feedback`: the five counts of `repair_effects.summary`, present only when the search learns from outputs.
    fn with_feedback(self, stats: &Stats) -> Value {
        match (self, stats.feedback) {
            (Value::Map(mut entries), Some(summary)) => {
                entries.push((
                    "output_feedback".into(),
                    Value::Map(vec![
                        ("identical".into(), Value::Int(summary.identical)),
                        ("changed_improved".into(), Value::Int(summary.changed_improved)),
                        ("changed_unimproved".into(), Value::Int(summary.changed_unimproved)),
                        ("changed_unknown_score".into(), Value::Int(summary.changed_unknown_score)),
                        ("unknown".into(), Value::Int(summary.unknown)),
                    ]),
                ));
                Value::Map(entries)
            }
            (other, _) => other,
        }
    }
}

pub fn candidate_value(candidate: &Candidate) -> Value {
    Value::Map(vec![
        ("id".into(), Value::str(id_hex(candidate.id))),
        ("family".into(), Value::str(&*candidate.family)),
        ("source".into(), Value::str(&*candidate.source)),
        ("parent".into(), candidate.parent.map_or(Value::Null, |p| Value::str(id_hex(p)))),
    ])
}

impl Searcher {
    /// The answer to a `next` request: the candidates, whether the search has ended, and the lanes handed back.
    pub fn batch_json(&mut self, n: usize) -> String {
        let batch = self.next_batch(n);
        let mut answer = vec![
            ("candidates".into(), Value::List(batch.iter().map(candidate_value).collect())),
            ("done".into(), Value::Bool(self.done())),
            ("handoff".into(), Value::strs(self.handoff())),
            ("stats".into(), stats_value(&self.stats())),
        ];
        if self.done() {
            answer.push(("best_source".into(), Value::str(self.best_source())));
        }
        Value::Map(answer).to_json(None)
    }

    /// The answer to a `report` request: `{"id", "score", "matched"}` or a list of them.
    pub fn report_json(&mut self, request: &str) -> String {
        let Some(value) = Value::from_json(request) else {
            return Value::Map(vec![("error".into(), Value::str("the report is not valid JSON"))]).to_json(None);
        };
        let reports: Vec<&Value> = match &value {
            Value::List(items) => items.iter().collect(),
            other => vec![other],
        };
        let mut unknown = 0;
        for report in reports {
            let id = report.get("id").and_then(Value::as_str).and_then(parse_id);
            let score = report.get("score").and_then(Value::as_int);
            let matched = report.get("matched").and_then(Value::as_bool).unwrap_or(false);
            let rows = report.get("rows").and_then(search_rows::rows_from_value);
            let output = report.get("output").and_then(Value::as_str).map(String::from);
            match id {
                Some(id) if self.pending.contains_key(&id) => self.report_output(id, score, matched, rows, output),
                _ => unknown += 1,
            }
        }
        Value::Map(vec![
            ("done".into(), Value::Bool(self.done())),
            ("best".into(), self.best.map_or(Value::Null, |(id, score)| Value::Map(vec![("id".into(), Value::str(id_hex(id))), ("score".into(), Value::Int(score))]))),
            ("unknown".into(), Value::Int(unknown)),
            ("stats".into(), stats_value(&self.stats())),
        ])
        .to_json(None)
    }
}

#[cfg(test)]
mod layout_followup_tests {
    #[test]
    fn kept_values_drop_the_oldest_past_either_limit_and_keep_the_newest() {
        let mut kept = super::Kept::new(3, 1000);
        kept.insert(1, "a", 400);
        kept.insert(2, "b", 400);
        kept.insert(3, "c", 400);
        assert_eq!((kept.get(&1), kept.get(&2), kept.bytes), (None, Some(&"b"), 800));
        kept.insert(2, "d", 100);
        assert_eq!((kept.get(&2), kept.bytes), (Some(&"d"), 500), "a replaced value is counted once");
        kept.insert(4, "e", 5000);
        assert_eq!((kept.get(&4), kept.get(&3), kept.bytes), (Some(&"e"), None, 5000), "the newest stays, however large");
        for id in 10..20 {
            kept.insert(id, "f", 1);
        }
        assert_eq!((kept.map.len(), kept.order.len()), (3, 3));
    }

    #[test]
    fn in_parallel_keeps_the_items_order() {
        let items: Vec<u64> = (0..12).collect();
        let out = in_parallel(&items, |n| {
            std::thread::sleep(std::time::Duration::from_millis(12 - n));
            n * 10
        });
        assert_eq!(out, items.iter().map(|n| n * 10).collect::<Vec<_>>());
    }

    /// When the merged pairs fill the budget, `compose` does not regenerate, and its answer is the one regenerating gave.
    #[test]
    fn compose_skips_regenerating_when_the_pairs_fill_the_budget() {
        let base = "a\nb\nc\nd\n";
        let singles = vec![
            (1, "x".to_string(), "A\nb\nc\nd\n".to_string()),
            (2, "y".to_string(), "a\nb\nC\nd\n".to_string()),
            (3, "z".to_string(), "a\nb\nc\nD\n".to_string()),
        ];
        let calls = std::sync::atomic::AtomicUsize::new(0);
        let regenerate = |parent: &str| {
            calls.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            vec![("y".to_string(), format!("{parent}e\n"))]
        };
        let skip = HashSet::new();
        let full = compose(base, &singles, 3, 1, 3, Some(&regenerate), &skip);
        assert_eq!(full.len(), 3);
        assert_eq!(calls.load(std::sync::atomic::Ordering::Relaxed), 0);
        assert_eq!(full, compose(base, &singles, 3, 1, 3, None, &skip));
        let wider = compose(base, &singles, 3, 1, 10, Some(&regenerate), &skip);
        assert!(calls.load(std::sync::atomic::Ordering::Relaxed) > 0);
        assert!(wider.len() > 3 && wider[..3] == full[..]);
    }

    use super::*;

    const SOURCE: &str = "extern int g_total;\nint func_80001234(int a) {\n    int i;\n    int sum;\n    sum = 0;\n    for (i = 0; i < a; i++) {\n        sum = sum + i;\n    }\n    g_total = sum;\n    return sum;\n}\n";

    fn searcher(layouts: &[&str]) -> Searcher {
        let mut cfg = Config::new(SOURCE, "func_80001234");
        cfg.given.header = "extern int g_total;\n".into();
        cfg.saved_layouts = layouts.iter().map(|s| s.to_string()).collect();
        Searcher::new(cfg)
    }

    fn item(parent: u64, family: &str, source: &str, epoch: u64) -> Item {
        Item { family: family.into(), source: source.into(), id: hash64(source), parent: Some(parent), path: vec![family.into()], single: false, epoch, kind: Kind::Local }
    }

    /// A structural child that scored below its parent borrows a saved attempt's layout, at the front of the queue, at most `LAYOUT_PROBES`.
    #[test]
    fn a_structural_child_that_improved_on_its_parent_borrows_a_saved_layout() {
        let donor = SOURCE.replace("for (i = 0; i < a; i++) {", "for (i = 0;\n         i < a;\n         i++) {");
        let child = SOURCE.replace("sum = 0;", "sum = 1 - 1;");
        let mut search = searcher(&[&donor]);
        search.seed_layouts();
        assert_eq!(search.layout_pool.len(), 2, "the saved layout and the source are offered");
        let parent = search.root.id;
        search.scores.insert(parent, 100);
        let epoch = search.epoch;
        search.layout_followups(&item(parent, "loop_test_snapshot", &child, epoch), 80);
        let queue = if search.head.is_empty() { &search.tail } else { &search.head };
        assert!(!queue.is_empty(), "a follow-up was queued");
        assert!(queue.iter().all(|i| i.family == "saved_layout_followup" && i.parent == Some(hash64(&child)) && i.path.len() == 2));
        assert!(queue.iter().any(|i| i.source.contains("i < a;\n")), "the donor's layout is on a child: {:?}", queue.front().map(|i| &i.source));
        assert_eq!(search.layout_probes, queue.len());
    }

    #[test]
    fn nothing_is_borrowed_for_a_child_that_did_not_improve_on_its_parent_or_for_another_family() {
        let donor = SOURCE.replace("for (i = 0; i < a; i++) {", "for (i = 0;\n         i < a;\n         i++) {");
        let child = SOURCE.replace("sum = 0;", "sum = 1 - 1;");
        let mut search = searcher(&[&donor]);
        search.seed_layouts();
        let parent = search.root.id;
        search.scores.insert(parent, 100);
        let epoch = search.epoch;
        search.layout_followups(&item(parent, "loop_test_snapshot", &child, epoch), 100);
        search.layout_followups(&item(parent, "clean_rewrite", &child, epoch), 80);
        search.layout_followups(&item(parent, "loop_test_snapshot", &child, epoch + 1), 80);
        assert!(search.head.is_empty() && search.tail.is_empty() && search.layout_probes == 0);
        let mut off = searcher(&[&donor]);
        off.cfg.lanes.retain(|l| l != "layouts");
        off.seed_layouts();
        assert!(off.layout_pool.is_empty());
    }

    fn rows_of(items: &[(&str, &str, &str)]) -> Vec<search_rows::Row> {
        items.iter().map(|(m, t, c)| [m.to_string(), t.to_string(), c.to_string()]).collect()
    }

    /// The numeric beam's first slot is the lowest score found first. The rows' structure tie-break would put a structurally closer
    /// equal-score node ahead of it (and the detours are taken in frontier order), which lost an improvement two neutral steps away.
    #[test]
    fn rows_add_alternatives_without_reordering_the_numeric_beams_first_slots() {
        let first_found = SOURCE.replace("sum = 0;", "sum = 1 - 1;");
        let closer = SOURCE.replace("sum = 0;", "sum = 0 + 0;");
        let order = |numeric_first: bool| {
            let mut cfg = Config::new(SOURCE, "func_80001234");
            cfg.given.header = "extern int g_total;\n".into();
            cfg.frontier_numeric_first = numeric_first;
            let mut search = Searcher::new(cfg);
            let root = search.root.id;
            search.best = Some((root, 405));
            search.root_rows = Some(rows_of(&[("i", "li $t0, 4", "li $t0, 8"), ("i", "li $t1, 4", "li $t1, 8")]));
            let (a, b) = (item(root, "entry_parameter_copy", &first_found, search.epoch), item(root, "entry_parameter_clobber", &closer, search.epoch));
            // the first found differs in two instructions the structure score counts three each; the second only in register names (one each)
            search.rows.insert(a.id, rows_of(&[("i", "li $t0, 4", "li $t0, 8"), ("i", "li $t1, 4", "li $t1, 8")]), 1);
            search.rows.insert(b.id, rows_of(&[("r", "li $t0, 4", "li $t1, 4"), ("r", "li $t1, 4", "li $t0, 4")]), 1);
            search.offer(&a, 405);
            search.offer(&b, 405);
            search.frontier.iter().map(|n| n.id).collect::<Vec<u64>>().into_iter().zip([hash64(&first_found), hash64(&closer)]).map(|(got, want)| got == want).collect::<Vec<bool>>()
        };
        assert_eq!(order(true), vec![true, true], "the first found stays first, the closer one is kept after it");
        assert_ne!(order(false), vec![true, true], "without the pin the structurally closer node leads");
    }
}
