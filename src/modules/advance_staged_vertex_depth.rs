//! Try publishing a staged vertex depth before the independent texture and color fields.
use super::integer_repair_support::{address_taken, edit, view, IDENT};
use super::pattern_repairs::{contains, finditer, group, re, re_m, span};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "advance_staged_vertex_depth";
type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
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
    out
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
}
