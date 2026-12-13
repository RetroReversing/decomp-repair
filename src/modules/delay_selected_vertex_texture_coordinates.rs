//! Adjust the order of texture scales and packed vertex color decoding.
use super::c_scan::enclosing_block;
use super::csource::sub;
use super::integer_abi::scalar;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close, contains, finditer, group, re, re_m, span, Edit};
use super::{cs, RustRepairMeta};
use std::collections::BTreeSet;

type Text = Vec<char>;
const FAMILY: &str = "delay_selected_vertex_texture_coordinates";

#[derive(Clone, Copy)]
enum Shape {
    Quad,
    Triangle,
    OnePair,
    TwoPairs,
}

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 114,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn string(value: &[char]) -> String {
    value.iter().collect()
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    if !contains(source, "M2C_FIELD")
        || (!contains(source, "->texture[3]") && !contains(source, "[2];"))
    {
        return vec![];
    }
    let Some(function) = view(source, name) else {
        return vec![];
    };
    let clean = &function.clean;
    let mut context = header.to_vec();
    context.push('\n');
    context.extend_from_slice(&clean[..function.opening]);
    let arch = cs("mips");
    for (kind, width, signed) in [
        ("s16", 16, true),
        ("u16", 16, false),
        ("s32", 32, true),
        ("u32", 32, false),
    ] {
        if scalar(&cs(kind), &context, Some(&arch), &[]) != Some((width, signed)) {
            return vec![];
        }
    }
    let macro_definition =
        re_m(r"^[ \t]*#[ \t]*define[ \t]+(\w+)\b(?:[^\r\n\\]|\\[^\r\n]|\\\r?\n)*");
    let known_reader =
        cs("#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))");
    let macros = finditer(&macro_definition, &context, 0, context.len());
    let readers: Vec<_> = macros
        .iter()
        .filter(|definition| group(&context, definition, 1) == cs("M2C_FIELD"))
        .collect();
    if readers.len() != 1
        || group(&context, readers[0], 0) != known_reader
        || contains(&context, "##")
    {
        return vec![];
    }
    let macro_names: BTreeSet<String> = macros
        .iter()
        .map(|definition| string(group(&context, definition, 1)))
        .filter(|word| word != "M2C_FIELD")
        .collect();

    // The data format puts the third output vertex's UV at index zero.
    // Capture the second T, third S and fourth S by their source words.
    let quad = re_m(&format!(
        concat!(
            r"^[ \t]*({id}) = \(\(({id}) \*\)({id})\)->texture\[3\];\r?\n",
            r"[ \t]*({id}) = \(\(\2 \*\)\3\)->texture\[2\];\r?\n",
            r"[ \t]*({id}) = \(\(\2 \*\)\3\)->texture\[1\];\r?\n",
            r"[ \t]*{id} = \(\(\1 >> 8\) \* 0x10\);\r?\n",
            r"[ \t]*{id} = \(\(\1 & 0xFF\) \* 0x10\);\r?\n",
            r"[ \t]*{id} = \(\(\4 >> 8\) \* 0x10\);\r?\n",
            r"[ \t]*({id}) = \(\(\2 \*\)\3\)->texture\[0\];\r?\n",
            r"([ \t]*({id}) = \(\(\4 & 0xFF\) \* 0x10\);\r?\n)",
            r"([ \t]*({id}) = \(\(\6 >> 8\) \* 0x10\);\r?\n)",
            r"[ \t]*{id} = \(\(\6 & 0xFF\) \* 0x10\);\r?\n",
            r"([ \t]*({id}) = \(\5 >> 8\) \* 0x10;\r?\n)"
        ),
        id = IDENT
    ));
    // Triangle texture words follow the index words in reverse vertex order.
    // The measured triangle wants first S, third S and second T in that order.
    let triangle = re_m(&format!(
        concat!(
            r"^[ \t]*({id}) = ({id})\[2\];\r?\n",
            r"([ \t]*({id}) = \(\(\1 >> 8\) \* 0x10\);\r?\n)",
            r"[ \t]*{id} = \(\(\1 & 0xFF\) \* 0x10\);\r?\n",
            r"[ \t]*({id}) = \2\[1\];\r?\n",
            r"[ \t]*{id} = \(\(\5 >> 8\) \* 0x10\);\r?\n",
            r"([ \t]*({id}) = \(\(\5 & 0xFF\) \* 0x10\);\r?\n)",
            r"[ \t]*({id}) = \2\[0\];\r?\n",
            r"[ \t]*({id}) = {id};\r?\n",
            r"([ \t]*({id}) = \(\(\8 >> 8\) \* 0x10\);\r?\n)",
            r"[ \t]*{id} = \(\(\8 & 0xFF\) \* 0x10\);\r?\n"
        ),
        id = IDENT
    ));
    // Move both scales from the same texture word to the second color decode.
    let texture_pair = re_m(&format!(
        concat!(
            r"^[ \t]*({id}) = {id}\[([01])\];\r?\n",
            r"([ \t]*({id}) = \(\(\1 >> 8\) \* 0x10\);\r?\n)",
            r"([ \t]*({id}) = \(\(\1 & 0xFF\) \* 0x10\);\r?\n)"
        ),
        id = IDENT,
    ));
    let two_texture_pairs = re_m(&format!(
        concat!(
            r"^[ \t]*({id}) = ({id})\[2\];\r?\n",
            r"([ \t]*({id}) = \(\(\1 >> 8\) \* 0x10\);\r?\n)",
            r"([ \t]*({id}) = \(\(\1 & 0xFF\) \* 0x10\);\r?\n)",
            r"[ \t]*({id}) = \2\[1\];\r?\n",
            r"([ \t]*({id}) = \(\(\7 >> 8\) \* 0x10\);\r?\n)",
            r"([ \t]*({id}) = \(\(\7 & 0xFF\) \* 0x10\);\r?\n)"
        ),
        id = IDENT,
    ));
    let staged_pair = re_m(&format!(
        concat!(
            r"^[ \t]*{id} = \(\(({id}) >> 8\) \* 0x10\);\r?\n",
            r"[ \t]*{id} = \(\(\1 & 0xFF\) \* 0x10\);\r?\n"
        ),
        id = IDENT,
    ));
    let word = re(&format!(r"\b{IDENT}\b"));
    let call = re(&format!(r"\b({IDENT})\s*\("));
    let statement = re_m(&format!(r"^[ \t]*({IDENT}) = ([^;{{}}\r\n]+);\r?\n"));
    let color_load = re_m(&format!(
        r"^[ \t]*({IDENT}) = M2C_FIELD\([^;{{}}\r\n]+, u16 \*, 6\);\r?\n"
    ));
    let cast = re(&format!(
        r"\([ \t]*(?:[su](?:8|16|32)|{IDENT}[ \t]+\*)[ \t]*\)"
    ));
    let indirect_call = re(r"[)\]][ \t]*\(");
    let mut result = Vec::new();
    let mut quad_edits = Vec::new();
    let mut quads = 0;
    let shapes = [
        (Shape::Quad, &quad),
        (Shape::Triangle, &triangle),
        (Shape::OnePair, &texture_pair),
        (Shape::TwoPairs, &two_texture_pairs),
    ];
    let sites = shapes.iter().flat_map(|&(shape, pattern)| {
        finditer(pattern, clean, function.opening + 1, function.end)
            .into_iter()
            .map(move |site| (site, shape))
    });
    for (site, shape) in sites {
        let (protected, moves, remaining_source, colors): (&[usize], &[usize], _, usize) =
            match shape {
                Shape::Quad => (&[4, 5, 6, 8, 10, 12], &[11, 9, 7], Some(5), 4),
                Shape::Triangle => (&[1, 5, 8, 4, 7, 11], &[3, 10, 6], None, 3),
                Shape::OnePair => (&[1, 4, 6], &[3, 5], None, 2),
                Shape::TwoPairs => (&[1, 4, 6, 7, 9, 11], &[3, 5, 8, 10], None, 2),
            };
        let (start, color_start) = span(&site, 0);
        let Some(block) = enclosing_block(clean, start as isize, function.opening as isize)
            .and_then(|location| usize::try_from(location).ok())
        else {
            continue;
        };
        let Some(block_end) = close(clean, block, '{', '}') else {
            continue;
        };

        let third_pair = matches!(shape, Shape::OnePair) && group(clean, &site, 2) == ['0'];
        let colors = if third_pair {
            // The first color's word has already been loaded in this block.
            if finditer(&color_load, clean, block + 1, start).is_empty() {
                continue;
            }
            1
        } else {
            colors
        };
        let names: BTreeSet<_> = protected
            .into_iter()
            .map(|&group_id| string(group(clean, &site, group_id)))
            .collect();
        if names.len() != protected.len() || names.iter().any(|value| macro_names.contains(value)) {
            continue;
        }
        // Single declarators at the function's scope exclude uses involving an
        // addressed or volatile temporary. A write through an alias cannot move
        // any of the selected evaluations across the color loads.
        let local_value = |identifier: &str| {
            let declared = re_m(&format!(r"^[ \t]*[su](?:16|32) {identifier};\r?$"));
            let hits = finditer(&declared, clean, function.opening + 1, start);
            let any_address = re(&format!(r"&[ \t]*(?:\([ \t]*)*{identifier}\b"));
            let shadow = re_m(&format!(
                r"^[ \t]*(?:[A-Za-z_]\w*[ \t]+)+\**{identifier}[ \t]*[=;\[,]"
            ));
            let token = re(&format!(r"\b{identifier}\b"));
            hits.len() == 1
                && macros
                    .iter()
                    .all(|m| token.search(group(&context, m, 0), 0).is_none())
                && finditer(&shadow, clean, function.opening + 1, start).len() == 1
                && enclosing_block(
                    clean,
                    span(&hits[0], 0).0 as isize,
                    function.opening as isize,
                ) == Some(function.opening as isize)
                && any_address.search(function.body(), 0).is_none()
        };
        if names.iter().any(|identifier| !local_value(identifier)) {
            continue;
        }

        let prefix = group(clean, &site, 0);
        if finditer(&word, prefix, 0, prefix.len())
            .iter()
            .any(|token| macro_names.contains(&string(group(prefix, token, 0))))
        {
            continue;
        }
        let remaining_texture = remaining_source.map(|id| string(group(clean, &site, id)));
        let mut at = color_start;
        let mut loads = Vec::new();
        let mut last_color = None;
        for _ in 0..24 {
            let Some(line) = statement
                .search(clean, at)
                .filter(|line| span(line, 0).0 == at)
            else {
                break;
            };
            let lhs = string(group(clean, &line, 1));
            let rhs = group(clean, &line, 2);
            if names.contains(&lhs)
                || macro_names.contains(&lhs)
                || indirect_call.search(&sub(&cast, rhs, &[]), 0).is_some()
                || finditer(&word, rhs, 0, rhs.len()).iter().any(|token| {
                    let token = string(group(rhs, token, 0));
                    names.contains(&token) && remaining_texture.as_ref() != Some(&token)
                        || macro_names.contains(&token)
                })
                || contains(rhs, "++")
                || contains(rhs, "--")
                || contains(rhs, "=")
            {
                break;
            }

            let is_load = color_load
                .search(clean, at)
                .is_some_and(|load| span(&load, 0).0 == at);
            let calls = finditer(&call, rhs, 0, rhs.len());
            if calls
                .iter()
                .any(|callee| group(rhs, callee, 1) != cs("M2C_FIELD"))
                || (!is_load && !calls.is_empty())
            {
                break;
            }
            let end = span(&line, 0).1;
            if is_load {
                loads.push(lhs);
                if loads.len() > colors {
                    break;
                }
            } else if loads.len() == colors {
                let color = loads.last().unwrap();
                if matches!(shape, Shape::OnePair | Shape::TwoPairs) {
                    let red = cs(&format!("(u16) ((u32) ({color} & 0xF800) >> 8)"));
                    if rhs == red {
                        last_color = Some(at);
                        break;
                    }
                } else {
                    let blue = cs(&format!("({color} & 0x1F) * 8"));
                    let wrapped_blue = cs(&format!("(({color} & 0x1F) * 8)"));
                    if rhs == blue || rhs == wrapped_blue {
                        last_color = Some(end);
                        break;
                    }
                }
            }
            at = end;
        }
        let Some(destination) = last_color.filter(|&at| at < block_end) else {
            continue;
        };

        let mut edits = Vec::new();
        let mut moved = Vec::new();
        for &capture in moves {
            let (lo, hi) = span(&site, capture);
            moved.extend_from_slice(&source[lo..hi]);
            edits.push((lo, hi, vec![]));
        }
        if third_pair {
            if let Some(previous) = finditer(&staged_pair, clean, color_start, destination)
                .into_iter()
                .find(|pair| span(pair, 0).1 == destination)
            {
                let insertion = span(&previous, 0).0;
                let mut adjacent = edits.clone();
                adjacent.push((insertion, insertion, moved.clone()));
                result.push((cs(FAMILY), edit(source, &adjacent)));
            }
        }
        edits.push((destination, destination, moved));
        if matches!(shape, Shape::Quad) {
            // The quad coordinates share locals across both measured arms.
            quad_edits.extend(edits);
            quads += 1;
        } else {
            // A triangle arm can improve independently of its sibling.
            result.push((cs(FAMILY), edit(source, &edits)));
            if result.len() >= 12 {
                break;
            }
        }
    }
    if quads >= 2 {
        result.insert(0, (cs(FAMILY), edit(source, &quad_edits)));
    }
    result.extend(late_quad_scales(
        source,
        clean,
        &context,
        function.opening,
        function.end,
        &macro_names,
    ));
    result
}

// Keep the four packed reads where they are and finish their byte scales
// together after the independent color decode.
fn late_quad_scales(
    source: &[char],
    clean: &[char],
    context: &[char],
    start: usize,
    stop: usize,
    macro_names: &BTreeSet<String>,
) -> Vec<(Text, Text)> {
    let read = re_m(&format!(r"^[ \t]*({IDENT}) = ({IDENT})\[2\];\r?\n"));
    let line = re_m(&format!(
        r"^[ \t]*({IDENT})(?:\.{IDENT})? = ([^;{{}}\r\n]+);\r?\n"
    ));
    let palette = re_m(&format!(r"^[ \t]*{IDENT} \+= {IDENT}\[{IDENT}\];\r?\n"));
    let packed = re(&format!(r"^({IDENT})\[(-?[012])\]$"));
    let scale = re(&format!(r"^\(?\(({IDENT}) (>> 8|& 0xFF)\) \* 0x10\)?$"));
    let color = re(r"^M2C_FIELD\([^;{}\r\n]+, u16 \*, 6\)$");
    let cast = re(&format!(
        r"\([ \t]*(?:[su](?:8|16|32)|{IDENT}[ \t]+\*)[ \t]*\)"
    ));
    let call = re(&format!(r"\b({IDENT})\s*\(|[)\]][ \t]*\("));
    let name = re(&format!(r"\b{IDENT}\b"));
    let effects = re(r"\+\+|--|=|\b(?:volatile|_Atomic|asm|__asm__)\b");
    let mut output = Vec::new();
    for first in finditer(&read, clean, start + 1, stop) {
        let (first_at, _) = span(&first, 0);
        let cursor = string(group(clean, &first, 2));
        let Some(block) = enclosing_block(clean, first_at as isize, start as isize)
            .and_then(|value| usize::try_from(value).ok())
        else {
            continue;
        };
        let Some(end) = close(clean, block, '{', '}') else {
            continue;
        };
        let mut at = first_at;
        let mut entries = Vec::new();
        for _ in 0..42 {
            let Some(found) = line.search(clean, at).filter(|m| span(m, 0).0 == at) else {
                break;
            };
            if span(&found, 0).1 >= end {
                break;
            }
            at = span(&found, 0).1;
            entries.push(found);
        }
        if !palette
            .search(clean, at)
            .is_some_and(|m| span(&m, 0).0 == at)
        {
            continue;
        }
        let mut inputs: [Option<String>; 4] = Default::default();
        let mut input_reads = BTreeSet::new();
        let mut pairs: [[Option<(usize, usize)>; 2]; 4] = Default::default();
        let mut destinations = BTreeSet::new();
        let mut changes: Vec<Edit> = Vec::new();
        let mut loads = 0;
        let mut safe = true;
        for entry in &entries {
            let lhs = string(group(clean, entry, 1));
            let rhs = group(clean, entry, 2);
            let expression = sub(&cast, rhs, &[]);
            let pure = effects.search(rhs, 0).is_none();
            let plain = pure && call.search(&expression, 0).is_none();
            let color_read = pure
                && color.search(rhs, 0).is_some()
                && finditer(&call, &expression, 0, expression.len()).len() == 1;
            if !plain && !color_read {
                safe = false;
                break;
            }
            if color_read {
                loads += 1;
            }
            if let Some(found) = packed.search(rhs, 0) {
                if group(rhs, &found, 1) == cs(&cursor) {
                    let index = match string(group(rhs, &found, 2)).as_str() {
                        "2" => 0,
                        "1" => 1,
                        "-1" => 2,
                        "0" => 3,
                        _ => {
                            safe = false;
                            break;
                        }
                    };
                    input_reads.insert(span(entry, 0).0);
                    if inputs[index].replace(lhs.clone()).is_some() {
                        safe = false;
                        break;
                    }
                }
            }
            let Some(byte) = scale.search(rhs, 0) else {
                continue;
            };
            let packed_name = string(group(rhs, &byte, 1));
            let Some(index) = inputs
                .iter()
                .position(|value| value.as_ref() == Some(&packed_name))
            else {
                continue;
            };
            let half = usize::from(group(rhs, &byte, 2) == cs("& 0xFF"));
            let location = span(entry, 0);
            if !destinations.insert(lhs) || pairs[index][half].replace(location).is_some() {
                safe = false;
                break;
            }
            changes.push((location.0, location.1, Vec::new()));
        }
        if !safe || loads != 4 || changes.len() != 8 || inputs.iter().any(Option::is_none) {
            continue;
        }
        let packed_names: BTreeSet<_> = inputs.into_iter().flatten().collect();
        let locals: Vec<_> = packed_names.iter().chain(&destinations).collect();
        if locals.len() != 12
            || locals.iter().any(|ident| {
                let declare = re_m(&format!(r"^[ \t]*[su](?:16|32) {ident};\r?$"));
                let declarations = finditer(&declare, clean, start + 1, first_at);
                declarations.len() != 1
                    || macro_names.contains(*ident)
                    || re_m(&format!(r"^[ \t]*#[ \t]*define[^\r\n]*\b{ident}\b"))
                        .search(context, 0)
                        .is_some()
                    || enclosing_block(clean, span(&declarations[0], 0).0 as isize, start as isize)
                        != Some(start as isize)
                    || super::integer_repair_support::address_taken(
                        &clean[start + 1..stop - 1],
                        &cs(ident),
                    )
            })
        {
            continue;
        }
        if entries.iter().any(|entry| {
            if changes.iter().any(|change| change.0 == span(entry, 0).0) {
                return false;
            }
            let lhs = string(group(clean, entry, 1));
            let rhs = group(clean, entry, 2);
            destinations.contains(&lhs)
                || (packed_names.contains(&lhs) && !input_reads.contains(&span(entry, 0).0))
                || finditer(&name, rhs, 0, rhs.len()).iter().any(|hit| {
                    let token = string(group(rhs, hit, 0));
                    destinations.contains(&token) || macro_names.contains(&token)
                })
        }) {
            continue;
        }
        let moved = pairs
            .into_iter()
            .flatten()
            .flatten()
            .flat_map(|(lo, hi)| source[lo..hi].iter().copied())
            .collect();
        changes.push((at, at, moved));
        let candidate = edit(source, &changes);
        if candidate != source {
            output.push((cs(FAMILY), candidate));
        }
    }
    output
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    if name != "delay_selected_vertex_texture_coordinates.variants" {
        return None;
    }
    let [source, name, header] = args else {
        return None;
    };
    Some(list(
        &variants(&text(source), &text(name), &text(header)),
        |(family, source)| tuple(&[s(family), s(source)]),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEADER: &str = "typedef signed short s16;\ntypedef unsigned short u16;\ntypedef signed int s32;\ntypedef unsigned int u32;";
    const READER: &str =
        "#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))";
    const DECLARATIONS: &str =
        "u16 packed1;\nu16 packed2;\nu16 packed3;\ns16 t1;\ns16 s2;\ns16 s3;";
    const LATE_QUAD: &str = "void f(void) {
u16 word0;
u16 word1;
u16 word2;
u16 word3;
s16 u0;
s16 v0;
s16 u1;
s16 v1;
s16 u2;
s16 v2;
s16 u3;
s16 v3;
u16 red0;
u16 red1;
u16 red2;
u16 red3;
u16 shade0;
u16 shade1;
u16 shade2;
u16 shade3;
s32 selector;
if (visible) {
word0 = cursor[2];
word1 = cursor[1];
u0 = ((word0 >> 8) * 0x10);
v0 = ((word0 & 0xFF) * 0x10);
u1 = ((word1 >> 8) * 0x10);
word2 = cursor[-1];
v2 = ((word2 & 0xFF) * 0x10);
red0 = M2C_FIELD(rows0, u16 *, 6);
shade0 = (red0 & 0xF800) >> 8;
red1 = M2C_FIELD(rows1, u16 *, 6);
shade1 = (red1 & 0xF800) >> 8;
red2 = M2C_FIELD(rows2, u16 *, 6);
word3 = cursor[0];
v3 = (word3 & 0xFF) * 0x10;
u3 = (word3 >> 8) * 0x10;
shade2 = (red2 & 0xF800) >> 8;
red3 = M2C_FIELD(rows3, u16 *, 6);
shade3 = (red3 & 0xF800) >> 8;
u2 = ((word2 >> 8) * 0x10);
v1 = ((word1 & 0xFF) * 0x10);
selector = red3 >> 12;
selector += palette[mode];
emit(u0, v0, u1, v1, u2, v2, u3, v3);
}
}
";

    #[test]
    fn moves_only_paired_scale_arithmetic_past_the_quad_shade_loads() {
        let sample = format!("{READER}\n{LATE_QUAD}");
        let proposals = variants(&cs(&sample), &cs("f"), &cs(HEADER));
        let exact = proposals
            .iter()
            .map(|(_, child)| string(child))
            .find(|child| child.contains("selector = red3 >> 12;\nu0 = "))
            .expect("late quad scales");
        assert!(exact.contains("word2 = cursor[-1];\nred0 = M2C_FIELD"));
        assert!(
            exact.contains("u3 = (word3 >> 8) * 0x10;\nv3 = (word3 & 0xFF) * 0x10;\nselector += ")
        );
        assert!(exact.contains("word3 = cursor[0];\nshade2 = "));
    }

    #[test]
    fn leaves_scales_that_are_observed_or_have_reassigned_inputs() {
        for (before, after) in [
            ("shade0 = (red0 & 0xF800) >> 8;", "shade0 = u0;"),
            ("shade3 = (red3 & 0xF800) >> 8;", "word0 = alternate[2];"),
            ("word2 = cursor[-1];", "observe(&u0);\nword2 = cursor[-1];"),
            ("s16 u1;", "volatile s16 u1;"),
        ] {
            let sample = format!("{READER}\n{}", LATE_QUAD.replace(before, after));
            assert!(!variants(&cs(&sample), &cs("f"), &cs(HEADER))
                .iter()
                .any(|(_, child)| { string(child).contains("selector = red3 >> 12;\nu0 = ") }));
        }
    }

    const ARM: &str = "packed0 = ((Face *)mesh)->texture[3];\n        packed1 = ((Face *)mesh)->texture[2];\n        packed3 = ((Face *)mesh)->texture[1];\n        s0 = ((packed0 >> 8) * 0x10);\n        t0 = ((packed0 & 0xFF) * 0x10);\n        s1 = ((packed1 >> 8) * 0x10);\n        packed2 = ((Face *)mesh)->texture[0];\n        t1 = ((packed1 & 0xFF) * 0x10);\n        s2 = ((packed2 >> 8) * 0x10);\n        t2 = ((packed2 & 0xFF) * 0x10);\n        s3 = (packed3 >> 8) * 0x10;\n        color0 = M2C_FIELD(row0, u16 *, 6);\n        color1 = M2C_FIELD(row1, u16 *, 6);\n        color2 = M2C_FIELD(row2, u16 *, 6);\n        color3 = M2C_FIELD(row3, u16 *, 6);\n        blue = (color3 & 0x1F) * 8;\n        out->s = s3;\n";

    fn proposals(first: &str, second: &str, reader: &str, declarations: &str) -> Vec<(Text, Text)> {
        let source = format!(
            "{reader}\nvoid emit(int mode) {{\n{declarations}\nif (mode) {{\n{first}}}\nelse {{\n{second}}}\n}}"
        );
        variants(&cs(&source), &cs("emit"), &cs(HEADER))
    }

    #[test]
    fn delays_the_same_three_texture_scales_in_both_arms() {
        let children = proposals(ARM, ARM, READER, DECLARATIONS);
        assert_eq!(children.len(), 1);
        let result = string(&children[0].1);
        let result = result.lines().map(str::trim).collect::<Vec<_>>().join("\n");
        assert_eq!(
            result.matches("blue = (color3 & 0x1F) * 8;\ns3 = (packed3 >> 8) * 0x10;\ns2 = ((packed2 >> 8) * 0x10);\nt1 = ((packed1 & 0xFF) * 0x10);").count(),
            2
        );
        assert_eq!(
            result
                .matches("t2 = ((packed2 & 0xFF) * 0x10);\ncolor0")
                .count(),
            2
        );
    }

    #[test]
    fn delays_triangle_scales_independently() {
        let declarations = "u16 packed0;\nu16 packed1;\nu16 packed2;\ns16 s0;\ns16 s2;\ns16 t1;";
        let triangle = concat!(
            "packed0 = texture[2];\n",
            "s0 = ((packed0 >> 8) * 0x10);\n",
            "t0 = ((packed0 & 0xFF) * 0x10);\n",
            "packed1 = texture[1];\n",
            "s1 = ((packed1 >> 8) * 0x10);\n",
            "t1 = ((packed1 & 0xFF) * 0x10);\n",
            "packed2 = texture[0];\n",
            "palette = selector;\n",
            "s2 = ((packed2 >> 8) * 0x10);\n",
            "t2 = ((packed2 & 0xFF) * 0x10);\n",
            "color0 = M2C_FIELD(row0, u16 *, 6);\n",
            "color1 = M2C_FIELD(row1, u16 *, 6);\n",
            "color2 = M2C_FIELD(row2, u16 *, 6);\n",
            "blue = ((color2 & 0x1F) * 8);\n",
            "out->s = s2;\n"
        );
        let children = proposals(triangle, triangle, READER, declarations);
        assert_eq!(children.len(), 2);
        assert_ne!(children[0], children[1]);
        for (_, child) in children {
            let code = string(&child);
            assert_eq!(
                code.matches(concat!(
                    "blue = ((color2 & 0x1F) * 8);\n",
                    "s0 = ((packed0 >> 8) * 0x10);\n",
                    "s2 = ((packed2 >> 8) * 0x10);\n",
                    "t1 = ((packed1 & 0xFF) * 0x10);\n",
                ))
                .count(),
                1
            );
            assert_eq!(code.matches("packed0 = texture[2];\ns0 = ").count(), 1);
        }
        let unsafe_arm = triangle.replace("color1 =", "copy = t1;\ncolor1 =");
        assert!(proposals(&unsafe_arm, &unsafe_arm, READER, declarations).is_empty());
    }

    const TEXTURE_PAIR: &str = concat!(
        "packed1 = uv[1];\n",
        "s1 = ((packed1 >> 8) * 0x10);\n",
        "t1 = ((packed1 & 0xFF) * 0x10);\n",
        "color0 = M2C_FIELD(vertex0, u16 *, 6);\n",
        "color1 = M2C_FIELD(vertex1, u16 *, 6);\n",
        "blue0 = (color0 & 0x1F) * 8;\n",
        "red1 = (u16) ((u32) (color1 & 0xF800) >> 8);\n",
        "out->s = s1;\n",
        "out->t = t1;\n",
    );
    const PAIR_DECLARATIONS: &str = "u16 packed1;\ns16 s1;\ns16 t1;";

    #[test]
    fn delays_both_scales_until_the_second_color_decode() {
        let children = proposals(
            &format!("begin = uv[2];\n{TEXTURE_PAIR}"),
            "",
            READER,
            PAIR_DECLARATIONS,
        );
        assert_eq!(children.len(), 1);
        let result = string(&children[0].1);
        assert!(result.contains(concat!(
            "blue0 = (color0 & 0x1F) * 8;\n",
            "s1 = ((packed1 >> 8) * 0x10);\n",
            "t1 = ((packed1 & 0xFF) * 0x10);\n",
            "red1 = (u16) ((u32) (color1 & 0xF800) >> 8);",
        )));
    }

    #[test]
    fn can_delay_two_complete_pairs_together() {
        let arm = format!(
            "packed0 = uv[2];\ns0 = ((packed0 >> 8) * 0x10);\nt0 = ((packed0 & 0xFF) * 0x10);\n{TEXTURE_PAIR}"
        );
        let locals = format!("u16 packed0;\ns16 s0;\ns16 t0;\n{PAIR_DECLARATIONS}");
        let children = proposals(&arm, "", READER, &locals);
        assert_eq!(children.len(), 2);
        assert!(children
            .iter()
            .any(|(_, child)| string(child).contains(concat!(
                "blue0 = (color0 & 0x1F) * 8;\n",
                "s0 = ((packed0 >> 8) * 0x10);\n",
                "t0 = ((packed0 & 0xFF) * 0x10);\n",
                "s1 = ((packed1 >> 8) * 0x10);\n",
                "t1 = ((packed1 & 0xFF) * 0x10);\n",
                "red1 = (u16) ((u32) (color1 & 0xF800) >> 8);",
            ))));
    }

    #[test]
    fn can_insert_the_third_pair_before_an_already_staged_pair() {
        let arm = "begin = uv[2];\ncolor0 = M2C_FIELD(vertex0, u16 *, 6);\npacked2 = uv[0];\ns2 = ((packed2 >> 8) * 0x10);\nt2 = ((packed2 & 0xFF) * 0x10);\ncolor1 = M2C_FIELD(vertex1, u16 *, 6);\ns1 = ((packed1 >> 8) * 0x10);\nt1 = ((packed1 & 0xFF) * 0x10);\nred1 = (u16) ((u32) (color1 & 0xF800) >> 8);\n";
        let locals = "u16 packed2;\ns16 s2;\ns16 t2;";
        let children = proposals(arm, "", READER, locals);
        assert_eq!(children.len(), 2);
        assert!(children
            .iter()
            .any(|(_, child)| string(child).contains(concat!(
                "color1 = M2C_FIELD(vertex1, u16 *, 6);\n",
                "s2 = ((packed2 >> 8) * 0x10);\n",
                "t2 = ((packed2 & 0xFF) * 0x10);\n",
                "s1 = ((packed1 >> 8) * 0x10);",
            ))));
    }

    #[test]
    fn leaves_the_pair_when_its_original_values_may_be_observed() {
        for replacement in [
            "copy = s1;",
            "packed1 = replacementWord;",
            "other = read();",
            "skip: red0 = 0;",
        ] {
            let arm = TEXTURE_PAIR.replace("blue0 = (color0 & 0x1F) * 8;", replacement);
            assert!(proposals(
                &format!("begin = uv[2];\n{arm}"),
                "",
                READER,
                PAIR_DECLARATIONS,
            )
            .is_empty());
        }
    }

    #[test]
    fn keeps_live_or_exposed_operands_in_place() {
        let intervening = ARM.replace("color1 =", "copy = t1;\ncolor1 =");
        let modified = ARM.replace("color1 =", "packed1 = next;\ncolor1 =");
        let indirect = ARM.replace("color1 =", "result = (*read)();\ncolor1 =");
        let exposed = format!("{DECLARATIONS}\nptr = &(t1);");
        assert!(proposals(ARM, &intervening, READER, DECLARATIONS).is_empty());
        assert!(proposals(ARM, &modified, READER, DECLARATIONS).is_empty());
        assert!(proposals(ARM, &indirect, READER, DECLARATIONS).is_empty());
        assert!(proposals(ARM, ARM, READER, &exposed).is_empty());
        assert!(proposals(
            ARM,
            ARM,
            "#define M2C_FIELD(p,t,o) unsafe_read(p)",
            DECLARATIONS
        )
        .is_empty());
    }
}
