//! Rust-only repair: `SYM + K` passed to a call is the other global the target names there.
//!
//! The source declares it and never reads it, the listing takes its address. Sites in order of K take the unread names in
//! declaration order. An N64 menu text loader on SN GCC 2.7.2: 535 -> 35.
use super::integer_repair_support::view;
use super::pattern_repairs::{re, re_m};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "offset_sum_named_global",
    families: &["offset_sum_named_global"],
    needs: &["source", "name", "asm"],
    order: 186,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "offset_sum_named_global";

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let end = part.end.min(part.clean.len());
    let head = &part.clean[..part.opening];
    let body = &part.clean[part.opening..end];
    let listing: String = asm.iter().collect();
    let externs: Vec<String> = re_m(r"^[ \t]*extern [A-Za-z_]\w* ([A-Za-z_]\w*)\[\];")
        .find_all(head)
        .iter()
        .map(|d| head[d[2].unwrap()..d[3].unwrap()].iter().collect())
        .collect();
    let unread: Vec<&String> = externs
        .iter()
        .filter(|x| listing.contains(&format!("%lo({x})")) && re(&format!(r"(?<![\w.>]){x}\b")).find_all(body).is_empty())
        .collect();
    if unread.is_empty() {
        return vec![];
    }
    // (K, start, end) of each sum on a declared array
    let mut sums: Vec<(u64, usize, usize)> = vec![];
    for symbol in &externs {
        for m in re(&format!(r"(?<=[(,] ){symbol} \+ (0x[0-9A-Fa-f]+|\d+)(?=[),])|\({symbol} \+ (0x[0-9A-Fa-f]+|\d+)\)|(?<=, ){symbol} \+ (0x[0-9A-Fa-f]+|\d+)(?=[),])")).find_all(body) {
            let Some(group) = [2, 4, 6].into_iter().find(|&g| m[g].is_some()) else { continue };
            let k: String = body[m[group].unwrap()..m[group + 1].unwrap()].iter().collect();
            let Some(k) = k.strip_prefix("0x").map_or_else(|| k.parse().ok(), |h| u64::from_str_radix(h, 16).ok()) else { continue };
            sums.push((k, part.opening + m[0].unwrap(), part.opening + m[1].unwrap()));
        }
    }
    sums.sort_unstable();
    let mut offsets: Vec<u64> = sums.iter().map(|s| s.0).collect();
    offsets.dedup();
    if offsets.is_empty() {
        return vec![];
    }
    let written = |chosen: &[(u64, &String)]| {
        let mut sites: Vec<_> = sums.iter().filter_map(|s| chosen.iter().find(|c| c.0 == s.0).map(|c| (s.1, s.2, c.1))).collect();
        sites.sort_by_key(|s| std::cmp::Reverse(s.0));
        let mut child = source.to_vec();
        for (a, b, x) in sites {
            child.splice(a..b, x.chars());
        }
        (cs(FAMILY), child)
    };
    let together: Vec<(u64, &String)> = offsets.iter().copied().zip(unread.iter().copied()).collect();
    let mut out = vec![written(&together)];
    for &k in offsets.iter().take(4) {
        for x in unread.iter().take(4) {
            out.push(written(&[(k, x)]));
        }
    }
    let mut seen: Vec<Text> = vec![];
    out.retain(|c| !seen.contains(&c.1) && {
        seen.push(c.1.clone());
        true
    });
    out.truncate(12);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "offset_sum_named_global.variants" => Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sums_take_the_unread_names_in_order() {
        let src = "extern char F[];\nextern char A[];\nextern char B[];\nvoid f(void) {\n    p(x, (F + 0x20), y);\n    p(x, (F + 0x10), F);\n}\n";
        let out = variants(&cs(src), &cs("f"), &cs("addiu $a1, $a1, %lo(A)\naddiu $a1, $a1, %lo(B)\n"));
        let text: String = out[0].1.iter().collect();
        assert!(text.contains("p(x, B, y);\n    p(x, A, F);"), "{text}");
    }
}
