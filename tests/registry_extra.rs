//! The extension point for rule repairs: a provider's repairs appear in `declared()`, sorted with the rest, and run through
//! their own function. (Its own test binary: the provider list is process-wide.)
use decomprepair_core::registry::{self, Context, ParamInfo, Repair, RunError};
use decomprepair_core::value::Value;

fn echo(_: &Repair, ctx: &Context) -> Result<Vec<Value>, RunError> {
    Ok(vec![Value::str(format!("{}!", ctx.get("name").and_then(Value::as_str).unwrap_or("")))])
}

fn provider() -> Vec<Repair> {
    vec![Repair {
        module: "rule:demo".into(),
        families: vec!["demo".into()],
        needs: vec!["source".into(), "name".into()],
        order: 5,
        lanes: vec!["draft".into()],
        archs: vec![],
        directives: false,
        rule: true,
        sdk: false,
        rust_only: false,
        params: Vec::<ParamInfo>::new(),
        custom: Some(echo),
    }]
}

#[test]
fn a_registered_provider_extends_declared() {
    let before = registry::declared().len();
    registry::register_extra(provider);
    let after = registry::declared();
    assert_eq!(after.len(), before + 1);
    let at = after.iter().position(|r| r.module == "rule:demo").unwrap();
    assert!(at < 5, "order 5 sorts among the first repairs, not at {at}");
    assert!(registry::problems(&after[at]).is_empty());
    assert_eq!(registry::run("rule:demo", &Context::new("src", "fn")).unwrap(), vec![("demo".to_string(), "fn!".to_string())]);
}
