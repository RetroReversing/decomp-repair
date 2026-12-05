//! Keep a scheduling fence around the first byte snapshot and leave the following loads and stores together.
use super::integer_repair_support::{edit, integer, view, IDENT, NUMBER};
use super::pattern_repairs::{group, re, re_m, span};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;
const FAMILY: &str = "narrow_first_byte_load_fence";
pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "asm"],
    order: 100,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn target_supports(asm: &[char], first: i128, second: i128) -> bool {
    let assembly: String = asm.iter().collect();
    let lines = assembly
        .lines()
        .map(|line| {
            let line = line.trim();
            if line.starts_with("/*") {
                line.split_once("*/").map_or(line, |(_, body)| body.trim())
            } else {
                line
            }
        })
        .collect::<Vec<_>>()
        .join("\n");
    let lines = cs(&lines);
    let gate = re_m(&format!(
        concat!(
            r"^lbu[ \t]+(\$s[0-7]),\s*({n})\((\$a[0-3])\)\n",
            r"lbu[ \t]+(\$s[0-7]),\s*({n})\(\3\)\n",
            r"sb[ \t]+\$\w+,\s*({n})\(\$sp\)\n",
            r"beqz[ \t]+\3,\s*\.?{ident}\n",
            r"sb[ \t]+\$zero,\s*({n})\(\$sp\)$",
        ),
        n = NUMBER,
        ident = IDENT,
    ));
    gate.find_all(&lines).iter().any(|hit| {
        let number = |k| integer(group(&lines, hit, k));
        group(&lines, hit, 1) != group(&lines, hit, 4)
            && number(2) == Some(first)
            && number(5) == Some(second)
            && number(6).and_then(|offset| offset.checked_add(1)) == number(7)
            && number(7).is_some()
    })
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let body = part.body();
    let fence = re_m(&format!(
        concat!(
            r"^[ \t]*do[ \t]*\{{[ \t]*\n",
            r"[ \t]*({i})\s*=\s*\(\*\(u8\s*\*\)\(\(s8\s*\*\)({i})\s*\+\s*({n})\)\);[ \t]*\n",
            r"([ \t]*({i})\s*=\s*\(\*\(u8\s*\*\)\(\(s8\s*\*\)\2\s*\+\s*({n})\)\);[ \t]*\n)",
            r"[ \t]*({i})\[0\]\s*=\s*{i};[ \t]*\n",
            r"[ \t]*\7\[1\]\s*=\s*0;[ \t]*\n",
            r"([ \t]*\}}[ \t]*while\s*\(0\);[ \t]*\n)",
            r"[ \t]*if\s*\(\s*\2\s*!=\s*NULL\s*\)\s*\{{",
        ),
        i = IDENT,
        n = NUMBER,
    ));
    let candidates = fence.find_all(body);
    let [hit] = candidates.as_slice() else {
        return vec![];
    };
    let (Some(first), Some(second)) = (integer(group(body, hit, 3)), integer(group(body, hit, 6)))
    else {
        return vec![];
    };
    if first.checked_add(1) != Some(second) || !target_supports(asm, first, second) {
        return vec![];
    }
    let string = |i| group(body, hit, i).iter().collect::<String>();
    let (first, second, array) = (string(1), string(5), string(7));
    if first == second || first == array || second == array {
        return vec![];
    }
    let prefix = &body[..span(hit, 0).0];
    let array_decl = re(&format!(r"\bs8\s+{array}\s*\[\s*2\s*\]\s*;"));
    if array_decl.find_all(prefix).len() != 1 {
        return vec![];
    }
    let at = part.opening + 1;
    let (end_begin, end_end) = span(hit, 8);
    let second_begin = span(hit, 4).0;
    vec![(
        cs(FAMILY),
        edit(
            source,
            &[
                (
                    at + second_begin,
                    at + second_begin,
                    source[at + end_begin..at + end_end].to_vec(),
                ),
                (at + end_begin, at + end_end, vec![]),
            ],
        ),
    )]
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    let [source, function, asm] = args else {
        return None;
    };
    if name != "narrow_first_byte_load_fence.variants" {
        return None;
    }
    Some(list(
        &variants(&text(source), &text(function), &text(asm)),
        |(family, source)| tuple(&[s(family), s(source)]),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "u8 sample(void *p, s8 seed) {
    s8 box[2];
    u8 high;
    u8 low;
    do {
    low = (*(u8 *)((s8 *)p + 4));
    high = (*(u8 *)((s8 *)p + 5));
    box[0] = seed;
    box[1] = 0;
    } while (0);
    if (p != NULL) {
        observe(box, low);
    }
    return high;
}";
    const ASM: &str = "lbu $s2, 4($a3)
lbu $s3, 5($a3)
sb $s1, 40($sp)
beqz $a3, .Ldone
sb $zero, 41($sp)";

    #[test]
    fn moves_only_the_fence_end() {
        let candidates = variants(&cs(SOURCE), &cs("sample"), &cs(ASM));
        assert_eq!(candidates.len(), 1);
        let expected = SOURCE
            .replace("    } while (0);\n", "")
            .replace("    high = ", "    } while (0);\n    high = ");
        assert_eq!(candidates[0].1, cs(&expected));
    }

    #[test]
    fn requires_matching_field_offsets_and_delay_slot_shape() {
        assert!(variants(
            &cs(SOURCE),
            &cs("sample"),
            &cs(&ASM.replace("5($a3)", "6($a3)"))
        )
        .is_empty());
        assert!(variants(
            &cs(SOURCE),
            &cs("sample"),
            &cs(&ASM.replace("41($sp)", "42($sp)"))
        )
        .is_empty());
        assert!(variants(
            &cs(&SOURCE.replace("    box[0]", "    return high;\n    box[0]")),
            &cs("sample"),
            &cs(ASM)
        )
        .is_empty());
    }
}
