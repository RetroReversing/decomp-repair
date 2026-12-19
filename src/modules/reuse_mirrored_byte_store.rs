//! Read a byte from a record member that already carries the same value.
use super::csource::blank;
use super::integer_repair_support::{edit, integer, view, IDENT, NUMBER};
use super::pattern_repairs::{close, contains, finditer, group, re, re_m, span, Edit};
use super::{cs, RustRepairMeta};
use std::collections::{BTreeMap, BTreeSet};

const FAMILY: &str = "reuse_mirrored_byte_store";
const INITIALIZE: &str = "initialize_mirrored_byte_first";
const RESTORE: &str = "initialize_mirrored_scalar_first";
const ORDER_BASE_DEFAULTS: &str = "order_mirrored_base_alpha_defaults";
const ORDER_DEFAULTS: &str = "order_local_mirrored_byte_defaults";
const STAGE: &str = "stage_mirrored_byte_default";
const STAGE_PEERS: &str = "stage_mirrored_byte_defaults_in_peer_arms";
const PAIRED_PASSES: &str = "exchange_paired_vertex_alpha_sources";
const SCALAR_FIRST_READ: &str = "read_scalar_first_alpha_mirror";
const INLINE_ALPHA_ADD: &str = "inline_native_mirrored_alpha_add";
const COMMUTE_ALPHA: &str = "commute_mirrored_alpha_add";
const CHAIN_ALPHA: &str = "chain_mirrored_alpha_default";
const STAGE_TRIANGLE_ALPHA: &str = "stage_mirrored_triangle_alpha";
const SPLIT_ALPHA: &str = "split_local_mirrored_byte_defaults";
const WIDEN: &str = "widen_mirrored_byte_scalar";
type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY, INITIALIZE, RESTORE, WIDEN, STAGE, ORDER_DEFAULTS, ORDER_BASE_DEFAULTS, STAGE_PEERS, PAIRED_PASSES, CHAIN_ALPHA, SPLIT_ALPHA, STAGE_TRIANGLE_ALPHA, SCALAR_FIRST_READ, COMMUTE_ALPHA, INLINE_ALPHA_ADD],
    needs: &["source", "name", "header"],
    order: 117,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn text(chars: &[char]) -> String {
    chars.iter().collect()
}

fn declares(clean: &[char], open: usize, before: usize, spelling: &str) -> bool {
    let matches = finditer(&re_m(spelling), clean, open + 1, before);
    let [declaration] = matches.as_slice() else {
        return false;
    };
    let start = span(declaration, 0).0;
    crate::scan::brace_balance(clean, open as isize, start as isize) == Some(1)
}

fn unescaped(clean: &[char], body: &[char], header: &[char], local: &str) -> bool {
    let address = re(&format!(r"(?&)\s*(?:\(\s*)*{local}\b"));
    let define = re_m(&format!(r"^[ \t]*#[ \t]*define[^\n]*\b{local}\b"));
    address.search(body, 0).is_none()
        && define.search(clean, 0).is_none()
        && define.search(header, 0).is_none()
        && !super::loaded_byte_repairs::complex_declarator(body, &cs(local))
}

fn straight_prefix(clean: &[char], start: usize, end: usize) -> usize {
    let statement = re(&format!(
        r"\A\s*{IDENT}(?:\.{IDENT})?[ \t]*=[ \t]*[^;\n{{}}]+;[ \t]*\r?\n"
    ));
    let mut at = start;
    while let Some(hit) = statement.match_at(&clean[at..end], 0) {
        at += span(&hit, 0).1;
    }
    at
}


// Both base-packet arms assign equal alpha defaults. The overlay may
// replace those defaults, but copies its first sampled byte back into
// the scalar before publishing any overlay vertex.
fn paired_passes(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![]; };
    let clean = &part.clean;
    let body = part.body();
    let mut context = blank(header);
    context.push('\n');
    context.extend_from_slice(&clean[..part.opening]);
    let arch = cs("mips");
    if body.contains(&'#')
        || contains(&context, "##")
        || re(r"\bgoto\s*\*|\b(?:asm|__asm__|__asm)\b").search(body, 0).is_some()
        || re(r"\btypedef\b[^;{}]*\bvolatile\b[^;{}]*\b(?:u8|s16|s32|u32)\s*;")
            .search(&context, 0).is_some()
        || [("u8", (8, false)), ("u32", (32, false)), ("s16", (16, true)), ("s32", (32, true))]
            .into_iter().any(|(ty, layout)| {
                super::integer_abi::scalar(&cs(ty), &context, Some(&arch), &[]) != Some(layout)
            })
    {
        return vec![];
    }
    let defaults = re_m(&format!(
        concat!(
            r"^[ \t]*if \({id} (?:==|!=) {num}\) \{{\r?\n",
            r"[ \t]*({id})\.({id}) = ({num});\r?\n",
            r"[ \t]*({id}) = \1\.\2;\r?\n",
            r"[ \t]*({id}) = \3;\r?\n",
            r"[ \t]*({id})\.({id}) = \5;\r?\n"
        ),
        id = IDENT, num = NUMBER,
    ));
    let alternatives = re(r"\s*else[ \t]*\{\r?\n");
    let control = re(&format!(r"\b(?:case\s+[^;{{}}:]+|default)\s*:|\bgoto\s+({IDENT})\s*;"));
    let label = re(&format!(r"\b({IDENT})\s*:"));
    let jumps = finditer(&control, clean, part.opening + 1, part.end);
    let define = re_m(r"^[ \t]*#[ \t]*define\b(?:[^\r\n\\]|\\[^\r\n]|\\\r?\n)*");
    let definitions = finditer(&define, &context, 0, context.len());
    let jump_in_macro = re(r"\b(?:goto|case|default)\b");
    if definitions.iter().any(|hit| jump_in_macro.search(group(&context, hit, 0), 0).is_some()) {
        return vec![];
    }
    let macro_name = re(&format!(r"^\s*#\s*define\s+({IDENT})"));
    let macros: BTreeSet<_> = definitions.iter().filter_map(|hit| {
        let definition = group(&context, hit, 0);
        macro_name.search(definition, 0)
            .map(|name| text(group(definition, &name, 1)))
    }).collect();
    let token = re(IDENT);
    let no_macros = |region: &[char]| {
        token.find_all(region).iter().all(|hit| !macros.contains(&text(group(region, hit, 0))))
    };
    let mut children = vec![];
    for defaults in finditer(&defaults, clean, part.opening + 1, part.end) {
        let (begin, init_end) = span(&defaults, 0);
        let [first, field, literal, scalar, peer_scalar, peer, peer_field] =
            [1, 2, 3, 4, 5, 6, 7].map(|slot| text(group(clean, &defaults, slot)));
        let watched = [&first, &scalar, &peer_scalar, &peer];
        let word = re(&format!(r"\b(?:{first}|{scalar}|{peer_scalar}|{peer})\b"));
        if watched.into_iter().collect::<BTreeSet<_>>().len() != watched.len()
            || !integer(&cs(&literal)).is_some_and(|value| (0..=255).contains(&value))
            || !matches!(clean[..begin].iter().rev().find(|ch| !ch.is_whitespace()), Some(';' | '{' | '}'))
            || watched.iter().any(|id| !unescaped(clean, body, &context, id))
            || definitions.iter().any(|definition| word.search(group(&context, definition, 0), 0).is_some())
            || super::integer_repair_support::macro_argument_mentions(&context, body, &word)
            || [(&scalar, "u32"), (&peer_scalar, "(?:s16|u32)")].into_iter().any(|(id, ty)| {
                !declares(clean, part.opening, begin, &format!(r"^[ \t]*{ty}[ \t]+{id}[ \t]*;"))
                    || super::loaded_byte_repairs::declarators(body, &cs(id)).len() != 1
            })
            || [(&first, &field), (&peer, &peer_field)].into_iter().any(|(id, field)| {
                !declares(clean, part.opening, begin, &format!(r"^[ \t]*struct\s*\{{\s*u8\s+{field}\s*;\s*\}}\s*{id}\s*;"))
                    || !super::loaded_byte_repairs::declarators(body, &cs(id)).is_empty()
                    || re(&format!(r"\}}[ \t\r\n]*{id}\s*(?=[;=,)\[])")).find_all(body).len() != 1
            })
        {
            continue;
        }
        let Some(open) = clean[begin..init_end].iter().position(|&ch| ch == '{') else { continue; };
        let Some(then_end) = close(clean, begin + open, '{', '}') else { continue; };
        let Some(other) = alternatives.match_at(clean, then_end) else { continue; };
        let else_start = span(&other, 0).1;
        let else_open = if clean[else_start - 2] == '\r' { else_start - 3 } else { else_start - 2 };
        let Some(join) = close(clean, else_open, '{', '}') else { continue; };
        let second_defaults = re(&format!(
            r"\A[ \t]*{first}\.{field} = {literal};\r?\n[ \t]*{scalar} = {first}\.{field};\r?\n[ \t]*{peer_scalar} = {literal};\r?\n[ \t]*{peer}\.{peer_field} = {peer_scalar};"
        ));
        let Some(second) = second_defaults.match_at(&clean[else_start..join], 0) else { continue; };
        let second_end = else_start + span(&second, 0).1;
        let Some(block) = super::c_scan::enclosing_block(clean, begin as isize, part.opening as isize - 1) else { continue; };
        let Some(end) = close(clean, block as usize, '{', '}') else { continue; };
        let member = format!("{first}.{field}");
        if word.search(&clean[init_end..then_end], 0).is_some()
            || word.search(&clean[second_end..join], 0).is_some()
        {
            continue;
        }
        let packed = format!(r"\(\(s32\) \((?:{IDENT}|\(\(u16\){IDENT}\)) << 0x10\) >> 8\)");
        let base = re_m(&format!(
            r"^[ \t]*({IDENT})->ba = \(s16\) \({first}\.{field} \+ {packed}\);\r?\n(?:[ \t]*\1->z = {IDENT};\r?\n)?[ \t]*\1\+\+;\r?\n[^{{}};]+;\r?\n(?:[ \t]*\1->(?:y|z|s|t|rg) = [^;{{}}\r\n]+;\r?\n){{1,6}}[ \t]*\1->ba = \(s16\) \(({peer}\.{peer_field}) \+ {packed}\);"
        ));
        let Some(base_hit) = finditer(&base, clean, join, end - 1).into_iter().next() else { continue; };
        let (base_start, base_end) = span(&base_hit, 0);
        // The base run may sit in a bare scope followed by the overlay
        // conditional. A controlled or labeled base scope cannot dominate it.
        let overlay_limit = if matches!(
            clean[..block as usize].iter().rev().find(|ch| !ch.is_whitespace()),
            Some(';' | '{' | '}')
        ) {
            super::c_scan::enclosing_block(clean, block, part.opening as isize - 1)
                .and_then(|parent| close(clean, parent as usize, '{', '}')).unwrap_or(end)
        } else {
            end
        };
        let output = text(group(clean, &base_hit, 1));
        let overlay = re_m(&format!(
            r"^[ \t]*{output}->ba = \(s16\) \(({scalar}) \+ ({packed})\);"
        ));
        let Some(overlay_hit) = finditer(&overlay, clean, base_end, overlay_limit - 1).into_iter().next() else { continue; };
        let (overlay_start, overlay_end) = span(&overlay_hit, 0);
        // Writes to either mirror between the packets are allowed only in
        // one braced conditional with both scalar copies at its exit.
        let sample_gate = re_m(&format!(
            r"^[ \t]*if \({IDENT} != 0\) \{{[ \t]*\r?\n"
        ));
        let sample_tail = re_m(&format!(
            r"^[ \t]*{scalar} = {first}\.{field};\r?\n[ \t]*{peer_scalar} = {peer}\.{peer_field};\s*\Z"
        ));
        let has_sample = finditer(&sample_gate, clean, base_end, overlay_start).into_iter().any(|gate| {
            let (sample_start, prefix) = span(&gate, 0);
            let Some(relative_open) = clean[sample_start..prefix].iter().position(|&ch| ch == '{') else { return false; };
            let Some(sample_end) = close(clean, sample_start + relative_open, '{', '}') else { return false; };
            if sample_end > overlay_start || word.search(&clean[base_end..sample_start], 0).is_some()
                || word.search(&clean[sample_end..overlay_start], 0).is_some()
            {
                return false;
            }
            let sample = &clean[prefix..sample_end - 1];
            let Some(tail) = sample_tail.search(sample, 0) else { return false; };
            let sampled = &sample[..span(&tail, 0).0];
            let sampling = re_m(&format!(
                r"^[ \t]*({first}\.{field}|{peer}\.{peer_field}) = {IDENT}\[[^;{{}}\[\]\r\n]+\];"
            ));
            let assignments = finditer(&sampling, sampled, 0, sampled.len());
            matches!(sampled.iter().rev().find(|ch| !ch.is_whitespace()), Some(';' | '}'))
                && !re(r"\b(?:goto|continue|break|return|case|default)\b").search(sampled, 0).is_some()
                && no_macros(sample)
                && word.find_all(sampled).iter().all(|hit| {
                    assignments.iter().any(|assignment| span(assignment, 1).0 == span(hit, 0).0)
                })
        });
        let base_uses = word.find_all(&clean[base_start..base_end]);
        let no_bypass = !jumps.iter().any(|jump| {
            let at = span(jump, 0).0;
            jump[2].is_none() && (begin..overlay_end).contains(&at)
        }) && finditer(&label, clean, begin, overlay_end).iter().all(|target| {
            let at = span(target, 0).0;
            jumps.iter().filter(|jump| jump[2].is_some() && group(clean, jump, 1) == group(clean, target, 1))
                .all(|jump| {
                    let from = span(jump, 0).0;
                    [init_end..then_end, second_end..join, join..base_start, base_end..overlay_start].iter()
                        .any(|region| region.contains(&from) && region.contains(&at))
                })
        });
        if !has_sample || !no_bypass || base_uses.len() != 2
            || word.search(&clean[join..base_start], 0).is_some()
            || !no_macros(&clean[begin..init_end])
            || !no_macros(&clean[else_start..second_end])
            || !no_macros(&clean[overlay_start..overlay_end])
            || source[base_start..base_end] != clean[base_start..base_end]
            || source[overlay_start..overlay_end] != clean[overlay_start..overlay_end]
        {
            continue;
        }
        let (base_lo, base_hi) = span(&base_hit, 2);
        if !no_macros(&clean[base_lo..base_end]) { continue; }
        let (overlay_lo, _) = span(&overlay_hit, 1);
        let (_, overlay_hi) = span(&overlay_hit, 2);
        let high = text(group(source, &overlay_hit, 2));
        children.push((cs(PAIRED_PASSES), edit(source, &[
            (base_lo, base_hi, cs(&scalar)),
            (overlay_lo, overlay_hi, cs(&format!("{high} + {member}"))),
        ])));
    }
    children.truncate(4);
    children
}


// Give the second byte a scalar source and keep the three alpha defaults in
// their own sequence before the bucket lookup. The source changes the
// allocation of the third default at the refill branch on SN GCC.
fn staged_triangle_defaults(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![]; };
    let clean = &part.clean;
    let body = part.body();
    let mut context = blank(header);
    context.push('\n');
    context.extend_from_slice(&clean[..part.opening]);
    let arch = cs("mips");
    if body.contains(&'#')
        || contains(&context, "##")
        || re_m(r"^[ \t]*#[ \t]*(?:include\b|define[ \t]+(?:u8|u32|s16|s32)\b)").search(&context, 0).is_some()
        || re(r"\btypedef\b[^;{}]*\bvolatile\b[^;{}]*\b(?:u8|u32|s16|s32)\s*;")
            .search(&context, 0).is_some()
        || [("u8", (8, false)), ("u32", (32, false)), ("s16", (16, true)), ("s32", (32, true))]
            .into_iter().any(|(ty, layout)| {
                super::integer_abi::scalar(&cs(ty), &context, Some(&arch), &[]) != Some(layout)
            })
    {
        return vec![];
    }
    let setup = re_m(&format!(
        concat!(
            r"^[ \t]*(?:if[ \t]*\([ \t]*{id}[ \t]*(?:==|!=)[ \t]*{num}[ \t]*\)|\}}[ \t]*else)[ \t]*\{{[ \t]*\r?\n",
            r"(([ \t]*)({id})\.({id}) = ({id}) = ({id}) = ({num});(\r?\n))",
            r"([ \t]*({id}) = (?:\(({id}) \+ {num}\)|({id}));\r?\n[ \t]*({id}) = -1;\r?\n)",
            r"[ \t]*({id})\.({id}) = \7;\r?\n",
            r"[ \t]*({id}) = \(s16\)\14\.\15;\r?\n",
            r"(?=[ \t]*if[ \t]*\()",
        ),
        id = IDENT, num = NUMBER,
    ));
    let mut output = Vec::new();
    for hit in finditer(&setup, clean, part.opening + 1, part.end) {
        let slot = |i| text(group(clean, &hit, i));
        let (lo, _) = span(&hit, 1);
        let (_, hi) = span(&hit, 0);
        let locals = [3, 5, 6, 10, 14, 16].map(slot);
        let bucket_load = re(&format!(r"=[ 	]*\(?({IDENT})"));
        let gap = group(clean, &hit, 9);
        let Some(base) = bucket_load.search(gap, 0) else { continue; };
        let externals = [text(group(gap, &base, 1)), slot(13)];
        let names: BTreeSet<_> = locals.iter().chain(&externals).collect();
        let word = re(&format!(
            r"\b(?:{})\b", names.iter().map(|name| name.as_str()).collect::<Vec<_>>().join("|"),
        ));
        let macros = re_m(r"^[ \t]*#[ \t]*define[^\n]*");
        if !integer(group(clean, &hit, 7)).is_some_and(|value| (0..=255).contains(&value))
            || source[lo..hi] != clean[lo..hi]
            || names.len() != locals.len() + externals.len()
            || finditer(&macros, &context, 0, context.len()).iter().any(|line| {
                word.search(group(&context, line, 0), 0).is_some()
            })
            || super::integer_repair_support::macro_argument_mentions(&context, body, &word)
            || locals.iter().any(|local| !unescaped(clean, body, header, local))
        {
            continue;
        }
        let [first, first_scalar, last, bucket, second, second_scalar] = &locals;
        let [bucket_base, reset] = &externals;
        let scalar = |local: &str, ty: &str| {
            declares(clean, part.opening, lo, &format!(r"^[ \t]*{ty}[ \t]+{local}[ \t]*;"))
                && super::loaded_byte_repairs::declarators(body, &cs(local)).len() == 1
        };
        let record = |local: &str, field: &str| {
            declares(clean, part.opening, lo, &format!(
                r"^[ \t]*struct\s*\{{\s*u8\s+{field}\s*;\s*\}}\s*{local}\s*;"
            ))
                && super::loaded_byte_repairs::declarators(body, &cs(local)).is_empty()
                && re(&format!(r"\}}\s*{local}\s*(?=[;=,)\[])")).find_all(body).len() == 1
        };
        let external = |global: &str, ty: &str| {
            re_m(&format!(r"^[ \t]*extern[ \t]+{ty}[ \t]+{global}[ \t]*;"))
                .search(&context, 0).is_some()
                && super::loaded_byte_repairs::declarators(body, &cs(global)).is_empty()
        };
        let first_field = slot(4);
        let second_field = slot(15);
        if !record(first, &first_field) || !record(second, &second_field)
            || !scalar(first_scalar, "u32") || !scalar(second_scalar, "s16")
            || !scalar(last, "u8") || !scalar(bucket, "s32")
            || !external(bucket_base, "s32") || !external(reset, "s(?:16|32)")
        {
            continue;
        }
        let indent = slot(2);
        let value = slot(7);
        let nl = slot(8);
        let gap = slot(9);
        let replacement = format!(
            "{indent}{second_scalar} = {value};{nl}\
             {indent}{first_scalar} = {value};{nl}\
             {indent}{first}.{first_field} = {value};{nl}\
             {indent}{second}.{second_field} = (u8){second_scalar};{nl}\
             {indent}{last} = {value};{nl}{gap}"
        );
        output.push((cs(STAGE_TRIANGLE_ALPHA), edit(source, &[(lo, hi, cs(&replacement))])));
        if output.len() == 4 {
            break;
        }
    }
    output
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else {
        return Vec::new();
    };
    let clean = &part.clean;
    let body = part.body();
    let header = blank(header);
    if re(r"\bgoto\s*\*|\b(?:asm|__asm__|__asm)\b")
        .search(body, 0)
        .is_some()
    {
        return Vec::new();
    }
    let copy = re_m(&format!(
        r"^[ \t]*({IDENT})\.({IDENT})[ \t]*=[ \t]*({IDENT})[ \t]*;"
    ));
    let triples: BTreeSet<(String, String, String)> =
        finditer(&copy, clean, part.opening + 1, part.end)
            .iter()
            .map(|m| {
                (
                    text(group(clean, m, 1)),
                    text(group(clean, m, 2)),
                    text(group(clean, m, 3)),
                )
            })
            .collect();
    let gate = re_m(&format!(
        r"^[ \t]*if[ \t]*\([ \t]*{IDENT}[ \t]*(?:==|!=)[ \t]*{NUMBER}[ \t]*\)[ \t]*\{{"
    ));
    let conditionals = finditer(&gate, clean, part.opening + 1, part.end);
    let otherwise = re(r"\s*else\s*\{");
    let branches = re_m(&format!(r"\bgoto\s+({IDENT})\s*;"));
    let labels = re(&format!(r"\b({IDENT})\s*:"));
    let jumps = finditer(&branches, clean, part.opening + 1, part.end);
    let case = re(r"\b(?:case\s+[^;{}:]+|default)\s*:");
    let mut output = Vec::new();
    let mut by_run = Vec::new();
    let mut byte_first_reads = Vec::new();
    let mut scalar_first_reads = Vec::new();
    let mut per_arm = Vec::new();
    let mut literal_orders = Vec::new();
    let mut scalar_orders = Vec::new();
    let mut widened_scalars = Vec::new();
    let mut staged_defaults = Vec::new();
    let mut staged_peers = Vec::new();
    let mut advanced_peers = Vec::new();
    let mut context = header.clone();
    context.push('\n');
    context.extend_from_slice(&clean[..part.opening]);
    let arch = cs("mips");
    let macro_definition = re_m(r"^[ 	]*#[ 	]*define\b(?:[^\r\n\\]|\\[^\r\n]|\\\r?\n)*");
    let macro_definitions = finditer(&macro_definition, &context, 0, context.len());
    let compatible_byte_types = !contains(&context, "##")
        && !body.contains(&'#')
        && [("u8", (8, false)), ("s16", (16, true))]
            .into_iter()
            .all(|(ty, layout)| {
                super::integer_abi::scalar(&cs(ty), &context, Some(&arch), &[]) == Some(layout)
            })
        && re(r"\btypedef\b[^;{}]*\bvolatile\b[^;{}]*\b(?:u8|s16)\s*;")
            .search(&context, 0)
            .is_none();
    let compatible_wide_type =
        super::integer_abi::scalar(&cs("u32"), &context, Some(&arch), &[]) == Some((32, false));
    let plain_wide_type = compatible_wide_type
        && re(r"\btypedef\b[^;{}]*\bvolatile\b[^;{}]*\bu32\s*;")
            .search(&context, 0)
            .is_none();

    let macro_name = re(&format!(r"^\s*#\s*define\s+({IDENT})"));
    let macros: BTreeSet<_> = macro_definitions.iter().filter_map(|definition| {
        let definition = group(&context, definition, 0);
        let name = macro_name.search(definition, 0)?;
        Some(text(group(definition, &name, 1)))
    }).collect();
    let identifier = re(IDENT);
    let independent_assignment = format!(
        r"[ \t]*{IDENT}[ \t]*=[ \t]*(?:-?{NUMBER}|{IDENT}|\({IDENT}[ \t]*\+[ \t]*{NUMBER}\));[ \t]*\r?\n"
    );
    let gap_before_test = re(&format!(
        r"\A[ \t]*\r?\n((?:{independent_assignment}){{1,4}})(?=[ \t]*if[ \t]*\()"
    ));
    let peer_gap = re(&format!(
        concat!(
            r"\A([ \t]*\r?\n)((?:{independent}){{0,6}}",
            r"[ \t]*({id})[ \t]*=[ \t]*{num};[ \t]*\r?\n",
            r"[ \t]*{id}\.{id}[ \t]*=[ \t]*\3;[ \t]*\r?\n)(?=[ \t]*if[ \t]*\()"
        ),
        independent = independent_assignment, id = IDENT, num = NUMBER,
    ));
    let preceding_byte = re_m(&format!(
        r"^[ \t]*({IDENT})[ \t]*=[ \t]*({NUMBER});[ \t]*(\r?\n)\Z"
    ));

    for (owner, field, local) in triples {
        let narrow = declares(
            clean,
            part.opening,
            part.end,
            &format!(r"^[ \t]*u8[ \t]+{local}[ \t]*;"),
        );
        let wide = declares(
            clean,
            part.opening,
            part.end,
            &format!(r"^[ \t]*u32[ \t]+{local}[ \t]*;"),
        );
        let signed = compatible_byte_types && declares(
            clean,
            part.opening,
            part.end,
            &format!(r"^[ 	]*s16[ 	]+{local}[ 	]*;"),
        );
        if !(narrow || wide || signed)
            || !declares(
                clean,
                part.opening,
                part.end,
                &format!(r"^[ \t]*struct\s*\{{\s*u8\s+{field}\s*;\s*\}}\s*{owner}\s*;"),
            )
            || !unescaped(clean, body, &header, &local)
            || !unescaped(clean, body, &header, &owner)
            || super::loaded_byte_repairs::declarators(body, &cs(&local)).len() != 1
            || !super::loaded_byte_repairs::declarators(body, &cs(&owner)).is_empty()
            || re(&format!(r"\}}[ \t\r\n]*{owner}\s*(?=[;=,)\[])"))
                .find_all(body)
                .len()
                != 1
        {
            continue;
        }
        if wide
            && (super::integer_abi::scalar(&cs("u8"), &header, Some(&cs("mips")), &[])
                != Some((8, false))
                || re(r"\btypedef\b[^;{}]*\bvolatile\b[^;{}]*\b(?:u8|u32)\s*;")
                    .search(&header, 0)
                    .is_some())
        {
            continue;
        }
        let byte_read = re(&format!(r"^\s*({IDENT})\[[^;{{}}\[\]]+\]\s*$"));
        let byte_value = |m: &[Option<usize>], visible_ancestor: bool| {
            let expression = group(clean, m, 2);
            if integer(expression).is_some_and(|v| (0..=255).contains(&v)) {
                return true;
            }
            let Some(read) = byte_read.search(expression, 0) else {
                return false;
            };
            let table = text(group(expression, &read, 1));
            let at = span(m, 0).0;
            let Some(block) =
                super::c_scan::enclosing_block(clean, at as isize, part.opening as isize)
                    .and_then(|start| usize::try_from(start).ok())
            else {
                return false;
            };
            let declaration = re_m(&format!(r"^[ \t]*u8[ \t]*\*[ \t]*({table})\s*="));
            let visible = |decl: &[Option<usize>]| {
                let Some(owner) = super::c_scan::enclosing_block(
                    clean,
                    span(decl, 0).0 as isize,
                    part.opening as isize,
                ) else {
                    return false;
                };
                owner == block as isize
                    || visible_ancestor
                        && close(clean, owner as usize, '{', '}').is_some_and(|last| at < last)
            };
            let start = if visible_ancestor {
                part.opening + 1
            } else {
                block + 1
            };
            let declarations = finditer(&declaration, clean, start, part.end);
            if !unescaped(clean, body, &header, &table)
                || !declarations
                    .iter()
                    .any(|decl| span(decl, 0).0 < at && visible(decl))
            {
                return false;
            }
            !visible_ancestor
                || super::loaded_byte_repairs::declarators(body, &cs(&table))
                    .into_iter()
                    .all(|position| {
                        declarations
                            .iter()
                            .any(|decl| span(decl, 1).0 == position + part.opening + 1)
                    })
        };
        let member = format!("{owner}.{field}");
        let pair = re_m(&format!(
            r"^[ \t]*({local})[ \t]*=[ \t]*([^;\n]+);[ \t]*\r?\n[ \t]*({owner})\.{field}[ \t]*=[ \t]*({local})[ \t]*;"
        ));
        let writes = finditer(&pair, clean, part.opening + 1, part.end);
        let byte_first = re_m(&format!(
            r"^[ \t]*{owner}\.{field}[ \t]*=[ \t]*({NUMBER});[ \t]*\r?\n[ \t]*{local}[ \t]*=[ \t]*{owner}\.{field}[ \t]*;"
        ));
        let byte_writes = if wide { finditer(&byte_first, clean, part.opening + 1, part.end) } else { vec![] };
        let local_word = re(&format!(r"\b{local}\b"));
        let owner_word = re(&format!(r"\b{owner}\b"));
        let private_mirror = compatible_byte_types && macro_definitions.iter().all(|definition| {
            let spelling = group(&context, definition, 0);
            local_word.search(spelling, 0).is_none() && owner_word.search(spelling, 0).is_none()
        });
        let safe_region = |lo, hi| {
            let region = &clean[lo..hi];
            source[lo..hi] == *region
                && identifier.find_all(region).iter().all(|token| {
                    !macros.contains(&text(group(region, token, 0)))
                })
        };
        let sink = re_m(&format!(
            r"^[ \t]*{IDENT}->ba[ \t]*=[ \t]*\(s16\)[ \t]*\(({local})[ \t]*\+[^;\n]+;"
        ));
        let output_vertex = re_m(&format!(r"^[ \t]*{IDENT}->ba[ \t]*="));
        if narrow && compatible_byte_types && writes.len() >= 2 {
            let declaration = re_m(&format!(r"^[ \t]*(u8)[ \t]+({local})[ \t]*;"));
            let assignments = re_m(&format!(r"^[ \t]*({local})[ \t]*=[ \t]*([^;\r\n]+);"));
            let copies = re_m(&format!(
                r"^[ \t]*{owner}\.{field}[ \t]*=[ \t]*({local})[ \t]*;"
            ));
            let packed_reads = re_m(&format!(
                r"^[ \t]*{IDENT}->ba[ \t]*=[ \t]*\(s16\)[ \t]*\((?:({local})[ \t]*\+[^;\n]+|[^;\n]+\+[ \t]*({local}))[ \t]*\);"
            ));
            let decls = finditer(&declaration, clean, part.opening + 1, part.end);
            let assignments = finditer(&assignments, clean, part.opening + 1, part.end);
            let reads = finditer(&packed_reads, clean, part.opening + 1, part.end);
            if let [decl] = decls.as_slice() {
                // Byte loads and literals fit both types. At a byte mirror
                // write or a packed-halfword addition, the two values agree.
                let mut uses = BTreeSet::from([span(decl, 2)]);
                uses.extend(assignments.iter().map(|write| span(write, 1)));
                uses.extend(
                    finditer(&copies, clean, part.opening + 1, part.end)
                        .iter()
                        .map(|copy| span(copy, 1)),
                );
                for read in &reads {
                    let side = if read[2].is_some() { 1 } else { 2 };
                    uses.insert(span(read, side));
                }
                if !reads.is_empty()
                    && assignments.iter().all(|write| byte_value(write, true))
                    && macro_definitions.iter().all(|definition| {
                        local_word.search(group(&context, definition, 0), 0).is_none()
                    })
                    && finditer(&local_word, clean, part.opening + 1, part.end)
                        .iter()
                        .all(|use_| uses.contains(&span(use_, 0)))
                {
                    let (lo, hi) = span(decl, 1);
                    widened_scalars.push((cs(WIDEN), edit(source, &[(lo, hi, cs("s16"))])));
                }
            }
        }
        let mut bins: BTreeMap<usize, Vec<Edit>> = BTreeMap::new();
        let mut halves: BTreeMap<(usize, bool), Vec<Edit>> = BTreeMap::new();
        let mut all = Vec::new();
        let mut literals_by_count: BTreeMap<usize, Vec<Edit>> = BTreeMap::new();

        for branch in &conditionals {
            let (start, first) = span(branch, 0);
            if !matches!(
                clean[..start].iter().rev().find(|ch| !ch.is_whitespace()),
                Some(';' | '{' | '}')
            ) {
                continue;
            }
            let Some(then_end) = close(clean, first - 1, '{', '}') else {
                continue;
            };
            let Some(other) = otherwise.match_at(clean, then_end) else {
                continue;
            };
            let second = span(&other, 0).1;
            let Some(join) = close(clean, second - 1, '{', '}') else {
                continue;
            };
            let Some(block) =
                super::c_scan::enclosing_block(clean, start as isize, part.opening as isize - 1)
            else {
                continue;
            };
            let Some(end) = close(clean, block as usize, '{', '}') else {
                continue;
            };
            let then_prefix = straight_prefix(clean, first, then_end - 1);
            let else_prefix = straight_prefix(clean, second, join - 1);
            let literal_pair = |from, to| {
                writes.iter().find(|m| {
                    let (lo, hi) = span(m, 0);
                    from <= lo && hi <= to
                }).and_then(|m| {
                    integer(group(clean, m, 2)).filter(|v| (0..=255).contains(v)).map(|value| (m, value))
                })
            };
            if signed && private_mirror && advanced_peers.len() < 8 {
                let then_site = literal_pair(first, then_prefix);
                let else_site = literal_pair(second, else_prefix);
                if let (Some((left, initial)), Some((right, alternative))) = (then_site, else_site) {
                    if initial == alternative {
                        for (site, start) in [(left, first), (right, second)] {
                            let (lo, hi) = span(site, 0);
                            let prefix = &clean[start..lo];
                            let Some(previous) = preceding_byte.search(prefix, 0) else { continue };
                            let other = text(group(prefix, &previous, 1));
                            let from = start + span(&previous, 0).0;
                            let separator = start + span(&previous, 3).0;
                            if other == local || other == owner
                                || integer(group(prefix, &previous, 2)) != Some(initial)
                                || !safe_region(from, hi)
                                || !declares(clean, part.opening, from, &format!(r"^[ \t]*u8[ \t]+{other}[ \t]*;"))
                                || !unescaped(clean, body, &header, &other)
                                || super::loaded_byte_repairs::declarators(body, &cs(&other)).len() != 1
                                || macro_definitions.iter().any(|definition| {
                                    let word = re(&format!(r"\b{other}\b"));
                                    word.search(group(&context, definition, 0), 0).is_some()
                                })
                            {
                                continue;
                            }
                            let replacement = source[lo..hi].iter()
                                .chain(&source[separator..lo])
                                .chain(&source[from..separator])
                                .copied().collect();
                            let child = edit(source, &[(from, hi, replacement)]);
                            advanced_peers.push((cs(STAGE_PEERS), child));
                            if advanced_peers.len() >= 8 {
                                break;
                            }
                        }
                    }
                }
            }
            if signed {
                for (site, _) in [
                    literal_pair(first, then_prefix),
                    literal_pair(second, else_prefix),
                ].into_iter().flatten() {
                    if staged_defaults.len() >= 16 {
                        break;
                    }
                    let (lo, hi) = span(site, 0);
                    let Some(gap) = gap_before_test.match_at(&clean[hi..join - 1], 0) else {
                        continue;
                    };
                    let (gap_lo, gap_hi) = span(&gap, 1);
                    let moved = &clean[hi + gap_lo..hi + gap_hi];
                    if local_word.search(moved, 0).is_some()
                        || owner_word.search(moved, 0).is_some()
                        || identifier.find_all(&clean[lo..hi + gap_hi]).iter().any(|token| {
                            macros.contains(&text(group(&clean[lo..hi + gap_hi], token, 0)))
                        })
                        || contains(&source[lo..hi + gap_hi], "//")
                        || contains(&source[lo..hi + gap_hi], "/*")
                    {
                        continue;
                    }

                    // The two unescaped locals are independent of the
                    // intervening assignments, and the literal fits both.
                    let indent: String = source[lo..hi].iter()
                        .take_while(|&&ch| ch == ' ' || ch == '\t').collect();
                    let literal = text(group(source, site, 2));
                    let moved = text(&source[hi + gap_lo..hi + gap_hi]);
                    let newline = if source[hi + gap_lo - 2] == '\r' { "\r\n" } else { "\n" };
                    let byte_first = format!(
                        "{indent}{member} = {};{newline}{indent}{local} = (s16){member};",
                        literal.trim()
                    );
                    for pair in [byte_first, text(&source[lo..hi])] {
                        let replacement = cs(&format!("{moved}{pair}{newline}"));
                        staged_defaults.push((cs(STAGE), edit(source, &[(lo, hi + gap_hi, replacement)])));
                    }
                }
                continue;
            }
            if (!byte_writes.is_empty() || !writes.is_empty())
                && (scalar_orders.len() < 8 || byte_first_reads.len() < 8 || scalar_first_reads.len() < 8)
            {
                let already_byte_first = |from, to| {
                    byte_writes.iter().find(|m| {
                        let (lo, hi) = span(m, 0);
                        from <= lo && hi <= to
                    }).and_then(|m| {
                        integer(group(clean, m, 1)).filter(|v| (0..=255).contains(v)).map(|value| (m, value))
                    })
                };
                let then_byte = already_byte_first(first, then_prefix);
                let else_byte = already_byte_first(second, else_prefix);
                let then_value = then_byte.as_ref().map(|(_, value)| *value)
                    .or_else(|| literal_pair(first, then_prefix).map(|(_, value)| value));
                let else_value = else_byte.as_ref().map(|(_, value)| *value)
                    .or_else(|| literal_pair(second, else_prefix).map(|(_, value)| value));
                let (family, children) = if then_byte.is_some() && else_byte.is_some() {
                    (FAMILY, &mut byte_first_reads)
                } else {
                    (SCALAR_FIRST_READ, &mut scalar_first_reads)
                };
                let then_init = then_byte.or_else(|| literal_pair(first, then_prefix));
                let else_init = else_byte.or_else(|| literal_pair(second, else_prefix));
                if let (Some((left, initial)), Some((right, alternative))) = (then_init, else_init) {
                    if initial == alternative && private_mirror && plain_wide_type && children.len() < 8
                    {
                        if let Some(read) = sink.search(&clean[join..end - 1], 0) {
                            let (lo, hi) = span(&read, 1);
                            let read_end = join + span(&read, 0).1;
                            let left_end = span(left, 0).1;
                            let right_end = span(right, 0).1;
                            // Internal jumps may bypass packet setup, but each
                            // incoming jump must stay within its initialized arm.
                            let regions = [left_end..then_end, right_end..join, join..read_end];
                            let no_bypass = finditer(&labels, clean, first, read_end)
                                .iter()
                                .all(|label| {
                                    let at = span(label, 0).0;
                                    jumps.iter().all(|jump| {
                                        group(clean, jump, 1) != group(clean, label, 1)
                                            || regions.iter().any(|region| {
                                                region.contains(&at)
                                                    && region.contains(&span(jump, 0).0)
                                            })
                                    })
                                });
                            let no_intervening_use = [
                                first..span(left, 0).0,
                                left_end..then_end,
                                second..span(right, 0).0,
                                right_end..join,
                                join..join + lo,
                                join + hi..read_end,
                            ]
                            .iter()
                            .all(|range| {
                                let region = &clean[range.clone()];
                                local_word.search(region, 0).is_none()
                                    && owner_word.search(region, 0).is_none()
                            });
                            if no_bypass
                                && no_intervening_use
                                && case.search(&clean[first..read_end], 0).is_none()
                                && identifier.find_all(&clean[start..read_end]).iter().all(|token| {
                                    !macros.contains(&text(group(&clean[start..read_end], token, 0)))
                                })
                            {
                                let child = edit(source, &[(join + lo, join + hi, cs(&member))]);
                                if !children.iter().any(|(_, earlier)| *earlier == child) {
                                    children.push((cs(family), child));
                                }
                            }
                        }
                    }
                }
                if scalar_orders.len() < 8 && then_value.is_some() && then_value == else_value
                    && finditer(&output_vertex, clean, join, end - 1).len() >= 4
                {
                    for (site, _) in [then_byte, else_byte].into_iter().flatten() {
                        let (lo, hi) = span(site, 0);
                        if contains(&source[lo..hi], "//") || contains(&source[lo..hi], "/*") {
                            continue;
                        }
                        let indent: String = source[lo..hi].iter()
                            .take_while(|&&ch| ch == ' ' || ch == '\t').collect();
                        let literal = text(group(source, site, 1));
                        let replacement = cs(&format!(
                            "{indent}{local} = {};\n{indent}{member} = {local};",
                            literal.trim()
                        ));
                        let child = edit(source, &[(lo, hi, replacement)]);
                        if !scalar_orders.iter().any(|(_, earlier)| *earlier == child) {
                            scalar_orders.push((cs(RESTORE), child));
                        }
                        if scalar_orders.len() >= 8 {
                            break;
                        }
                    }
                }
            }
            let (Some((then_literal, initial)), Some((else_literal, alternative))) = (
                literal_pair(first, then_prefix), literal_pair(second, else_prefix),
            ) else { continue };
            if initial != alternative {
                continue;
            }

            if wide && compatible_wide_type && private_mirror && staged_peers.len() < 8 {
                let changes: Vec<Edit> = [(then_literal, then_end), (else_literal, join)]
                    .into_iter()
                    .filter_map(|(site, end)| {
                        let (lo, hi) = span(site, 0);
                        let rest = &clean[hi..end - 1];
                        let gap = peer_gap.match_at(rest, 0)?;
                        let (from, to) = span(&gap, 2);
                        let moved = &clean[hi + from..hi + to];
                        if local_word.search(moved, 0).is_some()
                            || owner_word.search(moved, 0).is_some()
                            || !safe_region(lo, hi + to)
                        {
                            return None;
                        }
                        // Delay the private mirror past independent setup. Keep its
                        // two writes and the other mirror in their original order.
                        let replacement = source[hi + from..hi + to].iter()
                            .chain(&source[lo..hi + from])
                            .copied().collect();
                        Some((lo, hi + to, replacement))
                    })
                    .collect();
                if changes.len() == 2 {
                    staged_peers.push((cs(STAGE_PEERS), edit(source, &changes)));
                }
            }

            // Every entry must pass the paired initialization, and every
            // later write to either copy must keep the pair equal.
            if case.search(&clean[first..end - 1], 0).is_some()
                || finditer(&labels, clean, first, end - 1)
                    .iter()
                    .any(|label| {
                        jumps.iter().any(|j| {
                            !(first..end - 1).contains(&span(j, 0).0)
                                && group(clean, j, 1) == group(clean, label, 1)
                        })
                    })
            {
                continue;
            }
            let paired: Vec<_> = writes
                .iter()
                .filter(|m| {
                    let (lo, hi) = span(m, 0);
                    start <= lo && hi < end
                })
                .collect();
            let vertex_stores = finditer(&output_vertex, clean, join, end - 1);
            let count = vertex_stores.len();
            if wide && count >= 4 && paired.iter().all(|write| byte_value(write, false)) {
                // Each literal fits the byte field. Storing it there first
                // and widening it into the scalar preserves both values.
                let edits = [then_literal, else_literal].iter().filter_map(|site| {
                    let (lo, hi) = span(site, 0);
                    if contains(&source[lo..hi], "//") || contains(&source[lo..hi], "/*") {
                        return None;
                    }
                    let indent: String = source[lo..hi].iter()
                        .take_while(|&&ch| ch == ' ' || ch == '\t').collect();
                    let literal = text(group(source, site, 2));
                    Some((lo, hi, cs(&format!(
                        "{indent}{member} = {};\n{indent}{local} = {member};",
                        literal.trim()
                    ))))
                }).collect::<Vec<_>>();
                if edits.len() == 2 {
                    literals_by_count.entry(count).or_default().extend(edits);
                }
            }
            let reads: Vec<_> = finditer(&sink, clean, join, end - 1)
                .iter()
                .map(|m| span(m, 1))
                .collect();
            if reads.is_empty()
                || (wide && paired.iter().any(|write| !byte_value(write, false)))
                || finditer(&owner_word, clean, start, end - 1)
                    .iter()
                    .any(|m| paired.iter().all(|w| span(w, 3) != span(m, 0)))
                || finditer(&local_word, clean, start, end - 1)
                    .iter()
                    .any(|m| {
                        let use_ = span(m, 0);
                        !reads.contains(&use_)
                            && paired
                                .iter()
                                .all(|w| span(w, 1) != use_ && span(w, 4) != use_)
                    })
            {
                continue;
            }
            // A nested decision may have the same sink. Keep the first
            // enclosing proof so edits never compete for that source range.
            if all
                .iter()
                .any(|&(lo, _, _): &(usize, usize, Text)| reads.iter().any(|r| r.0 == lo))
            {
                continue;
            }
            let edits: Vec<_> = reads
                .into_iter()
                .map(|(lo, hi)| (lo, hi, cs(&member)))
                .collect();
            all.extend(edits.iter().cloned());
            if count >= 4 && count % 2 == 0 {
                // First prove all reads. Then try changing just one pass of
                // a pair of vertex runs, in arms that emit the same count.
                let middle = span(&vertex_stores[count / 2], 0).0;
                if wide {
                    for (lo, hi) in [(join, middle), (middle, end)] {
                        let run: Vec<_> = edits
                            .iter()
                            .filter(|change| lo <= change.0 && change.0 < hi)
                            .cloned()
                            .collect();
                        if !run.is_empty() && per_arm.len() < 8 {
                            per_arm.push(run);
                        }
                    }
                }
                for edit in &edits {
                    halves
                        .entry((count, edit.0 >= middle))
                        .or_default()
                        .push(edit.clone());
                }
            }
            bins.entry(count).or_default().extend(edits);
        }

        literal_orders.extend(literals_by_count.into_values().take(3)
            .map(|changes| (cs(INITIALIZE), edit(source, &changes))));
        if !all.is_empty() {
            output.push((cs(FAMILY), edit(source, &all)));
            output.extend(
                bins.values()
                    .filter(|writes| writes.len() < all.len())
                    .take(3)
                    .map(|writes| (cs(FAMILY), edit(source, writes))),
            );
            for ((count, _), reads) in halves {
                let writes = &bins[&count];
                if reads.len() >= writes.len() || by_run.len() >= 8 {
                    continue;
                }
                let child = edit(source, &reads);
                if !by_run.iter().any(|(_, earlier)| *earlier == child) {
                    by_run.push((cs(FAMILY), child));
                }
            }
            if output.len() >= 8 {
                break;
            }
        }
    }
    for (_, child) in by_run {
        if output.len() >= 8 {
            break;
        }
        if !output.iter().any(|(_, earlier)| *earlier == child) {
            output.push((cs(FAMILY), child));
        }
    }
    for reads in per_arm {
        if output.len() >= 16 {
            break;
        }
        let child = edit(source, &reads);
        if !output.iter().any(|(_, earlier)| *earlier == child) {
            output.push((cs(FAMILY), child));
        }
    }
    output.extend(byte_first_reads);
    output.extend(scalar_first_reads);
    output.extend(literal_orders.into_iter().take(8));
    output.extend(scalar_orders);
    output.extend(widened_scalars.into_iter().take(4));
    output.extend(staged_defaults);
    output.extend(staged_peers);
    output.extend(advanced_peers);
    output.extend(paired_passes(source, name, &header));
    output.extend(staged_triangle_defaults(source, name, &header));
    if compatible_byte_types {
        let ordinary_byte_defaults = |lo: usize, hi: usize, key: &[String]| {
            let owners = [&key[0], &key[1], &key[2], &key[4]];
            source[lo..hi] == clean[lo..hi]
                && owners.iter().collect::<BTreeSet<_>>().len() == owners.len()
                && !identifier.find_all(&clean[lo..hi]).iter()
                    .any(|token| macros.contains(&text(group(&clean[lo..hi], token, 0))))
                && owners.iter().all(|local| {
                    let word = re(&format!(r"\b{local}\b"));
                    unescaped(clean, body, &header, local)
                        && !macro_definitions.iter().any(|definition| {
                            word.search(group(&context, definition, 0), 0).is_some()
                        })
                })
                && [&key[0], &key[1]].into_iter().all(|local| {
                    declares(clean, part.opening, lo, &format!(r"^[ \t]*u8[ \t]+{local}[ \t]*;"))
                        && super::loaded_byte_repairs::declarators(body, &cs(local)).len() == 1
                })
                && [(&key[2], &key[3]), (&key[4], &key[5])].into_iter().all(|(owner, field)| {
                    declares(clean, part.opening, lo, &format!(r"^[ \t]*struct\s*\{{\s*u8\s+{field}\s*;\s*\}}\s*{owner}\s*;"))
                        && super::loaded_byte_repairs::declarators(body, &cs(owner)).is_empty()
                        && re(&format!(r"\}}[ \t\r\n]*{owner}\s*(?=[;=,)\[])")).find_all(body).len() == 1
                })
        };
        if plain_wide_type && re_m(r"^[ 	]*#[ 	]*include\b").search(&context, 0).is_none() {
            let setup = re_m(&format!(
                concat!(
                    r"^([ \t]*({id}) = ({num});\r?\n)",
                    r"([ \t]*({id}) = -1;\r?\n",
                    r"[ \t]*({id}) = \3;\r?\n",
                    r"[ \t]*({id})\.({id}) = \6;\r?\n",
                    r"[ \t]*({id}) = \3;\r?\n)",
                    r"([ \t]*({id}) = \3;\r?\n",
                    r"[ \t]*({id})\.({id}) = \11;\r?\n)"
                ),
                id = IDENT, num = NUMBER,
            ));
            let mut ordered = Vec::new();
            for hit in finditer(&setup, clean, part.opening + 1, part.end) {
                let (start, stop) = span(&hit, 0);
                let binding = |i| text(group(clean, &hit, i));
                let owners = [2, 5, 6, 7, 9, 11, 12].map(binding);
                if !integer(group(clean, &hit, 3)).is_some_and(|v| (0..=255).contains(&v))
                    || !matches!(clean[..start].iter().rev().find(|c| !c.is_whitespace()), Some(';' | '{'))
                    || owners.iter().collect::<BTreeSet<_>>().len() != owners.len()
                    || source[start..stop] != clean[start..stop]
                    || identifier.find_all(&clean[start..stop]).iter()
                        .any(|tok| macros.contains(&text(group(&clean[start..stop], tok, 0))))
                {
                    continue;
                }
                let word = |owner: &str| re(&format!(r"\b{owner}\b"));
                if owners.iter().any(|owner| {
                    !unescaped(clean, body, &header, owner)
                        || super::integer_repair_support::macro_argument_mentions(
                            &context, body, &word(owner),
                        )
                }) {
                    continue;
                }
                let ordinary_scalar = |owner: &str, kind: &str| {
                    declares(clean, part.opening, start, &format!(r"^[ \t]*{kind}[ \t]+{owner}[ \t]*;"))
                        && super::loaded_byte_repairs::declarators(body, &cs(owner)).len() == 1
                };
                let ordinary_record = |owner: &str, field: &str| {
                    declares(clean, part.opening, start, &format!(
                        r"^[ \t]*struct\s*\{{\s*u8\s+{field}\s*;\s*\}}\s*{owner}\s*;"
                    ))
                        && super::loaded_byte_repairs::declarators(body, &cs(owner)).is_empty()
                        && re(&format!(r"\}}\s*{owner}\s*(?=[;=,)\[])")).find_all(body).len() == 1
                };
                let [fourth, reset, mirror_scalar, mirror, opacity, first_scalar, first] = &owners;
                if !ordinary_scalar(fourth, "u8")
                    || !ordinary_scalar(opacity, "u8")
                    || !ordinary_scalar(mirror_scalar, "s16")
                    || !ordinary_scalar(first_scalar, "u32")
                    || !ordinary_record(mirror, &binding(8))
                    || !ordinary_record(first, &binding(13))
                    || !re_m(&format!(r"^[ \t]*extern[ \t]+s(?:16|32)[ \t]+{reset}[ \t]*;"))
                        .search(&context, 0).is_some()
                    || !super::loaded_byte_repairs::declarators(body, &cs(reset)).is_empty()
                {
                    continue;
                }
                // Only the private equal-value defaults change order. The
                // reset and the intervening mirrored assignments stay together.
                let (early, middle) = span(&hit, 1);
                let (_, late) = span(&hit, 4);
                let replacement = [&source[late..stop], &source[middle..late], &source[early..middle]].concat();
                ordered.push((start, stop, replacement));
                if ordered.len() == 8 {
                    break;
                }
            }
            output.extend(ordered.iter().map(|site| {
                (cs(ORDER_BASE_DEFAULTS), edit(source, std::slice::from_ref(site)))
            }));
            if ordered.len() == 2 {
                output.push((cs(ORDER_BASE_DEFAULTS), edit(source, &ordered)));
            }
        }
        let byte_defaults = re_m(&format!(
            concat!(
                r"^[ \t]*\}}[ \t]*else[ \t]+if[ \t]*\([ \t]*{id}[ \t]*(?:==|!=)[ \t]*{num}[ \t]*\)[ \t]*\{{[ \t]*\r?\n",
                r"([ \t]*({id}) = ({num});\r?\n)",
                r"([ \t]*({id}) = \3;\r?\n)",
                r"([ \t]*({id})\.({id}) = \3;\r?\n)",
                r"([ \t]*({id})\.({id}) = \3;\r?\n)",
                r"[ \t]*\}}"
            ),
            id = IDENT, num = NUMBER,
        ));
        let mut runs: BTreeMap<Vec<String>, Vec<Edit>> = BTreeMap::new();
        for site in finditer(&byte_defaults, clean, part.opening + 1, part.end) {
            let key: Vec<_> = [2, 5, 7, 8, 10, 11].into_iter()
                .map(|slot| text(group(clean, &site, slot))).collect();
            let (lo, hi) = span(&site, 0);
            if !integer(group(clean, &site, 3)).is_some_and(|value| (0..=255).contains(&value))
                || !ordinary_byte_defaults(lo, hi, &key)
            {
                continue;
            }
            let (left, middle) = span(&site, 4);
            let (_, right) = span(&site, 6);
            let swapped = source[middle..right].iter().chain(&source[left..middle]).copied().collect();
            runs.entry(key).or_default().push((left, right, swapped));
        }
        for peers in runs.values().take(4) {
            if peers.len() > 1 {
                output.push((cs(ORDER_DEFAULTS), edit(source, peers)));
            }
            if peers.len() > 2 {
                output.extend(peers.windows(2).take(4).map(|pair| (cs(ORDER_DEFAULTS), edit(source, pair))));
            }
            output.extend(peers.iter().take(4).map(|site| {
                (cs(ORDER_DEFAULTS), edit(source, std::slice::from_ref(site)))
            }));
        }
        let interleaved_defaults = re_m(&format!(
            concat!(
                r"^[ \t]*\}}[ \t]*else[ \t]+if[ \t]*\([ \t]*{id}[ \t]*(?:==|!=)[ \t]*{num}[ \t]*\)[ \t]*\{{[ \t]*\r?\n",
                r"([ \t]*({id})(?:\.({id}))? = ({num});\r?\n)",
                r"([ \t]*({id})(?:\.({id}))? = \4;\r?\n)",
                r"([ \t]*({id}) = \4;\r?\n)",
                r"[ \t]*({id})\.({id}) = \4;\r?\n",
                r"[ \t]*\}}"
            ),
            id = IDENT, num = NUMBER,
        ));
        output.extend(finditer(&interleaved_defaults, clean, part.opening + 1, part.end)
            .iter()
            .filter_map(|site| {
                let (key_slots, record_line) = match (site[6].is_some(), site[14].is_some()) {
                    (true, false) => ([6, 9, 2, 3, 10, 11], 1),
                    (false, true) => ([2, 9, 6, 7, 10, 11], 5),
                    _ => return None,
                };
                let key: Vec<_> = key_slots.into_iter()
                    .map(|slot| text(group(clean, site, slot))).collect();
                let (lo, hi) = span(site, 0);
                if !integer(group(clean, site, 4)).is_some_and(|value| (0..=255).contains(&value))
                    || !ordinary_byte_defaults(lo, hi, &key)
                {
                    return None;
                }
                let (a, b) = span(site, record_line);
                let (c, d) = span(site, 8);
                let changed = [&source[c..d], &source[b..c], &source[a..b]].concat();
                Some((cs(ORDER_DEFAULTS), edit(source, &[(a, d, changed)])))
            })
            .take(4));
        if re(r"\btypedef\b").search(body, 0).is_none() {
            let chain = re_m(&format!(concat!(
                r"^[ \t]*\}}[ \t]*else[ \t]+if[ \t]*\([ \t]*{id}[ \t]*(?:==|!=)[ \t]*{num}[ \t]*\)[ \t]*\{{[ \t]*\r?\n",
                r"(([ \t]*)({id}) = ({id})\.({id}) = ({id}) = ({id})\.({id}) = ({num});(\r?\n))",
                r"[ \t]*\}}"
            ), id = IDENT, num = NUMBER));
            let mut count = 0;
            for hit in finditer(&chain, clean, part.opening + 1, part.end) {
                let (lo, hi) = span(&hit, 0);
                let key = [3, 6, 4, 5, 7, 8].map(|i| text(group(clean, &hit, i)));
                let value = group(clean, &hit, 9);
                if !integer(value).is_some_and(|value| (0..=255).contains(&value))
                    || !ordinary_byte_defaults(lo, hi, &key)
                {
                    continue;
                }
                let [one, two, first_record, first_field, second_record, second_field] = key;
                let owners = re(&format!(r"\b(?:{one}|{two}|{first_record}|{second_record})\b"));
                let ordinary_declaration = |pattern: &str| {
                    finditer(&re_m(pattern), clean, part.opening + 1, lo).first()
                        .is_some_and(|decl| {
                            matches!(
                                super::pattern_repairs::rstrip(&clean[..span(decl, 0).0]).last(),
                                Some(';' | '{' | '}')
                            )
                        })
                };
                if super::integer_repair_support::macro_argument_mentions(&context, body, &owners)
                    || [&one, &two].into_iter().any(|local| {
                        !ordinary_declaration(&format!(r"^[ \t]*u8[ \t]+{local}[ \t]*;"))
                    })
                    || [(&first_record, &first_field), (&second_record, &second_field)]
                        .into_iter().any(|(record, field)| {
                            !ordinary_declaration(&format!(
                                r"^[ \t]*struct\s*\{{\s*u8\s+{field}\s*;\s*\}}\s*{record}\s*;"
                            ))
                        })
                {
                    continue;
                }
                let indent = text(group(clean, &hit, 2));
                let newline = text(group(clean, &hit, 10));
                let value = text(value);
                // Each independent byte destination receives the same bounded
                // value. Trying the scalars together changes the schedule.
                let assignments: String = [one, two, format!("{first_record}.{first_field}"),
                    format!("{second_record}.{second_field}")].into_iter()
                    .map(|target| format!("{indent}{target} = {value};{newline}"))
                    .collect();
                let (start, end) = span(&hit, 1);
                output.push((cs(SPLIT_ALPHA), edit(source, &[(start, end, cs(&assignments))])));
                count += 1;
                if count == 4 {
                    break;
                }
            }
        }
    }
    if compatible_byte_types && plain_wide_type && re(r"\btypedef\b").search(body, 0).is_none() {
        let defaults = re_m(&format!(concat!(
            r"^([ \t]*)({id}) = ({num});(\r?\n)",
            r"[ \t]*({id})\.({id}) = \2;\r?\n",
            r"([ \t]*{id} = (?:\({id} \+ 1\)|{id});\r?\n[ \t]*{id} = -1;\r?\n)",
            r"[ \t]*({id}) = \3;\r?\n"
        ), id = IDENT, num = NUMBER));
        let mut groups: BTreeMap<[String; 5], Vec<Edit>> = BTreeMap::new();
        for hit in finditer(&defaults, clean, part.opening + 1, part.end) {
            let (lo, hi) = span(&hit, 0);
            let [wide, literal, record, field, byte] =
                [2, 3, 5, 6, 8].map(|i| text(group(clean, &hit, i)));
            let gap = group(clean, &hit, 7);
            let owners = [&wide, &record, &byte];
            let owner_word = re(&format!(r"\b(?:{wide}|{record}|{byte})\b"));
            if !integer(&cs(&literal)).is_some_and(|value| (0..=255).contains(&value))
                || !matches!(super::pattern_repairs::rstrip(&clean[..lo]).last(), Some(';' | '{' | '}'))
                || source[lo..hi] != clean[lo..hi]
                || owners.into_iter().collect::<BTreeSet<_>>().len() != owners.len()
                || owner_word.search(gap, 0).is_some()
                || identifier.find_all(&clean[lo..hi]).iter()
                    .any(|token| macros.contains(&text(group(&clean[lo..hi], token, 0))))
                || macro_definitions.iter().any(|definition| {
                    owner_word.search(group(&context, definition, 0), 0).is_some()
                })
                || super::integer_repair_support::macro_argument_mentions(&context, body, &owner_word)
                || !owners.iter().all(|local| unescaped(clean, body, &header, local))
                || [(&wide, "u32"), (&byte, "u8")].into_iter().any(|(local, kind)| {
                    !declares(clean, part.opening, lo, &format!(r"^[ \t]*{kind}[ \t]+{local}[ \t]*;"))
                        || super::loaded_byte_repairs::declarators(body, &cs(local)).len() != 1
                })
                || !declares(clean, part.opening, lo, &format!(
                    r"^[ \t]*struct\s*\{{\s*u8\s+{field}\s*;\s*\}}\s*{record}\s*;"
                ))
                || !super::loaded_byte_repairs::declarators(body, &cs(&record)).is_empty()
                || re(&format!(r"\}}[ \t\r\n]*{record}\s*(?=[;=,)\[])")).find_all(body).len() != 1
            {
                continue;
            }
            let indent = text(group(clean, &hit, 1));
            let newline = text(group(clean, &hit, 4));
            let gap = text(gap);
            let replacement = format!(
                "{indent}{record}.{field} = {wide} = {byte} = {literal};{newline}{gap}"
            );
            groups.entry([wide, record, field, byte, literal]).or_default().push((lo, hi, cs(&replacement)));
        }
        for sites in groups.values().take(4) {
            // The literal fits each local, and advancing the byte assignment
            // cannot change either intervening operation.
            if sites.len() > 1 && sites.len() <= 8 {
                output.push((cs(CHAIN_ALPHA), edit(source, sites)));
            }
            output.extend(sites.iter().take(4).map(|site| {
                (cs(CHAIN_ALPHA), edit(source, std::slice::from_ref(site)))
            }));
        }
    }
    if compatible_byte_types
        && super::integer_abi::scalar(&cs("u16"), &context, Some(&arch), &[]) == Some((16, false))
        && re(r"\btypedef\b").search(body, 0).is_none()
        && re(r"\btypedef\b[^;{}]*\bvolatile\b[^;{}]*\bu16\s*;").search(&context, 0).is_none()
    {
        let add = re_m(&format!(concat!(
            r"^[ \t]*{id}->ba = \(s16\) \((({id})\.({id})) \+ ",
            r"(\(\(s32\) \(({id}) << 0x10\) >> 8\))\);"
        ), id = IDENT));
        let pure_operands = |lo, hi, owner: &str, field: &str, high: &str| {
            source[lo..hi] == clean[lo..hi]
                && declares(clean, part.opening, lo, &format!(
                    r"^[ \t]*struct\s*\{{\s*u8\s+{field}\s*;\s*\}}\s*{owner}\s*;"
                ))
                && super::loaded_byte_repairs::declarators(body, &cs(owner)).is_empty()
                && re(&format!(r"\}}[ \t\r\n]*{owner}\s*(?=[;=,)\[])")).find_all(body).len() == 1
                && super::narrow_store_repairs::declared(&part, &cs(high), lo, &header)
                    .is_some_and(|(kind, stars)| stars.is_empty() && (kind == cs("s16") || kind == cs("u16")))
                && [owner, high].into_iter().all(|local| unescaped(clean, body, &header, local))
                && !identifier.find_all(&clean[lo..hi]).iter()
                    .any(|token| macros.contains(&text(group(&clean[lo..hi], token, 0))))
        };
        for hit in finditer(&add, clean, part.opening + 1, part.end).into_iter().filter(|hit| {
            let (lo, hi) = span(hit, 0);
            let [owner, field, high] = [2, 3, 5].map(|i| text(group(clean, hit, i)));
            pure_operands(lo, hi, &owner, &field, &high)
        }).take(8) {
            // Both operands are reads of private scalars. Preserve the shift
            // and casts while offering the opposite operand order.
            let (lo, _) = span(&hit, 1);
            let (_, hi) = span(&hit, 4);
            let alpha = text(group(clean, &hit, 1));
            let shifted = text(group(clean, &hit, 4));
            output.push((cs(COMMUTE_ALPHA), edit(source, &[(lo, hi, cs(&format!("{shifted} + {alpha}")))])));
        }
        let scoped = re_m(&format!(concat!(
            r"^([ \t]*)\{{\r?\n",
            r"[ \t]*s32 ({id}) = (\(\(s32\) \(({id}) << 0x10\) >> 8\));\r?\n",
            r"[ \t]*({id})->ba = \(s16\) \(\2 \+ (({id})\.({id}))\);\r?\n",
            r"[ \t]*\}}(\r?\n)"
        ), id = IDENT));
        for hit in finditer(&scoped, clean, part.opening + 1, part.end).into_iter().filter(|hit| {
            let (lo, hi) = span(hit, 0);
            let [computed, high, out, owner, field] = [2, 4, 5, 7, 8].map(|i| text(group(clean, hit, i)));
            computed != high && computed != out && computed != owner
                && matches!(super::pattern_repairs::rstrip(&clean[..lo]).last(), Some(';' | '{' | '}'))
                && pure_operands(lo, hi, &owner, &field, &high)
        }).take(16) {
            // The block contains only a pure initializer and its single use.
            // Fold the initializer into the store in the other operand order.
            let (lo, hi) = span(&hit, 0);
            let [indent, high, out, alpha, newline] = [1, 3, 5, 6, 9].map(|i| text(group(clean, &hit, i)));
            let replacement = format!("{indent}{out}->ba = (s16) ({alpha} + {high});{newline}");
            output.push((cs(INLINE_ALPHA_ADD), edit(source, &[(lo, hi, cs(&replacement))])));
        }
    }
    output
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    if name != "reuse_mirrored_byte_store.variants" {
        return None;
    }
    Some(list(
        &variants(&text(a[0]), &text(a[1]), &text(a[2])),
        |(family, source)| tuple(&[s(family), s(source)]),
    ))
}

#[cfg(test)]
mod tests {
    const HEADER: &str = concat!(
        "typedef unsigned char u8;\n",
        "typedef signed short s16;\n",
        "typedef signed int s32;\n",
        "typedef unsigned int u32;\n",
    );
    const TRIANGLE_ALPHA_SOURCE: &str = r#"
extern s32 page;
extern s16 lastPage;
s32 render(s32 flag) {
    struct { u8 value; } first;
    struct { u8 value; } second;
    u32 firstAlpha;
    s16 secondAlpha;
    u8 lastAlpha;
    s32 bucket;
    if (flag == 0x60) {
        first.value = firstAlpha = lastAlpha = 0x98;
        bucket = (page + 1);
        lastPage = -1;
        second.value = 0x98;
        secondAlpha = (s16)second.value;
        if (bucket) {
            return first.value + lastAlpha;
        }
        return firstAlpha + secondAlpha;
    }
    return 0;
}
"#;

    fn triangle_alpha_proposals(input: &str, header: &str) -> Vec<(Text, Text)> {
        variants(&cs(input), &cs("render"), &cs(header))
            .into_iter().filter(|(family, _)| *family == cs(STAGE_TRIANGLE_ALPHA)).collect()
    }

    #[test]
    fn stages_the_scalar_source_before_the_triangle_alpha_byte() {
        let original = concat!(
            "        first.value = firstAlpha = lastAlpha = 0x98;\n",
            "        bucket = (page + 1);\n",
            "        lastPage = -1;\n",
            "        second.value = 0x98;\n",
            "        secondAlpha = (s16)second.value;\n",
        );
        let staged = concat!(
            "        secondAlpha = 0x98;\n",
            "        firstAlpha = 0x98;\n",
            "        first.value = 0x98;\n",
            "        second.value = (u8)secondAlpha;\n",
            "        lastAlpha = 0x98;\n",
            "        bucket = (page + 1);\n",
            "        lastPage = -1;\n",
        );
        let expected = TRIANGLE_ALPHA_SOURCE.replace(original, staged);
        assert_eq!(
            triangle_alpha_proposals(TRIANGLE_ALPHA_SOURCE, HEADER),
            vec![(cs(STAGE_TRIANGLE_ALPHA), cs(&expected))]
        );
    }

    #[test]
    fn stages_a_sibling_default_with_a_direct_bucket_load() {
        let before = "    if (flag == 0x60) {";
        let sibling = "    if (flag == 0x60) {\n        return 0;\n    } else {";
        let input = TRIANGLE_ALPHA_SOURCE.replace(before, sibling).replace("(page + 1)", "page");
        let direct = triangle_alpha_proposals(TRIANGLE_ALPHA_SOURCE, HEADER);
        let [(_, child)] = direct.as_slice() else { panic!("expected the original repair"); };
        let expected = text(child).replace(before, sibling).replace("(page + 1)", "page");
        assert_eq!(
            triangle_alpha_proposals(&input, HEADER),
            vec![(cs(STAGE_TRIANGLE_ALPHA), cs(&expected))]
        );
    }

    #[test]
    fn keeps_observable_or_ambiguous_triangle_alpha_assignments() {
        for (pattern, replacement) in [
            ("0x98", "0x100"),
            ("extern s16 lastPage;", "extern volatile s16 lastPage;"),
            ("extern s32 page;", "extern volatile s32 page;"),
            ("s16 secondAlpha;", "volatile s16 secondAlpha;"),
            ("u8 value; } second;", "volatile u8 value; } second;"),
            ("return firstAlpha + secondAlpha;", "return readAlpha(&secondAlpha);"),
            ("bucket = (page + 1);", "bucket = adjust(page);"),
            ("lastPage = -1;", "lastPage = secondAlpha;"),
            ("if (bucket) {", "second.value = 0x70;\n        if (bucket) {"),
        ] {
            let changed = TRIANGLE_ALPHA_SOURCE.replace(pattern, replacement);
            assert_ne!(TRIANGLE_ALPHA_SOURCE, changed, "{pattern}");
            assert!(triangle_alpha_proposals(&changed, HEADER).is_empty(), "{pattern}");
        }
        let header = format!("{HEADER}\n#define readAlpha(x) (*(volatile s16 *)&(x))\n");
        let changed = TRIANGLE_ALPHA_SOURCE.replace("return firstAlpha + secondAlpha;", "return readAlpha(secondAlpha);");
        assert!(triangle_alpha_proposals(&changed, &header).is_empty());
    }

    #[test]
    fn splits_a_bounded_default_into_independent_local_byte_stores() {
        let input = concat!(
            "void f(int fog, int mode) {\nu8 alphaA;\nu8 alphaB;\n",
            "struct { u8 value; } alphaC;\nstruct { u8 value; } alphaD;\n",
            "if (fog) {\nobserve(fog);\n} else if (mode != 0x60) {\n",
            "alphaA = alphaC.value = alphaB = alphaD.value = 0xB0;\n}\n}\n",
        );
        let header = cs("typedef unsigned char u8; typedef signed short s16;");
        let propose = |code: &str, context: &[char]| variants(&cs(code), &cs("f"), context)
            .into_iter().filter(|(family, _)| *family == cs(SPLIT_ALPHA)).collect::<Vec<_>>();
        let expected = input.replace("alphaA = alphaC.value = alphaB = alphaD.value = 0xB0;",
            "alphaA = 0xB0;\nalphaB = 0xB0;\nalphaC.value = 0xB0;\nalphaD.value = 0xB0;");
        assert_eq!(propose(input, &header), vec![(cs(SPLIT_ALPHA), cs(&expected))]);
        for change in [
            input.replace("0xB0","0x100"),
            input.replace("u8 alphaA;","volatile\nu8 alphaA;"),
            input.replace("u8 value; } alphaC;","volatile u8 value; } alphaC;"),
            input.replace("observe(fog);","observe(&alphaC);"),
            input.replace("alphaD.value =","alphaC.value ="),
        ] {
            assert!(propose(&change, &header).is_empty(), "{change}");
        }
        let context = cs("typedef unsigned char u8; typedef signed short s16;\n#define CAPTURE(x) observe(&(x))\n");
        assert!(propose(&input.replace("observe(fog);","CAPTURE(alphaC);"), &context).is_empty());
    }

    #[test]
    fn inlines_a_private_scoped_blue_sum_with_the_mirror_first() {
        let types = cs("typedef unsigned char u8; typedef unsigned short u16; typedef short s16; typedef int s32;");
        let source = concat!(
            "void draw(void) {\nstruct { u8 alpha; } mirror;\nu16 blue;\n",
            "mirror.alpha = 0x98;\nblue = 80;\n",
            "{\ns32 high = ((s32) (blue << 0x10) >> 8);\n",
            "vertex->ba = (s16) (high + mirror.alpha);\n}\n}\n",
        );
        let candidates = |code: &str| {
            variants(&cs(code), &cs("draw"), &types).into_iter()
                .filter(|(family, _)| *family == cs(INLINE_ALPHA_ADD)).collect::<Vec<_>>()
        };
        let expected = source.replace(
            "{\ns32 high = ((s32) (blue << 0x10) >> 8);\nvertex->ba = (s16) (high + mirror.alpha);\n}\n",
            "vertex->ba = (s16) (mirror.alpha + ((s32) (blue << 0x10) >> 8));\n",
        );
        assert_eq!(candidates(source), vec![(cs(INLINE_ALPHA_ADD), cs(&expected))]);
        for code in [
            source.replace("blue = 80;\n{", "blue = 80;\nif (ready)\n{"),
            source.replace("u16 blue;", "volatile u16 blue;"),
            source.replace("blue = 80;", "blue = 80;\nobserve(&mirror);"),
            source.replace("s32 high = ((s32) (blue", "s32 high = ((s32) (high"),
        ] {
            assert!(candidates(&code).is_empty(), "{code}");
        }
    }

    #[test]
    fn offers_shifted_blue_first_when_adding_a_private_mirrored_alpha() {
        let types = cs("typedef unsigned char u8; typedef unsigned short u16; typedef short s16; typedef int s32;");
        let source = concat!(
            "void draw(void) {\nstruct { u8 alpha; } mirror;\nu16 blue;\n",
            "mirror.alpha = 0x98;\nblue = 80;\n",
            "vertex->ba = (s16) (mirror.alpha + ((s32) (blue << 0x10) >> 8));\n}\n",
        );
        let candidates = |code: &str| {
            variants(&cs(code), &cs("draw"), &types).into_iter()
                .filter(|(family, _)| *family == cs(COMMUTE_ALPHA)).collect::<Vec<_>>()
        };
        let expected = source.replace(
            "mirror.alpha + ((s32) (blue << 0x10) >> 8)",
            "((s32) (blue << 0x10) >> 8) + mirror.alpha",
        );
        assert_eq!(candidates(source), vec![(cs(COMMUTE_ALPHA), cs(&expected))]);
        for code in [
            source.replace("u16 blue;", "volatile u16 blue;"),
            source.replace("blue << 0x10", "modify(blue) << 0x10"),
            source.replace("mirror.alpha = 0x98;", "mirror.alpha = 0x98;\nobserve(&mirror);"),
            source.replace("u8 alpha;", "volatile u8 alpha;"),
        ] {
            assert!(candidates(&code).is_empty(), "{code}");
        }
    }

    #[test]
    fn chains_independent_mirrored_alpha_defaults_without_moving_packet_operations() {
        let header = cs("typedef unsigned char u8; typedef signed short s16; typedef unsigned int u32;");
        let initial = "alpha = 0x98;\nmirror.value = alpha;\npage = (globalPage + 1);\nmarker = -1;\nthird = 0x98;\n";
        let source = format!(
            "void draw(int mode) {{\nstruct {{ u8 value; }} mirror;\nu32 alpha;\nu8 third;\nint page;\n\
             if (mode) {{\n{initial}consume(page);\n}} else {{\n{initial}consume(page);\n}}\n}}\n"
        );
        let candidates = |code: &str| {
            variants(&cs(code), &cs("draw"), &header).into_iter()
                .filter(|(family, _)| *family == cs(CHAIN_ALPHA)).collect::<Vec<_>>()
        };
        let moved = "mirror.value = alpha = third = 0x98;\npage = (globalPage + 1);\nmarker = -1;\n";
        let result = candidates(&source);
        assert_eq!(result.len(), 3);
        assert_eq!(result[0], (cs(CHAIN_ALPHA), cs(&source.replace(initial, moved))));
        for code in [
            source.replace("globalPage + 1", "third + 1"),
            source.replace("u8 third;", "volatile u8 third;"),
            source.replace("consume(page);", "consume(&mirror);"),
            source.replace("0x98", "0x100"),
        ] {
            assert!(candidates(&code).is_empty(), "{code}");
        }
    }

    #[test]
    fn exchanges_equal_defaults_before_resampling_the_first_overlay_alpha() {
        let header = cs("typedef unsigned char u8; typedef unsigned int u32; typedef short s16; typedef int s32;");
        let code = concat!(
            "void draw(int mode) {\nu32 alpha;\ns16 next;\n",
            "struct { u8 low; } first;\nstruct { u8 low; } second;\n",
            "{\nif (mode == 1) {\nfirst.low = 0x80;\nalpha = first.low;\nnext = 0x80;\nsecond.low = next;\n",
            "packet();\n} else {\nfirst.low = 0x80;\nalpha = first.low;\nnext = 0x80;\nsecond.low = next;\n",
            "other_packet();\n}\n",
            "out->ba = (s16) (first.low + ((s32) (blue << 0x10) >> 8));\n",
            "out++;\n*(s16 *)out = x;\nout->y = y;\n",
            "out->ba = (s16) (second.low + ((s32) (green << 0x10) >> 8));\n}\n",
            "if (fog != 0) {\n{\nfirst.low = table[index];\n}\n",
            "second.low = table[index + 1];\nalpha = first.low;\nnext = second.low;\n}\n",
            "out->ba = (s16) (alpha + ((s32) (blue << 0x10) >> 8));\n}\n",
        );
        let expected = code.replace("second.low + ((s32)", "alpha + ((s32)")
            .replace("alpha + ((s32) (blue << 0x10) >> 8)", "((s32) (blue << 0x10) >> 8) + first.low");
        let candidates = |source: &str| paired_passes(&cs(source), &cs("draw"), &header);
        assert_eq!(candidates(code), vec![(cs(PAIRED_PASSES), cs(&expected))]);
        let macro_header = [header.as_slice(), &cs("\n#define SAVE(value) capture(&(value))\n")].concat();
        assert!(paired_passes(&cs(&code.replace("packet();", "SAVE(alpha);")), &cs("draw"), &macro_header).is_empty());
        for changed in [
            code.replacen("next = 0x80;", "next = 0x90;", 1),
            code.replace("next = second.low;", "next = second.low;\nalpha = 12;"),
            code.replace("second.low = table[index + 1];", "second.low = table[index + 1];\ngoto publish;")
                .replace("out->ba = (s16) (alpha", "publish:;\nout->ba = (s16) (alpha"),
            code.replace("packet();", "packet(&alpha);"),
            code.replace("{\nif (mode", "if (enabled) {\nif (mode"),
            code.replace("if (fog != 0) {", "if (fog != 0) {\nif (skip) {"),
        ] {
            assert!(candidates(&changed).is_empty(), "{changed}");
        }
    }

    use super::*;

    #[test]
    fn reads_a_scalar_first_mirror_after_both_packet_branches() {
        let source = concat!(
            "void draw(int mode) {\nu32 alpha;\nstruct { u8 low; } saved;\n",
            "if (mode == 1) {\nalpha = 0x98;\nsaved.low = alpha;\n",
            "if (publish()) {\ngoto render;\n}\nrender:\npublish();\n",
            "} else {\nalpha = 0x98;\nsaved.low = alpha;\npublish();\n}\n",
            "vertex->ba = (s16) (alpha + blue);\n",
            "alpha = fog();\nsaved.low = alpha;\nvertex->ba = (s16) (alpha + overlay);\n}\n",
        );
        let types = cs("typedef unsigned char u8; typedef signed short s16; typedef unsigned int u32;");
        let children = |code: &str| {
            variants(&cs(code), &cs("draw"), &types).into_iter()
                .filter(|(family, _)| *family == cs(SCALAR_FIRST_READ)).collect::<Vec<_>>()
        };
        let expected = source.replace("alpha + blue", "saved.low + blue");
        assert_eq!(children(source), vec![(cs(SCALAR_FIRST_READ), cs(&expected))]);
        for changed in [
            source.replacen("alpha = 0x98;", "alpha = 0x97;", 1),
            source.replace("vertex->ba = (s16) (alpha + blue);", "saved.low = fog();\nvertex->ba = (s16) (alpha + blue);"),
            source.replace("if (mode == 1) {", "goto render;\nif (mode == 1) {"),
        ] {
            assert!(children(&changed).is_empty(), "{changed}");
        }
    }

    #[test]
    fn reads_a_byte_first_mirror_before_the_overlay_changes_it() {
        let code = "void draw(int mode) {
u32 alpha;
struct { u8 low; } saved;
if (mode == 1) {
saved.low = 0x98;
alpha = saved.low;
if (publish()) {
goto render;
}
render:
publish();
} else {
saved.low = 0x98;
alpha = saved.low;
publish();
}
vertex->ba = (s16) (alpha + blue);
alpha = fog();
saved.low = alpha;
vertex->ba = (s16) (alpha + overlay);
}";
        let types = cs("typedef unsigned char u8; typedef signed short s16; typedef unsigned int u32;");
        let children = |source: &str| {
            variants(&cs(source), &cs("draw"), &types)
                .into_iter()
                .filter(|(family, _)| *family == cs(FAMILY))
                .map(|(_, child)| child)
                .collect::<Vec<_>>()
        };
        assert_eq!(children(code), vec![cs(&code.replace("alpha + blue", "saved.low + blue"))]);
        for invalid in [
            code.replacen("0x98", "0x80", 1),
            code.replace("vertex->ba = (s16) (alpha + blue);",
                "saved.low = fog();\nvertex->ba = (s16) (alpha + blue);"),
            code.replace("if (mode == 1)", "if (publish()) goto render;\nif (mode == 1)"),
        ] {
            assert!(children(&invalid).is_empty());
        }
    }

    #[test]
    fn stages_the_same_private_mirror_in_both_peer_arms() {
        let pair = "alpha = 0x98;\nsaved.low = alpha;\n";
        let head = "void draw(int mode) {\nu32 alpha;\nstruct { u8 low; } saved;\n";
        let then_setup = "slot = (selected + 1);\nstate = -1;\nother = 0x98;\nbackup.low = other;\n";
        let else_setup = "slot = selected;\nstate = -1;\nother = 0x98;\nbackup.low = other;\n";
        let make = |then_arm: &str, else_arm: &str| format!(
            "{head}if (mode == 1) {{\n{then_arm}if (slot) {{\npublish();\n}}\n}} else {{\n\
             {else_arm}if (slot) {{\npublish();\n}}\n}}\n}}\n"
        );
        let code = make(&format!("{pair}{then_setup}"), &format!("{pair}{else_setup}"));
        let expected = make(&format!("{then_setup}{pair}"), &format!("{else_setup}{pair}"));
        let types = cs("typedef unsigned char u8; typedef signed short s16; typedef unsigned int u32;");
        let staged = |source: &str, header: &[char]| {
            variants(&cs(source), &cs("draw"), header).into_iter()
                .filter(|(family, _)| *family == cs(STAGE_PEERS))
                .map(|(_, child)| child)
                .collect::<Vec<_>>()
        };
        assert_eq!(staged(&code, &types), vec![cs(&expected)]);
        assert!(staged(&code.replace("state = -1;", "state = alpha;"), &types).is_empty());
        assert!(staged(&code.replace("publish();", "publish(&saved);"), &types).is_empty());
        assert!(staged(&code.replace("other = 0x98;", "other = 0x98; /* busy */"), &types).is_empty());
        let macro_header = types.iter().chain(&cs("\n#define SETUP slot")).copied().collect::<Vec<_>>();
        assert!(staged(&code.replace("slot = ", "SETUP = "), &macro_header).is_empty());
        let volatile_scalar = cs("typedef unsigned char u8; typedef signed short s16; typedef volatile unsigned int u32;");
        assert!(staged(&code, &volatile_scalar).is_empty());
        let different = make(&format!("{pair}{then_setup}"),
            &format!("{}{else_setup}", pair.replace("0x98", "0x80")));
        assert!(staged(&different, &types).is_empty());
    }

    #[test]
    fn advances_a_signed_mirror_in_one_peer_arm_at_a_time() {
        let run = "other = 0x98;\nalpha = 0x98;\nsaved.low = alpha;\n";
        let earlier = "alpha = 0x98;\nsaved.low = alpha;\nother = 0x98;\n";
        let code = format!(
            "void draw(int mode) {{\nu8 other;\ns16 alpha;\nstruct {{ u8 low; }} saved;\n\
             if (mode == 1) {{\n{run}publish();\n}} else {{\n{run}compose();\n}}\n}}"
        );
        let types = cs("typedef unsigned char u8; typedef signed short s16;");
        let staged = |source: &str| {
            variants(&cs(source), &cs("draw"), &types).into_iter()
                .filter(|(family, _)| *family == cs(STAGE_PEERS))
                .map(|(_, child)| child)
                .collect::<Vec<_>>()
        };
        let children = staged(&code);
        assert_eq!(children, vec![
            cs(&code.replacen(run, earlier, 1)),
            cs(&code.replace(&format!("{run}compose();"), &format!("{earlier}compose();"))),
        ]);
        assert!(staged(&code.replace("u8 other;", "volatile u8 other;")).is_empty());
        assert!(staged(&code.replace("publish();", "publish(&other);")).is_empty());
        assert!(staged(&code.replace("other = 0x98;", "other = 0x99;")).is_empty());
    }

    #[test]
    fn can_swap_a_byte_record_with_one_independent_scalar_in_selected_arms() {
        let run = concat!(
            "first = 0xB0;\nsecond = 0xB0;\n",
            "primary.low = 0xB0;\nsecondary.low = 0xB0;\n",
        );
        let swapped = run.replace(
            "second = 0xB0;\nprimary.low = 0xB0;",
            "primary.low = 0xB0;\nsecond = 0xB0;",
        );
        let mut code = concat!(
            "void draw(int mode) {\nu8 first;\nu8 second;\n",
            "struct { u8 low; } primary;\nstruct { u8 low; } secondary;\n",
        ).to_owned();
        for arm in 0..3 {
            code.push_str(&format!("if (mode == {arm}) {{\nrender();\n}} else if (mode != {arm}) {{\n{run}}}\n"));
        }
        code.push_str("}\n");
        let types = cs("typedef unsigned char u8; typedef short s16;");
        let children = |source: &str| {
            variants(&cs(source), &cs("draw"), &types).into_iter()
                .filter(|(family, _)| *family == cs(ORDER_DEFAULTS))
                .map(|(_, child)| child)
                .collect::<Vec<_>>()
        };
        let mut expected = code.replacen(
            &format!("else if (mode != 1) {{\n{run}"),
            &format!("else if (mode != 1) {{\n{swapped}"), 1,
        );
        expected = expected.replacen(
            &format!("else if (mode != 2) {{\n{run}"),
            &format!("else if (mode != 2) {{\n{swapped}"), 1,
        );
        assert!(children(&code).contains(&cs(&expected)));
        assert!(children(&code.replace("u8 second;", "volatile u8 second;")).is_empty());
        assert!(children(&code.replace("render();", "observe(&primary);")).is_empty());
        assert!(children(&code.replace("primary.low = 0xB0;", "primary.low = 0x98;")).is_empty());
    }

    #[test]
    fn swaps_interleaved_scalar_and_record_defaults() {
        let source = concat!(
            "void draw(int mode) {\nu8 third;\nu8 fourth;\n",
            "struct { u8 low; } first;\nstruct { u8 low; } second;\n",
            "if (mode) {\nrender();\n} else if (mode != 0x60) {\n",
            "second.low = 0xB0;\nthird = 0xB0;\nfourth = 0xB0;\nfirst.low = 0xB0;\n",
            "}\n}\n",
        );
        let types = cs("typedef unsigned char u8; typedef short s16;");
        let children = |source: &str| {
            variants(&cs(source), &cs("draw"), &types).into_iter()
                .filter(|(family, _)| *family == cs(ORDER_DEFAULTS))
                .map(|(_, child)| child)
                .collect::<Vec<_>>()
        };
        assert_eq!(children(source), [cs(&source.replace(
            "second.low = 0xB0;\nthird = 0xB0;\nfourth = 0xB0;",
            "fourth = 0xB0;\nthird = 0xB0;\nsecond.low = 0xB0;",
        ))]);
        let alternating = source.replace(
            "second.low = 0xB0;\nthird = 0xB0;\nfourth = 0xB0;",
            "third = 0xB0;\nsecond.low = 0xB0;\nfourth = 0xB0;",
        );
        assert_eq!(children(&alternating), [cs(&alternating.replace(
            "second.low = 0xB0;\nfourth = 0xB0;",
            "fourth = 0xB0;\nsecond.low = 0xB0;",
        ))]);
        assert!(children(&source.replace("u8 fourth;", "volatile u8 fourth;")).is_empty());
        assert!(children(&source.replace("render();", "observe(&second);")).is_empty());
        assert!(children(&source.replace("third = 0xB0;", "third = 0x98;")).is_empty());
    }

    #[test]
    fn exchanges_the_first_mirrored_alpha_with_the_later_vertex_default() {
        let types = concat!(
            "typedef unsigned char u8;\ntypedef short s16;\ntypedef unsigned int u32;\n",
            "extern s16 reset;\n",
        );
        let source = concat!(
            "void draw(int mode) {\nu8 fourth;\nu8 opacity;\ns16 middle;\nu32 first;\n",
            "struct { u8 value; } middleAlpha;\nstruct { u8 value; } firstAlpha;\n",
            "if (mode == 0x60) {\n",
            "fourth = 0x98;\nreset = -1;\nmiddle = 0x98;\nmiddleAlpha.value = middle;\n",
            "opacity = 0x98;\nfirst = 0x98;\nfirstAlpha.value = first;\n",
            "result = firstAlpha.value + fourth;\n}\n}\n",
        );
        let expected = source
            .replace("fourth = 0x98;\nreset", "first = 0x98;\nfirstAlpha.value = first;\nreset")
            .replace("opacity = 0x98;\nfirst = 0x98;\nfirstAlpha.value = first;",
                "opacity = 0x98;\nfourth = 0x98;");
        let propose = |source: &str, header: &str| {
            variants(&cs(source), &cs("draw"), &cs(header)).into_iter()
                .filter_map(|(family, child)| (family == cs(ORDER_BASE_DEFAULTS)).then_some(child))
                .collect::<Vec<_>>()
        };
        assert_eq!(propose(source, types), [cs(&expected)]);
        for changed in [
            source.replace("result = firstAlpha.value + fourth;", "observe(&firstAlpha);"),
            source.replace("u8 fourth;", "volatile u8 fourth;"),
            source.replace("firstAlpha.value = first;", "firstAlpha.value = middle;"),
            source.replace("reset = -1;", "observe(fourth);\nreset = -1;"),
        ] {
            assert!(propose(&changed, types).is_empty(), "{changed}");
        }
        assert!(propose(source, &format!("{types}\n#define value read()")).is_empty());
    }

    #[test]
    fn stages_a_bounded_default_after_independent_setup() {
        let code = concat!(
            "void draw(int mode) {\ns16 alpha;\nstruct { u8 low; } saved;\n",
            "if (mode == 1) {\nalpha = 0x98;\nsaved.low = alpha;\n",
            "slot = (selected + 1);\nstate = -1;\nother = 0x98;\n",
            "if (ready) {\nout = alpha + saved.low;\n}\n",
            "} else {\nout = 0;\n}\n}\n",
        );
        let types = "typedef unsigned char u8;\ntypedef signed short s16;\n";
        let staged = |source: &str, header: &str| {
            variants(&cs(source), &cs("draw"), &cs(header))
                .into_iter()
                .filter(|(family, _)| *family == cs(STAGE))
                .map(|(_, child)| child)
                .collect::<Vec<_>>()
        };
        let expected = code.replace("alpha = 0x98;\nsaved.low = alpha;\n", "").replace(
            "if (ready)", "saved.low = 0x98;\nalpha = (s16)saved.low;\nif (ready)",
        );
        let scalar_first = code.replace("alpha = 0x98;\nsaved.low = alpha;\n", "").replace(
            "if (ready)", "alpha = 0x98;\nsaved.low = alpha;\nif (ready)",
        );
        assert_eq!(staged(code, types), vec![cs(&expected), cs(&scalar_first)]);
        assert_eq!(
            staged(&code.replace('\n', "\r\n"), types),
            [&expected, &scalar_first].map(|child| cs(&child.replace('\n', "\r\n"))),
        );
        let four = |source: &str| source.replace("state = -1;", "state = -1;\nextra = 0;");
        assert_eq!(
            staged(&four(code), types),
            [&expected, &scalar_first].map(|child| cs(&four(child))),
        );
        for unsafe_source in [
            code.replace("alpha = 0x98", "alpha = 0x198"),
            code.replace("slot = (selected + 1);", "slot = alpha;"),
            code.replace("slot = (selected + 1);", "slot = read_slot();"),
            code.replace("state = -1;", "entry: state = -1;"),
            code.replace("if (mode == 1)", "capture(&saved);\nif (mode == 1)"),
            code.replace("s16 alpha;", "volatile s16 alpha;"),
            code.replace("saved.low = alpha;", "saved.low = alpha; /* Set opacity. */"),
        ] {
            assert!(staged(&unsafe_source, types).is_empty(), "{unsafe_source}");
        }
        assert!(staged(code, &format!("{types}#define state global_state\n")).is_empty());
    }

    #[test]
    fn widens_an_unescaped_byte_value_mirrored_into_an_output_record() {
        let code = concat!(
            "void draw(int i) {\nu8 alpha;\nstruct { u8 low; } saved;\n",
            "{\nu8 *values = source;\nalpha = values[i];\nsaved.low = alpha;\n",
            "out->ba = (s16)(high + alpha);\n}
",
            "alpha = 0x98;\nsaved.low = alpha;\nout->ba = (s16)(alpha + high);\n}
",
        );
        let header = cs("typedef unsigned char u8;\ntypedef signed short s16;");
        let widened = |source: &str| {
            variants(&cs(source), &cs("draw"), &header)
                .into_iter()
                .filter(|(family, _)| *family == cs(WIDEN))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            widened(code),
            vec![(cs(WIDEN), cs(&code.replace("u8 alpha;", "s16 alpha;")))]
        );
        let nested = code.replace(
            "alpha = values[i];", "do {\nalpha = values[i];\n} while (0);",
        ).replace(
            "alpha = 0x98;", "alpha = 0x80;\nsaved.low = alpha;\nalpha = 0x98;",
        );
        assert_eq!(widened(&nested), vec![(cs(WIDEN), cs(&nested.replace("u8 alpha;", "s16 alpha;")))]);
        assert!(widened(&nested.replace(
            "do {\nalpha = values[i];", "do {\ns16 *values = other;\nalpha = values[i];",
        )).is_empty());
        for unsafe_source in [
            code.replace("0x98", "0x198"),
            code.replace("u8 *values", "s16 *values"),
            code.replace("high + alpha", "sizeof(alpha) + alpha"),
            code.replace("saved.low = alpha;", "saved.low = alpha;\nconsume(&alpha);"),
        ] {
            assert!(widened(&unsafe_source).is_empty());
        }
    }

    const SOURCE: &str = "void draw(s32 mode) {
    u8 alpha;
    struct { u8 value; } saved;
    if (mode == 1) {
        left = 4;
        alpha = 0x98;
        saved.value = alpha;
        project();
    } else {
        right = 3;
        alpha = 0x98;
        saved.value = alpha;
        prepare();
    }
    out->ba = (s16) (alpha + blue);
    if (fogged()) {
        alpha = fog[index];
        saved.value = alpha;
    }
    second->ba = (s16) (alpha + fadedBlue);
}";

    #[test]
    fn reuses_the_copy_after_initialization_and_a_conditional_update() {
        let variants = variants(&cs(SOURCE), &cs("draw"), &[]);
        assert_eq!(variants.len(), 1);
        let rendered = text(&variants[0].1);
        assert!(rendered.contains("out->ba = (s16) (saved.value + blue)"));
        assert!(rendered.contains("second->ba = (s16) (saved.value + fadedBlue)"));
    }

    #[test]
    fn tries_each_vertex_run_independently() {
        let paired = SOURCE
            .replace(
                "    if (fogged())",
                "    out2->ba = (s16) (1 + blue);\n    if (fogged())",
            )
            .replace(
                "    second->ba",
                "    second2->ba = (s16) (1 + fadedBlue);\n    second->ba",
            );
        let children = variants(&cs(&paired), &cs("draw"), &[]);
        let first = paired.replace("alpha + blue", "saved.value + blue");
        let second = paired.replace("alpha + fadedBlue", "saved.value + fadedBlue");
        assert!(children.iter().any(|(_, child)| *child == cs(&first)));
        assert!(children.iter().any(|(_, child)| *child == cs(&second)));
    }

    #[test]
    fn checks_each_assignment_to_a_wide_mirror_source() {
        let source = SOURCE.replace("u8 alpha;", "u32 alpha;").replace(
            "alpha = fog[index];",
            "u8 *fogBytes = (u8 *)fog;\n        alpha = fogBytes[index];",
        );
        let header = cs("typedef unsigned char u8;\ntypedef unsigned int u32;");
        let expected = source
            .replace("alpha + blue", "saved.value + blue")
            .replace("alpha + fadedBlue", "saved.value + fadedBlue");
        assert!(variants(&cs(&source), &cs("draw"), &header)
            .iter()
            .any(|(_, child)| *child == cs(&expected)));
        for rejected in [
            source.replace("alpha = fogBytes[index];", "alpha = 0x100;"),
            source.replace("u8 *fogBytes", "u16 *fogBytes"),
        ] {
            assert!(variants(&cs(&rejected), &cs("draw"), &header).is_empty());
        }
    }

    #[test]
    fn rejects_unpaired_updates_or_an_entry_that_skips_initialization() {
        for source in [
            SOURCE
                .replace("        right = 3;", "        if (stale) goto skip;")
                .replace("        prepare();", "    skip:\n        prepare();"),
            SOURCE.replace("    if (mode", "    if (outer())\n    if (mode"),
            SOURCE.replace("        prepare();", "        prepare(&saved);"),
            SOURCE.replace("    if (fogged()) {", "    alpha = 1;\n    if (fogged()) {"),
            SOURCE
                .replace("    if (mode", "    if (skip) goto after;\n    if (mode")
                .replace("    out->ba", "after:\n    out->ba"),
            SOURCE.replace(
                "        saved.value = alpha;\n        prepare();",
                "        prepare();",
            ),
        ] {
            assert!(variants(&cs(&source), &cs("draw"), &[]).is_empty());
        }
    }

    #[test]
    fn initializes_the_byte_before_widening_either_branch_default() {
        let source = SOURCE.replace("u8 alpha;", "u32 alpha;")
            .replace("alpha = fog[index];", "u8 *fogBytes = (u8 *)fog;\n        alpha = fogBytes[index];")
            .replace("    if (fogged())", "    mid->ba = (s16) (alpha + blue);\n    if (fogged())")
            .replace("    second->ba", "    last->ba = (s16) (alpha + blue);\n    second->ba");
        let header = cs("typedef unsigned char u8;\ntypedef unsigned int u32;");
        let children = variants(&cs(&source), &cs("draw"), &header);
        let expected = source.replace("alpha = 0x98;\n        saved.value = alpha;", "saved.value = 0x98;\n        alpha = saved.value;");
        assert!(children.iter().any(|(family, child)| *family == cs(INITIALIZE) && *child == cs(&expected)));
        let outside_byte_range = source.replace("0x98", "0x100");
        assert!(variants(&cs(&outside_byte_range), &cs("draw"), &header)
            .iter().all(|(family, _)| *family != cs(INITIALIZE)));
    }


    #[test]
    fn lets_the_judge_reverse_one_branch_of_a_byte_first_default() {
        let source = SOURCE.replace("u8 alpha;", "u32 alpha;")
            .replace("alpha = 0x98;\n        saved.value = alpha;", "saved.value = 0x98;\n        alpha = saved.value;")
            .replace("    if (fogged())", "    mid->ba = (s16) (alpha + blue);\n    if (fogged())")
            .replace("    second->ba", "    last->ba = (s16) (alpha + blue);\n    second->ba");
        let header = cs("typedef unsigned char u8;\ntypedef unsigned int u32;");
        let candidates = variants(&cs(&source), &cs("draw"), &header);
        let restored: Vec<_> = candidates.iter().filter(|(family, _)| *family == cs(RESTORE)).collect();
        assert_eq!(restored.len(), 2);
        for (_, child) in restored {
            assert_eq!(text(child).matches("alpha = 0x98;").count(), 1);
            assert_eq!(text(child).matches("saved.value = 0x98;").count(), 1);
        }
    }

}
