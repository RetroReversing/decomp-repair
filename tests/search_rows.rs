//! `search_rows` (the row readers the search engine ranks with) against decompdecomp's Python on tests/golden/search/rows.json,
//! recorded by tools/gen_rows_golden.py: hand-written rows for every case the readers name and seeded random mutations of MIPS
//! sequences. Every field of every reader is compared; a difference names the case and the field.
use decomprepair_core::search_regions;
use decomprepair_core::search_rows::*;
use decomprepair_core::value::Value;
use std::collections::BTreeSet;

fn golden() -> Value {
    let text = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/golden/search/rows.json")).expect("the golden rows");
    Value::from_json(&text).expect("valid JSON")
}

fn rows(value: &Value) -> Vec<Row> {
    rows_from_value(value).expect("rows")
}

fn strings(value: &Value) -> Vec<String> {
    value.items().unwrap().iter().map(|v| v.as_str().unwrap().to_string()).collect()
}

fn opt_int(value: Option<&Value>) -> Option<i64> {
    value.and_then(Value::as_int)
}

fn key(value: &Value) -> RowKey {
    let items = value.items().unwrap();
    (items[0].as_str().unwrap().chars().next().unwrap(), items[1].as_int().unwrap(), items[2].as_int().unwrap_or(0))
}

#[test]
fn every_reader_agrees_with_the_python_on_every_recorded_case() {
    let golden = golden();
    let families = strings(golden.get("families").unwrap());
    let cases = golden.get("cases").unwrap().items().unwrap();
    assert!(cases.len() > 500);
    let mut compared = 0;
    for (number, case) in cases.iter().enumerate() {
        let input = rows(case.get("rows").unwrap());
        let say = |what: &str| format!("case {number} ({what}): {input:?}");
        assert_eq!(normalized(&input), rows(case.get("normalized").unwrap()), "{}", say("normalized"));
        assert_eq!(scheduling_only(&input), case.get("scheduling_only").unwrap().as_bool().unwrap(), "{}", say("scheduling_only"));
        for (name, arch) in [("none", None), ("mips", Some("mips"))] {
            assert_eq!(classify(&input, arch), case.get(&format!("classify_{name}")).unwrap().as_str().unwrap(), "{}", say(&format!("classify {name}")));
            let want = case.get(&format!("diagnose_{name}")).unwrap();
            let got = diagnose(&input, arch);
            let field = |k: &str| want.get(k).unwrap();
            let label = say(&format!("diagnose {name}"));
            assert_eq!(got.frame_only_gap, opt_int(want.get("frame_only_gap")), "{label}: frame_only_gap");
            assert_eq!(got.return_copy_rotation, strings(field("return_copy_rotation")), "{label}: return_copy_rotation");
            assert_eq!(got.target_instructions as i64, field("target_instructions").as_int().unwrap(), "{label}: target_instructions");
            assert_eq!(got.candidate_instructions as i64, field("candidate_instructions").as_int().unwrap(), "{label}: candidate_instructions");
            assert_eq!(got.possible_tail_merging, field("possible_tail_merging").as_bool().unwrap(), "{label}: possible_tail_merging");
            assert_eq!(got.copy_near_miss, field("copy_near_miss").as_bool().unwrap(), "{label}: copy_near_miss");
            assert_eq!(got.register_only, field("register_only").as_bool().unwrap(), "{label}: register_only");
            let pairs = |v: &Value| -> Vec<(String, String)> { v.items().unwrap().iter().map(|p| { let i = p.items().unwrap(); (i[0].as_str().unwrap().to_string(), i[1].as_str().unwrap().to_string()) }).collect() };
            assert_eq!(got.register_map, pairs(field("register_map")), "{label}: register_map");
            let lists = |v: &Value| -> Vec<Vec<String>> { v.items().unwrap().iter().map(strings).collect() };
            assert_eq!(got.register_cycles, lists(field("register_cycles")), "{label}: register_cycles");
            assert_eq!(got.register_chains, lists(field("register_chains")), "{label}: register_chains");
            assert_eq!(got.branch_target, field("branch_target").as_bool().unwrap(), "{label}: branch_target");
            assert_eq!(got.delay_slot, field("delay_slot").as_bool().unwrap(), "{label}: delay_slot");
            assert_eq!(got.scheduling, field("scheduling").as_bool().unwrap(), "{label}: scheduling");
            assert_eq!(got.allocation_schedule, field("allocation_schedule").as_bool().unwrap(), "{label}: allocation_schedule");
            assert_eq!(got.target_frame, opt_int(want.get("target_frame")), "{label}: target_frame");
            assert_eq!(got.candidate_frame, opt_int(want.get("candidate_frame")), "{label}: candidate_frame");
            let spills: Vec<(i64, i64)> = field("spill_offsets").items().unwrap().iter().map(|p| { let i = p.items().unwrap(); (i[0].as_int().unwrap(), i[1].as_int().unwrap()) }).collect();
            assert_eq!(got.spill_offsets, spills, "{label}: spill_offsets");
            assert_eq!(got.differences as i64, field("differences").as_int().unwrap(), "{label}: differences");
            compared += 1;
        }
        let limits = weak_limits(&input, Some("mips"));
        let want_limits = case.get("weak_limits_mips").unwrap();
        for family in ["global_scalar_type", "local_storage", "local_declaration_order"] {
            assert_eq!(limits[family] as i64, want_limits.get(family).unwrap().as_int().unwrap(), "{}", say(&format!("weak_limits {family}")));
        }
        assert_eq!(stack_distance(&input), case.get("stack_distance").unwrap().as_int().unwrap(), "{}", say("stack_distance"));
        assert_eq!(matching_topics(&input).iter().map(|t| t.to_string()).collect::<Vec<_>>(), strings(case.get("topics").unwrap()), "{}", say("topics"));
        let priority = evidence_priority(&input);
        let want_priority = case.get("evidence_priority").unwrap();
        match want_priority {
            Value::Map(entries) => {
                assert_eq!(priority.len(), entries.len(), "{}", say("evidence_priority size"));
                for (family, index) in entries {
                    assert_eq!(priority[family.as_str()] as i64, index.as_int().unwrap(), "{}", say("evidence_priority"));
                }
            }
            other => panic!("evidence_priority is a map, not {other:?}"),
        }
        assert_eq!(order(&families, &input, None), strings(case.get("order").unwrap()), "{}", say("order"));
        assert_eq!(frame_plateau_gap(&input, Some("mips")), opt_int(case.get("frame_plateau_gap")), "{}", say("frame_plateau_gap"));
        assert_eq!(missing_masks(&input) as i64, case.get("missing_masks").unwrap().as_int().unwrap(), "{}", say("missing_masks"));
        let positions: Vec<(usize, String)> = case.get("mismatch_positions").unwrap().items().unwrap().iter().map(|p| { let i = p.items().unwrap(); (i[0].as_int().unwrap() as usize, i[1].as_str().unwrap().to_string()) }).collect();
        assert_eq!(mismatch_positions(&input).into_iter().collect::<Vec<_>>(), positions, "{}", say("mismatch_positions"));
        let want_bad: BTreeSet<RowKey> = case.get("bad").unwrap().items().unwrap().iter().map(key).collect();
        let got_bad: BTreeSet<RowKey> = bad(&input).into_iter().map(|k| if k.0 == 't' { (k.0, k.1, 0) } else { k }).collect();
        assert_eq!(got_bad, want_bad, "{}", say("bad"));
    }
    assert!(compared >= 1000);
}

#[test]
fn row_coverage_and_the_residual_followups_agree_with_the_python() {
    let golden = golden();
    let pairs = golden.get("pairs").unwrap().items().unwrap();
    assert!(pairs.len() >= 300);
    let mut kinds = 0;
    for (number, pair) in pairs.iter().enumerate() {
        let (parent, child) = (rows(pair.get("parent").unwrap()), rows(pair.get("child").unwrap()));
        let cover = coverage(&bad(&parent), &child);
        let norm = |set: BTreeSet<RowKey>| -> BTreeSet<RowKey> { set.into_iter().map(|k| if k.0 == 't' { (k.0, k.1, 0) } else { k }).collect() };
        let want = |name: &str| -> BTreeSet<RowKey> { pair.get(name).unwrap().items().unwrap().iter().map(key).collect() };
        assert_eq!(norm(cover.0.clone()), want("fixed"), "pair {number}: fixed");
        assert_eq!(norm(cover.1.clone()), want("broken"), "pair {number}: broken");
        for (name, arch) in [("residual_kind_none", None), ("residual_kind_mips", Some("mips"))] {
            let expected = pair.get(name).unwrap().as_str();
            assert_eq!(residual_kind(&parent, &child, arch), expected.map(|s| if s == "allocation" { "allocation" } else { "scheduling" }), "pair {number}: {name}");
            kinds += expected.is_some() as usize;
        }
    }
    assert!(kinds >= 2, "the corpus reaches the follow-up kinds");
}

#[test]
fn the_pair_ranking_helpers_behave_as_documented() {
    let parent = vec![["r".to_string(), "a".to_string(), "b".to_string()], ["i".to_string(), "c".to_string(), "d".to_string()], [" ".to_string(), "e".to_string(), "e".to_string()]];
    let first = vec![[" ".to_string(), "a".to_string(), "a".to_string()], ["i".to_string(), "c".to_string(), "d".to_string()], ["i".to_string(), "e".to_string(), "f".to_string()]];
    let second = vec![["r".to_string(), "a".to_string(), "b".to_string()], [" ".to_string(), "c".to_string(), "c".to_string()], [" ".to_string(), "e".to_string(), "e".to_string()]];
    let parent_bad = bad(&parent);
    let covers = [coverage(&parent_bad, &first), coverage(&parent_bad, &second)];
    assert!(worth_keeping(&covers[0]) && worth_keeping(&covers[1]));
    // each fixes a row of its own, so they make a pair; applied together one row (the first's break) is still expected bad
    let found = groups(&parent_bad, &covers, &[2], 10);
    assert_eq!(found.len(), 1);
    assert!(found[0].0 < parent_bad.len() as f64 + 1.0);
}

#[test]
fn the_frontier_features_agree_with_the_python_on_every_recorded_pair() {
    let golden = golden();
    let pairs = golden.get("pairs").unwrap().items().unwrap();
    let mut flags = 0;
    let mut regions = 0;
    for (number, pair) in pairs.iter().enumerate() {
        let (parent, child) = (rows(pair.get("parent").unwrap()), rows(pair.get("child").unwrap()));
        let want = pair.get("features").unwrap();
        let say = |what: &str| format!("pair {number} ({what}): parent {parent:?} child {child:?}");
        let normal = normalized(&child);
        let mips = Some("mips");
        assert_eq!(structure(&child), want.get("fitness").unwrap().as_int().unwrap(), "{}", say("fitness"));
        assert_eq!(stack_distance(&normal), want.get("frame_distance").unwrap().as_int().unwrap(), "{}", say("frame_distance"));
        assert_eq!(missing_operations(&child), want.get("missing_operations").unwrap().as_int().unwrap(), "{}", say("missing_operations"));
        let pair_of = |v: Option<&Value>| -> Option<(i64, i64)> { v.and_then(|v| v.items()).map(|i| (i[0].as_int().unwrap(), i[1].as_int().unwrap())) };
        assert_eq!(shape_axes(&normal, mips), pair_of(want.get("axes")), "{}", say("axes"));
        assert_eq!(shape_axes(&parent, mips), pair_of(want.get("baseline_axes")), "{}", say("baseline_axes"));
        assert_eq!(missing_operations(&parent), want.get("baseline_missing_operations").unwrap().as_int().unwrap(), "{}", say("baseline_missing"));
        assert_eq!(position_differences(&normal), want.get("position_differences").and_then(Value::as_int), "{}", say("position_differences"));
        assert_eq!(classify(&normal, None), want.get("kind").unwrap().as_str().unwrap(), "{}", say("kind"));
        let flag = |name: &str| want.get(name).unwrap().as_bool().unwrap();
        assert_eq!(unhelpful_detour(mips, &parent, &child), flag("unhelpful"), "{}", say("unhelpful"));
        assert_eq!(mask_recovery(&parent, &normal, mips), flag("mask_recovery"), "{}", say("mask_recovery"));
        assert_eq!(pipeline_recovery(&parent, &normal, mips), flag("pipeline_recovery"), "{}", say("pipeline_recovery"));
        assert_eq!(allocation_bridge(&parent, &normal, mips), flag("allocation_bridge"), "{}", say("allocation_bridge"));
        assert_eq!(structure_recovery(&parent, &normal, mips), flag("structure_recovery"), "{}", say("structure_recovery"));
        assert_eq!(mismatch_positions(&parent).difference(&mismatch_positions(&child)).count() as i64, want.get("repaired_len").unwrap().as_int().unwrap(), "{}", say("repaired_len"));
        assert_eq!(frame_plateau_gap(&normal, mips), want.get("frame_gap").and_then(Value::as_int), "{}", say("frame_gap"));
        for (key, arch) in [("regions_none", None), ("regions_mips", mips)] {
            let want = want.get(key).unwrap();
            let (before, after) = (search_regions::snapshot(&parent, arch), search_regions::snapshot(&normal, arch));
            assert_eq!(search_regions::gain(&before, &after), want.get("gain").unwrap().as_int().unwrap(), "{}", say(&format!("{key} gain")));
            assert_eq!(search_regions::damage(&before, &after), want.get("damage").unwrap().as_int().unwrap(), "{}", say(&format!("{key} damage")));
            let shape = want.get("shape").and_then(|v| v.items()).map(|items| {
                items.iter().map(|item| { let pair = item.items().unwrap(); format!("{}:{}", pair[0].as_str().unwrap(), pair[1].as_int().unwrap()) }).collect::<Vec<_>>().join(",")
            });
            assert_eq!(after.as_ref().map(|snapshot| snapshot.shape()), shape, "{}", say(&format!("{key} shape")));
            let scheme = after.as_ref().map(|snapshot| if snapshot.scheme == search_regions::Scheme::ControlFlow { "control-flow" } else { "fixed" });
            assert_eq!(scheme, want.get("scheme").and_then(Value::as_str), "{}", say(&format!("{key} scheme")));
            regions += (search_regions::gain(&before, &after) > 0) as usize;
        }
        flags += ["mask_recovery", "pipeline_recovery", "allocation_bridge", "structure_recovery", "unhelpful"].iter().filter(|f| flag(f)).count();
    }
    assert!(flags >= 1, "the corpus reaches at least one recovery flag");
    assert!(regions >= 100, "the corpus recovers regions in both schemes");
}

fn node(score: i64, output: &str) -> FrontierNode {
    FrontierNode { score, fitness: 5, frame_distance: 0, layout: vec![1], output: output.into(), kind: "k".into(), allocation: format!("a{score}"), ..Default::default() }
}

#[test]
fn the_beam_keeps_the_numeric_best_a_second_layout_the_kinds_and_two_of_an_output() {
    // the numeric best first, capped at the width, two of one output at most
    let nodes: Vec<FrontierNode> = (0..10).map(|i| node(100 + i, if i < 4 { "same" } else { "x" })).collect();
    let picked = select_frontier(&nodes, 6, 2, Some(200), None, 0);
    assert_eq!(picked[0], 0);
    assert!(picked.len() <= 6 && picked.iter().filter(|&&i| nodes[i].output == "same").count() <= 2);
    // an alternative layout within four times the best is reserved even at a worse score
    let mut nodes = vec![node(100, "a"), node(110, "b"), node(300, "c")];
    nodes[2].layout = vec![2];
    let picked = select_frontier(&nodes, 6, 2, Some(100), None, 0);
    assert_eq!(&picked[..2], &[0, 2]);
    // a body-correct frame survives a large regression; a repaired target location is reserved
    let mut nodes = vec![node(100, "a"), node(900, "b"), node(400, "c")];
    nodes[1].frame_gap = Some(8);
    nodes[2].repaired_len = 3;
    nodes[1].kind = "frame".into();
    let picked = select_frontier(&nodes, 3, 2, Some(100), None, 0);
    assert!(picked.contains(&1) && picked.contains(&2), "{picked:?}");
    // the order axes: a node that recovered order is kept although its score rose
    let mut nodes = vec![node(100, "a"), node(250, "b")];
    nodes[0].axes = Some((4, 4));
    nodes[1].axes = Some((4, 0));
    let picked = select_frontier(&nodes, 2, 2, Some(100), Some((4, 4)), 0);
    assert_eq!(picked, vec![0, 1]);
}
