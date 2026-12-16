//! Reuse a mesh header pointer's storage for a later face depth bound.
use super::c_scan::enclosing_block;
use super::compiler_phase_repairs::fresh;
use super::csource::{blank, find};
use super::equal_value_flow::macros_safe;
use super::integer_repair_support::{edit, view, IDENT, NUMBER};
use super::loaded_byte_repairs::declarators;
use super::pattern_repairs::{close, finditer, group, re, re_m, span, Edit};
use super::reuse_disjoint_color_scalar::{initialized_region, jumps_stay_in_arm, Scope};
use super::{cs, RustRepairMeta};
use std::collections::BTreeSet;

type Text = Vec<char>;
type Span = (usize, usize);
const FAMILY: &str = "reuse_mesh_header_face_bound";
const IN_PLACE: &str = "reuse_in_place_mesh_header_bound";
const SCALED: &str = "reuse_scaled_mesh_header_bound";
const DIRECT: &str = "reuse_mesh_header_bound_with_direct_compare";
const EXCHANGE_SCALED: &str = "exchange_scaled_mesh_header_bounds";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY, IN_PLACE, SCALED, DIRECT, EXCHANGE_SCALED],
    needs: &["source", "name", "header"],
    order: 116,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn text(chars: &[char]) -> String {
    chars.iter().collect()
}

fn refs(clean: &[char], ident: &str, start: usize, stop: usize) -> Vec<Span> {
    finditer(
        &re(&format!(r"\b{}\b", ident.replace('.', r"\."))),
        clean,
        start,
        stop,
    )
    .iter()
    .map(|m| span(m, 0))
    .collect()
}

fn has_macro(text: &[char], name: &str) -> bool {
    re_m(&format!(r"^[ \t]*#[ \t]*define\s+{name}\b"))
        .search(text, 0)
        .is_some()
}

fn macro_mentions(clean: &[char], name: &str) -> bool {
    re_m(&format!(r"^[ \t]*#[ \t]*define[ \t]+[^\n]*\b{name}\b"))
        .search(clean, 0)
        .is_some()
}

fn scalar_declaration(
    clean: &[char],
    open: usize,
    end: usize,
    ident: &str,
) -> Option<(Span, String)> {
    let pattern = re_m(&format!(r"^([ \t]*)s32[ \t]+{ident}[ \t]*;[ \t]*\r?\n"));
    let found = finditer(&pattern, clean, open + 1, end);
    let [decl] = found.as_slice() else {
        return None;
    };
    let place = span(decl, 0);
    (enclosing_block(clean, place.0 as isize, open as isize) == Some(open as isize))
        .then(|| (place, text(group(clean, decl, 1))))
}

fn declarations_safe(body: &[char], name: &str) -> bool {
    let token = cs(name);
    declarators(body, &token).len() == 1
        && re(&format!(
            r"(?:^|[^&])&\s*(?:\(\s*)*{name}\b|(?:\.|->)\s*{name}\b"
        ))
        .search(body, 0)
        .is_none()
}

pub(super) fn case_ranges(clean: &[char], start: usize, stop: usize) -> Vec<Scope> {
    let switch = re(&format!(r"\bswitch\s*\(\s*{IDENT}\s*\)\s*\{{"));
    let case = re_m(r"^[ \t]*(?:case[ \t]+(?:[0-9]+|0x[0-9A-Fa-f]+)|default)[ \t]*:");
    let mut arms = Vec::new();
    for switch in finditer(&switch, clean, start + 1, stop) {
        let opening = span(&switch, 0).1 - 1;
        let Some(close) = close(clean, opening, '{', '}') else {
            continue;
        };
        let cases: Vec<_> = finditer(&case, clean, opening + 1, close - 1)
            .iter()
            .map(|m| span(m, 0))
            .filter(|&(at, _)| {
                enclosing_block(clean, at as isize, opening as isize) == Some(opening as isize)
            })
            .collect();
        for (index, &(_, after_label)) in cases.iter().enumerate() {
            let end = cases.get(index + 1).map_or(close - 1, |next| next.0);
            arms.push((after_label - 1, end, opening));
        }
    }
    arms
}

fn separate_arm_regions(
    clean: &[char],
    raw: &str,
    declaration: Span,
    arms: &[Scope],
    start: usize,
    stop: usize,
    scaled_rhs: bool,
) -> Option<Vec<Span>> {
    let mut remaining: Vec<_> = refs(clean, raw, start + 1, stop - 1)
        .into_iter()
        .filter(|r| !(declaration.0..declaration.1).contains(&r.0))
        .collect();
    let mut regions = Vec::new();
    let escaped = raw.replace('.', r"\.");
    let shift = if raw.contains('.') || scaled_rhs {
        format!(r"(?:[ \t]*>>[ \t]*{NUMBER})?")
    } else {
        String::new()
    };
    let member = if scaled_rhs { r"(?:->|\.)" } else { r"->" };
    let assignment = re(&format!(
        r"^{escaped}[ \t]*=[ \t]*{IDENT}(?:{member}{IDENT})?{shift}[ \t]*;"
    ));
    for &arm in arms {
        let arms_refs: Vec<_> = remaining
            .iter()
            .copied()
            .filter(|r| (arm.0..arm.1).contains(&r.0))
            .collect();
        let (Some(&(first, _)), Some(&(last, _))) = (arms_refs.first(), arms_refs.last()) else {
            continue;
        };
        if assignment.search(&clean[first..arm.1], 0).is_none() {
            return None;
        }
        regions.push(initialized_region(clean, arm, first, last)?);
        remaining.retain(|r| !(arm.0..arm.1).contains(&r.0));
    }
    remaining.is_empty().then_some(regions)
}

struct Carrier {
    variable: String,
    pointer_member: String,
    bound_member: String,
    pointer_edits: Vec<Edit>,
    declare: bool,
}

fn carrier(
    clean: &[char],
    header: &[char],
    open: usize,
    end: usize,
    loop_open: usize,
    parameter: &str,
) -> Option<Carrier> {
    let prefix = &clean[open + 1..loop_open];
    let body = &clean[open + 1..end - 1];
    let macro_context = |name| has_macro(clean, name) || has_macro(header, name);
    let labels = re_m(&format!(r"^[ \t]*{IDENT}[ \t]*:"));
    let typedef = re(r"\btypedef\b[^;]*\b(?:volatile|_Atomic)\b[^;]*\bs32\s*;");
    if labels.search(prefix, 0).is_some()
        || macro_mentions(clean, parameter)
        || macro_mentions(header, parameter)
        || macro_context("s32")
        || typedef.search(clean, 0).is_some()
        || typedef.search(header, 0).is_some()
        || !declarators(body, &cs(parameter)).is_empty()
        || re(&format!(
            r"(?:^|[^&])&\s*(?:\(\s*)*{parameter}\b|(?:\.|->)\s*{parameter}\b"
        ))
        .search(body, 0)
        .is_some()
    {
        return None;
    }
    let existing = re_m(&format!(
        r"^[ \t]*union \{{ s32 \*({IDENT}); s32 ({IDENT}); \}} ({IDENT});[ \t]*\r?\n"
    ));
    let existing: Vec<_> = finditer(&existing, clean, open + 1, loop_open)
        .into_iter()
        .filter(|m| {
            enclosing_block(clean, span(m, 0).0 as isize, open as isize) == Some(open as isize)
        })
        .collect();
    let parameter_refs = refs(clean, parameter, open + 1, end - 1);
    if let [declaration] = existing.as_slice() {
        let pointer_member = text(group(clean, declaration, 1));
        let bound_member = text(group(clean, declaration, 2));
        let variable = text(group(clean, declaration, 3));
        let init = re_m(&format!(
            r"^[ \t]*{variable}\.{pointer_member} = ({parameter});[ \t]*\r?\n"
        ));
        let hits = finditer(&init, clean, span(declaration, 0).1, loop_open);
        let [init] = hits.as_slice() else { return None };
        let init_at = span(init, 0).0;
        if parameter_refs != [span(init, 1)]
            || enclosing_block(clean, init_at as isize, open as isize) != Some(open as isize)
            || [variable.as_str(), &pointer_member, &bound_member]
                .into_iter()
                .any(macro_context)
            || re(&format!(r"(?:^|[^&])&\s*(?:\(\s*)*{variable}\b"))
                .search(body, 0)
                .is_some()
        {
            return None;
        }
        let declaration = span(declaration, 0);
        let access = re(&format!(r"^\.(?:({pointer_member})|{bound_member})\b"));
        for (start, stop) in refs(clean, &variable, open + 1, end - 1) {
            if (declaration.0..declaration.1).contains(&start) {
                continue;
            }
            let member = access.search(&clean[stop..end - 1], 0)?;
            if member[2].is_some() && (start < init_at || start >= loop_open) {
                return None;
            }
            if member[2].is_none() && start < loop_open {
                return None;
            }
        }
        return Some(Carrier {
            variable,
            pointer_member,
            bound_member,
            pointer_edits: Vec::new(),
            declare: false,
        });
    }
    if !existing.is_empty()
        || parameter_refs.len() < 3
        || parameter_refs.iter().any(|&(at, _)| at >= loop_open)
    {
        return None;
    }

    // The phase starts with a top-level setup statement. Initialize beside it
    // before any reference to the header pointer is redirected.
    let setup = re_m(&format!(
        r"^([ \t]*){IDENT}[ \t]*=[ \t]*&{IDENT}[ \t]*;[ \t]*\r?\n"
    ));
    let assignment = finditer(&setup, clean, open + 1, parameter_refs[0].0)
        .into_iter()
        .find(|m| {
            let at = span(m, 0).0;
            enclosing_block(clean, at as isize, open as isize) == Some(open as isize)
                && matches!(
                    clean[..at].iter().rev().find(|c| !c.is_whitespace()),
                    Some(';' | '}' | '{')
                )
        })?;
    let indent = text(group(clean, &assignment, 1));
    let at = span(&assignment, 0).1;
    let variable = fresh(clean, header, "active");
    let pointer_member = fresh(clean, header, "meshHeader");
    let bound_member = fresh(clean, header, "faceDepth");
    let pointer = cs(&format!("{variable}.{pointer_member}"));
    let mut pointer_edits: Vec<_> = parameter_refs
        .into_iter()
        .map(|(lo, hi)| (lo, hi, pointer.clone()))
        .collect();
    pointer_edits.push((
        at,
        at,
        cs(&format!(
            "{indent}{variable}.{pointer_member} = {parameter};\n\n"
        )),
    ));
    Some(Carrier {
        variable,
        pointer_member,
        bound_member,
        pointer_edits,
        declare: true,
    })
}


/// The boolean tracks the same comparison before and after the maximum can
/// change. At its only read, both paths can compare the current maximum.
fn direct_compare_edits(
    clean: &[char],
    header: &[char],
    start: usize,
    end: usize,
    region: Span,
    maximum: &str,
    minimum: &str,
) -> Option<Vec<Edit>> {
    let comparison = re_m(&format!(
        r"(?x)
        (^[ \t]*({IDENT})[ \t]*=[ \t]*{maximum}[ \t]*<[ \t]*({IDENT})[ \t]*;\r?\n)
        [ \t]*if[ \t]*\([ \t]*{maximum}[ \t]*<[ \t]*{minimum}[ \t]*\)[ \t]*\{{\s*
        {maximum}[ \t]*=[ \t]*{minimum}[ \t]*;\s*
        {minimum}[ \t]*=[ \t]*{IDENT}[ \t]*;[ \t]*\r?\n
        ([ \t]*\2[ \t]*=[ \t]*{maximum}[ \t]*<[ \t]*\3[ \t]*;\r?\n)
        [ \t]*\}}[ \t]*\r?\n
        [ \t]*if[ \t]*\([ \t]*(\2[ \t]*!=[ \t]*0)[ \t]*\)[ \t]*\{{"
    ));
    let hits = finditer(&comparison, clean, region.0, region.1);
    let [hit] = hits.as_slice() else {
        return None;
    };
    let predicate = text(group(clean, hit, 2));
    let right = text(group(clean, hit, 3));
    if [&predicate[..], &right[..], maximum, minimum]
        .into_iter()
        .collect::<BTreeSet<_>>()
        .len()
        != 4
    {
        return None;
    }
    let body = &clean[start + 1..end - 1];
    for name in [predicate.as_str(), right.as_str(), maximum] {
        scalar_declaration(clean, start, end, name)?;
        if !declarations_safe(body, name)
            || macro_mentions(clean, name)
            || macro_mentions(header, name)
        {
            return None;
        }
    }
    let (hit_start, hit_end) = span(hit, 0);
    let predicate_refs = refs(clean, &predicate, start + 1, end - 1);
    if predicate_refs.len() != 4
        || !predicate_refs[1..]
            .iter()
            .all(|(at, _)| (hit_start..hit_end).contains(at))
    {
        return None;
    }
    let condition = span(hit, 5);
    Some(vec![
        (span(hit, 1).0, span(hit, 1).1, Vec::new()),
        (span(hit, 4).0, span(hit, 4).1, Vec::new()),
        (condition.0, condition.1, cs(&format!("{maximum} < {right}"))),
    ])
}


struct ScaledBoundArm {
    scope: Scope,
    lower: Span,
    input: Span,
    shift: Text,
}

/// Move the shortened live range to the union in one switch arm and back to a
/// scalar in another. The raw depth input is unchanged in both arms.
fn exchange_scaled_bounds(
    source: &[char],
    clean: &[char],
    original_header: &[char],
    header: &[char],
    function: Span,
    parameter: &str,
    arms: &[Scope],
) -> Vec<(Text, Text)> {
    let (start, stop) = function;
    let pattern = re_m(&format!(
        r"(?x)
        ^[ \t]*({IDENT})[ \t]*=[ \t]*\1[ \t]*>>[ \t]*({NUMBER})[ \t]*;\s*
        ({IDENT}(?:\.{IDENT})?)[ \t]*=[ \t]*({IDENT}\.{IDENT})[ \t]*>>[ \t]*\2[ \t]*;\s*
        if[ \t]*\([ \t]*\1[ \t]*>=[ \t]*{NUMBER}[ \t]*\)[ \t]*\{{\s*\3[ \t]*=[ \t]*\1[ \t]*;\s*\}}\s*
        if[ \t]*\([ \t]*\3[ \t]*<[ \t]*-{NUMBER}[ \t]*\)[ \t]*\{{\s*\1[ \t]*=[ \t]*\3[ \t]*;\s*\}}"
    ));
    let mut candidates = Vec::new();
    for &scope in arms {
        let hits = finditer(&pattern, clean, scope.0 + 1, scope.1);
        if let [hit] = hits.as_slice() {
            candidates.push(ScaledBoundArm {
                scope,
                lower: span(hit, 3),
                input: span(hit, 4),
                shift: group(clean, hit, 2).to_vec(),
            });
        }
    }
    let mut output = Vec::new();
    for into_union in &candidates {
        let lower = text(&clean[into_union.lower.0..into_union.lower.1]);
        let bound = text(&clean[into_union.input.0..into_union.input.1]);
        let Some((decl, _)) = scalar_declaration(clean, start, stop, &lower) else {
            continue;
        };
        if !declarations_safe(&clean[start + 1..stop - 1], &lower)
            || macro_mentions(clean, &lower)
            || macro_mentions(header, &lower)
        {
            continue;
        }
        let scope = into_union.scope;
        let Some(loop_open) = enclosing_block(clean, scope.2 as isize, start as isize)
            .and_then(|at| usize::try_from(at).ok())
        else {
            continue;
        };
        let Some(existing) = carrier(clean, header, start, stop, loop_open, parameter) else {
            continue;
        };
        if existing.declare
            || format!("{}.{}", existing.variable, existing.bound_member) != bound
            || !refs(clean, &bound, into_union.input.1, scope.1).is_empty()
            || macro_mentions(clean, &existing.variable)
            || macro_mentions(header, &existing.variable)
        {
            continue;
        }
        let Some(mut regions) = separate_arm_regions(clean, &lower, decl, arms, start, stop, true)
        else {
            continue;
        };
        let Some(bound_regions) =
            separate_arm_regions(clean, &bound, (0, 0), arms, start, stop, false)
        else {
            continue;
        };
        regions.extend(bound_regions);
        let promote = refs(clean, &lower, scope.0 + 1, scope.1);
        if promote.first() != Some(&into_union.lower) {
            continue;
        }
        let Some(&(_, promote_end)) = promote.last() else {
            continue;
        };
        let bound_text = cs(&bound);
        let names = [cs(&lower), cs(&existing.variable)];
        if !macros_safe(
            source, original_header, &clean[into_union.lower.0..promote_end], &names,
        ) {
            continue;
        }

        for out_of_union in &candidates {
            let peer = out_of_union.scope;
            if peer == scope
                || peer.2 != scope.2
                || clean[out_of_union.lower.0..out_of_union.lower.1] != bound_text[..]
                || clean[out_of_union.input.0..out_of_union.input.1] != bound_text[..]
                || into_union.shift != out_of_union.shift
                || !refs(clean, &lower, peer.0 + 1, peer.1).is_empty()
            {
                continue;
            }
            let demote = refs(clean, &bound, out_of_union.input.1, peer.1);
            let Some(&(_, demote_end)) = demote.last() else {
                continue;
            };
            if !jumps_stay_in_arm(
                clean, start, stop, arms, &BTreeSet::from([peer]), scope, &regions,
            ) || !macros_safe(
                source, original_header, &clean[out_of_union.lower.0..demote_end], &names,
            ) {
                continue;
            }
            let mut edits: Vec<_> = promote
                .iter()
                .map(|&(lo, hi)| (lo, hi, bound_text.clone()))
                .collect();
            let lower_text = cs(&lower);
            edits.push((out_of_union.lower.0, out_of_union.lower.1, lower_text.clone()));
            edits.extend(demote.into_iter().map(|(lo, hi)| (lo, hi, lower_text.clone())));
            output.push((cs(EXCHANGE_SCALED), edit(source, &edits)));
            if output.len() == 12 {
                return output;
            }
        }
    }
    output
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else {
        return Vec::new();
    };
    let clean = &part.clean;
    let start = part.opening;
    let stop = part.end;
    let Some((function, _)) = find(source, name) else {
        return Vec::new();
    };
    let signature = re(&format!(
        r"\b{}\s*\(\s*s32\s*\*\s*({IDENT})\s*[,)]",
        text(name)
    ));
    let Some(parameter) = signature.search(&clean[function..start], 0) else {
        return Vec::new();
    };
    let parameter = text(group(&clean[function..start], &parameter, 1));
    let original_header = header;
    let header = blank(header);
    let arms = case_ranges(clean, start, stop);
    let gate = re_m(&format!(
        r"(?x)
        ^[ \t]*({IDENT})[ \t]*=[ \t]*\1[ \t]*>>[ \t]*({NUMBER})[ \t]*;\s*
        ({IDENT})[ \t]*=[ \t]*({IDENT})[ \t]*>>[ \t]*\2[ \t]*;\s*
        if[ \t]*\([ \t]*\1[ \t]*>=[ \t]*{NUMBER}[ \t]*\)[ \t]*\{{\s*\3[ \t]*=[ \t]*\1[ \t]*;\s*\}}\s*
        if[ \t]*\([ \t]*\3[ \t]*<[ \t]*-{NUMBER}[ \t]*\)[ \t]*\{{\s*\1[ \t]*=[ \t]*\3[ \t]*;\s*\}}"
    ));
    let mut output = Vec::new();
    let mut in_place_children = Vec::new();
    let mut scaled_children = Vec::new();
    let mut direct_children = Vec::new();
    for &arm in &arms {
        let (arm_open, arm_end, switch_open) = arm;
        let Some(loop_open) = enclosing_block(clean, switch_open as isize, start as isize)
            .and_then(|at| usize::try_from(at).ok())
        else {
            continue;
        };
        let Some(parent) = enclosing_block(clean, loop_open as isize, start as isize)
            .and_then(|at| usize::try_from(at).ok())
        else {
            continue;
        };
        if parent != start {
            let guard = re(r"\bif\s*\([^;{}]*\)\s*\{");
            if enclosing_block(clean, parent as isize, start as isize) != Some(start as isize)
                || !finditer(&guard, clean, start + 1, parent + 1)
                    .iter()
                    .any(|m| span(m, 0).1 == parent + 1)
            {
                continue;
            }
        }
        let loop_prefix = re_m(r"^[ \t]*do[ \t]*\{");
        if !finditer(&loop_prefix, clean, start + 1, loop_open + 1)
            .iter()
            .any(|m| span(m, 0).1 == loop_open + 1)
        {
            continue;
        }
        let hits = finditer(&gate, clean, arm_open + 1, arm_end);
        let [hit] = hits.as_slice() else { continue };
        let raw = text(group(clean, hit, 4));
        let lower = text(group(clean, hit, 3));
        let in_place = raw == lower;
        if (in_place && in_place_children.len() == 8)
            || (!in_place && output.len() >= 16)
            || !declarations_safe(part.body(), &raw)
            || macro_mentions(clean, &raw)
            || macro_mentions(&header, &raw)
        {
            continue;
        }
        let Some((raw_decl, indent)) = scalar_declaration(clean, start, loop_open, &raw) else {
            continue;
        };
        let raw_refs = refs(clean, &raw, arm_open + 1, arm_end);
        let Some(&(first, _)) = raw_refs.first() else {
            continue;
        };
        let Some(&(last, last_end)) = raw_refs.last() else {
            continue;
        };
        if (!in_place && last != span(hit, 4).0)
            || re(&format!(r"^{raw}[ \t]*=[ \t]*{IDENT}[ \t]*;"))
                .search(&clean[first..arm_end], 0)
                .is_none()
        {
            continue;
        }
        let Some(region) = initialized_region(clean, arm, first, last) else {
            continue;
        };
        let Some(mut regions) = separate_arm_regions(clean, &raw, raw_decl, &arms, start, stop, false)
        else {
            continue;
        };
        let Some(carrier) = carrier(clean, &header, start, stop, loop_open, &parameter) else {
            continue;
        };
        let bound = format!("{}.{}", carrier.variable, carrier.bound_member);
        let bound_end = if in_place { last_end } else { span(hit, 0).1 };
        if in_place {
            // The existing union must be free in this arm and every other use
            // of its bound must have a fresh assignment on entry.
            if carrier.declare
                || !refs(clean, &bound, arm_open + 1, arm_end).is_empty()
                || [&carrier.variable, &carrier.bound_member]
                    .into_iter()
                    .any(|name| macro_mentions(clean, name) || macro_mentions(&header, name))
            {
                continue;
            }
            let Some(bound_regions) =
                separate_arm_regions(clean, &bound, (0, 0), &arms, start, stop, false)
            else {
                continue;
            };
            let bound_refs = refs(clean, &bound, start + 1, stop - 1);
            if bound_regions.iter().any(|&(from, end)| {
                let last = bound_refs
                    .iter()
                    .filter(|r| (from..end).contains(&r.0))
                    .map(|r| r.1)
                    .max()
                    .unwrap_or(from);
                !macros_safe(
                    source,
                    original_header,
                    &clean[from..last],
                    &[cs(&carrier.variable)],
                )
            }) {
                continue;
            }
            regions.extend(bound_regions);
        }
        if !jumps_stay_in_arm(clean, start, stop, &arms, &BTreeSet::new(), arm, &regions) {
            continue;
        }
        if !macros_safe(
            source,
            original_header,
            &clean[start + 1..loop_open],
            &[cs(&parameter)],
        ) || !macros_safe(
            source,
            original_header,
            &clean[first..bound_end],
            &[cs(&raw), cs(&lower)],
        ) {
            continue;
        }

        let value = cs(&bound);
        let mut changes = carrier.pointer_edits;
        if carrier.declare {
            let at = raw_decl.1;
            changes.push((
                at,
                at,
                cs(&format!(
                    "{indent}union {{ s32 *{}; s32 {}; }} {};\n",
                    carrier.pointer_member, carrier.bound_member, carrier.variable
                )),
            ));
        }
        if in_place {
            // Keep the raw carrier through selection and move only the scaled value.
            let first_scaled = span(hit, 3).0;
            let raw_shift_input = span(hit, 4);
            let scaled_edits: Vec<_> = raw_refs
                .iter()
                .filter(|&&r| r.0 >= first_scaled && r != raw_shift_input)
                .map(|&(lo, hi)| (lo, hi, value.clone()))
                .collect();
            scaled_children.push((cs(SCALED), edit(source, &scaled_edits)));
        }
        changes.extend(raw_refs.into_iter().map(|(lo, hi)| (lo, hi, value.clone())));

        if in_place {
            in_place_children.push((cs(IN_PLACE), edit(source, &changes)));
            continue;
        }
        let lower_refs = refs(clean, &lower, start + 1, stop - 1);
        if let Some((lower_decl, _)) = scalar_declaration(clean, start, loop_open, &lower) {
            let mut live = lower_refs
                .iter()
                .copied()
                .filter(|r| !(lower_decl.0..lower_decl.1).contains(&r.0));
            if declarations_safe(part.body(), &lower)
                && !macro_mentions(clean, &lower)
                && !macro_mentions(&header, &lower)
                && live.next().is_some_and(|r| r.0 == span(hit, 3).0)
                && live.clone().all(|r| (region.0..region.1).contains(&r.0))
                && lower_refs.last().is_some_and(|&(_, end)| {
                    macros_safe(
                        source,
                        original_header,
                        &clean[span(hit, 3).0..end],
                        &[cs(&lower)],
                    )
                })
            {
                let mut both = changes.clone();
                both.extend(live.map(|(lo, hi)| (lo, hi, value.clone())));
                both.push((span(hit, 3).0, span(hit, 3).1, value.clone()));
                output.push((cs(FAMILY), edit(source, &both)));
            }
        }
        if direct_children.len() < 8 {
            let maximum = text(group(clean, hit, 1));
            if let Some(compare) = direct_compare_edits(
                clean, &header, start, stop, region, &maximum, &raw,
            ) {
                let mut combined = changes.clone();
                combined.extend(compare);
                direct_children.push((cs(DIRECT), edit(source, &combined)));
            }
        }
        output.push((cs(FAMILY), edit(source, &changes)));
    }
    output.extend(in_place_children);
    output.extend(scaled_children);
    output.extend(direct_children);
    output.extend(exchange_scaled_bounds(
        source, clean, original_header, &header, (start, stop), &parameter, &arms,
    ));
    output
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text as decode, tuple};
    if name != "reuse_mesh_header_face_bound.variants" {
        return None;
    }
    let [source, name, header] = args else {
        return None;
    };
    Some(list(
        &variants(&decode(source), &decode(name), &decode(header)),
        |(family, child)| tuple(&[s(family), s(child)]),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const BOUNDS: &str = "raw = a;
high = b;
if (high < raw) {
high = raw;
raw = b;
}
high = high >> 2;
lower = raw >> 2;
if (high >= 0x1771) {
lower = high;
}
if (lower < -0x3E8) {
high = lower;
}
emit(high, lower);";

    fn sample() -> String {
        format!(
            "void f(s32 *arg, s32 mode) {{
s32 *flags;
s32 *payload;
s32 count;
s32 a;
s32 b;
s32 raw;
s32 high;
s32 lower;
s32 otherLower;
flags = &status;
payload = arg + 1;
count = *arg;
*arg = count;
a = payload[0];
b = payload[1];
do {{
switch (mode) {{
case 3:
{{
{BOUNDS}
}}
break;
case 11:
{{
{}
}}
break;
}}
}} while (next());
}}\n",
            BOUNDS.replace("lower", "otherLower")
        )
    }

    fn children(source: &str, header: &str) -> Vec<String> {
        variants(&cs(source), &cs("f"), &cs(header))
            .into_iter()
            .map(|(_, child)| text(&child))
            .collect()
    }

    #[test]
    fn reuses_header_for_raw_and_scaled_bound_on_one_arm() {
        let result = children(&sample(), "");
        assert_eq!(result.len(), 4);
        assert!(result.iter().any(|out| {
            out.contains("union { s32 *meshHeader; s32 faceDepth; } active;")
                && out.contains("active.meshHeader = arg;")
                && out.contains("payload = active.meshHeader + 1;")
                && out.contains("active.faceDepth = active.faceDepth >> 2;")
                && out.contains("emit(high, active.faceDepth);")
                && out.contains("emit(high, otherLower);")
        }));
    }



    #[test]
    fn exchanges_the_scaled_bound_across_two_arms() {
        let old = sample()
            .replace("s32 raw;", "union { s32 *meshHeader; s32 faceDepth; } active;")
            .replace("flags = &status;", "flags = &status;\nactive.meshHeader = arg;")
            .replace("payload = arg + 1;", "payload = active.meshHeader + 1;")
            .replace("count = *arg;", "count = *active.meshHeader;")
            .replace("*arg = count;", "*active.meshHeader = count;")
            .replace("raw", "active.faceDepth")
            .replace("otherLower =", "active.faceDepth =")
            .replace("(otherLower <", "(active.faceDepth <")
            .replace("high = otherLower;", "high = active.faceDepth;")
            .replace("emit(high, otherLower);", "emit(high, active.faceDepth);");
        let candidates = variants(&cs(&old), &cs("f"), &[]);
        let swaps: Vec<_> = candidates.iter().filter(|(name, _)| text(name) == EXCHANGE_SCALED).collect();
        assert_eq!(swaps.len(), 1);
        let changed = text(&swaps[0].1);
        let (first, second) = changed.split_once("case 11:").unwrap();
        assert!(first.contains("active.faceDepth = active.faceDepth >> 2;"));
        assert!(first.contains("emit(high, active.faceDepth);"));
        assert!(second.contains("lower = active.faceDepth >> 2;"));
        assert!(second.contains("emit(high, lower);"));
        let live = old.replacen(
            "emit(high, lower);",
            "emit(high, lower);\nemit(high, active.faceDepth);",
            1,
        );
        assert!(!variants(&cs(&live), &cs("f"), &[])
            .iter().any(|(name, _)| text(name) == EXCHANGE_SCALED));
    }

    #[test]
    fn reuses_the_bound_and_compares_the_current_maximum() {
        let repeated = BOUNDS.replacen(
            "high = b;\nif (high < raw) {\nhigh = raw;\nraw = b;\n}",
            "high = b;\ncompare = high < third;\nif (high < raw) {\nhigh = raw;\nraw = b;\ncompare = high < third;\n}\nif (compare != 0) {\nhigh = third;\n}",
            1,
        );
        let original = sample()
            .replacen("s32 raw;", "s32 raw;\ns32 third;\ns32 compare;", 1)
            .replacen("b = payload[1];", "b = payload[1];\nthird = payload[2];", 1)
            .replacen(BOUNDS, &repeated, 1);
        let result = variants(&cs(&original), &cs("f"), &[]);
        let direct: Vec<_> = result.iter().filter(|(name, _)| text(name) == DIRECT).collect();
        assert_eq!(direct.len(), 1);
        let child = text(&direct[0].1);
        assert!(child.contains("if (high < third) {\nhigh = third;"));
        assert!(child.contains("lower = active.faceDepth >> 2;"));
        assert!(!child.contains("compare = high < third;"));
        assert!(!child.contains("if (compare != 0)"));

        let live = original.replacen("emit(high, lower);", "emit(compare, lower);", 1);
        let result = variants(&cs(&live), &cs("f"), &[]);
        assert!(!result.iter().any(|(name, _)| text(name) == DIRECT));
    }

    #[test]
    fn registry_runs_the_repair_with_wire_encoded_c() {
        let original = sample();
        let context = crate::registry::Context::new(&original, "f");
        let children = crate::registry::run(FAMILY, &context).expect("registered repair");
        assert!(children.iter().any(|(_, source)| {
            source.contains("active.faceDepth = active.faceDepth >> 2;")
                && source.contains("payload = active.meshHeader + 1;")
        }));
    }

    #[test]
    fn reuses_the_existing_carrier_in_another_arm() {
        let first = children(&sample(), "")
            .into_iter()
            .find(|out| {
                out.contains("emit(high, active.faceDepth);")
                    && out.contains("emit(high, otherLower);")
            })
            .unwrap();
        let second = children(&first, "");
        assert_eq!(second.len(), 2);
        assert!(second.iter().any(|out| {
            out.matches("union { s32 *meshHeader; s32 faceDepth; } active;")
                .count()
                == 1
                && out.contains("otherLower = active.faceDepth >> 2;")
                && out.contains("emit(high, otherLower);")
        }));
    }

    #[test]
    fn rejects_live_pointers_and_raw_bounds_across_arms() {
        let base = sample();
        for transformed in [
            base.replace("emit(high, lower);", "emit(high, *arg);"),
            base.replace("emit(high, lower);", "emit(high, *payload);\nkeep(&arg);"),
            base.replace("} while (next());", "} while (next());\nemit(high, raw);"),
            base.replacen("raw = a;", "if (mode) goto useBound;\nraw = a;", 1)
                .replacen("emit(high, lower);", "useBound:\nemit(high, lower);", 1),
            base.replace("flags = &status;", "if (mode)\nflags = &status;\nresume:"),
        ] {
            assert!(children(&transformed, "").is_empty(), "{transformed}");
        }
        assert!(children(&base, "#define raw shared.raw\n").is_empty());
    }

    #[test]
    fn handles_unbraced_arms_inside_a_guarded_loop() {
        let base = sample()
            .replace("do {\nswitch (mode)", "if (mode) {\ndo {\nswitch (mode)")
            .replace("case 3:\n{", "case 3:\nif (mode > 0) {")
            .replace("} while (next());", "} while (next());\n}");
        assert!(children(&base, "")
            .iter()
            .any(|child| { child.contains("emit(high, active.faceDepth);\n}\nbreak;\ncase 11:") }));
    }

    #[test]
    fn reuses_the_header_for_a_bound_scaled_in_its_own_storage() {
        let base = children(&sample(), "")
            .into_iter()
            .find(|out| out.contains("emit(high, active.faceDepth);"))
            .unwrap()
            .replace("otherLower = raw >> 2;", "raw = raw >> 2;")
            .replace("otherLower = high;", "raw = high;")
            .replace("if (otherLower <", "if (raw <")
            .replace("high = otherLower;", "high = raw;")
            .replace("emit(high, otherLower);", "emit(high, raw);");
        let results = variants(&cs(&base), &cs("f"), &[]);
        let [child, scaled] = results.as_slice() else {
            panic!("expected both in-place and scaled children");
        };
        assert_eq!(child.0, cs(IN_PLACE));
        assert_eq!(scaled.0, cs(SCALED));
        let staged = text(&scaled.1);
        assert!(staged.contains("raw = a;\nhigh = b;"));
        assert!(staged.contains("active.faceDepth = raw >> 2;"));
        assert!(staged.contains("emit(high, active.faceDepth);"));
        assert_eq!(
            text(&child.1)
                .matches("active.faceDepth = active.faceDepth >> 2;")
                .count(),
            2
        );
        for source in [
            base.replace("emit(high, raw);", "emit(high, raw + active.faceDepth);"),
            base.replace(
                "} while (next());",
                "} while (next());\nemit(high, active.faceDepth);",
            ),
        ] {
            assert!(children(&source, "").is_empty());
        }
    }

    #[test]
    fn retains_a_scaled_bound_that_is_read_outside_its_arm() {
        let base = sample().replace("} while (next());", "} while (next());\nemit(high, lower);");
        let out = children(&base, "");
        assert!(out
            .iter()
            .any(|child| child.contains("lower = active.faceDepth >> 2;")));
        assert!(!out
            .iter()
            .any(|child| child.contains("emit(high, active.faceDepth);\n}\nbreak;\ncase 11")));
    }
}
