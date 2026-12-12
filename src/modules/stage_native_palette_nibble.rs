//! Capture the high palette nibble of a packed triangle index at its load.
use super::c_scan::enclosing_block;
use super::compiler_phase_repairs::fresh;
use super::integer_repair_support::{address_taken, edit, view, IDENT};
use super::pattern_repairs::{close, contains, finditer, group, re, re_m, span, Edit};
use super::{cs, RustRepairMeta};
use std::collections::BTreeMap;

type Text = Vec<char>;
type Sites = (Option<Edit>, Vec<Edit>);
const FAMILY: &str = "stage_native_palette_nibble";
const FIELD_MACRO: &str =
    "#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 126,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    if !contains(source, "paletteSelector * 2") || !contains(source, "faceTexture[-2]") {
        return vec![];
    }
    let Some(function) = view(source, name) else {
        return vec![];
    };
    let clean = &function.clean;
    let start = function.opening;
    let stop = function.end;
    let text = |value: &[char]| value.iter().collect::<String>();
    let mut context = header.to_vec();
    context.push('\n');
    context.extend_from_slice(&clean[..start]);
    let definition = re_m(r"^[ \t]*#[ \t]*(?:define|undef)[ \t]+M2C_FIELD\b[^\r\n]*");
    let definitions = finditer(&definition, &context, 0, context.len());
    if re(r"\btypedef\b[^;{}]*\bvolatile\b[^;{}]*\bu16\s*;")
        .search(&context, 0)
        .is_some()
        || contains(&context, "##")
        || definitions.is_empty()
        || definitions
            .iter()
            .any(|m| text(group(&context, m, 0)).trim() != FIELD_MACRO)
    {
        return vec![];
    }

    let packed_read = re_m(&format!(r"^([ \t]*)({IDENT}) = faceTexture\[-2\];(\r?\n)"));
    let selector = re_m(&format!(r"^[ \t]*paletteSelector = ({IDENT});\r?$"));
    let ordinary_lines = re(&format!(
        r"\A(?:[ \t\r\n]*{IDENT} = [^;{{}}\r\n]+;[ \t]*\r?\n)+\Z"
    ));
    let call = re(&format!(r"\b(?!M2C_FIELD\b){IDENT}[ \t]*\("));
    let defines = re_m(r"^[ \t]*#[ \t]*define\b[^\r\n]*");
    let defines = finditer(&defines, &context, 0, context.len());
    let palette = fresh(source, header, "nativePaletteNibble");
    let mut groups: BTreeMap<String, Sites> = BTreeMap::new();
    for load in finditer(&packed_read, clean, start, stop) {
        let (load_start, after_load) = span(&load, 0);
        let packed = text(group(clean, &load, 2));
        let Some(open) = enclosing_block(clean, load_start as isize, start as isize)
            .and_then(|at| usize::try_from(at).ok())
        else {
            continue;
        };
        let Some(end) = close(clean, open, '{', '}') else {
            continue;
        };
        if open <= start
            || after_load >= end
            || !matches!(
                clean[open..load_start]
                    .iter()
                    .rev()
                    .find(|c| !c.is_whitespace()),
                Some(';' | '{')
            )
            || address_taken(function.body(), &cs(&packed))
        {
            continue;
        }
        let local = re_m(&format!(r"^[ \t]*u16 {packed};\r?$"));
        let declarations = finditer(&local, clean, start, stop);
        let [declaration] = declarations.as_slice() else {
            continue;
        };
        if enclosing_block(clean, span(declaration, 0).0 as isize, start as isize)
            != Some(start as isize)
        {
            continue;
        }

        let use_nibble = re_m(&format!(
            r"^[ \t]*{IDENT} = (\({packed} >> 0xC\)) \+ \*\(u16 \*\)\(\(paletteSelector \* 2\) \+ ({IDENT})\);\r?$"
        ));
        let lookups = finditer(&use_nibble, clean, after_load, end);
        let [lookup] = lookups.as_slice() else {
            continue;
        };
        let (lookup_start, _) = span(lookup, 0);
        let table = text(group(clean, lookup, 2));
        let intervening = &clean[after_load..lookup_start];
        let token = re(&format!(r"\b{packed}\b"));
        let color_read = re_m(&format!(
            r"^[ \t]*{IDENT} = M2C_FIELD\(\(\(\({packed} & 0xFFF\) \* 8\) \+ {IDENT}\), u16 \*, 6\);\r?$"
        ));
        if ordinary_lines.search(intervening, 0).is_none()
            || call.search(intervening, 0).is_some()
            || color_read.search(intervening, 0).is_none()
            || finditer(&token, intervening, 0, intervening.len()).len() != 1
            || defines
                .iter()
                .any(|definition| token.search(group(&context, definition, 0), 0).is_some())
            || [
                &packed,
                &table,
                &"faceTexture".to_owned(),
                &"u16".to_owned(),
            ]
            .iter()
            .any(|name| {
                re_m(&format!(r"^[ \t]*#[ \t]*define[ \t]+{name}\b"))
                    .search(&context, 0)
                    .is_some()
            })
        {
            continue;
        }

        // A new assignment immediately after the read dominates its table use.
        let (replace_start, replace_end) = span(lookup, 1);
        let indent = text(group(clean, &load, 1));
        let newline = text(group(clean, &load, 3));
        let assignment = cs(&format!("{indent}{palette} = {packed} >> 0xC;{newline}"));
        let (shared, edits) = groups.entry(table).or_default();
        edits.push((after_load, after_load, assignment));
        edits.push((replace_start, replace_end, cs(&palette)));

        // Keep the new scalar beside the existing header selector where that role is explicit.
        if shared.is_some() {
            continue;
        }
        let selectors = finditer(&selector, clean, open + 1, load_start);
        let [selected] = selectors.as_slice() else {
            continue;
        };
        let anchor_name = text(group(clean, selected, 1));
        let anchor = re_m(&format!(r"^([ \t]*)u16 {anchor_name};(\r?\n)"));
        let candidates = finditer(&anchor, clean, start, stop);
        let [site] = candidates.as_slice() else {
            continue;
        };
        let (lo, hi) = span(site, 0);
        if enclosing_block(clean, lo as isize, start as isize) == Some(start as isize) {
            let indent = text(group(clean, site, 1));
            let newline = text(group(clean, site, 2));
            *shared = Some((hi, hi, cs(&format!("{indent}u16 {palette};{newline}"))));
        }
    }

    groups
        .into_values()
        .filter_map(|(shared, mut edits)| {
            if edits.len() < 4 {
                return None;
            }
            edits.push(shared?);
            Some((cs(FAMILY), edit(source, &edits)))
        })
        .collect()
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    if name != "stage_native_palette_nibble.variants" {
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

    const BODY: &str = concat!(
        "{\nu16 paletteSelector;\npaletteSelector = headerPalette;\n",
        "raw = faceTexture[-2];\n",
        "g = (earlier & 0x7E0) >> 3;\n",
        "c = M2C_FIELD((((raw & 0xFFF) * 8) + colors), u16 *, 6);\n",
        "bucket = (raw >> 0xC) + *(u16 *)((paletteSelector * 2) + table);\n}\n"
    );

    fn propose(first: &str, second: &str) -> Vec<(Text, Text)> {
        variants(
            &cs(&format!(
                "void f(void) {{\nu16 raw;\nu16 headerPalette;\n{first}{second}}}"
            )),
            &cs("f"),
            &cs(FIELD_MACRO),
        )
    }

    #[test]
    fn captures_the_nibble_once_per_arm_into_a_shared_scalar() {
        let children = propose(BODY, BODY);
        assert_eq!(children.len(), 1);
        let child: String = children[0].1.iter().collect();
        assert!(child.contains("u16 headerPalette;\nu16 nativePaletteNibble;\n"));
        assert_eq!(
            child
                .matches("raw = faceTexture[-2];\nnativePaletteNibble = raw >> 0xC;")
                .count(),
            2
        );
        assert_eq!(child.matches("bucket = nativePaletteNibble +").count(), 2);
    }

    #[test]
    fn keeps_control_flow_and_changed_packed_values_out_of_the_group() {
        assert!(propose(BODY, &BODY.replace("g = ", "goto label;\ng = ")).is_empty());
        assert!(propose(BODY, &BODY.replace("g = ", "raw = 0;\ng = ")).is_empty());
        assert!(propose(
            BODY,
            &BODY.replace("raw = faceTexture", "if (ready)\nraw = faceTexture")
        )
        .is_empty());
        assert!(propose(BODY, &BODY.replace("g = ", "touch(&raw);\ng = ")).is_empty());
    }
}
