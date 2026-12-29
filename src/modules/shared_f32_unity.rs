//! Share one literal across two float stores and an existing single-precision product.
use super::equal_value_flow::macros_safe;
use super::integer_repair_support::{edit, view, IDENT};
use super::mips_return_paths::graph;
use super::pattern_repairs::{group, re, span, Edit};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;
const FAMILY: &str = "shared_f32_unity";
const LOCAL: &str = "unity";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "asm", "header"],
    order: 110,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn native(asm: &[char], name: &[char], offsets: [u16; 3]) -> bool {
    let Ok(Some((rows, edges))) = graph(asm, &[]) else {
        return false;
    };
    let text: String = asm.iter().collect();
    let name: String = name.iter().collect();
    let mut entries = text
        .lines()
        .filter_map(|line| line.trim_start().strip_prefix("glabel "));
    if entries.next().map(str::trim) != Some(name.as_str())
        || entries.next().is_some()
        || text.lines().any(|line| {
            let op = line.split_whitespace().next();
            matches!(
                op,
                Some("alabel" | "dlabel" | "jlabel" | ".globl" | ".global" | ".ent")
            )
        })
    {
        return false;
    }
    let words: Vec<_> = text
        .lines()
        .filter_map(|line| {
            let (head, _) = line.trim_start().strip_prefix("/*")?.split_once("*/")?;
            let [_, pc, word] = head.split_whitespace().collect::<Vec<_>>()[..] else {
                return None;
            };
            Some((
                u32::from_str_radix(pc, 16).ok()?,
                u32::from_str_radix(word, 16).ok()?,
            ))
        })
        .collect();
    if words.len() != rows.len()
        || words
            .windows(2)
            .any(|p| p[0].0.checked_add(4) != Some(p[1].0))
    {
        return false;
    }
    // The graph's direct branch edges do not include call targets.
    if words.iter().any(|&(pc, word)| {
        let op = word >> 26;
        let dest = (pc.wrapping_add(4) & 0xF000_0000) | ((word & 0x03FF_FFFF) << 2);
        (op == 3 && words.iter().any(|&(at, _)| at == dest))
            || (op == 0 && word & 63 == 9)
            || (op == 1 && matches!((word >> 16) & 31, 16..=19))
    }) {
        return false;
    }
    let mut previous = 0;
    let mut unity = None;
    let mut product = None;
    let mut base = None;
    let mut stored = 0;
    for (i, &(_, word)) in words.iter().take(128).enumerate() {
        let op = word >> 26;
        let rs = (word >> 21) & 31;
        let rt = (word >> 16) & 31;
        let rd = (word >> 11) & 31;
        let fd = (word >> 6) & 31;
        let funct = word & 63;
        if op == 0x39 {
            let offset = word as u16;
            if offsets.contains(&offset) {
                if stored >= offsets.len()
                    || offset != offsets[stored]
                    || base.is_some_and(|b| b != rs)
                    || (if stored < 2 { unity } else { product }) != Some(rt)
                {
                    return false;
                }
                stored += 1;
                base = Some(rs);
                if stored == offsets.len() {
                    return !edges.iter().any(|&(_, target)| target > 0 && target <= i);
                }
            }
        }
        let (gpr, fpr) = match op {
            0 if matches!(funct, 0 | 2 | 3 | 0x20..=0x27 | 0x2A | 0x2B) => (Some(rd), None),
            8..=15 | 0x20..=0x25 => (Some(rt), None),
            0x28 | 0x29 | 0x2B | 0x39 => (None, None),
            0x31 => (None, Some((rt, false))),
            0x11 if rs == 4 && word & 0x7FF == 0 => {
                if unity.is_none() && rt != 0 && previous == (0x3C00_3F80 | (rt << 16)) {
                    unity = Some(rd);
                } else if unity == Some(rd) {
                    return false;
                }
                (None, Some((rd, false)))
            }
            0x11 if matches!((rs, funct), (16, 2 | 0x21) | (17, 1)) => {
                if rs == 16 && funct == 2 && unity == Some(rd) {
                    if product.is_some() || stored != 2 || unity == Some(rt) || unity == Some(fd) {
                        return false;
                    }
                    product = Some(fd);
                }
                (None, Some((fd, rs == 17 || funct == 0x21)))
            }
            _ => return false,
        };
        if gpr.is_some() && gpr == base {
            return false;
        }
        if let Some((reg, pair)) = fpr {
            // The defining instructions themselves are allowed; all later writes
            // to the value, including either half of a double, fail closed.
            let defines_unity = op == 0x11
                && rs == 4
                && unity == Some(reg)
                && previous == (0x3C00_3F80 | (rt << 16));
            let defines_product =
                op == 0x11 && rs == 16 && funct == 2 && unity == Some(rd) && product == Some(reg);
            let writes = |wanted| wanted == reg || (pair && wanted & !1 == reg & !1);
            if (unity.is_some_and(writes) && !defines_unity)
                || (product.is_some_and(writes) && !defines_product)
            {
                return false;
            }
        }
        previous = word;
    }
    false
}

pub fn variants(
    source: &[char],
    name: &[char],
    asm: &[char],
    header: &[char],
) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let body = part.body();
    let stores = re(&format!(
        r"(?m)^[ \t]*\*\(f32[ \t]*\*\)\((?P<base>{IDENT})[ \t]*\+[ \t]*(?P<off>0x[0-9A-Fa-f]+)\)[ \t]*=[ \t]*(?P<one>1\.0[fF]|\(f32\)[ \t]*1\.0)(?:[ \t]*\*[ \t]*(?P<scale>{IDENT}))?[ \t]*;"
    ));
    let hits = stores.find_all(body);
    let [a, b, c] = hits.as_slice() else {
        return vec![];
    };
    let base = group(body, a, 1);
    let scale = group(body, c, 4);
    if a[8].is_some()
        || b[8].is_some()
        || scale.is_empty()
        || group(body, b, 1) != base
        || group(body, c, 1) != base
        || re(r"[{}#]|\b(?:if|else|for|while|switch|goto|case|default|asm|__asm__)\b")
            .search(&body[..span(c, 0).1], 0)
            .is_some()
        || re(r"(?m)^\s*#\s*(?:include|if|ifdef|ifndef|elif|else|endif|undef)\b")
            .search(clean, 0)
            .is_some()
    {
        return vec![];
    }
    let scale_name: String = scale.iter().collect();
    let base_name: String = base.iter().collect();
    let base_declaration = re(&format!(
        r"(?m)^[ \t]*(?:u8|char)[ \t]*\*[ \t]*{base_name}[ \t]*;"
    ));
    if base_declaration.find_all(body).len() != 1 {
        return vec![];
    }
    let between = &body[span(a, 0).1..span(c, 0).0];
    if re(&format!(r"\b{base_name}\s*(?:[+*/%&|^-]?=(?!=)|\+\+|--)"))
        .search(between, 0)
        .is_some()
        || re(r"(?m)^\s*#\s*(?:include|undef)\b")
            .search(header, 0)
            .is_some()
    {
        return vec![];
    }
    let declaration = re(&format!(r"(?m)^\s*f32[ \t]+{scale_name}[ \t]*;"));
    if declaration.find_all(body).len() != 1 {
        return vec![];
    }
    let local = re(r"\bunity\b");
    if local.search(source, 0).is_some()
        || local.search(header, 0).is_some()
        || !macros_safe(
            source,
            header,
            body,
            &[base.to_vec(), scale.to_vec(), cs("f32"), cs(LOCAL)],
        )
    {
        return vec![];
    }
    let parse = |hit: &[Option<usize>]| {
        let offset: String = group(body, hit, 2).iter().collect();
        u16::from_str_radix(offset.strip_prefix("0x")?, 16).ok()
    };
    let (Some(aoff), Some(boff), Some(coff)) = (parse(a), parse(b), parse(c)) else {
        return vec![];
    };
    if aoff == boff || aoff == coff || boff == coff || !native(asm, name, [aoff, boff, coff]) {
        return vec![];
    }
    let at = part.opening + 1;
    let declaration = declaration.find_all(body);
    let (_, end) = span(&declaration[0], 0);
    let (first_store, _) = span(a, 0);
    if end >= first_store {
        return vec![];
    }
    let mut edits: Vec<Edit> = vec![
        (at + end, at + end, cs("\n    f32 unity;")),
        (
            at + first_store,
            at + first_store,
            cs("    unity = (f32)1.0;\n"),
        ),
    ];
    edits.extend([a, b, c].map(|hit| {
        let (start, end) = span(hit, 3);
        (at + start, at + end, cs(LOCAL))
    }));
    vec![(cs(FAMILY), edit(source, &edits))]
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    (name == "shared_f32_unity.variants").then(|| {
        list(
            &variants(
                &text(args[0]),
                &text(args[1]),
                &text(args[2]),
                &text(args[3]),
            ),
            |(family, child)| tuple(&[s(family), s(child)]),
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn listing(words: &[(u32, &str)]) -> Text {
        cs(&format!(
            "glabel sample\n{}",
            words
                .iter()
                .enumerate()
                .map(|(i, (word, instruction))| {
                    format!(
                        "/* {:04X} {:08X} {word:08X} */ {instruction}\n",
                        i * 4,
                        0x8000_1000 + i * 4
                    )
                })
                .collect::<String>()
        ))
    }

    const WORDS: [(u32, &str); 8] = [
        (0x3C08_3F80, "lui $t0, 0x3F80"),
        (0x4488_2000, "mtc1 $t0, $f4"),
        (0xE484_0000, "swc1 $f4, 0($a0)"),
        (0xE484_0004, "swc1 $f4, 4($a0)"),
        (0x4606_2202, "mul.s $f8, $f4, $f6"),
        (0xE488_0008, "swc1 $f8, 8($a0)"),
        (0x03E0_0008, "jr $ra"),
        (0, "nop"),
    ];

    #[test]
    fn retains_store_order_and_existing_product() {
        let source = "void sample(char *storage) {\n    char *p;\n    f32 scale;\n    p = storage;\n    scale = read();\n    *(f32 *)(p + 0x0) = 1.0f;\n    *(f32 *)(p + 0x4) = 1.0f;\n    *(f32 *)(p + 0x8) = 1.0f * scale;\n}\n";
        let expected = source
            .replace("f32 scale;", "f32 scale;\n    f32 unity;")
            .replace(
                "    *(f32 *)(p + 0x0)",
                "    unity = (f32)1.0;\n    *(f32 *)(p + 0x0)",
            )
            .replace("1.0f", "unity");
        let asm = listing(&WORDS);
        assert_eq!(
            variants(&cs(source), &cs("sample"), &asm, &[]),
            vec![(cs(FAMILY), cs(&expected))]
        );
        assert!(variants(
            &cs(source),
            &cs("sample"),
            &asm,
            &cs("#define scale other\n")
        )
        .is_empty());
        assert!(variants(
            &cs(&source.replace("1.0f * scale", "scale * 1.0f")),
            &cs("sample"),
            &asm,
            &[]
        )
        .is_empty());
    }

    #[test]
    fn refuses_branch_entry_clobber_offsets_and_order() {
        for (at, word) in [
            (6, (0x0800_0402, "j 0x80001008")),
            (2, (0x4620_0141, "sub.d $f5, $f0, $f0")),
            (2, (0x4480_2000, "mtc1 $zero, $f4")),
            (2, (0xE484_0004, "swc1 $f4, 4($a0)")),
            (4, (0x4604_3202, "mul.s $f8, $f6, $f4")),
        ] {
            let mut words = WORDS;
            words[at] = word;
            assert!(
                !native(&listing(&words), &cs("sample"), [0, 4, 8]),
                "{word:?}"
            );
        }
        let mut words = WORDS.to_vec();
        words.insert(2, (0x4620_0141, "sub.d $f5, $f0, $f0"));
        assert!(!native(&listing(&words), &cs("sample"), [0, 4, 8]));
    }
}
