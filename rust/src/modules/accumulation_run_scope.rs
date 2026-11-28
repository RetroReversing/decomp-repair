//! accumulation_run_scope.py: a value computed once and added to several totals, wrapped in a one-shot
//! `do { ... } while (0);` scope at depth one and two.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, rstrip, slice, span};
use super::{cs, escape};

const FAMILY: &str = "accumulation_run_scope";
const LIMIT: usize = 6;

/// `variants(source, name, header='')` (`header` is unused by the Python too).
pub fn variants(source: &[char], name: &[char], _header: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let run_rx = re(&format!(
        r"(?<=[;{{}}])(?P<lead>\s*)(?P<run>(?P<d>{IDENT})\s*=\s*(?P<value>[^;{{}}=][^;{{}}]*);(?:\s*{IDENT}\s*\+=\s*(?P=d)\s*;)+)"
    ));
    let (g_run, g_d) = (run_rx.names["run"], run_rx.names["d"]);
    let control = re(r"\b(?:break|continue|goto|return|case|default|asm|__asm__|volatile)\b");
    let mut out = vec![];
    for hit in finditer(&run_rx, &part.clean, part.opening, part.end) {
        let d = group(&part.clean, &hit, g_d);
        let run = group(&part.clean, &hit, g_run);
        let word: String = escape(d).iter().collect();
        if control.search(run, 0).is_some() || re(&format!(r"(?<![\w.>]){word}\b\s*(?:\+\+|--)")).search(run, 0).is_some() {
            continue;
        }
        let function = slice(&part.clean, part.opening, part.end);
        if re_m(&format!(r"^[ \t]*(?:(?:unsigned|signed)\s+)?\w+\s+{word}\s*;")).search(function, 0).is_none() {
            continue;
        }
        let (run_start, run_end) = span(&hit, g_run);
        let before = rstrip(slice(&part.clean, part.opening, run_start));
        if re(r"\bdo\s*\{$").search(before, 0).is_some() {
            continue;
        }
        for depth in 1..=2 {
            let mut wrapped = cs(&"do { ".repeat(depth));
            wrapped.extend_from_slice(run);
            wrapped.extend_from_slice(&cs(&" } while (0);".repeat(depth)));
            out.push((cs(FAMILY), edit(source, &[(run_start, run_end, wrapped)])));
        }
        if out.len() >= LIMIT {
            break;
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "accumulation_run_scope.variants" => Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
