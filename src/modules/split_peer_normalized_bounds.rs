//! Give complete, short-lived normalized bounds in peer switch arms their own shared local.
use super::case_temporary_repairs::{depth_at, mentions, switches};
use super::integer_repair_support::{edit, view, IDENT, INTEGER};
use super::pattern_repairs::{finditer, group, re, re_m, span, Edit};
use super::switch_arm_helper::arms_of;
use super::{cs, RustRepairMeta};
use std::collections::{BTreeMap, BTreeSet};

const FAMILY: &str = "split_peer_normalized_bounds";
const LIMIT: usize = 16;
type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 98,
    lanes: &["beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

fn pair_bounds(source: &[char], name: &[char], header: &[char]) -> Vec<Text> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let body = part.body();
    let declarations = re_m(&format!(
        r"^[ \t]*(?:{INTEGER})[ \t]+({IDENT})[ \t]*;[ \t]*\r?\n"
    ));
    let identifiers = re(IDENT);
    let macros = re_m(&format!(r"^[ \t]*#[ \t]*define[ \t]+({IDENT})\b"));
    let context = [header, &['\n'], &clean[..part.opening]].concat();
    let macro_names: BTreeSet<Text> = macros
        .find_all(&context)
        .iter()
        .map(|hit| group(&context, hit, 1).to_vec())
        .collect();
    let switches = switches(clean, part.opening, part.end);
    let mut result = Vec::new();
    let raw = format!(r"{IDENT}(?:\.{IDENT})?");
    let number = r"(?:0x[\da-fA-F]+|\d+)";
    // The bound stays within this shift, optional override, and visibility check.
    let sequence = re_m(&format!(
        concat!(
            r"(?<=[;{{}}:])\s*({id})[ \t]*=[ \t]*{raw}[ \t]*>>[ \t]*{num}[ \t]*;\s*",
            r"if\s*\(\s*({id})\s*>=\s*{num}\s*\)\s*\{{\s*\1\s*=\s*\2\s*;\s*\}}\s*",
            r"if\s*\(\s*\1\s*<\s*-{num}\s*\)\s*\{{\s*\2\s*=\s*\1\s*;\s*\}}\s*",
            r"if\s*\(\s*\(\s*{id}\s*<\s*\2\s*\)\s*&&\s*\(\s*\1\s*<\s*{id}\s*\)\s*\)\s*\{{"
        ),
        id = IDENT,
        raw = raw,
        num = number
    ));
    let declarations = declarations.find_all(body);
    let local_goto = re(r"\bgoto\s+([A-Za-z_]\w*)\s*;");
    let label = re_m(r"^[ \t]*([A-Za-z_]\w*)[ \t]*:(?!:)");
    let final_break = re(r"\bbreak\s*;\s*$");
    for &(opening, finish) in &switches {
        let nested: Vec<_> = switches
            .iter()
            .copied()
            .filter(|&(a, b)| opening < a && b < finish)
            .collect();
        let Some(arms) = arms_of(clean, opening, finish) else {
            continue;
        };
        let mut peers: BTreeMap<Text, Vec<Vec<(usize, usize)>>> = BTreeMap::new();
        for (_, arm_start, arm_end) in arms.into_iter().flatten() {
            let region = &clean[arm_start..arm_end];
            let labels: BTreeSet<Text> = label
                .find_all(region)
                .iter()
                .map(|hit| group(region, hit, 1).to_vec())
                .collect();
            if final_break.search(region, 0).is_none()
                || local_goto
                    .find_all(region)
                    .iter()
                    .any(|hit| !labels.contains(group(region, hit, 1)))
            {
                continue;
            }
            for hit in finditer(&sequence, clean, arm_start, arm_end) {
                let (first, last) = span(&hit, 0);
                let variable = group(clean, &hit, 1);
                let region = &clean[first..last];
                if nested.iter().any(|&(a, b)| a < first && last < b)
                    || identifiers
                        .find_all(region)
                        .iter()
                        .any(|m| macro_names.contains(group(region, m, 0)))
                {
                    continue;
                }
                let uses: Vec<_> = finditer(&mentions(variable), clean, arm_start, arm_end)
                    .iter()
                    .map(|used| span(used, 0))
                    .collect();
                if uses.len() == 5 && uses.iter().all(|&(a, b)| first <= a && b <= last) {
                    peers.entry(variable.to_vec()).or_default().push(uses);
                }
            }
        }
        for (variable, uses) in peers.into_iter().filter(|(_, uses)| uses.len() >= 2) {
            let variable_name: String = variable.iter().collect();
            if !finditer(&mentions(&variable), clean, finish, part.end).is_empty()
                || re(&format!(r"(?<!&)&(?!&)\s*\(?\s*{variable_name}\b"))
                    .search(body, 0)
                    .is_some()
            {
                continue;
            }
            let definitions: Vec<_> = declarations
                .iter()
                .filter(|m| group(body, m, 1) == variable)
                .collect();
            let [definition] = definitions.as_slice() else {
                continue;
            };
            let (start, end) = span(definition, 0);
            let (a, b) = span(definition, 1);
            let absolute = part.opening + 1;
            if absolute + end > opening || depth_at(clean, absolute, absolute + start) != 0 {
                continue;
            }
            let mut fresh = cs(&format!("{variable_name}_peer"));
            while mentions(&fresh).search(clean, 0).is_some() || macro_names.contains(&fresh) {
                fresh.push('_');
            }
            let declaration_copy = edit(
                &source[absolute + start..absolute + end],
                &[(a - start, b - start, fresh.clone())],
            );
            for (i, left) in uses.iter().enumerate() {
                for right in uses.iter().skip(i + 1) {
                    let mut edits: Vec<Edit> =
                        vec![(absolute + end, absolute + end, declaration_copy.clone())];
                    edits.extend(
                        left.iter()
                            .chain(right)
                            .map(|&(a, b)| (a, b, fresh.clone())),
                    );
                    result.push(edit(source, &edits));
                    if result.len() == LIMIT {
                        return result;
                    }
                }
            }
        }
    }
    result
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    pair_bounds(source, name, header)
        .into_iter()
        .map(|child| (cs(FAMILY), child))
        .collect()
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    if name != "split_peer_normalized_bounds.variants" {
        return None;
    }
    let [source, name, header] = args else {
        return None;
    };
    Some(list(
        &variants(&text(source), &text(name), &text(header)),
        |(family, child)| tuple(&[s(family), s(child)]),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "
void f(int mode, int bound, int top, int far, int near) {
    int low;
    switch (mode) {
    case 1: {
        do {
            low = bound >> 2;
            if (top >= 18) { low = top; }
            if (low < -5) { top = low; }
            if ((far < top) && (low < near)) { draw(1); }
        } while (0);
    }
    break;
    case 2:
        low = bound >> 2;
        if (top >= 18) { low = top; }
        if (low < -5) { top = low; }
        if ((far < top) && (low < near)) { draw(2); }
        break;
    case 3:
        low = bound;
        draw(low);
        break;
    }
}
";

    fn outcomes(source: &str, header: &str) -> Vec<String> {
        pair_bounds(&cs(source), &cs("f"), &cs(header))
            .into_iter()
            .map(|child| child.iter().collect())
            .collect()
    }

    #[test]
    fn gives_two_independent_normalized_bounds_one_new_local() {
        let children = outcomes(SAMPLE, "");
        let [child] = children.as_slice() else {
            panic!("{children:?}")
        };
        assert!(child.contains("int low;\n    int low_peer;"));
        assert_eq!(child.matches("low_peer = bound >> 2;").count(), 2);
        assert!(child.contains("case 3:\n        low = bound;\n        draw(low);"));
    }

    #[test]
    fn rejects_live_out_fallthrough_outer_goto_and_macro_binding() {
        let live_out = SAMPLE.replace("\n    }\n}", "\n    }\n    draw(low);\n}");
        let fallthrough = SAMPLE.replace("draw(2); }\n        break;", "draw(2); }");
        let outward = SAMPLE
            .replace("draw(2); }", "draw(2); goto after; }")
            .replace("\n    }\n}", "\n    }\nafter: ;\n}");
        for source in [live_out, fallthrough, outward] {
            assert!(outcomes(&source, "").is_empty(), "{source}");
        }
        assert!(outcomes(SAMPLE, "#define near threshold").is_empty());
    }

    #[test]
    fn a_name_that_starts_with_case_is_no_label() {
        // a crash report: `cases = 1;` was read as a label that ends at `case 2:`, so its arm ended before it began
        let source = SAMPLE.replace("    case 2:", "    cases = 1;\n    case 2:");
        assert!(outcomes(&source, "").iter().all(|child| child.contains("cases = 1;")));
        let missing = SAMPLE.replace("    case 2:", "    case 9;\n    case 2:");
        assert!(outcomes(&missing, "").is_empty());
    }
}
