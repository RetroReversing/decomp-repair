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
