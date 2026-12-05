//! Match the target's signed-halfword odd index and 624-byte store stride.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{group, re, re_m, span};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;
const FAMILY: &str = "odd_halfword_stride_chain";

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

fn target_supports(asm: &[char], table: &str) -> bool {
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
    re_m(&format!(
        concat!(
            r"^lh[ \t]+(?P<index>\$\w+),\s*(?:0x)?0\(\$\w+\)\n",
            r"sll[ \t]+(?P=index),\s*(?P=index),\s*(?:0x)?1\n",
            r"addiu[ \t]+(?P=index),\s*(?P=index),\s*(?:0x)?1\n",
            r"sll[ \t]+(?P<out>\$\w+),\s*(?P=index),\s*(?:0x)?2\n",
            r"addu[ \t]+(?P=out),\s*(?P=out),\s*(?P=index)\n",
            r"sll[ \t]+(?P=out),\s*(?P=out),\s*(?:0x)?3\n",
            r"subu[ \t]+(?P=out),\s*(?P=out),\s*(?P=index)\n",
            r"sll[ \t]+(?P=out),\s*(?P=out),\s*(?:0x)?4\n",
            r"lui[ \t]+\$at,\s*%hi\({table}\)\n",
            r"addu[ \t]+\$at,\s*\$at,\s*(?P=out)\n",
            r"sh[ \t]+\$\w+,\s*%lo\({table}\)\(\$at\)$"
        ),
        table = table
    ))
    .search(&cs(&lines), 0)
    .is_some()
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let store = re_m(&format!(
        concat!(
            r"^([ \t]*)\*\(\(s16\s*\*\)\s*\(({i})\s*\+\s*\(",
            r"({i})\(({i})\)\s*\*\s*(?:0[xX]270|624)\)\)\)\s*=\s*({i})\s*;"
        ),
        i = IDENT
    ));
    let body = part.body();
    let hits = store.find_all(body);
    let [store] = hits.as_slice() else {
        return vec![];
    };
    let capture = |i| group(body, store, i).iter().collect::<String>();
    let (indent, table, odd, record, result) =
        (capture(1), capture(2), capture(3), capture(4), capture(5));
    let odd_helper = re(&format!(
        r"\binline\s+static\s+s32\s+{odd}\s*\(\s*void\s*\*\s*({IDENT})\s*\)\s*\{{\s*return\s*\(\s*({IDENT})\s*\(\s*\1\s*,\s*0\s*\)\s*\*\s*2\s*\)\s*\+\s*1\s*;\s*\}}"
    ));
    let prefix = &part.clean[..part.opening];
    let Some(helper) = odd_helper.search(prefix, 0) else {
        return vec![];
    };
    let read: String = group(prefix, &helper, 2).iter().collect();
    let read_helper = re(&format!(
        r"\binline\s+static\s+s16\s+{read}\s*\(\s*char\s*\*\s*({IDENT}),\s*int\s+({IDENT})\s*\)\s*\{{\s*return\s*\*\(\(s16\s*\*\)\s*\(\s*\1\s*\+\s*\2\s*\)\)\s*;\s*\}}"
    ));
    let table_decl = re(&format!(r"\bextern\s+char\s+{table}\s*\[\s*\]\s*;"));
    if read_helper.search(prefix, 0).is_none()
        || table_decl.search(prefix, 0).is_none()
        || !target_supports(asm, &table)
    {
        return vec![];
    }
    let (start, end) = span(store, 0);
    let base = part.opening + 1;
    if body[start..end] != source[base + start..base + end] {
        return vec![];
    }
    let x = (0..)
        .map(|i| {
            if i == 0 {
                "stride_index".into()
            } else {
                format!("stride_index_{i}")
            }
        })
        .find(|x| re(&format!(r"\b{x}\b")).search(source, 0).is_none())
        .unwrap();
    // (2 * s16 + 1) * 624 always fits s32. Use unsigned shifts and
    // restore that signed displacement before doing pointer arithmetic.
    let changed = format!(
        "{indent}{{ u32 {x} = (u32){odd}({record}); *((s16 *)({table} + (s32)((((({x} << 2) + {x}) << 3) - {x}) << 4))) = {result}; }}"
    );
    vec![(
        cs(FAMILY),
        edit(source, &[(base + start, base + end, cs(&changed))]),
    )]
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    let [source, function, asm] = args else {
        return None;
    };
    if name != "odd_halfword_stride_chain.variants" {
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
    const SOURCE: &str = "extern char ranking[];
inline static s16 load(char *p, int off) { return *((s16 *) (p + off)); }
inline static s32 odd(void *p) { return (load(p, 0) * 2) + 1; }
void rank(char *record, s16 value) {
    *((s16 *) (ranking + (odd(record) * 0x270))) = value;
}";
    const ASM: &str = "lh $v1, 0($a0)
sll $v1, $v1, 1
addiu $v1, $v1, 1
sll $v0, $v1, 2
addu $v0, $v0, $v1
sll $v0, $v0, 3
subu $v0, $v0, $v1
sll $v0, $v0, 4
lui $at, %hi(ranking)
addu $at, $at, $v0
sh $a1, %lo(ranking)($at)";

    #[test]
    fn stages_the_odd_index_once_and_keeps_a_signed_byte_offset() {
        let children = variants(&cs(SOURCE), &cs("rank"), &cs(ASM));
        assert_eq!(children.len(), 1);
        let candidate = children[0].1.iter().collect::<String>();
        assert_eq!(candidate.matches("odd(record)").count(), 1);
        assert!(candidate.contains(
            "ranking + (s32)(((((stride_index << 2) + stride_index) << 3) - stride_index) << 4)"
        ));
    }

    #[test]
    fn requires_the_signed_halfword_helper_and_target_symbol() {
        assert!(variants(
            &cs(&SOURCE.replace("s16 load", "u16 load")),
            &cs("rank"),
            &cs(ASM)
        )
        .is_empty());
        assert!(variants(
            &cs(SOURCE),
            &cs("rank"),
            &cs(&ASM.replace("ranking", "other"))
        )
        .is_empty());
        assert!(variants(
            &cs(SOURCE),
            &cs("rank"),
            &cs(&ASM.replace("lh $v1", "lhu $v1"))
        )
        .is_empty());
    }
}
