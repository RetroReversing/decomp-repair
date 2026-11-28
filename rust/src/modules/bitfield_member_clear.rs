//! bitfield_member_clear.py: a word cleared with a mask of contiguous bits, written as a compound clear of a wider
//! bit-field member. A mask literal Python's `int(x, 0)` rejects (leading zeros) or beyond 127 bits: `None` (keep the Python).
use super::csource::sub;
use super::integer_repair_support::view;
use super::pattern_repairs::{finditer, group, re, slice, span};
use super::wave3_m_util::int0;
use super::cs;

const FAMILY: &str = "bitfield_member_clear";
const LIMIT: usize = 4;
const TAG: &str = "MaskField";
const NUM: &str = r"(?:-\s*(?:0x[0-9A-Fa-f]+|\d+)|~\s*(?:0x[0-9A-Fa-f]+|\d+)|0x[0-9A-Fa-f]+|\d+)[uUlL]*";
const LHS: &str = r"\(\*\((?:s32|u32|int|unsigned int|unsigned) \*\)(\((?:[^;{}\n])+?\))\)";

type Text = Vec<char>;

/// `int(text, 0)` of an unsigned literal (`None`: Python raises or the value is too large).
fn int_(t: &[char]) -> Option<i128> {
    i128::try_from(int0(t).ok()??).ok()
}

/// `_bits(k)`: `(low, high)` of the one run of cleared bits, `Err(())` to keep the Python, `Ok(None)` for no span.
fn bits(k: &[char]) -> Result<Option<(u32, u32)>, ()> {
    let k = sub(&re(r"\s+|[uUlL]+$"), k, &[]);
    let value: i128 = match k.first() {
        Some('~') => !int_(&k[1..]).ok_or(())?,
        Some('-') => -int_(&k[1..]).ok_or(())?,
        _ => int_(&k).ok_or(())?,
    };
    let bits = (!value) & 0xFFFF_FFFF;
    if bits == 0 || bits >> 31 != 0 || (value & 0xFFFF_FFFF) <= 0xFFFF {
        return Ok(None);
    }
    let low = bits.trailing_zeros();
    let run = bits >> low;
    if run & (run + 1) != 0 {
        return Ok(None);
    }
    Ok(Some((low, low + (128 - run.leading_zeros()) - 1)))
}

/// `_layouts(a, b)`.
fn layouts(a: i64, b: i64) -> Vec<(i64, i64)> {
    let mut out: Vec<(i64, i64)> = vec![];
    for (lo, width) in [(a, b - a + 2), (a - 1, b - a + 2), (0, b + 1)] {
        if lo < 0 || width <= b - a + 1 || lo + width >= 32 || out.contains(&(lo, width)) {
            continue;
        }
        if lo % 8 == 0 && (width == 8 || width == 16) {
            continue;
        }
        out.push((lo, width));
    }
    out
}

fn struct_text(tag: &str, lo: i64, width: i64) -> String {
    let mut parts = vec![format!("u32 hi:{};", 32 - lo - width), format!("u32 f:{width};")];
    if lo != 0 {
        parts.push(format!("u32 lo:{lo};"));
    }
    format!("struct {tag} {{ {} }};", parts.join(" "))
}

/// `variants(source, name, header='')`: `(family, text)` pairs, or `None` to keep the Python.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let (clean, lo, hi) = (&part.clean, part.opening + 1, part.end - 1);
    if re(&format!(r"\b{TAG}\d")).search(clean, 0).is_some() {
        return Some(vec![]);
    }
    // each site: (start, end, indent, addr, k_span-less bits)
    let plain = re(&format!(r"(?m)^([ \t]*)({LHS})\s*&=\s*({NUM})\s*;[ \t]*\n"));
    let staged = re(&format!(
        r"(?m)^([ \t]*)\{{\s*s32 (\w+) = ({NUM});\s*\2 &= ({LHS});\s*\4 = \2;\s*\}}[ \t]*\n"
    ));
    let mut found: Vec<(usize, usize, Text, Text, (u32, u32))> = vec![];
    for (pattern, k_group, lhs_group, addr_group) in [(&plain, 4, 2, 3), (&staged, 3, 4, 5)] {
        for hit in finditer(pattern, clean, lo, hi) {
            let Some(b) = bits(group(clean, &hit, k_group)).ok()? else { continue };
            let lhs = group(clean, &hit, lhs_group);
            let joined: String = lhs.iter().collect();
            if !joined.contains("++") && !joined.contains("--") {
                found.push((
                    hit[0].unwrap(),
                    hit[1].unwrap(),
                    group(clean, &hit, 1).to_vec(),
                    group(clean, &hit, addr_group).to_vec(),
                    b,
                ));
            }
        }
    }
    found.sort_by_key(|f| f.0); // stable, like sorted(key=start)
    found.truncate(LIMIT);
    let mut children = vec![];
    for (hs, he, ind, addr, (a, b)) in found {
        for (index, (l, width)) in layouts(a as i64, b as i64).into_iter().enumerate() {
            let tag = format!("{TAG}{index}");
            let mask: u128 = ((1u128 << (b - a + 1)) - 1) << (a as i64 - l);
            let mut line = ind.clone();
            line.extend(cs(&format!("((struct {tag} *)")));
            line.extend_from_slice(&addr);
            line.extend(cs(&format!(")->f &= ~0x{mask:X};\n")));
            let mut out: Text = source[..hs].to_vec();
            out.extend(line);
            out.extend_from_slice(&source[he..]);
            let mut full: Text = out[..part.opening + 1].to_vec();
            full.extend(cs(&format!("\n    {}", struct_text(&tag, l, width))));
            full.extend_from_slice(&out[part.opening + 1..]);
            children.push((FAMILY.to_string(), full));
        }
    }
    let _ = (slice, span);
    Some(children)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "bitfield_member_clear.variants" => Some(
            variants(&text(a[0]), &text(a[1]))
                .map_or("ni".into(), |r| list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
        ),
        _ => None,
    }
}
