//! Hold each negated depth in the same signed word until its vertex payload
//! has been written in a triangle or quad run. The cursor still advances once per vertex.
use super::integer_abi::scalar;
use super::integer_repair_support::{address_taken, edit, locals_for, macro_argument_mentions, refs, view, Decl, View, IDENT};
use super::loop_storage_shapes::fresh;
use super::pattern_repairs::{contains, finditer, close, group, re, re_m, span, Edit};
use super::reorder_vertex_texture_halfwords::normalizers;
use super::vertex_texture_scalar_stores::texture_cursors;
use super::{cs, RustRepairMeta};
use std::collections::{BTreeMap, BTreeSet};

const FAMILY: &str = "stage_repeated_vertex_depth_stores";
const REUSE_STAGED: &str = "reuse_existing_triangle_depth_carrier";
const DEFER_PROJECTED: &str = "defer_projected_depth_after_color";
const RAW_DEPTH_AFTER_COLORS: &str = "stage_raw_vertex_depth_after_packed_colors";
const NEGATED_DEPTH_AFTER_COLORS: &str = "stage_negated_vertex_depth_after_packed_colors";
const CAPTURE_DEPTH_BEFORE_BLUE: &str = "capture_vertex_depth_before_packed_blue";
const PACK_BLUE_BEFORE_DEPTH: &str = "pack_vertex_blue_before_depth_store";
const TEMP: &str = "nativeVertexZ";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY, REUSE_STAGED, DEFER_PROJECTED, RAW_DEPTH_AFTER_COLORS, PACK_BLUE_BEFORE_DEPTH, NEGATED_DEPTH_AFTER_COLORS, CAPTURE_DEPTH_BEFORE_BLUE],
    needs: &["source", "name", "header"],
    order: 125,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

struct Vertex {
    start: usize,
    end: usize,
    indent: String,
    newline: &'static str,
    edits: Vec<Edit>,
}

fn text(value: &[char]) -> String {
    value.iter().collect()
}

fn screen_pointer_type(context: &[char], input: &str, output: &str) -> Option<String> {
    let pointer = |name| {
        re_m(&format!(
            r"^[ \t]*extern[ \t]+({IDENT})[ \t]*\*[ \t]*{name}[ \t]*;"
        ))
        .find_all(context)
    };
    let in_types = pointer(input);
    let out_types = pointer(output);
    let ([input_type], [output_type]) = (in_types.as_slice(), out_types.as_slice()) else {
        return None;
    };
    let input_type = group(context, input_type, 1);
    if input_type == group(context, output_type, 1) {
        return None;
    }
    let ty = text(input_type);
    re(&format!(
        r"\btypedef\s+struct\s*\{{[^{{}}]*\bs16\s+(?:{IDENT}\s*,\s*)?x\s*,\s*y\s*,\s*z\s*;[^{{}}]*\}}\s*{}\s*;",
        ty
    ))
    .search(context, 0)
    .map(|_| ty)
}

fn ordinary_screen_pointer(part: &View, context: &[char], input: &str, cursor: &str) -> bool {
    ordinary_screen_pointer_type(part, context, input, cursor).is_some()
}

pub(super) fn ordinary_screen_pointer_type(
    part: &View,
    context: &[char],
    input: &str,
    cursor: &str,
) -> Option<String> {
    let ty = screen_pointer_type(context, input, cursor)?;
    (re_m(&format!(
        r"^[ \t]*[^;{{}}\r\n]*\bvolatile\b[^;{{}}\r\n]*\b{input}\b"
    ))
    .search(context, 0)
    .is_none()
        && re_m(&format!(
            r"^[ \t]*(?:{IDENT}[ \t]+)+\**\s*{input}[ \t]*[=;\[,]"
        ))
        .search(part.body(), 0)
        .is_none())
    .then_some(ty)
}

struct DepthPair {
    region: (usize, usize),
    capture: (usize, usize),
    store: (usize, usize),
    input: String,
}

fn depth_pairs(
    part: &View, cursor: &str, name: &str, start: usize, end: usize,
    allow_color_captures: bool,
) -> Vec<DepthPair> {
    let payload = format!(
        concat!(
            r"[ \t]*(?:do \{{|\}} while \(0\);|{cursor}->(?:[st]|rg|ba) = [^;{{}}\r\n]+;",
            r"|\{{\r?\n[ \t]*s32 {id} = [A-Za-z0-9_.() <>+&-]+;\r?\n",
            r"[ \t]*{cursor}->(?:rg|ba) = \(s16\) [A-Za-z0-9_.() <>+&-]+;\r?\n[ \t]*\}}",
            r"|\*\(s16 \*\)\(\(u8 \*\){cursor} \+ 8\) = {id};)\r?\n",
        ),
        cursor = cursor,
        id = IDENT,
    );
    // Some vertices compute packed color scalars after publishing depth.
    let color_captures = if allow_color_captures {
        format!(r"|[ \t]*{IDENT} = [A-Za-z0-9_.() <>+&-]+;\r?\n")
    } else {
        String::new()
    };
    let pair = re_m(&format!(
        concat!(
            r"^[ \t]*{cursor}->y = \(s16\) -\(s16\) \(u16\) ({id})->y;\r?\n",
            r"(?:{payload}){{0,16}}",
            r"[ \t]*({name}) = (?:\(s16\) -\(s16\)|-\(s32\)) \(u16\) \1->z;\r?\n",
            r"(?:{payload}{color_captures}){{0,16}}",
            r"[ \t]*{cursor}->z = (?:({name})|\(s16\) ({name})|\(s16\) \(({name})\));\r?\n",
            r"(?:{payload}{color_captures}){{0,16}}[ \t]*{cursor}\+\+;\r?\n",
        ),
        name = name,
        cursor = cursor,
        id = IDENT,
        payload = payload,
        color_captures = color_captures,
    ));
    let sites = finditer(&pair, &part.clean, start, end);
    let wrappers = re_m(r"^[ \t]*(do \{|\} while \(0\);)\r?$");
    for hit in &sites {
        let (start, end) = span(hit, 0);
        let region = &part.clean[start..end];
        let mut blocks = 0usize;
        for wrapper in wrappers.find_all(region) {
            if group(region, &wrapper, 1).starts_with(&['d']) {
                blocks += 1;
            } else if blocks > 0 {
                blocks -= 1;
            } else {
                return vec![];
            }
        }
        if blocks != 0 {
            return vec![];
        }
    }
    sites.iter().map(|hit| {
        let read = (3..=5).find(|group| hit[group * 2].is_some()).unwrap();
        DepthPair {
            region: span(hit, 0),
            capture: span(hit, 2),
            store: span(hit, read),
            input: text(group(&part.clean, hit, 1)),
        }
    }).collect()
}

// Reuse is safe when every existing read follows its own capture, within
// a straight-line vertex payload, and the local cannot escape.
fn confined_depth_pairs(part: &View, cursor: &str, decl: &Decl, allow_color_captures: bool,
) -> Vec<(usize, usize)> {
    let name = text(decl.name(part));
    if !contains(part.body(), &format!("{name} = (s16) -(s16) (u16)"))
        && !contains(part.body(), &format!("{name} = -(s32) (u16)"))
    {
        return vec![];
    }
    let sites = depth_pairs(part, cursor, &name, part.opening + 1, part.end, allow_color_captures);
    let references = refs(part, decl);
    if sites.is_empty()
        || references.len() != sites.len() * 2
        || !references.chunks_exact(2).zip(&sites).all(|(pair_refs, pair)| {
            pair_refs == [pair.capture, pair.store]
        })
    {
        return vec![];
    }
    sites.iter().map(|pair| pair.region).collect()
}

// The block has three complete capture/store pairs. Reassigning the
// first two to a nonescaping halfword only moves their final truncation.
fn reuse_staged_triangle(
    part: &View,
    context: &[char],
    cursor: &str,
    declarations: &[&Decl],
    macro_named: &impl Fn(&[char]) -> bool,
) -> Vec<Vec<Edit>> {
    let clean = &part.clean;
    let name = re(&format!(r"\b{TEMP}\b"));
    let tokens = re(IDENT);
    let has_macro = |region: &[char]| {
        tokens.find_all(region).iter().any(|hit| macro_named(group(region, hit, 0)))
    };
    let carriers: Vec<_> = declarations.iter().copied().filter(|decl| {
        if decl.type_(part) != cs("s16") {
            return false;
        }
        let word = re(&format!(r"\b{}\b", text(decl.name(part))));
        // A macro outside these vertices could otherwise introduce a use
        // that the lexical reference check cannot see.
        if word.search(context, 0).is_some() {
            return false;
        }
        let pairs = confined_depth_pairs(part, cursor, decl, true);
        !pairs.is_empty()
            && word.find_all(part.body()).len() == 1 + 2 * pairs.len()
            && pairs.iter().all(|&(lo, hi)| !has_macro(&clean[lo..hi]))
    }).collect();
    if carriers.is_empty() {
        return vec![];
    }
    let declaration = re_m(&format!(r"^[ \t]*\{{\r?\n[ \t]*s32 {TEMP};\r?\n"));
    let mut proposals = Vec::new();
    for hit in finditer(&declaration, clean, part.opening + 1, part.end) {
        let (start, first_x) = span(&hit, 0);
        let block = clean[start..first_x].iter().position(|c| *c == '{').unwrap() + start;
        let Some(end) = close(clean, block, '{', '}') else { continue; };
        let pairs = depth_pairs(part, cursor, TEMP, first_x, end - 1, false);
        let [first, second, third] = pairs.as_slice() else { continue; };
        let mut next_x = first_x;
        let contiguous = pairs.iter().all(|pair| {
            let (y, after) = pair.region;
            let x = format!("*(s16 *){cursor} = (u16) (u16) {}->x;", pair.input);
            let adjacent = next_x <= y
                && text(&clean[next_x..y]).trim() == x
                && ordinary_screen_pointer(part, context, &pair.input, cursor);
            next_x = after;
            adjacent
        });
        if !contiguous
            || !clean[third.region.1..end - 1].iter().all(|c| c.is_whitespace())
            || name.find_all(&clean[first_x..end]).len() != 6
            || part.source[start..end] != clean[start..end]
            || has_macro(&clean[start..end])
        {
            continue;
        }
        for decl in &carriers {
            if decl.end >= start {
                continue;
            }
            let carrier = decl.name(part);
            proposals.push([first, second].into_iter().flat_map(|pair| {
                [pair.capture, pair.store].map(|(lo, hi)| (lo, hi, carrier.to_vec()))
            }).collect());
            if proposals.len() == 8 {
                return proposals;
            }
        }
    }
    proposals
}

fn reused_carrier_edits(first: &Vertex, last: &Vertex, carrier: &str) -> Vec<Edit> {
    let (indent, newline) = (&first.indent, first.newline);
    let mut edits = vec![
        (
            first.start,
            first.start,
            cs(&format!("{indent}{{{newline}")),
        ),
        (last.end, last.end, cs(&format!("{indent}}}{newline}"))),
    ];
    edits.extend(apply_carrier(first, carrier));
    edits
}

fn apply_carrier<'a>(vertex: &'a Vertex, carrier: &'a str) -> impl Iterator<Item = Edit> + 'a {
    vertex.edits.iter().map(|(start, end, replacement)| {
        (*start, *end, cs(&text(replacement).replace(TEMP, carrier)))
    })
}

// The next vertex already uses the carrier. Stage its direct predecessor
// using the same local, without widening the scope of either live value.
fn extend_partial_run(
    part: &View,
    context: &[char],
    cursor: &str,
    reusable: &[(&Decl, Vec<(usize, usize)>)],
    macro_named: &impl Fn(&[char]) -> bool,
) -> Vec<Vec<Edit>> {
    if reusable.is_empty() {
        return vec![];
    }
    let pattern = re_m(&format!(
        concat!(
            r"^([ \t]*)\*\(s16 \*\){cursor} = \(u16\) \(u16\) ({id})->x;\r?\n",
            r"[ \t]*{cursor}->y = \(s16\) -\(s16\) \(u16\) \2->y;\r?\n",
            r"([ \t]*{cursor}->z = \(s16\) -\(s16\) \(u16\) \2->z;\r?\n)",
            r"[ \t]*\*\(s16 \*\)\(\(u8 \*\){cursor} \+ 8\) = {id};\r?\n",
            r"[ \t]*{cursor}->t = (?:\(s16\) )?{id};\r?\n",
            r"[ \t]*{cursor}->rg = \(s16\) [A-Za-z0-9_.() <>+&-]+;\r?\n",
            r"[ \t]*{cursor}->ba = \(s16\) [A-Za-z0-9_.() <>+&-]+;\r?\n",
            r"([ \t]*{cursor}\+\+;\r?\n)",
            r"[ \t]*\*\(s16 \*\){cursor} = \(u16\) \(u16\) {id}->x;\r?\n",
        ),
        cursor = cursor,
        id = IDENT,
    ));
    let identifier = re(&format!(r"\b({IDENT})\b"));
    let impure = re(&format!(r"\+\+|--|\b{IDENT}[ \t]*\(|\)[ \t]*\("));
    let cast = re(r"\((?:s16|u16|s32|u32|u8 \*|s16 \*)\)");
    let clean = &part.clean;
    let mut proposals = Vec::new();
    for hit in finditer(&pattern, clean, part.opening + 1, part.end) {
        let (start, next_y) = span(&hit, 0);
        let input = text(group(clean, &hit, 2));
        let (old_store, old_store_end) = span(&hit, 3);
        let (advance, vertex_end) = span(&hit, 4);
        let vertex = &clean[start..vertex_end];
        let payload = &clean[old_store_end..advance];
        let casts: Vec<_> = cast
            .find_all(payload)
            .iter()
            .map(|hit| {
                let (lo, hi) = span(hit, 0);
                (lo, hi, vec![' '; hi - lo])
            })
            .collect();
        if part.source[start..vertex_end] != *vertex
            || !ordinary_screen_pointer(part, context, &input, cursor)
            || impure.search(&edit(payload, &casts), 0).is_some()
            || identifier
                .find_all(vertex)
                .iter()
                .any(|hit| macro_named(group(vertex, hit, 1)))
        {
            continue;
        }
        let indent = text(group(clean, &hit, 1));
        let newline = if clean[vertex_end - 2] == '\r' {
            "\r\n"
        } else {
            "\n"
        };
        for (decl, pairs) in reusable {
            if decl.end >= start
                || !pairs.iter().any(|&(lo, _)| lo == next_y)
                || pairs.iter().any(|&(lo, hi)| lo < vertex_end && hi > start)
            {
                continue;
            }
            let carrier = text(decl.name(part));
            proposals.push(vec![
                (
                    old_store,
                    old_store_end,
                    cs(&format!(
                        "{indent}{carrier} = -(s32) (u16) {input}->z;{newline}"
                    )),
                ),
                (
                    advance,
                    advance,
                    cs(&format!("{indent}{cursor}->z = (s16) {carrier};{newline}")),
                ),
            ]);
        }
    }
    proposals
}

pub(super) fn independent_payload_scalar(part: &View, value: &[char], at: usize) -> bool {
    let value = text(value);
    // Identify the ordinary scalar binding at this write. A sibling block may
    // reuse the name, but qualified and ambiguous declarators are excluded.
    let plain = re_m(&format!(r"^[ \t]*(?:u8|s16|u16|s32|u32)[ \t]+({value})[ \t]*;"));
    let typed_use = re(&format!(
        r"\b{IDENT}(?:[ \t]+|\s*\*+\s*)({value})\b[ \t]*[,;=)\[]"
    ));
    let list_decl = re_m(&format!(
        r"^[ \t]*(?:{IDENT}[ \t]+)+{IDENT}(?:[ \t]*,[ \t]*{IDENT})*[ \t]*,[ \t]*{value}\b"
    ));
    let body = part.body();
    let plain = plain.find_all(body);
    if plain.is_empty()
        || typed_use.find_all(body).iter().map(|m| span(m, 1)).collect::<Vec<_>>()
            != plain.iter().map(|m| span(m, 1)).collect::<Vec<_>>()
        || list_decl.search(body, 0).is_some()
        || re(&format!(r"(?&)\s*(?:\(\s*)*{value}\b"))
            .search(body, 0)
            .is_some()
    {
        return false;
    }
    plain
        .iter()
        .filter(|decl| {
            let start = part.opening + 1 + span(decl, 0).0;
            start < at && super::c_scan::enclosing_block(
                &part.clean, start as isize, part.opening as isize,
            )
            .and_then(|block| close(&part.clean, block as usize, '{', '}'))
            .is_some_and(|end| at < end)
        })
        .count()
        == 1
}

// A normalized texture coordinate and direct color stores can separate the
// depth capture from its output store even outside an already staged run.
fn projected_depth_edits(
    part: &View,
    source: &[char],
    context: &[char],
    cursor: &str,
    reusable: &[(&Decl, Vec<(usize, usize)>)],
    macros: &BTreeSet<Vec<char>>,
) -> Vec<Vec<Edit>> {
    if reusable.is_empty() {
        return vec![];
    }
    let helpers = normalizers(context, macros);
    if helpers.is_empty() {
        return vec![];
    }
    let vertex = re_m(&format!(
        concat!(
            r"^[ \t]*\*\(s16 \*\){cursor} = \(u16\) \(u16\) ({id})->x;\r?\n",
            r"[ \t]*{cursor}->y = \(s16\) -\(s16\) \(u16\) \1->y;\r?\n",
            r"(([ \t]*){cursor}->z = (\(s16\) -\(s16\) \(u16\) \1->z);(\r?\n))",
            r"[ \t]*{cursor}->s = ({id})\(({id})\);\r?\n",
            r"[ \t]*{cursor}->t = ({id});\r?\n",
            r"[ \t]*{cursor}->rg = \(s16\) \(({id}) \+ \(\(s32\) \(({id}) << 0x10\) >> 8\)\);\r?\n",
            r"[ \t]*{cursor}->ba = \(s16\) \(({id}) \+ \(\(s32\) \(({id}) << 0x10\) >> 8\)\);\r?\n",
            r"([ \t]*{cursor}\+\+;)"
        ),
        cursor = cursor,
        id = IDENT,
    ));
    let clean = &part.clean;
    let tokens = re(IDENT);
    let has_macro = |region: &[char]| {
        tokens
            .find_all(region)
            .iter()
            .any(|hit| macros.contains(group(region, hit, 0)))
    };
    // Count all spellings here. The general reference index ignores labels,
    // so a value immediately before a ternary colon can escape that index.
    let carriers: Vec<_> = reusable
        .iter()
        .filter(|(decl, pairs)| {
            decl.type_(part) == cs("s16")
                && re(&format!(r"\b{}\b", text(decl.name(part))))
                    .find_all(part.body())
                    .len()
                    == 1 + 2 * pairs.len()
                && pairs.iter().all(|&(lo, hi)| !has_macro(&clean[lo..hi]))
        })
        .collect();
    let mut moves = Vec::new();
    for hit in finditer(&vertex, clean, part.opening + 1, part.end) {
        let (start, end) = span(&hit, 0);
        let input = text(group(clean, &hit, 1));
        let helper = group(clean, &hit, 6);
        if source[start..end] != clean[start..end]
            || has_macro(&clean[start..end])
            || !ordinary_screen_pointer(part, context, &input, cursor)
            || !helpers.contains(helper)
            || re(&format!(r"\b{}\b(?!\s*\()", text(helper)))
                .search(part.body(), 0)
                .is_some()
            || !(7..=12).all(|i| independent_payload_scalar(part, group(clean, &hit, i), start))
        {
            continue;
        }
        let depth = text(group(clean, &hit, 4));
        let indent = text(group(clean, &hit, 3));
        let newline = text(group(clean, &hit, 5));
        let (store, after_store) = span(&hit, 2);
        let (advance, _) = span(&hit, 13);
        for (decl, pairs) in &carriers {
            if decl.end >= start || !pairs.iter().all(|&(lo, hi)| hi <= start || lo >= end) {
                continue;
            }
            let carrier = text(decl.name(part));
            moves.push(vec![
                (store, after_store, cs(&format!("{indent}{carrier} = {depth};{newline}"))),
                (advance, advance, cs(&format!("{indent}{cursor}->z = {carrier};{newline}"))),
            ]);
            if moves.len() == 8 {
                return moves;
            }
        }
    }
    moves
}

// Every old read has a local capture and no entry point between them.
fn depth_carrier_stores(
    part: &View,
    context: &[char],
    cursor: &str,
    decl: &Decl,
    macros: &BTreeSet<Vec<char>>,
) -> Vec<usize> {
    let name = text(decl.name(part));
    let body = part.body();
    if re(r"\b(?:asm|__asm|__asm__)\b|\bgoto\s*\*").search(body, 0).is_some() {
        return vec![];
    }
    let mentions = re(&format!(r"\b{name}\b"));
    if mentions.search(context, 0).is_some() {
        return vec![];
    }
    let captures = re_m(&format!(
        r"^[ 	]*{cursor}->y = [^;{{}}\r\n]+;\r?\n[ \t]*({name}) = (?:\(s16\) -\(s16\)|-\(s32\)|\(s16\)) \(u16\) {IDENT}->z;"
    ));
    let stores = re_m(&format!(
        r"^[ \t]*{cursor}->z = (?:(?:\(s16\) )?\(?({name})\)?|({name}) = \(s16\) -({name}));\r?\n"
    ));
    let captures = captures.find_all(body);
    let stores = stores.find_all(body);
    if captures.len() != stores.len() {
        return vec![];
    }
    let entry = re(r"\b(?:[A-Za-z_]\w*|case\s+[^:\r\n]+)[ \t]*:");
    let tokens = re(IDENT);
    let mut expected = vec![decl.start - part.opening - 1..decl.end - part.opening - 1];
    let mut ends = Vec::new();
    let mut previous = 0;
    for (capture, store) in captures.iter().zip(&stores) {
        let (write, _) = span(capture, 1);
        let (read, end) = span(store, 0);
        if write < previous || write >= read {
            return vec![];
        }
        let interval = &body[write..end];
        if entry.search(interval, 0).is_some()
            || tokens.find_all(interval).iter().any(|token| macros.contains(group(interval, token, 0)))
        {
            return vec![];
        }
        // A read can lie in a nested block, provided the capture's block
        // stays open from its assignment through that read.
        let mut braces = 0;
        for c in &body[write..read] {
            match c {
                '{' => braces += 1,
                '}' => braces -= 1,
                _ => {}
            }
            if braces < 0 {
                return vec![];
            }
        }
        let (lo, hi) = span(capture, 1);
        expected.push(lo..hi);
        for group in 1..=3 {
            if store[group * 2].is_some() {
                let (lo, hi) = span(store, group);
                expected.push(lo..hi);
            }
        }
        ends.push(part.opening + 1 + end);
        previous = end;
    }
    let actual = mentions.find_all(body);
    if actual.len() != expected.len() || actual.iter().zip(&expected).any(|(hit, bound)| {
        let (lo, hi) = span(hit, 0);
        lo < bound.start || hi > bound.end
    }) {
        return vec![];
    }
    ends
}

fn defer_projected_depth_edits(
    part: &View,
    source: &[char],
    context: &[char],
    cursor: &str,
    declarations: &[&Decl],
    macros: &BTreeSet<Vec<char>>,
) -> Vec<Vec<Edit>> {
    let helpers = normalizers(context, macros);
    if helpers.is_empty() {
        return vec![];
    }
    let vertex = re_m(&format!(
        concat!(
            r"^[ \t]*{cursor}\+\+;\r?\n",
            r"[ \t]*\*\(s16 \*\){cursor} = \(u16\) \(u16\) ({id})->x;\r?\n",
            r"[ \t]*{cursor}->y = \(s16\) -\(s16\) \(u16\) \1->y;\r?\n",
            r"(([ \t]*){cursor}->z = (\(s16\) -\(s16\) \(u16\) \1->z);(\r?\n))",
            r"[ \t]*{cursor}->t = ({id});\r?\n",
            r"[ \t]*{cursor}->s = ({id})\(({id})\);\r?\n",
            r"[ \t]*{cursor}->rg = \(s16\) \(({id}) \+ \(\(s32\) \(({id}) << 0x10\) >> 8\)\);\r?\n",
            r"[ \t]*{cursor}->ba = \(s16\) \(({id}) \+ \(\(s32\) \(\(\(u16\)({id})\) << 0x10\) >> 8\)\);\r?\n",
            r"([ \t]*{cursor}\+\+;)"
        ),
        cursor = cursor,
        id = IDENT,
    ));
    let clean = &part.clean;
    let tokens = re(IDENT);
    let candidates = finditer(&vertex, clean, part.opening + 1, part.end);
    let mut moves = Vec::new();
    for decl in declarations.iter().filter(|decl| decl.type_(part) == cs("s16")) {
        let stores = depth_carrier_stores(part, context, cursor, decl, macros);
        for hit in &candidates {
            let (start, end) = span(hit, 0);
            let helper = group(clean, hit, 7);
            if !stores.contains(&start)
                || source[start..end] != clean[start..end]
                || tokens.find_all(&clean[start..end]).iter()
                    .any(|token| macros.contains(group(&clean[start..end], token, 0)))
                || !ordinary_screen_pointer(part, context, &text(group(clean, hit, 1)), cursor)
                || !helpers.contains(helper)
                || re(&format!(r"\b{}\b(?!\s*\()", text(helper))).search(part.body(), 0).is_some()
                || ![6, 8, 9, 10, 11, 12].into_iter()
                    .all(|i| independent_payload_scalar(part, group(clean, hit, i), start))
            {
                continue;
            }
            let carrier = text(decl.name(part));
            let depth = text(group(clean, hit, 4));
            let indent = text(group(clean, hit, 3));
            let newline = text(group(clean, hit, 5));
            let (store, after_store) = span(hit, 2);
            let (advance, _) = span(hit, 13);
            moves.push(vec![
                (store, after_store, cs(&format!("{indent}{carrier} = {depth};{newline}"))),
                (advance, advance, cs(&format!("{indent}{cursor}->z = {carrier};{newline}"))),
            ]);
        }
    }
    moves
}

pub(super) fn private_byte_field(part: &View, record: &[char], field: &[char], before: usize) -> bool {
    let (record_text, field) = (text(record), text(field));
    let record_decl = re_m(&format!(
        r"^[ \t]*struct\s*\{{\s*u8\s+{field};\s*\}}\s+({record_text});"
    ));
    let declarations = record_decl.find_all(part.body());
    let [decl] = declarations.as_slice() else { return false };
    let offset = part.opening + 1;
    let declaration = span(decl, 1).0;
    if offset + declaration >= before
        || super::c_scan::enclosing_block(&part.clean, (offset + declaration) as isize, part.opening as isize)
            != Some(part.opening as isize)
        || address_taken(part.body(), record)
    {
        return false;
    }
    // A single byte field may be used like a scalar. An unknown use could
    // introduce shadowing or let another object observe it.
    let access = re(&format!(r"\b({record_text})\.{field}\b"));
    let mut allowed: BTreeSet<_> = access.find_all(part.body()).iter()
        .map(|hit| span(hit, 1).0).collect();
    allowed.insert(declaration);
    let record_token = re(&format!(r"\b{record_text}\b"));
    record_token.find_all(part.body()).iter().all(|hit| allowed.contains(&span(hit, 0).0))
}

fn pack_blue_before_wrapped_depth(
    part: &View,
    source: &[char],
    context: &[char],
    cursor: &str,
    macros: &BTreeSet<Vec<char>>,
) -> Vec<(&'static str, Vec<Edit>)> {
    let clean = &part.clean;
    let vertex = re_m(&format!(
        concat!(
            r"^([ \t]*)\*\(s16 \*\){cursor} = \(u16\) \(u16\) ({id})->x;\r?\n",
            r"[ \t]*{cursor}->y = \(s16\) -\(s16\) \(u16\) \2->y;(\r?\n)",
            r"([ \t]*do \{{\r?\n",
            r"[ \t]*{cursor}->z = \(s16\) -\(s16\) \(u16\) \2->z;\r?\n",
            r"[ \t]*\}} while \(0\);\r?\n)",
            r"[ \t]*\*\(s16 \*\)\(\(u8 \*\){cursor} \+ 8\) = ({id});\r?\n",
            r"[ \t]*\*\(s16 \*\)\(\(u8 \*\){cursor} \+ 10\) = ({id});\r?\n",
            r"[ \t]*\{{\r?\n[ \t]*s32 ({id}) = \(\(s32\) \((?:\(u32\))?({id}) << 0x10\) >> 8\);\r?\n",
            r"[ \t]*{cursor}->rg = \(s16\) \(({id}) \+ \7\);\r?\n[ \t]*\}}\r?\n",
            r"([ \t]*\{{\r?\n[ \t]*s32 ({id}) = (\(\(s32\) \(({id}) << 0x10\) >> 8\));\r?\n",
            r"[ \t]*{cursor}->ba = \(s16\) \(\(({id}) & 0xFF\) \+ \11\);\r?\n[ \t]*\}}\r?\n)",
            r"[ \t]*{cursor}\+\+;"
        ),
        id = IDENT,
        cursor = cursor,
    ));
    let tokens = re(IDENT);
    let mut output = Vec::new();
    for hit in finditer(&vertex, clean, part.opening + 1, part.end) {
        let (start, end) = span(&hit, 0);
        let input = text(group(clean, &hit, 2));
        let region = &clean[start..end];
        let payload = [5, 6, 8, 9, 13, 14].map(|i| group(clean, &hit, i));
        if !matches!(clean[..start].iter().rfind(|c| !c.is_whitespace()), Some(';' | '{' | '}' | ':'))
            || region != &source[start..end]
            || !ordinary_screen_pointer(part, context, &input, cursor)
            || tokens.find_all(region).iter().any(|token| macros.contains(group(region, token, 0)))
            || payload.iter().any(|scalar| !independent_payload_scalar(part, scalar, start))
        {
            continue;
        }
        let names = payload.into_iter().map(text).collect::<Vec<_>>().join("|");
        if macro_argument_mentions(context, part.body(), &re(&format!(r"\b(?:{names})\b"))) {
            continue;
        }
        let indent = text(group(clean, &hit, 1));
        let newline = text(group(clean, &hit, 3));
        let blue_name = text(&fresh(source, context, &cs("packedBlue")));
        let expression = text(group(clean, &hit, 12));
        let alpha = text(group(clean, &hit, 14));
        let depth = span(&hit, 4).0;
        let (ba, after_ba) = span(&hit, 10);
        // Move just the scalar calculation. Leave the wrapped depth store and
        // both texture writes in their original order.
        output.push((PACK_BLUE_BEFORE_DEPTH, vec![
            (start, start, cs(&format!("{indent}{{{newline}{indent}s32 {blue_name};{newline}"))),
            (depth, depth, cs(&format!("{indent}{blue_name} = {expression};{newline}"))),
            (ba, after_ba, cs(&format!(
                "{indent}{cursor}->ba = (s16) (({alpha} & 0xFF) + {blue_name});{newline}{indent}}}{newline}"
            ))),
        ]));
        if output.len() == 8 { break; }
    }
    output
}

fn capture_depth_before_packed_blue(
    part: &View,
    source: &[char],
    context: &[char],
    cursor: &str,
    macros: &BTreeSet<Vec<char>>,
) -> Vec<(&'static str, Vec<Edit>)> {
    let clean = &part.clean;
    let vertex = re_m(&format!(
        concat!(
            r"^[ \t]*\*\(s16 \*\){cursor} = \(u16\) \(u16\) ({id})->x;\r?\n",
            r"[ \t]*{cursor}->y = \(s16\) -\(s16\) \(u16\) \1->y;(\r?\n)",
            r"(([ \t]*)({id}) = \(\(s32\) \(({id}) << 0x10\) >> 8\);\r?\n)",
            r"[ \t]*do \{{\r?\n",
            r"[ \t]*{cursor}->z = \(s16\) -\(s16\) ((?:\(u16\) )\1->z);\r?\n",
            r"[ \t]*\}} while \(0\);\r?\n"
        ),
        cursor = cursor,
        id = IDENT,
    ));
    let tokens = re(IDENT);
    let definitions = re_m(r"^[ \t]*#[ \t]*(?:define|undef)\b(?:[^\r\n\\]|\\[^\r\n]|\\\r?\n)*")
        .find_all(context);
    let depth = text(&fresh(source, context, &cs("thirdDepth")));
    let mut proposals = Vec::new();
    for hit in finditer(&vertex, clean, part.opening + 1, part.end) {
        let (start, end) = span(&hit, 0);
        let input = text(group(clean, &hit, 1));
        let names = [group(clean, &hit, 5), group(clean, &hit, 6)];
        let region = &clean[start..end];
        let payload = re(&format!(r"\b(?:{}|{})\b", text(names[0]), text(names[1])));
        if region != &source[start..end]
            || !matches!(clean[..start].iter().rfind(|c| !c.is_whitespace()), Some(';' | '{' | '}' | ':'))
            || !ordinary_screen_pointer(part, context, &input, cursor)
            || tokens.find_all(region).iter().any(|token| macros.contains(group(region, token, 0)))
            || names.iter().any(|name| !independent_payload_scalar(part, name, start))
            || definitions.iter().any(|def| payload.search(group(context, def, 0), 0).is_some())
            || macro_argument_mentions(context, part.body(), &payload)
        {
            continue;
        }
        let indent = text(group(clean, &hit, 4));
        let newline = text(group(clean, &hit, 2));
        let pack = span(&hit, 3).0;
        let (read, after_read) = span(&hit, 7);
        // The staged scalar assignment is independent of the input depth.
        // Leave its wrapped output store and all other stores in place.
        proposals.push((CAPTURE_DEPTH_BEFORE_BLUE, vec![
            (pack, pack, cs(&format!("{indent}{{{newline}{indent}u16 {depth} = (u16) {input}->z;{newline}"))),
            (read, after_read, cs(&depth)),
            (end, end, cs(&format!("{indent}}}{newline}"))),
        ]));
        if proposals.len() == 8 {
            break;
        }
    }
    proposals
}

fn schedule_depth_and_packed_colors(
    part: &View,
    source: &[char],
    context: &[char],
    cursor: &str,
    macros: &BTreeSet<Vec<char>>,
) -> Vec<(&'static str, Vec<Edit>)> {
    if !contains(part.body(), "+ 8) =")
        || !contains(part.body(), "} while (0);")
        || re_m(r"^[ \t]*#").search(part.body(), 0).is_some()
        || scalar(&cs("u8"), context, Some(&cs("mips")), &[]) != Some((8, false))
    {
        return vec![];
    }
    let vertex = re_m(&format!(
        concat!(
            r"^([ \t]*)\*\(s16 \*\){cursor} = \(u16\) \(u16\) ({id})->x;\r?\n",
            r"[ \t]*{cursor}->y = \(s16\) -\(s16\) \(u16\) \2->y;\r?\n",
            r"([ \t]*{cursor}->z = \(s16\) -\(s16\) \(u16\) \2->z;(\r?\n))",
            r"[ \t]*do \{{\r?\n",
            r"[ \t]*\*\(s16 \*\)\(\(u8 \*\){cursor} \+ 8\) = ({id});\r?\n",
            r"[ \t]*\*\(s16 \*\)\(\(u8 \*\){cursor} \+ 10\) = ({id});\r?\n",
            r"[ \t]*\}} while \(0\);\r?\n",
            r"[ \t]*\{{\r?\n[ \t]*s32 ({id}) = \(\(s32\) \((?:\(u32\))?({id}) << 0x10\) >> 8\);\r?\n",
            r"[ \t]*{cursor}->rg = \(s16\) \(({id}) \+ \7\);\r?\n[ \t]*\}}\r?\n",
            r"([ \t]*\{{\r?\n[ \t]*s32 ({id}) = (\(\(s32\) \(({id}) << 0x10\) >> 8\));\r?\n",
            r"[ \t]*{cursor}->ba = \(s16\) \((?:({id})(?:\.({id}))?|\(({id}) & 0xFF\)) \+ \11\);\r?\n[ \t]*\}}\r?\n)",
            r"([ \t]*{cursor}\+\+;)"
        ),
        id = IDENT,
        cursor = cursor,
    ));
    let clean = &part.clean;
    let tokens = re(IDENT);
    let definitions = re_m(r"^[ \t]*#[ \t]*(?:define|undef)\b(?:[^\r\n\\]|\\\r?\n)*");
    let definitions = definitions.find_all(context);
    let depth_name = text(&fresh(source, context, &cs("sourceDepth")));
    let mut proposals = Vec::new();
    let mut blue_proposals = Vec::new();
    let mut signed_proposals = Vec::new();
    for hit in finditer(&vertex, clean, part.opening + 1, part.end) {
        let (start, end) = span(&hit, 0);
        let input = text(group(clean, &hit, 2));
        let statement_boundary = clean[..start].iter().rfind(|c| !c.is_whitespace());
        if !matches!(statement_boundary, Some(';' | '{' | '}' | ':'))
            || source[start..end] != clean[start..end]
            || !ordinary_screen_pointer(part, context, &input, cursor)
            || tokens.find_all(&clean[start..end]).iter()
                .any(|token| macros.contains(group(&clean[start..end], token, 0)))
            || ![5, 6, 8, 9, 13].into_iter()
                .all(|i| independent_payload_scalar(part, group(clean, &hit, i), start))
        {
            continue;
        }
        let masked_alpha = hit.get(32).copied().flatten().is_some();
        let alpha = group(clean, &hit, if masked_alpha { 16 } else { 14 });
        let ordinary_alpha = if hit.get(30).copied().flatten().is_some() {
            private_byte_field(part, alpha, group(clean, &hit, 15), start)
        } else {
            independent_payload_scalar(part, alpha, start)
        };
        if !ordinary_alpha {
            continue;
        }
        let payload_names = [5, 6, 8, 9, 13].map(|i| group(clean, &hit, i));
        let payload_names = payload_names.into_iter().chain([alpha]).map(text).collect::<Vec<_>>().join("|");
        let payload = re(&format!(r"\b(?:{payload_names})\b"));
        if definitions.iter().any(|definition| payload.search(group(context, definition, 0), 0).is_some())
            || macro_argument_mentions(context, part.body(), &payload)
        {
            continue;
        }
        let indent = text(group(clean, &hit, 1));
        let newline = text(group(clean, &hit, 4));
        let (store, after_store) = span(&hit, 3);
        let (advance, _) = span(&hit, 17);
        if masked_alpha && blue_proposals.len() < 8 {
            let former_local = group(clean, &hit, 11);
            if former_local == alpha || former_local == group(clean, &hit, 13) {
                continue;
            }
            // The new names need to be fresh within this vertex block.
            // A sibling can keep using the same depth name.
            let region = &source[start..end];
            let depth_name = text(&fresh(region, context, &cs("sourceDepth")));
            let blue_name = text(&fresh(region, context, &cs("packedThirdBlue")));
            let expression = text(group(clean, &hit, 12));
            let alpha = text(alpha);
            let (ba, after_ba) = span(&hit, 10);
            blue_proposals.push((PACK_BLUE_BEFORE_DEPTH, vec![
                (start, start, cs(&format!("{indent}{{{newline}{indent}u16 {depth_name};{newline}{indent}s32 {blue_name};{newline}"))),
                (store, after_store, cs(&format!(
                    "{indent}{depth_name} = (u16) {input}->z;{newline}{indent}{blue_name} = {expression};{newline}{indent}{cursor}->z = (s16) -(s32) {depth_name};{newline}"
                ))),
                (ba, after_ba, cs(&format!("{indent}{cursor}->ba = (s16) (({alpha} & 0xFF) + {blue_name});{newline}{indent}}}{newline}"))),
            ]));
        } else if !masked_alpha {
            let scoped_depth = |kind: &str, name: &str, capture: &str, value: &str| vec![
                (start, start, cs(&format!("{indent}{{{newline}{indent}{kind} {name};{newline}"))),
                (store, after_store, cs(&format!("{indent}{name} = {capture};{newline}"))),
                (advance, advance, cs(&format!("{indent}{cursor}->z = {value};{newline}{indent}}}{newline}"))),
            ];
            if proposals.len() < 8 {
                proposals.push((RAW_DEPTH_AFTER_COLORS, scoped_depth(
                    "u16", &depth_name, &format!("(u16) {input}->z"), &format!("(s16) -(s32) {depth_name}"),
                )));
            }
            if signed_proposals.len() < 8 {
                let name = text(&fresh(&source[start..end], context, &cs("sourceDepth")));
                signed_proposals.push((NEGATED_DEPTH_AFTER_COLORS, scoped_depth(
                    "s16", &name, &format!("(s16) -(s16) (u16) {input}->z"), &name,
                )));
            }
        }
        if proposals.len() == 8 && blue_proposals.len() == 8 && signed_proposals.len() == 8 {
            break;
        }
    }
    proposals.extend(blue_proposals);
    proposals.extend(signed_proposals);
    proposals.extend(pack_blue_before_wrapped_depth(part, source, context, cursor, macros));
    proposals.extend(capture_depth_before_packed_blue(part, source, context, cursor, macros));
    proposals
}

pub fn variants(
    source: &[char],
    function: &[char],
    header: &[char],
) -> Vec<(Vec<char>, Vec<char>)> {
    if !contains(source, "->z = (s16) -(s16) (u16)")
        && !contains(source, "nativeVertexZ = -(s32) (u16)")
    {
        return vec![];
    }
    let Some(part) = view(source, function) else {
        return vec![];
    };
    let clean = &part.clean;
    let header = super::csource::blank(header);
    let context = [&header, &cs("\n"), &clean[..part.opening]].concat();
    let macro_pattern = re_m(r"^[ \t]*#[ \t]*(?:define|undef)[ \t]+([A-Za-z_]\w*)");
    let macros: BTreeSet<_> = macro_pattern
        .find_all(&context)
        .iter()
        .map(|hit| group(&context, hit, 1).to_vec())
        .collect();
    let macro_named = |identifier: &[char]| macros.contains(identifier);
    if contains(&context, "##")
        || re_m(r"^[ \t]*#[ \t]*include\b")
            .search(&context, 0)
            .is_some()
        || [TEMP, "u8", "s16", "u16", "s32", "u32"].iter().any(|name| macro_named(&cs(name)))
        || re(r"\btypedef\b[^;{}]*\bvolatile\b[^;{}]*\b(?:u8|s16|u16|s32|u32)\s*;")
            .search(&context, 0)
            .is_some()
        || [("s16", 16, true), ("u16", 16, false), ("s32", 32, true)]
            .into_iter()
            .any(|(name, bits, signed)| {
                scalar(&cs(name), &context, Some(&cs("mips")), &[]) != Some((bits, signed))
            })
    {
        return vec![];
    }

    let locals = locals_for(&part);
    let carrier = cs(TEMP);
    let mut proposals = Vec::new();
    for cursor in texture_cursors(source, clean, &header, part.opening, part.end) {
        let tex = format!(r"[ \t]*{cursor}->[st] = (?:\(s16\) )?{IDENT};\r?\n");
        let color = format!(
            concat!(
                r"[ \t]*\{{[ \t]*\r?\n[ \t]*s32 {id} = [A-Za-z0-9_.() <>+&-]+;\r?\n",
                r"[ \t]*{cursor}->(?:rg|ba) = \(s16\) [A-Za-z0-9_.() <>+&-]+;\r?\n[ \t]*\}}[ \t]*\r?\n",
            ),
            id = IDENT,
            cursor = cursor
        );
        let pattern = re_m(&format!(
            concat!(
                r"^([ \t]*)\*\(s16 \*\){cursor} = \(u16\) \(u16\) ({id})->x;\r?\n",
                r"[ \t]*{cursor}->y = \(s16\) -\(s16\) \(u16\) \2->y;\r?\n",
                r"((?:{tex}){{0,2}})",
                r"([ \t]*{cursor}->z = \(s16\) -\(s16\) \(u16\) \2->z;\r?\n)",
                r"((?:{tex}){{0,2}})((?:{color}){{2}})",
                r"([ \t]*{cursor}\+\+;\r?\n)",
            ),
            id = IDENT,
            cursor = cursor,
            tex = tex,
            color = color
        ));
        let tex_line = re_m(&format!(
            r"^[ \t]*{cursor}->([st]) = (?:\(s16\) )?({IDENT});\r?\n"
        ));
        let name_use = re(&format!(r"\b({IDENT})\b"));
        let calls = re(&format!(r"\b{IDENT}[ \t]*\(|\)[ \t]*\("));
        let cast = re(r"\((?:s16|u16|s32|u32)\)");
        let mut sites: Vec<Vertex> = Vec::new();
        for hit in finditer(&pattern, clean, part.opening + 1, part.end) {
            let (start, end) = span(&hit, 0);
            let input = text(group(clean, &hit, 2));
            let colors = group(clean, &hit, 6);
            let color_text = text(colors);
            let non_casts = cast
                .find_all(colors)
                .iter()
                .map(|hit| {
                    let (lo, hi) = span(hit, 0);
                    (lo, hi, vec![' '; hi - lo])
                })
                .collect::<Vec<_>>();
            let without_casts = edit(colors, &non_casts);
            let tex_lines = [group(clean, &hit, 3), group(clean, &hit, 5)].concat();
            let texture = tex_line.find_all(&tex_lines);
            if source[start..end] != clean[start..end]
                || !ordinary_screen_pointer(&part, &context, &input, &cursor)
                || calls.search(&without_casts, 0).is_some()
                || color_text.contains("++")
                || color_text.contains("--")
                || color_text.matches(&format!("{cursor}->rg")).count() != 1
                || color_text.matches(&format!("{cursor}->ba")).count() != 1
                || name_use.find_all(&clean[start..end]).iter().any(|token| {
                    let id = group(&clean[start..end], token, 1);
                    id == carrier.as_slice() || macro_named(id)
                })
                || texture.len() != 2
                || group(&tex_lines, &texture[0], 1) == group(&tex_lines, &texture[1], 1)
                || texture.iter().any(|site| {
                    let id = group(&tex_lines, site, 2);
                    !locals.iter().any(|decl| {
                        decl.start < start
                            && decl.name(&part) == id
                            && matches!(
                                text(decl.type_(&part)).as_str(),
                                "s16" | "u16" | "s32" | "u32"
                            )
                            && super::c_scan::enclosing_block(
                                clean,
                                decl.start as isize,
                                part.opening as isize,
                            )
                            .and_then(|block| {
                                super::pattern_repairs::close(clean, block as usize, '{', '}')
                            })
                            .is_some_and(|end| end > start)
                    })
                })
            {
                continue;
            }
            let indent = text(group(clean, &hit, 1));
            let newline = if source[end - 2] == '\r' {
                "\r\n"
            } else {
                "\n"
            };
            let capture = span(&hit, 3).0;
            let (old_store, old_store_end) = span(&hit, 4);
            let advance = span(&hit, 7).0;
            sites.push(Vertex {
                start,
                end,
                indent: indent.clone(),
                newline,
                edits: vec![
                    (
                        capture,
                        capture,
                        cs(&format!(
                            "{indent}{TEMP} = -(s32) (u16) {input}->z;{newline}"
                        )),
                    ),
                    (old_store, old_store_end, vec![]),
                    (
                        advance,
                        advance,
                        cs(&format!("{indent}{cursor}->z = (s16) ({TEMP});{newline}")),
                    ),
                ],
            });
        }
        let may_reuse = !re_m(r"^[ \t]*#|\b(?:setjmp|_setjmp|sigsetjmp|__builtin_setjmp)\b")
            .search(part.body(), 0)
            .is_some();
        let reusable_declarations: Vec<_> = locals
            .iter()
            .filter(|decl| {
                may_reuse
                    && matches!(text(decl.type_(&part)).as_str(), "s16" | "s32")
                    && !macro_named(decl.name(&part))
                    && super::c_scan::enclosing_block(
                        clean,
                        decl.start as isize,
                        part.opening as isize,
                    ) == Some(part.opening as isize)
            })
            .collect();
        let reusable: Vec<_> = reusable_declarations.iter().copied()
            .filter_map(|decl| {
                let pairs = confined_depth_pairs(&part, &cursor, decl, false);
                (!pairs.is_empty()).then_some((decl, pairs))
            })
            .collect();
        proposals.extend(
            reuse_staged_triangle(&part, &context, &cursor, &reusable_declarations, &macro_named)
                .into_iter()
                .map(|edits| (cs(REUSE_STAGED), edit(source, &edits))),
        );
        let mut reuse = Vec::new();
        let mut groups: BTreeMap<usize, Vec<Vec<Edit>>> = BTreeMap::new();
        for run in sites.chunk_by(|a, b| a.end == b.start) {
            let (first, last) = match run {
                [first, _, last] | [first, _, _, last] => (first, last),
                _ => continue,
            };
            let (indent, newline) = (&first.indent, first.newline);
            let mut edits = vec![
                (
                    first.start,
                    first.start,
                    cs(&format!("{indent}{{{newline}{indent}s32 {TEMP};{newline}")),
                ),
                (last.end, last.end, cs(&format!("{indent}}}{newline}"))),
            ];
            edits.extend(run.iter().flat_map(|vertex| vertex.edits.iter().cloned()));
            groups.entry(run.len()).or_default().push(edits);
            for (decl, pairs) in &reusable {
                if decl.end < first.start
                    && pairs
                        .iter()
                        .all(|&(lo, hi)| hi <= first.start || lo >= last.end)
                {
                    reuse.push(reused_carrier_edits(first, last, &text(decl.name(&part))));
                }
            }
        }
        for runs in groups.into_values() {
            if runs.len() > 1 {
                let together: Vec<_> = runs.iter().flatten().cloned().collect();
                proposals.push((cs(FAMILY), edit(source, &together)));
            }
            proposals.extend(
                runs.into_iter()
                    .take(8)
                    .map(|edits| (cs(FAMILY), edit(source, &edits))),
            );
        }
        for vertex in &sites {
            for (decl, pairs) in &reusable {
                if decl.end < vertex.start
                    && pairs.iter().any(|&(_, end)| end == vertex.start)
                    && pairs
                        .iter()
                        .all(|&(lo, hi)| hi <= vertex.start || lo >= vertex.end)
                {
                    reuse.push(apply_carrier(vertex, &text(decl.name(&part))).collect());
                }
            }
        }
        reuse.extend(extend_partial_run(
            &part,
            &context,
            &cursor,
            &reusable,
            &macro_named,
        ));
        proposals.extend(
            projected_depth_edits(
                &part, source, &context, &cursor, &reusable, &macros,
            )
            .into_iter()
            .map(|edits| (cs(FAMILY), edit(source, &edits))),
        );
        proposals.extend(
            defer_projected_depth_edits(
                &part, source, &context, &cursor, &reusable_declarations, &macros,
            )
            .into_iter()
            .take(8)
            .map(|edits| (cs(DEFER_PROJECTED), edit(source, &edits))),
        );
        proposals.extend(
            schedule_depth_and_packed_colors(&part, source, &context, &cursor, &macros)
                .into_iter()
                .map(|(family, edits)| (cs(family), edit(source, &edits))),
        );
        proposals.extend(
            reuse
                .into_iter()
                .take(8)
                .map(|edits| (cs(FAMILY), edit(source, &edits))),
        );
    }
    proposals
}

pub fn dispatch(method: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    let [source, function, header] = args else {
        return None;
    };
    if method != "stage_repeated_vertex_depth_stores.variants" {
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
typedef struct { s16 x, y, z; u16 flag; s16 s, t, rg, ba; } Vertex;
typedef struct { s16 pad, x, y, z; s32 clip; } Screen;
extern Vertex *out;
extern Screen *screen;
"#;

    const VERTEX: &str = r#"*(s16 *)out = (u16) (u16) screen->x;
out->y = (s16) -(s16) (u16) screen->y;
out->z = (s16) -(s16) (u16) screen->z;
out->s = (s16) coordS;
out->t = (s16) coordT;
{
s32 packed = high << 8;
out->rg = (s16) (packed + low);
}
{
s32 packed = blue << 8;
out->ba = (s16) (packed + alpha);
}
out++;
"#;

    fn fixture() -> String {
        format!(
            "void f(void) {{\ns16 coordS;\ns16 coordT;\ns32 high, low, blue, alpha;\n{}",
            VERTEX.repeat(4)
        ) + "}\n"
    }

    #[test]
    fn captures_depth_before_a_pure_packed_blue_assignment() {
        let src = concat!(
            "void f(void) {\ns16 blue;\ns32 packedBlue;\ns16 s;\n",
            "*(s16 *)out = (u16) (u16) screen->x;\n",
            "out->y = (s16) -(s16) (u16) screen->y;\n",
            "packedBlue = ((s32) (blue << 0x10) >> 8);\n",
            "do {\nout->z = (s16) -(s16) (u16) screen->z;\n} while (0);\n",
            "*(s16 *)((u8 *)out + 8) = s;\n",
            "out->ba = (s16) packedBlue;\n}\n"
        );
        let header = format!("{HEADER}\ntypedef unsigned char u8;");
        let run = |program: &str, types: &str| {
            variants(&cs(program), &cs("f"), &cs(types)).into_iter()
                .filter(|(family, _)| *family == cs(CAPTURE_DEPTH_BEFORE_BLUE))
                .collect::<Vec<_>>()
        };
        let desired = src.replace("packedBlue = ", "{\nu16 thirdDepth = (u16) screen->z;\npackedBlue = ")
            .replace("-(s16) (u16) screen->z;", "-(s16) thirdDepth;")
            .replace("} while (0);", "} while (0);\n}");
        assert_eq!(run(src, &header), [(cs(CAPTURE_DEPTH_BEFORE_BLUE), cs(&desired))]);
        let hidden_escape = format!("{header}\n#define OBSERVE_COLOR() observe(&packedBlue)\n");
        assert!(run(&src.replace("*(s16 *)out", "OBSERVE_COLOR();\n*(s16 *)out"), &hidden_escape).is_empty());
        for changed in [
            src.replace("s16 blue;", "volatile s16 blue;"),
            src.replace("s32 packedBlue;", "volatile s32 packedBlue;"),
            src.replace("blue <<", "observe(blue) <<"),
            src.replace("out->ba", "observe(&blue);\nout->ba"),
            src.replace("do {", "entry: do {"),
        ] {
            assert!(run(&changed, &header).is_empty(), "{changed}");
        }
    }

    #[test]
    fn stages_all_four_reads_and_keeps_every_cursor_advance() {
        let src = fixture();
        let candidate = src.replace("*(s16 *)out", "{\ns32 nativeVertexZ;\n*(s16 *)out");
        let declaration = "{\ns32 nativeVertexZ;\n";
        let (start, end) = candidate.split_once(declaration).unwrap();
        let expected = format!(
            "{start}{declaration}{}",
            end.replace(declaration, "")
                .replace(
                    "out->z = (s16) -(s16) (u16) screen->z;",
                    "nativeVertexZ = -(s32) (u16) screen->z;"
                )
                .replace("out++;", "out->z = (s16) (nativeVertexZ);\nout++;")
                .replace("out++;\n}\n", "out++;\n}\n}\n")
        );
        assert_eq!(
            variants(&cs(&src), &cs("f"), &cs(HEADER)),
            [(cs(FAMILY), cs(&expected))]
        );
    }

    #[test]
    fn stages_a_triangle_with_an_earlier_separately_scoped_carrier() {
        let prefix = "void f(void) {\ns16 coordS;\ns16 coordT;\ns32 high, low, blue, alpha;\n{\ns32 nativeVertexZ;\nuse_depth(nativeVertexZ);\n}\n";
        let src = format!("{prefix}{}{close}", VERTEX.repeat(3), close = "}\n");
        let vertex = VERTEX
            .replace(
                "out->z = (s16) -(s16) (u16) screen->z;",
                "nativeVertexZ = -(s32) (u16) screen->z;",
            )
            .replace("out++;", "out->z = (s16) (nativeVertexZ);\nout++;");
        let expected = format!(
            "{prefix}{{\ns32 nativeVertexZ;\n{}{close}",
            vertex.repeat(3),
            close = "}\n}\n"
        );
        assert_eq!(
            variants(&cs(&src), &cs("f"), &cs(HEADER)),
            [(cs(FAMILY), cs(&expected))]
        );

        let reads_existing = src.replace("packed + alpha", "packed + nativeVertexZ");
        assert!(variants(&cs(&reads_existing), &cs("f"), &cs(HEADER)).is_empty());
    }

    const STAGED: &str = r#"out->y = (s16) -(s16) (u16) screen->y;
depth = (s16) -(s16) (u16) screen->z;
do {
out->s = (s16) coordS;
out->z = depth;
} while (0);
out->t = (s16) coordT;
out++;
"#;

    const PROJECTED: &str = r#"*(s16 *)out = (u16) (u16) screen->x;
out->y = (s16) -(s16) (u16) screen->y;
out->z = (s16) -(s16) (u16) screen->z;
out->s = halfword(coordS);
out->t = coordT;
out->rg = (s16) (low + ((s32) (high << 0x10) >> 8));
out->ba = (s16) (alpha + ((s32) (blue << 0x10) >> 8));
out++;
"#;

    #[test]
    fn captures_raw_depth_before_scoped_texture_and_non_escaping_colors() {
        let src = r#"void f(void) {
s16 s;
s16 t;
u16 red;
u16 green;
u16 blue;
struct { u8 byte; } alpha;
*(s16 *)out = (u16) (u16) screen->x;
out->y = (s16) -(s16) (u16) screen->y;
out->z = (s16) -(s16) (u16) screen->z;
do {
*(s16 *)((u8 *)out + 8) = s;
*(s16 *)((u8 *)out + 10) = t;
} while (0);
{
s32 packed = ((s32) (red << 0x10) >> 8);
out->rg = (s16) (green + packed);
}
{
s32 packed = ((s32) (blue << 0x10) >> 8);
out->ba = (s16) (alpha.byte + packed);
}
out++;
}
"#;
        let expected = src
            .replace("*(s16 *)out", "{\nu16 sourceDepth;\n*(s16 *)out")
            .replace("out->z = (s16) -(s16) (u16) screen->z;", "sourceDepth = (u16) screen->z;")
            .replace("out++;", "out->z = (s16) -(s32) sourceDepth;\n}\nout++;");
        let header = format!("{HEADER}\ntypedef unsigned char u8;");
        let candidates = |input: &str| {
            variants(&cs(input), &cs("f"), &cs(&header)).into_iter()
                .filter(|(family, _)| *family == cs(RAW_DEPTH_AFTER_COLORS))
                .collect::<Vec<_>>()
        };
        assert_eq!(candidates(src), [(cs(RAW_DEPTH_AFTER_COLORS), cs(&expected))]);
        let signed = |input: &str| {
            variants(&cs(input), &cs("f"), &cs(&header)).into_iter()
                .filter(|(family, _)| *family == cs(NEGATED_DEPTH_AFTER_COLORS))
                .collect::<Vec<_>>()
        };
        let negated = expected
            .replace("u16 sourceDepth;", "s16 sourceDepth;")
            .replace("sourceDepth = (u16)", "sourceDepth = (s16) -(s16) (u16)")
            .replace("out->z = (s16) -(s32) sourceDepth;", "out->z = sourceDepth;");
        assert_eq!(signed(src), [(cs(NEGATED_DEPTH_AFTER_COLORS), cs(&negated))]);
        for invalid in [
            src.replace("*(s16 *)out", "if (condition)\n*(s16 *)out"),
            src.replace("out++;", "use(&alpha.byte);\nout++;"),
            src.replace("out++;", "use(&green);\nout++;"),
            src.replace("u16 red;", "volatile u16 red;"),
            src.replace("alpha.byte +", "get_alpha() +"),
            src.replace("((u8 *)out + 10)", "((u8 *)wrong + 10)"),
        ] {
            assert!(candidates(&invalid).is_empty() && signed(&invalid).is_empty(), "{invalid}");
        }
    }

    #[test]
    fn packs_the_blue_term_between_the_raw_depth_read_and_store() {
        let src = r#"void f(void) {
s16 s;
s16 t;
u16 red;
u16 green;
s16 blue;
u8 alpha;
{
u16 sourceDepth;
sourceDepth = 1;
observe(sourceDepth);
}
*(s16 *)out = (u16) (u16) screen->x;
out->y = (s16) -(s16) (u16) screen->y;
out->z = (s16) -(s16) (u16) screen->z;
do {
*(s16 *)((u8 *)out + 8) = s;
*(s16 *)((u8 *)out + 10) = t;
} while (0);
{
s32 packed = ((s32) ((u32)red << 0x10) >> 8);
out->rg = (s16) (green + packed);
}
{
s32 packed = ((s32) (blue << 0x10) >> 8);
out->ba = (s16) ((alpha & 0xFF) + packed);
}
out++;
}
"#;
        let expected = src
            .replace("*(s16 *)out", "{\nu16 sourceDepth;\ns32 packedThirdBlue;\n*(s16 *)out")
            .replace("out->z = (s16) -(s16) (u16) screen->z;",
                "sourceDepth = (u16) screen->z;\npackedThirdBlue = ((s32) (blue << 0x10) >> 8);\nout->z = (s16) -(s32) sourceDepth;")
            .replace("{\ns32 packed = ((s32) (blue << 0x10) >> 8);\nout->ba = (s16) ((alpha & 0xFF) + packed);",
                "out->ba = (s16) ((alpha & 0xFF) + packedThirdBlue);");
        let header = format!("{HEADER}\ntypedef unsigned char u8;");
        let candidates = |input: &str| {
            variants(&cs(input), &cs("f"), &cs(&header)).into_iter()
                .filter(|(family, _)| *family == cs(PACK_BLUE_BEFORE_DEPTH))
                .collect::<Vec<_>>()
        };
        assert_eq!(candidates(src), [(cs(PACK_BLUE_BEFORE_DEPTH), cs(&expected))]);
        for invalid in [
            src.replace("s16 blue;", "volatile s16 blue;"),
            src.replace("(alpha & 0xFF)", "(packed & 0xFF)"),
            src.replace("out++;", "use(&blue);\nout++;"),
        ] {
            assert!(candidates(&invalid).is_empty(), "{invalid}");
        }
    }

    #[test]
    fn stages_blue_before_wrapped_depth_without_moving_vertex_stores() {
        let source = r#"void f(void) {
s16 s;
s16 t;
u16 red;
u16 green;
s16 blue;
u8 alpha;
*(s16 *)out = (u16) (u16) screen->x;
out->y = (s16) -(s16) (u16) screen->y;
do {
out->z = (s16) -(s16) (u16) screen->z;
} while (0);
*(s16 *)((u8 *)out + 8) = s;
*(s16 *)((u8 *)out + 10) = t;
{
s32 packed = ((s32) ((u32)red << 0x10) >> 8);
out->rg = (s16) (green + packed);
}
{
s32 packed = ((s32) (blue << 0x10) >> 8);
out->ba = (s16) ((alpha & 0xFF) + packed);
}
out++;
}
"#;
        let expected = source
            .replace("*(s16 *)out", "{\ns32 packedBlue;\n*(s16 *)out")
            .replace("do {\n", "packedBlue = ((s32) (blue << 0x10) >> 8);\ndo {\n")
            .replace("{\ns32 packed = ((s32) (blue << 0x10) >> 8);\nout->ba = (s16) ((alpha & 0xFF) + packed);",
                "out->ba = (s16) ((alpha & 0xFF) + packedBlue);");
        let header = cs(&format!("{HEADER}\ntypedef unsigned char u8;"));
        let candidates = |input: &str| {
            variants(&cs(input), &cs("f"), &header).into_iter()
                .filter(|(family, _)| *family == cs(PACK_BLUE_BEFORE_DEPTH))
                .collect::<Vec<_>>()
        };
        assert_eq!(candidates(source), [(cs(PACK_BLUE_BEFORE_DEPTH), cs(&expected))]);
        for rejected in [
            source.replace("s16 blue;", "volatile s16 blue;"),
            source.replace("out++;", "escape(&blue);\nout++;"),
            source.replace("} while (0);", "} while (active);"),
            source.replace("screen->z", "different->z"),
        ] {
            assert!(candidates(&rejected).is_empty(), "{rejected}");
        }
    }

    fn projected_fixture() -> String {
        format!(
            "typedef unsigned int u32;\nstatic __inline__ s16 halfword(s32 value) {{\nvalue = (s32)((u32)value << 16);\nvalue >>= 16;\nreturn value;\n}}\nvoid f(void) {{\ns16 coordS;\ns16 coordT;\ns16 depth;\ns32 high;\ns32 low;\ns32 blue;\ns32 alpha;\n{{\ns16 high;\nhigh = 0;\nobserve(high);\n}}\n{PROJECTED}observe(out);\n{STAGED}}}\n"
        )
    }

    #[test]
    fn stages_projected_depth_across_normalized_texture_and_direct_color_stores() {
        let src = projected_fixture();
        let expected = src
            .replace(
                "out->z = (s16) -(s16) (u16) screen->z;",
                "depth = (s16) -(s16) (u16) screen->z;",
            )
            .replacen("out++;", "out->z = depth;\nout++;", 1);
        assert_eq!(
            variants(&cs(&src), &cs("f"), &cs(HEADER)),
            [(cs(FAMILY), cs(&expected))]
        );
    }

    #[test]
    fn rejects_unproven_projected_payload_and_carrier_lifetimes() {
        let src = projected_fixture();
        for (old, new) in [
            ("return value;", "observe(out); return value;"),
            ("observe(out);", "observe(depth);"),
            ("observe(out);", "observe(coordS ? depth : 0);"),
            ("observe(out);", "observe(&low);"),
            ("s32 low;", "volatile s32 low;"),
            ("out->z = depth;", "entry: out->z = depth;"),
            ("s16 depth;", "volatile s16 depth;"),
        ] {
            assert!(
                variants(&cs(&src.replace(old, new)), &cs("f"), &cs(HEADER)).is_empty(),
                "{new}"
            );
        }
    }

    #[test]
    fn defers_projected_depth_after_color_with_a_reused_halfword() {
        let donor = STAGED.replace("do {\n", "")
            .replace("} while (0);\n", "")
            .replace("out->t = (s16) coordT;\n", "");
        let projected = PROJECTED.replace(
            "out->s = halfword(coordS);\nout->t = coordT;",
            "out->t = coordT;\nout->s = halfword(coordS);",
        ).replace("(blue << 0x10)", "(((u16)blue) << 0x10)");
        let later = STAGED.replace("-(s16) (u16) screen->z", "(u16) screen->z")
            .replace("out->z = depth;", "out->z = depth = (s16) -depth;");
        let src = projected_fixture()
            .replace(PROJECTED, &format!("{donor}{projected}"))
            .replace(STAGED, &later);
        let expected = src.replace(&projected, &projected
            .replace("out->z = (s16) -(s16) (u16) screen->z;", "depth = (s16) -(s16) (u16) screen->z;")
            .replace("out++;", "out->z = depth;\nout++;"));
        let candidates = |src: &str, header: &str| {
            variants(&cs(src), &cs("f"), &cs(header)).into_iter()
                .filter(|(family, _)| *family == cs(DEFER_PROJECTED))
                .collect::<Vec<_>>()
        };
        assert_eq!(candidates(&src, HEADER), [(cs(DEFER_PROJECTED), cs(&expected))]);

        for (old, new) in [
            ("observe(out);", "observe(depth);"),
            ("observe(out);", "observe(&depth);"),
            ("s32 blue;", "volatile s32 blue;"),
            ("return value;", "observe(out); return value;"),
        ] {
            assert!(candidates(&src.replace(old, new), HEADER).is_empty(), "{new}");
        }
        let entry = src.replace("observe(out);", "goto entry;")
            .replace("out->z = depth = (s16) -depth;", "entry:\nout->z = depth = (s16) -depth;");
        assert!(candidates(&entry, HEADER).is_empty());
        assert!(candidates(&src, &format!("{HEADER}\n#define READ_DEPTH() depth\n")).is_empty());
    }

    #[test]
    fn rejects_an_active_qualified_payload_shadow() {
        let src = projected_fixture().replace(
            PROJECTED,
            &format!("{{\nvolatile s32 low;\n{PROJECTED}}}\n"),
        );
        assert!(variants(&cs(&src), &cs("f"), &cs(HEADER)).is_empty());
    }

    #[test]
    fn reuses_a_halfword_for_two_staged_vertices_in_a_scoped_triangle() {
        let vertex = VERTEX
            .replace(
                "out->z = (s16) -(s16) (u16) screen->z;",
                "nativeVertexZ = -(s32) (u16) screen->z;",
            )
            .replace("out++;", "out->z = (s16) (nativeVertexZ);\nout++;");
        let donor = STAGED.replace(
            "} while (0);",
            "} while (0);\nhigh = (s32) (low & 0x1F) << 8;",
        );
        let prefix = format!(
            "void f(void) {{\ns16 coordS;\ns16 coordT;\ns16 depth;\ns32 high, low, blue, alpha;\n{donor}{{\ns32 nativeVertexZ;\nobserve(nativeVertexZ);\n}}\n{{\ns32 nativeVertexZ;\n"
        );
        let source = format!("{prefix}{vertex}{vertex}{vertex}}}\n}}\n");
        let shared = vertex.replace(TEMP, "depth");
        let expected = format!("{prefix}{shared}{shared}{vertex}}}\n}}\n");
        assert_eq!(
            variants(&cs(&source), &cs("f"), &cs(HEADER)),
            [(cs(REUSE_STAGED), cs(&expected))]
        );
        let aliased = source.replace("observe(nativeVertexZ);", "observe(hiddenDepth);");
        let header = format!("{HEADER}\n#define hiddenDepth depth\n");
        assert!(variants(&cs(&aliased), &cs("f"), &cs(&header)).is_empty());
        for invalid in [
            source.replace("s16 depth;", "s32 depth;"),
            source.replace("observe(nativeVertexZ);", "observe(&depth);"),
            source.replace("observe(nativeVertexZ);", "observe(coordS ? depth : 0);"),
            source.replace("packed + low", "packed + nativeVertexZ"),
            source.replacen("nativeVertexZ);\nout++;", "nativeVertexZ);\nout++;\nobserve(out);", 1),
        ] {
            assert!(variants(&cs(&invalid), &cs("f"), &cs(HEADER)).is_empty());
        }
    }

    fn reuse_fixture(staged: &str) -> String {
        format!(
            "void f(void) {{\ns16 coordS;\ns16 coordT;\ns16 depth;\ns32 high, low, blue, alpha;\n{}observe(out);\n{staged}}}\n",
            VERTEX.repeat(3)
        )
    }

    #[test]
    fn reuses_an_existing_depth_carrier_for_the_first_vertex_only() {
        let source = reuse_fixture(STAGED);
        let staged_first = VERTEX
            .replace(
                "out->z = (s16) -(s16) (u16) screen->z;",
                "depth = -(s32) (u16) screen->z;",
            )
            .replace("out++;", "out->z = (s16) (depth);\nout++;");
        let expected = source.replace(
            &VERTEX.repeat(3),
            &format!("{{\n{staged_first}{}}}\n", VERTEX.repeat(2)),
        );
        let proposals = variants(&cs(&source), &cs("f"), &cs(HEADER));
        assert_eq!(proposals.len(), 2);
        assert_eq!(proposals[1], (cs(FAMILY), cs(&expected)));
    }

    #[test]
    fn skips_carriers_with_an_escape_or_a_nonlocal_read() {
        let source = reuse_fixture(STAGED);
        for invalid in [
            source.replace("s16 depth;", "volatile s16 depth;"),
            source.replace("observe(out);", "observe(&depth);"),
            source.replace("observe(out);", "observe(depth);"),
            source.replace("} while (0);", "} while (again);"),
            source
                .replace("do {", "if (visible) {")
                .replace("} while (0);", "}"),
        ] {
            let proposals = variants(&cs(&invalid), &cs("f"), &cs(HEADER));
            assert_eq!(proposals.len(), 1);
            assert!(!text(&proposals[0].1).contains("depth = -(s32)"));
        }
    }

    #[test]
    fn extends_a_partially_staged_run_with_a_scalar_texture_store() {
        let direct = r#"*(s16 *)out = (u16) (u16) screen->x;
out->y = (s16) -(s16) (u16) screen->y;
out->z = (s16) -(s16) (u16) screen->z;
*(s16 *)((u8 *)out + 8) = coordS;
out->t = coordT;
out->rg = (s16) (low + ((s32) (high << 16) >> 8));
out->ba = (s16) (alpha + ((s32) (blue << 16) >> 8));
out++;
"#;
        let next_x = "*(s16 *)out = (u16) (u16) screen->x;\n";
        let independent = VERTEX
            .replace(
                "out->z = (s16) -(s16) (u16) screen->z;",
                "depth = -(s32) (u16) screen->z;",
            )
            .replace("out++;", "out->z = (s16) (depth);\nout++;");
        let body = format!("{direct}{next_x}{STAGED}observe(out);\n{independent}");
        let source = format!(
            "void f(void) {{\ns16 coordS;\ns16 coordT;\ns16 depth;\ns32 high, low, blue, alpha;\n{body}}}\n"
        );
        let expected = source
            .replacen(
                "out->z = (s16) -(s16) (u16) screen->z;",
                "depth = -(s32) (u16) screen->z;",
                1,
            )
            .replacen("out++;", "out->z = (s16) depth;\nout++;", 1);
        assert_eq!(
            variants(&cs(&source), &cs("f"), &cs(HEADER)),
            [(cs(FAMILY), cs(&expected))]
        );
        for invalid in [
            source.replace(next_x, &format!("observe(out);\n{next_x}")),
            source.replace("out + 8", "out + 4"),
            source.replace("alpha +", "read_alpha() +"),
            source.replace("observe(out);", "observe(&depth);"),
        ] {
            assert!(variants(&cs(&invalid), &cs("f"), &cs(HEADER)).is_empty());
        }
    }

    #[test]
    fn extends_a_staged_run_into_the_following_direct_depth_vertex() {
        let prefix =
            "void f(void) {\ns16 coordS;\ns16 coordT;\ns16 depth;\ns32 high, low, blue, alpha;\n";
        let source = format!("{prefix}{STAGED}{VERTEX}}}\n");
        let staged = VERTEX
            .replace(
                "out->z = (s16) -(s16) (u16) screen->z;",
                "depth = -(s32) (u16) screen->z;",
            )
            .replace("out++;", "out->z = (s16) (depth);\nout++;");
        let expected = format!("{prefix}{STAGED}{staged}}}\n");
        assert_eq!(
            variants(&cs(&source), &cs("f"), &cs(HEADER)),
            [(cs(FAMILY), cs(&expected))]
        );
        for middle in ["observe(out);\n", "observe(depth);\n"] {
            let separated = format!("{prefix}{STAGED}{middle}{VERTEX}}}\n");
            assert!(variants(&cs(&separated), &cs("f"), &cs(HEADER)).is_empty());
        }
    }

    #[test]
    fn leaves_observable_or_noncontiguous_writes_alone() {
        let src = fixture();
        for invalid in [
            src.replace("packed + alpha", "packed + read_alpha()"),
            src.replace("packed + alpha", "packed + (read_alpha)()"),
            src.replace("out++;", "out++;\nobserve(out);"),
            src.replace("out->t = (s16) coordT;", "out->s = (s16) coordT;"),
            src.replace("out->ba = ", "out->rg = "),
        ] {
            assert!(variants(&cs(&invalid), &cs("f"), &cs(HEADER)).is_empty());
        }
        let header = HEADER.replace("extern Screen *screen;", "extern volatile Screen *screen;");
        assert!(variants(&cs(&src), &cs("f"), &cs(&header)).is_empty());
    }
}
