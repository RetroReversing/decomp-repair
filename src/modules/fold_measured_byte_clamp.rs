//! Fold the guarded halfword store at measured fixed-point clamp differences.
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

fn clamp_branches(rows: &[Row], side: usize) -> Vec<Vec<String>> {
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
            let ["slti", test, _, "0x100" | "256"] = args.as_slice() else {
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
            group.push(branch.unwrap_or_default());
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
    let sites = finditer(&gate, clean, part.opening + 1, part.end);
    if sites.len() != original.len() {
        return Vec::new();
    }
    let mut changes: Vec<Edit> = Vec::new();
    for ((gate, target), candidate) in sites.iter().zip(original).zip(compiled) {
        let (_, open) = span(gate, 0);
        let Some(end) = close(clean, open - 1, '{', '}') else {
            return Vec::new();
        };
        let clamps = finditer(&clamp, clean, open, end - 1);
        if clamps.len() != target.len() || target.len() != candidate.len() {
            return Vec::new();
        }
        for ((hit, expected), actual) in clamps.iter().zip(target).zip(candidate) {
            if expected != "bnez" || actual != "beql" {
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
    if changes.is_empty() {
        Vec::new()
    } else {
        vec![(cs(FAMILY), edit(source, &changes))]
    }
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

}
