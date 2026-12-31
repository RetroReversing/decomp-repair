//! The registry of repairs: what each repair is called, what context it takes, where it runs, and a way to run it.
//!
//! The Python library described every repair with a `REPAIR` dict in its module and `registry.declared()` listed them.
//! Here the same list comes from two places: `registry_data::TABLE` (generated once from the last Python commit, for the
//! repairs ported from Python) and each Rust-only module's `REPAIR_META`. Rule repairs (JSON rules) are not here: a rules
//! implementation hands its repairs over with `register_extra` and `declared()` returns them in the same list.
//!
//! Every field means what it meant in `registry.py`; docs/INTERFACE.md has the summary.
use crate::modules;
use crate::registry_data;
use crate::value::Value;
use std::sync::{Mutex, OnceLock};

/// The context a caller may supply, by the parameter's own name.
pub const CONTEXT: [&str; 11] = ["source", "name", "header", "arch", "asm", "flags", "words", "callees", "tables", "rows", "preprocessing"];
/// Context an older caller may not have: left out, the parameter's default is used.
pub const OPTIONAL: [&str; 4] = ["words", "callees", "tables", "rows"];
pub const LANES: [&str; 3] = ["draft", "beam", "local"];
pub const DEFAULT_ORDER: i64 = 1000;
/// The prefix of a rule repair's module name.
pub const RULE_PREFIX: &str = "rule:";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// positional or positional-or-keyword
    Pos,
    /// keyword-only
    Kw,
    /// `*args` / `**kwargs`
    Var,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Kind::Pos => "pos",
            Kind::Kw => "kw",
            Kind::Var => "var",
        }
    }
}

/// One parameter of a repair's `variants`: name, kind, and its default in the wire encoding (`None`: required).
#[derive(Clone, Copy, Debug)]
pub struct Param(pub &'static str, pub Kind, pub Option<&'static str>);

/// A row of the generated table.
pub struct Row {
    pub module: &'static str,
    pub families: &'static [&'static str],
    pub needs: &'static [&'static str],
    pub order: i64,
    pub lanes: &'static [&'static str],
    pub archs: &'static [&'static str],
    pub directives: bool,
    pub sdk: bool,
    pub params: &'static [Param],
}

/// A `*_repairs` module as `propose.modules()` listed it; `params` is `None` when it has no `variants`.
pub struct ProposeRow {
    pub module: &'static str,
    pub family: &'static str,
    pub params: Option<&'static [Param]>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ParamInfo {
    pub name: String,
    pub kind: Kind,
    pub default: Option<String>,
}

impl From<&Param> for ParamInfo {
    fn from(p: &Param) -> ParamInfo {
        ParamInfo { name: p.0.to_string(), kind: p.1, default: p.2.map(String::from) }
    }
}

/// What a custom (rule) repair does instead of calling `module.variants`: its children, plain sources or `(family, source)`.
pub type CustomRun = fn(&Repair, &Context) -> Result<Vec<Value>, RunError>;

#[derive(Clone)]
pub struct Repair {
    pub module: String,
    pub families: Vec<String>,
    pub needs: Vec<String>,
    pub order: i64,
    pub lanes: Vec<String>,
    pub archs: Vec<String>,
    pub directives: bool,
    /// a declarative rule, not a module of this library
    pub rule: bool,
    /// useful on imported SDK source as well as ordinary drafts
    pub sdk: bool,
    /// implemented only in Rust (declared by `REPAIR_META`), with no Python twin ever
    pub rust_only: bool,
    /// the signature of `variants`, in the order `module.variants` takes its arguments
    pub params: Vec<ParamInfo>,
    /// how to run a repair that is not a module (rules); `None` for modules
    pub custom: Option<CustomRun>,
}

impl Repair {
    pub fn runs_in(&self, lane: &str, arch: Option<&str>) -> bool {
        self.lanes.iter().any(|l| l == lane) && (self.archs.is_empty() || arch.map_or(true, |a| self.archs.iter().any(|x| x == a)))
    }

    /// The label a plain source gets: the first family, else the module.
    pub fn family(&self) -> &str {
        self.families.first().map_or(&self.module, |f| f.as_str())
    }

    /// The wire name `modules::dispatch` is called by.
    pub fn function_name(&self) -> String {
        format!("{}.variants", self.module)
    }
}

fn strings(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| s.to_string()).collect()
}

fn from_row(row: &Row) -> Repair {
    Repair {
        module: row.module.into(),
        families: strings(row.families),
        needs: strings(row.needs),
        order: row.order,
        lanes: strings(row.lanes),
        archs: strings(row.archs),
        directives: row.directives,
        rule: false,
        sdk: row.sdk,
        rust_only: false,
        params: row.params.iter().map(ParamInfo::from).collect(),
        custom: None,
    }
}

/// A Rust-only module's `variants` takes its `needs` in that order; a need the caller lacks is `""` for the texts and `[]`
/// for the rest (`_rust_core._make_rust_only_variants`'s stand-ins).
fn from_meta(meta: &modules::RustRepairMeta) -> Repair {
    let params = meta
        .needs
        .iter()
        .map(|key| {
            let default = match *key {
                "source" | "name" => None,
                "header" | "arch" | "asm" | "callees" => Some("u:".to_string()),
                _ => Some("[]".to_string()),
            };
            ParamInfo { name: key.to_string(), kind: Kind::Pos, default }
        })
        .collect();
    Repair {
        module: meta.module.into(),
        families: strings(meta.families),
        needs: strings(meta.needs),
        order: meta.order as i64,
        lanes: strings(meta.lanes),
        archs: strings(meta.archs),
        directives: meta.directives,
        rule: false,
        sdk: meta.sdk,
        rust_only: true,
        params,
        custom: None,
    }
}

/// Where `flags` sits among the parameters of `<module>.variants` (the positions a caller sends its arguments in), if it has one.
pub fn flags_position(module: &str) -> Option<usize> {
    if let Some(r) = base().iter().find(|r| r.module == module) {
        return r.params.iter().position(|p| p.name == "flags");
    }
    let row = propose_rows().iter().find(|r| r.module == module)?;
    row.params?.iter().position(|p| p.0 == "flags")
}

fn sort(list: &mut [Repair]) {
    list.sort_by(|a, b| (a.order, &a.module).cmp(&(b.order, &b.module)));
}

fn base() -> &'static [Repair] {
    static BASE: OnceLock<Vec<Repair>> = OnceLock::new();
    BASE.get_or_init(|| {
        let mut found: Vec<Repair> = registry_data::TABLE.iter().map(from_row).collect();
        let seen: Vec<String> = found.iter().map(|r| r.module.clone()).collect();
        for meta in modules::rust_only_repairs() {
            if !seen.iter().any(|m| m == meta.module) {
                found.push(from_meta(meta));
            }
        }
        sort(&mut found);
        found
    })
}

/// Extension point for repairs declared elsewhere (the JSON rules): `provider` is called by every `declared()` and returns
/// the repairs to append (so a rule file added on disk shows up on the next call). Set `rule: true` and `custom` on them.
pub fn register_extra(provider: fn() -> Vec<Repair>) {
    EXTRA.lock().unwrap().push(provider);
}

static EXTRA: Mutex<Vec<fn() -> Vec<Repair>>> = Mutex::new(Vec::new());

/// Every declared repair, lowest `order` first, then by module name.
pub fn declared() -> Vec<Repair> {
    let mut all: Vec<Repair> = base().to_vec();
    // the JSON rules on disk are repairs too (`rule:<id>`), found afresh on each call so a rule file added meanwhile shows up
    all.extend(crate::rule_registry::repairs());
    let providers: Vec<fn() -> Vec<Repair>> = EXTRA.lock().unwrap().clone();
    for provider in providers {
        all.extend(provider());
    }
    sort(&mut all);
    all
}

/// The declared repair of `module`.
pub fn get(module: &str) -> Option<Repair> {
    // A module of the built-in table is found without rebuilding `declared()` (which re-reads the rule files and re-sorts every
    // repair): a pass over one function asks for hundreds of them, and each lookup cost about a millisecond.
    if !module.starts_with(RULE_PREFIX) {
        if let Some(found) = base().iter().find(|r| r.module == module) {
            return Some(found.clone());
        }
    } else if let Some(found) = crate::rule_registry::repair(module) {
        return Some(found); // likewise: the draft pass runs thousands of rules by name, one after the other
    }
    declared().into_iter().find(|r| r.module == module)
}

/// What would stop a caller from running `repair`: sentences, empty when it is fine.
pub fn problems(repair: &Repair) -> Vec<String> {
    let m = &repair.module;
    let mut out = vec![];
    let unknown: Vec<&String> = repair.needs.iter().filter(|k| !CONTEXT.contains(&k.as_str())).collect();
    if repair.rule {
        if !m.starts_with(RULE_PREFIX) || repair.families.is_empty() {
            out.push(format!("{m}: a rule needs an id and families"));
        }
        if repair.needs.len() < 2 || repair.needs[..2] != ["source", "name"] || !unknown.is_empty() {
            out.push(format!("{m}: needs {:?} are not context a caller supplies (one of {CONTEXT:?})", repair.needs));
        }
        return out;
    }
    if repair.families.is_empty() || repair.families.iter().any(|s| s.is_empty()) {
        out.push(format!("{m}: \"families\" must list the family names the children are labelled with"));
    }
    if !unknown.is_empty() {
        out.push(format!("{m}: needs {unknown:?} are not context a caller supplies (one of {CONTEXT:?})"));
    }
    let has = |key: &str| repair.needs.iter().any(|k| k == key);
    if !has("source") || !has("name") {
        out.push(format!("{m}: needs must include \"source\" and \"name\""));
    }
    if !repair.rust_only {
        for key in &repair.needs {
            if CONTEXT.contains(&key.as_str()) && !repair.params.iter().any(|p| &p.name == key) {
                out.push(format!("{m}: variants has no parameter \"{key}\" that \"needs\" names"));
            }
        }
        for key in &repair.needs {
            if OPTIONAL.contains(&key.as_str()) {
                if let Some(p) = repair.params.iter().find(|p| &p.name == key) {
                    if p.default.is_none() {
                        out.push(format!("{m}: \"{key}\" is optional context (an older caller has none): give it a default"));
                    }
                }
            }
        }
        for p in &repair.params {
            if p.default.is_none() && p.kind != Kind::Var && !has(&p.name) {
                out.push(format!("{m}: variants needs \"{}\" but \"needs\" does not list it", p.name));
            }
        }
    }
    let bad: Vec<&str> = if repair.lanes.is_empty() {
        vec!["(none)"]
    } else {
        repair.lanes.iter().map(|l| l.as_str()).filter(|l| !LANES.contains(l)).collect()
    };
    if !bad.is_empty() {
        out.push(format!("{m}: lanes {bad:?} are not among {LANES:?}"));
    }
    out
}

// ---- context and running ---------------------------------------------------------------------------------------------

/// The context a caller hands a repair: `source` and `name` always, and what else it can give, by key (see `CONTEXT`).
/// A key present with `Value::Null` is "none"; a key left out is absent, and a repair that needs it (and it is not
/// `OPTIONAL`, so it has no stand-in) cannot run.
#[derive(Clone, Debug, Default)]
pub struct Context(Vec<(String, Value)>, Vec<std::sync::OnceLock<String>>);

impl Context {
    pub fn new(source: &str, name: &str) -> Context {
        Context::default().with("source", Value::str(source)).with("name", Value::str(name))
    }
    pub fn with(mut self, key: &str, value: Value) -> Context {
        self.set(key, value);
        self
    }
    pub fn set(&mut self, key: &str, value: Value) {
        match self.0.iter().position(|(k, _)| k == key) {
            Some(at) => {
                self.0[at].1 = value;
                self.1[at] = std::sync::OnceLock::new();
            }
            None => {
                self.0.push((key.to_string(), value));
                self.1.push(std::sync::OnceLock::new());
            }
        }
    }
    /// `key`'s value in the wire format the modules read, encoded once: a batch's repairs over one function share one context,
    /// and encoding the same source and header for each of them was a large part of a pass.
    pub fn wire(&self, key: &str) -> Option<String> {
        let at = self.0.iter().position(|(k, _)| k == key)?;
        Some(self.1[at].get_or_init(|| self.0[at].1.to_wire()).clone())
    }
    pub fn get(&self, key: &str) -> Option<&Value> {
        self.0.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum RunError {
    /// not a declared repair
    Unknown(String),
    /// context the repair needs that the caller did not give (and that has no default)
    Missing(String),
    /// the library has no answer for these arguments (`ni`, an unknown function, a panic)
    HandedBack,
    /// an answer that is not in the wire format
    Malformed(String),
}

impl std::fmt::Display for RunError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RunError::Unknown(m) => write!(f, "{m} is not a declared repair"),
            RunError::Missing(k) => write!(f, "needs {k}"),
            RunError::HandedBack => write!(f, "no answer from the library for these arguments (ni)"),
            RunError::Malformed(raw) => write!(f, "answer not in the wire format: {raw}"),
        }
    }
}

/// The wire arguments of `module.variants` out of `ctx`: every parameter in signature order (keyword-only ones included).
/// A need comes from the context (an OPTIONAL one the caller lacks: its default), anything else is its default.
pub fn arguments(repair: &Repair, ctx: &Context) -> Result<Vec<String>, RunError> {
    let mut out = vec![];
    for p in repair.params.iter().filter(|p| p.kind != Kind::Var) {
        let needed = repair.needs.iter().any(|k| *k == p.name);
        let given = if needed { ctx.wire(&p.name) } else { None };
        match (given, &p.default) {
            (Some(wire), _) => out.push(wire),
            (None, Some(default)) => out.push(default.clone()),
            (None, None) => return Err(RunError::Missing(p.name.clone())),
        }
    }
    Ok(out)
}

/// Call `name` with wire `args` the way the C ABI does (raw text mode, a panic is no answer) and read the answer.
pub fn call(name: &str, args: &[String]) -> Result<Value, RunError> {
    let refs: Vec<&str> = args.iter().map(|a| a.as_str()).collect();
    let prev = modules::fmt::set_raw_utf8(true);
    let run = || std::panic::catch_unwind(|| modules::same_values::filter(name, &refs, modules::dispatch(name, &refs)));
    let res = if name.ends_with(".variants") { crate::pyre::within(crate::pyre::MODULE_ALLOWANCE, run) } else { Some(run()) };
    modules::fmt::set_raw_utf8(prev);
    let Some(res) = res else { return Ok(Value::List(vec![])) };
    match res {
        Ok(Some(raw)) if raw != "ni" => Value::parse_wire(&raw).ok_or_else(|| RunError::Malformed(raw.chars().take(80).collect())),
        _ => Err(RunError::HandedBack),
    }
}

/// `[(family, source)]` of a repair's answer: a plain source is labelled with the first family.
pub fn pairs(repair: &Repair, answer: &[Value]) -> Vec<(String, String)> {
    let family = repair.family();
    let mut out = vec![];
    for item in answer {
        match item {
            Value::Str(text) => out.push((family.to_string(), text.clone())),
            other => {
                if let Some([Value::Str(label), Value::Str(text)]) = other.items() {
                    out.push((label.clone(), text.clone()));
                }
            }
        }
    }
    out
}

/// The children of `repair` for `ctx` (keys it does not need are ignored): `[(family, source)]`.
pub fn run_repair(repair: &Repair, ctx: &Context) -> Result<Vec<(String, String)>, RunError> {
    if repair.lanes.iter().all(|l| !LANES.contains(&l.as_str())) {
        return Ok(vec![]);
    }
    if repair.rule {
        return answer(repair, ctx);
    }
    // a module that runs out proposes nothing: what it had built rests on searches it could not finish
    crate::pyre::within(crate::pyre::MODULE_ALLOWANCE, || answer(repair, ctx)).unwrap_or(Ok(vec![]))
}

fn answer(repair: &Repair, ctx: &Context) -> Result<Vec<(String, String)>, RunError> {
    let answer = match repair.custom {
        Some(custom) => custom(repair, ctx)?,
        None => {
            let args = arguments(repair, ctx)?;
            match call(&repair.function_name(), &args)? {
                Value::List(items) => items,
                Value::Null => vec![],
                _ => return Err(RunError::Malformed(repair.module.clone())),
            }
        }
    };
    Ok(pairs(repair, &answer))
}

/// `run_repair` of the declared repair `module`.
pub fn run(module: &str, ctx: &Context) -> Result<Vec<(String, String)>, RunError> {
    let repair = get(module).ok_or_else(|| RunError::Unknown(module.to_string()))?;
    run_repair(&repair, ctx)
}

// ---- the list as data ------------------------------------------------------------------------------------------------

/// One repair as the JSON the command line prints and `tests/golden/registry.json` holds (fixed key order).
pub fn to_value(r: &Repair) -> Value {
    let params = r
        .params
        .iter()
        .map(|p| {
            Value::Map(vec![
                ("name".into(), Value::str(&*p.name)),
                ("kind".into(), Value::str(p.kind.name())),
                ("default".into(), p.default.as_deref().map_or(Value::Null, Value::str)),
            ])
        })
        .collect();
    Value::Map(vec![
        ("module".into(), Value::str(&*r.module)),
        ("families".into(), Value::strs(&r.families)),
        ("needs".into(), Value::strs(&r.needs)),
        ("order".into(), Value::Int(r.order)),
        ("lanes".into(), Value::strs(&r.lanes)),
        ("archs".into(), Value::strs(&r.archs)),
        ("directives".into(), Value::Bool(r.directives)),
        ("sdk".into(), Value::Bool(r.sdk)),
        ("rule".into(), Value::Bool(r.rule)),
        ("rust_only".into(), Value::Bool(r.rust_only)),
        ("params".into(), Value::List(params)),
    ])
}

/// The whole list: `[` one compact JSON object per line `]`.
pub fn to_json(list: &[Repair]) -> String {
    let lines: Vec<String> = list.iter().map(|r| to_value(r).to_json(None)).collect();
    format!("[\n{}\n]\n", lines.join(",\n"))
}

/// `__registry__.all`: every repair as the wire tuple
/// `(module, [families], [needs], order, [lanes], [archs], directives, sdk, rust_only, rule, [(name, kind, default|none)])`
/// where `default` is the argument's wire encoding as text. A caller calls `<module>.variants` with every non-`var`
/// parameter in that order (the context's value for a need, else the default).
pub fn encode_all() -> String {
    use crate::modules::fmt::{b, i, list, s, tuple};
    let text = |x: &str| s(&x.chars().collect::<Vec<_>>());
    let strs = |v: &Vec<String>| list(v, |x| text(x));
    list(&declared(), |r| {
        tuple(&[
            text(&r.module),
            strs(&r.families),
            strs(&r.needs),
            i(r.order),
            strs(&r.lanes),
            strs(&r.archs),
            b(r.directives),
            b(r.sdk),
            b(r.rust_only),
            b(r.rule),
            list(&r.params, |p| tuple(&[text(&p.name), text(p.kind.name()), p.default.as_deref().map_or("none".into(), text)])),
        ])
    })
}

pub fn propose_rows() -> &'static [ProposeRow] {
    registry_data::PROPOSE_MODULES
}
