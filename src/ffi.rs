//! C ABI entry points for in-process calls from other languages (see docs/INTERFACE.md).
use std::slice;

/// Dispatch `name` with tab-separated `fmt`-encoded `args`.
/// Returns a newly allocated UTF-8 buffer (length in `*out_len`), or null on `ni` / panic.
/// Caller must free non-null pointers with `decomprepair_free(ptr, len)`.
#[no_mangle]
pub unsafe extern "C" fn decomprepair_dispatch(
    name_ptr: *const u8,
    name_len: usize,
    args_ptr: *const u8,
    args_len: usize,
    out_len: *mut usize,
) -> *mut u8 {
    dispatch_with(name_ptr, name_len, args_ptr, args_len, out_len, false, false)
}

unsafe fn dispatch_with(
    name_ptr: *const u8,
    name_len: usize,
    args_ptr: *const u8,
    args_len: usize,
    out_len: *mut usize,
    scan: bool,
    tagged: bool,
) -> *mut u8 {
    if !out_len.is_null() {
        *out_len = 0;
    }
    if name_ptr.is_null() || out_len.is_null() {
        return std::ptr::null_mut();
    }
    let name_bytes = slice::from_raw_parts(name_ptr, name_len);
    let Ok(name) = std::str::from_utf8(name_bytes) else {
        return std::ptr::null_mut();
    };
    let args_str = if args_ptr.is_null() || args_len == 0 {
        ""
    } else {
        let args_bytes = slice::from_raw_parts(args_ptr, args_len);
        let Ok(s) = std::str::from_utf8(args_bytes) else {
            return std::ptr::null_mut();
        };
        s
    };
    match crate::service::dispatch_guarded_mode(name, args_str, scan, tagged) {
        Some(s) if s != "ni" => {
            let boxed = s.into_bytes().into_boxed_slice();
            *out_len = boxed.len();
            Box::into_raw(boxed) as *mut u8
        }
        _ => std::ptr::null_mut(),
    }
}

/// Dispatch a `_scan` kernel by `name` with tab-separated `fmt`-encoded `args`.
/// Returns a newly allocated UTF-8 buffer (length in `*out_len`), or null on `ni` / unknown / panic.
/// Caller must free non-null pointers with `decomprepair_free(ptr, len)`.
#[no_mangle]
pub unsafe extern "C" fn decomprepair_scan_dispatch(
    name_ptr: *const u8,
    name_len: usize,
    args_ptr: *const u8,
    args_len: usize,
    out_len: *mut usize,
) -> *mut u8 {
    dispatch_with(name_ptr, name_len, args_ptr, args_len, out_len, true, false)
}

fn into_buffer(text: String, out_len: *mut usize) -> *mut u8 {
    let boxed = text.into_bytes().into_boxed_slice();
    unsafe { *out_len = boxed.len() };
    Box::into_raw(boxed) as *mut u8
}

unsafe fn request_text<'a>(ptr: *const u8, len: usize) -> Option<&'a str> {
    if ptr.is_null() {
        return None;
    }
    std::str::from_utf8(slice::from_raw_parts(ptr, len)).ok()
}

/// Every proposal for one function. `request` is a JSON object (see src/service.rs); the answer is a JSON object. The call runs
/// on a thread with a large stack. Null only for a null or non-UTF-8 request; free the answer with `decomprepair_free`.
#[no_mangle]
pub unsafe extern "C" fn decomprepair_propose_json(request_ptr: *const u8, request_len: usize, out_len: *mut usize) -> *mut u8 {
    if out_len.is_null() {
        return std::ptr::null_mut();
    }
    *out_len = 0;
    match request_text(request_ptr, request_len) {
        Some(request) => into_buffer(crate::service::propose_json(request), out_len),
        None => std::ptr::null_mut(),
    }
}

/// Many functions at once: `requests` is a JSON array of requests, the answer a JSON array in the same order, computed on `threads`
/// threads (0: one per core) inside this one call, so the caller holds no GIL while they run.
#[no_mangle]
pub unsafe extern "C" fn decomprepair_propose_many_json(request_ptr: *const u8, request_len: usize, threads: usize, out_len: *mut usize) -> *mut u8 {
    if out_len.is_null() {
        return std::ptr::null_mut();
    }
    *out_len = 0;
    match request_text(request_ptr, request_len) {
        Some(requests) => into_buffer(crate::service::propose_many_json(requests, threads), out_len),
        None => std::ptr::null_mut(),
    }
}

/// `registry.run` for one declared repair: `{"module", "context": {...}}` in, `{"children": [{"family","source"}]}` or `{"error","kind"}`
/// out (see src/service.rs). Free the answer with `decomprepair_free`.
#[no_mangle]
pub unsafe extern "C" fn decomprepair_run_json(request_ptr: *const u8, request_len: usize, out_len: *mut usize) -> *mut u8 {
    if out_len.is_null() {
        return std::ptr::null_mut();
    }
    *out_len = 0;
    match request_text(request_ptr, request_len) {
        Some(request) => into_buffer(crate::service::run_json(request), out_len),
        None => std::ptr::null_mut(),
    }
}

/// Every declared repair as a JSON array (see `service::registry_json`). Free the answer with `decomprepair_free`.
#[no_mangle]
pub unsafe extern "C" fn decomprepair_registry_json(out_len: *mut usize) -> *mut u8 {
    if out_len.is_null() {
        return std::ptr::null_mut();
    }
    into_buffer(crate::service::registry_json(), out_len)
}

/// Many `decomprepair_run_json` requests (a JSON array) on `threads` workers (0: one per core), the answers in the same order.
#[no_mangle]
pub unsafe extern "C" fn decomprepair_run_many_json(request_ptr: *const u8, request_len: usize, threads: usize, out_len: *mut usize) -> *mut u8 {
    if out_len.is_null() {
        return std::ptr::null_mut();
    }
    *out_len = 0;
    match request_text(request_ptr, request_len) {
        Some(requests) => into_buffer(crate::service::run_many_json(requests, threads), out_len),
        None => std::ptr::null_mut(),
    }
}

/// Many `decomprepair_dispatch` calls (one per line, `name` TAB `args`) on `threads` workers (0: one per core); the answers in order,
/// each `<byte length>\n<answer>`, `ni` where the library declines (service::dispatch_many). Null only for a null or non-UTF-8 request.
#[no_mangle]
pub unsafe extern "C" fn decomprepair_dispatch_many(request_ptr: *const u8, request_len: usize, threads: usize, out_len: *mut usize) -> *mut u8 {
    if out_len.is_null() {
        return std::ptr::null_mut();
    }
    *out_len = 0;
    match request_text(request_ptr, request_len) {
        Some(requests) => into_buffer(crate::service::dispatch_many(requests, threads), out_len),
        None => std::ptr::null_mut(),
    }
}

/// Every `module.function` the dispatcher serves and every scan kernel, as JSON (`service::functions_json`): name, arity (how many
/// arguments the arm reads), parameter names where the library knows them. Free the answer with `decomprepair_free`.
#[no_mangle]
pub unsafe extern "C" fn decomprepair_functions_json(out_len: *mut usize) -> *mut u8 {
    if out_len.is_null() {
        return std::ptr::null_mut();
    }
    into_buffer(crate::service::functions_json(), out_len)
}

/// The crate's version (`CARGO_PKG_VERSION`) as UTF-8 text. Free the answer with `decomprepair_free`.
#[no_mangle]
pub unsafe extern "C" fn decomprepair_version(out_len: *mut usize) -> *mut u8 {
    if out_len.is_null() {
        return std::ptr::null_mut();
    }
    into_buffer(env!("CARGO_PKG_VERSION").to_string(), out_len)
}

/// Run the `dispatch` entry points on a thread with this many MB of stack (0 = the caller's own thread, the default).
#[no_mangle]
pub extern "C" fn decomprepair_set_stack_mb(mb: usize) {
    crate::service::set_dispatch_stack_mb(mb);
}

/// Free a buffer returned by `decomprepair_dispatch` or `decomprepair_scan_dispatch`.
#[no_mangle]
pub unsafe extern "C" fn decomprepair_free(ptr: *mut u8, len: usize) {
    if !ptr.is_null() {
        drop(Box::from_raw(std::ptr::slice_from_raw_parts_mut(ptr, len)));
    }
}


/// Convert a result in the `fmt` wire format (as `_rust_core._dec` reads it) to JSON: lists stay arrays, tuples become
/// `{"t":[...]}`, `u:`/`s:` strings are unescaped and JSON-quoted, `b:` is a boolean. `None` when the text isn't in the
/// wire format, so the caller keeps the legacy decoder (and its errors).
pub fn wire_to_json(raw: &str) -> Option<String> {
    wire_to_json_mode(raw, false)
}

/// `wire_to_json` with `tagged`: a map `{k=v,...}` becomes `{"d":[[k,v],...]}` (`{}` is `{"d":[]}`) and a set `{a,b}` becomes
/// `{"s":[a,b]}` (`{~}` is `{"s":[]}`), as a tuple is `{"t":[...]}`. Untagged, braces are no wire format and give `None`, as before.
pub fn wire_to_json_mode(raw: &str, tagged: bool) -> Option<String> {
    let bytes = raw.as_bytes();
    let mut out = String::with_capacity(raw.len() + raw.len() / 8 + 16);
    let mut at = 0usize;
    wire_value(raw, bytes, &mut at, &mut out, true, tagged)?;
    if at != bytes.len() {
        return None;
    }
    Some(out)
}

fn wire_value(raw: &str, b: &[u8], at: &mut usize, out: &mut String, top: bool, tagged: bool) -> Option<()> {
    match b.get(*at)? {
        b'{' if tagged => wire_brace(raw, b, at, out, tagged),
        b'[' | b'(' => {
            let (close, open_json, close_json) = if b[*at] == b'[' { (b']', "[", "]") } else { (b')', "{\"t\":[", "]}") };
            *at += 1;
            out.push_str(open_json);
            if b.get(*at) == Some(&close) {
                *at += 1;
            } else {
                loop {
                    wire_value(raw, b, at, out, false, tagged)?;
                    match b.get(*at)? {
                        b',' => {
                            *at += 1;
                            out.push(',');
                        }
                        c if *c == close => {
                            *at += 1;
                            break;
                        }
                        _ => return None,
                    }
                }
            }
            out.push_str(close_json);
            Some(())
        }
        _ => {
            let start = *at;
            while *at < b.len() && !matches!(b[*at], b',' | b']' | b')' | b'}' | b'=') {
                *at += 1;
            }
            wire_atom(&raw[start..*at], out, top)
        }
    }
}

/// `{k=v,...}` (a map), `{a,b}` (a set), `{}` (the empty map) or `{~}` (the empty set), in the tagged JSON.
fn wire_brace(raw: &str, b: &[u8], at: &mut usize, out: &mut String, tagged: bool) -> Option<()> {
    *at += 1;
    if b.get(*at) == Some(&b'}') {
        *at += 1;
        out.push_str("{\"d\":[]}");
        return Some(());
    }
    if b.get(*at) == Some(&b'~') && b.get(*at + 1) == Some(&b'}') {
        *at += 2;
        out.push_str("{\"s\":[]}");
        return Some(());
    }
    let mut item = String::new();
    wire_value(raw, b, at, &mut item, false, tagged)?;
    let is_map = b.get(*at) == Some(&b'=');
    out.push_str(if is_map { "{\"d\":[" } else { "{\"s\":[" });
    loop {
        if is_map {
            if b.get(*at)? != &b'=' {
                return None;
            }
            *at += 1;
            let mut value = String::new();
            wire_value(raw, b, at, &mut value, false, tagged)?;
            out.push('[');
            out.push_str(&item);
            out.push(',');
            out.push_str(&value);
            out.push(']');
        } else {
            out.push_str(&item);
        }
        match b.get(*at)? {
            b',' => {
                *at += 1;
                out.push(',');
                item.clear();
                wire_value(raw, b, at, &mut item, false, tagged)?;
            }
            b'}' => {
                *at += 1;
                break;
            }
            _ => return None,
        }
    }
    out.push_str("]}");
    Some(())
}

fn json_int(text: &str, out: &mut String) -> Option<()> {
    let digits = text.strip_prefix('-').unwrap_or(text);
    if digits.is_empty() || !digits.bytes().all(|c| c.is_ascii_digit()) || (digits.len() > 1 && digits.starts_with('0')) {
        return None;
    }
    out.push_str(text);
    Some(())
}

fn json_quote(text: &str, out: &mut String) {
    out.push('"');
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
}

/// The escapes `fmt` writes in raw mode, undone; an unknown `\X` stays as the two characters, as `_rust_core` leaves it.
pub(crate) fn unescape_raw(text: &str) -> String {
    if !text.contains('\\') {
        return text.to_string();
    }
    let mut plain = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            plain.push(c);
            continue;
        }
        match chars.next() {
            Some('\\') => plain.push('\\'),
            Some('T') => plain.push('\t'),
            Some('N') => plain.push('\n'),
            Some('C') => plain.push(','),
            Some('L') => plain.push('['),
            Some('R') => plain.push(']'),
            Some('P') => plain.push('('),
            Some('Q') => plain.push(')'),
            Some('E') => plain.push('='),
            Some('B') => plain.push('{'),
            Some('D') => plain.push('}'),
            Some(other) => {
                plain.push('\\');
                plain.push(other);
            }
            None => plain.push('\\'),
        }
    }
    plain
}

/// `s:` text: code points in hex joined by `.` (`-` is empty).
pub(crate) fn unhex(hex: &str) -> Option<String> {
    let mut plain = String::new();
    if hex != "-" {
        for h in hex.split('.') {
            plain.push(char::from_u32(u32::from_str_radix(h, 16).ok()?)?);
        }
    }
    Some(plain)
}

fn wire_atom(atom: &str, out: &mut String, top: bool) -> Option<()> {
    if atom == "none" {
        out.push_str("null");
    } else if let Some(text) = atom.strip_prefix("u:") {
        json_quote(&unescape_raw(text), out);
    } else if let Some(hex) = atom.strip_prefix("s:") {
        json_quote(&unhex(hex)?, out);
    } else if let Some(flag) = atom.strip_prefix("b:") {
        out.push_str(if flag == "1" { "true" } else { "false" });
    } else if let Some(number) = atom.strip_prefix("i:") {
        json_int(number, out)?;
    } else if !top {
        json_int(atom, out)?;
    } else {
        return None;
    }
    Some(())
}

/// Like `decomprepair_dispatch`, but the result buffer is JSON (see `wire_to_json`), which Python reads with the C `json`
/// module instead of a character-by-character decoder. Null on `ni`, a panic, or a result that isn't in the wire format.
#[no_mangle]
pub unsafe extern "C" fn decomprepair_dispatch_json(
    name_ptr: *const u8,
    name_len: usize,
    args_ptr: *const u8,
    args_len: usize,
    out_len: *mut usize,
) -> *mut u8 {
    json_of(decomprepair_dispatch(name_ptr, name_len, args_ptr, args_len, out_len), out_len, false)
}

/// `decomprepair_dispatch_json` with tagged containers (docs/INTERFACE.md, "Tagged JSON"): a dict is `{"d":[[k,v],...]}` (an empty one
/// `{"d":[]}`), a set `{"s":[...]}`, a tuple `{"t":[...]}` as before. Arms that answer a set write it as one only in this mode, so
/// `decomprepair_dispatch_json` and `decomprepair_dispatch` answer exactly what they always did.
#[no_mangle]
pub unsafe extern "C" fn decomprepair_dispatch_json2(
    name_ptr: *const u8,
    name_len: usize,
    args_ptr: *const u8,
    args_len: usize,
    out_len: *mut usize,
) -> *mut u8 {
    json_of(dispatch_with(name_ptr, name_len, args_ptr, args_len, out_len, false, true), out_len, true)
}

/// `decomprepair_scan_dispatch` with the JSON result of `decomprepair_dispatch_json`.
#[no_mangle]
pub unsafe extern "C" fn decomprepair_scan_dispatch_json(
    name_ptr: *const u8,
    name_len: usize,
    args_ptr: *const u8,
    args_len: usize,
    out_len: *mut usize,
) -> *mut u8 {
    json_of(decomprepair_scan_dispatch(name_ptr, name_len, args_ptr, args_len, out_len), out_len, false)
}

unsafe fn json_of(ptr: *mut u8, out_len: *mut usize, tagged: bool) -> *mut u8 {
    if ptr.is_null() {
        return ptr;
    }
    let len = *out_len;
    let converted = std::str::from_utf8(slice::from_raw_parts(ptr, len)).ok().and_then(|raw| wire_to_json_mode(raw, tagged));
    decomprepair_free(ptr, len);
    match converted {
        Some(json) => {
            let boxed = json.into_bytes().into_boxed_slice();
            *out_len = boxed.len();
            Box::into_raw(boxed) as *mut u8
        }
        None => {
            *out_len = 0;
            std::ptr::null_mut()
        }
    }
}

// ---- the search engine (src/search.rs) ---------------------------------------------------------------------------------------

mod search_handles {
    use crate::search::Searcher;
    use std::collections::HashMap;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex, OnceLock};

    type Table = Mutex<HashMap<usize, Arc<Mutex<Searcher>>>>;

    fn table() -> &'static Table {
        static TABLE: OnceLock<Table> = OnceLock::new();
        TABLE.get_or_init(|| Mutex::new(HashMap::new()))
    }

    pub fn insert(searcher: Searcher) -> usize {
        static NEXT: AtomicUsize = AtomicUsize::new(1);
        let handle = NEXT.fetch_add(1, Ordering::Relaxed);
        table().lock().unwrap().insert(handle, Arc::new(Mutex::new(searcher)));
        handle
    }

    pub fn get(handle: usize) -> Option<Arc<Mutex<Searcher>>> {
        table().lock().unwrap().get(&handle).cloned()
    }

    pub fn remove(handle: usize) {
        table().lock().unwrap().remove(&handle);
    }
}

fn search_error(message: &str) -> String {
    crate::value::Value::Map(vec![("error".into(), crate::value::Value::str(message))]).to_json(None)
}

/// Start a search. `request` is the JSON configuration (see `search::Config::from_json`); the answer is `{"handle": N}` or
/// `{"error": "..."}`. Free the answer with `decomprepair_free`, the search with `decomprepair_search_free`.
#[no_mangle]
pub unsafe extern "C" fn decomprepair_search_new_json(request_ptr: *const u8, request_len: usize, out_len: *mut usize) -> *mut u8 {
    if out_len.is_null() {
        return std::ptr::null_mut();
    }
    *out_len = 0;
    let Some(request) = request_text(request_ptr, request_len) else { return std::ptr::null_mut() };
    let answer = match crate::search::Config::from_json(request) {
        Ok(config) => {
            let handle = search_handles::insert(crate::search::Searcher::new(config));
            crate::value::Value::Map(vec![("handle".into(), crate::value::Value::Int(handle as i64))]).to_json(None)
        }
        Err(message) => search_error(&message),
    };
    into_buffer(answer, out_len)
}

/// The next candidates of search `handle`: up to `n`, as `{"candidates": [{"id", "family", "source", "parent"}], "done", "handoff",
/// "stats"}`. Runs on one of the library's large-stack workers. Free the answer with `decomprepair_free`.
#[no_mangle]
pub unsafe extern "C" fn decomprepair_search_next_json(handle: usize, n: usize, out_len: *mut usize) -> *mut u8 {
    if out_len.is_null() {
        return std::ptr::null_mut();
    }
    *out_len = 0;
    let Some(searcher) = search_handles::get(handle) else { return into_buffer(search_error("no such search"), out_len) };
    let answer = crate::service::on_worker(move || searcher.lock().map(|mut s| s.batch_json(n)).unwrap_or_else(|_| search_error("the search panicked earlier")));
    into_buffer(answer.unwrap_or_else(|| search_error("the search panicked")), out_len)
}

/// Tell search `handle` what candidates scored: `{"id": "<hex>", "score": N|null, "matched": bool}` or an array of them. The answer is
/// `{"done", "best": {"id", "score"}|null, "unknown", "stats"}`. Free it with `decomprepair_free`.
#[no_mangle]
pub unsafe extern "C" fn decomprepair_search_report_json(handle: usize, report_ptr: *const u8, report_len: usize, out_len: *mut usize) -> *mut u8 {
    if out_len.is_null() {
        return std::ptr::null_mut();
    }
    *out_len = 0;
    let Some(report) = request_text(report_ptr, report_len) else { return std::ptr::null_mut() };
    let Some(searcher) = search_handles::get(handle) else { return into_buffer(search_error("no such search"), out_len) };
    let report = report.to_string();
    let answer = crate::service::on_worker(move || searcher.lock().map(|mut s| s.report_json(&report)).unwrap_or_else(|_| search_error("the search panicked earlier")));
    into_buffer(answer.unwrap_or_else(|| search_error("the search panicked")), out_len)
}

/// End search `handle` and release it. Unknown handles are ignored.
#[no_mangle]
pub extern "C" fn decomprepair_search_free(handle: usize) {
    search_handles::remove(handle);
}
