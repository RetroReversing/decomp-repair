//! Match measured control flow and halfword stores around fixed-point clamps.
use super::csource::blank;
use super::integer_repair_support::{edit, integer, view, IDENT};
use super::pattern_repairs::{close, contains, finditer, group, re, re_m, span, Edit};
use super::wave6m_util::decode_rows;
use super::{cs, RustRepairMeta};

const FAMILY: &str = "fold_measured_byte_clamp";
type Text = Vec<char>;
type Row = (Text, Text, Text);

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "rows", "header"],
    order: 118,
    lanes: &["local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn text(c: &[char]) -> String {
    c.iter().collect()
}

fn operands(insn: &str) -> Vec<&str> {
    insn.split(|c: char| c == ',' || c.is_ascii_whitespace())
        .filter(|word| !word.is_empty())
        .collect()
}

struct ClampBranch {
    kind: String,
    stores_before_test: bool,
    stores_before_signed_test: bool,
}

fn stack_halfword_before_test(
    ops: &[String],
    at: usize,
    begin: usize,
    value: &str,
) -> (bool, bool) {
    let is_store = |at: usize, value: &str| {
        matches!(
            operands(&ops[at]).as_slice(),
            ["sh", stored, destination] if *stored == value && destination.ends_with("($sp)")
        )
    };
    if at <= begin {
        return (false, false);
    }
    if is_store(at - 1, value) {
        return (true, false);
    }
    if at < begin + 3 {
        return (false, false);
    }
    let narrow_left = operands(&ops[at - 2]);
    let narrow_right = operands(&ops[at - 1]);
    let ["sll", intermediate, stored, "0x10" | "16"] = narrow_left.as_slice() else {
        return (false, false);
    };
    let ["sra", narrowed, shifted, "0x10" | "16"] = narrow_right.as_slice() else {
        return (false, false);
    };
    let staged = narrowed == &value && intermediate == shifted && is_store(at - 3, stored);
    (staged, staged)
}

fn clamp_branches(rows: &[Row], side: usize) -> Vec<Vec<ClampBranch>> {
    let ops: Vec<_> = rows
        .iter()
        .map(|row| if side == 1 { &row.1 } else { &row.2 })
        .filter(|row| !row.is_empty())
        .map(|row| text(row))
        .collect();
    let mut groups = Vec::new();
    for (position, insn) in ops.iter().enumerate() {
        let args = operands(insn);
        let ["addiu", limit, "$zero", "0x1000" | "4096"] = args.as_slice() else {
            continue;
        };
        let exit = ops
            .iter()
            .enumerate()
            .skip(position + 1)
            .take(3)
            .find_map(|(branch, test)| {
                let args = operands(test);
                let ["beq", lhs, rhs, target] = args.as_slice() else {
                    return None;
                };
                if lhs != limit && rhs != limit {
                    return None;
                }
                let end: usize = integer(&cs(target))?.try_into().ok()?;
                let end = end.checked_div(4)?;
                (end < ops.len() && end > branch + 10 && end <= branch + 256)
                    .then_some((branch + 1, end))
            });
        let Some((begin, end)) = exit else {
            continue;
        };
        let mut group = Vec::new();
        for at in begin..end {
            let args = operands(&ops[at]);
            let ["slti", test, value, "0x100" | "256"] = args.as_slice() else {
                continue;
            };
            let branch = ops[at + 1..end].iter().take(3).find_map(|insn| {
                let args = operands(insn);
                match args.as_slice() {
                    [kind @ ("bnez" | "beqz" | "bnel" | "beql"), lhs, ..] if lhs == test => {
                        Some(kind.to_string())
                    }
                    _ => None,
                }
            });
            let (stores_before_test, stores_before_signed_test) =
                stack_halfword_before_test(&ops, at, begin, value);
            group.push(ClampBranch {
                kind: branch.unwrap_or_default(),
                stores_before_test,
                stores_before_signed_test,
            });
        }
        if group.len() >= 2 {
            groups.push(group);
        }
    }
    groups
}

fn plain_local(clean: &[char], header: &[char], open: usize, end: usize, name: &str) -> bool {
    let decl = re_m(&format!(r"^[ \t]*(?:s16|s32|u16|u32)[ \t]+{name}[ \t]*;"));
    let found = finditer(&decl, clean, open + 1, end);
    let [found] = found.as_slice() else {
        return false;
    };
    let at = span(found, 0).0;
    let body = &clean[open + 1..end];
    let address = re(&format!(r"(?<!&)&(?!&)\s*(?:\(\s*)*{name}\b"));
    let macro_ = re_m(&format!(r"^[ \t]*#[ \t]*define[^\n]*\b{name}\b"));
    crate::scan::brace_balance(clean, open as isize, at as isize) == Some(1)
        && address.search(body, 0).is_none()
        && macro_.search(clean, 0).is_none()
        && macro_.search(header, 0).is_none()
        && super::loaded_byte_repairs::declarators(body, &cs(name)).len() == 1
        && !super::loaded_byte_repairs::complex_declarator(body, &cs(name))
}

pub fn variants(
    source: &[char],
    name: &[char],
    rows: &[Row],
    header: &[char],
) -> Vec<(Text, Text)> {
    if rows.is_empty() || !contains(source, "4096") {
        return Vec::new();
    }
    let original = clamp_branches(rows, 1);
    let compiled = clamp_branches(rows, 2);
    if original.is_empty() || original.len() != compiled.len() {
        return Vec::new();
    }
    let Some(part) = view(source, name) else {
        return Vec::new();
    };
    let clean = &part.clean;
    let header = blank(header);
    let gate = re_m(&format!(
        r"^[ \t]*if[ \t]*\([ \t]*{IDENT}[ \t]*!=[ \t]*(?:0x1000|4096)[ \t]*\)[ \t]*\{{"
    ));
    let clamp = re_m(&format!(
        concat!(
            r"(?x)^[ \t]*({i})[ \t]*=[ \t]*[^;\n]+/[ \t]*4096[ \t]*;[ \t]*\r?\n",
            r"([ \t]*)({i})[ \t]*=[ \t]*(\((?:u16|s16|s32|u32)\)[ \t]*\1)[ \t]*;\s*",
            r"if[ \t]*\([ \t]*((?:\(s16\)[ \t]*)?\1)[ \t]*>=[ \t]*(0x100|256)[ \t]*\)[ \t]*",
            r"\{{\s*\3[ \t]*=[ \t]*(0xFF|0xff|255)[ \t]*;\s*\}}"
        ),
        i = IDENT,
    ));
    let ternary = re_m(&format!(
        concat!(
            r"(?x)^[ \t]*({i})[ \t]*=[ \t]*[^;\n]+/[ \t]*4096[ \t]*;[ \t]*\r?\n",
            r"([ \t]*)({i})[ \t]*=[ \t]*\([ \t]*((?:\(s16\)[ \t]*)?\1)[ \t]*>=[ \t]*(0x100|256)[ \t]*\)",
            r"[ \t]*\?[ \t]*(0xFF|0xff|255)[ \t]*:[ \t]*\(u16\)[ \t]*\1[ \t]*;"
        ),
        i = IDENT,
    ));
    let sites = finditer(&gate, clean, part.opening + 1, part.end);
    if sites.len() != original.len() {
        return Vec::new();
    }
    let mut changes: Vec<Edit> = Vec::new();
    let mut signed_stores = Vec::new();
    let mut triangle_stores = Vec::new();
    let mut quad_stores = Vec::new();
    for ((gate, target), candidate) in sites.iter().zip(original).zip(compiled) {
        let (_, open) = span(gate, 0);
        let Some(end) = close(clean, open - 1, '{', '}') else {
            return Vec::new();
        };
        let mut clamps: Vec<_> = finditer(&clamp, clean, open, end - 1)
            .into_iter()
            .map(|hit| (hit, false))
            .collect();
        clamps.extend(
            finditer(&ternary, clean, open, end - 1)
                .into_iter()
                .map(|hit| (hit, true)),
        );
        clamps.sort_by_key(|(hit, _)| span(hit, 0).0);
        if clamps.len() != target.len() || target.len() != candidate.len() {
            return Vec::new();
        }
        // Keep the two group sizes independent so a register allocation change
        // in one path can be measured without changing the other path.
        let mut staged = match target.len() {
            9 => Some(&mut triangle_stores),
            12 => Some(&mut quad_stores),
            _ => None,
        };
        for (((hit, is_ternary), expected), actual) in clamps.iter().zip(&target).zip(candidate) {
            let stage_store = *is_ternary
                && staged.is_some()
                && expected.stores_before_test
                && !actual.stores_before_test
                && actual.kind == "beqz";
            let fold_store = !*is_ternary && actual.kind == "beql";
            if expected.kind != "bnez" || !(stage_store || fold_store) {
                continue;
            }
            let lhs = text(group(clean, hit, 3));
            let tmp = text(group(clean, hit, 1));
            let (begin, finish) = (span(hit, 2).0, span(hit, 0).1);
            if lhs == tmp
                || crate::scan::brace_balance(clean, open as isize - 1, begin as isize) != Some(1)
                || !plain_local(clean, &header, part.opening, part.end, &lhs)
                || !plain_local(clean, &header, part.opening, part.end, &tmp)
            {
                continue;
            }
            let indent = text(group(clean, hit, 2));
            if let Some(stores) = staged.as_mut().filter(|_| stage_store) {
                let compared = text(group(clean, hit, 4));
                let signed = compared != tmp;
                if signed != expected.stores_before_signed_test
                    || re_m(&format!(r"^[ \t]*u16[ \t]+{lhs}[ \t]*;"))
                        .search(&clean[part.opening + 1..begin], 0)
                        .is_none()
                {
                    continue;
                }
                let limit = text(group(clean, hit, 5));
                let cap = text(group(clean, hit, 6));
                let staged = (
                    begin,
                    finish,
                    cs(&format!(
                        "{indent}{lhs} = (u16) {tmp};\n{indent}if ({compared} >= {limit}) {{\n{indent}    {lhs} = {cap};\n{indent}}}"
                    )),
                );
                if signed {
                    signed_stores.push(vec![staged.clone()]);
                }
                stores.push(staged);
                continue;
            }
            let narrowed = text(group(clean, hit, 4));
            let value = text(group(clean, hit, 5));
            let limit = text(group(clean, hit, 6));
            let cap = text(group(clean, hit, 7));
            changes.push((
                begin,
                finish,
                cs(&format!(
                    "{indent}{lhs} = ({value} >= {limit}) ? {cap} : {narrowed};"
                )),
            ));
        }
    }
    let grouped = [changes, quad_stores, triangle_stores];
    signed_stores.retain(|single| !grouped.contains(single));
    grouped
        .into_iter()
        .chain(signed_stores)
        .filter(|changes| !changes.is_empty())
        .map(|changes| (cs(FAMILY), edit(source, &changes)))
        .collect()
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    if name != "fold_measured_byte_clamp.variants" {
        return None;
    }
    Some(list(
        &variants(
            &text(args[0]),
            &text(args[1]),
            &decode_rows(args[2]),
            &text(args[3]),
        ),
        |(family, source)| tuple(&[s(family), s(source)]),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "void paint(s32 gain) {
    u16 red;
    u16 green;
    s32 x;
    s32 y;
    if (gain != 0x1000) {
        x = (a * gain) / 4096;
        red = (u16) x;
        if (x >= 0x100) {
            red = 0xFF;
        }
        y = (b * gain) / 4096;
        green = (u16) y;
        if ((s16) y >= 0x100) {
            green = 0xFF;
        }
    }
    emit(red, green);
}";

    fn rows(ours: &str) -> Vec<Row> {
        let mut program = vec![
            "addiu $v0, $zero, 0x1000",
            "beq $s5, $v0, 0x38",
            "nop",
            "mult $a2, $s5",
            "sra $v0, $v0, 0xc",
            "slti $v0, $v0, 0x100",
            "bnez $v0, 0x20",
            "nop",
            "mult $a3, $s5",
            "sra $v0, $v0, 0xc",
            "slti $v0, $v0, 0x100",
            "bnez $v0, 0x38",
            "nop",
            "sh $v0, 0xae($sp)",
            "nop",
        ];
        let target = program.clone();
        program[6] = ours;
        target
            .iter()
            .zip(program)
            .map(|(&a, b)| (cs(" "), cs(a), cs(b)))
            .collect()
    }

    #[test]
    fn folds_only_the_measured_guard() {
        let result = variants(
            &cs(SOURCE),
            &cs("paint"),
            &rows("beql $v0, $zero, 0x20"),
            &[],
        );
        assert_eq!(result.len(), 1);
        let c = text(&result[0].1);
        assert!(c.contains("red = (x >= 0x100) ? 0xFF : (u16) x;"));
        assert!(c.contains("green = (u16) y;\n        if ((s16) y >= 0x100)"));
    }

    #[test]
    fn leaves_unmeasured_and_address_taken_locals_alone() {
        assert!(variants(&cs(SOURCE), &cs("paint"), &rows("bnez $v0, 0x20"), &[]).is_empty());
        assert!(variants(
            &cs(&SOURCE.replace("emit(red, green);", "emit(&red, green);")),
            &cs("paint"),
            &rows("beql $v0, $zero, 0x20"),
            &[],
        )
        .is_empty());
    }

    #[test]
    fn ranked_search_passes_candidate_rows_to_the_repair() {
        let mut cfg = crate::search::Config::new(SOURCE, "paint");
        cfg.given.arch = Some("mips".into());
        cfg.lanes = vec!["registry".into()];
        let evidence: Vec<_> = rows("beql $v0, $zero, 0x20")
            .iter()
            .map(|(marker, target, candidate)| [text(marker), text(target), text(candidate)])
            .collect();
        let seen = Default::default();
        let measured = crate::search::generate_ranked(&cfg, SOURCE, &seen, Some(&evidence));
        assert!(measured.iter().any(|(family, _)| family == FAMILY));
        let unmeasured = crate::search::generate_ranked(&cfg, SOURCE, &seen, None);
        assert!(!unmeasured.iter().any(|(family, _)| family == FAMILY));
    }

    fn check_staged_group(components: usize, signed: bool) {
        let mut source = String::from("void paint(s32 gain) {\n");
        for i in 0..components {
            source.push_str(&format!("    u16 channel{i};\n    s32 shade{i};\n"));
        }
        source.push_str("    if (gain != 4096) {\n");
        for i in 0..components {
            let cast = if signed && i == 3 { "(s16) " } else { "" };
            source.push_str(&format!(
                "        shade{i} = (channel{i} * gain) / 4096;\n        channel{i} = ({cast}shade{i} >= 256) ? 255 : (u16) shade{i};\n"
            ));
        }
        source.push_str("    }\n}");
        let mut target = vec![cs("addiu $v0, $zero, 4096"), cs("beq $s5, $v0, 0xf0")];
        let mut candidate = target.clone();
        for i in 0..components {
            let store = cs("sh $a1, 0x20($sp)");
            let nop = cs("nop");
            target.push(if i == 3 { store } else { nop.clone() });
            candidate.push(nop);
            for program in [&mut target, &mut candidate] {
                if signed && i == 3 {
                    program.push(cs("sll $a1, $a1, 16"));
                    program.push(cs("sra $a1, $a1, 16"));
                }
                program.push(cs("slti $v0, $a1, 256"));
                program.push(cs("bnez $v0, 0x38"));
            }
            if i == 3 {
                *candidate.last_mut().unwrap() = cs("beqz $v0, 0x38");
            }
        }
        target.resize(64, cs("nop"));
        candidate.resize(64, cs("nop"));
        let evidence: Vec<_> = target
            .into_iter()
            .zip(candidate)
            .map(|(t, c)| (Vec::new(), t, c))
            .collect();
        let output = variants(&cs(&source), &cs("paint"), &evidence, &[]);
        assert_eq!(output.len(), 1);
        let rewritten = text(&output[0].1);
        let cast = if signed { "(s16) " } else { "" };
        assert!(rewritten.contains(&format!(
            "channel3 = (u16) shade3;\n        if ({cast}shade3 >= 256)"
        )));
        assert!(rewritten.contains("channel4 = (shade4 >= 256) ? 255 : (u16) shade4;"));
        let escaped = source.replace("    }\n}", "    }\n    use(&channel3);\n}");
        assert!(variants(&cs(&escaped), &cs("paint"), &evidence, &[]).is_empty());
    }

    #[test]
    fn stages_quad_halfword_when_the_target_stores_before_the_test() {
        check_staged_group(12, false);
    }

    #[test]
    fn stages_triangle_halfword_when_the_target_stores_before_the_test() {
        check_staged_group(9, false);
    }

    #[test]
    fn stages_the_halfword_before_the_observed_sign_extension() {
        check_staged_group(12, true);
        let mismatched_registers = [
            "sh $a1, 0x20($sp)".to_string(),
            "sll $v1, $a2, 16".to_string(),
            "sra $v0, $v1, 16".to_string(),
            "slti $at, $v0, 256".to_string(),
        ];
        assert_eq!(
            stack_halfword_before_test(&mismatched_registers, 3, 0, "$v0"),
            (false, false)
        );
    }
}
