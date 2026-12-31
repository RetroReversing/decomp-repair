//! The children the call-arity guard refused (`modules::call_slots`), for a caller that judges them.
//!
//! A repair that takes an argument away is held to what the target's listing may pass each callee, since a child one
//! instruction closer that calls its callee wrongly was saved as a function's best. The listing cannot always show that a
//! register is no argument, so a few refused children are the function's exact C. `run_json` answers the name `NAME`
//! with them: it is not a declared repair, so no pass, search or older caller ever runs it, and nothing else returns them.
//! The caller keeps one only when it is byte-exact: not as a best, a near match, repair evidence or a search root.
use crate::modules::{self, call_slots};
use crate::registry::{self, Context};
use crate::value::Value;
use std::collections::HashSet;

pub const NAME: &str = "call_slots.refused";

/// The repairs whose modules hold their own children to `call_slots::keeps` (the rules are all held to it by the engine).
pub const HOLDERS: [&str; 13] = [
    "call_arity_from_registers",
    "callee_arity_trim",
    "callee_takes_no_argument",
    "captured_call_arity",
    "field_copy_reread",
    "indirect_call_argument_fit",
    "indirect_call_arity",
    "leading_float_call_arg_drop",
    "repeated_index_argument",
    "sibling_call_arity_normalize",
    "stray_global_call_argument",
    "stray_local_call_argument",
    "trailing_argument_and_feeder_drop",
];
/// The one holder that is no declared repair: a caller reaches it by the dispatcher.
const DISPATCHED: &str = "target_call_arity";

fn text<'a>(ctx: &'a Context, key: &str) -> &'a str {
    ctx.get(key).and_then(Value::as_str).unwrap_or("")
}

/// `(family, source)` of every child refused for `ctx`, the modules' before the rules', each source once. One level
/// deep: the children are made from `source` only.
pub fn children(ctx: &Context) -> Vec<(String, String)> {
    let (source, name, asm, arch) = (text(ctx, "source"), text(ctx, "name"), text(ctx, "asm"), ctx.get("arch").and_then(Value::as_str));
    let mut out = Vec::new();
    let mut seen: HashSet<Vec<char>> = HashSet::from([source.chars().collect()]);
    if !asm.contains('$') {
        return out; // (the guard refuses nothing on another processor's listing)
    }
    let mut add = |family: &str, work: &dyn Fn()| {
        // a repair that fails on this function offers nothing; the others still do
        let (_, refused) = call_slots::refused_by(|| std::panic::catch_unwind(std::panic::AssertUnwindSafe(work)));
        for child in refused {
            if seen.insert(child.clone()) {
                out.push((family.to_string(), child.into_iter().collect()));
            }
        }
    };
    add(DISPATCHED, &|| {
        let c = |t: &str| t.chars().collect::<Vec<char>>();
        modules::target_call_arity_repairs::held_variants(&c(source), &c(name), &c(asm));
    });
    for repair in registry::declared() {
        if (repair.rule && (arch.is_none() || repair.archs.is_empty() || repair.archs.iter().any(|a| Some(a.as_str()) == arch))) || HOLDERS.contains(&repair.module.as_str()) {
            add(repair.family(), &|| {
                let _ = registry::run_repair(&repair, ctx);
            });
        }
    }
    out
}
