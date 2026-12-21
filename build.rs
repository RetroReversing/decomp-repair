//! Registers the repair modules: scans src/modules/*.rs and writes `modules_generated.rs` into OUT_DIR (one `pub mod`
//! per file, `rust_only_repairs()`, and `dispatch`, which routes `module.function` by its prefix). Replaces the old
//! generator that used to be written in Python; nothing is checked in, so merged branches need no regeneration.
use std::env;
use std::fs;
use std::path::PathBuf;

fn main() {
    let manifest = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());
    let folder = manifest.join("src").join("modules");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=src/modules");

    let mut files: Vec<(String, String)> = Vec::new(); // (module name, text)
    for entry in fs::read_dir(&folder).expect("read src/modules") {
        let path = entry.unwrap().path();
        if path.extension().and_then(|e| e.to_str()) != Some("rs") {
            continue;
        }
        let stem = path.file_stem().unwrap().to_str().unwrap().to_string();
        if matches!(stem.as_str(), "mod" | "fmt" | "helpers") {
            continue;
        }
        println!("cargo:rerun-if-changed=src/modules/{stem}.rs");
        let text = fs::read_to_string(&path).expect("read module");
        files.push((stem, text));
    }
    files.sort();

    let base = folder.to_string_lossy().replace('\\', "/");
    let mut out = String::new();
    for (n, _) in &files {
        out.push_str(&format!("#[path = \"{base}/{n}.rs\"]\npub mod {n};\n"));
    }
    out.push_str(
        "\n/// Registry metadata for every Rust-only repair module (modules with `pub const REPAIR_META`).\n\
         pub fn rust_only_repairs() -> &'static [&'static RustRepairMeta] {\n    &[\n",
    );
    for (n, t) in &files {
        if t.contains("pub const REPAIR_META") {
            out.push_str(&format!("        &{n}::REPAIR_META,\n"));
        }
    }
    out.push_str(
        "    ]\n}\n\n\
         /// `moddiff`'s entry: `name` is `module.function`, `args` the line's tab-separated arguments (see `fmt`).\n\
         /// `None`: not a ported function. The module prefix picks the one module that owns the name, so a module\n\
         /// only ever sees its own `module.function` names.\n\
         pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {\n\
         \x20   if name == \"__registry__.rust_only\" {\n\
         \x20       return Some(fmt::list(rust_only_repairs(), |m| encode_repair_meta(m)));\n\
         \x20   }\n\
         \x20   if name == \"__registry__.all\" {\n\
         \x20       return Some(crate::registry::encode_all());\n\
         \x20   }\n\
         \x20   let (module, _) = name.split_once('.')?;\n\
         \x20   match module {\n",
    );
    for (n, t) in &files {
        if t.contains("pub fn dispatch") {
            out.push_str(&format!("        \"{n}\" => {n}::dispatch(name, args),\n"));
        }
    }
    out.push_str("        _ => None,\n    }\n}\n");
    // every `module.function` the dispatcher serves, with the number of arguments its arm reads, and the modules whose arms
    // strip their own prefix (another call shape than the Python function's): `functions_json` in src/service.rs
    out.push_str("\n/// (`module.function`, arguments its arm reads) for every arm of every module's `dispatch`.\npub static FUNCTIONS: &[(&str, usize)] = &[\n");
    let mut prefix_stripped: Vec<&str> = Vec::new();
    for (n, t) in &files {
        if t.contains(&format!("strip_prefix(\"{n}.\")")) {
            prefix_stripped.push(n);
        }
        for (name, arity) in arm_arities(n, t) {
            out.push_str(&format!("    (\"{name}\", {arity}),\n"));
        }
    }
    out.push_str("];\n\n/// Modules whose `dispatch` strips its own `module.` prefix.\npub static PREFIX_STRIPPED: &[&str] = &[");
    for n in prefix_stripped {
        out.push_str(&format!("\"{n}\", "));
    }
    out.push_str("];\n\n/// The scan kernels `decomprepair_scan_dispatch` serves.\npub static KERNELS: &[&str] = &[\n");
    println!("cargo:rerun-if-changed=src/scan_dispatch.rs");
    let scan = fs::read_to_string(manifest.join("src").join("scan_dispatch.rs")).expect("read scan_dispatch.rs");
    let mut kernels: Vec<String> = Vec::new();
    for line in scan.lines() {
        let line = line.trim_start();
        if !line.starts_with('"') {
            continue;
        }
        let Some((names, _)) = line.split_once("=>") else { continue };
        for name in names.split('|').map(|n| n.trim().trim_matches('"')) {
            if !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') && !kernels.iter().any(|k| k == name) {
                kernels.push(name.to_string());
            }
        }
    }
    for k in kernels {
        out.push_str(&format!("    \"{k}\",\n"));
    }
    out.push_str("];\n");
    fs::write(out_dir.join("modules_generated.rs"), out).expect("write modules_generated.rs");
    fs::write(out_dir.join("rules_generated.rs"), shipped_rules(&manifest.join("rules"), loose_rules())).expect("write rules_generated.rs");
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
    println!("cargo:rerun-if-changed=rules");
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

/// `{module.function: arguments the arm reads}`: the highest `a[N]` / `a.get(N)` / `a[..N]` between the arm's name and the next
/// arm's (names joined by `|` share one arm), in the order the names first appear.
fn arm_arities(module: &str, text: &str) -> Vec<(String, usize)> {
    let Some(start) = text.find("pub fn dispatch") else { return Vec::new() };
    let body = &text[start..];
    let prefix = format!("\"{module}.");
    let mut marks: Vec<(usize, String)> = Vec::new();
    let mut from = 0;
    while let Some(found) = body[from..].find(&prefix) {
        let at = from + found;
        let rest = &body[at + 1..];
        let close = rest.find('"').unwrap_or(0);
        let name = &rest[..close];
        from = at + 1;
        let ident = &name[module.len() + 1..];
        if ident.is_empty() || !ident.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') || ident.starts_with(|c: char| c.is_ascii_digit()) {
            continue;
        }
        marks.push((at, name.to_string()));
    }
    let mut out: Vec<(String, usize)> = Vec::new();
    for (index, (at, name)) in marks.iter().enumerate() {
        let mut end = body.len();
        for (later, _) in &marks[index + 1..] {
            if body[*at..*later].contains("=>") {
                end = *later;
                break;
            }
        }
        // a literal that no `=>` follows before the next arm is a mention, not an arm
        let segment = &body[*at..end];
        if !body[*at..].find("=>").map_or(false, |arrow| *at + arrow <= end) {
            continue;
        }
        let width = reads(segment);
        match out.iter_mut().find(|(n, _)| n == name) {
            Some(entry) => entry.1 = entry.1.max(width),
            None => out.push((name.clone(), width)),
        }
    }
    out
}

fn reads(segment: &str) -> usize {
    let bytes = segment.as_bytes();
    let mut width = 0usize;
    let number = |from: usize| -> Option<(usize, usize)> {
        let digits = bytes[from..].iter().take_while(|c| c.is_ascii_digit()).count();
        if digits == 0 {
            return None;
        }
        Some((segment[from..from + digits].parse().ok()?, from + digits))
    };
    for at in 0..bytes.len() {
        if at > 0 && (bytes[at - 1].is_ascii_alphanumeric() || bytes[at - 1] == b'_') {
            continue;
        }
        let rest = &segment[at..];
        if let Some(tail) = rest.strip_prefix("a[..") {
            if let Some((n, _)) = number(at + 4).filter(|_| !tail.is_empty()) {
                width = width.max(n);
            }
        } else if rest.starts_with("a[") {
            if let Some((n, _)) = number(at + 2) {
                width = width.max(n + 1);
            }
        } else if rest.starts_with("a.get(") {
            if let Some((n, _)) = number(at + 6) {
                width = width.max(n + 1);
            }
        }
    }
    width
}
