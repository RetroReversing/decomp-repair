//! Schedule scaled texture bytes from one eight-byte UV record without moving stores or changing the scale.
use super::csource::blank;
use super::integer_repair_support::{
    address_taken, edit, integer, locals_for, macro_argument_mentions, view, View, IDENT,
};
use super::pattern_repairs::{finditer, group, re, re_m, span};
use super::{cs, RustRepairMeta};
use std::collections::{BTreeMap, BTreeSet};

type Text = Vec<char>;
const FAMILY: &str = "schedule_scaled_uv_reads";
const PAIRED_BASE: &str = "schedule_paired_base_uv_reads";
const SINGLE_BASE: &str = "schedule_single_base_uv_reads";
const BASE_TAIL: &str = "schedule_base_uv_tail_reads";
const DISPLACED_PAIRS: &str = "schedule_displaced_base_uv_pairs";
const STAGE_MIDDLE: &str = "stage_displaced_uv_middle_pair";
const FIRST_UV_HOMES: &str = "reuse_projected_quad_first_uv_homes";
const MACRO_BODY: &str = "(expr,type_ptr,offset)(*(type_ptr)((s8*)(expr)+(offset)))";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY, PAIRED_BASE, SINGLE_BASE, BASE_TAIL, DISPLACED_PAIRS, STAGE_MIDDLE, FIRST_UV_HOMES],
    needs: &["source", "name", "header"],
    order: 105,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn scope_at(blocks: &[(usize, usize)], declaration: usize) -> Option<(usize, usize)> {
    blocks
        .iter()
        .rev()
        .copied()
        .find(|&(start, end)| start < declaration && declaration < end)
}

// Renderer arms may each declare their own copy of a coordinate. Resolve the
// declaration against this block when the shared scalar list rejects its name.
fn scoped_scalar(part: &View, dest: &[char], at: usize, blocks: &[(usize, usize)]) -> bool {
    if address_taken(part.body(), dest) {
        return false;
    }
    let name: String = dest.iter().collect();
    let declaration = re_m(&format!(
        r"^[ \t]*((?:{IDENT}[ \t*]+)+){name}[ \t]*([;=,\[])"
    ));
    let declarations = finditer(&declaration, &part.clean, part.opening + 1, part.end);
    if declarations.len() < 2 {
        return false;
    }
    let mut in_scope = 0;
    for hit in declarations {
        let (start, end) = span(&hit, 0);
        let Some((a, b)) = scope_at(blocks, start) else {
            return false;
        };
        if !(a < at && at < b) {
            continue;
        }
        let ty: String = group(&part.clean, &hit, 1).iter().collect();
        if end >= at
            || group(&part.clean, &hit, 2) != cs(";")
            || !matches!(
                ty.trim(),
                "u8" | "s8" | "u16" | "s16" | "u32" | "s32" | "int"
            )
        {
            return false;
        }
        in_scope += 1;
    }
    in_scope == 1
}

pub(super) fn ordinary_global_texture(part: &View, context: &[char], base: &[char]) -> bool {
    let base: String = base.iter().collect();
    let pointer = re_m(&format!(r"^[ \t]*extern[ \t]+(?:void|u8)[ \t]*\*[ \t]*{base}[ \t]*;"));
    let other_declaration = re(&format!(
        r"\b(?:{IDENT}[ \t*]+)+(?:\([ \t]*\*[ \t]*)?{base}[ \t]*[=;[(,)]"
    ));
    let token = re(&format!(r"\b{base}\b"));
    if pointer.find_all(context).len() != 1
        || token.find_all(context).len() != 1
        || other_declaration.search(part.body(), 0).is_some()
    {
        return false;
    }

    // The verified byte reader uses the base as a value. Other macros
    // receiving it could declare a shadow or change how the base is read.
    let field = re(r"^[ \t]*#[ \t]*define[ \t]+M2C_FIELD\b");
    let mut other_macros = Vec::new();
    for line in context.split(|&c| c == '\n') {
        if field.search(line, 0).is_none() {
            other_macros.extend_from_slice(line);
            other_macros.push('\n');
        }
    }
    !macro_argument_mentions(&other_macros, part.body(), &token)
}

fn stage_middle(lines: [&[char]; 2]) -> Option<Text> {
    let first: String = lines[0].iter().collect();
    let second: String = lines[1].iter().collect();
    let (first_dest, first_rhs) = first.split_once('=')?;
    let (second_dest, second_rhs) = second.split_once('=')?;
    let (first_read, first_scale) = first_rhs.rsplit_once('*')?;
    let (second_read, second_scale) = second_rhs.rsplit_once('*')?;
    let indent = &first[..first.len() - first.trim_start_matches([' ', '\t']).len()];
    let newline = if first.ends_with("\r\n") { "\r\n" } else { "\n" };
    Some(cs(&format!(
        "{indent}{{{newline}{indent}u8 uvByte2 = {};{newline}\
         {indent}u8 uvByte3 = {};{newline}{indent}{} = uvByte3 * {}{newline}\
         {indent}{} = uvByte2 * {}{newline}{indent}}}{newline}",
        first_read.trim(),
        second_read.trim(),
        second_dest.trim(),
        second_scale.trim(),
        first_dest.trim(),
        first_scale.trim(),
    )))
}

fn first_uv_carriers(
    part: &View,
    context: &[char],
    reads: &[Vec<Option<usize>>],
) -> Vec<(Text, Text)> {
    use super::c_scan::enclosing_block;
    use super::integer_repair_support::refs;
    use super::reuse_disjoint_color_scalar::{
        arm_at, assignment_region, jumps_stay_in_arm, switch_arms, Scope,
    };

    let clean = &part.clean;
    let lo = part.opening + 1;
    let hi = part.end;
    let Some(arms) = switch_arms(clean, lo, hi) else {
        return vec![];
    };
    let locals = locals_for(part);
    let get = |name: &[char], ty: &str| {
        locals.iter().find(|decl| {
            decl.name(part) == name
                && decl.type_(part) == cs(ty)
                && enclosing_block(clean, decl.start as isize, part.opening as isize)
                    == Some(part.opening as isize)
        })
    };
    let published = re_m(&format!(
        r"^[ \t]*(?:{IDENT}->t|\*\(s16 \*\)\(\(u8 \*\){IDENT} \+ 10\)) = ({IDENT});"
    ));
    let normalized = re_m(&format!(r"^[ \t]*{IDENT}->s = {IDENT}\(({IDENT})\);"));
    struct Pair {
        arm: Scope,
        base: Text,
        s: Text,
        t: Text,
        sw: (usize, usize),
        tw: (usize, usize),
        tr: (usize, usize),
    }
    let mut pairs = Vec::new();
    for pair in reads.windows(2) {
        let (a, stop) = span(&pair[0], 0);
        let (next, b) = span(&pair[1], 0);
        let base = group(clean, &pair[0], 2);
        let s = group(clean, &pair[0], 1);
        let t = group(clean, &pair[1], 1);
        if stop != next
            || group(clean, &pair[0], 3) != cs("0")
            || group(clean, &pair[1], 3) != cs("1")
            || group(clean, &pair[1], 2) != base
            || s == t
            || !ordinary_global_texture(part, context, base)
            || get(t, "s16").is_none()
        {
            continue;
        }
        let Some(arm) = arm_at(&arms, a) else {
            continue;
        };
        let Some(read) = finditer(&published, clean, b, arm.1)
            .into_iter()
            .find(|m| group(clean, m, 1) == t)
        else {
            continue;
        };
        let tw = span(&pair[1], 1);
        let tr = span(&read, 1);
        let mentions = refs(part, get(t, "s16").unwrap());
        if mentions
            .iter()
            .filter(|&&(x, _)| tw.0 <= x && x <= tr.0)
            .count()
            != 2
            || assignment_region(clean, arm, tw.0, tr.0, true).is_none()
        {
            continue;
        }
        pairs.push(Pair {
            arm,
            base: base.to_vec(),
            s: s.to_vec(),
            t: t.to_vec(),
            sw: span(&pair[0], 1),
            tw,
            tr,
        });
    }

    // A reused scalar must have an independent initialization before every
    // read, including other arms and later overlay uses of the old carrier.
    let lifetimes = |name: &[char], ty: &str, switch: usize| {
        let decl = get(name, ty)?;
        let token: String = name.iter().collect();
        let token = re(&format!(r"\b{token}\b"));
        if token.search(context, 0).is_some()
            || macro_argument_mentions(context, part.body(), &token)
        {
            return None;
        }
        let assign = re(r"^[ \t]*=[^=;][^;]*;");
        let per_arm = refs(part, decl);
        let mut sites = BTreeSet::new();
        let mut spans = Vec::new();
        let mut active = Vec::new();
        for (a, b) in per_arm {
            let arm = arm_at(&arms, a)?;
            if arm.2 != switch {
                return None;
            }
            active.retain(|&(owner, end)| owner == arm && a < end);
            let line = clean[..a]
                .iter()
                .rposition(|&c| c == '\n')
                .map_or(0, |i| i + 1);
            // Only bare assignments can start a new initialized lifetime.
            let assignment = if clean[line..a].iter().all(|ch| matches!(ch, ' ' | '\t')) {
                assign.search(&clean[b..arm.1], 0)
            } else {
                None
            };
            if let Some(assignment) = assignment {
                let rhs_end = b + span(&assignment, 0).1;
                if token.search(&clean[b..rhs_end], 0).is_some() {
                    return None;
                }
                let span = assignment_region(clean, arm, a, rhs_end, true)?;
                active.push((arm, span.1));
                sites.insert(arm);
                spans.push(span);
            } else if active.is_empty() {
                return None;
            }
        }
        Some((sites, spans))
    };

    let mut output = Vec::new();
    let mut seen = BTreeSet::new();
    for head in &pairs {
        if !seen.insert(head.t.clone()) {
            continue;
        }
        let cohort: Vec<_> = pairs.iter().filter(|p| p.t == head.t).collect();
        if cohort.len() != 3
            || cohort
                .iter()
                .any(|p| p.arm.2 != head.arm.2 || p.base != head.base)
            || refs(part, get(&head.t, "s16").unwrap()).len() != 2 * cohort.len()
        {
            continue;
        }
        let selected: BTreeSet<_> = cohort.iter().map(|p| p.arm).collect();
        if selected.len() != cohort.len() {
            continue;
        }
        let Some((_, old_regions)) = lifetimes(&head.t, "s16", head.arm.2) else {
            continue;
        };
        let mut s_options = Vec::new();
        for p in &cohort {
            if get(&p.s, "u32").is_none() {
                continue;
            }
            let Some(r) = finditer(
                &normalized,
                clean,
                p.arm.0.max(p.tr.0.saturating_sub(160)),
                p.tr.0,
            )
            .into_iter()
            .find(|r| group(clean, r, 1) == p.s) else {
                continue;
            };
            let sr = span(&r, 1);
            let Some((source_arms, source_regions)) = lifetimes(&p.s, "u32", p.arm.2) else {
                continue;
            };
            if refs(part, get(&p.s, "u32").unwrap())
                .iter()
                .filter(|&&(a, _)| p.arm.0 < a && a < p.arm.1)
                .copied()
                .collect::<Vec<_>>()
                != [p.sw, sr]
            {
                continue;
            }
            let Some(new) = assignment_region(clean, p.arm, p.sw.0, sr.0, true) else {
                continue;
            };
            for other in &locals {
                let name = other.name(part);
                if get(name, "u16").is_none() {
                    continue;
                }
                let old = refs(part, other);
                let prior: Vec<_> = old
                    .iter()
                    .filter(|&&(x, _)| p.arm.0 < x && x < p.sw.0)
                    .collect();
                // Prefer a halfword already staged immediately before this UV
                // group for another non-overlapping value in the same arm.
                if prior.len() != 2
                    || p.sw.0 - prior[1].1 > 2400
                    || old.iter().any(|&(x, _)| p.sw.0 <= x && x < sr.1)
                {
                    continue;
                }
                let Some((mut arms_used, spans)) = lifetimes(name, "u16", p.arm.2) else {
                    continue;
                };
                if old.iter().any(|&(x, _)| {
                    sr.1 <= x
                        && x < p.arm.1
                        && spans
                            .iter()
                            .rev()
                            .find(|&&(start, end)| start <= x && x < end)
                            .is_some_and(|&(start, _)| start < p.sw.0)
                }) {
                    continue;
                }
                arms_used.extend(&source_arms);
                let mut regions = spans;
                regions.extend(&source_regions);
                regions.push(new);
                s_options.push((p.arm, p.sw, sr, name.to_vec(), arms_used, regions));
            }
        }
        for peer in &pairs {
            if peer.t == head.t
                || peer.base != head.base
                || peer.arm.2 != head.arm.2
                || selected.contains(&peer.arm)
            {
                continue;
            }
            let Some((peer_arms, peer_regions)) = lifetimes(&peer.t, "s16", head.arm.2) else {
                continue;
            };
            if !selected.is_disjoint(&peer_arms)
                || peer_arms.len() < 2
                || pairs
                    .iter()
                    .filter(|p| p.t == peer.t && p.base == head.base && p.arm.2 == head.arm.2)
                    .map(|p| p.arm)
                    .collect::<BTreeSet<_>>()
                    .len()
                    < 2
            {
                continue;
            }
            let mut affected = selected.clone();
            affected.extend(&peer_arms);
            let mut regions = old_regions.clone();
            regions.extend(&peer_regions);
            let changes: Vec<_> = cohort
                .iter()
                .flat_map(|p| [p.tw, p.tr])
                .map(|(a, b)| (a, b, peer.t.clone()))
                .collect();
            if !jumps_stay_in_arm(clean, lo, hi, &arms, &affected, head.arm, &regions) {
                continue;
            }
            for (arm, write, read, carrier, carrier_arms, carrier_regions) in
                s_options.iter().take(6)
            {
                let mut scope = affected.clone();
                scope.extend(carrier_arms);
                let mut proven = regions.clone();
                proven.extend(carrier_regions);
                if !jumps_stay_in_arm(clean, lo, hi, &arms, &scope, *arm, &proven) {
                    continue;
                }
                let mut edits = changes.clone();
                edits.push((write.0, write.1, carrier.clone()));
                let name: String = carrier.iter().collect();
                edits.push((read.0, read.1, cs(&format!("((u32){name})"))));
                let candidate = (cs(FIRST_UV_HOMES), edit(&part.source, &edits));
                if output.len() < 8 && !output.contains(&candidate) {
                    output.push(candidate);
                }
            }
        }
    }
    output
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let pattern = re_m(&format!(
        r"^[ \t]*({IDENT})[ \t]*=[ \t]*M2C_FIELD\([ \t]*({IDENT})[ \t]*,[ \t]*u8[ \t]*\*[ \t]*,[ \t]*([0-7])[ \t]*\)[ \t]*\*[ \t]*(?:0[xX]10|16)[ \t]*;[ \t]*\r?\n"
    ));
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let reads = finditer(&pattern, source, part.opening + 1, part.end);
    if reads.len() < 8 {
        return vec![];
    }
    let mut context = blank(header);
    context.push('\n');
    context.extend_from_slice(&part.clean[..part.opening]);
    let directives = re_m(&format!(
        r"^[ \t]*#[ \t]*(define|undef)[ \t]+({IDENT})([^\n]*)"
    ));
    let mut macros = BTreeSet::new();
    let mut field_defined = false;
    for directive in directives.find_all(&context) {
        let key = group(&context, &directive, 2);
        if key != cs("M2C_FIELD") {
            macros.insert(key.to_vec());
            continue;
        }
        let verb = group(&context, &directive, 1);
        let body: String = group(&context, &directive, 3)
            .iter()
            .filter(|c| !c.is_whitespace())
            .collect();
        if verb != cs("define") || body != MACRO_BODY {
            return vec![];
        }
        field_defined = true;
    }
    if !field_defined
        || context.windows(2).any(|pair| pair == ['#', '#'])
        || ["u8", "s8", "u16", "s16", "u32", "s32", "int"]
            .iter()
            .any(|name| macros.contains(&cs(name)))
        || re(r"\btypedef\b[^;{}]*\bvolatile\b[^;{}]*\b[su](?:8|16|32)\s*;")
            .search(&context, 0)
            .is_some()
    {
        return vec![];
    }
    let locals = locals_for(&part);
    let blocks = super::local_web_split::blocks_of(&part.clean, part.opening, part.end);
    let mut result = Vec::new();
    let mut paired: BTreeMap<Text, Vec<_>> = BTreeMap::new();
    let mut base_tails = Vec::new();
    let mut displaced_pairs = Vec::new();
    let mut staged_middles = Vec::new();
    let has_directives = re_m(r"^[ 	]*#").search(part.body(), 0).is_some();
    let reserved = re(r"\b(?:uvByte[23]|__LINE__|__COUNTER__)\b");
    let can_stage = reserved.search(source, 0).is_none() && reserved.search(header, 0).is_none();
    for window in reads.windows(8) {
        let (start, _) = span(&window[0], 0);
        let (_, stop) = span(&window[7], 0);
        if window
            .windows(2)
            .any(|pair| span(&pair[0], 0).1 != span(&pair[1], 0).0)
            || source[start..stop] != part.clean[start..stop]
        {
            continue;
        }
        let base = group(source, &window[0], 2);
        if macros.contains(base) {
            continue;
        }
        let mut offsets = Vec::new();
        let mut destinations = BTreeSet::new();
        let mut lines = BTreeMap::new();
        for hit in window {
            let dest = group(source, hit, 1);
            let index = integer(group(source, hit, 3)).unwrap() as usize;
            let (a, b) = span(hit, 0);
            if group(source, hit, 2) != base
                || dest == base
                || macros.contains(dest)
                || address_taken(&context, dest)
                || !(locals.iter().any(|decl| {
                    decl.name(&part) == dest
                        && decl.end < start
                        && scope_at(&blocks, decl.start).is_some_and(|(_, end)| stop <= end)
                }) || scoped_scalar(&part, dest, start, &blocks))
                || !destinations.insert(dest)
                || lines.insert(index, &source[a..b]).is_some()
            {
                break;
            }
            offsets.push(index);
        }
        if offsets.len() != 8 || offsets[..2] != [0, 1] {
            continue;
        }
        let displaced_middle = offsets == [0, 1, 4, 2, 3, 5, 6, 7];
        let sequential = offsets == [0, 1, 2, 3, 4, 5, 6, 7];
        let displaced_middle_and_tail = offsets == [0, 1, 2, 4, 3, 6, 5, 7];
        if !has_directives
            && (displaced_middle || sequential || displaced_middle_and_tail)
            && ordinary_global_texture(&part, &context, base)
        {
            let names = destinations.iter().map(|dest| dest.iter().collect::<String>())
                .collect::<Vec<_>>().join("|");
            let tokens = re(&format!(r"\b(?:{names})\b"));
            if tokens.search(&context, 0).is_none()
                && !macro_argument_mentions(&context, part.body(), &tokens)
            {
                if displaced_middle {
                    let replacement = [0, 1, 2, 4, 3, 5, 6, 7]
                        .iter()
                        .flat_map(|i| lines[i].iter().copied())
                        .collect();
                    paired.entry(source[start..stop].to_vec()).or_default()
                        .push((start, stop, replacement));
                    if can_stage
                        && staged_middles.len() < 4
                        && [3, 4].into_iter().all(|i| {
                            !address_taken(part.body(), group(source, &window[i], 1))
                        })
                    {
                        if let Some(replacement) = stage_middle([lines[&2], lines[&3]]) {
                            staged_middles.push((cs(STAGE_MIDDLE), edit(source, &[(
                                span(&window[3], 0).0, span(&window[4], 0).1, replacement,
                            )])));
                        }
                    }
                } else if sequential && base_tails.len() < 4 {
                    let (first, _) = span(&window[5], 0);
                    let (_, last) = span(&window[6], 0);
                    let replacement = [lines[&6], lines[&5]].concat();
                    base_tails.push((cs(BASE_TAIL), edit(source, &[(first, last, replacement)])));
                } else if displaced_middle_and_tail
                    && displaced_pairs.len() < 4
                    && !destinations.iter().any(|dest| address_taken(part.body(), dest))
                {
                    // Move the next vertex's S read ahead of the second pair,
                    // and restore the adjacent byte reads at offsets five and six.
                    let replacement = [0, 1, 4, 2, 3, 5, 6, 7]
                        .iter()
                        .flat_map(|i| lines[i].iter().copied())
                        .collect();
                    displaced_pairs.push((cs(DISPLACED_PAIRS), edit(source, &[(start, stop, replacement)])));
                }
            }
        }
        if offsets[6..] != [6, 7] {
            continue;
        }
        // Keep the first two reads and the last pair in place. Try both
        // orders for the third vertex's components once its loads are adjacent.
        for order in [[0, 1, 2, 3, 4, 5, 6, 7], [0, 1, 2, 3, 5, 4, 6, 7]] {
            if order.as_slice() == offsets {
                continue;
            }
            let replacement: Text = order
                .iter()
                .flat_map(|i| lines[i].iter().copied())
                .collect();
            result.push((cs(FAMILY), edit(source, &[(start, stop, replacement)])));
        }
        if result.len() >= 16 {
            break;
        }
    }
    // The same live coordinate set can cross independent draw paths.
    // Update the paired schedules together so both paths retain that layout.
    for sites in paired.values().filter(|sites| sites.len() == 2).take(4) {
        result.push((cs(PAIRED_BASE), edit(source, sites)));
    }
    for sites in paired.values().filter(|sites| sites.len() == 1).take(4) {
        result.push((cs(SINGLE_BASE), edit(source, sites)));
    }
    result.extend(base_tails);
    result.extend(displaced_pairs);
    result.extend(staged_middles);
    if !has_directives {
        result.extend(first_uv_carriers(&part, &context, &reads));
    }
    result
}

pub fn dispatch(method: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    let [source, name, header] = args else {
        return None;
    };
    if method != "schedule_scaled_uv_reads.variants" {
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

    const HEADER: &str =
        "#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))";
    const SOURCE: &str = r#"void draw(u8 *tex) {
    s16 s0;
    s16 t0;
    s16 s1;
    s16 t1;
    s16 s2;
    s16 t2;
    s16 s3;
    s16 t3;
    s0 = M2C_FIELD(tex, u8 *, 0) * 0x10;
    t0 = M2C_FIELD(tex, u8 *, 1) * 0x10;
    s2 = M2C_FIELD(tex, u8 *, 4) * 0x10;
    s1 = M2C_FIELD(tex, u8 *, 2) * 0x10;
    t1 = M2C_FIELD(tex, u8 *, 3) * 0x10;
    t2 = M2C_FIELD(tex, u8 *, 5) * 0x10;
    s3 = M2C_FIELD(tex, u8 *, 6) * 0x10;
    t3 = M2C_FIELD(tex, u8 *, 7) * 0x10;
    submit(s0, t0, s1, t1, s2, t2, s3, t3);
}
"#;

    #[test]
    fn reuses_first_coordinates_only_with_independent_switch_lifetimes() {
        let mut source = String::from(
            "extern void *tex;\nvoid draw(int mode) {\n    u32 firstS;\n    u16 scratch;\n    s16 quadT;\n    s16 triangleT;\n    switch (mode) {\n",
        );
        for case in 0..5 {
            let t = if case < 3 { "quadT" } else { "triangleT" };
            source.push_str(&format!("    case {case}:\n    {{\n"));
            if case == 0 {
                source.push_str("        if (mode == 0) {\n            scratch = 3;\n            consume(scratch);\n        }\n");
            }
            source.push_str(&format!(
                "        firstS = M2C_FIELD(tex, u8 *, 0) * 0x10;\n        {t} = M2C_FIELD(tex, u8 *, 1) * 0x10;\n        dst->s = narrow(firstS);\n        dst->t = {t};\n    }}\n    break;\n",
            ));
        }
        source.push_str("    }\n}\n");
        let select = |text: &str| {
            variants(&cs(text), &cs("draw"), &cs(HEADER))
                .into_iter()
                .filter(|(family, _)| *family == cs(FIRST_UV_HOMES))
                .collect::<Vec<_>>()
        };
        let proposed = select(&source);
        let expected = source
            .replace("quadT =", "triangleT =")
            .replace("->t = quadT;", "->t = triangleT;")
            .replacen("firstS = M2C_FIELD", "scratch = M2C_FIELD", 1)
            .replacen("narrow(firstS)", "narrow(((u32)scratch))", 1);
        assert_eq!(proposed, [(cs(FIRST_UV_HOMES), cs(&expected))]);
        for malformed in [
            source.replace(
                "    switch (mode)",
                "    consume(firstS);\n    switch (mode)",
            ),
            source.replace(
                "    switch (mode)",
                "    keep(&scratch);\n    switch (mode)",
            ),
            source
                .replacen(
                    "        dst->t = quadT;",
                    "        landing: dst->t = quadT;",
                    1,
                )
                .replacen(
                    "        if (mode == 0) {",
                    "        if (mode == 0) goto landing;\n        if (mode == 0) {",
                    1,
                ),
            source.replacen(
                "        dst->t = quadT;",
                "        dst->t = quadT;\n        consume(scratch);",
                1,
            ),
            source.replacen(
                "        dst->s = narrow(firstS);",
                "        dst->s = narrow(firstS);\n        consume(triangleT);",
                1,
            ),
        ] {
            assert!(select(&malformed).is_empty(), "{malformed}");
        }
    }

    #[test]
    fn tries_both_adjacent_orders_for_the_displaced_pair() {
        let proposed = variants(&cs(SOURCE), &cs("draw"), &cs(HEADER));
        assert_eq!(proposed.len(), 2);
        let a: String = proposed[0].1.iter().collect();
        let b: String = proposed[1].1.iter().collect();
        assert!(a.find("s1 =").unwrap() < a.find("s2 =").unwrap());
        assert!(a.find("s2 =").unwrap() < a.find("t2 =").unwrap());
        assert!(b.find("t2 =").unwrap() < b.find("s2 =").unwrap());
        assert!(b.contains("submit(s0, t0, s1, t1, s2, t2, s3, t3);"));
    }

    #[test]
    fn reschedules_two_identical_base_reads_together() {
        let start = SOURCE.find("    s0 =").unwrap();
        let stop = SOURCE.find("    submit(").unwrap();
        let run = &SOURCE[start..stop];
        let middle = "    s2 = M2C_FIELD(tex, u8 *, 4) * 0x10;\n    s1 = M2C_FIELD(tex, u8 *, 2) * 0x10;\n";
        let reordered = "    s1 = M2C_FIELD(tex, u8 *, 2) * 0x10;\n    s2 = M2C_FIELD(tex, u8 *, 4) * 0x10;\n";
        let src = format!(
            "{}    if (flag) {{\n{run}    }} else {{\n{run}    }}\n{}",
            SOURCE[..start].replace("void draw(u8 *tex)", "extern void *tex;\nvoid draw(int flag)"),
            &SOURCE[stop..],
        );
        let select = |input: &str| {
            variants(&cs(input), &cs("draw"), &cs(HEADER))
                .into_iter()
                .filter(|(family, _)| *family == cs(PAIRED_BASE))
                .collect::<Vec<_>>()
        };
        assert_eq!(select(&src), [(cs(PAIRED_BASE), cs(&src.replace(middle, reordered)))]);
        for modified in [
            src.replacen(run, &run.replace("s2 =", "s3 ="), 1),
            src.replace("extern void *tex;", "extern void *volatile tex;"),
            src.replace("int flag)", "int flag, void *volatile tex)"),
            src.replace("    if (flag)", "    use_pointer(&s2);\n    if (flag)"),
            format!("#define ESCAPE(x) use_pointer(&(x))\n{}", src.replace(
                "    if (flag)", "    ESCAPE(s2);\n    if (flag)",
            )),
            src.replace("    } else {\n", "    } else {\n        u8 *tex;\n"),
            src.replace("    } else {\n", "    } else { void *volatile tex;\n"),
            format!("#define SHADOW(x) void *volatile x;\n{}", src.replace(
                "    } else {\n", "    } else { SHADOW(tex)\n",
            )),
        ] {
            assert!(select(&modified).is_empty(), "{modified}");
        }
    }

    #[test]
    fn reschedules_an_independent_base_read_run() {
        let source = SOURCE.replace("void draw(u8 *tex)", "extern void *tex;\nvoid draw(void)");
        let first = "    s2 = M2C_FIELD(tex, u8 *, 4) * 0x10;\n";
        let second = "    s1 = M2C_FIELD(tex, u8 *, 2) * 0x10;\n";
        let select = |input: &str| {
            variants(&cs(input), &cs("draw"), &cs(HEADER))
                .into_iter()
                .filter(|(family, _)| *family == cs(SINGLE_BASE))
                .collect::<Vec<_>>()
        };

        let expected = source.replace(&format!("{first}{second}"), &format!("{second}{first}"));
        assert_eq!(select(&source), [(cs(SINGLE_BASE), cs(&expected))]);
        for invalid in [
            source.replace("extern void *tex;", "extern void *volatile tex;"),
            source.replace(first, &format!("{first}    tex = other;\n")),
            source.replace("draw(void)", "draw(void *tex)"),
            source.replace("    s16 s2;", "    volatile s16 s2;"),
            source.replace("    s16 s2;", "    s16 s2;\n    escape(&s2);"),
        ] {
            assert!(select(&invalid).is_empty(), "{invalid}");
        }
    }

    #[test]
    fn exchanges_adjacent_tail_coordinates_in_a_sequential_base_run() {
        let middle = concat!(
            "    s2 = M2C_FIELD(tex, u8 *, 4) * 0x10;\n",
            "    s1 = M2C_FIELD(tex, u8 *, 2) * 0x10;\n",
            "    t1 = M2C_FIELD(tex, u8 *, 3) * 0x10;\n",
        );
        let sequential = concat!(
            "    s1 = M2C_FIELD(tex, u8 *, 2) * 0x10;\n",
            "    t1 = M2C_FIELD(tex, u8 *, 3) * 0x10;\n",
            "    s2 = M2C_FIELD(tex, u8 *, 4) * 0x10;\n",
        );
        let source = SOURCE
            .replace("void draw(u8 *tex)", "extern void *tex;\nvoid draw(void)")
            .replace(middle, sequential);
        let first = "    t2 = M2C_FIELD(tex, u8 *, 5) * 0x10;\n";
        let second = "    s3 = M2C_FIELD(tex, u8 *, 6) * 0x10;\n";
        let select = |input: &str| {
            variants(&cs(input), &cs("draw"), &cs(HEADER))
                .into_iter()
                .filter(|(family, _)| *family == cs(BASE_TAIL))
                .collect::<Vec<_>>()
        };
        let expected = source.replace(&format!("{first}{second}"), &format!("{second}{first}"));
        assert_eq!(select(&source), [(cs(BASE_TAIL), cs(&expected))]);
        for invalid in [
            source.replace("extern void *tex;", "extern void *volatile tex;"),
            source.replace(first, &format!("{first}    tex = other;\n")),
            source.replace("draw(void)", "draw(void *tex)"),
            source.replace("    s16 s3;", "    volatile s16 s3;"),
            source.replace("    s16 s3;", "    s16 s3;\n    escape(&s3);"),
        ] {
            assert!(select(&invalid).is_empty(), "{invalid}");
        }
    }

    #[test]
    fn schedules_displaced_middle_and_tail_pairs_together() {
        let expected = SOURCE.replace("void draw(u8 *tex)", "extern void *tex;\nvoid draw(void)");
        let read = |dest, offset| format!("    {dest} = M2C_FIELD(tex, u8 *, {offset}) * 0x10;\n");
        let (s1, s2, t2, s3) = (read("s1", 2), read("s2", 4), read("t2", 5), read("s3", 6));
        let source = expected
            .replace(&format!("{s2}{s1}"), &format!("{s1}{s2}"))
            .replace(&format!("{t2}{s3}"), &format!("{s3}{t2}"));
        let select = |input: &str| {
            variants(&cs(input), &cs("draw"), &cs(HEADER))
                .into_iter()
                .filter(|(family, _)| *family == cs(DISPLACED_PAIRS))
                .collect::<Vec<_>>()
        };
        assert_eq!(select(&source), [(cs(DISPLACED_PAIRS), cs(&expected))]);
        for invalid in [
            source.replace("extern void *tex;", "extern void *volatile tex;"),
            source.replace("    s16 s2;", "    volatile s16 s2;"),
            source.replace("    s16 s2;", "    s16 s2;\n    escape(&s2);"),
            source.replace(&s2, &format!("    tex[4] = 0;\n{s2}")),
            source.replace(&s2, &read("s1", 4)),
        ] {
            assert!(select(&invalid).is_empty(), "{invalid}");
        }
    }

    #[test]
    fn captures_independent_bytes_and_scales_the_second_one_first() {
        let source = SOURCE.replace("void draw(u8 *tex)", "extern void *tex;\nvoid draw(void)");
        let old = concat!(
            "    s1 = M2C_FIELD(tex, u8 *, 2) * 0x10;\n",
            "    t1 = M2C_FIELD(tex, u8 *, 3) * 0x10;\n",
        );
        let new = concat!(
            "    {\n",
            "    u8 uvByte2 = M2C_FIELD(tex, u8 *, 2);\n",
            "    u8 uvByte3 = M2C_FIELD(tex, u8 *, 3);\n",
            "    t1 = uvByte3 * 0x10;\n",
            "    s1 = uvByte2 * 0x10;\n",
            "    }\n",
        );
        let select = |input: &str| {
            variants(&cs(input), &cs("draw"), &cs(HEADER))
                .into_iter()
                .filter(|(family, _)| *family == cs(STAGE_MIDDLE))
                .collect::<Vec<_>>()
        };
        assert_eq!(select(&source), [(cs(STAGE_MIDDLE), cs(&source.replace(old, new)))]);
        for invalid in [
            source.replace("extern void *tex;", "extern void *volatile tex;"),
            source.replace("    s16 t1;", "    volatile s16 t1;"),
            source.replace("    s16 t1;", "    s16 t1;\n    escape(&t1);"),
            source.replace("    s16 t1;", "    s16 t1;\n    u8 uvByte3;"),
            source.replace("    t1 = M2C_FIELD", "    tex[2] = 0;\n    t1 = M2C_FIELD"),
        ] {
            assert!(select(&invalid).is_empty(), "{invalid}");
        }
    }

    #[test]
    fn finds_the_coordinate_declared_in_the_current_branch() {
        let source = SOURCE.replace("    s16 s2;\n", "    {\n        s16 s2;\n        s2 = 7;\n        submit_one(s2);\n    }\n    s16 s2;\n");
        assert_eq!(variants(&cs(&source), &cs("draw"), &cs(HEADER)).len(), 2);
    }

    #[test]
    fn skips_hidden_effects_and_nonlocal_destinations() {
        assert!(variants(
            &cs(SOURCE),
            &cs("draw"),
            &cs("#define M2C_FIELD(x, y, z) read_byte(x, z)")
        )
        .is_empty());
        assert!(variants(
            &cs(&SOURCE.replace("    s16 s2;\n", "")),
            &cs("draw"),
            &cs(HEADER)
        )
        .is_empty());
    }

    #[test]
    fn skips_a_local_whose_scope_has_ended() {
        let source = SOURCE.replace("    s16 s2;\n", "    {\n        s16 s2;\n    }\n");
        assert!(variants(&cs(&source), &cs("draw"), &cs(HEADER)).is_empty());
    }

    #[test]
    fn accepts_unrelated_volatile_aliases() {
        let header = format!("{HEADER}\ntypedef volatile u8 vu8;");
        assert_eq!(variants(&cs(SOURCE), &cs("draw"), &cs(&header)).len(), 2);
    }

    #[test]
    fn cannot_reorder_across_a_store_or_repeated_destination() {
        let store = SOURCE.replace("    s2 =", "    tex[2] = 0;\n    s2 =");
        let duplicate = SOURCE.replace("    s2 =", "    s1 =");
        for source in [store, duplicate] {
            assert!(variants(&cs(&source), &cs("draw"), &cs(HEADER)).is_empty());
        }
    }
}
