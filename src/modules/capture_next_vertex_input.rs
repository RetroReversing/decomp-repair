//! Load the following screen pointer while the current vertex writes its
//! color payload. Keep the vertex cursor's original publication point.
use super::integer_abi::scalar;
use super::integer_repair_support::{
    address_taken, edit, locals_for, macro_argument_mentions, view, View, IDENT,
};
use super::loop_storage_shapes::fresh;
use super::pattern_repairs::{contains, finditer, group, re, re_m, span, Edit};
use super::stage_repeated_vertex_depth_stores::ordinary_screen_pointer_type;
use super::vertex_texture_scalar_stores::texture_cursors;
use super::{cs, RustRepairMeta};

const FAMILY: &str = "capture_next_vertex_input";
const EARLY_DEPTH: &str = "negate_native_depth_at_capture";
const RAW_DEPTH: &str = "capture_native_depth_before_negation";
const RAW_BLUE: &str = "capture_native_blue_before_packing";
const SPLIT_BLUE_SHIFTS: &str = "split_captured_native_blue_shifts";
const BLUE_AROUND_NEXT: &str = "split_blue_around_screen_capture";
const SCREEN_BETWEEN_COLORS: &str = "capture_screen_between_overlay_colors";
const STAGE_BLUE: &str = "stage_native_blue_before_screen_capture";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY, STAGE_BLUE, RAW_BLUE, SPLIT_BLUE_SHIFTS, RAW_DEPTH, EARLY_DEPTH, BLUE_AROUND_NEXT, SCREEN_BETWEEN_COLORS],
    needs: &["source", "name", "header"],
    order: 126,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

struct Vertex {
    start: usize,
    end: usize,
    input: String,
    input_type: String,
    uses: [(usize, usize); 3],
    after_texture: usize,
    indent: String,
    newline: &'static str,
}

pub(super) fn local_depth(part: &View, start: usize, name: &[char]) -> bool {
    let clean = &part.clean;
    let enclosing = |at| super::c_scan::enclosing_block(clean, at as isize, part.opening as isize);
    let Some(block) = enclosing(start).filter(|&block| block >= 0) else {
        return false;
    };
    let block = block as usize;
    let Some(end) = super::pattern_repairs::close(clean, block, '{', '}') else {
        return false;
    };
    let name_text: String = name.iter().collect();
    let declaration = re_m(&format!(r"^[ \t]*s32[ \t]+{name_text};"));
    !address_taken(&clean[block..end], name)
        && finditer(&declaration, clean, block + 1, start)
            .iter()
            .any(|hit| enclosing(span(hit, 0).0) == Some(block as isize))
}

fn stage_blue_before_capture(
    source: &[char],
    part: &View,
    context: &[char],
    cursor: &str,
    macro_named: impl Fn(&[char]) -> bool,
) -> Vec<(Vec<char>, Vec<char>)> {
    let clean = &part.clean;
    let pattern = re_m(&format!(concat!(
        r"^([ \t]*)({id})[ \t]+\*({id});\r?\n",
        r"[ \t]*\*\(s16 \*\){cursor} = \(u16\) \(u16\) ({id})->x;\r?\n",
        r"[ \t]*{cursor}->y = \(s16\) -\(s16\) \(u16\) \4->y;\r?\n",
        r"[ \t]*({id}) = -\(s32\) \(u16\) \4->z;\r?\n",
        r"[ \t]*{cursor}->s = \(s16\) {id};\r?\n",
        r"[ \t]*{cursor}->t = \(s16\) {id};\r?\n",
        r"([ \t]*\3 = ({id});\r?\n)",
        r"[ \t]*\{{\r?\n[ \t]*s32 ({id}) = \(\(s32\) \({id} << 0x10\) >> 8\);\r?\n",
        r"[ \t]*{cursor}->rg = \(s16\) \(\8 \+ {id}\);\r?\n[ \t]*\}}\r?\n",
        r"([ \t]*\{{\r?\n[ \t]*s32 ({id}) = (\(\(s32\) \(({id}) << 0x10\) >> 8\));\r?\n",
        r"[ \t]*{cursor}->ba = \(s16\) \(\10 \+ ({id}(?:\.{id})?)\);\r?\n[ \t]*\}}\r?\n)",
        r"[ \t]*{cursor}->z = \(s16\) \(\5\);\r?\n[ \t]*{cursor}\+\+;\r?\n",
        r"[ \t]*\*\(s16 \*\){cursor} = \(u16\) \(u16\) \3->x;\r?\n"
    ), cursor=cursor, id=IDENT));
    let sites = finditer(&pattern, clean, part.opening + 1, part.end);
    if sites.is_empty() {
        return vec![];
    }
    let locals = locals_for(part);
    let fresh_name: String = fresh(source, context, &cs("capturedNativeBlue")).into_iter().collect();
    let token = re(IDENT);
    let define = re_m(r"^[ \t]*#[ \t]*(?:define|undef)\b(?:[^\r\n\\]|\\[^\r\n]|\\\r?\n)*");
    let defines = finditer(&define, context, 0, context.len());
    sites.into_iter().filter_map(|hit| {
        let (lo, hi) = span(&hit, 0);
        let blue = group(clean, &hit, 12);
        let blue_text: String = blue.iter().collect();
        let blue_word = re(&format!(r"\b{blue_text}\b"));
        let blue_decl = locals.iter().find(|decl| decl.name(part) == blue)?;
        let block = super::c_scan::enclosing_block(clean, lo as isize, part.opening as isize)?;
        let enclosing = |at| super::c_scan::enclosing_block(clean, at as isize, part.opening as isize);
        let blue_end = enclosing(blue_decl.start)
            .and_then(|open| usize::try_from(open).ok())
            .and_then(|open| super::pattern_repairs::close(clean, open, '{', '}'))?;
        let type_name: String = group(clean, &hit, 2).iter().collect();
        let next: String = group(clean, &hit, 7).iter().collect();
        if source[lo..hi] != clean[lo..hi]
            || token.find_all(&clean[lo..hi]).iter().any(|name| macro_named(group(&clean[lo..hi], name, 0)))
            || !matches!(super::pattern_repairs::rstrip(&clean[..lo]).last(), Some(';' | '{'))
            || enclosing(span(&hit, 6).0) != Some(block)
            || blue_decl.end >= lo || blue_end < hi
            || (blue_decl.type_(part) != cs("s16") && blue_decl.type_(part) != cs("u16"))
            || defines.iter().any(|m| blue_word.search(group(context, m, 0), 0).is_some())
            || macro_argument_mentions(context, part.body(), &blue_word)
            || ordinary_screen_pointer_type(part, context, &next, cursor).as_deref() != Some(&type_name)
        {
            return None;
        }
        let indent: String = group(clean, &hit, 1).iter().collect();
        let next_line = span(&hit, 6).0;
        let (ba_start, ba_end) = span(&hit, 9);
        let after_decl = clean[lo..next_line].iter().position(|&c| c == '\n')? + lo + 1;
        let newline = if clean[after_decl - 2] == '\r' { "\r\n" } else { "\n" };
        let value: String = group(clean, &hit, 11).iter().collect();
        let alpha: String = group(clean, &hit, 13).iter().collect();
        let edits = [
            (after_decl, after_decl, cs(&format!("{indent}s32 {fresh_name};{newline}"))),
            (next_line, next_line, cs(&format!("{indent}{fresh_name} = {value};{newline}"))),
            (ba_start, ba_end, cs(&format!("{indent}{cursor}->ba = (s16) ({fresh_name} + {alpha});{newline}"))),
        ];
        Some((cs(STAGE_BLUE), edit(source, &edits)))
    }).take(8).collect()
}

// Keep the halfword read in place. Test either delaying both shifts to the
// store or left-shifting at the capture and right-shifting at the store.
fn schedule_captured_blue(
    source: &[char],
    part: &View,
    context: &[char],
    cursor: &str,
    split_shifts: bool,
    macro_named: impl Fn(&[char]) -> bool,
) -> Vec<(Vec<char>, Vec<char>)> {
    let clean = &part.clean;
    let (capture, consume, family) = if split_shifts {
        (
            format!(r"^[ \t]*({IDENT}) = (\(u16\) ({IDENT}));\r?\n"),
            r"\(\(s32\) \(\(u32\) \1 << 0x10\) >> 8\)",
            SPLIT_BLUE_SHIFTS,
        )
    } else {
        (
            format!(r"^[ \t]*({IDENT}) = (\(\(s32\) \(({IDENT}) << 0x10\) >> 8\));\r?\n"),
            r"\1",
            RAW_BLUE,
        )
    };
    let pattern = re_m(&format!(concat!(
        r"{capture}",
        r"[ \t]*{id} = {id};\r?\n[ \t]*\{{\r?\n",
        r"[ \t]*s32 {id} = \(\(s32\) \({id} << 0x10\) >> 8\);\r?\n",
        r"[ \t]*{cursor}->rg = \(s16\) \({id} \+ {id}\);\r?\n[ \t]*\}}\r?\n",
        r"[ \t]*{cursor}->ba = \(s16\) \(({consume}) \+ {id}(?:\.{id})?\);"
    ), cursor=cursor, id=IDENT, capture=capture, consume=consume));
    let locals = locals_for(part);
    let words = re(IDENT);
    finditer(&pattern, clean, part.opening + 1, part.end).iter().filter_map(|site| {
        let (start, stop) = span(site, 0);
        let holder = group(clean, site, 1);
        let color = group(clean, site, 3);
        let declaration = locals.iter().find(|d| d.name(part) == holder)?;
        let holder_text: String = holder.iter().collect();
        let names = re(&format!(r"\b(?:{holder_text}|{})\b", color.iter().collect::<String>()));
        let uses = re(&format!(r"\b{holder_text}\b"));
        let references = finditer(&uses, clean, part.opening + 1, part.end);
        if declaration.type_(part) != cs("s32")
            || !local_depth(part, start, holder)
            || references.len() != 3
            || source[start..stop] != clean[start..stop]
            || words.find_all(&clean[start..stop]).iter()
                .any(|word| macro_named(group(&clean[start..stop], word, 0)))
            || names.search(context, 0).is_some()
            || macro_argument_mentions(context, part.body(), &names)
            || !super::stage_repeated_vertex_depth_stores::independent_payload_scalar(part, color, start)
            || !locals.iter().any(|d| d.name(part) == color
                && matches!(d.type_(part), ['s' | 'u', '1', '6']))
            || (split_shifts && [("u16", (16, false)), ("s32", (32, true))].iter()
                .any(|(ty, width)| scalar(&cs(ty), context, Some(&cs("mips")), &[]) != Some(*width)))
            || macro_named(&cs("u32"))
            || scalar(&cs("u32"), context, Some(&cs("mips")), &[]) != Some((32, false))
        {
            return None;
        }
        let (a, b) = span(site, 2);
        let (c, d) = span(site, 4);
        let color: String = color.iter().collect();
        let (capture, consume) = if split_shifts {
            (format!("(s32) ((u32) {color} << 0x10)"), format!("({holder_text} >> 8)"))
        } else {
            (format!("(u16) {color}"), format!("((s32) ((u32) {holder_text} << 0x10) >> 8)"))
        };
        let edits = [(a, b, cs(&capture)), (c, d, cs(&consume))];
        Some((cs(family), edit(source, &edits)))
    }).take(8).collect()
}

/// Stage the blue left shift after RG, keeping the next screen read between
/// the two shifts of the following BA store.
fn split_blue_around_screen_capture(
    source: &[char],
    part: &View,
    context: &[char],
    cursor: &str,
    macro_named: impl Fn(&[char]) -> bool,
) -> Vec<(Vec<char>, Vec<char>)> {
    let pattern = re_m(&format!(
        concat!(
            r"^([ \t]*)({id})[ \t]+\*({id});\r?\n",
            r"[ \t]*\*\(s16 \*\){cursor} = \(u16\) \(u16\) ({id})->x;\r?\n",
            r"[ \t]*{cursor}->y = \(s16\) -\(s16\) \(u16\) \4->y;\r?\n",
            r"[ \t]*({id}) = \(s16\) -\(s16\) \(u16\) \4->z;\r?\n",
            r"[ \t]*{cursor}->s = \(s16\)[ \t]*{id};\r?\n",
            r"[ \t]*{cursor}->t = {id};\r?\n",
            r"([ \t]*\3 = ({id});\r?\n)",
            r"([ \t]*{cursor}->rg = \(s16\) \({id} \+ \(\(s32\) \({id} << 0x10\) >> 8\)\);\r?\n)",
            r"([ \t]*{cursor}->ba = \(s16\) \(\(\(s32\) \(({id}) << 0x10\) >> 8\) \+ ({id}(?:\.{id})?)\);\r?\n)",
            r"[ \t]*{cursor}->z = \5;\r?\n",
            r"[ \t]*{cursor}\+\+;\r?\n",
            r"[ \t]*\*\(s16 \*\){cursor} = \(u16\) \(u16\) \3->x;\r?\n"
        ),
        cursor = cursor,
        id = IDENT,
    ));
    let clean = &part.clean;
    let sites = finditer(&pattern, clean, part.opening + 1, part.end);
    if sites.is_empty()
        || macro_named(&cs("u32"))
        || scalar(&cs("u32"), context, Some(&cs("mips")), &[]) != Some((32, false))
    {
        return vec![];
    }
    let text = |chars: &[char]| chars.iter().collect::<String>();
    let fresh_name = text(&fresh(source, context, &cs("packedNativeBlue")));
    let words = re(IDENT);
    let locals = locals_for(part);
    sites
        .iter()
        .filter_map(|site| {
            let (a, b) = span(site, 0);
            let blue = group(clean, site, 10);
            let blue_name = text(blue);
            let input = group(clean, site, 7);
            let screen = text(input);
            let ty = text(group(clean, site, 2));
            let holder = group(clean, site, 3);
            let blue_word = re(&format!(r"\b{blue_name}\b"));
            if source[a..b] != clean[a..b]
                || !matches!(
                    super::pattern_repairs::rstrip(&clean[..a]).last(),
                    Some('{' | ';')
                )
                || words
                    .find_all(&clean[a..b])
                    .iter()
                    .any(|m| macro_named(group(&clean[a..b], m, 0)))
                || ordinary_screen_pointer_type(part, context, &screen, cursor).as_deref()
                    != Some(ty.as_str())
                || address_taken(part.body(), holder)
                || address_taken(part.body(), input)
                || address_taken(context, input)
                || !locals.iter().any(|decl| {
                    decl.name(part) == blue && matches!(decl.type_(part), ['s' | 'u', '1', '6'])
                })
                || !super::stage_repeated_vertex_depth_stores::independent_payload_scalar(
                    part, blue, a,
                )
                || macro_argument_mentions(context, part.body(), &blue_word)
            {
                return None;
            }
            let indent = text(group(clean, site, 1));
            let capture = text(group(source, site, 6));
            let alpha = text(group(source, site, 11));
            let (before, after) = (span(site, 6).0, span(site, 6).1);
            let (ba_start, ba_end) = span(site, 9);
            let newline = if source[ba_end - 2] == '\r' {
                "\r\n"
            } else {
                "\n"
            };
            let replacement = format!(
                "{indent}{{{newline}{indent}s32 {fresh_name};{newline}\
             {indent}{fresh_name} = (s32) ((u32) {blue_name} << 0x10);{newline}\
             {capture}{indent}{cursor}->ba = (s16) (({fresh_name} >> 8) + {alpha});{newline}\
             {indent}}}{newline}"
            );
            Some((
                cs(BLUE_AROUND_NEXT),
                edit(
                    source,
                    &[
                        (before, after, vec![]),
                        (ba_start, ba_end, cs(&replacement)),
                    ],
                ),
            ))
        })
        .take(8)
        .collect()
}

fn schedule_depth_negation(
    source: &[char],
    part: &View,
    context: &[char],
    cursor: &str,
    earlier: bool,
    macro_named: impl Fn(&[char]) -> bool,
) -> Vec<(Vec<char>, Vec<char>)> {
    use super::narrow_projected_base_shade::{arm_flow, confines_live_range, independent_arms};
    use super::reuse_disjoint_color_scalar::{arm_at, switch_arms};
    let clean = &part.clean;
    let (read_negation, texture_cast, stored_depth) = if earlier {
        ("", r"(?:\(s16\) )?", r"-\(s32\) \(u16\) (\2)")
    } else {
        (r"-\(s32\) ", r"\(s16\) ", r"\((\2)\)")
    };
    let pattern = re_m(&format!(concat!(
        r"^[ \t]*\*\(s16 \*\){cursor} = \(u16\) \(u16\) ({id})->x;\r?\n",
        r"[ \t]*{cursor}->y = \(s16\) -\(s16\) \(u16\) \1->y;\r?\n",
        r"[ \t]*({id}) = \(s16\) ({read_negation})\(u16\) \1->z;\r?\n",
        r"[ \t]*\*\(s16 \*\)\(\(u8 \*\){cursor} \+ 8\) = \(s16\) {id};\r?\n",
        r"[ \t]*{cursor}->t = {texture_cast}{id};\r?\n",
        r"(?:[ \t]*\{{\r?\n[ \t]*s32 {id} = [^;{{}}\r\n]+;\r?\n",
        r"[ \t]*{cursor}->(?:rg|ba) = \(s16\) [^;{{}}\r\n]+;\r?\n[ \t]*\}}\r?\n){{2}}",
        r"[ \t]*{cursor}->z = \(s16\) ({stored_depth});\r?\n",
        r"[ \t]*{cursor}\+\+;"
    ), cursor=cursor, id=IDENT, read_negation=read_negation,
       texture_cast=texture_cast, stored_depth=stored_depth));
    let sites = finditer(&pattern, clean, part.opening + 1, part.end);
    if sites.is_empty() {
        return vec![];
    }
    let Some(arms) = switch_arms(clean, part.opening, part.end) else { return vec![] };
    let locals = locals_for(part);
    let words = re(IDENT);
    sites.iter().filter_map(|site| {
        let (start, stop) = span(site, 0);
        let name = group(clean, site, 2);
        let text: String = name.iter().collect();
        let token = re(&format!(r"\b{text}\b"));
        let decl = locals.iter().find(|d| d.name(part) == name && d.type_(part) == cs("s16"))?;
        let writes = span(site, 2);
        let read = span(site, 5);
        let primary = arm_at(&arms, start)?;
        let switch_end = super::pattern_repairs::close(clean, primary.2, '{', '}')?;
        let ranges = super::paired_case_shade_lifetimes::arms(clean, primary.2, switch_end)?;
        let &(lo, hi) = ranges.iter().find(|&&(lo, hi)| lo <= start && stop <= hi)?;
        let declaration_pattern = re(&format!(
            r"\b{IDENT}(?:[ \t]+|\s*\*+\s*){text}\b[ \t]*(?=[,;=)\[])"
        ));
        let refs: Vec<_> = finditer(&token, clean, start, stop).iter().map(|hit| span(hit, 0)).collect();
        if refs != [writes, read]
            || source[start..stop] != clean[start..stop]
            || words.find_all(&clean[start..stop]).iter()
                .any(|word| macro_named(group(&clean[start..stop], word, 0)))
            || token.search(context, 0).is_some()
            || macro_argument_mentions(context, part.body(), &token)
            || !independent_arms(part, &ranges, name, decl.name_span.0, &token, &declaration_pattern)
        {
            return None;
        }
        let (flow, offset) = arm_flow(&clean[lo..hi], name)?;
        let write_line = clean[..writes.0].iter().rposition(|&c| c == '\n')? + 1;
        let read_end = clean[read.1..stop].iter().position(|&c| c == ';')? + read.1 + 1;
        if !confines_live_range(
            &flow, name, offset + write_line - lo, offset + read_end - lo,
        ) {
            return None;
        }
        // Truncation and negation commute modulo a halfword. Keep the
        // screen read and the vertex store at their original positions.
        let (a, b) = span(site, 3);
        let (c, d) = span(site, 4);
        let (family, load, store) = if earlier {
            (EARLY_DEPTH, cs("-(s32) "), cs(&format!("({text})")))
        } else {
            (RAW_DEPTH, vec![], cs(&format!("-(s32) (u16) {text}")))
        };
        Some((cs(family), edit(source, &[(a, b, load), (c, d, store)])))
    }).take(8).collect()
}

pub fn variants(
    source: &[char],
    function: &[char],
    header: &[char],
) -> Vec<(Vec<char>, Vec<char>)> {
    if !contains(source, " = -(s32) (u16)") && !contains(source, " = (s16) -(s16) (u16)") {
        return vec![];
    }
    let Some(part) = view(source, function) else {
        return vec![];
    };
    let clean = &part.clean;
    let header = super::csource::blank(header);
    let context = [&header, &cs("\n"), &clean[..part.opening]].concat();
    if contains(&context, "##")
        || re_m(r"^[ \t]*#[ \t]*include\b")
            .search(&context, 0)
            .is_some()
        || re_m(r"^[ \t]*#").search(part.body(), 0).is_some()
        || re(r"\btypedef\b[^;{}]*\bvolatile\b[^;{}]*\b(?:s16|u16|s32)\s*;")
            .search(&context, 0)
            .is_some()
        || [("s16", 16, true), ("u16", 16, false), ("s32", 32, true)]
            .into_iter()
            .any(|(ty, bits, signed)| {
                scalar(&cs(ty), &context, Some(&cs("mips")), &[]) != Some((bits, signed))
            })
    {
        return vec![];
    }
    let macros = re_m(r"^[ \t]*#[ \t]*(?:define|undef)[ \t]+([A-Za-z_]\w*)").find_all(&context);
    let macro_named = |name: &[char]| macros.iter().any(|hit| group(&context, hit, 1) == name);
    let identifier = re(&format!(r"\b({IDENT})\b"));
    let calls = re(&format!(r"\b{IDENT}[ \t]*\(|\)[ \t]*\("));
    let cast = re(r"\((?:s16|u16|s32|u32)\)");
    let local: String = fresh(source, &context, &cs("nextScreenVertex"))
        .into_iter()
        .collect();
    let mut proposals = Vec::new();
    let mut projected = Vec::new();
    let mut staged_blue = Vec::new();

    for cursor in texture_cursors(source, clean, &header, part.opening, part.end) {
        staged_blue.extend(stage_blue_before_capture(source, &part, &context, &cursor, macro_named));
        for split_shifts in [false, true] {
            staged_blue.extend(schedule_captured_blue(source, &part, &context, &cursor, split_shifts, macro_named));
        }
        staged_blue.extend(split_blue_around_screen_capture(source, &part, &context, &cursor, macro_named));
        staged_blue.extend(capture_screen_between_overlay_colors(source, &part, &context, &cursor, macro_named));
        staged_blue.extend(schedule_depth_negation(source, &part, &context, &cursor, false, macro_named));
        staged_blue.extend(schedule_depth_negation(source, &part, &context, &cursor, true, macro_named));
        projected.extend(projected_pairs(source, &part, &context, &cursor, &local, macro_named));
        let tex = format!(r"[ \t]*{cursor}->[st] = (?:\(s16\) )?{IDENT};\r?\n");
        let color = format!(
            concat!(
                r"[ \t]*\{{[ \t]*\r?\n[ \t]*s32 {id} = [A-Za-z0-9_.() <>+&-]+;\r?\n",
                r"[ \t]*{cursor}->(?:rg|ba) = \(s16\) [A-Za-z0-9_.() <>+&-]+;\r?\n[ \t]*\}}[ \t]*\r?\n",
            ),
            cursor = cursor,
            id = IDENT
        );
        let pattern = re_m(&format!(
            concat!(
                r"^([ \t]*)\*\(s16 \*\){cursor} = \(u16\) \(u16\) ({id})->x;\r?\n",
                r"[ \t]*{cursor}->y = \(s16\) -\(s16\) \(u16\) (\2)->y;\r?\n",
                r"[ \t]*({id}) = -\(s32\) \(u16\) (\2)->z;\r?\n",
                r"((?:{tex}){{2}})((?:{color}){{2}})",
                r"[ \t]*{cursor}->z = \(s16\) \(\4\);\r?\n",
                r"[ \t]*{cursor}\+\+;\r?\n",
            ),
            cursor = cursor,
            id = IDENT,
            tex = tex,
            color = color,
        ));
        let mut vertices = Vec::new();
        for hit in finditer(&pattern, clean, part.opening + 1, part.end) {
            let (start, end) = span(&hit, 0);
            let input: String = group(clean, &hit, 2).iter().collect();
            let Some(input_type) = ordinary_screen_pointer_type(&part, &context, &input, &cursor)
            else {
                continue;
            };
            let tex_text: String = group(clean, &hit, 6).iter().collect();
            let colors = group(clean, &hit, 7);
            let color_text: String = colors.iter().collect();
            let casts: Vec<_> = cast
                .find_all(colors)
                .iter()
                .map(|hit| {
                    let (lo, hi) = span(hit, 0);
                    (lo, hi, vec![' '; hi - lo])
                })
                .collect();
            // Between the capture and its uses the only writes are to the
            // typed output payload and its distinct cursor.
            if source[start..end] != clean[start..end]
                || !tex_text.contains("->s")
                || !tex_text.contains("->t")
                || color_text.matches(&format!("{cursor}->rg")).count() != 1
                || color_text.matches(&format!("{cursor}->ba")).count() != 1
                || color_text.matches("->").count() != 2
                || color_text.contains("++")
                || color_text.contains("--")
                || calls.search(&edit(colors, &casts), 0).is_some()
                || identifier
                    .find_all(&clean[start..end])
                    .iter()
                    .any(|name| macro_named(group(&clean[start..end], name, 1)))
                || !local_depth(&part, start, group(clean, &hit, 4))
            {
                continue;
            }
            vertices.push(Vertex {
                start,
                end,
                input,
                input_type,
                uses: [span(&hit, 2), span(&hit, 3), span(&hit, 5)],
                after_texture: span(&hit, 6).1,
                indent: group(clean, &hit, 1).iter().collect(),
                newline: if clean[end - 2] == '\r' { "\r\n" } else { "\n" },
            });
        }
        for pair in vertices.windows(2) {
            let [current, next] = pair else { continue };
            if current.end != next.start || current.input == next.input {
                continue;
            }
            let indent = &current.indent;
            let newline = current.newline;
            let ty = &next.input_type;
            let input = &next.input;
            let mut edits: Vec<Edit> = vec![
                (
                    current.start,
                    current.start,
                    cs(&format!(
                        "{indent}{{{newline}{indent}{ty} *{local};{newline}"
                    )),
                ),
                (
                    current.after_texture,
                    current.after_texture,
                    cs(&format!("{indent}{local} = {input};{newline}")),
                ),
                (next.end, next.end, cs(&format!("{indent}}}{newline}"))),
            ];
            edits.extend(next.uses.iter().map(|&(lo, hi)| (lo, hi, cs(&local))));
            proposals.push((cs(FAMILY), edit(source, &edits)));
            if proposals.len() == 12 {
                proposals.extend(staged_blue);
                return proposals;
            }
        }
    }
    proposals.extend(projected.into_iter().take(12 - proposals.len()));
    proposals.extend(staged_blue);
    proposals
}

// The pointer belongs to the following projected vertex. Its first read
// can move across the previous vertex's typed stores and cursor update.
fn capture_screen_between_overlay_colors(
    source: &[char],
    part: &View,
    context: &[char],
    cursor: &str,
    macro_named: impl Fn(&[char]) -> bool,
) -> Vec<(Vec<char>, Vec<char>)> {
    let expression = r"[A-Za-z0-9_.() <>+&-]+";
    let pair = re_m(&format!(
        concat!(
            r"^([ \t]*)\*\(s16 \*\){cursor} = \(u16\) \(u16\) ({id})->x;\r?\n",
            r"[ \t]*{cursor}->y = \(s16\) -\(s16\) \(u16\) \2->y;\r?\n",
            r"[ \t]*({id}) = \(s16\) -\(s16\) \(u16\) \2->z;\r?\n",
            r"[ \t]*{cursor}->t = {id};\r?\n",
            r"[ \t]*{cursor}->s = ({id})\({id}\);\r?\n",
            r"([ \t]*{cursor}->rg = \(s16\) {expr};\r?\n)",
            r"([ \t]*{cursor}->ba = \(s16\) {expr};\r?\n)",
            r"[ \t]*{cursor}->z = \3;\r?\n[ \t]*{cursor}\+\+;\r?\n",
            r"[ \t]*\*\(s16 \*\){cursor} = \(u16\) \(u16\) ({id})->x;\r?\n",
            r"[ \t]*{cursor}->y = \(s16\) -\(s16\) \(u16\) (\7)->y;\r?\n",
            r"[ \t]*\3 = \(s16\) -\(s16\) \(u16\) (\7)->z;\r?\n",
            r"[ \t]*{cursor}->s = \4\({id}\);\r?\n",
            r"[ \t]*\*\(s16 \*\)\(\(u8 \*\){cursor} \+ 10\) = {id};\r?\n",
            r"[ \t]*{cursor}->z = \3;\r?\n",
            r"[ \t]*{cursor}->rg = \(s16\) {expr};\r?\n",
            r"[ \t]*\{{\r?\n[ \t]*s32 ({id}) = \(s32\) \(\(u32\) {id} << 0x10\);\r?\n",
            r"[ \t]*\10 >>= 8;\r?\n",
            r"[ \t]*{cursor}->ba = \(s16\) {expr};\r?\n[ \t]*\}}\r?\n",
            r"[ \t]*{cursor}\+\+;\r?\n",
        ),
        cursor = cursor,
        id = IDENT,
        expr = expression,
    ));
    let clean = &part.clean;
    let sites = finditer(&pair, clean, part.opening + 1, part.end);
    if sites.is_empty() || scalar(&cs("u32"), context, Some(&cs("mips")), &[]) != Some((32, false))
    {
        return vec![];
    }
    let text = |chars: &[char]| chars.iter().collect::<String>();
    let local = text(&fresh(source, context, &cs("stagedThirdScreen")));
    let words = re(IDENT);
    let call = re(&format!(r"\b{IDENT}[ \t]*\(|\)[ \t]*\("));
    let cast = re(r"\((?:s16|u16|s32|u32)\)");
    sites
        .iter()
        .filter_map(|hit| {
            let (a, b) = span(hit, 0);
            let helper = text(group(clean, hit, 4));
            let normalizer = re_m(&format!(
                concat!(
                    r"^[ \t]*static[ \t]+__inline__[ \t]+s16[ \t]+{helper}\(s32 ({id})\) \{{\r?\n",
                    r"[ \t]*return \(s16\)\(u16\)\1;\r?\n[ \t]*\}}",
                ),
                helper = helper,
                id = IDENT,
            ));
            let normalizers = finditer(&normalizer, context, 0, context.len());
            let [definition] = normalizers.as_slice() else {
                return None;
            };
            let next = group(clean, hit, 7);
            let input = text(next);
            let current = text(group(clean, hit, 2));
            let ty = ordinary_screen_pointer_type(part, context, &input, cursor)?;
            let (after_rg, before_ba) = (span(hit, 5).1, span(hit, 6).0);
            let (ba_start, ba_end) = span(hit, 6);
            let ba = &clean[ba_start..ba_end];
            if source[a..b] != clean[a..b]
                || !matches!(
                    super::pattern_repairs::rstrip(&clean[..a]).last(),
                    Some('{' | ';')
                )
                || after_rg != before_ba
                || ordinary_screen_pointer_type(part, context, &current, cursor).is_none()
                || input == current
                || address_taken(part.body(), next)
                || address_taken(context, next)
                || [&clean[a..b], group(context, definition, 0)]
                    .iter()
                    .any(|region| {
                        words
                            .find_all(region)
                            .iter()
                            .any(|m| macro_named(group(region, m, 0)))
                    })
                || contains(ba, "++")
                || contains(ba, "--")
                || call
                    .search(&super::csource::sub(&cast, ba, &[]), 0)
                    .is_some()
            {
                return None;
            }
            let indent = text(group(clean, hit, 1));
            let newline = if source[b - 2] == '\r' { "\r\n" } else { "\n" };
            let mut edits = vec![
                (
                    a,
                    a,
                    cs(&format!(
                        "{indent}{{{newline}{indent}{ty} *{local};{newline}"
                    )),
                ),
                (
                    after_rg,
                    after_rg,
                    cs(&format!("{indent}{local} = {input};{newline}")),
                ),
                (b, b, cs(&format!("{indent}}}{newline}"))),
            ];
            edits.extend([7, 8, 9].map(|slot| {
                let (start, stop) = span(hit, slot);
                (start, stop, cs(&local))
            }));
            Some((cs(SCREEN_BETWEEN_COLORS), edit(source, &edits)))
        })
        .take(8)
        .collect()
}

// A projected payload can write colors inline and read depth after the
// texture fields. Only cross stores to the typed cursor and a verified
// scalar normalizer, never an opaque call.
fn projected_pairs(
    source: &[char],
    part: &View,
    context: &[char],
    cursor: &str,
    local: &str,
    macro_named: impl Fn(&[char]) -> bool,
) -> Vec<(Vec<char>, Vec<char>)> {
    let clean = &part.clean;
    let expression = r"[A-Za-z0-9_.() <>+&-]+";
    let pair = re_m(&format!(
        concat!(
            r"^([ \t]*)\*\(s16 \*\){cursor} = \(u16\) \(u16\) ({id})->x;\r?\n",
            r"[ \t]*{cursor}->y = \(s16\) -\(s16\) \(u16\) \2->y;\r?\n",
            r"[ \t]*({id}) = \(s16\) -\(s16\) \(u16\) \2->z;\r?\n",
            r"[ \t]*do \{{\r?\n[ \t]*{cursor}->s = \(s16\)[ \t]*{id};\r?\n[ \t]*\}} while \(0\);\r?\n",
            r"([ \t]*{cursor}->t = {id};\r?\n)",
            r"([ \t]*{cursor}->rg = \(s16\) {expr};\r?\n[ \t]*{cursor}->ba = \(s16\) {expr};\r?\n)",
            r"[ \t]*do \{{\r?\n[ \t]*{cursor}->z = \3;\r?\n[ \t]*\}} while \(0\);\r?\n",
            r"[ \t]*{cursor}\+\+;\r?\n",
            r"[ \t]*\*\(s16 \*\){cursor} = \(u16\) \(u16\) ({id})->x;\r?\n",
            r"[ \t]*{cursor}->y = \(s16\) -\(s16\) \(u16\) (\6)->y;\r?\n",
            r"[ \t]*do \{{\r?\n[ \t]*{cursor}->s = ({id})\({id}\);\r?\n[ \t]*\}} while \(0\);\r?\n",
            r"[ \t]*{cursor}->t = {id};\r?\n",
            r"[ \t]*\3 = \(s16\) -\(s16\) \(u16\) (\6)->z;\r?\n",
            r"[ \t]*{id} = {expr};\r?\n",
            r"[ \t]*{cursor}->rg = \(s16\) {expr};\r?\n[ \t]*{cursor}->z = \3;\r?\n",
            r"[ \t]*{cursor}->ba = \(s16\) {expr};\r?\n[ \t]*{cursor}\+\+;\r?\n",
        ),
        cursor = cursor,
        id = IDENT,
        expr = expression,
    ));
    let open = r"(?:[ \t]*do \{\r?\n){0,2}";
    let close = r"(?:[ \t]*\} while \(0\);\r?\n){0,2}";
    let early_depth = re_m(&format!(
        concat!(
            r"^([ \t]*)\*\(s16 \*\){cursor} = \(u16\) \(u16\) ({id})->x;\r?\n",
            r"[ \t]*{cursor}->y = \(s16\) -\(s16\) \(u16\) \2->y;\r?\n",
            r"[ \t]*({id}) = \(s16\) -\(s16\) \(u16\) \2->z;\r?\n",
            r"{open}[ \t]*{cursor}->s = \(s16\)[ \t]*{id};\r?\n{close}",
            r"{open}[ \t]*{cursor}->t = {id};\r?\n{close}",
            r"{open}()([ \t]*{cursor}->rg = \(s16\) {expr};\r?\n{close}",
            r"[ \t]*{cursor}->ba = \(s16\) {expr};\r?\n)",
            r"[ \t]*{cursor}->z = \3;\r?\n[ \t]*{cursor}\+\+;\r?\n",
            r"[ \t]*\*\(s16 \*\){cursor} = \(u16\) \(u16\) ({id})->x;\r?\n",
            r"[ \t]*{cursor}->y = \(s16\) -\(s16\) \(u16\) (\6)->y;\r?\n",
            r"[ \t]*\3 = \(s16\) -\(s16\) \(u16\) (\6)->z;\r?\n",
            r"[ \t]*{cursor}->t = {id};\r?\n[ \t]*{cursor}->s = ({id})\({id}\);\r?\n",
            r"[ \t]*{cursor}->z = \3;\r?\n[ \t]*{id} = {expr};\r?\n",
            r"[ \t]*{cursor}->rg = \(s16\) {expr};\r?\n",
            r"[ \t]*{cursor}->ba = \(s16\) {expr};\r?\n[ \t]*{cursor}\+\+;\r?\n",
        ),
        cursor = cursor,
        id = IDENT,
        expr = expression,
        open = open,
        close = close,
    ));
    let wrapper = re_m(r"^[ \t]*(do \{|\} while \(0\);)\r?\n");
    let identifier = re(IDENT);
    let calls = re(&format!(r"\b{IDENT}[ \t]*\(|\)[ \t]*\("));
    let mut variants = Vec::new();
    let sites = [(&pair, 8, 9), (&early_depth, 9, 8)].into_iter().flat_map(
        |(pattern, helper, depth)| {
            finditer(pattern, clean, part.opening + 1, part.end)
                .into_iter().map(move |hit| (hit, helper, depth))
        },
    );
    for (hit, helper_field, depth_field) in sites {
        let (start, end) = span(&hit, 0);
        let input = group(clean, &hit, 6);
        let input_name: String = input.iter().collect();
        let Some(ty) = ordinary_screen_pointer_type(part, context, &input_name, cursor) else {
            continue;
        };
        let current: String = group(clean, &hit, 2).iter().collect();
        let helper: String = group(clean, &hit, helper_field).iter().collect();
        let Some((helper_start, helper_end)) = halfword_normalizer_span(context, &helper) else { continue };
        let colors = super::csource::sub(&wrapper, group(clean, &hit, 5), &[]);
        // A capture in the first color store's wrapper still executes
        // exactly once. Reject a pair with a partially matched wrapper.
        let region = &clean[start..end];
        let balanced = wrapper.find_all(region).iter().try_fold(0_usize, |depth, hit| {
            if group(region, hit, 1).starts_with(&['d']) {
                Some(depth + 1)
            } else {
                depth.checked_sub(1)
            }
        }) == Some(0);
        if !balanced || source[start..end] != clean[start..end]
            || ordinary_screen_pointer_type(part, context, &current, cursor).is_none()
            || current == input_name
            || scalar(&cs("u32"), context, Some(&cs("mips")), &[]) != Some((32, false))
            || [&clean[start..end], &context[helper_start..helper_end]]
                .iter()
                .any(|slice| identifier.find_all(slice).iter().any(|m| macro_named(group(slice, m, 0))))
            || contains(&colors, "++")
            || contains(&colors, "--")
            || calls.search(&super::csource::sub(&re(r"\((?:s16|u16|s32|u32)\)"), &colors, &[]), 0).is_some()
        {
            continue;
        }
        let indent: String = group(clean, &hit, 1).iter().collect();
        let newline = if clean[end - 2] == '\r' { "\r\n" } else { "\n" };
        let capture = span(&hit, 4).1;
        let mut edits = vec![
            (start, start, cs(&format!("{indent}{{{newline}{indent}{ty} *{local};{newline}"))),
            (capture, capture, cs(&format!("{indent}{local} = {input_name};{newline}"))),
            (end, end, cs(&format!("{indent}}}{newline}"))),
        ];
        edits.extend([6, 7, depth_field].map(|field| {
            let (lo, hi) = span(&hit, field);
            (lo, hi, cs(local))
        }));
        variants.push((cs(FAMILY), edit(source, &edits)));
    }
    variants
}

pub(super) fn halfword_normalizer_span(context: &[char], helper: &str) -> Option<(usize, usize)> {
    let normalizer = re_m(&format!(
        concat!(
            r"^[ \t]*static[ \t]+__inline__[ \t]+s16[ \t]+{}\(s32 ({id})\) \{{\r?\n",
            r"[ \t]*\1 = \(s32\)\(\(u32\)\1 << 16\);\r?\n",
            r"[ \t]*\1 >>= 16;\r?\n[ \t]*return \1;\r?\n[ \t]*\}}"
        ),
        helper,
        id = IDENT,
    ));
    let helpers = finditer(&normalizer, context, 0, context.len());
    let [definition] = helpers.as_slice() else { return None };
    Some(span(definition, 0))
}

pub fn dispatch(method: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    let [source, function, header] = args else {
        return None;
    };
    if method != "capture_next_vertex_input.variants" {
        return None;
    }
    Some(list(
        &variants(&text(source), &text(function), &text(header)),
        |(family, candidate)| tuple(&[s(family), s(candidate)]),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEADER: &str = r#"
typedef short s16;
typedef unsigned short u16;
typedef int s32;
typedef struct { s16 x, y, z; u16 flag; s16 s, t, rg, ba; } Output;
typedef struct { s16 pad, x, y, z; s32 clip; } Screen;
extern Output *out;
extern Screen *a;
extern Screen *b;
"#;

    const BETWEEN_COLORS: &str = concat!(
        "void f(void) {\ns16 depth;\nu16 shade;\ns16 coord;\nu16 color;\nu8 alpha;\n",
        "s16 s;\ns16 t;\n*(s16 *)out = (u16) (u16) a->x;\n",
        "out->y = (s16) -(s16) (u16) a->y;\n",
        "depth = (s16) -(s16) (u16) a->z;\n",
        "out->t = t;\nout->s = narrow(s);\n",
        "out->rg = (s16) (shade + color);\nout->ba = (s16) ((shade << 8) + alpha);\n",
        "out->z = depth;\nout++;\n*(s16 *)out = (u16) (u16) b->x;\n",
        "out->y = (s16) -(s16) (u16) b->y;\ndepth = (s16) -(s16) (u16) b->z;\n",
        "out->s = narrow(s);\n*(s16 *)((u8 *)out + 10) = t;\nout->z = depth;\n",
        "out->rg = (s16) (shade + color);\n",
        "{\ns32 high = (s32) ((u32) color << 0x10);\nhigh >>= 8;\n",
        "out->ba = (s16) (high + alpha);\n}\nout++;\n}\n",
    );

    fn captures_between_colors(body: &str, header: &str) -> Vec<String> {
        variants(&cs(body), &cs("f"), &cs(header))
            .into_iter()
            .filter(|(family, _)| family == &cs(SCREEN_BETWEEN_COLORS))
            .map(|(_, code)| code.into_iter().collect())
            .collect()
    }

    #[test]
    fn places_one_next_screen_read_between_the_overlay_colors() {
        let header = format!(
            "{HEADER}typedef unsigned char u8;\ntypedef unsigned int u32;\n\
             static __inline__ s16 narrow(s32 value) {{\nreturn (s16)(u16)value;\n}}\n"
        );
        let children = captures_between_colors(BETWEEN_COLORS, &header);
        assert_eq!(children.len(), 1);
        let result = &children[0];
        assert!(result.contains("out->rg = (s16) (shade + color);\nstagedThirdScreen = b;\nout->ba ="));
        assert!(result.contains("stagedThirdScreen->x"));
        assert!(result.contains("stagedThirdScreen->y"));
        assert!(result.contains("stagedThirdScreen->z"));
        assert!(!result.contains("b->"));
        assert!(captures_between_colors(&BETWEEN_COLORS.replace("shade << 8", "vary(shade)"),
            &header).is_empty());
        assert!(captures_between_colors(BETWEEN_COLORS,
            &header.replace("extern Screen *b;", "extern Screen *volatile b;")).is_empty());
        assert!(captures_between_colors(BETWEEN_COLORS,
            &header.replace("return (s16)(u16)value;", "return convert(value);")).is_empty());
        assert!(captures_between_colors(&BETWEEN_COLORS.replace("s16 depth;", "s16 depth;\nescape(&b);"),
            &header).is_empty());
    }

    const SPLIT_SCREEN: &str = concat!(
        "void f(void) {\ns16 depth;\nu16 blue;\ns16 red;\nu16 green;\nu8 alpha;\ns16 s, t;\n",
        "{\nScreen *next;\n",
        "*(s16 *)out = (u16) (u16) a->x;\n",
        "out->y = (s16) -(s16) (u16) a->y;\n",
        "depth = (s16) -(s16) (u16) a->z;\n",
        "out->s = (s16)s;\nout->t = t;\nnext = b;\n",
        "out->rg = (s16) (green + ((s32) (red << 0x10) >> 8));\n",
        "out->ba = (s16) (((s32) (blue << 0x10) >> 8) + alpha);\n",
        "out->z = depth;\nout++;\n*(s16 *)out = (u16) (u16) next->x;\n}\n}\n",
    );

    fn split_screen_proposals(body: &str, header: &str) -> Vec<String> {
        variants(&cs(body), &cs("f"), &cs(header))
            .into_iter()
            .filter(|(family, _)| family == &cs(BLUE_AROUND_NEXT))
            .map(|(_, code)| code.into_iter().collect())
            .collect()
    }

    #[test]
    fn keeps_the_next_screen_read_between_blue_shifts() {
        let header = format!("{HEADER}typedef unsigned int u32;\n");
        let children = split_screen_proposals(SPLIT_SCREEN, &header);
        assert_eq!(children.len(), 1);
        assert!(children[0].contains(concat!(
            "out->rg = (s16) (green + ((s32) (red << 0x10) >> 8));\n",
            "{\ns32 packedNativeBlue;\npackedNativeBlue = (s32) ((u32) blue << 0x10);\n",
            "next = b;\nout->ba = (s16) ((packedNativeBlue >> 8) + alpha);\n}\n"
        )));
    }

    #[test]
    fn excludes_nonordinary_screen_capture_and_escaped_color() {
        let header = format!("{HEADER}typedef unsigned int u32;\n");
        let volatile = header.replace("extern Screen *b;", "extern Screen *volatile b;");
        assert!(split_screen_proposals(SPLIT_SCREEN, &volatile).is_empty());
        for body in [
            SPLIT_SCREEN.replace("u16 blue;", "u16 blue;\nkeep(&blue);"),
            SPLIT_SCREEN.replace("next = b;", "next = b;\nunknown();"),
            SPLIT_SCREEN.replace("u16 blue;", "volatile u16 blue;"),
            SPLIT_SCREEN.replace("Screen *next;", "Screen *next;\nescape(&next);"),
            SPLIT_SCREEN.replace("u16 blue;", "u16 blue;\nescape(&b);"),
        ] {
            assert!(split_screen_proposals(&body, &header).is_empty());
        }
    }

    const VERTEX: &str = r#"*(s16 *)out = (u16) (u16) INPUT->x;
out->y = (s16) -(s16) (u16) INPUT->y;
depth = -(s32) (u16) INPUT->z;
out->t = (s16) t;
out->s = (s16) s;
{
s32 high = blue << 8;
out->ba = (s16) (high + alpha);
}
{
s32 high = red << 8;
out->rg = (s16) (high + green);
}
out->z = (s16) (depth);
out++;
"#;

    const START: &str = "void f(void) {\ns32 depth;\ns32 blue, alpha, red, green;\ns16 s, t;\n";

    fn fixture() -> String {
        format!(
            "{START}{}{}}}\n",
            VERTEX.replace("INPUT", "a"),
            VERTEX.replace("INPUT", "b")
        )
    }

    #[test]
    fn stages_only_blue_arithmetic_before_the_screen_capture() {
        let source = concat!(
            "void f(void) {\ns32 depth;\ns16 blue;\ns16 s, t, red, green, alpha;\n",
            "{\nScreen *nextScreenVertex;\n",
            "*(s16 *)out = (u16) (u16) a->x;\n",
            "out->y = (s16) -(s16) (u16) a->y;\n",
            "depth = -(s32) (u16) a->z;\n",
            "out->s = (s16) s;\nout->t = (s16) t;\n",
            "nextScreenVertex = b;\n",
            "{\ns32 packed = ((s32) (red << 0x10) >> 8);\nout->rg = (s16) (packed + green);\n}\n",
            "{\ns32 packed = ((s32) (blue << 0x10) >> 8);\nout->ba = (s16) (packed + alpha);\n}\n",
            "out->z = (s16) (depth);\nout++;\n",
            "*(s16 *)out = (u16) (u16) nextScreenVertex->x;\n}\n}\n",
        );
        let expected = source.replace("Screen *nextScreenVertex;\n", "Screen *nextScreenVertex;\ns32 capturedNativeBlue;\n")
            .replace("nextScreenVertex = b;", "capturedNativeBlue = ((s32) (blue << 0x10) >> 8);\nnextScreenVertex = b;")
            .replace("{\ns32 packed = ((s32) (blue << 0x10) >> 8);\nout->ba = (s16) (packed + alpha);\n}\n",
                     "out->ba = (s16) (capturedNativeBlue + alpha);\n");
        let stage = |source: &str, header: &str| {
            variants(&cs(source), &cs("f"), &cs(header)).into_iter()
                .filter(|(family, _)| *family == cs(STAGE_BLUE)).collect::<Vec<_>>()
        };
        assert_eq!(stage(source, HEADER), [(cs(STAGE_BLUE), cs(&expected))]);
        for invalid in [
            source.replace("s16 blue;", "volatile s16 blue;"),
            source.replace("Screen *nextScreenVertex;", "Screen *nextScreenVertex;\nobserve(&blue);"),
            source.replace("nextScreenVertex = b;", "nextScreenVertex = b;\nblue = 1;"),
        ] {
            assert!(stage(&invalid, HEADER).is_empty(), "{invalid}");
        }
        let macro_header = format!("{HEADER}\n#define currentBlue blue\n");
        assert!(stage(source, &macro_header).is_empty());
    }

    #[test]
    fn defers_packing_a_private_blue_capture() {
        let source = r#"void f(void) {
s32 depth;
u16 blue;
s16 red, green, alpha;
{
Screen *next;
s32 captured;
depth = -(s32) (u16) a->z;
captured = ((s32) (blue << 0x10) >> 8);
next = b;
{
s32 high = ((s32) (red << 0x10) >> 8);
out->rg = (s16) (high + green);
}
out->ba = (s16) (captured + alpha);
out->z = (s16) (depth);
out++;
}
}
"#;
        let header = format!("{HEADER}typedef unsigned int u32;\n");
        let expected = source
            .replace("captured = ((s32) (blue << 0x10) >> 8);", "captured = (u16) blue;")
            .replace("captured + alpha", "((s32) ((u32) captured << 0x10) >> 8) + alpha");
        let select = |s: &str, h: &str| {
            variants(&cs(s), &cs("f"), &cs(h)).into_iter()
                .filter(|(family, _)| *family == cs(RAW_BLUE))
                .collect::<Vec<_>>()
        };
        assert_eq!(select(source, &header), [(cs(RAW_BLUE), cs(&expected))]);
        let split = |input: &str, context: &str| {
            variants(&cs(input), &cs("f"), &cs(context)).into_iter()
                .filter(|(family, _)| *family == cs(SPLIT_BLUE_SHIFTS))
                .collect::<Vec<_>>()
        };
        let partial_pack = expected
            .replace("captured = (u16) blue;", "captured = (s32) ((u32) blue << 0x10);")
            .replace("((s32) ((u32) captured << 0x10) >> 8) + alpha", "(captured >> 8) + alpha");
        assert_eq!(split(&expected, &header), [(cs(SPLIT_BLUE_SHIFTS), cs(&partial_pack))]);
        for invalid in [
            expected.replace("u16 blue;", "volatile u16 blue;"),
            expected.replace("out++;", "observe(captured);\nout++;"),
            expected.replace("out++;", "observe(&(captured));\nout++;"),
            expected.replace("next = b;", "next = b;\ncaptured = 0;"),
        ] {
            assert!(split(&invalid, &header).is_empty(), "{invalid}");
        }

        for invalid in [
            source.replace("u16 blue;", "volatile u16 blue;"),
            source.replace("out++;", "observe(captured);\nout++;"),
            source.replace("out++;", "observe(&captured);\nout++;"),
        ] {
            assert!(select(&invalid, &header).is_empty(), "{invalid}");
        }
        let macros = format!("{header}#define OBSERVE(x) observe(&(x))\n");
        assert!(select(&source.replace("out++;", "OBSERVE(blue);\nout++;"), &macros).is_empty());
    }

    #[test]
    fn defers_native_depth_negation_until_its_only_use() {
        let source = r#"void f(int mode) {
s16 depth;
switch (mode) {
case 0:
{
*(s16 *)out = (u16) (u16) a->x;
out->y = (s16) -(s16) (u16) a->y;
depth = (s16) -(s32) (u16) a->z;
*(s16 *)((u8 *)out + 8) = (s16) s;
out->t = (s16) t;
{
s32 high = ((s32) (red << 0x10) >> 8);
out->rg = (s16) (high + green);
}
{
s32 high = ((s32) (blue << 0x10) >> 8);
out->ba = (s16) (high + alpha);
}
out->z = (s16) (depth);
out++;
}
break;
case 1:
{
depth = b->z;
out->z = depth;
}
break;
}
}
"#;
        let header = format!("{HEADER}typedef unsigned char u8;\n");
        let expected = source
            .replace("depth = (s16) -(s32) (u16) a->z;", "depth = (s16) (u16) a->z;")
            .replace("out->z = (s16) (depth);", "out->z = (s16) -(s32) (u16) depth;");
        let select = |s: &str| {
            variants(&cs(s), &cs("f"), &cs(&header)).into_iter()
                .filter(|(family, _)| *family == cs(RAW_DEPTH))
                .collect::<Vec<_>>()
        };
        assert_eq!(select(source), [(cs(RAW_DEPTH), cs(&expected))]);
        let restore = |s: &str| {
            variants(&cs(s), &cs("f"), &cs(&header)).into_iter()
                .filter(|(family, _)| *family == cs(EARLY_DEPTH))
                .collect::<Vec<_>>()
        };
        let raw_texture = expected.replace("out->t = (s16) t;", "out->t = t;");
        let restored = source.replace("out->t = (s16) t;", "out->t = t;");
        assert_eq!(restore(&raw_texture), [(cs(EARLY_DEPTH), cs(&restored))]);
        assert!(restore(&raw_texture.replace("out++;", "out++;\nobserve(depth);")).is_empty());
        assert!(restore(&raw_texture.replace("out++;", "out++;\nobserve(&depth);")).is_empty());
        for invalid in [
            source.replace("s16 depth;", "volatile s16 depth;"),
            source.replace("out++;", "out++;\nobserve(depth);"),
            source.replace("out++;", "out++;\nobserve(&depth);"),
            source.replace("depth = b->z;\n", ""),
            source.replace("out->z = (s16) (depth);", "entry:\nout->z = (s16) (depth);")
                .replace("depth = b->z;", "goto entry;"),
        ] {
            assert!(select(&invalid).is_empty(), "{invalid}");
        }
    }

    #[test]
    fn captures_next_inputs_after_texture_without_moving_cursor_publications() {
        let first = VERTEX.replace("INPUT", "a").replace(
            "out->s = (s16) s;\n",
            "out->s = (s16) s;\nnextScreenVertex = b;\n",
        );
        let second = VERTEX.replace("INPUT", "nextScreenVertex");
        let expected = format!("{START}{{\nScreen *nextScreenVertex;\n{first}{second}}}\n}}\n");
        assert_eq!(
            variants(&cs(&fixture()), &cs("f"), &cs(HEADER)),
            [(cs(FAMILY), cs(&expected))]
        );
    }

    #[test]
    fn admits_independent_depth_locals_with_the_same_spelling() {
        let first = VERTEX.replace("INPUT", "a");
        let second = VERTEX.replace("INPUT", "b");
        let declarations = START.replace("s32 depth;\n", "");
        let source = format!(
            "{declarations}{{\ns32 depth;\n{first}{second}}}\n{{\ns32 depth;\n{first}{second}}}\n}}\n"
        );
        assert_eq!(variants(&cs(&source), &cs("f"), &cs(HEADER)).len(), 2);
    }

    #[test]
    fn excludes_calls_gaps_and_volatile_inputs() {
        let source = fixture();
        for invalid in [
            source.replace("high + alpha", "high + sample()"),
            source.replace("out++;\n", "out++;\nobserve(out);\n"),
            source.replace("b->y", "a->y"),
            source.replace("s32 depth;", "volatile s32 depth;"),
        ] {
            assert!(variants(&cs(&invalid), &cs("f"), &cs(HEADER)).is_empty());
        }
        let volatile = HEADER.replace("extern Screen *b;", "extern volatile Screen *b;");
        assert!(variants(&cs(&source), &cs("f"), &cs(&volatile)).is_empty());
    }

    #[test]
    fn captures_next_input_with_inline_color_and_late_depth() {
        let normalize = concat!(
            "static __inline__ s16 narrow(s32 value) {\n",
            "value = (s32)((u32)value << 16);\nvalue >>= 16;\nreturn value;\n}\n",
        );
        let fixture = format!(
            "{normalize}void f(void) {{\ns16 depth;\ns32 alpha, red, green, blue;\ns16 s, t;\n{}{}{}",
            concat!(
                "*(s16 *)out = (u16) (u16) a->x;\nout->y = (s16) -(s16) (u16) a->y;\n",
                "depth = (s16) -(s16) (u16) a->z;\n",
                "do {\nout->s = (s16)s;\n} while (0);\nout->t = t;\n",
                "out->rg = (s16) (red + green);\nout->ba = (s16) (blue + alpha);\n",
                "do {\nout->z = depth;\n} while (0);\nout++;\n",
            ),
            concat!(
                "*(s16 *)out = (u16) (u16) b->x;\nout->y = (s16) -(s16) (u16) b->y;\n",
                "do {\nout->s = narrow(s);\n} while (0);\nout->t = t;\n",
                "depth = (s16) -(s16) (u16) b->z;\n",
                "alpha = alpha & 0xFF;\nout->rg = (s16) (red + green);\n",
                "out->z = depth;\nout->ba = (s16) (blue + alpha);\nout++;\n",
            ),
            "}\n",
        );
        let header = format!("{HEADER}typedef unsigned u32;\n");
        let expected = fixture
            .replacen("*(s16 *)out", "{\nScreen *nextScreenVertex;\n*(s16 *)out", 1)
            .replacen("out->t = t;\n", "out->t = t;\nnextScreenVertex = b;\n", 1)
            .replace(" b->", " nextScreenVertex->")
            .replace("out++;\n}\n", "out++;\n}\n}\n");
        let variants_for = |s: &str, h: &str| variants(&cs(s), &cs("f"), &cs(h));
        assert_eq!(variants_for(&fixture, &header), [(cs(FAMILY), cs(&expected))]);

        let early = fixture
            .replace(
                "do {\nout->s = (s16)s;\n} while (0);\nout->t = t;\n",
                "do {\ndo {\nout->s = (s16)s;\n} while (0);\n} while (0);\ndo {\nout->t = t;\n} while (0);\n",
            )
            .replacen(
                "out->rg = (s16) (red + green);\n",
                "do {\nout->rg = (s16) (red + green);\n} while (0);\n",
                1,
            )
            .replace("do {\nout->z = depth;\n} while (0);\n", "out->z = depth;\n")
            .replace(
                "do {\nout->s = narrow(s);\n} while (0);\nout->t = t;\ndepth = (s16) -(s16) (u16) b->z;\n",
                "depth = (s16) -(s16) (u16) b->z;\nout->t = t;\nout->s = narrow(s);\n",
            )
            .replace(
                "alpha = alpha & 0xFF;\nout->rg = (s16) (red + green);\nout->z = depth;\n",
                "out->z = depth;\nalpha = alpha & 0xFF;\nout->rg = (s16) (red + green);\n",
            );
        let expected_early = early
            .replacen("*(s16 *)out", "{\nScreen *nextScreenVertex;\n*(s16 *)out", 1)
            .replacen("do {\nout->rg", "do {\nnextScreenVertex = b;\nout->rg", 1)
            .replace(" b->", " nextScreenVertex->")
            .replace("out++;\n}\n", "out++;\n}\n}\n");
        assert_eq!(variants_for(&early, &header), [(cs(FAMILY), cs(&expected_early))]);
        assert!(variants_for(&early.replace("while (0);", "while (again);"), &header).is_empty());

        for source in [
            fixture.replace("red + green", "observe() + green"),
            fixture.replace("blue + alpha", "blue + alpha++"),
            fixture.replace("return value;", "return observe(value);"),
            fixture.replace("narrow(s)", "unknown(s)"),
            fixture.replace("b->z", "a->z"),
        ] {
            assert!(variants_for(&source, &header).is_empty(), "{source}");
        }
        assert!(variants_for(&fixture, &header.replace("extern Screen *b;", "extern volatile Screen *b;")).is_empty());
    }

}
