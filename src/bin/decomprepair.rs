//! `decomprepair`: the library's command line, the way to call it without Python or a C ABI binding.
//!
//! Reads lines from stdin, each `name<TAB>arg<TAB>arg...` in the library's raw wire format (the arguments the C ABI
//! takes, see docs/INTERFACE.md), and prints one JSON line per input: the result, or `null` when the function answers
//! `ni`, is unknown, or panics. A panic is caught so one bad line never stops the stream.
//!   decomprepair list        the registered repair modules (those with REPAIR_META)
//!   decomprepair rules check FILE.json...   each file's problems, or `ok`; exit 1 when a file has any
//!   decomprepair rules list                 the rules loaded (the shipped ones and every DECOMP_REPAIR_RULES folder), as JSON
//!   decomprepair --version   the crate version
use decomprepair_core::{ffi::wire_to_json, modules, scan_dispatch};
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
        Some(other) => {
            eprintln!("usage: decomprepair [list | rules check FILE... | rules list | --version]   (no argument: read `name<TAB>args...` lines from stdin)\nunknown argument: {other}");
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
