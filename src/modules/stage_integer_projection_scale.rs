//! Keep the camera load next to a repeated fixed-point depth call by outlining its argument in an inline helper.
use super::compiler_phase_repairs::fresh;
use super::csource::{blank, find};
use super::integer_repair_support::{edit, view, IDENT, NUMBER};
use super::pattern_repairs::{group, re, re_m, span, Edit};
use super::{cs, escape, RustRepairMeta};
use std::collections::BTreeMap;
use std::ops::Range;

const FAMILY: &str = "stage_integer_projection_scale";
const INLINE_RELOAD: &str = "inline_scale_argument_with_later_reload";
type Text = Vec<char>;
type Group = (String, String, String, String, bool);

#[derive(Default)]
struct Plan {
    moves: Vec<Edit>,
    calls: Vec<ScaleCall>,
}

struct ScaleCall {
    span: Range<usize>,
    capture_at: usize,
    capture: Text,
    camera: String,
    depth: String,
    direct_origin: Option<String>,
}

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY, INLINE_RELOAD],
    needs: &["source", "name", "header"],
    order: 160,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn string(text: &[char]) -> String {
    text.iter().collect()
}

fn escaped(text: &str) -> String {
    string(&escape(&cs(text)))
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let Some((start, _)) = find(source, name) else { return vec![] };
    let body = part.body();
    let offset = part.opening + 1;
    let context: Text = blank(header).into_iter().chain(['\n']).chain(part.clean[..start].iter().copied()).collect();
    let new_helper = fresh(source, header, "calculateProjectionScale");
    // The three consecutive writes are to the same automatic work vector.
    let sequence = re_m(&format!(r"^[ \t]*({IDENT})[ \t]*=[ \t]*({IDENT}(?:\([^;\n]*\))?);\n([ \t]*({IDENT})[ \t]*=[ \t]*({IDENT});\n)((?:[ \t]*({IDENT})->x[ \t]*=[ \t]*\1\.x;\n)[ \t]*\7->y[ \t]*=[ \t]*(?:\(s32\)[ \t]*)?\1\.y;\n[ \t]*\7->z[ \t]*=[ \t]*(?:\(s32\)[ \t]*)?\1\.z;\n)[ \t]*[^;{{}}\n=]+=[ \t]*(({IDENT})\(\(\(\1\.z[ \t]*-[ \t]*\4->z\)[ \t]*\+[ \t]*({NUMBER})\)[ \t]*\*[ \t]*({NUMBER})\));"));
    // Group by record type, callee, constants and incoming vector shape. The
    // last key separates direct record copies from a vector returned by a call.
    let mut plans: BTreeMap<Group, Plan> = BTreeMap::new();
    for hit in sequence.find_all(body) {
        let get = |n| string(group(body, &hit, n));
        let (pos, assignment, camera, origin, work, callee, bias, scale) =
            (get(1), get(2), get(4), get(5), get(7), get(9), get(10), get(11));
        let (first, end) = span(&hit, 0);
        let before = &body[..first];
        let site = &body[first..end];
        if site != &source[offset + first..offset + end] { continue; }
        let prefix = re(&format!(r"\bconst\s+(struct\s+{IDENT})\s*\*\s*{}\s*;", escaped(&camera)));
        let Some(camera_decl) = prefix.find_all(before).pop() else { continue; };
        let typ = string(group(before, &camera_decl, 1));
        let Some(tag) = typ.strip_prefix("struct ") else { continue; };
        let record_def = r"\{\s*s32\s+x\s*,\s*y\s*,\s*z\s*;\s*\}\s*;";
        if re(&format!(r"\bstruct\s+{}\s*{record_def}", escaped(tag))).search(&context, 0).is_none() {
            continue;
        }
        let typ_pat = typ.split_whitespace().map(escaped).collect::<Vec<_>>().join(r"\s+");
        let outer = re(&format!(r"\bconst\s+{typ_pat}\s*\*\s*volatile\s+{}\s*;", escaped(&origin)));
        let work_decl = re(&format!(r"\b{typ_pat}\s*\*\s*{}\s*=\s*&({IDENT})\s*;", escaped(&work)));
        let Some(work_match) = work_decl.find_all(before).pop() else { continue; };
        let record = string(group(before, &work_match, 1));
        let object = re(&format!(r"(?m)^[ \t]*{typ_pat}\s+{}\s*;", escaped(&record)));
        let c_decl = re(&format!(r"\bs32\s+{}\s*\(\s*s32(?:\s+{IDENT})?\s*\)\s*;", escaped(&callee)));
        let position_decl = re(&format!(r"(?m)^[ \t]*struct\s+({IDENT})\s+(?:{IDENT}\s*,\s*)*{}\s*(?:,\s*{IDENT}\s*)*;", escaped(&pos)));
        let Some(position_match) = position_decl.find_all(before).pop() else { continue; };
        let position_type = string(group(before, &position_match, 1));
        let plain_fields = r"\{\s*s(?:8|16|32)\s+x\s*,\s*y\s*,\s*z(?:\s*,\s*[A-Za-z_]\w*)*\s*;\s*\}\s*;";
        if re(&format!(r"\bstruct\s+{}\s*{plain_fields}", escaped(&position_type))).search(&context, 0).is_none() {
            continue;
        }
        let names = [pos.as_str(), camera.as_str(), origin.as_str(), work.as_str(), record.as_str(), callee.as_str(), "camera", "depth", "s32"];
        if re(&format!(r"\b(?:volatile|_Atomic)\b[^;{{}}]*\b{}\s*[,;]", escaped(&pos))).search(before, 0).is_some() {
            continue;
        }
        let macros = re_m(&format!(r"^[ \t]*#[ \t]*(?:define|undef)[ \t]+(?:{}|x|y|z)\b",
            names.iter().map(|value| escaped(value)).collect::<Vec<_>>().join("|")));
        if outer.search(before, 0).is_none() || object.search(before, 0).is_none()
            || c_decl.search(&context, 0).is_none() || macros.search(&context, 0).is_some() {
            continue;
        }
        let work_end = span(&work_match, 0).1;
        let camera_end = span(&camera_decl, 0).1;
        // A reassigned work pointer may address a volatile object or alias the
        // origin slot. This shape only uses the local record initialized above.
        if re(&format!(r"\b{}\b", escaped(&work))).search(before, work_end).is_some()
            || re(&format!(r"\b{}\b", escaped(&camera))).search(before, camera_end).is_some() {
            continue;
        }
        let (capture_start, capture_end) = span(&hit, 3);
        let (_, stores_end) = span(&hit, 6);
        let (call_start, call_end) = span(&hit, 8);
        let plan = plans.entry((typ, callee, bias, scale, assignment.contains('('))).or_default();
        plan.moves.push((offset + capture_start, offset + capture_end, vec![]));
        let reload = re(&format!(r"^\n[ \t]*{}[ \t]*=[ \t]*{};", escaped(&camera), escaped(&origin)));
        let lvalue = &body[stores_end..call_start];
        let only_rhs_uses_camera = re(&format!(r"\b{}\b", escaped(&camera))).search(lvalue, 0).is_none();
        let adjacent_reload = reload.search(&body[end..], 0).is_some();
        let source_moves_across_plain_lvalue = re(r"^[ \t]*(?:[A-Za-z_]\w*|[A-Za-z_]\w*\([A-Za-z_]\w*,[ \t]*s32[ \t]*\*,[ \t]*(?:0[xX][0-9a-fA-F]+|[0-9]+)\))[ \t]*=[ \t]*$").search(lvalue,0).is_some();
        plan.calls.push(ScaleCall {
            span: offset + call_start..offset + call_end,
            capture_at: offset + stores_end,
            capture: body[capture_start..capture_end].to_vec(),
            camera,
            depth: format!("{pos}.z"),
            direct_origin: (adjacent_reload && only_rhs_uses_camera && source_moves_across_plain_lvalue).then_some(origin),
        });
    }
    let mut children = vec![];
    for ((typ, callee, bias, scale, _), mut plan) in plans {
        if plan.calls.len() < 3 { continue; }
        let signature = format!("(const {typ} *camera, s32 depth)");
        let function = format!(" {{\n    return {callee}(((depth - camera->z) + {bias}) * {scale});\n}}");
        let existing = re(&format!(r"(?m)^static __inline__ s32 ({IDENT}){}",
            escaped(&format!("{signature}{function}"))));
        let available = existing.search(&part.clean[..start], 0).map(|found|
            string(group(&part.clean[..start], &found, 1))).filter(|candidate| {
                let replacement = escaped(candidate);
                re(&format!(r"\b{replacement}\b(?!\s*\()")).search(body, 0).is_none()
                    && re_m(&format!(r"^[ \t]*#[ \t]*(?:define|undef)[ \t]+{replacement}\b"))
                        .search(&context, 0).is_none()
            });
        let helper = if let Some(available) = available {
            available
        } else {
            let declaration = format!("static __inline__ s32 {new_helper}{signature}{function}\n\n");
            plan.moves.push((start, start, cs(&declaration)));
            new_helper.clone()
        };
        let apply = |allow_direct_origin: bool| {
            let mut edits = plan.moves.clone();
            for call in &plan.calls {
                let argument = match call.direct_origin.as_ref().filter(|_| allow_direct_origin) {
                    Some(origin) => origin,
                    None => {
                        edits.push((call.capture_at, call.capture_at, call.capture.clone()));
                        &call.camera
                    }
                };
                edits.push((call.span.start, call.span.end, cs(&format!("{helper}({argument}, {})", call.depth))));
            }
            edit(source, &edits)
        };
        children.push((cs(FAMILY), apply(false)));
        if plan.calls.iter().any(|call| call.direct_origin.is_some()) {
            children.push((cs(INLINE_RELOAD), apply(true)));
        }
        if children.len() >= 4 { break; }
    }
    children
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "stage_integer_projection_scale.variants" => {
            let alts = variants(&text(args[0]), &text(args[1]), &text(args[2]));
            Some(list(&alts, |(family, child)| tuple(&[s(family), s(child)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SITE: &str = "{
struct Vector *work = &scratch;
const struct Vector *camera;
position = transformed;
camera = saved;
work->x = position.x;
work->y = (s32) position.y;
work->z = (s32) position.z;
output = scaleDepth(((position.z - camera->z) + 0x400) * 2);
adjust(work, camera);
}
";

    fn example(site: &str) -> String {
        format!("struct Vector {{ s32 x, y, z; }};
struct ShortVector {{ s16 x, y, z; }};
s32 scaleDepth(s32);
s32 output;

void f(const struct Vector *origin) {{
const struct Vector *volatile saved;
struct Vector scratch;
struct ShortVector position, transformed;
saved = origin;
{}
}}
", site.repeat(3))
    }

    fn run(input: &str) -> Vec<String> {
        variants(&cs(input), &cs("f"), &[]).into_iter().map(|(_, child)| string(&child)).collect()
    }

    #[test]
    fn moves_origin_capture_and_groups_repeated_scale_arguments() {
        let result = run(&example(SITE));
        assert_eq!(result.len(), 1);
        assert_eq!(result[0].matches("static __inline__ s32 calculateProjectionScale").count(), 1);
        assert_eq!(result[0].matches("work->z = (s32) position.z;\ncamera = saved;\noutput = calculateProjectionScale(camera, position.z);").count(), 3);
    }

    #[test]
    fn reuses_a_visible_helper_and_keeps_the_later_camera_read() {
        let existing = "static __inline__ s32 getScale(const struct Vector *camera, s32 depth) {\n    return scaleDepth(((depth - camera->z) + 0x400) * 2);\n}\n\n";
        let input = example(&SITE.replace("adjust(work, camera);", "camera = saved;\nadjust(work, camera);"))
            .replace("void f", &format!("{existing}void f"));
        let result = run(&input);
        assert_eq!(result.len(), 2);
        assert!(result.iter().all(|child| child.matches("static __inline__").count() == 1));
        assert_eq!(result[0].matches("output = getScale(camera, position.z);\ncamera = saved;").count(), 3);
        assert_eq!(result[1].matches("output = getScale(saved, position.z);\ncamera = saved;").count(), 3);
        assert_eq!(result[1].matches("camera = saved;").count(), 3);
        let observes_camera = input.replace("output = scaleDepth", "camera->result = scaleDepth");
        assert_eq!(run(&observes_camera).len(), 1);
        let later_reload = input.replace("camera = saved;\nadjust(work, camera);", "observe(camera);\ncamera = saved;\nadjust(work, camera);");
        assert_eq!(run(&later_reload).len(), 1);
    }

    #[test]
    fn rejects_a_reassigned_work_pointer_and_nonmatching_depth_component() {
        for changed in [
            SITE.replace("position = transformed;", "work = other;\nposition = transformed;"),
            SITE.replace("position.z - camera->z", "position.y - camera->z"),
            SITE.replace("work->z = (s32) position.z;", "work->z = (s32) other.z;"),
        ] {
            assert!(run(&example(&changed)).is_empty());
        }
    }
}
