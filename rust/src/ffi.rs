//! C ABI entry point for in-process calls from Python (`_rust_core.py`).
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
    let args: Vec<&str> = if args_str.is_empty() {
        vec![]
    } else {
        args_str.split('\t').collect()
    };
    let prev = crate::modules::fmt::set_raw_utf8(true);
    let res = std::panic::catch_unwind(|| crate::modules::dispatch(name, &args));
    crate::modules::fmt::set_raw_utf8(prev);
    match res {
        Ok(Some(s)) if s != "ni" => {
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
    let args: Vec<&str> = if args_str.is_empty() {
        vec![]
    } else {
        args_str.split('\t').collect()
    };
    let prev = crate::modules::fmt::set_raw_utf8(true);
    let res = std::panic::catch_unwind(|| crate::scan_dispatch::dispatch(name, &args));
    crate::modules::fmt::set_raw_utf8(prev);
    match res {
        Ok(Some(s)) if s != "ni" => {
            let boxed = s.into_bytes().into_boxed_slice();
            *out_len = boxed.len();
            Box::into_raw(boxed) as *mut u8
        }
        _ => std::ptr::null_mut(),
    }
}

/// Free a buffer returned by `decomprepair_dispatch` or `decomprepair_scan_dispatch`.
#[no_mangle]
pub unsafe extern "C" fn decomprepair_free(ptr: *mut u8, len: usize) {
    if !ptr.is_null() {
        drop(Box::from_raw(std::ptr::slice_from_raw_parts_mut(ptr, len)));
    }
}
