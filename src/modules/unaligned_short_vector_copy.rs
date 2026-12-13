//! Recover a short vector whose two unaligned words were split into scalar stack locals.
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, group, re, re_m, Edit};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "unaligned_short_vector_copy";
const STACK: &str = r"sp[0-9A-F]+";
const TYPE: &str = "struct RepairShortVector";
const COMPONENTS: [&str; 3] = ["x", "y", "z"];

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn stack_offset(clean: &[char], m: &[Option<usize>], n: usize) -> Option<u32> {
    let name: String = group(clean, m, n).iter().collect();
    u32::from_str_radix(name.strip_prefix("sp")?, 16).ok()
}

fn candidate(source: &[char], name: &[char]) -> Option<Vec<char>> {
    let body = view(source, name)?;
    let clean = &body.clean;
    let ident = r"[A-Za-z_]\w*";
    let copy = re_m(&format!(
        r"^([ \t]*)({STACK}) = M2C_UNALIGNED32\(({STACK})\);\n[ \t]*({STACK}) = M2C_UNALIGNED32\(({STACK})\);"
    ));
    let copies = finditer(&copy, clean, body.opening, body.end);
    let first = copies.first()?;
    let (dest, input) = (
        stack_offset(clean, first, 2)?,
        stack_offset(clean, first, 3)?,
    );

    let staged_copy = re_m(&format!(
        r"^([ \t]*)({ident}) = M2C_UNALIGNED32\(({STACK})\);\n[ \t]*({STACK}) = ({ident});\n[ \t]*({STACK}) = M2C_UNALIGNED32\(({STACK})\);"
    ));
    let staged = finditer(&staged_copy, clean, body.opening, body.end);
    let projected = stack_offset(clean, staged.first()?, 3)?;
    if copies.len() != staged.len() {
        return None;
    }
    let mut edits: Vec<Edit> = Vec::new();
    for (before, after) in copies.iter().zip(&staged) {
        if before[1]? > after[0]?
            || stack_offset(clean, before, 2)? != dest
            || stack_offset(clean, before, 3)? != input
            || stack_offset(clean, before, 4)? != dest.checked_add(4)?
            || stack_offset(clean, before, 5)? != input.checked_add(4)?
            || stack_offset(clean, after, 3)? != projected
            || stack_offset(clean, after, 4)? != dest
            || group(clean, after, 2) != group(clean, after, 5)
            || stack_offset(clean, after, 6)? != dest.checked_add(4)?
            || stack_offset(clean, after, 7)? != projected.checked_add(4)?
        {
            return None;
        }
        let lead: String = group(clean, before, 1).iter().collect();
        edits.push((
            before[0]?,
            before[1]?,
            cs(&format!("{lead}repair_position = repair_input;")),
        ));
        let lead: String = group(clean, after, 1).iter().collect();
        let temp: String = group(clean, after, 2).iter().collect();
        edits.push((
            after[0]?,
            after[1]?,
            cs(&format!(
                "{lead}repair_position = repair_projected;\n{lead}{temp} = repair_position.x;"
            )),
        ));
    }
    if [input, dest, projected].iter().any(|lo| {
        [input, dest, projected]
            .iter()
            .filter(|hi| lo.abs_diff(**hi) < 8)
            .count()
            != 1
    }) || re(r"\brepair_(position|projected|input)\b")
        .search(clean, body.opening)
        .is_some()
    {
        return None;
    }
    let word_load = re_m(&format!(
        r"^([ \t]*)(sp{input:X}) = \*\(s32 \*\)\(\(({ident}) \* 6\) \+ ({ident})\);\n[ \t]*sp{:X} = M2C_FIELD\(([^;]+?), u16 \*, 2\);\n[ \t]*sp{:X} = M2C_FIELD\(([^;]+?), u16 \*, 4\);",
        input.checked_add(2)?,
        input.checked_add(4)?
    ));
    let loads = finditer(&word_load, clean, body.opening, body.end);
    if loads.len() != copies.len() {
        return None;
    }
    for (load, copy) in loads.iter().zip(&copies) {
        if load[1]? + 1 != copy[0]? {
            return None;
        }
        let lead: String = group(clean, load, 1).iter().collect();
        let index: String = group(clean, load, 3).iter().collect();
        let base: String = group(clean, load, 4).iter().collect();
        let mut replacement =
            format!("{lead}repair_input.x = *(u16 *)(({index} * 6) + (u8 *){base});");
        for (capture, member, offset) in [(5, "y", 2), (6, "z", 4)] {
            let addr: String = group(clean, load, capture).iter().collect();
            let (index, tail) = addr.rsplit_once(" + ")?;
            if tail.strip_suffix(')')? != base || !index.ends_with(" * 6)") {
                return None;
            }
            replacement.push_str(&format!("\n{lead}repair_input.{member} = M2C_FIELD({index} + (u8 *){base}), u16 *, {offset});"));
        }
        edits.push((load[0]?, load[1]?, cs(&replacement)));
    }
    let mut insertion = None;
    for (base, aggregate) in [
        (input, "repair_input"),
        (dest, "repair_position"),
        (projected, "repair_projected"),
    ] {
        for (i, member) in COMPONENTS.iter().enumerate() {
            let variable = format!("sp{:X}", base.checked_add(2 * i as u32)?);
            let kind = if base == input && i == 0 {
                "u16|s32"
            } else if base == input {
                "u16"
            } else {
                "s16|s32"
            };
            let declaration = re_m(&format!(r"^[ \t]*(?:{kind}) {variable};[ \t]*\n"));
            let hits = finditer(&declaration, clean, body.opening, body.end);
            let [declaration] = hits.as_slice() else {
                return None;
            };
            let start = declaration[0]?;
            insertion = Some(insertion.map_or(start, |at: usize| at.min(start)));
            edits.push((start, declaration[1]?, Vec::new()));
            let escaping = re(&format!(
                r"((?&)\s*\b{variable}\b|M2C_UNALIGNED32\s*\(\s*{variable}\b)"
            ));
            if finditer(&escaping, clean, body.opening, body.end)
                .iter()
                .any(|m| {
                    let at = m[0].unwrap();
                    edits.iter().all(|(s, e, _)| at < *s || at >= *e)
                })
            {
                return None;
            }
            for m in finditer(
                &re(&format!(r"\b{variable}\b")),
                clean,
                body.opening,
                body.end,
            ) {
                let at = m[0]?;
                if edits.iter().all(|(s, e, _)| at < *s || at >= *e) {
                    edits.push((at, m[1]?, cs(&format!("{aggregate}.{member}"))));
                }
            }
        }
    }
    let declarations = format!(
        "{TYPE} {{ s16 x, y, z, pad; }};\n{TYPE} repair_input, repair_position, repair_projected;\n"
    );
    let at = insertion?;
    edits.iter_mut().find(|(start, _, _)| *start == at)?.2 = cs(&declarations);
    Some(edit(source, &edits))
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    candidate(source, name)
        .into_iter()
        .map(|source| (cs(FAMILY), source))
        .collect()
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    if name != "unaligned_short_vector_copy.variants" {
        return None;
    }
    let choices = variants(&text(args[0]), &text(args[1]));
    Some(list(&choices, |(family, source)| {
        tuple(&[s(family), s(source)])
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = r"void f(s16 *data, int i) {
    s32 t;
    s32 sp20;
    u16 sp22;
    u16 sp24;
    s16 sp68;
    s32 sp6A;
    s16 sp6C;
    s16 sp70;
    s16 sp72;
    s16 sp74;
    sp20 = *(s32 *)((i * 6) + data);
    sp22 = M2C_FIELD((((i & 0xFFF) * 6) + data), u16 *, 2);
    sp24 = M2C_FIELD((((i & 0xFFF) * 6) + data), u16 *, 4);
    sp68 = M2C_UNALIGNED32(sp20);
    sp6C = M2C_UNALIGNED32(sp24);
    sp70 = sp68 + 1;
    sp72 = sp6A + 2;
    sp74 = sp6C + 3;
    t = M2C_UNALIGNED32(sp70);
    sp68 = t;
    sp6C = M2C_UNALIGNED32(sp74);
    use(t, sp6A, sp6C);
}
";

    #[test]
    fn restores_both_copies_and_element_reads() {
        let result: String = candidate(&cs(SOURCE), &cs("f")).unwrap().iter().collect();
        assert!(result.contains("repair_position = repair_input;"));
        assert!(result.contains("repair_input.x = *(u16 *)((i * 6) + (u8 *)data);"));
        assert!(result.contains("repair_position = repair_projected;"));
        assert!(result.contains("use(t, repair_position.y, repair_position.z);"));
        assert!(!result.contains("M2C_UNALIGNED32"));
    }

    #[test]
    fn declines_when_a_scalar_address_escapes() {
        let src = SOURCE.replace("use(t,", "use(&sp68,");
        assert!(candidate(&cs(&src), &cs("f")).is_none());
    }
}
