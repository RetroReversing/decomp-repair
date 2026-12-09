//! byte_field_run_struct: m2c's byte-by-byte copy between two globals (`M2C_FIELD(&D, u8 *, 0) = (u8) M2C_FIELD(&S,
//! u8 *, 0);` for offsets 0, 1, 2, ...), written as member copies through a record view of the bytes
//! (`((struct { u8 r; u8 g; u8 b; } *)&D)->r = ((struct { u8 r; u8 g; u8 b; } *)&S)->r;`).
//!
//! The case (SN64 GCC 2.8.1, `-O2`, a 1,060-instruction N64 frame update, 1030 -> 910): a colour copied between two
//! globals. The target reads the first byte off the source's `lui` and the others off its full address, with the copy's
//! loads and stores interleaved with the next statements' loads; the field-pointer form put them in another order.
//! Hypothesis: the member accesses take part in the scheduler's alias tests as struct members, the casts as scalars.
use super::csource::find;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "byte_field_run_struct",
    families: &["byte_field_run_struct"],
    needs: &["source", "name"],
    order: 100,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "byte_field_run_struct";

fn is_ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// `M2C_FIELD(&G, u8 *, K)`: (G, K).
fn field(t: &str) -> Option<(String, u64)> {
    let inner = t.trim().strip_prefix("M2C_FIELD(&")?.strip_suffix(')')?;
    let mut parts = inner.split(',').map(str::trim);
    let (g, ty, off) = (parts.next()?, parts.next()?, parts.next()?);
    if parts.next().is_some() || ty != "u8 *" || g.is_empty() || !g.chars().all(is_ident_char) {
        return None;
    }
    let off = if let Some(h) = off.strip_prefix("0x") { u64::from_str_radix(h, 16).ok()? } else { off.parse().ok()? };
    Some((g.to_string(), off))
}

/// One copy line: (destination, source, offset).
fn copy(line: &str) -> Option<(String, String, u64)> {
    let (l, r) = line.trim().strip_suffix(';')?.split_once(" = ")?;
    let r = r.trim().strip_prefix("(u8)").map(str::trim).unwrap_or(r.trim());
    let (d, k1) = field(l)?;
    let (s, k2) = field(r)?;
    (k1 == k2 && d != s).then_some((d, s, k1))
}

fn member(n: usize, k: usize) -> String {
    if n <= 4 { ["r", "g", "b", "a"][k].to_string() } else { format!("m{k}") }
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some((s, e)) = find(source, name) else { return vec![] };
    let src: String = source.iter().collect();
    let pre: String = source[..s].iter().collect();
    let text: String = source[s..e.min(source.len())].iter().collect();
    let post: String = source[e.min(source.len())..].iter().collect();
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let mut child: Vec<String> = lines.iter().map(|l| l.to_string()).collect();
    let mut changed = false;
    let mut n = 0;
    while n < lines.len() {
        let Some((d, sy, 0)) = copy(lines[n]) else {
            n += 1;
            continue;
        };
        let mut k = n + 1;
        while k < lines.len() && copy(lines[k]) == Some((d.clone(), sy.clone(), (k - n) as u64)) {
            k += 1;
        }
        let len = k - n;
        if len >= 2 {
            let view = format!("struct {{ {} }}", (0..len).map(|j| format!("u8 {};", member(len, j))).collect::<Vec<_>>().join(" "));
            for j in 0..len {
                let ind: String = lines[n + j].chars().take_while(|c| *c == ' ' || *c == '\t').collect();
                let m = member(len, j);
                child[n + j] = format!("{ind}(({view} *)&{d})->{m} = (({view} *)&{sy})->{m};\n");
            }
            changed = true;
        }
        n = k;
    }
    if !changed {
        return vec![];
    }
    let whole = format!("{pre}{}{post}", child.concat());
    if whole == src {
        return vec![];
    }
    vec![(cs(FAMILY), cs(&whole))]
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "byte_field_run_struct.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kids(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    #[test]
    fn copies_the_bytes_through_a_record_view() {
        let src = "void f(void) {\n    M2C_FIELD(&D, u8 *, 0) = (u8) M2C_FIELD(&S, u8 *, 0);\n    M2C_FIELD(&D, u8 *, 1) = (u8) M2C_FIELD(&S, u8 *, 1);\n    M2C_FIELD(&D, u8 *, 2) = (u8) M2C_FIELD(&S, u8 *, 2);\n}\n";
        let k = kids(src);
        assert_eq!(k.len(), 1);
        assert!(k[0].contains("    ((struct { u8 r; u8 g; u8 b; } *)&D)->g = ((struct { u8 r; u8 g; u8 b; } *)&S)->g;\n"), "{}", k[0]);
    }

    #[test]
    fn a_single_byte_or_a_gap_is_left_alone() {
        assert!(kids("void f(void) {\n    M2C_FIELD(&D, u8 *, 0) = (u8) M2C_FIELD(&S, u8 *, 0);\n    M2C_FIELD(&D, u8 *, 2) = (u8) M2C_FIELD(&S, u8 *, 2);\n}\n").is_empty());
    }
}
