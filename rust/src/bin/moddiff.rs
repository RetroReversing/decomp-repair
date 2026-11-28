//! Module differential runner: per line `module.function<TAB>arg...` (encodings in modules/fmt.rs), prints one answer per
//! line (`ni` = keep the Python). tests/module_diff.py drives it.
use decomprepair_core::modules::dispatch;
use std::io::{BufRead, Write};

fn main() {
    if std::env::var("MODDIFF_TRACE").is_err() { std::panic::set_hook(Box::new(|_| {})); } // the answer line carries the message
    let out = std::io::stdout();
    let mut out = std::io::BufWriter::new(out.lock());
    for line in std::io::stdin().lock().lines() {
        let line = line.unwrap();
        let f: Vec<&str> = line.split('\t').collect();
        // None: a function that is not ported, or one whose dispatch hands a case back with `?`. Both answer `ni` (keep the
        // Python); tests/module_diff.py warns when a function hands back every case, which is what a missing arm looks like.
        let args: Vec<&str> = f[1..].to_vec();
        let name = f[0];
        // A panic is a bug in a port or its argument decoding: report it as a case answer ("panic: ...") so one bad case
        // does not hide every other case of the function, and tests/module_diff.py shows it as a mismatch.
        let r = match std::panic::catch_unwind(|| dispatch(name, &args)) {
            Ok(r) => r.unwrap_or_else(|| "ni".to_string()),
            Err(e) => format!("panic: {}", e.downcast_ref::<String>().cloned().or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_default().replace('\n', " ")),
        };
        writeln!(out, "{r}").unwrap();
    }
}
