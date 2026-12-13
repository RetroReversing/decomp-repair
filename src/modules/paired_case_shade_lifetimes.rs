//! Split RGB565 red and green together when a switch arm initializes both before reading either.
use super::case_temporary_repairs::{depth_at, fresh, mentions, rename, switches};
use super::csource::strip;
use super::integer_repair_support::{address_taken, locals_for, view, Decl, IDENT};
use super::local_flow::analyze;
use super::pattern_repairs::{close, group, re, re_m};
use super::{cs, RustRepairMeta};
use std::collections::BTreeMap;

type Text = Vec<char>;
const FAMILY: &str = "paired_case_shade_lifetimes";
pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 90,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

/// Empty fallthrough labels belong to the next nonempty arm. Require an explicit block
/// for edits and a final top-level break so the liveness proof can analyze each arm by itself.
fn arms(clean: &[char], start: usize, end: usize) -> Option<Vec<(usize, usize)>> {
    let body = &clean[start + 1..end - 1];
    let labels: Vec<_> = re_m(r"^[ \t]*(?:case\b[^:;{}\n]*|default)[ \t]*:")
        .find_all(body)
        .into_iter()
        .filter_map(|hit| Some((start + 1 + hit[0]?, start + 1 + hit[1]?)))
        .filter(|&(pos, _)| depth_at(clean, start + 1, pos) == 0)
        .collect();
    if !strip(&clean[start + 1..labels.first()?.0]).is_empty() {
        return None;
    }
    let mut result = Vec::new();
    for (index, &(_, arm_start)) in labels.iter().enumerate() {
        let arm_end = labels.get(index + 1).map_or(end - 1, |&(pos, _)| pos);
        let arm = &clean[arm_start..arm_end];
        if strip(arm).is_empty() {
            continue;
        }
        let begin = arm_start + arm.iter().position(|c| !c.is_whitespace())?;
        let break_at = begin + re(r"\bbreak\s*;\s*\Z").search(&clean[begin..arm_end], 0)?[0]?;
        if depth_at(clean, begin, break_at) != 0 {
            return None;
        }
        result.push((begin, arm_end));
    }
    Some(result)
}

fn independent(clean: &[char], range: (usize, usize), names: [&[char]; 2]) -> bool {
    let mut text = cs("void repair_arm(void) {\n");
    for name in names {
        text.extend(cs("u16 "));
        text.extend_from_slice(name);
        text.extend(cs(";\n"));
    }
    let selector = text.len() + "switch (".len();
    text.extend(cs("switch (0) { case 0:\n"));
    text.extend_from_slice(&clean[range.0..range.1]);
    text.extend(cs("\n} }\n"));
    let function = cs("repair_arm");
    let Some(part) = view(&text, &function) else {
        return false;
    };
    let declarations = locals_for(&part);
    // Volatile reads elsewhere in the arm cannot alias these unescaped scalar locals.
    let Some(flow) = analyze(&text, &function, Some(&declarations), true) else {
        return false;
    };
    names
        .iter()
        .all(|&name| flow.names.contains(name) && flow.dead(name, selector))
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let staged = re_m(&format!(
        concat!(
            r"^[ \t]*({id})\s*=\s*\(u32\)\s*\(({id})\s*&\s*0xF800\)\s*>>\s*8;[ \t]*\n",
            r"[ \t]*({id})\s*=\s*\(u16\)\s*\1;[ \t]*\n",
            r"[ \t]*({id})\s*=\s*\(u32\)\s*\(\2\s*&\s*0x7E0\)\s*>>\s*3;[ \t]*\n",
            r"[ \t]*({id})\s*=\s*\(u16\)\s*\4;"
        ),
        id = IDENT,
    ));
    if staged.search(part.body(), 0).is_none()
        || re(r"\bgoto\s*\*|&&\s*[A-Za-z_]\w*\s*[,;]")
            .search(part.body(), 0)
            .is_some()
    {
        return vec![];
    }

    let declarations = locals_for(&part);
    let taken = super::local_web_split::identifiers(source);
    let mut result = Vec::new();
    let label_pattern = re_m(&format!(r"(?<![\w?:])({IDENT})[ \t]*:(?!:)"));
    for (start, end) in switches(clean, part.opening, part.end) {
        let Some(arms) = arms(clean, start, end) else {
            continue;
        };
        if arms.len() < 2 {
            continue;
        }
        let mut isolated = BTreeMap::new();
        for &(begin, stop) in &arms {
            if clean[begin] != '{' {
                continue;
            }
            let arm = &clean[begin..stop];
            for hit in staged.find_all(arm) {
                let names = [group(arm, &hit, 3), group(arm, &hit, 5)];
                if names[0] == names[1] {
                    continue;
                }
                let local = |variable: &[char]| -> Option<&Decl> {
                    let decl = declarations.iter().find(|d| d.name(&part) == variable)?;
                    let refs = mentions(variable);
                    if decl.start >= start
                        || strip(decl.type_(&part)) != cs("u16")
                        || depth_at(clean, part.opening + 1, decl.start) != 0
                        || address_taken(part.body(), variable)
                        || refs.search(&clean[part.opening..decl.start], 0).is_some()
                        || refs.search(&clean[decl.end..start], 0).is_some()
                        || refs.search(&clean[end..part.end], 0).is_some()
                    {
                        return None;
                    }
                    Some(decl)
                };
                if names.iter().any(|name| local(name).is_none()) {
                    continue;
                }
                let safe = isolated.entry(names).or_insert_with(|| {
                    let uses: Vec<_> = arms
                        .iter()
                        .copied()
                        .filter(|&(from, to)| {
                            names
                                .iter()
                                .any(|name| mentions(name).search(&clean[from..to], 0).is_some())
                        })
                        .collect();
                    uses.len() >= 2
                        && uses.iter().all(|&(from, to)| {
                            let body = &clean[from..to];
                            let incoming = label_pattern.find_all(body).iter().any(|hit| {
                                let label: String = group(body, hit, 1).iter().collect();
                                let jump = re(&format!(r"\bgoto\s+{label}\b|&&\s*{label}\b"));
                                jump.search(&clean[part.opening..from], 0).is_some()
                                    || jump.search(&clean[to..part.end], 0).is_some()
                            });
                            !incoming && independent(clean, (from, to), names)
                        })
                });
                if !*safe {
                    continue;
                }
                let renames = names.map(|name| fresh(name, &cs("arm"), 0, &taken));
                let region = &source[begin..stop];
                let first = rename(region, arm, &[(0, arm.len())], names[0], &renames[0]);
                let second = rename(
                    &first,
                    &super::csource::blank(&first),
                    &[(0, first.len())],
                    names[1],
                    &renames[1],
                );
                let insert = begin + 1;
                let mut candidate = source[..insert].to_vec();
                for unique in renames {
                    candidate.extend(cs("\n    u16 "));
                    candidate.extend(unique);
                    candidate.push(';');
                }
                candidate.extend_from_slice(&second[1..]);
                candidate.extend_from_slice(&source[stop..]);
                if !result.iter().any(|(_, text)| *text == candidate) {
                    result.push((cs(FAMILY), candidate));
                    if result.len() >= 8 {
                        return result;
                    }
                }
            }
        }
    }
    result
}

pub fn dispatch(method: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    let [source, name] = args else { return None };
    if method != "paired_case_shade_lifetimes.variants" {
        return None;
    }
    Some(list(
        &variants(&text(source), &text(name)),
        |(family, source)| tuple(&[s(family), s(source)]),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = r#"void draw(int mode, u16 packed) {
    u16 red;
    u16 green;
    u32 high;
    u32 low;
    switch (mode) {
    case 2:
    case 4:
    {
        if (mode) {
            high = (u32) (packed & 0xF800) >> 8;
            red = (u16) high;
            low = (u32) (packed & 0x7E0) >> 3;
            green = (u16) low;
            if (mode > 2) goto emit;
            red = red >> 1;
        emit:
            draw_color(red, green);
        } else {
            red = 120;
            green = 48;
            draw_color(red, green);
        }
    }
    break;
    default:
    {
        red = 30;
        green = 12;
        draw_color(red, green);
    }
    break;
    }
}
"#;

    fn proposals(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("draw"))
            .into_iter()
            .map(|(_, text)| text.into_iter().collect())
            .collect()
    }

    #[test]
    fn splits_both_channels_across_internal_control_flow() {
        let variants = proposals(SOURCE);
        assert_eq!(variants.len(), 1);
        assert!(variants[0].contains("u16 red_arm;\n    u16 green_arm;"));
        assert!(variants[0].contains("draw_color(red_arm, green_arm);"));
        assert!(variants[0].contains("default:\n    {\n        red = 30;"));
    }

    #[test]
    fn skips_a_channel_live_on_entry_to_another_arm() {
        assert!(proposals(&SOURCE.replace("        red = 30;\n", "")).is_empty());
    }

    #[test]
    fn skips_a_jump_that_bypasses_the_decoding() {
        let source = SOURCE.replace(
            "    switch (mode)",
            "    if (mode < 0) goto emit;\n    switch (mode)",
        );
        assert!(proposals(&source).is_empty());
    }
}
