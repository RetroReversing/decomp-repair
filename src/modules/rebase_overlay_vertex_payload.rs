//! Give a quad overlay's color and coordinates disjoint lifetimes while restoring direct screen reads.
use super::c_scan::{enclosing_block, header_before};
use super::integer_abi::scalar;
use super::integer_repair_support::{edit, view, IDENT};
use super::loaded_byte_repairs::declarators;
use super::pattern_repairs::{close, contains, finditer, group, re, re_m, span};
use super::reuse_disjoint_color_scalar::{
    arm_at, initialized_region, jumps_stay_in_arm, switch_arms,
};
use super::{cs, RustRepairMeta};
use std::collections::BTreeSet;

const FAMILY: &str = "rebase_overlay_vertex_payload";
const RED_AND_ORDER: &str = "reuse_overlay_red_and_texture_order";
type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY, RED_AND_ORDER],
    needs: &["source", "name", "header"],
    order: 135,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn string(value: &[char]) -> String {
    value.iter().collect()
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    if !contains(source, " != 0x60)") || !contains(source, "u8 *, 6) * 0x10;") {
        return vec![];
    }
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let head = &clean[..part.opening];
    let context = [header, &['\n'], head].concat();
    let arch = cs("mips");
    if ![("u8", (8, false)), ("s16", (16, true)), ("u16", (16, false)), ("s32", (32, true)), ("u32", (32, false))]
        .into_iter().all(|(ty, layout)| scalar(&cs(ty), &context, Some(&arch), &[]) == Some(layout))
        || !re_m(r"^[ \t]*#[ \t]*define M2C_FIELD\(expr, type_ptr, offset\) \(\*\(type_ptr\)\(\(s8 \*\)\(expr\) \+ \(offset\)\)\)\r?$")
            .search(&context, 0).is_some()
        || re(r"\bcapturedOverlayS\b").search(&context, 0).is_some()

    {
        return vec![];
    }
    let Some(arms) = switch_arms(clean, part.opening, part.end) else {
        return vec![];
    };
    let scoped = contains(part.body(), "u16 capturedOverlayS;");
    if !scoped && re(r"\bcapturedOverlayS\b").search(part.body(), 0).is_some() {
        return vec![];
    }
    let s_store = r"([ 	]*\4->s = ({id})\({id}\);\r?\n)";
    let t_store = r"([ 	]*\4->t = {id};\r?\n)";
    let textures = if scoped {
        [t_store, s_store]
    } else {
        [s_store, t_store]
    }
    .concat()
    .replace("{id}", IDENT);
    let (s_group, t_group, normalizer_group) = if scoped { (8, 7, 9) } else { (7, 9, 8) };
    // The whole local block is recognized so its removal does not broaden
    // the scope of any other declaration or move a label.
    let shape = re_m(&format!(
        concat!(
            r"^([ \t]*\{{\r?\n[ \t]*({id}) \*({id});\r?\n)",
            r"[ \t]*\*\(s16 \*\)({id}) = \(u16\) \(u16\) ({id})->x;\r?\n",
            r"[ \t]*\4->y = \(s16\) -\(s16\) \(u16\) \5->y;\r?\n",
            r"[ \t]*({id}) = \(s16\) -\(s16\) \(u16\) \5->z;\r?\n",
            r"{textures}",
            r"[ \t]*\4->rg = \(s16\) \(\(\(u16\){id}\) \+ \(\(s32\) \(((?:\(u32\) \(u16\) )({id})) << 0x10\) >> 8\)\);\r?\n",
            r"([ \t]*\3 = ({id});\r?\n)",
            r"[ \t]*\4->ba = \(s16\) \(\(\(s32\) \({id} << 0x10\) >> 8\) \+ {id}\.{id}\);\r?\n",
            r"[ \t]*\4->z = \6;\r?\n[ \t]*\4\+\+;\r?\n",
            r"[ \t]*\*\(s16 \*\)\4 = \(u16\) \(u16\) (\3)->x;\r?\n",
            r"[ \t]*\4->y = \(s16\) -\(s16\) \(u16\) (\3)->y;\r?\n",
            r"[ \t]*\6 = \(s16\) -\(s16\) \(u16\) (\3)->z;\r?\n",
            r"[ \t]*\4->s = \{normalizer_group}\({id}\);\r?\n",
            r"[ \t]*\*\(s16 \*\)\(\(u8 \*\)\4 \+ 10\) = {id};\r?\n",
            r"[ \t]*\4->z = \6;\r?\n",
            r"[ \t]*\4->rg = \(s16\) \({id} \+ \(\(s32\) \({id} << 0x10\) >> 8\)\);\r?\n",
            r"[ \t]*\{{\r?\n[ \t]*s32 ({id}) = \(s32\) \(\(u32\) {id} << 0x10\);\r?\n",
            r"[ \t]*\17 >>= 8;\r?\n",
            r"[ \t]*\4->ba = \(s16\) \(\(\(u32\) \({id} & 0xFF\)\) \+ \17\);\r?\n",
            r"[ \t]*\}}\r?\n[ \t]*\4\+\+;\r?\n([ \t]*\}}\r?\n)"
        ),
        id = IDENT,
        textures = textures,
        normalizer_group = normalizer_group
    ));
    let word = |value: &str| re(&format!(r"\b{value}\b"));
    let plain_local = |ty: &str, value: &str, scope: usize| {
        let decl = re_m(&format!(r"^[ \t]*{ty} ({value});\r?$"));
        let [entry] = &finditer(&decl, clean, part.opening, part.end)[..] else {
            return false;
        };
        let at = span(entry, 1).0;
        declarators(clean, &cs(value)) == [at]
            && enclosing_block(clean, at as isize, part.opening as isize) == Some(scope as isize)
    };
    let external = |value: &str| {
        let decl = re_m(&format!(r"^[ \t]*extern ({IDENT}) \*({value});\r?$"));
        let hits = finditer(&decl, &context, 0, context.len());
        let [entry] = hits.as_slice() else {
            return None;
        };
        (declarators(&context, &cs(value)) == [span(entry, 2).0]
            && declarators(part.body(), &cs(value)).is_empty())
        .then(|| string(group(&context, entry, 1)))
    };
    let mut children = Vec::new();
    for hit in finditer(&shape, clean, part.opening, part.end) {
        let lo = span(&hit, 0).0;
        let hi = span(&hit, 0).1;
        let Some(arm) = arm_at(&arms, lo) else {
            continue;
        };
        let Some(open) = enclosing_block(clean, lo as isize, part.opening as isize)
            .and_then(|at| usize::try_from(at).ok())
        else {
            continue;
        };
        let Some(header) = header_before(clean, open as isize) else {
            continue;
        };
        if re(&format!(r"^if \({IDENT} != 0x60\)$"))
            .search(&header, 0)
            .is_none()
        {
            continue;
        }
        let Some(end) = close(clean, open, '{', '}') else {
            continue;
        };
        if hi > end || end > arm.1 {
            continue;
        }
        let name = |n| string(group(clean, &hit, n));
        let (screen_type, staged, cursor, second, normalizer, red, third) = (
            name(2),
            name(3),
            name(4),
            name(5),
            name(normalizer_group),
            name(11),
            name(13),
        );
        let Some(output_type) = external(&cursor) else {
            continue;
        };
        let output_layout = re(&format!(
            r"\btypedef\s+struct\s*\{{\s*s16 x, y, z;\s*u16 {IDENT};\s*s16 s, t, rg, ba;\s*\}}\s+{output_type}\s*;"
        ));
        let screen_layout = re(&format!(
            r"\btypedef\s+struct\s*\{{\s*s16 {IDENT}, x, y, z;\s*{IDENT} {IDENT};\s*\}}\s+{screen_type}\s*;"
        ));
        if output_type == screen_type
            || second == third
            || output_layout.search(&context, 0).is_none()
            || screen_layout.search(&context, 0).is_none()
            || external(&second).as_deref() != Some(screen_type.as_str())
            || external(&third).as_deref() != Some(screen_type.as_str())
            || word(&staged).find_all(part.body()).len() != 5
            || !plain_local("s16", &red, part.opening)
        {
            continue;
        }
        let pure = re(&format!(
            r"\bstatic\s+(?:__inline__|inline)\s+s16\s+{normalizer}\(s32[ \t]+({IDENT})\)\s*\{{\s*return \(s16\)\(u16\)\1;\s*\}}"
        ));
        if pure.search(&context, 0).is_none() {
            continue;
        }
        let red_base = re_m(&format!(
            concat!(
                r"^[ \t]*s32 ({id}) = \(s32\) \(\(s16\) ({id}) \* {id}\) / 4096;\r?\n",
                r"[ \t]*if \(\1 >= 0x100\) \{{\r?\n[ \t]*\2 = 0xFF;\r?\n",
                r"[ \t]*\}} else \{{\r?\n[ \t]*\2 = \(u16\) \1;\r?\n[ \t]*\}}"
            ),
            id = IDENT
        ));
        let [base_hit] = &finditer(&red_base, clean, arm.0, open)[..] else {
            continue;
        };
        let shared_red = string(group(clean, base_hit, 2));
        if !plain_local("u16", &shared_red, part.opening)
            || word(&shared_red).search(&clean[open..end], 0).is_some()
        {
            continue;
        }
        let red_decode = re_m(&format!(
            r"^[ \t]*({red}) = \(u16\) \(\(u32\) \({IDENT} & 0xF800\) >> 8\);\r?$",
        ));
        let [decode] = &finditer(&red_decode, clean, open, lo)[..] else {
            continue;
        };
        let coord_read = re_m(&format!(
            r"^[ \t]*{cursor}->s = {normalizer}\(\(\(s16\)({IDENT})\)\);\r?$",
        ));
        let [coord_read] = &finditer(&coord_read, clean, hi, end)[..] else {
            continue;
        };
        let coord = string(group(clean, coord_read, 1));
        let coord_scope = if scoped { open } else { part.opening };
        if !plain_local("u16", &coord, coord_scope) || (scoped && coord != "capturedOverlayS") {
            continue;
        }
        let coord_write = re_m(&format!(
            r"^[ \t]*({coord}) = M2C_FIELD\({IDENT}, u8 \*, 6\) \* 0x10;\r?$",
        ));
        let [coord_write] = &finditer(&coord_write, clean, open, lo)[..] else {
            continue;
        };
        if word(&red).find_all(&clean[open..end]).len() != 2
            || word(&coord).find_all(&clean[open..end]).len() != 2 + usize::from(scoped)
            || [
                &red,
                &shared_red,
                &coord,
                &normalizer,
                &staged,
                &cursor,
                &second,
                &third,
                &screen_type,
                &output_type,
                &String::from("s"),
                &String::from("t"),
                &String::from("x"),
                &String::from("y"),
                &String::from("z"),
            ]
            .iter()
            .any(|value| {
                re_m(&format!(r"^[ \t]*#[ \t]*(?:define|undef)[ \t]+{value}\b"))
                    .search(&context, 0)
                    .is_some()
            })
        {
            continue;
        }
        let decode_pos = span(decode, 1).0;
        let coord_pos = span(coord_write, 1).0;
        let coord_use = span(coord_read, 1).0;
        let Some(red_live) = initialized_region(clean, arm, decode_pos, span(&hit, 11).0) else {
            continue;
        };
        let Some(coord_live) = initialized_region(clean, arm, coord_pos, coord_use) else {
            continue;
        };
        if red_live.1 != end || coord_live.1 != end {
            continue;
        }
        // Each reference outside the overlay must have a write in its own
        // enclosing block. Record these regions to rule out entry by goto.
        let mut regions = vec![red_live, coord_live];
        let idle = [&red, &shared_red, &coord].into_iter().all(|value| {
            let mentions = finditer(&word(value), clean, part.opening, part.end);
            let assign = re(&format!(r"^{value}[ \t]*=(?!=)"));
            let mut writes = Vec::new();
            for mention in mentions.into_iter().skip(1) {
                let at = span(&mention, 0).0;
                if open < at && at < end {
                    continue;
                }
                if assign.search(&clean[at..part.end], 0).is_some() {
                    writes.push(at);
                } else {
                    let Some(region) = writes.iter().rev().find_map(|&write| {
                        let block =
                            enclosing_block(clean, write as isize, part.opening as isize)? as usize;
                        let block_end = close(clean, block, '{', '}')?;
                        initialized_region(clean, (block, block_end, 0), write, at)
                    }) else {
                        return false;
                    };
                    if region.0 < open && end < at {
                        return false;
                    }
                    regions.push(region);
                }
            }
            true
        });
        let back_edges = re(&format!(r"\bgoto\s+({IDENT})\s*;"));
        let can_revisit_old_value = finditer(&back_edges, clean, open, arm.1)
            .iter()
            .any(|jump| {
                let label = string(group(clean, jump, 1));
                re_m(&format!(r"^[ \t]*{label}[ \t]*:"))
                    .search(&clean[arm.0..open], 0)
                    .is_some()
            });
        if !idle
            || can_revisit_old_value
            || !jumps_stay_in_arm(
                clean,
                part.opening,
                part.end,
                &arms,
                &BTreeSet::new(),
                arm,
                &regions,
            )
        {
            continue;
        }
        // Keep other branches' values independent even when a carrier is
        // shared. The selected case must have no alternate entry or read.
        if word(&red).find_all(&clean[lo..end]).len() != 1
            || word(&coord).find_all(&clean[lo..end]).len() != 1
            || re(&format!(
                r"(?&)\s*\(*\s*(?:{red}|{shared_red}|{coord}|{cursor}|{second}|{third})\b"
            ))
            .search(part.body(), 0)
            .is_some()
        {
            continue;
        }
        let (s0, s1) = span(&hit, s_group);
        let (t0, t1) = span(&hit, t_group);
        let (a, b) = span(&hit, 10);
        let (decode_start, decode_end) = span(decode, 1);
        let mut edits = vec![
            (a, b, cs(&shared_red)),
            (decode_start, decode_end, cs(&shared_red)),
        ];
        if scoped {
            // With an already local coordinate, keep the proven screen capture
            // and emit the other order of the two independent halfword stores.
            let order = [&source[s0..s1], &source[t0..t1]].concat();
            edits.push((t0, s1, order));
            children.push((cs(RED_AND_ORDER), edit(source, &edits)));
            continue;
        }
        for n in [1, 12, 18] {
            let (a, b) = span(&hit, n);
            edits.push((a, b, vec![]));
        }
        for n in [14, 15, 16] {
            let (a, b) = span(&hit, n);
            edits.push((a, b, cs(&third)));
        }
        for m in [coord_read, coord_write] {
            let (a, b) = span(m, 1);
            edits.push((a, b, cs("capturedOverlayS")));
        }
        let Some(line_end) = clean[open..end].iter().position(|&c| c == '\n') else {
            continue;
        };
        let at = open + line_end + 1;
        if clean[open + 1..at].iter().any(|ch| !ch.is_whitespace()) {
            continue;
        }
        edits.push((at, at, cs("u16 capturedOverlayS;\n")));
        edits.push((s0, t1, [&source[t0..t1], &source[s0..s1]].concat()));
        children.push((cs(FAMILY), edit(source, &edits)));
    }
    children
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    let [source, function, header] = args else {
        return None;
    };
    (name == "rebase_overlay_vertex_payload.variants").then(|| {
        list(
            &variants(&text(source), &text(function), &text(header)),
            |(family, child)| tuple(&[s(family), s(child)]),
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEADER: &str = r#"
typedef unsigned char u8;
typedef signed short s16;
typedef unsigned short u16;
typedef signed int s32;
typedef unsigned int u32;
#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))
"#;
    const SOURCE: &str = r#"
typedef struct { s16 x, y, z; u16 flag; s16 s, t, rg, ba; } Output;
typedef struct { s16 tag, x, y, z; Extra info; } Vertex;
extern Vertex *second;
extern Vertex *third;
extern Output *out;
static __inline__ s16 narrow(s32 value) { return (s16)(u16)value; }
void draw(void) {
u16 sharedRed;
s16 overlayRed;
u16 coord;
switch (mode) {
case 1:
{
sharedRed = input;
{
s32 quotient = (s32) ((s16) sharedRed * scale) / 4096;
if (quotient >= 0x100) {
sharedRed = 0xFF;
} else {
sharedRed = (u16) quotient;
}
}
consume(sharedRed);
if (mode != 0x60) {
overlayRed = (u16) ((u32) (input & 0xF800) >> 8);
coord = M2C_FIELD(texture, u8 *, 6) * 0x10;
if (skip) goto emit;
emit:
out++;
{
Vertex *staged;
*(s16 *)out = (u16) (u16) second->x;
out->y = (s16) -(s16) (u16) second->y;
depth = (s16) -(s16) (u16) second->z;
out->s = narrow(sValue);
out->t = tValue;
out->rg = (s16) (((u16)green) + ((s32) ((u32) (u16) overlayRed << 0x10) >> 8));
staged = third;
out->ba = (s16) (((s32) (blue << 0x10) >> 8) + alpha.value);
out->z = depth;
out++;
*(s16 *)out = (u16) (u16) staged->x;
out->y = (s16) -(s16) (u16) staged->y;
depth = (s16) -(s16) (u16) staged->z;
out->s = narrow(thirdS);
*(s16 *)((u8 *)out + 10) = thirdT;
out->z = depth;
out->rg = (s16) (thirdGreen + ((s32) (thirdRed << 0x10) >> 8));
{
s32 packed = (s32) ((u32) thirdBlue << 0x10);
packed >>= 8;
out->ba = (s16) (((u32) (flag & 0xFF)) + packed);
}
out++;
}
out->s = narrow(((s16)coord));
}
}
break;
}
}
"#;

    fn children(source: &str) -> Vec<(Text, Text)> {
        variants(&cs(source), &cs("draw"), &cs(HEADER))
    }

    #[test]
    fn rebases_only_the_overlay_payload() {
        let children = children(SOURCE);
        assert_eq!(children.len(), 1);
        let child = string(&children[0].1);
        assert!(child.contains(
            "consume(sharedRed);\nif (mode != 0x60) {\nu16 capturedOverlayS;\nsharedRed ="
        ));
        assert!(child.contains("out->t = tValue;\nout->s = narrow(sValue);"));
        assert!(child.contains("((s32) (sharedRed << 0x10) >> 8)"));
        assert!(child.contains("out->s = narrow(((s16)capturedOverlayS));"));
        assert!(child.contains("depth = (s16) -(s16) (u16) third->z;"));
        assert!(!child.contains("staged"));
    }

    #[test]
    fn keeps_the_staged_screen_with_a_scoped_texture_coordinate() {
        let source = SOURCE
            .replace("u16 coord;\n", "")
            .replace(
                "if (mode != 0x60) {\n",
                "if (mode != 0x60) {\nu16 capturedOverlayS;\n",
            )
            .replace("coord = ", "capturedOverlayS = ")
            .replace("((s16)coord)", "((s16)capturedOverlayS)")
            .replace(
                "out->s = narrow(sValue);\nout->t = tValue;",
                "out->t = tValue;\nout->s = narrow(sValue);",
            );
        let candidates = children(&source);
        assert_eq!(candidates.len(), 1);
        assert_eq!(string(&candidates[0].0), RED_AND_ORDER);
        let child = string(&candidates[0].1);
        assert!(child.contains("u16 capturedOverlayS;\nsharedRed ="));
        assert!(child.contains("out->s = narrow(sValue);\nout->t = tValue;"));
        assert!(child.contains("((s32) (sharedRed << 0x10) >> 8)"));
        assert!(child.contains("staged = third;"));
        assert!(child.contains("depth = (s16) -(s16) (u16) staged->z;"));
        assert!(children(
            &source.replace("u16 capturedOverlayS;", "volatile u16 capturedOverlayS;")
        )
        .is_empty());
        assert!(children(&source.replace("out->t = tValue;", "out->t = out->s;")).is_empty());
    }

    #[test]
    fn rejects_overlapping_or_observable_storage() {
        for (from, to) in [
            ("consume(sharedRed);", "consume(&sharedRed);"),
            ("extern Vertex *third;", "extern Vertex *volatile third;"),
            ("s16 s, t, rg, ba;", "volatile s16 s, t, rg, ba;"),
            ("if (skip) goto emit;", "if (skip) goto old;"),
            (
                "if (mode != 0x60) {\noverlayRed",
                "goto emit;\nif (mode != 0x60) {\noverlayRed",
            ),
            ("out->t = tValue;", "out->t = out->s;"),
            ("return (s16)(u16)value;", "return (s16)(u16)next(value);"),
            (
                "out->s = narrow(((s16)coord));",
                "out->s = narrow(((s16)coord));\nconsume(coord);",
            ),
        ] {
            let labeled = SOURCE.replace("consume(sharedRed);", "old:\nconsume(sharedRed);");
            let source = labeled.replace(from, to);
            assert_ne!(source, labeled);
            assert!(children(&source).is_empty(), "{to}");
        }
    }
}
