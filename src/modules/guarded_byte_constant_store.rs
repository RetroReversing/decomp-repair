//! Expose constant stores on the leaves of a short-circuit case so MIPS GCC can share the store.
use super::csource::blank;
use super::integer_repair_support::{edit, integer, view, IDENT, NUMBER};
use super::pattern_repairs::{group, re, re_m, span};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;
const FAMILY: &str = "guarded_byte_constant_store";
pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "asm", "header"],
    order: 100,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn assembly_lines(asm: &[char]) -> Text {
    let lines: String = asm.iter().collect();
    cs(&lines
        .lines()
        .map(|line| {
            let line = line.trim();
            let instruction = if line.starts_with("/*") {
                line.split_once("*/").map_or(line, |(_, tail)| tail.trim())
            } else {
                line
            };
            instruction.split_whitespace().collect::<Vec<_>>().join(" ")
        })
        .collect::<Vec<_>>()
        .join("\n"))
}

fn signed(text: &[char]) -> Option<i128> {
    match text {
        ['-', rest @ ..] => integer(rest).map(|n| -n),
        _ => integer(text),
    }
}

struct Stores<'a> {
    symbol: &'a str,
    first_offset: i128,
    table_one: &'a str,
    table_two: &'a str,
    compare: i128,
    accept: i128,
    reject: i128,
}

fn target_supports(asm: &[char], shape: &Stores<'_>) -> bool {
    let Stores {
        symbol,
        first_offset,
        table_one,
        table_two,
        compare,
        accept,
        reject,
    } = *shape;
    let constant = format!(r"\$zero,\s*({NUMBER})");
    let target = assembly_lines(asm);
    // Both guards converge on the same delay-slot byte store. The compare
    // paths preload the two constants in the register the store consumes.
    let prefix = re_m(&format!(
        r"^lui (\$\w+),\s*%hi\({symbol}\)\naddiu \1,\s*\1,\s*%lo\({symbol}\)\nlbu (\$\w+),\s*(-?{NUMBER})\(\1\)\nbeqz \2,\s*(\.?{IDENT})\nnop\n",
    ));
    for head in prefix.find_all(&target) {
        if signed(group(&target, &head, 3)) != Some(first_offset) {
            continue;
        }
        let base: String = group(&target, &head, 1).iter().collect();
        let fallback: String = group(&target, &head, 4).iter().collect();
        let fallback = fallback.replace('.', r"\.");
        let bytes = &target[span(&head, 0).1..];
        // Bound the search to this decision, before any other case or call.
        let decision = re_m(&format!(
            r"\A(?:[^\n:]+\n){{0,12}}lbu (\$\w+),\s*%lo\({table_one}\)\(\$\w+\)\nbnez \1,\s*(\.?{IDENT})\naddiu (\$\w+),\s*{constant}\n{fallback}:\n(?:[^\n:]+\n){{0,12}}lbu (\$\w+),\s*%lo\({table_two}\)\(\$\w+\)\naddiu \3,\s*{constant}\nbne \5,\s*\3,\s*\2\naddiu \3,\s*{constant}\naddiu \3,\s*{constant}\n\2:\nj \.?{IDENT}\nsb \3,\s*(?:0x0|0)\(\{base}\)$",
        ));
        let Some(hit) = decision.match_at(bytes, 0) else {
            continue;
        };
        let number = |index| integer(group(bytes, &hit, index));
        if (number(4), number(6), number(7), number(8))
            == (Some(accept), Some(compare), Some(reject), Some(accept))
        {
            return true;
        }
    }
    false
}

fn fresh(visible: &mut Text, stem: &str) -> String {
    let name = (0..)
        .map(|n| {
            if n == 0 {
                stem.to_owned()
            } else {
                format!("{stem}_{n}")
            }
        })
        .find(|name| re(&format!(r"\b{name}\b")).search(visible, 0).is_none())
        .unwrap();
    visible.push(' ');
    visible.extend(cs(&name));
    name
}

pub fn variants(
    source: &[char],
    name: &[char],
    asm: &[char],
    header: &[char],
) -> Vec<(Text, Text)> {
    if re(r"\bsb\s+\$").search(asm, 0).is_none() {
        return vec![];
    }
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let body = part.body();
    let switch = re(&format!(
        r"\bswitch\s*\(\s*({IDENT})\s*\[\s*0\s*\]\s*\)\s*\{{"
    ));
    let switches = switch.find_all(body);
    let [switch] = switches.as_slice() else {
        return vec![];
    };
    let symbol: String = group(body, switch, 1).iter().collect();
    let cases = &body[span(switch, 0).1..];
    let case = re_m(&format!(
        concat!(
            r"^([ \t]*)case\s+{n}:\s*\n",
            r"([ \t]*do\s*\{{\s*{i}\s*=\s*{i};\s*\}}\s*while\s*\(0\);\s*\n)?",
            r"([ \t]+)if\s*\(\s*(({i})\s*\[\s*(-{n})\s*\])\s*==\s*0\s*\|\|\s*",
            r"(({i})\s*\[\s*\5\s*\[\s*-{n}\s*\]\s*\*\s*{n}\s*\])\s*==\s*0\s*\)\s*\{{\s*",
            r"({i})\s*=\s*({n});\s*if\s*\(\s*(({i})\s*\[\s*{i}\s*\*\s*{n}\s*\])\s*==\s*({n})\s*\)\s*",
            r"\9\s*=\s*(?P<accept>{n});\s*\}}\s*else\s*\9\s*=\s*(?P=accept);",
            r"\s*\*\s*\5\s*=\s*\9\s*;"
        ),
        i = IDENT,
        n = NUMBER,
    ));
    let candidates = case.find_all(cases);
    let [hit] = candidates.as_slice() else {
        return vec![];
    };
    let string = |index| group(cases, hit, index).iter().collect::<String>();
    let number = |index| integer(group(cases, hit, index));
    let (Some(first_offset), Some(compare), Some(accept), Some(reject)) = (
        signed(group(cases, hit, 6)),
        number(13),
        number(14),
        number(10),
    ) else {
        return vec![];
    };
    if accept == reject || !(0..=255).contains(&accept) || !(0..=255).contains(&reject) {
        return vec![];
    }
    let (base, temp) = (string(5), string(9));
    let base_word = re(&format!(r"\b{base}\b"));
    let temp_word = re(&format!(r"\b{temp}\b"));
    let base_decl = re(&format!(r"\bu8\s*\*\s*{base}\s*;"));
    let temp_decl = re(&format!(r"\bu8\s+{temp}\s*;"));
    let switch_at = span(switch, 0).1;
    let (case_start, case_end) = span(hit, 0);
    let before_case = &body[..switch_at + case_start];
    if base == temp
        || base_decl.find_all(before_case).len() != 1
        || temp_decl.find_all(before_case).len() != 1
    {
        return vec![];
    }
    let mut outside = before_case.to_vec();
    outside.extend_from_slice(&cases[case_end..]);
    // These locals have no other reads, writes, or escaping addresses. In
    // particular, replacing the temporary's assignments cannot affect another case.
    if base_word.find_all(&outside).len() != 1 || temp_word.find_all(&outside).len() != 1 {
        return vec![];
    }
    let mut visible = blank(header);
    visible.push('\n');
    visible.extend_from_slice(&part.clean);
    let external = re(&format!(r"\bextern\s+u8\s+{symbol}\s*\[\s*\]\s*;"));
    if external.search(&visible, 0).is_none() {
        return vec![];
    }
    let source_prefix = hit[4].zip(hit[5]).map(|(start, end)| &cases[start..end]);
    if let Some(prefix) = source_prefix {
        let setup = re(&format!(
            r"\s*do\s*\{{\s*{base}\s*=\s*{symbol};\s*\}}\s*while\s*\(0\);\s*\Z"
        ));
        if setup.match_at(prefix, 0).is_none() {
            return vec![];
        }
    }
    let one = string(8);
    let two = string(12);
    if !target_supports(
        asm,
        &Stores {
            symbol: &symbol,
            first_offset,
            table_one: &one,
            table_two: &two,
            compare,
            accept,
            reject,
        },
    ) {
        return vec![];
    }
    let name_write = fresh(&mut visible, "write_high");
    let name_other = fresh(&mut visible, "write_low");
    let name_fallback = fresh(&mut visible, "fallback");
    let name_done = fresh(&mut visible, "done");
    let (indent, condition_one, condition_two, condition_three) =
        (string(3), string(4), string(7), string(11));
    let (compare, accept, reject) = (string(13), string(14), string(10));
    let insertion = if source_prefix.is_none() {
        format!("{indent}do {{ {base} = {symbol}; }} while (0);\n")
    } else {
        String::new()
    };
    let (indent_start, _) = span(hit, 3);
    let start = part.opening + 1 + switch_at;
    let replacement = format!(
        "{insertion}{indent}if ({condition_one} == 0) goto {name_fallback};\n{indent}if ({condition_two} != 0) goto {name_write};\n{name_fallback}:\n{indent}if ({condition_three} != {compare}) goto {name_other};\n{name_write}:\n{indent}*{base} = {accept};\n{indent}goto {name_done};\n{name_other}:\n{indent}*{base} = {reject};\n{name_done}:\n{indent};",
    );
    let result = edit(
        source,
        &[(start + indent_start, start + case_end, cs(&replacement))],
    );
    vec![(cs(FAMILY), result)]
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    let [source, function, asm, header] = args else {
        return None;
    };
    if name != "guarded_byte_constant_store.variants" {
        return None;
    }
    Some(list(
        &variants(&text(source), &text(function), &text(asm), &text(header)),
        |(family, source)| tuple(&[s(family), s(source)]),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "extern u8 mode[];
extern u8 left[], right[], index;
void choose(void) {
    u8 *base;
    u8 value;
    switch (mode[0]) {
    case 12:
        do { base = mode; } while (0);
        if (base[-1] == 0 || left[base[-2] * 12] == 0) {
            value = 3;
            if (right[index * 12] == 1)
                value = 4;
        } else
            value = 4;
        *base = value;
        break;
    }
}";
    const ASM: &str = "lui $a0, %hi(mode)
addiu $a0, $a0, %lo(mode)
lbu $v0, -0x1($a0)
beqz $v0, .Lfallback
nop
lbu $v0, %lo(left)($at)
bnez $v0, .Ljoin
addiu $v0, $zero, 4
.Lfallback:
lbu $v1, %lo(right)($at)
addiu $v0, $zero, 1
bne $v1, $v0, .Ljoin
addiu $v0, $zero, 3
addiu $v0, $zero, 4
.Ljoin:
j .Ldone
sb $v0, 0($a0)";

    fn propose(source: &str, asm: &str) -> Vec<(Text, Text)> {
        variants(&cs(source), &cs("choose"), &cs(asm), &[])
    }

    #[test]
    fn distributes_stores_and_materializes_the_base_if_absent() {
        let expected = "extern u8 mode[];
extern u8 left[], right[], index;
void choose(void) {
    u8 *base;
    u8 value;
    switch (mode[0]) {
    case 12:
        do { base = mode; } while (0);
        if (base[-1] == 0) goto fallback;
        if (left[base[-2] * 12] != 0) goto write_high;
fallback:
        if (right[index * 12] != 1) goto write_low;
write_high:
        *base = 4;
        goto done;
write_low:
        *base = 3;
done:
        ;
        break;
    }
}";
        for source in [
            SOURCE.to_owned(),
            SOURCE.replace("        do { base = mode; } while (0);\n", ""),
        ] {
            let result = propose(&source, ASM);
            assert_eq!(result.len(), 1);
            assert_eq!(result[0].1, cs(expected));
        }
    }

    #[test]
    fn requires_target_evidence_and_private_temporaries() {
        assert!(propose(SOURCE, &ASM.replace("zero, 3", "zero, 2")).is_empty());
        assert!(propose(SOURCE, &ASM.replace("0($a0)", "0($a1)")).is_empty());
        assert!(propose(
            &SOURCE.replace("        break;", "        use(value);\n        break;"),
            ASM
        )
        .is_empty());
        assert!(propose(&SOURCE.replace("base = mode", "base = other"), ASM).is_empty());
    }
}
