//! guard_xor_reuse.py: reuse a computed XOR in a branch-local equality test.
use super::csource::{blank, find};
use super::wave3_m_util::*;
use super::{cs, escape, rx};
use crate::pyre::{IGNORECASE, MULTILINE};

const FAMILY: &str = "guard_xor_reuse";
const ID: &str = r"[A-Za-z_]\w*";
const NUM: &str = r"(?:0[xX][\da-fA-F]+|[1-9]\d*|0)";

/// `variants(source, name, arch, asm, header='')`.
pub fn variants(source: &[char], name: &[char], arch: &[char], asm: &[char], header: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    if arch != cs("mips").as_slice() { return vec![]; }
    let Some(sp) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let asm = sub(&rx(&[&cs(r"/\*[^\n]*?\*/")], 0), &[], asm, 0);
    let both = join(&[source, &cs("\n"), header]);
    let mac = rx(&[&cs(&format!(r"^\s*#\s*define\s+({ID})\b"))], MULTILINE);
    let macros: Vec<Vec<char>> = mac.find_all(&both).iter().map(|c| grp(&both, c, 1).unwrap().to_vec()).collect();
    let pattern = format!(
        r"\b(?P<diff>{ID})\s*=\s*(?P<key>{ID})\s*\^\s*(?P<mask>{NUM})\s*;\s*if\s*\(\s*(?P=key)\s*==\s*{NUM}\s*\)\s*{{\s*{ID}\s*=\s*(?P<test>(?P=key)\s*!=\s*(?P<compare>{NUM}))\s*;"
    );
    let pat = rx(&[&cs(&pattern)], 0);
    for hit in finditer(&pat, &clean, sp.0, sp.1) {
        let (mask_t, cmp_t) = (grp(&clean, &hit, 3).unwrap(), grp(&clean, &hit, 5).unwrap());
        // mask NUM is `0x..`, a decimal without a leading zero, or 0: never raises
        let (mask, compare) = (int0(mask_t).unwrap(), int0(cmp_t).unwrap());
        let Some(mask) = mask else { continue };
        if !(0 < mask && mask <= 0xffff) || Some(mask) != compare { continue; }
        let (diff, key) = (grp(&clean, &hit, 1).unwrap(), grp(&clean, &hit, 2).unwrap());
        if diff == key || macros.iter().any(|m| m.as_slice() == diff || m.as_slice() == key) { continue; }
        let prefix = &clean[sp.0..hit[0].unwrap()];
        let kind = r"(?:s32|u32|int|unsigned(?:\s+int)?)";
        let declared = |v: &[char]| {
            let v: String = v.iter().collect();
            rx(&[&cs(&format!(r"^\s*{kind}\s+{v}\s*;"))], MULTILINE).search(prefix, 0).is_some()
        };
        if !declared(diff) || !declared(key) { continue; }
        let evidence = format!(
            r"\bxori\s+(\$\w+),\s*\$\w+,\s*(?:{mask}|0[xX]0*{mask:x})\s*\n(?:[^\n]*\n){{0,8}}?\s*sltu\s+\$\w+,\s*\$zero,\s*\1\b"
        );
        if rx(&[&cs(&evidence)], IGNORECASE).search(&asm, 0).is_some() {
            let (a, b) = span(&hit, 4);
            return vec![(cs(FAMILY), join(&[&source[..a], diff, &cs(" != 0"), &source[b..]]))];
        }
    }
    let _ = escape;
    vec![]
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "guard_xor_reuse.variants" => {
            let header = if a.len() > 4 { text(a[4]) } else { vec![] };
            let r = variants(&text(a[0]), &text(a[1]), &text(a[2]), &text(a[3]), &header);
            Some(list(&r, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
