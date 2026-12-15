//! Keep native green local when its outer halfword can carry the quad's last S coordinate.
use super::c_scan::enclosing_block;
use super::case_temporary_repairs::{depth_at, switches};
use super::compiler_phase_repairs::fresh;
use super::integer_abi::scalar;
use super::integer_repair_support::{edit, locals_for, view, IDENT};
use super::loaded_byte_repairs::{complex_declarator, declarators};
use super::narrow_projected_base_shade::independent_arms;
use super::paired_case_shade_lifetimes::arms;
use super::pattern_repairs::{contains, finditer, group, re, re_m, span};
use super::reuse_disjoint_color_scalar::{
    arm_at, initialized_region, jumps_stay_in_arm, switch_arms,
};
use super::{cs, RustRepairMeta};
use std::collections::BTreeSet;

type Text = Vec<char>;
const FAMILY: &str = "reuse_native_green_for_fourth_s";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 134,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn spelling(text: &[char]) -> String {
    text.iter().collect()
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    if !contains(source, "& 0x7E0") || !contains(source, ">> 8) * 0x10") {
        return vec![];
    }
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let context = [
        super::csource::blank(header),
        cs("\n"),
        clean[..part.opening].to_vec(),
    ]
    .concat();
    if contains(&context, "##")
        || re_m(r"^[ \t]*#[ \t]*(?:include|undef)\b")
            .search(&context, 0)
            .is_some()
        || re_m(r"^[ \t]*#|\btypedef\b")
            .search(part.body(), 0)
            .is_some()
        || re(r"\btypedef\b[^;{}]*\bvolatile\b[^;{}]*\b(?:s16|u16)\s*;")
            .search(&context, 0)
            .is_some()
        || [("s16", 16, true), ("u16", 16, false)]
            .into_iter()
            .any(|(ty, bits, signed)| {
                scalar(&cs(ty), &context, Some(&cs("mips")), &[]) != Some((bits, signed))
            })
    {
        return vec![];
    }

    let definitions = re_m(r"^[ \t]*#[ \t]*define\b(?:[^\r\n\\]|\\[^\r\n]|\\\r?\n)*");
    let macros: Vec<_> = definitions
        .find_all(&context)
        .iter()
        .map(|hit| group(&context, hit, 0))
        .collect();
    let control =
        re(r"\b(?:goto|break|continue|return|case|default|setjmp|longjmp|asm|__asm__?)\b");
    if macros.iter().any(|m| control.search(m, 0).is_some()) {
        return vec![];
    }
    let macro_mentions = |identifier: &[char]| {
        let token = re(&format!(r"\b{}\b", spelling(identifier)));
        macros.iter().any(|m| token.search(m, 0).is_some())
    };

    let Some(scopes) = switch_arms(clean, part.opening, part.end) else {
        return vec![];
    };
    let locals = locals_for(&part);
    let coord_write = re_m(&format!(
        r"^[ \t]*({IDENT}) = \(({IDENT}) >> 8\) \* 0x10;\r?\n[ \t]*{IDENT} = \(\2 & 0xFF\) \* 0x10;"
    ));
    let green_write = re_m(&format!(
        r"^[ \t]*({IDENT}) = \(u16\) \(\(u32\) \({IDENT} & 0x7E0\) >> 3\);"
    ));
    let mut proposals = Vec::new();

    for write in finditer(&coord_write, clean, part.opening, part.end) {
        let coord = group(clean, &write, 1);
        let raw = group(clean, &write, 2);
        let Some((decl, raw_decl)) = locals
            .iter()
            .find(|d| d.name(&part) == coord)
            .zip(locals.iter().find(|d| d.name(&part) == raw))
        else {
            continue;
        };
        let (write_at, _) = span(&write, 1);
        let Some(arm) = arm_at(&scopes, write_at) else {
            continue;
        };
        if decl.type_(&part) != cs("s16")
            || raw_decl.type_(&part) != cs("u16")
            || declarators(part.body(), raw) != [raw_decl.name_span.0 - part.opening - 1]
            || complex_declarator(part.body(), raw)
            || raw_decl.end >= write_at
            || raw_decl.start >= arm.0
            || depth_at(clean, part.opening + 1, raw_decl.start) != 0
            || enclosing_block(clean, decl.start as isize, part.opening as isize)
                != Some(arm.0 as isize)
            || macro_mentions(coord)
            || macro_mentions(raw)
        {
            continue;
        }
        let spelling_coord = spelling(coord);
        let call = re_m(&format!(
            r"^[ \t]*({IDENT})\(({IDENT}), ({spelling_coord}), {IDENT}, {IDENT}, {IDENT}, {IDENT}, {IDENT}, \(s16\) {IDENT}\);"
        ));
        let calls = finditer(&call, clean, write_at, arm.1);
        let [call] = calls.as_slice() else {
            continue;
        };
        let helper = group(clean, call, 1);
        let cursor = spelling(group(clean, call, 2));
        let coord_read = span(call, 3);
        let signature = re_m(&format!(
            r"^[ \t]*static __inline__ void {}\({IDENT} \*{IDENT}, s16 {IDENT}, s16 {IDENT}, u16 {IDENT}, u16 {IDENT}, u16 {IDENT}, u8 {IDENT}, s16 {IDENT}\) \{{",
            spelling(helper)
        ));
        if signature.find_all(&context).len() != 1
            || [helper, group(clean, call, 2)]
                .into_iter()
                .any(macro_mentions)
            || re(&format!(r"\b{spelling_coord}\b"))
                .find_all(part.body())
                .len()
                != 3
        {
            continue;
        }
        let Some(coord_region) = initialized_region(clean, arm, write_at, coord_read.0) else {
            continue;
        };
        let Some(switch_end) = super::pattern_repairs::close(clean, arm.2, '{', '}') else {
            continue;
        };
        if !switches(clean, part.opening, part.end).contains(&(arm.2, switch_end)) {
            continue;
        }
        let Some(ranges) = arms(clean, arm.2, switch_end) else {
            continue;
        };
        for shade_write in finditer(&green_write, clean, decl.end, write_at) {
            let green = group(clean, &shade_write, 1);
            let Some(carrier) = locals.iter().find(|d| d.name(&part) == green) else {
                continue;
            };
            if carrier.type_(&part) != cs("u16")
                || carrier.start >= arm.2
                || depth_at(clean, part.opening + 1, carrier.start) != 0
                || macro_mentions(green)
            {
                continue;
            }
            let green_name = spelling(green);
            let shade_pack = re_m(&format!(
                r"^[ \t]*{cursor}->rg = \(s16\) \({IDENT} \+ ({green_name})\);"
            ));
            let packs = finditer(&shade_pack, clean, write_at, coord_read.0);
            let [pack] = packs.as_slice() else {
                continue;
            };
            let green_write = span(&shade_write, 1);
            let green_read = span(pack, 1);
            let token = re(&format!(r"\b{green_name}\b"));
            // The preceding vertex publishes its payload and advances
            // this cursor once before the inlined fourth-vertex call.
            let advance = re_m(&format!(r"^[ \t]*{cursor}\+\+;"));
            if finditer(&advance, clean, green_read.1, coord_read.0).len() != 1
                || clean[decl.type_span.0..decl.name_span.1]
                    != source[decl.type_span.0..decl.name_span.1]
            {
                continue;
            }
            let declaration_like = re(&format!(
                r"\b{IDENT}(?:[ \t]+|\s*\*+\s*)(?:\([ \t*]*)*{green_name}\b[ \t]*(?=[,;=)\[])"
            ));
            let Some(green_region) = initialized_region(clean, arm, green_write.0, green_read.0)
            else {
                continue;
            };
            if finditer(&token, clean, arm.0, arm.1)
                .iter()
                .map(|hit| span(hit, 0))
                .ne([green_write, green_read])
                || !jumps_stay_in_arm(
                    clean,
                    part.opening,
                    part.end,
                    &scopes,
                    &BTreeSet::new(),
                    arm,
                    &[coord_region, green_region],
                )
                || !independent_arms(
                    &part,
                    &ranges,
                    green,
                    carrier.name_span.0,
                    &token,
                    &declaration_like,
                )
            {
                continue;
            }
            let local = cs(&fresh(source, &context, "nativeThirdGreen"));
            let mut declaration = cs("u16 ");
            declaration.extend_from_slice(&local);
            let edits = [
                (decl.type_span.0, decl.name_span.1, declaration),
                (green_write.0, green_write.1, local.clone()),
                (green_read.0, green_read.1, local),
                (span(&write, 1).0, span(&write, 1).1, green.to_vec()),
                (coord_read.0, coord_read.1, green.to_vec()),
            ];
            proposals.push((cs(FAMILY), edit(source, &edits)));
            if proposals.len() == 6 {
                return proposals;
            }
        }
    }
    proposals
}

pub fn dispatch(method: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    let [source, name, header] = args else {
        return None;
    };
    if method != "reuse_native_green_for_fourth_s.variants" {
        return None;
    }
    Some(list(
        &variants(&text(source), &text(name), &text(header)),
        |(family, source)| tuple(&[s(family), s(source)]),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEADER: &str = "typedef short s16;\ntypedef unsigned short u16;\n";
    const SOURCE: &str = r#"static __inline__ void tail(Vertex *out, s16 s, s16 t, u16 r, u16 g, u16 b, u8 a, s16 z) {
    out->s = s;
    out->t = t;
}
void draw(int mode) {
u16 green;
u16 raw;
switch (mode) {
case 0:
{
s16 fourthS;
if (visible) {
green = (u16) ((u32) (shade & 0x7E0) >> 3);
raw = texture;
fourthS = (raw >> 8) * 0x10;
fourthT = (raw & 0xFF) * 0x10;
out->rg = (s16) (packed + green);
out++;
tail(out, fourthS, fourthT, r, g, b, a, (s16) z);
out++;
}
}
break;
case 1:
{
green = 0;
observe(green);
}
break;
}
}
"#;

    #[test]
    fn moves_green_into_the_replaced_coordinate_declaration() {
        let expected = SOURCE
            .replace("s16 fourthS;", "u16 nativeThirdGreen;")
            .replace("green = (u16)", "nativeThirdGreen = (u16)")
            .replace("packed + green", "packed + nativeThirdGreen")
            .replace("fourthS =", "green =")
            .replace("out, fourthS,", "out, green,");
        assert_eq!(
            variants(&cs(SOURCE), &cs("draw"), &cs(HEADER)),
            [(cs(FAMILY), cs(&expected))]
        );
    }

    #[test]
    fn requires_bounded_coordinates_and_independent_arms() {
        for source in [
            SOURCE.replace("u16 raw;", "s16 raw;"),
            SOURCE.replace("green = 0;", "observe(green);\ngreen = 0;"),
            SOURCE.replace("out->rg =", "observe(&green);\nout->rg ="),
            SOURCE.replace("case 0:", "case 0:\nlabel:"),
            SOURCE.replace("fourthS = (raw", "if (flag) fourthS = (raw"),
            SOURCE.replace("out++;\ntail", "tail"),
        ] {
            assert!(variants(&cs(&source), &cs("draw"), &cs(HEADER)).is_empty());
        }
    }
}
