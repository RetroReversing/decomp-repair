//! call_evidence.py: direct call operands in saved target assembly.
use super::{cs, escape, rx};
use crate::pyre::{DOTALL, IGNORECASE, MULTILINE};
use crate::scan::py_isspace;

fn remove(re: &crate::pyre::Regex, t: &[char]) -> Vec<char> {
    let mut out = vec![];
    let mut last = 0;
    for m in re.find_all(t) {
        let (s, e) = (m[0].unwrap(), m[1].unwrap());
        out.extend_from_slice(&t[last..s]);
        last = e;
    }
    out.extend_from_slice(&t[last..]);
    out
}

fn strip(t: &[char]) -> &[char] {
    let mut s = 0;
    let mut e = t.len();
    while s < e && py_isspace(t[s]) {
        s += 1;
    }
    while e > s && py_isspace(t[e - 1]) {
        e -= 1;
    }
    &t[s..e]
}

/// `direct(assembly, names, address=None)`. `None` (left to the Python): a branch target whose hex digits exceed 128 bits.
pub fn direct(assembly: &[char], names: &[Vec<char>], address: Option<isize>) -> Option<bool> {
    let c1 = remove(&rx(&[&cs(r"/\*.*?\*/")], DOTALL), assembly);
    let clean = remove(&rx(&[&cs(r"#.*$|//.*$")], MULTILINE), &c1);
    let call = rx(
        &[&cs(r"^\s*(?:[0-9a-fx]+:\s*(?:[0-9a-f]{2,8}\s+)*)?(?:jal|jalx|bal|blx?(?:eq|ne|cs|cc|mi|pl|vs|vc|hi|ls|ge|lt|gt|le|al)?(?:\.[nw])?|bla|call[lq]?|jmp|j|b)\s+([^;#\n]+)")],
        IGNORECASE | MULTILINE,
    );
    let tokens_re = rx(&[&cs(r"(?<!\w)(?:0x[0-9a-f]+|[0-9a-f]{8})(?!\w)")], IGNORECASE);
    for hit in call.find_all(&clean) {
        let operand = strip(&clean[hit[2].unwrap()..hit[3].unwrap()]);
        if operand.first().map_or(false, |&c| c == '*' || c == '[') {
            continue;
        }
        for name in names {
            if name.is_empty() {
                continue;
            }
            let pat = rx(&[&cs(r"(?<![\w.])"), &escape(name), &cs(r"(?![\w.])")], 0);
            if pat.search(operand, 0).is_some() {
                return Some(true);
            }
        }
        if let Some(addr) = address {
            for m in tokens_re.find_all(operand) {
                let tok: String = operand[m[0].unwrap()..m[1].unwrap()].iter().collect();
                let digits = if tok.len() >= 2 && (tok.starts_with("0x") || tok.starts_with("0X")) { &tok[2..] } else { &tok[..] };
                let v = u128::from_str_radix(digits, 16).ok()?;
                if addr >= 0 && v == addr as u128 {
                    return Some(true);
                }
            }
        }
    }
    Some(false)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "call_evidence.direct" => {
            let asm = if a[0] == "none" { vec![] } else { text(a[0]) };
            let names: Vec<Vec<char>> = items(a[1]).iter().map(|n| text(n)).collect();
            let addr = if a[2] == "none" { None } else { Some(int(a[2])) };
            Some(direct(&asm, &names, addr).map_or("ni".into(), b))
        }
        _ => None,
    }
}
