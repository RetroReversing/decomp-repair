//! Recover the bounded walk of an unsigned byte from its backward-goto draft.
//!
//! The shifted byte always fits the byte type. Testing its low bit at the
//! head of the next iteration preserves the fallback test after each step.
use super::integer_repair_support::{edit, integer, view, IDENT, NUMBER};
use super::jutil::named;
use super::pattern_repairs::{close, group, re, re_m};
use super::target_guarded_record_byte_offset::plain_alias;
use super::{cs, RustRepairMeta};

type Text = Vec<char>;
const FAMILY: &str = "byte_bit_walk_with_fallback";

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
    let Some(part) = view(source, name) else { return vec![] };
    let signature = re(&format!(r"\bs32\s*\*\s*{}\s*\(\s*s32\s+({IDENT})\s*,\s*u8\s+({IDENT})\s*\)\s*\{{", s(name)));
    let Some(sig) = signature.search(&part.clean[..part.opening + 1], 0) else { return vec![] };
    let unused = s(group(&part.clean, &sig, 1));
    let bits = s(group(&part.clean, &sig, 2));
    let Some(close) = close(&part.clean, part.opening, '{', '}') else { return vec![] };
    let body = &part.clean[part.opening + 1..close - 1];
    let shape = re(&format!(concat!(
        r"\A\s*s32\s+(?P<index>{id})\s*;\s*u32\s+(?P<shifted>{id})\s*;\s*",
        r"u32\s+(?P<carrier>{id})\s*;\s*u32\s+(?P<outertemp>{id})\s*;\s*",
        r"(?P=index)\s*=\s*0\s*;\s*if\s*\(\s*!\s*\(\s*{bits}\s*&\s*1\s*\)\s*\)\s*\{{\s*",
        r"u32\s+(?P<temp>{id})\s*;\s*(?P=carrier)\s*=\s*{bits}\s*;\s*(?P<label>{id}):\s*",
        r"(?P=temp)\s*=\s*(?P=carrier)\s*>>\s*1\s*;\s*(?P=shifted)\s*=\s*(?P=temp)\s*;\s*",
        r"(?P=index)\s*\+=\s*1\s*;\s*if\s*\(\s*(?P=index)\s*>=\s*(?P<limit>{num})\s*\)\s*\{{\s*",
        r"return\s+&\s*(?P<fallback>{id})\s*;\s*\}}\s*",
        r"(?P=temp)\s*=\s*(?P=shifted)\s*&\s*1\s*;\s*(?P=carrier)\s*=\s*(?P=shifted)\s*&\s*(?:0[xX][fF][fF]|255)\s*;\s*",
        r"if\s*\(\s*(?P=temp)\s*\)\s*\{{\s*return\s+(?P<table>{id})\s*\[\s*(?P=index)\s*\]\s*;\s*\}}\s*",
        r"goto\s+(?P=label)\s*;\s*\}}\s*return\s+(?P=table)\s*\[\s*(?P=index)\s*\]\s*;\s*\Z"
    ), id = IDENT, num = NUMBER, bits = bits));
    let Some(hit) = shape.match_at(body, 0) else { return vec![] };
    let g = |key| named(&shape, body, &hit, key).unwrap();
    let (index, fallback, table) = (s(g("index")), s(g("fallback")), s(g("table")));
    let names = [&unused, &bits, &index, &fallback, &table];
    let intermediate = [s(g("shifted")), s(g("carrier")), s(g("temp"))];
    let outer_temp = s(g("outertemp"));
    if names.iter().enumerate().any(|(i, n)| names[..i].contains(n))
        || intermediate.iter().enumerate().any(|(i, n)| intermediate[..i].contains(n) || names.contains(&n))
        || names.contains(&&outer_temp) || intermediate[..2].contains(&outer_temp)
        || !integer(g("limit")).is_some_and(|limit| (1..=8).contains(&limit))
    {
        return vec![];
    }
    let mut context = header.to_vec();
    context.push('\n');
    context.extend_from_slice(source);
    if !plain_alias(&context, "s32", r"(?:signed\s+)?int")
        || !plain_alias(&context, "u32", r"unsigned(?:\s+int)?")
        || !plain_alias(&context, "u8", r"unsigned\s+char")
    {
        return vec![];
    }
    let externs = &part.clean[..part.opening];
    for (name, decl) in [
        (&table, format!(r"^[ \t]*extern\s+s32\s*\*\s*{table}\s*\[\s*\]\s*;")),
        (&fallback, format!(r"^[ \t]*extern\s+s32\s+{fallback}\s*;")),
    ] {
        let word = re(&format!(r"\b{name}\b"));
        if re_m(&decl).find_all(externs).len() != 1 || word.find_all(externs).len() != 1 || word.search(header, 0).is_some() {
            return vec![];
        }
    }
    let definitions = re_m(&format!(r"^[ \t]*#\s*(?:define|undef)\s+({IDENT})\b"));
    if definitions.find_all(&context).iter().any(|m| {
        let token = s(group(&context, m, 1));
        names.iter().any(|n| n.as_str() == token)
            || re(&format!(r"\b{token}\b")).search(body, 0).is_some()
            || matches!(token.as_str(), "s32" | "u32" | "u8")
    }) {
        return vec![];
    }

    let limit = s(g("limit"));
    let replacement = format!(
        "\n    s32 {index};\n\n    {index} = 0;\n    while (!({bits} & 1)) {{\n        {bits} >>= 1;\n        {index} += 1;\n        if ({index} >= {limit}) {{\n            return &{fallback};\n        }}\n    }}\n    return {table}[{index}];\n"
    );
    vec![(cs(FAMILY), edit(source, &[(part.opening + 1, close - 1, cs(&replacement))]))]
}

pub fn dispatch(function: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    if function != "byte_bit_walk_with_fallback.variants" {
        return None;
    }
    let found = variants(&text(args[0]), &text(args[1]), &text(args[2]));
    Some(list(&found, |(family, source)| tuple(&[s(family), s(source)])))
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEADER: &str = "typedef signed int s32;\ntypedef unsigned int u32;\ntypedef unsigned char u8;\n";
    const SOURCE: &str = "extern s32 fallback;
extern s32 *table[];
s32 *f(s32 unused, u8 bits) {
    s32 i;
    u32 shifted;
    u32 carrier;
    u32 test;

    i = 0;
    if (!(bits & 1)) {
        u32 test;
        carrier = bits;
again:
        test = carrier >> 1;
        shifted = test;
        i += 1;
        if (i >= 5) {
            return &fallback;
        }
        test = shifted & 1;
        carrier = shifted & 0xFF;
        if (test) {
            return table[i];
        }
        goto again;
    }
    return table[i];
}
";

    fn candidates(source: &str) -> Vec<(Text, Text)> {
        variants(&cs(source), &cs("f"), &cs(HEADER))
    }

    #[test]
    fn emits_the_byte_loop_and_keeps_fallback_before_the_next_bit_test() {
        let found = candidates(SOURCE);
        assert_eq!(found.len(), 1);
        let child = s(&found[0].1);
        assert!(child.contains("while (!(bits & 1)) {\n        bits >>= 1;\n        i += 1;"));
        assert!(child.contains("if (i >= 5) {\n            return &fallback;"));
        assert!(child.ends_with("    return table[i];\n}\n"));
    }

    #[test]
    fn declines_other_masks_missing_table_identity_and_changed_bypass() {
        for source in [
            SOURCE.replace("shifted & 0xFF", "shifted & 0xFE"),
            SOURCE.replace("extern s32 *table[]", "extern s32 table"),
            SOURCE.replace("    return table[i];\n}\n", "    return raw[i];\n}\n"),
            SOURCE.replace("return &fallback;", "return table[i];"),
        ] {
            assert!(candidates(&source).is_empty());
        }
    }

    #[test]
    fn array_choice_agrees_for_every_byte_and_supported_limit() {
        for bits in 0..=u8::MAX {
            for limit in 1..=8 {
                let original = {
                    let mut i = 0;
                    let mut carrier = u32::from(bits);
                    if bits & 1 != 0 {
                        Some(i)
                    } else {
                        loop {
                            let shifted = carrier >> 1;
                            i += 1;
                            if i >= limit { break None; }
                            carrier = shifted & 0xff;
                            if shifted & 1 != 0 { break Some(i); }
                        }
                    }
                };
                let rewritten = {
                    let mut i = 0;
                    let mut carrier = bits;
                    loop {
                        if carrier & 1 != 0 { break Some(i); }
                        carrier >>= 1;
                        i += 1;
                        if i >= limit { break None; }
                    }
                };
                assert_eq!(original, rewritten, "byte {bits}, limit {limit}");
            }
        }
    }
}
