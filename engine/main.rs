//! `decomprepair-rules`: the rule engine alone, to try an engine change or a rule without compiling the library.
//!
//!   decomprepair-rules check FILE.json...   each file's problems, or `ok`; exit 1 when a file has any
//!   decomprepair-rules list                 the rules loaded (the shipped ones and every DECOMP_REPAIR_RULES folder), as JSON
//!   decomprepair-rules run RULE FILE.c --function NAME [--asm FILE] [--header FILE] [--flags FLAGS] [--preprocessing FACTS.json]   one rule's children, as `decomprepair run`
//!                                           prints them; RULE is a loaded rule's id (or rule:<id>), or a rule file
use decomprepair_engine::json::Json;
use decomprepair_engine::rule_files::{self, RuleContext};
use std::path::Path;

fn check(files: &[String]) -> i32 {
    let mut bad = false;
    for file in files {
        let found = rule_files::check_file(Path::new(file));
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

fn run(args: &[String]) -> Result<(), String> {
    let (mut given, mut function, mut asm, mut header, mut flags, mut preprocessing) = (vec![], None, String::new(), None, None, None);
    let read = |path: &str| std::fs::read(path).map(|b| String::from_utf8_lossy(&b).into_owned()).map_err(|e| format!("cannot read {path}: {e}"));
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        let mut value = || it.next().ok_or(format!("{arg} needs a value"));
        match arg.as_str() {
            "--function" => function = Some(value()?),
            "--asm" => asm = read(value()?)?,
            "--header" => header = Some(read(value()?)?),
            "--flags" => flags = Some(value()?.as_str()),
            "--preprocessing" => preprocessing = Some(read(value()?)?),
            other if other.starts_with("--") => return Err(format!("unknown option {other}")),
            _ => given.push(arg),
        }
    }
    let ([rule, file], Some(name)) = (&given[..], function) else { return Err("run needs a RULE, a FILE.c and --function NAME".into()) };
    let source = read(file)?;
    let context = RuleContext { source: &source, name, asm: &asm, header: header.as_deref().unwrap_or("") };
    let children = if rule.ends_with(".json") {
        rule_files::parse_rule(&rule_files::read_text(Path::new(rule))?, rule)?.apply_with_context(&source, name, &asm, header.as_deref(), flags, preprocessing.as_deref())
    } else {
        let id = rule.strip_prefix("rule:").unwrap_or(rule);
        rule_files::run_with_context(&format!("rule:{id}"), &context, header.as_deref(), flags, preprocessing.as_deref()).ok_or(format!("no rule {id} is loaded; `list` shows them"))?
    };
    let child = |(family, source)| Json::Object(vec![("family".into(), Json::Str(family)), ("source".into(), Json::Str(source))]);
    println!("{}", Json::Array(children.into_iter().map(child).collect()).to_string_pretty(2));
    Ok(())
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let code = match args.first().map(String::as_str) {
        Some("check") if args.len() > 1 => check(&args[1..]),
        Some("list") if args.len() == 1 => {
            println!("{}", rule_files::listing(&rule_files::load()).to_string_pretty(2));
            0
        }
        Some("run") => run(&args[1..]).map_or_else(
            |sentence| {
                eprintln!("decomprepair-rules: {sentence}");
                2
            },
            |()| 0,
        ),
        _ => {
            eprintln!("usage: decomprepair-rules check FILE.json... | list | run RULE FILE.c --function NAME [--asm FILE] [--header FILE] [--flags FLAGS] [--preprocessing FACTS.json]");
            2
        }
    };
    std::process::exit(code);
}
