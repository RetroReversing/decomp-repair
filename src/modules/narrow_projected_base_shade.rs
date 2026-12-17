//! Give the base draw its own unsigned halfword for an already truncated RGB565 component.
use super::c_scan::enclosing_block;
use super::case_temporary_repairs::{depth_at, switches};
use super::integer_abi::scalar;
use super::integer_repair_support::{
    address_taken, edit, member_or_goto_before, view, Decl, View, IDENT,
};
use super::local_flow::{analyze, Flow};
use super::paired_case_shade_lifetimes::arms;
use super::pattern_repairs::{close, contains, finditer, group, re, re_m, span};
use super::{cs, RustRepairMeta};
use crate::pyre::Regex;

type Text = Vec<char>;
const FAMILY: &str = "narrow_projected_base_shade";
const TRIANGLE_RED_TEXTURE: &str = "exchange_triangle_red_and_texture_halfwords";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY, TRIANGLE_RED_TEXTURE],
    needs: &["source", "name", "header"],
    order: 114,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

pub(super) fn arm_flow(arm: &[char], name: &[char]) -> Option<(Flow, usize)> {
    let mut code = cs("void shade_arm(void) {\ns32 ");
    let name_start = code.len();
    code.extend_from_slice(name);
    let declaration = Decl {
        start: name_start - 4,
        end: code.len() + 1,
        type_span: (name_start - 4, name_start - 1),
        name_span: (name_start, code.len()),
    };
    code.extend(cs(";\nswitch ("));
    let selector = code.len();
    code.extend(cs("0) { case 0:\n"));
    let offset = code.len();
    code.extend_from_slice(arm);
    code.extend(cs("\n} }\n"));
    let flow = analyze(&code, &cs("shade_arm"), Some(&[declaration]), true)?;
    flow.dead(name, selector).then_some((flow, offset))
}

pub(super) fn confines_live_range(flow: &Flow, variable: &[char], first: usize, end: usize) -> bool {
    let contains = |at| first <= at && at < end;
    let Some(entry) = flow
        .nodes
        .iter()
        .filter(|n| contains(n.start))
        .map(|n| n.start)
        .min()
    else {
        return false;
    };
    flow.dead(variable, entry)
        && flow.nodes.iter().all(|node| {
            node.successors.iter().all(|&successor| {
                let next = &flow.nodes[successor];
                match (contains(node.start), contains(next.start)) {
                    (false, true) => next.start == entry,
                    (true, false) => !next.live.contains(variable),
                    _ => true,
                }
            })
        })
}

// Every spelling outside the declaring scope must belong to an arm that
// assigns the outer carrier before reading it. A leading arm-local shadow
// takes the name out of scope for its entire compound.
pub(super) fn independent_arms(
    part: &View,
    ranges: &[(usize, usize)],
    name: &[char],
    outer: usize,
    word: &Regex,
    declarations: &Regex,
) -> bool {
    let clean = &part.clean;
    finditer(word, clean, part.opening + 1, part.end)
        .iter()
        .all(|hit| {
            let (pos, _) = span(hit, 0);
            pos == outer || ranges.iter().any(|&(start, end)| start <= pos && pos < end)
        })
        && ranges.iter().all(|&(start, end)| {
            let arm = &clean[start..end];
            if word.search(arm, 0).is_none() {
                return true;
            }
            let binding = declarations.find_all(arm);
            match binding.as_slice() {
                [] => arm_flow(arm, name).is_some_and(|(flow, _)| {
                    flow.labels.iter().all(|(label, _)| {
                        let label: String = label.iter().collect();
                        let jump = re(&format!(r"\bgoto\s+{label}\b|&&\s*{label}\b"));
                        jump.search(&clean[..start], 0).is_none()
                            && jump.search(&clean[end..], 0).is_none()
                    })
                }),
                [local] if arm.first() == Some(&'{') => {
                    let pos = span(local, 0).0;
                    let prefix = &arm[1..pos];
                    prefix.iter().all(|c| c.is_whitespace())
                        && close(arm, 0, '{', '}')
                            .is_some_and(|block_end| word.search(&arm[block_end..], 0).is_none())
                }
                _ => false,
            }
        })
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    if !contains(source, "0xF800") || !contains(source, "M2C_FIELD(") {
        return vec![];
    }
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let context = [
        super::csource::blank(header),
        cs("\n"),
        clean[..part.opening].to_vec(),
    ]
    .concat();
    if contains(&context, "##")
        || re_m(r"^[ \t]*#[ \t]*include\b").search(&context, 0).is_some()
        || re(r"\btypedef\b[^;{}]*\bvolatile\b[^;{}]*\b(?:u16|s16|s32)\s*;")
            .search(&context, 0).is_some()
        || re_m(r"^[ \t]*#|\bgoto\s*\*|\btypedef\b|\b(?:asm|__asm__|setjmp|_setjmp|sigsetjmp|longjmp)\b")
            .search(part.body(), 0).is_some()
        || [("u16", 16, false), ("s16", 16, true), ("s32", 32, true)].into_iter()
            .any(|(ty, bits, signed)| {
                scalar(&cs(ty), &context, Some(&cs("mips")), &[]) != Some((bits, signed))
            })
    {
        return vec![];
    }

    let lead = re_m(&format!(
        concat!(
            r"^([ \t]*)({i}) = M2C_FIELD\([^;\r\n]+,\s*u16\s*\*,\s*6\);\r?\n",
            r"(?:[ \t]*{i} = M2C_FIELD\([^;\r\n]+,\s*u16\s*\*,\s*6\);\r?\n){{3}}",
            r"[ \t]*({i}) = \(u32\) \(\2 & 0xF800\) >> 8;\r?\n",
            r"[ \t]*({i}) = \(u16\) \3;",
        ),
        i = IDENT
    ));
    let declaration_in_region = re_m(&format!(
        r"^[ \t]*(?!(?:goto|return|case|if|else|while|for|switch|do)\b)(?:{IDENT}[ \t]+)+(?:[* \t]*(?:{IDENT}|\([ \t*]*{IDENT})[ \t]*(?:[;,=\[]|\))|\{{)"
    ));
    let overlay = re_m(&format!(r"^[ \t]*if \({IDENT} != 0x60\) \{{"));
    let finish = re(&format!(r"\b{IDENT}\+\+;[ \t]*\r?\n[ \t]*\Z"));
    let bounded_assignment = re(&format!(
        r"^[ \t]*=(?!=)[ \t]*(?:\(u16\)[ \t]*{IDENT}|0xFF);"
    ));
    let pack = re(r"^[ \t]*<<[ \t]*0x10\)[ \t]*>>[ \t]*8\b");
    let signed = re(r"\(s16\)[ \t]*\Z");
    let scale = re(&format!(r"^[ \t]*\*[ \t]*{IDENT}\)[ \t]*/[ \t]*4096;"));
    let declaration = re_m(&format!(r"^[ \t]*s32[ \t]+({IDENT});"));
    let definitions = re_m(r"^[ \t]*#[ \t]*define\b(?:[^\r\n\\]|\\[^\r\n]|\\\r?\n)*");
    let unsafe_macro = |word: &Regex| {
        definitions.find_all(&context).iter().any(|hit| {
            let definition = group(&context, hit, 0);
            word.search(definition, 0).is_some()
                || re(r"\b(?:goto|break|continue|return|case|setjmp|longjmp)\b")
                    .search(definition, 0)
                    .is_some()
        })
    };

    let triangle_exchanges = exchange_triangle_red_texture(source, &part, &context);
    let mut proposals = Vec::new();
    for (switch, end) in switches(clean, part.opening, part.end) {
        let Some(ranges) = arms(clean, switch, end) else {
            continue;
        };
        for &(arm_start, arm_end) in &ranges {
            for hit in finditer(&lead, clean, arm_start, arm_end) {
                let (lo, first_write) = span(&hit, 0);
                let name = group(clean, &hit, 4);
                let spelling: String = name.iter().collect();
                let word = re(&format!(r"\b{spelling}\b"));
                let declaration_like = re(&format!(
                    r"\b{IDENT}(?:[ \t]+|\s*\*+\s*)(?:\([ \t*]*)*{spelling}\b[ \t]*(?=[,;=)\[])"
                ));
                let outer: Vec<_> = finditer(&declaration, clean, part.opening + 1, switch)
                    .into_iter()
                    .filter(|d| group(clean, d, 1) == name)
                    .collect();
                let [outer] = outer.as_slice() else {
                    continue;
                };
                let outer_start = span(outer, 0).0;
                if depth_at(clean, part.opening + 1, outer_start) != 0
                    || address_taken(part.body(), name)
                    || unsafe_macro(&word)
                {
                    continue;
                }
                let Some(next) = finditer(&overlay, clean, first_write, arm_end)
                    .into_iter()
                    .next()
                else {
                    continue;
                };
                let hi = span(&next, 0).0;
                let block = enclosing_block(clean, lo as isize, arm_start as isize);
                if block.is_none()
                    || block != enclosing_block(clean, hi as isize, arm_start as isize)
                    || finish.search(&clean[first_write..hi], 0).is_none()
                    || declaration_like
                        .search(&clean[arm_start..arm_end], 0)
                        .is_some()
                    || finditer(&declaration_in_region, clean, lo, hi)
                        .iter()
                        .any(|m| depth_at(clean, lo, span(m, 0).0) == 0)
                {
                    continue;
                }

                let mut packs = 0;
                let uses = finditer(&word, clean, lo, hi);
                if !uses.iter().all(|site| {
                    let (start, stop) = span(site, 0);
                    if member_or_goto_before(clean, start) {
                        return false;
                    }
                    if bounded_assignment.match_at(&clean[stop..hi], 0).is_some() {
                        return true;
                    }
                    if pack.match_at(&clean[stop..hi], 0).is_some() {
                        packs += 1;
                        return true;
                    }
                    signed.search(&clean[lo..start], 0).is_some()
                        && scale.match_at(&clean[stop..hi], 0).is_some()
                }) || packs != 1
                {
                    continue;
                }

                // Preserve the outer value for all subsequent switch
                // entries, including a back edge to the renderer loop.
                if !independent_arms(
                    &part,
                    &ranges,
                    name,
                    span(outer, 1).0,
                    &word,
                    &declaration_like,
                ) {
                    continue;
                }
                let Some((flow, offset)) = arm_flow(&clean[arm_start..arm_end], name) else {
                    continue;
                };
                if !confines_live_range(
                    &flow,
                    name,
                    offset + lo - arm_start,
                    offset + hi - arm_start,
                ) {
                    continue;
                }

                let local = super::compiler_phase_repairs::fresh(
                    source,
                    &context,
                    &format!("baseShade_{spelling}"),
                );
                let indent: String = group(clean, &hit, 1).iter().collect();
                let newline = if clean[hi - 2] == '\r' { "\r\n" } else { "\n" };
                let mut edits = vec![
                    (
                        lo,
                        lo,
                        cs(&format!("{indent}{{{newline}{indent}u16 {local};{newline}")),
                    ),
                    (hi, hi, cs(&format!("{indent}}}{newline}"))),
                ];
                edits.extend(uses.iter().map(|site| {
                    let (a, b) = span(site, 0);
                    (a, b, cs(&local))
                }));
                proposals.push((cs(FAMILY), edit(source, &edits)));
                if proposals.len() == 6 {
                    proposals.extend(triangle_exchanges);
                    return proposals;
                }
            }
        }
    }
    proposals.extend(triangle_exchanges);
    proposals
}


fn exchange_triangle_red_texture(
    source: &[char],
    part: &View,
    context: &[char],
) -> Vec<(Text, Text)> {
    let clean = &part.clean;
    let field = "#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))";
    let field_macros = re_m(r"^[ \t]*#[ \t]*(?:define|undef)[ \t]+M2C_FIELD\b[^\r\n]*")
        .find_all(context);
    let control = re(r"\b(?:goto|break|continue|return|case|setjmp|longjmp)\b");
    let definitions = re_m(r"^[ \t]*#[ \t]*define\b(?:[^\r\n\\]|\\[^\r\n]|\\\r?\n)*");
    if field_macros.len() != 1 || group(context, &field_macros[0], 0) != cs(field)
        || scalar(&cs("u8"), context, Some(&cs("mips")), &[]) != Some((8, false))
        || re_m(r"^[ \t]*#[ \t]*(?:define|undef)[ \t]+(?:s16|u16|u8|s32)\b")
            .search(context, 0).is_some()
        || definitions.find_all(context).iter().any(|hit| {
            control.search(group(context, hit, 0), 0).is_some()
        })
    {
        return vec![];
    }
    let decode = re_m(&format!(
        concat!(
            r"^[ \t]*({id}) = M2C_FIELD\([^;\r\n]+, u16 \*, 6\);\r?\n",
            r"(?:[ \t]*{id} = M2C_FIELD\([^;\r\n]+, u16 \*, 6\);\r?\n){{2}}",
            r"[ \t]*({id}) = \(u32\) \(\1 & 0xF800\) >> 8;\r?\n",
            r"[ \t]*({id}) = \(u16\) \2;\r?$"
        ),
        id = IDENT,
    ));
    let capture = re_m(&format!(
        r"^[ \t]*({IDENT}) = M2C_FIELD\({IDENT}, u8 \*, 3\) \* 0x10;\r?$"
    ));
    let overlay = re_m(&format!(r"^[ \t]*if \({IDENT} != 0x60\) \{{"));
    let mut result = Vec::new();
    for (switch, end) in switches(clean, part.opening, part.end) {
        let Some(ranges) = arms(clean, switch, end) else { continue };
        let private = |role: &[char], ty: &str| {
            let name: String = role.iter().collect();
            let declaration = re_m(&format!(r"^[ \t]*{ty} ({name});\r?$"));
            let matches = finditer(&declaration, clean, part.opening, switch);
            let [binding] = matches.as_slice() else { return None };
            let at = span(binding, 1).0;
            let word = re(&format!(r"\b{name}\b"));
            let declarations = re(&format!(
                r"\b{IDENT}(?:[ \t]+|\s*\*+\s*)(?:\([ \t*]*)*{name}\b[ \t]*(?=[,;=)\[])"
            ));
            let names_in_macros = re_m(&format!(
                r"^[ \t]*#[ \t]*(?:define|undef)\b(?:[^\r\n\\]|\\[^\r\n]|\\\r?\n)*\b{name}\b"
            ));
            (enclosing_block(clean, at as isize, part.opening as isize) == Some(part.opening as isize)
                && !address_taken(part.body(), role)
                && names_in_macros.search(context, 0).is_none()
                && !super::integer_repair_support::macro_argument_mentions(context, part.body(), &word)
                && independent_arms(part, &ranges, role, at, &word, &declarations))
                .then_some(word)
        };
        for (start, stop) in ranges.iter().copied() {
            for hit in finditer(&decode, clean, start, stop) {
                let (begin, decoded) = span(&hit, 0);
                let red = group(clean, &hit, 3);
                let Some(guard) = finditer(&overlay, clean, decoded, stop).into_iter().next()
                else { continue };
                let boundary = span(&guard, 0).0;
                let Some(red_word) = private(red, "s32") else { continue };
                let reds = finditer(&red_word, clean, start, stop);
                if reds.len() != 5 || span(&reds[0], 0) != span(&hit, 3)
                    || reds.iter().any(|site| span(site, 0).1 >= boundary)
                {
                    continue;
                }
                let red_name: String = red.iter().collect();
                let scale = re_m(&format!(
                    r"^[ \t]*({IDENT}) = \(s32\) \(\(s16\) ({red_name}) \* {IDENT}\) / 4096;\r?\n[ \t]*({red_name}) = \(u16\) \1;\r?\n[ \t]*if \(\1 >= 0x100\) \{{\r?\n[ \t]*({red_name}) = 0xFF;\r?\n[ \t]*\}}"
                ));
                let pack = re_m(&format!(
                    r"^[ \t]*s32 {IDENT} = \(\(s32\) \(({red_name}) << 0x10\) >> 8\);\r?$"
                ));
                let scaled = finditer(&scale, clean, decoded, boundary);
                let packed = finditer(&pack, clean, decoded, boundary);
                let ([scaled], [packed]) = (scaled.as_slice(), packed.as_slice()) else { continue };
                let pack_span = span(packed, 1);
                if !reds[1..].iter().map(|site| span(site, 0)).eq([
                    span(scaled, 2), span(scaled, 3), span(scaled, 4), pack_span,
                ]) {
                    continue;
                }

                for uv in finditer(&capture, clean, decoded, boundary) {
                    let peer = group(clean, &uv, 1);
                    let Some(peer_word) = private(peer, "s16") else { continue };
                    let refs = finditer(&peer_word, clean, start, stop);
                    let [assign, publish] = refs.as_slice() else { continue };
                    let first = span(assign, 0);
                    let second = span(publish, 0);
                    if first != span(&uv, 1) || second.0 < pack_span.1 || second.1 >= boundary {
                        continue;
                    }
                    let peer_name: String = peer.iter().collect();
                    let store = re_m(&format!(
                        r"^[ \t]*\*\(s16 \*\)\(\(u8 \*\){IDENT} \+ 10\) = ({peer_name});\r?$"
                    ));
                    if !finditer(&store, clean, first.1, boundary)
                        .iter().any(|candidate| span(candidate, 1) == second)
                    {
                        continue;
                    }
                    if [red, peer].into_iter().any(|role| {
                        arm_flow(&clean[start..stop], role).is_none_or(|(flow, offset)| {
                            !confines_live_range(&flow, role, offset + begin - start, offset + boundary - start)
                        })
                    }) {
                        continue;
                    }
                    let mut edits = Vec::new();
                    for site in &reds {
                        let (lo, hi) = span(site, 0);
                        let replacement = if (lo, hi) == pack_span {
                            cs(&format!("((u16){peer_name})"))
                        } else {
                            peer.to_vec()
                        };
                        edits.push((lo, hi, replacement));
                    }
                    edits.extend([first, second].map(|(lo, hi)| (lo, hi, red.to_vec())));
                    result.push((cs(TRIANGLE_RED_TEXTURE), edit(source, &edits)));
                    if result.len() == 6 {
                        return result;
                    }
                }
            }
        }
    }
    result
}

pub fn dispatch(method: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    let [source, name, header] = args else {
        return None;
    };
    if method != "narrow_projected_base_shade.variants" {
        return None;
    }
    Some(list(
        &variants(&text(source), &text(name), &text(header)),
        |(family, source)| tuple(&[s(family), s(source)]),
    ))
}

#[cfg(test)]
mod tests {

    #[test]
    fn exchanges_triangle_red_and_second_texture_t() {
        let input = r#"void draw(int mode) {
s32 red;
s16 tex;
switch (mode) {
case 11:
{
if (visible) {
a = M2C_FIELD(p, u16 *, 6);
b = M2C_FIELD(q, u16 *, 6);
c = M2C_FIELD(r, u16 *, 6);
raw = (u32) (a & 0xF800) >> 8;
red = (u16) raw;
if (scale != 0x1000) {
scaled = (s32) ((s16) red * scale) / 4096;
red = (u16) scaled;
if (scaled >= 0x100) {
red = 0xFF;
}
}
tex = M2C_FIELD(scratch, u8 *, 3) * 0x10;
{
s32 high = ((s32) (red << 0x10) >> 8);
out->rg = (s16) (green + high);
}
*(s16 *)((u8 *)out + 10) = tex;
if (mode != 0x60) {
out++;
}
}
}
break;
case 3:
{
red = 2;
observe(red);
}
break;
}
}
"#;
        let header = format!(
            "{HEADER}typedef unsigned char u8;\ntypedef signed char s8;\n\
             #define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))"
        );
        let propose = |source: &str, header: &str| {
            variants(&cs(source), &cs("draw"), &cs(header)).into_iter()
                .filter(|(family, _)| *family == cs(TRIANGLE_RED_TEXTURE))
                .collect::<Vec<_>>()
        };
        let expected = input.replace("red = (u16)", "tex = (u16)")
            .replace("((s16) red *", "((s16) tex *")
            .replace("red = 0xFF;", "tex = 0xFF;")
            .replace("tex = M2C_FIELD", "red = M2C_FIELD")
            .replace("(red <<", "(((u16)tex) <<")
            .replace("+ 10) = tex;", "+ 10) = red;");
        assert_eq!(propose(input, &header), [(cs(TRIANGLE_RED_TEXTURE), cs(&expected))]);
        for changed in [
            input.replace("s16 tex;", "s32 tex;"),
            input.replace("u8 *, 3", "u16 *, 3"),
            input.replace("if (mode != 0x60) {", "if (mode != 0x60) {\nobserve(tex);"),
            input.replace("if (mode != 0x60) {", "if (mode != 0x60) {\nobserve(&red);"),
            input.replace("scaled = (s32)", "observe(red);\nscaled = (s32)"),
            input.replace("tex = M2C_FIELD", "entry:\ntex = M2C_FIELD")
                .replace("red = 2;", "goto entry;\nred = 2;"),
        ] {
            assert!(propose(&changed, &header).is_empty(), "{changed}");
        }
        assert!(propose(input, &header.replace("(s8 *)(expr)", "(u16 *)(expr)")).is_empty());
    }

    use super::*;

    const HEADER: &str = "typedef short s16;\ntypedef unsigned short u16;\ntypedef int s32;\n";
    const SOURCE: &str = r#"void draw(int mode) {
s32 red;
switch (mode) {
case 0:
{
u16 red;
red = 8;
observe(red);
}
break;
case 1:
{
if (visible) {
a = M2C_FIELD(p, u16 *, 6);
b = M2C_FIELD(q, u16 *, 6);
c = M2C_FIELD(r, u16 *, 6);
d = M2C_FIELD(s, u16 *, 6);
high = (u32) (a & 0xF800) >> 8;
red = (u16) high;
if (scale != 4096) {
scaled = (s32) ((s16) red * scale) / 4096;
red = (u16) scaled;
if (scaled >= 256) {
red = 0xFF;
}
}
if (alternate) goto output;
observe(p);
output:
out->rg = (s16) (green + ((s32) (red << 0x10) >> 8));
out++;
if (flags != 0x60) {
red = (u16) overlay;
observe(red);
}
}
}
break;
case 2:
{
red = 32;
observe(red);
}
break;
}
}
"#;

    #[test]
    fn narrows_only_the_base_draw_with_a_sibling_shadow() {
        let (lead, rest) = SOURCE.split_once("a = M2C_FIELD").unwrap();
        let (phase, tail) = rest.split_once("if (flags").unwrap();
        let expected = format!(
            "{lead}{{\nu16 baseShade_red;\na = M2C_FIELD{phase}}}\nif (flags{tail}",
            phase = phase.replace("red", "baseShade_red")
        );
        assert_eq!(
            variants(&cs(SOURCE), &cs("draw"), &cs(HEADER)),
            [(cs(FAMILY), cs(&expected))]
        );
    }

    #[test]
    fn rejects_live_out_unbounded_and_nonlocal_accesses() {
        for source in [
            SOURCE.replace("red = (u16) overlay;", "observe(red);"),
            SOURCE.replace("red = (u16) scaled;", "red = scaled;"),
            SOURCE.replace("observe(p);", "observe(&red);"),
            SOURCE.replace("observe(p);", "observe(red);"),
            SOURCE.replace(
                "high = (u32) (a & 0xF800) >> 8;",
                "s32 local;\nhigh = (u32) (a & 0xF800) >> 8;",
            ),
            SOURCE.replace("if (visible) {", "if (visible) {\ngoto output;"),
            SOURCE.replace("red = 32;", "observe(red);\nred = 32;"),
            SOURCE.replace("red = 32;", "goto output;\nred = 32;"),
        ] {
            assert!(variants(&cs(&source), &cs("draw"), &cs(HEADER)).is_empty());
        }
    }
}
