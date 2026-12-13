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

fn indexed_variants(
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

fn address_variants(
    source: &[char],
    name: &[char],
    asm: &[char],
    header: &[char],
) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let body = part.body();
    // This spelling carries both constants through the original byte
    // local, with the first high value hidden in a comma expression.
    let case = re_m(&format!(
        concat!(
            r"^([ \t]*)case\s+{n}:\s*\n",
            r"([ \t]+)(?P<addr>{i})\s*=\s*\(\s*s32\s*\)\s*&(?P<sym>{i});\s*",
            r"if\s*\(\s*\(\s*(?P<a>[^;{{}}\n]+?)\s*==\s*0\s*\)\s*\|\|\s*\(\s*\(\s*",
            r"(?P<value>{i})\s*=\s*(?P<high>{n}),\s*(?P<b>[^;{{}}\n]+?)\s*==\s*0\s*\)\s*\)\s*\)\s*\{{\s*",
            r"(?P=value)\s*=\s*(?P<low>{n});\s*if\s*\(\s*(?P<c>[^;{{}}\n]+?)\s*==\s*(?P<compare>{n})\s*\)\s*\{{\s*",
            r"(?P<local>\{{\s*long\s+long\s+{i}\s*=\s*{i}\s*;\s*\}}\s*)?",
            r"(?P=value)\s*=\s*(?P=high)\s*;\s*\}}\s*\}}\s*",
            r"\*\s*\(\s*\(\s*u8\s*\*\s*\)\s*(?P=addr)\s*\)\s*=\s*(?P=value)\s*;\s*break\s*;"
        ),
        i = IDENT,
        n = NUMBER,
    ));
    let hits = case.find_all(body);
    let [hit] = hits.as_slice() else {
        return vec![];
    };
    let all = |key: &str| {
        let index = case.names[key];
        hit[2 * index].map_or(&body[..0], |_| group(body, hit, index))
    };
    let string = |key| all(key).iter().collect::<String>();
    let (addr, symbol, value) = (string("addr"), string("sym"), string("value"));
    let (start, end) = span(hit, 0);
    let offset = part.opening + 1;
    if body[start..end] != source[offset + start..offset + end] {
        return vec![];
    }
    let prefix = &body[..start];
    let top_decl = |pattern: &crate::pyre::Regex| {
        let hits = pattern.find_all(prefix);
        let [decl] = hits.as_slice() else {
            return false;
        };
        let before = &body[..span(decl, 0).0];
        before.iter().filter(|&&c| c == '{').count() == before.iter().filter(|&&c| c == '}').count()
    };
    let address_decl = re(&format!(r"(?m)^[ \t]*s32\s+{addr}\s*;"));
    let value_decl = re(&format!(r"(?m)^[ \t]*u8\s+{value}\s*;"));
    if addr == value
        || !top_decl(&address_decl)
        || !top_decl(&value_decl)
        || re(&format!(r"(?&)\s*{value}\b")).search(body, 0).is_some()
        || re(&format!(r"\b{value}\b"))
            .search(all("local"), 0)
            .is_some()
    {
        return vec![];
    }
    // Restrict the three condition operands to the observed byte reads.
    // Removing the early assignment to the result local cannot affect them.
    let compact = |text: &[char]| {
        text.iter()
            .filter(|c| !c.is_whitespace())
            .copied()
            .collect::<Text>()
    };
    let deref = format!(r"\(\*\(\(u8\*\)\(\(\(char\*\)\(&({IDENT})\)\)\+\(?(-?{NUMBER})\)?\)\)\)");
    let first = compact(all("a"));
    let direct = re(&format!(r"^{deref}$"));
    let Some(first_hit) = direct.match_at(&first, 0) else {
        return vec![];
    };
    if group(&first, &first_hit, 1) != cs(&symbol) {
        return vec![];
    }
    let first_offset = signed(group(&first, &first_hit, 2));
    let indexed = re(&format!(
        r"^\(\*\(\(u8\*\)\(\(\(s8\*\)\(&({IDENT})\)\)\+\({deref}\*({NUMBER})\)\)\)\)$"
    ));
    let (left, right) = (compact(all("b")), compact(all("c")));
    let (Some(left_match), Some(right_match)) =
        (indexed.match_at(&left, 0), indexed.match_at(&right, 0))
    else {
        return vec![];
    };
    if group(&left, &left_match, 2) != cs(&symbol)
        || integer(group(&left, &left_match, 4)) != integer(group(&right, &right_match, 4))
    {
        return vec![];
    }
    let number = |key| integer(all(key));
    let (Some(first_offset), Some(compare), Some(accept), Some(reject)) = (
        first_offset,
        number("compare"),
        number("high"),
        number("low"),
    ) else {
        return vec![];
    };
    if accept == reject
        || [accept, reject, compare]
            .iter()
            .any(|n| !(0..=255).contains(n))
    {
        return vec![];
    }
    let table_one = group(&left, &left_match, 1).iter().collect::<String>();
    let table_two = group(&right, &right_match, 1).iter().collect::<String>();
    let shadow = re(&format!(
        r"\b(?:u8|s32|int|long|short|char|volatile|unsigned)\s+(?:\*\s*)?(?:{addr}|{value})\b"
    ));
    let declared_symbols = [symbol.as_str(), table_one.as_str(), table_two.as_str()];
    if shadow.find_all(body).len() != 2
        || declared_symbols.iter().any(|&s| s == value || s == addr)
        || group(&right, &right_match, 2) == cs(&value)
        || !target_supports(
            asm,
            &Stores {
                symbol: &symbol,
                first_offset,
                table_one: &table_one,
                table_two: &table_two,
                compare,
                accept,
                reject,
            },
        )
    {
        return vec![];
    }
    let mut visible = header.to_vec();
    visible.extend_from_slice(source);
    let high_label = fresh(&mut visible, "write_high");
    let store_label = fresh(&mut visible, "write_value");
    let indent = group(body, hit, 1).iter().collect::<String>();
    let inner = group(body, hit, 2).iter().collect::<String>();
    let label = body[start..span(hit, 2).0].iter().collect::<String>();
    let label = label.trim_end();
    let (a, b, c) = (string("a"), string("b"), string("c"));
    let local = string("local");
    let local = local.trim();
    let local = if local.is_empty() {
        String::new()
    } else {
        format!("{inner}  {local}\n")
    };
    let replacement = format!(
        concat!(
            "{label} {{\n",
            "{inner}{addr} = (s32)&{symbol};\n",
            "{inner}if ({a} != 0) {{\n",
            "{inner}  if ({b} != 0) {{\n",
            "{inner}    goto {high_label};\n",
            "{inner}  }}\n",
            "{inner}}}\n",
            "{inner}if ({c} == {compare}) {{\n",
            "{local}{inner}  goto {high_label};\n",
            "{inner}}}\n",
            "{inner}{value} = {reject};\n",
            "{inner}goto {store_label};\n",
            "{indent}{high_label}:\n",
            "{inner}{value} = {accept};\n",
            "{indent}{store_label}:\n",
            "{inner}*((u8 *){addr}) = (u8){value};\n",
            "{inner}break;\n",
            "{indent}}}",
        ),
        label = label,
        inner = inner,
        addr = addr,
        symbol = symbol,
        a = a,
        b = b,
        c = c,
        compare = compare,
        local = local,
        high_label = high_label,
        store_label = store_label,
        value = value,
        reject = reject,
        accept = accept,
        indent = indent,
    );
    vec![(
        cs(FAMILY),
        edit(source, &[(offset + start, offset + end, cs(&replacement))]),
    )]
}

pub fn variants(
    source: &[char],
    name: &[char],
    asm: &[char],
    header: &[char],
) -> Vec<(Text, Text)> {
    let mut out = indexed_variants(source, name, asm, header);
    out.extend(address_variants(source, name, asm, header));
    out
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

    const ADDRESS_SOURCE: &str = "extern s32 mode, left, right, index;
void choose(s32 arg) {
    s32 base;
    u8 value;
    switch (mode) {
    case 12:
        base = (s32)&mode;
        if (((*((u8 *) (((char *) (&mode)) + (-1)))) == 0) || ((value = 4, (*((u8 *) (((s8 *) (&left)) + ((*((u8 *) (((char *) (&mode)) + (-2)))) * 12)))) == 0))) {
            value = 3;
            if ((*((u8 *) (((s8 *) (&right)) + ((*((u8 *) (((char *) (&index)) + 0))) * 12)))) == 1) {
                { long long unused = arg; }
                value = 4;
            }
        }
        *((u8 *)base) = value;
        break;
    }
}";

    #[test]
    fn shares_one_store_without_moving_the_conditional_initializer() {
        let children = propose(ADDRESS_SOURCE, ASM);
        assert_eq!(children.len(), 1);
        let code: String = children[0].1.iter().collect();
        assert_eq!(code.matches("goto write_high;").count(), 2);
        assert_eq!(code.matches("*((u8 *)base) = (u8)value;").count(), 1);
        assert!(code.contains("{ long long unused = arg; }\n          goto write_high;"));
        let no_declaration = ADDRESS_SOURCE.replace("{ long long unused = arg; }", "");
        assert_eq!(propose(&no_declaration, ASM).len(), 1);
    }

    #[test]
    fn rejects_an_observer_of_the_prior_value_or_another_store_target() {
        assert!(propose(
            &ADDRESS_SOURCE.replace("unused = arg", "unused = value"),
            ASM
        )
        .is_empty());
        assert!(propose(ADDRESS_SOURCE, &ASM.replace("0($a0)", "0($a1)")).is_empty());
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
