//! `decomprepair propose` against `propose.propose(...)` of the last Python commit. Each tests/golden/propose/*.json holds the
//! inputs of one call and the proposals the Python returned (family, module, source, in order), recorded once by a script
//! outside this repository on inputs the module generators produce. The binary's `--json` answer must list the same proposals.
use decomprepair_core::value::Value;
use std::process::Command;

fn cases() -> Vec<std::path::PathBuf> {
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden/propose");
    let mut files: Vec<_> = std::fs::read_dir(folder).unwrap().map(|e| e.unwrap().path()).filter(|p| p.extension().map_or(false, |x| x == "json")).collect();
    files.sort();
    files
}

fn text<'a>(case: &'a Value, key: &str) -> Option<&'a str> {
    case.get(key).and_then(Value::as_str)
}

#[test]
fn proposals_equal_the_pythons_in_content_and_order() {
    let files = cases();
    assert!(files.len() >= 20, "{} cases", files.len());
    let scratch = std::env::temp_dir().join(format!("decomprepair-propose-{}", std::process::id()));
    std::fs::create_dir_all(&scratch).unwrap();
    let mut proposals = 0usize;
    for file in &files {
        let case = Value::from_json(&std::fs::read_to_string(file).unwrap()).unwrap_or_else(|| panic!("{} is not JSON", file.display()));
        let stem = file.file_stem().unwrap().to_str().unwrap();
        let source = scratch.join(format!("{stem}.c"));
        std::fs::write(&source, text(&case, "source").unwrap()).unwrap();
        let mut command = Command::new(env!("CARGO_BIN_EXE_decomprepair"));
        command.arg("propose").arg(&source).args(["--function", text(&case, "function").unwrap(), "--json"]);
        if let Some(header) = text(&case, "header").filter(|h| !h.is_empty()) {
            let path = scratch.join(format!("{stem}.h"));
            std::fs::write(&path, header).unwrap();
            command.arg("--header").arg(path);
        }
        if let Some(asm) = text(&case, "asm") {
            let path = scratch.join(format!("{stem}.s"));
            std::fs::write(&path, asm).unwrap();
            command.arg("--asm").arg(path);
        }
        if let Some(arch) = text(&case, "arch") {
            command.args(["--arch", arch]);
        }
        if let Some(flags) = case.get("flags").and_then(Value::items) {
            let words: Vec<&str> = flags.iter().filter_map(Value::as_str).collect();
            command.args(["--flags", &words.join(" ")]);
        }
        let out = command.output().unwrap();
        assert!(out.status.success(), "{stem}: {}", String::from_utf8_lossy(&out.stderr));
        let report = Value::from_json(&String::from_utf8(out.stdout).unwrap()).unwrap_or_else(|| panic!("{stem}: output is not JSON"));
        let got = report.get("proposals").and_then(Value::items).expect("proposals");
        let want = case.get("expected").and_then(Value::items).unwrap();
        assert_eq!(got.len(), want.len(), "{stem}: number of proposals");
        for (i, (g, w)) in got.iter().zip(want).enumerate() {
            assert_eq!(g, w, "{stem}: proposal {i}");
        }
        let handed = report.get("timings").and_then(Value::items).unwrap().iter().filter(|t| text(t, "skipped").map_or(false, |s| s.starts_with("handed back"))).count();
        assert_eq!(handed, 0, "{stem}: a family handed back, so the comparison is not exact");
        proposals += got.len();
    }
    assert!(proposals >= 100, "{proposals} proposals compared");
    let _ = std::fs::remove_dir_all(scratch);
}

#[test]
fn skipped_families_say_what_they_need() {
    let scratch = std::env::temp_dir().join(format!("decomprepair-skip-{}", std::process::id()));
    std::fs::create_dir_all(&scratch).unwrap();
    let source = scratch.join("a.c");
    std::fs::write(&source, "void f(void) {\n    int x;\n    x = 1;\n}\n").unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_decomprepair")).arg("propose").arg(&source).args(["--function", "f", "--json"]).output().unwrap();
    let report = Value::from_json(&String::from_utf8(out.stdout).unwrap()).unwrap();
    let timings = report.get("timings").and_then(Value::items).unwrap();
    assert_eq!(timings.len(), 372);
    let reasons: Vec<&str> = timings.iter().filter_map(|t| text(t, "skipped")).filter(|s| !s.is_empty()).collect();
    assert!(reasons.contains(&"no variants()") && reasons.iter().any(|r| r.starts_with("needs ")), "{reasons:?}");
    // the plain-text report
    let out = Command::new(env!("CARGO_BIN_EXE_decomprepair")).arg("propose").arg(&source).args(["--function", "f"]).output().unwrap();
    assert!(String::from_utf8_lossy(&out.stdout).contains(" proposals from "));
    let _ = std::fs::remove_dir_all(scratch);
}

/// `--only` names a declared repair that is not one of the old Python families (rules, Rust-only modules): it runs through
/// the registry instead of leaving "0 of 0 families".
#[test]
fn only_runs_a_declared_repair_that_has_no_propose_family() {
    let scratch = std::env::temp_dir().join(format!("decomprepair-only-{}", std::process::id()));
    std::fs::create_dir_all(&scratch).unwrap();
    let source = scratch.join("f.c");
    let asm = scratch.join("f.s");
    std::fs::write(&source, "void f(void *arg0) {\n    s32 var_v0;\n\n    var_v0 = (s32) (M2C_FIELD(arg0, f32 *, 4) - M2C_FIELD(arg0, f32 *, 8));\n    if (var_v0 < 0) {\n        var_v0 = -var_v0;\n    }\n}\n").unwrap();
    std::fs::write(&asm, "glabel f\n/* 0 80001000 04420001 */  bltzl      $v0, .L80001008\n/* 4 80001004 00021023 */  negu       $v0, $v0\n.L80001008:\n/* 8 80001008 03E00008 */  jr         $ra\nendlabel f\n").unwrap();
    let run = |module: &str| {
        let out = Command::new(env!("CARGO_BIN_EXE_decomprepair"))
            .arg("propose").arg(&source).args(["--function", "f", "--json", "--asm"]).arg(&asm).args(["--only", module]).output().unwrap();
        (String::from_utf8(out.stdout).unwrap(), out.status.success())
    };
    let (json, _) = run("rule:abs_idiom");
    let report = Value::from_json(&json).expect("JSON");
    let proposals = report.get("proposals").and_then(Value::items).expect("proposals");
    assert!(!proposals.is_empty(), "{json}");
    assert!(json.contains("abs("), "{json}");
    let (json, _) = run("no_such_module");
    assert!(json.contains("not a declared repair"), "{json}");
}

/// A forwarded first argument is read off MIPS's registers: on another processor it would be a guess that changes the call.
#[test]
fn a_first_argument_is_forwarded_only_where_the_target_can_show_it() {
    let source = std::env::temp_dir().join(format!("decomprepair-passthrough-{}.c", std::process::id()));
    std::fs::write(&source, "void set(s8);\nvoid f(void *self) {\n    set(0);\n    g(self);\n}\n").unwrap();
    let count = |arch: &str| {
        let out = Command::new(env!("CARGO_BIN_EXE_decomprepair"))
            .arg("propose").arg(&source).args(["--function", "f", "--json", "--arch", arch, "--only", "passthrough_argument_repairs"]).output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        let report = Value::from_json(&String::from_utf8(out.stdout).unwrap()).unwrap();
        report.get("proposals").and_then(Value::items).unwrap().len()
    };
    assert_eq!((count("mips"), count("arm")), (1, 0));
    let _ = std::fs::remove_file(&source);
}
