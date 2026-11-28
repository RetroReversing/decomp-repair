//! mips_compare.py: a fixed CP0 Compare write for registered GNU MIPS compilers.
//! `leaf_words` is the check the four fixed-leaf CP0 modules (mips_compare, mips_count, mips_status,
//! mips_status_return_spacing, mips_fcsr) share verbatim in the Python; they call it from here.
use super::{cs, rx};
use crate::scan::py_isspace;

/// `str.splitlines()` (no keepends): the separators Python knows.
pub fn splitlines(t: &[char]) -> Vec<Vec<char>> {
    let mut out = vec![];
    let mut cur = vec![];
    let mut i = 0;
    while i < t.len() {
        let c = t[i];
        if matches!(c, '\n' | '\r' | '\x0b' | '\x0c' | '\x1c' | '\x1d' | '\x1e' | '\u{85}' | '\u{2028}' | '\u{2029}') {
            if c == '\r' && i + 1 < t.len() && t[i + 1] == '\n' {
                i += 1;
            }
            out.push(std::mem::take(&mut cur));
        } else {
            cur.push(c);
        }
        i += 1;
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// Python `str.strip()`.
pub fn strip(t: &[char]) -> &[char] {
    let mut a = 0;
    let mut e = t.len();
    while a < e && py_isspace(t[a]) {
        a += 1;
    }
    while e > a && py_isspace(t[e - 1]) {
        e -= 1;
    }
    &t[a..e]
}

fn hex(t: &[char]) -> Option<u128> {
    let mut v: u128 = 0;
    for &c in t {
        v = v.checked_mul(16)?.checked_add(c.to_digit(16)? as u128)?;
    }
    Some(v)
}

/// The shared front of every fixed CP0 leaf `candidate`: a valid C name, a registered compiler, only encoded lines and
/// labels, and exactly `count` contiguous instruction lines. `Some(Some(words))`: the words; `Some(None)`: Python
/// returns None; `None` (ni): a pc wider than 128 bits, which the Python reads as a big integer.
pub fn leaf_words(asm: &[char], name: &[char], registered: bool, count: usize) -> Option<Option<Vec<u32>>> {
    let ident = rx(&[&cs(r"[A-Za-z_]\w*")], 0);
    match ident.match_at(name, 0) {
        Some(m) if m[1] == Some(name.len()) => {}
        _ => return Some(None),
    }
    if !registered {
        return Some(None);
    }
    let line_ok = rx(
        &[&cs(r"^(?:/\*\s*[0-9A-Fa-f]+\s+[0-9A-Fa-f]+\s+[0-9A-Fa-f]{8}\s*\*/[^\n]*|(?:glabel|endlabel)\s+[A-Za-z_]\w*)$")],
        0,
    );
    for line in splitlines(asm) {
        let s = strip(&line);
        if !s.is_empty() && line_ok.match_at(s, 0).is_none() {
            return Some(None);
        }
    }
    let ins = rx(&[&cs(r"^/\*\s*[0-9A-Fa-f]+\s+([0-9A-Fa-f]+)\s+([0-9A-Fa-f]{8})\s*\*/[^\n]*$")], crate::pyre::MULTILINE);
    let found = ins.find_all(asm);
    if found.len() != count {
        return Some(None);
    }
    let mut pcs = vec![];
    let mut words = vec![];
    for m in &found {
        let (a, e) = (m[2].unwrap(), m[3].unwrap());
        if e - a > 32 {
            return None;
        }
        pcs.push(hex(&asm[a..e])?);
        words.push(hex(&asm[m[4].unwrap()..m[5].unwrap()])? as u32);
    }
    for (k, pc) in pcs.iter().enumerate() {
        if pcs[0].checked_add(4 * k as u128) != Some(*pc) {
            return Some(None);
        }
    }
    Some(Some(words))
}

pub const HEADER: &str = "#ifndef DECOMP_MIPS_WRITE_COMPARE\n#define DECOMP_MIPS_WRITE_COMPARE\n#define __builtin_mips_write_compare(value) __asm__ volatile(\"mtc0 %0,$11\" : : \"r\"((unsigned int)(value)) : \"memory\")\n#endif\n";

pub fn header() -> Vec<char> {
    cs(HEADER)
}

/// `Some(None)`: Python None; outer `None`: left to the Python (a pc over 128 bits).
pub fn candidate(asm: &[char], name: &[char], registered: bool) -> Option<Option<Vec<char>>> {
    let words = match leaf_words(asm, name, registered, 3)? {
        Some(w) => w,
        None => return Some(None),
    };
    if words != [0x40845800, 0x03e00008, 0] {
        return Some(None);
    }
    let mut out = cs("void ");
    out.extend_from_slice(name);
    out.extend(cs("(unsigned int value) { __builtin_mips_write_compare(value); }\n"));
    Some(Some(out))
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "mips_compare.header" => Some(s(&header())),
        "mips_compare.candidate" => {
            Some(candidate(&text(a[0]), &text(a[1]), boolean(a[2])).map_or("ni".into(), |r| opt(r, |v| s(&v))))
        }
        _ => None,
    }
}
