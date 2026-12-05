//! Fence a chained phase-byte increment after a switch before writing the byte back.
//! On one SN GCC -O1 record-fill tail, the single-statement scope restores the
//! target's scratch register without changing the assignment or store order.
use super::csource::blank;
use super::integer_repair_support::{view, IDENT};
use super::pattern_repairs::{group, re};
use super::statement_across_call::statements;
use super::{cs, escape, RustRepairMeta};

const FAMILY: &str = "fenced_byte_increment_chain";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 159,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let Some(items) = statements(clean, part.opening + 1, part.end - 1) else { return vec![] };
    let increment = re(&format!(r"^({IDENT})\s*=\s*\(\s*({IDENT})\s*=\s*({IDENT})\s*\+\s*1\s*\)\s*;\Z"));
    let switch = re(r"^switch\s*\(");
    let clean_header = blank(header);
    for window in items.windows(4) {
        let [(before, before_end, true), (start, end, false), (store, store_end, false), (guard, guard_end, true)] = window else {
            continue;
        };
        if switch.match_at(&clean[*before..*before_end], 0).is_none() {
            continue;
        }
        let text = &clean[*start..*end];
        let Some(hit) = increment.match_at(text, 0) else { continue };
        let outer = group(text, &hit, 1);
        let inner = group(text, &hit, 2);
        let byte = group(text, &hit, 3);
        if outer == inner || outer == byte || inner == byte {
            continue;
        }
        let outer: String = escape(outer).into_iter().collect();
        let byte: String = escape(byte).into_iter().collect();
        let declaration = re(&format!(r"\bextern\s+(?:u8|unsigned\s+char)\s+{byte}\s*;"));
        if declaration.search(&clean[..part.opening], 0).is_none() && declaration.search(&clean_header, 0).is_none() {
            continue;
        }
        let writeback = re(&format!(r"^{byte}\s*=\s*{outer}\s*;\Z"));
        if writeback.match_at(&clean[*store..*store_end], 0).is_none() {
            continue;
        }
        let reset = re(&format!(r"^if\s*\(\s*{outer}\s*>=\s*(?:0[xX][0-9a-fA-F]+|[0-9]+)\s*\)\s*{byte}\s*=\s*0\s*;\Z"));
        if reset.match_at(&clean[*guard..*guard_end], 0).is_none() {
            continue;
        }
        let mut wrapped = cs("do { ");
        wrapped.extend_from_slice(&source[*start..*end]);
        wrapped.extend(cs(" } while (0);"));
        let mut child = source.to_vec();
        child.splice(*start..*end, wrapped);
        return vec![(cs(FAMILY), child)];
    }
    vec![]
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    if name != "fenced_byte_increment_chain.variants" {
        return None;
    }
    let result = variants(&text(args[0]), &text(args[1]), &text(args.get(2).copied().unwrap_or("")));
    Some(list(&result, |(family, child)| tuple(&[s(family), s(child)])))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "void f(void) {\n u8 next;\n int value;\n switch (phase) { case 0: value = 1; break; }\n next = (value = phase + 1); phase = next;\n if (next >= 0x1D) phase = 0;\n}";

    fn children(source: &str, header: &str) -> Vec<String> {
        variants(&cs(source), &cs("f"), &cs(header)).into_iter()
            .map(|(_, child)| child.into_iter().collect()).collect()
    }

    #[test]
    fn fences_only_the_chained_assignment() {
        let output = children(SOURCE, "extern unsigned char phase;");
        assert_eq!(output, [SOURCE.replace("next = (value = phase + 1);", "do { next = (value = phase + 1); } while (0);")]);
        assert!(children(&output[0], "extern u8 phase;").is_empty());
    }

    #[test]
    fn requires_the_switch_byte_and_matching_writeback() {
        assert!(children(SOURCE, "extern unsigned short phase;").is_empty());
        assert!(children(&SOURCE.replace("phase = next;", "phase = value;"), "extern u8 phase;").is_empty());
        assert!(children(&SOURCE.replace("phase = 0;", "other = 0;"), "extern u8 phase;").is_empty());
        assert!(children(&SOURCE.replace("switch (phase)", "if (phase)").replace("case 0:", "").replace("break;", ""), "extern u8 phase;").is_empty());
    }
}
