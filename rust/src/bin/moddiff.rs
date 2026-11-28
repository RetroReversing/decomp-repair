//! Module differential runner: per line `module.function<TAB>arg...` (text args are hex code points joined by `.`, `-` is
//! empty; ints decimal), prints one answer per line (`ni` = use the Python). tests/module_diff.py drives it.
use decomprepair_core::modules::*;
use std::io::{BufRead, Write};

fn text(a: &str) -> Vec<char> {
    if a == "-" { return vec![]; }
    a.split('.').map(|h| char::from_u32(u32::from_str_radix(h, 16).unwrap()).unwrap()).collect()
}
fn int(a: &str) -> isize { a.parse().unwrap() }

fn main() {
    let out = std::io::stdout();
    let mut out = std::io::BufWriter::new(out.lock());
    for line in std::io::stdin().lock().lines() {
        let line = line.unwrap();
        let f: Vec<&str> = line.split('\t').collect();
        let r = match f[0] {
            "float_local_safety.unshadowed" => {
                let names: Vec<Vec<char>> = f[4..].iter().map(|n| text(n)).collect();
                float_local_safety::unshadowed(&text(f[1]), int(f[2]), int(f[3]), &names)
                    .map_or("ni".to_string(), |b| format!("b:{}", b as u8))
            }
            other => panic!("unknown function {other}"),
        };
        writeln!(out, "{r}").unwrap();
    }
}
