//! Isolate one initialized narrow scalar web when two sibling webs can split.
//! A full split can change allocation in both branches, so keep the other
//! branch and any unsplit uses on the original local.
use super::local_web_split::{apply, identifiers, plans_of, Plan};
use super::pattern_repairs::{group, re};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;
const FAMILY: &str = "split_one_local_assignment_web";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 128,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let narrow = re(r"^\s*[su](?:8|16)\s+$");
    let (clean, plans) = plans_of(source, name, false);
    let mut result = Vec::new();
    for plan in plans {
        if narrow.search(group(&clean, &plan.decl, 2), 0).is_none() {
            continue;
        }
        let eligible: Vec<_> = plan
            .webs
            .iter()
            .enumerate()
            .filter(|(_, web)| web.2)
            .collect();
        let [(first, first_web), (second, second_web)] = eligible.as_slice() else {
            continue;
        };
        if [first_web, second_web]
            .iter()
            .any(|web| web.0.len() != 1 || web.1.len() != 2)
        {
            continue;
        }
        for selected in [*first, *second] {
            let mut one = Plan {
                decl: plan.decl.clone(),
                var: plan.var.clone(),
                webs: plan.webs.clone(),
            };
            for (index, web) in one.webs.iter_mut().enumerate() {
                web.2 = index == selected;
            }
            result.push((
                cs(FAMILY),
                apply(source, &[&one], false, &mut identifiers(source)),
            ));
        }
        if result.len() >= 32 {
            break;
        }
    }
    result
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    if name != "split_one_local_assignment_web.variants" {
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

    const SOURCE: &str = "void f(int kind) {\nu16 color;\nswitch (kind) {\ncase 0: {\ncolor = unpack(0);\nwrite(color);\n}\nbreak;\ncase 1: {\ncolor = unpack(1);\nwrite(color);\n}\nbreak;\n}\n}";

    #[test]
    fn splits_each_web_individually_with_the_old_binding_preserved() {
        let children = variants(&cs(SOURCE), &cs("f"));
        assert_eq!(children.len(), 2);
        for (index, (_, child)) in children.iter().enumerate() {
            let text: String = child.iter().collect();
            assert!(text.contains("u16 color;\nu16 color_1;"));
            assert!(text.contains(&format!("color_1 = unpack({index});\nwrite(color_1);")));
            assert!(text.contains(&format!("color = unpack({});\nwrite(color);", 1 - index)));
        }
    }

    #[test]
    fn declines_escaped_values_and_webs_with_more_than_one_read() {
        let escapes = SOURCE.replace("write(color);", "write(&color);");
        let multiple_reads = SOURCE.replace("write(color);", "write(color);\nwriteAgain(color);");
        assert!(variants(&cs(&escapes), &cs("f")).is_empty());
        assert!(variants(&cs(&multiple_reads), &cs("f")).is_empty());
    }
}
