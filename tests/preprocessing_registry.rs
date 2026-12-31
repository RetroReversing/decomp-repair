//! A separate child keeps rule-folder environment changes away from concurrent tests.
use decomprepair_core::registry::{self, Context};
use decomprepair_core::value::Value;

const RULE: &str = r##"{"schema":1,"id":"complete_context_registry_fixture","families":["context_fixture"],"sites":[{"match":"observe\\(selected\\)","replace":"observe(spare)","where":[{"macro_free_context":true}]}],"children":{"all":"context_fixture"}}"##;
const MODULE: &str = "rule:complete_context_registry_fixture";
const FACTS: &str = r##"{"complete":true,"predefines":""}"##;

#[test]
fn preprocessing_context_reaches_rule_dispatch() {
    let dir = std::env::temp_dir().join(format!("decomprepair-context-{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
    std::fs::create_dir(&dir).unwrap();
    std::fs::write(dir.join("fixture.json"), RULE).unwrap();
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "preprocessing_guard_registry_child", "--ignored", "--nocapture", "--test-threads=1"])
        .env("DECOMP_REPAIR_RULES", &dir)
        .output().unwrap();
    assert!(String::from_utf8_lossy(&output.stdout).contains("1 passed"), "the isolated child did not run: {}", String::from_utf8_lossy(&output.stdout));
    assert!(output.status.success(), "{}\n{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr));
    // The public CLI has no complete compiler inventory. Its old run/propose callers stay contained.
    let source = "void f(void) {\n    char *selected, *spare;\n    selected = value;\n    observe(ALIAS);\n    observe(selected);\n}\n";
    let c = dir.join("case.c");
    let h = dir.join("context.h");
    std::fs::write(&c, source).unwrap();
    for (header, flags) in [("", ""), ("#define ALIAS selected\n", ""), ("", "-DALIAS=selected"), ("", "-include unknown.h")] {
        std::fs::write(&h, header).unwrap();
        for mode in ["run", "propose"] {
            let mut command = std::process::Command::new(env!("CARGO_BIN_EXE_decomprepair"));
            command.arg(mode);
            if mode == "run" { command.arg(MODULE); }
            command.arg(&c).args(["--function", "f", "--header"]).arg(&h).args(["--flags", flags]);
            if mode == "propose" { command.args(["--only", MODULE, "--json"]); }
            let output = command.env("DECOMP_REPAIR_RULES", &dir).output().unwrap();
            assert!(output.status.success(), "{mode}: {}", String::from_utf8_lossy(&output.stderr));
            let answer = Value::from_json(&String::from_utf8(output.stdout).unwrap()).unwrap();
            let proposals = if mode == "run" { &answer } else { answer.get("proposals").unwrap() };
            assert!(proposals.items().unwrap().is_empty(), "{mode}: {answer:?}");
        }
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
#[ignore = "isolated child of preprocessing_context_reaches_rule_dispatch"]
fn preprocessing_guard_registry_child() {
    let source = format!("void f(void) {{\n    char *selected, *spare;\n    selected = value;\n    observe(selected);\n}}\n/* {} */\n", "index padding ".repeat(32));
    assert!(decomprepair_core::index::of(&source.chars().collect::<Vec<_>>()).is_some());
    let repair = registry::get(MODULE).expect("the external guard rule is loaded");
    assert!(registry::problems(&repair).is_empty());
    assert_eq!(repair.needs, ["source", "name", "header", "flags", "preprocessing"]);
    let raw = Context::new(&source, "f");
    let run = |ctx: &Context| registry::run(MODULE, ctx).unwrap();
    assert!(run(&raw).is_empty());
    let complete = raw.clone().with("header", Value::str("")).with("flags", Value::strs(&[] as &[&str])).with("preprocessing", Value::str(FACTS));
    assert_eq!(run(&complete).len(), 1);
    assert_eq!(run(&complete)[0].1, source.replace("observe(selected)", "observe(spare)"));
    for (key, value) in [
        ("header", Value::Null), ("flags", Value::Null), ("preprocessing", Value::Null),
        ("preprocessing", Value::str("not JSON")),
        ("preprocessing", Value::Bool(true)),
        ("preprocessing", Value::str(r##"{"complete":false,"predefines":""}"##)),
        ("preprocessing", Value::str(r##"{"complete":true}"##)),
        ("preprocessing", Value::str(r##"{"complete":true,"predefines":"#define observe(x) consume(selected,x)"}"##)),
        ("flags", Value::List(vec![Value::Bool(false)])),
        ("flags", Value::str("")),
        ("flags", Value::strs(&["-D", "ALIAS=selected"])),
        ("flags", Value::strs(&["-include", "unknown.h"])),
        ("flags", Value::strs(&["@unknown.rsp"])),
        ("header", Value::str("#define observe(x) consume(selected,x)\n")),
        ("header", Value::str("#include <unknown.h>\n")),
        ("header", Value::str("#define V volatile\ntypedef V float f32;\n")),
    ] {
        let bad = complete.clone().with(key, value.clone());
        assert!(run(&bad).is_empty(), "{key}={value:?}");
        assert_eq!(run(&complete).len(), 1, "cache after {key}");
        assert!(run(&bad).is_empty(), "cache before {key}");
    }
    assert_eq!(run(&complete.clone().with("flags", Value::strs(&["-O2", "-mips1", "-G", "0"]))).len(), 1);
}
