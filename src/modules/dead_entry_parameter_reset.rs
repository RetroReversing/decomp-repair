//! Remove a dead entry reset of a copied by-value input.

use super::arm_flow_kit::{matching, units};
use super::integer_repair_support::{edit, IDENT};
use super::operand_lifetime_repairs::visible;
use super::pattern_repairs::{group, re, re_m, Edit};
use super::target_call_arity_repairs::instructions;
use super::{cs, RustRepairMeta};

type Text = Vec<char>;
type Bounds = (usize, usize);

const FAMILY: &str = "dead_entry_parameter_reset";
const WORD: &str = r"(?:s32|int|signed\s+int)";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "asm", "header"],
    order: 96,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

struct Assignment {
    destination: String,
    source: String,
    range: Bounds,
}

fn string(text: &[char]) -> String {
    text.iter().collect()
}

fn saved_inputs(asm: &[char]) -> [bool; 4] {
    let mut result = [false; 4];
    let rows = instructions(asm);
    for (op, args) in rows.iter().take(16) {
        if op.starts_with('b') || op.starts_with('j') {
            break;
        }
        if !matches!(op.as_str(), "addu" | "or" | "move") {
            continue;
        }
        let shape = if op == "move" {
            r"^\$s[0-7],\s*\$a([0-3])$"
        } else {
            r"^\$s[0-7],\s*\$a([0-3]),\s*\$zero$"
        };
        if let Some(hit) = re(shape).match_at(args, 0) {
            let register = group(args, &hit, 1)[0] as usize - '0' as usize;
            result[register] = true;
        }
    }
    result
}

fn whole_line(source: &[char], (lo, hi): Bounds) -> Option<Edit> {
    let start = source[..lo].iter().rposition(|&ch| ch == '\n')? + 1;
    let end = hi + source[hi..].iter().position(|&ch| ch == '\n')?;
    (source[start..lo]
        .iter()
        .chain(&source[hi..end])
        .all(|c| c.is_whitespace()))
    .then_some((start, end + 1, vec![]))
}

fn safe_type_alias(context: &[char]) -> bool {
    let typedefs = re(r"\btypedef\b[^;]*\bs32\s*;").find_all(context);
    let standard = re(r"^typedef\s+(?:signed\s+)?int\s+s32\s*;$");
    !typedefs.is_empty()
        && typedefs
            .iter()
            .all(|m| standard.match_at(group(context, m, 0), 0).is_some())
}

fn macro_mentions(context: &[char], name: &str) -> bool {
    let directives = re_m(r"^[ \t]*#[^\n]*");
    let use_name = re(&format!(r"\b{name}\b|##|\\[ \t]*$"));
    directives
        .find_all(context)
        .iter()
        .any(|m| use_name.search(group(context, m, 0), 0).is_some())
        || re_m(r"^[ \t]*#[ \t]*define[ \t]+s32\b")
            .search(context, 0)
            .is_some()
}

pub fn variants(
    source: &[char],
    name: &[char],
    asm: &[char],
    header: &[char],
) -> Vec<(Text, Text)> {
    let Some((part, context)) = visible(source, name, header) else {
        return vec![];
    };
    let Some(close) = matching(&part.clean, part.opening) else {
        return vec![];
    };
    let base = part.opening + 1;
    let body = &part.clean[base..close];
    if re(r"\b(?:goto|volatile|_Atomic|__asm|__asm__)\b")
        .search(body, 0)
        .is_some()
        || super::arm_flow_kit::has_label(body, 0, body.len())
    {
        return vec![];
    }
    let saved = saved_inputs(asm);
    if !saved.contains(&true) {
        return vec![];
    }
    let Some(statements) = units(body, 0, body.len()) else {
        return vec![];
    };
    let signature = &part.clean[..part.opening];
    let Some(head) = re(r"\(([^();{}]+)\)\s*\Z").search(signature, 0) else {
        return vec![];
    };
    let field = re(&format!(r"^\s*({WORD})\s+({IDENT})\s*$"));
    let s32 = cs("s32");
    let alias_ok = safe_type_alias(&context);
    let canonical = |kind: &[char]| kind != s32 || alias_ok;
    let mut parameters = vec![];
    for piece in group(signature, &head, 1).split(|&c| c == ',') {
        let Some(m) = field.match_at(piece, 0) else {
            return vec![];
        };
        if !canonical(group(piece, &m, 1)) {
            return vec![];
        }
        parameters.push(string(group(piece, &m, 2)));
    }
    if parameters.len() > saved.len() {
        return vec![];
    }

    let declaration = re(&format!(r"^({WORD})\s+({IDENT})\s*;$"));
    let mut locals = vec![];
    for &(lo, hi) in &statements {
        let line = &body[lo..hi];
        let Some(m) = declaration.match_at(line, 0) else {
            break;
        };
        if !canonical(group(line, &m, 1)) {
            return vec![];
        }
        locals.push(string(group(line, &m, 2)));
    }
    let assignment = re(&format!(r"^({IDENT})\s*=\s*({IDENT}|0)\s*;$"));
    let mut initial = vec![];
    for &(lo, hi) in &statements[locals.len()..] {
        let line = &body[lo..hi];
        let Some(m) = assignment.match_at(line, 0) else {
            break;
        };
        initial.push(Assignment {
            destination: string(group(line, &m, 1)),
            source: string(group(line, &m, 2)),
            range: (lo, hi),
        });
    }
    let mut resets = vec![];
    for write in initial.iter().filter(|a| a.source == "0") {
        let name = &write.destination;
        let Some(index) = parameters.iter().position(|parameter| parameter == name) else {
            continue;
        };
        // A direct read in the snapshot plus this reset are the only mentions.
        // With no escape and no later reads, the store cannot be observed.
        if !saved[index]
            || macro_mentions(&context, name)
            || re(&format!(r"\b{name}\b")).find_all(body).len() != 2
            || !initial.iter().any(|copy| {
                copy.range.1 <= write.range.0
                    && copy.source == *name
                    && locals.contains(&copy.destination)
            })
        {
            continue;
        }
        let (lo, hi) = write.range;
        if let Some(zero) = whole_line(source, (base + lo, base + hi)) {
            resets.push(zero);
        }
    }
    let candidate = |edits: &[Edit]| (cs(FAMILY), edit(source, edits));
    let mut out = vec![];
    if resets.len() > 1 {
        out.push(candidate(&resets));
    }
    out.extend(
        resets
            .iter()
            .map(|one| candidate(std::slice::from_ref(one))),
    );
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "dead_entry_parameter_reset.variants" if a.len() == 4 => Some(list(
            &variants(&text(a[0]), &text(a[1]), &text(a[2]), &text(a[3])),
            |(family, child)| tuple(&[s(family), s(child)]),
        )),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEADER: &str = "typedef signed int s32;\n";
    const ASM: &str = r#"
    addiu $sp, $sp, -0x18
    sw $s0, 16($sp)
    move $s0, $a0
    jal use_saved
    nop
"#;
    const SOURCE: &str = r#"
s16 f(s32 input, s32 width) {
  s32 snapshot;
  s32 unused;
  snapshot = input;
  input = 0;
  unused = 0;
  return use_saved(snapshot, width);
}
"#;

    fn candidates(source: &str, asm: &str, header: &str) -> Vec<String> {
        variants(&cs(source), &cs("f"), &cs(asm), &cs(header))
            .into_iter()
            .map(|(_, text)| string(&text))
            .collect()
    }

    #[test]
    fn drops_the_dead_reset_and_leaves_the_signature_copy_and_scratch() {
        let out = candidates(SOURCE, ASM, HEADER);
        assert_eq!(out, [SOURCE.replace("  input = 0;\n", "")]);
    }

    #[test]
    fn offers_both_resets_and_the_individual_edits() {
        let source = SOURCE
            .replace(
                "  snapshot = input;",
                "  s32 width_copy;\n  width_copy = width;\n  snapshot = input;",
            )
            .replace("  unused = 0;", "  unused = 0;\n  width = 0;")
            .replace(
                "use_saved(snapshot, width)",
                "use_saved(snapshot, width_copy)",
            );
        let target = ASM.replace("    jal", "    move $s1, $a1\n    jal");
        let out = candidates(&source, &target, HEADER);
        assert_eq!(out.len(), 3);
        assert_eq!(
            out[0],
            source
                .replace("  input = 0;\n", "")
                .replace("  width = 0;\n", "")
        );
    }

    #[test]
    fn checks_the_parameter_is_unobserved_and_saved_by_the_target() {
        for source in [
            SOURCE.replace("use_saved(snapshot, width)", "use_saved(snapshot, input)"),
            SOURCE.replace("use_saved(snapshot, width)", "use_saved(snapshot, &input)"),
            SOURCE.replace("  input = 0;", "  if (width) input = 0;"),
            SOURCE.replace("  snapshot = input;", "retry:\n  snapshot = input;"),
            SOURCE.replace("s32 input", "volatile s32 input"),
            SOURCE.replace(
                "use_saved(snapshot, width)",
                "use_saved(into_stack(input), width)",
            ),
        ] {
            assert!(candidates(&source, ASM, HEADER).is_empty());
        }
        assert!(candidates(SOURCE, &ASM.replace("$s0, $a0", "$s0, $a1"), HEADER).is_empty());
        assert!(candidates(SOURCE, ASM, "typedef volatile signed int s32;").is_empty());
        assert!(candidates(SOURCE, ASM, "#define SAVE input\ntypedef int s32;").is_empty());
    }
}
