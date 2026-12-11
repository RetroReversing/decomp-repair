//! Rebuild a vertex cursor from the halfword stores into consecutive 16-byte records.
use std::collections::{BTreeMap, HashSet};

use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, Edit};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "vertex_store_cursor_order";
const MEMBERS: [&str; 7] = ["x", "y", "z", "s", "t", "rg", "ba"];
const NUMBER: &str = r"(?:0[xX][A-Fa-f0-9]+|[0-9]+)";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 107,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

struct Run {
    end: usize,
    cursor: String,
    copy: String,
    records: Vec<[String; 7]>,
}

fn offset(text: &[char]) -> Option<usize> {
    let text: String = text.iter().collect();
    if let Some(hex) = text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
        usize::from_str_radix(hex, 16).ok()
    } else {
        text.parse().ok()
    }
}

fn read_run(clean: &[char], matched: &[Option<usize>]) -> Option<Run> {
    let cursor: String = group(clean, matched, 2).iter().collect();
    let copy: String = group(clean, matched, 4).iter().collect();
    if group(clean, matched, 2) != group(clean, matched, 5) || cursor == copy {
        return None;
    }
    let cursor_use = re(&format!(r"\b(?:{cursor}|{copy})\b"));
    let calls = re(&format!(r"\b({IDENT})\s*\("));
    let rhs_ok = |value: &[char]| {
        cursor_use.search(value, 0).is_none()
            && re(r"\+\+|--|\b(?:asm|__asm__)\b")
                .search(value, 0)
                .is_none()
            && calls
                .find_all(value)
                .iter()
                .all(|m| group(value, m, 1) == cs("M2C_FIELD"))
    };
    let initial = group(clean, matched, 3);
    if !rhs_ok(initial) {
        return None;
    }
    let write = re(&format!(
        r"[ \t]*M2C_FIELD\({copy}, (?:s16|u16) \*, ({NUMBER})\) = ([^;\n]+);[ \t]*\n"
    ));
    let increment = re(&format!(r"[ \t]*{cursor} = {copy} \+ ({NUMBER});[ \t]*\n"));
    let mut at = matched[1]?;
    let mut rows: Vec<[Option<String>; 7]> = vec![[None, None, None, None, None, None, None]];
    rows[0][0] = Some(initial.iter().collect());
    let mut advanced = 0;
    loop {
        if let Some(m) = write.match_at(clean, at) {
            let byte = offset(group(clean, &m, 1))?;
            let part = match byte % 16 {
                0 => 0,
                2 => 1,
                4 => 2,
                8 => 3,
                10 => 4,
                12 => 5,
                14 => 6,
                _ => return None,
            };
            let row = byte / 16;
            if row > advanced || row > rows.len() || row >= 4 {
                return None;
            }
            if row == rows.len() {
                rows.push([None, None, None, None, None, None, None]);
            }
            let value = group(clean, &m, 2);
            if !rhs_ok(value) || rows[row][part].is_some() {
                return None;
            }
            rows[row][part] = Some(value.iter().collect());
            at = m[1]?;
        } else if let Some(m) = increment.match_at(clean, at) {
            if offset(group(clean, &m, 1))? != 16 * (advanced + 1) || advanced == 4 {
                return None;
            }
            advanced += 1;
            at = m[1]?;
        } else {
            break;
        }
    }
    if rows.len() != advanced
        || !(3..=4).contains(&advanced)
        || rows.iter().flatten().any(Option::is_none)
    {
        return None;
    }
    let records = rows
        .into_iter()
        .map(|row| row.map(Option::unwrap))
        .collect();
    Some(Run {
        end: at,
        cursor,
        copy,
        records,
    })
}

fn candidate(source: &[char], name: &[char]) -> Option<Vec<char>> {
    let part = view(source, name)?;
    let clean = &part.clean;
    let begin = re_m(&format!(
        r"^([ \t]*)M2C_FIELD\(({IDENT}), (?:s16|u16) \*, 0\) = ([^;\n]+);[ \t]*\n[ \t]*({IDENT}) = ({IDENT});[ \t]*\n"
    ));
    let mut by_cursor: BTreeMap<String, Vec<Edit>> = BTreeMap::new();
    let mut copied = HashSet::new();
    for m in finditer(&begin, clean, part.opening, part.end) {
        let Some(run) = read_run(clean, &m) else {
            continue;
        };
        let start = m[0]?;
        if run.end > part.end
            || clean[start..run.end] != source[start..run.end]
            || copied.contains(&run.copy)
        {
            continue;
        }
        let temp = re_m(&format!(r"^[ \t]*void\s*\*\s*{};[ \t]*\n", run.copy));
        let decls = finditer(&temp, clean, part.opening, part.end);
        let [decl] = decls.as_slice() else { continue };
        if finditer(
            &re(&format!(r"\b{}\b", run.copy)),
            clean,
            part.opening,
            part.end,
        )
        .iter()
        .any(|m| {
            let at = m[0].unwrap();
            let in_decl = decl[0].unwrap() <= at && at < decl[1].unwrap();
            !in_decl && (at < start || at >= run.end)
        }) {
            continue;
        }
        let cursor = &run.cursor;
        let lead: String = group(clean, &m, 1).iter().collect();
        let mut new = String::new();
        for row in run.records {
            new.push_str(&format!("{lead}*(s16 *){cursor} = {};\n", row[0]));
            for (field, expr) in MEMBERS[1..].iter().zip(&row[1..]) {
                new.push_str(&format!("{lead}{cursor}->{field} = {expr};\n"));
            }
            new.push_str(&format!("{lead}{cursor}++;\n"));
        }
        copied.insert(run.copy);
        let edits = by_cursor.entry(run.cursor).or_default();
        edits.push((start, run.end, cs(&new)));
        edits.push((decl[0]?, decl[1]?, Vec::new()));
    }

    let mut edits = Vec::new();
    for (cursor, mut cursor_edits) in by_cursor {
        let declaration = re_m(&format!(r"^[ \t]*extern[ \t]+void[ \t]*\*[ \t]*{cursor};"));
        let definitions = finditer(&declaration, clean, 0, part.opening);
        let [decl] = definitions.as_slice() else {
            continue;
        };
        if re(r"\bRepairOutputVertex\b").search(clean, 0).is_some()
            || re(&format!(r"\b{cursor}\s*(?:\+|-(?!>))"))
                .search(clean, part.opening)
                .is_some()
        {
            continue;
        }
        if !edits.is_empty() {
            break;
        }
        let typedef =
            "typedef struct { s16 x, y, z; u16 flag; s16 s, t, rg, ba; } RepairOutputVertex;\n";
        let decl = (
            decl[0]?,
            decl[1]?,
            cs(&format!("{typedef}extern RepairOutputVertex *{cursor};")),
        );
        cursor_edits.push(decl);
        edits.extend(cursor_edits);
    }
    (!edits.is_empty()).then(|| edit(source, &edits))
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    candidate(source, name)
        .into_iter()
        .map(|source| (cs(FAMILY), source))
        .collect()
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    if name != "vertex_store_cursor_order.variants" {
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

    fn draw() -> String {
        let mut source = String::from("extern void *out;\nvoid f(void) {\nvoid *p;\nM2C_FIELD(out, u16 *, 0) = 11;\np = out;\n");
        for n in 0..3 {
            for (part, value) in [
                (0, 11),
                (2, 12),
                (8, 14),
                (10, 15),
                (4, 13),
                (12, 16),
                (14, 17),
            ] {
                if n == 0 && part == 0 {
                    continue;
                }
                source.push_str(&format!(
                    "M2C_FIELD(p, s16 *, {}) = {value};\n",
                    16 * n + part
                ));
            }
            source.push_str(&format!("out = p + {};\n", 16 * (n + 1)));
        }
        source + "}\n"
    }

    #[test]
    fn puts_xyz_before_texture_and_color_fields() {
        let output: String = candidate(&cs(&draw()), &cs("f")).unwrap().iter().collect();
        assert!(output.contains("extern RepairOutputVertex *out;"));
        assert!(output.contains("out->y = 12;\nout->z = 13;\nout->s = 14;"));
        assert_eq!(output.matches("out++;").count(), 3);
        assert!(!output.contains("M2C_FIELD"));
    }

    #[test]
    fn declines_a_run_that_skips_a_record() {
        let source = draw().replace(
            "M2C_FIELD(p, s16 *, 16) = 11;",
            "out = p + 32;\nM2C_FIELD(p, s16 *, 32) = 11;",
        );
        assert!(candidate(&cs(&source), &cs("f")).is_none());
    }

    #[test]
    fn refuses_to_move_a_store_with_a_call() {
        let source = draw().replace(" = 13;", " = get_z();");
        assert!(candidate(&cs(&source), &cs("f")).is_none());
    }
}
