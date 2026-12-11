//! Keep the components of one packed color live as scalars before writing vertices.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close, finditer, group, re, re_m, Edit};
use super::{cs, escape, RustRepairMeta};

const FAMILY: &str = "stage_packed_color_pair";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY, "stage_packed_color_pair_direct"],
    needs: &["source", "name"],
    order: 113,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn string(chars: &[char]) -> String {
    chars.iter().collect()
}

fn candidates(source: &[char], name: &[char]) -> Option<(Vec<Edit>, Vec<Edit>)> {
    let part = view(source, name)?;
    let clean = &part.clean;
    let body = part.body();
    if re(r"\b(?:vertexColorRed|vertexColorBlue)\b")
        .search(body, 0)
        .is_some()
    {
        return None;
    }
    let green = re_m(&format!(
        r"^([ \t]*){IDENT} = \(u16\) \(\(u32\) \(({IDENT}) & 0x7E0\) >> 3\);\n"
    ));
    let mut edits: Vec<Edit> = Vec::new();
    let mut direct: Vec<Edit> = Vec::new();
    let indexed_write = re_m(&format!(
        r"^[ \t]*M2C_FIELD\({IDENT}, u(?:8|16) \*, [^;\n]+\) = "
    ));
    let switch_arm = re_m(r"^[ \t]*(?:case [^:\n]+|default):");
    for hit in finditer(&green, clean, part.opening + 1, part.end) {
        let start = hit[0]?;
        let after_green = hit[1]?;
        let packed = string(group(clean, &hit, 2));
        let color_local = re_m(&format!(r"^[ \t]*(?:u16|s16|u32|s32) {packed};$"));
        if color_local.find_all(body).len() != 1 {
            continue;
        }
        // The defining assignment and both replacements must live in the same block.
        let Some(opening) = (part.opening..start).rev().find(|&i| {
            clean[i] == '{' && close(clean, i, '{', '}').is_some_and(|end| end >= after_green)
        }) else {
            continue;
        };
        let Some(end) = close(clean, opening, '{', '}') else {
            continue;
        };
        let block = &clean[opening + 1..end - 1];
        let assignments = re(&format!(
            r"\b{packed}\s*(?:(?:<<|>>|[-+*/%&|^])?=(?!=)|\+\+|--)"
        ));
        let uses_address = re(&format!(r"(?:&|\+\+|--)\s*{packed}\b"));
        if uses_address.search(body, 0).is_some() {
            continue;
        }
        let writes = assignments.find_all(block);
        if writes.len() != 1 || writes[0][0]? + opening + 1 >= start {
            continue;
        }
        let tail = &clean[after_green..end - 1];
        let labels = re_m(&format!(r"^[ \t]*({IDENT}):"));
        let can_bypass_capture = labels.find_all(tail).iter().any(|label| {
            let label = string(group(tail, label, 1));
            let jump = re(&format!(r"\bgoto\s+{label}\s*;"));
            jump.search(&clean[part.opening..after_green], 0).is_some()
                || jump.search(&clean[end..part.end], 0).is_some()
        });
        if can_bypass_capture || switch_arm.search(tail, 0).is_some() {
            continue;
        }
        let red = format!("((u32) ({packed} & 0xF800) >> 8)");
        let blue = format!("(({packed} & 0x1F) * 8)");
        let mut captures = Vec::new();
        for (member, expr, value) in [
            ("rg", red.as_str(), "vertexColorRed"),
            ("ba", blue.as_str(), "vertexColorBlue"),
        ] {
            let escaped = escape(&cs(expr));
            let consume = re_m(&format!(
                r"^[ \t]*{IDENT}->{member} = [^;\n]*({})[^;\n]*;$",
                string(&escaped)
            ));
            let occurrences = consume.find_all(tail);
            if occurrences.len() != 1 {
                break;
            }
            captures.push((
                after_green + occurrences[0][2]?,
                after_green + occurrences[0][3]?,
                cs(value),
            ));
        }
        if captures.len() != 2 || edits.iter().any(|(i, _, _)| *i == opening + 1) {
            continue;
        }
        let indent = string(group(clean, &hit, 1));
        let first_use = captures.iter().map(|(start, _, _)| *start).min()?;
        captures.push((
            opening + 1,
            opening + 1,
            cs(&format!("\n{indent}u16 vertexColorRed, vertexColorBlue;")),
        ));
        captures.push((
            start,
            start,
            cs(&format!("{indent}vertexColorRed = {red};\n")),
        ));
        captures.push((
            after_green,
            after_green,
            cs(&format!("{indent}vertexColorBlue = {blue};\n")),
        ));
        // A path that rebuilds a texture scratch record between these operations
        // has a different live range. Keep a child that changes only direct emission.
        if indexed_write
            .search(&clean[after_green..first_use], 0)
            .is_none()
        {
            direct.extend(captures.iter().cloned());
        }
        edits.extend(captures);
    }
    Some((edits, direct))
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some((all, direct)) = candidates(source, name) else {
        return Vec::new();
    };
    let mut choices = Vec::new();
    if !direct.is_empty() && direct.len() != all.len() {
        choices.push((cs("stage_packed_color_pair_direct"), edit(source, &direct)));
    }
    if !all.is_empty() {
        choices.push((cs(FAMILY), edit(source, &all)));
    }
    choices
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    if name != "stage_packed_color_pair.variants" {
        return None;
    }
    Some(list(
        &variants(&text(args[0]), &text(args[1])),
        |(family, source)| tuple(&[s(family), s(source)]),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const INPUT: &str = "void f(int visible) {
u16 packed;
if (visible) {
packed = fetch();
green = (u16) ((u32) (packed & 0x7E0) >> 3);
prepare_vertex();
v->rg = (s16) (green + ((s32) (((u32) (packed & 0xF800) >> 8) << 0x10) >> 8));
v->ba = (s16) (opacity + ((s32) (((packed & 0x1F) * 8) << 0x10) >> 8));
}
}";

    #[test]
    fn captures_red_and_blue_before_packet_setup() {
        let choices = variants(&cs(INPUT), &cs("f"));
        let out = string(&choices[0].1);
        assert!(out.contains("u16 vertexColorRed, vertexColorBlue;\npacked"));
        assert!(out.contains("vertexColorBlue = ((packed & 0x1F) * 8);\nprepare_vertex();"));
        assert!(out.contains("vertexColorRed << 0x10"));
    }

    #[test]
    fn leaves_an_escaping_or_reassigned_packed_color_alone() {
        for between in [
            "prepare_vertex(&packed);",
            "packed = fetch();",
            "u16 packed;",
        ] {
            let changed = INPUT.replace("prepare_vertex();", between);
            assert!(variants(&cs(&changed), &cs("f")).is_empty());
        }
    }

    #[test]
    fn offers_direct_emission_separately_from_scratch_updates() {
        let second = INPUT
            .split("if (visible) ")
            .nth(1)
            .unwrap()
            .strip_suffix("\n}")
            .unwrap()
            .replace("packed", "other")
            .replace("prepare_vertex();", "M2C_FIELD(uv, u16 *, 0) = tex;");
        let combined = INPUT
            .replace("u16 packed;", "u16 packed;\nu16 other;")
            .strip_suffix('}')
            .unwrap()
            .to_string()
            + "if (visible) "
            + &second
            + "\n}";
        let choices = variants(&cs(&combined), &cs("f"));
        assert_eq!(choices.len(), 2);
        assert!(!string(&choices[0].1).contains("vertexColorRed = ((u32) (other"));
        assert!(string(&choices[1].1).contains("vertexColorRed = ((u32) (other"));
    }
}
