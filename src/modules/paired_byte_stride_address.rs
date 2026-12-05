//! Stage a 1296-byte stride so the target can reuse its times-five term.
use super::integer_repair_support::{edit, integer, view, IDENT, NUMBER};
use super::pattern_repairs::{group, re, re_m, span};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;
const FAMILY: &str = "paired_byte_stride_address";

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

fn target_supports(asm: &[char], symbol: &str, field: i128, first: i128, second: i128) -> bool {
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
    let lines = cs(&lines);
    let witness = re_m(&format!(
        concat!(
            r"^lui[ \t]+(?P<base>\$\w+),\s*%hi\({symbol}\)\n",
            r"lw[ \t]+(?P=base),\s*%lo\({symbol}\)\((?P=base)\)\n",
            r"lbu[ \t]+(?P<id>\$\w+),\s*(?P<field>{n})\((?P=base)\)\n",
            r"sll[ \t]+(?P<five>\$\w+),\s*(?P=id),\s*(?:0x)?2\n",
            r"addu[ \t]+(?P=five),\s*(?P=five),\s*(?P=id)\n",
            r"sll[ \t]+(?P<off>\$\w+),\s*(?P=five),\s*(?:0x)?4\n",
            r"addu[ \t]+(?P=off),\s*(?P=off),\s*(?P=id)\n",
            r"sll[ \t]+(?P=off),\s*(?P=off),\s*(?:0x)?4\n",
            r"addiu[ \t]+(?P=off),\s*(?P=off),\s*(?P<first>{n})\n",
            r"addu[ \t]+\$s[0-7],\s*(?P=off),\s*(?P=base)\n",
            r"addiu[ \t]+(?P=five),\s*(?P=five),\s*(?P<second>{n})\n",
            r"addu[ \t]+\$s[0-7],\s*(?P=five),\s*(?P=base)$"
        ),
        symbol = symbol,
        n = NUMBER,
    ));
    witness.find_all(&lines).into_iter().any(|hit| {
        let get = |key| integer(group(&lines, &hit, witness.names[key]));
        get("field") == Some(field) && get("first") == Some(first) && get("second") == Some(second)
    })
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let body = part.body();
    let pattern = re_m(&format!(
        concat!(
            r"^[ \t]*char\s*\*\s*(?P<base>{i})\s*=\s*(?P<symbol>{i})\s*;\s*",
            r"(?P<id>{i})\s*=\s*(?P=base)\s*\[\s*(?P<field>{n})\s*\]\s*;[ \t]*\n",
            r"[ \t]*(?P<change>(?P<dest>{i})\s*=\s*(?P=base)\s*\+\s*\(\s*\(\s*(?P=id)\s*\*\s*(?:0[xX]510|1296)\s*\)\s*\+\s*(?P<first>{n})\s*\)\s*;)",
            r"\s*{i}\s*=\s*\(char\s*\*\)\s*\(\{{\s*s32\s+(?P<other_off>{i})\s*=\s*5\s*\*\s*(?P=id)\s*\+\s*(?P<second>{n})\s*;",
            r"\s*\(u32\)\s*(?P=other_off)\s*\+\s*\(u32\)\s*(?P=base)\s*;\s*\}}\s*\)\s*;"
        ),
        i = IDENT,
        n = NUMBER,
    ));
    let hits = pattern.find_all(body);
    let [hit] = hits.as_slice() else {
        return vec![];
    };
    let group_at = |key| group(body, hit, pattern.names[key]);
    let get = |key| group_at(key).iter().collect::<String>();
    let number = |key| integer(group_at(key)).filter(|n| (0..=32767).contains(n));
    let (Some(field), Some(first), Some(second)) =
        (number("field"), number("first"), number("second"))
    else {
        return vec![];
    };
    let (base, symbol, id, dest) = (get("base"), get("symbol"), get("id"), get("dest"));
    let scope = &body[..span(hit, 0).0];
    let unsigned_id = re_m(&format!(r"^[ \t]*u8[ \t]+{id}[ \t]*;"));
    let dest_decl = re_m(&format!(r"^[ \t]*void[ \t]*\*[ \t]*{dest}[ \t]*;"));
    let header = &part.clean[..part.opening];
    let volatile_base = re(&format!(r"\bextern\s+void\s*\*\s*volatile\s+{symbol}\s*;"));
    let (start, end) = span(hit, pattern.names["change"]);
    let at = part.opening + 1;
    if unsigned_id.find_all(scope).len() != 1
        || dest_decl.find_all(scope).len() != 1
        || volatile_base.search(header, 0).is_none()
        || body[start..end] != source[at + start..at + end]
        || !target_supports(asm, &symbol, field, first, second)
    {
        return vec![];
    }
    let fresh = |stem: &str| {
        std::iter::once(stem.to_owned())
            .chain((0..).map(|i| format!("{stem}_{i}")))
            .find(|n| {
                ![&base, &id, &dest].contains(&n)
                    && re_m(&format!(r"^#define[ \t]+{n}\b"))
                        .search(header, 0)
                        .is_none()
            })
            .unwrap()
    };
    let (a, five, eightyone, offset) = (
        fresh("a"),
        fresh("five"),
        fresh("eightyone"),
        fresh("offset"),
    );
    // Every stage fits s32 for all possible byte values. The original
    // volatile base is still read once and the integer sum is O32-wide.
    let changed = cs(&format!(
        "{{s32 {a}={id}; s32 {five}=5*{a}; s32 {eightyone}=16*{five}+{a}; s32 {offset}=16*{eightyone}+0x{first:X}; {dest}=(void *)((u32){offset}+(u32){base});}}"
    ));
    vec![(cs(FAMILY), edit(source, &[(at + start, at + end, changed)]))]
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    let [source, function, asm] = args else {
        return None;
    };
    if name != "paired_byte_stride_address.variants" {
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

    const SOURCE: &str = "extern void *volatile records;
void choose(void) {
  u8 id;
  void *large;
  void *small;
  {
    char *base = records;
    id = base[0x84];
    large = base + ((id * 0x510) + 0xA8);
    small = (char *)({s32 offset=5*id+0x2928; (u32)offset+(u32)base;});
  }
  use(large, small);
}";
    const ASM: &str = "lui $a1, %hi(records)
lw $a1, %lo(records)($a1)
lbu $a0, 0x84($a1)
sll $v1, $a0, 2
addu $v1, $v1, $a0
sll $v0, $v1, 4
addu $v0, $v0, $a0
sll $v0, $v0, 4
addiu $v0, $v0, 0xa8
addu $s2, $v0, $a1
addiu $v1, $v1, 0x2928
addu $s3, $v1, $a1";

    #[test]
    fn leaves_the_base_reload_and_companion_address_in_place() {
        let result = variants(&cs(SOURCE), &cs("choose"), &cs(ASM));
        assert_eq!(result.len(), 1);
        assert_eq!(result[0].1, cs(&SOURCE.replace(
            "large = base + ((id * 0x510) + 0xA8);",
            "{s32 a=id; s32 five=5*a; s32 eightyone=16*five+a; s32 offset=16*eightyone+0xA8; large=(void *)((u32)offset+(u32)base);}",
        )));
    }

    #[test]
    fn requires_the_byte_index_and_both_target_offsets() {
        assert!(variants(
            &cs(SOURCE),
            &cs("choose"),
            &cs(&ASM.replace("0x2928", "0x2930"))
        )
        .is_empty());
        assert!(variants(
            &cs(&SOURCE.replace("u8 id;", "s8 id;")),
            &cs("choose"),
            &cs(ASM)
        )
        .is_empty());
    }
}
