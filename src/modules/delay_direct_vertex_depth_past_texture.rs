//! Try the texture-first store order for a vertex copied between distinct screen and output records.
use super::integer_repair_support::{address_taken, edit, view, IDENT};
use super::pattern_repairs::{contains, finditer, group, re, re_m, span, Edit};
use super::{cs, RustRepairMeta};
use std::collections::BTreeMap;

const FAMILY: &str = "delay_direct_vertex_depth_past_texture";
const STAGED_DEPTH: &str = "stage_vertex_depth_before_late_store";
const TEXTURE_ORDER: &str = "reverse_adjacent_vertex_texture_stores";
const COLOR_ORDER: &str = "reverse_adjacent_vertex_color_stores";
type Text = Vec<char>;

struct Site {
    depth: [Edit; 2],
    texture: Edit,
}

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY, TEXTURE_ORDER, COLOR_ORDER, STAGED_DEPTH],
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
    let output_layout = |kind: &str| {
        re(&format!(
            r"\btypedef\s+struct\s*\{{\s*s16\s+x\s*,\s*y\s*,\s*z\s*;\s*u16\s+{IDENT}\s*;\s*s16\s+s\s*,\s*t\s*,\s*rg\s*,\s*ba\s*;\s*\}}\s*{kind}\s*;"
        ))
        .search(&context, 0)
        .is_some()
    };
    let runs = re_m(&format!(
        concat!(
            r"^[ \t]*\*\(s16 \*\)({id}) = \(u16\) \(u16\) ({id})->x;\r?\n",
            r"[ \t]*\1->y = \(s16\) -\(s16\) \(u16\) \2->y;\r?\n",
            r"([ \t]*\1->z = \(s16\) -\(s16\) \(u16\) \2->z;\r?\n)",
            r"[ \t]*\1->([st]) = (?:\(s16\) )?({id});\r?\n",
            r"[ \t]*\1->([st]) = (?:\(s16\) )?({id});\r?\n"
        ),
        id = IDENT,
    ));
    let mut groups: BTreeMap<(String, String, String, bool), Vec<Site>> = BTreeMap::new();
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
        if !output_layout(&output_kind)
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
        let first_coordinate = group(clean, &hit, 4);
        if first_coordinate == group(clean, &hit, 6) {
            continue;
        }
        let s_first = first_coordinate == ['s'];
        let (s_group, t_group) = if s_first { (5, 7) } else { (7, 5) };
        let texture_s = spell(group(clean, &hit, s_group));
        let texture_t = spell(group(clean, &hit, t_group));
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
            .entry((screen, texture_s, texture_t, s_first))
            .or_default()
            .push(Site {
                depth: [(lo, hi, vec![]), (end, end, source[lo..hi].to_vec())],
                texture: (hi, end, reversed_texture),
            });
    }
    let mut result = vec![];
    let mut groups: Vec<_> = groups.into_iter().collect();
    groups.sort_by_key(|(_, sites)| sites[0].depth[0].0);
    for (_, sites) in groups.iter().filter(|(key, _)| key.3).take(12) {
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
    for (_, sites) in groups.iter().take(12) {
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
    // Each halfword write has its own packed high byte and reads only
    // ordinary locals. Keep each calculation inside its original scope.
    let colors = re_m(&format!(
        concat!(
            r"(?m)^([ \t]*\{{\r?\n",
            r"[ \t]*s32 ({id}) = \(\(s32\) \(({id}) << 0x10\) >> 8\);\r?\n",
            r"[ \t]*({id})->rg = \(s16\) \(\2 \+ ({id})\);\r?\n[ \t]*\}}\r?\n)",
            r"([ \t]*\{{\r?\n",
            r"[ \t]*s32 ({id}) = \(\(s32\) \(({id}) << 0x10\) >> 8\);\r?\n",
            r"[ \t]*\4->ba = \(s16\) \(\7 \+ (?:\(({id}) & 0xFF\)|({id})(?:\.({id}))?)\);\r?\n",
            r"[ \t]*\}}\r?\n)"
        ),
        id = IDENT,
    ));
    let mut color_groups: BTreeMap<Vec<String>, Vec<Edit>> = BTreeMap::new();
    for hit in finditer(&colors, clean, function.opening + 1, function.end) {
        let (start, end) = span(&hit, 0);
        if source[start..end] != clean[start..end] {
            continue;
        }
        let output = spell(group(clean, &hit, 4));
        let Some(kind) = external_type(&output) else {
            continue;
        };
        if !output_layout(&kind)
            || volatile(&output)
            || shadows_pointer(&output)
            || address_taken(function.body(), &cs(&output))
            || [&output, &kind].iter().any(|id| macro_named(id))
            || ["rg", "ba", "s16", "s32"].iter().any(|id| macro_named(id))
        {
            continue;
        }
        let alpha = if hit[18].is_some() { 9 } else { 10 };
        let mut key = vec![output.clone()];
        if [3, 5, 8, alpha].into_iter().any(|index| {
            let value = spell(group(clean, &hit, index));
            let declaration = if index == 10 && hit[22].is_some() {
                let member = spell(group(clean, &hit, 11));
                if macro_named(&member) {
                    return true;
                }
                format!(r"(?m)^[ \t]*struct\s*\{{\s*[su]8\s+{member}\s*;\s*\}}\s*{value}\s*;")
            } else {
                format!(r"(?m)^[ \t]*[su](?:8|16|32)[ \t]+{value}\s*;")
            };
            let safe = value != output
                && !macro_named(&value)
                && !volatile(&value)
                && !address_taken(function.body(), &cs(&value))
                && re(&declaration)
                    .search(&clean[function.opening..start], 0)
                    .is_some();
            key.push(value);
            !safe
        }) {
            continue;
        }
        if [2, 7]
            .into_iter()
            .any(|index| macro_named(&spell(group(clean, &hit, index))))
        {
            continue;
        }
        let split = span(&hit, 1).1;
        let replacement = source[split..end]
            .iter()
            .chain(&source[start..split])
            .copied()
            .collect();
        color_groups
            .entry(key)
            .or_default()
            .push((start, end, replacement));
    }
    let mut color_groups: Vec<_> = color_groups.into_values().collect();
    color_groups.sort_by_key(|edits| edits[0].0);
    for sites in color_groups.iter().take(12) {
        if sites.len() > 1 {
            result.push((cs(COLOR_ORDER), edit(source, sites)));
        }
        if sites.len() > 2 {
            result.extend(
                sites
                    .windows(2)
                    .take(4)
                    .map(|pair| (cs(COLOR_ORDER), edit(source, pair))),
            );
        }
        result.extend(
            sites
                .iter()
                .take(2)
                .map(|site| (cs(COLOR_ORDER), edit(source, std::slice::from_ref(site)))),
        );
    }
    // Keep the input read in its original place and publish the independent
    // z halfword after the texture and color writes.
    const TEMP: &str = "negativeOutputDepth";
    let staged_run = re_m(&format!(
        concat!(
            r"^[ \t]*\*\(s16 \*\)({id}) = \(u16\) \(u16\) ({id})->x;\r?\n",
            r"[ \t]*\1->y = \(s16\) -\(s16\) \(u16\) \2->y;\r?\n",
            r"([ \t]*)\1->z = (\(s16\) -\(s16\) \(u16\) \2->z);\r?\n",
            r"[ \t]*\1->s = ({id})\(({id})\);\r?\n",
            r"[ \t]*\1->t = ({id});\r?\n",
            r"[ \t]*\1->rg = \(s16\) \(({id}) \+ \(\(s32\) \(({id}) << 0x10\) >> 8\)\);\r?\n",
            r"[ \t]*\1->ba = \(s16\) \(({id})\.({id}) \+ \(\(s32\) \(({id}) << 0x10\) >> 8\)\);\r?\n",
            r"([ \t]*\1\+\+;\r?\n)",
        ),
        id = IDENT,
    ));
    let staged_sites = finditer(&staged_run, clean, function.opening + 1, function.end);
    if !staged_sites.is_empty()
        && !macro_named(TEMP)
        && re(&format!(r"\b{TEMP}\b")).search(clean, 0).is_none()
        && [("u8", (8, false)), ("s16", (16, true)), ("u16", (16, false)),
            ("s32", (32, true)), ("u32", (32, false))]
            .into_iter()
            .all(|(name, width)| {
                super::integer_abi::scalar(&cs(name), &context, Some(&cs("mips")), &[])
                    == Some(width)
            })
    {
        let identifier = re(IDENT);
        let signature = re(&format!(r"\b{}\s*\(([^{{}};]*)\)\s*$", spell(name)));
        let parameters = signature.search(&clean[..function.opening], 0)
            .map(|m| group(clean, &m, 1)).unwrap_or(&[]);
        let parameter = |id: &str| re(&format!(r"\b{id}\b")).search(parameters, 0).is_some();
        let pure_narrow = |name: &str| {
            re(&format!(
                concat!(r"\bstatic[ \t]+__inline__[ \t]+s16[ \t]+{name}\(s32[ \t]+({id})\)\s*\{{",
                        r"\s*\1 = \(s32\)\(\(u32\)\1 << 16\);\s*\1 >>= 16;\s*return \1;\s*\}}"),
                name = name, id = IDENT,
            )).search(&context, 0).is_some()
                && !parameter(name)
                && !shadows_pointer(name)
        };
        let named_stack_vector = re_m(&format!(r"^([ \t]*)struct[ \t]+({IDENT})[ \t]+{IDENT};[ \t]*\r?\n"));
        let find_local = |pattern: &str, position: usize| {
            let matches = finditer(&re_m(pattern), clean, function.opening + 1, position);
            if let [decl] = matches.as_slice() {
                crate::scan::brace_balance(clean, function.opening as isize, span(decl, 0).0 as isize)
                    == Some(1)
            } else {
                false
            }
        };
        let allow_local = |id: &str, normalized_by: Option<&str>| {
            let body = function.body();
            let macro_text = re_m(&format!(
                r"^[ \t]*#[ \t]*define\b(?:[^\r\n\\]|\\[^\r\n]|\\\r?\n)*\b{id}\b"
            ));
            if volatile(id) || parameter(id) || address_taken(body, &cs(id)) || macro_text.search(&context, 0).is_some() {
                return false;
            }
            let Some(helper) = normalized_by else {
                return !super::loaded_byte_repairs::complex_declarator(body, &cs(id));
            };
            // A standalone helper argument can look like a parenthesized
            // declarator to the conservative declaration scanner.
            let call = re(&format!(r"\b{helper}\({id}\)"));
            let remove: Vec<_> = finditer(&call, body, 0, body.len()).iter().map(|m| {
                let (lo, hi) = span(m, 0);
                (lo, hi, vec![' '; hi - lo])
            }).collect();
            !super::loaded_byte_repairs::complex_declarator(&edit(body, &remove), &cs(id))
        };
        let mut depth_order: BTreeMap<Vec<String>, Vec<[Edit; 2]>> = BTreeMap::new();
        for hit in staged_sites {
            let (start, end) = span(&hit, 0);
            let key: Vec<_> = (1..=12).filter(|index| ![3, 4].contains(index))
                .map(|index| spell(group(clean, &hit, index))).collect();
            let (output, input, narrow) = (&key[0], &key[1], &key[2]);
            if source[start..end] != clean[start..end]
                || !external_type(output).is_some_and(|kind| output_layout(&kind) && !macro_named(&kind))
                || volatile(output) || shadows_pointer(output) || parameter(output)
                || address_taken(function.body(), &cs(output))
                || volatile(input) || !pure_narrow(narrow)
                || identifier.find_all(&clean[start..end]).iter()
                    .any(|token| macro_named(&spell(group(&clean[start..end], token, 0))))
                || [6, 7, 8, 9, 12].into_iter().any(|index| {
                    let local = spell(group(clean, &hit, index));
                    !allow_local(&local, (index == 6).then_some(narrow))
                        || super::loaded_byte_repairs::declarators(function.body(), &cs(&local)).len() != 1
                        || !find_local(&format!(r"^[ \t]*[su](?:16|32)[ \t]+{local};"), start)
                })
            {
                continue;
            }
            let owner = &key[7];
            let member = &key[8];
            if !allow_local(owner, None)
                || !super::loaded_byte_repairs::declarators(function.body(), &cs(owner)).is_empty()
                || re(&format!(r"\}}\s*{owner}\s*(?=[;=,\)\[])")).find_all(function.body()).len() != 1
                || !find_local(&format!(r"^[ \t]*struct\s*\{{\s*u8\s+{member};\s*\}}\s*{owner};"), start)
            {
                continue;
            }
            let (lo, hi) = span(&hit, 3);
            let (_, rhs_end) = span(&hit, 4);
            let store = span(&hit, 13).0;
            let indentation = spell(&source[lo..hi]);
            let newline = if source[store - 2] == '\r' { "\r\n" } else { "\n" };
            let publish = cs(&format!("{indentation}{output}->z = {TEMP};{newline}"));
            depth_order.entry(key).or_default().push([
                (hi, rhs_end + 1, cs(&format!("{TEMP} = {};", spell(group(source, &hit, 4))))),
                (store, store, publish),
            ]);
        }
        let insertion = finditer(&named_stack_vector, clean, function.opening + 1, function.end)
            .into_iter()
            .find(|site| {
                let (lo, _) = span(site, 0);
                let layout = spell(group(clean, site, 2));
                crate::scan::brace_balance(clean, function.opening as isize, lo as isize) == Some(1)
                    && re(&format!(r"\bstruct\s+{layout}\s*\{{\s*s32\s+x\s*,\s*y\s*,\s*z\s*;\s*\}}\s*;"))
                        .search(&context, 0).is_some()
            });
        for edits in depth_order.into_values().take(8) {
            if let Some(anchor) = &insertion {
                let at = span(anchor, 0).1;
                let indent = spell(group(source, anchor, 1));
                let newline = if source[at - 2] == '\r' { "\r\n" } else { "\n" };
                let declaration = (at, at, cs(&format!("{indent}s16 {TEMP};{newline}")));
                let all = std::iter::once(declaration).chain(edits.into_iter().flatten()).collect::<Vec<_>>();
                result.push((cs(STAGED_DEPTH), edit(source, &all)));
            }
        }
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

    #[test]
    fn keeps_the_sample_depth_read_before_a_late_write() {
        let types = concat!(
            "typedef unsigned char u8; typedef unsigned short u16;\n",
            "typedef short s16; typedef int s32; typedef unsigned int u32;\n",
            "typedef struct { s16 x, y, z; u16 flag; s16 s, t, rg, ba; } Vertex;\n",
            "struct LongVector { s32 x, y, z; };\n",
        );
        let source = concat!(
            "extern Vertex *out;\nextern Vertex *in;\n",
            "static __inline__ s16 narrow(s32 v) {\n",
            "v = (s32)((u32)v << 16);\nv >>= 16;\nreturn v;\n}\n",
            "void draw(void) {\nstruct LongVector work;\n",
            "s16 u;\ns16 v;\nu16 g;\nu16 r;\nu16 b;\n",
            "struct { u8 low; } alpha;\n",
            "u = v = g = r = b = alpha.low = 1;\n",
            "*(s16 *)out = (u16) (u16) in->x;\n",
            "out->y = (s16) -(s16) (u16) in->y;\n",
            "out->z = (s16) -(s16) (u16) in->z;\n",
            "out->s = narrow(u);\nout->t = v;\n",
            "out->rg = (s16) (g + ((s32) (r << 0x10) >> 8));\n",
            "out->ba = (s16) (alpha.low + ((s32) (b << 0x10) >> 8));\n",
            "out++;\n}\n"
        );
        let staged = |source: &str, header: &str| {
            variants(&cs(source), &cs("draw"), &cs(header)).into_iter()
                .filter(|(family, _)| *family == cs(STAGED_DEPTH))
                .map(|(_, child)| child)
                .collect::<Vec<_>>()
        };
        let expected = source.replace("struct LongVector work;\n", "struct LongVector work;\ns16 negativeOutputDepth;\n")
            .replace("out->z =", "negativeOutputDepth =")
            .replace("out++;", "out->z = negativeOutputDepth;\nout++;");
        assert_eq!(staged(source, types), vec![cs(&expected)]);
        for changed in [
            source.replace("return v;", "observe();\nreturn v;"),
            source.replace("s16 u;", "volatile s16 u;"),
            source.replace("s16 v;", "s16 v;\nobserve(&v);"),
            source.replace("struct { u8 low; } alpha;", "struct { u8 low; } alpha;\nobserve(&alpha);"),
            source.replace("out->ba =", "before_alpha: out->ba ="),
            source.replace("extern Vertex *out;", "extern volatile Vertex *out;"),
            source.replace("void draw(void)", "void draw(Vertex *out)"),
        ] {
            assert!(staged(&changed, types).is_empty(), "{changed}");
        }
        assert!(staged(source, &format!("{types}#define narrow(s) altered(s)\n")).is_empty());
    }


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
    fn restores_s_before_t_in_repeated_vertices() {
        let ordered = source();
        let reversed = ordered.replace(
            "out->s = (s16) u;\nout->t = v;",
            "out->t = v;\nout->s = (s16) u;",
        );
        let children = variants(&cs(&reversed), &cs("draw"), &[]);
        assert_eq!(children[0], (cs(TEXTURE_ORDER), cs(&ordered)));
        assert!(children.iter().all(|(family, _)| *family != cs(FAMILY)));
        let duplicated_field = reversed.replace("out->s = (s16) u;", "out->t = (s16) u;");
        assert!(variants(&cs(&duplicated_field), &cs("draw"), &[]).is_empty());
    }

    #[test]
    fn keeps_packed_color_arithmetic_with_its_own_write() {
        let initial = source().replace(
            "s16 u;",
            "s16 u;\nu16 red;\nu16 blue;\nu16 green;\nstruct { u8 value; } opacity;",
        );
        let red = "{\ns32 high = ((s32) (red << 0x10) >> 8);\nout->rg = (s16) (high + green);\n}\n";
        let blue = "{\ns32 high = ((s32) (blue << 0x10) >> 8);\nout->ba = (s16) (high + opacity.value);\n}\n";
        let old = format!("{red}{blue}");
        let initial = initial.replace("out->rg = rg;\nout->ba = ba;\n", &old);
        let ordered = initial.replace(&old, &format!("{blue}{red}"));
        let colors = |source: &str| {
            variants(&cs(source), &cs("draw"), &[])
                .into_iter()
                .filter(|(family, _)| *family == cs(COLOR_ORDER))
                .collect::<Vec<_>>()
        };
        assert_eq!(colors(&initial).len(), 3);
        assert_eq!(colors(&initial)[0], (cs(COLOR_ORDER), cs(&ordered)));
        assert!(colors(&initial.replace("u16 green;", "volatile u16 green;")).is_empty());
        assert!(colors(&initial.replace("s16 u;", "s16 u;\nescape(&opacity);")).is_empty());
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
