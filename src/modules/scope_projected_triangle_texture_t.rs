//! Keep the last vertex's scaled texture coordinate in a case-local halfword.
use super::c_scan::enclosing_block;
use super::integer_abi::scalar;
use super::integer_repair_support::{edit, locals_for, refs, view, IDENT, NUMBER};
use super::loop_storage_shapes::fresh;
use super::pattern_repairs::{close, contains, group, re, re_m, rstrip, span, Edit};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "scope_projected_triangle_texture_t";
const NATIVE_S: &str = "scope_native_last_texture_s";
type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY, NATIVE_S],
    needs: &["source", "name", "header"],
    order: 119,
    lanes: &["local", "beam"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let mut children = Vec::new();
    if contains(source, "u8 *, 5)") && contains(source, "+ 10) =") {
        children.extend(variants_for(source, name, header, false));
    }
    if contains(source, "u8 *, 6)") && contains(source, "->s = (s16)") {
        children.extend(variants_for(source, name, header, true));
    }
    children
}

fn variants_for(
    source: &[char],
    name: &[char],
    header: &[char],
    native_s: bool,
) -> Vec<(Text, Text)> {
    let (family, kind) = if native_s {
        (NATIVE_S, "s16")
    } else {
        (FAMILY, "s32")
    };
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let header = super::csource::blank(header);
    let context = [header.as_slice(), &['\n'], &clean[..part.opening]].concat();
    if re_m(r"^[ \t]*#[ \t]*(?:include|undef)\b|##|\b(?:asm|__asm|__asm__|setjmp|longjmp)\b|\bgoto\s*\*")
        .search(&[context.as_slice(), part.body()].concat(), 0).is_some()
        || scalar(&cs("u8"), &context, Some(&cs("mips")), &[]) != Some((8, false))
        || scalar(&cs("s16"), &context, Some(&cs("mips")), &[]) != Some((16, true))
        || scalar(&cs("s32"), &context, Some(&cs("mips")), &[]) != Some((32, true))
    {
        return vec![];
    }
    let macros = re_m(r"^[ \t]*#[ \t]*define[ \t]+(\w+)\b(?:[^\r\n\\]|\\[^\r\n]|\\\r?\n)*");
    let definitions = macros.find_all(&context);
    let m2c =
        cs("#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))");
    let readers: Vec<_> = definitions
        .iter()
        .filter(|m| group(&context, m, 1) == cs("M2C_FIELD"))
        .collect();
    let unsafe_macro = re(r"\b(?:goto|case|default|switch|setjmp|longjmp)\b");
    if readers.len() != 1
        || group(&context, readers[0], 0) != m2c
        || definitions
            .iter()
            .any(|m| unsafe_macro.search(group(&context, m, 0), 0).is_some())
    {
        return vec![];
    }

    // In either shape groups 1 and 2 identify the phase to localize.
    // Other definitions and stores establish the shared name's lifetime.
    let (rhs, store) = if native_s {
        (
            re(&format!(
                r"\s*=\s*(?:(\(\s*({IDENT})\s*>>\s*8\s*\))\s*\*\s*(?:0x10|16)|M2C_FIELD\(\s*{IDENT}\s*,\s*u8\s*\*\s*,\s*6\s*\)\s*\*\s*(?:0x10|16));"
            )),
            re_m(&format!(
                r"^[ \t]*(?:({IDENT})->s\s*=\s*\(s16\)\s*({IDENT})|{IDENT}->s\s*=\s*{IDENT}\(\s*({IDENT})\s*\))\s*;"
            )),
        )
    } else {
        (
            re(&format!(
                r"\s*=\s*(?:(M2C_FIELD\(\s*({IDENT})\s*,\s*u8\s*\*\s*,\s*5\s*\))\s*\*\s*(?:0x10|16)|\(\(\s*{IDENT}\s*&\s*0xFF\s*\)\s*\*\s*(?:0x10|16)\));"
            )),
            re_m(&format!(
                r"^[ \t]*(?:\*\(s16\s*\*\)\(\(u8\s*\*\)({IDENT})\s*\+\s*10\)\s*=\s*({IDENT})|{IDENT}->t\s*=\s*\(s16\)\s*({IDENT}))\s*;"
            )),
        )
    };
    let stores = store.find_all(clean);
    let cases = re_m(&format!(
        r"^[ \t]*case[ \t]+{NUMBER}[ \t]*:[ \t]*\r?\n[ \t]*\{{"
    ));
    let openings: Vec<_> = cases
        .find_all(clean)
        .iter()
        .filter_map(|m| {
            let start = span(m, 0).1 - 1;
            let stop = close(clean, start, '{', '}')?;
            Some((start, stop))
        })
        .collect();
    let target = re(&format!(r"\b({IDENT})\s*:(?!:)"));
    let labels = target.find_all(clean);
    let goto = re(&format!(r"\bgoto\s+({IDENT})\s*;"));
    let jumps = goto.find_all(clean);
    let case_label = re(r"\b(?:case|default)\b");

    let mut result = Vec::new();
    for decl in locals_for(&part) {
        if decl.type_(&part) != cs(kind)
            || enclosing_block(clean, decl.start as isize, part.opening as isize)
                != Some(part.opening as isize)
        {
            continue;
        }
        let local = decl.name(&part);
        let spelling: String = local.iter().collect();
        let ident = re(&format!(r"\b{spelling}\b"));
        let uses = refs(&part, &decl);
        if uses.len() < 4
            || uses.len() % 2 != 0
            || ident.find_all(part.body()).len() != uses.len() + 1
            || definitions
                .iter()
                .any(|m| ident.search(group(&context, m, 0), 0).is_some())
        {
            continue;
        }
        let stem = if native_s {
            let mut capitalized = local.to_vec();
            capitalized[0].make_ascii_uppercase();
            [cs("faceLocal"), capitalized].concat()
        } else {
            cs("triangleThirdT")
        };
        let new_name = fresh(source, &header, &stem);
        let mut phases: Vec<Vec<Edit>> = Vec::new();
        let mut valid = true;
        for pair in uses.chunks_exact(2) {
            let [(write, write_end), (read, read_end)] = pair else {
                unreachable!()
            };
            let (write, write_end, read, read_end) = (*write, *write_end, *read, *read_end);
            let Some(assignment) = rhs.match_at(clean, write_end) else {
                valid = false;
                break;
            };
            let after_definition = span(&assignment, 0).1;
            let Some(out) = stores
                .iter()
                .find(|hit| hit[4] == Some(read) || hit[6] == Some(read))
            else {
                valid = false;
                break;
            };
            let store_start = span(out, 0).0;
            let block_end = enclosing_block(clean, write as isize, part.opening as isize)
                .and_then(|b| usize::try_from(b).ok())
                .and_then(|b| close(clean, b, '{', '}'));
            // Other phases must also establish their own value, including
            // a use in a child scope of the defining block.
            if !block_end.is_some_and(|end| read < end)
                || after_definition > store_start
                || !matches!(rstrip(&clean[..write]).last(), Some(';' | '{' | '}'))
                || case_label
                    .search(&clean[after_definition..store_start], 0)
                    .is_some()
                || labels.iter().any(|label| {
                    let at = span(label, 0).0;
                    after_definition <= at
                        && at < store_start
                        && jumps.iter().any(|jump| {
                            let from = span(jump, 0).0;
                            (from < after_definition || from >= store_start)
                                && group(clean, jump, 1) == group(clean, label, 1)
                        })
                })
            {
                valid = false;
                break;
            }
            if assignment[2].is_none() || out[2].is_none() {
                continue;
            }
            let payload: String = group(clean, &assignment, 2).iter().collect();
            let cursor: String = group(clean, out, 1).iter().collect();
            let tokens = re(&format!(r"\b(?:{payload}|{cursor}|s16|u8)\b"));
            if definitions.iter().any(|m| {
                group(&context, m, 1) != cs("M2C_FIELD")
                    && tokens.search(group(&context, m, 0), 0).is_some()
            }) {
                continue;
            }
            if native_s {
                let t_extract = re(&format!(
                    r"[ \t]*\r?\n[ \t]*({IDENT})\s*=\s*\(\s*{payload}\s*&\s*0xFF\s*\)\s*\*\s*(?:0x10|16);"
                ));
                let Some(extract) = t_extract.match_at(clean, after_definition) else {
                    continue;
                };
                let t_coordinate: String = group(clean, &extract, 1).iter().collect();
                let t_store = re(&format!(
                    r"[ \t]*\r?\n[ \t]*{cursor}->t\s*=\s*(?:\(s16\)\s*)?{t_coordinate};"
                ));
                if t_store.match_at(clean, span(out, 0).1).is_none() {
                    continue;
                }
            } else {
                let preceding_s = re_m(&format!(
                    r"^[ \t]*\*\(s16\s*\*\)\(\(u8\s*\*\){cursor}\s*\+\s*8\)\s*=\s*{IDENT};[ \t]*\r?\n\Z"
                ));
                if preceding_s.search(&clean[..store_start], 0).is_none() {
                    continue;
                }
            }
            let Some(&(opening, _)) = openings
                .iter()
                .rev()
                .find(|&&(start, end)| start < write && read < end)
            else {
                continue;
            };
            let Some(newline) = re(r"[ \t]*\r?\n").match_at(clean, opening + 1) else {
                continue;
            };
            let insert = span(&newline, 0).1;
            let indent_end = (insert..write)
                .find(|&p| !matches!(source[p], ' ' | '\t'))
                .unwrap_or(write);
            let ending = if source[insert - 2] == '\r' {
                "\r\n"
            } else {
                "\n"
            };
            let declaration = [
                &source[insert..indent_end],
                &cs("s16 "),
                &new_name,
                &cs(&format!(";{ending}")),
            ]
            .concat();
            phases.push(vec![
                (insert, insert, declaration),
                (write, write_end, new_name.clone()),
                (read, read_end, new_name.clone()),
            ]);
        }
        if !valid || phases.is_empty() {
            continue;
        }
        // Two producers in the same case need distinct bindings.
        let mut inserts: Vec<_> = phases.iter().map(|p| p[0].0).collect();
        inserts.sort_unstable();
        if !native_s && phases.len() > 1 && !inserts.windows(2).any(|pair| pair[0] == pair[1]) {
            let together: Vec<_> = phases.iter().flatten().cloned().collect();
            result.push((cs(family), edit(source, &together)));
        }
        result.extend(
            phases
                .iter()
                .map(|changes| (cs(family), edit(source, changes))),
        );
        if result.len() >= 16 {
            result.truncate(16);
            break;
        }
    }
    result
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    if name != "scope_projected_triangle_texture_t.variants" {
        return None;
    }
    let [source, name, header] = args else {
        return None;
    };
    Some(list(
        &variants(&text(source), &text(name), &text(header)),
        |(family, child)| tuple(&[s(family), s(child)]),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEADER: &str = "typedef signed char s8; typedef unsigned char u8;
typedef short s16; typedef int s32;";
    const SOURCE: &str = "
#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))
void f(int tag, void *input, Vertex *out, s32 word, s16 s) {
    s32 shared_t;
    switch (tag) {
    case 1:
    {
        shared_t = ((word & 0xFF) * 0x10);
        {
            out->t = (s16) shared_t;
        }
        break;
    }
    case 2:
    {
        shared_t = M2C_FIELD(input, u8 *, 5) * 0x10;
        *(s16 *)((u8 *)out + 8) = s;
        *(s16 *)((u8 *)out + 10) = shared_t;
        break;
    }
    case 3:
    {
        shared_t = M2C_FIELD(input, u8 *, 5) * 0x10;
        if (tag) goto ready;
        out->x = 0;
ready:
        *(s16 *)((u8 *)out + 8) = s;
        *(s16 *)((u8 *)out + 10) = shared_t;
        break;
    }
    }
}
";

    #[test]
    fn narrows_two_projected_case_local_coordinates_together() {
        let expected = SOURCE
            .replace(
                "        shared_t = M2C_FIELD",
                "        s16 triangleThirdT;\n        triangleThirdT = M2C_FIELD",
            )
            .replace("+ 10) = shared_t;", "+ 10) = triangleThirdT;");
        let children = variants(&cs(SOURCE), &cs("f"), &cs(HEADER));
        assert_eq!(children.len(), 3);
        assert_eq!(children[0], (cs(FAMILY), cs(&expected)));
    }

    #[test]
    fn rejects_a_native_read_that_can_observe_the_old_value() {
        for source in [
            SOURCE.replace("    switch", "    if (tag) goto ready;\n    switch"),
            SOURCE.replace(
                "out->t = (s16) shared_t;",
                "out->t = (s16) shared_t;\n            escape(&shared_t);",
            ),
            SOURCE.replace(
                "        shared_t = ((word",
                "        if (tag)\n        shared_t = ((word",
            ),
            SOURCE.replace(
                "*(type_ptr)((s8 *)(expr) + (offset))",
                "*(type_ptr)((s8 *)(expr) - (offset))",
            ),
        ] {
            assert!(variants(&cs(&source), &cs("f"), &cs(HEADER)).is_empty());
        }
    }

    const NATIVE: &str = "
#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))
void f(int tag, void *input, Vertex *out, s32 packed) {
    s16 last_s;
    s16 last_t;
    switch (tag) {
    case 4:
    {
        last_s = (packed >> 8) * 0x10;
        last_t = (packed & 0xFF) * 0x10;
        out->x = 0;
    ready:
        out->s = (s16) last_s;
        out->t = last_t;
        break;
    }
    case 5:
    {
        last_s = M2C_FIELD(input, u8 *, 6) * 16;
        out->s = normalize(last_s);
        break;
    }
    }
}
";

    #[test]
    fn scopes_only_the_native_last_s_halfword() {
        let expected = NATIVE
            .replace(
                "        last_s = (packed",
                "        s16 faceLocalLast_s;\n        faceLocalLast_s = (packed",
            )
            .replace("out->s = (s16) last_s;", "out->s = (s16) faceLocalLast_s;");
        let children = variants(&cs(NATIVE), &cs("f"), &cs(HEADER));
        assert_eq!(children, vec![(cs(NATIVE_S), cs(&expected))]);
    }

    #[test]
    fn rejects_native_s_with_mismatched_t_or_observable_shared_value() {
        for source in [
            NATIVE.replace("out->t = last_t;", "out->t = another_t;"),
            NATIVE.replace("(packed & 0xFF)", "(another_word & 0xFF)"),
            NATIVE.replace("    switch", "    if (tag) goto ready;\n    switch"),
            NATIVE.replace("out->x = 0;", "escape(&last_s);"),
        ] {
            assert!(variants(&cs(&source), &cs("f"), &cs(HEADER)).is_empty());
        }
    }
}
