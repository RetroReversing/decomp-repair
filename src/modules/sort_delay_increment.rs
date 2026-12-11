//! Keep the two increments distinct through CSE when a bounded adjacent-record
//! sort computes the next offset and also increments in a branch delay slot.
use super::call_lifetime_repairs::block_path;
use super::integer_repair_support::{address_taken, edit, view_with_defines, View, IDENT};
use super::pattern_repairs::{group, re, re_m, span};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "sort_delay_increment",
    families: &["sort_delay_increment"],
    needs: &["source", "name", "header", "asm"],
    order: 1441,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: true,
    sdk: false,
};

const FIELD: &str =
    "#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))";

fn target_supports(asm: &[char]) -> bool {
    let listing = super::mips_returns::instructions(asm);
    let line_text = |line: &[char]| line.iter().collect::<String>();
    let instructions = if listing.is_empty() {
        let raw = line_text(asm);
        raw.lines()
            .map(str::trim)
            .filter(|row| !row.is_empty() && !row.ends_with(':'))
            .map(str::to_owned)
            .collect()
    } else {
        listing
            .iter()
            .map(|line| line_text(line))
            .collect::<Vec<_>>()
    };
    let witness = re_m(&format!(
        concat!(
            r"^sll\s+(?P<left>\$\w+),\s*(?P<idx>\$s[0-7]),\s*(?:0x)?2\n",
            r"addiu\s+(?P<next>\$\w+),\s*(?P=idx),\s*(?:0x)?1\n",
            r"sll\s+(?P<right>\$\w+),\s*(?P=next),\s*(?:0x)?2\n",
            r"lui\s+(?P<base>\$\w+),\s*%hi\((?P<table>{id})\)\n",
            r"addu\s+(?P=base),\s*(?P=base),\s*(?P=left)\n",
            r"lhu\s+(?P<a>\$\w+),\s*%lo\((?P=table)\)\((?P=base)\)\n",
            r"lui\s+(?P=base),\s*%hi\((?P=table)\)\n",
            r"addu\s+(?P=base),\s*(?P=base),\s*(?P=right)\n",
            r"lhu\s+(?P<b>\$\w+),\s*%lo\((?P=table)\)\((?P=base)\)\n",
            r"sltu\s+(?P<test>\$\w+),\s*(?P=b),\s*(?P=a)\n",
            r"(?:beqz\s+(?P=test),|beq\s+(?P=test),\s*\$zero,)\s*[^\n]+\n",
            r"addiu\s+(?P=idx),\s*(?P=idx),\s*(?:0x)?1$"
        ),
        id = IDENT,
    ));
    let text = cs(&instructions.join("\n"));
    witness.find_all(&text).into_iter().any(|hit| {
        let reg = |name| group(&text, &hit, witness.names[name]);
        reg("idx") != reg("next") && reg("left") != reg("right") && reg("a") != reg("b")
    })
}

fn macros_support(
    part: &View,
    defines: &[String],
    header: &[char],
    region: &[char],
    start: usize,
    index: &str,
    table: &str,
    key: &str,
    value: &str,
) -> bool {
    let declaration = re(&format!(r"^#\s*(?:define|undef)\s+({IDENT})\b"));
    let mentioned = |word: &str| re(&format!(r"\b{word}\b")).search(region, 0).is_some();
    let header: String = header.iter().collect();
    if header.lines().any(|row| {
        let row = cs(row.trim());
        declaration.search(&row, 0).is_some_and(|hit| {
            let name = group(&row, &hit, 1).iter().collect::<String>();
            mentioned(&name) || name == "M2C_DEFINES"
        })
    }) {
        return false;
    }

    let before: String = part.source[..part.opening + 1 + start].iter().collect();
    let prefix: String = part.source[..part.opening].iter().collect();
    let mut index_storage = index.to_owned();
    let mut payload = String::new();
    let mut count = [0; 4];
    let accessor = |name: &str| {
        re(&format!(
            r"^#define\s+{name}\(({IDENT})\)\s+M2C_FIELD\(\s*&({IDENT})\s*,\s*volatile\s+u16\s*\*\s*,\s*\(\s*\1\s*\)\s*\)$"
        ))
    };
    for row in prefix.lines().chain(defines.iter().map(String::as_str)) {
        let line = row.trim();
        let row = cs(line);
        let Some(hit) = declaration.search(&row, 0) else {
            continue;
        };
        let macro_name: String = group(&row, &hit, 1).iter().collect();
        if !mentioned(&macro_name) {
            continue;
        }
        if !before.lines().any(|original| original.trim() == line) {
            return false;
        }
        if macro_name == "M2C_FIELD" && line == FIELD {
            count[0] += 1;
        } else if macro_name == index {
            let alias = re(&format!(r"^#define\s+{index}\s+({IDENT})$"));
            let Some(target) = alias.search(&row, 0) else {
                return false;
            };
            index_storage = group(&row, &target, 1).iter().collect();
            count[1] += 1;
        } else if macro_name == key || macro_name == value {
            let Some(access) = accessor(&macro_name).search(&row, 0) else {
                return false;
            };
            let symbol: String = group(&row, &access, 2).iter().collect();
            if macro_name == key {
                if symbol != table {
                    return false;
                }
            } else {
                payload = symbol;
            }
            count[if macro_name == key { 2 } else { 3 }] += 1;
        } else {
            return false;
        }
    }

    let [fields, aliases, keys, values] = count;
    if fields != 1
        || aliases > 1
        || keys != 1
        || values != 1
        || payload == index_storage
        || mentioned(&payload)
        || (index_storage != index && mentioned(&index_storage))
    {
        return false;
    }
    let indirect_alias = |line: &str| {
        let line = cs(line.trim());
        declaration.search(&line, 0).is_some_and(|hit| {
            let name = group(&line, &hit, 1);
            name == cs(&payload) || (index_storage != index && name == cs(&index_storage))
        })
    };
    if prefix
        .lines()
        .chain(defines.iter().map(String::as_str))
        .chain(header.lines())
        .any(indirect_alias)
    {
        return false;
    }

    let at = part.opening + 1;
    let path = block_path(part, at + start);
    let declared = re_m(&format!(
        r"^[ \t]*(?P<type>{IDENT})[ \t]+{index_storage}\s*;"
    ));
    let candidates = declared.find_all(&part.body()[..start]);
    // Require the visible declaration to be a regular signed word local.
    let visible = candidates
        .iter()
        .rev()
        .find(|hit| path.starts_with(&block_path(part, at + span(hit, 0).0)));
    visible.is_some_and(|hit| group(part.body(), hit, declared.names["type"]) == cs("s32"))
        && !address_taken(part.body(), &cs(index))
        && !address_taken(part.body(), &cs(&index_storage))
}

pub fn variants(
    source: &[char],
    name: &[char],
    header: &[char],
    asm: &[char],
) -> Vec<(Vec<char>, Vec<char>)> {
    let Some((part, defines)) = view_with_defines(source, name) else {
        return vec![];
    };
    let body = part.body();
    let shape = re_m(&format!(
        concat!(
            r"^[ \t]*s32\s+(?P<count>{id})\s*=\s*\(u16\)\s*(?P<size>{id})\s*;\s*",
            r"s32\s+(?P<guard>{id})\s*=\s*(?P=count)\s*-\s*1\s*;\s*do\s*\{{\s*",
            r"(?P<changed>{id})\s*=\s*0\s*;\s*(?P<index>{id})\s*=\s*0\s*;\s*",
            r"if\s*\(\s*(?P=index)\s*<\s*(?P=guard)\s*\)\s*\{{\s*",
            r"s32\s+(?P<limit>{id})\s*=\s*\(u16\)\s*(?P=size)\s*-\s*1\s*;\s*do\s*\{{\s*",
            r"u16\s+(?P<old>{id})\s*;\s*s32\s+(?P<test>{id})\s*;\s*",
            r"(?P<left>{id})\s*=\s*(?P=index)\s*\*\s*4\s*;\s*",
            r"(?P<right>{id})\s*=\s*\(\s*(?P<cast>\(u16\))\s*(?P=index)\s*\+\s*1\s*\)\s*\*\s*4\s*;\s*",
            r"(?P=test)\s*=\s*M2C_FIELD\(\s*&(?P<table>{id})\s*,\s*u16\s*\*\s*,\s*(?P=left)\s*\)\s*>\s*",
            r"M2C_FIELD\(\s*&(?P=table)\s*,\s*u16\s*\*\s*,\s*(?P=right)\s*\)\s*;\s*",
            r"(?P<step>\+\+\s*(?P=index))\s*;\s*if\s*\(\s*(?P=test)\s*\)\s*\{{\s*",
            r"(?P=old)\s*=\s*(?P<key>{id})\(\s*(?P=left)\s*\)\s*;\s*",
            r"(?P=key)\(\s*(?P=left)\s*\)\s*=\s*(?P=key)\(\s*(?P=right)\s*\)\s*;\s*",
            r"(?P=key)\(\s*(?P=right)\s*\)\s*=\s*(?P=old)\s*;\s*",
            r"(?P=old)\s*=\s*(?P<value>{id})\(\s*(?P=left)\s*\)\s*;\s*",
            r"(?P=value)\(\s*(?P=left)\s*\)\s*=\s*(?P=value)\(\s*(?P=right)\s*\)\s*;\s*",
            r"(?P=value)\(\s*(?P=right)\s*\)\s*=\s*(?P=old)\s*;\s*(?P=changed)\s*=\s*1\s*;\s*\}}\s*",
            r"\}}\s*while\s*\(\s*(?P=index)\s*<\s*(?P=limit)\s*\)\s*;\s*\}}\s*",
            r"\}}\s*while\s*\(\s*\(u8\)\s*(?P=changed)\s*\)\s*;"
        ),
        id = IDENT,
    ));
    let Some(hit) = shape.search(body, 0) else {
        return vec![];
    };
    let range = |name| span(&hit, shape.names[name]);
    let field = |name| {
        group(body, &hit, shape.names[name])
            .iter()
            .collect::<String>()
    };
    let (start, end) = span(&hit, 0);
    let roles = [
        "index", "count", "size", "guard", "limit", "test", "changed", "old", "left", "right",
        "table", "key", "value",
    ];
    let distinct = roles
        .into_iter()
        .map(field)
        .collect::<std::collections::BTreeSet<_>>();
    if distinct.len() != roles.len()
        || !macros_support(
            &part,
            &defines,
            header,
            &body[start..end],
            start,
            &field("index"),
            &field("table"),
            &field("key"),
            &field("value"),
        )
        || !target_supports(asm)
    {
        return vec![];
    }

    // The index is initialized to zero and never exceeds the unsigned
    // halfword count. The two comparisons of the saved predicate are
    // complementary, so their bitwise OR produces exactly one.
    let offset = part.opening + 1;
    let (cast_start, cast_end) = range("cast");
    let (step_start, step_end) = range("step");
    let index = field("index");
    let test = field("test");
    let rewritten = edit(
        source,
        &[
            (offset + cast_start, offset + cast_end, vec![]),
            (
                offset + step_start,
                offset + step_end,
                cs(&format!("{index} += (({test} != 0) | ({test} == 0))")),
            ),
        ],
    );
    vec![(cs(REPAIR_META.module), rewritten)]
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    let [source, function, header, asm] = args else {
        return None;
    };
    if name != "sort_delay_increment.variants" {
        return None;
    }
    Some(list(
        &variants(&text(source), &text(function), &text(header), &text(asm)),
        |(family, child)| tuple(&[s(family), s(child)]),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str =
        "#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))
extern s16 count16;
extern s32 keys, values;
void sort(void) {
    s32 position;
    s32 left, right, changed;
#define i position
#define KEY(off) M2C_FIELD(&keys, volatile u16 *, (off))
#define VALUE(off) M2C_FIELD(&values, volatile u16 *, (off))
    s32 count = (u16)count16;
    s32 guard = count - 1;
    do {
        changed = 0;
        i = 0;
        if (i < guard) {
            s32 limit = (u16)count16 - 1;
            do {
                u16 old;
                s32 swap;
                left = i * 4;
                right = ((u16)i + 1) * 4;
                swap = M2C_FIELD(&keys, u16 *, left) > M2C_FIELD(&keys, u16 *, right);
                ++i;
                if (swap) {
                    old = KEY(left);
                    KEY(left) = KEY(right);
                    KEY(right) = old;
                    old = VALUE(left);
                    VALUE(left) = VALUE(right);
                    VALUE(right) = old;
                    changed = 1;
                }
            } while (i < limit);
        }
    } while ((u8)changed);
}";
    const ASM: &str = "sll $a1, $s3, 2
addiu $v0, $s3, 0x1
sll $a0, $v0, 2
lui $at, %hi(table)
addu $at, $at, $a1
lhu $v1, %lo(table)($at)
lui $at, %hi(table)
addu $at, $at, $a0
lhu $v0, %lo(table)($at)
sltu $v0, $v0, $v1
beqz $v0, .Lskip
addiu $s3, $s3, 0x1
.Lskip:";

    #[test]
    fn separates_increments_when_the_index_is_bounded() {
        let children = variants(&cs(SOURCE), &cs("sort"), &[], &cs(ASM));
        assert_eq!(children.len(), 1);
        let expected = SOURCE
            .replace("((u16)i + 1)", "(i + 1)")
            .replace("++i;", "i += ((swap != 0) | (swap == 0));");
        assert_eq!(children[0], (cs(REPAIR_META.module), cs(&expected)));
    }

    #[test]
    fn requires_the_count_bound_the_direct_alias_and_both_target_adds() {
        for source in [
            SOURCE.replace("s32 limit = (u16)count16", "s32 limit = count16"),
            SOURCE.replace("#define i position", "#define i (position++)"),
            SOURCE.replace("i = 0", "i = source_start"),
            SOURCE.replace(
                "M2C_FIELD(&values, volatile",
                "M2C_FIELD(&position, volatile",
            ),
            SOURCE.replace(
                "s32 count = (u16)count16;",
                "u16 position;\n    s32 count = (u16)count16;",
            ),
        ] {
            assert!(variants(&cs(&source), &cs("sort"), &[], &cs(ASM)).is_empty());
        }
        let asm = ASM.replace("addiu $s3, $s3, 0x1", "nop");
        assert!(variants(&cs(SOURCE), &cs("sort"), &[], &cs(&asm)).is_empty());
    }
}
