//! Keep a signed halfword's value in an int when every write already fits and the value is shifted.
use std::collections::{BTreeSet, HashSet};

use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, Edit};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "widen_signed_shift_locals";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 96,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn candidates(source: &[char], name: &[char]) -> Option<Vec<Edit>> {
    let part = view(source, name)?;
    let body = part.body();
    if re(r"\b(?:sizeof|typeof|__typeof__|_Generic|asm|__asm__)\b")
        .search(body, 0)
        .is_some()
    {
        return None;
    }
    let shifted: BTreeSet<String> = re(&format!(r"\b({IDENT})\s*>>\s*(?:2|0[xX]2)\b"))
        .find_all(body)
        .iter()
        .map(|m| group(body, m, 1).iter().collect())
        .collect();
    if shifted.is_empty() {
        return None;
    }

    let decl = re_m(&format!(r"^[ \t]*(s16)\s+({IDENT})\s*;"));
    let signed: HashSet<String> = decl
        .find_all(body)
        .iter()
        .map(|m| group(body, m, 2).iter().collect())
        .collect();
    let field = re(&format!(
        r"\AM2C_FIELD\(\s*&?\s*{IDENT}\s*,\s*s16\s*\*\s*,\s*-?(?:0[xX][a-fA-F0-9]+|[0-9]+)\s*\)\Z"
    ));
    let write = re(r"\s*(?:\+\+|--|(?:[+*/%&|^-]|<<|>>)?=(?!=))");
    let assign = re(r"\s*=\s*([^;{}\n]+?)\s*;");
    let before = re(r"(&\s*\(*|\+\+|--|\.|->)\s*$");
    let mut edits = Vec::new();

    for local in shifted.iter().filter(|local| signed.contains(*local)) {
        let decl = re_m(&format!(r"^[ \t]*(s16)\s+{local}\s*;"));
        let matches = finditer(&decl, &part.clean, part.opening, part.end);
        let [decl] = matches.as_slice() else { continue };
        let shadow = re(&format!(
            r"\b(?:s16|u16|s32|u32|int|s8|u8|short|long|char|float|double|M2C_UNK)\s+\*?\s*{local}\b"
        ));
        if shadow.find_all(body).len() != 1 {
            continue;
        }

        let guarded_increment = re(&format!(
            r"\bif\s*\(\s*{local}\s*<\s*0\s*\)\s*\{{\s*({local})\s*\+=\s*3\s*;\s*\}}"
        ));
        let safe_updates: HashSet<usize> = guarded_increment
            .find_all(body)
            .into_iter()
            .filter_map(|m| m[2])
            .collect();
        let mut written = false;
        let mut valid = true;
        for m in re(&format!(r"\b{local}\b")).find_all(body) {
            let (Some(start), Some(end)) = (m[0], m[1]) else {
                continue;
            };
            if before.search(&body[..start], 0).is_some() {
                valid = false;
                break;
            }
            let tail = &body[end..];
            if write.match_at(tail, 0).is_none() || safe_updates.contains(&start) {
                continue;
            }
            let Some(m) = assign.match_at(tail, 0) else {
                valid = false;
                break;
            };
            let rhs = group(tail, &m, 1);
            let name: String = rhs.iter().collect();
            if !signed.contains(&name) && field.match_at(rhs, 0).is_none() {
                valid = false;
                break;
            }
            written = true;
        }
        if valid && written {
            edits.push((decl[2]?, decl[3]?, cs("s32")));
        }
    }
    Some(edits)
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(edits) = candidates(source, name) else {
        return vec![];
    };
    if edits.is_empty() {
        return vec![];
    }
    vec![(cs(FAMILY), edit(source, &edits))]
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    if name != "widen_signed_shift_locals.variants" {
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

    const SOURCE: &str = r"int f(void *p) {
    s16 x;
    s16 y;
    s16 min;
    s16 max;
    x = M2C_FIELD(p, s16 *, 0);
    y = M2C_FIELD(p, s16 *, 2);
    min = x;
    max = y;
    if (min < 0) {
        min += 3;
    }
    return (min >> 2) + (max >> 2);
}
";

    #[test]
    fn promotes_both_shifted_values() {
        let choices = variants(&cs(SOURCE), &cs("f"));
        assert_eq!(choices.len(), 1);
        let result: String = choices[0].1.iter().collect();
        assert!(
            result.contains("s32 min;") && result.contains("s32 max;"),
            "{result}"
        );
        assert!(
            result.contains("s16 x;") && result.contains("s16 y;"),
            "{result}"
        );
    }

    #[test]
    fn preserves_truncation_on_an_unbounded_write() {
        let source = SOURCE
            .replace("max = y;", "max = y + 1;")
            .replace("if (min < 0)", "if (min > 0)");
        assert!(variants(&cs(&source), &cs("f")).is_empty());
    }
}
