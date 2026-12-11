//! Recover a leading group of narrow global initializers when three consecutive
//! immediate loads reveal a different source order from the scheduled stores.
use super::csource::blank;
use super::integer_repair_support::{edit, view, View};
use super::mips::gcc_register_aliases;
use super::pattern_repairs::{finditer, group, re, re_m, span};
use super::target_call_arity_repairs::instructions;
use super::{cs, RustRepairMeta};

type Text = Vec<char>;
const FAMILY: &str = "global_record_initializer_order";
const MAX_STORES: usize = 32;
const MAX_INSNS: usize = 64;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header", "asm"],
    order: 135,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

#[derive(Clone, Copy, PartialEq, Eq)]
struct Store {
    address: u32,
    width: u32,
}

struct Assignment {
    site: Store,
    name: String,
    value: u32,
    start: usize,
    end: usize,
}

fn number(text: &str) -> Option<u32> {
    if let Some(hex) = text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
        return u32::from_str_radix(hex, 16).ok();
    }
    // Reject octal and rely only on the small literals shared by source and asm.
    if text.len() > 1 && text.starts_with('0') {
        return None;
    }
    text.parse().ok()
}

fn address(name: &str) -> Option<u32> {
    let suffix = name.strip_prefix("D_")?;
    if suffix.len() != 8 {
        return None;
    }
    let address = u32::from_str_radix(suffix, 16).ok()?;
    (0x8000_0000..0x8080_0000)
        .contains(&address)
        .then_some(address)
}

struct Instruction {
    op: String,
    args: Text,
    word: Option<u32>,
}

fn annotated_instructions(asm: &[char]) -> Vec<Instruction> {
    let annotation = re(r"^[ \t]*/\*\s+[0-9A-Fa-f]+\s+[0-9A-Fa-f]{8}\s+([0-9A-Fa-f]{8})\s+\*/");
    let label = re(r"^[ \t]*[.A-Za-z_][.\w]*:[ \t]*$");
    asm.split(|&c| c == '\n')
        .filter_map(|line| {
            if label.match_at(line, 0).is_some() {
                return Some(Instruction {
                    op: "label".into(),
                    args: vec![],
                    word: None,
                });
            }
            let (op, args) = instructions(line).pop()?;
            let word = annotation.match_at(line, 0).and_then(|m| {
                u32::from_str_radix(&group(line, &m, 1).iter().collect::<String>(), 16).ok()
            });
            Some(Instruction { op, args, word })
        })
        .collect()
}

fn register_matches(register: &str, number: u32) -> bool {
    register.strip_prefix('$').is_some_and(|reg| {
        gcc_register_aliases(i64::from(number))
            .iter()
            .any(|name| name == reg)
    })
}

fn asm_store(insn: &Instruction, prev: &Instruction) -> Option<(String, Store)> {
    let low_word = insn.word?;
    let high_word = prev.word?;
    let args = &insn.args;
    let width = match (insn.op.as_str(), low_word >> 26) {
        ("sb", 0x28) => 1,
        ("sh", 0x29) => 2,
        _ => return None,
    };
    // Require the actual address-pair spelling with no addend or indexed base.
    let low = re(r"^(\$\w+)\s*,\s*%lo\((D_[0-9A-Fa-f]{8})\)\((\$\w+)\)$");
    let m = low.match_at(args, 0)?;
    let symbol = group(args, &m, 2).iter().collect::<String>();
    let base = group(args, &m, 3).iter().collect::<String>();
    let value = group(args, &m, 1).iter().collect::<String>();
    let high = re(&format!(r"^\{base}\s*,\s*%hi\({symbol}\)$"));
    if prev.op != "lui"
        || high.match_at(&prev.args, 0).is_none()
        || high_word >> 21 != 0x0f << 5
        || (high_word >> 16) & 31 != (low_word >> 21) & 31
        || !register_matches(&base, (low_word >> 21) & 31)
        || !register_matches(&value, (low_word >> 16) & 31)
    {
        return None;
    }
    let resolved = ((high_word & 0xffff) << 16).wrapping_add_signed(i32::from(low_word as i16));
    if resolved != address(&symbol)? {
        return None;
    }
    Some((
        value,
        Store {
            address: resolved,
            width,
        },
    ))
}

fn immediate(insn: &Instruction) -> Option<(String, u32)> {
    let word = insn.word?;
    if !matches!((insn.op.as_str(), word >> 26), ("addiu", 9) | ("ori", 13))
        || (word >> 21) & 31 != 0
        || (word >> 16) & 31 == 0
    {
        return None;
    }
    let r = re(r"^(\$\w+)\s*,\s*\$(?:zero|0)\s*,\s*(0[xX][0-9A-Fa-f]+|[0-9]+)$");
    let m = r.match_at(&insn.args, 0)?;
    let reg = group(&insn.args, &m, 1).iter().collect::<String>();
    let value = number(&group(&insn.args, &m, 2).iter().collect::<String>())?;
    (value == word & 0xffff
        && value > 0
        && value <= 0x7fff
        && register_matches(&reg, (word >> 16) & 31))
    .then_some((reg, value))
}

#[derive(Clone)]
struct Schedule {
    group: [Store; 4],
    anchor: Store,
    values: [u32; 3],
    sites: Vec<Store>,
}

fn schedule(insns: &[Instruction], start: usize) -> Option<Schedule> {
    let regs = [
        immediate(&insns[start])?,
        immediate(&insns[start + 1])?,
        immediate(&insns[start + 2])?,
    ];
    let values = [regs[0].1, regs[1].1, regs[2].1];
    for pair in [(0, 1), (0, 2), (1, 2)] {
        if regs[pair.0].0 == regs[pair.1].0 || values[pair.0] == values[pair.1] {
            return None;
        }
    }

    let mut first = [None, None, None];
    let mut live = [true; 3];
    let mut stores = vec![];
    for i in start + 3..insns.len().min(start + MAX_INSNS) {
        let insn = &insns[i];
        let op = insn.op.as_str();
        if op == "label" || op.starts_with('b') || op.starts_with('j') {
            break;
        }
        if let Some((reg, site)) = asm_store(insn, &insns[i - 1]) {
            for (index, (register, _)) in regs.iter().enumerate() {
                if live[index] && *register == reg && first[index].is_none() {
                    first[index] = Some(stores.len());
                }
            }
            stores.push((reg, site));
        } else if !matches!(op, "sb" | "sh" | "sw" | "sd" | "swc1" | "sdc1") {
            let dest = insn
                .args
                .split(|&c| c == ',')
                .next()?
                .iter()
                .collect::<String>();
            for (index, (register, _)) in regs.iter().enumerate() {
                if register == dest.trim() {
                    live[index] = false;
                }
            }
        }
    }

    let [Some(byte_index), Some(stride_index), Some(anchor_index)] = first else {
        return None;
    };
    if !(anchor_index < stride_index && stride_index < byte_index) || byte_index < 2 {
        return None;
    }
    let byte = stores[byte_index].1;
    let half = stores[stride_index].1;
    let anchor = stores[anchor_index].1;
    let (zero_reg1, zero1) = &stores[byte_index - 2];
    let (zero_reg2, zero2) = &stores[byte_index - 1];
    if !matches!(zero_reg1.as_str(), "$zero" | "$0")
        || !matches!(zero_reg2.as_str(), "$zero" | "$0")
        || byte.width != 1
        || anchor.width != 1
        || half.width != 2
        || zero1.width != 2
        || zero2.width != 2
        || zero1.address.checked_add(2) != Some(zero2.address)
        || zero2.address.checked_add(2) != Some(half.address)
        || !matches!(byte.address.checked_sub(half.address), Some(2..=8))
    {
        return None;
    }
    Some(Schedule {
        group: [*zero1, *zero2, byte, half],
        anchor,
        values,
        sites: stores.into_iter().map(|(_, site)| site).collect(),
    })
}

fn width(declarations: &[char], name: &str) -> Option<u32> {
    let pattern = re_m(&format!(
        r"^[ \t]*extern[ \t]+(?P<type>s8|u8|s16|u16)[ \t]+{name}[ \t]*;[ \t]*$"
    ));
    let matches = pattern.find_all(declarations);
    let [hit] = matches.as_slice() else {
        return None;
    };
    let ty = group(declarations, hit, pattern.names["type"]);
    let name: String = ty.iter().collect();
    let (width, primitive) = if ty.len() == 2 { (1, "char") } else { (2, "short") };
    let sign = if ty[0] == 's' { "signed" } else { "unsigned" };
    let aliases = re(&format!(r"\btypedef\s+([^;{{}}]+)\b{name}\s*;"));
    // The app also provides these primitive aliases in its compiler prelude.
    // When supplied explicitly, accept only a primitive of the advertised width.
    let primitive = re(&format!(r"^\s*{sign}\s+{primitive}(?:\s+int)?\s*$"));
    if aliases.find_all(declarations).iter().any(|alias| {
        primitive.match_at(group(declarations, alias, 1), 0).is_none()
    }) {
        return None;
    }
    Some(width)
}

fn contiguous_runs(source: &[char], part: &View, header: &[char]) -> Vec<Vec<Assignment>> {
    let pattern =
        re_m(r"^[ \t]*(D_[0-9A-Fa-f]{8})[ \t]*=[ \t]*(0[xX][0-9A-Fa-f]+|[0-9]+)[ \t]*;[ \t]*$");
    let mut declaration_context = blank(header);
    declaration_context.push('\n');
    declaration_context.extend_from_slice(&part.clean[..part.opening]);
    if re(r"\b(?:volatile|asm|__asm|__asm__)\b")
        .search(part.body(), 0)
        .is_some()
    {
        return vec![];
    }
    let mut all_input = header.to_vec();
    all_input.push('\n');
    all_input.extend_from_slice(&part.clean);
    let opaque_names = re_m(r"^[ \t]*#[ \t]*define[ \t]+(?:[su](?:8|16)|D_[0-9A-Fa-f]{8})\b");
    if opaque_names.search(&all_input, 0).is_some() {
        return vec![];
    }

    let mut runs: Vec<Vec<Assignment>> = vec![];
    let mut previous_end = None;
    for m in finditer(&pattern, &part.clean, part.opening + 1, part.end) {
        let (start, end) = span(&m, 0);
        let name: String = group(&part.clean, &m, 1).iter().collect();
        let Some((address, width)) = address(&name).zip(width(&declaration_context, &name)) else {
            previous_end = None;
            continue;
        };
        let Some(value) = number(&group(&part.clean, &m, 2).iter().collect::<String>()) else {
            previous_end = None;
            continue;
        };
        // One declaration and one use exclude shadowing, macros using an alias,
        // repeated writes and source-side address escapes of these scalar names.
        if re(&format!(r"\b{name}\b")).find_all(&all_input).len() != 2
            || address % width != 0
            || value >= 1 << (width * 8)
            || source[start..end] != part.clean[start..end]
        {
            previous_end = None;
            continue;
        }
        if previous_end.is_none_or(|last| !source[last..start].iter().all(|ch| ch.is_whitespace()))
        {
            // A line after an unbraced if/loop or a label is not a movable run.
            let prev = part.clean[part.opening..start]
                .iter()
                .rfind(|c| !c.is_whitespace());
            if prev.is_none_or(|c| !matches!(*c, ';' | '{' | '}')) {
                previous_end = None;
                continue;
            }
            runs.push(vec![]);
        }
        runs.last_mut()
            .expect("a run was started")
            .push(Assignment {
                site: Store { address, width },
                name,
                value,
                start,
                end,
            });
        previous_end = Some(end);
    }
    runs
}

fn reorder(source: &[char], run: &[Assignment], witness: &Schedule) -> Option<Text> {
    if !(5..=MAX_STORES).contains(&run.len())
        || run[0].site != witness.anchor
        || run[0].value != witness.values[2]
    {
        return None;
    }
    for (i, a) in run.iter().enumerate() {
        if witness.sites.iter().filter(|s| **s == a.site).count() != 1
            || run[..i].iter().any(|b| {
                a.name == b.name
                    || (a.site.address < b.site.address + b.site.width
                        && b.site.address < a.site.address + a.site.width)
            })
        {
            return None;
        }
    }
    let known = |store: Store, value| {
        run.iter()
            .position(|candidate| candidate.site == store && candidate.value == value)
    };
    let group = [
        known(witness.group[0], 0)?,
        known(witness.group[1], 0)?,
        known(witness.group[2], witness.values[0])?,
        known(witness.group[3], witness.values[1])?,
    ];
    let mut order = group.to_vec();
    order.extend((0..run.len()).filter(|index| !group.contains(index)));
    let replacements: Vec<_> = run
        .iter()
        .zip(order)
        .map(|(slot, index)| {
            let donor = &run[index];
            (
                slot.start,
                slot.end,
                source[donor.start..donor.end].to_vec(),
            )
        })
        .collect();
    Some(edit(source, &replacements))
}

fn schedules(asm: &[char]) -> Vec<Schedule> {
    crate::index::cached(asm, FAMILY, || {
        let insns = annotated_instructions(asm);
        (0..insns.len().saturating_sub(2))
            .filter_map(|index| schedule(&insns, index))
            .take(4)
            .collect()
    })
}

pub fn variants(
    source: &[char],
    name: &[char],
    header: &[char],
    asm: &[char],
) -> Vec<(Text, Text)> {
    let witnesses = schedules(asm);
    if witnesses.is_empty() {
        return vec![];
    }
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let runs = contiguous_runs(source, &part, header);
    let mut results = vec![];
    for witness in &witnesses {
        for run in &runs {
            if let Some(candidate) = reorder(source, run, witness) {
                if candidate != source && !results.iter().any(|(_, old)| old == &candidate) {
                    results.push((cs(FAMILY), candidate));
                }
                if results.len() >= 2 {
                    return results;
                }
            }
        }
    }
    results
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    let [source, function, header, asm] = args else {
        return None;
    };
    if name != "global_record_initializer_order.variants" {
        return None;
    }
    Some(list(
        &variants(&text(source), &text(function), &text(header), &text(asm)),
        |(family, candidate)| tuple(&[s(family), s(candidate)]),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const START: &str = "extern u8 D_80002024;
extern s16 D_8000200C;
extern s16 D_8000200E;
extern s16 D_80002010;
extern u8 D_80002016;
extern u8 D_80002034;

void init(void) {
    D_80002024 = 5;
    D_80002010 = 42;
    D_80002034 = 5;
    D_8000200C = 0;
    D_8000200E = 0;
    D_80002016 = 3;
}
";
    const ASM: &str = "glabel init
/* 000004 80001004 24040003 */ addiu $a0, $zero, 3
/* 000008 80001008 2406002A */ addiu $a2, $zero, 42
/* 00000C 8000100C 24030005 */ addiu $v1, $zero, 5
/* 000010 80001010 3C018000 */ lui $at, %hi(D_80002024)
/* 000014 80001014 A0232024 */ sb $v1, %lo(D_80002024)($at)
/* 000018 80001018 3C018000 */ lui $at, %hi(D_80002034)
/* 00001C 8000101C A0232034 */ sb $v1, %lo(D_80002034)($at)
/* 000020 80001020 3C018000 */ lui $at, %hi(D_80002010)
/* 000024 80001024 A4262010 */ sh $a2, %lo(D_80002010)($at)
/* 000028 80001028 3C018000 */ lui $at, %hi(D_8000200C)
/* 00002C 8000102C A420200C */ sh $zero, %lo(D_8000200C)($at)
/* 000030 80001030 3C018000 */ lui $at, %hi(D_8000200E)
/* 000034 80001034 A420200E */ sh $zero, %lo(D_8000200E)($at)
/* 000038 80001038 3C018000 */ lui $at, %hi(D_80002016)
/* 00003C 8000103C A0242016 */ sb $a0, %lo(D_80002016)($at)
jr $ra
nop";

    fn proposed(source: &str, header: &str, asm: &str) -> Vec<String> {
        variants(&cs(source), &cs("init"), &cs(header), &cs(asm))
            .into_iter()
            .map(|(_, text)| text.iter().collect())
            .collect()
    }

    #[test]
    fn writes_zero_pair_and_nonzero_fields_before_other_channels() {
        let result = proposed(START, "", ASM);
        assert_eq!(result.len(), 1);
        assert!(result[0].ends_with(
            "    D_8000200C = 0;
    D_8000200E = 0;
    D_80002016 = 3;
    D_80002010 = 42;
    D_80002024 = 5;
    D_80002034 = 5;
}
"
        ));
        assert!(proposed(&result[0], "", ASM).is_empty());
    }

    #[test]
    fn rejects_scope_and_observation_changes() {
        for boundary in [
            "    observe();",
            "    seen = D_80002010;",
            "    *alias = 0;",
            "    external_entry:",
        ] {
            let source = START.replace(
                "    D_80002034 = 5;",
                &format!("{boundary}\n    D_80002034 = 5;"),
            );
            assert!(proposed(&source, "", ASM).is_empty(), "{boundary}");
        }
        assert!(proposed(START, "#define D_80002010 SomeAlias", ASM).is_empty());
        assert!(proposed(&START.replace("extern u8", "extern volatile u8"), "", ASM).is_empty());
        assert!(proposed(&START.replace("extern s16", "extern s8"), "", ASM).is_empty());
        assert!(proposed(START, "typedef volatile signed short s16;", ASM).is_empty());
        assert_eq!(proposed(START, "typedef signed short s16;\ntypedef volatile s16 vs16;", ASM).len(), 1);
    }

    #[test]
    fn rejects_overlapping_addresses_and_wrong_relocations() {
        let overlapping_source = START.replace("80002034", "8000200D");
        let overlapping_asm = ASM
            .replace("80002034", "8000200D")
            .replace("A0232034", "A023200D");
        let false_relocation = ASM.replace("80002034", "8000200D");
        assert!(proposed(&overlapping_source, "", &false_relocation).is_empty());
        assert!(proposed(&overlapping_source, "", &overlapping_asm).is_empty());
        assert!(proposed(
            START,
            "",
            &ASM.replace("/* 000004 80001004 24040003 */", "")
        )
        .is_empty());
        assert!(proposed(
            START,
            "",
            &ASM.replace("/* 000038", ".L80001038:\n/* 000038")
        )
        .is_empty());
        assert!(proposed(
            START,
            "",
            &ASM.replace("%hi(D_80002016)", "%hi(D_80002034)")
        )
        .is_empty());
        let clobber = ASM.replace(
            "/* 000038 80001038 3C018000 */ lui $at, %hi(D_80002016)",
            "addiu $a0, $zero, 9\n/* 000038 80001038 3C018000 */ lui $at, %hi(D_80002016)",
        );
        assert!(proposed(START, "", &clobber).is_empty());
    }
}
