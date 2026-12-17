//! Give the literal in a packet refill branch its own local before testing the count.
use super::compiler_phase_repairs::fresh;
use super::integer_abi::scalar;
use super::integer_repair_support::{edit, integer, view, IDENT, NUMBER};
use super::pattern_repairs::{close, finditer, group, re, re_m, rstrip, span};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;
const FAMILY: &str = "localize_packet_refill_count";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 109,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let refill = re_m(&format!(
        concat!(
            r"^([ \t]*)if \(([^;{{}}\r\n]+->{id}) < ({num})\) \{{(\r?\n)",
            r"[ \t]*({id}) = ({id});\r?\n",
            r"[ \t]*\2 = ({num});\r?\n",
            r"[ \t]*\6 = \5 - ({num});"
        ),
        id = IDENT,
        num = NUMBER
    ));
    let sites = finditer(&refill, clean, part.opening + 1, part.end);
    if sites.is_empty() {
        return vec![];
    }
    let context = [header, &['\n'], &clean[..part.opening]].concat();
    if scalar(&cs("s32"), &context, Some(&cs("mips")), &[]) != Some((32, true))
        || re_m(r"##|\\\r?\n|^[ \t]*#[ \t]*(?:include|undef)\b|\b(?:__LINE__|__COUNTER__)\b")
            .search(&context, 0)
            .is_some()
        || re(r"\b(?:__LINE__|__COUNTER__)\b")
            .search(part.body(), 0)
            .is_some()
    {
        return vec![];
    }
    let macros = re_m(&format!(r"^[ \t]*#[ \t]*define[ \t]+({IDENT})\b"));
    let definitions = macros.find_all(&context);
    let tokens = re(IDENT);
    let local = cs(&fresh(source, header, "availableSlots"));
    let alternative = re(r"[ \t\r\n]*else[ \t\r\n]*\{");
    let mut children = Vec::new();
    for site in sites {
        let (start, limit) = span(&site, 0);
        let count = group(clean, &site, 7);
        let (Some(threshold), Some(slots), Some(decrement)) = (
            integer(group(clean, &site, 3)),
            integer(count),
            integer(group(clean, &site, 8)),
        ) else {
            continue;
        };
        if !(1..=0xff).contains(&threshold)
            || !(threshold..=0xffff).contains(&slots)
            || !(1..=0xffff).contains(&decrement)
            || group(clean, &site, 5) == group(clean, &site, 6)
            || !matches!(rstrip(&clean[..start]).last(), Some(';' | '{' | '}'))
            || source[start..limit] != clean[start..limit]
            || tokens.find_all(&clean[start..limit]).iter().any(|token| {
                definitions.iter().any(|definition| {
                    group(&clean[start..limit], token, 0) == group(&context, definition, 1)
                })
            })
        {
            continue;
        }
        let (first, after_first) = span(&site, 4);
        let Some(then_end) = close(clean, first - 1, '{', '}') else {
            continue;
        };
        let Some(other) = alternative.match_at(&clean[then_end..part.end], 0) else {
            continue;
        };
        let else_open = then_end + span(&other, 0).1 - 1;
        let Some(end) = close(clean, else_open, '{', '}') else {
            continue;
        };
        let region = &clean[start..end];
        if re_m(&format!(r"^[ \t]*(?:case\b|default\s*:|{IDENT}\s*:)"))
            .search(region, 0)
            .is_some()
        {
            continue;
        }

        let indent = group(clean, &site, 1);
        let newline = &source[first..after_first];
        let setup = [
            indent,
            &cs("{"),
            newline,
            indent,
            &cs("s32 "),
            &local,
            &cs(" = "),
            count,
            &cs(";"),
            newline,
        ]
        .concat();
        let close_scope = [newline, indent, &cs("}")].concat();
        let (lo, hi) = span(&site, 7);
        children.push((
            cs(FAMILY),
            edit(
                source,
                &[
                    (start, start, setup),
                    (lo, hi, local.clone()),
                    (end, end, close_scope),
                ],
            ),
        ));
        if children.len() == 12 {
            break;
        }
    }
    children
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    if name != "localize_packet_refill_count.variants" {
        return None;
    }
    let [source, function, header] = args else {
        return None;
    };
    Some(list(
        &variants(&text(source), &text(function), &text(header)),
        |(family, child)| tuple(&[s(family), s(child)]),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEADER: &str = "typedef signed int s32;";
    const SOURCE: &str = concat!(
        "void *f(void) {\nvoid *base;\nvoid *cursor;\n",
        "if (((PacketBucket *)buckets)->remaining < 2) {\n",
        "base = globalEnd;\n",
        "((PacketBucket *)buckets)->remaining = 0x10;\n",
        "globalEnd = base - 0x88;\n",
        "if (base != 0) {\ncursor = base - 8;\n} else {\ncursor = base;\n}\n",
        "} else {\ncursor = ((PacketBucket *)buckets)->next;\n}\nreturn cursor;\n}\n"
    );

    #[test]
    fn names_only_the_literal_in_the_refill_branch() {
        let expected = SOURCE
            .replace(
                "if (((PacketBucket *)buckets)->remaining",
                "{\ns32 availableSlots = 0x10;\nif (((PacketBucket *)buckets)->remaining",
            )
            .replace("->remaining = 0x10;", "->remaining = availableSlots;")
            .replace("return cursor;", "}\nreturn cursor;");
        assert_eq!(
            variants(&cs(SOURCE), &cs("f"), &cs(HEADER)),
            [(cs(FAMILY), cs(&expected))]
        );
        let crlf = |source: &str| source.replace('\n', "\r\n");
        assert_eq!(
            variants(&cs(&crlf(SOURCE)), &cs("f"), &cs(HEADER)),
            [(cs(FAMILY), cs(&crlf(&expected)))]
        );
        let collision = format!("{HEADER}\n#define availableSlots used_elsewhere");
        let children = variants(&cs(SOURCE), &cs("f"), &cs(&collision));
        assert_eq!(children.len(), 1);
        assert!(!children[0]
            .1
            .iter()
            .collect::<String>()
            .contains("s32 availableSlots ="));
    }

    #[test]
    fn skips_mismatched_stores_labels_and_macro_conditions() {
        for input in [
            SOURCE.replace("->remaining = 0x10", "->capacity = 0x10"),
            SOURCE.replace("globalEnd = base -", "otherEnd = base -"),
            SOURCE.replace("cursor = base - 8;", "resume:\ncursor = base - 8;"),
            SOURCE.replace(
                "if (((PacketBucket *)buckets)->remaining",
                "if (disabled)\nif (((PacketBucket *)buckets)->remaining",
            ),
        ] {
            assert!(variants(&cs(&input), &cs("f"), &cs(HEADER)).is_empty());
        }
        assert!(variants(&cs(SOURCE), &cs("f"), &cs("#define s32 signed int")).is_empty());
        let hidden = format!("{HEADER}\n#define buckets getBuckets()");
        assert!(variants(&cs(SOURCE), &cs("f"), &cs(&hidden)).is_empty());
    }
}
