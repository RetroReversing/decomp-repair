//! Keep a masked and scaled texture coordinate in a word until the halfword store.
use super::case_temporary_repairs::{depth_at, switches};
use super::integer_abi::scalar;
use super::integer_repair_support::{edit, view, View, IDENT};
use super::paired_case_shade_lifetimes::{arms, independent};
use super::pattern_repairs::{contains, finditer, group, re, re_m, span, Edit};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "widen_scaled_texture_coordinate";
type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 115,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

// Some arms decode a coordinate in both the projected and stored-texture
// paths. Let those arms keep their own word-sized local.
fn scoped_overlay_edits(
    part: &View,
    dispatches: &[(usize, usize)],
    name: &str,
    writes: &[usize],
    reads: &[usize],
) -> Vec<Edit> {
    let name_chars = cs(name);
    for &(start, end) in dispatches {
        if !writes
            .iter()
            .chain(reads)
            .all(|&pos| start < pos && pos < end)
        {
            continue;
        }
        let Some(arms) = arms(&part.clean, start, end) else {
            continue;
        };
        let used = |(lo, hi)| {
            writes
                .iter()
                .filter(move |&&at| lo <= at && at < hi)
                .count()
        };
        let active: Vec<_> = arms
            .into_iter()
            .filter(|&arm| used(arm) != 0 || reads.iter().any(|&at| arm.0 <= at && at < arm.1))
            .collect();
        let selected: Vec<_> = active
            .iter()
            .copied()
            .filter(|&arm| used(arm) >= 2 && part.clean[arm.0] == '{')
            .collect();
        if selected.len() < 2
            || selected.len() == active.len()
            || !active
                .iter()
                .all(|&arm| independent(part, arm, &[&name_chars]))
        {
            continue;
        }
        return selected
            .into_iter()
            .map(|(start, _)| {
                let at = start + 1;
                (at, at, cs(&format!("\n    s32 {name};")))
            })
            .collect();
    }
    vec![]
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    if !contains(source, "& 0xFF") && !contains(source, "M2C_FIELD") {
        return vec![];
    }
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let mut context = header.to_vec();
    context.push('\n');
    context.extend_from_slice(&clean[..part.opening]);
    let arch = cs("mips");
    if contains(&context, "##")
        || re_m(r"^[ \t]*#").search(part.body(), 0).is_some()
        || scalar(&cs("s16"), &context, Some(&arch), &[]) != Some((16, true))
        || scalar(&cs("s32"), &context, Some(&arch), &[]) != Some((32, true))
        || re(r"\btypedef\b[^;{}]*\bvolatile\b[^;{}]*\b(?:s16|s32)\s*;")
            .search(&context, 0)
            .is_some()
    {
        return vec![];
    }

    let declaration = re_m(&format!(
        r"^[ \t]*(s16|s32)[ \t]+({IDENT})[ \t]*;[ \t]*\r?$"
    ));
    let macros = re_m(r"^[ \t]*#[ \t]*define\b(?:[^\r\n\\]|\\[^\r\n]|\\\r?\n)*");
    let macro_definitions = finditer(&macros, &context, 0, context.len());
    let field_macro = re_m(r"^[ \t]*#[ \t]*(?:define|undef)[ \t]+\bM2C_FIELD\b");
    let field_override = finditer(&field_macro, &context, 0, context.len())
        .iter()
        .any(|hit| {
            let start = span(hit, 0).0;
            let end = context[start..]
                .iter()
                .position(|&ch| ch == '\n')
                .map_or(context.len(), |p| start + p);
            let compact: String = context[start..end]
                .iter()
                .filter(|ch| !ch.is_whitespace())
                .collect();
            compact != "#defineM2C_FIELD(expr,type_ptr,offset)(*(type_ptr)((s8*)(expr)+(offset)))"
        });
    let byte_type_ok = scalar(&cs("u8"), &context, Some(&arch), &[]) == Some((8, false));
    let dispatches = if re(r"\bgoto\s*\*|&&\s*[A-Za-z_]\w*\s*[,;]")
        .search(part.body(), 0)
        .is_none()
    {
        switches(clean, part.opening, part.end)
    } else {
        vec![]
    };
    let mut out = Vec::new();
    for decl in finditer(&declaration, clean, part.opening, part.end) {
        let local: String = group(clean, &decl, 2).iter().collect();
        let token = re(&format!(r"\b{local}\b"));
        let reads = re_m(&format!(
            concat!(
                r"^[ \t]*(?:({id})->[st]|\*\(s16[ \t]*\*\)\(\(u8[ \t]*\*\){id}[ \t]*\+[ \t]*(?:8|10|0[xX][8aA])\))",
                r"[ \t]*=[ \t]*(\(s16\)[ \t]*)?({local});[ \t]*\r?$"
            ),
            id = IDENT,
            local = local,
        ));
        let masked = format!(r"\(\({IDENT} & 0xFF\) \* (?:0x10|16)\)");
        let byte_load =
            format!(r"M2C_FIELD\({IDENT}, u8 \*, (?:[0-9]+|0x[0-9a-fA-F]+)\) \* (?:0x10|16)");
        // The app supplies M2C_FIELD when the context has no replacement.
        let written_value = if byte_type_ok && !field_override {
            format!(r"(?:{masked}|{byte_load})")
        } else {
            masked
        };
        let writes = re_m(&format!(r"^[ \t]*({local}) = {written_value};[ \t]*\r?$"));
        let mentions = finditer(&token, clean, part.opening, part.end);
        let loads = finditer(&writes, clean, part.opening, part.end);
        // Each definition lies in 0..4080. Any other use could observe the wider
        // object, so require a halfword store at every read.
        if loads.len() < 2 {
            continue;
        }
        let stores = finditer(&reads, clean, part.opening, part.end);
        if stores.len() != loads.len()
            || mentions.len() != 1 + loads.len() + stores.len()
            || stores.iter().any(|hit| {
                // The explicit cast or pointer type already proves the halfword store.
                if hit[4].is_some() || hit[2].is_none() {
                    return false;
                }
                let cursor: String = group(clean, hit, 1).iter().collect();
                let pointer = re_m(&format!(r"^[ \t]*extern[ \t]+({IDENT})[ \t]*\*[ \t]*{cursor};"));
                let Some(declaration) = pointer.search(&context, 0) else {
                    return true;
                };
                let kind: String = group(&context, &declaration, 1).iter().collect();
                let layout = re(&format!(
                    concat!(
                        r"\btypedef\s+struct\s*\{{\s*s16\s+x\s*,\s*y\s*,\s*z\s*;\s*",
                        r"[su]16\s+{id}\s*;\s*s16\s+s\s*,\s*t\s*,\s*rg\s*,\s*ba\s*;\s*\}}\s*{kind}\s*;"
                    ),
                    id = IDENT,
                    kind = kind,
                ));
                layout.search(&context, 0).is_none()
            })
            || macro_definitions
                .iter()
                .any(|m| token.search(group(&context, m, 0), 0).is_some())
        {
            continue;
        }
        let (a, b) = span(&decl, 1);
        let widen = &clean[a..b] == cs("s16");
        if widen {
            out.push((cs(FAMILY), edit(source, &[(a, b, cs("s32"))])));
        }
        if !dispatches.is_empty() && depth_at(clean, part.opening + 1, span(&decl, 0).0) == 0 {
            let writes: Vec<_> = loads.iter().map(|hit| span(hit, 0).0).collect();
            let reads: Vec<_> = stores.iter().map(|hit| span(hit, 0).0).collect();
            let mut scoped = scoped_overlay_edits(&part, &dispatches, &local, &writes, &reads);
            if !scoped.is_empty() {
                if widen {
                    scoped.push((a, b, cs("s32")));
                }
                out.push((cs(FAMILY), edit(source, &scoped)));
            }
        }
        if out.len() >= 12 {
            break;
        }
    }
    out
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    if name != "widen_scaled_texture_coordinate.variants" {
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

    const HEADER: &str = "typedef signed short s16;\ntypedef signed int s32;\n";
    const FUNCTION: &str = concat!(
        "void f(void) {\ns16 texture;\n",
        "if (choose) {\ntexture = ((a & 0xFF) * 0x10);\nout->t = (s16) texture;\n}\n",
        "else {\ntexture = ((b & 0xFF) * 0x10);\nout->t = (s16) texture;\n}\n}\n",
    );

    #[test]
    fn widens_shared_texture_offset_before_halfword_stores() {
        let expected = FUNCTION.replace("s16 texture;", "s32 texture;");
        assert_eq!(
            variants(&cs(FUNCTION), &cs("f"), &cs(HEADER)),
            vec![(cs(FAMILY), cs(&expected))]
        );
    }

    #[test]
    fn accepts_unsigned_byte_reads_and_proven_member_types() {
        let body = format!(
            "extern Vertex *out;\n{}",
            FUNCTION
                .replace("((a & 0xFF) * 0x10)", "M2C_FIELD(coords, u8 *, 0) * 0x10")
                .replace("((b & 0xFF) * 0x10)", "M2C_FIELD(coords, u8 *, 0) * 0x10")
                .replace("(s16) texture", "texture")
        );
        let header = format!(
            "{HEADER}typedef unsigned char u8;\ntypedef struct {{ s16 x, y, z; u16 flag; s16 s, t, rg, ba; }} Vertex;"
        );
        let expected = body.replace("s16 texture;", "s32 texture;");
        assert_eq!(
            variants(&cs(&body), &cs("f"), &cs(&header)),
            vec![(cs(FAMILY), cs(&expected))]
        );
        let overridden = format!("{header}\n#define M2C_FIELD(a,b,c) 65536");
        assert!(variants(&cs(&body), &cs("f"), &cs(&overridden)).is_empty());
        let wide = header.replace("s16 s, t, rg, ba;", "s32 s, t, rg, ba;");
        assert!(variants(&cs(&body), &cs("f"), &cs(&wide)).is_empty());
    }

    #[test]
    fn accepts_mixed_named_and_raw_halfword_stores() {
        let body = FUNCTION.replacen(
            "out->t = (s16) texture;",
            "*(s16 *)((u8 *)out + 10) = texture;",
            1,
        );
        let expected = body.replace("s16 texture;", "s32 texture;");
        assert_eq!(
            variants(&cs(&body), &cs("f"), &cs(HEADER)),
            vec![(cs(FAMILY), cs(&expected))]
        );
        let wide = body.replace("*(s16 *)", "*(s32 *)");
        assert!(variants(&cs(&wide), &cs("f"), &cs(HEADER)).is_empty());
    }

    #[test]
    fn scopes_the_wide_local_in_arms_with_two_decoders() {
        let source = r#"void f(int mode) {
    s32 texture;
    switch (mode) {
    case 1:
    {
        if (flag) {
            texture = ((a & 0xFF) * 0x10);
            out->t = (s16) texture;
        } else {
            texture = ((b & 0xFF) * 0x10);
            out->t = (s16) texture;
        }
    }
    break;
    case 2:
    {
        if (flag) {
            texture = ((c & 0xFF) * 0x10);
            *(s16 *)((u8 *)out + 10) = texture;
        } else {
            texture = ((d & 0xFF) * 0x10);
            *(s16 *)((u8 *)out + 10) = texture;
        }
    }
    break;
    default:
    {
        texture = ((a & 0xFF) * 0x10);
        out->t = (s16) texture;
    }
    break;
    }
}
"#;
        let variants = variants(&cs(source), &cs("f"), &cs(HEADER));
        assert_eq!(variants.len(), 1);
        let candidate: String = variants[0].1.iter().collect();
        assert_eq!(candidate.matches("s32 texture;").count(), 3);
        assert!(candidate.contains("default:\n    {\n        texture ="));
        let unrelated =
            source.replace("    s32 texture;\n", "    {\n        s32 texture;\n    }\n");
        assert!(super::variants(&cs(&unrelated), &cs("f"), &cs(HEADER)).is_empty());
    }

    #[test]
    fn requires_a_bounded_value_and_explicit_halfword_uses() {
        for input in [
            FUNCTION.replace("a & 0xFF", "a & 0xFFFF"),
            FUNCTION.replace("if (choose)", "use(&texture);\nif (choose)"),
            FUNCTION.replace("out->t = (s16) texture", "emit(texture)"),
        ] {
            assert!(variants(&cs(&input), &cs("f"), &cs(HEADER)).is_empty());
        }
    }
}
