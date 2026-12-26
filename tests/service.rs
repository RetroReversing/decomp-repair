//! The service layer (src/service.rs, and the C entry points over it) against the recorded Python proposals: one request equals the
//! Python's `propose`, `seen` leaves out what the caller already tried, a batch equals the same requests one by one, and a request
//! survives a caller whose own thread has a tiny stack.
use decomprepair_core::ffi::{decomprepair_free, decomprepair_propose_json, decomprepair_propose_many_json};
use decomprepair_core::value::Value;

fn cases() -> Vec<Value> {
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden/propose");
    let mut files: Vec<_> = std::fs::read_dir(folder).unwrap().map(|e| e.unwrap().path()).filter(|p| p.extension().map_or(false, |x| x == "json")).collect();
    files.sort();
    files.iter().map(|f| Value::from_json(&std::fs::read_to_string(f).unwrap()).unwrap()).collect()
}

/// The service request for a recorded case (the case's own inputs; `flags` may be null).
fn request(case: &Value, tag: usize) -> Value {
    let mut fields = vec![("tag".to_string(), Value::Int(tag as i64))];
    for key in ["source", "header", "arch", "asm", "flags"] {
        if let Some(value) = case.get(key).filter(|v| !matches!(v, Value::Null)) {
            fields.push((key.to_string(), value.clone()));
        }
    }
    fields.push(("name".into(), case.get("function").unwrap().clone()));
    Value::Map(fields)
}

fn call_one(request: &Value) -> Value {
    let text = request.to_json(None);
    let mut len = 0usize;
    let ptr = unsafe { decomprepair_propose_json(text.as_ptr(), text.len(), &mut len) };
    assert!(!ptr.is_null());
    let answer = String::from_utf8(unsafe { std::slice::from_raw_parts(ptr, len) }.to_vec()).unwrap();
    unsafe { decomprepair_free(ptr, len) };
    Value::from_json(&answer).unwrap_or_else(|| panic!("not JSON: {answer}"))
}

fn call_many(requests: &[Value], threads: usize) -> Vec<Value> {
    let text = Value::List(requests.to_vec()).to_json(None);
    let mut len = 0usize;
    let ptr = unsafe { decomprepair_propose_many_json(text.as_ptr(), text.len(), threads, &mut len) };
    assert!(!ptr.is_null());
    let answer = String::from_utf8(unsafe { std::slice::from_raw_parts(ptr, len) }.to_vec()).unwrap();
    unsafe { decomprepair_free(ptr, len) };
    match Value::from_json(&answer) {
        Some(Value::List(items)) => items,
        _ => panic!("not a JSON array: {answer}"),
    }
}

/// (family, module, source) of each proposal, in order.
fn triples(items: &Value) -> Vec<(String, String, String)> {
    items
        .items()
        .unwrap()
        .iter()
        .map(|p| {
            let s = |k: &str| p.get(k).and_then(Value::as_str).unwrap().to_string();
            (s("family"), s("module"), s("source"))
        })
        .collect()
}

fn ids(answer: &Value) -> Vec<String> {
    answer.get("proposals").unwrap().items().unwrap().iter().map(|p| p.get("id").and_then(Value::as_str).unwrap().to_string()).collect()
}

#[test]
fn a_request_returns_the_proposals_the_python_returned() {
    let all = cases();
    assert!(all.len() >= 20);
    let mut proposals = 0;
    for (i, case) in all.iter().enumerate() {
        let answer = call_one(&request(case, i));
        assert_eq!(answer.get("tag").and_then(Value::as_int), Some(i as i64), "the tag comes back");
        assert!(answer.get("error").is_none(), "case {i}: {:?}", answer.get("error"));
        let got = triples(answer.get("proposals").unwrap());
        let want = triples(case.get("expected").unwrap());
        assert_eq!(got, want, "case {i} ({})", case.get("origin").and_then(Value::as_str).unwrap_or("?"));
        proposals += got.len();
    }
    assert!(proposals >= 100, "{proposals} proposals compared");
}

#[test]
fn seen_ids_leave_out_what_the_caller_already_tried() {
    let case = cases().into_iter().find(|c| c.get("expected").unwrap().items().unwrap().len() >= 3).expect("a case with several proposals");
    let mut first_request = request(&case, 0);
    let first = call_one(&first_request);
    let all = ids(&first);
    assert!(all.len() >= 3);
    assert_eq!(all.iter().collect::<std::collections::HashSet<_>>().len(), all.len(), "ids are distinct");
    // ids are stable: asking again gives the same ones
    assert_eq!(ids(&call_one(&first_request)), all);
    // tried the first two: only the rest come back, in order
    if let Value::Map(fields) = &mut first_request {
        fields.push(("seen".into(), Value::strs(&all[..2])));
    }
    assert_eq!(ids(&call_one(&first_request)), all[2..].to_vec());
    // tried them all: nothing is left
    if let Value::Map(fields) = &mut first_request {
        fields.retain(|(k, _)| k != "seen");
        fields.push(("seen".into(), Value::strs(&all)));
    }
    assert!(ids(&call_one(&first_request)).is_empty());
}

#[test]
fn a_batch_equals_the_same_requests_one_by_one() {
    let requests: Vec<Value> = cases().iter().enumerate().map(|(i, c)| request(c, i)).collect();
    let one_by_one: Vec<Value> = requests.iter().map(call_one).collect();
    for threads in [1, 4, 0] {
        let batch = call_many(&requests, threads);
        assert_eq!(batch.len(), requests.len());
        for (i, (b, o)) in batch.iter().zip(&one_by_one).enumerate() {
            assert_eq!(b.get("tag"), o.get("tag"), "threads={threads} case {i}: answers stay in request order");
            assert_eq!(triples(b.get("proposals").unwrap()), triples(o.get("proposals").unwrap()), "threads={threads} case {i}");
        }
    }
}

#[test]
fn bad_requests_get_an_error_answer_not_a_crash() {
    let mut len = 0usize;
    let text = "{\"name\": \"f\"}";
    let ptr = unsafe { decomprepair_propose_json(text.as_ptr(), text.len(), &mut len) };
    let answer = String::from_utf8(unsafe { std::slice::from_raw_parts(ptr, len) }.to_vec()).unwrap();
    unsafe { decomprepair_free(ptr, len) };
    assert!(answer.contains("error") && answer.contains("source"), "{answer}");
    let many = call_many(&[Value::from_json("{\"tag\": 7}").unwrap(), request(&cases()[0], 8)], 2);
    assert!(many[0].get("error").is_some() && many[0].get("tag").and_then(Value::as_int) == Some(7));
    assert!(many[1].get("error").is_none(), "one bad request does not stop the others");
}

#[test]
fn a_caller_on_a_tiny_stack_is_safe() {
    // a deeply nested function, asked from a thread that has only 128 KB of stack: the request runs on the library's own big stack
    let depth = 1500;
    let source = format!("void f(void) {{\n    {}g();{}\n}}\n", "if (a) {".repeat(depth), "}".repeat(depth));
    let case = Value::Map(vec![("source".into(), Value::str(source)), ("name".into(), Value::str("f"))]);
    let handle = std::thread::Builder::new().stack_size(128 * 1024).spawn(move || call_one(&case)).unwrap();
    let answer = handle.join().expect("no stack overflow");
    assert!(answer.get("error").is_none(), "{:?}", answer.get("error"));
    assert!(answer.get("proposals").is_some());
}

// ------------------------------------------------------------------------------------------------ registry.run over the C ABI

use decomprepair_core::ffi::{decomprepair_run_json, decomprepair_run_many_json};

fn run_requests() -> Vec<(Value, Value)> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden/run.json");
    let Some(Value::List(cases)) = Value::from_json(&std::fs::read_to_string(path).unwrap()) else { panic!("run.json") };
    cases
        .into_iter()
        .enumerate()
        .map(|(i, case)| {
            let mut context = vec![("name".to_string(), case.get("function").unwrap().clone())];
            for key in ["source", "header", "arch", "asm", "flags"] {
                if let Some(value) = case.get(key) {
                    context.push((key.to_string(), value.clone()));
                }
            }
            let request = Value::Map(vec![("module".into(), case.get("module").unwrap().clone()), ("tag".into(), Value::Int(i as i64)), ("context".into(), Value::Map(context))]);
            (request, case.get("expected").unwrap().clone())
        })
        .collect()
}

fn children(answer: &Value) -> Vec<(String, String)> {
    answer.get("children").unwrap_or_else(|| panic!("no children: {}", answer.to_json(None))).items().unwrap().iter().map(|c| (c.get("family").and_then(Value::as_str).unwrap().to_string(), c.get("source").and_then(Value::as_str).unwrap().to_string())).collect()
}

fn pairs_of(expected: &Value) -> Vec<(String, String)> {
    expected.items().unwrap().iter().map(|c| (c.get("family").and_then(Value::as_str).unwrap().to_string(), c.get("source").and_then(Value::as_str).unwrap().to_string())).collect()
}

fn run_one_call(request: &Value) -> Value {
    let text = request.to_json(None);
    let mut len = 0usize;
    let ptr = unsafe { decomprepair_run_json(text.as_ptr(), text.len(), &mut len) };
    assert!(!ptr.is_null());
    let answer = String::from_utf8(unsafe { std::slice::from_raw_parts(ptr, len) }.to_vec()).unwrap();
    unsafe { decomprepair_free(ptr, len) };
    Value::from_json(&answer).unwrap()
}

#[test]
fn run_json_gives_the_children_the_pythons_registry_run_recorded() {
    let cases = run_requests();
    assert!(cases.len() >= 60);
    let (mut compared, mut handed_back) = (0, 0);
    for (i, (request, expected)) in cases.iter().enumerate() {
        let answer = run_one_call(request);
        assert_eq!(answer.get("tag").and_then(Value::as_int), Some(i as i64));
        if answer.get("kind").and_then(Value::as_str) == Some("handed_back") {
            handed_back += 1; // a case the library declines: the caller keeps its own answer
            continue;
        }
        assert_eq!(children(&answer), pairs_of(expected), "case {i} ({})", request.get("module").and_then(Value::as_str).unwrap());
        compared += 1;
    }
    assert!(compared >= 55, "{compared} compared, {handed_back} handed back");
}

#[test]
fn run_many_json_equals_one_by_one_and_keeps_the_order() {
    let cases = run_requests();
    let requests: Vec<Value> = cases.iter().map(|(r, _)| r.clone()).collect();
    let text = Value::List(requests.clone()).to_json(None);
    for threads in [1usize, 4, 0] {
        let mut len = 0usize;
        let ptr = unsafe { decomprepair_run_many_json(text.as_ptr(), text.len(), threads, &mut len) };
        assert!(!ptr.is_null());
        let raw = String::from_utf8(unsafe { std::slice::from_raw_parts(ptr, len) }.to_vec()).unwrap();
        unsafe { decomprepair_free(ptr, len) };
        let Some(Value::List(batch)) = Value::from_json(&raw) else { panic!("{raw}") };
        assert_eq!(batch.len(), requests.len());
        for (i, (b, r)) in batch.iter().zip(&requests).enumerate() {
            assert_eq!(b, &run_one_call(r), "threads={threads} case {i}");
        }
    }
}

/// The shared-context form (`{"contexts", "requests"}`, each request naming its context by index) answers exactly as the same
/// requests carrying their own contexts; a missing index is a `request` error for that request alone.
#[test]
fn run_many_json_with_shared_contexts_answers_like_own_contexts() {
    let cases = run_requests();
    let requests: Vec<Value> = cases.iter().map(|(r, _)| r.clone()).collect();
    let mut contexts: Vec<Value> = vec![];
    let mut shared: Vec<Value> = vec![];
    for r in &requests {
        let ctx = r.get("context").cloned().unwrap_or(Value::Map(vec![]));
        let at = match contexts.iter().position(|c| *c == ctx) {
            Some(at) => at,
            None => {
                contexts.push(ctx);
                contexts.len() - 1
            }
        };
        let Value::Map(fields) = r else { panic!() };
        let fields = fields.iter().map(|(k, v)| (k.clone(), if k == "context" { Value::Int(at as i64) } else { v.clone() })).collect();
        shared.push(Value::Map(fields));
    }
    shared.push(Value::from_json(r#"{"module": "clean_rewrite", "context": 999}"#).unwrap());
    let text = Value::Map(vec![("contexts".into(), Value::List(contexts)), ("requests".into(), Value::List(shared))]).to_json(None);
    for threads in [1usize, 4] {
        let mut len = 0usize;
        let ptr = unsafe { decomprepair_run_many_json(text.as_ptr(), text.len(), threads, &mut len) };
        let raw = String::from_utf8(unsafe { std::slice::from_raw_parts(ptr, len) }.to_vec()).unwrap();
        unsafe { decomprepair_free(ptr, len) };
        let Some(Value::List(batch)) = Value::from_json(&raw) else { panic!("{raw}") };
        assert_eq!(batch.len(), requests.len() + 1);
        for (i, (b, r)) in batch.iter().zip(&requests).enumerate() {
            assert_eq!(b, &run_one_call(r), "threads={threads} case {i}");
        }
        assert_eq!(batch.last().unwrap().get("kind").and_then(Value::as_str), Some("request"));
    }
}

#[test]
fn run_json_names_why_it_did_not_answer() {
    let unknown = run_one_call(&Value::from_json(r#"{"module": "no_such_repair", "context": {"source": "x", "name": "f"}}"#).unwrap());
    assert_eq!(unknown.get("kind").and_then(Value::as_str), Some("unknown"));
    let missing = run_one_call(&Value::from_json(r#"{"module": "clean_rewrite", "context": {"name": "f"}}"#).unwrap());
    assert_eq!(missing.get("kind").and_then(Value::as_str), Some("missing"), "{}", missing.to_json(None));
    let bad = run_one_call(&Value::from_json(r#"{"context": {}}"#).unwrap());
    assert_eq!(bad.get("kind").and_then(Value::as_str), Some("request"));
}

#[test]
fn registry_json_lists_every_declared_repair() {
    let mut len = 0usize;
    let ptr = unsafe { decomprepair_core::ffi::decomprepair_registry_json(&mut len) };
    assert!(!ptr.is_null());
    let raw = String::from_utf8(unsafe { std::slice::from_raw_parts(ptr, len) }.to_vec()).unwrap();
    unsafe { decomprepair_free(ptr, len) };
    let Some(Value::List(all)) = Value::from_json(&raw) else { panic!("not an array") };
    assert_eq!(all.len(), decomprepair_core::registry::declared().len());
    assert!(all.len() >= 1489, "{} repairs", all.len());
    let first = &all[0];
    for key in ["module", "families", "needs", "order", "lanes", "archs", "directives", "sdk", "rule", "rust_only"] {
        assert!(first.get(key).is_some(), "{key}");
    }
}

#[test]
fn dispatch_many_answers_like_dispatch_in_order() {
    use decomprepair_core::service::{dispatch_guarded, dispatch_many};
    // Wire-encoded C (the raw escapes of `(`, `)`, `{`, `}`, `=` and newlines), as a caller's encoder writes it.
    let source = r"u:int f\Pint a\Q\N\B\N    int b\E a + 1;\N    return b;\N\R\N";
    let calls = [
        ("example_lifetime_repairs.variants", format!("{source}\tu:f\tu:")),
        ("no_such_module.variants", format!("{source}\tu:f")),
        ("example_lifetime_repairs.variants", format!("{source}\tu:g\tu:")),
    ];
    let request: Vec<String> = calls.iter().map(|(name, args)| format!("{name}\t{args}")).collect();
    for threads in [1, 3] {
        let mut answer = dispatch_many(&request.join("\n"), threads);
        let mut got = Vec::new();
        while let Some((length, rest)) = answer.split_once('\n') {
            let length: usize = length.parse().unwrap();
            got.push(rest[..length].to_string());
            answer = rest[length..].to_string();
        }
        let expected: Vec<String> = calls.iter().map(|(name, args)| dispatch_guarded(name, args, false).unwrap_or_else(|| "ni".into())).collect();
        assert_eq!(got, expected);
        assert_eq!(got[1], "ni");
    }
    assert_eq!(dispatch_many("", 2), "");
}

/// The `words` of a negative double constant are over 2^63: read as a float they lost their low bits, and `-0.9375` was written
/// as `-0.9375000000000107`.
#[test]
fn a_negative_doubles_bits_stay_exact_through_the_json_calls() {
    let source = "extern f64 D_80001000;\nf64 scaled(f64 x) {\n    return x * D_80001000;\n}\n";
    let asm = "glabel scaled\nlui $at, %hi(D_80001000)\nldc1 $f0, %lo(D_80001000)($at)\nmul.d $f0, $f12, $f0\njr $ra\nnop\n";
    let bits = (-0.9375f64).to_bits();
    let context = format!("{{\"source\": {source:?}, \"name\": \"scaled\", \"header\": \"\", \"arch\": \"mips\", \"asm\": {asm:?}, \"flags\": [], \"words\": {{\"D_80001000\": {bits}}}}}");
    let request = Value::from_json(&format!("{{\"module\": \"double_literal_global\", \"context\": {context}}}")).unwrap();
    assert!(request.to_json(None).contains(&format!(":{bits}")), "{}", request.to_json(None));
    let made = children(&run_one_call(&request));
    assert!(made.iter().any(|(_, s)| s.contains("x * (-0.9375)")), "{made:?}");
}
