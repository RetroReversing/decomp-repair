//! Share the bounded third texture T coordinate across disjoint draw arms.
use super::c_scan::enclosing_block;
use super::integer_abi::scalar;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{contains, finditer, group, re, re_m, span, Edit};
use super::reuse_disjoint_color_scalar::{
    arm_at, initialized_region, jumps_stay_in_arm, switch_arms, Scope,
};
use super::{cs, RustRepairMeta};
use std::collections::BTreeSet;

const FAMILY: &str = "reuse_projected_third_texture_t";
const NATIVE_BLUE: &str = "reuse_projected_tail_for_native_blue";
const FIELD: &str =
    "#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))";
type Span = (usize, usize);
type Text = Vec<char>;
type Match = Vec<Option<usize>>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY, NATIVE_BLUE],
    needs: &["source", "name", "header"],
    order: 134,
    lanes: &["local", "beam"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

struct Lane {
    declaration: Match,
    arm: Scope,
    references: Vec<Span>,
    regions: Vec<Span>,
}

fn declared_in(clean: &[char], declaration: &Match, block: usize) -> bool {
    enclosing_block(clean, span(declaration, 3).0 as isize, block as isize) == Some(block as isize)
}

fn spelling(text: &[char]) -> String {
    text.iter().collect()
}

// Validate every mention of this object's name in one arm. A use is either a bounded
// definition or a halfword vertex store dominated by that definition.
fn lane(clean: &[char], declaration: &Match, arm: Scope, projected: bool) -> Option<Lane> {
    let name = spelling(group(clean, declaration, 3));
    let token = re(&format!(r"\b{name}\b"));
    let assign = if projected {
        format!(r"^[ \t]*({name}) = M2C_FIELD\({IDENT}, u8 \*, 5\) \* (?:0x10|16);\r?$")
    } else {
        format!(r"^[ \t]*({name}) = \(\({IDENT} & 0xFF\) \* 0x10\);\r?$")
    };
    let store = format!(
        r"^[ \t]*(?:{IDENT}->t|\*\(s16 \*\)\(\(u8 \*\){IDENT} \+ 10\)) = (?:\(s16\)[ \t]*)?({name});\r?$"
    );
    let writes: Vec<_> = finditer(&re_m(&assign), clean, arm.0, arm.1)
        .iter()
        .map(|hit| span(hit, 1))
        .collect();
    let reads: Vec<_> = finditer(&re_m(&store), clean, arm.0, arm.1)
        .iter()
        .map(|hit| span(hit, 1))
        .collect();
    let declaration_name = span(declaration, 3);
    let references: Vec<_> = finditer(&token, clean, arm.0, arm.1)
        .iter()
        .map(|hit| span(hit, 0))
        .filter(|&reference| reference != declaration_name)
        .collect();
    if writes.is_empty() || writes.len() != reads.len() || writes.len() * 2 != references.len() {
        return None;
    }
    let mut regions = Vec::new();
    for (pair, (&write, &read)) in references.chunks_exact(2).zip(writes.iter().zip(&reads)) {
        if pair != [write, read] {
            return None;
        }
        regions.push(initialized_region(clean, arm, write.0, read.0)?);
    }
    Some(Lane {
        declaration: declaration.clone(),
        arm,
        references,
        regions,
    })
}

fn mentions_macro(context: &[char], name: &[char]) -> bool {
    let name = spelling(name);
    re_m(&format!(
        r"^[ \t]*#[ \t]*(?:define|undef)\b(?:[^\r\n\\]|\\[^\r\n]|\\\r?\n)*\b{name}\b"
    ))
    .search(context, 0)
    .is_some()
}

fn candidate(
    source: &[char],
    clean: &[char],
    native: &Match,
    projected: &[Lane],
    local: Option<usize>,
) -> Option<Text> {
    let mut edits: Vec<Edit> = Vec::new();
    let keep = group(clean, native, 3);
    let (a, b) = span(native, 2);
    if group(clean, native, 2) != cs("s16") {
        edits.push((a, b, cs("s16")));
    }
    for (i, lane) in projected.iter().enumerate() {
        let (lo, hi) = span(&lane.declaration, 0);
        if Some(i) == local {
            let (width_lo, width_hi) = span(&lane.declaration, 2);
            let insertion = lane.arm.0 + 1;
            let opening = re(r"^\r?\n").match_at(&clean[insertion..lo], 0);
            let at = if lo == insertion {
                lo
            } else {
                insertion + span(&opening?, 0).1
            };
            if at == lo {
                edits.push((width_lo, width_hi, cs("s32")));
            } else {
                let declaration =
                    [&source[lo..width_lo], &cs("s32"), &source[width_hi..hi]].concat();
                edits.push((lo, hi, vec![]));
                edits.push((at, at, declaration));
            }
        } else {
            edits.push((lo, hi, vec![]));
            edits.extend(lane.references.iter().map(|&(a, b)| (a, b, keep.to_vec())));
        }
    }
    Some(edit(source, &edits))
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    if !contains(source, "u8 *, 5)")
        || (!contains(source, "& 0xFF") && !contains(source, "writeSecondNativePayload"))
    {
        return vec![];
    }
    let Some(function) = view(source, name) else {
        return vec![];
    };
    let clean = &function.clean;
    let (start, end) = (function.opening, function.end);
    if clean[start..end].contains(&'#') {
        return vec![];
    }
    let context = [header, &['\n'], &clean[..start]].concat();
    let arch = cs("mips");
    let types = [
        ("u8", (8, false)),
        ("s8", (8, true)),
        ("s16", (16, true)),
        ("s32", (32, true)),
    ];
    if contains(&context, "##")
        || re_m(r"^[ \t]*#[ \t]*(?:include|undef)\b")
            .search(&context, 0)
            .is_some()
        || types
            .into_iter()
            .any(|(name, layout)| scalar(&cs(name), &context, Some(&arch), &[]) != Some(layout))
    {
        return vec![];
    }
    let field_def = re_m(r"^[ \t]*#[ \t]*define[ \t]+M2C_FIELD\b[^\r\n]*");
    let field_defs = field_def.find_all(&context);
    if field_defs.len() != 1 || group(&context, &field_defs[0], 0) != cs(FIELD) {
        return vec![];
    }
    let Some(arms) = switch_arms(clean, start, end) else {
        return vec![];
    };
    let definitions = re_m(&format!(r"^([ \t]*)(s16|s32) ({IDENT});(\r?\n)"));
    let native_writes = re_m(&format!(
        r"^[ \t]*({IDENT}) = \(\({IDENT} & 0xFF\) \* 0x10\);\r?$"
    ));
    let projected_writes = re_m(&format!(
        r"^[ \t]*({IDENT}) = M2C_FIELD\({IDENT}, u8 \*, 5\) \* (?:0x10|16);\r?$"
    ));
    let carriers = |pattern| {
        finditer(pattern, clean, start, end)
            .iter()
            .map(|hit| group(clean, hit, 1))
            .collect::<BTreeSet<_>>()
    };
    let native_names = carriers(&native_writes);
    let projected_names = carriers(&projected_writes);
    let declarations: Vec<_> = finditer(&definitions, clean, start, end)
        .into_iter()
        .filter(|d| {
            let name = group(clean, d, 3);
            (native_names.contains(name) || projected_names.contains(name))
                && !mentions_macro(&context, name)
        })
        .collect();

    let mut children = Vec::new();
    for native in declarations
        .iter()
        .filter(|d| native_names.contains(group(clean, d, 3)) && declared_in(clean, d, start))
    {
        let keep = group(clean, native, 3);
        let token = re(&format!(r"\b{}\b", spelling(keep)));
        let native_arms: Vec<_> = arms
            .iter()
            .filter_map(|&a| lane(clean, native, a, false))
            .collect();
        let Some(first) = native_arms.first() else {
            continue;
        };
        if native_arms.iter().any(|lane| lane.arm.2 != first.arm.2)
            || finditer(&token, clean, start, end).len()
                != 1 + native_arms
                    .iter()
                    .map(|lane| lane.references.len())
                    .sum::<usize>()
        {
            continue;
        }
        let mut projected = Vec::new();
        for &arm in &arms {
            if arm.2 != first.arm.2 || !finditer(&token, clean, arm.0, arm.1).is_empty() {
                continue;
            }
            let mut matches = declarations.iter().filter_map(|d| {
                let name_at = span(d, 3).0;
                if name_at <= arm.0
                    || name_at >= arm.1
                    || !projected_names.contains(group(clean, d, 3))
                    || !declared_in(clean, d, arm.0)
                {
                    return None;
                }
                lane(clean, d, arm, true)
            });
            if let Some(found) = matches.next() {
                if matches.next().is_none() {
                    projected.push(found);
                }
            }
        }
        if projected.len() < 2 {
            continue;
        }
        let affected = native_arms
            .iter()
            .chain(&projected)
            .map(|lane| lane.arm)
            .collect();
        let regions: Vec<_> = native_arms
            .iter()
            .chain(&projected)
            .flat_map(|lane| lane.regions.iter().copied())
            .collect();
        if !jumps_stay_in_arm(clean, start, end, &arms, &affected, first.arm, &regions) {
            continue;
        }
        for (i, lane) in projected.iter().enumerate() {
            if lane.references.len() > 2 {
                if let Some(child) = candidate(source, clean, native, &projected, Some(i)) {
                    children.push((cs(FAMILY), child));
                }
            }
            if children.len() == 7 {
                break;
            }
        }
        if let Some(child) = candidate(source, clean, native, &projected, None) {
            children.push((cs(FAMILY), child));
        }
        if children.len() >= 8 {
            break;
        }
    }
    children.extend(native_blue_reuse(source, &function, &context, &arms, &declarations));
    children
}

fn native_blue_reuse(
    source: &[char],
    function: &super::integer_repair_support::View,
    context: &[char],
    arms: &[Scope],
    declarations: &[Match],
) -> Vec<(Text, Text)> {
    use super::integer_repair_support::address_taken;
    use super::loaded_byte_repairs::declarators;
    use super::narrow_projected_base_shade::{arm_flow, confines_live_range, independent_arms};
    use super::write_halfword_color_pair_through_pointers::NATIVE_PAYLOAD_HELPER;

    let clean = &function.clean;
    let (start, end) = (function.opening, function.end);
    let helper = cs("writeSecondNativePayload");
    if !contains(context, NATIVE_PAYLOAD_HELPER)
        || mentions_macro(context, &helper)
        || !declarators(function.body(), &helper).is_empty()
        || re(r"\b(?:typedef|setjmp|longjmp)\b").search(function.body(), 0).is_some()
        || re_m(r"^[ \t]*#[ \t]*define\b(?:[^\r\n\\]|\\[^\r\n]|\\\r?\n)*\b(?:goto|case|default|switch|break|continue|setjmp|longjmp|asm|__asm__?)\b")
            .search(context, 0).is_some()
        || scalar(&cs("u16"), context, Some(&cs("mips")), &[]) != Some((16, false))
    {
        return vec![];
    }

    let macro_names = re_m(&format!(
        r"^[ \t]*#[ \t]*define[ \t]+({IDENT})\b"
    ));
    let mut macro_arguments = Vec::new();
    for definition in finditer(&macro_names, context, 0, context.len()) {
        let name = spelling(group(context, &definition, 1));
        let call = re(&format!(r"\b{name}[ \t]*\("));
        for hit in finditer(&call, clean, start, end) {
            let open = span(&hit, 0).1 - 1;
            let Some(close) = super::pattern_repairs::close(clean, open, '(', ')') else {
                return vec![];
            };
            macro_arguments.push(&clean[open + 1..close]);
        }
    }

    let payload = re_m(&format!(
        r"^[ \t]*writeSecondNativePayload\(&({id})->ba, &\1->rg, ({id}), {id}\.{id}, (?:\(u16\) )?{id}, {id}\);\r?$",
        id = IDENT,
    ));
    let mut children = Vec::new();
    for donor in declarations {
        let keep = group(clean, donor, 3);
        let relative_name = span(donor, 3).0;
        let Some(projected_arm) = arm_at(arms, relative_name) else { continue };
        if group(clean, donor, 2) != cs("s16")
            || !declared_in(clean, donor, projected_arm.0)
            || address_taken(function.body(), keep)
            || declarators(function.body(), keep) != [relative_name - start - 1]
        {
            continue;
        }
        let name = spelling(keep);
        let token = re(&format!(r"\b{name}\b"));
        if macro_arguments.iter().any(|args| token.search(args, 0).is_some())
            || finditer(&token, clean, start, end).iter()
                .any(|hit| arm_at(arms, span(hit, 0).0) != Some(projected_arm))
        {
            continue;
        }
        let copy = re_m(&format!(r"^[ \t]*{name} = \(s16\)[ \t]*({IDENT});\r?$"));
        let capture = re_m(&format!(r"^[ \t]*{name} = M2C_FIELD\({IDENT}, u8 \*, 5\) \* 0x10;\r?$"));
        let publish = re_m(&format!(r"^[ \t]*{IDENT}->t = {name};\r?$"));
        let copies = finditer(&copy, clean, projected_arm.0, projected_arm.1);
        let Some(initial) = copies.first() else { continue };
        if finditer(&capture, clean, span(initial, 0).1, projected_arm.1).len() != 1
            || finditer(&publish, clean, span(initial, 0).1, projected_arm.1).len() != 1
        {
            continue;
        }
        let anchor_name = spelling(group(clean, initial, 1));
        let anchor = re_m(&format!(r"^[ \t]*u16 {anchor_name};\r?\n"));
        let anchors = finditer(&anchor, clean, start, end);
        let [anchor] = anchors.as_slice() else { continue };
        let (anchor_begin, insertion) = span(anchor, 0);
        if enclosing_block(clean, anchor_begin as isize, start as isize) != Some(start as isize) {
            continue;
        }

        // Analyze the arm with the local declaration removed: the existing
        // writes must initialize the shared storage on every path to a read.
        let (declaration_begin, declaration_end) = span(donor, 0);
        let mut body = clean[projected_arm.0..projected_arm.1].to_vec();
        body[declaration_begin - projected_arm.0..declaration_end - projected_arm.0].fill(' ');
        if arm_flow(&body, keep).is_none() {
            continue;
        }
        let Some(ranges) = super::pattern_repairs::close(clean, projected_arm.2, '{', '}')
            .and_then(|stop| super::paired_case_shade_lifetimes::arms(clean, projected_arm.2, stop))
        else {
            continue;
        };
        for call in finditer(&payload, clean, start, end) {
            let read = span(&call, 2);
            let role = group(clean, &call, 2);
            let Some(native_arm) = arm_at(arms, read.0) else { continue };
            if native_arm == projected_arm || native_arm.2 != projected_arm.2 || role == keep
                || mentions_macro(context, role) || address_taken(function.body(), role)
            {
                continue;
            }
            let name = spelling(role);
            let native_decl = re_m(&format!(r"^[ \t]*(?:s16|u16) ({name});\r?$"));
            let native_decls = finditer(&native_decl, clean, start, end);
            let [native_decl] = native_decls.as_slice() else { continue };
            let native_at = span(native_decl, 1).0;
            if enclosing_block(clean, native_at as isize, start as isize) != Some(start as isize)
                || declarators(function.body(), role) != [native_at - start - 1]
            {
                continue;
            }
            let token = re(&format!(r"\b{name}\b"));
            let declarations = re(&format!(
                r"\b{IDENT}(?:[ \t]+|\s*\*+\s*)(?:\([ \t*]*)*{name}\b[ \t]*(?=[,;=)\[])"
            ));
            if !independent_arms(function, &ranges, role, native_at, &token, &declarations) {
                continue;
            }
            let write = re_m(&format!(r"^[ \t]*({name}) = \({IDENT} & 0x1F\) \* 8;\r?$"));
            let captures = finditer(&write, clean, native_arm.0, read.0);
            let [capture] = captures.as_slice() else { continue };
            let write = span(capture, 1);
            let mentions = finditer(&token, clean, native_arm.0, native_arm.1);
            if !mentions.iter().map(|hit| span(hit, 0)).eq([write, read]) {
                continue;
            }
            let Some(region) = initialized_region(clean, native_arm, write.0, read.0) else { continue };
            let Some((flow, offset)) = arm_flow(&clean[native_arm.0..native_arm.1], role) else { continue };
            if !confines_live_range(&flow, role, offset + region.0 - native_arm.0, offset + region.1 - native_arm.0)
                || !jumps_stay_in_arm(clean, start, end, arms,
                    &BTreeSet::from([projected_arm, native_arm]), native_arm, &[region])
            {
                continue;
            }
            children.push((cs(NATIVE_BLUE), edit(source, &[
                (declaration_begin, declaration_end, vec![]),
                (insertion, insertion, source[declaration_begin..declaration_end].to_vec()),
                (write.0, write.1, keep.to_vec()),
                (read.0, read.1, keep.to_vec()),
            ])));
            if children.len() == 6 {
                return children;
            }
        }
    }
    children
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    if name != "reuse_projected_third_texture_t.variants" {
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

    const HEADER: &str =
        "typedef signed char s8; typedef unsigned char u8; typedef short s16; typedef int s32;";
    const BODY: &str = r#"
void draw(s32 mode, void *scratch, Vertex *out, u16 word) {
s32 thirdT;
switch (mode) {
case 1:
{
thirdT = ((word & 0xFF) * 0x10);
out->t = (s16) thirdT;
}
break;
case 2:
{
s16 shade;
s16 localT;
localT = M2C_FIELD(scratch, u8 *, 5) * 0x10;
out->t = localT;
if (mode) {
localT = M2C_FIELD(scratch, u8 *, 5) * 0x10;
*(s16 *)((u8 *)out + 10) = localT;
}
}
break;
case 3:
{
s16 localT;
localT = M2C_FIELD(scratch, u8 *, 5) * 0x10;
out->t = localT;
}
break;
}
}
"#;

    fn propose(body: &str) -> Vec<String> {
        let source = format!("{FIELD}\n{body}");
        variants(&cs(&source), &cs("draw"), &cs(HEADER))
            .into_iter()
            .map(|(_, child)| spelling(&child))
            .collect()
    }

    #[test]
    fn shares_a_projected_tail_halfword_with_native_blue() {
        let head = format!(
            "{FIELD}\n{}\n",
            super::super::write_halfword_color_pair_through_pointers::NATIVE_PAYLOAD_HELPER
        );
        let body = r#"void draw(s32 mode, void *scratch, Vertex *out, u16 word) {
s16 blue;
u16 savedBlue;
switch (mode) {
case 1:
{
blue = (word & 0x1F) * 8;
writeSecondNativePayload(&out->ba, &out->rg, blue, fade.value, red, green);
}
break;
case 2:
{
s16 projected;
savedBlue = word;
projected = (s16)savedBlue;
out->ba = (s16) (((s32) ((u16)projected << 0x10) >> 8) + fade.value);
projected = M2C_FIELD(scratch, u8 *, 5) * 0x10;
out->t = projected;
}
break;
}
}
"#;
        let header = format!("{HEADER} typedef unsigned short u16;");
        let source = format!("{head}{body}");
        let expected = source
            .replace("s16 projected;\nsavedBlue = ", "savedBlue = ")
            .replace("u16 savedBlue;\n", "u16 savedBlue;\ns16 projected;\n")
            .replace("blue = (word", "projected = (word")
            .replace("&out->rg, blue,", "&out->rg, projected,");
        assert!(variants(&cs(&source), &cs("draw"), &cs(&header))
            .contains(&(cs(NATIVE_BLUE), cs(&expected))));
        for changed in [
            source.replace("s16 blue;\n", ""),
            source.replace("break;\n}\n}\n", "break;\n}\nobserve(blue);\n}\n"),
            source.replace("blue = (word & 0x1F)", "observe(blue);\nblue = (word & 0x1F)"),
            source.replace("savedBlue = word;", "observe(projected);\nsavedBlue = word;"),
            source.replace("out->t = projected;", "observe(&projected);\nout->t = projected;"),
            format!("#define KEEP(x) (escaped = &(x))\n{}", source.replace("out->t = projected;", "KEEP(projected);\nout->t = projected;")),
        ] {
            assert!(variants(&cs(&changed), &cs("draw"), &cs(&header))
                .iter().all(|(family, _)| *family != cs(NATIVE_BLUE)));
        }
    }

    #[test]
    fn shares_a_narrow_lane_while_retaining_a_wide_overlay() {
        let children = propose(BODY);
        assert_eq!(children.len(), 2);
        assert!(children[0].contains("s16 thirdT;"));
        assert!(children[0].contains("case 2:\n{\ns32 localT;\ns16 shade;"));
        assert!(children[0].contains("case 3:\n{\nthirdT = M2C_FIELD"));
        assert!(!children[1].contains("localT"));
    }

    #[test]
    fn rejects_an_unbounded_or_escaped_carrier() {
        for body in [
            BODY.replace("word & 0xFF", "word"),
            BODY.replace(
                "out->t = (s16) thirdT;",
                "take(&thirdT); out->t = (s16) thirdT;",
            ),
            BODY.replace("out->t = localT;", "take(&localT); out->t = localT;"),
            BODY.replace("u8 *, 5", "u8 *, 6"),
            BODY.replace("case 3:\n{", "case 3:\n{\nout->t = localT;"),
            BODY.replace("case 3:\n{", "case 3:\n{\nentry:").replace(
                "out->t = (s16) thirdT;",
                "out->t = (s16) thirdT; goto entry;",
            ),
        ] {
            assert!(propose(&body).is_empty(), "{body}");
        }
    }
}
