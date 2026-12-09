//! constant_read_local_inline: a local set once from a fixed-address constant (`k = *(f32 *)0x218184;`) and read in
//! the statements after it, written as the read at each use and the local dropped.
//!
//! The case (SN64 GCC 2.8.1, `-O2`, a 1,060-instruction N64 frame update, 1005 -> 910): m2c hoisted the damping factor
//! of three `v -= v * k` updates into a local above three unrelated stores; the target loads it (`lui $at; lwc1`)
//! between the first update's load and its product, where the read written in each update puts it (cse shares the three
//! reads). A fixed address below the RAM base is read-only data, so the reads are the same value wherever they sit.
use super::csource::find;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "constant_read_local_inline",
    families: &["constant_read_local_inline"],
    needs: &["source", "name"],
    order: 100,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "constant_read_local_inline";
const LIMIT: usize = 4;

fn is_ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn spans(text: &str, word: &str) -> Vec<usize> {
    let b = text.as_bytes();
    text.match_indices(word)
        .map(|(s, _)| s)
        .filter(|&s| {
            let e = s + word.len();
            (s == 0 || !is_ident_char(b[s - 1] as char)) && (e >= b.len() || !is_ident_char(b[e] as char))
        })
        .collect()
}

/// `*(T *)0xHEX` with T a scalar type: the whole read.
fn constant_read(rhs: &str) -> bool {
    let Some(r) = rhs.strip_prefix("*(") else { return false };
    let Some(close) = r.find(')') else { return false };
    let ty = r[..close].trim();
    let addr = r[close + 1..].trim();
    ty.ends_with('*')
        && ty[..ty.len() - 1].trim().chars().all(|c| is_ident_char(c) || c == ' ')
        && addr.strip_prefix("0x").map_or(false, |h| !h.is_empty() && h.chars().all(|c| c.is_ascii_hexdigit()))
        && u64::from_str_radix(&addr[2..], 16).map_or(false, |a| a < 0x8000_0000)
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some((s, e)) = find(source, name) else { return vec![] };
    let src: String = source.iter().collect();
    let pre: String = source[..s].iter().collect();
    let text: String = source[s..e.min(source.len())].iter().collect();
    let post: String = source[e.min(source.len())..].iter().collect();
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    let mut starts = vec![];
    let mut at = 0;
    for l in &lines {
        starts.push(at);
        at += l.len();
    }
    for (n, line) in lines.iter().enumerate() {
        let t = line.trim();
        let Some(body) = t.strip_suffix(';') else { continue };
        let Some(eq) = body.find(" = ") else { continue };
        let (var, rhs) = (body[..eq].trim(), body[eq + 3..].trim());
        if !var.chars().all(is_ident_char) || var.is_empty() || !constant_read(rhs) {
            continue;
        }
        let all = spans(&text, var);
        let here = starts[n] + line.find(var).unwrap();
        // declared once, set only here, read after it, never through its address
        let decl = all[0];
        let sets: Vec<usize> = all.iter().copied().filter(|&p| {
            let rest = text[p + var.len()..].trim_start();
            (rest.starts_with('=') && !rest.starts_with("==")) || rest.starts_with("+=") || rest.starts_with("-=")
                || rest.starts_with("++") || rest.starts_with("--")
        }).collect();
        let reads: Vec<usize> = all.iter().copied().filter(|&p| p != decl && p != here).collect();
        if sets != vec![here] || reads.is_empty() || reads.iter().any(|&p| p < here)
            || all.iter().any(|&p| p > 0 && text[..p].trim_end().ends_with('&'))
        {
            continue;
        }
        let mut child = text.clone();
        for &p in reads.iter().rev() {
            child.replace_range(p..p + var.len(), rhs);
        }
        // the assignment, then the declaration
        child.replace_range(starts[n]..starts[n] + line.len(), "");
        let dline_start = text[..decl].rfind('\n').map_or(0, |i| i + 1);
        let dline_end = text[decl..].find('\n').map_or(text.len(), |i| decl + i + 1);
        if text[dline_start..dline_end].trim().split_whitespace().count() == 2 {
            child.replace_range(dline_start..dline_end, "");
        }
        let whole = format!("{pre}{child}{post}");
        if whole != src {
            out.push((cs(FAMILY), cs(&whole)));
        }
        if out.len() >= LIMIT {
            break;
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "constant_read_local_inline.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kids(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    const SRC: &str = "void f(void) {\n    f32 k;\n    k = *(f32 *)0x218184;\n    G[1] = 0.0f;\n    V[0] = V[0] - (V[0] * k);\n    V[1] = V[1] - (V[1] * k);\n}\n";

    #[test]
    fn writes_the_constant_read_at_each_use() {
        let k = kids(SRC);
        assert_eq!(k, vec!["void f(void) {\n    G[1] = 0.0f;\n    V[0] = V[0] - (V[0] * *(f32 *)0x218184);\n    V[1] = V[1] - (V[1] * *(f32 *)0x218184);\n}\n".to_string()]);
    }

    #[test]
    fn a_ram_address_or_a_second_set_is_left_alone() {
        assert!(kids(&SRC.replace("0x218184", "0x80218184")).is_empty());
        assert!(kids(&SRC.replace("    G[1] = 0.0f;\n", "    k = 2.0f;\n")).is_empty());
    }
}
