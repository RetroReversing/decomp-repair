//! Fold two consecutive byte-address assignments into one sum of two scaled indices and an integer base.
//! The explicit order can steer the addition schedule on 32-bit MIPS without adding another live local.
use super::csource::{blank, find};
use super::integer_repair_support::{edit, IDENT};
use super::pattern_repairs::{finditer, group, re, span};
use super::register_repairs::unwrap;
use super::{cs, RustRepairMeta};

const FAMILY: &str = "scaled_address_reassociation";
const LIMIT: usize = 4;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "scaled_address_reassociation",
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 86,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some((start, end)) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let function = &clean[start..end];
    let Some(opening) = function.iter().position(|&c| c == '{') else { return vec![] };
    if function.contains(&'#') || re(r"\b(?:volatile|asm|__asm__)\b").search(&clean, 0).is_some() {
        return vec![];
    }

    let product = format!(r"{IDENT}\s*\*\s*(?:0[xX][0-9a-fA-F]+|[0-9]+)");
    let scaled = format!(r"(?:\(\s*{product}\s*\)|{product})");
    let cast = r"\(\s*void\s*\*\s*\)\s*";
    let byte_ptr = r"(?:unsigned\s+char|signed\s+char|char|u8|s8)\s*\*";
    let pair = re(&format!(
        r"(?<=[;{{])(?P<lead>\s*)(?P<addr>{IDENT})\s*=\s*{cast}\(\s*(?P<col>{scaled})\s*\)\s*;(?P<gap>\s*)\s*(?P=addr)\s*=\s*{cast}\(\s*\(\s*{byte_ptr}\s*\)\s*(?P=addr)\s*\+\s*\(\s*s32\s*\)\s*\(\s*(?P<row>{scaled})\s*\+\s*(?P<base>{IDENT})\s*\)\s*\)\s*;"
    ));
    let mut out = Vec::new();
    for hit in finditer(&pair, &clean, start + opening + 1, end) {
        let (lo, hi) = span(&hit, 0);
        // Keep comments and other masked text rather than discarding them with either statement.
        if source[lo..hi] != clean[lo..hi] {
            continue;
        }
        let capture = |key| group(&clean, &hit, pair.names[key]);
        let addr: String = capture("addr").iter().collect();
        let base: String = capture("base").iter().collect();
        if addr == base
            || re(&format!(r"\bvoid\s*\*\s*{addr}\s*;")).search(&function[opening..], 0).is_none()
            || re(&format!(r"\b{byte_ptr}\s*{base}\s*(?=[;,)])")).search(function, 0).is_none()
            || re(&format!(r"\b{addr}\b")).search(capture("row"), 0).is_some()
        {
            continue;
        }
        let col: String = unwrap(capture("col")).into_iter().collect();
        let row: String = unwrap(capture("row")).into_iter().collect();
        let gap = capture("gap");
        let lead: String = if gap.contains(&'\n') { gap } else { capture("lead") }.iter().collect();
        let assignment = format!("{lead}{addr} = (void *)((s32)(({col}) + ({row}) + (s32){base}));");
        out.push((cs(FAMILY), edit(source, &[(lo, hi, cs(&assignment))])));
        if out.len() == LIMIT {
            break;
        }
    }
    out
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    match (name, args) {
        ("scaled_address_reassociation.variants", [source, name]) => {
            let children = variants(&text(source), &text(name));
            Some(list(&children, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "void draw(int x, int y) {\n    char *base;\n    void *slot;\n    base = choose(); slot = (void *)((x * 4));\n    slot = (void *)((char *)slot + (s32)((y * 32) + base));\n    use(slot);\n}\n";

    #[test]
    fn folds_scaled_indices_before_adding_the_byte_base() {
        let expected = "void draw(int x, int y) {\n    char *base;\n    void *slot;\n    base = choose();\n    slot = (void *)((s32)((x * 4) + (y * 32) + (s32)base));\n    use(slot);\n}\n";
        assert_eq!(variants(&cs(SOURCE), &cs("draw")), vec![(cs(FAMILY), cs(expected))]);
    }

    #[test]
    fn declines_intervening_code_comments_and_different_base_types() {
        for changed in [
            SOURCE.replace("slot = (void *)((char *)slot", "use(slot); slot = (void *)((char *)slot"),
            SOURCE.replace("slot = (void *)((char *)slot", "/* retained note */ slot = (void *)((char *)slot"),
            SOURCE.replace("char *base;", "int *base;"),
            SOURCE.replace("(y * 32)", "(touch(y) * 32)"),
        ] {
            assert!(variants(&cs(&changed), &cs("draw")).is_empty(), "{changed}");
        }
    }
}
