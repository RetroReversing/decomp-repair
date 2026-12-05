//! hardware_operation_repairs.py: recognize a fixed supported hardware operation (MIPS `break 9`), never infer streams.
use super::csource::{blank, find};
use super::{cs, rx};
use crate::pyre::MULTILINE;
use crate::scan::py_isspace;

const FAMILY: &str = "mips_debug_break";

fn contains(t: &[char], p: &str) -> bool {
    let p = cs(p);
    t.windows(p.len()).any(|w| w == &p[..])
}

fn has_break9(asm: &[char]) -> bool {
    rx(&[&cs(r"\bbreak\s+(?:9|0x0*9)\b")], 0).search(asm, 0).is_some()
}

/// `variants(source, name, arch='', asm='')`: `[(family, source)]` or `[]`.
pub fn variants(source: &[char], name: &[char], arch: &[char], asm: &[char]) -> Vec<(String, Vec<char>)> {
    if arch != &cs("mips")[..] || !has_break9(asm) {
        return vec![];
    }
    let Some((a, b)) = find(source, name) else { return vec![] };
    let clean = blank(source);
    if rx(&[&cs(r"^\s*#\s*define\s+M2C_BREAK\b")], MULTILINE).search(&clean, 0).is_some() {
        return vec![];
    }
    let re = rx(&[&cs(r"\bM2C_BREAK\s*\(\s*(?:9|0x0*9)[uU]?\s*\)\s*;")], 0);
    let hits = re.find_all(&clean[a..b]);
    if hits.is_empty() {
        return vec![];
    }
    let mut out = source.to_vec();
    for h in hits.iter().rev() {
        let (s, e) = (a + h[0].unwrap(), a + h[1].unwrap());
        let mut n = out[..s].to_vec();
        n.extend(cs("__builtin_mips_debug_break();"));
        n.extend_from_slice(&out[e..]);
        out = n;
    }
    vec![(FAMILY.to_string(), out)]
}

/// `hints(source, asm, arch, rows=None)`; each row is a list of strings (only rows of three items matter).
pub fn hints(source: &[char], asm: &[char], arch: &[char], rows: &[Vec<Vec<char>>]) -> Vec<String> {
    if arch != &cs("mips")[..] {
        return vec![];
    }
    let mut result = vec![];
    if has_break9(asm) && !contains(&blank(source), "__builtin_mips_debug_break") {
        result.push("The target contains BREAK 9. A fixed __builtin_mips_debug_break() compatibility intrinsic \
is available with gcc-2.7.2-kmc; it may resume and is not noreturn. Preserve its original \
control-flow position. M2C_BREAK(9) can be repaired locally. Other compiler packs need \
explicit support; ordinary unknown builtins can become external calls. Diagnose this \
missing operation before compiler sweeps or padding/scheduling edits.".to_string());
    }
    let skip = ["nop", "b", "beq", "bne", "j"];
    let any = rows.iter().any(|r| {
        if r.len() != 3 || r[0] != cs("<") { return false; }
        let first = r[1].split(|c| py_isspace(*c)).find(|p| !p.is_empty());
        match first {
            None => false,
            Some(w) => !skip.iter().any(|k| w == &cs(k)[..]),
        }
    });
    if any {
        result.push("A target-only non-NOP operation remains. Check the earliest missing operation before \
chasing downstream branch offsets: an extra mask or padding instruction elsewhere may \
lower the scalar score without restoring the operation. Structural alternatives remain \
search hypotheses; only the normal byte-exact judge proves a match.".to_string());
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "hardware_operation_repairs.variants" => Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2]), &text(a[3])), |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
        "hardware_operation_repairs.hints" => {
            let rows: Vec<Vec<Vec<char>>> = if a[3] == "none" { vec![] } else {
                items(a[3]).iter().map(|r| items(r).iter().map(|x| text(x)).collect()).collect()
            };
            Some(list(&hints(&text(a[0]), &text(a[1]), &text(a[2]), &rows), |h| s(&cs(h))))
        }
        _ => None,
    }
}
