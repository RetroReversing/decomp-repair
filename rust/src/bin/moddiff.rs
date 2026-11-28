//! Module differential runner: per line `module.function<TAB>arg...` (encodings in modules/fmt.rs), prints one answer per
//! line (`ni` = keep the Python). tests/module_diff.py drives it.
use decomprepair_core::modules::dispatch;
use std::io::{BufRead, Write};

fn main() {
    let out = std::io::stdout();
    let mut out = std::io::BufWriter::new(out.lock());
    for line in std::io::stdin().lock().lines() {
        let line = line.unwrap();
        let f: Vec<&str> = line.split('\t').collect();
        let r = dispatch(f[0], &f[1..]).unwrap_or_else(|| panic!("unknown function {}", f[0]));
        writeln!(out, "{r}").unwrap();
    }
}
