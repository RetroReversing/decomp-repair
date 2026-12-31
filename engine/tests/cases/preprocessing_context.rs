//! Fictional fixtures: preprocessing facts are inputs to a textual absence proof.
use decomprepair_engine::rule_files::{self, Rule};

const RULE: &str = r##"{"schema":1,"id":"context_fixture","families":["context_fixture"],"sites":[{"match":"observe\\(selected\\)","replace":"observe(spare)","where":[{"macro_free_context":true}]}],"children":{"all":"context_fixture"}}"##;
const FACTS: &str = r##"{"complete":true,"predefines":""}"##;
const SOURCE: &str = "void f(void) {\n    char *selected, *spare;\n    selected = value;\n    observe(selected);\n}\n";
fn rule() -> Rule { rule_files::parse_rule(RULE, "fixture").unwrap() }
fn children(source: &str, header: Option<&str>, flags: Option<&str>) -> usize {
    rule().apply_with_context(source, "f", "", header, flags, Some(FACTS)).len()
}

#[test]
fn complete_explicit_facts_are_required_and_advertised() {
    assert_eq!(rule().needs, ["source", "name", "header", "flags", "preprocessing"]);
    assert_eq!(children(SOURCE, Some(""), Some("")), 1);
    assert_eq!(children(SOURCE, None, Some("")), 0);
    assert_eq!(children(SOURCE, Some(""), None), 0);
    assert!(rule().apply(SOURCE, "f", "", "").is_empty());
    assert!(rule_files::parse_rule(&RULE.replace(":true", ":false"), "bad").is_err());
}

#[test]
fn source_and_header_macro_uses_are_refused() {
    for (definition, use_) in [
        ("#define ALIAS selected\n", "observe(ALIAS);"),
        ("#define HIDE() selected\n", "observe(HIDE());"),
        ("#define STR(x) #x\n", "observe(STR(selected));"),
        ("#define CAT(a,b) a##b\n", "observe(CAT(sel,ected));"),
        ("#define char volatile char\n", ""),
        ("#define observe(x) consume(selected, x)\n", ""),
        ("#define selected spare\n", ""),
        ("#define ALIAS selected\n#undef ALIAS\n", "observe(ALIAS);"),
    ] {
        let source = SOURCE.replace("    selected = value;", &format!("    selected = value; {use_}"));
        assert_eq!(children(&format!("{definition}{source}"), Some(""), Some("")), 0, "source: {definition}");
        assert_eq!(children(&source, Some(definition), Some("")), 0, "header: {definition}");
    }
    // A header declaration can carry a macro effect into a source typedef use. The guard
    // refuses macro invocations in header C tokens too; it still is not a resolved-type proof.
    for header in ["#define V volatile\ntypedef V float f32;\n", "#define TYPE float\ntypedef TYPE f32;\n", "#define N 4\nstruct R { char data[N]; };\n", "#define ATTR __attribute__((cleanup(clean)))\nextern int v ATTR;\n"] {
        assert_eq!(children(SOURCE, Some(header), Some("")), 0, "header alias: {header}");
    }
    assert_eq!(children(SOURCE, Some("#define NULL 0\n#define TRUE 1\n#define FALSE 0\n#define ARRAY_COUNT(a) (sizeof(a)/sizeof((a)[0]))\n"), Some("")), 1);
}

#[test]
fn unknown_preprocessing_inputs_refuse() {
    for header in ["#include <unknown.h>\n", "#include \"unknown.h\"\n", "#include_next <unknown.h>\n", "#pragma push_macro(\"selected\")\n", "%:define ALIAS selected\n", "#define AL\\\nIAS selected\n", "// hidden\\\n#define ALIAS selected\n", "??=define ALIAS selected\n"] {
        assert_eq!(children(SOURCE, Some(header), Some("")), 0, "{header}");
        assert_eq!(children(&format!("{header}{SOURCE}"), Some(""), Some("")), 0, "{header}");
    }
    for flags in ["-DALIAS=selected", "-D ALIAS=selected", "-UALIAS", "-U ALIAS", "-include hidden.h", "-includehidden.h", "-imacros hidden.h", "-preinclude hidden.h", "--preinclude hidden.h", "@options.rsp", "-Wp,-DALIAS=selected", "-I elsewhere", "-unknown", "-G", "-woff bad", "-O2 @options.rsp"] {
        assert_eq!(children(SOURCE, Some(""), Some(flags)), 0, "{flags}");
    }
    assert_eq!(children(SOURCE, Some(""), Some("-O2 -mips1 -G 0 -non_shared -Xcpluscomm -Wab,-r4300_mul -woff 649,838,712")), 1);
    assert_eq!(children(&SOURCE.replace("value", "__LINE__"), Some(""), Some("")), 0);
}

#[test]
fn literal_comment_bytes_and_cache_context_are_preserved() {
    let padded = format!("{SOURCE}/* {} */\n", "shared parse index fixture ".repeat(32));
    assert!(decomprepair_engine::index::of(&padded.chars().collect::<Vec<_>>()).is_some());
    let source = padded.replace("    observe(selected);", "    observe(selected);\n    emit(\"selected spare ALIAS\"); /* selected spare ALIAS */");
    let rule = rule();
    let run = |header, flags| rule.apply_with_context(&source, "f", "", Some(header), Some(flags), Some(FACTS));
    assert_eq!(run("#define ALIAS selected\n", "")[0].1, source.replace("observe(selected)", "observe(spare)"));
    assert!(run("#define observe(x) consume(selected, x)\n", "").is_empty());
    assert_eq!(run("", "").len(), 1);
    assert!(run("", "-DALIAS=selected").is_empty());
    assert_eq!(run("", "-O2").len(), 1);
    assert!(run("#define observe(x) consume(selected, x)\n", "").is_empty());
    assert!(run("", "-DALIAS=selected").is_empty());
    assert_eq!(run("", "").len(), 1);
    let with_alias = source.replace("selected = value", "selected = ALIAS");
    let header = Some("#define ALIAS selected\n");
    assert_eq!(rule.apply_with_context(&source, "f", "", header, Some(""), Some(FACTS)).len(), 1);
    assert!(rule.apply_with_context(&with_alias, "f", "", header, Some(""), Some(FACTS)).is_empty());
    assert_eq!(rule.apply_with_context(&source, "f", "", header, Some(""), Some(FACTS)).len(), 1);
}

#[test]
fn incomplete_or_unsafe_predefined_facts_refuse() {
    let source = format!("{SOURCE}/* {} */\n", "complete metadata cache fixture ".repeat(32));
    assert!(decomprepair_engine::index::of(&source.chars().collect::<Vec<_>>()).is_some());
    for facts in [None, Some(""), Some("{}"), Some(r##"{"complete":false,"predefines":""}"##), Some(r##"{"complete":true}"##), Some(r##"{"predefines":""}"##), Some(r##"{"complete":true,"predefines":"","unknown":true}"##), Some(r##"{"complete":true,"predefines":[]}"##), Some(r##"{"complete":true,"predefines":"#if 0\n#define ALIAS selected\n#endif"}"##), Some(r##"{"complete":true,"predefines":"typedef int hidden;"}"##), Some(r##"{"complete":true,"predefines":"#include <unknown.h>"}"##), Some(r##"{"complete":true,"predefines":"#define observe(x) consume(selected,x)"}"##)] {
        assert!(rule().apply_with_context(&source, "f", "", Some(""), Some(""), facts).is_empty(), "{facts:?}");
    }
    let safe = rule().apply_with_context(&source, "f", "", Some(""), Some(""), Some(FACTS));
    assert_eq!(safe.len(), 1);
    // Changing only the complete macro inventory must invalidate a previously cached safe answer.
    let unsafe_ = r##"{"complete":true,"predefines":"#define observe(x) consume(selected,x)"}"##;
    assert!(rule().apply_with_context(&source, "f", "", Some(""), Some(""), Some(unsafe_)).is_empty());
    assert_eq!(rule().apply_with_context(&source, "f", "", Some(""), Some(""), Some(FACTS)).len(), 1);
}

#[test]
fn unsupported_extensions_and_frame_introspection_refuse() {
    for use_ in [
        "asm(\"\");", "_asm(\"\");", "__asm__(\"\");", "__asm(\"\");",
        "__attribute__((cleanup(cleanup_pointer))) int temporary;",
        "__attribute__((unused)) int temporary;", "__declspec(thread) int temporary;",
        "observe(__LINE__);", "observe(__COUNTER__);", "observe(__FILE__);",
        "observe(__builtin_frame_address(0));", "observe(__builtin_return_address(0));",
        "observe(__builtin_apply_args());", "observe(_AddressOfReturnAddress());",
        "observe(_ReturnAddress());", "observe(alloca(16));", "observe(_alloca(16));",
        "_Pragma(\"unknown\");", "observe(__unsupported_builtin());",
    ] {
        let source = SOURCE.replace("    selected = value;", &format!("    selected = value; {use_}"));
        assert_eq!(children(&source, Some(""), Some("")), 0, "{use_}");
    }
}
