//! Keep two ordered signed range comparisons as separate branches.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close, group, re, re_m, span};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;
const FAMILY: &str = "signed_range_guard_split";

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

fn target_supports(asm: &[char]) -> bool {
    let assembly: String = asm.iter().collect();
    let lines = assembly
        .lines()
        .map(|line| {
            let line = line.trim();
            line.strip_prefix("/*")
                .and_then(|row| row.split_once("*/"))
                .map_or(line, |(_, instruction)| instruction.trim())
        })
        .collect::<Vec<_>>()
        .join("\n");
    re_m(concat!(
        r"^slt[ \t]+(?P<cmp>\$\w+),[ \t]*(?P<value>\$\w+),[ \t]*(?P<high>\$s[0-7])\n",
        r"beqz[ \t]+(?P=cmp),[ \t]*\S+\n",
        r"slt[ \t]+(?P=cmp),[ \t]*(?P=value),[ \t]*(?!(?P=high)\b)\$s[0-7]\n",
        r"bnel[ \t]+(?P=cmp),[ \t]*\$zero,[ \t]*\S+$"
    ))
    .search(&cs(&lines), 0)
    .is_some()
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let body = part.body();
    let candidate = re_m(&format!(
        r"^([ \t]*)if\s*\(\s*\(\s*({IDENT})\s*<\s*({IDENT})\s*\)\s*&&\s*\(\s*\2\s*>=\s*({IDENT})\s*\)\s*\)(?=\s*\{{)"
    ));
    let hits = candidate.find_all(body);
    let [hit] = hits.as_slice() else {
        return vec![];
    };
    let (start, end) = span(hit, 0);
    let offset = part.opening + 1;
    if body[start..end] != source[offset + start..offset + end] {
        return vec![];
    }
    let Some(block_start) = (end..body.len()).find(|&i| body[i] == '{') else {
        return vec![];
    };
    let Some(block_end) = close(body, block_start, '{', '}') else {
        return vec![];
    };
    if re(r"\s*else\b").match_at(&body[block_end..], 0).is_some() || !target_supports(asm) {
        return vec![];
    }
    let get = |i| group(body, hit, i).iter().collect::<String>();
    let (indent, value, high, low) = (get(1), get(2), get(3), get(4));
    let replacement = cs(&format!(
        "{indent}if ({value} < {high})\n{indent}if ({value} >= {low})"
    ));
    vec![(
        cs(FAMILY),
        edit(source, &[(offset + start, offset + end, replacement)]),
    )]
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    let [source, function, asm] = args else {
        return None;
    };
    if name != "signed_range_guard_split.variants" {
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
    const SOURCE: &str = "void emit(s32 high, s32 low, s32 value) {
    if ((value < high) && (value >= low)) {
        emit_packet();
    }
}";
    const ASM: &str = "slt $v0, $v1, $s7
beqz $v0, .Lskip
slt $v0, $v1, $s6
bnel $v0, $zero, .Lnext";

    #[test]
    fn preserves_the_order_and_splits_the_two_guards() {
        assert_eq!(
            variants(&cs(SOURCE), &cs("emit"), &cs(ASM)),
            vec![(
                cs(FAMILY),
                cs(&SOURCE.replace(
                    "if ((value < high) && (value >= low))",
                    "if (value < high)\n    if (value >= low)"
                ))
            ),]
        );
    }

    #[test]
    fn refuses_an_else_arm_and_unrelated_target_comparisons() {
        let alternative = SOURCE.replace("    }", "    } else { fallback(); }");
        assert!(variants(&cs(&alternative), &cs("emit"), &cs(ASM)).is_empty());
        assert!(variants(&cs(SOURCE), &cs("emit"), &cs(&ASM.replace("$s6", "$s7"))).is_empty());
        assert!(variants(&cs(SOURCE), &cs("emit"), &cs(&ASM.replace("bnel", "bnez"))).is_empty());
    }
}
