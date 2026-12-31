//! Declarative rule files: reading, validating, listing and running them (src/rule_files.rs, src/json.rs). The cases are
//! the assertions of the Python library's tests/test_rules.py, as behaviour; the sentences are Python's.
use decomprepair_engine::json::{self, Json};
use decomprepair_engine::rule_files::{self as rf, RuleContext, RuleFile};
use std::sync::Mutex;

const ASM: &str = "glabel f\n/* 0 80001000 04420001 */  bltzl      $v0, .L80001008\n/* 4 80001004 00021023 */  negu       $v0, $v0\n.L80001008:\n/* 8 80001008 03E00008 */  jr         $ra\nendlabel f\n";
const TWO: &str = "void f(void *arg0) {\n    s32 var_v0;\n    s32 var_v0_2;\n    s32 temp_ft1;\n\n    var_v0 = (s32) (M2C_FIELD(arg0, f32 *, 4) - M2C_FIELD(arg0, f32 *, 8));\n    if (var_v0 < 0) {\n        var_v0 = -var_v0;\n    }\n    temp_ft1 = (s32) M2C_FIELD(arg0, f32 *, 0xC);\n    var_v0_2 = temp_ft1;\n    if (temp_ft1 < 0) {\n        var_v0_2 = -var_v0_2;\n    }\n}\n";
const PLUS_ONE: &str = r#"{"schema": 1, "id": "plus_one", "families": ["plus_one"],
  "sites": [{"match": "^(?P<lead>[ \\t]*)(?P<v>@IDENT@)\\s*=\\s*(?P=v)\\s*\\+\\s*1\\s*;", "replace": "{lead}{v}++;"}],
  "children": {"all": "plus_one"}}"#;
const SOURCE: &str = "void f(void)\n{\n    i = i + 1;\n}\n";

/// Held by the tests that set DECOMP_REPAIR_RULES or DECOMP_REPAIR_SHIPPED_RULES: environment variables are shared by every test thread.
static ENV: Mutex<()> = Mutex::new(());

fn file(path: &str, text: &str) -> RuleFile {
    RuleFile { path: path.into(), text: Ok(text.into()) }
}

fn shipped(id: &str) -> rf::Rule {
    rf::load_files(&rf::bundled()).get(id).unwrap().clone()
}

fn temp_folder(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("decomprepair-rules-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn rule_with(change: impl Fn(&mut Vec<(String, Json)>)) -> Json {
    let Json::Object(mut members) = json::parse(PLUS_ONE).unwrap() else { unreachable!() };
    change(&mut members);
    Json::Object(members)
}

fn set(members: &mut Vec<(String, Json)>, key: &str, value: &str) {
    let value = json::parse(value).unwrap();
    match members.iter_mut().find(|(k, _)| k == key) {
        Some(slot) => slot.1 = value,
        None => members.push((key.into(), value)),
    }
}

fn site_with(change: &str) -> Json {
    // the plus_one site with some of its keys replaced by the members of `change`
    let Json::Object(mut site) = json::parse(r#"{"match": "^(?P<lead>[ \\t]*)(?P<v>@IDENT@)\\s*=\\s*(?P=v)\\s*\\+\\s*1\\s*;", "replace": "{lead}{v}++;"}"#).unwrap() else { unreachable!() };
    let Json::Object(more) = json::parse(change).unwrap() else { unreachable!() };
    for (k, v) in more {
        match site.iter_mut().find(|(key, _)| *key == k) {
            Some(slot) => slot.1 = v,
            None => site.push((k, v)),
        }
    }
    Json::Array(vec![Json::Object(site)])
}

// the shipped rules

#[test]
fn the_registry_runs_a_rule_by_name_with_labelled_children() {
    let rule = shipped("abs_idiom");
    let out = rule.apply(TWO, "f", ASM, "");
    let families: Vec<&str> = out.iter().map(|(f, _)| f.as_str()).collect();
    assert_eq!(families, ["abs_idiom", "abs_idiom_one", "abs_idiom_one"]);
}

#[test]
fn the_abs_idiom_rule_has_the_modules_facts() {
    let rule = shipped("abs_idiom");
    let repair = rf::RuleRepair::new(&rule);
    assert_eq!(repair.module, "rule:abs_idiom");
    assert_eq!(repair.families, ["abs_idiom", "abs_idiom_one"]);
    assert_eq!((repair.order, repair.archs.as_slice()), (63, &["mips".to_string()][..]));
    assert_eq!(repair.needs, ["source", "name", "asm", "header"]);
    assert_eq!(repair.lanes, ["draft", "beam", "local"]);
    let ctx = RuleContext { source: TWO, name: "f", asm: ASM, header: "" };
    assert_eq!(repair.run(&ctx).len(), 3);
}

#[test]
fn every_shipped_rule_is_valid() {
    // every file of rules/ is shipped by being there: a new rule needs no edit here or in src/
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../rules");
    let on_disk: Vec<String> = rf::json_paths(&folder).iter().map(|p| format!("{}{}", rf::BUILTIN_PREFIX, p.file_name().unwrap().to_str().unwrap())).collect();
    assert_eq!(rf::bundled().iter().map(|f| f.path.clone()).collect::<Vec<_>>(), on_disk);
    assert!(on_disk.len() >= 4, "{on_disk:?}");
    for f in rf::bundled() {
        let parsed = json::parse(f.text.as_ref().unwrap()).unwrap();
        assert_eq!(rf::problems(&parsed), Vec::<String>::new(), "{}", f.path);
    }
    assert!(rf::load_files(&rf::bundled()).skipped.is_empty());
}

#[test]
fn a_rule_with_a_gate_and_a_prototype_asks_for_the_context_it_reads() {
    assert_eq!(shipped("abs_idiom").needs, ["source", "name", "asm", "header"]);
    assert_eq!(rf::parse_rule(PLUS_ONE, "x").unwrap().needs, ["source", "name"]);
}

// rules from a folder

#[test]
fn a_rule_file_in_the_folder_is_loaded_and_run() {
    let loaded = rf::load_files(&[file("a/plus_one.json", PLUS_ONE)]);
    let rule = loaded.get("plus_one").unwrap();
    assert_eq!(rule.apply(SOURCE, "f", "", ""), [("plus_one".to_string(), "void f(void)\n{\n    i++;\n}\n".to_string())]);
    assert_eq!(rule.module(), "rule:plus_one");
    assert_eq!((rule.order, rule.lanes.len(), rule.archs.len()), (1000, 3, 0));
}

#[test]
fn a_bad_file_is_skipped_with_a_reason_and_the_others_still_load() {
    let second = PLUS_ONE.replace("\"plus_one\"]", "\"nope\"]").replace("\"id\": \"plus_one\"", "\"id\": \"second\"").replace("\"sites\": [", "\"sites\": [], \"x\": [");
    let loaded = rf::load_files(&[file("d/plus_one.json", PLUS_ONE), file("d/broken.json", "{not json"), file("d/second.json", &second)]);
    assert!(loaded.get("plus_one").is_some() && loaded.get("second").is_none());
    let why: std::collections::HashMap<_, _> = loaded.skipped.iter().cloned().collect();
    assert_eq!(why["d/broken.json"], "not a valid repair rule: Expecting property name enclosed in double quotes: line 1 column 2 (char 1)");
    assert!(why["d/second.json"].contains("sites"), "{}", why["d/second.json"]);
}

#[test]
fn a_rule_cannot_take_the_id_of_one_already_loaded() {
    let mine = PLUS_ONE.replace("\"plus_one\", \"families", "\"abs_idiom\", \"families");
    let mut files = rf::bundled();
    files.push(file("d/mine.json", &mine));
    let loaded = rf::load_files(&files);
    assert_eq!(loaded.skipped, [("d/mine.json".to_string(), "the rule id \"abs_idiom\" is already used by builtin:rules/abs_idiom.json".to_string())]);
    assert!(loaded.get("abs_idiom").unwrap().path.ends_with("rules/abs_idiom.json"));
}

#[test]
fn an_unreadable_file_is_listed_with_its_sentence() {
    let loaded = rf::load_files(&[RuleFile { path: "d/x.json".into(), text: Err("[Errno 13] Permission denied: 'd/x.json'".into()) }]);
    assert_eq!(loaded.skipped[0].1, "not a valid repair rule: [Errno 13] Permission denied: 'd/x.json'");
}

#[test]
fn a_folder_on_disk_is_read_in_file_order_and_listed_beside_the_shipped_rules() {
    let _env = ENV.lock().unwrap_or_else(|e| e.into_inner());
    let one = temp_folder("one");
    let two = temp_folder("two");
    std::fs::write(one.join("b_plus.json"), PLUS_ONE).unwrap();
    std::fs::write(one.join("a_broken.json"), "{not json").unwrap();
    std::fs::write(one.join("notes.txt"), "not a rule").unwrap();
    std::fs::write(two.join("again.json"), PLUS_ONE).unwrap(); // the same id in a later folder: reported, not run
    let value = std::env::join_paths([&one, &two, std::path::Path::new("/no/such/folder")]).unwrap();
    std::env::set_var(rf::ENVIRONMENT, &value);
    let loaded = rf::load();
    let shipped = rf::load_files(&rf::bundled()).rules;
    let ids: Vec<&str> = loaded.rules.iter().map(|r| r.id.as_str()).collect();
    assert_eq!(ids, shipped.iter().map(|r| r.id.as_str()).chain(["plus_one"]).collect::<Vec<_>>());
    let skipped: Vec<(&str, &str)> = loaded.skipped.iter().map(|(p, w)| (p.rsplit('/').next().unwrap(), w.as_str())).collect();
    assert_eq!(skipped.len(), 2);
    assert_eq!(skipped[0].0, "a_broken.json");
    assert!(skipped[0].1.starts_with("not a valid repair rule: Expecting property name"));
    assert_eq!(skipped[1].0, "again.json");
    assert!(skipped[1].1.starts_with("the rule id \"plus_one\" is already used by ") && skipped[1].1.ends_with("b_plus.json"));
    // a rule is run by name, like registry.run
    let ctx = RuleContext { source: SOURCE, name: "f", asm: "", header: "" };
    assert_eq!(rf::run("rule:plus_one", &ctx).unwrap()[0].1, "void f(void)\n{\n    i++;\n}\n");
    assert!(rf::run("rule:missing", &ctx).is_none());
    // the abs_idiom rule applied through the loaded listing gives what the module gives
    let abs = rf::repairs().into_iter().find(|r| r.module == "rule:abs_idiom").unwrap();
    assert_eq!(abs.run(&RuleContext { source: TWO, name: "f", asm: ASM, header: "" }).len(), 3);
    // a changed file is read again, a removed one goes
    std::fs::write(one.join("b_plus.json"), PLUS_ONE.replace("{lead}{v}++;", "{lead}{v} += 1;")).unwrap();
    assert!(rf::run("rule:plus_one", &ctx).unwrap()[0].1.contains("i += 1;"));
    std::fs::remove_file(one.join("b_plus.json")).unwrap();
    assert!(rf::run("rule:plus_one", &ctx).unwrap()[0].1.contains("i += 1;") || rf::load().get("plus_one").is_some()); // `again.json` now owns the id
    assert!(rf::load().skipped.iter().all(|(_, w)| !w.contains("already used")));
    // list and check, as the command line prints them
    let listing = rf::listing(&rf::load());
    assert_eq!(listing.get("rules").unwrap().as_array().unwrap().len(), shipped.len() + 1);
    assert_eq!(listing.get("skipped").unwrap().as_array().unwrap().len(), 1);
    std::env::remove_var(rf::ENVIRONMENT);
    assert_eq!(rf::load().rules.len(), shipped.len());
    assert_eq!(rf::check_file(&two.join("again.json")), Vec::<String>::new());
    assert_eq!(rf::check_file(&one.join("a_broken.json")).len(), 1);
    assert_eq!(rf::check_file(&one.join("nothing.json")).len(), 1);
    let _ = std::fs::remove_dir_all(&one);
    let _ = std::fs::remove_dir_all(&two);
}

#[test]
fn a_named_folder_stands_in_for_the_compiled_in_rules() {
    // a release that changes only rules/ is installed by pointing the library already built at the new folder
    let _env = ENV.lock().unwrap_or_else(|e| e.into_inner());
    let release = temp_folder("shipped");
    let mine = temp_folder("mine");
    let changed = PLUS_ONE.replace("\"id\": \"plus_one\"", "\"id\": \"abs_idiom\"");
    std::fs::write(release.join("abs_idiom.json"), &changed).unwrap(); // a shipped rule rewritten by the release
    std::fs::write(release.join("plus_one.json"), PLUS_ONE).unwrap(); // and one it adds
    std::fs::write(mine.join("plus_one.json"), PLUS_ONE).unwrap();
    std::env::set_var(rf::ENVIRONMENT, &mine);
    std::env::set_var(rf::SHIPPED_ENVIRONMENT, &release);
    let loaded = rf::load();
    assert_eq!(loaded.rules.iter().map(|r| r.path.as_str()).collect::<Vec<_>>(), ["builtin:rules/abs_idiom.json", "builtin:rules/plus_one.json"]);
    assert_eq!(loaded.get("abs_idiom").unwrap().families, ["plus_one"]); // the folder's, not the compiled-in one
    assert!(loaded.skipped[0].1.contains("already used by builtin:rules/plus_one.json")); // a user's file still can't shadow it
    std::fs::remove_file(release.join("plus_one.json")).unwrap();
    assert!(!rf::load().get("plus_one").unwrap().path.starts_with(rf::BUILTIN_PREFIX)); // a changed folder is read again
    // an empty or missing folder leaves the compiled-in rules
    std::fs::remove_file(release.join("abs_idiom.json")).unwrap();
    assert_eq!(rf::shipped(), rf::bundled());
    let _ = std::fs::remove_dir_all(&release);
    assert_eq!(rf::shipped(), rf::bundled());
    std::env::remove_var(rf::SHIPPED_ENVIRONMENT);
    std::env::remove_var(rf::ENVIRONMENT);
    let _ = std::fs::remove_dir_all(&mine);
}

#[test]
fn a_file_that_is_not_utf8_is_skipped_with_the_decoders_words() {
    let dir = temp_folder("utf8");
    std::fs::write(dir.join("bad.json"), b"{\"a\": \"\xff\"}").unwrap();
    assert_eq!(rf::check_file(&dir.join("bad.json")), ["not a valid repair rule: 'utf-8' codec can't decode byte 0xff in position 7: invalid start byte"]);
    std::fs::write(dir.join("crlf.json"), "{\r\n  \"a\" 1}").unwrap();
    // text mode reads \r\n as \n: the position counts one character for it
    assert_eq!(rf::check_file(&dir.join("crlf.json")), ["not a valid repair rule: Expecting ':' delimiter: line 2 column 7 (char 8)"]);
    let _ = std::fs::remove_dir_all(&dir);
}

// what a rule may not be

/// The rule of `rule_with` whose only site has `change` made to it.
fn with_site(change: &str) -> Json {
    let site = site_with(change);
    rule_with(|m| {
        m.retain(|(k, _)| k != "sites");
        m.push(("sites".into(), site.clone()));
    })
}

fn refused(rule: &Json, word: &str) {
    let found = rf::problems(rule);
    assert!(found.iter().any(|s| s.contains(word)), "{word}: {found:?}");
    assert!(rf::compile_rule(rule, "").is_err());
}

#[test]
fn what_a_rule_may_not_be_is_refused_with_a_sentence() {
    let top = |key: &str, value: &str| rule_with(|m| set(m, key, value));
    refused(&top("schema", "2"), "schema");
    refused(&top("id", "\"Not A Name\""), "id");
    refused(&top("extra", "1"), "unknown keys");
    refused(&top("families", "[]"), "families");
    refused(&top("archs", "[\"z80\"]"), "archs");
    refused(&top("lanes", "[\"nowhere\"]"), "lanes");
    refused(&top("order", "\"first\""), "order");
    refused(&top("gate", "[{\"asm_has\": []}]"), "gate");
    refused(&top("gate", "[{\"run\": \"rm -rf\"}]"), "gate");
    refused(&top("sites", "[]"), "sites");
    let site = r#"{"match": "a", "replace": "b"}"#;
    refused(&top("sites", &format!("[{}]", vec![site; 11].join(","))), "sites");
    refused(&with_site(r#"{"match": "("}"#), "regular expression");
    refused(&with_site(r#"{"match": "(?P<v>a+)+b"}"#), "repeats");
    refused(&with_site(r#"{"match": "((?:ab)+)*c"}"#), "repeats");
    refused(&with_site(r#"{"match": "x*"}"#), "empty");
    refused(&with_site(&format!("{{\"match\": \"{}\"}}", "a".repeat(2001))), "longer");
    refused(&with_site(r#"{"replace": "{nope}"}"#), "no group");
    refused(&with_site(r#"{"where": [{"run": "x"}]}"#), "unknown guard");
    refused(&with_site(r#"{"where": [{"declared_as": {"group": "nope", "type": "f32"}}]}"#), "declared_as");
    refused(&with_site(r#"{"where": [{"body_before": {"is": "x"}}]}"#), "body_before");
    refused(&with_site(r#"{"where": [{"body_through": {"has": "{nope} = 1"}}]}"#), "nope");
    refused(&with_site(r#"{"companion": 1}"#), "companion");
    refused(&with_site(r#"{"must_vanish": ["nope"]}"#), "must_vanish");
    refused(&with_site(r#"{"where": [{"declared_type": {"group": "nope", "kind": "integer"}}]}"#), "declared_type");
    refused(&with_site(r#"{"where": [{"declared_type": {"group": "v", "kind": "pointer"}}]}"#), "declared_type");
    refused(&top("prepend_unless_declared", r#"{"pattern": "(", "text": "x"}"#), "prepend");
    refused(&top("children", "{}"), "children");
    refused(&top("children", r#"{"all": "other"}"#), "children.all");
    refused(&top("children", r#"{"each": {"family": "plus_one", "max": 99}}"#), "max");
    refused(&Json::Str("a string".into()), "object");
}

#[test]
fn a_guard_that_names_a_group_with_a_list_is_a_sentence_where_python_raised() {
    let rule = rule_with(|m| {
        m.retain(|(k, _)| k != "sites");
        m.push(("sites".into(), site_with(r#"{"where": [{"declared_type": {"group": ["v"], "kind": "integer"}}]}"#)));
    });
    assert_eq!(rf::problems_checked(&rule), None);
    assert_eq!(rf::problems(&rule), ["a \"where\" guard names a group that is not a string"]);
}

#[test]
fn the_sentences_are_pythons() {
    let p = |text: &str| rf::problems(&json::parse(text).unwrap());
    assert_eq!(p("[]"), ["a rule is a JSON object"]);
    assert_eq!(
        p(r#"{"schema": 1, "id": "x", "families": ["a"], "extra": 1, "Zed": 2, "sites": [{"match": "a", "replace": "b", "where": []}], "children": {"all": "a"}}"#),
        ["unknown keys ['Zed', 'extra']: a rule has only ['archs', 'children', 'description', 'families', 'gate', 'id', 'lanes', 'order', 'prepend_unless_declared', 'schema', 'sites']"]
    );
    assert_eq!(
        p(r#"{"schema": 1, "id": "x", "families": ["a"], "gate": [{"asm_has": [{"op": "it's", "z": 1}, 3, "Bad"]}], "sites": [{"match": "a", "replace": "b"}], "children": {"all": "a"}}"#),
        [
            "\"asm_has\" entry {'op': \"it's\", 'z': 1} needs \"op\" (a mnemonic or a list) and only \"argc\", ['arg0', 'arg1', 'arg2', 'arg3']",
            "\"asm_has\" entry 3 must be a mnemonic or an object",
            "\"asm_has\" instruction 'Bad' must be a lower-case mnemonic"
        ]
    );
    // 1, 1.0 and true all equal the schema number in Python
    for schema in ["1", "1.0", "true"] {
        assert_eq!(p(&format!(r#"{{"schema": {schema}, "id": "x", "families": ["a"], "sites": [{{"match": "a", "replace": "b"}}], "children": {{"all": "a"}}}}"#)), Vec::<String>::new());
    }
    assert_eq!(
        p(r#"{"schema": 1, "id": "x", "families": ["a"], "sites": [{"match": "(?P<q>a)", "replace": "{q}{zz}{1}"}], "children": {"each": {"family": "a", "max": 16}, "all": "a"}}"#),
        ["site 1: \"replace\" names {1}, which \"match\" has no group for", "site 1: \"replace\" names {zz}, which \"match\" has no group for"]
    );
}

#[test]
fn patterns_that_repeat_a_repeat_are_found_and_plain_ones_are_not() {
    use decomprepair_engine::modules::rules::fail_on_repeated_group as bad;
    let c = |s: &str| s.chars().collect::<Vec<char>>();
    assert!(bad(&c(r"(a+)+")));
    assert!(bad(&c(r"(?:\s*x*)*")));
    assert!(bad(&c(r"(a|b*){2,}")));
    assert!(!bad(&c(r"(?P<v>[a-z_]\w*)\s*=\s*(?P=v)\s*\+\s*1")));
    assert!(!bad(&c(r"(?!\s*else\b)")));
    assert!(!bad(&c(r"[(+*]+x")));
    assert!(!bad(&c(r"\(a+\)+")));
}

#[test]
fn a_giant_function_is_left_alone() {
    let rule = rf::parse_rule(PLUS_ONE, "").unwrap();
    let huge = format!("void f(void)\n{{\n    i = i + 1;\n{}}}\n", "    g();\n".repeat(60_000));
    assert!(huge.len() > 400_000);
    assert!(rule.apply(&huge, "f", "", "").is_empty());
}

#[test]
fn the_gate_reads_odd_operand_values_as_python_compared_them() {
    // `argc: 3.0` equals 3 in Python; a text count or a non-text operand equals nothing
    let make = |item: &str| format!(r#"{{"schema": 1, "id": "g", "families": ["a"], "gate": [{{"asm_has": [{item}]}}], "sites": [{{"match": "i = i", "replace": "j"}}], "children": {{"all": "a"}}}}"#);
    let asm = "/* 1 */ subu $v0, $zero, $a0";
    let src = "void f(void)\n{\n    i = i + 1;\n}\n";
    let runs = |item: &str| !rf::parse_rule(&make(item), "").unwrap().apply(src, "f", asm, "").is_empty();
    assert!(runs(r#"{"op": "subu", "argc": 3.0}"#));
    assert!(runs(r#"{"op": "subu", "argc": 3, "arg1": "$zero"}"#));
    assert!(!runs(r#"{"op": "subu", "argc": "3"}"#));
    assert!(!runs(r#"{"op": "subu", "arg1": 5}"#));
    assert!(!runs(r#"{"op": "subu", "arg1": null}"#));
    assert!(!runs(r#"{"op": "subu", "argc": 2}"#));
}

#[test]
fn the_gate_reads_a_listing_with_or_without_splats_comment_prefix() {
    let rule = rf::parse_rule(r#"{"schema": 1, "id": "g", "families": ["a"], "gate": [{"asm_has": [{"op": "subu", "arg1": "$zero"}]}], "sites": [{"match": "i = i", "replace": "j"}], "children": {"all": "a"}}"#, "").unwrap();
    let src = "void f(void)\n{\n    i = i + 1;\n}\n";
    let runs = |asm: &str| !rule.apply(src, "f", asm, "").is_empty();
    assert!(runs("/* 0 80001000 00041023 */  subu       $v0, $zero, $a0\n"));
    assert!(runs("subu $v0, $zero, $a0\n"));
    assert!(runs("glabel f\n    subu    $v0, $zero, $a0\njr $ra\n"));
    // a missing instruction fails both ways, and labels, directives and blank lines are no instructions
    assert!(!runs("/* 0 80001000 00041021 */  addu       $v0, $zero, $a0\n"));
    assert!(!runs("addu $v0, $zero, $a0\n"));
    assert!(!runs("glabel subu $v0, $zero, $a0\n.set subu $v0, $zero, $a0\n.Lsubu:\n\n"));
}

#[test]
fn compile_rule_makes_the_defaults_python_made() {
    let rule = rf::compile_rule(&json::parse(r#"{"schema": 1, "id": "d", "families": ["a", "b"], "sites": [{"match": "x", "replace": "y"}], "children": {"each": {"family": "b"}}}"#).unwrap(), "p").unwrap();
    assert_eq!((rule.order, rule.needs.as_slice(), rule.lanes.as_slice()), (1000, &["source".to_string(), "name".to_string()][..], &["draft".to_string(), "beam".to_string(), "local".to_string()][..]));
    assert_eq!(rule.spec.each.as_ref().map(|(f, over, most)| (f.iter().collect::<String>(), *over, *most)), Some(("b".into(), 0, 16)));
    assert_eq!(rule.spec.all_family, Vec::<char>::new());
}

const INPLACE_ASM: &str = "glabel f\n/* 0 80001000 46001002 */  mul.s      $f0, $f2, $f0\n/* 4 80001004 46001501 */  sub.s      $f20, $f2, $f20\nendlabel f\n";
const INPLACE: &str = "void f(void *a, f32 *p) {\n    f32 v;\n    f32 d;\n    f32 t;\n    f32 n;\n\n    n = -(v * 1.5707963f);\n    d = (n * g);\n    d /= 2.0f;\n    n = d;\n    t = 3.1415925f;\n    t -= ((1.5707963f - d));\n    if (n < 0.0f) {\n        d = p[1] - t;\n    } else {\n        d = t + p[1];\n    }\n}\n";

#[test]
fn the_float_inplace_rule_writes_the_locals_in_place() {
    let rule = shipped("float_inplace_stage");
    let out = rule.apply(INPLACE, "f", INPLACE_ASM, "");
    let all = &out[0];
    assert_eq!(all.0, "float_inplace_stage");
    assert!(all.1.contains("n = v * 1.5707963f;\n    n = -n;"), "{}", all.1);
    assert!(all.1.contains("n = n * g;\n    d = n / 2.0f;\n    n = d;"), "{}", all.1);
    assert!(all.1.contains("d = 1.5707963f - d;\n    d = 3.1415925f - d;\n    if (n < 0.0f) {\n        d = p[1] - d;\n    } else {\n        d = d + p[1];\n    }"), "{}", all.1);
    assert!(!all.1.contains("t -="), "{}", all.1);
    let families: Vec<&str> = out.iter().map(|(f, _)| f.as_str()).collect();
    assert_eq!(families, ["float_inplace_stage", "float_inplace_stage_one", "float_inplace_stage_one", "float_inplace_stage_one"]);
    assert!(rule.apply(INPLACE, "f", "addu $v0, $v0, $v1\n", "").is_empty());
}

// `asm_matches`: a site is taken only when the target's own code names what the site captured

const SUM_ASM: &str = "/* 0 80001000 3C0E8001 */  lui        $t6, %hi(stack)\n/* 4 80001004 25CE0000 */  addiu      $t6, $t6, %lo(stack)\n/* 8 80001008 3C048001 */  lui        $a0, %hi(other)\n/* C 8000100C 25CF2000 */  addiu      $t7, $t6, 0x2000\n";

#[test]
fn asm_matches_reads_the_targets_code_with_the_sites_groups() {
    let rule = shipped("unfolded_symbol_sum_cast");
    assert_eq!(rule.needs, ["source", "name", "asm"]);
    let source = "extern char stack[];\nextern s32 other;\nvoid f(void) {\n    create(1, stack + 0x2000, &other + 0x2000);\n}\n";
    // `other` is built too, but nothing is added to it
    let want = source.replace("stack + 0x2000", "(void *)((s32) stack + 0x2000)");
    assert_eq!(rule.apply(source, "f", SUM_ASM, ""), [("unfolded_symbol_sum_cast".to_string(), want)]);
    // m2c's scalar symbol, and a cast that is replaced
    let scalar = "void f(void) {\n    p = (u8 *) &stack + 0x2000;\n}\n";
    assert_eq!(rule.apply(scalar, "f", SUM_ASM, "")[0].1, "void f(void) {\n    p = (void *)((s32) &stack + 0x2000);\n}\n");
    // the sum folded into the symbol, another constant, no assembly at all, and an access
    assert!(rule.apply(source, "f", "addiu $t6, $t6, %lo(stack + 0x2000)\n", "").is_empty());
    assert!(rule.apply(source, "f", &SUM_ASM.replace("0x2000", "0x20001"), "").is_empty());
    assert!(rule.apply(source, "f", "", "").is_empty());
    assert!(rule.apply("void f(void) {\n    x = *(stack + 0x2000);\n    y = *(s32 *)(stack + 0x2000);\n}\n", "f", SUM_ASM, "").is_empty());
}

#[test]
fn a_captured_text_is_literal_and_a_count_is_not_a_group() {
    use decomprepair_engine::modules::rules::fill_asm_slots;
    let chars = |s: &str| s.chars().collect::<Vec<char>>();
    let got: String = fill_asm_slots(&chars(r"^\w{2} {v}$"), |_| chars("a.b")).iter().collect();
    assert_eq!(got, r"^\w{2} a\.b$");
}

#[test]
fn an_asm_matches_guard_that_cannot_work_is_refused_with_a_sentence() {
    let with = |guard: &str| rule_with(|m| {
        m.retain(|(k, _)| k != "sites");
        m.push(("sites".into(), site_with(&format!(r#"{{"where": [{{"asm_matches": {guard}}}]}}"#))));
    });
    assert_eq!(rf::problems(&with(r#""addiu .*, {v}""#)), Vec::<String>::new());
    refused(&with("3"), "is a regex on the target's assembly");
    refused(&with(r#""{nope}""#), "names {nope}");
    refused(&with(r#""(""#), "\"asm_matches\" is not a valid regular expression");
    refused(&with(r#""(?:a+)+b""#), "\"asm_matches\" repeats");
    refused(&with(r#""a*""#), "\"asm_matches\" matches the empty text");
}

// `offset_of_member`: where a member starts in the record a variable is, points at or is an array of, lent as a number
#[test]
fn offset_of_member_lends_the_bytes_a_member_starts_at() {
    let site = |guards: &str| format!(r#"{{"match": "\\b(?P<v>\\w+)(?:\\[0\\]\\.|->|\\.)(?P<m>\\w+) = 1;", "where": [{guards}], "replace": "at({{=k:x}});"}}"#);
    let run = |guards: &str, body: &str| {
        let source = format!("typedef struct {{ u8 pad0; u8 id; s8 fixed; u8 pad3; f32 time; u8 *p; u8 tail[4]; }} R;\ntypedef struct {{ s32 a : 3; s32 b; }} B;\nextern R T[];\nextern R one;\nextern B bits;\nvoid f(R *r) {{\n    {body}\n}}\n");
        only_child(&with_sites(&site(guards)), &source, "").map(|c| c.rsplit_once("{\n    ").unwrap().1.strip_suffix("\n}\n").unwrap().to_string())
    };
    let plain = r#"{"offset_of_member": {"base": "v", "member": "m", "as": "k"}}"#;
    // an array of records, one record, a pointer to one
    assert_eq!(run(plain, "T[0].fixed = 1;").unwrap(), "at(0x2);");
    assert_eq!(run(plain, "one.time = 1;").unwrap(), "at(0x4);");
    assert_eq!(run(plain, "r->p = 1;").unwrap(), "at(0x8);");
    assert_eq!(run(plain, "r->pad0 = 1;").unwrap(), "at(0x0);");
    // no such member, no such variable, a record whose members cannot be placed
    assert!(run(plain, "T[0].gone = 1;").is_none() && run(plain, "U[0].id = 1;").is_none() && run(plain, "bits.b = 1;").is_none());
    // "type": how the member's declaration reads; its groups are lent, and the number is one for `number_holds`
    let typed = r#"{"offset_of_member": {"base": "v", "member": "m", "as": "k", "type": "(?P<ty>[su]8|f32)"}}, {"number_holds": "k > 1"}"#;
    assert_eq!(run(typed, "T[0].fixed = 1;").unwrap(), "at(0x2);");
    assert!(run(typed, "T[0].id = 1;").is_none() && run(typed, "T[0].tail = 1;").is_none() && run(typed, "r->p = 1;").is_none());
    let lends = with_sites(r#"{"match": "\\b(?P<v>\\w+)\\[0\\]\\.(?P<m>\\w+)", "where": [{"offset_of_member": {"base": "v", "member": "m", "as": "k", "type": "(?P<ty>\\w+)"}}], "declare_above": "extern {type_of:ty} at_{=k};", "replace": "at_{=k}"}"#);
    let child = only_child(&lends, "typedef struct { u8 a; s8 b; } R;\nextern R T[];\nvoid f(void) {\n    T[0].b = 1;\n}\n", "").unwrap();
    assert!(child.ends_with("extern s8 at_1;\nvoid f(void) {\n    at_1 = 1;\n}\n"), "{child}");
    let guard = |spec: &str| with_site(&format!(r#"{{"where": [{{"offset_of_member": {spec}}}]}}"#));
    assert_eq!(rf::problems(&guard(r#"{"base": "v", "member": "v", "as": "k"}"#)), Vec::<String>::new());
    refused(&guard(r#"{"base": "nope", "member": "v", "as": "k"}"#), "\"offset_of_member\" is");
    refused(&guard(r#"{"base": "v", "member": "v"}"#), "\"offset_of_member\" is");
    // a name the pattern already has would hide the number
    refused(&guard(r#"{"base": "v", "member": "v", "as": "v"}"#), "\"offset_of_member\" is");
    refused(&guard(r#"{"base": "v", "member": "v", "as": "k", "type": "("}"#), "\"offset_of_member\" is");
    refused(&guard(r#"{"base": "v", "member": "v", "as": "k", "more": 1}"#), "\"offset_of_member\" is");
}

// `member_declared_as` with a chain of members as its base: the record the last of them is or points at
#[test]
fn member_declared_as_follows_a_chain_of_members() {
    let rule = with_sites(r#"{"match": "\\bR\\((?P<b>[\\w.> -]+), (?P<m>\\w+)\\);", "where": [{"member_declared_as": {"base": "b", "member": "m", "type": "(?P<t>f32|\\w+ \\*)"}}], "replace": "ok({type_of:t});"}"#);
    let run = |call: &str| {
        let source = format!("typedef struct {{ u8 pad[0x3C]; f32 length; }} Motion;\ntypedef struct {{ Motion *motion; Motion own; s32 n; }} Hull;\ntypedef struct {{ Hull *hull; Hull **far; }} Craft;\nextern Craft *craft;\nvoid f(Craft one) {{\n    {call}\n}}\n");
        only_child(&rule, &source, "").map(|c| c.rsplit_once("{\n    ").unwrap().1.strip_suffix("\n}\n").unwrap().to_string())
    };
    assert_eq!(run("R(craft, hull);").unwrap(), "ok(Hull *);");
    assert_eq!(run("R(craft->hull, motion);").unwrap(), "ok(Motion *);");
    assert_eq!(run("R(craft->hull->motion, length);").unwrap(), "ok(f32);");
    assert_eq!(run("R(one.hull->own, length);").unwrap(), "ok(f32);");
    assert_eq!(run("R(craft -> hull, motion);").unwrap(), "ok(Motion *);");
    // a link that is no record (an integer, a pointer to a pointer), one the record lacks, a type that reads otherwise
    assert!(run("R(craft->hull->n, length);").is_none() && run("R(craft->far, motion);").is_none() && run("R(craft->gone, motion);").is_none());
    assert!(run("R(craft->hull, n);").is_none() && run("R(gone->hull, motion);").is_none());
}

#[test]
fn a_quotients_operands_are_staged_before_the_vector_copies() {
    let rule = shipped("quotient_operands_staged_before_vector_copies");
    let asm = "glabel f\n/* 0 80001000 46020003 */  div.s      $f0, $f0, $f2\nendlabel f\n";
    let source = "typedef struct { u8 pad0[0x3C]; f32 length; } Motion;\ntypedef struct { f32 x; f32 speed; f32 z; } Body;\ntypedef struct { Motion *motion; } Hull;\ntypedef struct { Hull *hull; Body *body; } Craft;\nextern Craft *D;\nf32 f(void) {\n    f32 a[2];\n    f32 c[2];\n    f32 rate;\n\n    rate = D->hull->motion->length / (2.0f * D->body->speed);\n    a[0] = D->body->x;\n    a[1] = D->body->z;\n    c[0] = D->body->x;\n    c[1] = D->body->z;\n    return rate + g(a, c);\n}\n";
    let child = only_child(&rule, source, asm).unwrap();
    assert!(child.ends_with("    f32 rate;\n\n    Motion *__operand_motion; f32 __divisor_speed;\n    __operand_motion = D->hull->motion;\n    __divisor_speed = D->body->speed;\n    a[0] = D->body->x;\n    a[1] = D->body->z;\n    c[0] = D->body->x;\n    rate = __operand_motion->length / (2.0f * __divisor_speed);\n    c[1] = D->body->z;\n    return rate + g(a, c);\n}\n"), "{child}");
    // done already, three stores only, a divisor that is no float, a target that never divides: no child
    assert!(only_child(&rule, &child, asm).is_none());
    assert!(only_child(&rule, &source.replace("    c[1] = D->body->z;\n", ""), asm).is_none());
    assert!(only_child(&rule, &source.replace("f32 speed", "s32 speed"), asm).is_none());
    assert!(only_child(&rule, source, ASM).is_none());
}

// `stage_before_nearest`: a statement on a line of its own before the line the site's `nearest` match starts
#[test]
fn stage_before_nearest_puts_a_statement_before_the_nearest_match() {
    let rule = with_sites(r#"{"match": "\\bg\\((?P<e>[^;()]+), (?P<v>@IDENT@)\\);", "nearest": "^[ \\t]*{v} = (?P<load>[^;=]+);", "declare": "s32 __{v};", "stage_before_nearest": "__{v} = {e};", "replace": "g(__{v}, {v});"}"#);
    let run = |body: &str| only_child(&rule, &format!("void f(S *p, S *q) {{\n    s32 v;\n    s32 w;\n\n{body}}}\n"), "").map(|c| c.split_once("s32 w;\n").unwrap().1.strip_suffix("}\n").unwrap().to_string());
    // before the line that set the local, with that line's indentation, however deep the site stands
    assert_eq!(run("    h();\n    v = p->a;\n    if (v) {\n        g(q->x + 1, v);\n    }\n").unwrap(), "\n    s32 __v;\n    h();\n    __v = q->x + 1;\n    v = p->a;\n    if (v) {\n        g(__v, v);\n    }\n");
    assert_eq!(run("    if (p) {\n        v = p->a;\n        g(q->x, v);\n    }\n").unwrap(), "\n    s32 __v;\n    if (p) {\n        __v = q->x;\n        v = p->a;\n        g(__v, v);\n    }\n");
    // two sites at one nearest match: both lines, in the order of the sites, and the same text once
    assert_eq!(run("    v = p->a;\n    g(q->x, v);\n    g(q->y, v);\n    g(q->x, v);\n").unwrap(), "\n    s32 __v;\n    __v = q->x;\n    __v = q->y;\n    v = p->a;\n    g(__v, v);\n    g(__v, v);\n    g(__v, v);\n");
    // no nearest match on every path, or one that does not start its line: the site is left alone
    assert!(run("    if (p) {\n        v = p->a;\n    }\n    g(q->x, v);\n").is_none());
    assert!(run("    h(); v = p->a;\n    g(q->x, v);\n").is_none());
    refused(&with_site(r#"{"stage_before_nearest": "x = 1;"}"#), "\"stage_before_nearest\" is one statement");
    refused(&with_site(r#"{"nearest": "^{v} = 1;", "stage_before_nearest": "x = 1"}"#), "\"stage_before_nearest\" is one statement");
    refused(&with_site(r#"{"nearest": "^{v} = 1;", "stage_before_nearest": "{nope} = 1;"}"#), "\"stage_before_nearest\" names {nope}");
    assert_eq!(rf::problems(&with_site(r#"{"nearest": "^{v} = (?P<k>1);", "stage_before_nearest": "x = {k};"}"#)), Vec::<String>::new());
}

#[test]
fn a_guarded_arms_numerators_are_staged_before_the_test() {
    let rule = shipped("guarded_quotient_numerators_staged_before_test");
    let asm = "glabel f\n/* 0 80001000 46020003 */  div.s      $f0, $f0, $f2\nendlabel f\n";
    let source = "void f(f32 a, f32 b, f32 *px, f32 *py) {\n    f32 t;\n\n    t = (M[3] * a) + M[7];\n    if (t != 0.0f) {\n        *py = ((M[1] * a) + (M[5] * b)) / t;\n        *px = ((((M[0] * a) + M[4]) / t) * K) + C;\n        return;\n    }\n    *px = 10.0f;\n}\n";
    let child = only_child(&rule, source, asm).unwrap();
    assert!(child.ends_with("    f32 t;\n\n    f32 __numerator_py;\n    f32 __numerator_px;\n    __numerator_py = ((M[1] * a) + (M[5] * b));\n    __numerator_px = ((M[0] * a) + M[4]);\n    t = (M[3] * a) + M[7];\n    if (t != 0.0f) {\n        *py = __numerator_py / t;\n        *px = ((__numerator_px / t) * K) + C;\n        return;\n    }\n    *px = 10.0f;\n}\n"), "{child}");
    // done already, a quotient outside the arm, a numerator that reads the divisor, an integer divisor, no divide: no child
    assert!(only_child(&rule, &child, asm).is_none());
    assert!(only_child(&rule, &source.replace("    if (t != 0.0f) {\n", "    if (t != 0.0f) {\n    }\n    {\n"), asm).is_none());
    assert!(only_child(&rule, &source.replace("(M[1] * a)", "(t * a)").replace("(M[0] * a)", "(t * a)"), asm).is_none());
    assert!(only_child(&rule, &source.replace("    f32 t;", "    s32 t;"), asm).is_none());
    assert!(only_child(&rule, source, ASM).is_none());
}

// `{=expression}` in `asm_matches`: the target names a symbol whose address the site works out
#[test]
fn asm_matches_takes_a_number_worked_out_from_the_site() {
    let rule = shipped("first_record_member_as_address_extern");
    let asm = "glabel f\n/* 0 80001000 3C028015 */  lui        $v0, %hi(D_80151C02)\n/* 4 80001004 80421C02 */  lb         $v0, %lo(D_80151C02)($v0)\n/* 8 80001008 3C018015 */  lui        $at, %hi(D_80151C01)\n/* C 8000100C A0241C01 */  sb         $a0, %lo(D_80151C01)($at)\nendlabel f\n";
    let source = "typedef struct { u8 pad0; u8 id; s8 fixed; u8 pad3; f32 time; u8 pad8[0x2C0]; } Racer;\nextern Racer D_80151C00[];\nvoid f(s32 i) {\n    if (i == 0 && D_80151C00[0].fixed == 0) {\n        D_80151C00[0].id = 7;\n    }\n    g(D_80151C00[i].id, D_80151C00[0].time, D_80151C00[0].pad0);\n}\n";
    let out = rule.apply(source, "f", asm, "");
    let all = &out.iter().find(|c| c.0 == "first_record_member_as_address_extern").unwrap().1;
    // the indexed read, the member the target does not name and the one at the array's own address stay
    assert!(all.contains("extern s8 D_80151C02;\n") && all.contains("extern u8 D_80151C01;\n"), "{all}");
    assert!(all.ends_with("void f(s32 i) {\n    if (i == 0 && D_80151C02 == 0) {\n        D_80151C01 = 7;\n    }\n    g(D_80151C00[i].id, D_80151C00[0].time, D_80151C00[0].pad0);\n}\n"), "{all}");
    assert_eq!(out.iter().filter(|c| c.0 == "first_record_member_as_address_extern_one").count(), 2);
    // a target that names neither address, a member that is an array, and a rewritten function: no child
    assert!(rule.apply(source, "f", ASM, "").is_empty());
    assert!(rule.apply(&source.replace("s8 fixed", "s8 fixed[1]").replace("u8 id", "u8 id[1]"), "f", asm, "").is_empty());
    assert!(rule.apply(all, "f", asm, "").is_empty());
    let with = |pattern: &str| with_site(&format!(r#"{{"where": [{{"asm_matches": "{pattern}"}}]}}"#));
    assert_eq!(rf::problems(&with("%lo\\\\(D_{=hex(v) + 4:08X}\\\\)")), Vec::<String>::new());
    refused(&with("%lo\\\\(D_{=hex(nope) + 4:08X}\\\\)"), "\"asm_matches\" has {=hex(nope) + 4}");
}

const UNALIGNED: &str = "void f(s32 arg0, s32 arg1) {\n    s32 sp0;\n    s32 temp;\n\n    sp0 = M2C_UNALIGNED32(M2C_FIELD(arg1, M2C_UNK *, 0));\n    M2C_FIELD(arg0, M2C_UNK *, 0x334) = M2C_UNALIGNED32(M2C_FIELD(((arg1 * 0x10) + D_800BD0A8), M2C_UNK *, 8));\n    temp = M2C_UNALIGNED32(arg1) + g(arg0);\n    if ((arg0 != arg1) || (M2C_FIELD(arg0, M2C_UNK *, 0) = M2C_UNALIGNED32(M2C_FIELD(arg1, u16 *, 0)), temp)) {\n        g(temp);\n    }\n}\n";
const UNALIGNED_ASM: &str = "glabel f\n/* 0 80001000 88A20000 */  lwl        $v0, 0x0($a1)\n/* 4 80001004 98A20003 */  lwr        $v0, 0x3($a1)\n/* 8 80001008 A8820000 */  swl        $v0, 0x0($a0)\n/* C 8000100C B8820003 */  swr        $v0, 0x3($a0)\nendlabel f\n";

#[test]
fn the_unaligned_word_rule_writes_m2cs_macro_as_a_four_byte_struct_copy() {
    let rule = shipped("unaligned_word_copy");
    let out = rule.apply(UNALIGNED, "f", UNALIGNED_ASM, "");
    let all = &out[0];
    assert_eq!(all.0, "unaligned_word_copy");
    // (the struct goes in front of the function once, whatever the number of sites)
    assert!(all.1.starts_with("typedef struct { char b[4]; } M2C_UNALIGNED_WORD;\nvoid f("), "{}", all.1);
    assert_eq!(all.1.matches("typedef struct").count(), 1, "{}", all.1);
    // a load into a local m2c made up for a struct copied through the stack is a copy too
    assert!(all.1.contains("    *(M2C_UNALIGNED_WORD *)&(sp0) = *(M2C_UNALIGNED_WORD *)&(M2C_FIELD(arg1, M2C_UNK *, 0));"), "{}", all.1);
    // nested parentheses in the place read
    assert!(all.1.contains("    *(M2C_UNALIGNED_WORD *)&(M2C_FIELD(arg0, M2C_UNK *, 0x334)) = *(M2C_UNALIGNED_WORD *)&(M2C_FIELD(((arg1 * 0x10) + D_800BD0A8), M2C_UNK *, 8));"), "{}", all.1);
    // a macro that is part of a larger expression, or inside a condition, is not a whole statement: left alone
    assert!(all.1.contains("temp = M2C_UNALIGNED32(arg1) + g(arg0);"), "{}", all.1);
    assert!(all.1.contains("(M2C_FIELD(arg0, M2C_UNK *, 0) = M2C_UNALIGNED32(M2C_FIELD(arg1, u16 *, 0)), temp)"), "{}", all.1);
    let families: Vec<&str> = out.iter().map(|(f, _)| f.as_str()).collect();
    assert_eq!(families, ["unaligned_word_copy", "unaligned_word_copy_one", "unaligned_word_copy_one"]);
    // a source or header that declares the struct already gets no second one
    let declared = format!("typedef struct {{ char b[4]; }} M2C_UNALIGNED_WORD;\n{UNALIGNED}");
    assert_eq!(rule.apply(&declared, "f", UNALIGNED_ASM, "")[0].1.matches("typedef struct").count(), 1);
    // without an unaligned load or store in the target the rule does nothing
    assert!(rule.apply(UNALIGNED, "f", "glabel f\n/* 0 80001000 8CA20000 */  lw         $v0, 0x0($a1)\nendlabel f\n", "").is_empty());
}

// `"in": "signature"`: a site reads the function's parameter list, not its body

#[test]
fn a_site_in_the_signature_never_reads_the_body() {
    let rule = |place: &str| {
        let text = format!(r#"{{"schema": 1, "id": "sig", "families": ["sig"],
          "sites": [{{"in": "{place}", "match": "\\bvolatile\\s+(?P<t>s32)\\s+(?P<n>@IDENT@)", "replace": "{{t}} {{n}}"}}],
          "children": {{"all": "sig"}}}}"#);
        rf::compile_rule(&json::parse(&text).unwrap(), "sig.json").unwrap()
    };
    let source = "void f(volatile s32 a, s32 b) {\n    volatile s32 c;\n    c = a;\n}\n";
    let got = rule("signature").apply(source, "f", "", "");
    assert_eq!(got, [("sig".to_string(), "void f(s32 a, s32 b) {\n    volatile s32 c;\n    c = a;\n}\n".to_string())]);
    // read as the body (the default), the same pattern finds only the local
    let body = rule("body").apply(source, "f", "", "");
    assert_eq!(body[0].1, "void f(volatile s32 a, s32 b) {\n    s32 c;\n    c = a;\n}\n");
    // a function-pointer parameter's parentheses nest inside the list
    let nested = "void f(void (*cb)(s32), volatile s32 a) {\n}\n";
    assert_eq!(rule("signature").apply(nested, "f", "", "")[0].1, "void f(void (*cb)(s32), s32 a) {\n}\n");
    let none = "void f(void) {\n    volatile s32 c;\n}\n";
    assert!(rule("signature").apply(none, "f", "", "").is_empty());
}

// `"in": "declarations"` and `"return_type"`: a change to the body that needs the prototype or the return type with it

#[test]
fn a_site_reads_the_declarations_before_the_function_and_its_return_type() {
    let text = r#"{"schema": 1, "id": "places", "families": ["places"], "sites": [
      {"in": "declarations", "match": "\\bg\\(void\\)", "replace": "g(s32)"},
      {"in": "return_type", "match": "\\bvoid\\b", "replace": "s32"},
      {"match": "\\bg\\(\\)", "replace": "g(a)"}],
      "children": {"all": "places"}}"#;
    let rule = rf::compile_rule(&json::parse(text).unwrap(), "places.json").unwrap();
    let source = "void g(void);\nvoid f(s32 a) {\n    g();\n}\n";
    assert_eq!(rule.apply(source, "f", "", "")[0].1, "void g(s32);\ns32 f(s32 a) {\n    g(a);\n}\n");
    for place in ["declarations", "return_type"] {
        assert_eq!(rf::problems(&with_place(&format!("\"{place}\""))), Vec::<String>::new());
    }
}

fn with_place(place: &str) -> Json {
    rule_with(|m| {
        m.retain(|(k, _)| k != "sites");
        m.push(("sites".into(), site_with(&format!(r#"{{"in": {place}}}"#))));
    })
}

#[test]
fn a_site_reads_the_inline_helpers_the_function_calls() {
    let text = r#"{"schema": 1, "id": "help", "families": ["help"], "sites": [
      {"in": "helpers", "match": "\\ba \\+ b\\b", "replace": "b + a"}], "children": {"all": "help"}}"#;
    let rule = rf::compile_rule(&json::parse(text).unwrap(), "help.json").unwrap();
    let source = "static inline s32 h(s32 a, s32 b) {\n    return a + b;\n}\ns32 other(s32 a, s32 b) {\n    return a + b;\n}\nvoid f(s32 a, s32 b) {\n    g(h(a, b), other(a, b), a + b);\n}\n";
    let got = rule.apply(source, "f", "", "");
    assert_eq!(got[0].1, source.replacen("a + b", "b + a", 1));
}

#[test]
fn a_site_reads_the_function_like_macros_the_function_uses() {
    let text = r#"{"schema": 1, "id": "mac", "families": ["mac"], "sites": [
      {"in": "macros", "match": "\\(a\\) \\| \\(b\\)", "replace": "(b) | (a)"}], "children": {"all": "mac"}}"#;
    let rule = rf::compile_rule(&json::parse(text).unwrap(), "mac.json").unwrap();
    let source = "#define USED(a, b) \\\n    ((a) | (b))\n#define UNUSED(a, b) ((a) | (b))\nvoid f(s32 a, s32 b) {\n    g(USED(a, b), (a) | (b));\n}\n";
    let got = rule.apply(source, "f", "", "");
    assert_eq!(got[0].1, source.replacen("((a) | (b))", "((b) | (a))", 1));
}

#[test]
fn declared_type_can_ask_for_a_64_bit_integer() {
    let text = r#"{"schema": 1, "id": "wide", "families": ["wide"], "sites": [
      {"match": "\\b(?P<v>@IDENT@) & (?P<k>0x[0-9A-F]+)", "where": [{"declared_type": {"group": "v", "kind": "int64"}}],
       "replace": "(s32){v} & {k}"}], "children": {"all": "wide"}}"#;
    let rule = rf::compile_rule(&json::parse(text).unwrap(), "wide.json").unwrap();
    for wide in ["s64", "u64", "long long", "unsigned long long"] {
        let got = rule.apply(&format!("void f({wide} a) {{\n    if (a & 0x7FF) g();\n}}\n"), "f", "", "");
        assert!(got[0].1.contains("(s32)a & 0x7FF"), "{wide}");
    }
    assert!(rule.apply("void f(s32 a) {\n    if (a & 0x7FF) g();\n}\n", "f", "", "").is_empty());
}

#[test]
fn declared_type_reads_a_later_name_of_a_comma_declaration() {
    let text = r#"{"schema": 1, "id": "wide", "families": ["wide"], "sites": [
      {"match": "\\b(?P<v>@IDENT@) & (?P<k>0x[0-9A-F]+)", "where": [{"declared_type": {"group": "v", "kind": "integer"}}],
       "replace": "(s32){v} & {k}"}], "children": {"all": "wide"}}"#;
    let rule = rf::compile_rule(&json::parse(text).unwrap(), "wide.json").unwrap();
    assert!(!rule.apply("void f(void) {\n    u32 t0, d;\n\n    if (d & 0x7FF) g();\n}\n", "f", "", "").is_empty());
    assert!(!rule.apply("void f(void) {\n    s32 *p, n;\n\n    if (n & 0x7FF) g();\n}\n", "f", "", "").is_empty());
    assert!(rule.apply("void f(void) {\n    s32 n, *p;\n\n    if (p & 0x7FF) g();\n}\n", "f", "", "").is_empty());
}

#[test]
fn a_site_place_that_is_not_known_is_refused_with_a_sentence() {
    let with = |place: &str| rule_with(|m| {
        m.retain(|(k, _)| k != "sites");
        m.push(("sites".into(), site_with(&format!(r#"{{"in": {place}}}"#))));
    });
    assert_eq!(rf::problems(&with(r#""signature""#)), Vec::<String>::new());
    assert_eq!(rf::problems(&with(r#""body""#)), Vec::<String>::new());
    refused(&with(r#""header""#), "\"in\" must be");
    refused(&with("3"), "\"in\" must be");
}

#[test]
fn the_parameter_volatile_rule_drops_the_parameters_own_qualifier_only() {
    let rule = shipped("parameter_volatile_plain");
    let source = "s32 f(void *volatile arg0, volatile s32 arg1) {\n    volatile s32 local;\n    return g(arg0, arg1);\n}\n";
    let got = rule.apply(source, "f", "", "");
    let names: Vec<&str> = got.iter().map(|(f, _)| f.as_str()).collect();
    assert_eq!(names, ["parameter_volatile_plain", "parameter_volatile_plain_one", "parameter_volatile_plain_one"]);
    let body = "    volatile s32 local;\n    return g(arg0, arg1);\n}\n";
    assert_eq!(got[0].1, format!("s32 f(void *arg0, s32 arg1) {{\n{body}"));
    assert_eq!(got[1].1, format!("s32 f(void *arg0, volatile s32 arg1) {{\n{body}"));
    assert_eq!(got[2].1, format!("s32 f(void *volatile arg0, s32 arg1) {{\n{body}"));
    // the spacing `void * volatile arg0` and a lone parameter
    assert_eq!(rule.apply("void f(void * volatile a) {\n}\n", "f", "", "")[0].1, "void f(void *a) {\n}\n");
    // a pointee's qualifier is a real type; and a plain signature gives no child
    assert!(rule.apply("void f(volatile s32 *a, volatile u8 *volatile *b2) {\n    *a = 1;\n}\n", "f", "", "").len() <= 1);
    assert!(rule.apply("void f(volatile s32 *a) {\n    *a = 1;\n}\n", "f", "", "").is_empty());
    assert!(rule.apply("void f(s32 a) {\n    volatile s32 b;\n}\n", "f", "", "").is_empty());
}

// a template writes a group's text from the source: the blanked copy is only what the pattern reads

fn rule_of(sites: &str) -> rf::Rule {
    let text = format!(r#"{{"schema": 1, "id": "keep", "families": ["keep"], "sites": [{sites}], "children": {{"all": "keep"}}}}"#);
    rf::compile_rule(&json::parse(&text).unwrap(), "keep.json").unwrap()
}

/// `if (C) { CALL; }` as `C ? CALL : 0;`
const GUARD_SITE: &str = r#"{"match": "\\bif\\s*\\((?P<c>[^;{}]*?)\\)\\s*\\{(?P<call>[^;{}]*);\\s*\\}", "replace": "{c:strip} ? {call:strip} : 0;"}"#;

fn only(rule: &rf::Rule, body: &str) -> Option<String> {
    let mut got = rule.apply(&format!("void f(s32 a) {{\n{body}}}\n"), "f", "", "");
    assert!(got.len() <= 1);
    got.pop().map(|(_, t)| t.strip_prefix("void f(s32 a) {\n").unwrap().strip_suffix("}\n").unwrap().to_string())
}

#[test]
fn a_captured_literal_or_comment_is_written_back_unchanged() {
    let rule = rule_of(GUARD_SITE);
    let is = |body: &str, want: &str| assert_eq!(only(&rule, body).as_deref(), Some(want), "{body}");
    is("    if (a) { log(\"x; } \\\" %d\", 1); }\n", "    a ? log(\"x; } \\\" %d\", 1) : 0;\n");
    is("    if (a) { put('}', '\\''); }\n", "    a ? put('}', '\\'') : 0;\n");
    is("    if (a) { put(1 /* one; */, 2); }\n", "    a ? put(1 /* one; */, 2) : 0;\n");
    // a literal at the very edge of a stripped group, after text of other widths and before a second site
    is("    s = \"\u{e9}\u{3042}\"; if (*p == 'q') { g(\"1\"); }\n    if (a) { g(\"22\"); }\n", "    s = \"\u{e9}\u{3042}\"; *p == 'q' ? g(\"1\") : 0;\n    a ? g(\"22\") : 0;\n");
    // a comment at the edge goes with the blanks around it: `//` would hide what the template writes next
    is("    if (a // why\n        ) { g(); /* done */ }\n", "    a ? g() : 0;\n");
}

#[test]
fn a_line_comment_never_hides_the_template() {
    let rule = rule_of(r#"{"match": "\\bx = (?P<v>[^;]*);", "replace": "y = {v};"}"#);
    assert_eq!(only(&rule, "    x = a // why\n;\n").as_deref(), Some("    y = a // why\n;\n"));
    // the comment runs to the end of the group, whose newline is outside it
    let line = rule_of(r#"{"match": "\\bx = (?P<v>[^;\\n]*)\\n\\s*;", "replace": "y = {v};"}"#);
    assert_eq!(only(&line, "    x = a // why\n    ;\n").as_deref(), Some("    y = a       ;\n"));
}

#[test]
fn a_literal_no_group_carries_makes_no_child() {
    // outside every group, read as the blanks before an argument, cut by a group's edge
    assert_eq!(only(&rule_of(r#"{"match": "\\bg\\(\\s*\\);", "replace": "h();"}"#), "    g(\"a\");\n"), None);
    assert_eq!(only(&rule_of(r#"{"match": "\\bx =\\s*(?P<v>[^;]+);", "replace": "y = {v};"}"#), "    x = \"abc\";\n"), None);
    assert_eq!(only(&rule_of(r#"{"match": "\\bx = (?P<v>[^;]+);", "replace": "y = 0;"}"#), "    x = 'a';\n"), None);
    // two literals of one length are one text to a repeated group, and the second would be lost
    let twice = rule_of(r#"{"match": "\\bif \\((?P<c>[^;{}]*)\\) \\{ g\\(\\); \\}\\s*if \\((?P=c)\\) \\{ h\\(\\); \\}", "replace": "if ({c}) { g(); h(); }"}"#);
    assert_eq!(only(&twice, "    if (a == 'a') { g(); }\n    if (a == 'b') { h(); }\n"), None);
    assert!(only(&twice, "    if (a == 1) { g(); }\n    if (a == 1) { h(); }\n").is_some());
}

#[test]
fn a_guard_compares_the_literals_themselves() {
    let rule = |guard: &str| rule_of(&format!(r#"{{"match": "\\bp\\((?P<x>[^;,]*),(?P<y>[^;,]*)\\);", "where": [{{{guard}}}], "replace": "q({{x:strip}}, {{y:strip}});"}}"#));
    let (same, other) = ("    p('a', 'a');\n", "    p('a', 'b');\n");
    let equals = rule(r#""group_equals_any": {"group": "x", "of": ["y"]}"#);
    assert!(only(&equals, same).is_some());
    assert_eq!(only(&equals, other), None);
    let differs = rule(r#""group_differs": {"group": "x", "from": ["y"]}"#);
    assert_eq!(only(&differs, same), None);
    assert_eq!(only(&differs, other).as_deref(), Some("    q('a', 'b');\n"));
}

#[test]
fn a_signature_site_keeps_its_comment() {
    let rule = rule_of(r#"{"in": "signature", "match": "\\bvolatile (?P<rest>[^,)]*)", "replace": "{rest}"}, {"match": "\\bx = (?P<v>[^;]*);", "replace": "y = {v};"}"#);
    let got = rule.apply("/* \u{3042} \"*/ void f(volatile s32 a /* who */, s32 b) {\n    x = g(\"s\");\n}\n", "f", "", "");
    assert_eq!(got[0].1, "/* \u{3042} \"*/ void f(s32 a /* who */, s32 b) {\n    y = g(\"s\");\n}\n");
}

#[test]
fn rules_that_carry_statements_keep_their_strings() {
    // the else arm's statements and the guarded call
    let source = "void f(void) {\n    if (a) {\n        g(\"then\", 1);\n    } else {\n        log(\"else %d\", 1); // why\n        b = 'x';\n    }\n    if (c == 2) {\n        h(\"tail\");\n    }\n    k();\n}\n";
    let asm = "j .L1\nnop\njal h\nnop\n.L1:\njr $ra\n";
    let want = "void f(void) {\n    if (a) {\n        g(\"then\", 1);\n    } else {\n        log(\"else %d\", 1); // why\n        b = 'x';\n    if (c == 2) {\n        h(\"tail\");\n    }\n    }\n    k();\n}\n";
    let rule = shipped("join_guard_into_else_arm");
    assert_eq!(rule.apply(source, "f", asm, ""), [("join_guard_into_else_arm".to_string(), want.to_string())]);
    assert!(rule.apply(source, "f", "jal h\nnop\njr $ra\n", "").is_empty());
    // the span between a test and the subscript it proves
    let source = "void f(void) {\n    if (T[i].m == G) {\n        x = 1;\n        g(buf, \"%s%s\", U[T[i].m]);\n    }\n}\n";
    let got = shipped("equal_global_table_index").apply(source, "f", "", "");
    assert_eq!(got, [("equal_global_table_index".to_string(), source.replace("U[T[i].m]", "U[G]"))]);
    assert!(shipped("equal_global_table_index").apply(&source.replace("x = 1;", "G = 1;"), "f", "", "").is_empty());
}

#[test]
fn a_guarded_assert_call_becomes_the_sdks_ternary() {
    let rule = shipped("assert_ternary_guard");
    let of = |c: &str, asm: &str| {
        let source = format!("void f(void) {{\n    if ({c}) {{\n        fail(\"n <= MAX\", \"a.c\", 0x1AE);\n    }}\n}}\n");
        rule.apply(&source, "f", asm, "").pop().map(|(_, t)| t.lines().nth(1).unwrap().trim().to_string())
    };
    let int = "slt $at, $t0, $t1\nbeqz $at, .L1\njal fail\n";
    let is = |c: &str, want: &str| assert_eq!(of(c, int).as_deref(), Some(format!("(({want}) ? ((void)0) : fail(\"n <= MAX\", \"a.c\", 0x1AE));").as_str()), "{c}");
    is("n > MAX", "n <= MAX");
    is("p->n < 4", "p->n >= 4");
    is("n >= p->max", "n < p->max");
    is("n <= 0", "n > 0");
    is("n == 0", "n != 0");
    is("n != t[1].m", "n == t[1].m");
    // a condition whose opposite is not the one operator turned round, and a literal the pattern cannot see
    for c in ["p->n", "a = b > c", "a == b > c", "a ? b : c > d", "a ^ b > c", "a > b && c", "c == 'a'", "!a", "a >> 3"] {
        assert_eq!(of(c, int), None, "{c}");
    }
    // floats: `!(a > b)` is not `a <= b` when one is not a number
    assert_eq!(of("n > MAX", "c.lt.s $f0, $f2\nbc1f .L1\njal fail\n"), None);
}

// a mnemonic with a digit (`mtc1`, `lwc1`, `bc1f`) in a gate: the listing's op was read as letters and dots only, so such a
// gate never held and its rule silently made no child

#[test]
fn a_gate_on_a_mnemonic_with_a_digit_holds() {
    let rule = |gate: &str| {
        let text = format!(r#"{{"schema": 1, "id": "digit_gate", "families": ["digit_gate"], "gate": [{{"asm_has": {gate}}}],
          "sites": [{{"match": "^(?P<lead>[ \\t]*)(?P<v>@IDENT@)\\s*=\\s*(?P=v)\\s*\\+\\s*1\\s*;", "replace": "{{lead}}{{v}}++;"}}],
          "children": {{"all": "digit_gate"}}}}"#);
        rf::compile_rule(&json::parse(&text).unwrap(), "digit_gate.json").unwrap()
    };
    let asm = "glabel f\n/* 0 80001000 44804800 */  mtc1       $zero, $f9\n/* 4 80001004 C4400000 */  lwc1       $f0, 0($v0)\n/* 8 80001008 4500FFFF */  bc1f       .L80001000\n";
    let bare = "mtc1 $zero, $f9\nlwc1 $f0, 0($v0)\n";
    for op in ["mtc1", "lwc1", "bc1f"] {
        let gate = format!(r#"["{op}"]"#);
        assert_eq!(rule(&gate).apply(SOURCE, "f", asm, "").len(), 1, "{op}");
    }
    assert_eq!(rule(r#"["mtc1"]"#).apply(SOURCE, "f", bare, "").len(), 1);
    assert_eq!(rule(r#"[{"op": "mtc1", "argc": 2, "arg0": "$zero"}]"#).apply(SOURCE, "f", asm, "").len(), 1);
    // an op the listing lacks still shuts the gate
    assert!(rule(r#"["swc1"]"#).apply(SOURCE, "f", asm, "").is_empty());
}

#[test]
fn an_asm_capture_is_written_into_the_code_and_its_extern() {
    let text = r#"{"schema": 1, "id": "touch", "families": ["touch"], "sites": [
      {"match": "^(?P<lead>    )(?=g)", "where": [{"asm_matches": "^addiu (?P<r>\\$\\w+), (?P=r), %lo\\((?P<s>\\w+)\\)\\nlhu (?P=r), 0x0\\((?P=r)\\)$", "unnamed_in_body": "s"}],
       "replace": "{lead}(void)*(volatile u16 *)&{asm:s};\n{lead}"}], "children": {"all": "touch"},
      "prepend_unless_declared": {"pattern": "\\b{asm:s}\\b", "text": "extern u16 {asm:s};\n"}}"#;
    let rule = rf::compile_rule(&json::parse(text).unwrap(), "touch.json").unwrap();
    let asm = "addiu $v0, $v0, %lo(D_1)\nlhu $v0, 0x0($v0)\naddiu $v1, $v1, %lo(D_2)\nlhu $v1, 0x0($v1)\n";
    let got = rule.apply("void f(void) {\n    g();\n}\n", "f", asm, "");
    assert_eq!(got[0].1, "extern u16 D_1;\nvoid f(void) {\n    (void)*(volatile u16 *)&D_1;\n    g();\n}\n");
    // a symbol the body already names is passed over for the next
    let got = rule.apply("void f(void) {\n    g(D_1);\n}\n", "f", asm, "u16 D_2;\n");
    assert_eq!(got[0].1, "void f(void) {\n    (void)*(volatile u16 *)&D_2;\n    g(D_1);\n}\n");
}

#[test]
fn never_written_through_keeps_const_off_a_written_pointer() {
    use decomprepair_engine::modules::rules::never_written_through;
    let chars = |s: &str| s.chars().collect::<Vec<_>>();
    let body = "{ c = *src; *dst = c; if (src[0] != 0 && src != end) { src++; a = *src++; *d++ = a; } d = dst + 1; return dst; }";
    assert!(never_written_through(&chars(body), &chars("src")));
    assert!(never_written_through(&chars("{ x = M2C_FIELD(src, s32 *, 4); y = src->a + f(*src); }"), &chars("src")));
    assert!(!never_written_through(&chars(body), &chars("dst")));
    for bad in ["{ *p++ = 0; }", "{ p[1] = 0; }", "{ p->a += 2; }", "{ (*p)++; }", "{ p[0]--; }", "{ d = p; d[0] = 0; }",
                "{ u8 *d = p + 1; }", "{ f(p); }", "{ f(a, p + 4); }", "{ M2C_FIELD(p, s32 *, 0) = 1; }", "{ g(&p); }", "{ return p; }",
                "{ *(s32 *)(p + 4) = 1; }"] {
        assert!(!never_written_through(&chars(bad), &chars("p")), "{bad}");
    }
}

#[test]
fn row_table_retypes_the_extern_only_when_every_use_is_a_row_read() {
    let rule = rf::bundled().into_iter().find(|f| f.path.ends_with("flat_table_row_subscript.json")).unwrap();
    let rule = rf::compile_rule(&json::parse(&rule.text.unwrap()).unwrap(), "").unwrap();
    let run = |source: &str, header: &str| rule.apply(source, "f", "", header).into_iter().map(|c| c.1).collect::<Vec<_>>();
    let source = "extern u8 A[];\nextern s8 B[];\nextern u8 C[];\n\nint f(int p, int c) {\n    return A[p * 6 + c - 1] + B[C[p * 0x30] * 6 + c] + C[p * 0x30];\n}\n";
    let wanted = "extern u8 A[][6];\nextern s8 B[][6];\nextern u8 C[];\n\nint f(int p, int c) {\n    return A[p][c - 1] + B[C[p * 0x30]][c] + C[p * 0x30];\n}\n";
    assert_eq!(run(source, ""), vec![wanted.to_string()]);
    let m2c = "extern u8 T[];\nint f(int x, int y) {\n    return *(T + (x * 8)) + *(u8 *)((x * 8) + T + y);\n}\n";
    assert_eq!(run(m2c, ""), vec!["extern u8 T[][8];\nint f(int x, int y) {\n    return T[x][0] + T[x][y];\n}\n".to_string()]);
    assert!(run(m2c, "extern u8 T[];").is_empty());
    assert!(run(&m2c.replace("u8 T[]", "s16 T[]"), "").is_empty(), "a u8 cast on another element type");
    for other in ["g(T)", "T[x]", "T[x * 4]", "sizeof(T)", "s->a > T"] {
        assert!(run(&m2c.replace("return ", &format!("return {other} + ")), "").is_empty(), "{other}");
    }
    let floats = "extern f32 T[];\nf32 f(int k) {\n    return T[k * 3];\n}\n";
    assert_eq!(run(floats, ""), vec!["extern f32 T[][3];\nf32 f(int k) {\n    return T[k][0];\n}\n".to_string()]);
}

#[test]
fn a_row_table_that_cannot_work_is_refused_with_a_sentence() {
    let site = r#"[{"match": "(?P<t>\\w+)", "replace": "{t}", "row_table": {"table": "t", "row": "k"}}]"#;
    refused(&rule_with(|m| set(m, "sites", site)), "\"row_table\" is {");
}

#[test]
fn balanced_tokens_take_nested_groups_and_nothing_unbalanced() {
    let text = r#"{"schema": 1, "id": "nest", "families": ["nest"], "sites": [
      {"match": "=\\s*(?P<e>@PARENS@)\\s*\\*\\s*(?P<t>@IDENT@)\\s*;", "replace": "= {t} * {e};"},
      {"match": "if \\(c\\) \\{(?P<body>@BODY@)\\}", "replace": "if (!c) return;{body}"}], "children": {"all": "nest"}}"#;
    let rule = rf::compile_rule(&json::parse(text).unwrap(), "nest.json").unwrap();
    let got = rule.apply("void f(void) {\n    v = (((a) + b) * (c)) * t;\n    w = (a) + (b) * t;\n    if (c) { for (;;) { if (d) { e(); } } }\n}\n", "f", "", "");
    assert_eq!(got[0].1, "void f(void) {\n    v = t * (((a) + b) * (c));\n    w = (a) + (b) * t;\n    if (!c) return; for (;;) { if (d) { e(); } } \n}\n");
}

#[test]
fn require_all_sites_and_drop_unused_keep_a_child_whole() {
    let text = r#"{"schema": 1, "id": "fold", "families": ["fold"], "sites": [
      {"match": "(?P<t>@IDENT@) = (?P<v>@IDENT@);\\n\\s*g\\((?P=t)\\);", "replace": "g({v});", "drop_unused": ["t"]},
      {"match": "h\\(0\\)", "replace": "h(1)"}], "children": {"all": "fold", "require_all_sites": true}}"#;
    let rule = rf::compile_rule(&json::parse(text).unwrap(), "fold.json").unwrap();
    let source = "void f(s32 v) {\n    register u8 t;\n    s32 u;\n    t = v;\n    g(t);\n    h(0);\n}\n";
    assert_eq!(rule.apply(source, "f", "", "")[0].1, "void f(s32 v) {\n    s32 u;\n    g(v);\n    h(1);\n}\n");
    assert!(rule.apply(&source.replace("h(0)", "h(2)"), "f", "", "").is_empty());
    let used = rule.apply(&source.replace("h(0);", "h(0);\n    k(t);"), "f", "", "");
    assert!(used[0].1.contains("register u8 t;"));
}

#[test]
fn a_site_declares_a_local_at_the_head_of_the_body() {
    let text = r#"{"schema": 1, "id": "head", "families": ["head", "head_one"], "sites": [
      {"match": "\\((?P<p>@IDENT@) \\+ (?P<k>0x[0-9A-F]+)\\)", "replace": "(__at_{k})", "declare": "u8 *__at_{k} = {p} + {k};"}],
      "children": {"all": "head", "each": {"family": "head_one", "when_sites_over": 1, "max": 4}}}"#;
    let rule = rf::compile_rule(&json::parse(text).unwrap(), "head.json").unwrap();
    let source = "void f(u8 *a) {\n    s32 i, j[2];\n    struct S *s = 0;\n\n    g((a + 0x10));\n    h((a + 0x10), (a + 0x20));\n}\n";
    let got = rule.apply(source, "f", "", "");
    // one declaration per text, after the leading declarations
    assert_eq!(
        got[0].1,
        "void f(u8 *a) {\n    s32 i, j[2];\n    struct S *s = 0;\n\n    u8 *__at_0x10 = a + 0x10;\n    u8 *__at_0x20 = a + 0x20;\n    g((__at_0x10));\n    h((__at_0x10), (__at_0x20));\n}\n"
    );
    // a child of one site carries that site's declaration only
    assert!(got.iter().any(|(_, c)| c.contains("u8 *__at_0x20 = a + 0x20;\n    g((a + 0x10));")), "{got:?}");
    // a declaration whose initializer list runs over several lines is passed whole
    let listed = "void f(u8 *a) {\n    f32 t[3] = {\n        1.0f, 2.0f,\n        3.0f\n    };\n    s32 i;\n\n    g((a + 0x10), t);\n}\n";
    assert_eq!(
        rule.apply(listed, "f", "", "")[0].1,
        "void f(u8 *a) {\n    f32 t[3] = {\n        1.0f, 2.0f,\n        3.0f\n    };\n    s32 i;\n\n    u8 *__at_0x10 = a + 0x10;\n    g((__at_0x10), t);\n}\n"
    );
    // a body that opens with a statement takes the declaration first
    let plain = rule.apply("void f(u8 *a) {\n    g((a + 0x10));\n}\n", "f", "", "");
    assert_eq!(plain[0].1, "void f(u8 *a) {\n    u8 *__at_0x10 = a + 0x10;\n    g((__at_0x10));\n}\n");
}

#[test]
fn a_declare_that_is_not_one_declaration_line_is_refused() {
    for (declare, word) in [("u8 *p = {q}", "declare"), ("u8 *p = {q};\nu8 *r;", "declare"), ("u8 *p = {nope};", "nope")] {
        let rule = json::parse(&format!(
            r#"{{"schema": 1, "id": "head", "families": ["head"], "sites": [{{"match": "(?P<q>@IDENT@) \\+ 1", "replace": "p", "declare": {}}}], "children": {{"all": "head"}}}}"#,
            Json::Str(declare.to_string()).to_string()
        ))
        .unwrap();
        refused(&rule, word);
    }
}

#[test]
fn declared_type_byte_array_reads_the_files_externs() {
    let text = r#"{"schema": 1, "id": "idx", "families": ["idx"], "sites": [
      {"match": "M2C_FIELD\\((?P<g>@IDENT@), u8 \\*, 2\\)", "where": [{"declared_type": {"group": "g", "kind": "byte_array"}}], "replace": "{g}[2]"}],
      "children": {"all": "idx"}}"#;
    let rule = rf::compile_rule(&json::parse(text).unwrap(), "idx.json").unwrap();
    let source = "extern u8 D[];\nextern s32 *E;\nvoid f(void) {\n    M2C_FIELD(D, u8 *, 2) = M2C_FIELD(E, u8 *, 2);\n}\n";
    assert_eq!(rule.apply(source, "f", "", "")[0].1, source.replace("M2C_FIELD(D, u8 *, 2)", "D[2]"));
}

#[test]
fn a_required_site_holds_back_the_other_sites() {
    let rule = shipped("narrow_return_unextended_void");
    let asm = "jal g\nnop\nlw $ra, 0x10($sp)\njr $ra\n";
    // the return type is not a narrow one, so the `return g();` keeps its value
    assert!(rule.apply("f32 f(void) {\n    return g();\n}\n", "f", asm, "").is_empty());
    let narrow = rule.apply("u16 f(void) {\n    return g();\n}\n", "f", asm, "");
    assert!(narrow.iter().any(|(_, c)| c.contains("void f(void)") && c.contains("g();\n    return;")), "{narrow:?}");
}

#[test]
fn a_later_site_that_starts_before_a_taken_span_and_runs_into_it_is_skipped() {
    let rule = rf::parse_rule(
        r#"{"schema": 1, "id": "overlap", "families": ["overlap"],
  "sites": [{"match": "b(?P<x>c)", "replace": "X"}, {"match": "ab(?P<x>c)", "replace": "Y"}],
  "children": {"all": "overlap"}}"#,
        "x",
    )
    .unwrap();
    let out = rule.apply("void f(void)\n{\n    abc();\n}\n", "f", "", "");
    assert_eq!(out, [("overlap".to_string(), "void f(void)\n{\n    aX();\n}\n".to_string())]);
}

#[test]
fn never_read_after_lets_an_assignment_go_only_when_nothing_reads_it() {
    use decomprepair_engine::modules::rules::never_read_after;
    let chars = |s: &str| s.chars().collect::<Vec<_>>();
    let holds = |body: &str| {
        let from = body.find('|').unwrap();
        never_read_after(&chars(&body.replace('|', "")), 0, body.len(), from, &chars("t"))
    };
    assert!(holds("{ t = a << 16; if (t == 0|) { t = b; g(t); } else { g(0); } }"));
    assert!(holds("{ if (x|) { y = 1; } t = 2; g(t); }"));
    assert!(!holds("{ if (x|) { t = 1; } g(t); }"));
    assert!(!holds("{ if (x|) t = 1; g(t); }"));
    assert!(!holds("{ x = 0|; t = t + 1; }"));
    assert!(!holds("{ switch (x|) { case 1: t = 1; break; case 2: g(t); } }"));
    assert!(!holds("{ while (x) { g(t); t = a|; } }"));
    // the next pass sets it again before anything reads it
    assert!(holds("{ for (i = 0; i < 4; i++) { t = a; g(t|); } }"));
    assert!(!holds("{ for (i = 0; i < 4; i++) { if (i) { t = a; } g(t|); } }"));
    assert!(!holds("{ while (t) { t = a; g(t|); } }"));
    assert!(holds("{ for (i = 0; i < 4; i++) { if (i) { for (j = 0; j < 4; j++) { t = a; g(t|); } } } }"));
    assert!(!holds("{ for (i = 0; i < 4; i++) { g(t); while (x) { t = a; g(t|); } } }"));
    assert!(!holds("{ x = 0|; goto out; out: t = 1; }"));
    // a block that is a statement of its own sets it for the lines after it too; an arm's or a loop's block does not
    assert!(holds("{ x = 0|; { s32 *p = &y; t = a; *p = t; } g(t); }"));
    assert!(holds("{ switch (x) { case 0: x = 0|; break; case 1: { t = a; } g(t); break; case 2: { { t = b; } } g(t); } }"));
    assert!(!holds("{ x = 0|; { if (y) { t = a; } } g(t); }"));
    assert!(!holds("{ x = 0|; if (y) { { t = a; } } g(t); }"));
    assert!(!holds("{ x = 0|; while (y) { t = a; } g(t); }"));
    assert!(!holds("{ x = 0|; do { t = a; } while (y); g(t); }"));
    assert!(!holds("{ switch (x) { case 0: x = 0|; break; case 1: { t = a; } break; case 2: g(t); } }"));
    // the site ends right before the assignment, and a `for` sets it in its first clause
    assert!(holds("{ x = 0;| t = 1; g(t); }"));
    assert!(!holds("{ if (x)| t = 1; g(t); }"));
    assert!(holds("{ x = 0|; for (t = 0; t < 4; t++) { g(t); } }"));
    assert!(!holds("{ if (x|) for (t = 0; t < 4; t++) { g(t); } g(t); }"));
    assert!(!holds("{ x = 0|; for (i = 0; t < 4; t++) { g(t); } }"));
    // a bare block in a loop's body always runs; a tested one does not
    assert!(holds("{ for (i = 0; i < 4; i++) { { s32 *p = a; t = b; g(p, t); } x = i|; } }"));
    assert!(!holds("{ for (i = 0; i < 4; i++) { if (i) { { t = b; } } x = i|; } }"));
    assert!(!holds("{ for (i = 0; i < 4; i++) { if (i) { t = b; } x = i|; } }"));
}

#[test]
fn group_compares_and_group_lacks_gate_a_rewrite_on_its_constants() {
    let rule = rf::bundled().into_iter().find(|f| f.path.ends_with("rotated_while_skip_for.json")).unwrap();
    let rule = rf::compile_rule(&json::parse(&rule.text.unwrap()).unwrap(), "").unwrap();
    let run = |source: &str| rule.apply(source, "f", "", "").into_iter().map(|c| c.1).collect::<Vec<_>>();
    let source = "void f(void) {\n    s32 j;\n    j = 0;\n    while (j != 0x1000) {\n        g(j);\n        j++;\n        if (j >= 0x10) {\n            break;\n        }\n    }\n}\n";
    let wanted = "void f(void) {\n    s32 j;\n    for (j = 0; j < 0x10; j++) {\n        if (j == 0x1000) {\n            continue;\n        }\n        g(j);\n        }\n}\n";
    assert_eq!(run(source), vec![wanted.to_string()]);
    assert!(run(&source.replace("0x1000", "8")).is_empty(), "the while would stop at 8");
    assert!(run(&source.replace("g(j);", "if (j) continue;")).is_empty());
    assert!(run(&source.replace("j = 0;", "j = 0x20;")).is_empty(), "the while body runs once, the for never");
    let bad = r#"[{"match": "(?P<t>\\w+)", "replace": "{t}", "where": [{"group_compares": {"group": "t", "op": "<", "than": "t"}}]}]"#;
    refused(&rule_with(|m| set(m, "sites", bad)), "\"group_compares\" is {");
    let bad = r#"[{"match": "(?P<t>\\w+)", "replace": "{t}", "where": [{"group_compares": {"group": "t", "op": ">", "than": "t", "plus": 1}}]}]"#;
    refused(&rule_with(|m| set(m, "sites", bad)), "\"group_compares\" is {");
    let bad = r#"[{"match": "(?P<t>\\w+)", "replace": "{t}", "where": [{"group_lacks": {"group": "t", "word": "a b"}}]}]"#;
    refused(&rule_with(|m| set(m, "sites", bad)), "\"group_lacks\" is {");
}

#[test]
fn group_compares_takes_literals_a_fixed_step_apart() {
    let rule = rf::bundled().into_iter().find(|f| f.path.ends_with("frame_word_run_record_copy.json")).unwrap();
    let rule = rf::compile_rule(&json::parse(&rule.text.unwrap()).unwrap(), "").unwrap();
    let source = "extern s32 D[3];\nvoid f(void) {\n    s32 a[9];\n    a[4] = *(s32 *)((char *)&D + 0);\n    a[5] = *(s32 *)((char *)&D + 4);\n    a[6] = *(s32 *)((char *)&D + 8);\n    g(a);\n}\n";
    let got = rule.apply(source, "f", "    lw $v0, 0($v1)\n    sw $v0, 0($v1)\n", "");
    assert!(got[0].1.contains("    *(__repair_word3_t *)&a[4] = *(__repair_word3_t *)&D;\n    g(a);"), "{}", got[0].1);
    assert!(rule.apply(&source.replace("a[6]", "a[7]"), "f", "    lw $v0, 0($v1)\n    sw $v0, 0($v1)\n", "").is_empty(), "a hole in the run");
    assert!(rule.apply(&source.replace("a[4]", "a[0x4]"), "f", "    lw $v0, 0($v1)\n    sw $v0, 0($v1)\n", "").len() == 1, "either base");
}

#[test]
fn a_range_ladder_is_written_from_its_upper_bound() {
    let rule = rf::bundled().into_iter().find(|f| f.path.ends_with("range_ladder_from_upper_bound.json")).unwrap();
    let rule = rf::compile_rule(&json::parse(&rule.text.unwrap()).unwrap(), "").unwrap();
    let source = "void f(void) {\n    if (c < 0x1B) {\n        c += 9;\n    } else if (c < 0x1E) {\n        c = 1;\n    } else {\n        c = 2;\n    }\n}\n";
    let got = rule.apply(source, "f", "", "");
    assert_eq!(got[0].1, "void f(void) {\n    if (c >= 0x1E) {\n        c = 2;\n    } else if (c >= 0x1B) {\n        c = 1;\n    } else {\n        c += 9;\n    }\n}\n");
    assert!(rule.apply(&source.replace("0x1E", "0x10"), "f", "", "").is_empty());
}

#[test]
fn group_lacks_names_another_groups_text() {
    let rule = rf::bundled().into_iter().find(|f| f.path.ends_with("loop_bound_copy_global_read.json")).unwrap();
    let rule = rf::compile_rule(&json::parse(&rule.text.unwrap()).unwrap(), "").unwrap();
    let run = |source: &str| rule.apply(source, "f", "", "").into_iter().map(|c| c.1).collect::<Vec<_>>();
    let source = "void f(void) {\n    s32 j;\n    s32 n;\n    n = gCount;\n    for (j = 0; j < n; j++) {\n        T[j] = j;\n    }\n}\n";
    let wanted = "void f(void) {\n    s32 j;\n    s32 n;\n    for (j = 0; j < gCount; j++) {\n        T[j] = j;\n    }\n}\n";
    assert_eq!(run(source), vec![wanted.to_string()]);
    assert!(run(&source.replace("T[j] = j;", "T[j] = n;")).is_empty(), "the body reads the copy");
    assert!(run(&source.replace("T[j] = j;", "gCount--;")).is_empty(), "the body changes the bound");
    assert!(run(&source.replace("    }\n}\n", "    }\n    g(n);\n}\n")).is_empty(), "the copy is read after the loop");
    let bad = r#"[{"match": "(?P<t>\\w+)", "replace": "{t}", "where": [{"group_lacks": {"group": "t", "word": "{u}"}}]}]"#;
    refused(&rule_with(|m| set(m, "sites", bad)), "\"group_lacks\" is {");
}

/// A one-off rule from its sites' JSON.
fn with_sites(sites: &str) -> rf::Rule {
    let text = format!(r#"{{"schema": 1, "id": "one_off", "families": ["one_off"], "sites": [{sites}], "children": {{"all": "one_off"}}}}"#);
    rf::compile_rule(&json::parse(&text).unwrap(), "one_off.json").unwrap()
}

fn only_child(rule: &rf::Rule, source: &str, asm: &str) -> Option<String> {
    let out = rule.apply(source, "f", asm, "");
    assert!(out.len() < 2, "{out:?}");
    out.into_iter().next().map(|c| c.1)
}

#[test]
fn a_parameter_token_is_the_functions_own_name_and_a_companion_needs_company() {
    let rule = with_sites(
        r#"{"match": "\\b@PARAM1@ = @PARAM1@ \\+ 8;", "replace": "@PARAM1@ += 8;"},
           {"in": "signature", "match": "\\bvoid \\*(?=@PARAM1@\\b)", "companion": true, "replace": "u8 *"}"#,
    );
    let source = "void *f(void (*cb)(void *, int), void *gfx, s32 n[2]) {\n    gfx = gfx + 8;\n    return gfx;\n}\n";
    assert_eq!(only_child(&rule, source, "").unwrap(), source.replace("void *gfx", "u8 *gfx").replace("gfx = gfx + 8", "gfx += 8"));
    // the signature alone, another variable, or no second parameter: nothing
    assert!(only_child(&rule, &source.replace("gfx = gfx + 8;", "g(gfx);"), "").is_none());
    assert!(only_child(&rule, &source.replace("gfx = gfx + 8;", "cb = cb + 8;"), "").is_none());
    assert!(only_child(&rule, "void f(void *gfx) {\n    gfx = gfx + 8;\n}\n", "").is_none());
    assert!(only_child(&rule, "void f(void) {\n    gfx = gfx + 8;\n}\n", "").is_none());
}

#[test]
fn a_parameter_token_may_stand_in_the_replacement_alone() {
    let rule = with_sites(r#"{"match": "\\bg\\(\\);", "replace": "g(@PARAM0@);"}"#);
    let source = "void f(void *obj) {\n    g();\n}\n";
    assert_eq!(only_child(&rule, source, "").unwrap(), source.replace("g()", "g(obj)"));
    assert!(only_child(&rule, "void f(void) {\n    g();\n}\n", "").is_none());
}

#[test]
fn a_present_site_has_to_be_there_and_changes_nothing_alone() {
    let rule = with_sites(
        r#"{"match": "\\bkeep\\((?P<v>@IDENT@)\\)", "present": true, "required": true, "replace": "keep({v})"},
           {"match": "\\bdrop\\(@SAME:v@\\)", "replace": "gone({same:v})"}"#,
    );
    let source = "void f(s32 a) {\n    keep(a);\n    drop(a);\n}\n";
    assert_eq!(only_child(&rule, source, "").unwrap(), source.replace("drop(a)", "gone(a)"));
    // not there, another value, or nothing else to change: no child
    assert!(only_child(&rule, &source.replace("keep(a);", ""), "").is_none());
    assert!(only_child(&rule, &source.replace("drop(a)", "drop(b)"), "").is_none());
    assert!(only_child(&rule, &source.replace("drop(a);", ""), "").is_none());
    refused(&with_site(r#"{"present": 1}"#), "present");
}

#[test]
fn declared_as_reads_the_declaration_without_its_name() {
    let rule = |ty: &str| with_sites(&format!(r#"{{"match": "\\b(?P<v>@IDENT@)\\[1\\]", "where": [{{"declared_as": {{"group": "v", "type": "{ty}"}}}}], "replace": "{{v}}.y"}}"#));
    let source = "extern u8 table[];\nvoid f(f32 *p) {\n    f32 k, a[3], b[4];\n    s32 c[3];\n    unsigned int *q;\n    g(a[1], b[1], c[1], p[1], q[1], table[1], other[1]);\n}\n";
    let call = |ty: &str| only_child(&rule(ty), source, "").map(|c| c.lines().find(|l| l.contains("g(")).unwrap().trim().to_string());
    assert_eq!(call(r"f32 \\[3\\]").unwrap(), "g(a.y, b[1], c[1], p[1], q[1], table[1], other[1]);");
    assert_eq!(call(r"f32 \\*").unwrap(), "g(a[1], b[1], c[1], p.y, q[1], table[1], other[1]);");
    assert_eq!(call(r"unsigned int \\*").unwrap(), "g(a[1], b[1], c[1], p[1], q.y, table[1], other[1]);");
    assert_eq!(call(r"u8 \\[\\]").unwrap(), "g(a[1], b[1], c[1], p[1], q[1], table.y, other[1]);");
    // all of the declaration, not a part of it
    assert!(call("f32").is_none());
}

#[test]
fn body_guards_look_before_the_site_or_through_it() {
    let has = with_sites(r#"{"match": "W\\((?P<x>\\w+), 8\\) = 1;\\s*(?:\\w+ = \\w+ \\+ 8;\\s*)?W\\((?P<y>\\w+), 4\\) = 2;", "where": [{"body_through": {"has": "^[ \\t]*{y} = {x} \\+ 8;"}}], "replace": "P({x});"}"#);
    let source = "void f(void) {\n    t2 = t1 + 8;\n    W(t1, 8) = 1;\n    W(t2, 4) = 2;\n}\n";
    assert_eq!(only_child(&has, source, "").unwrap(), "void f(void) {\n    t2 = t1 + 8;\n    P(t1);\n}\n");
    assert!(only_child(&has, "void f(void) {\n    W(t1, 8) = 1;\n    t2 = t1 + 8;\n    W(t2, 4) = 2;\n}\n", "").is_some());
    // the step of another packet, or one that comes later
    assert!(only_child(&has, &source.replace("t2 = t1", "t2 = t0"), "").is_none());
    assert!(only_child(&has, "void f(void) {\n    W(t1, 8) = 1;\n    W(t2, 4) = 2;\n    t2 = t1 + 8;\n}\n", "").is_none());

    // `lacks` stops at the first `v = ..`, unless an earlier site took it
    let source = "void f(void) {\n    a();\n    v = 1;\n    a();\n}\n";
    let lacks = r#"{"match": "\\ba\\(\\);", "where": [{"body_before": {"lacks": "\\bv = "}}], "replace": "b();"}"#;
    assert_eq!(only_child(&with_sites(lacks), source, "").unwrap(), "void f(void) {\n    b();\n    v = 1;\n    a();\n}\n");
    // what this site took itself still counts: only the first
    let first = r#"{"match": "\\bv = (?P<n>\\d);", "where": [{"body_before": {"lacks": "\\bv = "}}], "replace": "v = 9;"}"#;
    assert_eq!(only_child(&with_sites(first), "void f(void) {\n    v = 1;\n    v = 2;\n}\n", "").unwrap(), "void f(void) {\n    v = 9;\n    v = 2;\n}\n");
    let taken = format!(r#"{{"match": "\\bv = 1;", "replace": "v = 2;"}}, {lacks}"#);
    assert_eq!(only_child(&with_sites(&taken), source, "").unwrap(), "void f(void) {\n    b();\n    v = 2;\n    b();\n}\n");
}

#[test]
fn a_captured_word_is_written_as_a_float() {
    let rule = with_sites(r#"{"match": "\\bg\\(\\);", "where": [{"asm_matches": "lui \\$at, \\((?P<k>0x[0-9A-Fa-f]+) >> 16\\)"}], "replace": "x = g() / {asm:k:f32}; /* {asm:k} */"}"#);
    let line = |word: &str| only_child(&rule, "void f(void) {\n    g();\n}\n", &format!("lui $at, ({word} >> 16)\n")).map(|c| c.lines().nth(1).unwrap().trim().to_string());
    assert_eq!(line("0x41800000").unwrap(), "x = g() / 16.0f; /* 0x41800000 */");
    assert_eq!(line("0xBF800000").unwrap(), "x = g() / -1.0f; /* 0xBF800000 */");
    assert_eq!(line("0x3DCCCCCD").unwrap(), "x = g() / 0.1f; /* 0x3DCCCCCD */");
    for word in ["0x7F800000", "0x7FC00000", "0x141800000"] {
        assert!(line(word).is_none(), "{word}");
    }
}

#[test]
fn must_vanish_makes_no_child_that_still_uses_the_local() {
    let rule = with_sites(r#"{"match": "^[ \\t]*(?P<t>t\\d) = p \\+ 8;\\n", "must_vanish": ["t"], "replace": ""}, {"match": "W\\(t1\\);", "replace": "W(p);"}"#);
    let source = "void f(u8 *p) {\n    u8 *t1;\n    t1 = p + 8;\n    W(t1);\n}\n";
    assert_eq!(only_child(&rule, source, "").unwrap(), "void f(u8 *p) {\n    u8 *t1;\n    W(p);\n}\n");
    assert!(only_child(&rule, &source.replace("W(t1);", "W(t1);\n    g(t1);"), "").is_none());
}

#[test]
fn f32_triple_locals_become_records() {
    let rule = shipped("f32_triple_local_record");
    let source = "void f(f32 x) {\n    f32 sp2C[3];\n    f32 sp38[3];\n    s32 sp44[3];\n\n    sp2C[0] = x;\n    sp38[2] = sp2C[1];\n    h(sp2C, &sp38[1], sp44, &sp44[1]);\n    *(T *) sp38 = D;\n}\n";
    let child = only_child(&rule, source, "").unwrap();
    assert!(child.starts_with("typedef struct { f32 x, y, z; } RuleFloatTriple;\nvoid f("), "{child}");
    assert!(child.contains("    RuleFloatTriple sp2C;\n    RuleFloatTriple sp38;\n    s32 sp44[3];\n\n    sp2C.x = x;\n    sp38.z = sp2C.y;\n    h(&sp2C, &sp38.y, sp44, &sp44[1]);\n    *(T *) &sp38 = D;\n"), "{child}");
    assert!(only_child(&rule, &source.replace("sp2C[1]", "sp2C[i]").replace("sp38", "k"), "").is_none());
}

#[test]
fn a_nearest_match_lends_its_groups_to_the_site() {
    let rule = with_sites(r#"{"match": "\\bg\\((?P<v>@IDENT@)\\);", "nearest": "^[ \\t]*{v} = (?P<load>[^;=]+);", "replace": "g({load});"}"#);
    let run = |body: &str| only_child(&rule, &format!("void f(S *p, S *q) {{\n    s32 v;\n{body}}}\n"), "").map(|c| c.split_once("s32 v;\n").unwrap().1.strip_suffix("}\n").unwrap().to_string());
    assert_eq!(run("    v = p->a;\n    v = p->b;\n    if (p) {\n        g(v);\n    }\n").unwrap(), "    v = p->a;\n    v = p->b;\n    if (p) {\n        g(p->b);\n    }\n");
    // in a block that closed, past a label, or with something it reads assigned since: no such value here
    assert!(run("    if (p) {\n        v = p->a;\n    }\n    g(v);\n").is_none());
    assert!(run("    v = p->a;\nagain:\n    g(v);\n").is_none());
    assert!(run("    v = p->a;\n    p = q;\n    g(v);\n").is_none());
    assert!(run("    v = p->a;\n    p++;\n    g(v);\n").is_none());
    assert!(run("    v = p->a;\n    q = p;\n    g(v);\n").is_some());
    // a label every `goto` reaches from after the match is passed; one reached from before it, or left by a later
    // `goto` back with what the match read assigned in between, is not
    assert!(run("    v = p->a;\n    if (q) {\n        goto after;\n    }\n    h();\nafter:\n    g(v);\n").is_some());
    assert!(run("    if (q) {\n        goto after;\n    }\n    v = p->a;\nafter:\n    g(v);\n").is_none());
    assert!(run("    v = p->a;\nagain:\n    g(v);\n    p = q;\n    goto again;\n").is_none());
    refused(&with_site(r#"{"nearest": "("}"#), "nearest");
    refused(&with_site(r#"{"nearest": "{nope} = 1"}"#), "nope");
    refused(&with_site(r#"{"match": "(?P<v>a)", "nearest": "(?P<v>b)"}"#), "already has a group");
    refused(&with_site(r#"{"in": "signature", "nearest": "b"}"#), "in the body");
}

#[test]
fn member_offset_reads_the_records_layout() {
    let rule = |kind: &str| with_sites(&format!(r#"{{"match": "\\bR\\((?P<t>\\w+), (?P<m>\\w+), (?P<k>\\w+), (?P<x>\\w+), (?P<ty>[^)]+)\\);", "where": [{{"member_offset": {{"record": "t", "member": "m", "from": "k", "offset": "x"{kind}}}}}], "replace": "ok();"}}"#));
    let holds = |rule: &rf::Rule, call: &str| only_child(rule, &format!("typedef struct {{ char pad[0x30]; f32 x; u8 b; s16 h; u8 *p, c; s32 last; }} M;\nvoid f(void) {{\n    {call}\n}}\n"), "").is_some();
    let loose = rule("");
    assert!(holds(&loose, "R(M, x, 0xC0, 0xF0, s32);") && holds(&loose, "R(M, h, 0, 0x36, s16);") && holds(&loose, "R(M, p, 8, 0x40, u8 *);") && holds(&loose, "R(M, c, 0, 0x3C, u8);") && holds(&loose, "R(M, last, 0, 0x40, s32);"));
    assert!(!holds(&loose, "R(M, x, 0xC0, 0xF4, f32);") && !holds(&loose, "R(M, gone, 0, 0, f32);") && !holds(&loose, "R(N, x, 0xC0, 0xF0, f32);"));
    let typed = rule(r#", "type": "ty""#);
    assert!(holds(&typed, "R(M, x, 0xC0, 0xF0, f32);") && holds(&typed, "R(M, p, 8, 0x40, u8 *);") && !holds(&typed, "R(M, x, 0xC0, 0xF0, s32);"));
    refused(&with_site(r#"{"where": [{"member_offset": {"record": "nope", "member": "v", "from": "v", "offset": "v"}}]}"#), "member_offset");
}

#[test]
fn never_read_after_until_return_stops_at_the_return_that_ends_the_block() {
    use decomprepair_engine::modules::rules::unread_until_return;
    let chars = |s: &str| s.chars().collect::<Vec<_>>();
    // `|` marks where the site ends
    let dead = |body: &str| {
        let from = body.find('|').unwrap();
        unread_until_return(&chars(&body.replace('|', "")), 0, body.len() - 1, from, &chars("i"))
    };
    assert!(dead("{ if (c) { g();| return; } use(i); }"));
    assert!(dead("{ if (c) { g();| h(); return 0; } use(i); }"));
    assert!(dead("{ while (n) { if (c) { g();| return; } use(i); } }"));
    // set on the way, then read: still nothing reads what the site left in it
    assert!(dead("{ if (c) { g();| i = 0; return i; } use(i); }"));
    // read on the way, in the `return` itself, or no `return` of the block's own
    assert!(!dead("{ if (c) { g();| use(i); return; } }"));
    assert!(!dead("{ if (c) { g();| return i; } }"));
    assert!(!dead("{ if (c) { g();| } use(i); return; }"));
    assert!(!dead("{ if (c) { g();| if (d) return; } use(i); }"));
    assert!(!dead("{ if (c) { g();| if (d) { return; } } use(i); }"));
    assert!(!dead("{ if (c) { g();| if (d) { h(); } else return; } use(i); }"));
    assert!(!dead("{ if (c) { g();| goto out; return; } out: use(i); }"));
    // as a guard: the outer index counts the early-return branch's loop
    let rule = |guard: &str| with_sites(&format!(r#"{{"match": "for \\((?P<i>\\w+) = 0;[^)]*\\) \\{{\\s*\\}}(?P<mid>[\\s\\S]*?)\\bfor \\((?P<j>\\w+) = 0; (?P=j) < 9; (?P=j)\\+\\+\\) \\{{\\s*\\}}", "where": [{guard}], "replace": "for ({{i}} = 0;;) {{}}{{mid}}for ({{i}} = 0; {{i}} < 9; {{i}}++) {{}}"}}"#));
    let source = "void f(s32 n) {\n    s32 i;\n    s32 j;\n    for (i = 0; i < n; i++) {\n    }\n    if (n) {\n        for (j = 0; j < 9; j++) {\n        }\n        return;\n    }\n    use(i);\n}\n";
    assert!(only_child(&rule(r#"{"never_read_after": {"group": "i", "until": "return"}}"#), source, "").is_some());
    assert!(only_child(&rule(r#"{"never_read_after": "i"}"#), source, "").is_none());
    assert!(only_child(&rule(r#"{"never_read_after": {"group": "i", "until": "return"}}"#), &source.replace("        return;\n", ""), "").is_none());
    let guarded = |guard: &str| with_site(&format!(r#"{{"where": [{guard}]}}"#));
    assert!(rf::problems(&guarded(r#"{"never_read_after": {"group": "v", "until": "return"}}"#)).is_empty());
    refused(&guarded(r#"{"never_read_after": {"group": "v", "until": "break"}}"#), "\"never_read_after\" is");
    refused(&guarded(r#"{"never_read_after": {"group": "nope", "until": "return"}}"#), "\"never_read_after\" is");
    refused(&guarded(r#"{"never_read_after": {"group": "v"}}"#), "\"never_read_after\" is");
}

#[test]
fn member_at_names_the_member_an_offset_lands_on() {
    // the offset is arithmetic over the site's groups and what its `asm_matches` captured; the name is `{type_of:as}`
    let rule = |more: &str| with_sites(&format!(r#"{{"match": "\\bget\\((?P<t>D_(?P<ta>[0-9A-F]{{8}}))\\[(?P<i>\\w+)\\]\\);", "where": [{{"asm_matches": "^lbu \\$v0, %lo\\(D_(?P<sa>[0-9A-F]{{8}})\\)\\(\\$v0\\)$"}}, {{"member_at": {{"base": "t", "offset": "hex(sa) - hex(ta)", "as": "m"{more}}}}}], "replace": "use({{t}}[{{i}}].{{type_of:m}});"}}"#));
    let source = |declared: &str| format!("typedef struct {{ u8 m0; u8 m1; s16 h; s32 *p; u8 tail[3]; u8 last; }} Row;\n{declared}\nvoid f(s32 i) {{\n    get(D_80001000[i]);\n}}\n");
    let child = |rule: &rf::Rule, declared: &str, symbol: &str| only_child(rule, &source(declared), &format!("lbu $v0, %lo({symbol})($v0)\n"));
    let loose = rule("");
    let array = "extern Row D_80001000[];";
    assert!(child(&loose, array, "D_80001001").unwrap().contains("use(D_80001000[i].m1);"));
    assert!(child(&loose, array, "D_80001002").unwrap().contains("use(D_80001000[i].h);"));
    assert!(child(&loose, array, "D_8000100B").unwrap().contains("use(D_80001000[i].last);"));
    // a pointer to the record and the record itself are read as the array is
    assert!(child(&loose, "extern Row *D_80001000;", "D_80001004").unwrap().contains(".p);"));
    assert!(child(&loose, "extern Row D_80001000;", "D_80001000").unwrap().contains(".m0);"));
    // inside a member, past the record, before it, a record nobody defines, a pointer to a pointer
    assert!(child(&loose, array, "D_80001003").is_none() && child(&loose, array, "D_80001009").is_none());
    assert!(child(&loose, array, "D_8000100C").is_none() && child(&loose, array, "D_80000FFF").is_none());
    assert!(child(&loose, "extern Other D_80001000[];", "D_80001001").is_none() && child(&loose, "extern Row **D_80001000;", "D_80001001").is_none());
    // "type": how the member's own type must read
    let typed = rule(r#", "type": "u8""#);
    assert!(child(&typed, array, "D_80001001").is_some() && child(&typed, array, "D_80001002").is_none() && child(&typed, array, "D_80001004").is_none());
    assert!(child(&rule(r#", "type": "s32 \\*""#), array, "D_80001004").is_some());
    let guarded = |guard: &str| with_site(&format!(r#"{{"where": [{guard}]}}"#));
    refused(&guarded(r#"{"member_at": {"base": "nope", "offset": "1", "as": "m"}}"#), "\"member_at\" is");
    refused(&guarded(r#"{"member_at": {"base": "v", "offset": "1 +", "as": "m"}}"#), "\"member_at\" is");
    refused(&guarded(r#"{"member_at": {"base": "v", "offset": "1", "as": "9m"}}"#), "\"member_at\" is");
    refused(&guarded(r#"{"member_at": {"base": "v", "offset": "1"}}"#), "\"member_at\" is");
    refused(&guarded(r#"{"member_at": {"base": "v", "offset": "1", "as": "m", "type": "("}}"#), "\"member_at\" is");
    refused(&guarded(r#"{"member_at": {"base": "v", "offset": "nope + 1", "as": "m"}}"#), "\"member_at\" names nope");
    refused(&with_site(r#"{"replace": "{type_of:m}"}"#), "type_of:m");
    assert!(rf::problems(&with_site(r#"{"where": [{"member_at": {"base": "v", "offset": "4", "as": "m"}}], "replace": "{type_of:m}"}"#)).is_empty());
}

#[test]
fn member_at_inner_follows_an_offset_into_a_member_that_is_a_record() {
    let rule = |more: &str| with_sites(&format!(r#"{{"match": "\\bget\\((?P<p>\\w+)\\);", "where": [{{"asm_matches": "^lhu \\$v0, (?P<k>0x[0-9A-F]+)\\(\\$s0\\)$"}}, {{"member_at": {{"base": "p", "offset": "k", "as": "m"{more}}}}}], "replace": "use({{p}}->{{type_of:m}});"}}"#));
    let source = "typedef struct { s16 x, y; } Pos;\ntypedef struct { Pos lo; s32 w; } Box;\ntypedef struct { s32 a; Pos pos; Pos many[2]; Box box; s16 last; } Obj;\nvoid f(Obj *o) {\n    get(o);\n}\n";
    let child = |rule: &rf::Rule, offset: &str| only_child(rule, source, &format!("lhu $v0, {offset}($s0)\n"));
    let inner = rule(r#", "inner": true"#);
    assert!(child(&inner, "0x4").unwrap().contains("use(o->pos.x);"));
    assert!(child(&inner, "0x6").unwrap().contains("use(o->pos.y);"));
    // records in records, and a member that is no record as before
    assert!(child(&inner, "0x12").unwrap().contains("use(o->box.lo.y);"));
    assert!(child(&inner, "0x14").unwrap().contains("use(o->box.w);"));
    assert!(child(&inner, "0x0").unwrap().contains("use(o->a);") && child(&inner, "0x18").unwrap().contains("use(o->last);"));
    // inside a scalar, past the record; an array of records is named whole at its start and never entered
    assert!(child(&inner, "0x2").is_none() && child(&inner, "0x5").is_none() && child(&inner, "0x1C").is_none());
    assert!(child(&inner, "0x8").unwrap().contains("use(o->many);") && child(&inner, "0xA").is_none());
    // "type" reads the innermost member
    assert!(child(&rule(r#", "inner": true, "type": "s16""#), "0x6").is_some() && child(&rule(r#", "inner": true, "type": "Pos""#), "0x4").is_none());
    // without it the record member itself is named, and an offset inside it is none
    let outer = rule("");
    assert!(child(&outer, "0x4").unwrap().contains("use(o->pos);") && child(&outer, "0x6").is_none());
    let guarded = |guard: &str| with_site(&format!(r#"{{"where": [{guard}]}}"#));
    refused(&guarded(r#"{"member_at": {"base": "v", "offset": "1", "as": "m", "inner": false}}"#), "\"member_at\" is");
    refused(&guarded(r#"{"member_at": {"base": "v", "offset": "1", "as": "m", "inner": 1}}"#), "\"member_at\" is");
    assert!(rf::problems(&guarded(r#"{"member_at": {"base": "v", "offset": "1", "as": "m", "inner": true}}"#)).is_empty());
}

#[test]
fn a_biased_record_views_reads_become_its_members() {
    let rule = shipped("biased_record_view_member_update");
    let source = "typedef struct { char pad[0x30]; f32 x, y; } Two;\ntypedef struct { char pad[0x30]; f32 x, y; } M;\nvoid f(u8 *e, D *d) {\n    u8 *o;\n    M *v;\n    o = *(u8 **)(e + 0xC);\n    v = (M *)(o + 0xC0);\n    v->x = *(f32 *)(o + 0xF0) + d->x;\n    v = (M *)(o + 0x80);\n    v->y = *(f32 *)(o + 0xB4) + d->y * 16.0f;\n}\n";
    let child = only_child(&rule, source, "").unwrap();
    assert!(child.contains("    M *v;\n    v = (M *)(*(u8 **)(e + 0xC) + 0xC0);\n    v->x += d->x;\n    v = (M *)(*(u8 **)(e + 0xC) + 0x80);\n    v->y += d->y * 16.0f;\n"), "{child}");
    let one_line = only_child(&rule, &source.replace("u8 *o;\n    M *v;", "u8 *o; M *v;"), "").unwrap();
    assert!(one_line.contains("v->y += d->y * 16.0f;"), "{one_line}");
    // another member's bytes, another type, a sum that would associate differently, or another use of the pointer
    for (from, to) in [("0xF0", "0xF4"), ("*(f32 *)(o + 0xF0)", "*(s32 *)(o + 0xF0)"), ("+ d->x;", "+ d->x + d->y;"), ("    v = (M *)(o + 0x80);", "    g(o);\n    v = (M *)(o + 0x80);")] {
        assert!(only_child(&rule, &source.replace(from, to), "").is_none(), "{to}");
    }
}

#[test]
fn member_declared_as_reads_the_records_definition() {
    let rule = with_sites(r#"{"match": "\\bR\\((?P<b>\\w+), (?P<m>\\w+)\\);", "where": [{"member_declared_as": {"base": "b", "member": "m", "type": "(u8|s16) \\[[^\\]]*\\]"}}], "replace": "ok();"}"#);
    let types = "typedef struct Tag { s32 n; volatile u8 a[4], c; struct { u8 in[2]; } sub; s16 h[2]; u32 w[2]; u8 grid[2][2]; } M;\nstruct Other { u8 w[2]; };\n";
    let holds = |params: &str, call: &str| only_child(&rule, &format!("{types}void f({params}) {{\n    {call}\n}}\n"), "").is_some();
    for (params, call) in [("M *p", "R(p, a);"), ("struct Tag *p", "R(p, h);"), ("struct Other *p", "R(p, w);")] {
        assert!(holds(params, call), "{params} {call}");
    }
    // a scalar, a wider element, two dimensions, a nested record's member, no such member, an unknown record or base
    for (params, call) in [("M *p", "R(p, c);"), ("M *p", "R(p, w);"), ("M *p", "R(p, grid);"), ("M *p", "R(p, in);"), ("M *p", "R(p, gone);"), ("N *p", "R(p, a);"), ("M **p", "R(p, a);"), ("M *q", "R(p, a);")] {
        assert!(!holds(params, call), "{params} {call}");
    }
    refused(&with_site(r#"{"where": [{"member_declared_as": {"base": "nope", "member": "v", "type": "u8"}}]}"#), "member_declared_as");
    refused(&with_site(r#"{"where": [{"member_declared_as": {"base": "v", "member": "v"}}]}"#), "member_declared_as");
}

#[test]
fn a_bit_field_reads_with_its_byte_and_mask() {
    let rule = with_sites(r#"{"match": "\\bR\\((?P<b>\\w+), (?P<m>\\w+)\\);", "where": [{"member_declared_as": {"base": "b", "member": "m", "type": "u8 : 1 at (?P<byte>\\w+) bit \\d mask (?P<mask>\\w+)"}}], "replace": "s({type_of:byte}, {type_of:mask}, {=-1 - mask:x});"}"#);
    let run = |members: &str, m: &str| only_child(&rule, &format!("typedef struct {{ s32 x; u8 n; }} In;\ntypedef struct {{ {members} }} O;\nvoid f(O *o) {{\n    R(o, {m});\n}}\n"), "");
    let told = |members: &str, m: &str, says: &str| assert!(run(members, m).unwrap().contains(says), "{members} {m}");
    let bits = "u8 a : 3; u8 dir : 1; u8 b : 3, last : 1;";
    told(bits, "dir", "s(0x0, 0x8, -0x9);");
    told(bits, "last", "s(0x0, 0x80, -0x81);");
    // after arrays, pointers, a halfword's alignment, a record a word aligns, and a full unit
    told(&format!("u8 k; const u16 h; u8 pad[2][0x3]; void *p, **q; In in[2]; {bits}"), "dir", "s(0x24, 0x8, -0x9);");
    told("u8 a : 7; u8 b : 1; u8 c : 1;", "c", "s(0x1, 0x1, -0x2);");
    // another width, another unit, a plain member, no such member
    for (members, m) in [(bits, "b"), ("u32 dir : 1;", "dir"), ("u8 dir;", "dir"), (bits, "gone")] {
        assert!(run(members, m).is_none(), "{members} {m}");
    }
    // no place: an unknown size before it, a union, a record inside, or fields compilers lay out differently
    for members in ["Gone g; u8 dir : 1;", "union { s32 w; } v; u8 dir : 1;", "u8 a : 5; u8 b : 5; u8 dir : 1;", "u32 a : 3; u8 dir : 1;", "struct In2 *p; In2 i; u8 dir : 1;"] {
        assert!(run(members, "dir").is_none(), "{members}");
    }
    // without asking for the place, its width alone
    let width = with_sites(r#"{"match": "\\bR\\((?P<b>\\w+), (?P<m>\\w+)\\);", "where": [{"member_declared_as": {"base": "b", "member": "m", "type": "\\w+ : 1(?: at .*)?"}}], "replace": "ok();"}"#);
    assert!(only_child(&width, "typedef struct { Gone g; u32 dir : 1; } O;\nvoid f(O *o) {\n    R(o, dir);\n}\n", "").is_some());
}

#[test]
fn a_helper_site_reads_the_helpers_own_parameter() {
    let rule = with_sites(r#"{"in": "helpers", "match": "(?P<b>\\w+)->(?P<m>\\w+) = 1;", "where": [{"member_declared_as": {"base": "b", "member": "m", "type": "u8 : 1 at (?P<byte>\\w+) .*"}}], "replace": "s({type_of:byte});"}"#);
    let source = "typedef struct { u8 on : 1; } A;\ntypedef struct { s32 n; u8 on : 1; } B;\nstatic inline void g(A *o) { o->on = 0; }\nstatic inline void h(B *o) { o->on = 1; }\nvoid f(A *o, B *b) {\n    g(o);\n    h(b);\n}\n";
    assert!(only_child(&rule, source, "").unwrap().contains("s(0x4);"));
}

#[test]
fn an_all_ones_byte_or_keeps_a_wide_element_whole() {
    let rule = shipped("byte_or_all_ones_wide_temp");
    let asm = "glabel f\nldrb r0, [r1]\norrs r0, r2\nstrb r0, [r1]\nendlabel f\n";
    let child = |element: &str| only_child(&rule, &format!("typedef struct {{ s32 n; {element} data[8]; }} B;\nvoid f(B *p, s32 i) {{\n    p->data[i] |= 0xFF;\n}}\n"), asm);
    assert!(child("u8").unwrap().contains("u16 or_wide = or_bytes[i];"));
    assert!(child("s16").is_some());
    assert!(child("u32").is_none() && child("s32").is_none() && child("Unknown").is_none());
}

#[test]
fn a_declaration_stays_out_of_a_site_that_starts_above_it() {
    let rule = with_sites(r#"{"match": "^    s32 (?P<v>\\w+);\\n(?P<rest>    s32 \\w+;\\n)?    (?P=v) = (?P<e>[^;]+);", "declare": "s32 *fresh_{v} = &{e};", "replace": "    s32 {v};\n{rest}    {v} = *fresh_{v};"}"#);
    let run = |before: &str| only_child(&rule, &format!("void f(S *p) {{\n{before}    s32 v;\n    s32 w;\n    v = p->a;\n    g(v);\n}}\n"), "").unwrap();
    // the match runs from a declaration past the head of the body, where the new one would have gone
    assert_eq!(run(""), "void f(S *p) {\n    s32 *fresh_v = &p->a;\n    s32 v;\n    s32 w;\n    v = *fresh_v;\n    g(v);\n}\n");
    assert_eq!(run("    s32 u;\n"), "void f(S *p) {\n    s32 u;\n    s32 *fresh_v = &p->a;\n    s32 v;\n    s32 w;\n    v = *fresh_v;\n    g(v);\n}\n");
}

#[test]
fn a_declared_type_lends_its_named_groups_to_the_edit() {
    let rule = with_sites(r#"{"match": "^    (?P<p>\\w+)->(?P<m>\\w+)\\[(?P<i>\\w+)\\]->(?P<f>\\w+) = (?P<v>\\w+);", "where": [{"member_declared_as": {"base": "p", "member": "m", "type": "(?P<elem>[\\w ]+ \\*+) \\[\\w+\\]"}}], "declare": "{type_of:elem}__{m};", "replace": "    __{m} = ({type_of:elem}) {p}->{m}[{i}];\n    __{m}->{f} = {v};"}"#);
    let run = |member: &str| only_child(&rule, &format!("typedef struct {{ s32 n; {member}; }} O;\nvoid f(O *o, s32 i) {{\n    o->t[i]->flag = 1;\n}}\n"), "");
    let child = run("Veh *t[4]").unwrap();
    assert!(child.contains("{\n    Veh *__t;\n    __t = (Veh *) o->t[i];\n    __t->flag = 1;\n}"), "{child}");
    assert!(run("struct Veh *t[4]").unwrap().contains("    struct Veh *__t;\n"));
    // not an array of pointers: the guard does not hold, so nothing is lent
    assert!(run("Veh t[4]").is_none() && run("Veh **t").is_none());
    // a variable's own type is read the same way
    let rule = with_sites(r#"{"match": "^    (?P<p>\\w+)\\[0\\] = 0;", "where": [{"declared_as": {"group": "p", "type": "(?P<elem>\\w+) \\*"}}], "replace": "    *({type_of:elem} *) {p} = 0;"}"#);
    assert!(only_child(&rule, "void f(s16 *p) {\n    p[0] = 0;\n}\n", "").unwrap().contains("*(s16 *) p = 0;"));
    refused(&with_site(r#"{"replace": "{type_of:elem} {v};"}"#), "{type_of:elem}");
    refused(&with_site(r#"{"declare": "{type_of:elem} x;"}"#), "{type_of:elem}");
}

#[test]
fn a_class_in_the_file_does_not_silence_a_rule() {
    let rule = rf::compile_rule(&json::parse(PLUS_ONE).unwrap(), "").unwrap();
    for record in ["", "struct A { int a; };\n", "class A { public: int a; };\n", "class A;\n"] {
        assert_eq!(rule.apply(&format!("{record}void f(int i) {{\n    i = i + 1;\n}}\n"), "f", "", "").len(), 1, "{record}");
    }
}

#[test]
fn a_class_lends_its_base_to_the_replacement() {
    let rule = |base: &str| {
        let text = r#"{"schema": 1, "id": "x", "description": "d", "families": ["x"], "archs": ["mips"], "sites": [{"match": "(?P<class>@IDENT@) \\*(?P<v>@IDENT@);", "replace": "{type_of:base} *{v};", "where": [{"derives_from": {"group": "class", "base": "BASE"}}]}], "children": {"all": "x"}}"#;
        json::parse(&text.replace("BASE", base)).unwrap()
    };
    let read = rf::compile_rule(&rule(r"(?P<base>\\w+)"), "").unwrap();
    for head in ["struct D : B {", "class D : public B {", "struct D : B, C {"] {
        let out = read.apply(&format!("{head} int a; }};\nvoid f(void) {{\n    D *v;\n    g(v);\n}}\n"), "f", "", "");
        assert!(out.len() == 1 && out[0].1.contains("    B *v;\n"), "{head} {out:?}");
    }
    assert!(read.apply("struct D { int a; };\nvoid f(void) {\n    D *v;\n    g(v);\n}\n", "f", "", "").is_empty());
    let other = rf::compile_rule(&rule("(?P<base>Q)"), "").unwrap();
    assert!(other.apply("struct D : B { int a; };\nvoid f(void) {\n    D *v;\n    g(v);\n}\n", "f", "", "").is_empty());
}

fn applied(id: &str, source: &str, asm: &str) -> Vec<(String, String)> {
    shipped(id).apply(source, "f", asm, "")
}

#[test]
fn spill_names_assigned_twice_and_never_read_all_go_in_one_child() {
    let source = "void f(s32 a) {\n    s32 sp54;\n    s32 sp58;\n    s32 var_t0;\n\n    for (;;) {\n        var_t0 = g(a);\n        sp54 = var_t0;\n        sp58 = (s32) var_t0;\n        h(var_t0);\n    }\n    sp54 = a;\n    sp58 = (s32) a;\n}\n";
    let got = applied("unread_spill_assignments_drop", source, "");
    assert_eq!(got[0].1, "void f(s32 a) {\n    s32 var_t0;\n\n    for (;;) {\n        var_t0 = g(a);\n        h(var_t0);\n    }\n}\n");
    // a name that is read, or whose address leaves, stays
    let read = "void f(s32 a) {\n    s32 sp54;\n\n    sp54 = a;\n    g(&sp54);\n}\n";
    assert!(applied("unread_spill_assignments_drop", read, "").is_empty());
}

#[test]
fn a_store_past_a_table_is_written_off_the_table_the_target_addresses() {
    let asm = "lui $t7, %hi(D_800D5180)\naddiu $t7, $t7, %lo(D_800D5180)\nli $t6, 5\nsw $t6, 0x1C8($t7)\n";
    let source = "void f(void) {\n    D_800D5348[0] = 5;\n    D_800D9999 = 5;\n}\n";
    let got = applied("symbol_past_table_store", source, asm);
    assert_eq!(got[0].1, "void f(void) {\n    (*(s32 *)((s8 *)&D_800D5180 + 0x1C8)) = 5;\n    D_800D9999 = 5;\n}\n");
    // a symbol the target names itself is the store's own
    assert!(applied("symbol_past_table_store", source, &format!("{asm}lui $at, %hi(D_800D5348)\n")).is_empty());
}

#[test]
fn a_record_pointer_held_in_a_local_is_read_again_at_each_use() {
    let source = "#define FLD(p, t, o) (*(t *)((u8 *)(p) + (o)))\nvoid f(u8 *s) {\n    u8 *blk;\n\n    blk = FLD(s, u8 *, 0xC);\n    FLD(blk, f32, 0xB0) = FLD(blk, f32, 0xB0) * 16.0f;\n    g(blk + 0x80);\n}\n";
    let got = applied("field_pointer_local_read_again", source, "");
    assert_eq!(got[0].1, "#define FLD(p, t, o) (*(t *)((u8 *)(p) + (o)))\nvoid f(u8 *s) {\n\n    FLD(FLD(s, u8 *, 0xC), f32, 0xB0) = FLD(FLD(s, u8 *, 0xC), f32, 0xB0) * 16.0f;\n    g(FLD(s, u8 *, 0xC) + 0x80);\n}\n");
    // the pointer it is read through is stepped before a later use: the value would be another record's
    let stepped = source.replace("    g(blk + 0x80);", "    s += 4;\n    g(blk + 0x80);");
    assert!(applied("field_pointer_local_read_again", &stepped, "").is_empty());
    // a call that is not one of the file's macros must not run again
    let called = source.replace("blk = FLD(s, u8 *, 0xC);", "blk = next(s);");
    assert!(applied("field_pointer_local_read_again", &called, "").is_empty());
}

#[test]
fn a_parameter_copy_is_declared_after_the_other_locals() {
    let source = "void f(u8 *arg0_in) {\n    u8 *arg0;\n    s32 p;\n    s32 q = (s32) 3;\n    arg0 = arg0_in;\n    g(arg0, p, q);\n}\n";
    let got = applied("parameter_copy_declared_last", source, "");
    assert_eq!(got[0].1, "void f(u8 *arg0_in) {\n    s32 p;\n    s32 q = (s32) 3;\n    u8 *arg0;\n    arg0 = arg0_in;\n    g(arg0, p, q);\n}\n");
}

// arithmetic on captured numbers and addresses

#[test]
fn a_number_guard_accepts_refuses_and_computes_the_template() {
    let text = r#"{"schema": 1, "id": "halve", "families": ["halve"], "children": {"all": "halve"},
      "sites": [{"match": "step\\((?P<a>-?[0-9]+), (?P<b>-?[0-9]+)\\);", "where": [{"number_holds": "b - a == 2 && b % 2 == 0"}], "replace": "half({=b / 2}, {=a - b:x});"}]}"#;
    let rule = rf::parse_rule(text, "x").unwrap();
    assert_eq!(rule.apply("void f(void) {\n    step(2, 4);\n}\n", "f", "", ""), [("halve".to_string(), "void f(void) {\n    half(2, -0x2);\n}\n".to_string())]);
    assert!(rule.apply("void f(void) {\n    step(1, 3);\n}\n", "f", "", "").is_empty());
    refused(&with_site(r#"{"where": [{"number_holds": "nope == 1"}]}"#), "number_holds");
    refused(&with_site(r#"{"where": [{"number_holds": "v +"}]}"#), "number_holds");
    refused(&with_site(r#"{"replace": "{=nope + 1}"}"#), "not arithmetic");
}

#[test]
fn an_asm_match_is_chosen_by_what_holds_of_it() {
    let text = r#"{"schema": 1, "id": "off_table", "families": ["off_table"], "children": {"all": "off_table"},
      "sites": [{"match": "D_(?P<g>[0-9A-F]{8}) = 1;",
        "where": [{"asm_matches": "%lo\\(D_(?P<b>[0-9A-F]{8})\\)\\n[\\s\\S]{0,60}?, (?P<off>0x[0-9A-F]+)\\(", "holds": "hex(g) == hex(b) + off"}],
        "replace": "AT(D_{asm:b}, {asm:off}) = 1;"}]}"#;
    let rule = rf::parse_rule(text, "x").unwrap();
    let asm = "addiu $t1, $t1, %lo(D_80001000)\nsw $t0, 0x10($t1)\naddiu $t2, $t2, %lo(D_80002000)\nsw $t0, 0x24($t2)\n";
    let source = "void f(void) {\n    D_80002024 = 1;\n}\n";
    assert_eq!(rule.apply(source, "f", asm, ""), [("off_table".to_string(), "void f(void) {\n    AT(D_80002000, 0x24) = 1;\n}\n".to_string())]);
    assert!(rule.apply("void f(void) {\n    D_80002028 = 1;\n}\n", "f", asm, "").is_empty());
}

#[test]
fn a_store_the_draft_lost_beside_a_table_is_written_back() {
    let asm = "addiu $t1, $t1, %lo(D_800D42B4)\nli $t0, 8\nsh $t0, 0xCC($t1)\naddiu $t7, $t7, %lo(D_800D42B4)\nli $t9, 8\nsh $t9, 0x104($t7)\n";
    let got = applied("symbol_store_table_offset_lost_twin", "void f(void) {\n    D_800D43B8 = 8;\n}\n", asm);
    assert_eq!(got[0].1, "void f(void) {\n    (*(s16 *)((s8 *)D_800D42B4 + 0xCC)) = 8;\n    (*(s16 *)((s8 *)D_800D42B4 + 0x104)) = 8;\n}\n");
}

#[test]
fn two_literal_counters_and_two_bodies_become_one_unit_counter_loop() {
    let source = "void f(u8 *p) {\n    s32 j;\n    s32 k;\n    u8 v;\n    for (j = -16, k = -14; k != 18; j += 4, k += 4) {\n        v = g(j);\n        *p++ = v;\n        v = g(k);\n        *p++ = v;\n    }\n}\n";
    let got = applied("unrolled_twice_literal_counters_unit_for", source, "");
    assert!(got[0].1.contains("for (j = 0; j < 16; j++, p++) {\n        v = g(") && got[0].1.contains("*p = v;") && !got[0].1.contains("k"), "{}", got[0].1);
}

#[test]
fn a_later_site_agrees_with_what_an_earlier_one_captured() {
    // the row pointer's assignment names the table and stride; the uses and the extern follow them
    let rule = rule_of(
        r#"{"match": "^[ \\t]*(?P<row>\\w+) = &(?P<t>\\w+)\\[(?P<i>\\w+) \\* (?P<k>\\d+)\\];\\n", "replace": "", "drop_unused": ["row"], "must_vanish": ["row"]},
           {"match": "\\b@SAME:row@\\[(?P<x>[^\\[\\]]+)\\]", "replace": "{same:t}[{same:i}][{x}]"},
           {"in": "declarations", "match": "\\bs32 @SAME:t@\\[\\];", "replace": "s32 {same:t}[][{same:k}];"}"#,
    );
    let source = "extern s32 T[];\nextern s32 U[];\nvoid f(s32 a) {\n    s32 *row;\n    row = &T[a * 100];\n    row[0] = U[1] + row[a - 1];\n}\n";
    let got = rule.apply(source, "f", "", "");
    assert_eq!(got.len(), 1, "{got:?}");
    assert_eq!(got[0].1, "extern s32 T[][100];\nextern s32 U[];\nvoid f(s32 a) {\n    T[a][0] = U[1] + T[a][a - 1];\n}\n");
    // no earlier edit captured the name: the later sites have nothing to agree with
    assert!(rule.apply("extern s32 T[];\nvoid f(s32 a) {\n    T[0] = a;\n}\n", "f", "", "").is_empty());

    refused(&with_site(r#"{"match": "@SAME:v@ = 1;", "replace": "x;"}"#), "earlier site");
    refused(&with_site(r#"{"match": "a = 1;", "replace": "{same:v};"}"#), "earlier site");
}

/// The sentences for the plus_one rule with some keys of its site and its `children` replaced.
fn site_sentences(site: &str, children: &str) -> Vec<String> {
    rf::problems(&rule_with(|m| {
        if !site.is_empty() {
            let Json::Array(mut sites) = site_with(site) else { unreachable!() };
            // two sites when `children` crosses them
            if children.contains("cross") {
                sites.push(sites[0].clone());
            }
            m.iter_mut().find(|(k, _)| k == "sites").unwrap().1 = Json::Array(sites);
        }
        if !children.is_empty() {
            set(m, "children", children);
        }
    }))
}

const STAGED: &str = "glabel f\nlui $a2, %hi(D_10)\nlui $a1, %hi(D_20)\nlw $a2, %lo(D_10)($a2)\naddiu $a1, $a1, %lo(D_20)\njal g\nor $a0, $zero, $zero\n";

#[test]
fn a_spare_local_carries_a_loaded_argument() {
    let run = |source: &str| applied("ido_global_load_argument_spare_local", source, STAGED);
    // `a` is read after the call and `p` is no word: `b`, used before and not again, is the one lent; `c` is never used
    let source = "extern u8 D_10[];\nextern s32 D_20;\n\nvoid f(void) {\n    s32 *p;\n    s32 c;\n    s32 a;\n    s32 b;\n\n    b = h();\n    a = b + 1;\n    g(0, &D_20, *(s32 *) D_10);\n    h(a);\n}\n";
    let out = run(source);
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].1, source.replace("    g(0, &D_20, *(s32 *) D_10);", "    b = *(s32 *) D_10;\n    g(0, &D_20, b);"));
    // with none in use, a declared one nothing uses; none when its address is taken, it is volatile, or the site reads it
    assert!(run(&source.replace("s32 b;", "volatile s32 b;"))[0].1.contains("    c = *(s32 *) D_10;\n    g(0, &D_20, c);"));
    let only_b = source.replace("    s32 c;\n", "");
    assert_eq!(run(&only_b).len(), 1);
    // a `register` local is lent only when no other can be
    assert!(run(&source.replace("s32 b;", "register s32 b;"))[0].1.contains("    c = *(s32 *) D_10;\n    g(0, &D_20, c);"));
    assert!(run(&only_b.replace("s32 b;", "register s32 b;"))[0].1.contains("    b = *(s32 *) D_10;\n    g(0, &D_20, b);"));
    assert!(run(&only_b.replace("b = h();", "h(&b);")).is_empty());
    assert!(run(&only_b.replace("s32 b;", "volatile s32 b;")).is_empty());
    assert!(run(&only_b.replace("g(0,", "g(b,")).is_empty());
    // a global that is a word already needs no cast, and one that is not is left alone
    let bare = only_b.replace("*(s32 *) D_10", "D_10").replace("extern u8 D_10[];", "extern s32 D_10;");
    assert!(run(&bare)[0].1.contains("    b = D_10;\n    g(0, &D_20, b);"));
    assert!(run(&bare.replace("extern s32 D_10;", "extern u8 D_10[];")).is_empty());
    // the addresses in our order: nothing to repair
    assert!(applied("ido_global_load_argument_spare_local", source, &STAGED.replace("lui $a2, %hi(D_10)\nlui $a1, %hi(D_20)", "lui $a1, %hi(D_20)\nlui $a2, %hi(D_10)")).is_empty());
}

const TINTS: &str = "void f(s32 k, f32 *out, f32 r, f32 b) {\n    f32 x;\n    f32 kr;\n    f32 kb;\n    s32 n;\n\n    switch (k) {\n    case 4:\n        kr = 1.0f - r;\n        kb = 1.0f - b;\n        n = 2;\n        out[0] = kr + kb;\n        break;\n    case 2:\n        out[1] = r * b + x;\n        break;\n    }\n}\n";

#[test]
fn an_unset_local_is_each_local_another_arm_sets() {
    let run = |source: &str| applied("uninitialized_float_from_other_arm", source, "glabel f\nlwc1 $ft4, 0x84($sp)\n");
    // one child for each float the function sets (never `n`), the read renamed and the stand-in's declaration gone
    let out = run(TINTS);
    let named = |k: &str| TINTS.replace("    f32 x;\n", "").replace("r * b + x;", &format!("r * b + {k};"));
    assert_eq!(out.iter().map(|c| c.1.clone()).collect::<Vec<_>>(), [named("kr"), named("kb")]);
    // a local something sets, steps or hands out by address is no stand-in, nor is one nothing reads
    for set in ["x = 0.0f;", "x += b;", "x++;", "g(&x);"] {
        assert!(run(&TINTS.replace("n = 2;", set)).is_empty(), "{set}");
    }
    assert!(run(&TINTS.replace(" + x;", ";")).is_empty());
    // a comparison sets nothing, and a member of that name is not the local
    assert_eq!(run(&TINTS.replace("n = 2;", "n = x == b;")).len(), 2);
    assert_eq!(run(&TINTS.replace("n = 2;", "p->x = b;")).len(), 2);
    let has = |found: Vec<String>, words: &str| assert!(found.iter().any(|p| p.contains(words)), "{found:?}");
    assert_eq!(site_sentences(r#"{"unset_local": {"as": "n", "type": "s32"}, "replace": "{lead}{n} = {v};"}"#, ""), Vec::<String>::new());
    has(site_sentences(r#"{"unset_local": {"as": "v", "type": "s32"}}"#, ""), "\"unset_local\" is");
    has(site_sentences(r#"{"unset_local": "s32"}"#, ""), "\"unset_local\" is");
    has(site_sentences(r#"{"unset_local": {"as": "n", "type": "s32"}, "in": "signature"}"#, ""), "in the body");
}

#[test]
fn a_spare_local_no_loop_has_named_yet_is_lent_inside_it() {
    let asm = "glabel f\nlw $a2, 0x20($t0)\n";
    let run = |source: &str| applied("tested_element_spare_pointer", source, asm);
    let source = "void f(W *w) {\n    s32 i;\n    void *obj;\n\n    obj = w->top;\n    g(obj);\n    for (i = 0; i < 4; i++) {\n        if (w->a[i] != 0 && h(w, w->a[i], &i)) {\n            g(w->a[i]);\n        }\n    }\n}\n";
    let out = run(source);
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].1, source.replace("        if (w->a[i] != 0 && h(w, w->a[i], &i)) {", "        obj = (void *) w->a[i];\n        if (obj != 0 && h(w, obj, &i)) {"));
    // a pass that reads it before the site, or a read after it, would see the new value
    assert!(run(&source.replace("        if (w->a[i] != 0", "        g(obj);\n        if (w->a[i] != 0")).is_empty());
    assert!(run(&source.replace("i < 4;", "i < 4 && obj;")).is_empty());
    assert!(run(&source.replace("            g(w->a[i]);", "            g(obj);")).is_empty());
    assert!(run(&source.replace("    }\n}\n", "    }\n    g(obj);\n}\n")).is_empty());
    // the same in a loop around the loop
    let nested = source.replace("    for (i = 0;", "    while (k(w)) {\n    for (i = 0;").replace("    }\n}\n", "    }\n    }\n}\n");
    assert_eq!(run(&nested).len(), 1);
    assert!(run(&nested.replace("while (k(w)) {", "while (k(w)) {\n    g(obj);")).is_empty());
}

#[test]
fn a_cross_takes_one_edit_of_every_site() {
    let asm = "glabel f\nlui $fp, (0x80000 >> 16)\naddiu $s6, $zero, 0x1\nlui $s5, (0x80000 >> 16)\n";
    let source = "s32 f(R *p) {\n    s32 n;\n    n = 0;\n    p->a = 1;\n    while (p != 0) {\n        if (p->k & 0x00080000) {\n            n++;\n        }\n        p->b = n;\n        p->c = 2;\n        h(p,\n            n);\n        if (p->m & 0x00080000) {\n            n += 2;\n        }\n        p = p->next;\n    }\n    return n;\n}\n";
    let out = applied("ido_loop_block_split_unshared_constant", source, asm);
    // two places inside a straight run of the loop (never the ones before it, or before an `if`), one literal unsigned
    let split = |after: &str| source.replace(after, &format!("{after}\n        if (1) {{}}")).replacen("0x00080000", "0x00080000u", 1);
    assert_eq!(out.iter().map(|c| c.1.clone()).collect::<Vec<_>>(), [split("p->b = n;"), split("p->c = 2;")]);
    assert!(applied("ido_loop_block_split_unshared_constant", source, &asm.replace("lui $s5, (0x80000 >> 16)\n", "")).is_empty());
    assert!(applied("ido_loop_block_split_unshared_constant", &source.replace("while (p != 0)", "if (p != 0)"), asm).is_empty());
}

#[test]
fn the_new_keys_say_what_is_wrong_with_them() {
    let cross = r#"{"cross": {"family": "plus_one", "max": 16}}"#;
    let site = r#"{"spare_local": {"as": "n", "type": "s32"}, "where": [{"inside_loop": true}], "replace": "{lead}{n} = {v};"}"#;
    assert_eq!(site_sentences(site, cross), Vec::<String>::new());
    let has = |found: Vec<String>, words: &str| assert!(found.iter().any(|p| p.contains(words)), "{found:?}");
    has(site_sentences(r#"{"spare_local": {"as": "v", "type": "s32"}}"#, ""), "\"spare_local\" is");
    has(site_sentences(r#"{"spare_local": "s32"}"#, ""), "\"spare_local\" is");
    has(site_sentences(r#"{"spare_local": {"as": "n", "type": "(s32"}}"#, ""), "\"spare_local\" is");
    has(site_sentences(r#"{"spare_local": {"as": "n", "type": "s32"}, "in": "signature"}"#, ""), "in the body");
    has(site_sentences(r#"{"replace": "{lead}{n};"}"#, ""), "has no group for");
    has(site_sentences(r#"{"where": [{"inside_loop": 1}]}"#, ""), "\"inside_loop\" is true");
    has(site_sentences("", cross), "needs two sites");
    has(site_sentences("{}", r#"{"cross": {"family": "plus_one"}}"#), "\"children.cross\" is");
    has(site_sentences("{}", r#"{"cross": {"family": "plus_one", "max": 25}}"#), "\"children.cross\" is");
    has(site_sentences("{}", r#"{"all": "plus_one", "cross": {"family": "plus_one", "max": 24}}"#), "at most 24 children");
    has(site_sentences(r#"{"must_vanish": ["v"]}"#, cross), "has no");
}

#[test]
fn a_loops_address_index_and_position_are_written_as_the_target_works_them_out() {
    let asm = "lui $at, (0x80376F2C >> 16)\nori $at, $at, (0x80376F2C & 0xFFFF)\nsll $v0, $a1, 1\naddu $v0, $v0, $at\n";
    let source = "void f(void) {\n    s32 i;\n    s32 j;\n    for (i = 0; i < 16; i++) {\n        for (j = 0; j < 48; j++) {\n            ((u16 *)0x80376F2C)[j + i * 640] = 0;\n        }\n    }\n}\n";
    let out = applied("ido_absolute_table_index_block_local", source, asm);
    assert_eq!(out[0].1, source.replace("            ((u16 *)0x80376F2C)[j + i * 640] = 0;", "            {\n                s32 table_index;\n                table_index = j + i * 640;\n                ((u16 *) 0x80376F2C)[table_index] = 0;\n            }"));
    assert!(applied("ido_absolute_table_index_block_local", source, &asm.replace("6F2C", "7F2C")).is_empty());

    let source = "void f(s32 a, s32 i) {\n    char b[4];\n    if (i < 16) {\n        P = (u16 *)(0x80300000 + (i * 20 + 56) * 1280 + 252);\n        g(b);\n        P = (u16 *)(0x80300000 + (i * 20 + 56) * 1280 + 812);\n    } else {\n        P = (u16 *)(0x80300000 + (i * 20 + 60) * 1280 + 188);\n    }\n}\n";
    let out = applied("ido_repeated_row_position_head_local", source, "addiu $v0, $v0, 0x38\n");
    assert_eq!(
        out[0].1,
        source.replace("(i * 20 + 56)", "row_position").replace("(i * 20 + 60)", "(row_position + (60 - 56))").replace("    char b[4];\n", "    char b[4];\n    s32 row_position = i * 20 + 56;\n")
    );
    // folded in the target too, or a counter of the function's own that no head initializer can read
    assert!(applied("ido_repeated_row_position_head_local", source, "addiu $v0, $v0, 0x10\n").is_empty());
    assert!(applied("ido_repeated_row_position_head_local", &source.replace("s32 a, s32 i", "s32 a").replace("char b[4];", "char b[4];\n    s32 i;"), "addiu $v0, $v0, 0x38\n").is_empty());
    assert!(applied("ido_repeated_row_position_head_local", &source.replace("g(b);", "i++;"), "addiu $v0, $v0, 0x38\n").is_empty());

    let source = "void f(void) {\n    s32 i;\n    g(&D_10[i]);\n    for (i = 0; i < 16; i++) {\n        D_20[i] = g(0, i, &D_10[i]);\n    }\n}\n";
    let asm = "lui $t2, %hi(D_10)\naddiu $t2, $t2, %lo(D_10)\nsll $t1, $s0, 5\naddu $a2, $t1, $t2\njal g\n";
    assert_eq!(applied("ido_loop_element_address_as_pointer_sum", source, asm)[0].1, source.replace("i, &D_10[i]", "i, D_10 + i"));
    assert!(applied("ido_loop_element_address_as_pointer_sum", source, "jal g\n").is_empty());
}

#[test]
fn only_holds_proves_a_flag_from_its_assignments_and_its_predicate() {
    let rule = with_sites(r#"{"match": "if \\((?P<f>\\w+)\\) \\{", "where": [{"only_holds": {"group": "f", "values": [0, 1]}}], "replace": "if ({f} > 1) { D = 0; }\n    if ({f}) {"}"#);
    let run = |helper: &str, body: &str| only_child(&rule, &format!("extern s32 D;\n{helper}\nvoid f(s32 x) {{\n{body}    if (ok) {{\n        g(x);\n    }}\n}}\n"), "").is_some();
    let good = "static inline s32 pred(s32 s) {\n    s32 bad = 0;\n    D = get(s);\n    if (D != 0 || check(s) == 0) {\n        bad = 1;\n    }\n    return bad;\n}";
    let call = "    s32 ok = pred(x);\n";
    assert!(run(good, call));
    assert!(run("static __inline__ int pred(int s) { if (s) { return 1; } return 0; }", call));
    assert!(run("extern \"C\" {\nstatic inline s32 pred(s32 s) { return 0; }\n}", call));
    // the flag written in the body, as before
    assert!(run("", "    s32 ok;\n    ok = 0;\n    if (x) {\n        ok = 1;\n    }\n"));
    // read in ways that cannot write it
    assert!(run(good, "    s32 ok = pred(x);\n    if (ok > 1) D = 1;\n    if (!ok && x) D = 2;\n    h(ok != 0);\n"));
    for helper in [
        // another value, returned or held
        "static inline s32 pred(s32 s) { if (s) { return 2; } return 0; }",
        "static inline s32 pred(s32 s) { return s; }",
        "static inline s32 pred(s32 s) { return s != 0; }",
        "static inline s32 pred(s32 s) { s32 bad = 0; bad = s; return bad; }",
        "static inline s32 pred(s32 s) { s32 bad = 0; bad += s; return bad; }",
        "static inline s32 pred(s32 s) { s32 bad = 0; set(&bad); return bad; }",
        "static inline s32 pred(s32 s) { s32 bad = 0; set(bad); return bad; }",
        "static inline s32 pred(s32 s) { s32 bad; if (s) { bad = 1; } return bad; }",
        "static inline s32 pred(s32 bad) { if (bad) { bad = 1; } return bad; }",
        "static inline s32 pred(s32 s) { s32 bad = 0; if (s) { return bad; } return s; }",
        // it can fall off its end
        "static inline s32 pred(s32 s) { if (s) return 0; }",
        "static inline s32 pred(s32 s) { if (s) { return 1; } else return 0; }",
        // not defined here, not the only one, not a helper, or a macro
        "static inline s32 pred(s32 s);",
        "s32 pred(s32);",
        "",
        "static inline s32 pred(s32 s) { return 0; }\nstatic inline s32 pred(f32 s) { return 2; }",
        "s32 pred(f32);\nstatic inline s32 pred(s32 s) { return 0; }",
        "s32 pred(s32 s) { return 0; }",
        "struct R { static inline s32 pred(s32 s) { return 0; } };",
        "#define pred(s) 2\nstatic inline s32 pred(s32 s) { return 0; }",
        "static inline s32 pred(s32 s) { return 0; }\n#define pred(s) ((s) + 2)",
        "#define BAIL if (D) return 2\nstatic inline s32 pred(s32 s) { BAIL; return 0; }",
        "static inline s32 pred(s32 s) { asm(\"\"); return 0; }",
    ] {
        assert!(!run(helper, call), "{helper}");
    }
    for body in [
        "    s32 ok = pred(x);\n    ok = x;\n",
        "    s32 ok = pred(x);\n    ok |= x;\n",
        "    s32 ok = pred(x);\n    ok++;\n",
        "    s32 ok = pred(x);\n    set(&ok);\n",
        "    s32 ok = pred(x);\n    set(ok);\n",
        "    s32 ok = pred(x);\n    s32 *p = &ok;\n",
        "    s32 ok = pred(x);\n    s32 &r = ok;\n",
        "    s32 ok = pred(x);\n    (ok) = 5;\n",
        "    s32 ok = pred(x) + 1;\n",
        "    s32 ok = pred(x), y = 0;\n",
        "    s32 ok = x;\n",
        "    s32 ok;\n    if (x) ok = 1;\n",
        "    s32 ok;\n    if (x) {\n        ok = 1;\n    }\n",
        "    { s32 ok = 0; }\n",
        "    s32 (*pred)(s32) = other;\n    s32 ok = pred(x);\n",
        "    static s32 ok = 0;\n",
        "    goto done;\n    s32 ok = pred(x);\ndone:\n",
    ] {
        assert!(!run(good, body), "{body}");
    }
    // the header's macro or its own declaration of the name, and a flag that is a parameter or a global
    let source = format!("{good}\nvoid f(s32 x) {{\n    s32 ok = pred(x);\n    if (ok) {{\n    }}\n}}\n");
    assert!(only_child(&rule, &source, "").is_some());
    assert!(only_child(&rule, &format!("extern s32 ok;\n{good}\nvoid f(s32 x) {{\n    if (ok) {{\n    }}\n}}\n"), "").is_none());
    assert!(only_child(&rule, &format!("{good}\nvoid f(s32 ok) {{\n    ok = 0;\n    if (ok) {{\n    }}\n}}\n"), "").is_none());
    refused(&with_site(r#"{"where": [{"only_holds": {"group": "nope", "values": [0]}}]}"#), "only_holds");
    refused(&with_site(r#"{"where": [{"only_holds": {"group": "v", "values": []}}]}"#), "only_holds");
    refused(&with_site(r#"{"where": [{"only_holds": {"group": "v", "values": ["0"]}}]}"#), "only_holds");
}

#[test]
fn helper_like_reads_the_called_helper() {
    let rule = with_sites(r#"{"match": "(?P<f>\\w+)\\((?P<a>\\w+)\\);", "where": [{"helper_like": {"group": "f", "definition": "\\(s32 (?P<x>\\w+)\\) \\{ G = (?P=x) \\+ (?P<k>\\w+); \\}"}}], "replace": "G = {a} + {type_of:k};"}"#);
    let run = |helper: &str| only_child(&rule, &format!("extern s32 G;\n{helper}\nvoid f(s32 v) {{\n    set(v);\n}}\n"), "");
    let out = run("static inline void set(s32 n)\n{\n    /* adds */\n    G = n + K;\n}").expect("a helper with that body");
    assert!(out.contains("    G = v + K;\n"), "{out}");
    // another body, more after it, not a helper of the file, only declared, and a literal the squeezed text would hide
    for helper in [
        "static inline void set(s32 n) { G = n - K; }",
        "static inline void set(s32 n) { G = n + K; G++; }",
        "static inline void set(s32 n, s32 m) { G = n + K; }",
        "void set(s32 n) { G = n + K; }",
        "static void set(s32 n);",
        "static inline void set(s32 n) { G = n + K; \"x\"; }",
    ] {
        assert!(run(helper).is_none(), "{helper}");
    }
    refused(&with_site(r#"{"where": [{"helper_like": {"group": "nope", "definition": "x"}}]}"#), "helper_like");
    refused(&with_site(r#"{"where": [{"helper_like": {"group": "v"}}]}"#), "helper_like");
}

#[test]
fn a_steady_read_is_written_out_only_while_the_member_stays() {
    let rule = with_sites(r#"{"match": "^[ \\t]*(?P<t>\\w+) = (?P<e>\\w+->\\w+);[ \\t]*\\n", "replace": "", "inline_reads": {"local": "t", "value": "e", "steady": true}, "drop_unused": ["t"]}"#);
    let run = |between: &str, tail: &str| {
        only_child(&rule, &format!("#define BIT(p) ((p)->b >> 3)\n#define CLR(p) ((p)->fl = 0)\nvoid f(Obj *p, s32 *q) {{\n    s32 t;\n    s32 n;\n    t = p->fl;\n    if (t & 1) {{\n{between}    }}\n    if (t & 2) p->a = 1;\n{tail}}}\n"), "")
    };
    let out = run("        if (BIT(p)) p->a = 0;\n        n = 0;\n        { u32 v = BIT(p); p->c = v; }\n        n++;\n        p->c--;\n", "    g(p);\n    p->fl = 0;\n").expect("only other members are stored");
    assert!(out.contains("    if (p->fl & 1) {\n") && out.contains("    if (p->fl & 2) p->a = 1;\n") && !out.contains("s32 t;"), "{out}");
    // a call, a macro that stores, the member itself, a store through a pointer or an index, the record changed
    for between in ["        g(p);\n", "        CLR(p);\n", "        p->fl = 0;\n", "        p->fl |= 4;\n", "        n = p->fl++;\n", "        ++p->fl;\n", "        if (n) n = 0; else ++p->fl;\n", "        *q = 0;\n", "        q[1] = 0;\n", "        ++*q;\n", "        p->fn->go();\n", "        (*p->go)(p);\n", "        p = 0;\n"] {
        assert!(run(between, "").is_none(), "{between}");
    }
    // a store after the last read, which a loop's next pass comes after
    let looped = "void f(Obj *p) {\n    s32 t;\n    t = p->fl;\n    while (p->n) {\n        if (t & 1) p->a = 1;\n        p->fl = 0;\n    }\n}\n";
    assert!(only_child(&rule, looped, "").is_none());
    assert!(only_child(&rule, &looped.replace("p->fl = 0", "p->n = 0"), "").is_some());
    refused(&with_site(r#"{"inline_reads": {"local": "v", "value": "v", "steady": false}}"#), "inline_reads");
}

#[test]
fn float_product_asks_the_literal_to_be_the_product() {
    let rule = with_sites(r#"{"match": "D = (?P<a>[\\d.]+f);\\s*T = (?P<n>\\w+);\\s*S = D \\* (?P<b>[\\d.]+f);", "where": [{"float_product": {"group": "n", "of": ["a", "b"]}}], "replace": "D = {a};\n    T = D * {b};\n    S = D * {b};"}"#);
    let run = |n: &str, b: &str| only_child(&rule, &format!("void f(void) {{\n    D = 0.5f;\n    T = {n};\n    S = D * {b};\n}}\n"), "");
    assert!(run("0x400", "2048.0f").expect("0.5f * 2048.0f").contains("T = D * 2048.0f;"));
    assert!(run("256U", "512.0f").is_some());
    assert!(run("0x401", "2048.0f").is_none());
    assert!(run("half", "2048.0f").is_none());
    refused(&with_site(r#"{"where": [{"float_product": {"group": "v", "of": ["v"]}}]}"#), "float_product");
}

#[test]
fn a_prepended_helper_names_what_the_sites_captured() {
    let text = |helper: &str| {
        format!(
            r#"{{"schema": 1, "id": "one_off", "families": ["one_off"], "sites": [
              {{"match": "(?P<arr>\\w+)\\[(?P<i>\\w+)\\]\\.(?P<m>\\w+) == (?P<k>\\d+)", "replace": "{{arr}}_{{m}}_is_{{k}}({{i}})"}},
              {{"match": "(?P<arr>@SAME:arr@)\\[(?P<i>\\w+)\\]\\.(?P<m>@SAME:m@) != (?P<k>@SAME:k@)\\b", "replace": "!{{arr}}_{{m}}_is_{{k}}({{i}})", "companion": true}}],
              "prepend_unless_declared": {{"pattern": "\\b{{same:arr}}_{{same:m}}_is_{{same:k}}\\s*\\(", "text": "{helper}\n"}},
              "children": {{"all": "one_off"}}}}"#
        )
    };
    let rule = rf::compile_rule(&json::parse(&text("static __inline__ s32 {same:arr}_{same:m}_is_{same:k}(s32 i);")).unwrap(), "one_off.json").unwrap();
    let source = "void f(s32 a, s32 b) {\n    if (ARR[b].type == 2 && ARR[a].type != 2) g();\n}\n";
    let out = only_child(&rule, source, "").expect("both comparisons");
    assert!(out.starts_with("static __inline__ s32 ARR_type_is_2(s32 i);\n"), "{out}");
    assert!(out.contains("if (ARR_type_is_2(b) && !ARR_type_is_2(a)) g();"), "{out}");
    // already declared: the sites are rewritten and nothing is added
    let out = only_child(&rule, &format!("static s32 ARR_type_is_2(s32 i);\n{source}"), "").expect("both comparisons");
    assert!(!out.contains("__inline__"), "{out}");
    refused(&json::parse(&text("{same:nope}")).unwrap(), "same:nope");
}

#[test]
fn a_substitute_rewrites_every_match_inside_a_captured_block() {
    // loop_global_copy's rewrite: the global a loop reads is copied to a local before it, and only that loop reads the copy
    let rule = with_sites(
        r##"{"match": "^(?P<lead>[ \\t]*)(?P<head>while\\s*\\(\\s*(?P<g>D_\\w+) != 0\\s*\\)\\s*)\\{(?P<body>@BODY@)\\}",
            "replace": "{lead}{g}_value = {g};\n{lead}while ({g}_value != 0) {{body}}",
            "declare": "__typeof__({g}) {g}_value;",
            "substitute": [{"group": "body", "match": "(?<![\\w.>&]){g}\\b", "replace": "{g}_value"}]}"##,
    );
    let source = "extern s16 D_80001000;\nvoid f(s32 *kp) {\n    s32 i;\n\n    while (D_80001000 != 0) {\n        if (D_80001000 == 3) {\n            *kp = D_80001000 + g(\"D_80001000\"); /* D_80001000 */\n        }\n    }\n    a[i] = D_80001000;\n}\n";
    let out = only_child(&rule, source, "").expect("the loop reads the copy");
    assert_eq!(out, "extern s16 D_80001000;\nvoid f(s32 *kp) {\n    s32 i;\n\n    __typeof__(D_80001000) D_80001000_value;\n    D_80001000_value = D_80001000;\n    while (D_80001000_value != 0) {\n        if (D_80001000_value == 3) {\n            *kp = D_80001000_value + g(\"D_80001000\"); /* D_80001000 */\n        }\n    }\n    a[i] = D_80001000;\n}\n");
    // a body that never names it is another loop: an entry with no match leaves the site alone, unless it is optional
    let unread = "void f(void) {\n    while (D_80001000 != 0) {\n        g();\n    }\n}\n";
    assert!(only_child(&rule, unread, "").is_none());
    let optional = with_sites(
        r##"{"match": "^(?P<lead>[ \\t]*)while\\s*\\(\\s*(?P<g>D_\\w+) != 0\\s*\\)\\s*\\{(?P<body>@BODY@)\\}", "replace": "{lead}while ({g}) {{body}}",
            "substitute": [{"group": "body", "match": "(?<![\\w.>&]){g}\\b", "replace": "{g}_value", "optional": true}]}"##,
    );
    assert_eq!(only_child(&optional, unread, "").unwrap(), "void f(void) {\n    while (D_80001000) {\n        g();\n    }\n}\n");
}

#[test]
fn a_substitute_follows_a_local_through_the_rest_of_the_body_with_arithmetic_on_each_use() {
    // follower_cursor_fold's rewrite: a cursor set a fixed distance from another is written as that one plus the
    // distance, which is added to each use's own offset
    let rule = with_sites(
        r##"{"match": "^[ \\t]*(?P<q>\\w+) = (?P<p>\\w+) \\+ (?P<d>0x[0-9A-Fa-f]+|\\d+);[ \\t]*\\n", "replace": "",
            "substitute": [{"region": "after", "match": "M2C_FIELD\\(\\s*{q}\\s*,(?P<t>[^,()]*),\\s*(?P<o>0x[0-9A-Fa-f]+|\\d+)\\s*\\)", "replace": "M2C_FIELD({p},{t}, {=o + d:x})"}],
            "must_vanish": ["q"], "drop_unused": ["q"]}"##,
    );
    let whole = "void f(u8 *p) {\n    u8 *q;\n\n    q = p + 0x24;\n    while (g()) {\n        M2C_FIELD(q, s32 *, 8) = M2C_FIELD(q, s16 *, 0x10) + 1;\n    }\n}\n";
    let out = only_child(&rule, whole, "").expect("every use after the statement is the leader's");
    assert_eq!(out, "void f(u8 *p) {\n\n    while (g()) {\n        M2C_FIELD(p, s32 *, 0x2C) = M2C_FIELD(p, s16 *, 0x34) + 1;\n    }\n}\n");
    // a use the entry cannot rewrite keeps the follower alive: no child (`must_vanish`)
    let passed = "void f(u8 *p) {\n    u8 *q;\n\n    q = p + 0x24;\n    M2C_FIELD(q, s32 *, 8) = 1;\n    h(q);\n}\n";
    assert!(only_child(&rule, passed, "").is_none());
    // and so does one before the statement, which "after" never reaches
    let earlier = "void f(u8 *p) {\n    u8 *q;\n\n    M2C_FIELD(q, s32 *, 4) = 9;\n    q = p + 0x24;\n    M2C_FIELD(q, s32 *, 8) = 1;\n}\n";
    assert!(only_child(&rule, earlier, "").is_none());
}

#[test]
fn a_line_above_the_function_may_be_an_inline_helper() {
    let rule = with_sites(
        r##"{"match": "(?<![\\w.>&])(?P<g>D_\\w+)\\.", "where": [{"declared_as": {"group": "g", "type": "(?P<t>\\w+)"}}],
            "declare_above": "static inline {type_of:t} *{g}_at(void) { return &{g}; }", "replace": "{g}_at()->"}"##,
    );
    let source = "extern Row D_80001000;\nextern Row D_80002000;\nvoid f(void) {\n    D_80001000.x = D_80002000.x + D_80001000.y;\n}\n";
    let out = only_child(&rule, source, "").unwrap();
    // one helper for each record, once
    let want = "extern Row D_80002000;\nstatic inline Row *D_80001000_at(void) { return &D_80001000; }\nstatic inline Row *D_80002000_at(void) { return &D_80002000; }\nvoid f(void) {\n    D_80001000_at()->x = D_80002000_at()->x + D_80001000_at()->y;\n}\n";
    assert!(out.ends_with(want), "{out}");
}

#[test]
fn a_spare_local_is_declared_as_the_local_a_group_names() {
    let rule = with_sites(
        r##"{"match": "^(?P<l>[ \\t]*)(?P<t>@IDENT@) = (?P<v>G\\.\\w+);", "spare_local": {"as": "s", "like": "t"}, "replace": "{l}{s} = {v};\n{l}{t} = {s};"}"##,
    );
    let source = "void f(void) {\n    s32 n;\n    Row *a, *b;\n    Row *c;\n    Cell *d;\n\n    n = 0;\n    a = G.rows;\n    d = G.cells;\n    c = a + 1;\n    use(a, c, d, n);\n}\n";
    let out = only_child(&rule, source, "").unwrap();
    // `c` is a Row * the function uses, set again before it is read; there is no other Cell * for `d`
    assert!(out.contains("    n = 0;\n    c = G.rows;\n    a = c;\n    d = G.cells;\n"), "{out}");
    let has = |site: &str| site_sentences(site, "");
    assert_eq!(has(r##"{"spare_local": {"as": "n", "like": "v"}}"##), Vec::<String>::new());
    assert!(has(r##"{"spare_local": {"as": "n", "like": "nope"}}"##).iter().any(|s| s.contains("\"like\"")));
    assert!(has(r##"{"unset_local": {"as": "n", "like": "v"}}"##).iter().any(|s| s.contains("\"unset_local\" is")));
}

#[test]
fn a_substitute_match_names_the_elements_arithmetic_gives() {
    // three floats a callee writes from the element at `o` on; the other elements of the word array stay words
    let rule = with_sites(
        r##"{"match": "^[ \\t]*f32 (?P<f>sp(?P<o>[0-9A-F]+));[ \\t]*\\n(?=[^}]*?\\bsp(?P<b>[0-9A-F]+)\\[)", "replace": "",
            "substitute": [{"region": "after", "match": "\\(s32\\) sp{b}\\[(?P<i>{=(hex(o) - hex(b)) / 4 + 1}|{=(hex(o) - hex(b)) / 4 + 2})\\]", "replace": "(s32) *(f32 *) &sp{b}[{i}]"}]}"##,
    );
    let source = "s32 f(void) {\n    f32 sp50;\n    s32 sp20[32];\n\n    return (s32) sp20[14] + (s32) sp20[13] + (s32) sp20[3];\n}\n";
    let out = only_child(&rule, &source.replace("    f32 sp50;\n    s32 sp20[32];\n", "    s32 sp20[32];\n    f32 sp50;\n"), "").unwrap();
    assert!(out.contains("(s32) *(f32 *) &sp20[14] + (s32) *(f32 *) &sp20[13] + (s32) sp20[3];"), "{out}");
    // 0x51 is no element's place: the arithmetic has no value, so there is no edit
    assert!(only_child(&rule, &source.replace("sp50", "sp51"), "").is_none());
}

#[test]
fn a_substitute_region_is_the_block_the_body_before_or_all_of_it() {
    let rule = |region: &str| {
        with_sites(&format!(
            r##"{{"match": "^[ \\t]*(?P<v>\\w+) = (?P<e>\\w+\\[\\d+\\]);[ \\t]*\\n", "replace": "",
                "substitute": [{{"region": "{region}", "match": "(?<![\\w.>]){{v}}(?!\\w)(?!\\s*=[^=])", "replace": "{{e}}"}}]}}"##
        ))
    };
    let source = "void f(void) {\n    g(v);\n    if (a) {\n        v = t[2];\n        h(v);\n    }\n    k(v);\n}\n";
    let got = |region: &str| only_child(&rule(region), source, "").unwrap();
    assert_eq!(got("block"), "void f(void) {\n    g(v);\n    if (a) {\n        h(t[2]);\n    }\n    k(v);\n}\n");
    assert_eq!(got("after"), "void f(void) {\n    g(v);\n    if (a) {\n        h(t[2]);\n    }\n    k(t[2]);\n}\n");
    assert_eq!(got("before"), "void f(void) {\n    g(t[2]);\n    if (a) {\n        h(v);\n    }\n    k(v);\n}\n");
    assert_eq!(got("body"), "void f(void) {\n    g(t[2]);\n    if (a) {\n        h(t[2]);\n    }\n    k(t[2]);\n}\n");
    // a match that would drop a literal no group of it carries makes no edit at all
    let literal = with_sites(r##"{"match": "^[ \\t]*(?P<v>\\w+) = 0;[ \\t]*\\n", "replace": "", "substitute": [{"region": "after", "match": "h\\([^()]*{v}\\)", "replace": "h(0)"}]}"##);
    assert!(only_child(&literal, "void f(void) {\n    v = 0;\n    h(\"s\", v);\n}\n", "").is_none());
    assert!(only_child(&literal, "void f(void) {\n    v = 0;\n    h(1, v);\n}\n", "").is_some());
}

#[test]
fn a_substitute_that_cannot_work_is_refused_with_a_sentence() {
    let has = |site: &str, words: &str| {
        let found = site_sentences(site, "");
        assert!(found.iter().any(|p| p.contains(words)), "{site}: {found:?}");
    };
    assert_eq!(site_sentences(r##"{"substitute": [{"group": "v", "match": "{lead}(?P<n>\\d+)", "replace": "{n}{v}{=n + 1}"}]}"##, ""), Vec::<String>::new());
    assert_eq!(site_sentences(r##"{"substitute": [{"region": "block", "match": "x", "replace": "", "optional": true}]}"##, ""), Vec::<String>::new());
    has(r##"{"substitute": {"group": "v", "match": "x", "replace": "y"}}"##, "\"substitute\" is a list");
    has(r##"{"substitute": []}"##, "\"substitute\" is a list");
    has(r##"{"substitute": [{"group": "nope", "match": "x", "replace": "y"}]}"##, "\"substitute\" is a list");
    has(r##"{"substitute": [{"group": "v", "region": "after", "match": "x", "replace": "y"}]}"##, "\"substitute\" is a list");
    has(r##"{"substitute": [{"region": "elsewhere", "match": "x", "replace": "y"}]}"##, "\"substitute\" is a list");
    has(r##"{"substitute": [{"group": "v", "match": "x"}]}"##, "\"substitute\" is a list");
    has(r##"{"substitute": [{"group": "v", "match": "x", "replace": "y", "optional": false}]}"##, "\"substitute\" is a list");
    has(r##"{"substitute": [{"group": "v", "match": "(x", "replace": "y"}]}"##, "not a valid regular expression");
    has(r##"{"substitute": [{"group": "v", "match": "x*", "replace": "y"}]}"##, "matches the empty text");
    has(r##"{"substitute": [{"group": "v", "match": "{nope}", "replace": "y"}]}"##, "has no group for");
    has(r##"{"substitute": [{"group": "v", "match": "x", "replace": "{nope}"}]}"##, "neither its \"match\" nor the site's");
    has(r##"{"substitute": [{"group": "v", "match": "(?P<lead>x)", "replace": "y"}]}"##, "give it another name");
    has(r##"{"substitute": [{"group": "v", "match": "x", "replace": "{=nope + 1}"}]}"##, "not arithmetic on groups");
    has(r##"{"substitute": [{"group": "v", "match": "x{=nope + 1}", "replace": "y"}]}"##, "the \"match\" of a \"substitute\" has {=nope + 1}");
    has(r##"{"substitute": [{"region": "after", "match": "x", "replace": "y"}], "in": "signature"}"##, "for a site in the body");
    let five = r##"{"substitute": [{"group": "v", "match": "a", "replace": "y"}, {"group": "v", "match": "b", "replace": "y"}, {"group": "v", "match": "c", "replace": "y"}, {"group": "v", "match": "d", "replace": "y"}, {"group": "v", "match": "e", "replace": "y"}]}"##;
    has(five, "\"substitute\" is a list of at most 4");
}

#[test]
fn a_literals_site_reads_the_strings_it_cuts() {
    // string_literal_first_nul's rewrite: a literal that runs past its terminator is cut at its first `\0`
    let site = |literals: &str| {
        with_sites(&format!(
            r##"{{"match": "(?P<head>\"(?:[^\"\\\\\\n]|\\\\(?!0(?![0-7]))[^\\n])*)\\\\0(?![0-7])(?:[^\"\\\\\\n]|\\\\[^\\n])+\"", "replace": "{{head}}\""{literals}}}"##
        ))
    };
    let source = "void f(void) {\n    g(\"A\\0B\\0\", \"ok\\0\", \"\\012\"); /* \"C\\0D\" */\n}\n";
    assert_eq!(only_child(&site(r#", "literals": true"#), source, "").unwrap(), "void f(void) {\n    g(\"A\", \"ok\\0\", \"\\012\"); /* \"C\\0D\" */\n}\n");
    // without it a pattern sees blanks where the literal stands
    assert!(only_child(&site(""), source, "").is_none());
    assert!(only_child(&site(r#", "literals": false"#), source, "").is_none());
    assert!(site_sentences(r#"{"literals": 1}"#, "").iter().any(|p| p.contains("\"literals\" is true or false")));
}

#[test]
fn a_name_worked_out_from_an_address_is_written_and_declared_above_the_function() {
    // symbol_sum_own_symbol's rewrite: a byte symbol plus a constant is the symbol at that address
    let rule = with_sites(
        r##"{"match": "(?<![\\w.>&])D_(?P<a>[0-9A-F]{8})\\s*\\+\\s*(?P<k>0x[0-9A-Fa-f]+|\\d+)\\b(?=\\s*[,)])", "replace": "D_{=hex(a) + k:08X}",
            "declare_above": "extern u8 D_{=hex(a) + k:08X}[];"}"##,
    );
    assert_eq!(rule.needs, ["source", "name", "header"]);
    let source = "extern u8 D_80094700[];\nvoid f(void) {\n    g(D_80094700 + 4);\n    g(D_80094700 + 0x4);\n    h(D_00094700 + 0x1C, 1);\n}\n";
    let want = "extern u8 D_80094700[];\nextern u8 D_80094704[];\nextern u8 D_0009471C[];\nvoid f(void) {\n    g(D_80094704);\n    g(D_80094704);\n    h(D_0009471C, 1);\n}\n";
    assert_eq!(only_child(&rule, source, "").unwrap(), want);
    // a line the file or its header already has is not written again
    let declared = format!("extern u8 D_80094704[];\n{source}");
    assert_eq!(only_child(&rule, &declared, "").unwrap().matches("extern u8 D_80094704[];").count(), 1);
    let out = rule.apply(source, "f", "", "extern u8 D_0009471C[];\n");
    assert!(!out[0].1.contains("extern u8 D_0009471C[];") && out[0].1.contains("extern u8 D_80094704[];\nvoid f"), "{}", out[0].1);
    // bare digits, and a value that is no name
    let bare = with_sites(r##"{"match": "\\bK\\((?P<n>-?\\d+)\\)", "replace": "K_{=n:X}"}"##);
    assert_eq!(only_child(&bare, "void f(void) {\n    g(K(255));\n}\n", "").unwrap(), "void f(void) {\n    g(K_FF);\n}\n");
    assert!(only_child(&bare, "void f(void) {\n    g(K(-1));\n}\n", "").is_none());
    let has = |site: &str, words: &str| assert!(site_sentences(site, "").iter().any(|p| p.contains(words)), "{site}");
    has(r##"{"declare_above": "extern u8 x[]"}"##, "\"declare_above\" is one line");
    assert_eq!(site_sentences(r##"{"declare_above": "static inline T *{v}_at(void) { return &{v}; }"}"##, ""), Vec::<String>::new());
    has(r##"{"declare_above": "T *{v}_at(void) { return &{v}; }"}"##, "\"declare_above\" is one line");
    has(r##"{"declare_above": "extern u8 {nope}[];"}"##, "has no group for");
    has(r##"{"declare_above": "extern u8 D_{=nope:08X}[];"}"##, "not arithmetic on groups");
}

#[test]
fn inside_loop_false_takes_only_a_site_outside_every_loop() {
    let rule = |inside: &str| with_sites(&format!(r##"{{"match": "\\bg\\(1\\)", "where": [{{"inside_loop": {inside}}}], "replace": "g(2)"}}"##));
    let source = "void f(void) {\n    g(1);\n    while (a) {\n        g(1);\n    }\n}\n";
    assert_eq!(only_child(&rule("false"), source, "").unwrap(), source.replacen("g(1)", "g(2)", 1));
    assert_eq!(only_child(&rule("true"), source, "").unwrap(), source.replace("    while (a) {\n        g(1)", "    while (a) {\n        g(2)"));
}

// `per_call`: two calls of one thunk each read their own load, and a function also called plainly keeps its name
#[test]
fn per_call_pairs_each_call_with_its_own_bl() {
    let rule = shipped("thumb_work_ram_thunk_call_long_call");
    let asm = "ldr r4, .L1 @ =0x03000780\nbl sub_0800CCB0\nldr r4, .L1 @ =0x030006F4\nbl sub_0800CCB0\nbl sub_08000708\nldr r4, .L1 @ =0x03001C3C\nbl sub_08000708\n";
    let source = "void sub_0800CCB0(s32); /* extern */\nvoid f(void) {\n    sub_0800CCB0(1);\n    sub_0800CCB0(2);\n    sub_08000708();\n    sub_08000708();\n}\n";
    let got = rule.apply(source, "f", asm, "");
    assert_eq!(got.len(), 1);
    let child = &got[0].1;
    assert!(child.contains("    D_03000780(1);\n    D_030006F4(2);\n    sub_08000708();\n    sub_08000708();\n"), "{child}");
    assert!(child.contains("void D_03000780(s32) __attribute__((long_call));"), "{child}");
    assert!(child.contains("extern s32 D_030006F4() __attribute__((long_call));"), "{child}");
    assert!(!child.contains("extern s32 D_03000780"), "{child}");
}

#[test]
fn per_call_takes_the_load_before_a_call_that_has_none_of_its_own() {
    // a pointer hoisted into a high register's thunk: one load, two calls
    let rule = shipped("thumb_work_ram_thunk_call_long_call");
    let asm = "ldr r3, .L1 @ =0x03000394\nbl _call_via_r3\nbl _call_via_r3\n";
    let source = "void f(void) {\n    _call_via_r3(1);\n    _call_via_r3(2);\n}\n";
    let got = rule.apply(source, "f", asm, "");
    assert!(got[0].1.contains("    D_03000394(1);\n    D_03000394(2);\n"), "{}", got[0].1);
}

#[test]
fn a_fold_is_written_into_a_later_fold_and_a_scalar_beside_arithmetic_keeps_its_precedence() {
    let rule = with_sites(r#"{"match": "^[ \\t]*(?P<t>temp_\\w+) = (?P<e>[^;\\n]+);[ \\t]*\\n", "replace": "", "inline_reads": {"local": "t", "value": "e"}, "drop_unused": ["t"]}"#);
    let source = "void f(f32 w, f32 c, s32 *p) {\n    f32 temp_n;\n    f32 temp_a;\n    f32 temp_b;\n    temp_n = -w;\n    temp_a = temp_n * c;\n    temp_b = c * c;\n    g(temp_a + temp_b - w, temp_b, (s16) temp_n);\n    h(1 / temp_b);\n}\n";
    let want = "void f(f32 w, f32 c, s32 *p) {\n    g(((-w) * c) + (c * c) - w, c * c, (s16) (-w));\n    h(1 / (c * c));\n}\n";
    assert_eq!(only_child(&rule, source, "").unwrap(), want);
    // an address has a step: a word local holding one is not read beside `+`
    let pointer = "void f(s32 *p) {\n    s32 temp_v;\n    temp_v = &D_80000000;\n    g(temp_v + 4);\n}\n";
    assert!(only_child(&rule, pointer, "").is_none());
    let pointer = "void f(s32 *p) {\n    s32 temp_v;\n    temp_v = p;\n    g(temp_v + 4);\n}\n";
    assert!(only_child(&rule, pointer, "").is_none());
}

#[test]
fn an_element_read_and_stored_through_its_address_is_written_out() {
    let rule = with_sites(r#"{"match": "^[ \\t]*(?P<t>temp_\\w+) = (?P<e>&[^;\\n]+);[ \\t]*\\n", "replace": "", "inline_reads": {"local": "t", "value": "e"}, "drop_unused": ["t"]}"#);
    let source = "void f(s32 i, s32 k) {\n    s8 *temp_p;\n    temp_p = &T[i][M[k] % 21];\n    if (*temp_p < 0) {\n        *temp_p = 9;\n    } else if (3 * *temp_p >= 0xA) {\n        *temp_p += 1;\n    }\n}\n";
    let want = "void f(s32 i, s32 k) {\n    if (T[i][M[k] % 21] < 0) {\n        T[i][M[k] % 21] = 9;\n    } else if (3 * T[i][M[k] % 21] >= 0xA) {\n        T[i][M[k] % 21] += 1;\n    }\n}\n";
    assert_eq!(only_child(&rule, source, "").unwrap(), want);
    // the local itself stored to, or a product with it, is not an element
    assert!(only_child(&rule, &source.replace("*temp_p += 1", "temp_p += 1"), "").is_none());
    assert!(only_child(&rule, &source.replace("*temp_p += 1", "k *temp_p = 1"), "").is_none());
    // nor is a name of the element stored to before its last read
    assert!(only_child(&rule, &source.replace("*temp_p = 9;", "k = 9;"), "").is_none());
}

#[test]
fn a_guard_and_arithmetic_read_what_an_earlier_site_bound() {
    // a word of a frame matrix read after the last mention of the matrix, whose offset the first site bound
    let rule = with_sites(
        r#"{"match": "f32 sp(?P<lo>[0-9A-F]+);", "replace": "f32 sp{lo}[16];", "required": true},
           {"match": "\\bsp(?P<a>[0-9A-F]+)\\b(?![\\[;])", "where": [{"number_holds": "hex(a) - hex({same:lo}) == 48"}, {"asm_matches": "^lwc1 \\$f0, 0x{a}\\(\\$sp\\)$"}, {"body_before": {"has": "&sp{same:lo}"}}], "replace": "sp{same:lo}[{=(hex(a) - hex({same:lo})) / 4}]"}"#,
    );
    let source = "void f(void) {\n    f32 sp38;\n    g(&sp38);\n    h(sp68);\n}\n";
    let asm = "lwc1 $f0, 0x68($sp)\n";
    assert_eq!(only_child(&rule, source, asm).unwrap(), "void f(void) {\n    f32 sp38[16];\n    g(&sp38);\n    h(sp38[12]);\n}\n");
    let has = |site: &str| assert!(site_sentences(site, "").iter().any(|p| p.contains("asked of an earlier site")), "{site}");
    has(r#"{"where": [{"number_holds": "hex({same:nope}) == 1"}]}"#);
    has(r#"{"where": [{"asm_matches": "sp{same:nope}"}]}"#);
}

#[test]
fn a_group_of_whitespace_alone_is_bound_for_later_sites() {
    let rule = with_sites(
        r#"{"match": "^(?P<lead>[ \\t]+)a\\(\\);", "replace": "{lead}b();"},
           {"match": "^@SAME:lead@c\\(\\);", "replace": "{same:lead}d();", "required": true}"#,
    );
    let source = "void f(void) {\n    a();\n    c();\n}\n";
    assert_eq!(only_child(&rule, source, "").unwrap(), "void f(void) {\n    b();\n    d();\n}\n");
}

// `set_before_next_read`: `never_read_after` that also goes round the loops the site stands in
#[test]
fn set_before_next_read_follows_the_site_round_its_loops() {
    use decomprepair_engine::modules::rules::set_before_next_read;
    let chars = |s: &str| s.chars().collect::<Vec<_>>();
    // the site stands between the two bars
    let holds = |body: &str| {
        let start = body.find('|').unwrap();
        let from = body.rfind('|').unwrap() - 1;
        set_before_next_read(&chars(&body.replace('|', "")), 0, body.len() - 2, (start, from), &chars("j"))
    };
    // outside every loop it is `never_read_after`
    assert!(holds("{ |for (j = 0; j < 4; j++) { g(j); }| for (j = 0; j < 2; j++) { h(j); } }"));
    assert!(!holds("{ |for (j = 0; j < 4; j++) { g(j); }| h(j); }"));
    // in a loop, every other loop on the counter starts by setting it: the earlier one on the way round, the later one after
    assert!(holds("{ while (1) { for (j = 0; j < 4; j++) { g(j); } |for (j = 0; j < 2; j++) { h(j); }| k(); } }"));
    assert!(holds("{ while (1) { |for (j = 0; j < 2; j++) { h(j); }| for (j = 0; j < 4; j++) { g(j); } } }"));
    assert!(holds("{ while (1) { j = 0; while (1) { if (j >= n) { break; } j++; } |for (j = 0; j < 2; j++) { h(j); }| } }"));
    assert!(holds("{ do { |for (j = 0; j < 2; j++) { h(j); }| } while (x); }"));
    // a read on the way round, before anything sets it
    assert!(!holds("{ while (1) { g(j); |for (j = 0; j < 2; j++) { h(j); }| } }"));
    assert!(!holds("{ while (1) { if (x) { j = 1; } g(j); |for (j = 0; j < 2; j++) { h(j); }| } }"));
    assert!(!holds("{ while (1) { if (x) for (j = 0; j < 4; j++) { g(j); } g(j); |for (j = 0; j < 2; j++) { h(j); }| } }"));
    // a read after the site, in the loop or after it
    assert!(!holds("{ while (1) { |for (j = 0; j < 2; j++) { h(j); }| g(j); } }"));
    assert!(!holds("{ while (1) { |for (j = 0; j < 2; j++) { h(j); }| if (x) break; j = 1; } g(j); }"));
    // a loop around the site that tests or steps the counter reads what the site left, in any of the loops around
    assert!(!holds("{ for (j = 0; j < 4; j++) { |for (j = 0; j < 2; j++) { h(j); }| } }"));
    assert!(!holds("{ while (j) { while (1) { j = 0; |for (j = 0; j < 2; j++) { h(j); }| } } }"));
    assert!(!holds("{ do { |for (j = 0; j < 2; j++) { h(j); }| } while (j); }"));
    // the outer loop's way round and the inner one's are both asked
    assert!(holds("{ while (1) { for (j = 0; j < 4; j++) { g(j); } while (x) { |for (j = 0; j < 2; j++) { h(j); }| } } }"));
    assert!(!holds("{ while (1) { g(j); while (x) { j = 0; |for (j = 0; j < 2; j++) { h(j); }| } } }"));
    // a `goto` lands on a label: from each label on, the counter is set before it is read
    assert!(holds("{\nagain:\n for (j = 0; j < 4; j++) { g(j); } while (1) { |for (j = 0; j < 2; j++) { h(j); }| if (x) goto again; } }"));
    assert!(holds("{ while (1) { |for (j = 0; j < 2; j++) { h(j); }| goto out; }\nout:\n k(); }"));
    assert!(!holds("{\nagain:\n g(j); while (1) { |for (j = 0; j < 2; j++) { h(j); }| if (x) goto again; } }"));
    assert!(!holds("{ |for (j = 0; j < 2; j++) { h(j); }| j = 0; if (x) goto out; j = 1;\nout:\n g(j); }"));
    assert!(!holds("{ |for (j = 0; j < 2; j++) {\nin:\n h(j); }| if (x) goto in; }"));
    // a block's own declaration of the name is another variable up to the block's end
    assert!(holds("{ |for (j = 0; j < 2; j++) { h(j); }| { s32 j; for (j = 0; j < 4; j++) { g(j); } } }"));
    assert!(holds("{ while (1) { { s32 j = 0; g(j); } |for (j = 0; j < 2; j++) { h(j); }| } }"));
    assert!(!holds("{ |for (j = 0; j < 2; j++) { h(j); }| { s32 j; g(j); } g(j); }"));
    assert!(!holds("{ |for (j = 0; j < 2; j++) { h(j); }| return j; }"));
}

#[test]
fn set_before_next_read_is_a_guard_with_a_sentence() {
    let rule = with_sites(r##"{"match": "^(?P<lead>[ \\t]*)(?P<open>for \\((?P<var>@IDENT@) = [^;\\n]+;[^;\\n]+;[^)\\n]*\\) \\{)(?P<body>@BODY@)\\n(?P=lead)\\}", "where": [{"set_before_next_read": "var"}, {"inside_loop": true}], "replace": "{lead}{\n{lead}s32 {var};\n{lead}{open}{body}\n{lead}}\n{lead}}"}"##);
    let source = "void f(void) {\n    s32 j;\n    while (a()) {\n        for (j = 0; j < 4; j++) {\n            g(j);\n        }\n        for (j = 0; j < 2; j++) {\n            h(j);\n        }\n        k(j);\n    }\n}\n";
    // only the first loop: `k(j)` reads what the second left
    let child = only_child(&rule, source, "").unwrap();
    assert_eq!(child, source.replace("        for (j = 0; j < 4; j++) {\n            g(j);\n        }\n", "        {\n        s32 j;\n        for (j = 0; j < 4; j++) {\n            g(j);\n        }\n        }\n"));
    assert!(only_child(&rule, &source.replace("while (a())", "while (j)"), "").is_none());
    let found = site_sentences(r#"{"where": [{"set_before_next_read": "nobody"}]}"#, "");
    assert!(found.iter().any(|p| p.contains("\"set_before_next_read\" names a group of the pattern")), "{found:?}");
    refused(&with_site(r#"{"where": [{"set_before_next_read": "var", "also": 1}]}"#), "unknown guard");
}

#[test]
fn head_break_loop_own_counter_takes_loops_inside_loops() {
    let rule = shipped("head_break_loop_own_counter");
    let source = "void f(s32 n) {\n    s32 i;\n    s32 j;\n\n    while (a()) {\n        i = 0;\n        while (1) {\n            if (!(i < n)) break;\n            for (j = 0; j < 4; j++) {\n                g(i, j);\n            }\n            i++;\n        }\n        for (j = 0; j < 2; j++) {\n            h(j);\n        }\n        for (i = 0; i < 3; i++) {\n            k(i);\n        }\n    }\n}\n";
    let got = rule.apply(source, "f", "", "");
    let all = &got.iter().find(|c| c.0 == "head_break_loop_own_counter").unwrap().1;
    assert!(all.contains("        {\n        s32 i; i = 0;\n        while (1) {\n            if (!(i < n)) break;\n"), "{all}");
    assert!(all.contains("        {\n        s32 j; for (j = 0; j < 2; j++) {\n            h(j);\n        }\n        }\n"), "{all}");
    // a plain `for` whose counter no other statement sets has its own already
    let alone = "void f(void) {\n    s32 j;\n\n    while (a()) {\n        for (j = 0; j < 4; j++) {\n            g(j);\n        }\n    }\n}\n";
    assert!(rule.apply(alone, "f", "", "").is_empty());
    // a plain `for` outside every loop is left to the other families
    let flat = "void f(void) {\n    s32 j;\n\n    for (j = 0; j < 4; j++) {\n        g(j);\n    }\n    for (j = 0; j < 2; j++) {\n        h(j);\n    }\n}\n";
    assert!(rule.apply(flat, "f", "", "").is_empty());
}

// `children.nested`: the rule run again on its own `all` child, for a site inside the text of another
#[test]
fn nested_children_hold_the_edits_of_sites_inside_one_another() {
    let text = |nested: &str| format!(r##"{{"schema": 1, "id": "one_off", "families": ["one_off", "deep"], "sites": [{{"match": "(?<!w)g\\((?P<a>@PARENS@|\\w+)\\)", "replace": "wg({{a}})"}}], "children": {{"all": "one_off"{nested}}}}}"##);
    let rule = |nested: &str| rf::compile_rule(&json::parse(&text(nested)).unwrap(), "one_off.json").unwrap();
    let source = "void f(void) {\n    g((g((g(1)))));\n    g(2);\n}\n";
    let once = "void f(void) {\n    wg((g((g(1)))));\n    wg(2);\n}\n";
    assert_eq!(rule("").apply(source, "f", "", ""), [("one_off".to_string(), once.to_string())]);
    let deep = rule(r#", "nested": {"family": "deep", "passes": 6}"#).apply(source, "f", "", "");
    assert_eq!(deep, [("one_off".to_string(), once.to_string()), ("deep".to_string(), "void f(void) {\n    wg((wg((wg(1)))));\n    wg(2);\n}\n".to_string())]);
    // no more runs than it says, and no child when the second run adds nothing
    let two = rule(r#", "nested": {"family": "deep", "passes": 2}"#).apply(source, "f", "", "");
    assert_eq!(two[1], ("deep".to_string(), "void f(void) {\n    wg((wg((g(1)))));\n    wg(2);\n}\n".to_string()));
    assert_eq!(rule(r#", "nested": {"family": "deep", "passes": 6}"#).apply("void f(void) {\n    g(2);\n}\n", "f", "", "").len(), 1);
    // a match the guards refuse does not hide the ones inside it (here the outermost call, which holds a 9)
    let guarded = |nested: &str| rf::compile_rule(&json::parse(&text(nested).replace(r#""replace":"#, r#""where": [{"group_lacks": {"group": "a", "word": "9"}}], "replace":"#)).unwrap(), "one_off.json").unwrap();
    let inner = "void f(void) {\n    g((9 + g(1)));\n}\n";
    assert!(guarded("").apply(inner, "f", "", "").is_empty());
    assert_eq!(guarded(r#", "nested": {"family": "deep", "passes": 2}"#).apply(inner, "f", "", ""), [("one_off".to_string(), inner.replace("+ g(1)", "+ wg(1)"))]);
    let sentence = "\"children.nested\" is {\"family\": one of \"families\", \"passes\": 2 to 6}";
    for wrong in [r#", "nested": {"family": "deep", "passes": 1}"#, r#", "nested": {"family": "deep", "passes": 7}"#, r#", "nested": {"family": "other", "passes": 2}"#, r#", "nested": {"family": "deep"}"#, r#", "nested": true"#] {
        refused(&json::parse(&text(wrong)).unwrap(), sentence);
    }
    refused(&json::parse(&text(r#", "nested": {"family": "deep", "passes": 2}"#).replace(r#""all": "one_off", "#, r#""each": {"family": "one_off"}, "#)).unwrap(), sentence);
}

#[test]
fn head_break_loop_own_counter_nested_gives_every_loop_its_counter() {
    let rule = shipped("head_break_loop_own_counter");
    let source = "void f(s32 n) {\n    s32 i;\n    s32 j;\n\n    do {\n        i = 0;\n        while (1) {\n            if (!(i < n)) break;\n            for (j = 0; j < 4; j++) {\n                g(i, j);\n            }\n            i++;\n        }\n        for (j = 0; j < 2; j++) {\n            h(j);\n        }\n        for (i = 0; i < 3; i++) {\n            k(i);\n        }\n    } while (a());\n}\n";
    let got = rule.apply(source, "f", "", "");
    let deep = &got.iter().find(|c| c.0 == "head_break_loop_own_counter_nested").unwrap().1;
    assert_eq!(deep.matches("s32 i;").count(), 3, "{deep}");
    assert_eq!(deep.matches("s32 j;").count(), 3, "{deep}");
    assert!(deep.contains("            {\n            s32 j; for (j = 0; j < 4; j++) {\n"), "{deep}");
    // a loop that has its counter is left alone: the child offers nothing more
    assert!(rule.apply(deep, "f", "", "").is_empty());
}

// `body_around`: the body without the site
#[test]
fn body_around_looks_at_the_body_without_the_site() {
    let rule = |side: &str| with_sites(&format!(r##"{{"match": "^(?P<lead>[ \\t]*)for \\((?P<var>@IDENT@) = 0;", "where": [{{"body_around": {{"{side}": "(?<![\\w.>]){{var}} = "}}}}], "replace": "{{lead}}for ({{var}} = 1;"}}"##));
    let shared = "void f(void) {\n    for (i = 0; i < 4; i++) {\n        g(i);\n    }\n    for (j = 0; j < 4; j++) {\n        i = j;\n    }\n}\n";
    // `i` is set by another statement after its loop, `j` only by its own loop
    assert_eq!(only_child(&rule("has"), shared, "").unwrap(), shared.replace("for (i = 0;", "for (i = 1;"));
    assert_eq!(only_child(&rule("lacks"), shared, "").unwrap(), shared.replace("for (j = 0;", "for (j = 1;"));
    let found = site_sentences(r#"{"where": [{"body_around": {"near": "x"}}]}"#, "");
    assert!(found.iter().any(|p| p.contains("\"body_around\" is {\"has\": regex} or {\"lacks\": regex}")), "{found:?}");
    let found = site_sentences(r#"{"where": [{"body_around": {"has": "{nobody}"}}]}"#, "");
    assert!(!found.is_empty(), "{found:?}");
}

// `address(name)`: where a symbol lies, from the words of the listing
#[test]
fn address_reads_a_symbols_place_from_the_listings_words() {
    use decomprepair_engine::modules::rules::symbol_address;
    let chars = |s: &str| s.chars().collect::<Vec<_>>();
    let listing = "glabel f\n    /* 10 80001010 3C028009 */  lui        $v0, %hi(state)\n    /* 14 80001014 2444B3A4 */  addiu      $a0, $v0, %lo(state)\n    /* 18 80001018 3C038001 */  lui        $v1, %hi(low)\n    /* 1C 8000101C 8C631234 */  lw         $v1, %lo(low)($v1)\n    /* 20 80001020 3C038001 */  lui        $v1, %hi(half)\n";
    assert_eq!(symbol_address(&chars(listing), "state"), Some(0x8008B3A4));
    assert_eq!(symbol_address(&chars(listing), "low"), Some(0x80011234));
    // a name that is an address needs no listing; half a pair, another symbol's pair or a listing without words is none
    assert_eq!(symbol_address(&[], "D_8008B3A4"), Some(0x8008B3A4));
    assert_eq!(symbol_address(&chars(listing), "half"), None);
    assert_eq!(symbol_address(&chars(listing), "stat"), None);
    assert_eq!(symbol_address(&chars("lui $v0, %hi(state)\naddiu $a0, $v0, %lo(state)\n"), "state"), None);
    // two pairs that disagree
    assert_eq!(symbol_address(&chars(&format!("{listing}    /* 24 80001024 3C02800A */  lui        $v0, %hi(state)\n")), "state"), None);
    // a pair written with an addend is the address that far on: data read inside a symbol, never the symbol itself
    let inside = "glabel f\n    /* 10 80001010 3C018018 */  lui        $at, %hi(table + 0x12C)\n    /* 14 80001014 A42AEF54 */  sh         $t2, %lo(table + 0x12C)($at)\n    /* 18 80001018 3C018018 */  lui        $at, %hi(pair+0x1A0)\n    /* 1C 8000101C C42BE188 */  lwc1       $f11, %lo(pair+0x1A0)($at)\n    /* 20 80001020 C42AE18C */  lwc1       $f10, %lo(pair+0x1A4)($at)\n    /* 24 80001024 3C018018 */  lui        $at, %hi(before - 0x4)\n    /* 28 80001028 8C22EF54 */  lw         $v0, %lo(before - 0x4)($at)\n";
    assert_eq!(symbol_address(&chars(inside), "table"), Some(0x8017EF54 - 0x12C));
    assert_eq!(symbol_address(&chars(inside), "pair"), Some(0x8017E188 - 0x1A0));
    assert_eq!(symbol_address(&chars(inside), "before"), Some(0x8017EF54 + 4));
    assert_eq!(symbol_address(&chars(inside), "tab"), None);
    // a second addend's pair must say the same place, and a low half alone says nothing
    let again = "    /* 2C 8000102C 3C018018 */  lui        $at, %hi(table + 0x130)\n    /* 30 80001030 A42AEF58 */  sh         $t2, %lo(table + 0x130)($at)\n";
    assert_eq!(symbol_address(&chars(&format!("{inside}{again}")), "table"), Some(0x8017EF54 - 0x12C));
    assert_eq!(symbol_address(&chars(&format!("{inside}{}", again.replace("EF58", "EF5C"))), "table"), None);
    assert_eq!(symbol_address(&chars("    /* 20 80001020 C42AE18C */  lwc1       $f10, %lo(pair+0x1A4)($at)\n"), "pair"), None);
    // the shipped rule that names such places by their address
    let rule = rf::bundled().into_iter().find(|f| f.path.ends_with("offset_into_symbol_own_address_extern.json")).unwrap();
    let rule = rf::compile_rule(&json::parse(&rule.text.unwrap()).unwrap(), "").unwrap();
    let source = "extern u8 table[];\nextern u8 pair[];\nvoid f(s32 i, s16 v) {\n    *(s16 *)(table + 0x12C + i * 2) = v;\n    g(*(f64 *)(pair + 0x1A0), pair + 0x200);\n}\n";
    let wanted = "extern u8 table[];\nextern u8 pair[];\nextern s16 D_8017EF54[];\nextern f64 D_8017E188;\nvoid f(s32 i, s16 v) {\n    D_8017EF54[i] = v;\n    g(D_8017E188, pair + 0x200);\n}\n";
    let out = rule.apply(source, "f", inside, "");
    assert_eq!(out.iter().map(|c| c.1.as_str()).collect::<Vec<_>>(), vec![wanted], "an addend no relocation of the target carries stays");
    assert!(rule.apply(&source.replace("extern u8 table[];", "extern s16 table[];").replace("extern u8 pair[];", "extern f32 pair[];"), "f", inside, "").is_empty(), "not byte arithmetic");
    assert!(rule.apply(source, "f", &inside.replace(" + 0x12C", "").replace("+0x1A0", ""), "").is_empty(), "the target adds the offsets itself");

    let rule = with_sites(r##"{"match": "(?<![\\w.>&])(?P<sym>@IDENT@)(?=\\.x)", "where": [{"number_holds": "address(sym) > 0"}], "replace": "D_{=address(sym):08X}", "declare_above": "extern T D_{=address(sym):08X};"}"##);
    assert!(rule.needs.contains(&"asm".to_string()));
    let source = "extern T state;\nvoid f(void) {\n    g(state.x, other.x);\n}\n";
    assert_eq!(only_child(&rule, source, listing).unwrap(), "extern T state;\nextern T D_8008B3A4;\nvoid f(void) {\n    g(D_8008B3A4.x, other.x);\n}\n");
    assert!(only_child(&rule, source, "").is_none());
    let found = site_sentences(r#"{"replace": "{=address(nobody)}"}"#, "");
    assert!(found.iter().any(|p| p.contains("which is not arithmetic on groups the site captures")), "{found:?}");
}

#[test]
fn loop_record_uses_by_address_name_renames_the_loops_uses() {
    let rule = shipped("loop_record_uses_by_address_name");
    let listing = "    /* 10 80001010 3C028009 */  lui        $v0, %hi(state)\n    /* 14 80001014 2444B3A4 */  addiu      $a0, $v0, %lo(state)\n";
    let source = "extern State state;\nvoid f(void) {\n    s32 i;\n    s32 round = state.round;\n\n    for (i = 0; i < 4; i++) {\n        g(state.pair[i], &state);\n    }\n    h(&state);\n}\n";
    let child = only_child(&rule, source, listing).unwrap();
    assert_eq!(child, "extern State state;\nextern State D_8008B3A4;\nvoid f(void) {\n    s32 i;\n    s32 round = state.round;\n\n    for (i = 0; i < 4; i++) {\n        g(D_8008B3A4.pair[i], &D_8008B3A4);\n    }\n    h(&state);\n}\n");
    // not read before the loop, or no address in the listing: nothing
    assert!(only_child(&rule, &source.replace("s32 round = state.round;", "s32 round = 0;"), listing).is_none());
    assert!(only_child(&rule, source, "lui $v0, %hi(state)\n").is_none());
    assert!(only_child(&rule, &child, listing).is_none());
}

/// A `sort_statements` site over member updates `r.m += e;`, a `do { } while (0)` round one of them taken off.
fn member_update_sort(orders: &str, write: &str) -> rf::Rule {
    with_sites(&format!(
        r##"{{"match": "^(?P<lead>[ \\t]*)(?P<run>(?:do \\{{\\s*)?@IDENT@\\.@IDENT@ \\+= [^;{{}}=]+;)", "replace": "{{lead}}{{run}}",
            "sort_statements": {{"group": "run", "statement": "(?:do \\{{\\s*)?(?P<r>@IDENT@)\\.(?P<m>@IDENT@) \\+= (?P<e>[^;{{}}=]+);(?:\\s*\\}} while \\(0\\);)?",
                "by": [{orders}], "writes": "r"{write}}}}}"##
    ))
}

#[test]
fn sort_statements_groups_a_run_by_destination_and_member() {
    // a scheduler's order of two vectors' updates, several to a line, put back record by record
    let first = member_update_sort(r#"{"group": "r", "order": "first_seen"}, {"group": "m", "order": "text"}"#, r#", "write": "{r}.{m} += {e};""#);
    let source = "void f(void) {\n    Vec3 p, q;\n\n    g();\n    q.x += t; p.x += ax; p.y += ay;\n    q.z += bz; do { p.z += az; } while (0); q.y += k * 2.0; /* last */\n    h(&p, &q);\n}\n";
    let out = only_child(&first, source, "").expect("the run in the order of its destinations");
    assert_eq!(out, "void f(void) {\n    Vec3 p, q;\n\n    g();\n    q.x += t; q.y += k * 2.0; q.z += bz;\n    p.x += ax; p.y += ay; p.z += az; /* last */\n    h(&p, &q);\n}\n");
    // `declared`: the records as the function declares them; without `write` a statement is written as it stood
    let declared = member_update_sort(r#"{"group": "r", "order": "declared"}, {"group": "m", "order": "text"}"#, "");
    let out = only_child(&declared, source, "").expect("the run in the order of the declarations");
    assert_eq!(out, "void f(void) {\n    Vec3 p, q;\n\n    g();\n    p.x += ax; p.y += ay; do { p.z += az; } while (0);\n    q.x += t; q.y += k * 2.0; q.z += bz; /* last */\n    h(&p, &q);\n}\n");
    // statements that agree in every key keep their order, and a run already in order makes no child
    let by_record = member_update_sort(r#"{"group": "r", "order": "first_seen"}"#, "");
    let out = only_child(&by_record, "void f(void) {\n    q.z += a;\n    p.y += b;\n    q.x += c;\n}\n", "").unwrap();
    assert_eq!(out, "void f(void) {\n    q.z += a;\n    q.x += c;\n    p.y += b;\n}\n");
    assert!(only_child(&first, "void f(void) {\n    q.x += a;\n    q.y += b;\n    p.x += c;\n}\n", "").is_none());
    // `member`: as the record declares its members, whatever their names; a record nobody declares has no order
    let members = member_update_sort(r#"{"group": "r", "order": "declared"}, {"group": "m", "order": "member", "of": "r"}"#, "");
    let colours = "typedef struct { u8 red, green; s16 blue; } Colour;\nvoid f(Colour *q) {\n    Colour p;\n\n    p.blue += a; q.green += b; q.red += c; p.red += d;\n}\n";
    let out = only_child(&members, colours, "").expect("each record's members as declared");
    assert!(out.contains("    q.red += c; q.green += b; p.red += d; p.blue += a;\n"), "{out}");
    assert!(only_child(&members, &colours.replace("} Colour;", "} Other;"), "").is_none());
    let in_header = members.apply(&colours["typedef struct { u8 red, green; s16 blue; } Colour;\n".len()..], "f", "", "typedef struct { u8 red, green; s16 blue; } Colour;\n");
    assert!(in_header.len() == 1 && in_header[0].1.contains("    q.red += c; q.green += b; p.red += d; p.blue += a;\n"), "{in_header:?}");
    // one statement is no run
    assert!(only_child(&first, "void f(void) {\n    q.x += a;\n    g();\n    p.x += c;\n}\n", "").is_none());
}

#[test]
fn sort_statements_leaves_statements_that_depend_on_each_other() {
    let rule = member_update_sort(r#"{"group": "r", "order": "text"}, {"group": "m", "order": "text"}"#, "");
    let run = |statements: &str| only_child(&rule, &format!("void f(void) {{\n    {statements}\n}}\n"), "");
    assert_eq!(run("q.x += a; p.x += b;").unwrap(), "void f(void) {\n    p.x += b; q.x += a;\n}\n");
    // one reads the record another writes
    assert!(run("q.x += a; p.x += q.y;").is_none());
    assert!(run("q.x += p.x; p.x += b;").is_none());
    // a member of that name on another record is not the record
    assert!(run("q.x += s.p; p.x += b;").is_some());
    // a call or a step may read or write anything
    assert!(run("q.x += g(a); p.x += b;").is_none());
    assert!(run("q.x += a++; p.x += b;").is_none());
    // a string a `write` template would drop: no edit
    let written = member_update_sort(r#"{"group": "r", "order": "text"}"#, r#", "write": "{r}.{m} += 1;""#);
    assert!(only_child(&written, "void f(void) {\n    q.x += a; p.x += b;\n}\n", "").is_some());
    assert!(only_child(&written, "void f(void) {\n    q.x += 'a'; p.x += b;\n}\n", "").is_none());
}

#[test]
fn sort_statements_that_cannot_work_is_refused_with_a_sentence() {
    let has = |spec: &str, words: &str| {
        let found = site_sentences(&format!(r##"{{"sort_statements": {spec}}}"##), "");
        assert!(found.iter().any(|p| p.contains(words)), "{spec}: {found:?}");
    };
    let good = r##"{"group": "v", "statement": "(?P<r>\\w+)\\.(?P<m>\\w+) \\+= 1;", "by": [{"group": "r", "order": "first_seen"}, {"group": "m", "order": "declared"}], "writes": "r", "write": "{r}.{m} += 1;"}"##;
    assert_eq!(site_sentences(&format!(r##"{{"sort_statements": {good}}}"##), ""), Vec::<String>::new());
    has(r##"["v"]"##, "\"sort_statements\" is {");
    has(r##"{"group": "nope", "statement": "(?P<r>\\w+) = 1;", "by": [{"group": "r", "order": "text"}], "writes": "r"}"##, "\"sort_statements\" is {");
    has(r##"{"group": "v", "statement": "(?P<r>\\w+) = 1;", "by": [], "writes": "r"}"##, "\"sort_statements\" is {");
    has(r##"{"group": "v", "statement": "(?P<r>\\w+) = 1;", "by": [{"group": "r", "order": "size"}], "writes": "r"}"##, "\"sort_statements\" is {");
    has(r##"{"group": "v", "statement": "(?P<r>\\w+) = 1;", "by": [{"group": "r", "order": "text"}]}"##, "\"sort_statements\" is {");
    has(r##"{"group": "v", "statement": "(?P<r>\\w+) = 1;", "by": [{"group": "r", "order": "text"}], "writes": "r", "also": 1}"##, "\"sort_statements\" is {");
    has(r##"{"group": "v", "statement": "(?P<r>\\w+)\\.(?P<m>\\w+) = 1;", "by": [{"group": "m", "order": "member"}], "writes": "r"}"##, "\"sort_statements\" is {");
    has(r##"{"group": "v", "statement": "(?P<r>\\w+)\\.(?P<m>\\w+) = 1;", "by": [{"group": "m", "order": "text", "of": "r"}], "writes": "r"}"##, "\"sort_statements\" is {");
    has(r##"{"group": "v", "statement": "(?P<r>\\w+)\\.(?P<m>\\w+) = 1;", "by": [{"group": "m", "order": "member", "of": "nope"}], "writes": "r"}"##, "names nope, which its \"statement\" has no group for");
    has(r##"{"group": "v", "statement": "(?P<r>\\w+ = 1;", "by": [{"group": "r", "order": "text"}], "writes": "r"}"##, "not a valid regular expression");
    has(r##"{"group": "v", "statement": "(?P<r>\\w*)", "by": [{"group": "r", "order": "text"}], "writes": "r"}"##, "matches the empty text");
    has(r##"{"group": "v", "statement": "(?P<r>\\w+) = 1;", "by": [{"group": "m", "order": "text"}], "writes": "r"}"##, "names m, which its \"statement\" has no group for");
    has(r##"{"group": "v", "statement": "(?P<r>\\w+) = 1;", "by": [{"group": "r", "order": "text"}], "writes": "lead"}"##, "names lead, which its \"statement\" has no group for");
    has(r##"{"group": "v", "statement": "(?P<r>\\w+) = 1;", "by": [{"group": "r", "order": "text"}], "writes": "r", "write": "{v} = 1;"}"##, "the \"write\" of \"sort_statements\" names {v}");
    let found = site_sentences(&format!(r##"{{"in": "signature", "sort_statements": {good}}}"##), "");
    assert!(found.iter().any(|p| p.contains("is for a site in the body")), "{found:?}");
    let found = site_sentences(&format!(r##"{{"sort_statements": {good}, "substitute": [{{"group": "v", "match": "x", "replace": "y"}}]}}"##), "");
    assert!(found.iter().any(|p| p.contains("cannot rewrite it too")), "{found:?}");
}

#[test]
fn every_assignment_asks_how_each_value_of_a_local_reads() {
    // a halfword local that only takes halfword members holds the same number as a word
    let rule = with_sites(
        r##"{"match": "^(?P<lead>[ \\t]*)u16 (?P<names>@IDENT@(?:, @IDENT@)?);", "replace": "{lead}s32 {names};",
            "where": [{"every_assignment": {"group": "names", "reads": "@IDENT@(?:->|\\.)@IDENT@"}}]}"##,
    );
    let body = |lines: &str| format!("void f(T *t, s32 k) {{\n    u16 w, h;\n\n{lines}    g(w, h);\n}}\n");
    let fits = body("    w = t->w;\n    if (k) {\n        h = t->h;\n    } else {\n        h = t->w;\n    }\n    if (w == h && (k & w)) g(0, 0);\n");
    assert_eq!(only_child(&rule, &fits, "").expect("both locals take members only"), fits.replace("u16 w, h;", "s32 w, h;"));
    for other in [
        "    w = t->w;\n",                             // one of the two is never assigned
        "    w = t->w;\n    h = k;\n",                 // a value that reads otherwise
        "    w = t->w;\n    h = t->h + 1;\n",          // only part of the value is a member
        "    w = t->w;\n    h = t->h;\n    h++;\n",    // stepped
        "    w = t->w;\n    h = t->h;\n    --w;\n",
        "    w = t->w;\n    h = t->h;\n    h += 2;\n", // assigned with an operator
        "    w = t->w;\n    h = t->h;\n    h <<= 1;\n",
        "    w = t->w;\n    h = t->h;\n    q(&w);\n",  // its address is taken
        "    w = t->w;\n    h = t->h;\n    k = (int) &h;\n",
        "    w = t->w;\n    while ((h = t->h) != 0) {\n    }\n", // assigned inside an expression
    ] {
        assert!(only_child(&rule, &body(other), "").is_none(), "{other}");
    }
    // a member of that name on another object is not the local, and `&` between two values is not an address
    let member = body("    w = t->w;\n    h = t->h;\n    t->h++;\n    k = k & h;\n    k = t->m[0] & w;\n");
    assert!(only_child(&rule, &member, "").is_some());
    // a declaration with its value is an assignment too
    let declared = "void f(T *t) {\n    u16 w = t->w;\n\n    g(w);\n}\n";
    let rule = with_sites(
        r##"{"match": "^(?P<lead>[ \\t]*)u16 (?P<v>@IDENT@)(?P<rest> = [^;]+;)", "replace": "{lead}s32 {v}{rest}",
            "where": [{"every_assignment": {"group": "v", "reads": "@IDENT@->@IDENT@"}}]}"##,
    );
    assert_eq!(only_child(&rule, declared, "").unwrap(), declared.replace("u16 w", "s32 w"));
    assert!(only_child(&rule, &declared.replace("t->w;", "t->w * 2;"), "").is_none());
}

#[test]
fn every_assignment_that_cannot_work_is_refused_with_a_sentence() {
    let has = |guard: &str, words: &str| {
        let found = site_sentences(&format!(r##"{{"where": [{guard}]}}"##), "");
        assert!(found.iter().any(|p| p.contains(words)), "{guard}: {found:?}");
    };
    assert_eq!(site_sentences(r##"{"where": [{"every_assignment": {"group": "v", "reads": "@IDENT@->\\w+"}}]}"##, ""), Vec::<String>::new());
    has(r##"{"every_assignment": "v"}"##, "\"every_assignment\" is {");
    has(r##"{"every_assignment": {"group": "nope", "reads": "x"}}"##, "\"every_assignment\" is {");
    has(r##"{"every_assignment": {"group": "v"}}"##, "\"every_assignment\" is {");
    has(r##"{"every_assignment": {"group": "v", "reads": ""}}"##, "\"every_assignment\" is {");
    has(r##"{"every_assignment": {"group": "v", "reads": "x", "also": 1}}"##, "\"every_assignment\" is {");
    has(r##"{"every_assignment": {"group": "v", "reads": "(x"}}"##, "not a valid regular expression");
    has(r##"{"every_assignment": {"group": "v", "reads": "(x+)+"}}"##, "repeats a group that itself repeats");
    has(r##"{"every_assignment": {"group": "v", "reads": "x"}, "also": 1}"##, "unknown guard");
}

#[test]
fn running_one_rule_sees_every_change_without_reading_all_of_them() {
    let _env = ENV.lock().unwrap_or_else(|e| e.into_inner());
    let mine = temp_folder("one_by_one");
    std::fs::write(mine.join("plus_one.json"), PLUS_ONE).unwrap();
    std::env::set_var(rf::ENVIRONMENT, &mine);
    let ctx = RuleContext { source: SOURCE, name: "f", asm: "", header: "" };
    let child = || rf::run("rule:plus_one", &ctx).map(|c| c[0].1.clone());
    assert!(child().unwrap().contains("i++;"));
    // written over in place, which leaves the folder as it was
    std::fs::write(mine.join("plus_one.json"), PLUS_ONE.replace("{lead}{v}++;", "{lead}{v} += 1;")).unwrap();
    assert!(child().unwrap().contains("i += 1;"));
    // another rule added, and run at once
    std::fs::write(mine.join("other.json"), PLUS_ONE.replace("\"id\": \"plus_one\"", "\"id\": \"other\"")).unwrap();
    assert!(rf::run("rule:other", &ctx).is_some() && rf::repair("rule:other").unwrap().module == "rule:other");
    // spoiled, then removed: gone each time
    std::fs::write(mine.join("other.json"), "{not json").unwrap();
    assert!(rf::run("rule:other", &ctx).is_none());
    std::fs::remove_file(mine.join("plus_one.json")).unwrap();
    assert!(child().is_none());
    // and the folder no longer named
    std::fs::write(mine.join("plus_one.json"), PLUS_ONE).unwrap();
    assert!(child().is_some());
    std::env::remove_var(rf::ENVIRONMENT);
    assert!(child().is_none());
    // many runs cost no listing each: 20,000 of them are well under the minutes they took
    let begun = std::time::Instant::now();
    for _ in 0..20_000 {
        assert!(rf::repair("rule:abs_idiom").is_some());
    }
    assert!(begun.elapsed().as_secs() < 30, "{:?}", begun.elapsed());
    let _ = std::fs::remove_dir_all(&mine);
}

#[test]
fn size_of_lends_the_bytes_of_a_record_for_the_step_the_target_makes() {
    let text = r#"{"schema": 1, "id": "sized", "description": "d", "families": ["sized"], "archs": ["mips"], "order": 100, "children": {"all": "sized"}, "sites": [{"in": "declarations",
        "match": "^extern (?P<t>@IDENT@) (?P<sym>@IDENT@);",
        "where": [{"size_of": {"group": "sym", "as": "n"}}, {"asm_matches": "addiu \\$\\w+, \\$\\w+, -0x{=n:X}(?!\\w)"}],
        "replace": "extern {t} D_{=address(sym) - n:08X}[];"}]}"#;
    let rule = rf::parse_rule(text, "d/sized.json").unwrap();
    let source = "typedef struct { u32 flags; s16 x, y; u8 pad8[0x1C]; } Sprite;\nextern Sprite D_800DDC24;\nvoid f(void) {\n    D_800DDC24.x = 0;\n}\n";
    let children = |asm: &str| rule.apply(source, "f", asm, "");
    let got = children("addiu $a2, $s1, -0x24\n");
    assert!(format!("{got:?}").contains("D_800DDC00"), "{got:?}");
    assert!(children("addiu $a2, $s1, -0x20\n").is_empty());

    let bad = r#"{"schema": 1, "id": "sized", "description": "d", "families": ["sized"], "archs": ["mips"], "order": 100, "children": {"all": "sized"}, "sites": [{"match": "(?P<sym>@IDENT@)",
        "where": [{"size_of": {"group": "nope", "as": "n"}}], "replace": "x"}]}"#;
    let problem = rf::parse_rule(bad, "d/sized.json").err().map(|p| format!("{p:?}")).unwrap_or_default();
    assert!(problem.contains("size_of"), "{problem}");
}

#[test]
fn offset_of_member_reaches_a_member_of_an_array_element() {
    let text = r#"{"schema": 1, "id": "elem", "description": "d", "families": ["elem"], "archs": ["mips"], "order": 100, "children": {"all": "elem"},
        "sites": [{"match": "(?P<g>@IDENT@)\\.(?P<arr>@IDENT@)\\[(?P<k>\\w+)\\]\\.(?P<m>@IDENT@)\\[(?P<c>\\w+)\\]",
        "where": [{"offset_of_member": {"base": "g", "member": "arr", "element": "m", "as": "n", "stride_as": "s"}},
                  {"member_at": {"base": "g", "offset": "n - 0x2A", "as": "first"}}],
        "replace": "AT({=n:x}, {=s}, {type_of:first})"}]}"#;
    let rule = rf::parse_rule(text, "d/elem.json").unwrap();
    let source = "typedef struct { u16 flags; s16 time[2]; s16 unk6; s16 start[4]; u8 pad10[0x50 - 0x10]; } Slot;\ntypedef struct { s16 unk0; s16 first; s16 marker; s16 index; u8 padA[0x28 - 0x8]; Slot slots[9]; } Table;\nextern Table gTable;\nvoid f(void) {\n    x = gTable.slots[seg].start[path];\n}\n";
    let got = rule.apply(source, "f", "", "");
    assert!(format!("{got:?}").contains("AT(0x30, 80, index)"), "{got:?}");

    let bad = text.replace(r#""element": "m", "#, "");
    let problem = rf::parse_rule(&bad, "d/elem.json").err().map(|p| format!("{p:?}")).unwrap_or_default();
    assert!(problem.contains("offset_of_member"), "{problem}");
}

#[test]
fn called_unprototyped_keeps_a_prototyped_tables_call_as_it_is() {
    let rule = shipped("table_entry_unread_calls_void");
    let source = "void f(Obj *p) {\n    p->vt[1].run(p, 2);\n}\n";
    let asm = "jalr $v0\n";
    let run = |header: &str| rule.apply(source, "f", asm, header).len();
    assert_eq!(run("struct E { s32 (*run)(); };\n"), 1);
    assert_eq!(run("struct E { void (*run)(void); };\n"), 1);
    assert_eq!(run("struct E { s32 (*run)(void *, f32); };\n"), 0);
    assert_eq!(run("struct E { Vec3 (*run)(); };\n"), 0);
    assert_eq!(run("struct A { s32 (*run)(); };\nstruct B { s32 (*run)(f32); };\n"), 0);
    assert_eq!(run(""), 0);
}

#[test]
fn members_in_a_row_takes_only_members_declared_one_after_another() {
    let rule = shipped("named_members_in_order_stepped_cursor");
    let source = "void f(S *p, T *w, s32 n) {\n    w->x = p->a + n; w->y = p->b + n; w++;\n    w->x = p->c + n; w->y = p->d + n;\n}\n";
    let run = |header: &str| rule.apply(source, "f", "", header).into_iter().map(|c| c.1).collect::<Vec<_>>();
    let wanted = "void f(S *p, T *w, s32 n) {\n    { u16 *cur__ = &p->a;\n    w->x = *cur__++ + n; w->y = *cur__++ + n; w++;\n    w->x = *cur__++ + n; w->y = *cur__++ + n;\n    }\n}\n";
    assert_eq!(run("typedef struct { u16 a, b, c, d; } S;"), vec![wanted.to_string()]);
    assert!(run("typedef struct { u16 a, b, d, c; } S;").is_empty());
    assert!(run("typedef struct { u16 a, b; s16 c, d; } S;").is_empty());
    assert!(run("typedef struct { u16 a, b, c, d[2]; } S;").is_empty());
    assert!(run("").is_empty());
}

#[test]
fn helper_parameter_takes_only_a_parameter_the_helper_no_longer_reads() {
    let text = r#"{"schema": 1, "id": "spare", "description": "d", "families": ["spare"], "archs": ["mips"], "order": 100, "children": {"each": {"family": "spare"}}, "sites": [{"in": "helpers",
        "match": "^(?P<lead>[ \\t]+)s32 (?P<m>@IDENT@) = (?P<n>@IDENT@) >> 1;\\n(?P<rest>[\\s\\S]*?)(?=^\\}|\\Z)",
        "where": [{"helper_parameter": {"group": "n", "type": "s32|int"}}, {"group_lacks": {"group": "rest", "word": "{n}"}}], "replace": "{lead}{n} >>= 1;\n{rest}",
        "substitute": [{"group": "rest", "match": "\\b{m}\\b", "replace": "{n}"}]}]}"#;
    let rule = rf::parse_rule(text, "d/spare.json").unwrap();
    let file = |parameters: &str, tail: &str| {
        format!("extern s32 gSize;\nstatic inline s32 half({parameters}) {{\n    s32 m = gSize >> 1;\n\n    return m{tail};\n}}\nvoid f(s32 x) {{\n    x = half(x);\n}}\n")
    };
    let children = |source: String| rule.apply(&source, "f", "", "");
    let mine = file("s32 gSize", "");
    let got = children(mine);
    assert!(format!("{got:?}").contains("gSize >>= 1;"), "{got:?}");
    assert!(format!("{got:?}").contains("return gSize;"), "{got:?}");
    // a global of that name, a parameter still read, and one of another width keep their local
    assert!(children(file("void", "")).is_empty());
    assert!(children(file("s32 gSize", " + gSize")).is_empty());
    assert!(children(file("u8 gSize", "")).is_empty());

    let bad = text.replace("\"group\": \"n\"", "\"group\": \"nope\"");
    let problem = rf::parse_rule(&bad, "d/spare.json").err().map(|p| format!("{p:?}")).unwrap_or_default();
    assert!(problem.contains("helper_parameter"), "{problem}");
}

#[test]
fn a_substitute_writes_what_an_earlier_site_captured() {
    let rule = with_sites(
        r#"{"match": "\\brun\\(&(?P<g>@IDENT@)\\)", "replace": "run()", "required": true},
           {"in": "declarations", "match": "int run\\(S \\*(?P<p>@IDENT@)\\) \\{(?P<body>@BODY@)\\}", "replace": "int run(void) {{body}}",
            "substitute": [{"group": "body", "match": "(?<![\\w.>])@SAME:g@_q\\b|(?<![\\w.>])b->", "replace": "{same:g}."}]}"#,
    );
    let source = "static inline int run(S *b) {\n    step();\n    return b->x + b->y;\n}\nint f(void) {\n    return run(&gBox);\n}\n";
    assert_eq!(only_child(&rule, source, "").unwrap(), "static inline int run(void) {\n    step();\n    return gBox.x + gBox.y;\n}\nint f(void) {\n    return run();\n}\n");
    assert!(site_sentences(r#"{"substitute": [{"region": "body", "match": "a", "replace": "{same:nope}"}]}"#, "").iter().any(|p| p.contains("asked of an earlier site")));
}

// ---- where a rule must decline: each has a source it rewrites and one where the rewrite would change the program ----
/// (rule, listing for the first source, a source it rewrites, a source it must leave, listing for the second)
const GUARDED: &[(&str, &str, &str, &str, &str)] = &[
    ("call_tail_into_last_if_block",
     "",
     "void f(void) {\n    if (x != 0) {\n        a();\n    }\n    g(1);\n}\n",
     "void f(void) {\n    if (x != 0) {\n        a();\n    }\n    g(1);\n    h(2);\n    k(3);\n    n = 0;\n}\n",
     ""),
    ("call_tail_into_last_if_block",
     "",
     "void f(void) {\n    if (x != 0) {\n        a();\n    } else {\n        b();\n    }\n    g(1);\n}\n",
     "void f(void) {\n    for (i = 0; i < 4; i++) {\n        a(i);\n    }\n    g(1);\n}\n",
     ""),
    ("arm_goto_else_arm_shared_tail_early_returns",
     "",
     "void f(void) {\n    if (m != 1) {\n        a();\n        if ((p != 0) && (q != 0)) {\n            goto L;\n        }\n    } else {\n        b();\n        if (c != 0) {\n        } else {\n\nL:\n            t();\n        }\n    }\n}\n",
     "void f(void) {\n    while (n-- != 0) {\n    if (m != 1) {\n        a();\n        if ((p != 0) && (q != 0)) {\n            goto L;\n        }\n    } else {\n        b();\n        if (c != 0) {\n        } else {\n\nL:\n            t();\n        }\n    }\n    }\n}\n",
     ""),
    ("result_guard_before_dead_loop_shared_return",
     "",
     "void *f(s32 c) {\n    if (c != 0) {\n        p = g(n);\n        if (p != NULL) {\n            return p;\n        }\n        report();\n        while (1) {}\n    }\n    p = h();\n    return p;\n}\n",
     "void *f(s32 c) {\n    if (d != 0) {\n        if (c != 0) {\n            p = g(n);\n            if (p != NULL) {\n                return p;\n            }\n            report();\n            while (1) {}\n        }\n        p = h();\n    }\n    k();\n    return p;\n}\n",
     ""),
    ("two_state_ladder_in_target_test_order",
     "",
     "void f(void) {\n    if (on != 0) {\n        if (s != 2) {\n            if (s >= 3) {\n                if (s != 3) {\n                    return;\n                }\n                b3();\n            }\n        } else {\n            b2();\n        }\n    }\n}\n",
     "void f(void) {\n    for (;;) {\n        if (on != 0) {\n        if (s != 2) {\n            if (s >= 3) {\n                if (s != 3) {\n                    return;\n                }\n                b3();\n            }\n        } else {\n            b2();\n        }\n        }\n    }\n}\n",
     ""),
    ("dispatch_loop_unset_result_kept",
     "",
     "void f(void) {\n    s32 r;\n\n    do {\n        switch (*p) {\n        case 1:\n            a(x);\n            break;\n        }\n    } while (r == 0);\n}\n",
     "void f(void) {\n    s32 r;\n\n    do {\n        switch (*p) {\n        case 1:\n            a(x);\n            break;\n        }\n    } while (r == 0);\n    done();\n}\n",
     ""),
    ("cleanup_arm_returns_its_error",
     "",
     "s32 f(void) {\n    if (e != 0) {\n        release(a);\n    } else {\n        e = g(b);\n    }\n    return e;\n}\n",
     "s32 f(void) {\n    if (on) {\n        if (e != 0) {\n            release(a);\n        } else {\n            e = g(b);\n        }\n    } else {\n        e = 1;\n    }\n    release(c);\n    return e;\n}\n",
     ""),
    ("else_if_bitmask_and_nested",
     "",
     "void f(void) {\n    if (a) {\n        g();\n    } else if ((x & 0x8000) && y != 0) {\n        h();\n        k();\n    }\n}\n",
     "void f(void) {\n    if (a) {\n        g();\n    } else if ((x & 0x8000) && y != 0) {\n        h();\n        k();\n    } else {\n        m();\n    }\n}\n",
     ""),
    ("equality_flag_local_s16",
     "",
     "void f(void) {\n    s32 on;\n\n    on = p->kind == 1;\n    g(on);\n}\n",
     "void f(void) {\n    s32 on;\n\n    on = p->kind == 1;\n    g(on);\n    on = p->count;\n    g(on);\n}\n",
     ""),
    ("field_update_readback_pointer_unify",
     "glabel f\nlw $v0, %lo(b)($at)\n",
     "void f(void) {\n    a->f = b->f + 1;\n    x = a->f;\n    y = a->f;\n}\n",
     "void f(void) {\n    a->f = b->f + 1;\n    x = a->f;\n    y = a->f;\n}\n",
     "glabel f\nlw $v0, %lo(b)($at)\nlw $v1, %lo(a)($at)\n"),
    ("call_result_local_starts_as_argument",
     "glabel f\nandi $a0, $a2, 0xFF\njal up\nnop\n",
     "void f(void) {\n    u8 r;\n\n    r = up(c);\n    if (r == c) {\n        g();\n    }\n}\n",
     "void f(void) {\n    u8 r;\n\n    r = up(c);\n    if (r == c) {\n        g();\n    }\n}\n",
     "glabel f\naddu $a0, $a2, $zero\njal up\nnop\n"),
    ("dead_argument_step_before_call",
     "",
     "void f(void) {\n    f2(p + size(q), 1);\n}\n",
     "void f(void) {\n    f2(p + size(q), p);\n}\n",
     ""),
    ("default_compare_override_eq_zero_ternary",
     "",
     "void f(void) {\n    s32 near;\n\n    near = cur < 0x401;\n    if (*(u8 *)(body + 0x75) == 0) {\n        near = (len - cur) < 0x401;\n    }\n    g(near);\n}\n",
     "void f(void) {\n    s32 near;\n\n    near = next() < 0x401;\n    if (*(u8 *)(body + 0x75) == 0) {\n        near = (len - cur) < 0x401;\n    }\n    g(near);\n}\n",
     ""),
    ("default_compare_override_eq_zero_ternary",
     "",
     "void f(void) {\n    s32 near;\n\n    near = cur < 0x401;\n    if (*(u8 *)(body + 0x75) == 0) {\n        near = (len - cur) < 0x401;\n    }\n    g(near);\n}\n",
     "void f(void) {\n    s32 near;\n\n    near = cur < 0x401;\n    if (ready() == 0) {\n        near = (len - cur) < 0x401;\n    }\n    g(near);\n}\n",
     ""),
    ("default_expr_eq_guard_to_ne_if_else",
     "",
     "void f(void) {\n    s32 v;\n\n    v = table[0];\n    if (k == last) {\n        v = 3;\n    }\n    g(v);\n}\n",
     "void f(void) {\n    s32 v;\n\n    v = table[0];\n    if (k == advance()) {\n        v = 3;\n    }\n    g(v);\n}\n",
     ""),
    ("flag_cond_select_if_else_if",
     "",
     "void f(void) {\n    s32 go;\n    s32 flag;\n\n    go = a < 4;\n    if (!flag) {\n        go = b < 2;\n    }\n    if (go) {\n        g();\n    }\n}\n",
     "void f(void) {\n    s32 go;\n    s32 flag;\n\n    go = poll();\n    if (!flag) {\n        go = b < 2;\n    }\n    if (go) {\n        g();\n    }\n}\n",
     ""),
    ("flag_cond_select_if_else_if",
     "",
     "void f(void) {\n    s32 go;\n    s32 flag;\n\n    go = a < 4;\n    if (!flag) {\n        go = b < 2;\n    }\n    if (go) {\n        g();\n    }\n}\n",
     "void f(void) {\n    s32 go;\n    s32 flag;\n\n    go = a < 4;\n    if (!flag) {\n        go = go + b;\n    }\n    if (go) {\n        g();\n    }\n}\n",
     ""),
    ("byte_flag_table_typed_by_stride",
     "",
     "extern u8 T[];\n\nvoid f(s32 i) {\n    g(T[i * 0x17]);\n}\n",
     "extern u8 T[];\n\nvoid f(s32 i) {\n    g(T[i * 0x17]);\n    g(T[i]);\n}\n",
     ""),
    ("difference_through_subtrahend_copy",
     "",
     "void f(void) {\n    f32 d;\n    f32 x;\n\n    d = p->m - x;\n    g(d);\n}\n",
     "void f(void) {\n    s32 d;\n    f32 x;\n\n    d = p->m - x;\n    g(d);\n}\n",
     ""),
    ("difference_through_subtrahend_copy",
     "",
     "void f(void) {\n    s32 d;\n    s32 x;\n\n    d = p->m - x;\n    g(d);\n}\n",
     "void f(void) {\n    f32 d;\n    s32 x;\n\n    d = p->m - x;\n    g(d);\n}\n",
     ""),
    ("difference_through_subtrahend_copy",
     "",
     "void f(void) {\n    f32 d;\n    f32 x;\n\n    d = p->m - x;\n    g(d);\n}\n",
     "void f(void) {\n    f32 d;\n    f32 x;\n\n    d = d->m - x;\n    g(d);\n}\n",
     ""),
    ("and_compare_operands_named_in_order",
     "",
     "void f(void) {\n    u32 y;\n\n    if (x >= (u32) base + 0x10 && p->a + p->b > y) {\n        g();\n    }\n}\n",
     "void f(void) {\n    s32 y;\n\n    if (x >= (u32) base + 0x10 && p->a + p->b > y) {\n        g();\n    }\n}\n",
     ""),
    ("identity_u64_mask_strip",
     "",
     "void f(void) {\n    s32 x;\n\n    if (x <= (0 - 1)) {\n        g();\n    }\n}\n",
     "void f(void) {\n    u32 x;\n\n    if (x <= (0 - 1)) {\n        g();\n    }\n}\n",
     ""),
    ("endless_list_walk_while_cursor",
     "",
     "void f(void) {\n    while (1) {\n        if (c->k == 1) {\n            return;\n        }\n        c = c->next;\n    }\n}\n",
     "void f(void) {\n    while (1) {\n        if (flag) {\n            return;\n        }\n        c = c->next;\n    }\n}\n",
     ""),
    ("guarded_byte_member_local_s16_before_guard",
     "",
     "typedef struct { u8 m; } R;\nextern R *rec;\n\nvoid f(void) {\n    s32 i;\n\n    {\n    if (on) {\n        u8 v = rec->m;\n        g(v);\n    }\n    }\n}\n",
     "typedef struct { u8 m; } R;\nextern R *rec;\n\nvoid f(void) {\n    s32 i;\n\n    {\n    if (rec != 0) {\n        u8 v = rec->m;\n        g(v);\n    }\n    }\n}\n",
     ""),
    ("guarded_byte_member_local_s16_before_guard",
     "",
     "typedef struct { u8 m; } R;\nextern R *rec;\n\nvoid f(void) {\n    s32 i;\n\n    {\n    if (on) {\n        u8 v = rec->m;\n        g(v);\n    }\n    }\n}\n",
     "typedef struct { s32 m; } R;\nextern R *rec;\n\nvoid f(void) {\n    s32 i;\n\n    {\n    if (on) {\n        u8 v = rec->m;\n        g(v);\n    }\n    }\n}\n",
     ""),
    ("halfword_product_shift_pair_signed_local",
     "thumb_func_start f\nasrs r0, r0, #0xa\n",
     "void f(void) {\n    s32 p;\n    u32 r;\n\n    p = a * b;\n    r = (u32) (p << 6) >> 0x10;\n    g(r);\n}\n",
     "void f(void) {\n    s32 p;\n    u32 r;\n\n    p = a * b;\n    r = (u32) (p << 6) >> 0x10;\n    g(r);\n}\n",
     "thumb_func_start f\nlsrs r0, r0, #0xa\n"),
    ("block_local_into_consumed_operand",
     "",
     "void f(void) {\n    s32 val;\n\n    val = read();\n    {\n        s32 dist = f2(val) >> 6;\n        g(dist);\n        return;\n    }\n}\n",
     "void f(void) {\n    u8 val;\n\n    val = read();\n    {\n        s32 dist = f2(val) >> 6;\n        g(dist);\n        return;\n    }\n}\n",
     ""),
    ("member_const_store_before_null_check",
     "glabel f\nbeqz $v0, .L1\nsw $v1, 0x4($a0)\n",
     "void f(void) {\n    if (p->a != NULL) {\n        p->b = 1;\n        g();\n    }\n}\n",
     "void f(void) {\n    if (p->a != NULL) {\n        p->b = 1;\n        g();\n    }\n}\n",
     "glabel f\nbeqz $v0, .L1\nnop\nsw $v1, 0x4($a0)\n"),
    ("record_expr_store_before_const_pair",
     "",
     "void f(void) {\n    p->a = 0;\n    p->b = 0;\n    p->c = v + 1;\n}\n",
     "void f(void) {\n    p->a = 0;\n    p->b = 0;\n    p->c = count(v);\n}\n",
     ""),
    ("record_expr_store_before_const_pair",
     "",
     "void f(void) {\n    p->a = 0;\n    p->b = 0;\n    p->c = v + 1;\n}\n",
     "void f(void) {\n    p->a = 0;\n    p->b = 0;\n    p->c = p[0] + 1;\n}\n",
     ""),
    ("product_into_dead_operand_then_copy",
     "",
     "void f(void) {\n    s32 d;\n    s32 t;\n\n    t = d * t;\n    g(t);\n}\n",
     "void f(void) {\n    u8 d;\n    s32 t;\n\n    t = d * t;\n    g(t);\n}\n",
     ""),
    ("product_into_dead_operand_then_copy",
     "",
     "void f(void) {\n    f32 d;\n    f32 t;\n\n    t = d * t;\n    g(t);\n}\n",
     "void f(void) {\n    s32 d;\n    f32 t;\n\n    t = d * t;\n    g(t);\n}\n",
     ""),
    ("masked_in_place_copy_own_halfword_local",
     "",
     "void f(void) {\n    s32 x;\n    s32 f;\n\n    x &= 0xFF;\n    f = x;\n    g(f);\n}\n",
     "void f(void) {\n    s32 x;\n    s32 f;\n\n    x &= 0xFF;\n    f = x;\n    g(f);\n    f = 0x12345;\n    g(f);\n}\n",
     ""),
    ("bare_call_forwards_unread_first_param",
     "glabel f\nsh $a1, 0x0($v0)\n",
     "void f(s32 arg0, s32 arg1) {\n    func_80001000();\n    D_80002000 = arg1;\n}\n",
     "void f(s32 arg0, s32 arg1) {\n    func_80001000();\n    D_80002000 = arg1;\n    g(arg1 + 1);\n}\n",
     "glabel f\nsh $a1, 0x0($v0)\n"),
    ("loop_member_array_element_pointer",
     "",
     "void f(void) {\n    for (i = 0; i < n; i++) {\n        p->arr[i].a = 0;\n        p->arr[i].b = 0;\n    }\n}\n",
     "void f(void) {\n    for (i = 0; i < n; i++) {\n        p->arr[i].a = 0;\n        i++;\n        p->arr[i].b = 0;\n    }\n}\n",
     ""),
    ("loop_member_array_element_pointer",
     "",
     "void f(void) {\n    for (i = 0; i < n; i++) {\n        p->arr[i].a = 0;\n        p->arr[i].b = 0;\n    }\n}\n",
     "void f(void) {\n    for (i = 0; i < n; i++) {\n        p->arr[i].a = 0;\n        p = p->next;\n        p->arr[i].b = 0;\n    }\n}\n",
     ""),
    ("split_compound_sum_rejoin",
     "",
     "void f(void) {\n    s32 i;\n\n    v = a->start;\n    x[i] -= y;\n    v += b->extent;\n    g(v);\n}\n",
     "void f(void) {\n    s32 i;\n\n    v = a->start;\n    x[i] -= y;\n    b = next(b);\n    v += b->extent;\n    g(v);\n}\n",
     ""),
    ("split_compound_sum_rejoin",
     "",
     "void f(void) {\n    s32 i;\n\n    v = a->start;\n    x[i] -= y;\n    v += b->extent;\n    g(v);\n}\n",
     "void f(void) {\n    s32 i;\n\n    v = a->start;\n    x[i] -= y;\n    b->extent = 0;\n    v += b->extent;\n    g(v);\n}\n",
     ""),
    ("two_way_call_choice_as_three_way_like_siblings",
     "",
     "void f(void) {\n    if (a) {\n        lamp(x, 200);\n    } else if (hot != 0) {\n        lamp(x, 100);\n    } else {\n        lamp(x, 0);\n    }\n    if (b) {\n        lamp(y, 200);\n    } else {\n        lamp(y, 0);\n    }\n}\n",
     "void f(void) {\n    if (a) {\n        lamp(x, 200);\n    } else if (roll() != 0) {\n        lamp(x, 100);\n    } else {\n        lamp(x, 0);\n    }\n    if (b) {\n        lamp(y, 200);\n    } else {\n        lamp(y, 0);\n    }\n}\n",
     ""),
    ("if_result_tail_constant_return_joined",
     "glabel f\nmove $v0, $s0\njr $ra\n",
     "s32 f(s32 h) {\n    s32 r;\n\n    r = 0;\n    if (h != 0) {\n        load(h);\n        return r;\n    }\n    return 2;\n}\n",
     "s32 f(s32 h) {\n    s32 r;\n\n    r = 0;\n    if (h < 0) {\n        r = stop();\n    } else if (h != 0) {\n        load(h);\n        return r;\n    }\n    return 2;\n}\n",
     "glabel f\nmove $v0, $s0\njr $ra\n"),
];

#[test]
fn a_shipped_rule_declines_where_it_would_write_another_program() {
    for &(id, asm, good, bad, bad_asm) in GUARDED {
        // the forwarding rule's other site still passes the parameter on: only its retyped signature is refused
        let made = |source: &str, asm: &str| applied(id, source, asm).into_iter().filter(|c| !id.starts_with("bare_call") || c.1.contains("u16")).count();
        assert!(made(good, asm) > 0, "{id} no longer rewrites {good}");
        assert_eq!(made(bad, bad_asm), 0, "{id} rewrites {bad}");
    }
}

/// A local that only the site names is dead after it, whatever `goto` or label follows; any other use keeps the refusal.
#[test]
fn a_local_named_only_in_the_site_is_dead_after_it() {
    let run = |declarations: &str, after: &str| {
        let source = format!("void f(void) {{\n{declarations}\n    v = a - b;\n    if (v < 0) {{\n        v = -v;\n    }}\n    if (v < 5) {{\n        g();\n    }}\n    goto done;\ndone:\n    {after}\n}}\n");
        applied("abs_temp_into_compare", &source, "negu $v0, $v0\n")
    };
    assert!(!run("    s32 v;\n", "h();").is_empty());
    assert!(run("    s32 v;\n", "h(v);").is_empty());
    assert!(run("    s32 v;\n    p = &v;\n", "h();").is_empty());
    assert!(run("    static s32 v;\n", "h();").is_empty());
    assert!(run("", "h();").is_empty());
}

/// Each of these wrote another program on a machine draft; the second source of each pair is that shape.
#[test]
fn drafts_read_back_from_the_comparison_are_not_rewritten_into_another_program() {
    let made = |id: &str, source: &str, asm: &str| applied(id, source, asm);
    let pair = |id: &str, good: &str, bad: &str, asm: &str| {
        assert!(!made(id, good, asm).is_empty(), "{id} no longer rewrites {good}");
        assert!(made(id, bad, asm).is_empty(), "{id} rewrites {bad}");
    };
    // only the arms' first statements were exchanged
    pair(
        "arm_if_else_assignments_exchanged",
        "void f(void) {\n    if (v == 0) {\n        a = 1;\n    } else {\n        b = 2;\n    }\n}\n",
        "void f(void) {\n    if (v == 0) {\n        a = 1;\n    } else {\n        b = 2;\n        c = 3;\n    }\n}\n",
        "",
    );
    // the goto skipped what stands between it and the label's block
    pair(
        "goto_label_statement_copied",
        "void f(void) {\n    if (a) {\n        v = 1;\n        goto block_2;\n    } else {\n        v = 2;\nblock_2:\n        g(v);\n    }\n}\n",
        "void f(void) {\n    if (a) {\n        goto block_2;\n    }\n    h();\n    if (b) {\n        v = 2;\nblock_2:\n        g(v);\n    }\n}\n",
        "",
    );
    // a goto nested deeper in the arm and one in a sibling arm go on to the same place; one inside a loop does not
    pair(
        "goto_label_statement_copied",
        "void f(void) {\n    if (a) {\n        if (b) {\n            goto block_1;\n        }\n    } else if (c) {\n        goto block_1;\n    } else {\n        h();\nblock_1:\n        g(v);\n    }\n}\n",
        "void f(void) {\n    do {\n        if (a) {\n            goto block_2;\n        } else {\nblock_2:\n            g(v);\n        }\n    } while (x);\n}\n",
        "",
    );
    // the local has another use of its address: the early value could be seen
    pair(
        "guard_call_result_in_later_local",
        "s32 chk(s32);\ns32 f(s32 a) {\n    s32 x1;\n    s32 x;\n\n    if (chk(a) == 0) {\n        return 0;\n    }\n    x = a + 4;\n    x1 = -x;\n    g(x1);\n    return 1;\n}\n",
        "s32 chk(s32);\ns32 f(s32 a) {\n    s32 x1;\n    s32 x;\n\n    if (chk(a) == 0) {\n        return 0;\n    }\n    set(&x1);\n    x = a + 4;\n    x1 = -x;\n    g(x1);\n    return 1;\n}\n",
        "glabel f\n/* 0 80000000 0002B823 */  negu       $s7, $v0\n",
    );
    // a word global needs no staging
    pair(
        "constant_store_staged_through_word",
        "extern u16 G;\nvoid f(s32 x) {\n    switch (x) {\n    case 2:\n        h();\n        break;\n    default:\n        G = 2;\n        break;\n    }\n}\n",
        "extern s32 G;\nvoid f(s32 x) {\n    switch (x) {\n    case 2:\n        h();\n        break;\n    default:\n        G = 2;\n        break;\n    }\n}\n",
        "glabel f\n/* 0 80000000 12220001 */  beq        $s1, $v0, .L80000010\n/* 4 80000004 00000000 */   nop\n",
    );
    // a float result would be cut to a word before the test reads it
    pair(
        "guard_call_result_in_later_local",
        "s32 chk(s32);\ns32 f(s32 a) {\n    s32 x1;\n    s32 x;\n\n    if (chk(a) == 0) {\n        return 0;\n    }\n    x = a + 4;\n    x1 = -x;\n    g(x1);\n    return 1;\n}\n",
        "f32 chk(s32);\ns32 f(s32 a) {\n    s32 x1;\n    s32 x;\n\n    if (chk(a) == 0) {\n        return 0;\n    }\n    x = a + 4;\n    x1 = -x;\n    g(x1);\n    return 1;\n}\n",
        "glabel f\n/* 0 80000000 0002B823 */  negu       $s7, $v0\n",
    );
    // the first `if` has no `else`: the constant went into a later one and the local was read unset
    pair(
        "call_test_default_into_else_arm",
        "void f(void) {\n    s32 v;\n\n    v = -1;\n    if (g(a) == 0) {\n        v = 2;\n    } else {\n        h();\n    }\n    k(v);\n}\n",
        "void f(void) {\n    s32 v;\n\n    v = -1;\n    if (g(a) == 0) {\n        v = 2;\n    }\n    k(v);\n    if (b) {\n        h();\n    } else {\n        h();\n    }\n}\n",
        "",
    );
    // the element is written between its reads
    pair(
        "list_element_local_reread",
        "void f(void) {\n    temp_a = *p;\n    M2C_FIELD(temp_a, s32 *, 0) = 1;\n    M2C_FIELD(temp_a, s32 *, 4) = 2;\n    *p = temp_a + 8;\n}\n",
        "void f(void) {\n    temp_a = *p;\n    *p = 0;\n    if ((temp_a == 1) || (temp_a == 2) || (temp_a == 0)) {\n        g();\n    }\n}\n",
        "",
    );
    // a use of the array as an address would read the word's value instead
    pair(
        "byte_array_extern_word_scalar",
        "extern u8 D_1[];\nvoid f(void) {\n    g(*(u32 *) D_1);\n}\n",
        "extern u8 D_1[];\nvoid f(void) {\n    g(*(u32 *) D_1);\n    h(D_1 + 4);\n}\n",
        "lw $v0, %lo(D_1)($v1)\n",
    );
    // the address is loaded into `$a0` before the first call, so the caller's `$a0` does not reach it
    let untouched = "extern s32 g(void *);\nvoid f(void *arg1) {\n    s32 a;\n    g(&D_1);\n}\n";
    let id = "untouched_first_argument_into_first_call";
    let handed = |asm: &str| made(id, untouched, asm).iter().any(|c| c.1.contains("g(arg0, "));
    assert!(handed("addu $s0, $a1, $zero\nlui $a1, %hi(D_1)\njal g\naddiu $a1, $a1, %lo(D_1)\n"));
    assert!(!handed("addu $s0, $a1, $zero\nlui $a0, %hi(D_1)\njal g\nnop\n"));
    assert!(!handed("addu $s0, $a1, $zero\njal g\naddiu $a0, $zero, 1\n"));
    // a function with no parameter keeps its calls
    let calls = "void g(void);\nvoid f(void) {\n    g();\n}\n";
    let asm = "sra $v0, $a0, 16\njal g\nnop\n";
    assert!(made("call_missing_live_a0_argument", calls, asm).is_empty());
    assert!(!made("call_missing_live_a0_argument", &calls.replace("f(void)", "f(s32 arg0)"), asm).is_empty());
    // the parameter is read again after the call whose result was written over it
    let dead = "void f(s32 arg0) {\n    s32 temp_v0;\n\n    k(arg0);\n    if (x) {\n        temp_v0 = g(1);\n        h(temp_v0);\n    }\n}\n";
    for id in ["call_result_in_dead_parameter_once_block", "call_result_in_dead_parameter_once_block_first"] {
        pair(id, dead, &dead.replace("h(temp_v0);", "h(temp_v0, arg0);"), "");
    }
    // the block only chooses a value: hoisted, both paths would read it
    pair(
        "guard_const_local_before_if",
        "void f(void) {\n    s32 i;\n\n    if (x != 0) {\n        i = 0;\n        g(i);\n    }\n}\n",
        "void f(void) {\n    s32 i;\n\n    i = d == 7;\n    if (x != 0) {\n        i = 1;\n    }\n    g(i);\n}\n",
        "beqz $s0, .L1\naddiu $s4, $zero, 0x0\n",
    );
    // the offset is also read where the substitution does not reach
    let grown = "void f(void) {\n    s32 off;\n\n    off = 0;\n    do {\n        g(off + base);\n        off += 0xC;\n    } while (x);\n}\n";
    pair("byte_offset_append_counter_scaled", grown, &grown.replace("g(off + base);", "g(off + base, off + (x));"), "addiu $s0, $s0, 0xC\n");
    // a call passes the float's bits as a word: an f32 parameter would convert them
    let zero = "void g(void *, s32);\nvoid f(void) {\n    g(p, 0);\n}\n";
    pair("prototype_int_parameter_float_zero_mfc1", zero, &zero.replace("g(p, 0);", "g(p, 0);\n    g(p, 0x3F800000);"), "mtc1 $zero, $f20\nmfc1 $a1, $f20\njal g\nnop\n");
    // a `} else if` chain: the earlier arm's path would lose the call
    pair(
        "m2c_branch_arg_call_into_arms",
        "void f(void) {\n    if (c) {\n        v = 1;\n    } else {\n        v = 2;\n    }\n    g(3, v);\n}\n",
        "void f(void) {\n    if (d) {\n        h();\n    } else if (c) {\n        v = 1;\n    } else {\n        v = 2;\n    }\n    g(3, v);\n}\n",
        "jal g\n",
    );
    // both factors are read again after the product would have replaced one
    let mul = "void f(f32 arg0, f32 arg1) {\n    f32 a;\n    f32 b;\n\n    a = x + y;\n    b = arg1 * a;\n    g(b);\n}\n";
    pair("float_mul_inplace_param", mul, &mul.replace("g(b);", "g(b, arg1, a);"), "mul.s $f0, $f2, $f4\n");
    // the store follows the call in the target
    let store = "void f(void) {\n    g();\n    D_80000001 = var_s0;\n}\n";
    let id = "local_store_hoist_over_call";
    assert!(!made(id, store, "lui $v0, %hi(D_80000001)\nsw $s0, %lo(D_80000001)($v0)\njal g\nnop\n").is_empty());
    assert!(made(id, store, "jal g\nnop\nj .L1\nsw $s0, %lo(D_80000001)($v0)\n").is_empty());
    // the path round the arm returns the local
    let skipped = "s32 f(void) {\n    s32 v;\n\n    v = 2;\n    if (c) {\n        goto block_1;\n    }\n    k();\nblock_1:\n    g(v);\n    return 0;\n}\n";
    pair("skipped_arm_constant_into_taken_arm", skipped, &skipped.replace("return 0;", "return v;"), "beqz $v0, .L1\naddiu $v1, $zero, 2\n");
    // one call a child
    let two = "void f(void) {\n    g(1);\n    g(1);\n}\n";
    let got = made("call_argument_target_zero", two, "jal g\nmove $a0, $zero\njal g\nli $a0, 1\n");
    assert_eq!(got.len(), 2, "{got:?}");
    assert!(got.iter().all(|c| c.1.contains("g(1)")), "{got:?}");
}

/// A threshold the target loads and compares with `slt` is written through a local; nowhere else.
#[test]
fn a_constant_bound_goes_through_a_local_where_the_target_loads_it() {
    let id = "compare_constant_through_local";
    let run = |test: &str, asm: &str| applied(id, &format!("void f(N *n) {{\n    g();\n    if ({test}) {{\n        h();\n    }}\n}}\n"), asm);
    let asm = "addiu $v0, $zero, 0x1FA4\nlw $v1, 0x4C($s0)\nslt $v0, $v0, $v1\n";
    let got = run("n->a != 0 && n->m4C <= 0x1FA4 && n->b == 0", asm);
    assert!(got[0].1.contains("bound_0x1FA4 = 8099;\n    if (n->a != 0 && n->m4C <= bound_0x1FA4 + 1 && n->b == 0) {"), "{got:?}");
    assert_eq!(run("n->m4C > 8100", asm).len(), 1);
    assert!(run("n->m4C <= 0x1FA4", "lw $v1, 0x4C($s0)\nslti $v0, $v1, 0x1FA5\n").is_empty());
    assert!(run("n->m4C <= 0x1FA5", asm).is_empty());
}

/// The split needs the cast's whole operand and one term to take away.
#[test]
fn a_float_cast_minus_one_term_is_split() {
    let run = |line: &str| applied("split_f32_cast_sub_assign", &format!("void f(void) {{\n    f32 v;\n\n    {line}\n}}\n"), "cvt.s.d $f0, $f2\nsub.s $f0, $f0, $f4\n");
    assert!(run("v = (f32) ((f64) a + D_1) - b;")[0].1.contains("v = ((f64) a + D_1);\n    v -= b;"));
    assert!(run("v = (f32) ((f64) a + D_1) - b + c;").is_empty());
}

/// A rule that makes two statements of `x = y;`, whatever stands around it.
fn twice(source: &str) -> Vec<(String, String)> {
    let rule = r#"{"schema": 1, "id": "twice", "families": ["twice"],
      "sites": [{"match": "x = (?P<v>\\w+);", "replace": "t = {v}; x = t;"}], "children": {"all": "twice"}}"#;
    rf::load_files(&[file("twice.json", rule)]).get("twice").unwrap().apply(source, "f", "", "")
}

#[test]
fn a_statement_under_a_test_without_braces_keeps_all_of_its_replacement_under_it() {
    let one = |body: &str| twice(&format!("void f(void) {{\n    {body}\n}}\n")).first().map(|c| c.1.clone());
    let want = |body: &str| Some(format!("void f(void) {{\n    {body}\n}}\n"));
    for head in ["if (c) ", "if (g(c)) ", "for (;;) ", "while (c) ", "if (c) a(); else ", "do "] {
        let tail = if head == "do " { " while (c);" } else { "" };
        assert_eq!(one(&format!("{head}x = y;{tail}")), want(&format!("{head}{{ t = y; x = t; }}{tail}")), "{head}");
    }
    // inside braces, after a label and after a cast's statement nothing is added
    for head in ["", "if (c) {\n        ", "again:\n    ", "switch (c) {\n    case 1: "] {
        let tail = if head.contains('{') { "\n    }" } else { "" };
        assert_eq!(one(&format!("{head}x = y;{tail}")), want(&format!("{head}t = y; x = t;{tail}")), "{head}");
    }
    // a pattern that starts at the brace before its statements and writes it back is read after it
    let braced = r#"{"schema": 1, "id": "open", "families": ["open"],
      "sites": [{"match": "(?P<open>[;{}]\\s*)x = (?P<v>\\w+); y = x;", "replace": "{open}y = {v};"}], "children": {"all": "open"}}"#;
    let got = rf::load_files(&[file("open.json", braced)]).get("open").unwrap().apply("void f(void) {\n    if (c) {\n        x = v; y = x;\n    }\n}\n", "f", "", "");
    assert_eq!(got[0].1, "void f(void) {\n    if (c) {\n        y = v;\n    }\n}\n");
    // in the middle of another statement there is nothing braces could say
    assert_eq!(one("z = x = y;"), None);
}

/// An edit that starts inside one statement and ends inside a block, with a statement added there, is kept only where
/// every body it covers has its braces.
#[test]
fn a_statement_added_inside_a_block_the_edit_does_not_close_needs_its_braces() {
    let rule = r#"{"schema": 1, "id": "share", "families": ["share"],
      "sites": [{"match": "\\[(?P<r>\\w+)\\](?P<mid>[^\\n]*;[\\s\\S]*?\\n)(?P<lead> *)(?P<d>\\w+) = (?P=r);",
                 "replace": "[v = {r}]{mid}{lead}v = {r};\n{lead}{d} = v;"}], "children": {"all": "share"}}"#;
    let run = |body: &str| rf::load_files(&[file("share.json", rule)]).get("share").unwrap().apply(&format!("void f(void) {{\n    x = a[n];\n    {body}\n}}\n"), "f", "", "");
    for body in ["if (c) {\n        h = n;\n    }", "if (c) {\n        if (d) {\n            h = n;\n        }\n    }", "if (c) {\n        g();\n    } else if (d) {\n        h = n;\n    }"] {
        assert_eq!(run(body).len(), 1, "{body}");
    }
    for body in ["if (c) {\n        if (d)\n            h = n;\n    }", "if (c) {\n        while (d)\n            h = n;\n    }", "if (c)\n        h = n;", "if (c) {\n        g();\n    } else\n        h = n;"] {
        assert!(run(body).is_empty(), "{body}");
    }
}

#[test]
fn a_word_that_leaves_a_block_is_not_a_declarations_type() {
    let rule = r#"{"schema": 1, "id": "declaration", "families": ["declaration"],
      "sites": [{"match": "^(?P<lead>[ \\t]*)(?P<t>\\w+) (?P<v>\\w+);", "replace": "{lead}volatile {t} {v};"}],
      "children": {"all": "declaration"}}"#;
    let run = |body: &str| rf::load_files(&[file("d.json", rule)]).get("declaration").unwrap().apply(&format!("void f(void) {{\n    {body}\n}}\n"), "f", "", "");
    assert_eq!(run("s32 v;").len(), 1);
    for body in ["return v;", "goto out;", "else x;"] {
        assert!(run(body).is_empty(), "{body}");
    }
}

/// Rewrites the guards of the 34-rule audit had taken away, each with the program that must still be left alone.
#[test]
fn guards_keep_the_rewrites_their_rules_were_made_for() {
    let children = |id: &str, source: &str| applied(id, source, "");
    // a byte read hoisted above a test that already reads the same record
    let guarded = |test: &str| {
        format!("void f(void) {{\n    for (j = 0; j < g->count; j++) {{\n        if ({test}) {{\n            u8 kind = g->items[j].kind;\n            use(kind);\n        }}\n    }}\n}}\n")
    };
    let id = "guarded_byte_member_local_s16_before_guard";
    let got = children(id, &guarded("g->items[j].mask & mask"));
    assert!(got[0].1.contains("s16 kind = (u8) g->items[j].kind;\n        if (g->items[j].mask & mask) {"), "{got:?}");
    for test in ["ready", "g->items[j].mask && g->items[j].x", "check(g->items[j].mask)", "(g->items[j].mask = next) != 0"] {
        assert!(children(id, &guarded(test)).is_empty(), "{test}");
    }
    // a two-way switch on an unsigned member keeps the ordered compare; a signed one must not
    let switch = |ty: &str| {
        format!("typedef struct {{ {ty} anim; }} Kind;\nvoid f(Kind *k) {{\n    for (;;) {{\n        switch (k->anim) {{\n        case 1: {{\n            a();\n            break;\n        }}\n        case 0:\n            break;\n        default:\n            continue;\n        }}\n    }}\n}}\n")
    };
    let id = "switch_one_zero_default_continue_as_if";
    assert!(children(id, &switch("u8"))[0].1.contains("else if (k->anim > 1)"));
    assert!(children(id, &switch("s32"))[0].1.contains("else if (k->anim != 0)"));
    // a chain through a cast record, by the record the cast names
    let chained = |ty: &str| {
        format!("typedef struct {{ {ty} a; s32 b; s32 c; }} Rec;\nvoid f(void *p) {{\n    ((Rec *) p)->b = ((Rec *) p)->c;\n    ((Rec *) p)->a = ((Rec *) p)->c;\n}}\n")
    };
    let id = "chained_same_source_member_stores";
    assert!(children(id, &chained("s32"))[0].1.contains("((Rec *) p)->a = ((Rec *) p)->b = ((Rec *) p)->c;"));
    let narrow = "typedef struct { s32 a; u8 b; s32 c; } Rec;\nvoid f(void *p) {\n    ((Rec *) p)->b = ((Rec *) p)->c;\n    ((Rec *) p)->a = ((Rec *) p)->c;\n}\n";
    assert!(children(id, narrow).is_empty());
    // a walk that only leaves at a null cursor; one that does something there stays
    let walk = |out: &str| format!("void f(Node *n) {{\n    while (1) {{\n        if (!n) {out}\n        use(n->v);\n        n = n->next;\n    }}\n}}\n");
    let id = "endless_list_walk_while_cursor";
    assert!(children(id, &walk("break;"))[0].1.contains("while (n != 0)"));
    assert!(children(id, &walk("{\n            found = 0;\n            break;\n        }")).is_empty());
    // the brace of the `if` on its own line
    let tail = "s32 f(s32 h) {\n    s32 r;\n\n    r = 0;\n    if (h != 0)\n    {\n        load(h);\n        return r;\n    }\n    return 2;\n}\n";
    assert!(!applied("if_result_tail_constant_return_joined", tail, "glabel f\nmove $v0, $s0\njr $ra\n").is_empty());
    // a loop elsewhere in the function is no bar; one around the arm is
    let cleanup = |around: &str| {
        format!("s32 f(s32 e) {{\n    while (busy()) {{\n    }}\n    {around} {{\n        if (e != 0) {{\n            close();\n        }} else {{\n            open();\n        }}\n    }}\n    return e;\n}}\n")
    };
    let id = "cleanup_arm_returns_its_error";
    assert!(!children(id, &cleanup("if (e)")).is_empty());
    assert!(children(id, &cleanup("while (more())")).is_empty());
}

/// Five rules that could change a program on the C alone, each now asking for what makes the rewrite equal.
#[test]
fn five_rewrites_ask_for_evidence() {
    let made = |id: &str, source: &str, asm: &str| applied(id, source, asm).len();
    // the last case is `default` only where no other value can arrive, or the target never tests for it
    let id = "switch_last_case_to_default";
    let switch = |subject: &str, last: &str| {
        format!("void f(s32 n) {{\n    switch ({subject}) {{\n    case 0:\n        a();\n        break;\n    case 1:\n        b();\n        break;\n    case {last}:\n        c();\n        break;\n    }}\n}}\n")
    };
    // a `% 3` remainder can be negative, so the target must show it does not test for 2: it jumps away after testing 1
    let compares = "beqz $v0, .L1\naddiu $v0, $zero, 0x2\nbeq $v1, $v0, .L2\n";
    let jumps = "beqz $v1, .L0\naddiu $v0, $zero, 0x1\nbeq $v1, $v0, .L1\nnop\nj .L2\n";
    assert!(made(id, &switch("n % 3", "2"), jumps) > 0);
    assert_eq!(made(id, &switch("n % 3", "2"), compares), 0);
    let tree = "addiu $v0, $zero, 0x1\nbeq $v1, $v0, .L1\nslti $v0, $v1, 0x2\nbeql $v0, $zero, .L3\naddiu $v0, $zero, 0x2\nbeqz $v1, .L0\nnop\nj .L4\nnop\n.L3:\nbeq $v1, $v0, .L2\n";
    assert_eq!(made(id, &switch("n % 3", "2"), tree), 0);
    assert!(made(id, &switch("n & 3", "2"), compares) == 0);
    assert_eq!(made(id, &switch("n % 3", "7"), "bnez $v0, .L1\naddiu $v0, $zero, 0x7\n"), 0);
    assert_eq!(made(id, &switch("n % 4", "2"), compares), 0);
    assert_eq!(made(id, &switch("n", "2"), compares), 0);
    assert!(made(id, &switch("n", "2"), "beqz $v0, .L1\nbnez $v0, .L2\n") > 0);
    // the guard's `return` becomes an `else` only where the target jumps on from the arm's own call
    let id = "outer_if_guard_return_to_else";
    let source = "void f(void) {\n    if (a) {\n        one();\n        if (b) {\n            two();\n            return;\n        }\n        three();\n    }\n    four();\n}\n";
    let listing = |after: &str| format!("beqz $v0, .L1\nnop\njal one\nnop\nbnez $v0, .L2\nnop\njal two\nnop\n{after}\nnop\n.L2:\njal three\nnop\n.L1:\njal four\nnop\n");
    assert!(made(id, source, &listing("j .L1")) > 0);
    assert_eq!(made(id, source, &listing("b .L9")), 0);
    assert_eq!(made(id, source, "beqz $v0, .L1\nnop\njal two\nnop\nj .L1\nnop\n.L1:\nlw $ra, 0x14($sp)\njr $ra\n"), 0);
    let stored = source.replace("two();", "D_80001000 = 0;");
    let listing = |last: &str| format!("beqz $v0, .L1\nnop\njal one\nnop\nbnez $v0, .L2\nnop\n{last}.L2:\njal three\nnop\n.L1:\njal four\nnop\n");
    assert!(made(id, &stored, &listing("sw $zero, %lo(D_80001000)($at)\nj .L1\nnop\n")) > 0);
    assert!(made(id, &stored, &listing("j .L1\nsw $zero, %lo(D_80001000)($at)\n")) > 0);
    assert_eq!(made(id, &stored, &listing("sw $zero, %lo(D_80001000)($at)\nnop\n")), 0);
    // a halfword local that also takes some other value keeps its width
    let id = "abs_local_widen_s32";
    let source = |other: &str| format!("void f(s32 a) {{\n    s16 v;\n\n    v = abs(a);\n    g(v);\n    {other}\n    g(v);\n}}\n");
    let asm = "negu $v0, $a0\nsw $v0, 0x10($sp)\n";
    assert!(made(id, &source("v = 0;"), asm) > 0);
    assert!(made(id, &source("v = -v;"), asm) > 0);
    assert!(made(id, &source("if (v == 0) g(1);"), asm) > 0);
    assert_eq!(made(id, &source("v = a + 40000;"), asm), 0);
    assert_eq!(made(id, &source("v += 40000;"), asm), 0);
    assert_eq!(made(id, &source("v++;"), asm), 0);
    assert_eq!(made(id, &source("h(&v);"), asm), 0);
    // a store the call reads after is not passed by the hoist, nor is a braceless `if`'s body split
    let id = "call_arg_m2c_field_hoist_before_stores";
    let asm = "lw $v0, 0x8($a0)\nsw $v1, 0x4($a0)\n";
    let source = |first: &str| format!("void f(void *p) {{\n    {first}\n    g(M2C_FIELD(p, s32 *, 0x8));\n}}\n");
    assert!(made(id, &source("M2C_FIELD(p, s32 *, 0x4) = M2C_FIELD(p, s32 *, 0x8);"), asm) > 0);
    assert_eq!(made(id, &source("M2C_FIELD(p, s32 *, 0x8) = 1;"), asm), 0);
    assert_eq!(made(id, &source("M2C_FIELD(p, s32 *, 0x4) = h(p);"), asm), 0);
    assert_eq!(made(id, &source("if (p)\n    M2C_FIELD(p, s32 *, 0x4) = 0;"), asm), 0);
    // a `return` goes only where the target jumps from the arm to a label short of the epilogue
    let id = "void_early_return_before_goto_tail";
    let source = "void f(void) {\n    if (a) {\n        if (b) {\n            load();\n            return;\n        }\n        goto tail;\n    }\ntail:\n    done();\n}\n";
    let listing = |after: &str| format!("jal load\nnop\nj .L1\nnop\n.L1:\n{after}\nj .L2\n");
    assert!(made(id, source, &listing("jal done")) > 0);
    assert_eq!(made(id, source, &listing("lw $ra, 0x14($sp)")), 0);
    assert_eq!(made(id, source, "jal load\nnop\nbeqz $v0, .L1\nnop\n.L1:\njal done\nj .L1\n"), 0);
    // trailing calls stay when the target ends with the last of them
    let id = "unindented_trailing_calls_strip";
    let source = "void f(void) {\n    x = 1;\nstale(1);\nwipe();\n}\n";
    assert!(made(id, source, "jal load\nnop\njr $ra\n") > 0);
    assert!(made(id, source, "sw $v0, 0x0($a0)\njr $ra\n") > 0);
    assert_eq!(made(id, source, "jal load\nnop\njal wipe\nnop\njr $ra\n"), 0);
    // a word held in a `u32` across the store: an integer member, not a float one
    let id = "self_field_copy_held_across_store";
    let held = |ty: &str| {
        format!("typedef union {{ f64 d; struct {{ {ty}; u32 rest; }} s; }} DU;\nf64 f(f64 x) {{\n    DU *u = (DU *) &x;\n\n    x = load();\n    u->s.sign = u->s.sign;\n    return x;\n}}\n")
    };
    assert!(made(id, &held("u32 sign:1"), "") > 0);
    assert_eq!(made(id, &held("f32 sign"), ""), 0);
    // the second term is read where the first was: nothing between may write through a pointer
    let id = "split_compound_sum_rejoin";
    let sum = |between: &str| format!("void f(void) {{\n    s32 i;\n\n    v = a->start;\n    {between}\n    v += b->extent;\n    g(v);\n}}\n");
    assert!(made(id, &sum("x[i] -= y;"), "") > 0);
    for between in ["p->extent = 0;", "*p = 0;", "arg0[1] = 0;", "n->count++;", "rec.extent = 0;"] {
        assert_eq!(made(id, &sum(between), ""), 0, "{between}");
    }
}

/// Rules merged while that audit ran, each with a program it would have changed.
#[test]
fn newer_rules_decline_what_they_would_change() {
    let made = |id: &str, source: &str, asm: &str| applied(id, source, asm).len();
    // the list walk leaves `cur` different after the loop: only where nothing reads it then
    let id = "m2c_linked_list_do_while_to_while";
    let walk = |after: &str| {
        format!("void f(void *a) {{\n    void *cur;\n    void *p;\n\n    p = a;\n    if (p != NULL) {{\n        cur = p;\n        do {{\n            p = M2C_FIELD(p, void **, 0x18);\n            use(cur);\n            cur = p;\n        }} while (p != NULL);\n    }}\n{after}}}\n")
    };
    assert!(made(id, &walk("    done();\n"), "") > 0);
    assert_eq!(made(id, &walk("    use(cur);\n"), ""), 0);
    // statements after the `goto` would start running once it is gone
    let id = "m2c_if_zero_decrement_goto_join";
    let join = |after: &str| {
        format!("void f(s32 a) {{\n    s32 v;\n\n    v = g - 1;\n    if (g == 0) {{\n        if (a) {{\n            v = a;\n            goto set;\n        }}\n{after}    }} else {{\nset:\n        g = v;\n    }}\n}}\n")
    };
    assert!(made(id, &join(""), "") > 0);
    assert_eq!(made(id, &join("        other();\n"), ""), 0);
    // a call hoisted above its test, or moved behind the read of the minuend, runs at another time
    let id = "loop_return_hoist_ne_else";
    let asm = "bnez $v0, .L1\nsll $t0, $v1, 2\nj .L2\nmove $v0, $t0\n";
    let looped = |value: &str| format!("s32 f(s32 i) {{\n    do {{\n        if (p[i] == 0) {{\n            return {value};\n        }}\n        i++;\n    }} while (i < 8);\n    return 0;\n}}\n");
    assert!(made(id, &looped("i << 2"), asm) > 0);
    assert_eq!(made(id, &looped("find(i)"), asm), 0);
    let id = "if_sub_lhs_before_rhs_assign";
    let asm = "lw $v0, 0x8($a0)\nlw $v1, 0x0($a1)\nsubu $v0, $v0, $v1\n";
    let sub = |value: &str| format!("void f(s32 *p) {{\n    s32 v;\n\n    v = {value};\n    if ((*p - v) < 5) {{\n        g();\n    }}\n}}\n");
    assert!(made(id, &sub("D_80000000"), asm) > 0);
    assert_eq!(made(id, &sub("next()"), asm), 0);
    // the merged temporary is dropped, so nothing else may read it
    let id = "m2c_nested_ne_return_goto_tail_switch";
    let asm = "beq $a0, $v1, .L0\nbeqz $v0, .L1\nbeqz $v0, .L2\nnop\nj .L3\n";
    let ladder = |after: &str| {
        format!("void f(s32 v) {{\n    s32 t;\n\n    if (v != 1) {{\n        if (v != 2) {{\n            return;\n        }}\n        b();\n        t = 4;\n        goto out;\n    }}\n    a();\n    t = 3;\nout:\n    g = t;\n{after}}}\n")
    };
    assert!(made(id, &ladder(""), asm) > 0);
    assert_eq!(made(id, &ladder("    use(t);\n"), asm), 0);
    // a call moves under the guard only where the target jumps to it and a branch skips it
    let id = "switch_spliced_tail_call_into_case_ifs";
    let source = "s32 f(s32 k) {\n    switch (k) {\n    case 1:\n        if (a) {\n            one();\n        }\n        return 1;\n    case 2:\n        if (b) {\n            two();\n        }\n        hit(0);\n        return 1;\n    }\n    return 0;\n}\n";
    assert!(made(id, source, "beqz $v0, .L2\nnop\nj .L1\nnop\n.L1:\njal hit\nnop\n.L2:\njr $ra\n") > 0);
    assert_eq!(made(id, source, "beqz $v0, .L2\nnop\nj .L1\nnop\n.L1:\njal other\nnop\njr $ra\n"), 0);
    // a halfword is widened only where the target negates and does not narrow the result
    let id = "abs_local_widen_s32";
    let source = "void f(s32 a) {\n    s16 v;\n\n    v = abs(a);\n    g(v);\n}\n";
    assert!(made(id, source, "bgez $a0, .L1\nnegu $v0, $a0\n") > 0);
    assert_eq!(made(id, source, "negu $v0, $a0\nsll $v0, $v0, 16\nsra $v0, $v0, 16\n"), 0);
    assert_eq!(made(id, source, "addu $v0, $a0, $zero\n"), 0);
}

/// What comparing what draft and child do turned up: rewrites of programs that already behaved as the target.
#[test]
fn rewrites_that_change_what_runs_are_declined() {
    let made = |id: &str, source: &str, asm: &str| applied(id, source, asm).len();
    // a global is read after the function returns, however unread it looks here
    let dead = r#"{"schema": 1, "id": "dead", "families": ["dead"],
      "sites": [{"match": "(?P<v>\\w+) = 1;", "where": [{"never_read_after": "v"}], "replace": ""}], "children": {"all": "dead"}}"#;
    let run = |source: &str| rf::load_files(&[file("dead.json", dead)]).get("dead").unwrap().apply(source, "f", "", "").len();
    assert_eq!(run("void f(void) {\n    s32 v;\n\n    v = 1;\n}\n"), 1);
    assert_eq!(run("void f(s32 v) {\n    v = 1;\n}\n"), 1);
    assert_eq!(run("extern s32 v;\n\nvoid f(void) {\n    v = 1;\n}\n"), 0);
    assert_eq!(run("void f(void) {\n    D_80001000 = 1;\n}\n"), 0);
    // the call keeps its parentheses
    let id = "m2c_masked_halfword_parameters_u16";
    let asm = "sw $a0, 0x20($sp)\nandi $t0, $a0, 0xFFFF\n";
    let got = applied(id, "void f(s32 arg0) {\n    g(arg0 & 0xFFFF);\n    h((arg0 & 0xFFFF));\n}\n", asm);
    assert!(got[0].1.contains("g(arg0);") && got[0].1.contains("h(arg0);"), "{got:?}");
    // a store off a named symbol goes through its address, not its value
    let id = "symbol_past_table_store";
    let asm = "addiu $t7, $t7, %lo(D_80001000)\nsw $t6, 0x8($t7)\n";
    let got = applied(id, "extern s32 D_80001000;\nvoid f(void) {\n    D_80001008 = 5;\n}\n", asm);
    assert!(got[0].1.contains("(s8 *)&D_80001000 + 0x8"), "{got:?}");
    // a temporary that a copy still reads keeps its assignment
    let id = "m2c_temp_tested_or_call_written_in_place";
    let source = |copy: &str| format!("void f(s32 a) {{\n    temp_v0 = a + 1;\n    var_a0 = {copy};\n    if (temp_v0 != 3) {{\n        var_v1 = temp_v0 << 2;\n    }}\n}}\n");
    assert!(made(id, &source("var_a1"), "") > 0);
    assert_eq!(made(id, &source("temp_v0"), ""), 0);
    // the guarded body is the `if`'s own block
    let id = "and_body_guard_return";
    let source = |between: &str| format!("s32 f(s32 a, s32 b) {{\n    s32 r;\n\n    if (a && b) {{\n        one();\n{between}        two();\n    }}\n    return r;\n}}\n");
    assert!(made(id, &source(""), "") > 0);
    assert_eq!(made(id, &source("    }\n    three();\n    if (b) {\n"), ""), 0);
    // a value passed on after a store to its own offset is the new one
    let id = "call_arg_m2c_field_hoist_before_stores";
    let asm = "lw $v0, 0x8($a0)\nsw $v1, 0x4($a0)\n";
    let source = |at: &str| format!("void f(void *p) {{\n    M2C_FIELD(p, s32 *, {at}) = 0;\n    g(M2C_FIELD(p, s32 *, 0x8));\n}}\n");
    assert!(made(id, &source("0x4"), asm) > 0);
    assert_eq!(made(id, &source("0x8"), asm), 0);
    // a store hoisted above a test of the same global would answer it
    let id = "guarded_flag_store_from_branch_slot";
    let asm = "bnez $v0, .L1\nsw $v1, %lo(D_80001000)($at)\n";
    let source = |test: &str| format!("void f(void) {{\n    if ({test}) {{\n        D_80001000 = 1;\n        g();\n    }} else {{\n        h();\n    }}\n}}\n");
    assert!(made(id, &source("x == 0"), asm) > 0);
    assert_eq!(made(id, &source("D_80001000 == 0"), asm), 0);
}

/// `\w+ temp_x;` is a declaration's shape and a `return`'s: a site that only deletes never takes the second.
#[test]
fn a_deleted_declaration_is_never_a_return() {
    let source = "s32 f(void) {\n    s32 temp_v0;\n\n    g();\n    return temp_v0;\n}\n";
    let got = applied("unused_register_temps_dropped", "s32 f(void) {\n    s32 temp_v1;\n\n    g();\n    return var_v0;\n}\n", "nop\nsh $v0, 0x10($sp)\nnop\nlhu $v0, 0x10($sp)\n");
    assert!(got.iter().all(|c| c.1.contains("return var_v0;") && !c.1.contains("temp_v1")) && !got.is_empty(), "{got:?}");
    let drop = r#"{"schema": 1, "id": "drop", "families": ["drop"],
      "sites": [{"match": "^[ \\t]*\\w+ temp_\\w+;\\n", "replace": ""}], "children": {"all": "drop"}}"#;
    assert_eq!(rf::load_files(&[file("drop.json", drop)]).get("drop").unwrap().apply(source, "f", "", "")[0].1, "s32 f(void) {\n\n    g();\n    return temp_v0;\n}\n");
}

/// The zero goes above the call guards only where nothing can read it early: once, into a local of the body.
#[test]
fn a_counters_start_leaves_its_guards_only_when_it_runs_once_and_is_a_local() {
    let id = "counter_zero_start_before_call_guards";
    let made = |id: &str, source: &str, asm: &str| applied(id, source, asm).len();
    let asm = "addiu $sp, $sp, -0x20\njal a\naddu $s0, $zero, $zero\n";
    let source = |params: &str, decl: &str, body: &str| format!("void f({params}) {{\n{decl}\n    if (a() != 0) {{\n{body}\n    }}\n}}\n");
    let loop_after = "        n = 0;\n        for (;;) {\n            n++;\n        }";
    assert!(made(id, &source("void", "    s32 n;\n", loop_after), asm) > 0);
    assert!(made(id, &source("void", "    s32 m, n;\n", loop_after), asm) > 0);
    // a parameter and a global keep their value where the guard fails
    assert_eq!(made(id, &source("s32 n", "", loop_after), asm), 0);
    assert_eq!(made(id, &source("void", "extern s32 n;", loop_after), asm), 0);
    // set again on each pass, or reached again by a jump; the body of an `if` without braces
    for body in ["        while (b()) {\n            n = 0;\n            g(n++);\n        }", "again:\n        g(n);\n        n = 0;\n        goto again;", "        if (b())\n            n = 0;\n        g(n);", "        h(&n);\n        n = 0;"] {
        assert_eq!(made(id, &source("void", "    s32 n;\n", body), asm), 0, "{body}");
    }
}

#[test]
fn same_at_reads_refuses_a_value_that_could_change_before_it_is_read() {
    let rule = with_sites(
        r#"{"match": "^[ \\t]*(?P<t>temp_\\w+) = (?P<e>[^;=\\n]+);[ \\t]*\\n", "replace": "", "where": [{"same_at_reads": {"local": "t", "value": "e"}}], "inline_reads": {"local": "t", "value": "e"}}"#,
    );
    let body = |decls: &str, value: &str, between: &str| {
        format!("extern f32 G;\nextern s32 N;\nvoid f(f32 *p, f32 a, s32 i) {{\n    f32 temp_f0;\n    f32 x;\n    f32 y;\n{decls}\n    temp_f0 = {value};\n{between}\n    x = temp_f0;\n    p[1] = x;\n}}\n")
    };
    let takes = |value: &str, between: &str| only_child(&rule, &body("", value, between), "").is_some();
    // nothing runs between, or what runs can't reach the value
    for (value, between) in [
        ("a * 2.0f", ""),
        ("a * 2.0f", "    g();"),
        ("a * 2.0f", "    p[0] = 1.0f;"),
        ("G", "    y = 1.0f;\n    y += a;\n    i++;"),
        ("p[0] + a", "    y = (f32) i;"),
        ("(f32) N", ""),
    ] {
        assert!(takes(value, between), "{value} / {between}");
    }
    // a call or a store to memory while the value reads memory; an input assigned or given away; a type that converts
    for (value, between) in [
        ("G", "    g();"),
        ("p[0]", "    g();"),
        ("*p", "    p[2] = a;"),
        ("G", "    *p = a;"),
        ("p[0]", "    G = a;"),
        ("p[0]", "    if (i) *(f32 *) p = a;"),
        ("G", "    (*p)++;"),
        ("p->x + a", "    p->x = a;"),
        ("a * 2.0f", "    a = 1.0f;"),
        ("a * 2.0f", "    a += 1.0f;"),
        ("a * 2.0f", "    set(&a);"),
        ("G", "    N++;"),
        ("p[0]", "    p++;"),
        ("N", ""),
        ("a * 0.5", ""),
        ("a * G", "    g();"),
        ("a * G;\n    y = a * G", "    g();"),
        ("p[0]", "    for (i = 0; i < 2; i++) {\n        y = temp_f0;\n        g();\n    }"),
    ] {
        assert!(!takes(value, between), "{value} / {between}");
    }
    // a float local the value comes from is followed: its own input changes
    let chain = |between: &str| body("    f32 temp_f2;\n    temp_f2 = a * 2.0f;", "temp_f2 * a", between);
    let kids = |source: &str| rule.apply(source, "f", "", "").into_iter().map(|c| c.1).collect::<Vec<_>>();
    assert!(kids(&chain("")).iter().any(|c| c.contains("x = ")), "{:?}", kids(&chain("")));
    assert!(kids(&chain("    a = 0.0f;")).iter().all(|c| c.contains("temp_f0 = ")), "{:?}", kids(&chain("    a = 0.0f;")));
    // a call beside the last read may run before it; a frame word may be read through its neighbour's address
    let beside = |value: &str| body("", value, "").replace("    x = temp_f0;\n    p[1] = x;\n", "    y = temp_f0 + g();\n");
    assert!(only_child(&rule, &beside("p[0]"), "").is_none());
    assert!(only_child(&rule, &beside("a * 2.0f"), "").is_some());
    let framed = |between: &str| body("    f32 sp24;\n    f32 sp20;", "a * 2.0f", between).replace("temp_f0 =", "sp24 =").replace("= temp_f0", "= sp24");
    let slot = with_sites(r#"{"match": "^[ \\t]*(?P<t>sp24) = (?P<e>[^;=\\n]+);[ \\t]*\\n", "replace": "", "where": [{"same_at_reads": {"local": "t", "value": "e"}}], "inline_reads": {"local": "t", "value": "e"}}"#);
    assert!(only_child(&slot, &framed(""), "").is_some());
    assert!(only_child(&slot, &framed("    set(&sp20);"), "").is_none());
    // an object runs upwards from its address: one taken above the word can't hold it
    assert!(only_child(&slot, &framed("    set(&sp28);"), "").is_some());
    // the byte itself put through a byte pointer leaves the byte read as it was
    let bytes = |between: &str| format!("void f(u8 *p, u8 *q, s32 *w) {{\n    u8 temp_v0;\n    s32 x;\n\n    temp_v0 = *p;\n{between}\n    x = temp_v0;\n    g(x);\n}}\n");
    assert!(only_child(&rule, &bytes("    *q = temp_v0;"), "").is_some());
    for between in ["    *q = 0;", "    *w = temp_v0;", "    q[1] = temp_v0;", "    *q += temp_v0;"] {
        assert!(only_child(&rule, &bytes(between), "").is_none(), "{between}");
    }
    // a loop that reads runs its whole body before it reads again; one that does not is over by the last read
    assert!(takes("p[0]", "    while (i < 2) {\n        i++;\n    }"));
    assert!(takes("p[0]", "    again:\n    i++;\n    if (i < 2) {\n        goto again;\n    }"));
    assert!(!takes("p[0]", "    again:\n    y = temp_f0;\n    g();\n    if (i++ < 2) {\n        goto again;\n    }"));
    assert!(!takes("p[0]", "    do {\n        y = temp_f0;\n        g();\n    } while (i++ < 2);"));
    // the local set again in the same block: the reads after that are the next value's. `inline_reads` takes no local
    // set twice, so the guard is asked through a rule that only brackets the value
    let probe = with_sites(r#"{"match": "(?P<t>temp_f0) = (?P<e>p\\[0\\]|a \\* 2\\.0f);", "replace": "{t} = ({e});", "where": [{"same_at_reads": {"local": "t", "value": "e"}}]}"#);
    let again = |value: &str, between: &str| only_child(&probe, &body("", value, between), "").is_some();
    assert!(again("p[0]", "    y = temp_f0;\n    g();\n    temp_f0 = a;"));
    assert!(!again("p[0]", "    g();\n    y = temp_f0;\n    temp_f0 = a;"));
    assert!(!again("a * 2.0f", "    if (i) {\n        temp_f0 = a;\n    }"));
    let guarded = |guard: &str| with_site(&format!(r#"{{"where": [{guard}]}}"#));
    assert!(rf::problems(&guarded(r#"{"same_at_reads": {"local": "v", "value": "v"}}"#)).is_empty());
    refused(&guarded(r#"{"same_at_reads": {"local": "v", "value": "nope"}}"#), "\"same_at_reads\" is");
}

/// Cases of one switch that close and run the same statements to `break;` share the labelled call; anything else keeps the goto.
#[test]
fn a_goto_into_another_case_is_copied_only_where_both_go_on_alike() {
    let id = "goto_label_statement_copied";
    let base = "void f(void) {\n    switch (s) {\n    case 0:\n        if (a) {\n            g();\n        } else {\nblock_1:\n            h(v);\n        } \n        k(1);\n        break;\n    case 1:\n        if (b) {\n            g();\n        } else {\n            goto block_1;\n        }\n        k(1);\n        break;\n    case 2:\n        if (c) {\n            goto block_1;\n        }\n        k(1);\n        break;\n    }\n}\n";
    let got = applied(id, base, "");
    assert!(got[0].1.matches("h(v);").count() == 3 && !got[0].1.contains("goto"), "{got:?}");
    // the way on differs, another switch holds the goto, or a loop could hold the `break`
    for bad in [
        base.replace("goto block_1;\n        }\n        k(1);", "goto block_1;\n        }\n        k(2);"),
        base.replace("    case 1:\n", "    }\n    switch (t) {\n    case 1:\n"),
        base.replace("g();", "for (;;) { }"),
    ] {
        let got = applied(id, &bad, "");
        assert!(got.iter().all(|c| c.1.matches("h(v);").count() < 3), "{got:?}");
    }
    let other = base.replace("    case 1:\n", "    }\n    switch (t) {\n    case 1:\n");
    assert!(applied(id, &other, "").is_empty());
}

/// The store has to stand before the moved call's own `jal`; an overlay's suffix on the names is the same symbol.
#[test]
fn a_store_is_hoisted_over_the_call_the_target_names() {
    let id = "local_store_hoist_over_call";
    let source = "void f(void) {\n    g();\n    D_80000001 = var_s0;\n}\n";
    let run = |asm: &str| !applied(id, source, asm).is_empty();
    assert!(run("lui $v0, %hi(D_80000001_program_800B82B0_0)\njal g_program_800B82B0_0\nsw $s0, %lo(D_80000001_program_800B82B0_0)($v0)\n"));
    assert!(!run("jal g\nnop\njal k\nsw $s0, %lo(D_80000001)($v0)\n"));
}

/// A copied local's test is turned past a loop label and in a deeper block, not where a `goto` could skip the copy.
#[test]
fn a_copied_local_is_turned_only_where_the_copy_still_holds() {
    let id = "equality_test_copied_local_original";
    let base = "void f(s32 n) {\n    s32 e;\n    s32 j;\n\n    if (n > 0) {\n        e = n;\nloop_1:\n        for (j = 0; j != e; j++) {\n            g(j);\n        }\n        goto loop_1;\n    }\n}\n";
    assert!(applied(id, base, "").iter().any(|c| c.1.contains("n != j")));
    for bad in [
        base.replace("    if (n > 0) {", "    if (h()) {\n        goto loop_1;\n    }\n    if (n > 0) {"),
        base.replace("g(j);", "e = g(j);"),
        base.replace("g(j);", "g(&n);"),
        base.replace("loop_1:\n", "    }\n    {\n"),
    ] {
        assert!(applied(id, &bad, "").iter().all(|c| !c.1.contains("n != j")), "{bad}");
    }
}

/// Earlier blocks of the outer guard may set the default again; anything else they do to the local keeps the return.
#[test]
fn a_nested_guard_returns_past_sibling_blocks_that_keep_the_default() {
    let id = "nested_guard_default_direct_return";
    let base = "s32 f(s32 a) {\n    s32 v;\n\n    v = 0;\n    if (a) {\n        if (g()) {\n            h();\n        }\n        v = 0;\n        if (a & 2) {\n            k();\n            v = 1;\n        }\n    }\n    return v;\n}\n";
    assert!(applied(id, base, "").iter().any(|c| c.1.contains("return 1;") && c.1.contains("return 0;")));
    for bad in [base.replace("h();", "v = 1;"), base.replace("h();", "h(v);"), base.replace("if (a & 2)", "if (v)"), base.replace("if (a & 2) {", "while (a & 2) {")] {
        assert!(applied(id, &bad, "").iter().all(|c| !c.1.contains("return 1;")), "{bad}");
    }
}

/// A `char` array's address stands for itself past a call; a global pointer may be moved by one.
#[test]
fn an_array_address_copy_sinks_past_a_call_and_a_global_pointer_copy_does_not() {
    let id = "pointer_copy_sunk_past_calls_to_loop";
    let source = |global: &str| format!("extern {global};\nvoid f(s32 n) {{\n    char *__base_d;\n\n    __base_d = D_800;\n    g(__base_d + n);\n    if (n) {{\n        h(__base_d);\n    }}\n}}\n");
    assert!(applied(id, &source("char D_800[]"), "").iter().any(|c| c.1.contains("g(D_800 + n);")));
    assert!(applied(id, &source("char *D_800"), "").is_empty());
}

/// The guard around a pointer's use goes only where no way out of the `switch` leaves the pointer clear.
#[test]
fn a_switch_sets_its_default_past_the_use_only_where_every_case_points_somewhere() {
    let id = "null_init_switch_guard_default_goto";
    let base = "void f(s32 x) {\n    s32 *p;\n\n    p = 0;\n    switch (x) {\n    case 0:\n        p = &D_1;\n        break;\n    case 1:\n    case 2:\n        p = &D_2[1];\n        break;\n    }\n    if (p != 0) {\n        g(*p);\n    }\n}\n";
    assert_eq!(applied(id, base, "").len(), 1);
    for bad in [
        base.replace("p = &D_1;", "p = q;"),
        base.replace("p = &D_1;", "if (x) p = &D_1;"),
        base.replace("    case 1:\n", "    case 3:\n        break;\n    case 1:\n"),
        base.replace("    case 1:\n", "    case 3:\n        h = 1;\n        break;\n    case 1:\n"),
        base.replace("p = &D_2[1];\n", "p = &D_2[1];\n        g(1);\n"),
    ] {
        assert!(applied(id, &bad, "").is_empty(), "{bad}");
    }
}

/// An `f32` parameter converts whatever a call passes it, so every call has to pass zero there.
#[test]
fn a_prototype_takes_a_float_only_where_every_call_passes_zero() {
    let id = "prototype_int_parameter_float_zero_mfc1";
    let asm = "glabel f\nmtc1 $zero, $f20\nmfc1 $a1, $f20\njal g\nnop\njr $ra\nnop\n";
    let base = "void g(void *, s32);\nvoid f(void *p) {\n    g(p, 0);\n}\n";
    assert!(applied(id, base, asm).iter().any(|c| c.1.contains("g(void *, f32);")));
    for bad in ["g(p, 1);", "g(p, x);", "g(p, 0 + x);"] {
        assert!(applied(id, &base.replace("g(p, 0);", bad), asm).is_empty(), "{bad}");
    }
    assert!(applied(id, &base.replace("g(p, 0);", "g(p, 0);\n    g(p, x);"), asm).is_empty());
    assert!(applied(id, base, "").is_empty());
}

/// Rewrites that ran differently from the draft in an interpreter: each still works, and declines on what changed the program.
#[test]
fn rewrites_the_interpreter_caught_changing_the_program_are_declined() {
    let cases: &[(&str, &str, &str, &[(&str, &str)])] = &[
        (r#"call_hoist_before_base_ptr"#, r#""#, r#"extern s32 D_800[];
void f(s32 arg0, s32 arg3) {
    __base_D_800 = D_800;
    temp_s0 = (arg0 * 4) + __base_D_800;
    temp_a0 = arg3;
    temp_f = g(temp_a0);
    h(temp_s0, temp_f);
}
"#, &[(r#"temp_a0 = arg3;"#, r#"temp_a0 = temp_s0;"#), (r#"(arg0 * 4)"#, r#"*arg0"#), (r#"(arg0 * 4)"#, r#"arg0->m"#)]),
        (r#"float_argument_literal_shares_later_constant_local"#, r#"glabel f
lui $at, 0x3F80
mtc1 $at, $f20
lui $at, 0x41F0
mtc1 $at, $f20
"#, r#"void f(s32 x) {
    f32 c;

    g(x, 1.0f);
    h(1.0f);
    c = 30.0f;
    k(c);
}
"#, &[(r#"    g(x, 1.0f);
"#, r#"    if (x) {
        g(x, 1.0f);
    }
"#), (r#"h(1.0f);"#, r#"c = d;
    h(1.0f);"#)]),
        (r#"passed_member_address_read_back_pointer"#, r#""#, r#"typedef struct { u16 id; } Rec;
void f(s32 k) {
    Rec rec;

    if (k) {
        g(&rec.id);
        h(rec.id);
    }
}
"#, &[(r#"h(rec.id);
    }
"#, r#"h(rec.id);
    }
    h(rec.id);
"#)]),
        (r#"parameter_shifted_in_place_own_local"#, r#""#, r#"void f(s32 arg0, s32 k) {
    if (k) {
        arg0 >>= 3;
        g(arg0);
    }
}
"#, &[(r#"g(arg0);
    }
"#, r#"g(arg0);
    }
    g(arg0);
"#)]),
        (r#"m2c_float_round_arms_written_out"#, r#"glabel f
trunc.w.s $f0, $f2
jr $ra
"#, r#"void f(s16 *arg0, f32 t) {
    if (t >= 0.0f) {
        var_f = t + 0.5f;
    } else {
        var_f = t - 0.5f;
    }
    temp_a = 1;
    *arg0 = (s16) (s32) var_f;
}
"#, &[(r#"var_f = t - 0.5f;"#, r#"var_f = u - 0.5f;"#), (r#"if (t >= 0.0f)"#, r#"if (temp_a >= 0.0f)"#)]),
        (r#"m2c_later_for_counter_takes_earlier_name"#, r#""#, r#"void f(s32 n) {
    s32 i;
    s32 var_a2;

    for (i = 0; i < n; i++) {
        g(i);
    }
    for (var_a2 = 0; var_a2 < n; var_a2++) {
        k = var_a2;
        h(var_a2);
    }
}
"#, &[(r#"g(i);
    }
"#, r#"g(i);
"#), (r#"    for (i = 0;"#, r#"    for (j = 0; j < 2; j++) {
    }
    for (i = 0;"#)]),
        (r#"running_max_block_local"#, r#"glabel f
bnel $v0, $zero, .L1
sb $a0, 0($a1)
"#, r#"void f(s32 c) {
    u8 t;

    t = h();
    if (t < c) t = c;
    g(t);
}
"#, &[(r#"u8 t;"#, r#"f32 t;"#), (r#"u8 t;"#, r#"s32 t;"#)]),
        (r#"halfword_pair_or_into_local"#, r#""#, r#"void f(s32 *p, s32 a) {
    s32 fill;

    fill = a;
    p[0] = 1;
    p[1] = (fill << 16) | fill;
}
"#, &[(r#"s32 fill;"#, r#"u16 fill;"#), (r#"p[0] = 1;"#, r#"p[0] = fill;"#)]),
        (r#"shifted_copy_narrow_argument"#, r#"glabel f
sra $a0, $s0, 16
jr $ra
"#, r#"void f(void) {
    s32 h;
    s32 b;

    b = i();
    h = b << 16;
    do {
        g(h >> 16);
    } while (k());
}
"#, &[(r#"g(h >> 16);"#, r#"g(h >> 16);
        h = j() << 16;"#)]),
        (r#"m2c_float_parameter_passed_on_as_word"#, r#"glabel f
lw $s3, 0x38($sp)
jal g
move $a2, $s3
"#, r#"void g(f32 *, s32, f32, s32);
void f(f32 *a, s32 b, s32 c, s32 d, f32 arg4) {
    g(a, b, arg4, 0);
}
"#, &[(r#"g(a, b, arg4, 0);"#, r#"g(a, b, arg4, 0);
    k(arg4);"#)]),
        (r#"index_local_address_before_fixup"#, r#""#, r#"void f(s32 a) {
    s32 temp_v0;

    temp_v0 = h();
    if (a < 0) {
        a = 1;
    }
    g(D_800 + (temp_v0 * 8), a);
}
"#, &[(r#"g(D_800 + (temp_v0 * 8), a);"#, r#"g(D_800 + (temp_v0 * 8), a);
    k(temp_v0);"#), (r#"a = 1;"#, r#"a = temp_v0;"#)]),
        (r#"record_first_halfword_plain_read_before_global_stores"#, r#"glabel f
lh $v0, 0($a0)
sw $v0, %lo(G)($at)
"#, r#"typedef struct { s16 a; s16 b; } Rec;
void f(Rec *p) {
    Rec *r;
    s16 x;

    r = p;
    x = r->a;
    G = r->b;
    g(x);
}
"#, &[(r#"s16 a; s16 b;"#, r#"s16 b; s16 a;"#)]),
        (r#"m2c_word_local_float_bits_in_arms"#, r#"glabel f
lui $at, (0x43E10000 >> 16)
mtc1 $at, $f4
swc1 $f4, 0x30($sp)
"#, r#"void f(s32 k) {
    M2C_UNK32 sp30;

    sp30 = 0x43E10000;
    D_800->fn(sp30);
}
"#, &[(r#"D_800->fn(sp30);"#, r#"g(sp30);"#)]),
    ];
    for (id, asm, source, changes) in cases {
        assert!(!applied(id, source, asm).is_empty(), "{id}");
        for (old, new) in *changes {
            assert!(source.contains(old), "{id}: {old}");
            assert!(applied(id, &source.replacen(old, new, 1), asm).is_empty(), "{id}: {new}");
        }
    }
}

/// A call is moved above a `D_` name's read only where the name is an array, whose address no call changes.
#[test]
fn a_call_is_hoisted_above_an_array_address_and_not_above_a_pointer() {
    let source = |global: &str| format!("extern {global};\nvoid f(s32 arg0, s32 arg3) {{\n    __base_D_800 = D_800;\n    temp_s0 = (arg0 * 4) + __base_D_800;\n    temp_a0 = arg3;\n    temp_f = g(temp_a0);\n    h(temp_s0, temp_f);\n}}\n");
    assert!(!applied("call_hoist_before_base_ptr", &source("s32 D_800[]"), "").is_empty());
    assert!(applied("call_hoist_before_base_ptr", &source("s32 *D_800"), "").is_empty());
}

/// A walked table is read at the walked pointer's element type.
#[test]
fn a_walked_table_is_indexed_at_the_pointer_element_type() {
    let source = "void f(void) {\n    s32 i;\n    s32 **p;\n    s32 *t;\n\n    i = 0;\n    if (N > 0) {\n        p = &D_800;\nloop_1:\n        t = *p;\n        g(t);\n        i += 1;\n        p += 1;\n        if (i >= N) {\n            goto end_1;\n        }\n        goto loop_1;\n    }\nend_1:\n    k();\n}\n";
    assert!(applied("goto_table_walk_index_for", source, "").iter().any(|c| c.1.contains("((s32 * *) &D_800)[i]")));
}

/// Rewrites that read another element, value or width than the draft, or wrote where it did not: each still works, and declines there.
#[test]
fn rewrites_that_read_or_wrote_elsewhere_decline() {
    let cases: &[(&str, &str, &str, &[(&str, &str)])] = &[
        (r#"lost_halfword_update_beside_offset_store"#, r#"lhu $v0, 0x22($s1)
addiu $v0, $v0, -0x11C6
sh $v0, 0x22($s1)
swc1 $f0, 0x2C($s1)
"#, r#"void f(void *p, f32 x) {
    M2C_FIELD(p, f32 *, 0x2C) = x;
}
"#, &[(r#"lhu $v0, 0x22($s1)
addiu $v0, $v0, -0x11C6
sh $v0, 0x22($s1)"#, r#"lhu $v0, 0x6($s1)
addiu $v0, $v0, -0x11C6
sh $v0, 0x6($s1)"#)]),
        (r#"arm_calls_merged_after_if"#, r#"jal g
"#, r#"void f(s32 k) {
    s32 c;

    if (k) {
        if (k & 2) {
            c = 6;
        } else {
            c = 0;
        }
        g(1, c);
    } else {
        g(1, 0);
    }
}
"#, &[(r#"    s32 c;

    if (k) {
"#, r#"    if (k) {
        s32 c;
"#)]),
        (r#"m2c_pair_word_reads_postinc"#, r#"lw $t0, 0x0($a0)
"#, r#"void f(s32 *q) {
    s32 *p;

    p = q;
    a = p[0];
    b = p[1];
    g(a, b);
}
"#, &[(r#"g(a, b);"#, r#"g(a, p[2]);"#), (r#"    p = q;
"#, r#"    if (k)
    p = q;
"#)]),
        (r#"old_value_saved_before_new"#, r#"lh $v0, %lo(D_B)($v0)
sh $v0, %lo(D_A)($at)
sh $zero, %lo(D_B)($at)
"#, r#"void f(void) {
    D_B = 0;
    D_A = D_B;
}
"#, &[(r#"lh $v0, %lo(D_B)($v0)"#, r#"sh $zero, %lo(D_B)($at)
lh $v0, %lo(D_B)($v0)"#)]),
        (r#"guarded_sentinel_pointer_walk_index_for"#, r#""#, r#"void f(f32 *p) {
    if (p != NULL && *p > 0.0f) {
        for (;;) {
            g(p[0], p[1]);
            p += 2;
            if (!(*p > 0.0f)) {
                break;
            }
        }
    }
}
"#, &[(r#"g(p[0], p[1]);"#, r#"g(p[0], p);"#), (r#"g(p[0], p[1]);"#, r#"h(*(s32 *)p);"#), (r#"g(p[0], p[1]);"#, r#"q = p + 1;"#)]),
        (r#"loop_element_pointer_of_pointer_table_as_elements"#, r#""#, r#"extern Row *T;
void f(s16 *list) {
    Row *w;

    do {
        w = &T[*list];
        g(w->a, w->b);
        list++;
    } while (*list);
}
"#, &[(r#"g(w->a, w->b);
        list++;"#, r#"g(w->a);
        list++;
        h(w->b);"#)]),
        (r#"array_base_local_dropped_loop_break"#, r#""#, r#"extern s8 D_800DD1C0[];
void f(s32 n) {
    s8 *p;
    s32 i;

    p = D_800DD1C0;
    for (i = 0; i < n; i++) {
        g(p[i]);
    }
}
"#, &[(r#"g(p[i]);"#, r#"*p++ = 0;"#), (r#"g(p[i]);"#, r#"p += 2;"#), (r#"extern s8 D_800DD1C0[];"#, r#"extern s8 *D_800DD1C0;"#)]),
        (r#"address_of_postinc_subscript_split"#, r#"jal h
nop
sh $v0, %lo(n)($at)
"#, r#"void f(void) {
    h(&T[n++], 1);
}
"#, &[(r#"jal h
nop
sh $v0, %lo(n)($at)"#, r#"sh $v0, %lo(n)($at)
jal h
nop"#), (r#"jal h
nop
sh $v0, %lo(n)($at)"#, r#"jal h
sh $v0, %lo(n)($at)"#), (r#"    h(&T[n++], 1);"#, r#"    if (k)
    h(&T[n++], 1);"#)]),
        (r#"loop_bound_local_back_into_the_test"#, r#""#, r#"void f(s32 count) {
    s32 n;
    s32 i;

    n = count - 1;
    for (i = 0; i < n; i++) {
        g(i);
    }
}
"#, &[(r#"count - 1"#, r#"total() - 1"#), (r#"g(i);"#, r#"count--;"#)]),
        (r#"member_store_sum_narrow_cast"#, r#"sh $v0, 0x0($a0)
"#, r#"typedef struct { s16 x; } P;
void f(P *p, s32 i, s32 e) {
    p->x = i * 4 + (e - 8);
}
"#, &[(r#"s16 x;"#, r#"s32 x;"#), (r#"s16 x;"#, r#"u32 x;"#)]),
    ];
    for (id, asm, source, changes) in cases {
        assert!(!applied(id, source, asm).is_empty(), "{id} no longer offers");
        for (from, to) in changes.iter() {
            let (source, asm) = if source.contains(from) { (source.replacen(from, to, 1), asm.to_string()) } else { (source.to_string(), asm.replacen(from, to, 1)) };
            assert!(applied(id, &source, &asm).is_empty(), "{id} still offers after {from} -> {to}");
        }
    }
}

/// A local or array written again, or handed away, between where a value was stored and where a rule reads it: the rule declines there.
#[test]
fn reads_through_a_moved_name_decline() {
    let cases: &[(&str, &str, &str, &[(&str, &str)])] = &[
        (r#"constant_stores_after_switch_into_every_arm"#, r#""#, r#"void f(P *p, s32 k) {
    switch (k) {
    case 0:
        g(1);
        break;
    default:
        g(2);
        break;
    }
    p->a = 1;
}
"#, &[(r#"g(1);"#, r#"for (;;) {
            break;
        }
        g(1);"#), (r#"g(1);"#, r#"do {
            break;
        } while (0);
        g(1);"#)]),
        (r#"array_address_local_constant_elements_outside_loops"#, r#""#, r#"extern s8 D_800[];
void f(void) {
    s8 *p;

    p = D_800;
    g(p[0x2A]);
}
"#, &[(r#"g(p[0x2A]);"#, r#"p += 0x18;
    g(p[0x2A]);"#), (r#"g(p[0x2A]);"#, r#"p = &D_900;
    g(p[0x2A]);"#)]),
        (r#"global_record_pointer_own_block_diamond"#, r#""#, r#"extern Rec D_800;
void f(void) {
    Rec *p;

    p = &D_800;
    g();
    if (p->a == 0) {
        p->b = 1;
    } else {
        p->c = 1;
    }
}
"#, &[(r#"g();"#, r#"p++;"#), (r#"g();"#, r#"p = q;"#)]),
        (r#"element_address_local_for_two_calls"#, r#""#, r#"void f(Car *c, s32 i) {
    g(&c->rot[i]);
    h(&c->rot[i], 1);
}
"#, &[(r#"    g(&c->rot[i]);
    h(&c->rot[i], 1);"#, r#"    g(&c->rot[i]);
    v = &c->rot[i];"#)]),
        (r#"stored_element_member_reread"#, r#""#, r#"void f(P *p, f32 k) {
    f32 d[3];

    d[0] = p->x;
    d[1] = p->y;
    g(k);
    h(p->x * d[0], p->y * d[1]);
}
"#, &[(r#"g(k);"#, r#"d[0] *= k;
    d[1] += k;"#), (r#"g(k);"#, r#"norm(d);"#)]),
    ];
    for (id, asm, source, changes) in cases {
        assert!(!applied(id, source, asm).is_empty(), "{id} no longer offers");
        for (from, to) in changes.iter() {
            let (source, asm) = if source.contains(from) { (source.replacen(from, to, 1), asm.to_string()) } else { (source.to_string(), asm.replacen(from, to, 1)) };
            assert!(applied(id, &source, &asm).is_empty(), "{id} still offers after {from} -> {to}");
        }
    }
}

/// A shifted copy set in two places is still the narrowing where each use follows its own setting; one set from anything else declines.
#[test]
fn shifted_copy_used_where_it_is_set() {
    let cases: &[(&str, &str, &str, &[(&str, &str)])] = &[
        (r#"shifted_copy_narrow_argument"#, r#"sra $a1, $s3, 16"#, r#"void f(s32 n) {
    s32 b;
    s32 h;

    b = 0xA5;
    if (n) {
        h = 0xA50000;
        do {
            g(h >> 16);
        } while (n--);
    }
    h = b << 16;
    g(h >> 16);
}
"#, &[(r#"g(h >> 16);
        } while"#, r#"g(h >> 16);
            h = n;
        } while"#), (r#"    h = b << 16;
    g(h >> 16);"#, r#"    h = n;
    g(h >> 16);"#)]),
    ];
    for (id, asm, source, changes) in cases {
        assert!(!applied(id, source, asm).is_empty(), "{id} no longer offers");
        for (from, to) in changes.iter() {
            let (source, asm) = if source.contains(from) { (source.replacen(from, to, 1), asm.to_string()) } else { (source.to_string(), asm.replacen(from, to, 1)) };
            assert!(applied(id, &source, &asm).is_empty(), "{id} still offers after {from} -> {to}");
        }
    }
}

/// A draft that stores words where the target stores two halfwords at halfword indexes is the same append loop.
#[test]
fn paired_word_appends_the_target_stores_as_halfwords() {
    let cases: &[(&str, &str, &str, &[(&str, &str)])] = &[
        (r#"paired_append_loop_postinc_for"#, r#"sra $v0, $v0, 15
sll $v1, $v1, 16
sra $v1, $v1, 15
sh $a2, 0($v0)
sh $a1, 0($v1)"#, r#"void f(Obj *o, u16 *src) {
    s32 i;
    s32 t1;
    s32 t2;
    s32 t3;

    i = 0;
    if (o->n != 0) {
        do {
            t1 = i + 1;
            t2 = i << 0x10;
            t3 = t1 + 1;
            i = t3;
            *(s32 *)((t2 >> 0xF) + M2C_FIELD(o, s32 *, 0xC)) = M2C_FIELD(src, u16 *, 0);
            *(s32 *)(((s32) (t1 << 0x10) >> 0xF) + M2C_FIELD(o, s32 *, 0xC)) = M2C_FIELD(src, u16 *, 4);
            src += 6;
        } while (t3 < (s32) o->n);
    }
}
"#, &[(r#"src += 6;
        } while (t3 < (s32) o->n);
    }"#, r#"src += 6;
        } while (t3 < (s32) o->n);
    }
    g(t2);"#)]),
    ];
    for (id, asm, source, changes) in cases {
        assert!(!applied(id, source, asm).is_empty(), "{id} no longer offers");
        for (from, to) in changes.iter() {
            let (source, asm) = if source.contains(from) { (source.replacen(from, to, 1), asm.to_string()) } else { (source.to_string(), asm.replacen(from, to, 1)) };
            assert!(applied(id, &source, &asm).is_empty(), "{id} still offers after {from} -> {to}");
        }
    }
}

/// A u16 parameter carried through two u16 locals is read by its own name; a local or parameter of another type declines.
#[test]
fn parameter_copied_through_narrow_locals_of_its_own_type() {
    let cases: &[(&str, &str, &str, &[(&str, &str)])] = &[
        (r#"parameter_carried_by_register_local_by_name"#, r#""#, r#"void f(s32 arg0, u16 arg1) {
    u16 temp;
    u16 var_a1;

    var_a1 = arg1;
    temp = var_a1;
    var_a1 = 3;
    if (temp == 0) {
        g(var_a1);
    }
}
"#, &[(r#"u16 temp;"#, r#"s16 temp;"#), (r#"u16 arg1"#, r#"s32 arg1"#), (r#"var_a1 = 3;"#, r#"var_a1 = 3;
    arg1 = 4;"#)]),
    ];
    for (id, asm, source, changes) in cases {
        assert!(!applied(id, source, asm).is_empty(), "{id} no longer offers");
        for (from, to) in changes.iter() {
            let (source, asm) = if source.contains(from) { (source.replacen(from, to, 1), asm.to_string()) } else { (source.to_string(), asm.replacen(from, to, 1)) };
            assert!(applied(id, &source, &asm).is_empty(), "{id} still offers after {from} -> {to}");
        }
    }
}

/// Frame slots out of order would make a negative pad: no child.
#[test]
fn passed_frame_object_needs_slots_in_order() {
    let cases: &[(&str, &str, &str, &[(&str, &str)])] = &[
        (r#"m2c_passed_frame_object_scalars_members"#, r#"jal g"#, r#"void f(void) {
    M2C_UNK sp10;
    u8 sp14;
    s32 sp18;
    Vec sp20;

    sp14 = 1;
    sp18 = 2;
    g(&sp10, &sp20);
}
"#, &[(r#"    u8 sp14;
    s32 sp18;
    Vec sp20;"#, r#"    u8 sp14;
    s32 sp18;
    Vec sp1A;"#), (r#"    Vec sp20;"#, r#"    Vec sp08;"#)]),
    ];
    for (id, asm, source, changes) in cases {
        assert!(!applied(id, source, asm).is_empty(), "{id} no longer offers");
        for (from, to) in changes.iter() {
            let (source, asm) = if source.contains(from) { (source.replacen(from, to, 1), asm.to_string()) } else { (source.to_string(), asm.replacen(from, to, 1)) };
            assert!(applied(id, &source, &asm).is_empty(), "{id} still offers after {from} -> {to}");
        }
    }
}

/// Operands whose brackets do not close, a declaration staged away, an arm that opens with a declaration, a label written twice, a negative pad: no child.
#[test]
fn rewrites_that_did_not_compile_decline() {
    let cases: &[(&str, &str, &str, &[(&str, &str)])] = &[
        (r#"ido_float_sub_mul_stage"#, r#"sub.s $f0, $f2, $f4
mul.s $f6, $f0, $f8"#, r#"void f(f32 *p, f32 a, f32 b) {
    p[0] = (a - b) * 2.0f;
}
"#, &[(r#"p[0] = (a - b) * 2.0f;"#, r#"x = (s32) -((a - b) * 3) >> 4;"#), (r#"p[0] = (a - b) * 2.0f;"#, r#"f32 d = (a - b) * 2.0f;"#), (r#"p[0] = (a - b) * 2.0f;"#, r#"p[0] += (a - b) * 2.0f;"#)]),
        (r#"local_stepped_in_place"#, r#"subu $v0, $a0, $a1
sra $v0, $v0, 4"#, r#"void f(u32 a, u32 b) {
    s32 n;

    n = (a - b) >> 4;
    g(n);
}
"#, &[(r#"n = (a - b) >> 4;"#, r#"n = (u32) (a - b) >> 4;"#)]),
        (r#"else_if_pair_as_else_switch"#, r#""#, r#"void f(s32 x) {
    if (x == 9) {
        g(0);
    } else if (x == 1) {
        g(1);
    } else if (x == 2) {
        g(2);
    }
}
"#, &[(r#"g(1);"#, r#"s16 h;
        h = 1;
        g(h);"#)]),
        (r#"share_early_return_const_goto"#, r#"beqz $v0, .L1"#, r#"s32 f(s32 a, s32 b) {
    if (a) {
        return 1;
    }
    if (b) {
        return 1;
    }
    return 0;
}
"#, &[(r#"    return 0;"#, r#"ret1:
    return 0;"#)]),
        (r#"two_globals_as_members_at_target_base"#, r#"lui $v0, %hi(D_80000100)
addiu $v0, $v0, %lo(D_80000100)
sh $t0, 0x4($v0)
sh $t1, 0x8($v0)"#, r#"extern s16 D_80000104;
extern s16 D_80000108;
void f(void) {
    D_80000104 = 1;
    D_80000108 = 2;
}
"#, &[(r#"extern s16 D_80000104;"#, r#"extern s32 D_80000104;"#)]),
    ];
    for (id, asm, source, changes) in cases {
        assert!(!applied(id, source, asm).is_empty(), "{id} no longer offers");
        for (from, to) in changes.iter() {
            let (source, asm) = if source.contains(from) { (source.replacen(from, to, 1), asm.to_string()) } else { (source.to_string(), asm.replacen(from, to, 1)) };
            assert!(applied(id, &source, &asm).is_empty(), "{id} still offers after {from} -> {to}");
        }
    }
}

/// A loop counter written through, or a base set again before its member's address is used: no child.
#[test]
fn rewrites_that_overwrote_a_counter_or_moved_an_address_decline() {
    let cases: &[(&str, &str, &str, &[(&str, &str)])] = &[
        (r#"parameter_table_lookup_in_place"#, r#""#, r#"void f(u8 *o, s32 arg1, s32 arg2) {
    o[4] = D_800[arg1 * 16 + arg2];
}
"#, &[(r#"o[4] = D_800[arg1 * 16 + arg2];"#, r#"o[arg1] = D_800[arg1 + 1];"#), (r#"arg1 * 16 + arg2];"#, r#"arg1 * 16 + arg2];
    g(arg1);"#)]),
        (r#"member_address_argument_local_before_if"#, r#"addiu $a2, $s1, 4
bnez $v0, .L1"#, r#"void f(P *p) {
    Emitter *e;

    if (p->age > 20) {
        g();
    }
    add(&p->pos, &e->vel);
}
"#, &[(r#"        g();"#, r#"        e = p->emitter;
        g();"#), (r#"    add("#, r#"    e = p->emitter;
    add("#)]),
    ];
    for (id, asm, source, changes) in cases {
        assert!(!applied(id, source, asm).is_empty(), "{id} no longer offers");
        for (from, to) in changes.iter() {
            let (source, asm) = if source.contains(from) { (source.replacen(from, to, 1), asm.to_string()) } else { (source.to_string(), asm.replacen(from, to, 1)) };
            assert!(applied(id, &source, &asm).is_empty(), "{id} still offers after {from} -> {to}");
        }
    }
}

/// A large invented function and listing: `blocks` runs of a sum, a call, a guarded store and a loop (10 lines each), and
/// the branches, calls and labels of their target.
fn large(blocks: usize) -> (String, String) {
    let mut source = String::from("void f(s32 *arg0, s32 arg1) {\n    s32 temp_v0;\n    s32 var_s0;\n    s32 *var_s1;\n\n");
    let mut asm = String::from("glabel f\n");
    for k in 0..blocks {
        source += &format!("    temp_v0 = D_80{k:06X} + arg1;\n    call_{k}(temp_v0, arg0, 0x{k:X});\n    if (temp_v0 != 0) {{\n        M2C_FIELD(arg0, s32 *, 0x{:X}) = temp_v0;\n    }}\n    for (var_s0 = 0; var_s0 < 4; var_s0++) {{\n        var_s1[var_s0] = temp_v0;\n    }}\n", k * 4);
        asm += &format!("lui $t0, %hi(D_80{k:06X})\nlw $t0, %lo(D_80{k:06X})($t0)\nbeqz $t0, .L{k}\nmove $a1, $s0\njal call_{k}\naddiu $a0, $t0, {k}\n.L{k}:\nsw $t0, {}($s0)\n", k * 4);
    }
    source += "}\n";
    asm += "jr $ra\nnop\nendlabel f\n";
    (source, asm)
}

#[test]
fn a_rule_that_spends_its_budget_makes_no_child() {
    // the pattern scans to the end from each of a thousand starts: tens of millions of steps, past the search's budget
    let rule = r#"{"schema": 1, "id": "scans", "families": ["scans"],
      "sites": [{"match": "^(?P<lead>[ \\t]*)temp_v0 = D_8000018F \\+ arg1;", "where": [{"body_before": {"lacks": "temp_v0[\\s\\S]*?\\bnever\\b"}}], "replace": "{lead}temp_v0 = arg1;"}],
      "children": {"all": "scans"}}"#;
    let rule = rf::parse_rule(rule, "scans.json").unwrap();
    let (source, asm) = large(400);
    // (the word the guard looks for stands somewhere, as part of a longer one: a text a pattern needs and the source lacks
    // is not searched for at all)
    let source = source.replacen("    temp_v0 = D_8000018F", "    nevers = 0;\n    temp_v0 = D_8000018F", 1);
    let meter = decomprepair_engine::pyre::Meter::start(u64::MAX);
    // the guard asks for the word's absence, and the search for it gave up: "not found" is not "absent", so no child
    assert!(rule.apply(&source, "f", &asm, "").is_empty());
    assert!(meter.gave_up());
}

#[test]
fn no_shipped_rule_runs_long_on_a_large_function() {
    // Steps, not seconds, so the answer is the same on every machine: about 70 million a second. A rule over this is one
    // that costs seconds on each large function it is run on; give its patterns an anchor, or stop them rescanning.
    // 800 lines: longer than 99 in 100 of the sources rules are run on.
    const MOST: u64 = 50_000_000;
    // Rules whose patterns rescan the rest of the file from every line: they give up on this source. Do not add to this list;
    // fix the pattern of a new one.
    const RESCANS: &[&str] = &[
        "aggregate_pair_hoist_to_function_scope",
        "arm_call_stack_argument_share",
        "byte_triple_grid_cell_records",
        "converted_call_argument_local",
        "element_member_argument_pointer",
        "end_pointer_cursor_indexed_for",
        "float_repeated_set_reuses_first_local",
        "global_cursor_set_first",
        "ido_void_tail_guard_return",
        "literal_pointer_local_first",
        "m2c_call_result_cursor_two_arm_packet",
        "m2c_frame_table_cursors_counted_for",
        "m2c_if_ne_const_tail_to_early_return",
        "m2c_later_for_counter_takes_earlier_name",
        "m2c_next_index_copies_goto_latch_for_continue",
        "m2c_packet_run_second_param_cursor",
        "pack_channels_shared_locals",
        "packet_conversion_entry_u16_locals",
        "search_break_tail_return",
        "search_ladder_return_for",
        "switch_equal_returns_break_other_default",
        "thumb_scaled_halfword_parameter_u16",
        "unindented_trailing_calls_strip",
    ];
    let (source, asm) = large(100);
    let mut over = vec![];
    for rule in rf::load_files(&rf::bundled()).rules.iter() {
        let id = &rule.id;
        let meter = decomprepair_engine::pyre::Meter::start(u64::MAX);
        rule.apply(&source, "f", &asm, "");
        if meter.steps() > MOST || meter.gave_up() && !RESCANS.contains(&id.as_str()) {
            over.push(format!("{id}: {} steps, gave up: {}", meter.steps(), meter.gave_up()));
        }
    }
    assert!(over.is_empty(), "{over:#?}");
}

#[test]
fn a_volatile_variable_is_not_read_as_a_plain_one() {
    let source = "void f(void)\n{\n    volatile u32 r;\n    u32 s;\n\n    r = r + 1;\n    s = s + 1;\n}\n";
    for guard in [r#"{"declared_as": {"group": "v", "type": "u32"}}"#, r#"{"not_volatile": "v"}"#] {
        let rule = rule_with(|m| {
            set(m, "sites", &site_with(&format!(r#"{{"where": [{guard}]}}"#)).to_string_pretty(2));
        });
        let rule = rf::parse_rule(&rule.to_string_pretty(2), "plus_one.json").unwrap();
        let got = rule.apply(source, "f", "", "");
        assert!(got[0].1.contains("r = r + 1;") && got[0].1.contains("s++;"), "{}", got[0].1);
    }
}

#[test]
fn a_nearest_match_is_stale_once_a_value_it_read_is_set_again() {
    let rule = r#"{"schema": 1, "id": "near", "families": ["near"],
      "sites": [{"match": "^(?P<lead>[ \\t]*)use\\((?P<b>\\w+)\\);", "nearest": "^[ \\t]*(?P<o>\\w+) = {b} \\+ (?P<k>\\d+);", "replace": "{lead}take({b}, {k});"}],
      "children": {"all": "near"}}"#;
    let rule = rf::parse_rule(rule, "near.json").unwrap();
    let kept = "void f(s32 a)\n{\n    s32 o;\n\n    o = a + 4;\n    use(a);\n}\n";
    assert!(rule.apply(kept, "f", "", "")[0].1.contains("take(a, 4);"));
    assert!(rule.apply(&kept.replace("    use(a);", "    a = g();\n    use(a);"), "f", "", "").is_empty());
    // a match that only declares the name, or sets it, still holds after it is stepped
    for set_by in ["s32 *p;", "p = D;"] {
        let rule = r#"{"schema": 1, "id": "near", "families": ["near"],
          "sites": [{"match": "^(?P<lead>[ \\t]*)use\\((?P<p>\\w+)\\);", "nearest": "^[ \\t]*(?:s32 \\*{p};|{p} = D;)", "replace": "{lead}take({p});"}],
          "children": {"all": "near"}}"#;
        let rule = rf::parse_rule(rule, "near.json").unwrap();
        let source = format!("void f(void)\n{{\n    {set_by}\n    p++;\n    p = q;\n    use(p);\n}}\n");
        assert!(!rule.apply(&source, "f", "", "").is_empty(), "{set_by}");
    }
}

/// The shipped rules this budget and these guards came with: each still offers its own shape, and declines where named.
#[test]
fn rules_that_scanned_long_or_read_volatile_twice() {
    let call = "void f(s32 a) {\n    g(a);\n}\n";
    assert!(applied("call_no_argument_registers_set", call, "jal h\nnop\njal g\nnop\n")[0].1.contains("g();"));
    // a register set for the call, or left by anything but an earlier call, may be its argument
    for asm in ["jal h\nnop\njal g\nmove $a0, $s0\n", "jal h\nnop\nmove $a0, $s0\njal g\nnop\n", "beqz $t0, .L1\nmove $a0, $s0\njal g\nnop\n", "beqz $t0, .L1\nnop\njal g\nnop\n"] {
        assert!(applied("call_no_argument_registers_set", call, asm).is_empty(), "{asm}");
    }

    let ring = "void f(s32 c) {\n    s32 r;\n\n    buf[r] = c;\n    r = (r + 1) & 0xFFF;\n}\n";
    assert!(applied("postinc_store_mask_line_join", ring, "andi $t0, $t0, 0xFFF\n")[0].1.contains("buf[r++] = c; r &= 0xFFF;"));
    assert!(applied("postinc_store_mask_line_join", &ring.replace("s32 r;", "volatile s32 r;"), "andi $t0, $t0, 0xFFF\n").is_empty());

    let two = "void f(s32 a) {\n    if (a) {\n        g();\n    }\n    if (a > 1) {\n        h();\n    }\n    k();\n}\n";
    let got = applied("thumb_guard_condition_fences", two, "");
    assert!(!got.is_empty() && got.iter().all(|child| child.1.matches("guard_skip:").count() == 1), "{got:?}");
    assert!(applied("thumb_guard_condition_fences", &got[0].1, "").is_empty());
}

/// The listing's argument register is set for this call: a rule that takes
/// the argument away would write a call that passes less than the target may, however its own guard reads the listing.
#[test]
fn no_rule_takes_from_a_call_an_argument_the_target_may_pass() {
    let drop = r#"{"schema": 1, "id": "drop_second", "families": ["drop_second"],
      "sites": [{"match": "g\\(1, 2\\);", "replace": "g(1);"}], "children": {"all": "drop_second"}}"#;
    let rule = rf::parse_rule(drop, "drop_second.json").unwrap();
    let two = "void f(void) {\n    g(1, 2);\n}\n";
    assert!(rule.apply(two, "f", "jal h\nnop\naddiu $a1, $zero, 2\njal g\naddiu $a0, $zero, 1\n", "").is_empty());
    assert_eq!(rule.apply(two, "f", "jal h\nnop\njal g\naddiu $a0, $zero, 1\n", "").len(), 1);
}

/// Correct rewrites #8647 to #8656 had narrowed away: a local index, a count stepped from its own element, a count of a
/// loop with a divisor and a brace on its own line, and a difference scaled before it is scaled again.
#[test]
fn rewrites_the_narrowed_guards_gave_back() {
    let call = "void f(s32 n) {\n    s32 g;\n\n    g = n;\n    put(&v[g++]);\n}\n";
    assert!(applied("address_of_postinc_subscript_split", call, "jal put\nnop\n")[0].1.contains("put(&v[g]);\n    g++;"));
    assert!(applied("address_of_postinc_subscript_split", call, "jal put\nnop\nlw $v0, %lo(g)($at)\n").is_empty());

    let walk = "void f(s32 i) {\n    Node *p;\n\n    do {\n        p = &t[i];\n        use(p->a);\n        i = p->next;\n    } while (i != 0xFF);\n}\n";
    let name = "loop_element_pointer_of_pointer_table_as_elements";
    assert!(applied(name, walk, "")[0].1.contains("i = t[i].next;"));
    assert!(applied(name, &walk.replace("i = p->next;", "i++;\n        use(p->a);"), "").is_empty());

    let count = "void f(s32 m) {\n    s32 rows;\n    s32 j;\n\n    rows = (m + 2) / 2048;\n    for (j = 0; j < rows; j++)\n    {\n        t[j] = 0;\n    }\n}\n";
    let bound = "loop_bound_local_back_into_the_test";
    assert!(applied(bound, count, "slt $v0, $s0, $v0\n").iter().all(|child| child.1.contains("j < (m + 2) / 2048;")));
    assert!(applied(bound, &count.replace("t[j] = 0;", "m = 0;"), "slt $v0, $s0, $v0\n").is_empty());

    let scaled = "void f(f32 a, f32 k) {\n    x = k * ((1.0f - a) * 31.0f);\n}\n";
    assert!(applied("ido_float_sub_mul_stage", scaled, "sub.s $f0, $f2, $f4\nmul.s $f6, $f0, $f8\n")[0].1.contains("{ f32 __sub = (1.0f - a) * 31.0f; x = k * __sub; }"));
    let frame = "void f(void) {\n    f32 spD0;\n    s32 spC0;\n    M2C_UNK sp9C;\n    s32 i;\n\n    g(&spD0, &spC0, &sp9C);\n    i = 0;\n    do {\n        i++;\n    } while (i < 3);\n}\n";
    let slots = applied("m2c_address_only_frame_slots_counter_between", frame, "addiu $sp, $sp, -0x110\n");
    assert!(slots[0].1.contains("f32 spD0[(0x110 - 0xD0) / 4];") && slots[0].1.contains("sp9C[(0xC0 - 0x9C) / 4];"), "{slots:?}");
}

/// A signature's span ends before its `)`, so a lookahead for `,` or `)` never saw the last parameter: the pointer came
/// back as a second local of the parameter's own name, which no compiler takes.
#[test]
fn the_last_parameter_of_a_signature_is_renamed_too() {
    let laundered = "void f(u16 n) {\n    void *arg0;\n    s32 t;\n\n    arg0 = (void *)(u16)n;\n    t = *(s32 *)arg0;\n    n = (u16)(t + 1);\n    g(n);\n}\n";
    assert!(applied("laundered_pointer_parameter", laundered, "")[0].1.starts_with("void f(void *arg0) {"));
}

#[test]
fn a_frame_word_is_read_off_the_matrix_that_was_retyped() {
    // two arrays by address: only words of the one retyped may be read off it
    let two = "void f(f32 *out) {\n    f32 sp20;\n    s32 sp24;\n    f32 sp10;\n    s32 sp40;\n\n    h(&sp20);\n    out[0] = sp24;\n    g(&sp10);\n    out[1] = sp40;\n}\n";
    let got = applied("m2c_frame_matrix_words_read_last", two, "");
    assert!(got.iter().all(|child| !child.1.contains("sp20[")), "{got:?}");
    let one = "void f(f32 *out) {\n    s32 sp50;\n    f32 sp20;\n\n    h(&sp20);\n    out[0] = sp50;\n}\n";
    assert!(applied("m2c_frame_matrix_words_read_last", one, "")[0].1.contains("out[0] = sp20[12];"));
}

/// A record declared over a local something else assigns a word to does not compile.
#[test]
fn a_block_copy_local_assigned_elsewhere_is_left_alone() {
    let copy = "void f(void) {\n    M2C_UNK sp10;\n\n    var_a1 = &sp10;\n    var_a0 = &D_800;\n    do {\n        M2C_FIELD(var_a1, s32 *, 0) = (s32) M2C_FIELD(var_a0, s32 *, 0);\n        M2C_FIELD(var_a1, s32 *, 4) = (s32) M2C_FIELD(var_a0, s32 *, 4);\n        M2C_FIELD(var_a1, s32 *, 8) = (s32) M2C_FIELD(var_a0, s32 *, 8);\n        M2C_FIELD(var_a1, s32 *, 0xC) = (s32) M2C_FIELD(var_a0, s32 *, 0xC);\n        var_a0 += 0x10;\n        var_a1 += 0x10;\n    } while (var_a0 != (&D_800 + 0x40));\n    g(&sp10);\n}\n";
    let asm = "addiu $t0, $a0, 0x40\naddiu $a0, $a0, 0x10\nbne $a0, $t0, .L1\n";
    let name = "m2c_block_move_staged_word_struct_copy";
    assert!(applied(name, copy, asm)[0].1.contains("sp10 = *(struct sp10_block *)"));
    assert!(applied(name, &copy.replace("g(&sp10);", "sp10 = h();"), asm).is_empty());
}

#[test]
fn a_float_parameter_the_body_reads_is_not_dropped() {
    let name = "thumb_stray_float_param_alias_rhs_load_first";
    let unread = "void f(void *p, f32 unused_parameter) {\n    g(p);\n}\n";
    assert!(applied(name, unread, "")[0].1.starts_with("void f(void *p) {"));
    assert!(applied(name, &unread.replace("g(p);", "g(unused_parameter);"), "").is_empty());
}

/// The lines between the earlier read and the call were eight optional groups in a row, 256 ways to fail at every start;
/// nested, each count is tried once and the reach is the same.
#[test]
fn the_dead_read_before_a_call_reaches_over_eight_lines_and_no_more() {
    let name = "call_slot_dead_global_read";
    let between = |lines: usize| format!("extern s32 gTime;\nvoid f(s32 *p) {{\n    p[0] = gTime;\n{}    g(p);\n}}\n", "    p[1] += 1;\n".repeat(lines));
    let asm = "lui $at, %hi(gTime)\njal g\nlw $v0, %lo(gTime)($at)\n";
    for lines in [0, 8] {
        assert!(applied(name, &between(lines), asm)[0].1.contains("    gTime;\n    g(p);"), "{lines} lines");
    }
    assert!(applied(name, &between(10), asm).iter().all(|child| !child.1.contains("    gTime;\n")));
}

/// A borrowed local's address is looked for once a source and not for every site.
#[test]
fn a_local_whose_address_is_taken_is_not_borrowed() {
    let name = "ido_global_load_argument_spare_local";
    let call = |first: &str| format!("extern s32 gB;\nvoid f(void) {{\n    s32 spare;\n\n    {first};\n    g(0, &gA, *(s32 *) gB);\n    g(0, &gA, *(s32 *) gB);\n}}\n");
    let asm = "lui $a2, %hi(gB)\nlui $a1, %hi(gA)\nlw $a2, %lo(gB)($a2)\naddiu $a1, $a1, %lo(gA)\njal g\n";
    assert!(applied(name, &call("h()"), asm)[0].1.contains("spare = *(s32 *) gB;"));
    assert!(applied(name, &call("h(&spare)"), asm).is_empty());
}

/// Forward, the counter ends at the bound and not at -1, so a counter read after the loop keeps its direction.
#[test]
fn a_countdown_whose_counter_is_read_again_is_not_turned_round() {
    let name = "reverse_countdown_for_to_forward_for";
    let filled = |after: &str| format!("void f(s32 *p) {{\n    s32 i;\n\n    for (i = 3; i >= 0; i--) {{\n        p[i] = 0;\n    }}\n{after}}}\n");
    let asm = "bgez $v0, .L1\n";
    assert!(applied(name, &filled(""), asm)[0].1.contains("for (i = 0; i < 4; i++)"));
    assert!(applied(name, &filled("    g(i);\n"), asm).is_empty());
}

/// The collapsed loop no longer sets the count copy or the end pointer, so neither may be read elsewhere.
#[test]
fn a_cursor_loop_whose_end_pointer_is_read_after_it_is_left_alone() {
    let name = "split_end_cursor_continue_loop";
    let walk = |after: &str| format!("void f(void) {{\n    s32 n;\n    u8 *p;\n    u8 *end;\n\n    n = gCount;\n    if (n > 0) {{\n        p = gTable;\n        do {{\n            if (p[0] == 0) {{\n                end = (n * 4) + gTable;\n            }} else {{\n                g(p);\n                end = (gCount * 4) + gTable;\n            }}\n            p += 4;\n        }} while ((u32) p < (u32) end);\n    }}\n{after}}}\n");
    assert!(applied(name, &walk(""), "")[0].1.contains("continue;"));
    assert!(applied(name, &walk("    h(end);\n"), "").is_empty());
}

/// A second `goto` to the label, after the braced block or before it, is not the block's own repeat: dropping it (or the
/// label it names) would leave another program, so the label stays.
#[test]
fn a_label_reached_from_outside_its_block_is_not_made_a_loop() {
    let name = "scanned_byte_local_word_in_endless_loop";
    let source = |before: &str, after: &str| format!("void f(u8 *s) {{\n    u8 c;\n\n    for (c = *s; c != 0 && c != '%';) {{\n        c = *++s;\n    }}\n{before}loop:\n    {{\n        g(s);\n        goto loop;\n    }}\n{after}}}\n");
    let other = "    if (h()) {\n        goto loop;\n    }\n";
    let asm = "lbu $v0, 0($a0)\n";
    let alone = applied(name, &source("", ""), asm);
    assert!(alone[0].1.contains("while (1) {\n        g(s);\n    }"), "{alone:?}");
    for (before, after) in [("", other), (other, "")] {
        for child in applied(name, &source(before, after), asm) {
            assert!(!child.1.contains("while (1)") && child.1.matches("goto loop;").count() == 2, "{}", child.1);
        }
    }
}

/// `declared_as` reads `volatile`: a rule about a `volatile` array takes one, since each element is still read once.
#[test]
fn the_trailing_arguments_of_a_volatile_array_are_staged() {
    let source = "extern volatile u16 gQueue[];\nvoid f(s32 i) {\n    g(gQueue[i] & 0xF, gQueue[i + 1]);\n}\n";
    let asm = "lhu $a1, 0x2($v0)\nlhu $a0, 0x0($v0)\njal g\n";
    let got = applied("volatile_element_trailing_args_staged", source, asm);
    assert!(got.iter().any(|c| c.1.contains("s32 arg_1 = gQueue[i + 1];")), "{got:?}");
}

#[path = "cases/preprocessing_context.rs"]
mod preprocessing_context;

/// Unwrapping `if (c) {} else {..}` drops `c`: not where the target has a branch for each condition the body states.
#[test]
fn an_empty_then_arm_is_not_unwrapped_where_each_condition_has_its_branch() {
    let source = "void f(s32 a) {\n    if (a != 0) {\n\n    } else {\n        g();\n    }\n}\n";
    let got = |asm: &str| applied("empty_then_else_unwrap", source, asm).len();
    assert_eq!(got("jal g\nnop\njr $ra\nnop\n"), 1);
    // the target tests it (also as a branch-likely), or there is no listing to say it does not
    assert_eq!(got("bnez $a0, .L1\nnop\njal g\nnop\n.L1:\njr $ra\nnop\n"), 0);
    assert_eq!(got("bnel $a0, $zero, .L1\nnop\njal g\nnop\n"), 0);
    assert_eq!(got(""), 0);
    // `b` is no test, and a division's trap branch is no condition of the function
    assert_eq!(got("b .L1\nnop\nbeq $zero, $zero, .L1\nnop\nbnez $a1, .L2\nnop\nbreak 7\njr $ra\n"), 1);
}
