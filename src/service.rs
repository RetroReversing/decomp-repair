//! The library's service layer for a caller that drives a search: ask for every proposal for one function, or for many
//! functions at once on a pool of threads, and say which candidates it has already tried so the next round returns only new ones.
//!
//! The library never compiles or judges. One request returns one pass over the repair families for one function; the loop
//! "compile each candidate, keep the best, ask again on it" belongs to the caller, and `seen` is what makes asking again cheap.
//!
//! A request is a JSON object:
//!   source, name                 the function (required)
//!   header, arch, asm, flags, callees, language, int_bits   what the families may read (as `decomprepair propose`)
//!   only                         limit the pass to these modules
//!   seen                         ids (16 hex digits, as returned in `id`) of candidates already tried: they are left out
//!   timing                       true: also return each family's time
//!   tag                          anything: returned unchanged, to pair answers with requests
//! The answer is `{"tag", "proposals": [{"id", "family", "module", "source"}], "ms", "skipped": [{"module","reason"}]}`, or
//! `{"tag", "error": "..."}`. Every call runs on a thread with a large stack: a deeply nested source cannot overflow the host's.
use crate::propose::{self, Given};
use crate::registry::{self, Context, RunError};
use crate::value::Value;
use std::collections::HashSet;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Mutex, OnceLock};

/// Stack of the threads that run a request (virtual memory, committed only as used).
const STACK_BYTES: usize = 256 * 1024 * 1024;

static DISPATCH_STACK_MB: AtomicUsize = AtomicUsize::new(0);

type Job = Box<dyn FnOnce() + Send + 'static>;

/// Persistent worker threads, each with a large stack. A worker keeps what it has compiled (every thread has its own regex cache),
/// so the second request on it is much cheaper than the first: a thread made for one request would start cold every time.
struct Pool {
    jobs: Mutex<mpsc::Sender<Job>>,
    queue: Arc<Mutex<mpsc::Receiver<Job>>>,
    workers: AtomicUsize,
    /// Requests submitted through `call` and not yet answered: the pool grows to this (up to the cores), so callers on
    /// many threads at once (a Deep Permuter process runs a search per lane) each get a worker instead of queueing
    /// behind one. With one worker, a deep pass on 18 cores ran every lane's generation on a single thread while the
    /// lanes, judges and compilers waited idle.
    calls: AtomicUsize,
}

fn pool() -> &'static Pool {
    static POOL: OnceLock<Pool> = OnceLock::new();
    POOL.get_or_init(|| {
        let (jobs, queue) = mpsc::channel::<Job>();
        Pool { jobs: Mutex::new(jobs), queue: Arc::new(Mutex::new(queue)), workers: AtomicUsize::new(0), calls: AtomicUsize::new(0) }
    })
}

impl Pool {
    /// At least `n` workers exist.
    fn ensure(&self, n: usize) {
        while self.workers.load(Ordering::Acquire) < n {
            let queue = Arc::clone(&self.queue);
            let started = std::thread::Builder::new().stack_size(STACK_BYTES).spawn(move || loop {
                let job = queue.lock().unwrap().recv();
                match job {
                    Ok(job) => {
                        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(job));
                    }
                    Err(_) => break,
                }
            });
            if started.is_err() {
                break;
            }
            self.workers.fetch_add(1, Ordering::AcqRel);
        }
    }

    fn submit(&self, job: Job) -> bool {
        self.ensure(1);
        self.jobs.lock().unwrap().send(job).is_ok()
    }

    /// Run `work` on a worker and wait for its answer (`None` if it panicked or no thread could be made).
    fn call<T: Send + 'static>(&self, work: impl FnOnce() -> T + Send + 'static) -> Option<T> {
        let waiting = self.calls.fetch_add(1, Ordering::AcqRel) + 1;
        self.ensure(waiting.min(cores()));
        let (answer, wait) = mpsc::channel();
        let sent = self.submit(Box::new(move || {
            let _ = answer.send(work());
        }));
        let result = if sent { wait.recv().ok() } else { None };
        self.calls.fetch_sub(1, Ordering::AcqRel);
        result
    }
}

/// Run `work` on one of the library's large-stack workers and wait for its answer (`None` if it panicked): what a caller that holds
/// state between requests (a `search::Searcher`) uses so generation never overflows the caller's own stack.
pub(crate) fn on_worker<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    pool().call(work)
}

fn cores() -> usize {
    std::thread::available_parallelism().map_or(1, |n| n.get())
}

/// With a non-zero `mb`, the C ABI's `dispatch` entry points run on one of the library's large-stack workers (whose stack is
/// `STACK_BYTES`, whatever `mb` says) instead of the caller's own thread, which is a few microseconds faster per call: the default,
/// 0, keeps them on the caller's thread.
pub fn set_dispatch_stack_mb(mb: usize) {
    DISPATCH_STACK_MB.store(mb, Ordering::Relaxed);
}

/// Backtracks one regular-expression match may take under the C ABI's `dispatch` entry points (`pyre::STEP_BUDGET`, 5 million, is the
/// default for the library's own searches). A caller of `dispatch` compares the answer with the Python `re` one, which has no limit:
/// a repair whose pattern backtracked past 5 million steps answered nothing here and something there (a function with a dozen
/// whitespace-only lines made `ternary_argument_repairs`' declaration pattern run 6 million). 500 million is a few seconds at the
/// worst; `DECOMPREPAIR_STEP_BUDGET` overrides it.
pub const DISPATCH_STEP_BUDGET: u64 = 500_000_000;

fn dispatch_budget() -> u64 {
    static BUDGET: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    *BUDGET.get_or_init(|| std::env::var("DECOMPREPAIR_STEP_BUDGET").ok().and_then(|v| v.parse().ok()).unwrap_or(DISPATCH_STEP_BUDGET))
}

/// `modules::dispatch`, answered the way the C ABI does (raw UTF-8 mode, a panic is `None`), on a big stack when asked.
/// `modules::dispatch` after one loosening the Python allowed: a `variants` call whose `flags` is a text (`flags='-O2'`) instead of a
/// list. Python iterates a string, so the repair saw one flag per character; the same list is given here, where the arms read a list
/// and would otherwise decline the call.
pub fn dispatch_coerced(name: &str, parts: &[&str]) -> Option<String> {
    crate::modules::same_values::filter(name, parts, asked(name, parts))
}

fn asked(name: &str, parts: &[&str]) -> Option<String> {
    if let Some(at) = name.strip_suffix(".variants").and_then(crate::registry::flags_position) {
        if let Some(text) = parts.get(at).and_then(|p| p.strip_prefix("u:")) {
            let chars = crate::ffi::unescape_raw(text);
            let list = format!("[{}]", chars.chars().map(|c| crate::value::Value::Str(c.to_string()).to_wire()).collect::<Vec<_>>().join(","));
            let mut changed: Vec<&str> = parts.to_vec();
            changed[at] = &list;
            return crate::modules::dispatch(name, &changed);
        }
    }
    crate::modules::dispatch(name, parts)
}

pub fn dispatch_guarded(name: &str, args: &str, scan: bool) -> Option<String> {
    dispatch_guarded_mode(name, args, scan, false)
}

/// `dispatch_guarded`; `tagged` makes the arms that answer a set write it as one (`fmt::set_tagged`).
pub fn dispatch_guarded_mode(name: &str, args: &str, scan: bool, tagged: bool) -> Option<String> {
    let (name, args) = (name.to_string(), args.to_string());
    let work = move || {
        let parts: Vec<&str> = if args.is_empty() { vec![] } else { args.split('\t').collect() };
        let prev = crate::modules::fmt::set_raw_utf8(true);
        let prev_tagged = crate::modules::fmt::set_tagged(tagged);
        let steps = crate::pyre::set_step_budget(dispatch_budget());
        let run = || std::panic::catch_unwind(|| if scan { crate::scan_dispatch::dispatch(&name, &parts) } else { dispatch_coerced(&name, &parts) });
        // a repair asked for directly has a module's allowance too, and proposes nothing when it runs out
        let answer = if name.ends_with(".variants") {
            crate::pyre::within(crate::pyre::MODULE_ALLOWANCE, run).unwrap_or_else(|| Ok(Some(crate::modules::fmt::list::<()>(&[], |_| String::new()))))
        } else {
            run()
        };
        crate::pyre::set_step_budget(steps);
        crate::modules::fmt::set_tagged(prev_tagged);
        crate::modules::fmt::set_raw_utf8(prev);
        answer.ok().flatten()
    };
    if DISPATCH_STACK_MB.load(Ordering::Relaxed) == 0 {
        return work();
    }
    pool().call(work).flatten()
}

/// Many `dispatch` calls in one, on `threads` large-stack workers (0: one per core), so a caller runs a batch of repairs without one
/// round trip each and holds no interpreter lock while they run. `requests` is one call per line, `name` TAB `args` (the args in the
/// same tab-separated wire format as `dispatch`, which escapes newlines, so a line is one call). The answer is each call's answer in
/// order, every one written `<byte length>\n<answer>`, with `ni` for a call the library declines or that panicked: the caller runs
/// its own code for those, as it does for a single `dispatch`.
pub fn dispatch_many(requests: &str, threads: usize) -> String {
    let calls: Vec<(String, String)> = if requests.is_empty() {
        vec![]
    } else {
        requests.split('\n').map(|line| match line.split_once('\t') {
            Some((name, args)) => (name.to_string(), args.to_string()),
            None => (line.to_string(), String::new()),
        }).collect()
    };
    let count = calls.len();
    let mut answers: Vec<Option<String>> = vec![None; count];
    if count > 0 {
        let drivers = (if threads == 0 { cores() } else { threads }).min(count).max(1);
        let calls = Arc::new(calls);
        let next = Arc::new(AtomicUsize::new(0));
        let done: Arc<Mutex<Vec<Option<String>>>> = Arc::new(Mutex::new(vec![None; count]));
        let (finished, wait) = mpsc::channel::<()>();
        pool().ensure(drivers);
        let mut started = 0;
        for _ in 0..drivers {
            let (calls, next, done, finished) = (Arc::clone(&calls), Arc::clone(&next), Arc::clone(&done), finished.clone());
            started += pool().submit(Box::new(move || {
                loop {
                    let index = next.fetch_add(1, Ordering::Relaxed);
                    let Some((name, args)) = calls.get(index) else { break };
                    let parts: Vec<&str> = if args.is_empty() { vec![] } else { args.split('\t').collect() };
                    let prev = crate::modules::fmt::set_raw_utf8(true);
                    let steps = crate::pyre::set_step_budget(dispatch_budget());
                    let run = || std::panic::catch_unwind(|| dispatch_coerced(name, &parts)).ok().flatten();
                    let answer = if name.ends_with(".variants") {
                        crate::pyre::within(crate::pyre::MODULE_ALLOWANCE, run).unwrap_or_else(|| Some(crate::modules::fmt::list::<()>(&[], |_| String::new())))
                    } else {
                        run()
                    };
                    crate::pyre::set_step_budget(steps);
                    crate::modules::fmt::set_raw_utf8(prev);
                    done.lock().unwrap()[index] = answer;
                }
                let _ = finished.send(());
            })) as usize;
        }
        drop(finished);
        for _ in 0..started {
            if wait.recv().is_err() {
                break;
            }
        }
        answers = std::mem::take(&mut *done.lock().unwrap());
    }
    let mut out = String::new();
    for answer in answers {
        let text = answer.unwrap_or_else(|| "ni".to_string());
        out.push_str(&text.len().to_string());
        out.push('\n');
        out.push_str(&text);
    }
    out
}

/// The id of a candidate source, as it appears in `id` and goes into `seen`.
pub fn id_of(source: &str) -> String {
    format!("{:016x}", propose::hash64(source))
}

struct Request {
    tag: Option<Value>,
    given: Given,
    only: Option<Vec<String>>,
    seen: HashSet<u64>,
    timing: bool,
}

fn string(request: &Value, key: &str) -> Option<String> {
    request.get(key).and_then(Value::as_str).map(String::from)
}

fn parse(request: &Value) -> Result<Request, String> {
    if !matches!(request, Value::Map(_)) {
        return Err("a request is a JSON object".into());
    }
    let source = string(request, "source").ok_or("a request needs a string `source`")?;
    let name = string(request, "name").ok_or("a request needs a string `name`")?;
    let list = |key: &str| -> Option<Vec<String>> {
        request.get(key).and_then(Value::items).map(|items| items.iter().filter_map(|v| v.as_str().map(String::from)).collect())
    };
    let mut seen = HashSet::new();
    for id in list("seen").unwrap_or_default() {
        seen.insert(u64::from_str_radix(&id, 16).map_err(|_| format!("`seen` holds ids of 16 hex digits, not {id:?}"))?);
    }
    Ok(Request {
        tag: request.get("tag").cloned(),
        given: Given {
            source,
            name,
            header: string(request, "header").unwrap_or_default(),
            arch: string(request, "arch"),
            asm: string(request, "asm"),
            flags: list("flags"),
            callees: string(request, "callees"),
            language: string(request, "language"),
            int_bits: request.get("int_bits").and_then(Value::as_int),
        },
        only: list("only"),
        seen,
        timing: request.get("timing").and_then(Value::as_bool).unwrap_or(false),
    })
}

fn answer(tag: &Option<Value>, mut fields: Vec<(String, Value)>) -> Value {
    if let Some(tag) = tag {
        fields.insert(0, ("tag".into(), tag.clone()));
    }
    Value::Map(fields)
}

fn run(request: &Request) -> Value {
    let report = propose::propose_excluding(&request.given, request.only.as_deref(), &request.seen);
    let proposals = report
        .proposals
        .iter()
        .map(|p| {
            Value::Map(vec![
                ("id".into(), Value::str(id_of(&p.source))),
                ("family".into(), Value::str(&*p.family)),
                ("module".into(), Value::str(&*p.module)),
                ("source".into(), Value::str(&*p.source)),
            ])
        })
        .collect();
    let skipped = report
        .timings
        .iter()
        .filter(|t| !t.skipped.is_empty())
        .map(|t| Value::Map(vec![("module".into(), Value::str(&*t.module)), ("reason".into(), Value::str(&*t.skipped))]))
        .collect();
    let mut fields = vec![
        ("proposals".into(), Value::List(proposals)),
        ("ms".into(), Value::Float(report.ms())),
        ("skipped".into(), Value::List(skipped)),
    ];
    if request.timing {
        let timings = report
            .timings
            .iter()
            .map(|t| Value::Map(vec![("module".into(), Value::str(&*t.module)), ("ms".into(), Value::Float(t.ms)), ("proposals".into(), Value::Int(t.proposals as i64))]))
            .collect();
        fields.push(("timings".into(), Value::List(timings)));
    }
    answer(&request.tag, fields)
}

/// One request, run (a panic becomes an `error` answer).
fn run_guarded(value: &Value) -> Value {
    let tag = value.get("tag").cloned();
    match parse(value) {
        Err(error) => answer(&tag, vec![("error".into(), Value::str(error))]),
        Ok(request) => match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(&request))) {
            Ok(done) => done,
            Err(_) => answer(&tag, vec![("error".into(), Value::str("the library panicked on this function"))]),
        },
    }
}

/// One request (a JSON object) in, one answer (a JSON object) out.
pub fn propose_json(request: &str) -> String {
    let Some(value) = Value::from_json(request) else {
        return Value::Map(vec![("error".into(), Value::str("the request is not valid JSON"))]).to_json(None);
    };
    let tag = value.get("tag").cloned();
    match pool().call(move || run_guarded(&value)) {
        Some(done) => done.to_json(None),
        None => answer(&tag, vec![("error".into(), Value::str("could not run the request on a worker"))]).to_json(None),
    }
}

/// Many requests (a JSON array) in, the answers (a JSON array, same order) out, run on up to `threads` workers at once (0: one per
/// core). The workers are the library's persistent ones, so a long search keeps their compiled patterns warm.
pub fn propose_many_json(requests: &str, threads: usize) -> String {
    let Some(Value::List(list)) = Value::from_json(requests) else {
        return Value::Map(vec![("error".into(), Value::str("the requests are a JSON array of objects"))]).to_json(None);
    };
    let count = list.len();
    let drivers = (if threads == 0 { cores() } else { threads }).min(count).max(1);
    let list = Arc::new(list);
    let next = Arc::new(AtomicUsize::new(0));
    let done: Arc<Mutex<Vec<Option<Value>>>> = Arc::new(Mutex::new(vec![None; count]));
    let (finished, wait) = mpsc::channel::<()>();
    pool().ensure(drivers);
    let mut started = 0;
    for _ in 0..drivers {
        let (list, next, done, finished) = (Arc::clone(&list), Arc::clone(&next), Arc::clone(&done), finished.clone());
        let sent = pool().submit(Box::new(move || {
            loop {
                let index = next.fetch_add(1, Ordering::Relaxed);
                let Some(request) = list.get(index) else { break };
                let result = run_guarded(request);
                done.lock().unwrap()[index] = Some(result);
            }
            let _ = finished.send(());
        }));
        started += sent as usize;
    }
    drop(finished);
    for _ in 0..started {
        if wait.recv().is_err() {
            break; // a worker died: its requests get the error answer below
        }
    }
    let results = std::mem::take(&mut *done.lock().unwrap());
    let answers = results
        .into_iter()
        .zip(list.iter())
        .map(|(result, request)| result.unwrap_or_else(|| answer(&request.get("tag").cloned(), vec![("error".into(), Value::str("no worker could run the request"))])))
        .collect();
    Value::List(answers).to_json(None)
}

// ------------------------------------------------------------------------------------------------ run one declared repair

/// The registry context of a JSON object: strings, numbers, lists as they are; `null` is given as `None` (a family that asks for
/// `arch` and is handed none gets none, as the Python's `registry.run(module, arch=None)` passed it); a JSON object (the `words`
/// of the float constants: `{symbol: word}`) becomes the list of `[symbol, word]` pairs a dict is on the wire.
fn context_of(fields: &Value) -> Result<Context, String> {
    let Value::Map(pairs) = fields else { return Err("`context` is a JSON object".into()) };
    let mut ctx = Context::default();
    for (key, value) in pairs {
        let wire = match value {
            Value::Map(entries) => Value::List(entries.iter().map(|(k, v)| Value::List(vec![Value::str(k.clone()), v.clone()])).collect()),
            other => other.clone(),
        };
        ctx.set(key, wire);
    }
    Ok(ctx)
}

fn run_one(request: &Value) -> Value {
    run_shared(request, &[])
}

/// `run_one`, where a request's `context` may be the index of one of `shared` (a batch's contexts, given once for all the
/// repairs that run on them) instead of an object of its own.
fn run_shared(request: &Value, shared: &[Result<Context, String>]) -> Value {
    let tag = request.get("tag").cloned();
    let fail = |kind: &str, message: String| answer(&tag, vec![("error".into(), Value::str(message)), ("kind".into(), Value::str(kind))]);
    let Some(module) = request.get("module").and_then(Value::as_str) else { return fail("request", "a request needs a string `module`".into()) };
    let own;
    let ctx = match request.get("context") {
        Some(Value::Int(at)) => match usize::try_from(*at).ok().and_then(|at| shared.get(at)) {
            Some(Ok(ctx)) => ctx,
            Some(Err(message)) => return fail("request", message.clone()),
            None => return fail("request", format!("no shared context {at}")),
        },
        other => match context_of(other.unwrap_or(&Value::Map(vec![]))) {
            Ok(ctx) => {
                own = ctx;
                &own
            }
            Err(message) => return fail("request", message),
        },
    };
    let run = || if module == crate::refused_calls::NAME { Ok(crate::refused_calls::children(ctx)) } else { registry::run(module, ctx) };
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(run)) {
        Ok(Ok(children)) => {
            let children = children.into_iter().map(|(family, source)| Value::Map(vec![("family".into(), Value::str(family)), ("source".into(), Value::str(source))])).collect();
            answer(&tag, vec![("children".into(), Value::List(children))])
        }
        Ok(Err(RunError::Unknown(m))) => fail("unknown", format!("{m} is not a declared repair")),
        Ok(Err(RunError::Missing(k))) => fail("missing", format!("needs {k}")),
        Ok(Err(RunError::HandedBack)) => fail("handed_back", "no answer from the library for these arguments".into()),
        Ok(Err(RunError::Malformed(raw))) => fail("malformed", format!("answer not in the wire format: {raw}")),
        Err(_) => fail("panic", "the library panicked on this input".into()),
    }
}

/// `registry.run(module, **context)`: `{"module", "context": {...}, "tag"}` in, `{"tag", "children": [{"family","source"}]}` or
/// `{"tag", "error", "kind"}` out, where `kind` is `unknown`, `missing`, `handed_back` (the caller keeps its own answer), `malformed`,
/// `panic` or `request`.
pub fn run_json(request: &str) -> String {
    let Some(value) = Value::from_json(request) else {
        return Value::Map(vec![("error".into(), Value::str("the request is not valid JSON")), ("kind".into(), Value::str("request"))]).to_json(None);
    };
    let tag = value.get("tag").cloned();
    match pool().call(move || run_one(&value)) {
        Some(done) => done.to_json(None),
        None => answer(&tag, vec![("error".into(), Value::str("could not run the request on a worker")), ("kind".into(), Value::str("panic"))]).to_json(None),
    }
}

/// Many `run_json` requests, answered in order on up to `threads` workers (0: one per core): all the repairs of a pass over one
/// function, or one pass over many functions, in a single call. `requests` is a JSON array of requests, or an object
/// `{"contexts": [context, ...], "requests": [...]}` whose requests name their context by its index (`"context": 0`): a pass
/// hands every repair the same source and header, and sending, parsing and encoding them once instead of once per repair is
/// most of what the batch costs besides the repairs themselves.
pub fn run_many_json(requests: &str, threads: usize) -> String {
    let parsed = Value::from_json(requests);
    let (list, shared): (Vec<Value>, Vec<Result<Context, String>>) = match parsed {
        Some(Value::List(list)) => (list, vec![]),
        Some(Value::Map(mut fields)) => {
            let take = |fields: &mut Vec<(String, Value)>, key: &str| fields.iter().position(|(k, _)| k == key).map(|at| fields.remove(at).1);
            match (take(&mut fields, "requests"), take(&mut fields, "contexts")) {
                (Some(Value::List(list)), Some(Value::List(contexts))) => (list, contexts.iter().map(context_of).collect()),
                (Some(Value::List(list)), None) => (list, vec![]),
                _ => return Value::Map(vec![("error".into(), Value::str("`requests` is an array and `contexts` an array of objects")), ("kind".into(), Value::str("request"))]).to_json(None),
            }
        }
        _ => return Value::Map(vec![("error".into(), Value::str("the requests are a JSON array of objects")), ("kind".into(), Value::str("request"))]).to_json(None),
    };
    let shared = Arc::new(shared);
    let count = list.len();
    let drivers = (if threads == 0 { cores() } else { threads }).min(count).max(1);
    let list = Arc::new(list);
    let next = Arc::new(AtomicUsize::new(0));
    let done: Arc<Mutex<Vec<Option<Value>>>> = Arc::new(Mutex::new(vec![None; count]));
    let (finished, wait) = mpsc::channel::<()>();
    pool().ensure(drivers);
    let mut started = 0;
    for _ in 0..drivers {
        let (list, next, done, finished, shared) = (Arc::clone(&list), Arc::clone(&next), Arc::clone(&done), finished.clone(), Arc::clone(&shared));
        started += pool().submit(Box::new(move || {
            loop {
                let index = next.fetch_add(1, Ordering::Relaxed);
                let Some(request) = list.get(index) else { break };
                let result = run_shared(request, &shared);
                done.lock().unwrap()[index] = Some(result);
            }
            let _ = finished.send(());
        })) as usize;
    }
    drop(finished);
    for _ in 0..started {
        if wait.recv().is_err() {
            break;
        }
    }
    let results = std::mem::take(&mut *done.lock().unwrap());
    let answers = results
        .into_iter()
        .zip(list.iter())
        .map(|(result, request)| {
            result.unwrap_or_else(|| answer(&request.get("tag").cloned(), vec![("error".into(), Value::str("no worker could run the request")), ("kind".into(), Value::str("panic"))]))
        })
        .collect();
    Value::List(answers).to_json(None)
}

/// Every declared repair (modules and JSON rules) as one JSON array of objects, as `decomprepair registry` prints them one per line:
/// module, families, needs, order, lanes, archs, directives, sdk, rule, rust_only, params.
pub fn registry_json() -> String {
    Value::List(registry::declared().iter().map(registry::to_value).collect()).to_json(None)
}

#[cfg(test)]
mod pool_width_tests {
    use super::*;
    use std::time::{Duration, Instant};

    /// Callers on several threads at once run side by side: each waits inside its work until all of them are in. With the
    /// pool held at one worker (a deep pass's every lane queued behind one thread), they could never all be in at once.
    #[test]
    fn concurrent_callers_each_get_a_worker() {
        let width = cores().min(4);
        if width < 2 {
            return;
        }
        let inside = Arc::new(AtomicUsize::new(0));
        let callers: Vec<_> = (0..width)
            .map(|_| {
                let inside = Arc::clone(&inside);
                std::thread::spawn(move || {
                    on_worker(move || {
                        inside.fetch_add(1, Ordering::AcqRel);
                        let deadline = Instant::now() + Duration::from_secs(10);
                        while inside.load(Ordering::Acquire) < width && Instant::now() < deadline {
                            std::thread::sleep(Duration::from_millis(1));
                        }
                        inside.load(Ordering::Acquire) >= width
                    })
                })
            })
            .collect();
        for caller in callers {
            assert_eq!(caller.join().unwrap(), Some(true), "the callers' work ran one after another");
        }
    }
}

/// Every `module.function` the dispatcher serves, as a JSON array of `{"name", "module", "function", "arity", "params", "kw_only",
/// "prefix_stripped"}`, then the scan kernels (`"kernel": true`, no module). `arity` is how many arguments the arm reads (its highest
/// `a[N]` + 1), `params` the parameter names where the library knows them (a declared repair's `variants`: the Python signature's
/// names in order) else `null`, `kw_only` the keyword-only ones among them, `prefix_stripped` that the module's arms read another
/// call shape than the Python function's (its `dispatch` strips its own prefix). Built once.
pub fn functions_json() -> String {
    use crate::value::Value;
    static BUILT: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    BUILT
        .get_or_init(|| {
            let declared = crate::registry::declared();
            let mut rows: Vec<Value> = Vec::new();
            for (name, arity) in crate::modules::FUNCTIONS {
                let (module, function) = name.split_once('.').unwrap_or((name, ""));
                let named: Option<Vec<(String, bool)>> = if function != "variants" {
                    None
                } else if let Some(r) = declared.iter().find(|r| r.module == module) {
                    Some(r.params.iter().map(|x| (x.name.clone(), x.kind == crate::registry::Kind::Kw)).collect())
                } else {
                    crate::registry::propose_rows().iter().find(|r| r.module == module).and_then(|r| r.params).map(|p| p.iter().map(|x| (x.0.to_string(), x.1 == crate::registry::Kind::Kw)).collect())
                };
                rows.push(Value::Map(vec![
                    ("name".into(), Value::str(*name)),
                    ("module".into(), Value::str(module)),
                    ("function".into(), Value::str(function)),
                    ("arity".into(), Value::Int(*arity as i64)),
                    ("params".into(), named.as_ref().map_or(Value::Null, |p| Value::List(p.iter().map(|x| Value::str(x.0.clone())).collect()))),
                    ("kw_only".into(), named.as_ref().map_or(Value::Null, |p| Value::List(p.iter().filter(|x| x.1).map(|x| Value::str(x.0.clone())).collect()))),
                    ("prefix_stripped".into(), Value::Bool(crate::modules::PREFIX_STRIPPED.contains(&module))),
                ]));
            }
            for kernel in crate::modules::KERNELS {
                rows.push(Value::Map(vec![("name".into(), Value::str(*kernel)), ("kernel".into(), Value::Bool(true))]));
            }
            Value::List(rows).to_json(None)
        })
        .clone()
}
