//! Group a byte-count load and loop-base handoff in the preheader.
use super::integer_repair_support::{edit, integer, view, IDENT, NUMBER};
use super::pattern_repairs::{group, re, re_m, span};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;
const FAMILY: &str = "preheader_byte_count_copy";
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

fn target_supports(asm: &[char], symbol: &str, count_offset: i128, mode_offset: i128) -> bool {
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
    let sequence = re_m(&format!(
        concat!(
            r"^lui[ \t]+(?P<raw>\$\w+),\s*%hi\({symbol}\)\n",
            r"lw[ \t]+(?P=raw),\s*%lo\({symbol}\)\((?P=raw)\)\n",
            r"addu[ \t]+(?P<copy>\$\w+),\s*(?P=raw),\s*\$zero\n",
            r"lbu[ \t]+(?P=raw),\s*(?P<count>{n})\((?P=raw)\)\n",
            r"blez[ \t]+(?P=raw),\s*\S+\n",
            r"addu[ \t]+\$s[0-7],\s*\$zero,\s*\$zero\n",
            r"\.?{i}:\n",
            r"lbu[ \t]+\$\w+,\s*(?P<mode>{n})\((?P=copy)\)$"
        ),
        symbol = symbol,
        n = NUMBER,
        i = IDENT,
    ));
    sequence.find_all(&lines).into_iter().any(|hit| {
        let get = |key| integer(group(&lines, &hit, sequence.names[key]));
        get("count") == Some(count_offset) && get("mode") == Some(mode_offset)
    })
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let shape = re_m(&format!(
        concat!(
            r"^\s*{i}:\s*\{{\s*u8\s*\*\s*(?P<initial>{i})\s*;\s*s32\s+(?P<count>{i})\s*;\s*",
            r"if\s*\([^\n;{{}}]+\)\s*\{{\s*(?P=initial)\s*=\s*(?P<reload>{i})\s*;\s*\}}",
            r"\s*else\s*\{{\s*(?P=initial)\s*=\s*(?P=reload)\s*;\s*\}}[ \t]*\n",
            r"(?P<change>(?P<indent>[ \t]*)(?P<copy>{i})\s*=\s*(?P=initial)\s*;\s*",
            r"(?P=count)\s*=\s*(?P=initial)\s*\[\s*(?P<offset>{n})\s*\]\s*;)\s*",
            r"if\s*\(\s*(?P=count)\s*<=\s*0\s*\)\s*goto\s+{i}\s*;\s*\}}\s*",
            r"{i}\s*=\s*0\s*;\s*do\s*\{{\s*switch\s*\(\s*(?P=copy)\s*\[\s*(?P<mode>{n})\s*\]\s*\)"
        ),
        i = IDENT,
        n = NUMBER,
    ));
    let body = part.body();
    let hits = shape.find_all(body);
    let [hit] = hits.as_slice() else {
        return vec![];
    };
    let get = |key| group(body, hit, shape.names[key]);
    let text = |key| get(key).iter().collect::<String>();
    let (Some(offset), Some(mode)) = (integer(get("offset")), integer(get("mode"))) else {
        return vec![];
    };
    let (initial, count, reload, copy, indent) = (
        text("initial"),
        text("count"),
        text("reload"),
        text("copy"),
        text("indent"),
    );
    if copy == initial || copy == count {
        return vec![];
    }

    // The handoff is to an ordinary automatic pointer, so its assignment
    // cannot alter the byte read. Include source macros in the escape check.
    let declared = re_m(&format!(
        r"^[ \t]*u8\s+\*\s*(?:{IDENT}\s*,\s*\*\s*)*{copy}\s*(?:,\s*\*\s*{IDENT}\s*)*;"
    ));
    let prefix = &body[..span(hit, 0).0];
    let all = declared.find_all(prefix);
    let [decl] = all.as_slice() else {
        return vec![];
    };
    let before = &body[..span(decl, 0).0];
    if before.iter().filter(|&&c| c == '{').count() != before.iter().filter(|&&c| c == '}').count()
        || re(&format!(r"(?&)\s*(?:\(\s*)*{copy}\b"))
            .search(&part.clean, 0)
            .is_some()
    {
        return vec![];
    }
    let header = &part.clean[..part.opening];
    if re_m(&format!(r"^#define[ \t]+(?:{copy}|{initial}|{count})\b"))
        .search(header, 0)
        .is_some()
    {
        return vec![];
    }
    let alias = re_m(&format!(r"^#define[ \t]+{reload}[ \t]+({IDENT})[ \t]*$"));
    let Some(alias_hit) = alias.search(header, 0) else {
        return vec![];
    };
    let alias: String = group(header, &alias_hit, 1).iter().collect();
    let base = re_m(&format!(
        r"^#define[ \t]+{alias}[ \t]+\(\(u8\s*\*\)({IDENT})\)[ \t]*$"
    ));
    let Some(base_hit) = base.search(header, 0) else {
        return vec![];
    };
    let symbol: String = group(header, &base_hit, 1).iter().collect();
    let (start, end) = span(hit, shape.names["change"]);
    let at = part.opening + 1;
    if body[start..end] != source[at + start..at + end]
        || !target_supports(asm, &symbol, offset, mode)
    {
        return vec![];
    }
    let fresh = std::iter::once("n".to_owned())
        .chain((0..).map(|i| format!("preheader_count_{i}")))
        .find(|n| re(&format!(r"\b{n}\b")).search(source, 0).is_none())
        .unwrap();
    let replacement = cs(&format!(
        "{indent}{count}=({{u8 {fresh}={initial}[0x{offset:x}]; {copy}={initial}; {fresh};}});"
    ));
    vec![(
        cs(FAMILY),
        edit(source, &[(at + start, at + end, replacement)]),
    )]
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    let [source, function, asm] = args else {
        return None;
    };
    if name != "preheader_byte_count_copy.variants" {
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
    const SOURCE: &str = "#define BASE ((u8 *)state_data)
#define RELOAD BASE
void update(s32 state) {
  u8 *b, *row;
  s32 i;
group:
  {
    u8 *initial; s32 count;
    if (state & 1) { initial = RELOAD; } else { initial = RELOAD; }
    b=initial;
    count=initial[0x6E];
    if (count <= 0) goto done;
  }
  i = 0;
  do {
    switch (b[0x6f]) {
    default: break;
    }
  } while (++i < 2);
done:
  finish();
}";
    const ASM: &str = "lui $v0, %hi(state_data)
lw $v0, %lo(state_data)($v0)
addu $v1, $v0, $zero
lbu $v0, 0x6e($v0)
blez $v0, .Ldone
addu $s1, $zero, $zero
.Lloop:
lbu $v1, 0x6f($v1)";

    #[test]
    fn groups_only_the_preheader_handoff_and_count_read() {
        let children = variants(&cs(SOURCE), &cs("update"), &cs(ASM));
        assert_eq!(
            children,
            vec![(
                cs(FAMILY),
                cs(&SOURCE.replace(
                    "    b=initial;\n    count=initial[0x6E];",
                    "    count=({u8 n=initial[0x6e]; b=initial; n;});"
                ))
            ),]
        );
    }

    #[test]
    fn declines_an_escaped_copy_or_a_different_target_mode_load() {
        assert!(variants(
            &cs(&SOURCE.replace("finish();", "finish(&b);")),
            &cs("update"),
            &cs(ASM)
        )
        .is_empty());
        assert!(variants(
            &cs(SOURCE),
            &cs("update"),
            &cs(&ASM.replace("0x6f", "0x61"))
        )
        .is_empty());
        assert!(variants(
            &cs(SOURCE),
            &cs("update"),
            &cs(&ASM.replace("state_data", "other"))
        )
        .is_empty());
    }
}
