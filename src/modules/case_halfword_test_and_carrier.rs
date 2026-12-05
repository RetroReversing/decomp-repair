//! Keep a signed halfword test distinct from the shifted word carried into the guarded call loop.
use super::csource::blank;
use super::integer_repair_support::{address_taken, edit, integer, view, IDENT, NUMBER};
use super::pattern_repairs::{close, group, re, re_m, span, Edit};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;
const FAMILY: &str = "case_halfword_test_and_carrier";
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

fn target_offsets(asm: &[char]) -> Vec<i128> {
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
    let gate = re_m(&format!(
        concat!(
            r"^lhu[ \t]+(\$v[01]),\s*({n})\(\$\w+\)\n",
            r"sll[ \t]+\1,\s*\1,\s*16\n",
            r"(?:addu[ \t]+(\$a[0-3]),\s*\1,\s*\$zero|move[ \t]+(\$a[0-3]),\s*\1)\n",
            r"sra[ \t]+\1,\s*\1,\s*16\n",
            r"beql[ \t]+\1,\s*\$s[0-7],\s*\.?{id}\n",
            r"addiu[ \t]+(\$s[0-7]),\s*\5,\s*(?:1|0x1)\n",
            r"beq[ \t]+\1,\s*\$s[0-7],\s*\.?{id}\n",
            r"addiu[ \t]+\$s[0-7],\s*\$zero,\s*-(?:2|0x2)\n",
            r"sra[ \t]+(\$a[0-3]),\s*\6,\s*16$",
        ),
        id = IDENT,
        n = NUMBER,
    ));
    gate.find_all(&lines)
        .iter()
        .filter_map(|hit| {
            let carrier = if hit[6].is_some() { 3 } else { 4 };
            if group(&lines, hit, carrier) != group(&lines, hit, 6) {
                return None;
            }
            integer(group(&lines, hit, 2))
        })
        .collect()
}

fn fresh(visible: &mut Text) -> String {
    let name = (0..)
        .map(|n| format!("repair_case_test_{n}"))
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
    if re(r"\bbeql\s+\$v[01],").search(asm, 0).is_none() {
        return vec![];
    }
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let body = part.body();
    let gate = re_m(&format!(
        concat!(
            r"^[ \t]*case\s+{n}:[ \t]*\n",
            r"([ \t]+)({id})\s*=\s*(\*\(\(u16\s*\*\)\s*\(\(\(char\s*\*\)\s*{id}\)\s*\+\s*({n})\)\));[ \t]*\n",
            r"[ \t]*if\s*\(\s*\(\s*\(\s*\(s16\)\s*\2\s*\)\s*!=\s*({id})\s*\)\s*&&\s*",
            r"\(\s*\(\s*\(s16\)\s*\2\s*\)\s*!=\s*({id})\s*\)\s*\)\s*\{{[ \t]*\n",
            r"([ \t]+{id}\s*=\s*-2;)[ \t]*\n",
            r"[ \t]*({id})\s*=\s*\2\s*<<\s*(?:0x10|16);[ \t]*\n",
            r"(?=[ \t]*do\s*\{{\s*{id}\s*=\s*\8\s*>>\s*(?:0x10|16);)",
        ),
        id = IDENT,
        n = NUMBER,
    ));
    let guards = gate.find_all(body);
    if guards.len() != 2 {
        return vec![];
    }
    let mut target = target_offsets(asm);
    let source_offsets: Option<Vec<_>> = guards
        .iter()
        .map(|hit| integer(group(body, hit, 4)))
        .collect();
    let Some(mut offsets) = source_offsets else {
        return vec![];
    };
    target.sort_unstable();
    offsets.sort_unstable();
    if offsets != target {
        return vec![];
    }

    let mut visible = blank(header);
    visible.extend_from_slice(&part.clean);
    let offset = part.opening + 1;
    let case_break = re(r"\s*break\s*;");
    let mut changes: Vec<Edit> = vec![];
    for guard in guards {
        let at = span(&guard, 1).0;
        let (start, end) = span(&guard, 0);
        let opening = body[at..end].iter().position(|&c| c == '{').map(|i| at + i);
        let Some(guard_end) = opening.and_then(|i| close(body, i, '{', '}')) else {
            return vec![];
        };
        if case_break.match_at(&body[guard_end..], 0).is_none()
            || re(r"\bgoto\b|\b[A-Za-z_]\w*\s*:")
                .search(&body[end..guard_end], 0)
                .is_some()
        {
            return vec![];
        }
        // The original unsigned temporary has no other use. The shifted
        // carrier is private to this arm, so assigning it along a skipped path
        // can't change an observation in another case or iteration.
        for index in [2, 8] {
            let local = group(body, &guard, index);
            let symbol: String = local.iter().collect();
            let word = re(&format!(r"\b{symbol}\b"));
            let declaration = re_m(&format!(r"^[ \t]*(?:int|s32)\s+{symbol}\s*;"));
            if word.find_all(&body[..start]).len() != 1
                || declaration.find_all(&body[..start]).len() != 1
                || word.search(&body[guard_end..], 0).is_some()
                || word.search(group(body, &guard, 7), 0).is_some()
                || [5, 6]
                    .iter()
                    .any(|&other| group(body, &guard, other) == local)
                || (index == 2 && word.search(&body[end..guard_end], 0).is_some())
                || address_taken(body, local)
            {
                return vec![];
            }
        }
        if group(body, &guard, 5) == group(body, &guard, 6)
            || group(body, &guard, 2) == group(body, &guard, 8)
        {
            return vec![];
        }
        let string = |i| group(body, &guard, i).iter().collect::<String>();
        let (indent, raw, read, lo, hi, sentinel, carrier) = (
            string(1),
            string(2),
            string(3),
            string(5),
            string(6),
            string(7),
            string(8),
        );
        let test = fresh(&mut visible);
        let replacement = format!(
            "{indent}{{ s16 {test};\n{indent}{raw} = (s32)((u32){read} << 16);\n{indent}{test} = {raw} >> 16;\n{indent}{carrier} = {raw};\n{indent}if ({test} != {lo} && {test} != {hi}) {{\n{sentinel}\n",
        );
        changes.push((offset + at, offset + end, cs(&replacement)));
        changes.push((
            offset + guard_end,
            offset + guard_end,
            cs(&format!("\n{indent}}}")),
        ));
    }
    vec![(cs(FAMILY), edit(source, &changes))]
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    let [source, function, asm, header] = args else {
        return None;
    };
    if name != "case_halfword_test_and_carrier.variants" {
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

    const SOURCE: &str = "void dispatch_slot(int mode, void *slot, int stop_a, int stop_b) {
    int raw_a;
    int raw_b;
    s32 carrier_a;
    s32 carrier_b;
    s32 next;
    s32 sentinel;
    switch (mode) {
    case 0:
        raw_a = *((u16 *) (((char *) slot) + 2));
        if ((((s16) raw_a) != stop_a) && (((s16) raw_a) != stop_b)) {
            sentinel = -2;
            carrier_a = raw_a << 16;
            do {
                next = carrier_a >> 16;
                use_a(next);
            } while (next != sentinel);
        }
        break;
    case 1:
        raw_b = *((u16 *) (((char *) slot) + 2));
        if ((((s16) raw_b) != stop_a) && (((s16) raw_b) != stop_b)) {
            sentinel = -2;
            carrier_b = raw_b << 16;
            do {
                next = carrier_b >> 16;
                use_b(next);
            } while (next != sentinel);
        }
        break;
    }
}";
    const ENTRY: &str = "lhu $v0, 0x2($a0)
sll $v0, $v0, 16
addu $a0, $v0, $zero
sra $v0, $v0, 16
beql $v0, $s6, .Ldone
addiu $s3, $s3, 1
beq $v0, $s5, .Lstep
addiu $s2, $zero, -2
sra $a0, $a0, 16";

    #[test]
    fn stages_the_test_and_the_call_carrier_in_both_cases() {
        let asm = format!("{ENTRY}\n.Lother:\n{ENTRY}");
        let found = variants(&cs(SOURCE), &cs("dispatch_slot"), &cs(&asm), &[]);
        assert_eq!(found.len(), 1);
        let c: String = found[0].1.iter().collect();
        assert!(c.contains("repair_case_test_0 = raw_a >> 16;\n        carrier_a = raw_a;\n        if (repair_case_test_0 != stop_a && repair_case_test_0 != stop_b)"));
        assert!(c.contains("repair_case_test_1 = raw_b >> 16;\n        carrier_b = raw_b;\n        if (repair_case_test_1 != stop_a && repair_case_test_1 != stop_b)"));
        assert_eq!(c.matches("(s32)((u32)*((u16 *)").count(), 2);
        assert!(!c.contains("carrier_a = raw_a <<"));
    }

    #[test]
    fn requires_both_target_witnesses_and_no_cross_case_carrier_use() {
        assert!(variants(&cs(SOURCE), &cs("dispatch_slot"), &cs(ENTRY), &[]).is_empty());
        let asm = format!("{ENTRY}\n.Lother:\n{ENTRY}");
        let source = SOURCE.replace(
            "        break;\n    case 1:",
            "        consume(carrier_a);\n        break;\n    case 1:",
        );
        assert!(variants(&cs(&source), &cs("dispatch_slot"), &cs(&asm), &[]).is_empty());
    }
}
