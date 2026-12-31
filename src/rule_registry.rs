//! The JSON rules as registry entries: `registry::declared()` lists every valid rule beside the library's modules (module
//! `rule:<id>`), and `registry::run` applies one the way it applies a module's `variants`. The rules themselves (reading,
//! validating, loading, applying) are in `rule_files.rs`; this only presents them to the registry.
use crate::registry::{Context, Repair, RunError};
use crate::rule_files::{self, RuleContext, RuleRepair};
use crate::value::Value;

fn text<'a>(ctx: &'a Context, key: &str) -> &'a str {
    match ctx.get(key) {
        Some(Value::Str(s)) => s.as_str(),
        _ => "",
    }
}

/// What a rule repair does when the registry runs it: its children as `(family, source)` pairs. A rule reads `source`
/// and `name`, and `asm` and `header` when it has them (an absent one is empty, as the Python registry passed it).
fn run(repair: &Repair, ctx: &Context) -> Result<Vec<Value>, RunError> {
    let rule = RuleContext { source: text(ctx, "source"), name: text(ctx, "name"), asm: text(ctx, "asm"), header: text(ctx, "header") };
    // A missing/wrongly typed fact is unknown, never an explicitly empty preprocessing context.
    // Registry flags are argv strings; validating every item prevents dropping an unrecognised input.
    let flags = match ctx.get("flags") {
        Some(Value::List(items)) => items.iter().map(Value::as_str).collect::<Option<Vec<_>>>().map(|items| items.join(" ")),
        _ => None,
    };
    let fact = |key| ctx.get(key).and_then(Value::as_str);
    let children = rule_files::run_with_context(&repair.module, &rule, fact("header"), flags.as_deref(), fact("preprocessing"))
        .ok_or_else(|| RunError::Unknown(repair.module.clone()))?;
    Ok(children.into_iter().map(|(family, source)| Value::Tuple(vec![Value::str(family), Value::str(source)])).collect())
}

fn entry(rule: RuleRepair) -> Repair {
    Repair {
        module: rule.module,
        families: rule.families,
        needs: rule.needs,
        order: rule.order.clamp(i64::MIN as i128, i64::MAX as i128) as i64,
        lanes: rule.lanes,
        archs: rule.archs,
        directives: false,
        rule: true,
        sdk: false,
        rust_only: false,
        params: vec![],
        custom: Some(run),
    }
}

/// The repairs of every rule now on disk (the shipped ones and every `DECOMP_REPAIR_RULES` folder).
pub fn repairs() -> Vec<Repair> {
    rule_files::repairs().into_iter().map(entry).collect()
}

/// The repair of the rule `module` names (`rule:<id>`), without listing the others.
pub fn repair(module: &str) -> Option<Repair> {
    rule_files::repair(module).map(entry)
}
