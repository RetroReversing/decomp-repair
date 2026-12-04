//! The `decomprepair` command line: JSON answers for the raw wire format, `null` for what the library cannot answer.
//! Expected values were computed once with the Python original (abs_idiom.negates / abs_idiom.variants) and hard-coded.
use std::io::Write;
use std::process::{Command, Stdio};

fn run(args: &[&str], input: &str) -> (String, bool) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_decomprepair"))
        .args(args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap();
    child.stdin.take().unwrap().write_all(input.as_bytes()).unwrap();
    let out = child.wait_with_output().unwrap();
    (String::from_utf8(out.stdout).unwrap(), out.status.success())
}

#[test]
fn answers_one_json_line_per_input() {
    let src = r"void f(s32 a) {\N    s32 x;\N    x = a - 1;\N    if (x < 0) { x = -x; }\N}\N";
    let input = format!(
        "abs_idiom.negates\tu:/* 1 */ negu $v0, $a0\n\
         abs_idiom.negates\tu:nop\n\
         abs_idiom.variants\tu:{src}\tu:f\tu:/* 1 */ negu $v0, $a0\tu:int abs(int);\n\
         no_such_module.f\tu:x\n\
         abs_idiom.negates\n\
         abs_idiom.negates\tu:nop\n");
    let (out, ok) = run(&[], &input);
    assert!(ok);
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(lines, [
        "true",
        "false",
        r#"[{"t":["abs_idiom","void f(s32 a) {\u000a    s32 x;\u000a    x = abs(a - 1);\u000a}\u000a"]}]"#, // control characters are \uXXXX escaped,
        "null",
        "null", // too few arguments panics inside the module: the stream goes on
        "false",
    ]);
}

#[test]
fn list_and_version() {
    let (out, ok) = run(&["list"], "");
    assert!(ok && out.lines().any(|l| l == "add_assign_operand_order"));
    let (out, ok) = run(&["--version"], "");
    assert!(ok && out.starts_with("decomprepair "));
}
