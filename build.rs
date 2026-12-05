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
    fs::write(out_dir.join("modules_generated.rs"), out).expect("write modules_generated.rs");
}
