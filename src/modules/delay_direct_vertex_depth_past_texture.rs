//! Try the texture-first store order for a vertex copied between distinct screen and output records.
use super::integer_repair_support::{address_taken, edit, view, IDENT};
use super::pattern_repairs::{contains, finditer, group, re, re_m, span, Edit};
use super::{cs, RustRepairMeta};
use std::collections::BTreeMap;

const FAMILY: &str = "delay_direct_vertex_depth_past_texture";
const TEXTURE_ORDER: &str = "reverse_adjacent_vertex_texture_stores";
type Text = Vec<char>;

struct Site {
    depth: [Edit; 2],
    texture: Edit,
}

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY, TEXTURE_ORDER],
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
    let Some(function) = view(source, name) else {
        return vec![];
    };
    let clean = &function.clean;
    let mut context = header.to_vec();
    context.push('\n');
    context.extend_from_slice(&clean[..function.opening]);
    if contains(&context, "##")
        || re_m(r"^[ \t]*#").search(function.body(), 0).is_some()
        || re(r"\btypedef\b[^;{}]*\bvolatile\b[^;{}]*\b[su](?:8|16|32)\s*;")
            .search(&context, 0)
            .is_some()
    {
        return vec![];
    }

    let spell = |chars: &[char]| chars.iter().collect::<String>();
    let macro_named = |id: &str| {
        re_m(&format!(r"^[ \t]*#[ \t]*(?:define|undef)[ \t]+{id}\b"))
            .search(&context, 0)
            .is_some()
    };
    let volatile = |id: &str| {
        re_m(&format!(
            r"^[ \t]*[^;{{}}\r\n]*\bvolatile\b[^;{{}}\r\n]*\b{id}\b"
        ))
        .search(&context, 0)
        .is_some()
            || re_m(&format!(
                r"^[ \t]*[^;{{}}\r\n]*\bvolatile\b[^;{{}}\r\n]*\b{id}\b"
            ))
            .search(function.body(), 0)
            .is_some()
    };
    let external_type = |id: &str| {
        let pointer = re_m(&format!(r"^[ \t]*extern[ \t]+({IDENT})[ \t]*\*[ \t]*{id};"));
        let found = finditer(&pointer, &context, 0, context.len());
        (found.len() == 1).then(|| spell(group(&context, &found[0], 1)))
    };
    let shadows_pointer = |id: &str| {
        re_m(&format!(
            r"^[ \t]*(?:[A-Za-z_]\w*[ \t]+)+\**\s*{id}[ \t]*[=;\[,]"
        ))
        .search(function.body(), 0)
        .is_some()
    };
    let runs = re_m(&format!(
        concat!(
            r"^[ \t]*\*\(s16 \*\)({id}) = \(u16\) \(u16\) ({id})->x;\r?\n",
            r"[ \t]*\1->y = \(s16\) -\(s16\) \(u16\) \2->y;\r?\n",
            r"([ \t]*\1->z = \(s16\) -\(s16\) \(u16\) \2->z;\r?\n)",
            r"[ \t]*\1->s = (?:\(s16\) )?({id});\r?\n",
            r"[ \t]*\1->t = (?:\(s16\) )?({id});\r?\n"
        ),
        id = IDENT,
    ));
    let mut groups: BTreeMap<(String, String, String), Vec<Site>> = BTreeMap::new();
    for hit in finditer(&runs, clean, function.opening + 1, function.end) {
        let (start, end) = span(&hit, 0);
        if source[start..end] != clean[start..end] {
            continue;
        }
        let output = spell(group(clean, &hit, 1));
        let screen = spell(group(clean, &hit, 2));
        let (Some(output_kind), Some(screen_kind)) =
            (external_type(&output), external_type(&screen))
        else {
            continue;
        };
        if output_kind == screen_kind
            || volatile(&output)
            || volatile(&screen)
            || shadows_pointer(&output)
            || shadows_pointer(&screen)
            || address_taken(function.body(), &cs(&output))
            || re_m(&format!(r"^[ \t]*{output}[ \t]*="))
                .search(function.body(), 0)
                .is_some()
            || [
                "x",
                "y",
                "z",
                "s",
                "t",
                "s16",
                "u16",
                &output,
                &screen,
                &output_kind,
                &screen_kind,
            ]
            .iter()
            .any(|id| macro_named(id))
        {
            continue;
        }
        let output_layout = re(&format!(
            r"\btypedef\s+struct\s*\{{\s*s16\s+x\s*,\s*y\s*,\s*z\s*;\s*u16\s+{IDENT}\s*;\s*s16\s+s\s*,\s*t\s*,\s*rg\s*,\s*ba\s*;\s*\}}\s*{output_kind}\s*;"
        ));
        let screen_layout = re(&format!(
            r"\btypedef\s+struct\s*\{{\s*s16\s+{IDENT}\s*,\s*x\s*,\s*y\s*,\s*z\s*;\s*{IDENT}\s+{IDENT}\s*;\s*\}}\s*{screen_kind}\s*;"
        ));
        // The screen pointer is derived from a separate coordinate table. Reject
        // rewrites where either layout or the origin of the screen row is unknown.
        let screen_row = re_m(&format!(
            r"^[ \t]*{screen} = \({screen_kind} \*\)\(({IDENT}) \+ ({IDENT})\);"
        ));
        let rows = finditer(&screen_row, clean, function.opening + 1, start);
        let Some(row) = rows.last() else { continue };
        let table = spell(group(clean, row, 2));
        let table_base = re_m(&format!(r"^[ \t]*{table} = 0x[89ABab][0-9A-Fa-f]{{7}};"));
        if output_layout.search(&context, 0).is_none()
            || screen_layout.search(&context, 0).is_none()
            || table_base
                .search(&clean[function.opening..span(row, 0).0], 0)
                .is_none()
            || table == output
            || macro_named(&table)
            || address_taken(function.body(), &cs(&table))
        {
            continue;
        }
        let texture_s = spell(group(clean, &hit, 4));
        let texture_t = spell(group(clean, &hit, 5));
        if [&texture_s, &texture_t].into_iter().any(|id| {
            macro_named(id)
                || volatile(id)
                || id == &output
                || id == &screen
                || address_taken(function.body(), &cs(id))
                || re_m(&format!(r"^[ \t]*[su](?:16|32)[ \t]+{id};"))
                    .search(&clean[function.opening..start], 0)
                    .is_none()
        }) {
            continue;
        }
        let (lo, hi) = span(&hit, 3);
        let Some(relative_split) = source[hi..end].iter().position(|&ch| ch == '\n') else {
            continue;
        };
        let split = hi + relative_split + 1;
        let reversed_texture = source[split..end]
            .iter()
            .chain(&source[hi..split])
            .copied()
            .collect();
        groups
            .entry((screen, texture_s, texture_t))
            .or_default()
            .push(Site {
                depth: [(lo, hi, vec![]), (end, end, source[lo..hi].to_vec())],
                texture: (hi, end, reversed_texture),
            });
    }
    let mut result = vec![];
    let mut groups: Vec<_> = groups.into_values().collect();
    groups.sort_by_key(|sites| sites[0].depth[0].0);
    for sites in groups.iter().take(12) {
        if sites.len() > 1 {
            let edits: Vec<_> = sites
                .iter()
                .flat_map(|site| site.depth.iter().cloned())
                .collect();
            result.push((cs(FAMILY), edit(source, &edits)));
        }
        if sites.len() > 2 {
            for pair in sites.windows(2).take(4) {
                let edits: Vec<_> = pair
                    .iter()
                    .flat_map(|site| site.depth.iter().cloned())
                    .collect();
                result.push((cs(FAMILY), edit(source, &edits)));
            }
        }
        result.extend(
            sites
                .iter()
                .take(4)
                .map(|site| (cs(FAMILY), edit(source, &site.depth))),
        );
    }
    // The coordinate stores are adjacent and each reads only an independent
    // scalar. Keep their swap separate from the depth-order experiments.
    for sites in groups.iter().take(12) {
        if sites.len() > 1 {
            let edits: Vec<_> = sites.iter().map(|site| site.texture.clone()).collect();
            result.push((cs(TEXTURE_ORDER), edit(source, &edits)));
        }
        if sites.len() > 2 {
            for pair in sites.windows(2).take(4) {
                let edits: Vec<_> = pair.iter().map(|site| site.texture.clone()).collect();
                result.push((cs(TEXTURE_ORDER), edit(source, &edits)));
            }
        }
        result.extend(sites.iter().take(2).map(|site| {
            (
                cs(TEXTURE_ORDER),
                edit(source, std::slice::from_ref(&site.texture)),
            )
        }));
    }
    result
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    if name != "delay_direct_vertex_depth_past_texture.variants" {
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

    const DECLARATIONS: &str = concat!(
        "typedef struct { s16 x, y, z; u16 flag; s16 s, t, rg, ba; } Output;\n",
        "typedef struct { s16 zero, x, y, z; s32 projected; } Screen;\n",
        "extern Output *out;\nextern Screen *screen;\n",
    );

    const VERTEX: &str = concat!(
        "*(s16 *)out = (u16) (u16) screen->x;\n",
        "out->y = (s16) -(s16) (u16) screen->y;\n",
        "out->z = (s16) -(s16) (u16) screen->z;\n",
        "out->s = (s16) u;\nout->t = v;\n",
        "out->rg = rg;\nout->ba = ba;\nout++;\n",
    );

    fn source() -> String {
        format!(
            "{DECLARATIONS}void draw(void) {{\ns16 u;\ns16 v;\ns32 table;\ns32 offset;\n\
                 table = 0x90004000;\nscreen = (Screen *)(offset + table);\n{VERTEX}{VERTEX}}}\n"
        )
    }

    #[test]
    fn delays_each_depth_in_a_pair_of_texture_coordinate_runs() {
        let original = source();
        let children: Vec<_> = variants(&cs(&original), &cs("draw"), &[])
            .into_iter()
            .filter(|(family, _)| *family == cs(FAMILY))
            .collect();
        assert_eq!(children.len(), 3);
        let late = "out->z = (s16) -(s16) (u16) screen->z;\n";
        let grouped = original
            .replace(late, "")
            .replace("out->t = v;\n", &format!("out->t = v;\n{late}"));
        assert_eq!(children[0], (cs(FAMILY), cs(&grouped)));
    }

    #[test]
    fn reverses_the_two_texture_writes_without_moving_the_depth() {
        let initial = source();
        let children: Vec<_> = variants(&cs(&initial), &cs("draw"), &[])
            .into_iter()
            .filter(|(family, _)| *family == cs(TEXTURE_ORDER))
            .collect();
        let actual = initial.replace(
            "out->s = (s16) u;\nout->t = v;\n",
            "out->t = v;\nout->s = (s16) u;\n",
        );
        assert_eq!(children.len(), 3);
        assert_eq!(children[0], (cs(TEXTURE_ORDER), cs(&actual)));
    }

    #[test]
    fn rejects_volatile_aliasing_and_unknown_screen_tables() {
        let seed = source();
        for changed in [
            seed.replace("extern Output *out", "extern volatile Output *out"),
            seed.replace("extern Screen *screen", "extern Output *screen"),
            seed.replace("table = 0x90004000;", "table = other;"),
            seed.replace("s16 u;", "volatile s16 u;"),
            seed.replace("s16 u;", "Output *out;\ns16 u;"),
            seed.replace("s16 u;", "Screen *screen;\ns16 u;"),
            seed.replace("out->s = (s16) u;", "out->s = (s16) screen->z;"),
            seed.replace("screen = (Screen *)", "use(&u);\nscreen = (Screen *)"),
            seed.replace(
                "screen = (Screen *)",
                "out = (Output *)table;\nscreen = (Screen *)",
            ),
            seed.replace("out->s = (s16) u;", "#define u other\nout->s = (s16) u;"),
        ] {
            assert!(variants(&cs(&changed), &cs("draw"), &[]).is_empty());
        }
    }
}
