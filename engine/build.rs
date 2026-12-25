//! Writes `rules_generated.rs` (src/rule_files.rs includes it): the rules shipped with the library, from ../rules.
use std::env;
use std::fs;
use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    let rules = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap()).parent().expect("the library's folder").join("rules");
    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());
    fs::write(out_dir.join("rules_generated.rs"), shipped_rules(&rules, loose_rules())).expect("write rules_generated.rs");
}

/// `DECOMP_REPAIR_LOOSE_RULES=1`, a development build: the shipped rules are read from this checkout's `rules/` when the
/// library runs instead of being compiled in, so adding or editing one recompiles nothing. Never for a build that is
/// installed or moved: it would look for the checkout.
fn loose_rules() -> bool {
    println!("cargo:rerun-if-env-changed=DECOMP_REPAIR_LOOSE_RULES");
    env::var("DECOMP_REPAIR_LOOSE_RULES").map_or(false, |v| v == "1")
}

/// `BUNDLED`, the shipped rules: every `*.json` of `folder` with its text, sorted by file name. For a `loose` build it
/// is empty and `LOOSE_RULES` names the folder.
fn shipped_rules(folder: &std::path::Path, loose: bool) -> String {
    if loose {
        let path = folder.to_str().expect("a UTF-8 path");
        return format!("const LOOSE_RULES: Option<&str> = Some({path:?});\nconst BUNDLED: &[(&str, &str)] = &[];\n");
    }
    println!("cargo:rerun-if-changed={}", folder.display());
    let mut names: Vec<String> = fs::read_dir(folder)
        .expect("read rules")
        .map(|entry| entry.unwrap().file_name().into_string().expect("a rule's file name is UTF-8"))
        .filter(|n| n.ends_with(".json"))
        .collect();
    names.sort();
    let mut out = String::from("const LOOSE_RULES: Option<&str> = None;\nconst BUNDLED: &[(&str, &str)] = &[\n");
    for name in names {
        out.push_str(&format!("    ({name:?}, include_str!({:?})),\n", folder.join(&name).to_str().expect("a UTF-8 path")));
    }
    out.push_str("];\n");
    out
}
