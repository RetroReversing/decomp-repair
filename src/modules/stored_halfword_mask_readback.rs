//! Read the unsigned bits back from an ordinary signed halfword store.
//!
//! An N64 setter built by SN64 GCC 2.8.1 at -O2 matched when the mask
//! after the store was spelled as `(u16)*slot`. The target still masks
//! the stored argument in a register. Compiler forwarding is a hypothesis,
//! while the exact judge establishes that the spelling reproduces the bytes.
use super::integer_repair_support::{edit, plain_repair_view, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, span};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;
const FAMILY: &str = "stored_halfword_mask_readback";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn s(t: &[char]) -> String {
    t.iter().collect()
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    // Unrelated header declarations, such as MMIO typedefs, do not
    // qualify these explicit s16 bindings. Keep the preprocessor checks.
    let header = s(header);
    let directives: Text = header.lines().filter(|line| line.trim_start().starts_with('#'))
        .flat_map(|line| line.chars().chain(std::iter::once('\n')))
        .collect();
    let Some(part) = plain_repair_view(source, name, &directives) else { return vec![] };
    let body = part.body();
    let body = body.strip_suffix(&['}']).unwrap_or(body);
    // Keep the parameter and pointer bindings visible and the pair free of
    // branch entry or a partial-expression store.
    if body.iter().any(|c| matches!(c, '{' | '}'))
        || re(r"\b(?:if|else|for|while|do|switch|_Atomic)\b").search(body, 0).is_some()
    {
        return vec![];
    }
    let signature = re(&format!(r"\b{}\s*\(([^(){{}}]*)\)\s*\{{", s(name)));
    let Some(hit) = signature.search(&part.clean[..part.opening + 1], 0) else { return vec![] };
    let parameters = group(&part.clean, &hit, 1);
    let pair = re_m(&format!(
        r"^[ \t]*(?:\(\s*\*\s*({IDENT})\s*\)|\*\s*({IDENT}))\s*=\s*({IDENT})\s*;\s*{IDENT}\s*=\s*((?:\3)\s*&\s*(?:0[xX][fF]{{4}}|65535))\s*;"
    ));
    let mut out = vec![];
    for hit in finditer(&pair, body, 0, body.len()) {
        let slot = s(group(body, &hit, if hit[2].is_some() { 1 } else { 2 }));
        let value = s(group(body, &hit, 3));
        if !re(&format!(r"(?:^|,)\s*s16\s+{value}\s*(?=,|\Z)")).search(parameters, 0).is_some() {
            continue;
        }
        let (start, _) = span(&hit, 0);
        let (a, b) = span(&hit, 4);
        if body[..start].iter().rfind(|c| !c.is_whitespace()).is_some_and(|&c| c != ';') {
            continue;
        }
        if !re_m(&format!(r"^[ \t]*s16\s*\*\s*{slot}\s*;")).search(&body[..start], 0).is_some() {
            continue;
        }
        let offset = part.opening + 1;
        out.push((cs(FAMILY), edit(source, &[(offset + a, offset + b, cs(&format!("(u16)*{slot}")))])));
    }
    out
}

pub fn dispatch(function: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    if function != "stored_halfword_mask_readback.variants" {
        return None;
    }
    let found = variants(&text(args[0]), &text(args[1]), &text(args[2]));
    Some(list(&found, |(family, source)| tuple(&[s(family), s(source)])))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "void f(void *base, s16 n) {
    s16 *slot;
    int bits;
    slot = (s16 *)((s8 *)base + 4);
    (*slot) = n;
    bits = n & 0xFFFF;
    consume(bits);
}
";

    fn proposals(source: &str) -> Vec<(Text, Text)> {
        variants(&cs(source), &cs("f"), &[])
    }

    #[test]
    fn reuses_the_unsigned_bits_of_the_immediately_stored_value() {
        for source in [SOURCE.to_string(), SOURCE.replace("(*slot)", "*slot")] {
            let found = proposals(&source);
            assert_eq!(found.len(), 1);
            assert_eq!(s(&found[0].1), source.replace("n & 0xFFFF", "(u16)*slot"));
        }
    }

    #[test]
    fn preserves_other_widths_and_values() {
        for source in [
            SOURCE.replace("s16 *slot", "s32 *slot"),
            SOURCE.replace("s16 n", "s32 n"),
            SOURCE.replace("0xFFFF", "0xFF"),
            SOURCE.replace("(*slot) = n;", "(*slot) = 1;"),
        ] {
            assert!(proposals(&source).is_empty());
        }
    }

    #[test]
    fn preserves_volatile_conditional_and_interrupted_stores() {
        for source in [
            SOURCE.replace("s16 *slot", "volatile s16 *slot"),
            SOURCE.replace("    (*slot) = n;", "    if (n)\n        (*slot) = n;"),
            SOURCE.replace("    bits =", "    change_memory();\n    bits ="),
        ] {
            assert!(proposals(&source).is_empty());
        }
    }
}
