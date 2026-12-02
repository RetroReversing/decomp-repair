//! A 32-bit byte swap staged through a halfword local, folded back into the one expression a `SWAP32` macro leaves:
//! `t = (((x & 0xFF) << 8) + ((x & 0xFF00) >> 8)); hi = t << 16;` / `{ u16 lo = x >> 16;` /
//! `x = hi + (((lo & 0xFF) << 8) + (lo >> 8)); }` becomes
//! `x = ((((x & 0xFF) << 8) + ((x & 0xFF00) >> 8)) << 16) + ((((x >> 16) & 0xFF) << 8) + (((x >> 16) & 0xFF00) >> 8));`.
//!
//! The staging (a `u16` for the high half, a shared `hi`) is how a search reaches the target's `andi`/`srl` shapes one
//! half at a time, but the locals give GCC pseudos the macro's single expression never had, and the swap's register
//! rows follow from them. A DMA header reader in an asset loader (SN64 GCC 2.8.1) went 1675 -> 1580 with three such
//! swaps folded (all six, with the mask swap's `(u32)` shift, were 1540 by hand). Offered only when the staging
//! locals (`t`, `hi`, `lo` and a value local) are not read anywhere else.
use super::integer_repair_support::{defines_mention, view_with_defines};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "staged_swap32_expression";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 175,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: true,
    sdk: false,
};

fn is_ident(word: &str) -> bool {
    let mut chars = word.chars();
    matches!(chars.next(), Some(c) if c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn swap16(x: &str) -> String {
    format!("((({x} & 0xFF) << 8) + (({x} & 0xFF00) >> 8))")
}

/// `(t, x)` of `t = (((x & 0xFF) << 8) + ((x & 0xFF00) >> 8)); hi = t << 16;`, or `(None, x)` of the spelling
/// with no `t`: `hi = (((x & 0xFF) << 8) + ((x & 0xFF00) >> 8)) << 16;`.
fn head(line: &str) -> Option<(Option<String>, String)> {
    let t = line.trim();
    let (left, rest) = t.split_once(" = ")?;
    let x = rest.strip_prefix("(((").or_else(|| rest.strip_prefix("((((")).and_then(|r| r.split(' ').next())?;
    if !is_ident(left) || !is_ident(x) {
        return None;
    }
    if left == "hi" && t == format!("hi = {} << 16;", swap16(x)) {
        return Some((None, x.to_string()));
    }
    (t == format!("{left} = {}; hi = {left} << 16;", swap16(x))).then(|| (Some(left.to_string()), x.to_string()))
}

/// The halfword swap of a word's high half staged through a local, `v = x >> 0x10;` followed by a line using
/// `(((v & 0xFF) << 8) + (v >> 8))`: `(v, x, line of the use)`. The `SWAP16` macro reads `x >> 16` twice, as one
/// expression with an `& 0xFF00` mask on the unsigned shift.
fn staged_high_half(clean: &[&str], k: usize) -> Option<(String, String)> {
    let t = clean[k].trim();
    let (v, rest) = t.split_once(" = ")?;
    let x = rest.strip_suffix(" >> 0x10;").or_else(|| rest.strip_suffix(" >> 16;"))?;
    let x = x.strip_prefix("(u32)").unwrap_or(x);
    if !is_ident(v) || !is_ident(x) || v == x {
        return None;
    }
    let next = clean.get(k + 1)?;
    (next.contains(&format!("((({v} & 0xFF) << 8) + ({v} >> 8))")) && find_word(&next.replacen(&format!("((({v} & 0xFF) << 8) + ({v} >> 8))"), "", 1), v).is_none())
        .then(|| (v.to_string(), x.to_string()))
}

/// `(destination, value local)` of the closing line.
fn tail(line: &str) -> Option<(String, Option<String>)> {
    let t = line.trim();
    let low = "(((lo & 0xFF) << 8) + (lo >> 8))";
    if let Some(d) = t.strip_suffix(&format!(" = hi + {low}; }}")) {
        return is_ident(d).then(|| (d.to_string(), None));
    }
    let (v, rest) = t.split_once(" = ")?;
    let rest = rest.strip_prefix(&format!("{low}; "))?;
    let d = rest.strip_suffix(&format!(" = hi + {v}; }}"))?;
    (is_ident(v) && is_ident(d)).then(|| (d.to_string(), Some(v.to_string())))
}

/// Byte offset of `word` as a whole identifier in `text`.
fn find_word(text: &str, word: &str) -> Option<usize> {
    let bytes = text.as_bytes();
    let is_id = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
    let mut from = 0;
    while let Some(at) = text[from..].find(word).map(|a| a + from) {
        let end = at + word.len();
        if (at == 0 || !is_id(bytes[at - 1])) && (end >= bytes.len() || !is_id(bytes[end])) {
            return Some(at);
        }
        from = at + 1;
    }
    None
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some((part, defines)) = view_with_defines(source, name) else { return vec![] };
    let body: String = part.body().iter().collect();
    let original: String = source[part.opening + 1..part.end - 1].iter().collect();
    let lines: Vec<&str> = original.split('\n').collect();
    let clean: Vec<&str> = body.split('\n').collect();
    if lines.len() != clean.len() {
        return vec![];
    }
    // (first line, replacement)
    let mut sites: Vec<(usize, String)> = Vec::new();
    let mut staging_of: Vec<Vec<String>> = Vec::new();
    for k in 0..clean.len().saturating_sub(2) {
        let Some((t, x)) = head(clean[k]) else { continue };
        if clean[k + 1].trim() != format!("{{ u16 lo = {x} >> 16;") {
            continue;
        }
        let Some((d, v)) = tail(clean[k + 2]) else { continue };
        let indent: String = lines[k].chars().take_while(|c| c.is_whitespace()).collect();
        sites.push((k, format!("{indent}{d} = ({} << 16) + {};", swap16(x.as_str()), swap16(&format!("({x} >> 16)")))));
        let mut mine: Vec<String> = t.into_iter().collect();
        mine.extend(v);
        staging_of.push(mine);
    }
    // (line, rewritten use line, staging local) of the high-half swaps
    let mut halves: Vec<(usize, String, String, String)> = Vec::new();
    for k in 0..clean.len().saturating_sub(1) {
        if sites.iter().any(|&(at, _)| k >= at && k < at + 3) {
            continue;
        }
        let Some((v, x)) = staged_high_half(&clean, k) else { continue };
        let pattern = format!("((({v} & 0xFF) << 8) + ({v} >> 8))");
        let cast = lines[k + 1].replacen(&pattern, &swap16(&format!("((u32){x} >> 16)")), 1);
        let plain = lines[k + 1].replacen(&pattern, &swap16(&format!("({x} >> 16)")), 1);
        halves.push((k, cast, plain, v));
    }
    if sites.is_empty() && halves.is_empty() {
        return vec![];
    }
    // each staging local (and `hi`) must be dead after its site: its next mention, if any, is an assignment
    let flat: Vec<&str> = clean.to_vec();
    let dead_after = |local: &str, from: usize| -> bool {
        for line in &flat[from..] {
            let t = line.trim();
            if let Some(at) = find_word(t, local) {
                // a declaration starts a new variable (`u32 hi;` in another block)
                let first = t.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).next().unwrap_or("");
                if matches!(first, "u8" | "s8" | "u16" | "s16" | "u32" | "s32" | "int" | "f32" | "f64")
                    && (t.starts_with(&format!("{first} {local};")) || t.starts_with(&format!("{first} {local} =")))
                {
                    return true;
                }
                let after = t[at + local.len()..].trim_start();
                return after.starts_with('=') && !after.starts_with("==");
            }
        }
        true
    };
    for (n, &(k, _)) in sites.iter().enumerate() {
        let locals: Vec<&String> = staging_of[n].iter().collect();
        if !locals.iter().all(|l| dead_after(l, k + 3) && !defines_mention(&defines, l))
            || !dead_after("hi", k + 3)
            || defines_mention(&defines, "hi")
        {
            return vec![];
        }
    }
    halves.retain(|(k, _, _, v)| dead_after(v, k + 2) && !defines_mention(&defines, v));
    // `halves`: which high-half swaps to fold, and whether with the `(u32)` the macro's caller wrote on the shift
    let render = |chosen: &[usize], half: Option<bool>| -> Vec<char> {
        let mut all: Vec<String> = Vec::new();
        let mut k = 0;
        while k < lines.len() {
            if let Some((_, text)) = chosen.iter().map(|&c| &sites[c]).find(|(at, _)| *at == k) {
                all.push(text.clone());
                k += 3;
                continue;
            }
            if let (Some(cast), Some((_, with, without, _))) = (half, halves.iter().find(|h| h.0 == k)) {
                all.push(if cast { with.clone() } else { without.clone() });
                k += 2;
                continue;
            }
            all.push(lines[k].to_string());
            k += 1;
        }
        let mut child: Vec<char> = source[..part.opening + 1].to_vec();
        child.extend(all.join("\n").chars());
        child.extend(source[part.end - 1..].iter());
        child
    };
    let every: Vec<usize> = (0..sites.len()).collect();
    let mut output = Vec::new();
    if !sites.is_empty() {
        output.push((cs(FAMILY), render(&every, None)));
    }
    if !halves.is_empty() {
        // the whole macro spelling at once (#2508's function: 1675 -> 1540 by the swaps, 1340 with the cast shift)
        output.push((cs(FAMILY), render(&every, Some(true))));
        output.push((cs(FAMILY), render(&every, Some(false))));
        if !sites.is_empty() {
            output.push((cs(FAMILY), render(&[], Some(true))));
        }
    }
    if sites.len() > 1 {
        for s in 0..sites.len() {
            output.push((cs(FAMILY), render(&[s], None)));
        }
    }
    output
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "staged_swap32_expression.variants" if args.len() == 2 => {
            let children = variants(&text(args[0]), &text(args[1]));
            Some(list(&children, |(family, child)| tuple(&[s(family), s(child)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "void f(u32 *p) {\n    u32 x, y, t, v, hi;\n    x = p[0];\n    y = p[1];\n    t = (((x & 0xFF) << 8) + ((x & 0xFF00) >> 8)); hi = t << 16;\n    { u16 lo = x >> 16;\n    x = hi + (((lo & 0xFF) << 8) + (lo >> 8)); }\n    t = (((y & 0xFF) << 8) + ((y & 0xFF00) >> 8)); hi = t << 16;\n    { u16 lo = y >> 16;\n    v = (((lo & 0xFF) << 8) + (lo >> 8)); y = hi + v; }\n    g(x, y);\n}\n";

    #[test]
    fn folds_both_staged_swaps_into_one_expression_each() {
        let texts: Vec<String> = variants(&cs(SOURCE), &cs("f")).iter().map(|(_, c)| c.iter().collect()).collect();
        assert_eq!(texts.len(), 3, "{}", texts.join("\n--\n"));
        assert!(texts[0].contains("    x = ((((x & 0xFF) << 8) + ((x & 0xFF00) >> 8)) << 16) + ((((x >> 16) & 0xFF) << 8) + (((x >> 16) & 0xFF00) >> 8));\n    y = ((((y & 0xFF) << 8)"), "{}", texts[0]);
        assert!(!texts[0].contains("u16 lo"));
    }

    #[test]
    fn declines_when_a_staging_local_is_read_elsewhere() {
        let read = SOURCE.replace("    g(x, y);", "    g(x, t);\n    t = 0;");
        assert!(variants(&cs(&read), &cs("f")).is_empty());
    }
}
