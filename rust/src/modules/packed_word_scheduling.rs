//! packed_word_scheduling.py: an unsigned packed-word store re-spelled with the target's shift order.
//! `None` (keep the Python): `header` is `None` (Python raises).
use super::q_util::*;
use super::{cs, rx};
use crate::pyre::MULTILINE;

const IDENT: &str = r"[A-Za-z_]\w*";
const FAMILY: &str = "packed_word_scheduling";

/// `variants(source, name, arch, asm, header='')`.
pub fn variants(source: &[char], name: &[char], arch: Option<&[char]>, asm: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let pack = rx(&[&cs(&format!(
        r"(?P<lhs>{IDENT}(?:\s*(?:->|\.)\s*{IDENT})+)\s*=\s*\(\s*\(\s*\(\s*(?P<mask>0x[fF][fF]000000[uU]?)\s*\|\s*(?P<low>\(\s*(?P<value>{IDENT})\s*<<\s*8\s*\))\s*\)\s*\|\s*(?P<high>\(\s*(?P=value)\s*<<\s*16\s*\))\s*\)\s*\|\s*(?P=value)\s*\)\s*;"
    ))], 0);
    let shifts = rx(&[&cs(r"\bsll\s+\$\w+,\s*(\$\w+),\s*(?:16|0[xX]10)\s*\n[^\S\n]*sll\s+\$\w+,\s*\1,\s*(?:8|0[xX]0?8)\b")], 0);
    let comment = rx(&[&cs(r"/\*[^\n]*?\*/")], 0);
    if arch != Some(&cs("mips")[..]) || shifts.search(&delete_all(&comment, asm), 0).is_none() {
        return vec![];
    }
    let Some(span) = super::csource::find(source, name) else { return vec![] };
    let clean = super::csource::blank(source);
    let (lhs_i, low_i, high_i, value_i) = (gi(&pack, "lhs"), gi(&pack, "low"), gi(&pack, "high"), gi(&pack, "value"));
    let _ = lhs_i;
    let mut shared = source.to_vec();
    shared.push('\n');
    shared.extend_from_slice(header);
    let mut result = vec![];
    for hit in finditer(&pack, &clean, span.0, span.1) {
        let value = grp(&clean, &hit, value_i).unwrap();
        let v: String = value.iter().collect();
        let prefix = &clean[span.0..hit[0].unwrap()];
        let decl = format!(r"\b(?:u32|unsigned(?:\s+int)?)\s+{v}\s*=");
        let p1 = rx(&[&cs(&format!(r"[;{{}}]\s*{decl}[^;{{}}]+;\s*$"))], 0);
        if p1.search(prefix, 0).is_none() {
            continue;
        }
        let p2 = rx(&[&cs(&format!(r"^\s*#\s*define\s+{v}\b"))], MULTILINE);
        if p2.search(&shared, 0).is_some() {
            continue;
        }
        let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
        let (ls, le) = (hit[2 * low_i].unwrap(), hit[2 * low_i + 1].unwrap());
        let (gs, ge) = (hit[2 * high_i].unwrap(), hit[2 * high_i + 1].unwrap());
        let store = cat(&[&source[hs..ls], &source[gs..ge], &source[le..gs], &source[ls..le], &source[ge..he]]);
        let out = cat(&[&source[..hs], &cs("do { "), &store, &cs(" } while (0);"), &source[he..]]);
        result.push((cs(FAMILY), out));
        if result.len() == 2 {
            break;
        }
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "packed_word_scheduling.variants" => {
            if a[4] == "none" || a[3] == "none" || a[0] == "none" || a[1] == "none" {
                return Some("ni".into());
            }
            let arch = if a[2] == "none" { None } else { Some(text(a[2])) };
            let r = variants(&text(a[0]), &text(a[1]), arch.as_deref(), &text(a[3]), &text(a[4]));
            Some(list(&r, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
