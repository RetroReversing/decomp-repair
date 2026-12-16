//! Try publishing a staged vertex depth before the independent texture and color fields.
use super::integer_repair_support::{address_taken, edit, view, IDENT};
use super::pattern_repairs::{contains, finditer, group, re, re_m, span};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "advance_staged_vertex_depth";
const ADVANCE_READ: &str = "advance_staged_vertex_depth_read";
type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY, ADVANCE_READ],
    needs: &["source", "name", "header"],
    order: 109,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    if !contains(source, "->rg = ") || !contains(source, "->ba = ") {
        return vec![];
    }
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let mut context = header.to_vec();
    context.push('\n');
    context.extend_from_slice(&clean[..part.opening]);
    if contains(&context, "##") || re_m(r"^[ \t]*#").search(part.body(), 0).is_some() {
        return vec![];
    }

    // The intervening stores read local scalars or the member of a local byte
    // record. Keep the input coordinate read in place and move only its store.
    let run = re_m(&format!(
        concat!(
            r"^[ \t]*\{{[ \t]*\r?\n",
            r"[ \t]*s16 ({id});[ \t]*\r?\n",
            r"[ \t]*\*\(s16 \*\)({id}) = \(u16\) \(u16\) ({id})->x;\r?\n",
            r"[ \t]*\2->y = \(s16\) -\(s16\) \(u16\) \3->y;\r?\n",
            r"[ \t]*\1 = \(s16\) -\(s16\) \(u16\) \3->z;\r?\n",
            r"([ \t]*\2->s = (?:\(s16\) )?({id});\r?\n)",
            r"[ \t]*\2->t = (?:\(s16\) )?({id});\r?\n",
            r"[ \t]*\{{\r?\n",
            r"[ \t]*s32 ({id}) = \(\(s32\) \(({id}) << 0x10\) >> 8\);\r?\n",
            r"[ \t]*\2->rg = \(s16\) \(\7 \+ ({id})\);\r?\n",
            r"[ \t]*\}}\r?\n",
            r"[ \t]*\{{\r?\n",
            r"[ \t]*s32 ({id}) = \(\(s32\) \(({id}) << 0x10\) >> 8\);\r?\n",
            r"[ \t]*\2->ba = \(s16\) \(\10 \+ (?:\(({id}) & 0xFF\)|({id})(?:\.({id}))?)\);\r?\n",
            r"[ \t]*\}}\r?\n",
            r"([ \t]*\2->z = \1;\r?\n)",
            r"[ \t]*\2\+\+;\r?\n[ \t]*\}}"
        ),
        id = IDENT,
    ));
    let spell = |chars: &[char]| chars.iter().collect::<String>();
    let mut out = Vec::new();
    for hit in finditer(&run, clean, part.opening, part.end) {
        let (start, end) = span(&hit, 0);
        if source[start..end] != clean[start..end] {
            continue;
        }
        let cursor = spell(group(clean, &hit, 2));
        let pointer = re_m(&format!(
            r"^[ \t]*extern[ \t]+({IDENT})[ \t]*\*[ \t]*{cursor};"
        ));
        let Some(decl) = pointer.search(&context, 0) else {
            continue;
        };
        let kind = spell(group(&context, &decl, 1));
        let layout = re(&format!(
            concat!(
                r"\btypedef\s+struct\s*\{{\s*s16\s+x\s*,\s*y\s*,\s*z\s*;\s*",
                r"[su]16\s+{id}\s*;\s*s16\s+s\s*,\s*t\s*,\s*rg\s*,\s*ba\s*;\s*\}}\s*{kind}\s*;"
            ),
            id = IDENT,
            kind = kind,
        ));
        let macro_named = |identifier: &str| {
            re_m(&format!(
                r"^[ \t]*#[ \t]*(?:define|undef)[ \t]+{identifier}\b"
            ))
            .search(&context, 0)
            .is_some()
        };
        let has_volatile = |identifier: &str| {
            re_m(&format!(
                r"^[ \t]*[^;{{}}\r\n]*\bvolatile\b[^;{{}}\r\n]*\b{identifier}\b"
            ))
            .search(source, 0)
            .is_some()
        };
        if layout.search(&context, 0).is_none()
            || has_volatile(&cursor)
            || [
                "x",
                "y",
                "z",
                "s",
                "t",
                "rg",
                "ba",
                "s16",
                "u16",
                cursor.as_str(),
                kind.as_str(),
            ]
            .iter()
            .any(|identifier| macro_named(identifier))
            || re(r"\btypedef\b[^;{}]*\bvolatile\b[^;{}]*\b[su](?:8|16|32)\s*;")
                .search(&context, 0)
                .is_some()
        {
            continue;
        }

        let mut reads = vec![5, 6, 8, 9, 11];
        reads.push(if hit[24].is_some() { 12 } else { 13 });
        if reads.into_iter().any(|slot| {
            let variable = spell(group(clean, &hit, slot));
            let declaration = if slot == 13 && hit[28].is_some() {
                let member = spell(group(clean, &hit, 14));
                format!(r"(?m)^[ \t]*struct\s*\{{\s*[su]8\s+{member}\s*;\s*\}}\s*{variable}\s*;")
            } else {
                format!(r"(?m)^[ \t]*[su](?:8|16|32)[ \t]+{variable}\s*;")
            };
            variable == cursor
                || re(&declaration)
                    .search(&clean[part.opening..start], 0)
                    .is_none()
                || macro_named(&variable)
                || has_volatile(&variable)
                || address_taken(part.body(), &cs(&variable))
        }) {
            continue;
        }
        let insertion = span(&hit, 4).0;
        let store = span(&hit, 15);
        let edits = [
            (insertion, insertion, source[store.0..store.1].to_vec()),
            (store.0, store.1, vec![]),
        ];
        out.push((cs(FAMILY), edit(source, &edits)));
        if out.len() >= 16 {
            break;
        }
    }
    out.extend(advance_projected_depth_reads(source, &part, header, &context));
    out
}

// A captured input pointer can supply depth before the two output
// texture stores, provided the normalizer cannot change that input.
fn advance_projected_depth_reads(
    source: &[char],
    part: &super::integer_repair_support::View,
    header: &[char],
    context: &[char],
) -> Vec<(Text, Text)> {
    let clean = &part.clean;
    let macros = re_m(&format!(r"^[ \t]*#[ \t]*(?:define|undef)[ \t]+({IDENT})"))
        .find_all(context);
    let identifier = re(IDENT);
    let ordinary = |text: &[char]| {
        !identifier.find_all(text).iter().any(|word| {
            macros.iter().any(|m| group(text, word, 0) == group(context, m, 1))
        })
    };
    let arch = cs("mips");
    if [("s16", 16, true), ("s32", 32, true), ("u16", 16, false), ("u32", 32, false)]
        .iter()
        .any(|&(ty, bits, signed)| {
            super::integer_abi::scalar(&cs(ty), context, Some(&arch), &[]) != Some((bits, signed))
        })
    {
        return vec![];
    }
    let spell = |chars: &[char]| chars.iter().collect::<String>();
    let block = |at| super::c_scan::enclosing_block(clean, at as isize, part.opening as isize);
    let mut proposals = Vec::new();
    for cursor in super::vertex_texture_scalar_stores::texture_cursors(
        source, clean, header, part.opening, part.end,
    ) {
        let pattern = re_m(&format!(
            concat!(
                r"^[ \t]*\*\(s16 \*\){cursor} = \(u16\) \(u16\) ({id})->x;\r?\n",
                r"[ \t]*{cursor}->y = \(s16\) -\(s16\) \(u16\) \1->y;\r?\n",
                r"([ \t]*do \{{\r?\n[ \t]*{cursor}->s = ({id})\({id}\);\r?\n",
                r"[ \t]*\}} while \(0\);\r?\n[ \t]*{cursor}->t = {id};\r?\n)",
                r"([ \t]*({id}) = \(s16\) -\(s16\) \(u16\) \1->z;\r?\n)",
            ),
            cursor = cursor,
            id = IDENT,
        ));
        for hit in finditer(&pattern, clean, part.opening + 1, part.end) {
            let (start, end) = span(&hit, 0);
            let name = group(clean, &hit, 1);
            let depth = group(clean, &hit, 5);
            let pointer = spell(name);
            let depth_name = spell(depth);
            let decl = re_m(&format!(r"^[ \t]*({IDENT}) \*({pointer});\r?$"));
            let declarations = finditer(&decl, clean, part.opening + 1, start);
            let [declaration] = declarations.as_slice() else { continue };
            let bind = span(declaration, 2).0;
            let initializer = re_m(&format!(r"^[ \t]*{pointer} = ({IDENT});\r?$"));
            let initializers = finditer(&initializer, clean, bind, start);
            let [initializer] = initializers.as_slice() else { continue };
            let original = spell(group(clean, initializer, 1));
            let pointer_type = spell(group(clean, declaration, 1));
            let helper = spell(group(clean, &hit, 3));
            let Some((helper_start, helper_end)) =
                super::capture_next_vertex_input::halfword_normalizer_span(context, &helper)
            else {
                continue;
            };
            let depth_decl = re_m(&format!(r"^[ \t]*s16 ({depth_name});\r?$"));
            let depths = finditer(&depth_decl, clean, part.opening + 1, start);
            let [depth_decl] = depths.as_slice() else { continue };
            let depth_at = span(depth_decl, 1).0;
            let commit = re_m(&format!(r"^[ \t]*{cursor}->z = {depth_name};\r?$"));
            let next = re_m(&format!(r"^[ \t]*{cursor}\+\+;\r?$"));
            let bound = finditer(&next, clean, end, part.end).first().map(|m| span(m, 0).0);
            let Some(bound) = bound else { continue };
            let placement = span(&hit, 2).0;
            let captured = span(&hit, 4);
            if source[start..end] != clean[start..end]
                || !ordinary(&clean[start..end])
                || !ordinary(&context[helper_start..helper_end])
                || !ordinary(&clean[bind..span(initializer, 0).1])
                || block(bind) != block(placement)
                || block(span(initializer, 1).0) != block(placement)
                || block(depth_at) != Some(part.opening as isize)
                || address_taken(part.body(), name)
                || address_taken(part.body(), depth)
                || super::loaded_byte_repairs::declarators(part.body(), name)
                    != [bind - part.opening - 1]
                || super::loaded_byte_repairs::declarators(part.body(), depth)
                    != [depth_at - part.opening - 1]
                || super::stage_repeated_vertex_depth_stores::ordinary_screen_pointer_type(
                    part, context, &original, &cursor,
                ).as_deref() != Some(pointer_type.as_str())
                || finditer(&commit, clean, end, bound).len() != 1
            {
                continue;
            }
            proposals.push((
                cs(ADVANCE_READ),
                edit(source, &[
                    (placement, placement, source[captured.0..captured.1].to_vec()),
                    (captured.0, captured.1, vec![]),
                ]),
            ));
            if proposals.len() == 8 {
                return proposals;
            }
        }
    }
    proposals
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    if name != "advance_staged_vertex_depth.variants" {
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

    const HEADER: &str = "typedef struct { s16 x, y, z; u16 flag; s16 s, t, rg, ba; } Vertex;\n";
    const BODY: &str = concat!(
        "extern Vertex *out;\nvoid f(void) {\n",
        "s16 u;\ns16 v;\nu16 r;\nu16 g;\nu16 b;\nu8 opacity;\n",
        "u = v = r = g = b = opacity = 1;\n",
        "{\ns16 depth;\n",
        "*(s16 *)out = (u16) (u16) in->x;\n",
        "out->y = (s16) -(s16) (u16) in->y;\n",
        "depth = (s16) -(s16) (u16) in->z;\n",
        "out->s = (s16) u;\nout->t = v;\n",
        "{\ns32 high = ((s32) (r << 0x10) >> 8);\n",
        "out->rg = (s16) (high + g);\n}\n",
        "{\ns32 high = ((s32) (b << 0x10) >> 8);\n",
        "out->ba = (s16) (high + (opacity & 0xFF));\n}\n",
        "out->z = depth;\nout++;\n}\n}\n",
    );

    #[test]
    fn moves_the_store_without_moving_its_load() {
        let children = variants(&cs(BODY), &cs("f"), &cs(HEADER));
        let expected = BODY
            .replace("out->z = depth;\n", "")
            .replace("out->s =", "out->z = depth;\nout->s =");
        assert_eq!(children, vec![(cs(FAMILY), cs(&expected))]);
    }

    #[test]
    fn leaves_volatile_or_aliased_packet_writes_alone() {
        for source in [
            BODY.replace("Vertex *out", "volatile Vertex *out"),
            BODY.replace("u16 g;", "volatile u16 g;"),
            BODY.replace("u = v", "publish(&g);\nu = v"),
            BODY.replace("high + g", "high + get_green()"),
        ] {
            assert!(variants(&cs(&source), &cs("f"), &cs(HEADER)).is_empty());
        }
    }

    #[test]
    fn advances_a_captured_depth_read_past_texture_without_moving_its_store() {
        let header = concat!(
            "typedef short s16;\ntypedef unsigned short u16;\ntypedef int s32;\ntypedef unsigned int u32;\n",
            "typedef struct { s16 x, y, z; u16 flag; s16 s, t, rg, ba; } Output;\n",
            "typedef struct { s16 pad, x, y, z; s32 clip; } Screen;\n",
            "extern Output *out;\nextern Screen *next;\n",
        );
        let source = concat!(
            "static __inline__ s16 narrow(s32 value) {\n",
            "value = (s32)((u32)value << 16);\nvalue >>= 16;\nreturn value;\n}\n",
            "void f(void) {\ns16 depth;\ns16 s;\ns16 t;\n{\nScreen *captured;\ncaptured = next;\n",
            "*(s16 *)out = (u16) (u16) captured->x;\n",
            "out->y = (s16) -(s16) (u16) captured->y;\n",
            "do {\nout->s = narrow(s);\n} while (0);\nout->t = t;\n",
            "depth = (s16) -(s16) (u16) captured->z;\n",
            "out->rg = s;\nout->z = depth;\nout->ba = t;\nout++;\n}\n}\n",
        );
        let capture = "depth = (s16) -(s16) (u16) captured->z;\n";
        let expected = source.replace(capture, "").replace("do {\n", &format!("{capture}do {{\n"));
        let proposals = |s: &str, h: &str| {
            variants(&cs(s), &cs("f"), &cs(h))
                .into_iter()
                .filter(|(name, _)| name == &cs(ADVANCE_READ))
                .collect::<Vec<_>>()
        };
        assert_eq!(proposals(source, header), [(cs(ADVANCE_READ), cs(&expected))]);
        for invalid in [
            source.replace("return value;", "return read_value(value);"),
            source.replace("captured->z", "next->z"),
            source.replace("out->t = t;", "out->t = read_t();"),
            source.replace("out->z = depth;", "out->z = t;"),
        ] {
            assert!(proposals(&invalid, header).is_empty(), "{invalid}");
        }
        assert!(proposals(source, &header.replace("extern Screen *next;", "extern volatile Screen *next;")).is_empty());
    }

}
