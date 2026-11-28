//! scoped_cursor_entry.py: a loop cursor setup wrapped in its own `do { } while (0)` scope.
//! `None`: the Python raises or reads a number this twin cannot hold (an offset beyond 128 bits).
use super::jutil::*;
use super::{cs, csource, rx};
use crate::pyre::{Regex, IGNORECASE};
use crate::scan::py_isspace;

const FAMILY: &str = "scoped_cursor_entry";
const ID: &str = r"[A-Za-z_]\w*";

fn cursor() -> Regex {
    let p = format!(
        r"\b(?P<cursor>{ID})\s*=\s*\(\s*{ID}\s*\*\s*\*\s*\)\s*\(\s*{ID}\s*\+\s*(?P<offset>0[xX][\da-fA-F]+|[1-9]\d*)\s*\)\s*;(?=\s*(?P<label>{ID})\s*:\s*{ID}\s*=\s*\(\s*{ID}\s*\*\s*\)\s*\(\s*\*\s*(?P=cursor)\s*\)\s*;)"
    );
    rx(&[&cs(&p)], 0)
}

/// `re.sub(r'/\*[^\n]*?\*/', '', asm)`.
pub fn strip_comments(asm: &[char]) -> Vec<char> {
    let re = rx(&[&cs(r"/\*[^\n]*?\*/")], 0);
    let mut out = vec![];
    let mut at = 0;
    for m in re.find_all(asm) {
        out.extend_from_slice(&asm[at..m[0].unwrap()]);
        at = m[1].unwrap();
    }
    out.extend_from_slice(&asm[at..]);
    out
}

/// `variants(source, name, arch, asm)`; `arch` None is not mips.
pub fn variants(source: &[char], name: &[char], arch: Option<&[char]>, asm: &[char]) -> Option<Vec<(Vec<char>, Vec<char>)>> {
    if arch != Some(cs("mips").as_slice()) {
        return Some(vec![]);
    }
    let Some(span) = csource::find(source, name) else { return Some(vec![]) };
    let clean = csource::blank(source);
    let assembly = strip_comments(asm);
    let re = cursor();
    for hit in finditer(&re, &clean, span.0 as isize, span.1) {
        let (a, b) = (hit[0].unwrap(), hit[1].unwrap());
        let mut head = sl(&clean, span.0, a);
        while let Some(&c) = head.last() {
            if py_isspace(c) { head = &head[..head.len() - 1]; } else { break; }
        }
        if !matches!(head.last(), Some(';') | Some('{') | Some('}')) {
            continue;
        }
        let label = named(&re, &clean, &hit, "label").unwrap();
        let goto = rx(&[&cs(r"\bgoto\s+"), label, &cs(r"\s*;")], 0);
        if goto.search(sl(&clean, b, span.1), 0).is_none() {
            continue;
        }
        let offset = int0(named(&re, &clean, &hit, "offset").unwrap())?;
        let evidence = format!(
            r"\baddiu\s+(\$s[0-7]),\s*\$s[0-7],\s*(?:{offset}|0[xX]0*{offset:x})\s*\n(?:\s*\.\w+:\s*\n)?\s*lw\s+\$\w+,\s*(?:0[xX]0|0)?\(\1\)"
        );
        if rx(&[&cs(&evidence)], IGNORECASE).search(&assembly, 0).is_some() {
            let child = join(&[&source[..a], &cs("do { "), &source[a..b], &cs(" } while (0);"), &source[b..]]);
            return Some(vec![(cs(FAMILY), child)]);
        }
    }
    Some(vec![])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    match name {
        "scoped_cursor_entry.variants" => {
            let arch = opt_text(a[2]);
            Some(variants_out(variants(&super::fmt::text(a[0]), &super::fmt::text(a[1]), arch.as_deref(), &super::fmt::text(a[3]))))
        }
        _ => None,
    }
}
