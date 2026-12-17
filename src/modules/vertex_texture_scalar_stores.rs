//! Write selected texture halfwords through scalar addresses in triangle and quad output runs.
//! SN GCC can schedule these stores differently from member stores when it publishes the next vertex.
use super::compiler_phase_repairs::fresh;
use super::csource::{blank, find};
use super::integer_abi::scalar;
use super::integer_repair_support::{edit, view, IDENT};
use super::narrow_store_repairs::declared;
use super::pattern_repairs::{contains, finditer, group, re, re_m, span, Edit};
use super::{cs, RustRepairMeta};
use std::collections::{BTreeMap, BTreeSet};

const FAMILY: &str = "vertex_texture_scalar_stores";
const NORMALIZE: &str = "normalize_quad_texture_halfword";
const AFTER_DEPTH: &str = "scalar_texture_after_depth_store";
const BEFORE_COLOR: &str = "scalar_texture_before_color_store";
const BASE_T: &str = "scalar_t_before_base_color_and_depth";
const OVERLAY_T: &str = "scalar_t_before_staged_overlay_depth";
type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY, NORMALIZE, AFTER_DEPTH, BEFORE_COLOR, OVERLAY_T, BASE_T],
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

fn normalize_quad_stores(
    source: &[char],
    name: &[char],
    header: &[char],
    cursor: &str,
    start: usize,
    end: usize,
) -> Vec<(Text, Text)> {
    let Some(function) = view(source, name) else {
        return vec![];
    };
    let clean = &function.clean;
    let mut context = blank(header);
    context.push('\n');
    context.extend_from_slice(&clean[..start]);
    let arch = cs("mips");
    if contains(&context, "##")
        || [("s16", (16, true)), ("s32", (32, true)), ("u32", (32, false))]
            .into_iter()
            .any(|(name, layout)| scalar(&cs(name), &context, Some(&arch), &[]) != Some(layout))
    {
        return vec![];
    }
    let macro_definition = re_m(r"^[ \t]*#[ \t]*define\b(?:[^\r\n\\]|\\[^\r\n]|\\\r?\n)*");
    let macros = finditer(&macro_definition, &context, 0, context.len());
    let macro_uses = |name: &str| {
        let pattern = re(&format!(r"\b{name}\b"));
        macros.iter().any(|hit| pattern.search(group(&context, hit, 0), 0).is_some())
    };
    if macro_uses(cursor)
        || re_m(r"^[ \t]*#[ \t]*(?:define|undef)[ \t]+(?:s|s16|s32|u32|value|static|__inline__)\b")
            .search(&context, 0)
            .is_some()
    {
        return vec![];
    }
    let labels = finditer(&re(r"\b(?:case\s+[^:]+|default)\s*:"), clean, start, end);
    let run = re_m(&format!(
        r"(?ms)^[ \t]*\*\(s16[ \t]*\*\)[ \t]*{cursor}[ \t]*=[^;\n]+;\r?\n.*?^[ \t]*{cursor}\+\+;"
    ));
    let stores = re_m(&format!(r"^[ \t]*{cursor}->s[ \t]*=[ \t]*({IDENT})[ \t]*;"));
    let mut runs = BTreeMap::<usize, Vec<(usize, usize)>>::new();
    for vertex in finditer(&run, clean, start, end) {
        let range = span(&vertex, 0);
        let arm = labels.partition_point(|label| span(label, 0).0 < range.0);
        if arm != 0 && labels.get(arm).is_none_or(|label| range.1 <= span(label, 0).0) {
            runs.entry(arm).or_default().push(range);
        }
    }
    let name = fresh(clean, &context, "normalizeVertexHalfword");
    let mut edits = Vec::new();
    for vertices in runs.values().filter(|vertices| vertices.len() == 8).take(8) {
        for &(lo, hi) in vertices {
            let writes = finditer(&stores, clean, lo, hi);
            let [write] = writes.as_slice() else { continue };
            let input = group(clean, write, 1);
            let value = as_string(input);
            let Some((dtype, _)) = declared(&function, input, lo, header) else { continue };
            if scalar(&dtype, &context, Some(&arch), &[]) != Some((16, true))
                || macro_uses(&value)
            {
                continue;
            }
            let (from, to) = span(write, 1);
            edits.push((from, to, cs(&format!("{name}({value})"))));
        }
    }
    if edits.is_empty() {
        return vec![];
    }
    // The signed shifts keep the same low halfword as the coordinate store.
    let helper = format!(
        "static __inline__ s16 {name}(s32 value) {{\nvalue = (s32)((u32)value << 16);\nvalue >>= 16;\nreturn value;\n}}\n\n"
    );
    edits.push((start, start, cs(&helper)));
    vec![(cs(NORMALIZE), edit(source, &edits))]
}

fn complete_scalar_pairs(
    source: &[char],
    name: &[char],
    header: &[char],
    cursor: &str,
) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let context = [blank(header), vec!['\n'], clean[..part.opening].to_vec()].concat();
    let arch = cs("mips");
    if [("s16", (16, true)), ("u8", (8, false))]
        .into_iter()
        .any(|(name, layout)| scalar(&cs(name), &context, Some(&arch), &[]) != Some(layout))
        || re_m(r"^[ \t]*#[ \t]*(?:define|undef)[ \t]+(?:t|s16|u8)\b")
            .search(&[context.as_slice(), part.body()].concat(), 0)
            .is_some()
        || contains(&context, "##")
    {
        return vec![];
    }

    let mixed_pair = re_m(&format!(concat!(
        r"^[ \t]*\*\(s16\s*\*\)\(\(u8\s*\*\){p}\s*\+\s*8\s*\)\s*=\s*({i})\s*;[ \t]*\r?\n",
        r"[ \t]*({p}->t)\s*=\s*{i}\s*;"
    ), p=cursor, i=IDENT));
    let scalar_t = cs(&format!("*(s16 *)((u8 *){cursor} + 10)"));
    finditer(&mixed_pair, clean, part.opening, part.end)
        .into_iter()
        .filter_map(|pair| {
            let (lo, hi) = span(&pair, 2);
            let (kind, stars) = declared(&part, group(clean, &pair, 1), lo, header)?;
            if !stars.is_empty() || scalar(&kind, &context, Some(&arch), &[]) != Some((16, true)) {
                return None;
            }
            Some((cs(FAMILY), edit(source, &[(lo, hi, scalar_t.clone())])))
        })
        .take(6)
        .collect()
}

pub(super) fn scalar_texture_layout(clean: &[char], header: &[char], start: usize) -> bool {
    let context = [&clean[..start], &['\n'], &blank(header)].concat();
    let macros = re_m(r"^[ \t]*#[ \t]*(?:define|undef)[ \t]+(?:s16|u16|u8|x|y|z|flag|s|t|rg|ba)\b");
    let arch = cs("mips");
    !contains(&context, "##")
        && macros.search(&context, 0).is_none()
        && [("s16", (16, true)), ("u16", (16, false)), ("u8", (8, false))]
            .into_iter()
            .all(|(name, layout)| scalar(&cs(name), &context, Some(&arch), &[]) == Some(layout))
}

fn scalar_s_after_depth(
    source: &[char], clean: &[char], cursor: &str, start: usize, end: usize,
) -> Vec<(Text, Text)> {
    let vertex = re_m(&format!(
        concat!(
            r"^[ \t]*\*\(s16[ \t]*\*\)[ \t]*{p}\s*=[^;\n]+;[ \t]*\r?\n",
            r"[ \t]*{p}->y\s*=[^;\n]+;[ \t]*\r?\n",
            r"[ \t]*({i})\s*=[^;\n]*->z\s*;[ \t]*\r?\n",
            r"[ \t]*{p}->z\s*=\s*\1\s*;[ \t]*\r?\n",
            r"[ \t]*{p}->t\s*=\s*\(s16\)\s*{i}\s*;[ \t]*\r?\n",
            r"[ \t]*({p}->s)\s*=\s*\(s16\)\s*{i}\s*;"
        ),
        p = cursor,
        i = IDENT
    ));
    let next = re(&format!(r"(?s)^\s*(?:\{{\s*[^{{}}]*?\}}\s*)*{cursor}\+\+;"));
    finditer(&vertex, clean, start, end)
        .into_iter()
        .filter_map(|hit| {
            let (_, stop) = span(&hit, 0);
            let (lo, hi) = span(&hit, 2);
            if source[lo..hi] != clean[lo..hi]
                || next
                    .search(&clean[stop..(stop + 420).min(end)], 0)
                    .is_none()
            {
                return None;
            }
            let scalar = cs(&format!("*(s16 *)((u8 *){cursor} + 8)"));
            Some((cs(AFTER_DEPTH), edit(source, &[(lo, hi, scalar)])))
        })
        .take(8)
        .collect()
}

fn scalar_s_before_color(
    source: &[char], clean: &[char], cursor: &str, start: usize, end: usize,
) -> Vec<(Text, Text)> {
    let texture_t = format!(r"{cursor}->t\s*=\s*\(s16\)\s*{IDENT}\s*;\s*");
    let early_t = format!(r"[ \t]*{texture_t}");
    let scalar = cs(&format!("*(s16 *)((u8 *){cursor} + 8)"));
    [("", texture_t.as_str()), (early_t.as_str(), "")]
        .into_iter()
        .flat_map(|(before_s, after_depth)| {
            let vertex = re_m(&format!(concat!(
                r"^[ \t]*\*\(s16[ \t]*\*\)[ \t]*{p}\s*=[^;\n]+;[ \t]*\r?\n",
                r"[ \t]*{p}->y\s*=[^;\n]+;[ \t]*\r?\n",
                r"[ \t]*({i})\s*=[^;\n]*->z\s*;[ \t]*\r?\n",
                r"{before_s}[ \t]*({p}->s)\s*=\s*\(s16\)\s*{i}\s*;\s*",
                r"\{{\s*s32\s+{i}\s*=[^;\n]+;\s*{p}->rg\s*=[^;\n]+;\s*\}}\s*",
                r"\{{\s*s32\s+{i}\s*=[^;\n]+;\s*{p}->ba\s*=[^;\n]+;\s*\}}\s*",
                r"{p}->z\s*=\s*\(s16\)\s*\([ \t]*\1[ \t]*\)\s*;\s*",
                r"{after_depth}{p}\+\+;"
            ), p=cursor, i=IDENT, before_s=before_s, after_depth=after_depth));
            finditer(&vertex, clean, start, end)
        })
        .filter_map(|hit| {
            let (lo, hi) = span(&hit, 2);
            (source[lo..hi] == clean[lo..hi])
                .then(|| (cs(BEFORE_COLOR), edit(source, &[(lo, hi, scalar.clone())])))
        })
        .take(8)
        .collect()
}

fn scalar_t_before_staged_depth(
    source: &[char], clean: &[char], header: &[char], cursor: &str, start: usize, end: usize,
) -> Vec<(Text, Text)> {
    let context = [&clean[..start], &['\n'], &blank(header)].concat();
    let define = re_m(&format!(r"^[ \t]*#[ \t]*(?:define|undef)[ \t]+({IDENT})\b"));
    let macros: BTreeSet<Text> = finditer(&define, &context, 0, context.len()).iter()
        .map(|hit| group(&context, hit, 1).to_vec()).collect();
    let normalizers = super::reorder_vertex_texture_halfwords::normalizers(&context, &macros);
    if normalizers.is_empty() || re_m(r"^[ \t]*#").search(&clean[start..end], 0).is_some()
        || re(r"\btypedef\b").search(&clean[start..end], 0).is_some()
    {
        return vec![];
    }
    let tokens = re(IDENT);
    let scalar = cs(&format!("*(s16 *)((u8 *){cursor} + 10)"));
    let overlay_tail = format!(r"[ \t]*{cursor}->z = (?P=depth);\r?\n[ \t]*{cursor}->rg = ");
    let base_tail = format!(concat!(
        r"[ \t]*{p}->rg = \(s16\) [^;{{}}\r\n]+;\r?\n",
        r"[ \t]*{p}->ba = \(s16\) [^;{{}}\r\n]+;\r?\n",
        r"[ \t]*{p}->z = (?P=depth);\r?\n[ \t]*{p}\+\+;"
    ), p=cursor);
    let mut children = Vec::new();
    for (family, tail) in [(OVERLAY_T, overlay_tail), (BASE_T, base_tail)] {
        let visit = re_m(&format!(
            concat!(
                r"^[ \t]*\*\(s16[ \t]*\*\)[ \t]*{p} = \(u16\) \(u16\) (?P<input>{id})->x;\r?\n",
                r"[ \t]*{p}->y = \(s16\) -\(s16\) \(u16\) (?P=input)->y;\r?\n",
                r"[ \t]*(?P<depth>{id}) = \(s16\) -\(s16\) \(u16\) (?P=input)->z;\r?\n",
                r"[ \t]*{p}->s = (?P<helper>{id})\({id}\);\r?\n",
                r"[ \t]*(?P<field>{p}->t) = {id};\r?\n{tail}"
            ),
            p=cursor, id=IDENT, tail=tail,
        ));
        children.extend(finditer(&visit, clean, start, end).into_iter().filter_map(|hit| {
            let (from, to) = span(&hit, 0);
            let text = &clean[from..to];
            if !normalizers.contains(group(clean, &hit, 3))
                || source[from..to] != clean[from..to]
                || tokens.find_all(text).iter().any(|token| macros.contains(group(text, token, 0)))
            {
                return None;
            }
            let (lo, hi) = span(&hit, 4);
            Some((cs(family), edit(source, &[(lo, hi, scalar.clone())])))
        }).take(8));
    }
    children
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    if !contains(source, "->s")
        && !contains(source, "->t")
        && !contains(source, " + 10)")
    {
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
    let mut normalized = vec![];
    let mut completed = vec![];
    let mut after_depth = vec![];
    let mut before_color = vec![];
    let mut staged_t = vec![];
    let scalar_layout = scalar_texture_layout(&clean, header, start);
    for cursor in texture_cursors(source, &clean, header, start, end) {
        normalized.extend(normalize_quad_stores(source, name, header, &cursor, start, end));
        completed.extend(complete_scalar_pairs(source, name, header, &cursor));
        if scalar_layout {
            after_depth.extend(scalar_s_after_depth(source, &clean, &cursor, start, end));
            before_color.extend(scalar_s_before_color(source, &clean, &cursor, start, end));
            staged_t.extend(scalar_t_before_staged_depth(source, &clean, header, &cursor, start, end));
        }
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
    out.extend(normalized.into_iter().take(4));
    out.extend(completed.into_iter().take(6));
    out.extend(after_depth.into_iter().take(8));
    out.extend(before_color.into_iter().take(8));
    let (overlay_t, base_t): (Vec<_>, Vec<_>) = staged_t.into_iter()
        .partition(|(family, _)| family == &cs(OVERLAY_T));
    out.extend(overlay_t.into_iter().take(8));
    out.extend(base_t.into_iter().take(8));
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
    #[test]
    fn writes_t_through_its_offset_after_a_normalized_s_before_depth() {
        let header = concat!(
            "typedef signed short s16;\ntypedef unsigned short u16;\n",
            "typedef signed int s32;\ntypedef unsigned int u32;\ntypedef unsigned char u8;\n",
        );
        let source = format!(
            "{DECLARATIONS}\nstatic __inline__ s16 narrow(s32 value) {{ return (s16)(u16)value; }}\n\
             void draw(void) {{\n*(s16 *)cursor = (u16) (u16) p->x;\ncursor->y = (s16) -(s16) (u16) p->y;\n\
             depth = (s16) -(s16) (u16) p->z;\ncursor->s = narrow(u);\ncursor->t = v;\n\
             cursor->z = depth;\ncursor->rg = color;\ncursor++;\n}}\n"
        );
        let propose = |input: &str, context: &str| variants(&cs(input), &cs("draw"), &cs(context))
            .into_iter().filter(|(tag, _)| tag == &cs(OVERLAY_T)).collect::<Vec<_>>();
        let expected = source.replace("cursor->t = v;", "*(s16 *)((u8 *)cursor + 10) = v;");
        assert_eq!(propose(&source, header), [(cs(OVERLAY_T), cs(&expected))]);
        for invalid in [
            source.replace("s16 s, t, rg, ba;", "s16 t, s, rg, ba;"),
            source.replace("extern Vertex *", "extern volatile Vertex *"),
            source.replace("cursor->z = depth;", "cursor->z = other;"),
            source.replace("return (s16)(u16)value;", "return convert(value);"),
            source.replace("cursor->t = v;", "cursor->t = v; /* preserve */"),
        ] {
            assert!(propose(&invalid, header).is_empty(), "{invalid}");
        }
        assert!(propose(&source, &format!("{header}#define v read_texture()\n")).is_empty());
    }

    #[test]
    fn writes_t_through_its_offset_before_base_color_and_deferred_depth() {
        let header = concat!(
            "typedef signed short s16;\ntypedef unsigned short u16;\n",
            "typedef signed int s32;\ntypedef unsigned int u32;\ntypedef unsigned char u8;\n",
        );
        let source = format!(
            "{DECLARATIONS}\nstatic __inline__ s16 narrow(s32 value) {{ return (s16)(u16)value; }}\n\
             void draw(void) {{\n*(s16 *)cursor = (u16) (u16) p->x;\ncursor->y = (s16) -(s16) (u16) p->y;\n\
             depth = (s16) -(s16) (u16) p->z;\ncursor->s = narrow(u);\ncursor->t = v;\n\
             cursor->rg = (s16) (r + g);\ncursor->ba = (s16) (b + a);\ncursor->z = depth;\ncursor++;\n}}\n"
        );
        let propose = |input: &str, context: &str| variants(&cs(input), &cs("draw"), &cs(context))
            .into_iter().filter(|(tag, _)| tag == &cs(BASE_T)).collect::<Vec<_>>();
        let expected = source.replace("cursor->t = v;", "*(s16 *)((u8 *)cursor + 10) = v;");
        assert_eq!(propose(&source, header), [(cs(BASE_T), cs(&expected))]);
        for invalid in [
            source.replace("s16 s, t, rg, ba;", "s16 t, s, rg, ba;"),
            source.replace("extern Vertex *", "extern volatile Vertex *"),
            source.replace("cursor->z = depth;", "cursor->z = other;"),
            source.replace("cursor->ba = (s16) (b + a);\n", ""),
            source.replace("return (s16)(u16)value;", "return convert(value);"),
        ] {
            assert!(propose(&invalid, header).is_empty(), "{invalid}");
        }
        assert!(propose(&source, &format!("{header}#define v read_texture()\n")).is_empty());
    }

    #[test]
    fn writes_only_s_through_its_offset_after_the_depth_and_t_stores() {
        let source = format!(
            "typedef signed short s16;\ntypedef unsigned short u16;\ntypedef unsigned char u8;\n{DECLARATIONS}\nvoid f(void) {{\n*(s16 *)cursor = p->x;\ncursor->y = p->y;\ndepth = -p->z;\ncursor->z = depth;\ncursor->t = (s16) textureT;\ncursor->s = (s16) textureS;\n{{\ncursor->rg = rgba;\n}}\ncursor++;\n}}"
        );
        let changed: Vec<_> = variants(&cs(&source), &cs("f"), &[])
            .into_iter()
            .filter(|(family, _)| *family == cs(AFTER_DEPTH))
            .collect();
        assert_eq!(
            changed,
            vec![(
                cs(AFTER_DEPTH),
                cs(&source.replace(
                    "cursor->s = (s16) textureS;",
                    "*(s16 *)((u8 *)cursor + 8) = (s16) textureS;",
                ))
            )]
        );
        for input in [
            source.replace(
                "typedef signed short s16;",
                "typedef volatile signed short s16;",
            ),
            source.replace("cursor->z = depth;\n", ""),
            source.replace("cursor++;", "change_cursor();\ncursor++;"),
        ] {
            assert!(!variants(&cs(&input), &cs("f"), &[])
                .iter()
                .any(|(f, _)| *f == cs(AFTER_DEPTH)));
        }
    }

    #[test]
    fn writes_only_s_through_its_offset_before_color_and_deferred_depth() {
        let source = format!(
            "typedef signed short s16;\ntypedef unsigned short u16;\ntypedef unsigned char u8;\n{DECLARATIONS}\nvoid f(void) {{\n*(s16 *)cursor = p->x;\ncursor->y = p->y;\ndepth = -p->z;\ncursor->s = (s16) textureS;\n{{\ns32 red = c;\ncursor->rg = red + g;\n}}\n{{\ns32 blue = d;\ncursor->ba = blue + a;\n}}\ncursor->z = (s16) (depth);\ncursor->t = (s16) textureT;\ncursor++;\n}}"
        );
        let changed: Vec<_> = variants(&cs(&source), &cs("f"), &[])
            .into_iter().filter(|(family, _)| *family == cs(BEFORE_COLOR)).collect();
        assert_eq!(changed, vec![(cs(BEFORE_COLOR), cs(&source.replace(
            "cursor->s = (s16) textureS;",
            "*(s16 *)((u8 *)cursor + 8) = (s16) textureS;",
        )))]);
        for input in [
            source.replace("typedef unsigned short u16;", "typedef unsigned int u16;"),
            source.replace("cursor->z = (s16) (depth);", "cursor->z = (s16) (otherDepth);"),
            source.replace("cursor->t = (s16) textureT;", ""),
        ] {
            assert!(!variants(&cs(&input), &cs("f"), &[]).iter().any(|(family, _)| *family == cs(BEFORE_COLOR)));
        }
    }

    #[test]
    fn writes_only_s_through_its_offset_after_t_and_before_color() {
        let source = format!(
            "typedef signed short s16;\ntypedef unsigned short u16;\ntypedef unsigned char u8;\n{DECLARATIONS}\nvoid f(void) {{\n*(s16 *)cursor = p->x;\ncursor->y = p->y;\ndepth = -p->z;\ncursor->t = (s16) textureT;\ncursor->s = (s16) textureS;\n{{\ns32 red = c;\ncursor->rg = red + g;\n}}\n{{\ns32 blue = d;\ncursor->ba = blue + a;\n}}\ncursor->z = (s16) (depth);\ncursor++;\n}}"
        );
        let proposals = |input: &str| {
            variants(&cs(input), &cs("f"), &[])
                .into_iter()
                .filter(|(family, _)| *family == cs(BEFORE_COLOR))
                .collect::<Vec<_>>()
        };
        assert_eq!(proposals(&source), vec![(cs(BEFORE_COLOR), cs(&source.replace(
            "cursor->s = (s16) textureS;",
            "*(s16 *)((u8 *)cursor + 8) = (s16) textureS;",
        )))]);
        assert!(proposals(&source.replace(
            "cursor++;",
            "cursor->t = (s16) textureT;\ncursor++;",
        )).is_empty());
    }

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
    fn completes_the_signed_scalar_texture_pair() {
        let header = format!("typedef short s16; typedef unsigned char u8; {DECLARATIONS}");
        let body = "s16 first_s, last_t;\n*(s16 *)((u8 *)cursor + 8) = first_s;\ncursor->t = last_t;";
        let result = candidates(body, &header);
        assert_eq!(result.len(), 1);
        assert!(as_string(&result[0].1).contains(
            "*(s16 *)((u8 *)cursor + 8) = first_s;\n*(s16 *)((u8 *)cursor + 10) = last_t;"
        ));
        assert!(candidates(&body.replace(" + 8", " + 6"), &header).is_empty());
        assert!(candidates(body, &format!("{header}\n#define t different_t")).is_empty());
        let unsigned = format!("{header}\ntypedef unsigned short u16;");
        assert!(candidates(&body.replace("s16 first_s", "u16 first_s"), &unsigned).is_empty());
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

    #[test]
    fn normalizes_the_first_signed_coordinate_of_each_quad_in_the_arm() {
        let header = format!(
            "typedef short s16;\ntypedef int s32;\ntypedef unsigned int u32;\n{DECLARATIONS}"
        );
        let draw = |copies| {
            format!("s16 u;\nswitch (mode) {{\ncase 1:\n{{\n{}break;\n}}\n}}", VERTEX.repeat(copies))
        };
        let normalized = |body: &str, declarations: &str| {
            candidates(body, declarations).into_iter().filter(|(family, _)| *family == cs(NORMALIZE))
                .map(|(_, source)| as_string(&source)).collect::<Vec<_>>()
        };
        let result = normalized(&draw(8), &header);
        assert_eq!(result.len(), 1);
        assert_eq!(result[0].matches("cursor->s = normalizeVertexHalfword(u);").count(), 8);
        assert_eq!(result[0].matches("cursor->t = v;").count(), 8);
        assert!(normalized(&draw(4), &header).is_empty());
        assert!(normalized(&draw(8).replace("s16 u;", "s32 u;"), &header).is_empty());
        assert!(normalized(&draw(8), &format!("{header}\n#define value side_effect()")).is_empty());
    }
}
