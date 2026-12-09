//! record_tail_symbol_rebase: an address written as one global plus an offset that reaches into the next global
//! (`(u8 *)&D_80075568 + 0x34`), written from the nearest global declared at or below that address instead
//! (`(u8 *)&D_80075598 + 4`).
//!
//! The case (SN64 GCC 2.8.1, `-O2`, a 1,060-instruction N64 frame update, 8,125 -> 910 with the edits beside it): the
//! target's relocations name `D_80075598 + 0x4` (`lui $s0, %hi(D_80075598 + 0x4)`), m2c wrote the same address from
//! the record it belongs to. Both link to the same bytes, but the judge compares the symbol a relocation names, so
//! only the spelling from the neighbouring symbol scores. `neighbour_symbol_rebase` does this only for globals declared
//! as scalars; m2c declares the record (`FrameActor D_80075568`) and the neighbour (`M2C_UNK`) with other types. Addresses are read from the `D_<address>` names, so only
//! those globals take part; the source must declare the neighbour.
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "record_tail_symbol_rebase",
    families: &["record_tail_symbol_rebase"],
    needs: &["source", "name"],
    order: 100,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "record_tail_symbol_rebase";
const LIMIT: usize = 8;

fn address(name: &str) -> Option<u64> {
    let hex = name.strip_prefix("D_")?;
    (hex.len() == 8 && hex.chars().all(|c| c.is_ascii_hexdigit())).then(|| u64::from_str_radix(hex, 16).ok()).flatten()
}

fn number(t: &str) -> Option<u64> {
    let t = t.trim();
    if let Some(h) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        u64::from_str_radix(h, 16).ok()
    } else {
        t.parse().ok()
    }
}

fn is_ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// The `D_<address>` globals the source declares with `extern`.
fn declared(src: &str) -> Vec<(u64, String)> {
    let mut out = vec![];
    for line in src.lines() {
        let t = line.trim();
        if !t.starts_with("extern ") || !t.ends_with(';') || t.contains('(') {
            continue;
        }
        let last = t[..t.len() - 1].split(|c: char| !is_ident_char(c)).filter(|w| !w.is_empty()).last();
        if let Some(n) = last {
            if let Some(a) = address(n) {
                out.push((a, n.to_string()));
            }
        }
    }
    out.sort();
    out.dedup();
    out
}

/// `&D_X + K` occurrences: (start, end, symbol, K).
fn sums(text: &str) -> Vec<(usize, usize, String, u64)> {
    let mut out = vec![];
    let b = text.as_bytes();
    let mut at = 0;
    while let Some(i) = text[at..].find("&D_") {
        let s = at + i;
        at = s + 3;
        let mut e = s + 1;
        while e < b.len() && is_ident_char(b[e] as char) {
            e += 1;
        }
        let sym = &text[s + 1..e];
        if address(sym).is_none() {
            continue;
        }
        let rest = &text[e..];
        let trimmed = rest.trim_start();
        let Some(after) = trimmed.strip_prefix('+') else { continue };
        let num_start = e + (rest.len() - trimmed.len()) + 1;
        let lead = after.len() - after.trim_start().len();
        let digits: String = after.trim_start().chars().take_while(|c| c.is_ascii_alphanumeric()).collect();
        let Some(k) = number(&digits) else { continue };
        let end = num_start + lead + digits.len();
        // `&D_X + K` must not be part of a longer sum or a product (`&D_X + K * 4`)
        let tail = text[end..].trim_start();
        if tail.starts_with('*') || tail.starts_with('/') || tail.starts_with('[') {
            continue;
        }
        out.push((s, end, sym.to_string(), k));
    }
    out
}

fn spell(k: u64) -> String {
    if k < 10 { k.to_string() } else { format!("0x{k:X}") }
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some((s, e)) = super::csource::find(source, name) else { return vec![] };
    let src: String = source.iter().collect();
    let pre: String = source[..s].iter().collect();
    let text: String = source[s..e.min(source.len())].iter().collect();
    let post: String = source[e.min(source.len())..].iter().collect();
    let globals = declared(&src);
    if globals.len() < 2 {
        return vec![];
    }
    let found = sums(&text);
    // group the occurrences of one address: rewritten together, and the nearest neighbour first
    let mut keys: Vec<(String, u64)> = vec![];
    for (_, _, sym, k) in &found {
        if !keys.contains(&(sym.clone(), *k)) {
            keys.push((sym.clone(), *k));
        }
    }
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    for (sym, k) in keys {
        let base = address(&sym).unwrap();
        let target = base + k;
        let mut near: Vec<&(u64, String)> = globals.iter().filter(|(a, _)| *a > base && *a <= target).collect();
        near.sort_by(|x, y| y.0.cmp(&x.0));
        let sites: Vec<usize> = (0..found.len()).filter(|&i| found[i].2 == sym && found[i].3 == k).collect();
        for (a, n) in near.into_iter().take(2) {
            let off = target - a;
            let new = if off == 0 { format!("&{n}") } else { format!("&{n} + {}", spell(off)) };
            // every occurrence, then each one alone (m2c's spelling may be right for some of them)
            let mut sets: Vec<Vec<usize>> = vec![sites.clone()];
            if sites.len() > 1 {
                sets.extend(sites.iter().map(|&i| vec![i]));
            }
            for set in sets {
                let mut child = text.clone();
                for &i in set.iter().rev() {
                    let (st, en, _, _) = &found[i];
                    child.replace_range(*st..*en, &new);
                }
                let whole = format!("{pre}{child}{post}");
                if whole != src {
                    out.push((cs(FAMILY), cs(&whole)));
                }
            }
        }
        if out.len() >= LIMIT {
            break;
        }
    }
    out.truncate(LIMIT);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "record_tail_symbol_rebase.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kids(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    const SRC: &str = "extern s32 D_80075568;\nextern s32 D_80075598;\nvoid f(void) {\n    u8 *a;\n    u8 *b;\n    a = (u8 *)&D_80075568 + 0x34;\n    g(a);\n    b = (u8 *)&D_80075568 + 0x34;\n    h(&D_80075568 + 4);\n}\n";

    #[test]
    fn rebases_every_occurrence_of_the_address_on_its_neighbour() {
        let k = kids(SRC);
        assert_eq!(k.len(), 3, "{k:?}");
        assert!(k[0].contains("a = (u8 *)&D_80075598 + 4;") && k[0].contains("b = (u8 *)&D_80075598 + 4;"), "{}", k[0]);
        assert!(k[2].contains("a = (u8 *)&D_80075568 + 0x34;") && k[2].contains("b = (u8 *)&D_80075598 + 4;"), "{}", k[2]);
        assert!(k[0].contains("h(&D_80075568 + 4);"));
    }

    #[test]
    fn an_offset_inside_the_record_is_left_alone() {
        assert!(kids(&SRC.replace("0x34", "0x2C")).is_empty());
    }
}
