//! Share the bounded third texture T coordinate across disjoint draw arms.
use super::c_scan::enclosing_block;
use super::integer_abi::scalar;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{contains, finditer, group, re, re_m, span, Edit};
use super::reuse_disjoint_color_scalar::{
    initialized_region, jumps_stay_in_arm, switch_arms, Scope,
};
use super::{cs, RustRepairMeta};
use std::collections::BTreeSet;

const FAMILY: &str = "reuse_projected_third_texture_t";
const FIELD: &str =
    "#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))";
type Span = (usize, usize);
type Text = Vec<char>;
type Match = Vec<Option<usize>>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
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
    if !contains(source, "u8 *, 5)") || !contains(source, "& 0xFF") {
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
