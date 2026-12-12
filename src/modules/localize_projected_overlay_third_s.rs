//! Keep a bounded texture S coordinate local to the overlay's vertex run.
//! One arm may reuse its primary-pass halfword even though sibling arms
//! carry the same overlay coordinate separately. A separated coordinate can
//! also use the native pass's corresponding halfword when the lifetimes are
//! disjoint, including when the primary pass reads it before the overlay.
use std::collections::BTreeSet;

use super::c_scan::enclosing_block;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close, contains, finditer, group, re, re_m, span};
use super::reuse_disjoint_color_scalar::{initialized_region, jumps_stay_in_arm, switch_arms};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "localize_projected_overlay_third_s";
type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 127,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn spelling(chars: &[char]) -> String {
    chars.iter().collect()
}

// A source vertex with the same x/y loads also identifies the corresponding S
// store in a native arm, even when its depth store moves between those writes.
#[allow(clippy::too_many_arguments)]
fn shared_native_s(
    clean: &[char],
    start: usize,
    end: usize,
    arms: &[(usize, usize, usize)],
    arm: (usize, usize, usize),
    current: &str,
    store_pos: usize,
    current_life: (usize, usize),
    primary_pass: bool,
) -> Option<String> {
    let destination = if primary_pass {
        format!(r"\*\(s16 \*\)\(\(u8 \*\){IDENT} \+ 8\)")
    } else {
        format!(r"{IDENT}->s")
    };
    let local = re_m(&format!(
        r"^[ \t]*\*\(s16 \*\)({IDENT}) = \(u16\) \(u16\) ({IDENT})->x;\r?\n[ \t]*{IDENT}->y = \(s16\) -\(s16\) \(u16\) {IDENT}->y;\r?\n(?:[^\n]*\n){{0,3}}?[ \t]*{destination} = ({current});\r?$"
    ));
    let current_sites = finditer(&local, clean, arm.0, arm.1);
    let [current_site] = current_sites.as_slice() else {
        return None;
    };
    if span(current_site, 3).0 != store_pos {
        return None;
    }
    let point = spelling(group(clean, current_site, 2));
    let writer = spelling(group(clean, current_site, 1));
    let coordinates = format!(
        r"^[ \t]*\*\(s16 \*\){writer} = \(u16\) \(u16\) {point}->x;\r?\n[ \t]*{writer}->y = \(s16\) -\(s16\) \(u16\) {point}->y;\r?\n(?:[^\n]*\n){{0,3}}?[ \t]*"
    );
    let output = re_m(&format!(
        r"{coordinates}{writer}->s = \(s16\) ({IDENT});\r?$"
    ));
    let switch_end = close(clean, arm.2, '{', '}')?;
    let mut stores = finditer(&output, clean, arm.2, switch_end);
    let mut donors = stores.iter().map(|store| spelling(group(clean, store, 1)));
    let carrier = donors.next()?;
    if stores.len() < 2 || donors.any(|value| value != carrier) {
        return None;
    }
    let existing_projection = re_m(&format!(
        r"{coordinates}(?:{writer}->s|\*\(s16 \*\)\(\(u8 \*\){writer} \+ 8\)) = ({carrier});\r?$"
    ));
    stores.extend(finditer(&existing_projection, clean, arm.2, switch_end));
    stores.sort_by_key(|store| span(store, 1).0);
    let declaration = re_m(&format!(r"^[ \t]*s16 {carrier};\r?$"));
    let token = re(&format!(r"\b{carrier}\b"));
    let declarations = finditer(&declaration, clean, start, arm.0);
    let [decl] = declarations.as_slice() else {
        return None;
    };
    let declaration_start = span(decl, 0).0;
    if enclosing_block(clean, declaration_start as isize, start as isize) != Some(start as isize)
        || finditer(&token, clean, start, end).len() != 1 + 2 * stores.len()
    {
        return None;
    }
    let capture = re_m(&format!(
        r"^[ \t]*({carrier}) = (?:\(\({IDENT} >> 8\) \* 0x10\)|M2C_FIELD\({IDENT}, u8 \*, 4\) \* 0x10);\r?$"
    ));
    let reads = finditer(&capture, clean, arm.2, switch_end);
    if stores.len() != reads.len() {
        return None;
    }

    let mut used = BTreeSet::new();
    let mut regions = vec![(current_life.0, store_pos + 1)];
    for (read, store) in reads.iter().zip(&stores) {
        let write = span(read, 1).0;
        let load = span(store, 1).0;
        let same_arm = (arm.0..arm.1).contains(&write);
        if write >= load || (same_arm && (write <= store_pos && load >= current_life.0)) {
            return None;
        }
        // An unbraced case can still have a scoped loop that initializes its
        // texture coordinate before drawing. Validate that loop directly.
        let block = enclosing_block(clean, write as isize, arm.2 as isize)? as usize;
        let block_end = close(clean, block, '{', '}')?;
        if block == arm.2 || load >= block_end {
            return None;
        }
        initialized_region(clean, (block, block_end, arm.2), write, load)?;
        regions.push((write, load + 1));
        if let Some(other) = arms.iter().find(|other| other.0 < write && write < other.1) {
            used.insert(*other);
        }
    }
    if !jumps_stay_in_arm(clean, start, end, arms, &used, arm, &regions) {
        return None;
    }
    Some(carrier)
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    if !contains(source, "u8 *, 4) * 0x10") || !contains(source, " != 0x60) {") {
        return vec![];
    }
    let Some(function) = view(source, name) else {
        return vec![];
    };
    let clean = &function.clean;
    let (start, end) = (function.opening, function.end);
    let Some(arms) = switch_arms(clean, start, end) else {
        return vec![];
    };
    let labels = re_m(r"^[ \t]*case[ \t]+([0-9]+):");
    let condition = re_m(&format!(r"^[ \t]*if \({IDENT} != 0x60\) \{{\r?$"));
    let loop_start = re_m(r"^[ \t]*do \{\r?\n");
    let capture = re_m(&format!(
        r"^[ \t]*({IDENT}) = M2C_FIELD\(({IDENT}), u8 \*, 4\) \* 0x10;\r?$"
    ));
    let parsed_labels = finditer(&labels, clean, start, end);
    let mut candidates = Vec::new();

    for &arm in &arms {
        let loops = finditer(&loop_start, clean, arm.0, arm.1);
        let Some(first_loop) = loops.first() else {
            continue;
        };
        let insertion = span(first_loop, 0).1;
        let Some(loop_open) = clean[..insertion].iter().rposition(|&ch| ch == '{') else {
            continue;
        };
        let Some(loop_close) = close(clean, loop_open, '{', '}') else {
            continue;
        };
        let captures = finditer(&capture, clean, insertion, loop_close);
        if captures.len() != 2 || group(clean, &captures[0], 2) != group(clean, &captures[1], 2) {
            continue;
        }
        let base_capture = span(&captures[0], 1);
        let overlay_capture = span(&captures[1], 1);
        let bound = finditer(&condition, clean, base_capture.1, overlay_capture.0);
        let Some(guard) = bound.iter().rev().find(|guard| {
            let open = span(guard, 0).1;
            let next = clean[..open].iter().rposition(|&ch| ch == '{');
            next.and_then(|at| close(clean, at, '{', '}'))
                .is_some_and(|close| close > overlay_capture.1)
        }) else {
            continue;
        };
        let primary = spelling(group(clean, &captures[0], 1));
        let overlay = spelling(group(clean, &captures[1], 1));
        let store = re_m(&format!(r"^[ \t]*{IDENT}->s = ({overlay});\r?$"));
        let stores = finditer(&store, clean, overlay_capture.1, loop_close);
        let [written] = stores.as_slice() else {
            continue;
        };
        let overlay_store = span(written, 1);
        let Some(life) = initialized_region(clean, arm, overlay_capture.0, overlay_store.0) else {
            continue;
        };
        let guard_pos = span(guard, 0).0;
        let output = re_m(&format!(
            r"^[ \t]*\*\(s16 \*\)\(\(u8 \*\){IDENT} \+ 8\) = ({primary});\r?$"
        ));
        let base_stores = finditer(&output, clean, base_capture.1, guard_pos);
        let [base_store] = base_stores.as_slice() else {
            continue;
        };
        let base_store = span(base_store, 1);
        let base_site = initialized_region(clean, arm, base_capture.0, base_store.0)
            .map(|region| (base_capture, base_store, region));
        candidates.push((
            arm,
            primary,
            overlay,
            insertion,
            overlay_capture,
            overlay_store,
            life,
            base_site,
        ));
    }

    let mut out = Vec::new();
    for (arm, primary, overlay, insertion, a, b, life, base_site) in &candidates {
        let local = |symbol: &str| re_m(&format!(r"^[ \t]*s16 {symbol};\r?$"));
        let sibling = candidates
            .iter()
            .any(|(other, root, distinct, _, capture, _, _, _)| {
                other.2 == arm.2
                    && other.0 != arm.0
                    && root == primary
                    && distinct != root
                    && finditer(&local(distinct), clean, other.0, capture.0).len() == 1
            });
        if sibling && overlay != primary && overlay.starts_with("overlayThirdS") {
            let declaration = re_m(&format!(r"^[ \t]*s16 {overlay};\r?\n"));
            let declarations = finditer(&declaration, clean, *insertion, a.0);
            let token = re(&format!(r"\b{overlay}\b"));
            if let [decl] = declarations.as_slice() {
                if finditer(&token, clean, arm.0, arm.1).len() == 3 {
                    if let Some(carrier) =
                        shared_native_s(clean, start, end, &arms, *arm, overlay, b.0, *life, false)
                    {
                        let (lo, hi) = span(decl, 0);
                        out.push((
                            cs(FAMILY),
                            edit(
                                source,
                                &[
                                    (lo, hi, vec![]),
                                    (a.0, a.1, cs(&carrier)),
                                    (b.0, b.1, cs(&carrier)),
                                ],
                            ),
                        ));
                    }
                }
            }
        }
        let same_switch = candidates
            .iter()
            .any(|(other, ..)| other.2 == arm.2 && other.0 != arm.0);
        let kind = re_m(&format!(r"^[ \t]*[su]16 {primary};\r?$"));
        let halfword = finditer(&kind, clean, start, arm.0).len() == 1;
        if same_switch && halfword && overlay != primary {
            if let Some((write, read, region)) = base_site {
                let token = re(&format!(r"\b{primary}\b"));
                if finditer(&token, clean, arm.0, arm.1).len() == 2 {
                    if let Some(carrier) = shared_native_s(
                        clean, start, end, &arms, *arm, primary, read.0, *region, true,
                    ) {
                        out.push((
                            cs(FAMILY),
                            edit(
                                source,
                                &[
                                    (write.0, write.1, cs(&carrier)),
                                    (read.0, read.1, cs(&carrier)),
                                ],
                            ),
                        ));
                    }
                }
            }
        }
        if !sibling
            || overlay != primary
            || finditer(&re(&format!(r"\b{primary}\b")), clean, arm.0, arm.1).len() != 4
        {
            continue;
        }
        if !halfword
            || !jumps_stay_in_arm(clean, start, end, &arms, &BTreeSet::new(), *arm, &[*life])
        {
            continue;
        }
        let Some(label) = parsed_labels
            .iter()
            .rev()
            .find(|hit| span(hit, 0).1 < arm.0)
        else {
            continue;
        };
        let suffix = spelling(group(clean, label, 1));
        let variable = format!("overlayThirdS{suffix}");
        if contains(clean, &variable) {
            continue;
        }
        let declaration = format!("s16 {variable};\n");
        out.push((
            cs(FAMILY),
            edit(
                source,
                &[
                    (*insertion, *insertion, cs(&declaration)),
                    (a.0, a.1, cs(&variable)),
                    (b.0, b.1, cs(&variable)),
                ],
            ),
        ));
        if out.len() >= 4 {
            break;
        }
    }
    out
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    if name != "localize_projected_overlay_third_s.variants" {
        return None;
    }
    Some(list(
        &variants(&text(args[0]), &text(args[1])),
        |(family, source)| tuple(&[s(family), s(source)]),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = concat!(
        "void f(int kind) {\nu16 third;\nswitch (kind) {\n",
        "case 12:\n{\ndo {\nthird = M2C_FIELD(uv, u8 *, 4) * 0x10;\n",
        "*(s16 *)((u8 *)out + 8) = third;\nif (mode != 0x60) {\n",
        "third = M2C_FIELD(uv, u8 *, 4) * 0x10;\nout->s = third;\n}\n",
        "} while (more);\n}\nbreak;\n",
        "case 14:\n{\ndo {\ns16 overlayS;\nthird = M2C_FIELD(uv, u8 *, 4) * 0x10;\n",
        "*(s16 *)((u8 *)out + 8) = third;\nif (mode != 0x60) {\n",
        "overlayS = M2C_FIELD(uv, u8 *, 4) * 0x10;\nout->s = overlayS;\n}\n",
        "} while (more);\n}\nbreak;\n}\n}"
    );

    #[test]
    fn gives_only_the_overlay_its_own_halfword() {
        let children = variants(&cs(SOURCE), &cs("f"));
        assert_eq!(children.len(), 1);
        let child = spelling(&children[0].1);
        assert!(child.contains("do {\ns16 overlayThirdS12;\n"));
        assert!(child.contains(
            "overlayThirdS12 = M2C_FIELD(uv, u8 *, 4) * 0x10;\nout->s = overlayThirdS12;"
        ));
        assert_eq!(child.matches("*(s16 *)((u8 *)out + 8) = third;").count(), 2);
    }

    #[test]
    fn requires_a_sibling_and_rejects_an_additional_use() {
        let no_sibling = SOURCE.replace("s16 overlayS;", "");
        let extra_use = SOURCE.replacen("out->s = third;", "use(third); out->s = third;", 1);
        assert!(variants(&cs(&no_sibling), &cs("f")).is_empty());
        assert!(variants(&cs(&extra_use), &cs("f")).is_empty());
    }
    #[test]
    fn reuses_a_native_halfword_only_after_checking_all_its_uses() {
        let vertex =
            "*(s16 *)out = (u16) (u16) vertex->x;\nout->y = (s16) -(s16) (u16) vertex->y;\n";
        let head = "void f(int kind) {\nu16 third;\ns16 nativeS;\nswitch (kind) {\n";
        let native = format!(
            "do {{\nnativeS = ((word >> 8) * 0x10);\n{vertex}out->s = (s16) nativeS;\n}} while (more);\n"
        );
        let source = SOURCE
            .replace(
                "void f(int kind) {\nu16 third;\nswitch (kind) {\n",
                &format!("{head}case 1:\n{{\n{native}}}\nbreak;\ncase 2:\n{native}break;\n"),
            )
            .replace("case 12:\n{\ndo {\n", "case 12:\n{\ndo {\ns16 overlayThirdS12;\n")
            .replace(
                "third = M2C_FIELD(uv, u8 *, 4) * 0x10;\nout->s = third;",
                &format!("overlayThirdS12 = M2C_FIELD(uv, u8 *, 4) * 0x10;\n{vertex}out->s = overlayThirdS12;"),
            );
        let children = variants(&cs(&source), &cs("f"));
        assert_eq!(children.len(), 1);
        let child = spelling(&children[0].1);
        assert!(child.contains("nativeS = M2C_FIELD(uv, u8 *, 4) * 0x10;"));
        assert!(!child.contains("s16 overlayThirdS12;"));
        let before = "*(s16 *)((u8 *)out + 8) = third;";
        let after = "*(s16 *)((u8 *)out + 8) = nativeS;";
        let primary = source.replacen(before, &format!("{vertex}{before}"), 1);
        let already_reused = primary
            .replace("s16 overlayThirdS12;\n", "")
            .replace("overlayThirdS12", "nativeS");
        let independent = variants(&cs(&already_reused), &cs("f"));
        assert!(independent
            .iter()
            .any(|(_, child)| spelling(child).contains(after)));
        let narrowed = already_reused.replace("u16 third;", "u8 third;");
        assert!(variants(&cs(&narrowed), &cs("f")).is_empty());
        let escapes = source.replacen(
            "nativeS = ((word",
            "observe(&nativeS);\nnativeS = ((word",
            1,
        );
        assert!(variants(&cs(&escapes), &cs("f")).is_empty());
    }
}
