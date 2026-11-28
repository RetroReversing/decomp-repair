//! mips_entry_loops.py: reconstruct short KMC loops whose back edge names the function entry.
//! Domain: `applies` and `candidate` answer `None` (keep the Python) for an `asm` with a non-ASCII digit after `$` or in a
//! hexadecimal operand (the helpers `abi_register_names`/`normalized_integer_lines` refuse those), a non-ASCII `.L` label or
//! a non-ASCII branch byte, and for a `byte` of more than 128 bits.
use super::integer_repair_support::IDENT;
use super::mips::{abi_register_names, normalized_integer_lines};
use super::mips_returns::instructions;
use super::pattern_repairs::{re, re_m};
use super::wave3_m_util::{fullmatch, grp};
use super::{cs, escape};

type Text = Vec<char>;

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Scan,
    Poll,
}

struct Matched {
    kind: Kind,
    /// SCAN: the `xori` byte text; POLL: the symbol.
    first: Text,
    target: Text,
}

fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// `_match(asm)`: `Err(())` is the `None` (keep-Python) domain, `Ok(None)` no match.
fn matched(asm: &[char]) -> Result<Option<Matched>, ()> {
    let has = |w: &str| st(asm).contains(w);
    if !has("bnel") && !has("bnez") {
        return Ok(None);
    }
    let named = abi_register_names(asm).ok_or(())?;
    let lines = normalized_integer_lines(&instructions(&named)).ok_or(())?;
    let text: Text = lines.join(&'\n');
    let word = re(r"/\*\s*[0-9A-Fa-f]+\s+([0-9A-Fa-f]{8})\s+([0-9A-Fa-f]{8})\s*\*/");
    let mut encoded: Vec<(u64, u64)> = vec![];
    for m in word.find_all(asm) {
        let h = |n: usize| u64::from_str_radix(&st(grp(asm, &m, n).unwrap()), 16).map_err(|_| ());
        encoded.push((h(1)?, h(2)?));
    }
    if encoded.is_empty() {
        return Ok(None);
    }
    let start = encoded[0].0;
    if encoded.iter().enumerate().any(|(i, (a, _))| *a != start + i as u64 * 4) {
        return Ok(None);
    }
    let scan = format!(
        r"lb \$v0, (?:0)?\(\$a0\)\nsltu \$v1, \$a0, \$a1\nxori \$v0, \$v0, (\d+)\nsltu \$v0, \$zero, \$v0\nand \$v0, \$v0, \$v1\nbnel \$v0, \$zero, ({IDENT}|\.L\w+)\naddiu \$a0, \$a0, 1\njr \$ra\naddu \$v0, \$a0, \$zero"
    );
    let poll = format!(
        r"lui \$v0, %hi\(({IDENT})\)\nlw \$v0, %lo\(\1\)\(\$v0\)\nbnez \$v0, ({IDENT}|\.L\w+)\nnop\njr \$ra\nnop"
    );
    let newlines = text.iter().filter(|&&c| c == '\n').count();
    for (pattern, kind, branch, opcode) in [(scan, Kind::Scan, 5usize, 0x5440_0000u64), (poll, Kind::Poll, 2, 0x1440_0000)] {
        let Some(m) = fullmatch(&[&cs(&pattern)], 0, &text) else { continue };
        if encoded.len() != newlines + 1 {
            continue;
        }
        let (address, w) = encoded[branch];
        let delta = (w & 0xFFFF) as i64 - if w & 0x8000 != 0 { 0x10000 } else { 0 };
        if w & 0xFFFF_0000 != opcode || address as i64 + 4 + 4 * delta != start as i64 {
            continue;
        }
        let (first, target) = (grp(&text, &m, 1).unwrap().to_vec(), grp(&text, &m, 2).unwrap().to_vec());
        if target.starts_with(&['.', 'L']) {
            if !target.iter().all(|c| c.is_ascii()) {
                return Err(());
            }
            if st(&target).to_uppercase() != format!(".L{start:08X}") {
                continue;
            }
        }
        if kind == Kind::Scan {
            if !first.iter().all(|c| c.is_ascii_digit()) {
                return Err(());
            }
            let byte = st(&first).parse::<u128>().map_err(|_| ())?;
            if byte > 127 || encoded[2].1 != (0x3842_0000u64 | byte as u64) {
                continue;
            }
        }
        return Ok(Some(Matched { kind, first, target }));
    }
    Ok(None)
}

/// `applies(asm)`; `None`: see the domain note at the top.
pub fn applies(asm: &[char]) -> Option<bool> {
    matched(asm).ok().map(|m| m.is_some())
}

/// `candidate(asm, name, header='')`: `Some(None)` is the Python `None`; the outer `None` the keep-Python domain.
pub fn candidate(asm: &[char], name: &[char], header: &[char]) -> Option<Option<Text>> {
    let Some(m) = matched(asm).ok()? else { return Some(None) };
    let ident = format!(r"(?:{IDENT})\Z");
    if fullmatch(&[&cs(&ident)], 0, name).is_none() || re(&format!(r"\b{}\s*\(", st(&escape(name)))).search(header, 0).is_some() {
        return Some(None);
    }
    let n = st(name);
    if m.target != name && !m.target.starts_with(&['.', 'L']) {
        return Some(None);
    }
    let _ = re_m;
    let out = if m.kind == Kind::Scan {
        format!(
            "s8 *{n}(s8 *cursor, u32 end) {{\n    while ((*cursor != {}) & ((u32)cursor < end)) {{\n        cursor++;\n    }}\n    return cursor;\n}}",
            st(&m.first)
        )
    } else {
        let symbol = st(&m.first);
        if symbol == n || re(&format!(r"\b{symbol}\b")).search(header, 0).is_some() {
            return Some(None);
        }
        format!("extern volatile s32 {symbol};\n\nvoid {n}(void) {{\n    do {{\n    }} while ({symbol} != 0);\n}}")
    };
    Some(Some(cs(&out)))
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "mips_entry_loops.applies" => Some(match applies(&text(a[0])) {
            Some(v) => b(v),
            None => "ni".into(),
        }),
        "mips_entry_loops.candidate" => Some(match candidate(&text(a[0]), &text(a[1]), &text(a[2])) {
            Some(v) => opt(v, |t| s(&t)),
            None => "ni".into(),
        }),
        _ => None,
    }
}
