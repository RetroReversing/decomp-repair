//! Match a sibling switch arm's seeded lower and upper bounds and reuse its lower carrier.
use super::c_scan::enclosing_block;
use super::csource::blank;
use super::equal_value_flow::macros_safe;
use super::integer_repair_support::{edit, view, view_cached, View, IDENT, NUMBER};
use super::loaded_byte_repairs::{complex_declarator, declarators};
use super::pattern_repairs::{finditer, group, re, re_m, span, Edit};
use super::reuse_disjoint_color_scalar::{arm_at, initialized_region, jumps_stay_in_arm, Scope};
use super::reuse_mesh_header_face_bound::case_ranges;
use super::{cs, RustRepairMeta};
use std::collections::BTreeSet;

const FAMILY: &str = "align_peer_clip_bounds";
type Text = Vec<char>;
type Span = (usize, usize);

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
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

fn references(part: &View, name: &str) -> Vec<Span> {
    let name = name.replace('.', r"\.");
    finditer(
        &re(&format!(r"\b{name}\b")),
        &part.clean,
        part.opening + 1,
        part.end,
    )
    .iter()
    .map(|m| span(m, 0))
    .collect()
}

fn local_binding(part: &View, name: &str, kind: &str) -> Option<Span> {
    let decl = re_m(&format!(r"^[ \t]*{kind}[ \t]+({name})[ \t]*;"));
    let declarations = finditer(&decl, &part.clean, part.opening + 1, part.end);
    let [decl] = declarations.as_slice() else {
        return None;
    };
    let at = span(decl, 1);
    let body = part.body();
    let name = cs(name);
    (enclosing_block(&part.clean, at.0 as isize, part.opening as isize)
        == Some(part.opening as isize)
        && declarators(body, &name) == [at.0 - part.opening - 1]
        && !complex_declarator(body, &name)
        && !address_taken(body, &text(&name)))
    .then_some(at)
}

fn address_taken(body: &[char], name: &str) -> bool {
    re(&format!(r"(?<!&)&(?!&)\s*(?:\(\s*)*{name}\b"))
        .search(body, 0)
        .is_some()
}

#[derive(Clone)]
struct Clip {
    arm: Scope,
    seed: Span,
    low: String,
    first: String,
    high: String,
    second: String,
    profile: Vec<String>,
    end: usize,
}

fn clips(part: &View, arms: &[Scope], reversed: bool) -> Vec<Clip> {
    let low = if reversed {
        format!(r"{IDENT}\.{IDENT}")
    } else {
        IDENT.to_owned()
    };
    let seed = if reversed {
        re_m(&format!(
            r"^([ \t]*)({low})\s*=\s*({IDENT})\s*;\s*({IDENT})\s*=\s*({IDENT})\s*;\s*if\s*\(\s*\5\s*<\s*\3\s*\)\s*\{{\s*\2\s*=\s*\5\s*;\s*\4\s*=\s*\3\s*;\s*\}}"
        ))
    } else {
        re_m(&format!(
            r"^([ \t]*)({low})\s*=\s*({IDENT})\s*;\s*({IDENT})\s*=\s*({IDENT})\s*;\s*if\s*\(\s*\4\s*<\s*\2\s*\)\s*\{{\s*\4\s*=\s*\2\s*;\s*\2\s*=\s*\5\s*;\s*\}}"
        ))
    };
    let clean = &part.clean;
    finditer(&seed, clean, part.opening + 1, part.end)
        .iter()
        .filter_map(|hit| {
            let seed = span(hit, 0);
            let arm = arm_at(arms, seed.0)?;
            let low = text(group(clean, hit, 2));
            let high = text(group(clean, hit, 4));
            let (first, second) = if reversed { (5, 3) } else { (3, 5) };
            let first = text(group(clean, hit, first));
            let second = text(group(clean, hit, second));
            let low_token = low.replace('.', r"\.");
            let tail = re(&format!(
                r"(?x)^\s*if\s*\(\s*{high}\s*<\s*({IDENT})\s*\)\s*\{{\s*{high}\s*=\s*\1\s*;\s*\}}\s*
                 else\s+if\s*\(\s*\1\s*<\s*{low_token}\s*\)\s*\{{\s*{low_token}\s*=\s*\1\s*;\s*\}}\s*
                 {high}\s*=\s*{high}\s*>>\s*({NUMBER})\s*;\s*
                 {low_token}\s*=\s*{low_token}\s*>>\s*\2\s*;\s*
                 if\s*\(\s*{high}\s*>=\s*({NUMBER})\s*\)\s*\{{\s*{low_token}\s*=\s*{high}\s*;\s*\}}\s*
                 if\s*\(\s*{low_token}\s*<\s*(-{NUMBER})\s*\)\s*\{{\s*{high}\s*=\s*{low_token}\s*;\s*\}}\s*
                 if\s*\(\s*\(\s*{IDENT}\s*<\s*{high}\s*\)\s*&&\s*\(\s*{low_token}\s*<\s*{IDENT}\s*\)\s*\)"
            ));
            let rest = &clean[seed.1..arm.1];
            let matched = tail.search(rest, 0)?;
            let third = text(group(rest, &matched, 1));
            let low_base = low.split('.').next()?;
            let names = [low_base, &high, &first, &second, &third];
            if names.into_iter().collect::<BTreeSet<_>>().len() != names.len()
                || [&first, &second, &third].iter().any(|name| local_binding(part, name, r"s(?:16|32)").is_none())
                || local_binding(part, &high, "s32").is_none()
                || part.source[seed.0..seed.1] != clean[seed.0..seed.1]
            {
                return None;
            }
            let profile = [2, 3, 4].map(|i| text(group(rest, &matched, i))).to_vec();
            let end = seed.1 + span(&matched, 0).1;
            Some(Clip { arm, seed, low, first, high, second, profile, end })
        })
        .collect()
}

fn live_regions(
    part: &View,
    arms: &[Scope],
    refs: &[Span],
    name: &str,
    switch: usize,
) -> Option<Vec<Span>> {
    let clean = &part.clean;
    let assignment = re(&format!(
        r"^{}[ \t]*=[ \t]*{IDENT}[ \t]*;",
        name.replace('.', r"\.")
    ));
    let mut occupied = 0;
    let mut regions = Vec::new();
    for &arm in arms.iter().filter(|arm| arm.2 == switch) {
        let in_arm: Vec<_> = refs
            .iter()
            .filter(|r| (arm.0..arm.1).contains(&r.0))
            .collect();
        let (Some(first), Some(last)) = (in_arm.first(), in_arm.last()) else {
            continue;
        };
        if assignment.search(&clean[first.0..arm.1], 0).is_none() {
            return None;
        }
        regions.push(initialized_region(clean, arm, first.0, last.0)?);
        occupied += in_arm.len();
    }
    (occupied == refs.len()).then_some(regions)
}

fn reuse(part: &View, arms: &[Scope], peer: &Clip, target: &Clip, header: &[char]) -> Option<Text> {
    let clean = &part.clean;
    let donor_decl = local_binding(part, &peer.low, "s32")?;
    let (base, member) = target.low.split_once('.')?;
    let aggregate = re_m(&format!(
        r"^[ \t]*(?:union|struct)\s*\{{([^{{}}]*)\}}\s*({base})\s*;"
    ));
    let bindings = finditer(&aggregate, clean, part.opening + 1, part.end);
    let [binding] = bindings.as_slice() else {
        return None;
    };
    let decl = span(binding, 2);
    let fields = group(clean, binding, 1);
    let member_decl = re(&format!(r"(?:^|;)\s*s32\s+{member}\s*;"));
    if enclosing_block(clean, decl.0 as isize, part.opening as isize) != Some(part.opening as isize)
        || member_decl.search(fields, 0).is_none()
        || re(r"\b(?:volatile|_Atomic)\b").search(fields, 0).is_some()
        || !declarators(part.body(), &cs(base)).is_empty()
        || complex_declarator(part.body(), &cs(base))
        || address_taken(part.body(), base)
    {
        return None;
    }
    let field_refs = references(part, &target.low);
    let field_starts: BTreeSet<_> = field_refs.iter().map(|r| r.0).collect();
    let base_access = re(&format!(r"^{base}\.{IDENT}\b"));
    if references(part, base).iter().any(|&(at, _)| {
        at != decl.0
            && (base_access.search(&clean[at..part.end], 0).is_none()
                || (at >= target.arm.2 && !field_starts.contains(&at)))
    }) {
        return None;
    }
    let donor_refs: Vec<_> = references(part, &peer.low)
        .into_iter()
        .filter(|&r| r != donor_decl)
        .collect();
    if donor_refs
        .iter()
        .any(|r| (target.arm.0..target.arm.1).contains(&r.0))
        || field_refs.iter().any(|r| {
            (target.arm.0..target.arm.1).contains(&r.0)
                && !(target.seed.0..target.end).contains(&r.0)
        })
    {
        return None;
    }
    let mut regions = live_regions(part, arms, &donor_refs, &peer.low, target.arm.2)?;
    regions.extend(live_regions(
        part,
        arms,
        &field_refs,
        &target.low,
        target.arm.2,
    )?);
    let involved: BTreeSet<_> = arms
        .iter()
        .copied()
        .filter(|arm| regions.iter().any(|r| (arm.0..arm.1).contains(&r.0)) && *arm != target.arm)
        .collect();
    let names = [
        &*peer.low,
        base,
        member,
        &*target.high,
        &*target.first,
        &*target.second,
    ];
    let unsafe_macro = re_m(&format!(
        r"^[ \t]*#[ \t]*define[^\n]*(?:##|\b(?:goto|case|default|setjmp|longjmp|asm|__asm__?|{})\b)",
        names.join("|")
    ));
    let context = text(&blank(&[&clean[..part.opening], &['\n'], header].concat()))
        .replace("\\\r\n", "")
        .replace("\\\n", "");
    let names = names.map(cs);
    let bounds_text: Text = regions
        .iter()
        .flat_map(|&(start, stop)| {
            let last = donor_refs
                .iter()
                .chain(&field_refs)
                .filter(|r| (start..stop).contains(&r.0))
                .map(|r| r.1)
                .max()
                .unwrap_or(start);
            clean[start..last].iter().copied().chain(['\n'])
        })
        .collect();
    if unsafe_macro.search(&cs(&context), 0).is_some()
        || !macros_safe(&part.source, header, &bounds_text, &names)
        || !jumps_stay_in_arm(
            clean,
            part.opening,
            part.end,
            arms,
            &involved,
            target.arm,
            &regions,
        )
    {
        return None;
    }
    let (start, stop) = target.seed;
    let indent: String = clean[start..stop]
        .iter()
        .take_while(|c| matches!(c, ' ' | '\t'))
        .collect();
    let (low, high, first, second) = (&peer.low, &target.high, &target.first, &target.second);
    let replacement = format!(
        "{indent}{low} = {first};\n{indent}{high} = {second};\n{indent}if ({high} < {low}) {{\n{indent}{high} = {low};\n{indent}{low} = {second};\n{indent}}}"
    );
    let mut changes: Vec<Edit> = field_refs
        .into_iter()
        .filter(|r| (stop..target.end).contains(&r.0))
        .map(|(lo, hi)| (lo, hi, cs(low)))
        .collect();
    changes.push((start, stop, cs(&replacement)));
    Some(edit(&part.source, &changes))
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let (arms, donors, targets) = view_cached(&part, FAMILY, || {
        let arms = case_ranges(&part.clean, part.opening, part.end);
        let targets = clips(&part, &arms, true);
        let donors = if targets.is_empty() {
            Vec::new()
        } else {
            clips(&part, &arms, false)
        };
        (arms, donors, targets)
    });
    let mut result = Vec::new();
    for target in &targets {
        let mut seen = BTreeSet::new();
        for peer in &donors {
            if peer.arm.2 == target.arm.2
                && peer.arm != target.arm
                && peer.profile == target.profile
                && seen.insert(&peer.low)
            {
                if let Some(child) = reuse(&part, &arms, peer, target, header) {
                    result.push((cs(FAMILY), child));
                    if result.len() == 8 {
                        return result;
                    }
                }
            }
        }
    }
    result
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    if name != "align_peer_clip_bounds.variants" {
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

    const SAMPLE: &str = "void f(int mode) {
s32 lower;
s32 upperA;
s32 upperB;
s16 a;
s16 b;
s32 c;
s32 limitA;
s32 limitB;
union { s32 *input; s32 clip; } scratch;
scratch.input = get_input();
visit(*scratch.input);
switch (mode) {
case 1:
{
a = read_a();
b = read_b();
c = read_c();
lower = a;
upperA = b;
if (upperA < lower) {
upperA = lower;
lower = b;
}
if (upperA < c) {
upperA = c;
} else if (c < lower) {
lower = c;
}
upperA = upperA >> 2;
lower = lower >> 2;
if (upperA >= 30) {
lower = upperA;
}
if (lower < -4) {
upperA = lower;
}
if ((limitA < upperA) && (lower < limitB)) {
emit_a();
}
}
break;
case 3:
{
a = read_d();
b = read_e();
c = read_f();
scratch.clip = b;
upperB = a;
if (a < b) {
scratch.clip = a;
upperB = b;
}
if (upperB < c) {
upperB = c;
} else if (c < scratch.clip) {
scratch.clip = c;
}
upperB = upperB >> 2;
scratch.clip = scratch.clip >> 2;
if (upperB >= 30) {
scratch.clip = upperB;
}
if (scratch.clip < -4) {
upperB = scratch.clip;
}
if ((limitA < upperB) && (scratch.clip < limitB)) {
emit_b();
}
}
break;
}
}";

    #[test]
    fn aligns_the_reversed_seed_and_uses_the_peers_lower_bound() {
        let children = variants(&cs(SAMPLE), &cs("f"), &[]);
        assert_eq!(children.len(), 1);
        let replacement = text(&children[0].1);
        assert!(replacement.contains(
            "lower = a;\nupperB = b;\nif (upperB < lower) {\nupperB = lower;\nlower = b;\n}"
        ));
        assert!(replacement.contains("if ((limitA < upperB) && (lower < limitB))"));
        assert!(!replacement.contains("scratch.clip"));
        assert!(replacement.contains("visit(*scratch.input);"));
    }

    #[test]
    fn decodes_the_registrys_wire_arguments() {
        use crate::value::Value;
        let source = Value::str(SAMPLE).to_wire();
        let name = Value::str("f").to_wire();
        let header = Value::str("").to_wire();
        let response = dispatch(
            "align_peer_clip_bounds.variants",
            &[&source, &name, &header],
        )
        .unwrap();
        let answer = Value::parse_wire(&response).unwrap();
        let [child] = answer.items().unwrap() else {
            panic!("expected one registry child");
        };
        let [Value::Str(family), Value::Str(c)] = child.items().unwrap() else {
            panic!("expected a labelled C proposal");
        };
        assert_eq!(family, FAMILY);
        assert!(c.contains("lower = a;\nupperB = b;"));
    }

    #[test]
    fn rejects_escape_cross_arm_entry_shadowing_and_live_union_reads() {
        for (before, after) in [
            ("emit_b();", "emit_b();\nobserve(scratch.clip);"),
            ("emit_b();", "emit_b();\nobserve(*scratch.input);"),
            ("visit(*scratch.input);", "visit(&scratch);"),
            ("emit_a();", "emit_a();\ngoto arrived;"),
            ("emit_b();", "emit_b();\nobserve(lower);"),
            ("s32 clip;", "volatile s32 clip;"),
            ("s32 upperB;", "u16 upperB;"),
            ("case 3:\n{", "case 3:\n{\nunsigned int lower;"),
        ] {
            let source = SAMPLE
                .replace(before, after)
                .replace("emit_b();", "arrived: emit_b();");
            assert!(variants(&cs(&source), &cs("f"), &[]).is_empty(), "{after}");
        }
        assert!(variants(&cs(SAMPLE), &cs("f"), &cs("#define lower other")).is_empty());
    }

    #[test]
    fn requires_the_same_clip_and_shift_limits_in_the_sibling() {
        let source = SAMPLE.replace("upperB >= 30", "upperB >= 31");
        assert!(variants(&cs(&source), &cs("f"), &[]).is_empty());
    }
}
