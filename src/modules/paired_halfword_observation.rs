//! Keep the unsigned and signed observations of one indexed halfword
//! separate when the target rebuilds the same address for both reads.
use super::integer_repair_support::{edit, locals_for, view, IDENT, NUMBER};
use super::pattern_repairs::{group, re, re_m, rstrip, span};
use super::target_call_arity_repairs::instructions;
use super::{cs, RustRepairMeta};

type Text = Vec<char>;
const FAMILY: &str = "paired_halfword_observation";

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

fn observed_tables(asm: &[char]) -> Vec<Text> {
    let mut listing = String::new();
    for (op, args) in instructions(asm) {
        listing.push_str(&op);
        listing.push(' ');
        listing.extend(args);
        listing.push('\n');
    }
    let listing = cs(&listing);
    let register = r"\$\w+";
    let pattern = re_m(&format!(
        r"^sll (?P<index>{register}),\s*{register},\s*{NUMBER}
lui (?P<base>{register}),\s*%hi\((?P<table>{IDENT})\)
addu (?P=base),\s*(?P=base),\s*(?P=index)
lhu (?P<unsigned>{register}),\s*%lo\((?P=table)\)\((?P=base)\)
lui (?P=base),\s*%hi\((?P=table)\)
addu (?P=base),\s*(?P=base),\s*(?P=index)
lh (?P<signed>{register}),\s*%lo\((?P=table)\)\((?P=base)\)$"
    ));
    pattern
        .find_all(&listing)
        .iter()
        .filter_map(|hit| {
            let capture = |name| group(&listing, hit, pattern.names[name]);
            let first = capture("unsigned");
            if [
                capture("base"),
                capture("index"),
                capture("signed"),
                &cs("$zero"),
            ]
            .contains(&first)
                || capture("index") == capture("base")
            {
                return None;
            }
            Some(capture("table").to_vec())
        })
        .collect()
}

pub fn variants(source: &[char], function: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, function) else {
        return vec![];
    };
    let body = part.body();
    let pattern = re_m(&format!(
        r"^[ \t]*({IDENT})\s*=\s*\*\s*\(\s*(u16)\s*\*\s*\)\s*\(\s*(?P<table>{IDENT})\s*\+\s*(?P<index>{IDENT})\s*\)\s*;\s*(?P<signed>{IDENT})\s*=\s*\*\s*\(\s*s16\s*\*\s*\)\s*\(\s*(?P=table)\s*\+\s*(?P=index)\s*\)\s*;"
    ));
    let hits = pattern.find_all(body);
    let [hit] = hits.as_slice() else {
        return vec![];
    };
    let read = |name| group(body, hit, pattern.names[name]);
    let first = group(body, hit, 1);
    let second = read("signed");
    let table = read("table");
    let index = read("index");
    let offset = part.opening + 1;
    let table_name: String = table.iter().collect();
    let array_decl = re_m(&format!(r"^[ \t]*extern\s+u8\s+{table_name}\s*\[\s*\]\s*;"));
    let start = span(hit, 0).0;
    if [second, table, index].contains(&first)
        || array_decl.search(&part.clean[..part.opening], 0).is_none()
        || re(&format!(r"\b{table_name}\b")).find_all(body).len() != 2
        || rstrip(&body[..start])
            .last()
            .is_some_and(|c| !";{}".contains(*c))
        || observed_tables(asm)
            .iter()
            .filter(|symbol| symbol.as_slice() == table)
            .count()
            != 1
    {
        return vec![];
    }
    let decls = locals_for(&part);
    if ![(first, cs("u16")), (second, cs("s16")), (index, cs("s32"))]
        .iter()
        .all(|(name, kind)| {
            decls.iter().any(|decl| {
                decl.end <= offset + start
                    && decl.name(&part) == *name
                    && decl.type_(&part) == *kind
            })
        })
    {
        return vec![];
    }
    let (lo, hi) = span(hit, 2);
    vec![(
        cs(FAMILY),
        edit(source, &[(offset + lo, offset + hi, cs("volatile u16"))]),
    )]
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    let [source, function, asm] = args else {
        return None;
    };
    if name != "paired_halfword_observation.variants" {
        return None;
    }
    Some(list(
        &variants(&text(source), &text(function), &text(asm)),
        |(family, candidate)| tuple(&[s(family), s(candidate)]),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "extern u8 slots[];\nint f(int selector) {\n    u16 first;\n    s16 second;\n    s32 idx;\n    idx = selector * 8;\n    first = *(u16 *)(slots + idx);\n    second = *(s16 *)(slots + idx);\n    return first + second;\n}";
    const ASM: &str = "sll $v0, $v0, 3\nlui $at, %hi(slots)\naddu $at, $at, $v0\nlhu $s2, %lo(slots)($at)\nlui $at, %hi(slots)\naddu $at, $at, $v0\nlh $v0, %lo(slots)($at)";

    #[test]
    fn qualifies_only_the_first_read() {
        assert_eq!(
            variants(&cs(SOURCE), &cs("f"), &cs(ASM)),
            vec![(
                cs(FAMILY),
                cs(&SOURCE.replace("*(u16 *)", "*(volatile u16 *)"))
            )]
        );
    }

    #[test]
    fn requires_both_reads_of_the_same_address_and_an_intact_index() {
        for target in [
            ASM.replace("lh $v0", "lhu $v0"),
            ASM.replace("lh $v0, %lo(slots)", "lh $v0, %lo(other)"),
            ASM.replace("lhu $s2", "lhu $v0"),
            ASM.replace("lhu $s2, %lo(slots)($at)\n", ""),
        ] {
            assert!(variants(&cs(SOURCE), &cs("f"), &cs(&target)).is_empty());
        }
        let unrelated = SOURCE.replace(
            "second = *(s16 *)(slots + idx)",
            "second = *(s16 *)(slots + delta)",
        );
        let conditional = SOURCE.replace("first = *(u16 *)", "if (idx)\n        first = *(u16 *)");
        for source in [unrelated, conditional] {
            assert!(variants(&cs(&source), &cs("f"), &cs(ASM)).is_empty());
        }
    }
}
