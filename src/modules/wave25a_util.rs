//! Helpers shared by the wave-25 batch A modules: the `flags` argument of the `-mgp32` family (`masked_object_offset`,
//! `coordinate_assignment_order`), decoded as `commute_row_address` does.
use super::fmt::{items, text};
use super::{cs, wave21a_util::Text};

fn split_ws(t: &[char]) -> Vec<Text> {
    let mut out: Vec<Text> = vec![];
    let mut cur = vec![];
    for &c in t {
        if crate::scan::py_isspace(c) {
            if !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
        } else {
            cur.push(c);
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// `x.startswith(('-D', '-include', '-imacros', '-Wp,', '-Xpreprocessor', '@', '-mgp64')) or (x.startswith('-mabi') and
/// x not in ('-mabi=32', '-mabi=o32'))`.
pub fn bad_flag(f: &[char]) -> bool {
    let starts = |p: &str| f.starts_with(&cs(p));
    ["-D", "-include", "-imacros", "-Wp,", "-Xpreprocessor", "@", "-mgp64"].iter().any(|p| starts(p))
        || (starts("-mabi") && f != cs("-mabi=32").as_slice() && f != cs("-mabi=o32").as_slice())
}

pub fn is_ffi(a: &[&str]) -> bool {
    a.iter().any(|s| s.starts_with("u:") || s.contains("[u:") || s.contains(",u:"))
}

/// The Python prologue `flags = flags.split() if isinstance(flags, str) else list(flags or ()); if '-mgp32' not in flags or
/// any(bad_flag(x) for x in flags): return []`, for the flags argument at `a[at]` (absent: `None`). `Err(answer)` is the
/// final answer (`[]`, or `ni` when Python would raise on a non-string flag that `any` reaches).
pub fn mips_flags(a: &[&str], at: usize) -> Result<Vec<Text>, String> {
    let ffi = is_ffi(a);
    let mgp32 = cs("-mgp32");
    let none = || Err("[]".to_string());
    let flags: Vec<Text> = if a.len() <= at || a[at] == "none" || (ffi && a[at] == "0") {
        return none();
    } else if a[at].starts_with('[') {
        let raw: Vec<Option<Text>> = items(a[at])
            .into_iter()
            .map(|i| if i == "none" || i.starts_with('[') || (ffi && !i.starts_with("u:")) { None } else { Some(text(i)) })
            .collect();
        if !raw.iter().any(|x| x.as_ref() == Some(&mgp32)) {
            return none();
        }
        let mut out = Vec::with_capacity(raw.len());
        for item in raw {
            let Some(t) = item else { return Err("ni".into()) };
            if bad_flag(&t) {
                return none();
            }
            out.push(t);
        }
        out
    } else if ffi && !a[at].starts_with("u:") {
        return Err("ni".into());
    } else {
        split_ws(&text(a[at]))
    };
    if !flags.iter().any(|f| *f == mgp32) || flags.iter().any(|f| bad_flag(f)) {
        return none();
    }
    Ok(flags)
}

/// The text argument at `a[at]`, `None` when Python would see `None` (or a non-string) there.
pub fn text_arg(a: &[&str], at: usize) -> Option<Text> {
    if a.len() <= at || a[at] == "none" || (is_ffi(a) && !a[at].starts_with("u:")) { None } else { Some(text(a[at])) }
}
