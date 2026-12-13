//! Copy a masked count before its zero guard when the target copies it in the delay slot.
use super::csource::blank;
use super::entry_parameter_copy_repairs::after_declarations;
use super::integer_repair_support::{address_taken, edit, view, view_cached, View, IDENT};
use super::pattern_repairs::{close, group, re, re_m, slice, span, Edit};
use super::statement_scope_weight::statement_end;
use super::{cs, RustRepairMeta};
use std::collections::{BTreeMap, BTreeSet};

const FAMILY: &str = "guarded_count_copy";
const LIMIT: usize = 8;

type Text = Vec<char>;
type Span = (usize, usize);

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "asm", "header"],
    order: 250,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

#[derive(Clone)]
struct Guard {
    bound: String,
    gate: String,
    at: usize,
    copy: Span,
    uses: [usize; 2],
    gate_type: Span,
    indent: String,
}

fn positions(clean: &[char], word: &str, start: usize, end: usize) -> Vec<usize> {
    re(&format!(r"\b{word}\b"))
        .find_all(slice(clean, start, end))
        .iter()
        .map(|matched| start + matched[0].unwrap())
        .collect()
}

fn target_copies(asm: &[char]) -> usize {
    let text: String = asm.iter().collect();
    let lines = text
        .lines()
        .filter_map(|line| {
            let line = line.trim();
            let line = line
                .strip_prefix("/*")
                .and_then(|s| s.split_once("*/"))
                .map_or(line, |(_, body)| body.trim());
            let line = line
                .split_once(char::is_whitespace)
                .filter(|(address, _)| {
                    address.len() == 8 && address.bytes().all(|c| c.is_ascii_hexdigit())
                })
                .map_or(line, |(_, insn)| insn.trim());
            (!line.is_empty() && !line.starts_with('#')).then_some(line)
        })
        .collect::<Vec<_>>()
        .join("\n");
    let pattern = re_m(concat!(
        r"^andi[ \t]+(?P<gate>\$\w+),[ \t]*\$\w+,[ \t]*(?:0[xX]0*[fF][fF]|255)[ \t]*\n",
        r"(?:beqz[ \t]+(?P=gate)|beq[ \t]+(?P=gate),[ \t]*\$zero),[^\n]+\n",
        r"(?:move[ \t]+(?P<dst>\$\w+),[ \t]*(?P=gate)|",
        r"addu[ \t]+(?P<dst2>\$\w+),[ \t]*(?P=gate),[ \t]*\$zero)[ \t]*$",
    ));
    let lines = cs(&lines);
    pattern
        .find_all(&lines)
        .iter()
        .filter(|matched| {
            let gate = group(&lines, matched, pattern.names["gate"]);
            ["dst", "dst2"]
                .into_iter()
                .filter_map(|name| {
                    let capture = pattern.names[name];
                    matched[2 * capture].map(|_| group(&lines, matched, capture))
                })
                .any(|destination| destination != gate && destination != cs("$zero"))
        })
        .count()
}

fn controls_are_forward(clean: &[char], start: usize, end: usize) -> bool {
    let body = slice(clean, start, end);
    let labels = re_m(&format!(r"^[ \t]*({IDENT})[ \t]*:(?!:)")).find_all(body);
    let goto = re(&format!(r"\bgoto[ \t]+({IDENT})\s*;"));
    let gotos = goto.find_all(body);
    if gotos.len() != re(r"\bgoto\b").find_all(body).len() {
        return false;
    }
    gotos.iter().all(|jump| {
        let target = group(body, jump, 1);
        let entries: Vec<_> = labels
            .iter()
            .filter(|entry| group(body, entry, 1) == target)
            .collect();
        matches!(entries.as_slice(), [entry] if span(entry, 0).0 > span(jump, 0).1)
    })
}

fn discover(part: &View) -> Vec<Guard> {
    let clean = &part.clean;
    let start = part.opening + 1;
    let end = part.end - 1;
    let body = slice(&clean, start, end);
    if re(r"\b(?:asm|__asm|__asm__|setjmp|longjmp|switch)\b")
        .search(body, 0)
        .is_some()
        || !controls_are_forward(&clean, start, end)
    {
        return vec![];
    }
    let declarations = after_declarations(&clean, start, end);
    let declarations = slice(&clean, start, declarations);
    let loops: Vec<_> = re(r"\b(?:do|for|while)\b")
        .find_all(body)
        .iter()
        .map(|token| {
            let opening = start + span(token, 0).0;
            let stop = statement_end(&clean, opening, end)
                .ok()
                .flatten()
                .unwrap_or(end);
            (opening, stop)
        })
        .collect();
    let pattern = re_m(&format!(
        r"^(?P<indent>[ \t]*)(?P<gate>{IDENT})\s*=\s*{IDENT}\s*&\s*(?:0[xX]0*[fF][fF]|255)\s*;[ \t]*\n(?P<test>[ \t]*if\s*\(\s*(?P=gate)\s*!=\s*0\s*\)\s*\{{)",
    ));
    let mut guards = vec![];
    for matched in pattern.find_all(body) {
        let gate: String = group(body, &matched, pattern.names["gate"])
            .iter()
            .collect();
        let indent: String = group(body, &matched, pattern.names["indent"])
            .iter()
            .collect();
        let at = start + span(&matched, pattern.names["test"]).0;
        if loops
            .iter()
            .any(|&(opening, stop)| opening < at && at < stop)
        {
            continue;
        }
        let opening = start + span(&matched, 0).1 - 1;
        let Some(stop) = close(&clean, opening, '{', '}') else {
            continue;
        };
        if stop > end
            || re(r"\b(?:goto|case|default)\b|\b[A-Za-z_]\w*\s*:(?!:)")
                .search(slice(&clean, opening + 1, stop - 1), 0)
                .is_some()
        {
            continue;
        }
        let copy_start = after_declarations(&clean, opening + 1, stop - 1);
        let copy_re = re(&format!(
            r"[ \t]*\n(?:[ \t]*\n)*(?P<line>[ \t]*(?P<bound>{IDENT})[ \t]*=[ \t]*{gate}[ \t]*;[ \t]*\n)"
        ));
        let from_copy = slice(&clean, copy_start, stop - 1);
        let Some(copy) = copy_re.match_at(from_copy, 0) else {
            continue;
        };
        let bound: String = group(from_copy, &copy, copy_re.names["bound"])
            .iter()
            .collect();
        if bound == gate
            || positions(body, &gate, 0, body.len()).len() != 4
            || address_taken(body, &cs(&bound))
            || re(&format!(r"(?&)\s*(?:\(\s*)+{bound}\b"))
                .search(body, 0)
                .is_some()
        {
            continue;
        }
        let gate_decl = re_m(&format!(r"^[ \t]*(?P<type>[su]32)[ \t]+{gate}[ \t]*;"));
        let found = gate_decl.find_all(declarations);
        let [gate_decl_match] = found.as_slice() else {
            continue;
        };
        let gate_type = span(gate_decl_match, gate_decl.names["type"]);
        let bound_decl = re_m(&format!(
            r"^[ \t]*s32[ \t]+(?:{IDENT}[ \t]*,[ \t]*)*{bound}(?:[ \t]*,[ \t]*{IDENT})*[ \t]*;"
        ));
        if bound_decl.find_all(declarations).len() != 1 {
            continue;
        }
        let next = copy_start + span(&copy, 0).1;
        let loop_end = re(&format!(
            r"\}}\s*while\s*\(\s*{IDENT}\s*<\s*(?P<read>{bound})\s*\)\s*;"
        ));
        let Some(read) = loop_end.search(slice(&clean, next, stop - 1), 0) else {
            continue;
        };
        let uses = [
            copy_start + span(&copy, copy_re.names["bound"]).0,
            next + span(&read, loop_end.names["read"]).0,
        ];
        if positions(&clean, &bound, opening + 1, stop - 1).as_slice() != uses {
            continue;
        }
        let copy = (copy_start + span(&copy, copy_re.names["line"]).0, next);
        if slice(&part.source, copy.0, copy.1) != slice(&clean, copy.0, copy.1) {
            continue;
        }
        guards.push(Guard {
            bound,
            gate,
            at,
            copy,
            uses,
            gate_type: (start + gate_type.0, start + gate_type.1),
            indent,
        });
    }

    let mut grouped: BTreeMap<String, Vec<Guard>> = BTreeMap::new();
    for guard in guards {
        grouped.entry(guard.bound.clone()).or_default().push(guard);
    }
    grouped
        .into_values()
        .filter(|group| {
            // Beyond the first guard every read of the carrier is preceded by its own guard-local definition.
            // In particular, the old carrier is never read on an empty edge, even when another guard reuses it.
            let allowed: BTreeSet<_> = group.iter().flat_map(|guard| guard.uses).collect();
            let prior = positions(&clean, &group[0].bound, start, group[0].at);
            let root_only = prior.into_iter().all(|pos| {
                let depth = slice(&clean, start, pos)
                    .iter()
                    .fold(0i32, |depth, &ch| match ch {
                        '{' => depth + 1,
                        '}' => depth - 1,
                        _ => depth,
                    });
                depth == 0
            });
            root_only
                && positions(&clean, &group[0].bound, group[0].at, end)
                    .into_iter()
                    .collect::<BTreeSet<_>>()
                    == allowed
        })
        .flatten()
        .collect()
}

pub fn variants(
    source: &[char],
    name: &[char],
    asm: &[char],
    header: &[char],
) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let guards = view_cached(&part, "guarded_count_copy.discover", || discover(&part));
    if guards.is_empty() || guards.len() > LIMIT || target_copies(asm) < guards.len() {
        return vec![];
    }
    let mut outside = part.clean[..part.opening].to_vec();
    outside.push('\n');
    outside.extend_from_slice(&part.clean[part.end..]);
    outside.push('\n');
    outside.extend(blank(header));
    // A macro can hide a jump or the opening or closing edge of a loop from the source scan.
    let logical_lines = String::from_iter(outside.iter())
        .replace("\\\r\n", "")
        .replace("\\\n", "");
    let outside = cs(&logical_lines);
    let opaque_control = logical_lines
        .lines()
        .filter_map(|line| {
            let directive = line.trim_start().strip_prefix('#')?.trim_start();
            let (keyword, rest) = directive.split_once(char::is_whitespace)?;
            (keyword == "define").then_some(rest)
        })
        .any(|definition| {
            let tokens = cs(definition);
            re(r"\b(?:goto|setjmp|longjmp|switch|do|for|while)\b")
                .search(&tokens, 0)
                .is_some()
                || definition.bytes().filter(|&c| c == b'{').count()
                    != definition.bytes().filter(|&c| c == b'}').count()
        });
    if opaque_control
        || re(r"##|#\s*include\b").search(&outside, 0).is_some()
        || guards.iter().any(|guard| {
            [&guard.gate, &guard.bound]
                .iter()
                .any(|name| !positions(&outside, name, 0, outside.len()).is_empty())
        })
    {
        return vec![];
    }
    let edits = |guard: &Guard| -> [Edit; 3] {
        // Keep the test on the mask rather than the copied limit, so the real copy can fill the branch slot.
        let assignment = format!("{}{} = (s16){};\n", guard.indent, guard.bound, guard.gate);
        [
            (guard.at, guard.at, cs(&assignment)),
            (guard.copy.0, guard.copy.1, vec![]),
            (guard.gate_type.0, guard.gate_type.1, cs("u32")),
        ]
    };
    let mut children: Vec<_> = guards
        .iter()
        .map(|guard| (cs(FAMILY), edit(source, &edits(guard))))
        .collect();
    if guards.len() > 1 {
        let all: Vec<_> = guards.iter().flat_map(edits).collect();
        children.push((cs(FAMILY), edit(source, &all)));
    }
    children
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "guarded_count_copy.variants" => Some(list(
            &variants(&text(a[0]), &text(a[1]), &text(a[2]), &text(a[3])),
            |(f, t)| tuple(&[s(f), s(t)]),
        )),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ASM: &str = "/* 0 */ andi $v0, $t6, 0xff\nbeqz $v0, .L_skip\nmove $t2, $v0\n";
    const SOURCE: &str = r#"void f(s32 a, s32 b) {
    s32 count;
    s32 gate;
    s32 bound, i;
    bound = b;
    use(bound);
    if (b != 0) {
        gate = a & 0xff;
        if (gate != 0) {
            s32 row;
            bound = gate;
            i = 0;
            do {
                row = i;
                use(row);
                ++i;
            } while (i < bound);
        }
    } else {
        goto done;
    }
done:
    use(a);
}"#;

    fn children(source: &str, asm: &str, header: &str) -> Vec<String> {
        variants(&cs(source), &cs("f"), &cs(asm), &cs(header))
            .into_iter()
            .map(|(_, code)| code.iter().collect())
            .collect()
    }

    #[test]
    fn keeps_guard_on_the_mask_and_preserves_the_source_types_and_scope() {
        let generated = children(SOURCE, ASM, "");
        assert_eq!(generated.len(), 1);
        let result = &generated[0];
        assert!(result.contains("    u32 gate;\n    s32 bound, i;"));
        assert!(result.contains("        gate = a & 0xff;\n        bound = (s16)gate;\n        if (gate != 0) {\n            s32 row;\n            i = 0;"));
        assert!(result.contains("} while (i < bound);"));
        assert!(result.contains("goto done;\n"));
    }

    #[test]
    fn preserves_work_after_the_counted_loop() {
        let source = SOURCE.replace(
            "} while (i < bound);",
            "} while (i < bound);\n            use(b);",
        );
        let generated = children(&source, ASM, "");
        assert_eq!(generated.len(), 1);
        assert!(generated[0].contains("} while (i < bound);\n            use(b);"));
    }

    #[test]
    fn offers_each_guard_and_the_combination_when_later_uses_are_also_guarded() {
        let source = SOURCE
            .replace("    s32 gate;", "    s32 gate;\n    s32 gate2;")
            .replace(
                "    use(a);",
                concat!(
                    "    gate2 = b & 255;\n",
                    "    if (gate2 != 0) {\n",
                    "        bound = gate2;\n",
                    "        i = 0;\n",
                    "        do { ++i; } while (i < bound);\n",
                    "    }\n",
                    "    use(a);",
                ),
            );
        assert!(children(&source, ASM, "").is_empty());
        let asm = format!(
            "{ASM}80000200 andi $v0, $t6, 255\nbeq $v0, $zero, .L_end\naddu $t2, $v0, $zero\n"
        );
        let generated = children(&source, &asm, "");
        assert_eq!(generated.len(), 3);
        assert!(generated
            .last()
            .unwrap()
            .contains("    bound = (s16)gate2;\n    if (gate2 != 0)"));
        assert!(generated
            .last()
            .unwrap()
            .contains("        bound = (s16)gate;\n        if (gate != 0)"));
    }

    #[test]
    fn rejects_uses_on_the_skipping_path_and_old_value_backedges() {
        let bypass = SOURCE.replace("done:\n    use(a);", "done:\n    use(bound);");
        let unspaced_compare = SOURCE.replace("done:\n    use(a);", "done:\n    use(a>bound);");
        let visible = SOURCE
            .replace("    use(bound);", "    start:\n    use(bound);")
            .replace("goto done;", "goto start;");
        let loop_read = SOURCE
            .replace("    use(bound);", "    while (b) {\n    use(bound);")
            .replace("done:\n    use(a);", "done:\n    use(a);\n    }");
        for negative in [bypass, unspaced_compare, visible, loop_read] {
            assert!(children(&negative, ASM, "").is_empty(), "{negative}");
        }
    }

    #[test]
    fn rejects_incoming_labels_shadowing_address_escape_and_unknown_macros() {
        let incoming = SOURCE
            .replace("            do {", "        enter:\n            do {")
            .replace("goto done;", "goto enter;");
        let shadow = SOURCE.replace(
            "        gate = a",
            "        volatile s32 unrelated = 0, bound = 3;\n        gate = a",
        );
        let escaped = SOURCE.replace("use(bound);", "use(&(bound));");
        let mask = SOURCE.replace("a & 0xff", "a & 0xffff");
        let gate_used = SOURCE.replace("row = i;", "row = i + gate;");
        for negative in [incoming, shadow, escaped, mask, gate_used] {
            assert!(children(&negative, ASM, "").is_empty(), "{negative}");
        }
        for header in [
            "#define use(x) output(bound)",
            "#define JOIN(a,b) a ## b",
            "#include <unknown.h>",
            "#define RESTART goto start",
            "#define START while (1) {",
            "#define REPEAT(x) do { x; } while (a)",
        ] {
            assert!(children(SOURCE, ASM, header).is_empty(), "{header}");
        }
        assert!(children(
            SOURCE,
            "andi $v0, $t6, 0xff\nbnel $v0, $zero, .L_skip\nmove $t2, $v0",
            ""
        )
        .is_empty());
        assert!(children(
            SOURCE,
            "andi $v0, $t6, 0xff\nbeqz $v0, .L_skip\nmove $t2, $a0",
            ""
        )
        .is_empty());
    }
}
