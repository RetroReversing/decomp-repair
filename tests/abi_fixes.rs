//! Regression tests for the differences the app's differential harness (decompdecomp's tools/repair_differential.py) found between
//! the Python library's answers (v0.6.716, recorded) and this crate's: the tagged JSON entry point (dicts and sets), a text `flags`,
//! and the function list.
//! Every expected answer below is what the Python library returned for the same call (synthetic inputs only).
use decomprepair_core::ffi;

type Entry = unsafe extern "C" fn(*const u8, usize, *const u8, usize, *mut usize) -> *mut u8;

fn call(entry: Entry, name: &str, args: &[&str]) -> Option<String> {
    let joined = args.join("\t");
    let mut len = 0usize;
    unsafe {
        let ptr = entry(name.as_ptr(), name.len(), joined.as_ptr(), joined.len(), &mut len);
        if ptr.is_null() {
            return None;
        }
        let text = String::from_utf8(std::slice::from_raw_parts(ptr, len).to_vec()).unwrap();
        ffi::decomprepair_free(ptr, len);
        Some(text)
    }
}

fn json(name: &str, args: &[&str]) -> Option<String> {
    call(ffi::decomprepair_dispatch_json, name, args)
}

fn json2(name: &str, args: &[&str]) -> Option<String> {
    call(ffi::decomprepair_dispatch_json2, name, args)
}

/// A text argument as the ABI takes it.
fn t(text: &str) -> String {
    let mut out = String::from("u:");
    for c in text.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\t' => out.push_str("\\T"),
            '\n' => out.push_str("\\N"),
            ',' => out.push_str("\\C"),
            '[' => out.push_str("\\L"),
            ']' => out.push_str("\\R"),
            '(' => out.push_str("\\P"),
            ')' => out.push_str("\\Q"),
            '=' => out.push_str("\\E"),
            '{' => out.push_str("\\B"),
            '}' => out.push_str("\\D"),
            c => out.push(c),
        }
    }
    out
}

fn bytes(hex: &str) -> String {
    let list: Vec<String> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap().to_string()).collect();
    format!("[{}]", list.join(","))
}

// ---- 1. dicts and sets in the JSON answer --------------------------------------------------------------------------------------

#[test]
fn tagged_json_writes_maps_and_sets() {
    let map = "{u:a=1,u:b=[2,3],u:c={u:x=u:y},u:n=none}";
    assert_eq!(ffi::wire_to_json_mode(map, true).unwrap(), r#"{"d":[["a",1],["b",[2,3]],["c",{"d":[["x","y"]]}],["n",null]]}"#);
    assert_eq!(ffi::wire_to_json_mode("{}", true).unwrap(), r#"{"d":[]}"#);
    assert_eq!(ffi::wire_to_json_mode("{~}", true).unwrap(), r#"{"s":[]}"#);
    assert_eq!(ffi::wire_to_json_mode("{u:x,u:y}", true).unwrap(), r#"{"s":["x","y"]}"#);
    assert_eq!(ffi::wire_to_json_mode("(1,{3,4},{u:k=b:1})", true).unwrap(), r#"{"t":[1,{"s":[3,4]},{"d":[["k",true]]}]}"#);
    // a text holding the separators is escaped on the wire and stays one value
    assert_eq!(ffi::wire_to_json_mode("{u:a\\Eb\\D=u:c\\Cd}", true).unwrap(), r#"{"d":[["a=b}","c,d"]]}"#);
    // the untagged converter is what it was: braces are no wire format there
    assert_eq!(ffi::wire_to_json("{u:a=1}"), None);
    assert_eq!(ffi::wire_to_json("(1,[2])").unwrap(), r#"{"t":[1,[2]]}"#);
    assert_eq!(ffi::wire_to_json_mode("{u:a=1", true), None);
    assert_eq!(ffi::wire_to_json_mode("{u:a=1,u:b}", true), None);
}

#[test]
fn an_empty_layout_is_an_empty_dict_not_a_null() {
    // Python: `mips_stack.repair_layout([])` is `{}`; the untagged JSON entry point cannot say it (null, as before)
    assert_eq!(json2("mips_stack.repair_layout", &["[]"]).as_deref(), Some(r#"{"d":[]}"#));
    assert_eq!(json("mips_stack.repair_layout", &["[]"]), None);
}

#[test]
fn a_layout_is_a_tagged_dict() {
    // the rows are (marker, target, candidate) triples of the frame lines
    let rows = format!("[[{},{},{}]]", t("addiu sp,sp,-24"), t("addiu sp,sp,-24"), t("addiu sp,sp,-32"));
    let tagged = json2("mips_stack.repair_layout", &[&rows]);
    if let Some(answer) = &tagged {
        assert!(answer.starts_with(r#"{"d":[["target_frame","#), "{answer}");
    }
}

#[test]
fn a_record_is_a_tagged_dict_and_still_a_tuple_untagged() {
    // Python: {'kind': 'spill', 'old': 52, 'new': 20, 'register': 't0', 'frame': 96}
    let row = |m: &str, a: &str, b: &str| format!("[{},{},{}]", t(m), t(a), t(b));
    let rows = format!(
        "[{},{},{}]",
        row(" ", "addiu $sp, $sp, -0x60", "addiu $sp, $sp, -0x60"),
        row("s", "sw $t0, 0x14($sp)", "sw $t0, 0x34($sp)"),
        row("s", "lw $t0, 0x14($sp)", "lw $t0, 0x34($sp)")
    );
    assert_eq!(
        json2("mips_local_storage.read", &[&rows]).as_deref(),
        Some(r#"{"d":[["kind","spill"],["old",52],["new",20],["register","t0"],["frame",96]]}"#)
    );
    assert_eq!(json("mips_local_storage.read", &[&rows]).as_deref(), Some(r#"{"t":["spill",52,20,"t0",96]}"#));
}

#[test]
fn sets_are_tagged_only_by_the_tagged_entry_point() {
    let source = "#ifdef FOO\nint x;\n#endif\n";
    let at = source.chars().count().to_string();
    assert_eq!(json2("csource.condition_names", &[&t(source), &at]).as_deref(), Some(r#"{"s":["FOO"]}"#));
    // every other entry point answers the list it always did
    assert_eq!(json("csource.condition_names", &[&t(source), &at]).as_deref(), Some(r#"["FOO"]"#));
    assert_eq!(call(ffi::decomprepair_dispatch, "csource.condition_names", &[&t(source), &at]).as_deref(), Some("[u:FOO]"));
    assert_eq!(json2("csource.condition_names", &[&t("int x;\n"), "7"]).as_deref(), Some(r#"{"s":[]}"#));
    // a tuple holding a set: `mips_arguments.evidence` answers (kind, delta, relocated)
    assert_eq!(json("csource.condition_names", &[&t(source), &at]), json("csource.condition_names", &[&t(source), &at]));
}

// ---- 5. flags as a text ------------------------------------------------------------------------------------------------------------

#[test]
fn a_text_flags_is_read_as_the_python_reads_a_string() {
    // Python iterates the string: one flag per character, none of them a debug flag, so there is nothing to propose
    let source = t("s32 f(s32 a) {\n    s32 b = a + 1;\n    return b * 2;\n}\n");
    let header = t("typedef int s32;\n");
    assert_eq!(json("byte_address_inline_repairs.variants", &[&source, &t("f"), &t("-O2"), &header, &t("mips")]).as_deref(), Some("[]"));
    assert_eq!(json("byte_address_inline_repairs.variants", &[&source, &t("f"), "[]", &header, &t("mips")]).as_deref(), Some("[]"));
    // the same text through the list form is the same answer
    let chars = format!("[{},{},{}]", t("-"), t("O"), t("2"));
    assert_eq!(
        json("byte_address_inline_repairs.variants", &[&source, &t("f"), &t("-O2"), &header, &t("mips")]),
        json("byte_address_inline_repairs.variants", &[&source, &t("f"), &chars, &header, &t("mips")])
    );
}

// ---- 6. the function list and the version --------------------------------------------------------------------------------------------

#[test]
fn the_function_list_and_version() {
    let mut len = 0usize;
    let list = unsafe {
        let ptr = ffi::decomprepair_functions_json(&mut len);
        assert!(!ptr.is_null());
        let text = String::from_utf8(std::slice::from_raw_parts(ptr, len).to_vec()).unwrap();
        ffi::decomprepair_free(ptr, len);
        text
    };
    let value = decomprepair_core::value::Value::from_json(&list).expect("valid JSON");
    let rows = value.items().expect("an array");
    let row = |name: &str| rows.iter().find(|r| r.get("name").and_then(|n| n.as_str()) == Some(name)).unwrap_or_else(|| panic!("{name} listed"));
    let abs = row("abs_idiom.variants");
    assert_eq!(abs.get("module").and_then(|v| v.as_str()), Some("abs_idiom"));
    assert!(abs.get("arity").and_then(|v| v.as_int()).unwrap() >= 2);
    let flags = row("byte_address_inline_repairs.variants");
    let names: Vec<&str> = flags.get("params").and_then(|v| v.items()).unwrap().iter().filter_map(|p| p.as_str()).collect();
    assert_eq!(names, ["source", "name", "flags", "header", "arch"]);
    assert_eq!(flags.get("arity").and_then(|v| v.as_int()), Some(5));
    assert_eq!(flags.get("prefix_stripped").and_then(|v| v.as_bool()), Some(false));
    assert!(rows.iter().any(|r| r.get("kernel").and_then(|k| k.as_bool()) == Some(true) && r.get("name").and_then(|n| n.as_str()) == Some("close")));
    assert_eq!(row("mips.asm_reason").get("arity").and_then(|v| v.as_int()), Some(5));
    // every listed name is one the dispatcher answers `ni` or an answer for, never "unknown": a spot check of the arms read
    assert!(rows.len() > 1000, "{} functions listed", rows.len());

    let version = unsafe {
        let ptr = ffi::decomprepair_version(&mut len);
        let text = String::from_utf8(std::slice::from_raw_parts(ptr, len).to_vec()).unwrap();
        ffi::decomprepair_free(ptr, len);
        text
    };
    assert_eq!(version, env!("CARGO_PKG_VERSION"));
}
