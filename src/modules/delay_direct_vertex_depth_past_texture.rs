//! Try the texture-first store order for a vertex copied between distinct screen and output records.
use super::integer_abi::scalar;
use super::integer_repair_support::{address_taken, edit, view, IDENT};
use super::pattern_repairs::{contains, finditer, group, re, re_m, rstrip, span, Edit};
use super::{cs, RustRepairMeta};
use std::collections::BTreeMap;

const FAMILY: &str = "delay_direct_vertex_depth_past_texture";
const REUSE_STAGED_DEPTH: &str = "reuse_staged_vertex_depth_after_texture";
const STAGED_DEPTH: &str = "stage_vertex_depth_before_late_store";
const SCOPED_DEPTH: &str = "scope_late_vertex_depth_store";
const TEXTURE_ORDER: &str = "reverse_adjacent_vertex_texture_stores";
const COLOR_ORDER: &str = "reverse_adjacent_vertex_color_stores";
const DEPTH_AFTER_COLOR: &str = "delay_staged_vertex_depth_past_color";
const COLOR_BEFORE_TEXTURE: &str = "advance_vertex_blue_alpha_past_texture";
const TEXTURE_BEFORE_RG: &str = "advance_native_t_before_rg";
const TEXTURE_BEFORE_DEFERRED_COLOR: &str = "advance_vertex_t_before_deferred_color";
const NEGATE_RESTORE_AT_STORE: &str = "publish_and_restore_staged_vertex_depth";
const NEGATE_AT_STORE: &str = "negate_staged_vertex_depth_at_store";
const DEFER_LOCAL_VERTEX_DEPTH: &str = "defer_local_vertex_depth_negation";
const SCOPE_RAW_DEPTH_THROUGH_COLORS: &str = "scope_raw_vertex_depth_through_colors";
const RAW_DEPTH_AROUND_TEXTURE: &str = "stage_raw_vertex_depth_around_texture";
type Text = Vec<char>;

struct Site {
    depth: [Edit; 2],
    texture: Edit,
}

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY, TEXTURE_ORDER, COLOR_ORDER, DEPTH_AFTER_COLOR, COLOR_BEFORE_TEXTURE, TEXTURE_BEFORE_DEFERRED_COLOR, TEXTURE_BEFORE_RG, STAGED_DEPTH, REUSE_STAGED_DEPTH, SCOPED_DEPTH, NEGATE_AT_STORE, NEGATE_RESTORE_AT_STORE, RAW_DEPTH_AROUND_TEXTURE, DEFER_LOCAL_VERTEX_DEPTH, SCOPE_RAW_DEPTH_THROUGH_COLORS],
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
    // A staged depth copy also leaves the adjacent texture writes independent.
    let after_staged_depth = re_m(&format!(
        concat!(
            r"^[ \t]*({id}) = \(s16\) -\(s16\) \(u16\) ({id})->z;\r?\n",
            r"[ \t]*({id})->z = \1;\r?\n",
            r"([ \t]*\3->([st]) = (?:\(s16\) )?({id});\r?\n)",
            r"([ \t]*\3->([st]) = (?:\(s16\) )?({id});\r?\n)"
        ),
        id = IDENT,
    ));
    let atoms = re(IDENT);
    let parameter_list = re(&format!(r"\b{}\s*\(([^{{}};]*)\)\s*$", spell(name)))
        .search(&clean[..function.opening], 0)
        .map(|hit| group(clean, &hit, 1))
        .unwrap_or(&[]);
    let narrow_helpers = re(&format!(
        concat!(
            r"\bstatic[ \t]+__inline__[ \t]+s16[ \t]+({id})\(s32[ \t]+({id})\)\s*\{{",
            r"\s*\2 = \(s32\)\(\(u32\)\2 << 16\);\s*\2 >>= 16;\s*return \2;\s*\}}"
        ),
        id = IDENT,
    ));
    let narrows: Vec<_> = finditer(&narrow_helpers, &context, 0, context.len())
        .iter()
        .map(|hit| spell(group(&context, hit, 1)))
        .filter(|id| {
            !macro_named(id) && !shadows_pointer(id)
                && !re(&format!(r"\b{id}\b")).search(parameter_list, 0).is_some()
        })
        .collect();
    let pure_narrow = |id: &str| narrows.iter().any(|helper| helper == id);
    let known_output = |id: &str| {
        external_type(id).is_some_and(|kind| output_layout(&kind) && !macro_named(&kind))
            && !volatile(id)
            && !shadows_pointer(id)
            && !re(&format!(r"\b{id}\b")).search(parameter_list, 0).is_some()
    };
    let plain_output = |id: &str| known_output(id) && !address_taken(function.body(), &cs(id));
    let unmapped = |fragment: &[char]| {
        atoms.find_all(fragment)
            .iter()
            .all(|hit| !macro_named(&spell(group(fragment, hit, 0))))
    };
    let private_value_in = |id: &str, before: usize, allow_depth_reads: bool, body: &[char]| {
        let declaration = re_m(&format!(r"^[ \t]*[su](?:16|32)[ \t]+{id};"));
        let visible = finditer(&declaration, clean, function.opening + 1, before).iter().any(|hit| {
            let at = span(hit, 0).0;
            super::c_scan::enclosing_block(clean, at as isize, function.opening as isize - 1)
                .and_then(|block| super::pattern_repairs::close(clean, block as usize, '{', '}'))
                .is_some_and(|end| before < end)
        });
        let macro_text = re_m(&format!(
            r"^[ \t]*#[ \t]*define\b(?:[^\r\n\\]|\\[^\r\n]|\\\r?\n)*\b{id}\b"
        ));
        if volatile(id)
            || address_taken(body, &cs(id))
            || re(&format!(r"\b{id}\b")).search(parameter_list, 0).is_some()
            || super::loaded_byte_repairs::declarators(body, &cs(id)).len() != 1
            || !visible
            || macro_text.search(&context, 0).is_some()
        {
            return false;
        }
        // The declaration scanner also sees a normalizer invocation as a
        // possible parenthesized declarator when its only argument is a name.
        let mut remove: Vec<Edit> = Vec::new();
        for helper in &narrows {
            let call = re(&format!(r"\b{helper}\({id}\)"));
            remove.extend(finditer(&call, body, 0, body.len()).iter().map(|hit| {
                let (lo, hi) = span(hit, 0);
                (lo, hi, vec![' '; hi - lo])
            }));
        }
        if allow_depth_reads {
            let read = re_m(&format!(r"^[ \t]*{IDENT}->z = \(s16\) \({id}\);"));
            remove.extend(finditer(&read, body, 0, body.len()).iter().map(|hit| {
                let (lo, hi) = span(hit, 0);
                (lo, hi, vec![' '; hi - lo])
            }));
        }
        !super::loaded_byte_repairs::complex_declarator(&edit(body, &remove), &cs(id))
    };
    let private_value = |id: &str, before: usize, allow_depth_reads: bool| {
        private_value_in(id, before, allow_depth_reads, function.body())
    };
    let private_coordinate = |id: &str, before: usize| private_value(id, before, false);

    // Keep the screen read before the texture writes. Only the private
    // sign conversion moves, and the byte offsets name the same S/T fields.
    let raw_depth_around_texture = re_m(&format!(
        concat!(
            r"^[ \t]*\{{\r?\n",
            r"([ \t]*)s16 ({id});\r?\n",
            r"[ \t]*\*\(s16 \*\)({id}) = \(u16\) \(u16\) ({id})->x;\r?\n",
            r"[ \t]*\3->y = \(s16\) -\(s16\) \(u16\) \4->y;\r?\n",
            r"([ \t]*\2 = \(s16\) -\(s16\) \(u16\) \4->z;\r?\n",
            r"[ \t]*\3->s = \(s16\) ({id});\r?\n",
            r"[ \t]*\3->t = \(s16\) ({id});\r?\n)",
            r"[ \t]*{id}\(&\3->ba, &\3->rg, (?:{id}(?:\.{id})?, ){{3}}{id}(?:\.{id})?\);\r?\n",
            r"[ \t]*\3->z = \2;\r?\n",
            r"[ \t]*\3\+\+;\r?\n",
            r"[ \t]*\}}"
        ),
        id = IDENT,
    ));
    let raw_name = (0..16).map(|i| {
        if i == 0 { "rawSecondZ".to_owned() } else { format!("rawSecondZ{i}") }
    }).find(|raw| {
        let token = re(&format!(r"\b{raw}\b"));
        token.search(clean, 0).is_none() && token.search(&context, 0).is_none()
    });
    if let Some(raw) = raw_name {
        let arch = cs("mips");
        let types = [("s16", (16, true)), ("u16", (16, false)), ("u8", (8, false))];
        if !re_m(r"^[ \t]*#[ \t]*include\b").search(&context, 0).is_some()
            && types.iter().all(|(ty, layout)| {
                !macro_named(ty) && scalar(&cs(ty), &context, Some(&arch), &[]) == Some(*layout)
            })
        {
            for hit in finditer(&raw_depth_around_texture, clean, function.opening + 1, function.end)
                .into_iter()
                .take(12)
            {
                let (start, end) = span(&hit, 0);
                let temp = spell(group(clean, &hit, 2));
                let output = spell(group(clean, &hit, 3));
                let input = spell(group(clean, &hit, 4));
                let temp_word = re(&format!(r"\b{temp}\b"));
                if source[start..end] != clean[start..end]
                    || !unmapped(&clean[start..end])
                    || !known_output(&output)
                    || super::stage_repeated_vertex_depth_stores::ordinary_screen_pointer_type(
                        &function, &context, &input, &output,
                    ).is_none()
                    || temp_word.find_all(&clean[start..end]).len() != 3
                {
                    continue;
                }
                let indent = spell(group(clean, &hit, 1));
                let s = spell(group(clean, &hit, 6));
                let t = spell(group(clean, &hit, 7));
                let (lo, hi) = span(&hit, 5);
                let newline = if clean.get(hi - 2) == Some(&'\r') { "\r\n" } else { "\n" };
                let replacement = format!(
                    "{indent}{raw} = (s16) (u16) {input}->z;{nl}\
                     {indent}*(s16 *)((u8 *){output} + 8) = (s16) {s};{nl}\
                     {indent}*(s16 *)((u8 *){output} + 10) = (s16) {t};{nl}\
                     {indent}{temp} = (s16) -(s16) {raw};{nl}",
                    nl = newline,
                );
                let declaration = span(&hit, 1).0;
                result.push((cs(RAW_DEPTH_AROUND_TEXTURE), edit(source, &[
                    (declaration, declaration, cs(&format!("{indent}s16 {raw};{newline}"))),
                    (lo, hi, cs(&replacement)),
                ])));
            }
        }
    }
    // The depth local has no observer between its one capture and store.
    // Keep the screen read in place and defer only the signed conversion.
    let local_vertex_depth = re_m(&format!(
        concat!(
            r"^[ \t]*\{{\r?\n",
            r"[ \t]*(s16) ({id});\r?\n",
            r"[ \t]*\*\(s16 \*\)({id}) = \(u16\) \(u16\) ({id})->x;\r?\n",
            r"[ \t]*\3->y = \(s16\) -\(s16\) \(u16\) \4->y;\r?\n",
            r"[ \t]*\2 = (\(s16\) -\(s16\) \(u16\)) \4->z;\r?\n",
            r"[ \t]*do \{{\r?\n",
            r"[ \t]*\*\(s16 \*\)\(\(u8 \*\)\3 \+ 8\) = {id};\r?\n",
            r"[ \t]*\*\(s16 \*\)\(\(u8 \*\)\3 \+ 10\) = {id};\r?\n",
            r"[ \t]*\}} while \(0\);\r?\n",
            r"[ \t]*\{{\r?\n",
            r"[ \t]*s32 ({id}) = \(\(s32\) \({id} << 0x10\) >> 8\);\r?\n",
            r"[ \t]*\3->rg = \(s16\) \({id}(?:\.{id})? \+ \6\);\r?\n",
            r"[ \t]*\}}\r?\n",
            r"[ \t]*\{{\r?\n",
            r"[ \t]*s32 ({id}) = \(\(s32\) \({id} << 0x10\) >> 8\);\r?\n",
            r"[ \t]*\3->ba = \(s16\) \({id}(?:\.{id})? \+ \7\);\r?\n",
            r"[ \t]*\}}\r?\n",
            r"[ \t]*\3->z = (\2);\r?\n",
            r"[ \t]*\}}[ \t]*\r?\n[ \t]*\3\+\+;",
        ),
        id = IDENT,
    ));
    let arch = cs("mips");
    if !re_m(r"^[ \t]*#[ \t]*include\b").search(&context, 0).is_some()
        && [("s16", (16, true)), ("u16", (16, false)), ("s32", (32, true)), ("u8", (8, false))]
            .iter()
            .all(|(ty, layout)| {
                !macro_named(ty) && scalar(&cs(ty), &context, Some(&arch), &[]) == Some(*layout)
            })
    {
        for hit in finditer(&local_vertex_depth, clean, function.opening + 1, function.end)
            .into_iter()
            .take(12)
        {
            let (start, end) = span(&hit, 0);
            let temp = spell(group(clean, &hit, 2));
            let output = spell(group(clean, &hit, 3));
            let input = spell(group(clean, &hit, 4));
            let word = re(&format!(r"\b{temp}\b"));
            if source[start..end] != clean[start..end]
                || !unmapped(&clean[start..end])
                || !known_output(&output)
                || re(&format!(r"\b{input}\b")).search(parameter_list, 0).is_some()
                || word.find_all(&clean[start..end]).len() != 3
                || super::stage_repeated_vertex_depth_stores::ordinary_screen_pointer_type(
                    &function, &context, &input, &output,
                ).is_none()
            {
                continue;
            }
            let (declare_lo, declare_hi) = span(&hit, 1);
            let (capture_lo, capture_hi) = span(&hit, 5);
            let (publish_lo, publish_hi) = span(&hit, 8);
            result.push((cs(DEFER_LOCAL_VERTEX_DEPTH), edit(source, &[
                (declare_lo, declare_hi, cs("u16")),
                (capture_lo, capture_hi, cs("(u16)")),
                (publish_lo, publish_hi, cs(&format!("(s16) -(s32) {temp}"))),
            ])));
        }
    }
    // Keep the source depth beside the other screen reads and publish
    // its negation after both packed color stores.
    let raw_depth_through_colors = re_m(&format!(
        concat!(
            r"^([ \t]*)\*\(s16 \*\)({id}) = \(u16\) \(u16\) ({id})->x;\r?\n",
            r"[ \t]*\2->y = \(s16\) -\(s16\) \(u16\) \3->y;\r?\n",
            r"([ \t]*\2->([st]) = \(s16\) {id};\r?\n",
            r"[ \t]*\2->([st]) = \(s16\) {id};\r?\n)",
            r"[ \t]*({id}) = \(s16\) -\(s32\) \(u16\) \3->z;\r?\n",
            r"[ \t]*\2->z = \7;\r?\n",
            r"([ \t]*\{{\r?\n",
            r"[ \t]*s32 ({id}) = \(\(s32\) \((?:\(u32\))?{id} << 0x10\) >> 8\);\r?\n",
            r"[ \t]*\2->rg = \(s16\) \(\9 \+ {id}\);\r?\n",
            r"[ \t]*\}}\r?\n",
            r"[ \t]*\{{\r?\n",
            r"[ \t]*s32 ({id}) = \(\(s32\) \((?:\(u32\))?{id} << 0x10\) >> 8\);\r?\n",
            r"[ \t]*\2->ba = \(s16\) \(\10 \+ \({id} & 0xFF\)\);\r?\n",
            r"[ \t]*\}}\r?\n)",
            r"[ \t]*\2\+\+;\r?$",
        ),
        id = IDENT,
    ));
    let raw_third_name = (0..16).map(|i| {
        if i == 0 { "rawThirdDepth".to_owned() } else { format!("rawThirdDepth{i}") }
    }).find(|raw| {
        let token = re(&format!(r"\b{raw}\b"));
        token.search(clean, 0).is_none() && token.search(&context, 0).is_none()
    });
    let cast_helper = re(&format!(
        r"\bstatic[ \t]+__inline__[ \t]+s16[ \t]+({id})\(s32[ \t]+({id})\)\s*\{{\s*return\s+\(s16\)\s*\(u16\)\s*\2;\s*\}}",
        id = IDENT,
    ));
    let private_scoped_depth = |depth: &str, before: usize| {
        if private_value(depth, before, true) {
            return true;
        }
        let body = function.body();
        let mut calls = Vec::<Edit>::new();
        for definition in finditer(&cast_helper, &context, 0, context.len()) {
            let helper = spell(group(&context, &definition, 1));
            if macro_named(&helper) || shadows_pointer(&helper) {
                continue;
            }
            // A plain value in a known normalizer's store cannot be a
            // parenthesized local declaration.
            let call = re(&format!(r"->[st]\s*=\s*({helper}\({depth}\));"));
            calls.extend(finditer(&call, body, 0, body.len()).iter().map(|hit| {
                let (lo, hi) = span(hit, 1);
                (lo, hi, vec![' '; hi - lo])
            }));
        }
        !calls.is_empty() && private_value_in(depth, before, true, &edit(body, &calls))
    };
    if let Some(raw) = raw_third_name {
        if !re_m(r"^[ \t]*#[ \t]*include\b").search(&context, 0).is_some()
            && [("s16", (16, true)), ("u16", (16, false)), ("s32", (32, true))]
                .iter().all(|(ty, layout)| {
                    !macro_named(ty) && scalar(&cs(ty), &context, Some(&arch), &[]) == Some(*layout)
                })
        {
            for hit in finditer(&raw_depth_through_colors, clean, function.opening + 1, function.end)
                .into_iter().take(12)
            {
                let (start, end) = span(&hit, 0);
                let output = spell(group(clean, &hit, 2));
                let input = spell(group(clean, &hit, 3));
                let depth = spell(group(clean, &hit, 7));
                let depth_word = re(&format!(r"\b{depth}\b"));
                if clean[start..end] != source[start..end]
                    || group(clean, &hit, 5) == group(clean, &hit, 6)
                    || !matches!(rstrip(&clean[..start]).last(), Some(';' | '{' | '}'))
                    || !unmapped(&clean[start..end])
                    || !known_output(&output)
                    || re(&format!(r"\b{input}\b")).search(parameter_list, 0).is_some()
                    || super::stage_repeated_vertex_depth_stores::ordinary_screen_pointer_type(
                        &function, &context, &input, &output,
                    ).is_none()
                    || !private_scoped_depth(&depth, start)
                    || super::integer_repair_support::macro_argument_mentions(&context, function.body(), &depth_word)
                    || finditer(&depth_word, clean, start, end).len() != 2
                {
                    continue;
                }
                let indent = spell(group(clean, &hit, 1));
                let (tex_lo, tex_hi) = span(&hit, 4);
                let (color_lo, color_hi) = span(&hit, 8);
                let newline = if clean.get(tex_hi - 2) == Some(&'\r') { "\r\n" } else { "\n" };
                let screen = spell(&source[start..tex_lo]);
                let texture = spell(&source[tex_lo..tex_hi]);
                let colors = spell(&source[color_lo..color_hi]);
                let advance = spell(&source[color_hi..end]).trim_end_matches('\r').to_owned();
                let replacement = format!(
                    "{indent}{{{newline}{indent}u16 {raw};{newline}{screen}\
                     {indent}{raw} = (u16) {input}->z;{newline}{texture}{colors}\
                     {indent}{depth} = (s16) -(s32) {raw};{newline}\
                     {indent}{output}->z = {depth};{newline}{advance}{newline}{indent}}}"
                );
                result.push((cs(SCOPE_RAW_DEPTH_THROUGH_COLORS), edit(source, &[
                    (start, end, cs(&replacement)),
                ])));
            }
        }
    }

    let wrapped_depth = |capture: &str, publish: &str, next: &str| re_m(&format!(
        concat!(
            r"^[ \t]*({id}) = \(s16\) ({capture})\(u16\) {id}->z;\r?\n",
            r"(?:[ \t]*do \{{\s*{id}->s = [^;{{}}\r\n]+;\s*\}} while \(0\);\r?\n)?",
            r"(?:[ \t]*{id}(?:->t)? = {id};\r?\n){{0,3}}",
            r"[ \t]*{id}\(&{id}->ba, &{id}->rg, [^;{{}}\r\n]+\);\r?\n",
            r"[ \t]*do \{{\s*({id})->z = ({publish}\1);\s*\}} while \(0\);\r?\n",
            r"[ \t]*\3\+\+;\r?\n",
            r"[ \t]*\*\(s16 \*\)\3 = \(u16\) \(u16\) ({id})->x;\r?\n",
            r"[ \t]*\3->y = \(s16\) -\(s16\) \(u16\) \5->y;\r?\n",
            r"[ \t]*\1 = \(s16\) {next}\(u16\) \5->z;"
        ),
        id = IDENT,
        capture = capture,
        publish = publish,
        next = next,
    ));
    let early_negation = r"-\(s16\) ";
    let late_negate = wrapped_depth(early_negation, "", early_negation);
    let restore_deferred = wrapped_depth("", r"\(s16\) -", r"(?:-\(s16\) )?");
    let negate_and_restore = re_m(&format!(
        concat!(
            r"^[ \t]*({id}) = \(s16\) (-\(s16\) )\(u16\) {id}->z;\r?\n",
            r"[ \t]*do \{{\s*({id})->s = [^;{{}}\r\n]+;\s*\}} while \(0\);\r?\n",
            r"[ \t]*\3->t = {id};\r?\n",
            r"[ \t]*{id} = {id} & 0xFF;\r?\n",
            r"[ \t]*\3->rg = \(s16\) \([^;{{}}\r\n]+\);\r?\n",
            r"[ \t]*\3->ba = \(s16\) \({id} \+ {id}\);\r?\n",
            r"[ \t]*\3->z = (\1);\r?\n",
            r"[ \t]*\3\+\+;"
        ),
        id = IDENT,
    ));
    let arch = cs("mips");
    for (pattern, family, expected_uses, already_delayed) in [
        (&late_negate, NEGATE_AT_STORE, 3, false),
        (&negate_and_restore, NEGATE_RESTORE_AT_STORE, 2, false),
        (&restore_deferred, NEGATE_RESTORE_AT_STORE, 3, true),
    ] {
        for hit in finditer(pattern, clean, function.opening + 1, function.end) {
            let (start, end) = span(&hit, 0);
            let depth = spell(group(clean, &hit, 1));
            let depth_word = re(&format!(r"\b{depth}\b"));
            let (remove_start, remove_end) = span(&hit, 2);
            let (store_start, _) = span(&hit, 4);
            if !matches!(clean[..start].iter().rev().find(|ch| !ch.is_whitespace()), Some(';' | '{' | '}'))
                || source[start..end] != clean[start..end]
                || !unmapped(&clean[start..end])
                || finditer(&depth_word, clean, start, end).len() != expected_uses
                || !private_value(&depth, start, true)
                || super::integer_repair_support::macro_argument_mentions(&context, function.body(), &depth_word)
                || !re_m(&format!(r"^[ \t]*s16[ \t]+{depth};"))
                    .search(function.body(), 0).is_some()
                || scalar(&cs("s16"), &context, Some(&arch), &[]) != Some((16, true))
                || scalar(&cs("u16"), &context, Some(&arch), &[]) != Some((16, false))
            {
                continue;
            }
            // The first shape overwrites the private staged value before another
            // read. Keep its original signed value at publication in the second.
            let negate = match (family, already_delayed) {
                (_, true) => cs(&format!("{depth} = ")),
                (NEGATE_RESTORE_AT_STORE, false) => cs(&format!("{depth} = (s16) -")),
                _ => cs("(s16) -"),
            };
            result.push((cs(family), edit(source, &[
                (remove_start, remove_end, vec![]),
                (store_start, store_start, negate),
            ])));
        }
    }
    for hit in finditer(&after_staged_depth, clean, function.opening + 1, function.end)
        .into_iter()
        .filter(|hit| {
            let output = spell(group(clean, hit, 3));
            let (start, end) = span(hit, 0);
            source[start..end] == clean[start..end]
                && plain_output(&output)
                && unmapped(&clean[start..end])
                && group(clean, hit, 5) != group(clean, hit, 8)
                && [6, 9].into_iter().all(|slot| private_coordinate(&spell(group(clean, hit, slot)), start))
        })
        .take(12)
    {
        let (lo, mid) = span(&hit, 4);
        let (_, hi) = span(&hit, 7);
        let replacement = source[mid..hi].iter().chain(&source[lo..mid]).copied().collect();
        result.push((cs(TEXTURE_ORDER), edit(source, &[(lo, hi, replacement)])));
    }

    // The staged depth and packed blue/alpha writes touch distinct members.
    // Keep both input computations in their original order.
    let depth_before_color = re_m(&format!(
        concat!(
            r"^([ \t]*({id})->z = ({id});\r?\n)",
            r"([ \t]*\2->ba = \(s16\) \(({id}) \+ ({id})\);\r?\n)",
            r"[ \t]*\2\+\+;\r?\n"
        ),
        id = IDENT,
    ));
    let private_cursor = |id: &str| {
        if !known_output(id) {
            return false;
        }
        // A pointer to a field does not expose the cursor variable itself.
        let body = function.body();
        let field_address = re(&format!(r"(?&)\s*{id}\s*->\s*(?:rg|ba)\b"));
        let fields: Vec<_> = finditer(&field_address, body, 0, body.len())
            .iter()
            .map(|hit| {
                let (lo, hi) = span(hit, 0);
                (lo, hi, vec![' '; hi - lo])
            })
            .collect();
        !address_taken(&edit(body, &fields), &cs(id))
    };
    for hit in finditer(&depth_before_color, clean, function.opening + 1, function.end)
        .into_iter()
        .filter(|hit| {
            let (start, end) = span(hit, 0);
            source[start..end] == clean[start..end]
                && private_cursor(&spell(group(clean, hit, 2)))
                && unmapped(&clean[start..end])
                && private_value(&spell(group(clean, hit, 3)), start, true)
                && [5, 6].into_iter().all(|slot| {
                    private_coordinate(&spell(group(clean, hit, slot)), start)
                })
        })
        .take(12)
    {
        let (lo, mid) = span(&hit, 1);
        let (_, hi) = span(&hit, 4);
        let replacement = source[mid..hi].iter().chain(&source[lo..mid]).copied().collect();
        result.push((cs(DEPTH_AFTER_COLOR), edit(source, &[(lo, hi, replacement)])));
    }

    // When the packed color operands are ordinary locals, the blue/alpha
    // halfword can be written before the adjacent T and red/green halfwords.
    let color_across_texture = re_m(&format!(
        concat!(
            r"^[ \t]*({id}) = \(s16\) -\(s16\) \(u16\) {id}->z;\r?\n",
            r"[ \t]*({id})->s = ({id})\(({id})\);\r?\n",
            r"([ \t]*\2->t = (?:\(s16\) )?({id});\r?\n",
            r"[ \t]*\2->rg = \(s16\) \(({id}) \+ \(\(s32\) \(({id}) << 0x10\) >> 8\)\);\r?\n)",
            r"([ \t]*\2->ba = \(s16\) \(({id})\.({id}) \+ \(\(s32\) \(({id}) << 0x10\) >> 8\)\);\r?\n)",
            r"[ \t]*\2->z = \1;\r?\n"
        ),
        id = IDENT,
    ));
    let body = function.body();
    let mut scheduled_colors = 0;
    for hit in finditer(&color_across_texture, clean, function.opening + 1, function.end) {
        let (start, end) = span(&hit, 0);
        let output = spell(group(clean, &hit, 2));
        let helper = spell(group(clean, &hit, 3));
        let record = spell(group(clean, &hit, 10));
        let member = spell(group(clean, &hit, 11));
        let record_declaration = re_m(&format!(
            r"^[ \t]*struct\s*\{{\s*[su]8\s+{member}\s*;\s*\}}\s*{record}\s*;"
        ));
        if source[start..end] != clean[start..end]
            || !plain_output(&output)
            || !pure_narrow(&helper)
            || !unmapped(&clean[start..end])
            || ["s16", "s32", "s8", "u8", "s", "t", "rg", "ba", "z"]
                .iter()
                .any(|id| macro_named(id))
            || ![6, 7, 8, 12]
                .into_iter()
                .all(|slot| private_coordinate(&spell(group(clean, &hit, slot)), start))
            || record == output
            || volatile(&record)
            || address_taken(body, &cs(&record))
            || re(&format!(r"\b{record}\b")).search(parameter_list, 0).is_some()
            || !super::loaded_byte_repairs::declarators(body, &cs(&record)).is_empty()
            || re(&format!(r"\}}\s*{record}\b"))
                .find_all(body)
                .len() != 1
            || re_m(&format!(
                r"^[ \t]*#[ \t]*define\b(?:[^\r\n\\]|\\[^\r\n]|\\\r?\n)*\b{record}\b"
            ))
            .search(&context, 0)
            .is_some()
            || !finditer(&record_declaration, clean, function.opening + 1, start)
                .iter()
                .any(|declaration| {
                    let at = span(declaration, 0).0;
                    super::c_scan::enclosing_block(clean, at as isize, function.opening as isize - 1)
                        .and_then(|block| super::pattern_repairs::close(clean, block as usize, '{', '}'))
                        .is_some_and(|block_end| start < block_end)
                })
        {
            continue;
        }

        let (texture_start, _) = span(&hit, 5);
        let (color_start, color_end) = span(&hit, 9);
        let replacement = source[color_start..color_end]
            .iter()
            .chain(&source[texture_start..color_start])
            .copied()
            .collect();
        result.push((
            cs(COLOR_BEFORE_TEXTURE),
            edit(source, &[(texture_start, color_end, replacement)]),
        ));
        scheduled_colors += 1;
        if scheduled_colors == 12 {
            break;
        }
    }

    // Preserve the captured value and publish it in a single-statement scope.
    let late_depth = re_m(&format!(
        concat!(
            r"^[ \t]*({id}) = \(s16\) -\(s16\) \(u16\) {id}->z;\r?\n",
            r"[ \t]*({id})->(?:s|t|rg|ba) = [^;{{}}\r\n]+;\r?\n",
            r"(?:[ \t]*\2->(?:s|t|rg|ba) = [^;{{}}\r\n]+;\r?\n){{0,3}}",
            r"(([ \t]*)\2->z = \1;\r?\n)",
            r"[ \t]*\2\+\+;\r?\n"
        ),
        id = IDENT,
    ));
    for hit in finditer(&late_depth, clean, function.opening + 1, function.end)
        .into_iter()
        .filter(|hit| {
            let (start, end) = span(hit, 0);
            source[start..end] == clean[start..end]
                && plain_output(&spell(group(clean, hit, 2)))
                && unmapped(&clean[start..end])
        })
        .take(12)
    {
        let (lo, hi) = span(&hit, 3);
        let indent = spell(group(clean, &hit, 4));
        let newline = if source[hi - 2] == '\r' { "\r\n" } else { "\n" };
        let replacement = cs(&format!(
            "{indent}do {{{newline}{}{indent}}} while (0);{newline}",
            spell(&source[lo..hi])
        ));
        result.push((cs(SCOPED_DEPTH), edit(source, &[(lo, hi, replacement)])));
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
    let reverse_colors = re_m(&format!(
        concat!(
            r"^([ \t]*\{{\r?\n",
            r"[ \t]*s32 ({id}) = \(\(s32\) \(({id}) << 0x10\) >> 8\);\r?\n",
            r"[ \t]*({id})->ba = \(s16\) \(\2 \+ (?:\(({id}) & 0xFF\)|({id})(?:\.({id}))?)\);\r?\n",
            r"[ \t]*\}}\r?\n)",
            r"([ \t]*\{{\r?\n",
            r"[ \t]*s32 ({id}) = \(\(s32\) \(({id}) << 0x10\) >> 8\);\r?\n",
            r"[ \t]*\4->rg = \(s16\) \(\9 \+ ({id})\);\r?\n[ \t]*\}}\r?\n)"
        ),
        id = IDENT,
    ));
    for (colors, reversed) in [(colors, false), (reverse_colors, true)] {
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
            // The blocks read the cursor and write distinct fields without calling out.
            // Taking a field's address elsewhere cannot affect either store.
            if !output_layout(&kind)
                || volatile(&output)
                || shadows_pointer(&output)
                || [&output, &kind].iter().any(|id| macro_named(id))
                || ["rg", "ba", "s16", "s32"].iter().any(|id| macro_named(id))
            {
                continue;
            }
            let (red, green, blue, masked, direct, member, packers) = if reversed {
                (10, 11, 3, 5, 6, 7, [9, 2])
            } else {
                (3, 5, 8, 9, 10, 11, [2, 7])
            };
            let alpha = if hit[2 * masked].is_some() { masked } else { direct };
            let mut key = vec![output.clone()];
            if [red, green, blue, alpha].into_iter().any(|index| {
                let value = spell(group(clean, &hit, index));
                let declaration = if index == direct && hit[2 * member].is_some() {
                    let member = spell(group(clean, &hit, member));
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
            if packers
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
    }
    let inline_colors = re_m(&format!(
        concat!(
            r"^(?P<blue>[ \t]*(?P<out>{id})->ba = \(s16\) \(\(\(s32\) \((?P<b>{id}) << 0x10\) >> 8\)",
            r" \+ (?P<a>{id})\.(?P<member>{id})\);\r?\n)",
            r"(?P<red>[ \t]*(?P=out)->rg = \(s16\) \((?P<g>{id}) \+ \(\(s32\) \((?P<r>{id}) << 0x10\) >> 8\)\);\r?\n)"
        ),
        id = IDENT,
    ));
    if !re_m(r"^[ \t]*#[ \t]*include\b").search(&context, 0).is_some()
        && !re(r"\btypedef\b").search(function.body(), 0).is_some()
    {
        let hits = finditer(&inline_colors, clean, function.opening + 1, function.end);
        let scalar_body = (!hits.is_empty()).then(|| {
            // These pointer arguments distinguish a call from any C declarator.
            // Leave the original body intact for the escape and macro checks.
            let payload_call = re_m(&format!(
                r"^[ \t]*{IDENT}\(&{IDENT}->ba, &{IDENT}->rg, [^;{{}}\r\n]+\);"
            ));
            let body = function.body();
            let calls = finditer(&payload_call, body, 0, body.len()).iter().map(|call| {
                let (lo, hi) = span(call, 0);
                (lo, hi, vec![' '; hi - lo])
            }).collect::<Vec<_>>();
            edit(body, &calls)
        });
        for hit in hits.into_iter().take(12) {
            let (start, end) = span(&hit, 0);
            let output = spell(group(clean, &hit, 2));
            if source[start..end] != clean[start..end]
                || !matches!(rstrip(&clean[..start]).last(), Some(';' | '{' | '}'))
                || !known_output(&output) || !unmapped(&clean[start..end])
                || re(&format!(r"(?&)\s*{output}\b(?!\s*->)")).search(function.body(), 0).is_some()
            {
                continue;
            }
            let ordinary_local = |index| {
                let id = spell(group(clean, &hit, index));
                !super::integer_repair_support::macro_argument_mentions(
                    &context, function.body(), &re(&format!(r"\b{id}\b")),
                ) && !address_taken(function.body(), &cs(&id))
                    && scalar_body.as_ref().is_some_and(|body| private_value_in(&id, start, false, body))
            };
            if ![3, 7, 8].into_iter().all(ordinary_local) {
                continue;
            }
            let alpha = group(clean, &hit, 4);
            let member = spell(group(clean, &hit, 5));
            let name = spell(alpha);
            let decl = re_m(&format!(r"^[ \t]*struct\s*\{{\s*u8\s+{member}\s*;\s*\}}\s*{name}\s*;$"));
            let declarations = finditer(&decl, clean, function.opening + 1, start);
            let [declaration] = declarations.as_slice() else { continue };
            let at = span(declaration, 0).0;
            if super::c_scan::enclosing_block(clean, at as isize, function.opening as isize - 1)
                != Some(function.opening as isize)
                || volatile(&name) || address_taken(function.body(), alpha)
                || super::loaded_byte_repairs::complex_declarator(function.body(), alpha)
                || super::integer_repair_support::macro_argument_mentions(
                    &context, function.body(), &re(&format!(r"\b{name}\b")),
                )
            {
                continue;
            }
            let replacement = [group(clean, &hit, 6), group(clean, &hit, 1)].concat();
            result.push((cs(COLOR_ORDER), edit(source, &[(start, end, replacement)])));
        }
    }
    // Keep the input read in its original place and publish the independent
    // z halfword after the texture and color writes.
    const TEMP: &str = "negativeOutputDepth";
    let depth_prefix = format!(
        concat!(
            r"^[ \t]*\*\(s16 \*\)({id}) = \(u16\) \(u16\) ({id})->x;\r?\n",
            r"[ \t]*\1->y = \(s16\) -\(s16\) \(u16\) \2->y;\r?\n",
            r"([ \t]*)\1->z = (\(s16\) -\(s16\) \(u16\) \2->z);\r?\n",
            r"[ \t]*\1->s = ({id})\(({id})\);\r?\n",
            r"[ \t]*\1->t = ({id});\r?\n",
        ),
        id = IDENT,
    );
    let staged_run = re_m(&format!(
        concat!(
            "{prefix}",
            r"[ \t]*\1->rg = \(s16\) \(({id}) \+ \(\(s32\) \(({id}) << 0x10\) >> 8\)\);\r?\n",
            r"[ \t]*\1->ba = \(s16\) \(({id})\.({id}) \+ \(\(s32\) \(({id}) << 0x10\) >> 8\)\);\r?\n",
            r"([ \t]*\1\+\+;\r?\n)",
        ),
        id = IDENT, prefix = depth_prefix,
    ));
    let staged_sites = finditer(&staged_run, clean, function.opening + 1, function.end);
    let texture_depth_sites = finditer(&re_m(&depth_prefix), clean, function.opening + 1, function.end);
    let color_depth_run = re_m(&format!(
        concat!(
            r"^[ \t]*\*\(s16 \*\)({id}) = \(u16\) \(u16\) ({id})->x;\r?\n",
            r"[ \t]*\1->y = \(s16\) -\(s16\) \(u16\) \2->y;\r?\n",
            r"[ \t]*\1->s = ({id})\(({id})\);\r?\n",
            r"[ \t]*\1->t = ({id});\r?\n",
            r"([ \t]*)\1->z = (\(s16\) -\(s16\) \(u16\) \2->z);\r?\n",
            r"[ \t]*\1->rg = \(s16\) \(({id}) \+ \(\(s32\) \(({id}) << 0x10\) >> 8\)\);\r?\n",
        ),
        id = IDENT,
    ));
    let color_depth_sites = finditer(&color_depth_run, clean, function.opening + 1, function.end);
    let fresh_depth = re(&format!(r"\b{TEMP}\b")).search(clean, 0).is_none();
    if (!staged_sites.is_empty() || !texture_depth_sites.is_empty() || !color_depth_sites.is_empty())
        && !macro_named(TEMP)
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
        let valid_stage = |output: &str, input: &str, narrow: &str, start: usize, end: usize| {
            !(source[start..end] != clean[start..end]
                || !external_type(output).is_some_and(|kind| output_layout(&kind) && !macro_named(&kind))
                || volatile(output) || shadows_pointer(output) || parameter(output)
                || address_taken(function.body(), &cs(output))
                || volatile(input) || !pure_narrow(narrow)
                || identifier.find_all(&clean[start..end]).iter()
                    .any(|token| macro_named(&spell(group(&clean[start..end], token, 0)))))
        };
        let mut depth_order: BTreeMap<Vec<String>, Vec<[Edit; 2]>> = BTreeMap::new();
        for hit in staged_sites {
            let (start, end) = span(&hit, 0);
            let key: Vec<_> = (1..=12).filter(|index| ![3, 4].contains(index))
                .map(|index| spell(group(clean, &hit, index))).collect();
            let (output, input, narrow) = (&key[0], &key[1], &key[2]);
            if !fresh_depth || !valid_stage(output, input, narrow, start, end)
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
        // Reuse the existing carrier only when no earlier staged value can
        // stay live into another vertex.
        let temp_words = re(&format!(r"\b{TEMP}\b"));
        let temp_decl = re_m(&format!(r"^[ \t]*s16[ \t]+({TEMP});"));
        let declarations = finditer(&temp_decl, clean, function.opening + 1, function.end);
        if let [declaration] = declarations.as_slice() {
            let capture_and_store = re_m(&format!(
                concat!(
                    r"^[ \t]*({temp}) = \(s16\) -\(s16\) \(u16\) {id}->z;\r?\n",
                    r"(?:[ \t]*({id})->(?:s|t|rg|ba) = [^;{{}}\r\n]+;\r?\n)",
                    r"(?:[ \t]*\2->(?:s|t|rg|ba) = [^;{{}}\r\n]+;\r?\n){{0,3}}",
                    r"[ \t]*\2->z = ({temp});"
                ),
                temp = TEMP, id = IDENT,
            ));
            let call = re(&format!(r"\b({IDENT})[ \t]*\("));
            let mut covered = std::collections::BTreeSet::from([span(declaration, 1)]);
            for pair in finditer(&capture_and_store, clean, function.opening + 1, function.end) {
                let code = group(clean, &pair, 0);
                if identifier.find_all(code).iter()
                    .any(|token| macro_named(&spell(group(code, token, 0))))
                    || call.find_all(code).iter()
                        .any(|site| !pure_narrow(&spell(group(code, site, 1))))
                {
                    continue;
                }
                covered.insert(span(&pair, 1));
                covered.insert(span(&pair, 3));
            }
            if covered.len() > 1 && allow_local(TEMP, None)
                && crate::scan::brace_balance(clean, function.opening as isize, span(declaration, 0).0 as isize) == Some(1)
                && finditer(&temp_words, clean, function.opening + 1, function.end)
                    .iter().all(|use_| covered.contains(&span(use_, 0)))
            {
                let visible_coordinate = |id: &str, before: usize| {
                    let declaration = re_m(&format!(r"^[ \t]*[su](?:16|32)[ \t]+({id});"));
                    let known = finditer(&declaration, clean, function.opening + 1, function.end);
                    let declarations = super::loaded_byte_repairs::declarators(function.body(), &cs(id));
                    declarations.len() == known.len()
                        && re(&format!(r"\}}\s*{id}\s*(?=[;=,\)\[])"))
                            .search(function.body(), 0)
                            .is_none()
                        && known.iter().filter(|decl| {
                            let at = span(decl, 1).0;
                            if at >= before {
                                return false;
                            }
                            super::c_scan::enclosing_block(clean, at as isize, function.opening as isize - 1)
                                .and_then(|block| super::pattern_repairs::close(clean, block as usize, '{', '}'))
                                .is_some_and(|end| before < end)
                        }).count() == 1
                };
                let mut sites: BTreeMap<Vec<String>, Vec<[Edit; 2]>> = BTreeMap::new();
                let runs = texture_depth_sites.into_iter()
                    .map(|hit| (hit, [3, 4, 5, 6, 7], false))
                    .chain(color_depth_sites.into_iter().map(|hit| (hit, [6, 7, 3, 4, 5], true)));
                for (hit, [indent_slot, rhs_slot, helper_slot, s_slot, t_slot], moves_past_color) in runs {
                    let (start, end) = span(&hit, 0);
                    let key: Vec<_> = [1, 2, helper_slot, s_slot, t_slot].into_iter()
                        .map(|slot| spell(group(clean, &hit, slot))).collect();
                    let (output, input, narrow, tex_s, tex_t) = (&key[0], &key[1], &key[2], &key[3], &key[4]);
                    if source[start..end] != clean[start..end]
                        || !valid_stage(output, input, narrow, start, end)
                        || !allow_local(tex_s, Some(narrow))
                        || !allow_local(tex_t, None)
                        || !visible_coordinate(tex_s, start)
                        || !visible_coordinate(tex_t, start)
                        || (moves_past_color && [8, 9].into_iter().any(|slot| {
                            let local = spell(group(clean, &hit, slot));
                            !allow_local(&local, None) || !visible_coordinate(&local, start)
                        }))
                    {
                        continue;
                    }
                    let (_, indent_end) = span(&hit, indent_slot);
                    let (_, rhs_end) = span(&hit, rhs_slot);
                    let newline = if source[end - 2] == '\r' { "\r\n" } else { "\n" };
                    let indent = spell(group(source, &hit, indent_slot));
                    let publish = cs(&format!("{indent}{output}->z = {TEMP};{newline}"));
                    let rhs = spell(group(source, &hit, rhs_slot));
                    sites.entry(key).or_default().push([
                        (indent_end, rhs_end + 1, cs(&format!("{TEMP} = {rhs};"))),
                        (end, end, publish),
                    ]);
                }
                for hits in sites.into_values().take(8) {
                    if hits.len() > 1 {
                        let edits: Vec<_> = hits.iter().flatten().cloned().collect();
                        result.push((cs(REUSE_STAGED_DEPTH), edit(source, &edits)));
                    }
                    for edits in hits.into_iter().take(4) {
                        result.push((cs(REUSE_STAGED_DEPTH), edit(source, &edits)));
                    }
                }
            }
        }
    }
    // The texture coordinate was captured before these stores. Publishing
    // it earlier need not move the color calculation or the depth load.
    let deferred_color = re_m(&format!(
        concat!(
            r"^([ \t]*\{{\r?\n",
            r"[ \t]*s32 ({id}) = \(\(s32\) \(({id}) << 0x10\) >> 8\);\r?\n",
            r"[ \t]*({id})->ba = \(s16\) \(\2 \+ \(({id}) & 0xFF\)\);\r?\n",
            r"[ \t]*\}}\r?\n",
            r"[ \t]*\4->z = \(s16\) \(({id})\);\r?\n)",
            r"([ \t]*\4->t = \(s16\) ({id});\r?\n)",
            r"[ \t]*\4\+\+;"
        ),
        id = IDENT,
    ));
    let arch = cs("mips");
    let output_scalar_types = scalar(&cs("s16"), &context, Some(&arch), &[]) == Some((16, true))
        && scalar(&cs("u16"), &context, Some(&arch), &[]) == Some((16, false))
        && scalar(&cs("s32"), &context, Some(&arch), &[]) == Some((32, true));
    let local_scalar = |name: &[char], start: usize| {
        let id = spell(name);
        let plain = re_m(&format!(r"^[ \t]*([su](?:8|16|32))[ \t]+{id};[ \t]*$"));
        let known = finditer(&plain, clean, function.opening + 1, function.end);
        let body = function.body();
        let depth_read = re(&format!(r"\(s16\)[ \t]*\({id}\)(?=[ \t]*;)"));
        // These casts and already verified helper calls use the
        // name as an operand, including when it is parenthesized.
        let without_operand_reads: Vec<Edit> = std::iter::once(depth_read)
            .chain(narrows.iter().map(|helper| re(&format!(r"\b{helper}\({id}\)"))))
            .flat_map(|pattern| {
                finditer(&pattern, body, 0, body.len()).iter().map(|hit| {
                    let (lo, hi) = span(hit, 0);
                    (lo, hi, vec![' '; hi - lo])
                }).collect::<Vec<_>>()
            }).collect();
        let declarations_body = edit(body, &without_operand_reads);
        !known.is_empty()
            && known.iter().all(|decl| scalar(group(clean, decl, 1), &context, Some(&arch), &[]).is_some())
            && known.len() == super::loaded_byte_repairs::declarators(&declarations_body, name).len()
            && !super::loaded_byte_repairs::complex_declarator(&declarations_body, name)
            && !volatile(&id)
            && !address_taken(function.body(), name)
            && !re(&format!(r"\b{id}\b")).search(parameter_list, 0).is_some()
            && known.iter().filter(|decl| {
                let at = span(decl, 0).0;
                at < start
                    && super::c_scan::enclosing_block(clean, at as isize, function.opening as isize - 1)
                        .and_then(|block| super::pattern_repairs::close(clean, block as usize, '{', '}'))
                        .is_some_and(|end| start < end)
            }).count() == 1
    };
    for hit in finditer(&deferred_color, clean, function.opening + 1, function.end)
        .into_iter()
        .filter(|hit| {
            let (start, end) = span(hit, 0);
            let output = spell(group(clean, hit, 4));
            output_scalar_types
                && source[start..end] == clean[start..end]
                && matches!(rstrip(&clean[..start]).last(), Some(';' | '{' | '}'))
                && unmapped(&clean[start..end])
                && external_type(&output).is_some_and(|kind| output_layout(&kind) && !macro_named(&kind))
                && !volatile(&output)
                && !shadows_pointer(&output)
                && !re(&format!(r"\b{output}\b")).search(parameter_list, 0).is_some()
                && [3, 5, 6, 8].into_iter().all(|slot| local_scalar(group(clean, hit, slot), start))
        })
        .take(12)
    {
        let (start, middle) = span(&hit, 1);
        let (_, end) = span(&hit, 7);
        let ordered = source[middle..end].iter().chain(&source[start..middle]).copied().collect();
        result.push((cs(TEXTURE_BEFORE_DEFERRED_COLOR), edit(source, &[(start, end, ordered)])));
    }
    // A captured native T can precede the independent red/green
    // calculation while keeping both color writes and the later Z.
    let native_t_after_rg = re_m(&format!(
        concat!(
            r"^[ \t]*\*\(s16 \*\)\(\(u8 \*\)({id}) \+ 8\) = \(s16\) ({id});\r?\n",
            r"([ \t]*\{{\r?\n",
            r"[ \t]*s32 ({id}) = \(\(s32\) \(\(u32\)[ \t]*({id}) << 0x10\) >> 8\);\r?\n",
            r"[ \t]*\1->rg = \(s16\) \(\4 \+ ({id})\);\r?\n[ \t]*\}}\r?\n)",
            r"([ \t]*\1->t = \(s16\) ({id});\r?\n)",
            r"[ \t]*\{{\r?\n",
            r"[ \t]*s32 ({id}) = \(\(s32\) \(({id}) << 0x10\) >> 8\);\r?\n",
            r"[ \t]*\1->ba = \(s16\) \(\9 \+ \(({id}) & 0xFF\)\);\r?\n[ \t]*\}}\r?\n",
            r"[ \t]*\1->z = \(s16\) \(({id})\);\r?\n[ \t]*\1\+\+;",
        ),
        id = IDENT,
    ));
    if output_scalar_types
        && scalar(&cs("u8"), &context, Some(&arch), &[]) == Some((8, false))
        && scalar(&cs("u32"), &context, Some(&arch), &[]) == Some((32, false))
    {
        for hit in finditer(&native_t_after_rg, clean, function.opening + 1, function.end)
            .into_iter()
            .filter(|hit| {
                let (start, end) = span(hit, 0);
                let output = spell(group(clean, hit, 1));
                source[start..end] == clean[start..end]
                    && matches!(rstrip(&clean[..start]).last(), Some(';' | '{' | '}'))
                    && unmapped(&clean[start..end])
                    && external_type(&output).is_some_and(|kind| output_layout(&kind) && !macro_named(&kind))
                    && !volatile(&output)
                    && !shadows_pointer(&output)
                    && !re(&format!(r"\b{output}\b")).search(parameter_list, 0).is_some()
                    && [2, 5, 6, 8, 10, 11, 12].into_iter()
                        .all(|slot| local_scalar(group(clean, hit, slot), start))
            })
            .take(12)
        {
            let (start, middle) = span(&hit, 3);
            let (_, end) = span(&hit, 7);
            let ordered = source[middle..end].iter().chain(&source[start..middle]).copied().collect();
            result.push((cs(TEXTURE_BEFORE_RG), edit(source, &[(start, end, ordered)])));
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

    #[test]
    fn scopes_raw_screen_depth_through_texture_and_both_colors() {
        let types = concat!(
            "typedef unsigned char u8; typedef unsigned short u16;\n",
            "typedef short s16; typedef int s32; typedef unsigned int u32;\n",
            "typedef struct { s16 x, y, z; u16 flag; s16 s, t, rg, ba; } Output;\n",
            "typedef struct { s16 zero, x, y, z; u16 screen; } Screen;\n",
            "extern Output *out;\nextern Screen *in;\n",
        );
        let xy = "*(s16 *)out = (u16) (u16) in->x;\nout->y = (s16) -(s16) (u16) in->y;\n";
        let uv = "out->t = (s16) texT;\nout->s = (s16) texS;\n";
        let colors = concat!(
            "{\ns32 packed = ((s32) ((u32)red << 0x10) >> 8);\nout->rg = (s16) (packed + green);\n}\n",
            "{\ns32 packed = ((s32) (blue << 0x10) >> 8);\nout->ba = (s16) (packed + (alpha & 0xFF));\n}\n",
        );
        let prologue = concat!(
            "void draw(void) {\ns16 depth;\ns16 texS;\ns16 texT;\nu16 red;\nu16 green;\nu16 blue;\nu8 alpha;\n",
            "texS = 1;\ntexT = 2;\nred = 3;\ngreen = 4;\nblue = 5;\nalpha = 6;\n",
        );
        let input = format!(
            "{types}{prologue}{xy}{uv}depth = (s16) -(s32) (u16) in->z;\nout->z = depth;\n{colors}out++;\n}}\n"
        );
        let expected = format!(
            "{types}{prologue}{{\nu16 rawThirdDepth;\n{xy}rawThirdDepth = (u16) in->z;\n{uv}{colors}\
             depth = (s16) -(s32) rawThirdDepth;\nout->z = depth;\nout++;\n}}\n}}\n"
        );
        let propose = |source: &str| variants(&cs(source), &cs("draw"), &[])
            .into_iter().filter_map(|(family, child)| {
                (family == cs(SCOPE_RAW_DEPTH_THROUGH_COLORS)).then(|| child.into_iter().collect::<String>())
            }).collect::<Vec<_>>();
        assert_eq!(propose(&input), [expected.clone()]);
        let later = "out->s = textureValue(depth);\n";
        let normalizer = "static __inline__ s16 textureValue(s32 x) { return (s16)(u16)x; }\n";
        let with_helper = |source: &str| {
            source.replace("void draw(void)", &format!("{normalizer}void draw(void)"))
        };
        let input_with_helper = with_helper(&input.replace("out++;\n", &format!("out++;\n{later}")));
        let expected_with_helper = with_helper(&expected.replace("out++;\n}\n", &format!("out++;\n}}\n{later}")));
        assert_eq!(propose(&input_with_helper), [expected_with_helper]);
        for (before, after) in [
            ("s16 depth;", "volatile s16 depth;"),
            ("texS = 1;", "leak(&depth);\ntexS = 1;"),
            ("packed + green", "packed + depth"),
            ("extern Screen *in;", "extern volatile Screen *in;"),
        ] {
            assert!(propose(&input.replace(before, after)).is_empty(), "{after}");
        }
    }

    #[test]
    fn advances_t_between_the_s_store_and_red_green_block() {
        let types = concat!(
            "typedef unsigned char u8; typedef unsigned short u16;\n",
            "typedef short s16; typedef int s32; typedef unsigned int u32;\n",
            "typedef struct { s16 x, y, z; u16 flag; s16 s, t, rg, ba; } Vertex;\n",
            "extern Vertex *out;\n",
        );
        let rg = "{\ns32 high = ((s32) ((u32)red << 0x10) >> 8);\nout->rg = (s16) (high + green);\n}\n";
        let t = "out->t = (s16) texT;\n";
        let source = format!(
            concat!("{types}void draw(void) {{\ns16 texS;\nu16 texT;\nu16 red;\nu16 green;\n",
                "u16 blue;\nu8 alpha;\ns32 depth;\ntexS = 1;\ntexT = 2;\nred = 3;\ngreen = 4;\n",
                "blue = 5;\nalpha = 6;\ndepth = 7;\n*(s16 *)((u8 *)out + 8) = (s16) texS;\n{rg}{t}",
                "{{\ns32 high = ((s32) (blue << 0x10) >> 8);\nout->ba = (s16) (high + (alpha & 0xFF));\n}}\n",
                "out->z = (s16) (depth);\nout++;\n}}\n"),
            types = types, rg = rg, t = t,
        );
        let expected = source.replace(&format!("{rg}{t}"), &format!("{t}{rg}"));
        let propose = |input: &str| variants(&cs(input), &cs("draw"), &[])
            .into_iter().filter_map(|(family, child)| (family == cs(TEXTURE_BEFORE_RG)).then_some(child))
            .collect::<Vec<_>>();
        assert_eq!(propose(&source), [cs(&expected)]);
        for (before, after) in [
            ("u16 texT;", "volatile u16 texT;"),
            ("u16 red;", "u16 red;\nVertex *out;"),
            ("texT = 2;", "texT = 2;\nescape(&texT);"),
            ("high + green", "high + get_green()"),
            ("+ 8) = (s16) texS;", "+ 10) = (s16) texS;"),
            ("unsigned char u8", "unsigned int u8"),
        ] {
            assert!(propose(&source.replace(before, after)).is_empty(), "{after}");
        }
    }

    #[test]
    fn defers_scoped_depth_negation_to_the_only_output_write() {
        let types = concat!(
            "typedef unsigned char u8;\n",
            "typedef short s16; typedef unsigned short u16; typedef int s32;\n",
            "typedef struct { s16 x, y, z; u16 flag; s16 s, t, rg, ba; } Output;\n",
            "typedef struct { s16 pad, x, y, z; int packed; } Screen;\n",
            "extern Output *out;\nextern Screen *screen;\n",
        );
        let source = concat!(
            "void draw(void) {\nout->rg = 1;\nout->ba = 2;\n",
            "{\ns16 depth;\n",
            "*(s16 *)out = (u16) (u16) screen->x;\n",
            "out->y = (s16) -(s16) (u16) screen->y;\n",
            "depth = (s16) -(s16) (u16) screen->z;\n",
            "do {\n*(s16 *)((u8 *)out + 8) = texS;\n",
            "*(s16 *)((u8 *)out + 10) = texT;\n} while (0);\n",
            "{\ns32 high = ((s32) (red << 0x10) >> 8);\nout->rg = (s16) (green + high);\n}\n",
            "{\ns32 high = ((s32) (blue << 0x10) >> 8);\nout->ba = (s16) (alpha.value + high);\n}\n",
            "out->z = depth;\n}\nout++;\n}\n",
        );
        let expected = source.replace("s16 depth;", "u16 depth;")
            .replace("depth = (s16) -(s16) (u16)", "depth = (u16)")
            .replace("out->z = depth;", "out->z = (s16) -(s32) depth;");
        let propose = |source: &str, types: &str| {
            variants(&cs(source), &cs("draw"), &cs(types)).into_iter()
                .filter(|(family, _)| family == &cs(DEFER_LOCAL_VERTEX_DEPTH))
                .collect::<Vec<_>>()
        };
        assert_eq!(propose(source, types), [(cs(DEFER_LOCAL_VERTEX_DEPTH), cs(&expected))]);
        for changed in [
            source.replace(" = texT;", " = depth;"),
            source.replace("out->z = depth;", "observe(&depth);\nout->z = depth;"),
            source.replace("screen->z;", "otherScreen->z;"),
            source.replace("void draw(void)", "void draw(Screen *screen)"),
        ] {
            assert!(propose(&changed, types).is_empty(), "{changed}");
        }
        assert!(propose(source, &types.replace("Screen *screen", "volatile Screen *screen")).is_empty());
        assert!(propose(source, &format!("{types}\n#define alpha observe()")).is_empty());
    }

    #[test]
    fn stages_the_raw_screen_depth_before_scalar_texture_stores() {
        let types = cs(concat!(
            "typedef unsigned char u8;\n",
            "typedef short s16; typedef unsigned short u16;\n",
            "typedef struct { s16 x, y, z; u16 flag; s16 s, t, rg, ba; } Output;\n",
            "typedef struct { s16 pad, x, y, z; int packed; } Screen;\n",
            "extern Output *out;\nextern Screen *screen;\n",
        ));
        let source = concat!(
            "void draw(void) {\nout->rg = 1;\nout->ba = 2;\n",
            "{\ns16 depth;\n",
            "*(s16 *)out = (u16) (u16) screen->x;\n",
            "out->y = (s16) -(s16) (u16) screen->y;\n",
            "depth = (s16) -(s16) (u16) screen->z;\n",
            "out->s = (s16) texS;\nout->t = (s16) texT;\n",
            "write_color(&out->ba, &out->rg, blue, alpha, red, green);\n",
            "out->z = depth;\nout++;\n}\n}\n",
        );
        let expected = source.replace("s16 depth;\n", "s16 rawSecondZ;\ns16 depth;\n").replace(
            "depth = (s16) -(s16) (u16) screen->z;\nout->s = (s16) texS;\nout->t = (s16) texT;\n",
            concat!(
                "rawSecondZ = (s16) (u16) screen->z;\n",
                "*(s16 *)((u8 *)out + 8) = (s16) texS;\n",
                "*(s16 *)((u8 *)out + 10) = (s16) texT;\n",
                "depth = (s16) -(s16) rawSecondZ;\n",
            ),
        );
        let propose = |source: &str, header: &[char]| {
            variants(&cs(source), &cs("draw"), header).into_iter()
                .filter(|(family, _)| family == &cs(RAW_DEPTH_AROUND_TEXTURE))
                .collect::<Vec<_>>()
        };
        assert_eq!(propose(source, &types), [(cs(RAW_DEPTH_AROUND_TEXTURE), cs(&expected))]);
        let shadowed = source.replace("void draw(void) {\n", "void draw(void) {\ns16 rawSecondZ;\n");
        let children = propose(&shadowed, &types);
        assert_eq!(children.len(), 1);
        let child = children[0].1.iter().collect::<String>();
        assert!(child.contains("s16 rawSecondZ1;\n") && child.contains("s16 rawSecondZ;\n"));
        for changed in [
            source.replace("out->t = (s16) texT;", "out->t = (s16) *texT;"),
            source.replace("out->t = (s16) texT;", "observe(&depth);\nout->t = (s16) texT;"),
            source.replace("screen->z;", "otherScreen->z;"),
            source.replace("void draw(void)", "void draw(Output *out)"),
        ] {
            assert!(propose(&changed, &types).is_empty(), "{changed}");
        }
        let types: String = types.into_iter().collect();
        assert!(propose(source, &cs(&types.replace("u16 flag", "int flag"))).is_empty());
        assert!(propose(source, &cs(&format!("#define t z\n{types}"))).is_empty());
    }

    #[test]
    fn restores_already_deferred_depth_at_the_wrapped_store() {
        let types = cs("typedef signed short s16; typedef unsigned short u16;");
        let source = concat!(
            "void draw(void) {\ns16 depth;\nout->rg = 1;\nout->ba = 2;\n",
            "depth = (s16) (u16) screen->z;\n",
            "do {\nout->s = (s16) tex;\n} while (0);\n",
            "out->t = v;\nnext = after;\n",
            "write_color(&out->ba, &out->rg, blue, alpha);\n",
            "do {\nout->z = (s16) -depth;\n} while (0);\nout++;\n",
            "*(s16 *)out = (u16) (u16) next->x;\n",
            "out->y = (s16) -(s16) (u16) next->y;\n",
            "depth = (s16) (u16) next->z;\nconsume(depth, 0);\n}\n",
        );
        let children = |source: &str| {
            variants(&cs(source), &cs("draw"), &types).into_iter()
                .filter(|(family, _)| family == &cs(NEGATE_RESTORE_AT_STORE))
                .collect::<Vec<_>>()
        };
        let expected = source.replace("out->z = (s16) -depth;", "out->z = depth = (s16) -depth;");
        assert_eq!(children(source), vec![(cs(NEGATE_RESTORE_AT_STORE), cs(&expected))]);
        assert!(children(&source.replace("next = after;", "next = after;\nconsume(depth, 0);")).is_empty());
        assert!(children(&source.replace("depth = (s16) (u16) next->z;", "if (refresh) depth = (s16) (u16) next->z;")).is_empty());
    }

    #[test]
    fn preserves_the_signed_staged_depth_at_the_packed_vertex_store() {
        let types = cs("typedef signed short s16; typedef unsigned short u16;");
        let source = concat!(
            "void draw(void) {\ns16 depth;\n",
            "depth = (s16) -(s16) (u16) screen->z;\n",
            "do {\nout->s = normalize(tex);\n} while (0);\n",
            "out->t = v;\nalpha = opacity & 0xFF;\n",
            "out->rg = (s16) (low + high);\nout->ba = (s16) (blue + alpha);\n",
            "out->z = depth;\nout++;\nconsume(depth, 0);\n}\n",
        );
        let children = |source: &str| {
            variants(&cs(source), &cs("draw"), &types).into_iter()
                .filter(|(family, _)| family == &cs(NEGATE_RESTORE_AT_STORE))
                .collect::<Vec<_>>()
        };
        let expected = source.replace("-(s16) (u16) screen->z", "(u16) screen->z")
            .replace("out->z = depth;", "out->z = depth = (s16) -depth;");
        assert_eq!(children(source), vec![(cs(NEGATE_RESTORE_AT_STORE), cs(&expected))]);
        for rejected in [
            source.replace("blue + alpha", "blue + depth"),
            source.replace("out->t = v;", "out->t = v;\nlabel:"),
            source.replace("s16 depth;", "s16 depth;\nobserve(&depth);"),
        ] {
            assert!(children(&rejected).is_empty(), "{rejected}");
        }
    }

    #[test]
    fn moves_the_negation_to_the_only_store_before_refreshing_staged_depth() {
        let header = cs("typedef signed short s16; typedef unsigned short u16;");
        let code = concat!(
            "void draw(void) {\ns16 depth;\nout->rg = 1;\nout->ba = 2;\n",
            "depth = (s16) -(s16) (u16) screen->z;\n",
            "do {\nout->s = (s16) tex;\n} while (0);\n",
            "out->t = v;\nnext = after;\n",
            "write_color(&out->ba, &out->rg, blue, alpha);\n",
            "do {\nout->z = depth;\n} while (0);\nout++;\n",
            "*(s16 *)out = (u16) (u16) next->x;\n",
            "out->y = (s16) -(s16) (u16) next->y;\n",
            "depth = (s16) -(s16) (u16) next->z;\nconsume(depth, 0);\n}\n",
        );
        let children = |source: &str| {
            variants(&cs(source), &cs("draw"), &header).into_iter()
                .filter(|(family, _)| family == &cs(NEGATE_AT_STORE))
                .collect::<Vec<_>>()
        };
        let expected = code.replace("-(s16) (u16) screen->z", "(u16) screen->z")
            .replace("out->z = depth;", "out->z = (s16) -depth;");
        assert_eq!(children(code), vec![(cs(NEGATE_AT_STORE), cs(&expected))]);
        let macro_header = [header.as_slice(), &cs("\n#define SAVE(value) capture(&(value))\n")].concat();
        assert!(variants(&cs(&code.replace("consume(depth, 0);", "SAVE(depth);")), &cs("draw"), &macro_header)
            .iter().all(|(family, _)| family != &cs(NEGATE_AT_STORE)));
        for changed in [
            code.replace("blue, alpha", "depth, alpha"),
            code.replace("depth = (s16) -(s16) (u16) screen->z;", "if (enabled)\ndepth = (s16) -(s16) (u16) screen->z;"),
            code.replace("s16 depth;", "volatile s16 depth;"),
            code.replace("depth = (s16) -(s16) (u16) next->z;", "if (refresh) depth = (s16) -(s16) (u16) next->z;"),
            code.replace("out->rg = 1;", "capture(&depth);\nout->rg = 1;"),
        ] {
            assert!(children(&changed).is_empty(), "{changed}");
        }
    }

    use super::*;

    #[test]
    fn delays_staged_depth_past_packed_blue_alpha() {
        let header = concat!(
            "typedef short s16;\ntypedef unsigned short u16;\ntypedef unsigned int u32;\n",
            "typedef struct { s16 x, y, z; u16 flag; s16 s, t, rg, ba; } Output;\n",
            "extern Output *out;\n",
        );
        let stores = "out->z = depth;\nout->ba = (s16) (alpha + blue);\n";
        let source = format!(
            "void draw(void) {{\ns16 depth;\nu32 alpha;\nu16 blue;\n\
             depth = 3;\nalpha = 1;\nblue = 2;\nout->z = (s16) (depth);\nout->rg = blue;\nconsume(&out->rg);\n{stores}out++;\n}}\n"
        );
        let children = |source: &str, header: &str| {
            variants(&cs(source), &cs("draw"), &cs(header)).into_iter()
                .filter(|(family, _)| family == &cs(DEPTH_AFTER_COLOR))
                .collect::<Vec<_>>()
        };
        let expected = source.replace(stores, "out->ba = (s16) (alpha + blue);\nout->z = depth;\n");
        assert_eq!(children(&source, header), vec![(cs(DEPTH_AFTER_COLOR), cs(&expected))]);

        for bad in [
            source.replace("u32 alpha;", "volatile u32 alpha;"),
            source.replace("alpha + blue", "alpha + get_blue()"),
            source.replace("blue = 2;", "blue = 2;\nescape(&depth);"),
            source.replace("out++;", "other++;"),
            source.replace("consume(&out->rg);", "consume(&out);"),
            source.replace("s16 depth;", "s16 depth;\nOutput *out;"),
        ] {
            assert!(children(&bad, header).is_empty(), "{bad}");
        }
        let volatile_cursor = header.replace("extern Output *", "extern volatile Output *");
        assert!(children(&source, &volatile_cursor).is_empty());
    }


    #[test]
    fn advances_t_before_deferred_color_and_depth_stores() {
        let types = concat!(
            "typedef unsigned char u8; typedef unsigned short u16;\n",
            "typedef short s16; typedef int s32;\n",
            "typedef struct { s16 x, y, z; u16 flag; s16 s, t, rg, ba; } Vertex;\n",
            "extern Vertex *out;\n",
        );
        let color = "{\ns32 high = ((s32) (blue << 0x10) >> 8);\nout->ba = (s16) (high + (alpha & 0xFF));\n}\nout->z = (s16) (depth);\n";
        let texture = "out->t = (s16) texT;\n";
        let source = format!(
            "{types}void draw(void) {{\ns16 blue;\nu8 alpha;\ns32 depth;\ns16 texT;\nblue = 1;\nalpha = 2;\ndepth = 3;\ntexT = 4;\nout->rg = (s16) blue;\n{color}{texture}out++;\n}}\n"
        );
        let exact = source.replace(&format!("{color}{texture}"), &format!("{texture}{color}"));
        let created = |s: &str| variants(&cs(s), &cs("draw"), &[])
            .into_iter().filter(|(family, _)| family == &cs(TEXTURE_BEFORE_DEFERRED_COLOR)).collect::<Vec<_>>();
        assert_eq!(created(&source), vec![(cs(TEXTURE_BEFORE_DEFERRED_COLOR), cs(&exact))]);
        let elsewhere = "{\ns32 depth;\ndepth = 0;\n}\n";
        let earlier = |code: &str| code.replace("blue = 1;", &format!("{elsewhere}blue = 1;"));
        let separate = |code: &str| earlier(code).replace("s32 depth;\ns16 texT;", "s16 texT;")
            .replace("depth = 3;", "{\ns32 depth;\ndepth = 3;")
            .replace("out++;\n}", "out++;\n}\n}");
        assert_eq!(created(&separate(&source)), vec![(cs(TEXTURE_BEFORE_DEFERRED_COLOR), cs(&separate(&exact)))]);
        for unsafe_source in [
            source.replace("texT = 4;", "texT = 4;\nescape(&texT);"),
            source.replace("alpha & 0xFF", "read_alpha() & 0xFF"),
            source.replace("u8 alpha;", "volatile u8 alpha;"),
            source.replace("typedef unsigned char u8;", "typedef volatile unsigned char Byte; typedef Byte u8;"),
            source.replace("out->rg = (s16) blue;\n{", "out->rg = (s16) blue;\nif (blue) {"),
            source.replace("out->z", "other->z"),
        ] {
            assert!(created(&unsafe_source).is_empty());
        }
    }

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

        // A complete earlier capture and store leaves the scratch value dead
        // at every later vertex. Stage another vertex only when all uses fit
        // one of these closed runs.
        let direct = source[source.find("*(s16 *)out").unwrap()..source.len() - 2].to_string();
        let expected_direct = direct.replace("out->z =", "negativeOutputDepth =")
            .replace("out->rg =", "out->z = negativeOutputDepth;\nout->rg =");
        let suffix_start = expected.rfind("\n}").unwrap() + 1;
        let reuse_source = format!("{}{direct}}}\n", &expected[..suffix_start]);
        let reuse_expected = format!("{}{expected_direct}}}\n", &expected[..suffix_start]);
        let reused = |source: &str| {
            variants(&cs(source), &cs("draw"), &cs(types)).into_iter()
                .filter(|(family, _)| *family == cs(REUSE_STAGED_DEPTH))
                .map(|(_, child)| child)
                .collect::<Vec<_>>()
        };
        assert_eq!(reused(&reuse_source), vec![cs(&reuse_expected)]);
        let escaped = reuse_source.replace("s16 negativeOutputDepth;", "s16 negativeOutputDepth;\nobserve(&negativeOutputDepth);");
        let additional_read = reuse_source.replace("u = v = g = r = b = alpha.low = 1;", "u = negativeOutputDepth;");
        let unknown_call = reuse_source.replacen("out->s = narrow(u);", "out->s = read_value();", 1);
        for changed in [escaped, additional_read, unknown_call] {
            assert!(reused(&changed).is_empty(), "{changed}");
        }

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
    fn schedules_inline_blue_alpha_before_texture_and_red_green() {
        let source = format!(
            "{DECLARATIONS}static __inline__ s16 narrow(s32 x) {{\n\
             x = (s32)((u32)x << 16);\nx >>= 16;\nreturn x;\n}}\n\
             void draw(void) {{\ns16 depth;\ns16 u;\ns16 v;\n\
             u16 green;\nu16 red;\nu16 blue;\nstruct {{ u8 low; }} alpha;\n\
             depth = (s16) -(s16) (u16) screen->z;\nout->s = narrow(u);\n\
             out->t = v;\nout->rg = (s16) (green + ((s32) (red << 0x10) >> 8));\n\
             out->ba = (s16) (alpha.low + ((s32) (blue << 0x10) >> 8));\n\
             out->z = depth;\n}}\n"
        );
        let variants_of = |source: &str, header: &str| {
            variants(&cs(source), &cs("draw"), &cs(header))
                .into_iter()
                .filter(|(family, _)| *family == cs(COLOR_BEFORE_TEXTURE))
                .collect::<Vec<_>>()
        };
        let blue = "out->ba = (s16) (alpha.low + ((s32) (blue << 0x10) >> 8));\n";
        let expected = source.replace(blue, "").replace("out->t = v;\n", &format!("{blue}out->t = v;\n"));
        assert_eq!(variants_of(&source, ""), vec![(cs(COLOR_BEFORE_TEXTURE), cs(&expected))]);
        for unsafe_source in [
            source.replace("u16 green;", "volatile u16 green;"),
            source.replace("struct { u8 low; } alpha;", "struct { u8 low; } alpha;\nuse(&alpha);"),
            source.replace("out->t = v;", "out->t = out->ba;"),
            source.replace(
                "depth = (s16)",
                "{ union { u8 low; } alpha; }\ndepth = (s16)",
            ),
            source.replace("u16 blue;", "{ u16 blue; }"),
            source.replace("typedef struct", "typedef union"),
        ] {
            assert!(variants_of(&unsafe_source, "").is_empty(), "{unsafe_source}");
        }
        assert!(variants_of(&source, "#define low alias").is_empty());
        assert!(variants_of(&source, "#define CAPTURE escape(&alpha)").is_empty());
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
    fn reverses_texture_stores_after_a_separate_depth_capture() {
        let initial = source().replace("s16 u;", "s16 u;\ns16 depth;");
        let direct = "out->z = (s16) -(s16) (u16) screen->z;\n";
        let staged = "depth = (s16) -(s16) (u16) screen->z;\nout->z = depth;\n";
        let initial = initial.replacen(direct, staged, 1);
        let expected = initial.replacen(
            "out->s = (s16) u;\nout->t = v;\n",
            "out->t = v;\nout->s = (s16) u;\n",
            1,
        );
        let run = |source: &str| variants(&cs(source), &cs("draw"), &[]);
        assert!(run(&initial).contains(&(cs(TEXTURE_ORDER), cs(&expected))));
        let normalizer = "static __inline__ s16 narrow(s32 x) { x = (s32)((u32)x << 16); x >>= 16; return x; }\n";
        let use_helper = |source: &str| {
            source.replacen("void draw", &format!("{normalizer}void draw"), 1)
                .replacen("out++;", "out++;\nnarrow(u);", 1)
        };
        let initial_with_helper = use_helper(&initial);
        let expected_with_helper = use_helper(&expected);
        assert!(run(&initial_with_helper).contains(&(cs(TEXTURE_ORDER), cs(&expected_with_helper))));
        let volatile = initial.replace("s16 v;", "volatile s16 v;");
        assert!(!run(&volatile).iter().any(|(family, _)| *family == cs(TEXTURE_ORDER)));
        let inaccessible = initial.replace("s16 v;\n", "")
            .replacen("void draw", "s16 v;\nvoid draw", 1)
            .trim_end_matches("}\n").to_owned() + "{\ns16 v;\n}\n}\n";
        assert!(!run(&inaccessible).iter().any(|(family, _)| *family == cs(TEXTURE_ORDER)));
    }

    #[test]
    fn scopes_only_the_final_captured_depth_store() {
        let initial = source().replace("s16 u;", "s16 u;\ns16 depth;");
        let early = "out->z = (s16) -(s16) (u16) screen->z;\n";
        let initial = initial.replacen(early, "depth = (s16) -(s16) (u16) screen->z;\n", 1)
            .replacen("out++;", "out->z = depth;\nout++;", 1);
        let children = variants(&cs(&initial), &cs("draw"), &[]);
        let expected = initial.replacen("out->z = depth;\n", "do {\nout->z = depth;\n} while (0);\n", 1);
        assert!(children.contains(&(cs(SCOPED_DEPTH), cs(&expected))));
        let overwritten = initial.replace("out->z = depth;", "out->z = u;");
        assert!(!variants(&cs(&overwritten), &cs("draw"), &[])
            .iter().any(|(family, _)| *family == cs(SCOPED_DEPTH)));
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
        assert_eq!(colors(&ordered).len(), 3);
        assert_eq!(colors(&ordered)[0], (cs(COLOR_ORDER), cs(&initial)));
        let with_field_address = |source: &str| source.replace("out++;", "escape(&out->ba);\nout++;");
        assert_eq!(
            colors(&with_field_address(&ordered))[0],
            (cs(COLOR_ORDER), cs(&with_field_address(&initial))),
        );
        assert!(colors(&ordered.replace("u16 red;", "volatile u16 red;")).is_empty());
        assert!(colors(&ordered.replace("s16 u;", "s16 u;\nescape(&opacity);")).is_empty());
    }

    #[test]
    fn reverses_adjacent_inline_color_stores_with_private_inputs() {
        let seed = source().replace(
            "s16 u;",
            "s16 u;\nu16 red;\nu16 blue;\nu16 green;\nstruct { u8 value; } opacity;",
        );
        let ba = "out->ba = (s16) (((s32) (blue << 0x10) >> 8) + opacity.value);\n";
        let rg = "out->rg = (s16) (green + ((s32) (red << 0x10) >> 8));\n";
        let old = format!("{ba}{rg}");
        let initial = seed.replacen("out->rg = rg;\nout->ba = ba;\n", &old, 1);
        let expected = initial.replace(&old, &format!("{rg}{ba}"));
        let colors = |text: &str, header: &str| {
            variants(&cs(text), &cs("draw"), &cs(header)).into_iter()
                .filter(|(family, _)| family == &cs(COLOR_ORDER)).collect::<Vec<_>>()
        };
        assert_eq!(colors(&initial, ""), [(cs(COLOR_ORDER), cs(&expected))]);
        for invalid in [
            initial.replace("u16 blue;", "volatile u16 blue;"),
            initial.replace("u16 green;", "u16 green;\nescape(&green);"),
            initial.replace("struct { u8 value; }", "struct { u16 value; }"),
            initial.replace(ba, &format!("if (ready())\n{ba}")),
            initial.replace("opacity.value", "opacity.value + read_alpha()"),
        ] {
            assert!(colors(&invalid, "").is_empty(), "{invalid}");
        }
        assert!(colors(&initial, "#define red changed\n").is_empty());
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
