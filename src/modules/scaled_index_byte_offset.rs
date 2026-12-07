//! A local index scaled for one element size, `a = s * 2;` read only as `T[a]` of 4-byte
//! externs, written as the byte offset the game computed: `a = s * 8;` and `*(f32 *)((u8 *)T + a)`.
//!
//! GCC folds a narrowed index's shift into the element scale: `(s8)x * 2` indexing an `f32` table
//! becomes `sll 24; sra 24` at the top and `sll 3` beside the address, while the byte-offset spelling
//! keeps one `sll 24; sra 21` where the local is set (a racing game's circle-table helper, 60 -> 0).
//! One child per qualifying local; every use of the local must be such an indexed read or write.

use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "scaled_index_byte_offset",
    families: &["scaled_index_byte_offset"],
    needs: &["source", "name"],
    order: 158,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "scaled_index_byte_offset";
const MAX_CHILDREN: usize = 4;

fn text(t: &[char]) -> String {
    t.iter().collect()
}

fn size_of(kind: &str) -> Option<i64> {
    match kind {
        "f32" | "s32" | "u32" | "float" | "int" => Some(4),
        "s16" | "u16" | "short" => Some(2),
        _ => None,
    }
}

fn parse_int(t: &str) -> Option<i64> {
    if let Some(hex) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        i64::from_str_radix(hex, 16).ok()
    } else {
        t.parse().ok()
    }
}

fn is_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// Byte offsets of every whole-word occurrence of `word` in `src`.
fn occurrences(src: &str, word: &str) -> Vec<usize> {
    let mut out = vec![];
    let mut from = 0;
    while let Some(i) = src[from..].find(word) {
        let at = from + i;
        let before = src[..at].chars().last().map_or(false, is_word);
        let after = src[at + word.len()..].chars().next().map_or(false, is_word);
        if !before && !after {
            out.push(at);
        }
        from = at + word.len();
    }
    out
}

pub fn variants(source: &[char], _name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let src = text(source);
    if !src.contains("extern") || !src.contains('[') {
        return vec![];
    }
    // Extern arrays of 2- or 4-byte scalars.
    let decl = re(r"extern\s+(f32|s32|u32|float|int|s16|u16|short)\s+([A-Za-z_]\w*)\s*\[\s*\]\s*;");
    let mut tables: Vec<(String, String, i64)> = vec![];
    for m in finditer(&decl, source, 0, source.len()) {
        let kind = text(group(source, &m, 1));
        if let Some(size) = size_of(&kind) {
            tables.push((text(group(source, &m, 2)), kind, size));
        }
    }
    if tables.is_empty() {
        return vec![];
    }
    let assign = re(r"(?m)^[ \t]*([A-Za-z_]\w*)[ \t]*=[ \t]*([^;=]+?)[ \t]*\*[ \t]*(0[xX][0-9A-Fa-f]+|\d+)[ \t]*;");
    if !src.is_ascii() {
        return vec![];
    }
    let mut out = vec![];
    for m in finditer(&assign, source, 0, source.len()) {
        if out.len() >= MAX_CHILDREN {
            break;
        }
        let local = text(group(source, &m, 1));
        let Some(scale) = parse_int(&text(group(source, &m, 3))) else { continue };
        let (start, end) = (m[0].unwrap(), m[1].unwrap());
        // Every other use of the local: its declaration, or `TABLE[local]` with a known table.
        let mut reads: Vec<(usize, usize, String, String)> = vec![];
        let mut size = None;
        let mut ok = true;
        for at in occurrences(&src, &local) {
            if at >= start && at < end {
                continue;
            }
            let before = src[..at].trim_end();
            let after = src[at + local.len()..].trim_start();
            let declared = (after.starts_with(';') || after.starts_with(','))
                && (before.ends_with(',') || before.ends_with(is_word) && !before.ends_with("return"));
            if declared {
                continue;
            }
            if before.ends_with('[') && after.starts_with(']') {
                let open = before.len() - 1;
                let head = src[..open].trim_end();
                let name_start = head.rfind(|c: char| !is_word(c)).map_or(0, |i| i + 1);
                let table = &head[name_start..];
                if let Some((_, kind, s)) = tables.iter().find(|(n, _, _)| n == table) {
                    if size.map_or(true, |z| z == *s) {
                        size = Some(*s);
                        let close = src[at..].find(']').unwrap() + at + 1;
                        reads.push((name_start, close, table.to_string(), kind.clone()));
                        continue;
                    }
                }
            }
            ok = false;
            break;
        }
        let Some(size) = size else { continue };
        if !ok || reads.is_empty() {
            continue;
        }
        // Rebuild: the scale times the element size, each read through a byte pointer.
        let scale_span = (m[6].unwrap(), m[7].unwrap());
        let mut edits: Vec<(usize, usize, String)> = vec![(scale_span.0, scale_span.1, format!("{}", scale * size))];
        for (s, e, table, kind) in reads {
            edits.push((s, e, format!("*({kind} *)((u8 *){table} + {local})")));
        }
        edits.sort_by_key(|e| e.0);
        let mut next = String::new();
        let mut last = 0;
        for (s, e, new) in edits {
            next.push_str(&src[last..s]);
            next.push_str(&new);
            last = e;
        }
        next.push_str(&src[last..]);
        if next != src {
            out.push((cs(FAMILY), cs(&next)));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "scaled_index_byte_offset.variants" => {
            let v = variants(&text_arg(a[0]), &text_arg(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

fn text_arg(t: &str) -> Vec<char> {
    super::fmt::text(t)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "extern f32 cosTable[];\nextern f32 sinTable[];\n\
        s16 f(u16 *p, s16 n, s8 k) {\n    f32 r;\n    s32 a;\n\n    a = k * 2;\n    r = n / 2;\n\
        p[0] = (s32)(r * cosTable[a]) + p[0];\n    p[1] = (s32)(r * sinTable[a]) + p[1];\n    return 0;\n}\n";

    #[test]
    fn scales_the_index_to_bytes() {
        let res = variants(&cs(SRC), &cs("f"));
        assert_eq!(res.len(), 1);
        let t: String = res[0].1.iter().collect();
        assert!(t.contains("a = k * 8;"), "{t}");
        assert!(t.contains("(r * *(f32 *)((u8 *)cosTable + a))"), "{t}");
        assert!(t.contains("(r * *(f32 *)((u8 *)sinTable + a))"), "{t}");
    }

    #[test]
    fn leaves_a_local_with_other_uses() {
        let src = SRC.replace("return 0;", "return a;");
        assert!(variants(&cs(&src), &cs("f")).is_empty());
    }

    #[test]
    fn leaves_unknown_tables() {
        let src = SRC.replace("extern f32 cosTable[];\nextern f32 sinTable[];\n", "");
        assert!(variants(&cs(&src), &cs("f")).is_empty());
    }
}
