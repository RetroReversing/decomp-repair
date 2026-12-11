//! Reuse a sign-extended loop index in its sentinel test.
//!
//! The loop already puts an unsigned halfword in the high half of a signed
//! word. Testing the arithmetic right shift of that word allows MIPS GCC to
//! carry the same value from the test to the next iteration's address.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close, finditer, group, re, span};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "signed_loop_index_guard",
    families: &["signed_loop_index_guard"],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn follows_statement(text: &[char], start: usize) -> bool {
    matches!(
        text[..start].iter().rev().find(|c| !c.is_whitespace()),
        Some(';' | '{' | '}')
    )
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let carrier_write = format!(
        r"({IDENT})\s*=\s*\(s32\)\s*\(\s*\(u32\)\s*({IDENT})\s*<<\s*(?:16|0[xX]10)\s*\)\s*;"
    );
    let head = re(&format!(
        r"\b{carrier_write}\s*while\s*\(\s*(\(s16\)\s*\2\b)\s*!\s*=\s*-?(?:0[xX][0-9a-fA-F]+|[0-9]+)\s*\)\s*\{{"
    ));
    let mut children = Vec::new();
    for hit in finditer(&head, clean, part.opening + 1, part.end) {
        let (start, end) = span(&hit, 0);
        if !follows_statement(clean, start) {
            continue;
        }
        let Some(close) = close(clean, end - 1, '{', '}') else {
            continue;
        };
        let text = |number| group(clean, &hit, number).iter().collect::<String>();
        let carrier = text(1);
        let index = text(2);
        // Both local types and a dominating update at the bottom are required.
        // Continue can jump over the update.
        let declarations = &clean[part.opening + 1..start];
        let signed = re(&format!(r"\bs32\s+{carrier}\s*;"));
        let narrow = re(&format!(r"\bu16\s+{index}\s*;"));
        let body = &clean[end..close - 1];
        let update = re(&format!(
            r"\b{carrier}\s*=\s*\(s32\)\s*\(\s*\(u32\)\s*{index}\s*<<\s*(?:16|0[xX]10)\s*\)\s*;\s*\Z"
        ));
        if signed.search(declarations, 0).is_none()
            || narrow.search(declarations, 0).is_none()
            || !update
                .search(body, 0)
                .is_some_and(|m| follows_statement(clean, end + span(&m, 0).0))
            || re(r"\bcontinue\b").search(body, 0).is_some()
        {
            continue;
        }
        let (guard_start, guard_end) = span(&hit, 3);
        children.push((
            cs(REPAIR_META.module),
            edit(
                source,
                &[(guard_start, guard_end, cs(&format!("({carrier} >> 16)")))],
            ),
        ));
    }
    children
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "signed_loop_index_guard.variants" => {
            let children = variants(&text(args[0]), &text(args[1]));
            Some(list(&children, |(family, child)| {
                tuple(&[s(family), s(child)])
            }))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "void visit(void) {
    s32 shifted;
    u16 index;
    index = first;
    shifted = (s32)((u32)index << 16);
    while ((s16)index != -2) {
        visit_row(shifted >> 16);
        index = rows[(s16)index].next;
        shifted = (s32)((u32)index << 16);
    }
}";

    #[test]
    fn reuses_the_shifted_index_in_the_sentinel_test() {
        let children = variants(&cs(SOURCE), &cs("visit"));
        assert_eq!(
            children,
            vec![(
                cs(REPAIR_META.module),
                cs(&SOURCE.replace("while ((s16)index != -2)", "while ((shifted >> 16) != -2)"))
            )]
        );
    }

    #[test]
    fn skips_a_conditional_carrier_update() {
        let source = SOURCE.replace(
            "        shifted = (s32)",
            "        if (skip) shifted = (s32)",
        );
        assert!(variants(&cs(&source), &cs("visit")).is_empty());
    }

    #[test]
    fn skips_a_loop_that_can_bypass_the_carrier_update() {
        let source = SOURCE.replace("index = rows", "if (skip) continue;\n        index = rows");
        assert!(variants(&cs(&source), &cs("visit")).is_empty());
    }
}
