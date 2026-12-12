//! Write selected texture halfwords through scalar addresses in triangle and quad output runs.
//! SN GCC can schedule these stores differently from member stores when it publishes the next vertex.
use super::csource::{blank, find};
use super::integer_repair_support::{edit, IDENT};
use super::pattern_repairs::{contains, finditer, group, re, re_m, span, Edit};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "vertex_texture_scalar_stores";
type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 120,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn as_string(chars: &[char]) -> String {
    chars.iter().collect()
}

pub(super) fn texture_cursors(
    source: &[char], clean: &[char], header: &[char], start: usize, end: usize,
) -> Vec<String> {
    let declarations = [&clean[..start], &blank(header)].concat();
    let record = re(&format!(concat!(
        r"\btypedef\s+struct\s*\{{\s*s16\s+x\s*,\s*y\s*,\s*z\s*;",
        r"\s*u16\s+flag\s*;\s*s16\s+s\s*,\s*t\s*,\s*rg\s*,\s*ba\s*;",
        r"\s*\}}\s*({i})\s*;"
    ), i=IDENT));
    let mut cursors = vec![];
    for ty in record.find_all(&declarations) {
        let kind = as_string(group(&declarations, &ty, 1));
        let extern_ptr = re(&format!(r"\bextern\s+{kind}\s*\*\s*({IDENT})\s*;"));
        for decl in extern_ptr.find_all(&declarations) {
            let cursor = as_string(group(&declarations, &decl, 1));
            let shadows = re(&format!(
                r"(?:\*\s*(?:const\s+|volatile\s+)*|\b{IDENT}\s+){cursor}\b\s*[,;=)\[]"
            ));
            let macro_name = re_m(&format!(r"^[ \t]*#[ \t]*define[ \t]+{cursor}\b"));
            if shadows.search(&clean[start..end], 0).is_some()
                || macro_name.search(source, 0).is_some()
                || macro_name.search(header, 0).is_some()
            {
                continue;
            }
            if !cursors.contains(&cursor) {
                cursors.push(cursor);
            }
        }
    }
    cursors
}


pub(super) fn scalar_texture_pair(cursor: &str) -> crate::pyre::Regex {
    re_m(&format!(concat!(
        r"^[ \t]*\*\(s16\s*\*\)\(\(u8\s*\*\){ptr}\s*\+\s*8\s*\)\s*=\s*({id})\s*;[ \t]*\n",
        r"[ \t]*(\*\(s16\s*\*\)\(\(u8\s*\*\){ptr}\s*\+\s*10\s*\))\s*=\s*{id}\s*;"
    ), ptr=cursor, id=IDENT))
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    if !contains(source, "->s") && !contains(source, " + 10)") {
        return vec![];
    }
    let Some((start, end)) = find(source, name) else {
        return vec![];
    };
    let clean = blank(source);
    let labels = finditer(&re(r"\b(?:case\s+[^:]+|default)\s*:"), &clean, start, end);
    let arm_at = |position| labels.partition_point(|label| span(label, 0).0 < position);
    let mut out = vec![];
    let mut first_quad_stores = vec![];
    for cursor in texture_cursors(source, &clean, header, start, end) {
        for scalar in finditer(&scalar_texture_pair(&cursor), &clean, start, end).into_iter().take(4) {
            let s_coordinate = as_string(group(&clean, &scalar, 1));
            let halfword = re_m(&format!(r"^[ \t]*u16\s+{s_coordinate}\s*;"));
            if halfword.find_all(&clean[start..end]).len() == 1 {
                let (lo, hi) = span(&scalar, 2);
                let t_member = cs(&format!("{cursor}->t"));
                if out.len() < 12 {
                    out.push((cs(FAMILY), edit(source, &[(lo, hi, t_member)])));
                }
            }
        }
        // This vertex keeps Z in a temporary while writing texture and color.
        let delayed_depth = re_m(&format!(concat!(
            r"^[ \t]*\*\(s16[ \t]*\*\)[ \t]*{p}\s*=[^;\n]+;[ \t]*\n",
            r"[ \t]*{p}->y\s*=[^;\n]+;[ \t]*\n",
            r"[ \t]*({i})\s*=[^;\n]*->z\s*;[ \t]*\n",
            r"[ \t]*({p}->s)\s*=\s*\(s16\)\s*{i}\s*;[ \t]*\n",
            r"[ \t]*{p}->t\s*=\s*\(s16\)\s*{i}\s*;"
        ), p=cursor, i=IDENT));
        for vertex in finditer(&delayed_depth, &clean, start, end) {
            let depth = as_string(group(&clean, &vertex, 1));
            let (lo, hi) = span(&vertex, 2);
            let next = span(&vertex, 0).1;
            let finish = re(&format!(r"\b{cursor}->z\s*=\s*{depth}\s*;\s*{cursor}\+\+;"));
            if finish.search(&clean[next..(next + 420).min(end)], 0).is_none() {
                continue;
            }
            let s_scalar = cs(&format!("*(s16 *)((u8 *){cursor} + 8)"));
            if out.len() < 12 {
                out.push((cs(FAMILY), edit(source, &[(lo, hi, s_scalar)])));
            }
        }
        let pair = re_m(&format!(concat!(
            r"^[ \t]*({p}->s)\s*=\s*{i}\s*;[ \t]*\n",
            r"[ \t]*({p}->t)\s*=\s*{i}\s*;"
        ), p=cursor, i=IDENT));
        let next_vertex = re(&format!(concat!(
            r"\A(?s:.*?\b{p}->rg\s*=.*?\b{p}->ba\s*=.*?)",
            r"\b{p}\+\+;\s*\*\(s16\s*\*\)\s*{p}\s*=[^;]+;",
            r"\s*{p}->y\s*=[^;]+;\s*{p}->z\s*=[^;]+;\s*\Z"
        ), p=cursor));
        let pairs = finditer(&pair, &clean, start, end);
        let mut runs = vec![];
        let mut run_start = 0;
        for (index, window) in pairs.windows(2).enumerate() {
            let previous_end = span(&window[0], 0).1;
            let next_start = span(&window[1], 0).0;
            if next_start - previous_end > 600
                || next_vertex.search(&clean[previous_end..next_start], 0).is_none()
            {
                runs.push(&pairs[run_start..index + 1]);
                run_start = index + 1;
            }
        }
        runs.push(&pairs[run_start..]);
        let first_store_budget = 6usize.saturating_sub(first_quad_stores.len());
        first_quad_stores.extend(runs.iter().filter(|run| run.len() == 4)
            .take(first_store_budget)
            .map(|run| {
                let (lo, hi) = span(&run[0], 1);
                let store = cs(&format!("*(s16 *)((u8 *){cursor} + 8)"));
                (cs(FAMILY), edit(source, &[(lo, hi, store)]))
            }));
        let triangles: Vec<_> = runs.iter().copied().filter(|run| run.len() == 3).collect();
        let mut groups: Vec<_> = triangles.iter().map(|run| run.to_vec()).collect();
        for adjacent in triangles.windows(2) {
            let first = arm_at(span(&adjacent[0][0], 0).0);
            let second = arm_at(span(&adjacent[1][0], 0).0);
            if first != 0 && first == second {
                groups.push(adjacent.concat());
            }
        }
        groups.extend(runs.into_iter().filter(|run| run.len() == 4).map(|run| vec![run[2].clone()]));
        let remaining = 12usize.saturating_sub(out.len());
        for group in groups.into_iter().take(remaining) {
            let edits: Vec<Edit> = group.iter().rev().flat_map(|pair| {
                [(2, 10), (1, 8)].map(|(field, offset)| {
                    let (lo, hi) = span(pair, field);
                    (lo, hi, cs(&format!("*(s16 *)((u8 *){cursor} + {offset})")))
                })
            }).collect();
            out.push((cs(FAMILY), edit(source, &edits)));
        }
    }
    out.extend(first_quad_stores);
    out
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    if name != "vertex_texture_scalar_stores.variants" {
        return None;
    }
    Some(list(
        &variants(&text(args[0]), &text(args[1]), &text(args[2])),
        |(family, source)| tuple(&[s(family), s(source)]),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const DECLARATIONS: &str =
        "typedef struct { s16 x, y, z; u16 flag; s16 s, t, rg, ba; } Vertex; extern Vertex *cursor;";
    const VERTEX: &str = concat!(
        "*(s16 *)cursor = p->x;\n",
        "cursor->y = -p->y;\n",
        "cursor->z = -p->z;\n",
        "cursor->s = u;\n",
        "cursor->t = v;\n",
        "cursor->rg = (s16) r;\n",
        "cursor->ba = (s16) b;\n",
        "cursor++;\n"
    );

    fn candidates(body: &str, header: &str) -> Vec<(Text, Text)> {
        variants(&cs(&format!("void draw(void) {{\n{body}\n}}")), &cs("draw"), &cs(header))
    }

    #[test]
    fn rewrites_each_complete_triangle_independently() {
        let triangle = VERTEX.repeat(3);
        let result = candidates(&format!("{triangle}if (overlay) {{\n{triangle}}}"), DECLARATIONS);
        assert_eq!(result.len(), 2);
        for (_, source) in result {
            let child = as_string(&source);
            assert_eq!(child.matches("*(s16 *)((u8 *)cursor + 8) = u;").count(), 3);
            assert_eq!(child.matches("*(s16 *)((u8 *)cursor + 10) = v;").count(), 3);
            assert_eq!(child.matches("cursor->s = u;").count(), 3);
            assert_eq!(child.matches("cursor++;").count(), 6);
        }
    }

    #[test]
    fn can_rewrite_both_triangle_runs_in_the_same_switch_arm() {
        let triangle = VERTEX.repeat(3);
        let body = format!("switch (mode) {{ case 1: {triangle} if (overlay) {{\n{triangle}}} break; }}");
        let results = candidates(&body, DECLARATIONS);
        assert_eq!(results.len(), 3);
        assert!(results.iter().any(|(_, child)| {
            as_string(child).matches("*(s16 *)((u8 *)cursor + 8) = u;").count() == 6
        }));
    }

    #[test]
    fn requires_a_halfword_texture_layout() {
        let wrong = DECLARATIONS.replace("u16 flag;", "u32 flag;");
        assert!(candidates(&VERTEX.repeat(3), &wrong).is_empty());
    }

    #[test]
    fn does_not_rewrite_a_two_vertex_run() {
        assert!(candidates(&VERTEX.repeat(2), DECLARATIONS).is_empty());
    }

    #[test]
    fn offers_the_first_s_store_or_the_third_texture_pair_of_a_quad() {
        let results = candidates(&VERTEX.repeat(4), DECLARATIONS);
        assert_eq!(results.len(), 2);
        let third = results.iter().map(|(_, source)| as_string(source))
            .find(|source| source.contains("*(s16 *)((u8 *)cursor + 10) = v;")).unwrap();
        let pivot = third.find("*(s16 *)((u8 *)cursor + 8) = u;").unwrap();
        assert_eq!(third[..pivot].matches("cursor->s = u;").count(), 2);
        assert_eq!(third[pivot..].matches("cursor->s = u;").count(), 1);
        let first = results.iter().map(|(_, source)| as_string(source))
            .find(|source| !source.contains("*(s16 *)((u8 *)cursor + 10)")).unwrap();
        assert!(first.find("*(s16 *)((u8 *)cursor + 8)").unwrap() < first.find("cursor->s = u;").unwrap());
        assert_eq!(first.matches("cursor->t = v;").count(), 4);
    }

    #[test]
    fn restores_the_companion_member_when_the_first_coordinate_is_narrow() {
        let store = "*(s16 *)((u8 *)cursor + 8) = u;\n*(s16 *)((u8 *)cursor + 10) = v;";
        let body = format!("u16 u;\n{store}");
        let result = candidates(&body, DECLARATIONS);
        assert_eq!(result.len(), 1);
        let child = as_string(&result[0].1);
        assert!(child.contains("*(s16 *)((u8 *)cursor + 8) = u;\ncursor->t = v;"));
        assert!(candidates(&body.replace("u16 u", "s32 u"), DECLARATIONS).is_empty());
    }

    #[test]
    fn offers_the_first_texture_store_when_depth_is_written_last() {
        let body = concat!(
            "s16 depth;\n*(s16 *)cursor = p->x;\ncursor->y = -p->y;\ndepth = -p->z;\n",
            "cursor->s = (s16) u;\ncursor->t = (s16) v;\n",
            "cursor->rg = r;\ncursor->ba = b;\ncursor->z = depth;\ncursor++;"
        );
        let results = candidates(body, DECLARATIONS);
        assert_eq!(results.len(), 1);
        assert!(as_string(&results[0].1).contains(
            "*(s16 *)((u8 *)cursor + 8) = (s16) u;\ncursor->t = (s16) v;"
        ));
        assert!(candidates(&body.replace("cursor->z = depth", "cursor->z = other"), DECLARATIONS).is_empty());
    }

    #[test]
    fn leaves_a_shadowed_cursor_alone() {
        for shadow in ["Other *cursor;", "Other *a, *cursor;", "OtherPointer cursor;"] {
            let body = format!("{shadow}\n{}", VERTEX.repeat(3));
            assert!(candidates(&body, DECLARATIONS).is_empty());
        }
    }
}
