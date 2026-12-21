//! The search engine (src/search.rs): a toy judge drives it, so what is checked is the strategy, not any one repair family.
use decomprepair_core::modules::difflib::Matcher;
use decomprepair_core::search::{self, Config, Searcher};
use std::collections::HashSet;

const SOURCE: &str = "extern int g_total;\nextern int helper(int a);\nint func_80001234(int a, int b) {\n    int i;\n    int sum;\n    sum = 0;\n    for (i = 0; i < a; i++) {\n        if (b != 0) {\n            sum = sum + helper(i);\n        } else {\n            sum = sum - 1;\n        }\n    }\n    g_total = sum;\n    return sum * 2;\n}\n";

fn config() -> Config {
    let mut config = Config::new(SOURCE, "func_80001234");
    config.given.header = "extern int g_total;\nextern int helper(int a);\n".into();
    config.given.arch = Some("mips".into());
    config.given.asm = Some("".into());
    config.given.flags = Some(vec![]);
    config
}

/// Score = lines that differ from `target` (a line-level diff), so a candidate closer to the target scores lower.
fn score_against(target: &str, source: &str) -> i64 {
    let (a, b): (Vec<&str>, Vec<&str>) = (search::splitlines_keep(target), search::splitlines_keep(source));
    let ops = Matcher::new(&a, &b).opcodes();
    ops.iter().filter(|op| op.0 != "equal").map(|op| ((op.2 - op.1).max(op.4 - op.3)) as i64).sum::<i64>() * 10
}


fn tup(v: &decomprepair_core::value::Value) -> (String, String) {
    let items = v.items().expect("a pair");
    (items[0].as_str().unwrap().to_string(), items[1].as_str().unwrap().to_string())
}

fn golden() -> decomprepair_core::value::Value {
    let text = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/golden/search/helpers.json")).unwrap();
    decomprepair_core::value::Value::from_json(&text).unwrap()
}

fn pairs_of(v: &decomprepair_core::value::Value) -> Vec<(String, String)> {
    v.items().unwrap().iter().map(tup).collect()
}

#[test]
fn ranking_helpers_equal_the_python() {
    let g = golden();
    let rr = g.get("round_robin_pairs").unwrap();
    assert_eq!(search::round_robin_pairs(&pairs_of(rr.get("input").unwrap())), pairs_of(rr.get("output").unwrap()));
    let gf = g.get("guarded_first").unwrap();
    assert_eq!(search::guarded_first(pairs_of(gf.get("input").unwrap())), pairs_of(gf.get("output").unwrap()));
    for case in g.get("family_first").unwrap().items().unwrap() {
        let fast = case.get("fast").unwrap().as_int().unwrap() as usize;
        assert_eq!(search::family_first(pairs_of(case.get("input").unwrap()), fast), pairs_of(case.get("output").unwrap()), "fast {fast}");
    }
    for case in g.get("neutral_frontier").unwrap().items().unwrap() {
        let width = case.get("width").unwrap().as_int().unwrap() as usize;
        let input = pairs_of(case.get("input").unwrap());
        assert_eq!(search::neutral_frontier(&input, width), pairs_of(case.get("output").unwrap()), "width {width}");
    }
}

#[test]
fn line_splitting_and_hunks_equal_the_python() {
    let g = golden();
    let Some(decomprepair_core::value::Value::Map(cases)) = g.get("splitlines") else { panic!() };
    for (text, lines) in cases {
        let want: Vec<String> = lines.items().unwrap().iter().map(|l| l.as_str().unwrap().to_string()).collect();
        let got: Vec<String> = search::splitlines_keep(text).iter().map(|s| s.to_string()).collect();
        assert_eq!(got, want, "{text:?}");
    }
    let base = g.get("base").unwrap().as_str().unwrap();
    let Some(decomprepair_core::value::Value::Map(children)) = g.get("children") else { panic!() };
    let Some(decomprepair_core::value::Value::Map(hunks)) = g.get("hunks") else { panic!() };
    for (name, want) in hunks {
        let child = children.iter().find(|(k, _)| k == name).unwrap().1.as_str().unwrap();
        let got: Vec<(usize, usize, Vec<String>)> = search::hunks(base, child);
        let want: Vec<(usize, usize, Vec<String>)> = want
            .items()
            .unwrap()
            .iter()
            .map(|h| {
                let h = h.items().unwrap();
                (h[0].as_int().unwrap() as usize, h[1].as_int().unwrap() as usize, h[2].items().unwrap().iter().map(|l| l.as_str().unwrap().to_string()).collect())
            })
            .collect();
        assert_eq!(got, want, "hunks of {name}");
    }
}

#[test]
fn merge_select_and_compose_equal_the_python() {
    let g = golden();
    let base = g.get("base").unwrap().as_str().unwrap().to_string();
    let Some(decomprepair_core::value::Value::Map(children)) = g.get("children") else { panic!() };
    let child = |name: &str| children.iter().find(|(k, _)| k == name).unwrap().1.as_str().unwrap().to_string();
    for case in g.get("merge").unwrap().items().unwrap() {
        let (a, b) = (case.get("first").unwrap().as_str().unwrap(), case.get("second").unwrap().as_str().unwrap());
        let want = case.get("output").unwrap().as_str().map(String::from);
        assert_eq!(search::merge(&base, &child(a), &child(b)), want, "merge {a} {b}");
    }
    let singles = |v: &decomprepair_core::value::Value| -> Vec<(i64, String, String)> {
        v.items().unwrap().iter().map(|s| { let s = s.items().unwrap(); (s[0].as_int().unwrap(), s[1].as_str().unwrap().to_string(), s[2].as_str().unwrap().to_string()) }).collect()
    };
    for case in g.get("select").unwrap().items().unwrap() {
        let (top, per) = (case.get("top").unwrap().as_int().unwrap() as usize, case.get("per_family").unwrap().as_int().unwrap() as usize);
        assert_eq!(search::select(&singles(case.get("singles").unwrap()), top, per), singles(case.get("output").unwrap()), "select {top} {per}");
    }
    for case in g.get("compose").unwrap().items().unwrap() {
        let (top, per, budget) = (case.get("top").unwrap().as_int().unwrap() as usize, case.get("per_family").unwrap().as_int().unwrap() as usize, case.get("budget").unwrap().as_int().unwrap() as usize);
        let got = search::compose(&base, &singles(case.get("singles").unwrap()), top, per, budget, None, &HashSet::new());
        assert_eq!(got, pairs_of(case.get("output").unwrap()), "compose {top} {per} {budget}");
    }
}

/// The toy judge: the target is two repairs deep, so a search that follows improvements reaches it in two steps.
fn target() -> String {
    let cfg = config();
    let first = search::generate(&cfg, SOURCE, &HashSet::new());
    let c1 = first.iter().find(|(_, text)| text.contains("for (") && text != SOURCE).expect("a child").1.clone();
    let second = search::generate(&cfg, &c1, &HashSet::new());
    second.into_iter().map(|p| p.1).find(|t| *t != c1 && *t != SOURCE).unwrap_or(c1)
}

/// Drive a search to its end with `slots` candidates in flight; returns the ids in the order they were handed out.
fn drive(cfg: Config, target: &str, slots: usize) -> (Searcher, Vec<u64>) {
    let mut searcher = Searcher::new(cfg);
    let mut order = vec![];
    let mut guard = 0;
    while !searcher.done() && guard < 400 {
        guard += 1;
        let batch = searcher.next_batch(slots);
        for candidate in &batch {
            order.push(candidate.id);
        }
        for candidate in batch {
            let score = score_against(target, &candidate.source);
            searcher.report(candidate.id, Some(score), score == 0);
        }
    }
    (searcher, order)
}

#[test]
fn a_search_follows_improvements_to_a_match_and_is_deterministic() {
    let target = target();
    let mut cfg = config();
    cfg.max_candidates = 600;
    let (first, order_a) = drive(cfg.clone(), &target, 4);
    let (_, order_b) = drive(cfg, &target, 4);
    assert_eq!(order_a, order_b, "same configuration and reports, same candidates in the same order");
    let stats = first.stats();
    assert_eq!(first.best().map(|b| b.1), Some(0), "{stats:?}");
    assert_eq!(first.best_source(), target);
    assert_eq!(stats.reason, "matched");
    assert!(stats.improvements >= 1 && stats.tested < 600, "{stats:?}");
    assert!(first.handoff().is_empty(), "a match needs no hand-off");
}

#[test]
fn the_baseline_is_judged_first_unless_its_score_is_known() {
    let mut searcher = Searcher::new(config());
    let batch = searcher.next_batch(5);
    assert_eq!(batch.len(), 1, "nothing else is asked before the baseline's score is known");
    assert_eq!((batch[0].family.as_str(), batch[0].parent, batch[0].source.as_str()), ("baseline", None, SOURCE));
    searcher.report(batch[0].id, Some(100), false);
    assert!(!searcher.next_batch(3).is_empty());
    let mut cfg = config();
    cfg.baseline_score = Some(100);
    let mut known = Searcher::new(cfg);
    let batch = known.next_batch(3);
    assert!(batch.iter().all(|c| c.family != "baseline" && c.parent.is_some()));
}

#[test]
fn a_search_ends_at_its_limit_and_names_what_it_hands_back() {
    let target = target();
    let mut cfg = config();
    cfg.max_candidates = 12;
    cfg.baseline_score = Some(1000);
    let (searcher, order) = drive(cfg, &"unreachable".repeat(3), 3);
    let _ = target;
    let stats = searcher.stats();
    // an improvement earns the budget again (the limit grows by what the improvement cost), so the end is the limit the search ended with
    assert!(searcher.done() && order.len() <= stats.limit, "{stats:?}");
    assert!(searcher.handoff().contains(&"random".to_string()), "random rewriting follows");
    assert!(stats.handoff_budget <= 12);
}

#[test]
fn all_repairs_has_no_random_rewrites_and_no_small_limit() {
    let cfg = Config::from_json(&format!("{{\"source\": {:?}, \"name\": \"f\", \"profile\": \"all_repairs\"}}", SOURCE)).unwrap();
    assert_eq!(cfg.max_candidates, search::ALL_REPAIRS_VARIANTS);
    assert!(!cfg.lanes.iter().any(|l| l == "random"));
    assert!(Config::from_json("{\"source\": \"x\", \"name\": \"f\", \"lanes\": [\"nope\"]}").is_err());
    assert!(Config::from_json("{\"name\": \"f\"}").is_err());
}

#[test]
fn shards_of_one_function_try_disjoint_candidates() {
    let mut seen = vec![];
    for index in 0..2 {
        let mut cfg = config();
        cfg.baseline_score = Some(1000);
        cfg.max_candidates = 40;
        cfg.shard = Some((index, 2));
        let (_, order) = drive(cfg, "nothing like it", 5);
        seen.push(order.into_iter().collect::<HashSet<_>>());
    }
    assert!(!seen[0].is_empty() && !seen[1].is_empty());
    assert!(seen[0].is_disjoint(&seen[1]));
}

#[test]
fn a_candidate_that_did_not_compile_is_counted_and_never_best() {
    let mut cfg = config();
    cfg.baseline_score = Some(500);
    cfg.window = 1; // one candidate out at a time: its report is applied the moment it comes in
    let mut searcher = Searcher::new(cfg);
    let mut batch = vec![];
    for _ in 0..4 {
        let next = searcher.next_batch(4);
        assert_eq!(next.len(), 1, "a window of one hands out one candidate");
        searcher.report(next[0].id, None, false);
        batch.extend(next);
    }
    let stats = searcher.stats();
    assert_eq!(stats.compile_failed, batch.len());
    assert_eq!(stats.best_score, Some(500));
}

#[test]
fn an_improvement_earns_the_budget_again() {
    let mut cfg = config();
    cfg.baseline_score = Some(500);
    cfg.max_candidates = 20;
    cfg.window = 10;
    let mut searcher = Searcher::new(cfg);
    let batch = searcher.next_batch(10);
    assert_eq!(batch.len(), 10);
    searcher.report(batch[0].id, Some(400), false);
    let stats = searcher.stats();
    assert_eq!(stats.limit, stats.tested + 20, "the candidates spent reaching the improvement are added back: {stats:?}");
}

#[test]
fn the_pair_search_composes_judged_singles_into_one_candidate() {
    let mut cfg = config();
    cfg.baseline_score = Some(1000);
    cfg.max_candidates = 400;
    let mut searcher = Searcher::new(cfg);
    // judge every single the same, so none improves and the pairs are composed from them
    let mut paired = false;
    for _ in 0..40 {
        let batch = searcher.next_batch(8);
        if batch.is_empty() {
            break;
        }
        for candidate in batch {
            paired |= candidate.family.contains('+');
            searcher.report(candidate.id, Some(1200), false);
        }
    }
    assert!(paired, "{:?}", searcher.stats());
}

#[test]
fn json_entry_points_round_trip() {
    use decomprepair_core::ffi::*;
    unsafe fn call(handle: usize, n: usize) -> String {
        let mut len = 0usize;
        let ptr = decomprepair_search_next_json(handle, n, &mut len);
        let text = String::from_utf8(std::slice::from_raw_parts(ptr, len).to_vec()).unwrap();
        decomprepair_free(ptr, len);
        text
    }
    let request = format!("{{\"source\": {:?}, \"name\": \"func_80001234\", \"arch\": \"mips\", \"max_candidates\": 30, \"baseline_score\": 90, \"window\": 3}}", SOURCE);
    unsafe {
        let mut len = 0usize;
        let ptr = decomprepair_search_new_json(request.as_ptr(), request.len(), &mut len);
        let made = decomprepair_core::value::Value::from_json(std::str::from_utf8(std::slice::from_raw_parts(ptr, len)).unwrap()).unwrap();
        decomprepair_free(ptr, len);
        let handle = made.get("handle").and_then(|h| h.as_int()).expect("a handle") as usize;
        let batch = decomprepair_core::value::Value::from_json(&call(handle, 3)).unwrap();
        let candidates = batch.get("candidates").unwrap().items().unwrap();
        assert_eq!(candidates.len(), 3);
        let id = candidates[0].get("id").unwrap().as_str().unwrap().to_string();
        assert_eq!(id.len(), 16);
        let report = format!("[{{\"id\": \"{id}\", \"score\": 40, \"matched\": false}}, {{\"id\": \"ffffffffffffffff\", \"score\": 1}}]");
        let ptr = decomprepair_search_report_json(handle, report.as_ptr(), report.len(), &mut len);
        let answer = decomprepair_core::value::Value::from_json(std::str::from_utf8(std::slice::from_raw_parts(ptr, len)).unwrap()).unwrap();
        decomprepair_free(ptr, len);
        assert_eq!(answer.get("best").unwrap().get("score").unwrap().as_int(), Some(40));
        assert_eq!(answer.get("unknown").unwrap().as_int(), Some(1));
        decomprepair_search_free(handle);
        let gone = call(handle, 1);
        assert!(gone.contains("no such search"), "{gone}");
        let bad = "{\"name\": \"f\"}";
        let ptr = decomprepair_search_new_json(bad.as_ptr(), bad.len(), &mut len);
        let error = String::from_utf8(std::slice::from_raw_parts(ptr, len).to_vec()).unwrap();
        decomprepair_free(ptr, len);
        assert!(error.contains("error"), "{error}");
    }
}

#[test]
fn the_layout_counts_keywords_outside_comments_and_strings() {
    assert_eq!(search::source_layout("if (a) { goto x; } else { /* if goto */ s = \"if\"; } do { } while (0); short s16 u16"), [1, 1, 1, 1, 1, 1, 1]);
}

#[test]
fn exhausting_a_source_tries_retained_alternatives_then_the_plateau_and_ends_with_a_hand_off() {
    let mut cfg = config();
    cfg.baseline_score = Some(1000);
    cfg.max_candidates = 2000;
    cfg.lanes = ["local", "registry", "plateau", "random"].iter().map(|s| s.to_string()).collect();
    let mut searcher = Searcher::new(cfg);
    let mut phases = vec![];
    let mut guard = 0;
    while !searcher.done() && guard < 3000 {
        guard += 1;
        let batch = searcher.next_batch(16);
        let phase = searcher.stats().phase;
        if phases.last() != Some(&phase) {
            phases.push(phase);
        }
        for candidate in batch {
            // every candidate scores the same as the baseline: nothing improves, everything is neutral
            searcher.report(candidate.id, Some(1000), false);
        }
    }
    let stats = searcher.stats();
    assert!(searcher.done(), "{stats:?} {phases:?}");
    assert!(phases.iter().any(|p| p == "neutral steps"), "the plateau pass ran: {phases:?}");
    assert!(stats.expansions >= 2, "at least one retained alternative was expanded after the first source: {stats:?}");
    assert_eq!(stats.improvements, 0);
    assert_eq!(searcher.handoff(), ["random".to_string()]);
}

/// A tiny deterministic generator for the shuffles below (no crates).
struct Lcg(u64);

impl Lcg {
    fn next(&mut self, below: usize) -> usize {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((self.0 >> 33) as usize) % below.max(1)
    }
}

/// Drive a search the way parallel judges do: candidates come back in any order and in any grouping, and `next_batch` is asked for
/// a random number of slots at random moments. Returns the ids in hand-out order and the best.
fn drive_shuffled(cfg: Config, target: &str, seed: u64) -> (Vec<u64>, Option<(u64, i64)>, usize) {
    let mut searcher = Searcher::new(cfg);
    let mut rng = Lcg(seed);
    let mut order = vec![];
    let mut inflight: Vec<(u64, String)> = vec![];
    let mut guard = 0;
    while guard < 5000 {
        guard += 1;
        if !searcher.done() {
            let wanted = 1 + rng.next(6);
            for candidate in searcher.next_batch(wanted) {
                order.push(candidate.id);
                inflight.push((candidate.id, candidate.source));
            }
        }
        if inflight.is_empty() {
            if searcher.done() {
                break;
            }
            continue;
        }
        // report a random few of what is out, in a random order
        for _ in 0..1 + rng.next(inflight.len()) {
            let (id, source) = inflight.remove(rng.next(inflight.len()));
            let score = score_against(target, &source);
            searcher.report(id, Some(score), score == 0);
            if inflight.is_empty() {
                break;
            }
        }
    }
    (order, searcher.best(), searcher.stats().tested)
}

#[test]
fn the_candidates_do_not_depend_on_the_order_the_reports_arrive_in() {
    let target = target();
    let mut cfg = config();
    cfg.max_candidates = 600;
    for window in [1usize, 2, 4, 6] {
        cfg.window = window;
        let (reference, best, tested) = drive_shuffled(cfg.clone(), &target, 1);
        assert!(reference.len() > 1, "window {window}: a search ran");
        for seed in 2..40u64 {
            let (order, found, count) = drive_shuffled(cfg.clone(), &target, seed);
            assert_eq!(order, reference, "window {window}, seed {seed}: the candidates changed with the arrival order");
            assert_eq!((found, count), (best, tested), "window {window}, seed {seed}");
        }
    }
}

#[test]
fn the_pair_search_does_not_depend_on_the_order_the_singles_came_back_in() {
    let mut cfg = config();
    cfg.baseline_score = Some(1000);
    cfg.max_candidates = 400;
    cfg.window = 5;
    // every single scores by a hash of its source, with many ties: the picked pairs must still be the same whatever came back first
    let judged = |source: &str| -> i64 { 1100 + (decomprepair_core::propose::hash64(source) % 7) as i64 * 10 };
    let run = |seed: u64| -> Vec<u64> {
        let mut searcher = Searcher::new(cfg.clone());
        let mut rng = Lcg(seed);
        let mut out = vec![];
        let mut inflight: Vec<(u64, String)> = vec![];
        for _ in 0..800 {
            for candidate in searcher.next_batch(1 + rng.next(5)) {
                out.push(candidate.id);
                inflight.push((candidate.id, candidate.source));
            }
            if inflight.is_empty() && searcher.done() {
                break;
            }
            for _ in 0..1 + rng.next(inflight.len().max(1)) {
                if inflight.is_empty() {
                    break;
                }
                let (id, source) = inflight.remove(rng.next(inflight.len()));
                searcher.report(id, Some(judged(&source)), false);
            }
        }
        out
    };
    let reference = run(1);
    assert!(reference.len() > 100, "pairs were composed: {}", reference.len());
    for seed in 2..25 {
        assert_eq!(run(seed), reference, "seed {seed}");
    }
}

fn rows(items: &[(&str, &str, &str)]) -> Vec<decomprepair_core::search_rows::Row> {
    items.iter().map(|(m, t, c)| [m.to_string(), t.to_string(), c.to_string()]).collect()
}

/// A register-only difference with a closed cycle: `order` puts the lifetime families first.
fn register_cycle_rows() -> Vec<decomprepair_core::search_rows::Row> {
    rows(&[("r", "addu $s0, $s1, $a0", "addu $s1, $s0, $a0"), ("r", "lw $s1, 0($s0)", "lw $s0, 0($s1)")])
}

/// A scheduling-only difference (the same instructions moved).
fn scheduling_rows() -> Vec<decomprepair_core::search_rows::Row> {
    rows(&[("o", "addu $v0, $a0, $a1", "subu $v1, $a0, $a1"), ("o", "subu $v1, $a0, $a1", "addu $v0, $a0, $a1")])
}

#[test]
fn the_judges_rows_order_the_pool_as_the_python_orders_it() {
    use decomprepair_core::search_rows;
    let cfg = config();
    let plain = search::generate(&cfg, SOURCE, &HashSet::new());
    let first_appearance = |pairs: &[(String, String)]| -> Vec<String> {
        let mut families: Vec<String> = vec![];
        for (family, _) in pairs {
            if !families.contains(family) {
                families.push(family.clone());
            }
        }
        families
    };
    // The scheduling rows prefer no family that stands later in this source's pool: the one they moved up was
    // `shared_branch_locals`, whose candidate here was not C (#3830). Only the register rows still reorder it.
    for (rows, reorders) in [(register_cycle_rows(), true), (scheduling_rows(), false)] {
        let ranked = search::generate_ranked(&cfg, SOURCE, &HashSet::new(), Some(&rows));
        assert_eq!(ranked.iter().map(|p| &p.1).collect::<HashSet<_>>(), plain.iter().map(|p| &p.1).collect::<HashSet<_>>(), "the same candidates, in another order");
        assert!(!reorders || ranked != plain, "{rows:?} must change the order");
        // the families come in the order `order` gives them (the round robin keeps the first appearance)
        let expected = search_rows::order(&first_appearance(&plain), &rows, None);
        assert_eq!(first_appearance(&ranked), expected);
    }
}

#[test]
fn a_baseline_report_with_rows_steers_the_first_candidates() {
    use decomprepair_core::search_rows;
    let rows = register_cycle_rows();
    let mut cfg = config();
    cfg.window = 1;
    let mut searcher = Searcher::new(cfg.clone());
    let baseline = searcher.next_batch(1);
    searcher.report_rows(baseline[0].id, Some(500), false, Some(rows.clone()));
    let next = searcher.next_batch(1);
    assert_eq!(next.len(), 1);
    let ranked = search::generate_ranked(&cfg, SOURCE, &HashSet::new(), Some(&rows));
    assert_eq!(next[0].family, ranked[0].0, "the first candidate is the first the rows rank");
    // without rows the first family is another one
    let mut plain = Searcher::new(cfg);
    let baseline = plain.next_batch(1);
    plain.report(baseline[0].id, Some(500), false);
    let other = plain.next_batch(1);
    assert_ne!(other[0].family, next[0].family);
    let _ = search_rows::GUARDED;
}

#[test]
fn rows_do_not_make_the_candidates_depend_on_the_order_the_reports_arrive_in() {
    use decomprepair_core::propose::hash64;
    let target = target();
    let mut cfg = config();
    cfg.max_candidates = 400;
    cfg.window = 4;
    let run = |seed: u64| -> (Vec<u64>, Option<(u64, i64)>) {
        let mut searcher = Searcher::new(cfg.clone());
        let mut rng = Lcg(seed);
        let mut order = vec![];
        let mut inflight: Vec<(u64, String)> = vec![];
        for _ in 0..3000 {
            if !searcher.done() {
                for candidate in searcher.next_batch(1 + rng.next(5)) {
                    order.push(candidate.id);
                    inflight.push((candidate.id, candidate.source));
                }
            }
            if inflight.is_empty() {
                if searcher.done() {
                    break;
                }
                continue;
            }
            for _ in 0..1 + rng.next(inflight.len()) {
                if inflight.is_empty() {
                    break;
                }
                let (id, source) = inflight.remove(rng.next(inflight.len()));
                let score = score_against(&target, &source);
                let rows = if hash64(&source) % 2 == 0 { register_cycle_rows() } else { scheduling_rows() };
                searcher.report_rows(id, Some(score), score == 0, Some(rows));
            }
        }
        (order, searcher.best())
    };
    let reference = run(1);
    assert!(reference.0.len() > 5, "{}", reference.0.len());
    for seed in 2..25 {
        assert_eq!(run(seed), reference, "seed {seed}");
    }
}

#[test]
fn the_structural_frontier_is_the_default_and_only_changes_what_a_report_with_rows_keeps() {
    let cfg = Config::from_json(&format!("{{\"source\": {:?}, \"name\": \"f\"}}", SOURCE)).unwrap();
    assert!(cfg.frontier_rows && cfg.frontier_numeric_first, "rows add alternatives to the numeric beam by default");
    let cfg = Config::from_json(&format!("{{\"source\": {:?}, \"name\": \"f\", \"frontier_rows\": false, \"window\": 3}}", SOURCE)).unwrap();
    assert!(!cfg.frontier_rows && cfg.window == 3, "the numeric beam on request");
    // with it on, a search driven with rows still runs to its end and is deterministic
    let target = target();
    let mut cfg = config();
    cfg.max_candidates = 300;
    cfg.window = 4;
    cfg.frontier_rows = true;
    let run = || {
        let mut searcher = Searcher::new(cfg.clone());
        let mut order = vec![];
        for _ in 0..2000 {
            if searcher.done() {
                break;
            }
            for candidate in searcher.next_batch(4) {
                order.push(candidate.id);
                let score = score_against(&target, &candidate.source);
                searcher.report_rows(candidate.id, Some(score), score == 0, Some(register_cycle_rows()));
            }
        }
        (order, searcher.best())
    };
    let first = run();
    assert!(first.0.len() > 5);
    assert_eq!(first, run());
}

/// What a toy judge says a candidate compiled to: a candidate that scores like another compiled to the same thing, so a family whose
/// children keep their parent's score is a family whose children leave the output unchanged.
fn toy_output(target: &str, source: &str) -> String {
    format!("s{}", score_against(target, source))
}

/// `drive_shuffled`, with the judge's output token in every report.
fn drive_shuffled_outputs(cfg: Config, target: &str, seed: u64) -> (Vec<u64>, Option<(u64, i64)>, usize) {
    let mut searcher = Searcher::new(cfg);
    let mut rng = Lcg(seed);
    let mut order = vec![];
    let mut inflight: Vec<(u64, String)> = vec![];
    let mut guard = 0;
    while guard < 5000 {
        guard += 1;
        if !searcher.done() {
            for candidate in searcher.next_batch(1 + rng.next(6)) {
                order.push(candidate.id);
                inflight.push((candidate.id, candidate.source));
            }
        }
        if inflight.is_empty() {
            if searcher.done() {
                break;
            }
            continue;
        }
        for _ in 0..1 + rng.next(inflight.len()) {
            let (id, source) = inflight.remove(rng.next(inflight.len()));
            let score = score_against(target, &source);
            searcher.report_output(id, Some(score), score == 0, None, Some(toy_output(target, &source)));
            if inflight.is_empty() {
                break;
            }
        }
    }
    (order, searcher.best(), searcher.stats().tested)
}

#[test]
fn learning_from_outputs_does_not_make_the_candidates_depend_on_the_arrival_order() {
    let target = target();
    let mut cfg = config();
    cfg.max_candidates = 600;
    cfg.feedback = true;
    for window in [1usize, 2, 4, 6] {
        cfg.window = window;
        let (reference, best, tested) = drive_shuffled_outputs(cfg.clone(), &target, 1);
        assert!(reference.len() > 1, "window {window}: a search ran");
        for seed in 2..30u64 {
            let (order, found, count) = drive_shuffled_outputs(cfg.clone(), &target, seed);
            assert_eq!(order, reference, "window {window}, seed {seed}: the candidates changed with the arrival order");
            assert_eq!((found, count), (best, tested), "window {window}, seed {seed}");
        }
    }
}

#[test]
fn output_tokens_change_nothing_unless_the_search_learns_from_them_and_never_lose_the_match() {
    let target = target();
    let mut cfg = config();
    cfg.max_candidates = 600;
    cfg.window = 1;
    // off (the default): tokens are ignored, so the candidates are those of a search that was never given any
    let (plain, plain_best, _) = drive_shuffled(cfg.clone(), &target, 7);
    let (tokened, tokened_best, _) = drive_shuffled_outputs(cfg.clone(), &target, 7);
    assert_eq!((plain, plain_best), (tokened, tokened_best));
    // on: the same toy function is still matched, and the summary counts what the outputs said
    cfg.feedback = true;
    let (order, best, tested) = drive_shuffled_outputs(cfg.clone(), &target, 7);
    assert!(order.len() > 1 && tested > 1);
    assert_eq!(best.map(|b| b.1), Some(0), "the match is still found with feedback on");
    let mut searcher = Searcher::new(cfg);
    let batch = searcher.next_batch(1);
    searcher.report_output(batch[0].id, Some(score_against(&target, &batch[0].source)), false, None, Some("root".into()));
    let json = searcher.report_json("[]");
    assert!(json.contains("output_feedback"), "a search that learns from outputs reports what they said: {json}");
}
