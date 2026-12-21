//! The rules that replaced Rust modules give the children those modules gave: tests/converted_rules.json was recorded
//! from the modules (their own test sources, and functions their guards refuse) before they were deleted.
use decomprepair_core::registry::{self, Context};
use decomprepair_core::value::Value;

#[test]
fn each_converted_rule_gives_the_modules_children() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/converted_rules.json");
    let Some(Value::List(cases)) = Value::from_json(&std::fs::read_to_string(path).unwrap()) else { panic!("cases") };
    for case in &cases {
        let text = |k: &str| case.get(k).and_then(Value::as_str).unwrap();
        let name = format!("rule:{}", text("rule"));
        let mut context = Context::new(text("source"), text("function"));
        if let Some(asm) = case.get("asm").and_then(Value::as_str) {
            context = context.with("asm", Value::str(asm));
        }
        let out = registry::run(&name, &context).unwrap_or_else(|_| panic!("{name} is not loaded"));
        let got: Vec<&str> = out.iter().map(|(_, source)| &**source).collect();
        let want: Vec<&str> = case.get("children").and_then(Value::items).unwrap().iter().map(|v| v.as_str().unwrap()).collect();
        assert_eq!(got, want, "{name} on {}", text("source"));
    }
}
