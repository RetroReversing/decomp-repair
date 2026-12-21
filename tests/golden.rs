//! The Rust twins against the answers the Python gave, recorded before the Python was removed (tests/golden/).
//!
//! A corpus line is `<expected answer>TAB<input line>`. The input line goes to the same runner binary the differential scripts
//! used (`moddiff` for the module functions, `diff` for the scan kernels, `redif` for the regex engine) and the runner's answer
//! must equal the expected one. `ni` as an expected answer is a case where the Python raised: the Rust must hand it back too.
//! To regenerate the corpus, check out the commit before the Python was removed and run the scripts with GOLDEN_OUT set
//! (see tests/golden/README.md).
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

fn corpus(group: &str) -> Vec<PathBuf> {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join("golden").join(group);
    let mut files: Vec<PathBuf> = std::fs::read_dir(&folder)
        .unwrap_or_else(|e| panic!("no golden corpus at {}: {e}", folder.display()))
        .filter_map(|entry| entry.ok().map(|e| e.path()))
        .filter(|p| p.extension().map_or(false, |x| x == "tsv"))
        .collect();
    files.sort();
    assert!(!files.is_empty(), "empty golden corpus at {}", folder.display());
    files
}

/// The ids of the shipped rules as the corpus writes a list's items. An expected answer that lists them has `{shipped rules}`
/// there: adding a file to `rules/` changes no recorded line.
fn shipped_rules() -> String {
    let loaded = decomprepair_core::rule_files::load_files(&decomprepair_core::rule_files::bundled());
    let hex = |id: &str| id.chars().map(|c| format!("{:x}", c as u32)).collect::<Vec<_>>().join(".");
    loaded.rules.iter().map(|r| format!("s:{}", hex(&r.id))).collect::<Vec<_>>().join(",")
}

/// Run `runner` over every corpus file of `group`; returns (cases checked, mismatches as messages).
fn replay(runner: &str, group: &str) -> (usize, Vec<String>) {
    let (mut checked, mut wrong) = (0usize, vec![]);
    let shipped = shipped_rules();
    for file in corpus(group) {
        let text = std::fs::read_to_string(&file).unwrap();
        let rows: Vec<(&str, &str)> = text.lines().filter(|l| !l.is_empty()).map(|l| l.split_once('\t').expect("corpus line")).collect();
        let mut child = Command::new(runner).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().expect("runner");
        let mut stdin = child.stdin.take().unwrap();
        let input: String = rows.iter().map(|(_, line)| format!("{line}\n")).collect();
        let writer = std::thread::spawn(move || stdin.write_all(input.as_bytes()).unwrap());
        let out = child.wait_with_output().expect("runner output");
        writer.join().unwrap();
        let answers = String::from_utf8_lossy(&out.stdout).into_owned();
        let answers: Vec<&str> = answers.split('\n').collect();
        for (i, (expected, line)) in rows.iter().enumerate() {
            checked += 1;
            let got = answers.get(i).copied().unwrap_or("<no answer>");
            let expected = expected.replace("{shipped rules}", &shipped);
            if got != expected {
                let shown: String = line.chars().take(120).collect();
                wrong.push(format!("{}: {shown}\n   expected {}\n   got      {}", file.file_name().unwrap().to_string_lossy(),
                    expected.chars().take(200).collect::<String>(), got.chars().take(200).collect::<String>()));
            }
        }
    }
    (checked, wrong)
}

fn check(runner: &str, group: &str, at_least: usize) {
    let (checked, wrong) = replay(runner, group);
    assert!(checked >= at_least, "{group}: only {checked} cases in the corpus, expected at least {at_least}");
    assert!(wrong.is_empty(), "{group}: {} of {checked} cases differ from the Python's answers:\n{}", wrong.len(), wrong.iter().take(8).cloned().collect::<Vec<_>>().join("\n"));
}

#[test]
fn module_functions_answer_as_the_python_did() {
    check(env!("CARGO_BIN_EXE_moddiff"), "modules", 10_000);
}

#[test]
fn stateful_modules_answer_as_the_python_did() {
    check(env!("CARGO_BIN_EXE_moddiff"), "stateful", 20);
}

#[test]
fn scan_kernels_answer_as_the_cython_did() {
    check(env!("CARGO_BIN_EXE_diff"), "kernels", 200);
}

#[test]
fn regex_engine_matches_as_pythons_re_did() {
    check(env!("CARGO_BIN_EXE_redif"), "regex", 1_000);
}
