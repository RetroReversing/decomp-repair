//! The call-arity guard's refused children are given to the caller who asks for them by name, and to no one else.
use decomprepair_core::refused_calls::{HOLDERS, NAME};
use decomprepair_core::{registry, service};

/// Every module that holds its own children to the guard is listed, so its refused children can be asked for.
#[test]
fn every_module_that_holds_its_children_is_listed() {
    let mut found = Vec::new();
    for entry in std::fs::read_dir("src/modules").unwrap() {
        let path = entry.unwrap().path();
        let module = path.file_stem().unwrap().to_str().unwrap().to_string();
        if module != "call_slots" && std::fs::read_to_string(&path).unwrap().contains("call_slots::keeps") {
            found.push(module);
        }
    }
    found.sort();
    let mut listed: Vec<String> = HOLDERS.iter().map(|m| m.to_string()).chain(["target_call_arity_repairs".to_string()]).collect();
    listed.sort();
    assert_eq!(found, listed);
    for module in HOLDERS {
        assert!(registry::get(module).is_some(), "{module} is not a declared repair");
    }
}

#[test]
fn a_refused_child_is_answered_only_by_its_own_name() {
    // a rule that takes the second argument away, so the test does not rest on a shipped one
    let rules = std::env::temp_dir().join(format!("refused-calls-{}", std::process::id()));
    std::fs::create_dir_all(&rules).unwrap();
    std::fs::write(rules.join("refused_drop_second.json"), r#"{"schema": 1, "id": "refused_drop_second", "families": ["refused_drop_second"],
      "sites": [{"match": "g\\(1, 2\\);", "replace": "g(1);"}], "children": {"all": "refused_drop_second"}}"#).unwrap();
    std::env::set_var("DECOMP_REPAIR_RULES", &rules);
    assert!(registry::get("rule:refused_drop_second").is_some());
    assert!(registry::get(NAME).is_none() && registry::declared().iter().all(|r| r.module != NAME));
    // `$a1` is set for this call, so `g(1)` is refused: it passes less than the target may.
    let context = r#""context": {"source": "void f(void) {\n    g(1, 2);\n}\n", "name": "f", "arch": "mips",
        "asm": "jal h\nnop\naddiu $a1, $zero, 2\njal g\naddiu $a0, $zero, 1\n"}"#;
    let refused = service::run_json(&format!(r#"{{"module": "{NAME}", {context}}}"#));
    assert!(refused.contains("g(1);"), "{refused}");
    for repair in registry::declared() {
        let answer = service::run_json(&format!(r#"{{"module": "{}", {context}}}"#, repair.module));
        assert!(!answer.contains("g(1);"), "{} offers it: {answer}", repair.module);
    }
    // nothing is held to it on another processor's listing
    let other = service::run_json(&format!(r#"{{"module": "{NAME}", "context": {{"source": "void f(void) {{\n    g(1, 2);\n}}\n", "name": "f", "arch": "ppc", "asm": "bl g\n"}}}}"#));
    assert!(other.contains("\"children\":[]") || other.contains("\"children\": []"), "{other}");
    std::fs::remove_dir_all(&rules).unwrap();
}
