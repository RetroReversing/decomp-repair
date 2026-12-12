//! Group the high- and low-byte scales with each of three native texture reads.
use std::collections::BTreeMap;

use super::c_scan::enclosing_block;
use super::integer_repair_support::{address_taken, edit, view, IDENT};
use super::pattern_repairs::{close, contains, finditer, group, re, re_m, span, Edit};
use super::pointer_pair_repairs::qualified_types;
use super::{cs, RustRepairMeta};

const FAMILY: &str = "pair_packed_texture_scales";
const ORDER: &str = "order_adjacent_packed_byte_scales";
const FIELD: &str =
    "#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))";
type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY, ORDER],
    needs: &["source", "name", "header"],
    order: 130,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let mut candidates = pair_native_scales(source, name, header);
    candidates.extend(order_field_scales(source, name, header));
    candidates
}

fn pair_native_scales(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    if !contains(source, "->encoded + 3;") || !contains(source, " & 0xFF) * 0x10") {
        return vec![];
    }
    let Some(function) = view(source, name) else {
        return vec![];
    };
    let clean = &function.clean;
    let mut context = header.to_vec();
    context.push('\n');
    context.extend_from_slice(&clean[..function.opening]);
    if !contains(&context, FIELD)
        || contains(&context, "##")
        || contains(&context, "__LINE__")
        || contains(&context, "__COUNTER__")
        || re(r"\btypedef\b[^;{}]*\bvolatile\b[^;{}]*\b[us](?:8|16|32)\s*;")
            .search(&context, 0)
            .is_some()
        || re(r"(?m)^\s*#").search(function.body(), 0).is_some()
    {
        return vec![];
    }
    let text = |value: &[char]| value.iter().collect::<String>();
    let all_macros = re_m(&format!(
        r"^[ \t]*#[ \t]*(?:define|undef)[ \t]+({IDENT})\b[^\r\n]*"
    ));
    let macros = finditer(&all_macros, &context, 0, context.len());
    if macros
        .iter()
        .filter(|m| group(&context, m, 1) == cs("M2C_FIELD"))
        .any(|m| text(group(&context, m, 0)).trim() != FIELD)
    {
        return vec![];
    }
    let forbidden = macros
        .iter()
        .map(|m| text(group(&context, m, 1)))
        .filter(|name| name != "M2C_FIELD")
        .collect::<std::collections::BTreeSet<_>>();
    let cursor_decl = re_m(&format!(
        r"^[ \t]*const u16 \*({IDENT}) = \(\(const ({IDENT}) \*\){IDENT}\)->encoded \+ 3;\r?$"
    ));
    let assignment = re_m(&format!(r"^[ \t]*({IDENT}) = ([^;{{}}\r\n]+);\r?\n"));
    let word = re(&format!(r"\b{IDENT}\b"));
    let cast = re(&format!(
        r"\([ \t]*(?:[su](?:8|16|32)|{IDENT}[ \t]+\*)[ \t]*\)"
    ));
    let call = re(&format!(r"\b({IDENT})[ \t]*\(|[)\]][ \t]*\("));
    let effects = re(r"\+\+|--|=");
    let local = |value: &[char], at: usize| {
        let value = text(value);
        let declarations = re_m(&format!(r"^[ \t]*[su](?:8|16|32) {value};\r?$"));
        finditer(&declarations, clean, function.opening, at)
            .iter()
            .filter(|declaration| {
                enclosing_block(
                    clean,
                    span(declaration, 0).0 as isize,
                    function.opening as isize,
                )
                .and_then(|p| usize::try_from(p).ok())
                .and_then(|p| close(clean, p, '{', '}'))
                .is_some_and(|end| end > at)
            })
            .count()
            == 1
            && !address_taken(function.body(), &cs(&value))
            && re_m(&format!(
                r"^[^;{{}}\r\n]*\bvolatile\b[^;{{}}\r\n]*\b{value}\b"
            ))
            .search(clean, 0)
            .is_none()
    };

    let mut proposals = Vec::new();
    for declaration in finditer(&cursor_decl, clean, function.opening, function.end) {
        let (declared, after_declaration) = span(&declaration, 0);
        let cursor = text(group(clean, &declaration, 1));
        let kind = text(group(clean, &declaration, 2));
        let layout = re(&format!(
            r"\btypedef\s+union\s*\{{\s*struct\s*\{{\s*u16\s+indices\[3\]\s*,\s*texture\[3\]\s*;\s*\}}\s*{IDENT}\s*;\s*u16\s+encoded\[6\]\s*;\s*\}}\s*{kind}\s*;"
        ));
        if layout.search(&context, 0).is_none() || address_taken(function.body(), &cs(&cursor)) {
            continue;
        }
        let Some(cursor_scope) =
            enclosing_block(clean, declared as isize, function.opening as isize)
                .and_then(|p| usize::try_from(p).ok())
                .and_then(|p| close(clean, p, '{', '}'))
        else {
            continue;
        };
        let read = re_m(&format!(r"^[ \t]*({IDENT}) = {cursor}\[([012])\];\r?\n"));
        let reads = finditer(&read, clean, after_declaration, cursor_scope);
        let [first, middle, last] = reads.as_slice() else {
            continue;
        };
        if [first, middle, last]
            .iter()
            .map(|m| text(group(clean, m, 2)))
            .collect::<Vec<_>>()
            != ["2", "1", "0"]
        {
            continue;
        }
        let (start, _) = span(first, 0);
        if !matches!(
            clean[after_declaration..start]
                .iter()
                .rev()
                .find(|ch| !ch.is_whitespace()),
            None | Some(';' | '{')
        ) {
            continue;
        }
        let Some(scope) = enclosing_block(clean, start as isize, function.opening as isize)
            .and_then(|p| usize::try_from(p).ok())
            .and_then(|p| close(clean, p, '{', '}'))
        else {
            continue;
        };
        let mut edits: Vec<Edit> = Vec::new();
        let mut coordinates = Vec::new();
        let mut inputs = Vec::new();
        let mut stop = start;
        for load in [first, middle, last] {
            let raw = text(group(clean, load, 1));
            let (_, written) = span(load, 0);
            let scale = re_m(&format!(
                r"^[ \t]*({IDENT}) = \(?\({raw} (>> 8|& 0xFF)\) \* 0x10\)?;\r?\n"
            ));
            let scales = finditer(&scale, clean, written, scope);
            let [a, b] = scales.as_slice() else { break };
            if group(clean, a, 2) == group(clean, b, 2) {
                break;
            }
            let (s, t) = if group(clean, a, 2) == cs(">> 8") {
                (a, b)
            } else {
                (b, a)
            };
            let pieces = [span(s, 0), span(t, 0)];
            for m in [s, t] {
                coordinates.push((group(clean, m, 1).to_vec(), span(m, 0)));
            }
            let last_scale = pieces[0].1.max(pieces[1].1);
            inputs.push((cs(&raw), written, last_scale));
            stop = stop.max(last_scale);
            let pair = pieces
                .iter()
                .flat_map(|&(a, b)| source[a..b].iter().copied())
                .collect();
            edits.extend(pieces.iter().map(|&(a, b)| (a, b, vec![])));
            edits.push((written, written, pair));
        }
        if coordinates.len() != 6
            || coordinates.iter().any(|(var, (pos, _))| !local(var, *pos))
            || coordinates
                .iter()
                .map(|(var, _)| var)
                .collect::<std::collections::BTreeSet<_>>()
                .len()
                != 6
        {
            continue;
        }
        let mut covered = start;
        for statement in finditer(&assignment, clean, start, stop) {
            let (lo, hi) = span(&statement, 0);
            if lo != covered {
                break;
            }
            covered = hi;
            let line = &clean[lo..hi];
            let rhs = group(clean, &statement, 2);
            let call_text = super::csource::sub(&cast, rhs, &[]);
            let lhs = group(clean, &statement, 1);
            if !local(lhs, lo)
                || inputs
                    .iter()
                    .any(|(raw, written, last)| lhs == raw && lo >= *written && lo < *last)
                || effects.search(rhs, 0).is_some()
                || word
                    .find_all(line)
                    .iter()
                    .any(|m| forbidden.contains(&text(group(line, m, 0))))
                || call
                    .find_all(&call_text)
                    .iter()
                    .any(|m| m[2].is_none() || group(&call_text, m, 1) != cs("M2C_FIELD"))
                || (!coordinates.iter().any(|(_, site)| *site == (lo, hi))
                    && coordinates.iter().any(|(var, _)| {
                        word.find_all(line).iter().any(|m| group(line, m, 0) == var)
                    }))
            {
                covered = 0;
                break;
            }
        }
        if covered == stop {
            let rewritten = edit(source, &edits);
            if rewritten != source {
                proposals.push((cs(FAMILY), rewritten));
            }
        }
    }
    proposals
}

fn order_field_scales(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    if !contains(source, "u8 *, ") {
        return vec![];
    }
    let Some(function) = view(source, name) else { return vec![] };
    let clean = &function.clean;
    let mut context = header.to_vec();
    context.push('\n');
    context.extend_from_slice(&clean[..function.opening]);
    let text = |value: &[char]| value.iter().collect::<String>();
    let directives = re_m(&format!(r"^[ \t]*#[ \t]*(?:define|undef)[ \t]+({IDENT})\b[^\r\n]*"));
    let macros = finditer(&directives, &context, 0, context.len());
    let fields: Vec<_> = macros.iter().filter(|m| group(&context, m, 1) == cs("M2C_FIELD")).collect();
    if fields.len() != 1 || text(group(&context, fields[0], 0)).trim() != FIELD
        || contains(&context, "##") || contains(&context, "__LINE__") || contains(&context, "__COUNTER__")
        || re(r"\b(?:asm|__asm__)\b").search(function.body(), 0).is_some()
    {
        return vec![];
    }
    let types = qualified_types(&context);
    let defined = |word: &[char]| macros.iter().any(|m| group(&context, m, 1) == word);
    if ["void","u8","u16","u32","s16","s32"].iter().any(|ty| {
        let ty = cs(ty);
        types.contains(&ty) || defined(&ty)
    }) {
        return vec![];
    }
    let scaled = re_m(&format!(
        r"^[ \t]*({IDENT}) = M2C_FIELD\(({IDENT}), u8 \*, ([0-7])\) \* (?:0x10|16);\r?\n"
    ));
    let reads = finditer(&scaled, clean, function.opening + 1, function.end);
    let plain_local = |word: &[char], at: usize| {
        let label = text(word);
        let decl = re_m(&format!(r"^[ \t]*[su](?:16|32) {label};[ \t]*\r?$"));
        let visible = finditer(&decl, clean, function.opening + 1, at).into_iter().filter(|d| {
            enclosing_block(clean, span(d, 0).0 as isize, function.opening as isize)
                .and_then(|p| usize::try_from(p).ok())
                .and_then(|p| close(clean, p, '{', '}'))
                .is_some_and(|end| end > at)
        }).count();
        visible == 1 && !defined(word) && !address_taken(function.body(), word)
            && re_m(&format!(r"\b(?:volatile|_Atomic)\b[^;{{}}]*\b{label}\b"))
                .search(clean, 0).is_none()
    };
    let mut choices: BTreeMap<char, Vec<Edit>> = BTreeMap::new();
    for pair in reads.windows(2) {
        let [first, second] = pair else { continue };
        let (start, middle) = span(first, 0);
        let (second_start, end) = span(second, 0);
        let a = group(clean, first, 1);
        let b = group(clean, second, 1);
        let base = group(clean, first, 2);
        let low = group(clean, first, 3)[0];
        let high = group(clean, second, 3)[0];
        if middle != second_start || a == b || base != group(clean, second, 2)
            || !matches!(low, '1' | '3' | '5' | '7') || high as u32 + 1 != low as u32
            || !matches!(clean[function.opening..start].iter().rev().find(|ch| !ch.is_whitespace()), Some(';' | '{' | '}'))
            || !plain_local(a, start) || !plain_local(b, second_start) || defined(base)
        {
            continue;
        }
        let base = text(base);
        let base_decl = re_m(&format!(r"^[ \t]*extern[ \t]+void[ \t]*\*[ \t]*{base};[ \t]*\r?$"));
        if base_decl.find_all(&context).len() != 1
            || re_m(&format!(r"\b(?:volatile|_Atomic)\b[^;{{}}]*\b{base}\b"))
                .search(clean, 0).is_some()
        {
            continue;
        }
        let reordered = source[middle..end].iter().chain(&source[start..middle]).copied().collect();
        choices.entry(low).or_default().push((start, end, reordered));
    }
    choices.into_values().map(|changes| (cs(ORDER), edit(source, &changes))).collect()
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    if name != "pair_packed_texture_scales.variants" {
        return None;
    }
    let [source, name, header] = args else {
        return None;
    };
    Some(list(
        &variants(&text(source), &text(name), &text(header)),
        |(family, source)| tuple(&[s(family), s(source)]),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = concat!(
        "void f(void) {\nu16 a;\nu16 b;\nu16 c;\nu16 shade;\n",
        "s16 u0;\ns16 v0;\ns16 u1;\ns16 v1;\ns16 u2;\ns16 v2;\n",
        "const u16 *words = ((const Face *)base)->encoded + 3;\n",
        "a = words[2];\nv0 = ((a & 0xFF) * 0x10);\n",
        "b = words[1];\nu1 = ((b >> 8) * 0x10);\n",
        "shade = M2C_FIELD(colors, u16 *, 6);\n",
        "c = words[0];\nv2 = ((c & 0xFF) * 0x10);\nu2 = ((c >> 8) * 0x10);\n",
        "u0 = ((a >> 8) * 0x10);\nv1 = ((b & 0xFF) * 0x10);\nuse(shade);\n}\n",
    );

    fn propose(source: &str) -> Vec<(Text, Text)> {
        let header = format!("{FIELD}\ntypedef union {{ struct {{ u16 indices[3], texture[3]; }} fields; u16 encoded[6]; }} Face;");
        variants(&cs(source), &cs("f"), &cs(&header))
    }

    #[test]
    fn schedules_the_high_and_low_byte_next_to_each_word() {
        let result = propose(SOURCE);
        assert_eq!(result.len(), 1);
        let output: String = result[0].1.iter().collect();
        assert!(output.contains("a = words[2];\nu0 = ((a >> 8) * 0x10);\nv0 ="));
        assert!(output.contains("b = words[1];\nu1 = ((b >> 8) * 0x10);\nv1 ="));
        assert!(output.contains("c = words[0];\nu2 = ((c >> 8) * 0x10);\nv2 ="));
        assert!(propose(&output).is_empty());
    }

    #[test]
    fn leaves_live_inputs_and_conditional_loads_in_place() {
        for edit in ["shade = u0;", "touch();\nshade = 2;", "a = 1;\nshade = 2;"] {
            assert!(
                propose(&SOURCE.replace("shade = M2C_FIELD(colors, u16 *, 6);", edit)).is_empty()
            );
        }
        assert!(
            propose(&SOURCE.replace("a = words[2];", "if (condition)\na = words[2];")).is_empty()
        );
    }

    const ODD_FIRST: &str = "extern void *scratch;
void f(void) {
s16 s;
s16 t;
t = M2C_FIELD(scratch, u8 *, 5) * 16;
s = M2C_FIELD(scratch, u8 *, 4) * 16;
write(s, t);
t = M2C_FIELD(scratch, u8 *, 5) * 0x10;
s = M2C_FIELD(scratch, u8 *, 4) * 0x10;
write(s, t);
}";

    #[test]
    fn orders_both_reads_of_the_same_packed_word() {
        let result = propose(ODD_FIRST);
        assert_eq!(result.len(), 1);
        assert_eq!(result[0].0, cs(ORDER));
        let child: String = result[0].1.iter().collect();
        assert!(child.contains("4) * 16;\nt = M2C_FIELD(scratch, u8 *, 5) * 16;"));
        assert!(child.contains("4) * 0x10;\nt = M2C_FIELD(scratch, u8 *, 5) * 0x10;"));
    }

    #[test]
    fn requires_independent_unconditional_byte_reads() {
        let conditional = ODD_FIRST.replace("t = M2C_FIELD", "if (test)\nt = M2C_FIELD");
        assert!(propose(&conditional).is_empty());
        let aliased = ODD_FIRST.replace("s16 t;", "s16 t;\nsave(&s);");
        assert!(propose(&aliased).is_empty());
        let volatile = ODD_FIRST.replace("extern void *scratch;", "extern void *volatile scratch;");
        assert!(propose(&volatile).is_empty());
        let multiline_qualifier = ODD_FIRST.replace("s16 s;", "volatile\ns16 s;");
        assert!(propose(&multiline_qualifier).is_empty());
        let other = ODD_FIRST.replace("scratch, u8 *, 4", "other, u8 *, 4");
        assert!(propose(&other).is_empty());
    }

}
