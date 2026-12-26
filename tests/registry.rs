//! Historical registry metadata as recorded in tests/golden/registry.json, with later Rust-only entries checked against
//! the live registry. The snapshot excludes JSON rules.
use decomprepair_core::registry::{self, Context};
use decomprepair_core::value::Value;
use std::collections::{BTreeMap, BTreeSet};

fn golden() -> Vec<Value> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden/registry.json");
    let text = std::fs::read_to_string(path).expect("tests/golden/registry.json");
    match Value::from_json(&text) {
        Some(Value::List(items)) => items,
        _ => panic!("registry.json is not a JSON list"),
    }
}

#[test]
fn every_field_of_every_repair_matches_the_python_registry() {
    let want = golden();
    let historical: BTreeSet<_> = want.iter().map(|value| value.get("module").and_then(Value::as_str).unwrap()).collect();
    assert_eq!(historical.len(), want.len(), "each recorded repair has a unique module name");
    let (have, added): (Vec<_>, Vec<_>) = registry::declared()
        .into_iter()
        .filter(|repair| !repair.rule)
        .partition(|repair| historical.contains(repair.module.as_str()));
    assert_eq!(have.len(), want.len(), "every recorded repair is still declared");
    for repair in added {
        assert!(repair.rust_only, "unrecorded legacy repair: {}", repair.module);
    }
    let mut fields = 0;
    for (i, (repair, expected)) in have.iter().zip(&want).enumerate() {
        let got = registry::to_value(repair);
        let Value::Map(pairs) = expected else { panic!("entry {i} is not an object") };
        for (key, value) in pairs {
            if key == "families" && repair.rust_only {
                // A Rust-only module can grow new families. Keep its recorded families and their order.
                let actual = got.get(key).and_then(Value::items).unwrap();
                let recorded = value.items().unwrap();
                assert!(actual.starts_with(recorded), "entry {i} ({}) lost or reordered recorded families", repair.module);
            } else if key == "rust_only" && repair.rust_only {
                // a recorded module that moved to its own `REPAIR_META`
                assert!(matches!(value, Value::Bool(_)), "entry {i} ({})", repair.module);
            } else if (key == "needs" || key == "params") && repair.rust_only {
                // and may need more than the Python passed it (the target's assembly), after what it recorded
                let actual = got.get(key).and_then(Value::items).unwrap();
                assert!(actual.starts_with(value.items().unwrap()), "entry {i} ({}) lost or reordered recorded {key}", repair.module);
            } else {
                assert_eq!(got.get(key), Some(value), "entry {i} ({}) field {key}", repair.module);
            }
            fields += 1;
        }
        let Value::Map(have_pairs) = &got else { unreachable!() };
        assert_eq!(have_pairs.len(), pairs.len(), "entry {i} ({}) has other fields than the Python's", repair.module);
    }
    assert_eq!(fields, want.len() * 11);
}

#[test]
fn every_declared_module_can_be_run() {
    // A module with `REPAIR_META` and no `dispatch` is listed and never answers: one was for 3,000 pull requests. Read from the
    // source: `modules::FUNCTIONS` lists the arms of a `match` only, and many modules compare the name with an `if`.
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/modules");
    let silent: Vec<_> = registry::declared()
        .into_iter()
        .filter(|repair| !repair.rule && repair.rust_only)
        .map(|repair| repair.module)
        .filter(|module| {
            let source = std::fs::read_to_string(folder.join(format!("{module}.rs"))).unwrap_or_default();
            !(source.contains("pub fn dispatch(") && source.contains(&format!("\"{module}.variants\"")))
        })
        .collect();
    assert!(silent.is_empty(), "declared without a dispatch: {silent:?}");
}

#[test]
fn the_list_is_sorted_by_order_then_module() {
    let list = registry::declared();
    assert!(list.windows(2).all(|w| (w[0].order, &w[0].module) < (w[1].order, &w[1].module)));
}

#[test]
fn no_declared_repair_has_problems() {
    let bad: Vec<String> = registry::declared().iter().flat_map(registry::problems).collect();
    assert!(bad.is_empty(), "{bad:?}");
}

#[test]
fn problems_names_what_stops_a_caller() {
    let mut repair = registry::get("entry_constant_local").expect("entry_constant_local is declared");
    repair.needs = vec!["source".into(), "bogus".into()];
    repair.lanes = vec!["nowhere".into()];
    let text = registry::problems(&repair).join("\n");
    assert!(text.contains("bogus") && text.contains("must include") && text.contains("nowhere"), "{text}");
}

#[test]
fn run_gives_the_children_the_pythons_registry_run_recorded() {
    // tests/golden/run.json: `registry.run(module, **context)` of the last Python commit (pure Python) on inputs the module
    // generators produce: 60 declared repairs, each with the source, header, arch, asm and flags it was called with.
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden/run.json");
    let Some(Value::List(cases)) = Value::from_json(&std::fs::read_to_string(path).unwrap()) else { panic!("run.json") };
    let mut children = 0usize;
    for case in &cases {
        let text = |k: &str| case.get(k).and_then(Value::as_str);
        let module = text("module").unwrap();
        let flags: Vec<&str> = case.get("flags").and_then(Value::items).map_or(vec![], |f| f.iter().filter_map(Value::as_str).collect());
        let ctx = Context::new(text("source").unwrap(), text("function").unwrap())
            .with("header", Value::str(text("header").unwrap_or("")))
            .with("arch", text("arch").map_or(Value::Null, Value::str))
            .with("asm", text("asm").map_or(Value::Null, Value::str))
            .with("flags", Value::strs(&flags))
            .with("callees", Value::str(""));
        let got = registry::run(module, &ctx).unwrap_or_else(|e| panic!("{module}: {e}"));
        let want: Vec<(String, String)> = case
            .get("expected")
            .and_then(Value::items)
            .unwrap()
            .iter()
            .map(|p| (p.get("family").and_then(Value::as_str).unwrap().to_string(), p.get("source").and_then(Value::as_str).unwrap().to_string()))
            .collect();
        assert_eq!(got, want, "{module}");
        children += got.len();
    }
    assert_eq!((cases.len(), children), (60, 112));
}

#[test]
fn run_needs_its_context_and_a_declared_repair() {
    let bare = Context::new("void f(void) {\n}\n", "f");
    assert!(matches!(registry::run("no_such_repair", &bare), Err(registry::RunError::Unknown(_))));
    let needs_asm = registry::declared().into_iter().find(|r| !r.rust_only && r.needs.iter().any(|n| n == "asm") && r.params.iter().any(|p| p.name == "asm" && p.default.is_none())).expect("a repair that requires asm");
    assert!(matches!(registry::run_repair(&needs_asm, &bare), Err(registry::RunError::Missing(k)) if k == "asm"));
}

#[test]
fn the_dispatch_entries_list_the_same_repairs() {
    let raw = decomprepair_core::modules::dispatch("__registry__.all", &[]).expect("__registry__.all");
    let Some(Value::List(all)) = Value::parse_wire(&raw) else { panic!("not a wire list") };
    let declared = registry::declared();
    assert_eq!(all.len(), declared.len());
    let mut rust_only = BTreeMap::new();
    for (entry, repair) in all.iter().zip(&declared) {
        let fields = entry.items().expect("a registry metadata tuple");
        assert_eq!(fields[0].as_str(), Some(repair.module.as_str()));
        assert_eq!(fields[8].as_bool(), Some(repair.rust_only));
        if repair.rust_only {
            rust_only.insert(repair.module.as_str(), &fields[..8]);
        }
    }
    let raw = decomprepair_core::modules::dispatch("__registry__.rust_only", &[]).expect("__registry__.rust_only");
    let Some(Value::List(only)) = Value::parse_wire(&raw) else { panic!("not a wire list") };
    assert_eq!(only.len(), rust_only.len());
    for entry in &only {
        let fields = entry.items().expect("a Rust-only metadata tuple");
        let module = fields[0].as_str().expect("a module name");
        assert_eq!(rust_only.remove(module), Some(fields), "{module}");
    }
    assert!(rust_only.is_empty());
}

#[test]
fn values_round_trip_through_the_wire_and_json() {
    let v = Value::List(vec![Value::str("a,b\t(c)\n\u{e9}"), Value::Int(-3), Value::Bool(true), Value::Null]);
    assert_eq!(Value::List(vec![Value::str("a,b\t(c)"), Value::Int(-3), Value::Bool(true), Value::Null]).to_wire(), "[u:a\\Cb\\T\\Pc\\Q,-3,1,none]");
    assert_eq!(Value::parse_wire("[(u:x\\Cy,i:2),b:1,none]"), Some(Value::List(vec![Value::Tuple(vec![Value::str("x,y"), Value::Int(2)]), Value::Bool(true), Value::Null])));
    let json = Value::Map(vec![("k".into(), v.clone())]).to_json(Some(1));
    assert_eq!(Value::from_json(&json), Some(Value::Map(vec![("k".into(), v)])));
    assert!(json.contains("\\u00e9"), "non-ASCII is escaped as Python does: {json}");
    assert_eq!(Value::from_json("\"\\ud83d\\ude00\""), Some(Value::str("\u{1F600}")));
}
