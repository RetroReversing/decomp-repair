//! Stage the native refill count and reuse a neighboring draw's bounded red carrier.
use super::c_scan::enclosing_block;
use super::case_temporary_repairs::switches;
use super::compiler_phase_repairs::fresh;
use super::csource::blank;
use super::integer_abi::scalar;
use super::integer_repair_support::{
    address_taken, edit, macro_argument_mentions, view, View, IDENT,
};
use super::loaded_byte_repairs::declarators;
use super::narrow_projected_base_shade::independent_arms;
use super::paired_case_shade_lifetimes::arms;
use super::pattern_repairs::{close, contains, finditer, group, re, re_m, span, Edit};
use super::reuse_disjoint_color_scalar::{initialized_region, jumps_stay_in_arm, Scope};
use super::target_call_arity_repairs::instructions;
use super::{cs, RustRepairMeta};
use std::collections::BTreeSet;

type Text = Vec<char>;
const FAMILY: &str = "stage_refill_and_reuse_triangle_red";
const NAMED_REFILL: &str = "reuse_named_refill_count_for_reserve";
const SCOPED_REFILL: &str = "scope_staged_refill_count_to_branch";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY, NAMED_REFILL, SCOPED_REFILL],
    needs: &["source", "name", "header", "asm", "flags"],
    order: 132,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn spelling(chars: &[char]) -> String {
    chars.iter().collect()
}

fn word(chars: &[char]) -> crate::pyre::Regex {
    re(&format!(r"\b{}\b", spelling(chars)))
}

fn target_reuses_refill_register(asm: &[char], global: &str) -> bool {
    re_m(&format!(
        concat!(
            r"^addiu (\$\w+),\$zero,0x10\n",
            r"lui (\$\w+),%hi\({global}\)\n",
            r"lw \2,%lo\({global}\)\(\2\)\n",
            r"(?:[^\n]+\n){{1,8}}",
            r"sw \1,[^\n]+\n",
            r"addiu \1,\2,-0x88\n",
            r"lui (\$\w+),%hi\({global}\)\n",
            r"sw \1,%lo\({global}\)\(\3\)(?:\n|$)"
        ),
        global = global,
    ))
    .search(asm, 0)
    .is_some()
}

fn root_binding(part: &View, ty: &str, name: &[char]) -> Option<usize> {
    let spelling = spelling(name);
    let rx = re_m(&format!(r"^[ \t]*{ty}({spelling});$"));
    let clean = &part.clean;
    let bindings = finditer(&rx, clean, part.opening + 1, part.end);
    let [binding] = &bindings[..] else {
        return None;
    };
    let at = span(binding, 1).0;
    (enclosing_block(clean, at as isize, part.opening as isize) == Some(part.opening as isize)
        && declarators(part.body(), name) == [at - part.opening - 1])
    .then_some(at)
}

fn plain_refill_bindings(
    part: &View,
    context: &[char],
    asm: &[char],
    at: usize,
    names: [&str; 4],
    clean_local: &impl Fn(&[char]) -> bool,
) -> bool {
    let [kind, buckets, cursor, global] = names;
    clean_local(&cs(cursor))
        && clean_local(&cs(global))
        && [&global, &buckets].iter().all(|name| {
            let name = cs(name);
            declarators(context, &name).len() == 1 && declarators(part.body(), &name).is_empty()
        })
        && root_binding(part, r"void[ \t]*\*[ \t]*", &cs(cursor)).is_some_and(|pos| pos < at)
        && re_m(&format!(r"\bextern[ \t]+void[ \t]*\*[ \t]*{global}[ \t]*;"))
            .search(context, 0)
            .is_some()
        && re(&format!(
            r"\btypedef\s+struct\s*\{{\s*void\s*\*\s*packet;\s*s32\s+remaining;\s*\}}\s*{kind}\s*;"
        ))
        .search(context, 0)
        .is_some()
        && re(&format!(r"\bextern\s+{kind}\s+{buckets}\s*\[\s*\]\s*;"))
            .search(context, 0)
            .is_some()
        && target_reuses_refill_register(asm, global)
}

fn refill_edits(
    part: &View,
    context: &[char],
    arm: Scope,
    asm: &[char],
    temporary: &str,
    clean_local: &impl Fn(&[char]) -> bool,
) -> Option<(Edit, usize)> {
    let repair = re_m(&format!(
        concat!(
            r"^([ \t]*)if \((\(\(({id}) \*\)\(\(u8 \*\)({id}) \+ {id}\)\))->remaining < 2\) \{{\n",
            r"([ \t]*)u32 ({id});\n",
            r"\5({id}) = ({id});\n",
            r"\5\2->remaining = 0x10;\n",
            r"\5\8 = \7 - 0x88;\n",
            r"\5if \(\2->packet != 0\) \{{\n"
        ),
        id = IDENT,
    ));
    let clean = &part.clean;
    let found = finditer(&repair, clean, arm.0, arm.1);
    let [found] = &found[..] else {
        return None;
    };
    let target = |n| spelling(group(clean, found, n));
    let (bucket, kind, buckets, indent, cmd, cursor, global) = (
        target(2),
        target(3),
        target(4),
        target(5),
        target(6),
        target(7),
        target(8),
    );
    let (lo, hi) = span(found, 0);
    if !clean_local(&cs(&cmd))
        || !plain_refill_bindings(
            part,
            context,
            asm,
            lo,
            [&kind, &buckets, &cursor, &global],
            clean_local,
        )
    {
        return None;
    }
    let setup = format!(
        "{guard}if ({bucket}->remaining < 2) {{\n\
        {indent}u32 {cmd};\n\
        {indent}u32 {temporary} = 0x10;\n\
        {indent}{cursor} = {global};\n\
        {indent}{bucket}->remaining = {temporary};\n\
        {indent}{temporary} = (u32)({cursor} - 0x88);\n\
        {indent}{global} = (void *) {temporary};\n\
        {indent}if ({bucket}->packet != 0) {{\n",
        guard = target(1),
    );
    Some(((lo, hi, cs(&setup)), lo))
}

fn named_refill_edits(
    part: &View,
    context: &[char],
    arm: Scope,
    asm: &[char],
    scoped: bool,
    clean_local: &impl Fn(&[char]) -> bool,
) -> Option<[Edit; 2]> {
    let ty = if scoped { "u32" } else { "s32" };
    let assignments = if scoped {
        r"(\6(\2) = \(u32\)\(\7 - 0x88\);\n\6\8 = \(void \*\) (\2);)\n"
    } else {
        r"(\6\8 = \7 - 0x88;)\n"
    };
    let pattern = re_m(&format!(
        concat!(
            r"^[ \t]*({ty}) ({id}) = 0x10;\n",
            r"[ \t]*if \((\(\(({id}) \*\)\(\(u8 \*\)({id}) \+ {id}\)\))->remaining < 2\) \{{\n",
            r"([ \t]*)({id}) = ({id});\n",
            r"\6\3->remaining = (\2);\n",
            r"{assignments}",
            r"\6if \(\3->packet != 0\) \{{\n"
        ),
        ty = ty,
        id = IDENT,
        assignments = assignments,
    ));
    let clean = &part.clean;
    let matches = finditer(&pattern, clean, arm.0, arm.1);
    let [hit] = &matches[..] else { return None };
    let count = group(clean, hit, 2);
    let (lo, hi) = span(hit, 0);
    let scope = enclosing_block(clean, lo as isize, arm.0 as isize)? as usize;
    let end = close(clean, scope, '{', '}')?;
    let name = |index| spelling(group(clean, hit, index));
    let (kind, buckets, indent, cursor, global) = (name(4), name(5), name(6), name(7), name(8));
    let references = if scoped {
        &[2, 9, 11, 12][..]
    } else {
        &[2, 9][..]
    };
    if hi >= end
        || end > arm.1
        || !clean_local(count)
        || !finditer(&word(count), clean, scope, end)
            .iter()
            .map(|m| span(m, 0))
            .eq(references.iter().map(|&n| span(hit, n)))
        || !plain_refill_bindings(
            part,
            context,
            asm,
            lo,
            [&kind, &buckets, &cursor, &global],
            clean_local,
        )
    {
        return None;
    }
    let count = spelling(count);
    let (type_lo, type_hi) = span(hit, 1);
    if scoped {
        // The initializer is constant, and every reference is inside the
        // taken refill arm. Keep the same value and move its declaration.
        let old_end = lo + clean[lo..hi].iter().position(|&c| c == '\n')? + 1;
        let new_at = span(hit, 6).0;
        let setup = cs(&format!("{indent}u32 {count} = 0x10;\n"));
        return Some([(lo, old_end, vec![]), (new_at, new_at, setup)]);
    }
    let updated =
        format!("{indent}{count} = (u32)({cursor} - 0x88);\n{indent}{global} = (void *) {count};");
    let (update_lo, update_hi) = span(hit, 10);
    Some([
        (type_lo, type_hi, cs("u32")),
        (update_lo, update_hi, cs(&updated)),
    ])
}

fn red_edits(
    part: &View,
    ranges: &[(usize, usize)],
    previous: Scope,
    triangle: Scope,
    refill: usize,
    clean_local: &impl Fn(&[char]) -> bool,
) -> Option<Vec<Edit>> {
    let clean = &part.clean;
    let red = re_m(&format!(
        r"^[ \t]*({IDENT}) = \(u16\) \(\(u32\) \({IDENT} & 0xF800\) >> 8\);$"
    ));
    let captures = finditer(&red, clean, triangle.0, triangle.1);
    let first = captures.first()?;
    let shade = group(clean, first, 1);
    let shade_word = word(shade);
    let shade_text = spelling(shade);
    let binding_pattern = re_m(&format!(r"^[ \t]*u16 ({shade_text});\n"));
    let bindings = finditer(&binding_pattern, clean, triangle.0, span(first, 0).0);
    let [binding] = &bindings[..] else {
        return None;
    };
    let (declare, declared_end) = span(binding, 0);
    if clean.get(triangle.0) != Some(&'{')
        || !clean[triangle.0 + 1..declare]
            .iter()
            .all(|c| c.is_whitespace())
        || !clean_local(shade)
    {
        return None;
    }
    let pack = re_m(&format!(
        r"^[ \t]*s32 {IDENT} = \(\(s32\) \(({shade_text}) << 0x10\) >> 8\);$"
    ));
    let reads = finditer(&pack, clean, span(first, 0).1, triangle.1);
    let [read] = &reads[..] else { return None };
    let write = span(first, 1);
    let consume = span(read, 1);
    if !finditer(&shade_word, clean, triangle.0, triangle.1)
        .iter()
        .map(|m| span(m, 0))
        .eq([span(binding, 1), write, consume])
        || !close(clean, triangle.0, '{', '}').is_some_and(|end| consume.1 < end)
    {
        return None;
    }

    // The last bounded red decode before the refill belongs to the last quad
    // vertex. Its function-scope carrier can be reused after this arm exits.
    let earlier = finditer(&red, clean, previous.0, refill);
    let donor = earlier.last()?;
    let shared = group(clean, donor, 1);
    let shared_name = spelling(shared);
    let shared_word = word(shared);
    let declarations = re(&format!(
        r"\b{IDENT}(?:[ \t]+|\s*\*+\s*)(?:\([ \t*]*)*{shared_name}\b[ \t]*(?=[,;=)\[])"
    ));
    let assigned = root_binding(part, r"u16[ \t]+", shared)?;
    if shared_word
        .search(&clean[triangle.0..triangle.1], 0)
        .is_some()
        || !clean_local(shared)
        || !independent_arms(part, ranges, shared, assigned, &shared_word, &declarations)
    {
        return None;
    }
    let publish = re_m(&format!(
        r"^[ \t]*s32 {IDENT} = \(\(s32\) \({shared_name} << 0x10\) >> 8\);$"
    ));
    if finditer(&publish, clean, refill, previous.1).is_empty() {
        return None;
    }
    let region = initialized_region(clean, triangle, write.0, consume.0)?;
    let scopes: Vec<_> = ranges
        .iter()
        .map(|&(lo, hi)| (lo, hi, triangle.2))
        .collect();
    let used = BTreeSet::from([previous]);
    if !jumps_stay_in_arm(
        clean,
        part.opening,
        part.end,
        &scopes,
        &used,
        triangle,
        &[region],
    ) {
        return None;
    }
    Some(vec![
        (declare, declared_end, vec![]),
        (write.0, write.1, shared.to_vec()),
        (consume.0, consume.1, shared.to_vec()),
    ])
}

pub fn variants(
    source: &[char],
    name: &[char],
    header: &[char],
    asm: &[char],
    flags: &[Text],
) -> Vec<(Text, Text)> {
    if !contains(source, "->remaining < 2") || !contains(asm, "-0x88") {
        return vec![];
    }
    let has = |flag: &str| flags.iter().any(|x| *x == cs(flag));
    if !(has("-mgp32") || has("-mabi=32") || has("-mabi=o32") || has("-mips3") && has("-mgas"))
        || flags.iter().any(|f| {
            super::wave25a_util::bad_flag(f)
                || ["-m64", "-mlong64", "-mint64", "-mips64"]
                    .iter()
                    .any(|p| f.starts_with(&cs(p)))
        })
    {
        return vec![];
    }
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let context = [blank(header), cs("\n"), clean[..part.opening].to_vec()].concat();
    if scalar(&cs("u32"), &context, Some(&cs("mips")), &[]) != Some((32, false))
        || scalar(&cs("u16"), &context, Some(&cs("mips")), &[]) != Some((16, false))
        || scalar(&cs("s32"), &context, Some(&cs("mips")), &[]) != Some((32, true))
        || re_m(r"##|^[ \t]*#[ \t]*(?:include|undef)\b|\btypedef\b[^;{}]*\bvolatile\b[^;{}]*\b(?:u8|u16|s32|u32)\s*;")
            .search(&context, 0)
            .is_some()
        || re_m(r"^[ \t]*#|\b(?:asm|__asm__|typedef)\b")
            .search(part.body(), 0)
            .is_some()
    {
        return vec![];
    }
    let macro_names = re_m(&format!(r"^[ \t]*#[ \t]*define[ \t]+({IDENT})\b"));
    let names: BTreeSet<_> = finditer(&macro_names, &context, 0, context.len())
        .iter()
        .map(|m| group(&context, m, 1).to_vec())
        .collect();
    if ["u32", "u16", "s32", "u8", "void", "remaining", "packet"]
        .iter()
        .any(|name| names.contains(&cs(name)))
    {
        return vec![];
    }
    let clean_local = |value: &[char]| {
        !names.contains(value)
            && !address_taken(part.body(), value)
            && !macro_argument_mentions(&context, part.body(), &word(value))
    };
    let ops = instructions(asm)
        .into_iter()
        .map(|(opcode, operands)| {
            let operands: String = operands
                .into_iter()
                .take_while(|c| *c != '/')
                .filter(|c| !c.is_whitespace())
                .collect();
            format!("{opcode} {operands}")
        })
        .collect::<Vec<_>>()
        .join("\n")
        .chars()
        .collect::<Text>();
    let temporary = fresh(source, header, "reserveValue");
    let mut result = Vec::new();
    let mut named = Vec::new();
    for (switch, end) in switches(clean, part.opening, part.end) {
        let Some(ranges) = arms(clean, switch, end) else {
            continue;
        };
        for &(lo, hi) in &ranges {
            if named.len() == 12 {
                break;
            }
            for (scoped, family) in [(false, NAMED_REFILL), (true, SCOPED_REFILL)] {
                if let Some(edits) = named_refill_edits(
                    &part,
                    &context,
                    (lo, hi, switch),
                    &ops,
                    scoped,
                    &clean_local,
                ) {
                    named.push((cs(family), edit(source, &edits)));
                }
            }
        }
        for pair in ranges.windows(2) {
            let prior = (pair[0].0, pair[0].1, switch);
            let next = (pair[1].0, pair[1].1, switch);
            let Some((refill, start)) =
                refill_edits(&part, &context, prior, &ops, &temporary, &clean_local)
            else {
                continue;
            };
            let Some(mut edits) = red_edits(&part, &ranges, prior, next, start, &clean_local)
            else {
                continue;
            };
            edits.push(refill);
            result.push((cs(FAMILY), edit(source, &edits)));
            if result.len() == 8 {
                result.extend(named);
                return result;
            }
        }
    }
    result.extend(named);
    result
}

pub fn dispatch(method: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{items, list, s, text, tuple};
    if method != "stage_refill_and_reuse_triangle_red.variants" {
        return None;
    }
    let [source, name, header, asm, flags] = args else {
        return None;
    };
    Some(list(
        &variants(
            &text(source),
            &text(name),
            &text(header),
            &text(asm),
            &items(flags).into_iter().map(text).collect::<Vec<_>>(),
        ),
        |(family, code)| tuple(&[s(family), s(code)]),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEADER: &str = "typedef unsigned int u32; typedef int s32; typedef unsigned short u16; typedef unsigned char u8;";
    const SOURCE: &str = r#"typedef struct { void *packet; s32 remaining; } Bucket;
extern Bucket buckets[];
extern void *reserveEnd;
void draw(s32 mode, s32 offset, u16 color) {
u16 quadRed;
void *cursor;
switch (mode) {
case 0:
{
quadRed = (u16) ((u32) (color & 0xF800) >> 8);
if (((Bucket *)((u8 *)buckets + offset))->remaining < 2) {
u32 control;
cursor = reserveEnd;
((Bucket *)((u8 *)buckets + offset))->remaining = 0x10;
reserveEnd = cursor - 0x88;
if (((Bucket *)((u8 *)buckets + offset))->packet != 0) {
control = 0x06010000;
send(control);
}
}
{
s32 quadColor = ((s32) (quadRed << 0x10) >> 8);
send(quadColor);
}
}
break;
case 1:
{
u16 triangleRed;
triangleRed = (u16) ((u32) (color & 0xF800) >> 8);
{
s32 triangleColor = ((s32) (triangleRed << 0x10) >> 8);
send(triangleColor);
}
}
break;
}
}
"#;

    const ASM: &str = r#"/* address */ addiu $v1, $zero, 0x10
lui $a2, %hi(reserveEnd)
lw $a2, %lo(reserveEnd)($a2)
addu $at, $at, $a0
sw $v1, 4($at)
addiu $v1, $a2, -0x88
lui $at, %hi(reserveEnd)
sw $v1, %lo(reserveEnd)($at)
"#;

    fn propose(source: &str, asm: &str, flags: &[&str]) -> Vec<(Text, Text)> {
        variants(
            &cs(source),
            &cs("draw"),
            &cs(HEADER),
            &cs(asm),
            &flags.iter().map(|flag| cs(flag)).collect::<Vec<_>>(),
        )
    }

    #[test]
    fn stages_the_refill_and_rebinds_the_first_triangle_red() {
        let got = propose(SOURCE, ASM, &["-mips3", "-mgas"]);
        assert_eq!(got.len(), 1);
        let child: String = got[0].1.iter().collect();
        assert!(child.contains("u32 reserveValue = 0x10;\ncursor = reserveEnd;"));
        assert!(child
            .contains("reserveValue = (u32)(cursor - 0x88);\nreserveEnd = (void *) reserveValue;"));
        assert!(child.contains("case 1:\n{\nquadRed = (u16) ((u32) (color & 0xF800) >> 8);"));
        assert!(child.contains("s32 triangleColor = ((s32) (quadRed << 0x10) >> 8);"));
    }

    #[test]
    fn rejects_wide_abi_or_a_different_target_reserve_register() {
        assert!(propose(SOURCE, ASM, &["-mips3", "-mgas", "-mabi=64"]).is_empty());
        let bad = ASM.replace("addiu $v1, $a2, -0x88", "addiu $v0, $a2, -0x88");
        assert!(propose(SOURCE, &bad, &["-mips3", "-mgas"]).is_empty());
    }

    #[test]
    fn rejects_a_live_out_red_or_a_shadow_with_additional_reads() {
        for bad in [
            SOURCE.replace("\n}\n}\n", "\n}\nsend(quadRed);\n}\n"),
            SOURCE.replace(
                "send(triangleColor);",
                "send(triangleColor);\nsend(triangleRed);",
            ),
        ] {
            assert!(propose(&bad, ASM, &["-mips3", "-mgas"]).is_empty());
        }
    }

    fn named_count_fixture() -> String {
        SOURCE
            .replace(
                "if (((Bucket *)((u8 *)buckets + offset))->remaining < 2) {",
                "{\ns32 availableSlots = 0x10;\nif (((Bucket *)((u8 *)buckets + offset))->remaining < 2) {",
            )
            .replace("->remaining = 0x10;", "->remaining = availableSlots;")
            .replace("}\n{\ns32 quadColor", "}\n}\n{\ns32 quadColor")
            .replace("u32 control;\n", "")
            .replace("control = 0x06010000;\nsend(control);", "send(0x06010000);")
    }

    #[test]
    fn reuses_an_existing_named_count_as_the_updated_reserve_address() {
        let original = named_count_fixture();
        let got = propose(&original, ASM, &["-mips3", "-mgas"]);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].0, cs(NAMED_REFILL));
        let changed: String = got[0].1.iter().collect();
        assert!(changed.contains("u32 availableSlots = 0x10;"));
        assert!(changed.contains(
            "availableSlots = (u32)(cursor - 0x88);\nreserveEnd = (void *) availableSlots;"
        ));
        assert!(changed.contains("u16 triangleRed;"));
    }

    #[test]
    fn keeps_a_named_count_that_is_read_after_refilling() {
        let source = named_count_fixture().replace(
            "}\n}\n{\ns32 quadColor",
            "}\nsend(availableSlots);\n}\n{\ns32 quadColor",
        );
        assert!(propose(&source, ASM, &["-mips3", "-mgas"]).is_empty());
    }

    #[test]
    fn moves_an_already_staged_count_into_its_only_branch() {
        let original = named_count_fixture();
        let staged = propose(&original, ASM, &["-mips3", "-mgas"]);
        let staged: String = staged[0].1.iter().collect();
        let scoped = propose(&staged, ASM, &["-mips3", "-mgas"]);
        assert_eq!(scoped.len(), 1);
        assert_eq!(scoped[0].0, cs(SCOPED_REFILL));
        let child: String = scoped[0].1.iter().collect();
        let guard = "if (((Bucket *)((u8 *)buckets + offset))->remaining < 2) {";
        assert!(child.contains(&format!(
            "{guard}\nu32 availableSlots = 0x10;\ncursor = reserveEnd;"
        )));
        assert_eq!(child.matches("u32 availableSlots = 0x10;").count(), 1);
        let escaped = staged.replace(
            "}\n}\n{\ns32 quadColor",
            "}\nsend(availableSlots);\n}\n{\ns32 quadColor",
        );
        assert!(propose(&escaped, ASM, &["-mips3", "-mgas"]).is_empty());
    }
}
