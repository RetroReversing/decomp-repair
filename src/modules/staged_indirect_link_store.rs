//! Stage both pointer reads before an independent cursor assignment, when
//! that is the order in the target's linked-list store.

use super::arm_flow_kit::{line_indent, matching, units};
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{group, re};
use super::{cs, escape, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "staged_indirect_link_store",
    families: &["staged_indirect_link_store"],
    needs: &["source", "name", "asm"],
    order: 96,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const NUMBER: &str = r"(?:0[xX][0-9a-fA-F]+|[0-9]+)";

fn text(s: &[char]) -> String {
    s.iter().collect()
}

fn literal(s: &str) -> String {
    text(&escape(&cs(s)))
}

fn compact(s: &[char]) -> Vec<char> {
    s.iter().copied().filter(|c| !c.is_whitespace()).collect()
}

fn number(s: &[char]) -> Option<usize> {
    let s = text(s);
    s.strip_prefix("0x")
        .or_else(|| s.strip_prefix("0X"))
        .map_or_else(|| s.parse().ok(), |h| usize::from_str_radix(h, 16).ok())
}

fn witnessed(asm: &[char], left: usize, right: usize, cursor: usize, store: usize) -> bool {
    let access = re(&format!(r"^(\$\w+),\s*({NUMBER})\((\$\w+)\)$"));
    let add = re(&format!(r"^\$\w+,\s*(\$\w+),\s*({NUMBER})$"));
    super::target_call_arity_repairs::instructions(asm)
        .windows(4)
        .any(|w| {
            if !w
                .iter()
                .map(|(op, _)| op.as_str())
                .eq(["lw", "lw", "addiu", "sw"])
            {
                return false;
            }
            let (_, a) = &w[0];
            let (_, b) = &w[1];
            let (_, c) = &w[2];
            let (_, d) = &w[3];
            let (Some(l), Some(r), Some(next), Some(write)) = (
                access.match_at(a, 0),
                access.match_at(b, 0),
                add.match_at(c, 0),
                access.match_at(d, 0),
            ) else {
                return false;
            };
            group(a, &l, 3) == group(b, &r, 3)
                && group(a, &l, 3) == group(c, &next, 1)
                && group(a, &l, 1) == group(d, &write, 3)
                && group(b, &r, 1) == group(d, &write, 1)
                && number(group(a, &l, 2)) == Some(left)
                && number(group(b, &r, 2)) == Some(right)
                && number(group(c, &next, 2)) == Some(cursor)
                && number(group(d, &write, 2)) == Some(store)
        })
}

fn offset_store(root: &str) -> String {
    format!(
        "^{}({NUMBER}){}({NUMBER}){}({NUMBER}){}$",
        literal(&format!("*((void***)(((char*)(*((void**)(((char*){root})+")),
        literal("))))+"),
        literal(&format!("))=(void**)(*((void***)(((char*){root})+")),
        literal(")));")
    )
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let Some(close) = matching(clean, part.opening) else {
        return vec![];
    };
    let Some(top) = units(clean, part.opening + 1, close) else {
        return vec![];
    };
    if re(r"\b(?:link_read_left|link_read_right)\b")
        .search(clean, 0)
        .is_some()
    {
        return vec![];
    }
    let cursor = re(&format!(
        r"^do\{{({IDENT})=({IDENT})\+({NUMBER});\}}while\(0\);$"
    ));
    for pair in top.windows(2) {
        let (a, b) = pair[0];
        let (c, d) = pair[1];
        let step = compact(&clean[a..b]);
        let Some(set) = cursor.match_at(&step, 0) else {
            continue;
        };
        let local = text(group(&step, &set, 1));
        let root = text(group(&step, &set, 2));
        let cursor_offset = group(&step, &set, 3);
        if local == root
            || re(&format!(r"(?&)\s*\(*\s*{local}\b"))
                .search(part.body(), 0)
                .is_some()
        {
            continue;
        }
        if re(&format!(r"\b{local}\b"))
            .find_all(&clean[part.opening..a])
            .len()
            != 1
        {
            continue;
        }
        let store = compact(&clean[c..d]);
        let Some(m) = re(&offset_store(&root)).match_at(&store, 0) else {
            continue;
        };
        let left = group(&store, &m, 1);
        let dst = group(&store, &m, 2);
        let right = group(&store, &m, 3);
        let (Some(l), Some(r), Some(step), Some(out)) = (
            number(left),
            number(right),
            number(cursor_offset),
            number(dst),
        ) else {
            continue;
        };
        if !witnessed(asm, l, r, step, out) {
            continue;
        }
        let typ = re(&format!(r"^void\s*\*\s*{local}\s*;$"));
        let Some(&(decl, _)) = top[..]
            .iter()
            .take_while(|&&(x, _)| x < a)
            .find(|&&(x, y)| typ.match_at(&clean[x..y], 0).is_some())
        else {
            continue;
        };
        let raw = text(&source[a..d]);
        if raw.contains("/*") || raw.contains("//") {
            continue;
        }
        let indent = text(&line_indent(source, a));
        let ld = text(left);
        let rd = text(right);
        let step = text(cursor_offset);
        let dst = text(dst);
        let staged=format!(
            "link_read_left = *((void **) (((char *) {root}) + {ld}));\n{indent}link_read_right = *((void ***) (((char *) {root}) + {rd}));\n{indent}{local} = {root} + {step};\n{indent}*((void ***) (((char *) link_read_left) + {dst})) = link_read_right;"
        );
        let declaration =
            format!("void **link_read_right;\n{indent}void *link_read_left;\n{indent}");
        let result = edit(
            source,
            &[(decl, decl, cs(&declaration)), (a, d, cs(&staged))],
        );
        return vec![(cs(REPAIR_META.module), result)];
    }
    vec![]
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "staged_indirect_link_store.variants" => {
            let v = variants(&text(args[0]), &text(args[1]), &text(args[2]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC:&str="void f(void *node) {\n  void *cursor;\n  do {cursor = node + 12;} while (0);\n  *((void***)(((char*)(*((void**)(((char*)node)+0))))+4))=(void**)(*((void***)(((char*)node)+4)));\n  visit(cursor);\n}\n";
    const ASM: &str = "lw $v1, 0x0($s1)\nlw $v0, 0x4($s1)\naddiu $s0, $s1, 0xC\nsw $v0, 0x4($v1)\n";

    #[test]
    fn stages_both_original_pointer_types_around_the_cursor() {
        let result = variants(&cs(SRC), &cs("f"), &cs(ASM));
        assert_eq!(result.len(), 1);
        let s = text(&result[0].1);
        assert!(s.contains("link_read_left = *((void **) (((char *) node) + 0));\n  link_read_right = *((void ***) (((char *) node) + 4));\n  cursor = node + 12;"));
        assert!(s.contains("= link_read_right;"));
    }

    #[test]
    fn requires_target_proof_and_an_unescaped_cursor() {
        assert!(variants(&cs(SRC), &cs("f"), &cs(&ASM.replace("sw $v0", "sw $v1"))).is_empty());
        let escaped = SRC.replace("  do {", "  save(&cursor);\n  do {");
        assert!(variants(&cs(&escaped), &cs("f"), &cs(ASM)).is_empty());
    }
}
