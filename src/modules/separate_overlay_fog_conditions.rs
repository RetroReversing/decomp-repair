//! Give bucket selection and fog shading independent guards.
use super::c_scan::enclosing_block;
use super::compiler_phase_repairs::fresh;
use super::integer_repair_support::{address_taken, edit, view, IDENT, NUMBER};
use super::pattern_repairs::{close, contains, finditer, group, re, re_m, span, Edit};
use super::{cs, RustRepairMeta};
use std::collections::BTreeMap;

type Text = Vec<char>;
const FAMILY: &str = "separate_overlay_fog_conditions";
const REUSE_CUTOFF: &str = "reuse_overlay_fog_cutoff";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY, REUSE_CUTOFF],
    needs: &["source", "name", "header"],
    order: 124,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn plain_declaration(
    context: &[char],
    start: usize,
    stop: usize,
    name: &str,
    declaration: &str,
) -> Option<usize> {
    let allowed = re_m(&format!(r"^[ \t]*{declaration} {name};\r?$"));
    let declarations = finditer(&allowed, context, start, stop);
    let [candidate] = declarations.as_slice() else {
        return None;
    };
    // Decline aliases and qualified declarations that would make the second read observable.
    let other = re_m(&format!(
        r"^[ \t]*(?:#[ \t]*define[ \t]+{name}\b|[^;{{}}\r\n]*\bvolatile\b[^;{{}}\r\n]*\b{name}\b)"
    ));
    if other.search(context, 0).is_some() {
        return None;
    }
    Some(span(candidate, 0).0)
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    if !contains(source, "activePaletteBucket = ") {
        return vec![];
    }
    let Some(function) = view(source, name) else {
        return vec![];
    };
    let clean = &function.clean;
    let start = function.opening;
    let stop = function.end;
    let mut context = header.to_vec();
    context.push('\n');
    context.extend_from_slice(clean);
    if contains(&context, "##") {
        return vec![];
    }

    let candidate = re_m(&format!(
        concat!(
            r"^([ \t]*)({id}) = \(({id}) - ({num})\) < ({id});(\r?\n)",
            r"[ \t]*activePaletteBucket = ({id});\r?\n",
            r"[ \t]*if \(\2 != 0\) (\{{)\r?\n",
            r"[ \t]*activePaletteBucket = \7 \+ ({id});\r?\n",
            r"([ \t]*)if \(\2 != 0\) (\{{)\r?\n",
        ),
        id = IDENT,
        num = NUMBER,
    ));
    let tail_else = re(r"^\s*else\b");
    let bucket = cs("activePaletteBucket");
    if address_taken(function.body(), &bucket) {
        return vec![];
    }
    let Some(bucket_decl) = plain_declaration(clean, start, stop, "activePaletteBucket", "s16")
    else {
        return vec![];
    };
    if enclosing_block(clean, bucket_decl as isize, start as isize) != Some(start as isize) {
        return vec![];
    }
    let local = fresh(source, header, "decodedOverlayFog");
    let mut groups: BTreeMap<(String, String, String, String), Vec<Edit>> = BTreeMap::new();
    let text = |chars: &[char]| chars.iter().collect::<String>();
    for found in finditer(&candidate, clean, start, stop) {
        let flag = text(group(clean, &found, 2));
        let limit = text(group(clean, &found, 3));
        let bias = text(group(clean, &found, 4));
        let depth = text(group(clean, &found, 5));
        let blend = text(group(clean, &found, 9));
        if limit == blend
            || depth == "activePaletteBucket"
            || depth == flag
            || flag == "activePaletteBucket"
            || flag == limit
            || address_taken(function.body(), &cs(&flag))
            || plain_declaration(&context, 0, header.len() + 1 + start, &limit, "extern s32")
                .is_none()
            || plain_declaration(&context, 0, header.len() + 1 + start, &blend, "extern s32")
                .is_none()
            || address_taken(function.body(), &cs(&depth))
        {
            continue;
        }
        if [&depth, &flag].iter().any(|local| {
            plain_declaration(clean, start, stop, local, "s32").is_none_or(|decl| {
                enclosing_block(clean, decl as isize, start as isize) != Some(start as isize)
            })
        }) {
            continue;
        }

        let (outer_open, _) = span(&found, 8);
        let (inner_open, _) = span(&found, 11);
        let (Some(inner_close), Some(outer_close)) = (
            close(clean, inner_open, '{', '}'),
            close(clean, outer_open, '{', '}'),
        ) else {
            continue;
        };
        if inner_close >= outer_close
            || clean[inner_close..outer_close - 1]
                .iter()
                .any(|c| !c.is_whitespace())
            || tail_else.search(&clean[outer_close..stop], 0).is_some()
        {
            continue;
        }

        // Nothing in the first guard changes the operands of the second compare.
        let (replace, _) = span(&found, 10);
        let (_, end) = span(&found, 0);
        let indent = text(group(clean, &found, 1));
        let inner_indent = text(group(clean, &found, 10));
        let newline = text(group(clean, &found, 6));
        let replacement = cs(&format!(
            "{indent}}}{newline}{indent}{{{newline}{inner_indent}s32 {local} = {depth} > ({limit} - {bias});{newline}{inner_indent}if ({local} != 0) {{{newline}"
        ));
        groups
            .entry((limit, bias, depth, blend))
            .or_default()
            .push((replace, end, replacement));
    }
    let mut result: Vec<_> = groups
        .into_values()
        .map(|edits| (cs(FAMILY), edit(source, &edits)))
        .collect();
    result.extend(reuse_cutoff(source, name, header));
    result
}

fn reuse_cutoff(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    if !contains(source, " > (") {
        return vec![];
    }
    let Some(function) = view(source, name) else {
        return vec![];
    };
    let clean = &function.clean;
    let start = function.opening;
    let stop = function.end;
    let mut context = header.to_vec();
    context.push('\n');
    context.extend_from_slice(clean);
    let test = re_m(&format!(
        concat!(
            r"^([ \t]*)({id}) = (\(({id}) - ({num})\)) < ({id});(\r?\n)",
            r"[ \t]*activePaletteBucket = ({id});\r?\n",
            r"[ \t]*if \(\2 != 0\) \{{\r?\n",
            r"[ \t]*activePaletteBucket = \8 \+ ({id});\r?\n",
            r"[ \t]*\}}\r?\n",
            r"([ \t]*\{{\r?\n[ \t]*s32 )({id}) = \6 > (\(\4 - \5\));\r?\n",
            r"[ \t]*if \(\11 != 0\) \{{\r?\n",
        ),
        id = IDENT,
        num = NUMBER,
    ));
    let Some(bucket) = plain_declaration(clean, start, stop, "activePaletteBucket", "s16") else {
        return vec![];
    };
    if enclosing_block(clean, bucket as isize, start as isize) != Some(start as isize)
        || address_taken(function.body(), &cs("activePaletteBucket"))
    {
        return vec![];
    }
    let cutoff = fresh(source, header, "overlayFogCutoff");
    let text = |value: &[char]| value.iter().collect::<String>();
    let mut groups: BTreeMap<[String; 4], Vec<Edit>> = BTreeMap::new();
    for site in finditer(&test, clean, start, stop) {
        let [flag, limit, bias, depth, palette, blend, shading] =
            [2, 4, 5, 6, 8, 9, 11].map(|n| text(group(clean, &site, n)));
        if [
            "activePaletteBucket",
            &flag,
            &limit,
            &depth,
            &palette,
            &blend,
        ]
        .contains(&shading.as_str())
            || flag == limit
            || flag == depth
            || flag == "activePaletteBucket"
            || depth == "activePaletteBucket"
            || [&limit, &blend].iter().any(|name| {
                plain_declaration(&context, 0, header.len() + 1 + start, name, "extern s32")
                    .is_none()
            })
            || [&depth, &flag].iter().any(|name| {
                plain_declaration(clean, start, stop, name, "s32").is_none_or(|decl| {
                    enclosing_block(clean, decl as isize, start as isize) != Some(start as isize)
                }) || address_taken(function.body(), &cs(name))
            })
        {
            continue;
        }
        let (at, _) = span(&site, 0);
        if !matches!(
            clean[start..at].iter().rev().find(|c| !c.is_whitespace()),
            Some(';' | '{')
        ) {
            continue;
        }
        let (before, after) = span(&site, 3);
        let (block, decl) = span(&site, 10);
        let (second_before, second_after) = span(&site, 12);
        let indent = text(group(clean, &site, 1));
        let newline = text(group(clean, &site, 7));
        let introduction = cs(&format!(
            "{indent}{{{newline}{indent}s32 {cutoff} = {limit} - {bias};{newline}{indent}s32 {shading};{newline}"
        ));

        // The first branch assigns a local bucket and reads a plain blend offset.
        // Neither action can invalidate the computed cutoff before the shading guard.
        groups
            .entry([limit, bias, depth, blend])
            .or_default()
            .extend([
                (at, at, introduction),
                (before, after, cs(&cutoff)),
                (block, decl, cs(&indent)),
                (second_before, second_after, cs(&cutoff)),
            ]);
    }
    groups
        .into_values()
        .map(|edits| (cs(REUSE_CUTOFF), edit(source, &edits)))
        .collect()
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    if name != "separate_overlay_fog_conditions.variants" {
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

    const PREFIX: &str = "extern s32 fogLimit;\nextern s32 fogBank;\n";
    const FOG: &str = concat!(
        "fog = (fogLimit - 0xA0) < depth;\n",
        "activePaletteBucket = palette;\n",
        "if (fog != 0) {\n",
        "activePaletteBucket = palette + fogBank;\n",
        "if (fog != 0) {\n",
        "shade = 200;\n",
        "}\n",
        "}\n",
    );

    fn proposals(body: &str, header: &str) -> Vec<(Text, Text)> {
        let source = format!(
            "void f(void) {{\ns16 activePaletteBucket;\ns32 depth;\ns32 backDepth;\ns32 fog;\n{body}}}"
        );
        variants(&cs(&source), &cs("f"), &cs(header))
    }

    #[test]
    fn separates_equivalent_guards_and_groups_by_depth() {
        let data = [
            FOG.to_owned(),
            FOG.to_owned(),
            FOG.replace(" < depth", " < backDepth"),
        ]
        .join("");
        let result = proposals(&data, PREFIX);
        assert_eq!(result.len(), 2);
        let candidate: String = result[1].1.iter().collect();
        assert_eq!(
            candidate
                .matches("s32 decodedOverlayFog = depth > (fogLimit - 0xA0);")
                .count(),
            2
        );
        assert!(!candidate.contains("s32 decodedOverlayFog = backDepth"));
    }

    #[test]
    fn shares_the_cutoff_for_independent_guards() {
        let separated = FOG.replace(
            "activePaletteBucket = palette + fogBank;\nif (fog != 0) {\n",
            "activePaletteBucket = palette + fogBank;\n}\n{\ns32 decodedOverlayFog = depth > (fogLimit - 0xA0);\nif (decodedOverlayFog != 0) {\n",
        );
        let children = proposals(&separated, PREFIX);
        assert_eq!(children.len(), 1);
        assert_eq!(children[0].0, cs(REUSE_CUTOFF));
        let child: String = children[0].1.iter().collect();
        assert_eq!(child.matches("fogLimit - 0xA0").count(), 1);
        assert!(child.contains("fog = overlayFogCutoff < depth;"));
        assert!(child.contains("decodedOverlayFog = depth > overlayFogCutoff;"));
        let guarded = format!("if (enabled)\n{separated}");
        assert!(proposals(&guarded, PREFIX).is_empty());
        let effect =
            separated.replace("palette + fogBank;\n", "palette + fogBank;\nuse(&depth);\n");
        assert!(proposals(&effect, PREFIX).is_empty());
        let shadow = separated
            .replace("palette + fogBank;", "decodedOverlayFog + fogBank;")
            .replace(
                "activePaletteBucket = palette;",
                "activePaletteBucket = decodedOverlayFog;",
            );
        assert!(proposals(&shadow, PREFIX).is_empty());
    }

    #[test]
    fn declines_effectful_or_observable_conditions() {
        let modified = FOG.replace("palette + fogBank;\n", "palette + fogBank;\nchange();\n");
        assert!(proposals(&modified, PREFIX).is_empty());
        let alternate = format!("{FOG}else {{\nshade = 0;\n}}\n");
        assert!(proposals(&alternate, PREFIX).is_empty());
        let volatile = PREFIX.replace("s32 fogLimit;", "volatile s32 fogLimit;");
        assert!(proposals(FOG, &volatile).is_empty());
        let limit_flag = FOG
            .replace("fog =", "fogLimit =")
            .replace("(fog !=", "(fogLimit !=");
        assert!(proposals(&limit_flag, PREFIX).is_empty());
        let bucket_flag = FOG
            .replace("fog =", "activePaletteBucket =")
            .replace("(fog !=", "(activePaletteBucket !=");
        assert!(proposals(&bucket_flag, PREFIX).is_empty());
        let escaped = format!("use(&depth);\n{FOG}");
        assert!(proposals(&escaped, PREFIX).is_empty());
    }
}
