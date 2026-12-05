//! `propose(source, name, ...)`: one entry point over every `*_repairs` family, as `propose.py` was.
//!
//! Each family's `variants(...)` takes the inputs it asks for by parameter name; a family whose required input the caller
//! did not give is skipped, and the report says which. Answers are normalised to `Proposal { family, module, source }`
//! without duplicates and without the unchanged input. Nothing here compiles or judges: a proposal is a guess to compile
//! with the game's own compiler.
//!
//! The family list is `propose.modules()` as the last Python commit had it (`registry_data::PROPOSE_MODULES`: the `*_repairs`
//! modules, with their `FAMILY` and the signature of `variants`). Families that exist only in Rust (`REPAIR_META`) were never
//! part of it, so they are not run here; use `registry::declared()` and `registry::run` for those.
use crate::registry::{self, call, Context, propose_rows, Kind, RunError};
use crate::value::Value;
use std::collections::HashSet;
use std::time::Instant;

/// Parameters of a Python `variants` that its Rust twin does not take (the Python never read them): not sent. The Rust
/// signature of `compiler_shape_repairs.variants` is `(source, name, arch, header)`; the Python's `flags=()` was unused.
const NOT_SENT: [(&str, &str); 1] = [("compiler_shape_repairs", "flags")];

/// The inputs a family may ask for by parameter name; anything else required makes the family skip.
pub const INPUTS: [&str; 9] = ["source", "name", "header", "arch", "asm", "flags", "callees", "language", "int_bits"];

#[derive(Clone, Debug, PartialEq)]
pub struct Proposal {
    /// the repair's own label (several modules give several)
    pub family: String,
    /// the module that proposed it, e.g. `branch_layout_repairs`
    pub module: String,
    /// the whole C source with the change
    pub source: String,
}

#[derive(Clone, Debug, Default)]
pub struct Timing {
    pub module: String,
    pub ms: f64,
    pub proposals: usize,
    /// why the family didn't run (a missing input, or the library having no answer), empty when it ran
    pub skipped: String,
    /// set when the library had no answer for these arguments (`ni`): the Python twin would have been asked
    pub handed_back: bool,
    pub error: String,
}

#[derive(Clone, Debug, Default)]
pub struct Report {
    pub proposals: Vec<Proposal>,
    pub timings: Vec<Timing>,
}

impl Report {
    pub fn ms(&self) -> f64 {
        self.timings.iter().map(|t| t.ms).sum()
    }
}

/// What the caller can give. `None` is "not given" (a family that needs it is skipped); `header` is `""` when there is none.
#[derive(Clone, Debug, Default)]
pub struct Given {
    pub source: String,
    pub name: String,
    pub header: String,
    pub arch: Option<String>,
    pub asm: Option<String>,
    pub flags: Option<Vec<String>>,
    pub callees: Option<String>,
    pub language: Option<String>,
    pub int_bits: Option<i64>,
}

impl Given {
    pub fn new(source: &str, name: &str) -> Given {
        Given { source: source.into(), name: name.into(), ..Given::default() }
    }

    pub fn value(&self, key: &str) -> Option<Value> {
        let text = |o: &Option<String>| o.as_deref().map(Value::str);
        match key {
            "source" => Some(Value::str(&*self.source)),
            "name" => Some(Value::str(&*self.name)),
            "header" => Some(Value::str(&*self.header)),
            "arch" => text(&self.arch),
            "asm" => text(&self.asm),
            "flags" => self.flags.as_ref().map(|f| Value::strs(f)),
            "callees" => text(&self.callees),
            "language" => text(&self.language),
            "int_bits" => self.int_bits.map(Value::Int),
            _ => None,
        }
    }
}

/// Every family's proposals for function `name` in `source`, with a timing per family. `only` limits the run to those modules.
pub fn propose(given: &Given, only: Option<&[String]>) -> Report {
    propose_excluding(given, only, &HashSet::new())
}

/// A stable 64-bit id of a source text (FNV-1a over its bytes): what a caller keeps to say "I have already tried this one".
pub fn hash64(text: &str) -> u64 {
    let mut hash = 0xcbf29ce484222325u64;
    for byte in text.bytes() {
        hash ^= byte as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

/// `propose`, leaving out every candidate whose `hash64` is in `exclude`: the next round of a search asks for what it has not
/// compiled yet. A proposal equal to the given source is never returned, as before.
pub fn propose_excluding(given: &Given, only: Option<&[String]>, exclude: &HashSet<u64>) -> Report {
    let mut report = Report::default();
    let mut seen: HashSet<String> = HashSet::from([given.source.clone()]);
    for row in propose_rows() {
        if only.is_some_and(|only| !only.iter().any(|m| m == row.module)) {
            continue;
        }
        let mut timing = Timing { module: row.module.into(), ..Timing::default() };
        let Some(params) = row.params else {
            timing.skipped = "no variants()".into();
            report.timings.push(timing);
            continue;
        };
        // everything by name: the given value, else the family's own default, else the family is skipped
        let mut args = vec![];
        let mut missing = None;
        for p in params.iter().filter(|p| p.1 != Kind::Var) {
            let sent = !NOT_SENT.contains(&(row.module, p.0));
            match (given.value(p.0), p.2) {
                (_, _) if !sent => {}
                (Some(value), _) => args.push(value.to_wire()),
                (None, Some(default)) => args.push(default.to_string()),
                (None, None) => {
                    missing = Some(p.0);
                    break;
                }
            }
        }
        if let Some(name) = missing {
            timing.skipped = format!("needs {name}");
            report.timings.push(timing);
            continue;
        }
        let started = Instant::now();
        let answer = call(&format!("{}.variants", row.module), &args);
        timing.ms = started.elapsed().as_secs_f64() * 1000.0;
        let items = match answer {
            Ok(Value::List(items)) => items,
            Ok(Value::Null) => vec![],
            Ok(_) => {
                timing.error = "answer is not a list".into();
                vec![]
            }
            Err(RunError::HandedBack) => {
                timing.skipped = "handed back: the library has no answer for these arguments".into();
                timing.handed_back = true;
                vec![]
            }
            Err(error) => {
                timing.error = error.to_string();
                vec![]
            }
        };
        for item in items {
            let (label, text) = match item.items() {
                Some([label, text]) => (label.as_str().map(String::from).unwrap_or_else(|| label.to_json(None)), text.as_str()),
                _ => (row.family.to_string(), item.as_str()),
            };
            if let Some(text) = text {
                if !exclude.contains(&hash64(text)) && seen.insert(text.to_string()) {
                    report.proposals.push(Proposal { family: label, module: row.module.into(), source: text.to_string() });
                    timing.proposals += 1;
                }
            }
        }
        report.timings.push(timing);
    }
    // `--only` naming a declared module that is not a `propose_rows` family (every Rust-only module, rules): the registry
    // runs it, otherwise the filter above leaves nothing and the report says "0 of 0 families".
    if let Some(only) = only {
        for module in only {
            if propose_rows().iter().any(|r| r.module == module.as_str()) {
                continue;
            }
            let mut timing = Timing { module: module.clone(), ..Timing::default() };
            let ctx = Context::new(&given.source, &given.name)
                .with("header", Value::str(&*given.header))
                .with("arch", given.arch.as_deref().map_or(Value::Null, Value::str))
                .with("asm", given.asm.as_deref().map_or(Value::Null, Value::str))
                .with("flags", Value::strs(given.flags.as_deref().unwrap_or(&[])))
                .with("callees", given.callees.as_deref().map_or(Value::str(""), Value::str));
            let started = Instant::now();
            match registry::run(module, &ctx) {
                Ok(pairs) => {
                    for (family, text) in pairs {
                        if !exclude.contains(&hash64(&text)) && seen.insert(text.clone()) {
                            report.proposals.push(Proposal { family, module: module.clone(), source: text });
                            timing.proposals += 1;
                        }
                    }
                }
                Err(RunError::HandedBack) => {
                    timing.skipped = "handed back: the library has no answer for these arguments".into();
                    timing.handed_back = true;
                }
                Err(RunError::Missing(key)) => timing.skipped = format!("needs {key}"),
                Err(error) => timing.error = error.to_string(),
            }
            timing.ms = started.elapsed().as_secs_f64() * 1000.0;
            report.timings.push(timing);
        }
    }
    report
}

/// The report as the JSON `python -m decomprepair --json` printed (`indent=1`).
pub fn report_json(report: &Report) -> String {
    let proposals = report
        .proposals
        .iter()
        .map(|p| {
            Value::Map(vec![
                ("family".into(), Value::str(&*p.family)),
                ("module".into(), Value::str(&*p.module)),
                ("source".into(), Value::str(&*p.source)),
            ])
        })
        .collect();
    let timings = report
        .timings
        .iter()
        .map(|t| {
            Value::Map(vec![
                ("module".into(), Value::str(&*t.module)),
                ("ms".into(), Value::Float(t.ms)),
                ("proposals".into(), Value::Int(t.proposals as i64)),
                ("skipped".into(), Value::str(&*t.skipped)),
                ("error".into(), Value::str(&*t.error)),
            ])
        })
        .collect();
    Value::Map(vec![
        ("proposals".into(), Value::List(proposals)),
        ("timings".into(), Value::List(timings)),
        ("ms".into(), Value::Float(report.ms())),
    ])
    .to_json(Some(1))
}
