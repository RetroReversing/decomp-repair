//! Regex differential runner: per line `flags<TAB>pattern-hex<TAB>text-hex<TAB>pos`, prints `err`, `none`, or
//! `m:s,e s,e -` (one `s,e` per group, `-` for a group that did not take part). tests/golden.rs replays the recorded corpus (tests/golden/regex) through it.
use decomprepair_core::pyre::Regex;
use std::io::{BufRead, Write};

fn text(a: &str) -> Vec<char> {
    if a == "-" { return vec![]; }
    a.split('.').map(|h| char::from_u32(u32::from_str_radix(h, 16).unwrap()).unwrap()).collect()
}

fn main() {
    let out = std::io::stdout();
    let mut out = std::io::BufWriter::new(out.lock());
    let mut cache: Option<(String, Option<Regex>)> = None;
    for line in std::io::stdin().lock().lines() {
        let line = line.unwrap();
        let f: Vec<&str> = line.split('\t').collect();
        let key = format!("{}\t{}", f[0], f[1]);
        if cache.as_ref().map(|c| c.0 != key).unwrap_or(true) {
            cache = Some((key, Regex::new(&text(f[1]), f[0].parse().unwrap()).ok()));
        }
        let Some(rx) = cache.as_ref().unwrap().1.as_ref() else {
            writeln!(out, "err").unwrap();
            continue;
        };
        let t = text(f[2]);
        let r = match rx.search(&t, f[3].parse().unwrap()) {
            None => "none".to_string(),
            Some(c) => {
                let mut parts = vec![];
                for g in 0..=rx.groups {
                    parts.push(match (c[2 * g], c[2 * g + 1]) {
                        (Some(s), Some(e)) => format!("{s},{e}"),
                        _ => "-".to_string(),
                    });
                }
                format!("m:{}", parts.join(" "))
            }
        };
        writeln!(out, "{r}").unwrap();
    }
}
