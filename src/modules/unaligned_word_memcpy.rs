//! unaligned_word_memcpy.py: m2c's unaligned four-byte copy, written as the `__builtin_memcpy` it came from.
use super::csource::{blank, find};
use super::pattern_repairs::{close_paren, finditer, group, lstrip, re, span};
use super::wave5_l_util::*;
use super::{cs, rx};
use crate::pyre::DOTALL;

const LIMIT: usize = 6;
const FAMILY: &str = "unaligned_word_memcpy";

fn strip_t(t: &[char]) -> &[char] {
    super::csource::strip(t)
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(sp) = find(source, name) else { return vec![] };
    if !super::pattern_repairs::contains(source, "M2C_UNALIGNED32") {
        return vec![];
    }
    let clean = blank(source);
    let Some(opening) = clean.iter().skip(sp.0).position(|&c| c == '{').map(|k| k + sp.0) else { return vec![] };
    let mark = re(r"=\s*M2C_UNALIGNED32\s*\(");
    let semi = re(r"\s*;");
    let mut edits: Vec<(usize, usize, Text)> = vec![];
    // (start, end, destination, origin) of each copy, for the joined form.
    let mut copies: Vec<(usize, usize, Text, Text)> = vec![];
    for hit in finditer(&mark, &clean, opening, sp.1) {
        let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
        // max of rfind results (each -1 when absent), plus one
        let best = [';', '{', '}'].iter().map(|&m| rfind_in(&clean, m, opening, hs)).max().unwrap();
        let mut begin = (best + 1) as usize;
        let seg = &clean[begin..hs];
        begin += seg.len() - lstrip(seg).len();
        let end = match close_paren(&clean, he - 1) {
            Some(e) if e != 0 => e,
            _ => continue,
        };
        let Some(sc) = semi.match_at(&clean, end) else { continue };
        let to = address(strip_t(&source[begin..hs]), &clean);
        let origin = address(strip_t(&source[he..end - 1]), &clean);
        if let (Some(to), Some(origin)) = (to, origin) {
            copies.push((begin, sc[1].unwrap(), to.clone(), origin.clone()));
            let mut t = cs("__builtin_memcpy((char *) ");
            t.extend(to);
            t.extend(cs(", (char *) "));
            t.extend(origin);
            t.extend(cs(", 4);"));
            edits.push((begin, sc[1].unwrap(), t));
        }
    }
    if edits.is_empty() {
        return vec![];
    }
    let mut groups: Vec<Vec<usize>> = vec![(0..edits.len()).collect()];
    if edits.len() > 1 {
        for k in 0..edits.len() {
            groups.push(vec![k]);
        }
    }
    let mut out = vec![];
    if let Some(child) = joined(source, &copies) {
        out.push((FAMILY.to_string(), child));
    }
    for g in groups.into_iter().take(LIMIT) {
        let mut child = source.to_vec();
        for &k in g.iter().rev() {
            let (b, e, t) = &edits[k];
            let mut n = child[..*b].to_vec();
            n.extend_from_slice(t);
            n.extend_from_slice(&child[*e..]);
            child = n;
        }
        out.push((FAMILY.to_string(), child));
    }
    out
}

/// Adjacent copies of consecutive words between the same two bases, written as one byte-aligned struct copy: an
/// IDO `-O1` function copying eight bytes with `lwl`/`lwr` scored 564 word by word and 0 as one `u8 b[8]` struct.
fn joined(source: &[char], copies: &[(usize, usize, Text, Text)]) -> Option<Text> {
    let split = re(r"\(\(char \*\) \((.*)\) \+ (-?(?:0[xX][0-9A-Fa-f]+|\d+))\)\Z");
    let parse = |a: &[char]| -> Option<(Text, i64)> {
        let m = split.match_at(a, 0)?;
        let n: String = group(a, &m, 2).iter().collect();
        let n = n.strip_prefix("0x").map_or_else(|| n.parse().ok(), |h| i64::from_str_radix(h, 16).ok())?;
        Some((group(a, &m, 1).to_vec(), n))
    };
    let parts: Vec<Option<((Text, i64), (Text, i64))>> = copies.iter().map(|c| Some((parse(&c.2)?, parse(&c.3)?))).collect();
    let mut edits: Vec<(usize, usize, Text)> = vec![];
    let mut sizes: Vec<usize> = vec![];
    let mut i = 0;
    while i < copies.len() {
        let mut j = i;
        while j + 1 < copies.len() {
            let (Some(a), Some(b)) = (&parts[j], &parts[j + 1]) else { break };
            let next = a.0 .0 == b.0 .0 && a.1 .0 == b.1 .0 && b.0 .1 == a.0 .1 + 4 && b.1 .1 == a.1 .1 + 4;
            if !next || !source[copies[j].1..copies[j + 1].0].iter().all(|c| c.is_whitespace()) {
                break;
            }
            j += 1;
        }
        if j > i {
            let ((to, to_at), (from, from_at)) = parts[i].clone()?;
            let size = 4 * (j - i + 1);
            let name = format!("__repair_unaligned_{size}");
            let at = |base: &[char], k: i64| format!("*({name} *)((u8 *)({}) + {k:#x})", base.iter().collect::<String>());
            edits.push((copies[i].0, copies[j].1, cs(&format!("{} = {};", at(&to, to_at), at(&from, from_at)))));
            sizes.push(size);
        }
        i = j + 1;
    }
    if edits.is_empty() {
        return None;
    }
    let mut child = source.to_vec();
    for (b, e, t) in edits.iter().rev() {
        child.splice(*b..*e, t.iter().copied());
    }
    sizes.sort_unstable();
    sizes.dedup();
    let typedefs: String = sizes.iter().map(|n| format!("typedef struct {{ unsigned char b[{n}]; }} __repair_unaligned_{n};\n")).collect();
    let mut out = cs(&typedefs);
    out.extend(child);
    Some(out)
}

/// `_address(access, context)`: the address of the word `access` reads or writes, as an expression, or `None`.
fn address(access: &[char], context: &[char]) -> Option<Text> {
    let field = re(
        r"M2C_FIELD\(\s*(?P<base>[^;{}]+?)\s*,\s*[^,;{}()]+?\*\s*,\s*(?P<offset>-?(?:0[xX][0-9A-Fa-f]+|\d+))\s*\)\Z",
    );
    if let Some(m) = field.match_at(access, 0) {
        let mut t = cs("((char *) (");
        t.extend_from_slice(group(access, &m, 1));
        t.extend(cs(") + "));
        t.extend_from_slice(group(access, &m, 2));
        t.push(')');
        return Some(t);
    }
    let deref = rx(
        &[&cs(r"\*\s*\(\s*(?:s32|u32|int|M2C_UNK|M2C_UNK32)\s*\*\s*\)\s*(?P<at>\(.*\)|[A-Za-z_]\w*)\Z")],
        DOTALL,
    );
    if let Some(m) = deref.match_at(access, 0) {
        let at = group(access, &m, 1);
        return if at[0] != '(' || close_paren(at, 0) == Some(at.len()) { Some(at.to_vec()) } else { None };
    }
    if re(r"[A-Za-z_]\w*\Z").match_at(access, 0).is_some() {
        let n = esc(access);
        if re(&format!(r"\b{n}\s*\[")).search(context, 0).is_some() {
            return Some(access.to_vec());
        }
        return if re(&format!(r"\bextern\b[^;{{}}()]*\b{n}\s*;")).search(context, 0).is_some() {
            let mut t = cs("&");
            t.extend_from_slice(access);
            Some(t)
        } else {
            None
        };
    }
    None
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "unaligned_word_memcpy.variants" => Some(answer(Some(variants(&text(a[0]), &text(a[1]))))),
        _ => None,
    }
}

#[cfg(test)]
mod joined_tests {
    #[test]
    fn adjacent_words_become_one_struct_copy() {
        let src = "void f(void *a, void *b) {\n    M2C_FIELD(a, M2C_UNK *, 0x10) = M2C_UNALIGNED32(M2C_FIELD(b, M2C_UNK *, 0x10));\n    M2C_FIELD(a, M2C_UNK *, 0x14) = M2C_UNALIGNED32(M2C_FIELD(b, M2C_UNK *, 0x14));\n}\n";
        let out = super::variants(&super::cs(src), &super::cs("f"));
        let text: String = out[0].1.iter().collect();
        assert!(text.contains("*(__repair_unaligned_8 *)((u8 *)(a) + 0x10) = *(__repair_unaligned_8 *)((u8 *)(b) + 0x10);\n}"), "{text}");
    }
}
