//! init_store_before_loads.py: a zero store from a record's initialisation run moved ahead of the run's first loads.
//! `REPAIR` (the registry record: families, needs) stays in the Python; `variants` is ported whole.
use super::{cs, escape, rx};

pub const FAMILY: &str = "init_store_before_loads";
pub const LIMIT: usize = 12;

const STORE: &str = r"(?m)^[ \t]*\*\(\((?:u8|s8|u16|s16|u32|s32|void \*\*) \*\) \(\(\(char \*\) (\w+)\) \+ 0x[0-9A-Fa-f]+\)\) = (?:0|0U|0x[0-9A-Fa-f]+U?|\d+U?|NULL);[ \t]*\n";

/// `variants(source, name=None, header=None)`: (family, text) children; `name` and `header` are not read.
pub fn variants(source: &[char]) -> Vec<(String, Vec<char>)> {
    let mut out = vec![];
    let stores = rx(&[&cs(STORE)], 0).find_all(source);
    for store in &stores {
        let (s0, s1) = (store[0].unwrap(), store[1].unwrap());
        let base = &source[store[2].unwrap()..store[3].unwrap()];
        let mut start = s0;
        loop {
            // source.rfind('\n', 0, start - 1) + 1; a start of 0 has no earlier line
            if start == 0 {
                break;
            }
            let prev = source[..start - 1].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
            let line = &source[prev..start];
            let text: String = line.iter().collect();
            if text.chars().all(crate::scan::py_isspace) || text.contains('{') || text.contains('}') || text.contains("if") || text.contains("for") {
                break;
            }
            start = prev;
        }
        let load = rx(
            &[
                &cs(r"(?m)^[ \t]*\w+ = \*\(\((?:u8|s8|u16|s16|u32|s32) \*\) \(\(\(char \*\) "),
                &escape(base),
                &cs(r"\) \+ 0x[0-9A-Fa-f]+\)\);[ \t]*\n"),
            ],
            0,
        );
        let loads = load.find_all(&source[start..s0]);
        let first = match loads.first() {
            Some(m) => m[0].unwrap(),
            None => continue,
        };
        let at = start + first;
        let mut text = source[..at].to_vec();
        text.extend_from_slice(&source[s0..s1]);
        text.extend_from_slice(&source[at..s0]);
        text.extend_from_slice(&source[s1..]);
        if text != source {
            out.push((FAMILY.to_string(), text));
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
        "init_store_before_loads.variants" => {
            Some(list(&variants(&text(a[0])), |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
