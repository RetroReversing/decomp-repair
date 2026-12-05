//! Separate the masked index from a sibling arm's threshold and fence its positive update.
use super::call_lifetime_repairs::block_path;
use super::integer_repair_support::{address_taken, edit, view, IDENT};
use super::pattern_repairs::{close, group, re, re_m, span, Edit};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;
const FAMILY: &str = "split_masked_index_threshold_fence";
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

fn target_supports(asm: &[char], array: &str, threshold: &str) -> bool {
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
    let index = re_m(&format!(
        concat!(
            r"^andi[ \t]+\$a3,\s*\$\w+,\s*(?:0[xX][fF]{{2}}|255)\n",
            r"lui[ \t]+(\$\w+),\s*%hi\({array}\)\n",
            r"addiu[ \t]+\1,\s*\1,\s*%lo\({array}\)\n",
            r"sll[ \t]+\$\w+,\s*\$a3,\s*1$",
        ),
        array = array,
    ));
    let limit = re_m(&format!(
        r"^lui[ \t]+\$t0,\s*%hi\({threshold}\)\nlh[ \t]+\$t0,\s*%lo\({threshold}\)\(\$t0\)$",
    ));
    let counter = re_m(r"^addiu[ \t]+\$a3,\s*\$a3,\s*(?:0x1|1)$");
    let compare = re_m(r"^slt[ \t]+\$v0,\s*\$v0,\s*\$t0$");
    let Some(index) = index.search(&lines, 0) else {
        return false;
    };
    let Some(limit) = limit.search(&lines, span(&index, 0).1) else {
        return false;
    };
    let Some(compare) = compare.search(&lines, span(&limit, 0).1) else {
        return false;
    };
    counter.search(&lines, span(&compare, 0).1).is_some()
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    if re(r"\bsll\s+\$\w+,\s*\$a3,\s*1\b").search(asm, 0).is_none() {
        return vec![];
    }
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let body = part.body();
    let mode = re_m(&format!(
        concat!(
            r"^[ \t]*if\s*\({id}\s*==\s*(?:2|0x2)\)\s*\{{\s*",
            r"({id})\s*=\s*{id}\s*&\s*(?:0[xX][fF]{{2}}|255);\s*",
            r"\{{\s*u8\s*\*\s*({id})\s*=\s*({id});\s*",
            r"{id}\s*=\s*\2\s*\+\s*\1\s*\*\s*2;\s*\}}",
        ),
        id = IDENT,
    ));
    let arms = mode.find_all(body);
    let [arm] = arms.as_slice() else {
        return vec![];
    };
    let (start, prefix_end) = span(arm, 0);
    let Some(opening) = body[start..prefix_end]
        .iter()
        .position(|&c| c == '{')
        .map(|n| start + n)
    else {
        return vec![];
    };
    let Some(end) = close(body, opening, '{', '}') else {
        return vec![];
    };
    let else_arm = re(r"\s*else\s*\{");
    let Some(next) = else_arm.match_at(&body[end..], 0) else {
        return vec![];
    };
    let else_opening = end + span(&next, 0).1 - 1;
    let Some(else_end) = close(body, else_opening, '{', '}') else {
        return vec![];
    };
    let shared = group(body, arm, 1);
    let array: String = group(body, arm, 3).iter().collect();
    let shared_name: String = shared.iter().collect();
    let shared_word = re(&format!(r"\b{shared_name}\b"));
    let changed = shared_word.find_all(&body[opening + 1..end]);
    if changed.len() != 3
        || shared_word.find_all(&body[..start]).len() != 1
        || shared_word.search(&body[else_end..], 0).is_some()
        || address_taken(body, shared)
    {
        return vec![];
    }
    let write = re(&format!(r"\*\(\s*{IDENT}\s*\+\s*{shared_name}\s*\)\s*="));
    if write.find_all(&body[prefix_end..end]).len() != 1 {
        return vec![];
    }
    let other_arm = &body[else_opening + 1..else_end - 1];
    let limit = re(&format!(
        r"\b{shared_name}\s*=\s*({IDENT});\s*\}}\s*else\s*\{{\s*{shared_name}\s*=\s*\1\s*-\s*1;",
    ));
    let Some(threshold_assignment) = limit.search(other_arm, 0) else {
        return vec![];
    };
    let threshold: String = group(other_arm, &threshold_assignment, 1).iter().collect();
    let positive = re(&format!(
        concat!(
            r"if\s*\({id}\s*>\s*0\)\s*\{{\s*",
            r"(?P<test>if\s*\(\(\(\(s16\s*\*\)\s*{array}\)\[(?P<index>{id})\]\)\s*<\s*{limit}\)\s*\{{\s*",
            r"\(\(s16\s*\*\)\s*{array}\)\[(?P=index)\]\s*=\s*\(\(\(s16\s*\*\)\s*{array}\)\[(?P=index)\]\)\s*\+\s*1;\s*\}})",
            r"\s*\}}\s*else\s*\{{",
        ),
        id = IDENT,
        array = array,
        limit = shared_name,
    ));
    let Some(positive_test) = positive.search(other_arm, span(&threshold_assignment, 0).1) else {
        return vec![];
    };
    let (then_start, then_end) = span(&positive_test, positive.names["test"]);
    let count = re(&format!(
        r"do\s*\{{\s*({IDENT})\s*=\s*0;\s*\}}\s*while\s*\(0\);"
    ));
    let Some(init) = count.search(&other_arm[..then_start], span(&threshold_assignment, 0).1)
    else {
        return vec![];
    };
    let counter: String = group(other_arm, &init, 1).iter().collect();
    let step = re(&format!(
        r"\+\+\s*{counter}\s*;[^{{}}]*\}}\s*while\s*\(\s*{counter}\s*<"
    ));
    if step.search(other_arm, then_end).is_none() || !target_supports(asm, &array, &threshold) {
        return vec![];
    }

    let a = part.opening + 1;
    let mode_scope = block_path(&part, a + start);
    let locals = re_m(&format!(r"^[ \t]*s32\s+({IDENT})\s*;"));
    let available: Vec<_> = locals
        .find_all(&body[..start])
        .into_iter()
        .filter_map(|decl| {
            if !mode_scope.starts_with(&block_path(&part, a + span(&decl, 0).0)) {
                return None;
            }
            let local = group(body, &decl, 1);
            let text: String = local.iter().collect();
            (re(&format!(r"\b{text}\b")).find_all(body).len() == 1).then(|| local.to_vec())
        })
        .collect();
    let [index] = available.as_slice() else {
        return vec![];
    };
    // The masked value is confined to its own arm, and both alternatives
    // retain the real per-iteration increment. The one-shot wrapper moves
    // no operations across either test.
    let mut edits: Vec<Edit> = changed
        .iter()
        .map(|reference| {
            let (first, last) = span(reference, 0);
            (
                a + opening + 1 + first,
                a + opening + 1 + last,
                index.clone(),
            )
        })
        .collect();
    let test = a + else_opening + 1;
    edits.push((test + then_start, test + then_start, cs("do { ")));
    edits.push((test + then_end, test + then_end, cs(" } while (0);")));
    vec![(cs(FAMILY), edit(source, &edits))]
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    let [source, function, asm] = args else {
        return None;
    };
    if name != "split_masked_index_threshold_fence.variants" {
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

    const SOURCE: &str = "void step(int mode, int selector, int direction, int n) {
    int threshold;
    s32 other;
    s32 count;
    u8 *cell;
    if (mode == 2) {
        threshold = selector & 0xFF;
        { u8 *bytes = table; cell = bytes + threshold * 2; }
        *(flags + threshold) = *cell;
    } else {
        if (selector)
            { threshold = limit; }
        else
            { threshold = limit - 1; }
        do { count = 0; } while (0);
        if (n > 0) {
            do {
                if (direction > 0) {
                    if ((((s16 *) table)[selector]) < threshold) {
                        ((s16 *) table)[selector] = (((s16 *) table)[selector]) + 1;
                    }
                } else {
                    visit();
                }
                ++count;
            } while (count < n);
        }
    }
}";
    const ASM: &str = "andi $a3, $t1, 0xFF
lui $a2, %hi(table)
addiu $a2, $a2, %lo(table)
sll $a0, $a3, 1
lui $t0, %hi(limit)
lh $t0, %lo(limit)($t0)
slt $v0, $v0, $t0
addiu $a3, $a3, 1";

    #[test]
    fn separates_the_masked_index_and_fences_only_the_positive_update() {
        let result = variants(&cs(SOURCE), &cs("step"), &cs(ASM));
        assert_eq!(result.len(), 1);
        let generated: String = result[0].1.iter().collect();
        assert!(generated.contains("other = selector & 0xFF;"));
        assert!(generated.contains("cell = bytes + other * 2;"));
        assert!(generated.contains("*(flags + other)"));
        assert!(generated.contains("do { if ((((s16 *) table)[selector]) < threshold)"));
        assert!(generated.contains("} } while (0);\n                } else"));
        assert!(generated.contains("do { count = 0; } while (0);"));
    }

    #[test]
    fn requires_separate_target_registers_and_the_unconditional_loop_step() {
        assert!(variants(&cs(SOURCE), &cs("step"), &cs(&ASM.replace("$a3", "$t0"))).is_empty());
        assert!(variants(
            &cs(&SOURCE.replace("                ++count;", "")),
            &cs("step"),
            &cs(ASM)
        )
        .is_empty());
    }
}
