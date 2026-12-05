//! `decomprepair`: the library's command line, the way to call it without Python or a C ABI binding.
//!
//! Reads lines from stdin, each `name<TAB>arg<TAB>arg...` in the library's raw wire format (the arguments the C ABI
//! takes, see docs/INTERFACE.md), and prints one JSON line per input: the result, or `null` when the function answers
//! `ni`, is unknown, or panics. A panic is caught so one bad line never stops the stream.
//!   decomprepair list        the registered repair modules (those with REPAIR_META)
//!   decomprepair registry    every declared repair as JSON (one object per line); `registry --problems` lists what would stop a caller
//!   decomprepair propose FILE.c --function NAME [--header FILE] [--asm FILE] [--arch A] [--flags "..."] [--only MODULE]
//!                        [--out DIR] [--json] [--timing]   every family's proposals for one function (never compiles)
//!   decomprepair run MODULE FILE.c --function NAME [...]   one declared repair, a JSON list of {family, source}
//!   decomprepair rules check FILE.json...   each file's problems, or `ok`; exit 1 when a file has any
//!   decomprepair rules list                 the rules loaded (the shipped ones and every DECOMP_REPAIR_RULES folder), as JSON
//!   decomprepair --version   the crate version
use decomprepair_core::{ffi::wire_to_json, modules, propose, registry, scan_dispatch};
use std::io::{BufRead, Write};

/// Same dispatch order as the C ABI: a module function (`module.function`), else a `_scan` kernel (plain name).
fn answer(name: &str, args: &[&str]) -> String {
    let prev = modules::fmt::set_raw_utf8(true);
    // why: a malformed argument makes a module's decoder unwrap and panic; that is `null`, not the end of the stream
    let res = std::panic::catch_unwind(|| modules::dispatch(name, args).or_else(|| scan_dispatch::dispatch(name, args)));
    modules::fmt::set_raw_utf8(prev);
    match res {
        Ok(Some(raw)) if raw != "ni" => wire_to_json(&raw).unwrap_or_else(|| "null".into()),
        _ => "null".into(),
    }
}

/// `decomprepair rules check FILE...` and `decomprepair rules list`; returns the exit code.
fn rules_command(args: &[String]) -> i32 {
    use decomprepair_core::rule_files;
    match args.first().map(String::as_str) {
        Some("check") if args.len() > 1 => {
            let mut bad = false;
            for file in &args[1..] {
                let found = rule_files::check_file(std::path::Path::new(file));
                if found.is_empty() {
                    println!("{file}: ok");
                }
                for sentence in &found {
                    println!("{file}: {sentence}");
                }
                bad |= !found.is_empty();
            }
            i32::from(bad)
        }
        Some("list") if args.len() == 1 => {
            println!("{}", rule_files::listing(&rule_files::load()).to_string_pretty(2));
            0
        }
        _ => {
            eprintln!("usage: decomprepair rules check FILE.json...\n       decomprepair rules list   (folders from DECOMP_REPAIR_RULES, separated like PATH)");
            2
        }
    }
}

fn main() {
    match std::env::args().nth(1).as_deref() {
        Some("--version") => return println!("decomprepair {}", env!("CARGO_PKG_VERSION")),
        Some("rules") => {
            let args: Vec<String> = std::env::args().skip(2).collect();
            std::process::exit(rules_command(&args));
        }
        Some("list") => {
            for m in modules::rust_only_repairs() {
                println!("{}", m.module);
            }
            return;
        }
        Some("registry") => return registry_command(std::env::args().skip(2).collect()),
        Some("run") => std::process::exit(run_command(std::env::args().skip(2).collect())),
        Some("propose") => std::process::exit(propose_command(std::env::args().skip(2).collect())),
        Some(other) => {
            eprintln!("usage: decomprepair [list | registry | run MODULE FILE.c --function NAME | propose FILE.c --function NAME | rules check FILE... | rules list | --version]   (no argument: read `name<TAB>args...` lines from stdin)\nunknown argument: {other}");
            std::process::exit(2);
        }
        None => {}
    }
    // quiet the default panic message: the answer for that line is already `null`
    std::panic::set_hook(Box::new(|_| {}));
    let out = std::io::stdout();
    let mut out = std::io::BufWriter::new(out.lock());
    for line in std::io::stdin().lock().lines() {
        let Ok(line) = line else { break };
        let line = line.strip_suffix('\r').unwrap_or(&line);
        if line.is_empty() {
            continue;
        }
        let mut fields = line.split('\t');
        let name = fields.next().unwrap_or("");
        let args: Vec<&str> = fields.collect();
        writeln!(out, "{}", answer(name, &args)).unwrap();
        out.flush().unwrap();
    }
}

fn registry_command(args: Vec<String>) {
    let list = registry::declared();
    if args.iter().any(|a| a == "--problems") {
        for repair in &list {
            for problem in registry::problems(repair) {
                println!("{problem}");
            }
        }
    } else {
        print!("{}", registry::to_json(&list));
    }
}

fn usage_error(message: &str) -> i32 {
    eprintln!("decomprepair propose: {message}\nusage: decomprepair propose FILE.c --function NAME [--header FILE] [--asm FILE] [--arch mips|ppc|x86|arm] [--flags \"...\"] [--only MODULE]... [--out DIR] [--json] [--timing]");
    2
}

struct Options {
    given: propose::Given,
    only: Vec<String>,
    out: Option<String>,
    json: bool,
    timing: bool,
}

/// The options `propose` and `run` share: FILE.c --function NAME [--header F] [--asm F] [--arch A] [--flags "..."] ...
fn parse_options(args: Vec<String>) -> Result<Options, i32> {
    let (mut file, mut function, mut header, mut asm, mut arch, mut flags, mut out) = (None, None, None, None, None, String::new(), None);
    let (mut only, mut json, mut timing) = (vec![], false, false);
    let mut it = args.into_iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--function" => function = it.next(),
            "--header" => header = it.next(),
            "--asm" => asm = it.next(),
            "--arch" => arch = it.next(),
            "--flags" => flags = it.next().unwrap_or_default(),
            "--only" => only.extend(it.next()),
            "--out" => out = it.next(),
            "--json" => json = true,
            "--timing" => timing = true,
            other if other.starts_with("--") => return Err(usage_error(&format!("unknown option {other}"))),
            _ if file.is_none() => file = Some(arg),
            _ => return Err(usage_error("more than one FILE")),
        }
    }
    let (Some(file), Some(function)) = (file, function) else { return Err(usage_error("a FILE and --function are required")) };
    if let Some(a) = &arch {
        if !["mips", "ppc", "x86", "arm"].contains(&a.as_str()) {
            return Err(usage_error(&format!("--arch must be one of mips, ppc, x86, arm (not {a})")));
        }
    }
    let read = |path: &str| -> Result<String, i32> {
        std::fs::read(path).map(|b| String::from_utf8_lossy(&b).into_owned()).map_err(|e| {
            eprintln!("decomprepair: cannot read {path}: {e}");
            2
        })
    };
    let mut given = propose::Given::new(&read(&file)?, &function);
    if let Some(path) = &header {
        given.header = read(path)?;
    }
    if let Some(path) = &asm {
        given.asm = Some(read(path)?);
    }
    given.arch = arch;
    let words: Vec<String> = flags.split_whitespace().map(String::from).collect();
    given.flags = if words.is_empty() { None } else { Some(words) };
    Ok(Options { given, only, out, json, timing })
}

/// `decomprepair run MODULE FILE.c --function NAME ...`: one declared repair with the context from the options (the
/// `registry.run` call): a JSON list of `{"family", "source"}`, or an error line and exit 1 when it cannot run.
fn run_command(mut args: Vec<String>) -> i32 {
    if args.is_empty() {
        return usage_error("run needs a MODULE");
    }
    let module = args.remove(0);
    let options = match parse_options(args) { Ok(o) => o, Err(code) => return code };
    let g = &options.given;
    use decomprepair_core::value::Value;
    let text = |o: &Option<String>| o.as_deref().map_or(Value::Null, Value::str);
    let ctx = registry::Context::new(&g.source, &g.name)
        .with("header", Value::str(&*g.header))
        .with("arch", text(&g.arch))
        .with("asm", text(&g.asm))
        .with("flags", Value::strs(g.flags.as_deref().unwrap_or(&[])))
        .with("callees", Value::str(""));
    std::panic::set_hook(Box::new(|_| {}));
    match registry::run(&module, &ctx) {
        Ok(pairs) => {
            let list = pairs.iter().map(|(f, s)| Value::Map(vec![("family".into(), Value::str(&**f)), ("source".into(), Value::str(&**s))])).collect();
            println!("{}", Value::List(list).to_json(None));
            0
        }
        Err(e) => {
            eprintln!("decomprepair run {module}: {e}");
            1
        }
    }
}

/// `decomprepair propose`: what `python -m decomprepair FILE.c --function NAME` did.
fn propose_command(args: Vec<String>) -> i32 {
    let Options { given, only, out, json, timing } = match parse_options(args) { Ok(o) => o, Err(code) => return code };
    // quiet the default panic message: a family that panics is a handed-back answer
    std::panic::set_hook(Box::new(|_| {}));
    let report = propose::propose(&given, if only.is_empty() { None } else { Some(&only) });
    if json {
        println!("{}", propose::report_json(&report));
        return 0;
    }
    if let Some(folder) = &out {
        if let Err(e) = std::fs::create_dir_all(folder) {
            eprintln!("decomprepair propose: cannot create {folder}: {e}");
            return 2;
        }
        for (index, proposal) in report.proposals.iter().enumerate() {
            let path = std::path::Path::new(folder).join(format!("{index:03}_{}.c", proposal.family));
            if let Err(e) = std::fs::write(&path, &proposal.source) {
                eprintln!("decomprepair propose: cannot write {}: {e}", path.display());
                return 2;
            }
        }
    }
    let ran = report.timings.iter().filter(|t| t.skipped.is_empty()).count();
    println!(
        "{} proposals from {ran} of {} families in {:.1} ms{}",
        report.proposals.len(),
        report.timings.len(),
        report.ms(),
        out.as_ref().map_or(String::new(), |o| format!(", written to {o}"))
    );
    let handed = report.timings.iter().filter(|t| t.handed_back).count();
    if handed > 0 {
        eprintln!("  {handed} families handed back (the library has no answer for these arguments)");
    }
    if timing {
        let mut sorted: Vec<&propose::Timing> = report.timings.iter().collect();
        sorted.sort_by(|a, b| b.ms.partial_cmp(&a.ms).unwrap_or(std::cmp::Ordering::Equal));
        for t in sorted {
            let state = if !t.error.is_empty() { t.error.clone() } else if !t.skipped.is_empty() { t.skipped.clone() } else { format!("{} proposals", t.proposals) };
            println!("  {:8.2} ms  {}: {state}", t.ms, t.module);
        }
    } else {
        for t in report.timings.iter().filter(|t| !t.error.is_empty()) {
            eprintln!("  {} failed: {}", t.module, t.error);
        }
    }
    if report.timings.iter().any(|t| !t.error.is_empty()) { 1 } else { 0 }
}
