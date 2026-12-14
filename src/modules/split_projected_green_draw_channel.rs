//! Separate raw RGB565 green or blue from the scaled shade sent to a draw pass.

use super::c_scan::enclosing_block;
use super::integer_abi::scalar;
use super::integer_repair_support::{address_taken, edit, view, IDENT};
use super::loaded_byte_repairs::{complex_declarator, declarators};
use super::pattern_repairs::{close, contains, finditer, group, re, re_m, span, Edit};
use super::reuse_disjoint_color_scalar::{
    arm_at, initialized_region, jumps_stay_in_arm, switch_arms, Scope,
};
use super::reuse_native_triangle_red_halfword::unbraced_arms;
use super::{cs, RustRepairMeta};
use std::collections::{BTreeMap, BTreeSet};

const FAMILY: &str = "split_projected_green_draw_channel";
type Text = Vec<char>;
type Span = (usize, usize);

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 135,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

struct Split {
    arm: Scope,
    declaration: usize,
    after_decode: usize,
    indent: String,
    newline: String,
    draw_refs: [Span; 3],
}

fn spelling(text: &[char]) -> String {
    text.iter().collect()
}

fn block(text: &[char], at: usize, floor: usize) -> Option<usize> {
    enclosing_block(text, at as isize, floor as isize).and_then(|at| usize::try_from(at).ok())
}

fn declaration_point(source: &[char], arm: Scope) -> Option<usize> {
    let open = arm.0 + 1;
    let line = re(r"^[ \t]*\r?\n").search(&source[open..arm.1], 0)?;
    Some(open + span(&line, 0).1)
}

fn split_site(clean: &[char], arm: Scope, shade: &str, uses: &[Span], blue: bool) -> Option<Split> {
    let [first, multiply, scaled, capped, packed, next_decode, next_draw] = uses else {
        return None;
    };
    let extract = if blue {
        format!(r"\({IDENT} & 0x1F\) \* 8")
    } else {
        format!(r"\(u16\) \(\(u32\) \({IDENT} & 0x7E0\) >> 3\)")
    };
    let decode = re_m(&format!(r"^([ \t]*)({shade}) = {extract};[ \t]*(\r?\n)"));
    let raw = finditer(&decode, clean, arm.0, arm.1)
        .into_iter()
        .find(|hit| span(hit, 2) == *first)?;

    let scale = re_m(&format!(
        concat!(
            r"^[ \t]*({id}) = \(s32\) \(\(s16\) ({shade}) \* ({id})\) / 4096;\r?\n",
            r"[ \t]*({shade}) = \(u16\) \1;\r?\n",
            r"[ \t]*if \(\(s16\) \1 >= 0x100\) \{{\r?\n",
            r"[ \t]*({shade}) = 0xFF;\r?\n[ \t]*\}}"
        ),
        id = IDENT,
        shade = shade,
    ));
    let clamp = finditer(&scale, clean, span(&raw, 0).1, arm.1)
        .into_iter()
        .find(|hit| {
            span(hit, 2) == *multiply && span(hit, 4) == *scaled && span(hit, 5) == *capped
        })?;
    let factor = spelling(group(clean, &clamp, 3));
    let scale_block = block(clean, span(&clamp, 0).0, arm.0)?;
    let guard = re_m(&format!(
        r"^[ \t]*if \({factor} != 0x1000\) (\{{)[ \t]*\r?$"
    ));
    let guard = finditer(&guard, clean, span(&raw, 0).1, multiply.0)
        .into_iter()
        .find(|hit| span(hit, 1).0 == scale_block)?;
    let init_block = block(clean, first.0, arm.0)?;
    let guard_start = span(&guard, 0).0;
    if block(clean, guard_start, arm.0)? != init_block
        || initialized_region(clean, arm, guard_start, guard_start).is_none()
        || close(clean, scale_block, '{', '}')? > packed.0
    {
        return None;
    }

    let blue_pack = re_m(&format!(
        r"^[ \t]*{IDENT}->ba = \(s16\) \({IDENT}(?:\.value)? \+ \(\(s32\) \(({shade}) << 0x10\) >> 8\)\);[ \t]*\r?$"
    ));
    let green_pack = re_m(&format!(
        concat!(
            r"^[ \t]*s32 ({id}) = \(\(s32\) \(\(u32\){id} << 0x10\) >> 8\);\r?\n",
            r"[ \t]*{id}->rg = \(s16\) \(({shade}) \+ \1\);[ \t]*\r?$"
        ),
        id = IDENT,
        shade = shade,
    ));
    let (pack, capture) = if blue {
        (&blue_pack, 1)
    } else {
        (&green_pack, 2)
    };
    if !finditer(pack, clean, capped.1, arm.1)
        .iter()
        .any(|hit| span(hit, capture) == *packed)
    {
        return None;
    }

    // The overlay decodes its own value into the original local before packing it.
    if !finditer(&decode, clean, packed.1, arm.1)
        .iter()
        .any(|hit| span(hit, 2) == *next_decode)
    {
        return None;
    }
    let green_overlay_pack = re_m(&format!(
        r"^[ \t]*{IDENT}->rg = \(s16\) \(({shade}) \+ [^;\r\n]+\);[ \t]*\r?$"
    ));
    let overlay_pack = if blue {
        &blue_pack
    } else {
        &green_overlay_pack
    };
    if !finditer(overlay_pack, clean, next_decode.1, arm.1)
        .iter()
        .any(|hit| span(hit, 1) == *next_draw)
    {
        return None;
    }

    Some(Split {
        arm,
        declaration: declaration_point(clean, arm)?,
        after_decode: span(&raw, 0).1,
        indent: spelling(group(clean, &raw, 1)),
        newline: spelling(group(clean, &raw, 3)),
        draw_refs: [*scaled, *capped, *packed],
    })
}

fn assignment_positions(clean: &[char], shade: &str, start: usize, stop: usize) -> BTreeSet<usize> {
    let write = re_m(&format!(r"^[ \t]*({shade}) = ([^=;{{}}\r\n]+);[ \t]*\r?$"));
    let token = re(&format!(r"\b{shade}\b"));
    finditer(&write, clean, start, stop)
        .iter()
        .filter(|hit| token.search(group(clean, hit, 2), 0).is_none())
        .map(|hit| span(hit, 1).0)
        .collect()
}

// At the end of a split pass the old scalar still contains the raw value.
// Any subsequent use of that scalar must enter a fresh initialized region.
fn live_ranges(
    clean: &[char],
    by_arm: &BTreeMap<Scope, Vec<Span>>,
    splits: &[&Split],
    writes: &BTreeSet<usize>,
) -> Option<Vec<Span>> {
    let mut ranges = Vec::new();
    for (&arm, uses) in by_arm {
        let mut current = None;
        let changed = splits.iter().find(|split| split.arm == arm);
        for &(at, _) in uses {
            if changed.is_some_and(|split| split.draw_refs[2].0 == at) {
                current = None;
                continue;
            }
            if current.is_some_and(|end| at < end) {
                continue;
            }
            if !writes.contains(&at) {
                return None;
            }
            let region = initialized_region(clean, arm, at, at)?;
            current = Some(region.1);
            ranges.push(region);
        }
    }
    Some(ranges)
}

// A backward jump into the split would reread the raw value where the old
// source could reread the result of an earlier scaling pass.
fn phases_run_forward(clean: &[char], start: usize, stop: usize, splits: &[&Split]) -> bool {
    let label = re(&format!(r"(?:^|[;{{}}\n])[ \t]*({IDENT})[ \t]*:(?!:)"));
    let jump = re(&format!(r"\bgoto\s+({IDENT})\s*;"));
    let labels: BTreeMap<_, _> = finditer(&label, clean, start, stop)
        .into_iter()
        .map(|hit| (group(clean, &hit, 1).to_vec(), span(&hit, 1).0))
        .collect();
    finditer(&jump, clean, start, stop).into_iter().all(|hit| {
        let Some(&to) = labels.get(group(clean, &hit, 1)) else {
            return false;
        };
        let from = span(&hit, 0).0;
        from <= to
            || !splits
                .iter()
                .any(|site| site.after_decode <= to && to < site.draw_refs[2].1)
    })
}

fn macro_calls(context: &[char], source: &[char], start: usize, stop: usize) -> Vec<Span> {
    let defines = re_m(&format!(r"^[ \t]*#[ \t]*define[ \t]+({IDENT})\b"));
    let mut calls = Vec::new();
    for definition in finditer(&defines, context, 0, context.len()) {
        let name = spelling(group(context, &definition, 1));
        let invocation = re(&format!(r"\b{name}\s*(\()"));
        for hit in finditer(&invocation, source, start, stop) {
            let open = span(&hit, 1).0;
            if let Some(end) = close(source, open, '(', ')') {
                calls.push((open, end));
            }
        }
    }
    calls
}

fn types_match(context: &[char]) -> bool {
    [
        ("u16", (16, false)),
        ("s16", (16, true)),
        ("s32", (32, true)),
        ("u32", (32, false)),
    ]
    .into_iter()
    .all(|(name, expected)| {
        let typedef = re(&format!(r"\btypedef\b[^;{{}}]*\b{name}\s*;"));
        let macro_type = re_m(&format!(r"^[ \t]*#[ \t]*(?:define|undef)[ \t]+{name}\b"));
        macro_type.search(context, 0).is_none()
            && (typedef.search(context, 0).is_none()
                || scalar(&cs(name), context, Some(&cs("mips")), &[]) == Some(expected))
    })
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    if !(contains(source, "& 0x7E0") || contains(source, "& 0x1F")) || !contains(source, "/ 4096") {
        return vec![];
    }
    let Some(function) = view(source, name) else {
        return vec![];
    };
    let clean = &function.clean;
    let (start, stop) = (function.opening, function.end);
    let body = function.body();
    let context = [header, &['\n'], &clean[..start]].concat();
    if contains(&context, "##")
        || !types_match(&context)
        || re_m(r"^[ \t]*#").search(body, 0).is_some()
    {
        return vec![];
    }
    let Some(braced) = switch_arms(clean, start, stop) else {
        return vec![];
    };
    let mut arms = braced.clone();
    arms.extend(unbraced_arms(clean, start, stop));
    let declaration = re_m(&format!(r"^[ \t]*u16 ({IDENT});[ \t]*\r?$"));
    let mut children = Vec::new();
    let calls = macro_calls(&context, clean, start, stop);

    for decl in finditer(&declaration, clean, start, stop) {
        let id = group(clean, &decl, 1);
        let declared = span(&decl, 1);
        if block(clean, declared.0, start) != Some(start)
            || address_taken(body, id)
            || complex_declarator(body, id)
            || declarators(body, id).len() != 1
        {
            continue;
        }
        let shade = spelling(id);
        let draw = format!("{shade}DrawShade");
        let draw_token = re(&format!(r"\b{draw}\b"));
        let macro_uses_shade = re_m(&format!(
            r"^[ \t]*#[ \t]*(?:define|undef)\b(?:[^\r\n\\]|\\[^\r\n]|\\\r?\n)*\b{shade}\b"
        ));
        let parenthesized_address = re(&format!(r"(?&)\s*(?:\(\s*)+{shade}\b"));
        if macro_uses_shade.search(&context, 0).is_some()
            || parenthesized_address.search(body, 0).is_some()
            || draw_token.search(clean, 0).is_some()
            || draw_token.search(&context, 0).is_some()
        {
            continue;
        }
        let token = re(&format!(r"\b{shade}\b"));
        let mut by_arm = BTreeMap::<Scope, Vec<Span>>::new();
        let mut in_switch = true;
        for hit in finditer(&token, clean, start, stop) {
            let used = span(&hit, 0);
            if used == declared {
                continue;
            }
            if calls.iter().any(|&(a, b)| a < used.0 && used.0 < b) {
                in_switch = false;
                break;
            }
            let Some(arm) = arm_at(&arms, used.0) else {
                in_switch = false;
                break;
            };
            by_arm.entry(arm).or_default().push(used);
        }
        if !in_switch {
            continue;
        }
        let mut candidates = BTreeMap::<usize, Vec<Split>>::new();
        for (&arm, uses) in &by_arm {
            if braced.contains(&arm) {
                if let Some(site) = split_site(clean, arm, &shade, uses, false)
                    .or_else(|| split_site(clean, arm, &shade, uses, true))
                {
                    candidates.entry(arm.2).or_default().push(site);
                }
            }
        }

        let writes = assignment_positions(clean, &shade, start, stop);
        let involved: BTreeSet<_> = by_arm.keys().copied().collect();
        for sites in candidates.values() {
            if sites.len() > 8 {
                continue;
            }
            let mut batches = vec![sites.iter().collect::<Vec<_>>()];
            if sites.len() > 1 {
                batches.extend(sites.iter().map(|site| vec![site]));
            }
            for batch in batches {
                let Some(ranges) = live_ranges(clean, &by_arm, &batch, &writes) else {
                    continue;
                };
                if !phases_run_forward(clean, start, stop, &batch)
                    || !jumps_stay_in_arm(
                        clean,
                        start,
                        stop,
                        &arms,
                        &involved,
                        batch[0].arm,
                        &ranges,
                    )
                {
                    continue;
                }
                let mut edits: Vec<Edit> = Vec::new();
                for split in batch {
                    let Split {
                        declaration,
                        after_decode,
                        indent,
                        newline,
                        draw_refs,
                        ..
                    } = split;
                    edits.push((
                        *declaration,
                        *declaration,
                        cs(&format!("u16 {draw};{newline}")),
                    ));
                    edits.push((
                        *after_decode,
                        *after_decode,
                        cs(&format!("{indent}{draw} = {shade};{newline}")),
                    ));
                    edits.extend(draw_refs.iter().map(|&(a, b)| (a, b, cs(&draw))));
                }
                children.push((cs(FAMILY), edit(source, &edits)));
            }
        }
    }
    children
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    if name != "split_projected_green_draw_channel.variants" {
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

    const HEADER: &str =
        "typedef unsigned short u16; typedef short s16; typedef int s32; typedef unsigned int u32;";
    const ARM: &str = concat!(
        "{\n",
        "green = (u16) ((u32) (color & 0x7E0) >> 3);\n",
        "if (scale != 0x1000) {\n",
        "q = (s32) ((s16) green * scale) / 4096;\n",
        "green = (u16) q;\n",
        "if ((s16) q >= 0x100) {\n",
        "green = 0xFF;\n}\n}\n",
        "{\ns32 high = ((s32) ((u32)red << 0x10) >> 8);\n",
        "output->rg = (s16) (green + high);\n}\n",
        "overlay = loadColor();\n",
        "green = (u16) ((u32) (overlay & 0x7E0) >> 3);\n",
        "output->rg = (s16) (green + secondHigh);\n",
        "}\nbreak;\n",
    );

    fn source(arm: &str) -> String {
        format!(
            "void fn(void) {{\nu16 green;\nswitch (tag) {{\ncase 0:\n{arm}case 1:\n{ARM}case 2:\n{ARM}}}\n}}"
        )
    }

    fn children(code: &str) -> Vec<String> {
        variants(&cs(code), &cs("fn"), &cs(HEADER))
            .into_iter()
            .map(|(_, child)| spelling(&child))
            .collect()
    }

    #[test]
    fn splits_each_pass_together_and_keeps_the_overlay_write() {
        let out = children(&source(ARM));
        assert_eq!(out.len(), 4);
        let combined = &out[0];
        assert_eq!(combined.matches("u16 greenDrawShade;").count(), 3);
        assert_eq!(combined.matches("greenDrawShade = green;").count(), 3);
        assert_eq!(combined.matches("greenDrawShade = (u16) q;").count(), 3);
        assert_eq!(combined.matches("greenDrawShade = 0xFF;").count(), 3);
        assert_eq!(combined.matches("(s16) green * scale").count(), 3);
        assert_eq!(combined.matches("greenDrawShade + high").count(), 3);
        assert_eq!(combined.matches("green + secondHigh").count(), 3);
    }

    #[test]
    fn splits_blue_before_a_separately_decoded_overlay() {
        let blue = ARM
            .replace("(u16) ((u32) (color & 0x7E0) >> 3)", "(color & 0x1F) * 8")
            .replace("(u16) ((u32) (overlay & 0x7E0) >> 3)", "(overlay & 0x1F) * 8")
            .replace(
                "{\ns32 high = ((s32) ((u32)red << 0x10) >> 8);\noutput->rg = (s16) (green + high);\n}\n",
                "output->ba = (s16) (alpha.value + ((s32) (green << 0x10) >> 8));\n",
            )
            .replace(
                "output->rg = (s16) (green + secondHigh);",
                "output->ba = (s16) (alpha.value + ((s32) (green << 0x10) >> 8));",
            );
        let out = children(&source(ARM).replace(ARM, &blue));
        assert_eq!(out.len(), 4);
        assert_eq!(out[0].matches("greenDrawShade << 0x10").count(), 3);
        assert_eq!(out[0].matches("(green << 0x10)").count(), 3);
        assert_eq!(out[0].matches("(s16) green * scale").count(), 3);
    }

    #[test]
    fn leaves_an_arm_without_a_second_draw_unchanged() {
        let single_draw = ARM
            .replace("green = (u16) ((u32) (overlay & 0x7E0) >> 3);\n", "")
            .replace("output->rg = (s16) (green + secondHigh);\n", "");
        let code = source(ARM).replace(ARM, &single_draw);
        assert!(children(&code).is_empty());
    }

    #[test]
    fn rejects_an_uninitialized_read_after_the_split_output() {
        let invalid = ARM.replace(
            "green = (u16) ((u32) (overlay",
            "observe(green);\ngreen = (u16) ((u32) (overlay",
        );
        assert!(children(&source(&invalid)).iter().all(|child| {
            child
                .split("case 1:")
                .next()
                .is_some_and(|head| !head.contains("greenDrawShade"))
        }));
    }

    #[test]
    fn rejects_a_jump_that_skips_the_raw_initialization() {
        let invalid = ARM
            .replace("{\ngreen =", "{\ngoto publish;\ngreen =")
            .replace("{\ns32 high", "publish:\n{\ns32 high");
        assert!(children(&source(&invalid)).is_empty());
    }

    #[test]
    fn rejects_a_back_edge_to_the_scaling_phase() {
        let invalid = ARM
            .replace("if (scale", "scale_again:\nstep();\nif (scale")
            .replace(
                "green = (u16) ((u32) (overlay",
                "goto scale_again;\ngreen = (u16) ((u32) (overlay",
            );
        assert!(children(&source(&invalid)).iter().all(|child| {
            child
                .split("case 1:")
                .next()
                .is_some_and(|head| !head.contains("greenDrawShade"))
        }));
    }

    #[test]
    fn rejects_a_macro_call_that_can_expose_the_shared_address() {
        let invalid = source(ARM).replace(
            "output->rg = (s16) (green + secondHigh);",
            "SAVE(green);\noutput->rg = (s16) (green + secondHigh);",
        );
        let header = format!("{HEADER}\n#define SAVE(value) keep(&(value))\n");
        assert!(variants(&cs(&invalid), &cs("fn"), &cs(&header)).is_empty());
    }

    #[test]
    fn rejects_address_escape_and_incompatible_types() {
        let escaped = ARM.replace("if (scale", "escape(&green);\nif (scale");
        assert!(children(&source(&escaped)).is_empty());
        assert!(variants(
            &cs(&source(ARM)),
            &cs("fn"),
            &cs("typedef volatile unsigned short u16;")
        )
        .is_empty());
    }
}
