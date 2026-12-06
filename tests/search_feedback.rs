//! `search_feedback` (the output feedback the search orders its waiting candidates by) against decompdecomp's Python
//! `deep_repair_feedback.Feedback` on tests/golden/search/feedback.json, recorded by tools/gen_feedback_golden.py: seeded random
//! sequences of judged candidates (scored or not, output unknown, unchanged or changed, reused) and orderings of waiting queues, three of
//! them long enough to trim the 256-entry histories and the 128-parent diversity table. Every `order` and the final summary are compared.
use decomprepair_core::propose::hash64;
use decomprepair_core::search_feedback::{Feedback, Summary, Waiting};
use decomprepair_core::search_rows::{rows_from_value, Row};
use decomprepair_core::value::Value;

fn golden() -> Value {
    let text = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/golden/search/feedback.json")).expect("the golden feedback");
    Value::from_json(&text).expect("valid JSON")
}

fn text(value: &Value) -> String {
    value.as_str().unwrap().to_string()
}

fn opt_text(value: &Value) -> Option<String> {
    value.as_str().map(str::to_string)
}

fn strings(value: &Value) -> Vec<String> {
    value.items().unwrap().iter().map(text).collect()
}

fn id(name: &str) -> u64 {
    hash64(name)
}

fn row_pool(case: &Value) -> Vec<Vec<Row>> {
    case.get("rows").unwrap().items().unwrap().iter().map(|rows| rows_from_value(rows).expect("rows")).collect()
}

fn rows_at(pool: &[Vec<Row>], index: &Value) -> Option<Vec<Row>> {
    index.as_int().map(|i| pool[i as usize].clone())
}

#[test]
fn every_order_and_summary_agrees_with_the_python() {
    let golden = golden();
    let cases = golden.get("cases").unwrap().items().unwrap();
    assert!(cases.len() > 100);
    let (mut orders, mut records, mut trimmed) = (0, 0, 0);
    for (number, case) in cases.iter().enumerate() {
        let pool = row_pool(case);
        let root = case.get("root").unwrap();
        let mut feedback = Feedback::new(id("root"), root.get("score").unwrap().as_int(), rows_at(&pool, root.get("rows").unwrap()), opt_text(root.get("output").unwrap()));
        let names: std::collections::HashMap<u64, String> = std::collections::HashMap::new();
        let _ = names;
        for (step, op) in case.get("ops").unwrap().items().unwrap().iter().enumerate() {
            let op = op.items().unwrap();
            match op[0].as_str().unwrap() {
                "record" => {
                    records += 1;
                    let rows = rows_at(&pool, &op[6]);
                    feedback.record(id(op[1].as_str().unwrap()), id(op[2].as_str().unwrap()), op[3].as_str().unwrap(), &strings(&op[4]), op[5].as_int(), rows.as_deref(), op[7].as_str(), op[8].as_bool().unwrap());
                }
                "order" => {
                    orders += 1;
                    let queue = strings(&op[1]);
                    let info = &op[2];
                    let waiting: Vec<Waiting> = queue
                        .iter()
                        .map(|name| {
                            let entry = info.get(name).unwrap().items().unwrap();
                            Waiting { parent: id(entry[1].as_str().unwrap()), family: text(&entry[0]) }
                        })
                        .collect();
                    let got: Vec<String> = feedback.order(&waiting).into_iter().map(|i| queue[i].clone()).collect();
                    assert_eq!(got, strings(&op[3]), "sequence {number} step {step}: the order of {queue:?}");
                }
                other => panic!("unknown op {other}"),
            }
        }
        let want = case.get("summary").unwrap();
        let field = |k: &str| want.get(k).unwrap().as_int().unwrap();
        assert_eq!(
            feedback.summary(),
            Summary { identical: field("identical"), changed_improved: field("changed_improved"), changed_unimproved: field("changed_unimproved"), changed_unknown_score: field("changed_unknown_score"), unknown: field("unknown") },
            "sequence {number}: the summary"
        );
        assert_eq!(feedback.diversity_len() as i64, case.get("diversity_len").unwrap().as_int().unwrap(), "sequence {number}: parent outputs kept");
        if feedback.diversity_len() == 128 {
            trimmed += 1;
        }
    }
    assert!(orders > 2000 && records > 5000, "{orders} orders, {records} records");
    assert!(trimmed >= 1, "the long sequences must pass the diversity limit");
}

fn judged(feedback: &mut Feedback, parent: &str, candidate: &str, family: &str, score: i64, output: &str) {
    feedback.record(hash64(parent), hash64(candidate), family, &[], Some(score), None, Some(output), false);
}

fn waiting(parent: &str, families: &[&str]) -> Vec<Waiting> {
    families.iter().map(|f| Waiting { parent: hash64(parent), family: f.to_string() }).collect()
}

/// A family whose children keep their parent's compiled output three times in a row is inert: its next sibling waits behind the others,
/// and nothing is dropped (`repair_effects.ineffective`).
#[test]
fn an_inert_family_waits_behind_the_others_without_being_dropped() {
    let mut feedback = Feedback::new(hash64("root"), Some(100), None, Some("same".into()));
    let queue = waiting("root", &["quiet", "other", "third"]);
    assert_eq!(feedback.order(&queue).len(), 3);
    for n in 0..3 {
        judged(&mut feedback, "root", &format!("q{n}"), "quiet", 100, "same");
    }
    let order = feedback.order(&queue);
    assert_eq!(order.len(), 3, "nothing is dropped");
    assert_ne!(order[0], 0, "the inert family is no longer first: {order:?}");
    assert_eq!(order.iter().copied().max(), Some(2));
}

/// Changed output that lowered the score is progress: it is counted, and the family is not deferred.
#[test]
fn a_family_that_changed_the_output_and_improved_is_not_deferred() {
    let mut feedback = Feedback::new(hash64("root"), Some(100), None, Some("same".into()));
    judged(&mut feedback, "root", "a", "useful", 60, "changed");
    judged(&mut feedback, "root", "b", "quiet", 100, "same");
    judged(&mut feedback, "root", "c", "other", 140, "worse");
    let summary = feedback.summary();
    assert_eq!((summary.changed_improved, summary.identical, summary.changed_unimproved, summary.unknown), (1, 1, 1, 0));
    // a candidate with no output (the app's judge gave none) teaches nothing and is counted as unknown
    feedback.record(hash64("root"), hash64("d"), "unknown_family", &[], Some(90), None, None, false);
    assert_eq!(feedback.summary().unknown, 1);
    assert_eq!(feedback.order(&waiting("root", &["useful", "quiet"])).len(), 2);
}

/// Without any output the feedback orders by nothing it could measure: the diversity layer keeps the queue's order.
#[test]
fn a_queue_with_no_evidence_keeps_its_order() {
    let feedback = Feedback::new(hash64("root"), Some(100), None, None);
    let queue = waiting("root", &["a", "b", "c", "d", "e"]);
    assert_eq!(feedback.order(&queue), vec![0, 1, 2, 3, 4]);
}
