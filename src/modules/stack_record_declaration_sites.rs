//! Keep a recovered argument record together while varying its declaration site.
//!
//! An IDO caller with two groups of register locals matched only with its record
//! between those groups. Putting every recovered record first missed that layout.
use super::csource::{blank, splitlines_keep, strip};
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{re, re_m, span};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;
const FAMILY: &str = "stack_record_declaration_sites";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 100,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    // Do not move an existing user record or repeatedly transform our own child.
    if re(r"\b__repair_frame\b").search(&blank(source), 0).is_some() {
        return vec![];
    }
    let Some(recovered) = super::stack_record_repairs::variants(source, name) else {
        return vec![];
    };
    let mut result = vec![];
    for (family, child) in recovered {
        if family != cs("stack_argument_record") {
            continue;
        }
        let Some(part) = view(&child, name) else { continue };
        let Some(record) = re_m(r"^[ \t]*struct\s*\{[^{}]*\}\s*__repair_frame;[ \t]*\n")
            .search(&part.clean, part.opening + 1) else { continue };
        let (start, end) = span(&record, 0);
        if end > part.end { continue; }
        let declaration = child[start..end].to_vec();
        let lean = edit(&child, &[(start, end, vec![])]);
        let Some(part) = view(&lean, name) else { continue };
        let declaration_line = re(r"^(?:(?:register|const|unsigned|signed|struct)\s+)*[A-Za-z_]\w*(?:\s+[A-Za-z_]\w*)?[\s*]+[A-Za-z_]\w*(?:\s*\[[^\]\n]*\])?\s*;$");
        let mut at = part.opening + 1;
        // Only initial uninitialized declarations are crossed: no initializers,
        // scope boundaries or statements, and no changes to evaluation order.
        for line in splitlines_keep(&part.clean[at..part.end - 1]) {
            let clean = strip(line);
            if !clean.is_empty() && declaration_line.match_at(clean, 0).is_none() {
                break;
            }
            at += line.len();
            if clean.is_empty() { continue; }
            let candidate = edit(&lean, &[(at, at, declaration.clone())]);
            if candidate != child && !result.iter().any(|(_, old)| *old == candidate) {
                result.push((cs(FAMILY), candidate));
            }
            if result.len() == 24 { return result; }
        }
    }
    result
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    let [source, function] = args else { return None };
    if name != "stack_record_declaration_sites.variants" { return None; }
    Some(list(&variants(&text(source), &text(function)), |(family, source)| {
        tuple(&[s(family), s(source)])
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    const SOURCE: &str = "void init(void) {\n    register u8 *base;\n    register s32 first;\n    register u8 mode;\n    register s32 second;\n    u32 sp40;\n    void *sp44;\n    u8 sp48;\n    u8 sp49;\n    base = data;\n    sp40 = clock();\n    sp44 = base;\n    sp48 = 2;\n    sp49 = 3;\n    consume(&sp40);\n}\n";

    #[test]
    fn combines_record_recovery_with_each_initial_declaration_site() {
        let children = variants(&cs(SOURCE), &cs("init"));
        assert_eq!(children.len(), 4);
        let child = children.iter().map(|(_, s)| s.iter().collect::<String>())
            .find(|s| s.contains("register u8 mode;\n    struct {")).unwrap();
        assert!(child.contains("} __repair_frame;\n    register s32 second;"));
        assert!(child.contains("consume(&__repair_frame)"));
        assert!(child.contains("__repair_frame.f48 = 2;\n    __repair_frame.f49 = 3;"));
        assert!(!child.contains("u32 sp40;"));
        assert!(variants(&cs(&child), &cs("init")).is_empty());
    }

    #[test]
    fn does_not_cross_an_initializer_or_require_an_unrelated_record() {
        let source = SOURCE.replace("register u8 mode;", "register u8 mode = next();");
        let children = variants(&cs(&source), &cs("init"));
        assert_eq!(children.len(), 2);
        for (_, child) in children {
            let s: String = child.iter().collect();
            assert!(s.find("} __repair_frame;").unwrap() < s.find("mode = next()").unwrap());
        }
        assert!(variants(&cs("void f(void) { int x; use(&x); }"), &cs("f")).is_empty());
    }
}
