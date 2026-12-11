//! Stage a pointer-table byte offset before advancing its unescaped index.
//! Use the whole array's address so byte arithmetic stays within the array
//! object for every element the original indexed access could address.
use super::call_lifetime_repairs::block_path;
use super::csource::blank;
use super::integer_repair_support::{edit, locals_for, view, View, IDENT};
use super::jutil::named;
use super::pattern_repairs::{close, re, re_m, span};
use super::target_guarded_record_byte_offset::{assembly_lines, plain_alias};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;
const FAMILY: &str = "staged_pointer_slot_byte_offset";
const SLOT: &str = "slot";
const OFFSET: &str = "byte_offset";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header", "asm", "flags"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn text(t: &[char]) -> String {
    t.iter().collect()
}

fn word(name: &str) -> crate::pyre::Regex {
    re(&format!(r"\b{name}\b"))
}

fn target_order(asm: &[char], table: &str, count: &str) -> bool {
    let ops = assembly_lines(asm);
    let seq = re_m(&format!(concat!(
        r"^jal [^\n]+\n[^\n]+\n",
        r"lui (?P<base>\$\w+),%hi\({table}\)\n",
        r"lw (?P<index>\$\w+),%lo\({count}\)\((?P<count_base>\$\w+)\)\n",
        r"addiu (?P=base),(?P=base),%lo\({table}\)\n",
        r"sll (?P<offset>\$\w+),(?P=index),(?:0x2|2)\n",
        r"addiu (?P=index),(?P=index),(?:0x1|1)\n",
        r"addu (?P=offset),(?P=offset),(?P=base)\n",
        r"sw (?P<record>\$\w+),(?:0x0|0)\((?P=offset)\)\n",
        r"lw \$ra,[^\n]+\n",
        r"addu \$v0,(?P=record),\$zero\n",
        r"sw (?P=index),%lo\({count}\)\((?P=count_base)\)(?:\n|\Z)"
    ), table = table, count = count));
    seq.find_all(&ops).iter().any(|hit| {
        let reg = |key| named(&seq, &ops, hit, key).unwrap();
        let names = [reg("base"), reg("index"), reg("offset"), reg("record"), reg("count_base")];
        names.iter().enumerate().all(|(i, name)| !names[..i].contains(name))
    })
}

fn root_pointer_end(part: &View, name: &str, depth: usize, before: usize) -> Option<usize> {
    let stars = r"\*\s*".repeat(depth);
    let decl = re_m(&format!(r"^[ \t]+void\s*{stars}{name}\s*;"));
    let body = part.body();
    let matches = decl.find_all(body);
    let [hit] = matches.as_slice() else { return None };
    let off = part.opening + 1;
    let (start, end) = span(hit, 0);
    (off + end <= before && block_path(part, off + start) == vec![part.opening]).then_some(off + end)
}

pub fn variants(source: &[char], name: &[char], header: &[char], asm: &[char], flags: &[Text]) -> Vec<(Text, Text)> {
    if !flags.iter().any(|f| *f == cs("-fno-schedule-insns"))
        || flags.iter().any(|f| super::wave25a_util::bad_flag(f)
            || ["-U", "-mips64", "-mlong64", "-mint64"].iter().any(|p| f.starts_with(&cs(p))))
    {
        return vec![];
    }
    let Some(part) = view(source, name) else { return vec![] };
    let context = blank(&[header, &['\n'], source].concat());
    if !plain_alias(&context, "u32", r"unsigned(?:\s+int)?")
        || re_m(r"^[ \t]*#\s*(?:include(?:_next)?|import)\b|\\[ \t]*\n|##|\b(?:asm|__asm__|__LINE__|__COUNTER__)\b")
            .search(&context, 0).is_some()
        || re_m(r"^[ \t]*#\s*(?:define|undef)\s+(?:u32|char|void)\b").search(&context, 0).is_some()
        || word(OFFSET).search(&context, 0).is_some()
    {
        return vec![];
    }

    let Some(end) = close(&part.clean, part.opening, '{', '}') else { return vec![] };
    let body = &part.clean[part.opening + 1..end - 1];
    let snippets = [
        (false, r"(?P<table>@I)\s*\[\s*(?P=index)\s*\+\+\s*\]\s*=\s*(?P<record>@I)\s*;"),
        (true, concat!(
            r"(?P<slot>@I)\s*=\s*&\s*(?P<table>@I)\s*\[\s*(?P=index)\s*\]\s*;\s*",
            r"(?P=index)\s*\+\+\s*;\s*\*\s*(?P=slot)\s*=\s*(?P<record>@I)\s*;"
        )),
    ];
    for (staged, store) in snippets {
        let shape = re_m(&format!(concat!(
            r"^(?P<ind>[ \t]+)(?P<index>@I)\s*=\s*(?P<count>@I)\s*;[ \t]*\n",
            r"(?P<stores>[ \t]+{store})\s*",
            r"(?P=count)\s*=\s*(?P=index)\s*;\s*return\s+(?P=record)\s*;\s*\Z"
        ), store = store).replace("@I", IDENT));
        let Some(hit) = shape.search(body, 0) else { continue };
        let g = |key| named(&shape, body, &hit, key).unwrap();
        let (index, count, table, record) = (text(g("index")), text(g("count")), text(g("table")), text(g("record")));
        let slot = if staged { text(g("slot")) } else { SLOT.to_string() };
        let symbols = [index.as_str(), count.as_str(), table.as_str(), record.as_str(), slot.as_str(), OFFSET];
        if symbols.iter().enumerate().any(|(i, n)| symbols[..i].contains(n))
            || re_m(r"^[ \t]*#[^\n]*").find_all(&context).iter().any(|m| {
                let line = &context[m[0].unwrap()..m[1].unwrap()];
                symbols.iter().any(|n| word(n).search(line, 0).is_some())
            })
            || word(&table).find_all(&context).len() != 2
            || re_m(&format!(r"^[ \t]*extern\s+void\s*\*\s*{table}\s*\[\s*\]\s*;")).find_all(&context).len() != 1
            || re_m(&format!(r"^[ \t]*extern\s+[su]32\s+{count}\s*;")).find_all(&context).len() != 1
            || word(&index).find_all(body).len() != if staged { 5 } else { 4 }
            || word(&slot).find_all(body).len() != if staged { 3 } else { 0 }
            || (!staged && word(&slot).search(&context, 0).is_some())
            || !target_order(asm, &table, &count)
        {
            continue;
        }

        let anchor = part.opening + 1 + hit[0].unwrap();
        if root_pointer_end(&part, &record, 1, anchor).is_none()
            || block_path(&part, anchor) != vec![part.opening]
            || part.clean[part.opening + 1..anchor].iter().rfind(|c| !c.is_whitespace()).is_some_and(|c| !";}".contains(*c))
        {
            continue;
        }
        let Some(index_decl) = locals_for(&part).into_iter().find(|d| {
            d.name(&part) == cs(&index) && d.type_(&part) == cs("u32")
                && d.end <= anchor && block_path(&part, d.start) == vec![part.opening]
        }) else { continue };
        let indent = text(g("ind"));
        let (decl_end, new_decl) = if staged {
            let Some(end) = root_pointer_end(&part, &slot, 2, anchor) else { continue };
            (end, format!("\n{indent}u32 {OFFSET};"))
        } else {
            (index_decl.end, format!("\n{indent}void **{slot};\n{indent}u32 {OFFSET};"))
        };
        let Some((start, end)) = super::jutil::named_span(&shape, &hit, "stores") else { continue };
        let replace = format!(
            "{indent}{OFFSET} = {index} * 4U;\n{indent}{index}++;\n{indent}{slot} = (void **)((char *)&{table} + {OFFSET});\n{indent}*{slot} = {record};"
        );
        let base = part.opening + 1;
        return vec![(cs(FAMILY), edit(source, &[
            (decl_end, decl_end, cs(&new_decl)),
            (base + start, base + end, cs(&replace)),
        ]))];
    }
    vec![]
}

pub fn dispatch(function: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    if function != "staged_pointer_slot_byte_offset.variants" {
        return None;
    }
    let flags: Vec<_> = args.get(4).map(|f| items(f).into_iter().map(text).collect()).unwrap_or_default();
    let out = variants(&text(args[0]), &text(args[1]), &text(args[2]), &text(args[3]), &flags);
    Some(list(&out, |(family, source)| tuple(&[s(family), s(source)])))
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEADER: &str = "typedef unsigned int u32; typedef signed int s32;\n#define NULL ((void *)0)\n";
    const SOURCE: &str = "extern void *table[];
extern s32 count;
void *f(void) {
    void *record;
    u32 i;

    record = prepare();
    i = count;
    table[i++] = record;
    count = i;
    return record;
}
";
    const ASM: &str = "jal prepare
nop
lui $v0,%hi(table)
lw $a0,%lo(count)($s1)
addiu $v0,$v0,%lo(table)
sll $v1,$a0,2
addiu $a0,$a0,1
addu $v1,$v1,$v0
sw $s0,0($v1)
lw $ra,0x18($sp)
addu $v0,$s0,$zero
sw $a0,%lo(count)($s1)
";

    fn propose(source: &str, asm: &str, flags: &[&str]) -> Vec<(Text, Text)> {
        variants(&cs(source), &cs("f"), &cs(HEADER), &cs(asm), &flags.iter().map(|f| cs(f)).collect::<Vec<_>>())
    }

    #[test]
    fn stages_a_whole_array_offset_from_both_faithful_store_spellings() {
        let split = SOURCE.replace("    u32 i;", "    u32 i;\n    void **entry;")
            .replace("    table[i++] = record;", "    entry = &table[i];\n    i++;\n    *entry = record;");
        for (seed, slot) in [(SOURCE, "slot"), (&split, "entry")] {
            let found = propose(seed, ASM, &["-fno-schedule-insns"]);
            assert_eq!(found.len(), 1);
            let child = text(&found[0].1);
            assert!(child.contains(&format!(
                "i = count;\n    byte_offset = i * 4U;\n    i++;\n    {slot} = (void **)((char *)&table + byte_offset);\n    *{slot} = record;\n    count = i;\n    return record;"
            )));
        }
    }

    #[test]
    fn requires_array_identity_unescaped_index_and_observed_target_order() {
        for seed in [
            SOURCE.replace("void *table[]", "void **table"),
            SOURCE.replace("void *table[]", "void * volatile table[]"),
            SOURCE.replace("    i = count;", "    save(&i);\n    i = count;"),
            SOURCE.replace("    i = count;", "    void **table;\n    i = count;"),
            SOURCE.replace("return record;", "return other;"),
        ] {
            assert!(propose(&seed, ASM, &["-fno-schedule-insns"]).is_empty(), "{seed}");
        }
        for asm in [ASM.replace("$v1,$a0,2", "$v1,$a0,3"), ASM.replace("sw $s0,0($v1)", "sd $s0,0($v1)")] {
            assert!(propose(SOURCE, &asm, &["-fno-schedule-insns"]).is_empty(), "{asm}");
        }
        assert!(propose(SOURCE, ASM, &[]).is_empty());
        assert!(propose(SOURCE, ASM, &["-fno-schedule-insns", "-mabi=64"]).is_empty());
    }
}
