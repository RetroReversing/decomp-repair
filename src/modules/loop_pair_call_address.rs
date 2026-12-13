//! Hold a global address shared by two calls to the same callee in a loop.
//! A named preheader pointer can give SN GCC one address to keep across calls.

use super::csource::find;
use super::integer_repair_support::{edit, view, IDENT};
use super::loop_address_hoist_repairs::loops_of;
use super::pattern_repairs::{finditer, group, re, re_m, rstrip, span};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "loop_pair_call_address",
    families: &["loop_pair_call_address"],
    needs: &["source", "name"],
    order: 96,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn text(s: &[char]) -> String {
    s.iter().collect()
}

fn earlier_initializer(
    clean: &[char],
    opening: usize,
    line: usize,
    indent: &[char],
) -> Option<usize> {
    let newline = line.checked_sub(1)?;
    let previous = clean[opening..newline].iter().rposition(|&c| c == '\n')? + opening + 1;
    let before = rstrip(&clean[opening..previous]).last();
    if !matches!(before, Some(';' | '{' | '}')) {
        return None;
    }
    let previous_text = clean[previous..newline].strip_prefix(indent)?;
    let assignment = re(&format!(
        r"^{IDENT}[ \t]*=[ \t]*-?(?:0[xX][0-9a-fA-F]+|[0-9]+)[uU]?[ \t]*;[ \t]*$"
    ));
    assignment.match_at(previous_text, 0).map(|_| previous)
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let Some((start, _)) = find(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let declarations_at = part.opening + 1;
    let declarations = re_m(&format!(
        r"^[ \t]*extern[ \t]+({IDENT})[ \t]+({IDENT})[ \t]*;"
    ));
    let externs = finditer(&declarations, clean, 0, start);
    let mut out = Vec::new();
    let calls = re(&format!(
        r"\b({IDENT})\s*\(\s*{IDENT}\s*,\s*((?&)\s*({IDENT}))\s*\)"
    ));
    for (loop_start, loop_end) in loops_of(clean, part.opening, part.end) {
        let Some(line) = clean[..loop_start]
            .iter()
            .rposition(|&c| c == '\n')
            .map(|at| at + 1)
        else {
            continue;
        };
        let indent = &source[line..loop_start];
        if indent.iter().any(|&c| c != ' ' && c != '\t')
            || !matches!(
                rstrip(&clean[part.opening..line]).last(),
                Some(';' | '{' | '}')
            )
        {
            continue;
        }

        // A jump from outside the loop could otherwise bypass the new
        // pointer assignment. Internal retry/skip labels stay eligible.
        let label = re_m(&format!(r"^[ \t]*({IDENT})\s*:(?!:)"));
        let switch_label = re(r"\b(?:case|default)\b");
        if switch_label
            .search(&clean[loop_start..loop_end], 0)
            .is_some()
            || finditer(&label, clean, loop_start, loop_end)
                .iter()
                .any(|m| {
                    let name = text(group(clean, m, 1));
                    let jump = re(&format!(r"\bgoto\s+{name}\s*;"));
                    jump.search(&clean[part.opening..loop_start], 0).is_some()
                        || jump.search(&clean[loop_end..part.end], 0).is_some()
                })
        {
            continue;
        }
        let uses = finditer(&calls, clean, loop_start, loop_end);
        for external in &externs {
            let ty = text(group(clean, external, 1));
            let symbol = text(group(clean, external, 2));
            let pair: Vec<_> = uses
                .iter()
                .filter(|m| text(group(clean, m, 3)) == symbol)
                .collect();
            if pair.len() != 2 || group(clean, pair[0], 1) != group(clean, pair[1], 1) {
                continue;
            }

            // A local or parameter of the same name would make the preheader
            // address resolve differently from an address inside the loop.
            let shadow = re(&format!(r"\b{IDENT}[ \t]+(?:\*[ \t]*)*{symbol}\s*[,);=\[]"));
            let pointer = format!("held_{symbol}");
            let collision = re(&format!(r"\b{pointer}\b"));
            if shadow.search(&clean[start..part.end], 0).is_some()
                || collision.search(clean, 0).is_some()
            {
                continue;
            }

            let declaration = (
                declarations_at,
                declarations_at,
                cs(&format!("\n    {ty} *{pointer};")),
            );
            let assignment = cs(&format!("{}{pointer} = &{symbol};\n", text(indent)));
            let updates: Vec<_> = pair
                .into_iter()
                .map(|call| {
                    let (a, b) = span(call, 2);
                    (a, b, cs(&pointer))
                })
                .collect();
            // Initializer order can choose which pseudos get the available
            // saved registers. Try both sides of an independent literal set.
            let earlier = earlier_initializer(clean, part.opening, line, indent);
            for anchor in earlier.into_iter().chain([line]) {
                let mut edits = vec![declaration.clone(), (anchor, anchor, assignment.clone())];
                edits.extend(updates.iter().cloned());
                out.push((cs(REPAIR_META.module), edit(source, &edits)));
                if out.len() == 8 {
                    return out;
                }
            }
        }
    }
    out
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "loop_pair_call_address.variants" => {
            let v = variants(&text(args[0]), &text(args[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const INPUT: &str = "extern s32 table;
void f(s32 n, void *a, void *b) {
    if (n) {
        do {
            if (!scan(a, &table)) {
                scan(b, &table);
            }
        } while (--n);
    }
}
";

    fn children(src: &str) -> Vec<(Vec<char>, Vec<char>)> {
        variants(&cs(src), &cs("f"))
    }

    #[test]
    fn holds_one_address_for_both_lookups() {
        let out = children(INPUT);
        assert_eq!(out.len(), 1);
        let code = text(&out[0].1);
        assert!(code.contains("s32 *held_table;"));
        assert!(code.contains("        held_table = &table;\n        do {"));
        assert!(code.contains("scan(a, held_table)"));
        assert!(code.contains("scan(b, held_table)"));
    }

    #[test]
    fn tries_both_sides_of_a_plain_initializer() {
        let src = INPUT.replace("        do {", "        n = 3;\n        do {");
        let out = children(&src);
        assert_eq!(out.len(), 2);
        assert!(text(&out[0].1).contains("held_table = &table;\n        n = 3;"));
        assert!(text(&out[1].1).contains("n = 3;\n        held_table = &table;"));
        let src = INPUT.replace(
            "        do {",
            "        if (n)\n        n = 3;\n        do {",
        );
        assert_eq!(children(&src).len(), 1);
    }

    #[test]
    fn leaves_unrelated_calls_or_shadowed_objects_alone() {
        assert!(children(&INPUT.replace("scan(b", "again(b")).is_empty());
        assert!(
            children(&INPUT.replace("        do {", "        do {\n            s32 table;"))
                .is_empty()
        );
        assert!(
            children(&INPUT.replace("        do {", "        if (n)\n            do {")).is_empty()
        );
    }
}
