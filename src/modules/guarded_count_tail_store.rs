//! Move a byte-count copy before its do-loop guard and reuse the dead source for a later word store.
//! Both edits were needed to reproduce the SN GCC 2.7.2 -O1 allocation in a 61-instruction N64 function.
use super::arm_block_support::{indentation, statements};
use super::csource::{blank, sub};
use super::integer_repair_support::{edit, integer, view, IDENT};
use super::pattern_repairs::{group, re, span};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "guarded_count_tail_store";
const NUM: &str = r"(?:0[xX][0-9A-Fa-f]+|0|[1-9][0-9]*)";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header", "asm"],
    order: 186,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn target_constant(asm: &[char], global: &str) -> Option<i128> {
    let asm = sub(&re(r"/\*[^\n]*?\*/"), asm, &[]);
    let asm: String = asm.iter().collect();
    let rows = cs(&asm
        .lines()
        .map(|row| row.split_whitespace().collect::<Vec<_>>().join(" "))
        .collect::<Vec<_>>()
        .join("\n"));
    let guard = re(&format!(
        r"(?m)^lui (?P<r>\$[av]\d), *%hi\({global}\)\nlbu (?P=r), *%lo\({global}\)\((?P=r)\)\nbeqz (?P=r), *\S+\naddu \$\w+, *(?P=r), *\$zero$"
    ));
    let proof = guard.search(&rows, 0)?;
    let reg: String = group(&rows, &proof, 1).iter().collect();
    let reg = format!("\\{reg}");
    let store = re(&format!(
        r"(?m)^lui {reg}, *\((?P<word>{NUM}) >> 16\)\nori {reg}, *{reg}, *\((?P=word) & 0xFFFF\)\nsw {reg}, *(?:0|0[xX]0)\(\$\w+\)$"
    ));
    let mut sites = store.find_all(&rows[span(&proof, 0).1..]).into_iter();
    let hit = sites.next()?;
    if sites.next().is_some() {
        return None;
    }
    integer(group(&rows[span(&proof, 0).1..], &hit, 1))
}

fn occurrences(body: &[char], word: &str) -> usize {
    re(&format!(r"\b{word}\b")).find_all(body).len()
}

fn propose(source: &[char], name: &[char], header: &[char], asm: &[char]) -> Option<Vec<char>> {
    let part = view(source, name)?;
    let clean = &part.clean;
    let name: String = name.iter().collect();
    let entry = re(&format!(r"\b{IDENT}\s+{name}\s*\(\s*(?:void)?\s*\)\s*\Z"));
    if entry.search(&clean[..part.opening], 0).is_none()
        || re(r"\b(?:asm|__asm|__asm__)\b")
            .search(part.body(), 0)
            .is_some()
    {
        return None;
    }
    let top = statements(clean, (part.opening + 1) as isize, (part.end - 1) as isize)?;
    let declarations = re(&format!(r"\A{IDENT}(?:\s+{IDENT})?\s+\**{IDENT}\s*;\Z"));
    let initialized = re(&format!(
        r"\As32\s+(?P<count>{IDENT})\s*=\s*(?P<global>{IDENT})\s*;\Z"
    ));
    let (mut initialized_count, mut count_span, mut index_at) = (None, None, None);
    for (at, &(start, end)) in top.iter().enumerate() {
        let sentence = &clean[start..end];
        if let Some(hit) = initialized.match_at(sentence, 0) {
            if initialized_count.replace(hit).is_some() {
                return None;
            }
            count_span = Some((start, end));
        } else if declarations.match_at(sentence, 0).is_none() {
            index_at = Some(at);
            break;
        }
    }
    let ((count_start, count_end), hit) = (count_span?, initialized_count?);
    let index_at = index_at?;
    let count_stmt = &clean[count_start..count_end];
    let count: String = group(count_stmt, &hit, 1).iter().collect();
    let global: String = group(count_stmt, &hit, 2).iter().collect();
    let (index_start, index_end) = top[index_at];
    let index = re(&format!(r"\A({IDENT})\s*=\s*0\s*;\Z"));
    let index_stmt = &clean[index_start..index_end];
    let idx: String = group(index_stmt, &index.match_at(index_stmt, 0)?, 1)
        .iter()
        .collect();
    let declarations_before = &clean[part.opening + 1..index_start];
    let local_idx = re(&format!(r"\b(?:s8|u8|s16|u16|s32|u32)\s+{idx}\s*;"));
    if idx == count
        || global == count
        || global == idx
        || local_idx.search(declarations_before, 0).is_none()
        || occurrences(declarations_before, &global) != 1
        || occurrences(part.body(), &count) != 3
    {
        return None;
    }
    let external = re(&format!(r"\bextern\s+u8\s+{global}\s*;"));
    let external_context: Vec<char> = blank(header)
        .into_iter()
        .chain(['\n'])
        .chain(clean[..part.opening].iter().copied())
        .collect();
    let names = format!(r"(?:{global}|{count}|{idx})");
    let macro_def = re(&format!(r"(?m)^[ \t]*#[ \t]*define\b[^\n]*\b{names}\b"));
    if external.search(&external_context, 0).is_none()
        || macro_def.search(&external_context, 0).is_some()
    {
        return None;
    }

    let &(guard_start, guard_end) = top.get(index_at + 1)?;
    let guard = &clean[guard_start..guard_end];
    let opening = re(&format!(
        r"\Aif\s*\(\s*{idx}\s*<\s*{count}\s*\)\s*\{{\s*(?P<copy>s32\s+(?P<limit>{IDENT})\s*=\s*{count}\s*;\s*)do\s*\{{"
    ));
    let hit = opening.match_at(guard, 0)?;
    let limit: String = group(guard, &hit, 2).iter().collect();
    let closing = re(&format!(
        r"\}}\s*while\s*\(\s*{IDENT}\s*<\s*(?P<limit>{limit})\s*\)\s*;\s*\}}\Z"
    ));
    let end = closing.search(guard, 0)?;
    if occurrences(part.body(), &limit) != 2
        || re(&format!(r"(?m)^[ \t]*#[ \t]*define\b[^\n]*\b{limit}\b"))
            .search(&external_context, 0)
            .is_some()
    {
        return None;
    }

    let wanted = target_constant(asm, &global)?;
    let store = re(&format!(
        r"\AM2C_FIELD\(\s*{IDENT}\s*,\s*s32\s*\*\s*,\s*0\s*\)\s*=\s*(?P<word>{NUM})\s*;\Z"
    ));
    let mut stores = top[index_at + 2..].iter().filter_map(|&(start, end)| {
        let text = &clean[start..end];
        let hit = store.match_at(text, 0)?;
        let value = group(text, &hit, 1);
        (integer(value) == Some(wanted)).then(|| (start, span(&hit, 1), value))
    });
    let (store_start, (word_start, word_end), value) = stores.next()?;
    if stores.next().is_some() {
        return None;
    }
    let value: String = value.iter().collect();
    let count_indent: String = indentation(clean, (count_start) as isize)?.iter().collect();
    let guard_indent: String = indentation(clean, (guard_start) as isize)?.iter().collect();
    let store_indent: String = indentation(clean, (store_start) as isize)?.iter().collect();
    let (copy_start, copy_end) = span(&hit, 1);
    let (bound_start, bound_end) = span(&end, 1);
    let do_indent: String = indentation(clean, (guard_start + copy_start) as isize)?
        .iter()
        .collect();
    Some(edit(source, &[
        (count_start, count_end, cs(&format!("s32 {count};\n{count_indent}s32 {limit};"))),
        (guard_start, guard_start + copy_start, cs(&format!(
            "{count} = {global};\n{guard_indent}{limit} = {count};\n{guard_indent}if ({count} != 0) {{\n{do_indent}"
        ))),
        (guard_start + copy_start, guard_start + copy_end, vec![]),
        (guard_start + bound_start, guard_start + bound_end, cs(&format!("(s32){limit}"))),
        (store_start, store_start, cs(&format!("{count} = (s32)({value});\n{store_indent}"))),
        (store_start + word_start, store_start + word_end, cs(&count)),
    ]))
}

pub fn variants(
    source: &[char],
    name: &[char],
    header: &[char],
    asm: &[char],
) -> Vec<(Vec<char>, Vec<char>)> {
    propose(source, name, header, asm)
        .into_iter()
        .map(|child| (cs(FAMILY), child))
        .collect()
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    let [source, name_arg, header, asm] = args else {
        return None;
    };
    (name == "guarded_count_tail_store.variants").then(|| {
        list(
            &variants(&text(source), &text(name_arg), &text(header), &text(asm)),
            |(family, body)| tuple(&[s(family), s(body)]),
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "extern u8 g_count;
void emit(void) {
    s8 step;
    s32 count = g_count;
    s8 next;
    void *out;
    step = 0;
    if (step < count) {
        s32 limit = count;
        do {
            write_step(step);
            next = step + 1;
            step = next;
        } while (next < limit);
    }
    out = cursor;
    M2C_FIELD(out, s32 *, 0) = 0xAA000001;
    M2C_FIELD(out, s32 *, 0) = 0xBB000002;
}";
    const ASM: &str = "
lui $v0, %hi(g_count)
lbu $v0, %lo(g_count)($v0)
beqz $v0, skip
addu $a3, $v0, $zero
skip:
lui $v0, (0xBB000002 >> 16)
ori $v0, $v0, (0xBB000002 & 0xFFFF)
sw $v0, 0($v1)";

    #[test]
    fn keeps_the_copy_and_measured_late_reuse_together() {
        let output = variants(&cs(SRC), &cs("emit"), &[], &cs(ASM));
        assert_eq!(output.len(), 1);
        let body: String = output[0].1.iter().collect();
        assert!(body.contains("step = 0;\n    count = g_count;\n    limit = count;\n    if (count != 0) {\n        do {"));
        assert!(body.contains(
            "= 0xAA000001;\n    count = (s32)(0xBB000002);\n    M2C_FIELD(out, s32 *, 0) = count;"
        ));
    }

    #[test]
    fn declines_signed_counts_and_counts_used_after_the_loop() {
        for src in [
            SRC.replace("extern u8", "extern s8"),
            SRC.replace("out = cursor;", "out = cursor;\n    log_count(count);"),
            SRC.replace("write_step(step);", "limit++;"),
        ] {
            assert!(variants(&cs(&src), &cs("emit"), &[], &cs(ASM)).is_empty());
        }
    }

    #[test]
    fn declines_an_unproven_store_register() {
        assert!(variants(
            &cs(SRC),
            &cs("emit"),
            &[],
            &cs(&ASM.replace("sw $v0", "sw $v1"))
        )
        .is_empty());
    }
}
