//! Give a reused texture coordinate independent storage in one output phase.
use super::c_scan::{enclosing_block, header_before};
use super::integer_abi::scalar;
use super::integer_repair_support::{edit, locals_for, refs, view, IDENT, NUMBER};
use super::loop_storage_shapes::fresh;
use super::pattern_repairs::{group, re, re_m, rstrip};
use super::{cs, RustRepairMeta};
use std::collections::BTreeSet;

const FAMILY: &str = "scope_overlay_texture_coordinate";
type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 110,
    lanes: &["local", "beam"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    if !super::pattern_repairs::contains(source, "M2C_FIELD(")
        || !super::pattern_repairs::contains(source, "*(s16 *)((u8 *)")
    {
        return vec![];
    }
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let context = [header, &['\n'], &clean[..part.opening]].concat();
    if scalar(&cs("s16"), &context, Some(&cs("mips")), &[]) != Some((16, true))
        || scalar(&cs("u8"), &context, Some(&cs("mips")), &[]) != Some((8, false))
        || re_m(r"^[ \t]*#[ \t]*(?:include|undef)\b|\b(?:asm|__asm|__asm__|__LINE__|__COUNTER__)\b|\bgoto\s*\*")
            .search(&[&context, part.body()].concat(), 0)
            .is_some()
    {
        return vec![];
    }
    let macros = re_m(r"^[ \t]*#[ \t]*define[^\r\n]*");
    let definitions = macros.find_all(&context);
    let unsafe_macro =
        re(r"##|\\[ \t]*\Z|\b(?:goto|case|default|if|else|while|for|switch|s16|u8)\b");
    if definitions
        .iter()
        .any(|hit| unsafe_macro.search(group(&context, hit, 0), 0).is_some())
    {
        return vec![];
    }
    let definition = re(&format!(
        r"\s*=\s*M2C_FIELD\(\s*{IDENT}\s*,\s*u8\s*\*\s*,\s*{NUMBER}\s*\)\s*\*\s*(?:0x10|16)\s*;"
    ));
    let output = re_m(&format!(
        r"^[ \t]*(?:\*\(s16\s*\*\)\(\(u8\s*\*\)({IDENT})\s*\+\s*(?:8|10)\)\s*=\s*({IDENT})\s*;|{IDENT}->[st]\s*=\s*{IDENT}\(\s*({IDENT})\s*\)\s*;)"
    ));
    let stores = output.find_all(clean);
    let raw_names: BTreeSet<&[char]> = stores
        .iter()
        .filter(|hit| hit.get(4).copied().flatten().is_some())
        .map(|hit| group(clean, hit, 2))
        .collect();
    let label = re(&format!(r"\b({IDENT})\s*:(?!:)"));
    let labels = label.find_all(clean);
    let jump = re(&format!(r"\bgoto\s+({IDENT})\s*;"));
    let jumps = jump.find_all(part.body());
    let case = re(r"\b(?:case|default)\b");
    let overlay = re(&format!(r"^if\s*\(\s*{IDENT}\s*!=\s*{NUMBER}\s*\)$"));
    let block = |at| {
        enclosing_block(clean, at as isize, part.opening as isize)
            .and_then(|opening| usize::try_from(opening).ok())
    };

    let mut children = Vec::new();
    for local in locals_for(&part) {
        if local.type_(&part) != cs("s16") || block(local.start) != Some(part.opening) {
            continue;
        }
        let variable = local.name(&part);
        if !raw_names.contains(variable) {
            continue;
        }
        let variable_text: String = variable.iter().collect();
        let word = re(&format!(r"\b{variable_text}\b"));
        if definitions
            .iter()
            .any(|hit| word.search(group(&context, hit, 0), 0).is_some())
        {
            continue;
        }
        let references = refs(&part, &local);
        if references.len() < 4
            || references.len() % 2 != 0
            || word.find_all(part.body()).len() != references.len() + 1
        {
            continue;
        }

        let mut phases = Vec::new();
        // Every read must follow its own write. In particular, a jump into
        // a phase cannot leave a read dependent on the previous phase's value.
        for pair in references.chunks_exact(2) {
            let [(write, write_end), (read, _)] = pair else {
                unreachable!();
            };
            let (write, write_end, read) = (*write, *write_end, *read);
            let Some(opening) = block(write) else {
                break;
            };
            let Some(rhs) = definition.match_at(clean, write_end) else {
                break;
            };
            let end = rhs[1].unwrap();
            let Some(store) = stores.iter().find(|store| {
                store.get(4).copied().flatten() == Some(read)
                    || store.get(6).copied().flatten() == Some(read)
            }) else {
                break;
            };
            let store_start = store[0].unwrap();
            if end > store_start
                || block(store_start) != Some(opening)
                || !matches!(rstrip(&clean[..write]).last(), Some(';' | '{' | '}'))
                || case.search(&clean[end..store_start], 0).is_some()
                || labels.iter().any(|label| {
                    let at = label[0].unwrap();
                    end <= at
                        && at < store_start
                        && jumps.iter().any(|jump| {
                            let from = part.opening + 1 + jump[0].unwrap();
                            (from < end || from >= store_start)
                                && group(part.body(), jump, 1) == group(clean, label, 1)
                        })
                })
            {
                break;
            }
            phases.push((opening, store));
        }
        if phases.len() * 2 != references.len() {
            continue;
        }

        let stem = fresh(
            source,
            header,
            &cs(&format!("textureLocal_{variable_text}")),
        );
        for ((opening, store), pair) in phases.into_iter().zip(references.chunks_exact(2)) {
            let Some(header) = header_before(clean, opening as isize) else {
                continue;
            };
            if store.get(2).copied().flatten().is_none() || overlay.match_at(&header, 0).is_none() {
                continue;
            }
            let cursor: String = group(clean, store, 1).iter().collect();
            let prior_increment = re(&format!(r"\b{cursor}\s*\+\+\s*;\s*\Z"));
            let header_start = rstrip(&clean[..opening]).len() - header.len();
            if prior_increment.search(&clean[..header_start], 0).is_none() {
                continue;
            }
            let Some(line_end) = (opening + 1..pair[0].0).find(|&at| clean[at] == '\n') else {
                continue;
            };
            if !clean[opening + 1..line_end]
                .iter()
                .all(|c| c.is_whitespace())
            {
                continue;
            }
            let insert = line_end + 1;
            let indent_end = (insert..pair[0].0)
                .find(|&at| !matches!(source[at], ' ' | '\t'))
                .unwrap_or(insert);
            let newline = if source[line_end - 1] == '\r' {
                "\r\n"
            } else {
                "\n"
            };
            let decl = [
                &source[insert..indent_end],
                &cs("s16 "),
                &stem,
                &cs(&format!(";{newline}")),
            ]
            .concat();
            let (write, write_end) = pair[0];
            let (read, read_end) = pair[1];
            children.push((
                cs(FAMILY),
                edit(
                    source,
                    &[
                        (insert, insert, decl),
                        (write, write_end, stem.clone()),
                        (read, read_end, stem.clone()),
                    ],
                ),
            ));
            if children.len() == 12 {
                return children;
            }
        }
    }
    children
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    if name != "scope_overlay_texture_coordinate.variants" {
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

    const HEADER: &str = "typedef signed short s16;
typedef unsigned char u8;";
    const SAMPLE: &str = "
#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((char *)(expr) + (offset)))
s16 normalize(s16 value);
void f(Vertex *out, void *texture, int mode) {
    s16 coord;
    coord = M2C_FIELD(texture, u8 *, 0) * 0x10;
    out->s = normalize(coord);
    out++;
    if (mode != 16) {
        s16 palette;
        palette = 1;
        coord = M2C_FIELD(texture, u8 *, 0) * 0x10;
        if (palette) goto ready;
        out->y = 2;
ready:
        *(s16 *)((u8 *)out + 8) = coord;
    }
    coord = M2C_FIELD(texture, u8 *, 2) * 16;
    out->t = normalize(coord);
}
";

    #[test]
    fn scopes_only_the_overlay_coordinate() {
        let children = variants(&cs(SAMPLE), &cs("f"), &cs(HEADER));
        let [(_, candidate)] = children.as_slice() else {
            panic!("expected one candidate")
        };
        let expected = SAMPLE
            .replace(
                "        s16 palette;",
                "        s16 textureLocal_coord;\n        s16 palette;",
            )
            .replace("        coord =", "        textureLocal_coord =")
            .replace("+ 8) = coord;", "+ 8) = textureLocal_coord;");
        assert_eq!(candidate, &cs(&expected));
    }

    #[test]
    fn leaves_reads_that_can_see_the_previous_phase_alone() {
        for unsafe_source in [
            SAMPLE.replace("    out++;", "    if (mode) goto ready;\n    out++;"),
            SAMPLE.replace("    out++;", "    out->z = coord;\n    out++;"),
            SAMPLE.replace("    out++;", "    use(&coord);\n    out++;"),
            SAMPLE.replace(
                "        palette = 1;",
                "        palette = 1;\n        if (mode)",
            ),
            SAMPLE.replace("ready:", "case 3:"),
        ] {
            assert!(variants(&cs(&unsafe_source), &cs("f"), &cs(HEADER)).is_empty());
        }
    }
}
