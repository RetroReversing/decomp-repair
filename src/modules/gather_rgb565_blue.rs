//! Gather the blue decode beside red and green from the same packed RGB565 word.
use super::c_scan::enclosing_block;
use super::integer_abi::scalar;
use super::integer_repair_support::{address_taken, edit, view, IDENT};
use super::pattern_repairs::{close, contains, finditer, group, re, re_m, span, Edit};
use super::{cs, RustRepairMeta};
use std::collections::{BTreeMap, BTreeSet};

const FAMILY: &str = "gather_rgb565_blue";
const RED_FAMILY: &str = "stage_rgb565_red_across_texture";
const GREEN_FAMILY: &str = "stage_rgb565_green_before_neighbor";
const NATIVE_BLUE: &str = "stage_native_rgb565_blue_after_red";
const NATIVE_BLUE_DELAY: &str = "delay_native_rgb565_blue_past_neighbor";
const NATIVE_GREEN_SHIFT: &str = "shift_native_rgb565_green_before_mask";
const NATIVE_GREEN_MASK: &str = "mask_native_rgb565_green_before_scale";
const GREEN_BEFORE_SHIFTED_BLUE: &str = "order_direct_rgb565_green_before_blue";
const BLUE_SHIFT: &str = "shift_rgb565_blue_before_mask";
const BLUE_MASK: &str = "mask_rgb565_blue_before_scale";
const OVERLAY_BLUE: &str = "gather_packed_overlay_rgb565_blue";
const OVERLAY_PACK_AT_STORE: &str = "pack_captured_overlay_blue_at_store";
const OVERLAY_UNSCALED_BLUE: &str = "stage_unscaled_overlay_rgb565_blue";
type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[
        FAMILY,
        RED_FAMILY,
        GREEN_FAMILY,
        NATIVE_BLUE,
        NATIVE_BLUE_DELAY,
        NATIVE_GREEN_SHIFT,
        NATIVE_GREEN_MASK,
        BLUE_SHIFT,
        BLUE_MASK,
        GREEN_BEFORE_SHIFTED_BLUE,
        OVERLAY_BLUE,
        OVERLAY_UNSCALED_BLUE,
        OVERLAY_PACK_AT_STORE,
    ],
    needs: &["source", "name", "header"],
    order: 115,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Channel {
    Red,
    Green,
    Blue,
}

struct Decode {
    channel: Channel,
    target: String,
    word: String,
    bounds: (usize, usize),
}

fn spell(chars: &[char]) -> String {
    chars.iter().collect()
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    if !contains(source, "0xF800") || !(contains(source, "0x7E0") || contains(source, "0xFC")) {
        return vec![];
    }
    let Some(function) = view(source, name) else {
        return vec![];
    };
    let clean = &function.clean;
    let mut context = header.to_vec();
    context.push('\n');
    context.extend_from_slice(&clean[..function.opening]);
    if re(r"##").search(&context, 0).is_some()
        || re_m(r"^[ \t]*#").search(function.body(), 0).is_some()
    {
        return vec![];
    }

    let first_texture = re_m(&format!(
        r"^[ \t]*M2C_FIELD\(({IDENT}), u16 \*, 0\) = [^;{{}}\r\n]+;\r?\n"
    ));
    let next_texture = re_m(&format!(
        r"^[ \t]*M2C_FIELD\(({IDENT}), u16 \*, 2\) = [^;{{}}\r\n]+;\r?\n"
    ));
    let red = re_m(&format!(
        r"^[ \t]*({IDENT}) = (?:\(u16\) )?\(\(u32\) \(({IDENT}) & 0xF800\) >> 8\);\r?\n"
    ));
    let green = re_m(&format!(
        r"^[ \t]*({IDENT}) = (?:\(u16\) )?\(\(u32\) \(({IDENT}) & 0x7E0\) >> 3\);\r?\n"
    ));
    let blue = re_m(&format!(
        r"^[ \t]*({IDENT}) = \(({IDENT}) & 0x1F\) \* 8;\r?\n"
    ));
    let decodes = [
        (Channel::Red, red),
        (Channel::Green, green),
        (Channel::Blue, blue),
    ];

    let directives = re_m(r"^[ \t]*#[ \t]*(?:define|undef)\b(?:[^\r\n\\]|\\[^\r\n]|\\\r?\n)*");
    let macros = finditer(&directives, &context, 0, context.len());
    let macro_uses = |variable: &str| {
        let token = re(&format!(r"\b{variable}\b"));
        macros
            .iter()
            .any(|m| token.search(group(&context, m, 0), 0).is_some())
    };
    let locals = |variable: &str, before: usize| {
        let declaration = re_m(&format!(
            r"^[ \t]*[su](?:16|32)[ \t]+{variable}[ \t]*;[ \t]*\r?$"
        ));
        let bindings = re_m(&format!(
            r"^[ \t]*(?:[A-Za-z_]\w*[ \t]+)+\**\s*{variable}[ \t]*[=;\[,]"
        ));
        let decl = finditer(&declaration, clean, function.opening + 1, before);
        decl.len() == 1
            && enclosing_block(
                clean,
                span(&decl[0], 0).0 as isize,
                function.opening as isize,
            ) == Some(function.opening as isize)
            && finditer(&bindings, clean, function.opening + 1, function.end).len() == 1
            && !macro_uses(variable)
            && !address_taken(function.body(), &cs(variable))
    };
    for (kind, bits, signed) in [
        ("s16", 16, true),
        ("u16", 16, false),
        ("s32", 32, true),
        ("u32", 32, false),
    ] {
        if re_m(&format!(r"^[ \t]*#[ \t]*(?:define|undef)[ \t]+{kind}\b"))
            .search(&context, 0)
            .is_some()
            || scalar(&cs(kind), &context, Some(&cs("mips")), &[]) != Some((bits, signed))
            || re(&format!(
                r"\btypedef\b[^;{{}}]*\bvolatile\b[^;{{}}]*\b{kind}\s*;"
            ))
            .search(&context, 0)
            .is_some()
        {
            return vec![];
        }
    }

    let reader = re_m(r"^[ \t]*#[ \t]*(?:define|undef)[ \t]+M2C_FIELD\b[^\r\n]*");
    let definitions = finditer(&reader, &context, 0, context.len());
    let known_texture_reader = definitions.len() == 1
        && group(&context, &definitions[0], 0)
            == cs(
                "#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))",
            );
    let inputs_before_texture = re(&format!(
        concat!(
            r"\A[ \t]*({id}) = \(\({id} \*\){id}\)->indices\[1\];\r?\n",
            r"[ \t]*{id} = \1 >> 0xC;\r?\n",
            r"[ \t]*{id} = M2C_FIELD\([^;{{}}\r\n]*, u16 \*, 6\);\r?\n"
        ),
        id = IDENT,
    ));
    let overlay_blue_edits = |pair: &[Decode]| -> Option<([Edit; 2], [Edit; 2])> {
        let [red, green] = pair else { return None };
        if red.channel != Channel::Red || green.channel != Channel::Green
            || red.word != green.word || !locals(&red.word, red.bounds.0)
            || re(r"\btypedef\b|\b(?:asm|__asm__)\s+goto\b").search(function.body(), 0).is_some()
        {
            return None;
        }
        let word = &red.word;
        let insertion = green.bounds.1;
        let outer = function.opening as isize;
        let scope_at = |at| enclosing_block(clean, at as isize, outer);
        let opening = usize::try_from(scope_at(insertion)?).ok()?;
        let end = close(clean, opening, '{', '}')?;
        let capture = re_m(&format!(
            r"^[ \t]*{word} = M2C_FIELD\([^;{{}}\r\n]*, u16 \*, 6\);\r?\n"
        ));
        let [input] = &finditer(&capture, clean, opening + 1, red.bounds.0)[..]
            else { return None };
        if scope_at(span(input, 0).0) != Some(opening as isize)
            || finditer(&re(&format!(r"\b{word}\b")), function.body(), 0, function.body().len()).len() != 5
        {
            return None;
        }
        let shifted = re_m(&format!(
            r"^[ \t]*({IDENT}) = \(u32\) \({word} & 0x1F\) << 11;\r?\n"
        ));
        let [blue] = &finditer(&shifted, clean, insertion, end)[..] else { return None };
        let (lo, hi) = span(blue, 0);
        let dest = spell(group(clean, blue, 1));
        let declaration = re_m(&format!(r"^[ \t]*u16[ \t]+{dest};[ \t]*\r?$"));
        let [decl] = &finditer(&declaration, clean, opening + 1, insertion)[..]
            else { return None };
        let output = re_m(&format!(
            r"^[ \t]*{IDENT}->ba = \(s16\) \((?:{IDENT}|\(\(u32\) \({IDENT} & 0xFF\)\)) \+ {dest}\);"
        ));
        if scope_at(span(decl, 0).0) != Some(opening as isize)
            || scope_at(lo) != Some(opening as isize)
            || source[lo..hi] != clean[lo..hi]
            || !matches!(super::pattern_repairs::rstrip(&clean[..lo]).last(), Some(';' | '{' | '}'))
            || macro_uses(&dest)
            || finditer(&re(&format!(r"\b{dest}\b")), function.body(), 0, function.body().len()).len() != 3
            || finditer(&output, clean, hi, end).is_empty()
        {
            return None;
        }
        // Allow jumps wholly inside this interval. An incoming jump
        // could bypass the newly hoisted capture.
        let crossed = &clean[insertion..lo];
        if re_m(r"(?:^|[{};])[ \t\r\n]*(?:case\b[^:]*|default)[ \t]*:").search(crossed, 0).is_some() {
            return None;
        }
        let labels = re(&format!(r"(?<![\w?:])({IDENT})[ \t]*:(?!:)"));
        for label in labels.find_all(crossed) {
            let name = spell(group(crossed, &label, 1));
            let jump = re(&format!(r"\bgoto\s+{name}\b"));
            let label_address = re(&format!(r"&&\s*{name}\b"));
            if jump.search(&clean[function.opening..insertion], 0).is_some()
                || jump.search(&clean[lo..function.end], 0).is_some()
                || jump.search(&context, 0).is_some()
                || label_address.search(clean, 0).is_some()
                || label_address.search(&context, 0).is_some()
            {
                return None;
            }
        }
        let target = span(blue, 1).0;
        let indent = &source[lo..target];
        let newline = if source[lo..hi].ends_with(&['\r', '\n']) { "\r\n" } else { "\n" };
        let line = |value: String| [indent.to_vec(), cs(&format!("{dest} = {value};{newline}"))].concat();
        // The early value is at most 248. Defer the final shift in the
        // same temporary, which has no read between the two assignments.
        let hoist = [(insertion, insertion, source[lo..hi].to_vec()), (lo, hi, vec![])];
        let staged = [
            (insertion, insertion, line(format!("({word} & 0x1F) * 8"))),
            (lo, hi, line(format!("(u32){dest} << 8"))),
        ];
        Some((hoist, staged))
    };
    let mut overlay_blue_sites = Vec::new();
    let mut early_red_edits = Vec::new();
    let mut early_green_edits = Vec::new();
    let mut batches: BTreeMap<(bool, usize), Vec<Edit>> = BTreeMap::new();
    let signed_red = re_m(&format!(
        r"^[ \t]*({IDENT}) = \(s16\) \(\(u32\) \(({IDENT}) & 0xF800\) >> 8\);\r?\n"
    ));
    for start in finditer(&first_texture, clean, function.opening + 1, function.end) {
        let start_at = span(&start, 0).0;
        let mut at = span(&start, 0).1;
        let mut block = Vec::new();
        let mut has_signed_red = false;
        while block.len() < 16 {
            let Some((channel, line)) = decodes.iter().find_map(|(channel, pattern)| {
                pattern
                    .search(clean, at)
                    .filter(|hit| span(hit, 0).0 == at)
                    .map(|hit| (*channel, hit))
            }).or_else(|| {
                let hit = signed_red.search(clean, at).filter(|hit| span(hit, 0).0 == at)?;
                has_signed_red = true;
                Some((Channel::Red, hit))
            }) else {
                break;
            };
            let bounds = span(&line, 0);
            if source[bounds.0..bounds.1] != clean[bounds.0..bounds.1] {
                break;
            }
            block.push(Decode {
                channel,
                target: spell(group(clean, &line, 1)),
                word: spell(group(clean, &line, 2)),
                bounds,
            });
            at = bounds.1;
        }
        let Some(end) = next_texture.search(clean, at) else {
            continue;
        };
        if span(&end, 0).0 != at || group(clean, &start, 1) != group(clean, &end, 1) {
            continue;
        }
        if known_texture_reader {
            overlay_blue_sites.extend(block.windows(2).filter_map(overlay_blue_edits));
        }
        if has_signed_red {
            continue;
        }
        let targets: BTreeSet<&str> = block.iter().map(|line| line.target.as_str()).collect();
        let inputs: BTreeSet<&str> = block.iter().map(|line| line.word.as_str()).collect();
        if targets.len() != block.len()
            || !targets.is_disjoint(&inputs)
            || targets
                .union(&inputs)
                .any(|variable| !locals(variable, start_at))
        {
            continue;
        }

        if known_texture_reader {
            let first = start_at.saturating_sub(512).max(function.opening + 1);
            if let Some(early) = finditer(&decodes[0].1, clean, first, start_at).last() {
                let (lo, hi) = span(early, 0);
                let target = spell(group(clean, early, 1));
                let word = spell(group(clean, early, 2));
                let local = re(&format!(r"\b(?:{target}|{word})\b"));
                let third = block
                    .iter()
                    .enumerate()
                    .find(|(_, item)| item.channel == Channel::Green && item.word == word);
                if let Some((index, _)) = third {
                    if let Some(previous) = index.checked_sub(3).map(|j| &block[j..index]) {
                        let [before_red, before_green, before_blue] = previous else {
                            unreachable!()
                        };
                        let anchor = before_blue.bounds.0;
                        if before_red.channel == Channel::Red
                            && before_green.channel == Channel::Green
                            && before_blue.channel == Channel::Blue
                            && before_red.word == before_green.word
                            && before_green.word == before_blue.word
                            && before_blue.word != word
                            && !targets.contains(target.as_str())
                            && !inputs.contains(target.as_str())
                            && locals(&target, lo)
                            && source[lo..hi] == clean[lo..hi]
                            && inputs_before_texture
                                .search(&clean[hi..start_at], 0)
                                .is_some_and(|hit| span(&hit, 0).1 == start_at - hi)
                            && local.search(&clean[hi..anchor], 0).is_none()
                        {
                            early_red_edits.extend([
                                (anchor, anchor, source[lo..hi].to_vec()),
                                (lo, hi, vec![]),
                            ]);
                        }
                    }
                }
            }
        }

        // A neighboring red can already be staged between green and blue.
        // Try decoding its green before that triplet so both inputs stay live.
        for window in block.windows(5) {
            let [red, green, neighbor_red, blue, neighbor_green] = window else {
                unreachable!()
            };
            if red.channel == Channel::Red
                && green.channel == Channel::Green
                && blue.channel == Channel::Blue
                && red.word == green.word
                && red.word == blue.word
                && neighbor_red.channel == Channel::Red
                && neighbor_green.channel == Channel::Green
                && neighbor_red.word == neighbor_green.word
                && neighbor_red.word != red.word
            {
                let anchor = red.bounds.0;
                let (lo, hi) = neighbor_green.bounds;
                early_green_edits
                    .extend([(anchor, anchor, source[lo..hi].to_vec()), (lo, hi, vec![])]);
            }
        }

        let mut ordinal = 0;
        for (index, pair) in block.windows(2).enumerate() {
            let (red, next) = (&pair[0], &pair[1]);
            if red.channel != Channel::Red || next.word != red.word {
                continue;
            }
            if next.channel == Channel::Blue {
                if let Some(green) = block
                    .get(index + 2)
                    .filter(|green| green.channel == Channel::Green && green.word == red.word)
                {
                    ordinal += 1;
                    let (lo, hi) = next.bounds;
                    let destination = green.bounds.1;
                    batches.entry((false, ordinal)).or_default().extend([
                        (destination, destination, source[lo..hi].to_vec()),
                        (lo, hi, vec![]),
                    ]);
                }
                continue;
            }
            if next.channel != Channel::Green {
                continue;
            }
            let green = next;
            ordinal += 1;
            let Some(blue) = block[index + 2..]
                .iter()
                .find(|line| line.channel == Channel::Blue && line.word == green.word)
            else {
                continue;
            };
            let (lo, hi) = blue.bounds;
            for (before_green, destination) in [(false, green.bounds.1), (true, green.bounds.0)] {
                if lo != destination {
                    batches.entry((before_green, ordinal)).or_default().extend([
                        (destination, destination, source[lo..hi].to_vec()),
                        (lo, hi, vec![]),
                    ]);
                }
            }
        }
    }
    // Both orders select the same five bits. Keep the conversions as
    // separate candidates because they expose different scheduling to GCC.
    let blue_product = re_m(&format!(
        r"^[ \t]*({IDENT}) = (\(({IDENT}) & 0x1F\) \* 8);\r?\n"
    ));
    let shifted_product = re_m(&format!(
        r"^[ \t]*({IDENT}) = (\(\(u32\)[ \t]*({IDENT}) << 3\) & 0xF8U);\r?\n"
    ));
    let blue_edits = |pattern, shift_first| {
        let mut edits = Vec::new();
        for hit in finditer(pattern, clean, function.opening + 1, function.end) {
            let (start, _) = span(&hit, 0);
            let (lo, hi) = span(&hit, 2);
            let word = spell(group(clean, &hit, 3));
            let target = spell(group(clean, &hit, 1));
            if target == word
                || !locals(&word, start)
                || !locals(&target, start)
                || source[lo..hi] != clean[lo..hi]
            {
                continue;
            }
            let scope = enclosing_block(clean, start as isize, function.opening as isize);
            let first = start.saturating_sub(640).max(function.opening + 1);
            if decodes[..2].iter().all(|(_, pattern)| {
                finditer(pattern, clean, first, start).iter().any(|peer| {
                    group(clean, peer, 2) == cs(&word)
                        && enclosing_block(clean, span(peer, 0).0 as isize, function.opening as isize)
                            == scope
                })
            }) {
                let replacement = if shift_first {
                    format!("((u32){word} << 3) & 0xF8U")
                } else {
                    format!("({word} & 0x1F) * 8")
                };
                edits.push((lo, hi, cs(&replacement)));
            }
        }
        edits
    };
    let blue_shift_edits = blue_edits(&blue_product, true);
    let blue_mask_edits = blue_edits(&shifted_product, false);

    let mut native_blue_edits = Vec::new();
    let mut delayed_blue_pairs = Vec::new();
    let mut advanced_shifted_blue = Vec::new();
    let mut advanced_masked_blue = Vec::new();
    if known_texture_reader {
        let pair = re_m(&format!(concat!(
            r"^[ \t]*({id}) = M2C_FIELD\([^;{{}}\r\n]+, u16 \*, 6\);\r?\n",
            r"([ \t]*({id}) = \(({id}) & 0x1F\) \* 8;\r?\n)",
            r"[ \t]*({id}) = \(\(u32\) \(\1 & 0xF800\) >> 8\);\r?\n",
            r"[ \t]*({id}) = \(u16\) \(\(u32\) \(\1 & 0x7E0\) >> 3\);\r?\n"
        ), id = IDENT));
        for hit in finditer(&pair, clean, function.opening + 1, function.end) {
            let (start, end) = span(&hit, 0);
            let (blue_start, blue_end) = span(&hit, 2);
            let bindings = [1, 3, 4, 5, 6].map(|id| spell(group(clean, &hit, id)));
            let distinct = bindings.iter().collect::<BTreeSet<_>>().len() == bindings.len();
            if !distinct
                || !bindings.iter().all(|value| locals(value, start))
                || !matches!(super::pattern_repairs::rstrip(&clean[..start]).last(), Some(';' | '{' | '}'))
                || source[start..end] != clean[start..end]
            {
                continue;
            }
            let replacement = [&source[blue_end..end], &source[blue_start..blue_end]].concat();
            delayed_blue_pairs.push((blue_start, end, replacement));
        }

        let shifted_blue = re_m(&format!(concat!(
            r"^[ \t]*({id}) = \(u16\) \(\(u32\) \(({id}) & 0xF800\) >> 8\);\r?\n",
            r"([ \t]*({id}) = \(u16\) \(\(u32\) \(\2 & 0x7E0\) >> 3\);\r?\n",
            r"[ \t]*({id}) = M2C_FIELD\(([^;{{}}\r\n]+), u16 \*, 6\);\r?\n)",
            r"([ \t]*({id}) = \(\(u32\)[ \t]*\2 << 3\) & 0xF8U;\r?\n)"
        ), id = IDENT));
        for hit in finditer(&shifted_blue, clean, function.opening + 1, function.end) {
            let (start, end) = span(&hit, 0);
            let (before_start, before_end) = span(&hit, 3);
            let (blue_start, blue_end) = span(&hit, 7);
            let bindings = [1, 2, 4, 5, 8].map(|id| spell(group(clean, &hit, id)));
            let blue = &bindings[4];
            let address = group(clean, &hit, 6);
            if bindings.iter().collect::<BTreeSet<_>>().len() != bindings.len()
                || !bindings.iter().all(|value| locals(value, start))
                || re(&format!(r"\b{blue}\b")).search(address, 0).is_some()
                || !matches!(super::pattern_repairs::rstrip(&clean[..start]).last(), Some(';' | '{' | '}'))
                || source[start..end] != clean[start..end]
            {
                continue;
            }
            let replacement = [&source[blue_start..blue_end], &source[before_start..before_end]].concat();
            advanced_shifted_blue.push((before_start, blue_end, replacement));
        }

        let masked_blue = re_m(&format!(concat!(
            r"^[ \t]*({id}) = (?:\(u16\) )?\(\(u32\) \(({id}) & 0x7E0\) >> 3\);\r?\n",
            r"[ \t]*({id}) = (?:\(u16\) )?\(\(u32\) \(\2 & 0xF800\) >> 8\);\r?\n",
            r"([ \t]*({id}) = M2C_FIELD\(([^;{{}}\r\n]+), u16 \*, 6\);\r?\n",
            r"[ \t]*({id}) = (?:\(u16\) )?\(\(u32\) \(\5 & 0xF800\) >> 8\);\r?\n",
            r"[ \t]*({id}) = (?:\(u16\) )?\(\(u32\) \(\5 & 0x7E0\) >> 3\);\r?\n)",
            r"([ \t]*({id}) = \(\2 & 0x1F\) \* 8;\r?\n)"
        ), id = IDENT));
        for hit in finditer(&masked_blue, clean, function.opening + 1, function.end) {
            let (start, end) = span(&hit, 0);
            let (peer_start, peer_end) = span(&hit, 4);
            let (blue_start, blue_end) = span(&hit, 9);
            let bindings = [1, 2, 3, 5, 7, 8, 10].map(|id| spell(group(clean, &hit, id)));
            let blue = &bindings[6];
            let address = group(clean, &hit, 6);
            if bindings.iter().collect::<BTreeSet<_>>().len() != bindings.len()
                || !bindings.iter().all(|value| locals(value, start))
                || re(&format!(r"\b{blue}\b|=|\+\+|--")).search(address, 0).is_some()
                || !matches!(super::pattern_repairs::rstrip(&clean[..start]).last(), Some(';' | '{' | '}'))
                || source[start..end] != clean[start..end]
            {
                continue;
            }
            // The peer load and its decodes cannot overwrite the first word or its blue.
            // Keep those three statements in their original order.
            let replacement = [&source[blue_start..blue_end], &source[peer_start..peer_end]].concat();
            advanced_masked_blue.push((peer_start, blue_end, replacement));
        }
    }
    let mut delayed_blue_sites = Vec::new();
    let mut native_green_edits = Vec::new();
    let mut native_green_mask_edits = Vec::new();
    if known_texture_reader {
        let native_word = re_m(&format!(
            r"^[ \t]*({IDENT}) = M2C_FIELD\(\(\(\(({IDENT})\[-1\] & 0xFFF\) \* 8\) \+ ({IDENT})\), u16 \*, 6\);\r?\n"
        ));
        let neighboring_statement = re_m(&format!(r"^[ \t]*({IDENT}) = ([^;{{}}\r\n]+);\r?\n"));
        for load in finditer(&native_word, clean, function.opening + 1, function.end) {
            let (load_start, load_end) = span(&load, 0);
            let word = spell(group(clean, &load, 1));
            let texture = spell(group(clean, &load, 2));
            let base = spell(group(clean, &load, 3));
            let Some(red) = decodes[0].1.search(clean, load_end) else {
                continue;
            };
            let (red_start, destination) = span(&red, 0);
            if red_start != load_end
                || group(clean, &red, 2) != cs(&word)
                || !locals(&word, load_start)
            {
                continue;
            }
            let green_decode = re_m(&format!(
                r"^[ \t]*({IDENT}) = \(u16\) \(((?:\(u32\)) \({word} & 0x7E0\) >> 3)\);\r?\n"
            ));
            if let Some(hit) = green_decode.search(clean, destination) {
                let (green_start, _) = span(&hit, 0);
                let (a, b) = span(&hit, 2);
                let target = spell(group(clean, &hit, 1));
                let enclosing =
                    |pos| enclosing_block(clean, pos as isize, function.opening as isize);
                if green_start - destination < 640
                    && enclosing(load_start) == enclosing(green_start)
                    && target != word
                    && locals(&target, load_start)
                    && source[a..b] == clean[a..b]
                    && re_m(&format!(r"^[ \t]*{word}[ \t]*="))
                        .search(&clean[destination..green_start], 0)
                        .is_none()
                {
                    native_green_edits.push((a, b, cs(&format!("(((u32) {word} >> 3) & 0xFC)"))));
                }
            }
            let blue_pattern = re_m(&format!(r"^[ \t]*({IDENT}) = \({word} & 0x1F\) \* 8;\r?\n"));
            let Some(blue) = blue_pattern.search(clean, destination) else {
                continue;
            };
            let (lo, hi) = span(&blue, 0);
            if lo - destination > 640 || source[lo..hi] != clean[lo..hi] {
                continue;
            }
            let target = spell(group(clean, &blue, 1));
            if target == word || !locals(&target, load_start) {
                continue;
            }
            let name = re(&format!(r"\b{target}\b"));
            if name.search(&clean[red_start..lo], 0).is_some() {
                continue;
            }
            // The shifted mask selects original bits 5 through 10. Move
            // the mask to the packed input while preserving the narrowing cast.
            let shifted_green = re_m(&format!(
                r"^[ \t]*({IDENT}) = \(u16\) (\(\(\(\(u32\) {word} >> 3\) & 0xFC\)\));\r?\n"
            ));
            if let Some(hit) = shifted_green.search(&clean[..lo], destination) {
                let (green_start, green_end) = span(&hit, 0);
                let (a, b) = span(&hit, 2);
                let green_target = spell(group(clean, &hit, 1));
                let enclosing =
                    |pos| enclosing_block(clean, pos as isize, function.opening as isize);
                if green_target != word
                    && green_target != target
                    && locals(&green_target, load_start)
                    && enclosing(load_start) == enclosing(green_start)
                    && enclosing(green_start) == enclosing(lo)
                    && source[green_start..green_end] == clean[green_start..green_end]
                {
                    native_green_mask_edits.push((a, b, cs(&format!("((u32) ({word} & 0x7E0) >> 3)"))));
                }
            }
            if lo == destination {
                // Keep the first color's blue conversion next to the neighboring
                // triangle vertex load when the intervening values are independent.
                let neighbor = re(&format!(
                    concat!(
                        r"\A[ \t]*({id}) = {texture}\[-2\];\r?\n",
                        r"[ \t]*({id}) = {texture}\[0\];\r?\n",
                        r"(?:[ \t]*({id}) = \(\(\2 >> 8\) \* 0x10\);\r?\n)?",
                        r"(?:[ \t]*({id}) = \(\(\2 & 0xFF\) \* 0x10\);\r?\n)?",
                        r"[ \t]*({id}) = \1 >> 0xC;\r?\n",
                        r"[ \t]*({id}) = \(u16\) \((?:\(u32\) \({word} & 0x7E0\) >> 3|",
                        r"\(\(\(u32\) {word} >> 3\) & 0xFC\))\);\r?\n",
                        r"[ \t]*({id}) = M2C_FIELD\(\(\(\(\1 & 0xFFF\) \* 8\) \+ {base}\), u16 \*, 6\);\r?\n"
                    ),
                    id = IDENT, texture = texture, word = word, base = base,
                ));
                let rest = &clean[hi..function.end];
                if let Some(window) = neighbor.search(rest, 0) {
                    let end = hi + span(&window, 0).1;
                    let mut assigned = BTreeSet::new();
                    let safe = (1..=7).all(|group_id| {
                        if window[2 * group_id].is_none() {
                            return true;
                        }
                        let local = spell(group(rest, &window, group_id));
                        local != word
                            && local != target
                            && local != texture
                            && local != base
                            && locals(&local, load_start)
                            && assigned.insert(local)
                    });
                    if safe
                        && !macro_uses(&texture)
                        && !macro_uses(&base)
                        && source[hi..end] == clean[hi..end]
                        && enclosing_block(clean, lo as isize, function.opening as isize)
                            == enclosing_block(clean, end as isize - 1, function.opening as isize)
                    {
                        delayed_blue_sites.push([
                            (lo, hi, vec![]),
                            (end, end, source[lo..hi].to_vec()),
                        ]);
                    }
                }
                continue;
            }
            let tail = &clean[destination..lo];
            let texture_index = re(&format!(r"\A{texture}\[(?:-2|0)\]$"));
            let shift = re(&format!(
                r"\A(?:{IDENT} >> 0xC|\(\({IDENT} (?:>> 8|& 0xFF)\) \* 0x10\))$"
            ));
            let green = re(&format!(r"\A\(u16\) \(\(u32\) \({word} & 0x7E0\) >> 3\)$"));
            let second_word = re(&format!(
                r"\AM2C_FIELD\(\(\(\({IDENT} & 0xFFF\) \* 8\) \+ {IDENT}\), u16 \*, 6\)$"
            ));
            let mut at = 0;
            let mut coordinates = 0;
            for statement in finditer(&neighboring_statement, tail, 0, tail.len()) {
                let (start, end) = span(&statement, 0);
                if start != at || group(tail, &statement, 1) == cs(&word) {
                    break;
                }
                let rhs = group(tail, &statement, 2);
                let matched_read = texture_index.search(rhs, 0).is_some();
                coordinates += usize::from(matched_read);
                if !matched_read
                    && [&shift, &green, &second_word]
                        .iter()
                        .all(|pattern| pattern.search(rhs, 0).is_none())
                {
                    break;
                }
                at = end;
            }
            if at == tail.len() && coordinates == 2 {
                native_blue_edits.extend([
                    (destination, destination, source[lo..hi].to_vec()),
                    (lo, hi, vec![]),
                ]);
            }
        }
    }

    let mut proposals: Vec<_> = batches
        .values()
        .map(|edits| (cs(FAMILY), edit(source, edits)))
        .collect();
    if !early_red_edits.is_empty() {
        proposals.push((cs(RED_FAMILY), edit(source, &early_red_edits)));
    }
    if !early_green_edits.is_empty() {
        proposals.push((cs(GREEN_FAMILY), edit(source, &early_green_edits)));
    }
    if !native_blue_edits.is_empty() {
        proposals.push((cs(NATIVE_BLUE), edit(source, &native_blue_edits)));
    }
    proposals.extend(delayed_blue_sites.iter().take(8).map(|site| {
        (cs(NATIVE_BLUE_DELAY), edit(source, site))
    }));
    if delayed_blue_sites.len() > 1 {
        let edits: Vec<_> = delayed_blue_sites.into_iter().flatten().collect();
        proposals.push((cs(NATIVE_BLUE_DELAY), edit(source, &edits)));
    }
    proposals.extend(delayed_blue_pairs.iter().take(8).map(|site| {
        (cs(NATIVE_BLUE_DELAY), edit(source, std::slice::from_ref(site)))
    }));
    for sites in [&advanced_shifted_blue, &advanced_masked_blue] {
        proposals.extend(sites.iter().take(8).map(|site| {
            (cs(NATIVE_BLUE), edit(source, std::slice::from_ref(site)))
        }));
    }
    proposals.extend(blue_shift_edits.iter().take(24).map(|site| {
        (cs(BLUE_SHIFT), edit(source, std::slice::from_ref(site)))
    }));
    proposals.extend(blue_mask_edits.iter().take(24).map(|site| {
        (cs(BLUE_MASK), edit(source, std::slice::from_ref(site)))
    }));
    proposals.extend(native_green_mask_edits.iter().take(8).map(|site| {
        (cs(NATIVE_GREEN_MASK), edit(source, std::slice::from_ref(site)))
    }));
    if !native_green_edits.is_empty() {
        proposals.push((cs(NATIVE_GREEN_SHIFT), edit(source, &native_green_edits)));
        if native_green_edits.len() > 1 {
            proposals.extend(native_green_edits.iter().take(8).map(|site| {
                (
                    cs(NATIVE_GREEN_SHIFT),
                    edit(source, std::slice::from_ref(site)),
                )
            }));
        }
    }
    proposals.extend(overlay_blue_sites.iter().take(8).map(|(packed, _)| {
        (cs(OVERLAY_BLUE), edit(source, packed))
    }));
    proposals.extend(overlay_blue_sites.iter().take(8).map(|(_, unscaled)| {
        (cs(OVERLAY_UNSCALED_BLUE), edit(source, unscaled))
    }));
    // The captured five bits fit a signed halfword after multiplication by
    // eight. Expand them to the original packed value only at the BA write.
    let early_packed = re_m(&format!(
        concat!(
            r"^[ \t]*{id} = (?:\([su]16\) )?\(\(u32\) \((?P<word>{id}) & 0xF800\) >> 8\);\r?\n",
            r"[ \t]*{id} = (?:\(u16\) )?\(\(u32\) \((?P=word) & 0x7E0\) >> 3\);\r?\n",
            r"(?P<capture>(?P<pad>[ \t]*)(?P<dest>{id}) = \(u32\) \((?P=word) & 0x1F\) << 11;\r?\n)"
        ),
        id = IDENT,
    ));
    if !re_m(r"^[ \t]*#[ \t]*include\b").search(&context, 0).is_some()
        && !re(r"\btypedef\b").search(function.body(), 0).is_some()
    {
        for hit in finditer(&early_packed, clean, function.opening + 1, function.end).into_iter().take(12) {
            let (lo, hi) = span(&hit, 2);
            let word = spell(group(clean, &hit, 1));
            let dest = spell(group(clean, &hit, 4));
            let outer = function.opening as isize;
            let Some(scope) = enclosing_block(clean, lo as isize, outer) else { continue };
            let Some(stop) = close(clean, scope as usize, '{', '}') else { continue };
            if word == dest || !locals(&word, lo) || macro_uses(&dest)
                || address_taken(function.body(), &cs(&dest))
                || source[lo..hi] != clean[lo..hi]
                || finditer(&re(&format!(r"\b{dest}\b")), function.body(), 0, function.body().len()).len() != 3
            {
                continue;
            }
            let declaration = re_m(&format!(r"^[ \t]*(u16)[ \t]+{dest};[ \t]*\r?$"));
            let [decl] = &finditer(&declaration, clean, scope as usize + 1, lo)[..] else { continue };
            let (type_lo, type_hi) = span(decl, 1);
            if enclosing_block(clean, type_lo as isize, outer) != Some(scope)
                || source[type_lo..type_hi] != clean[type_lo..type_hi]
            {
                continue;
            }
            let store = re_m(&format!(
                r"^([ \t]*)({IDENT})->ba = \(s16\) \(\(\(u32\) \(({IDENT}) & 0xFF\)\) \+ {dest}\);(\r?\n)"
            ));
            let [write] = &finditer(&store, clean, hi, stop)[..] else { continue };
            let (start, end) = span(write, 0);
            let output = spell(group(clean, write, 2));
            let alpha = spell(group(clean, write, 3));
            if source[start..end] != clean[start..end]
                || [&output, &alpha].into_iter().any(|name| macro_uses(name))
                || macro_uses("ba")
            {
                continue;
            }
            let temporary = super::compiler_phase_repairs::fresh(source, &context, "highThirdBlue");
            let indent = spell(group(clean, write, 1));
            let newline = spell(group(clean, write, 4));
            let padding = spell(group(clean, &hit, 3));
            let capture_newline = if source[lo..hi].ends_with(&['\r', '\n']) { "\r\n" } else { "\n" };
            let capture = cs(&format!("{padding}{dest} = ({word} & 0x1F) * 8;{capture_newline}"));
            let packed = cs(&format!(
                "{indent}{{{newline}{indent}s32 {temporary} = (s32) ((u32) {dest} << 0x10);{newline}\
                 {indent}{temporary} >>= 8;{newline}\
                 {indent}{output}->ba = (s16) (((u32) ({alpha} & 0xFF)) + {temporary});{newline}\
                 {indent}}}{newline}"
            ));
            proposals.push((cs(OVERLAY_PACK_AT_STORE), edit(source, &[
                (type_lo, type_hi, cs("s16")), (lo, hi, capture), (start, end, packed),
            ])));
        }
    }
    // Keep the shifted blue expression intact when restoring the order of
    // the independent green and blue captures from the same private word.
    let blue_before_green = re_m(&format!(concat!(
        r"^[ \t]*({id}) = \(u16\) \(\(u32\) \(({id}) & 0xF800\) >> 8\);\r?\n",
        r"([ \t]*({id}) = \(\(u32\)[ \t]*\2 << 3\) & 0xF8U;\r?\n)",
        r"([ \t]*({id}) = \(u16\) \(\(u32\) \(\2 & 0x7E0\) >> 3\);\r?\n)"
    ), id = IDENT));
    for hit in finditer(&blue_before_green, clean, function.opening + 1, function.end)
        .into_iter().filter(|hit| {
            let (start, end) = span(hit, 0);
            let bindings = [1, 2, 4, 6].map(|id| spell(group(clean, hit, id)));
            bindings.iter().collect::<BTreeSet<_>>().len() == bindings.len()
                && bindings.iter().all(|value| locals(value, start))
                && matches!(super::pattern_repairs::rstrip(&clean[..start]).last(), Some(';' | '{' | '}'))
                && source[start..end] == clean[start..end]
        }).take(8)
    {
        let (lo, mid) = span(&hit, 3);
        let (_, hi) = span(&hit, 5);
        let replacement = [&source[mid..hi], &source[lo..mid]].concat();
        proposals.push((cs(GREEN_BEFORE_SHIFTED_BLUE), edit(source, &[(lo, hi, replacement)])));
    }
    proposals
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    if name != "gather_rgb565_blue.variants" {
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

    const TYPES: &str = "typedef signed short s16; typedef unsigned short u16; typedef signed int s32; typedef unsigned int u32;";

    const SEED: &str = concat!(
        "void draw(s32 variant) {\n",
        "u16 left;\nu16 right;\nu16 a;\nu16 b;\nu16 c;\nu16 d;\nu16 e;\nu16 f;\n",
        "if (variant) {\n",
        "left = texture[0];\nright = texture[1];\n",
        "M2C_FIELD(cache, u16 *, 0) = tex0;\n",
        "a = (u16) ((u32) (left & 0xF800) >> 8);\n",
        "b = (u16) ((u32) (left & 0x7E0) >> 3);\n",
        "d = (u16) ((u32) (right & 0xF800) >> 8);\n",
        "e = (u16) ((u32) (right & 0x7E0) >> 3);\n",
        "c = (left & 0x1F) * 8;\n",
        "f = (right & 0x1F) * 8;\n",
        "M2C_FIELD(cache, u16 *, 2) = tex1;\n",
        "emit(a, b, c, d, e, f);\n}\n}",
    );

    #[test]
    fn puts_the_direct_green_before_the_shifted_blue() {
        let source = concat!(
            "void draw(void) {\nu16 word;\nu16 red;\nu16 green;\nu16 blue;\n",
            "word = texture[0];\n",
            "red = (u16) ((u32) (word & 0xF800) >> 8);\n",
            "blue = ((u32)word << 3) & 0xF8U;\n",
            "green = (u16) ((u32) (word & 0x7E0) >> 3);\n",
            "emit(red, green, blue);\n}\n",
        );
        let children = |code: &str| {
            variants(&cs(code), &cs("draw"), &cs(TYPES)).into_iter()
                .filter(|(family, _)| *family == cs(GREEN_BEFORE_SHIFTED_BLUE)).collect::<Vec<_>>()
        };
        let blue = "blue = ((u32)word << 3) & 0xF8U;\n";
        let green = "green = (u16) ((u32) (word & 0x7E0) >> 3);\n";
        let expected = source.replace(&format!("{blue}{green}"), &format!("{green}{blue}"));
        assert_eq!(children(source), vec![(cs(GREEN_BEFORE_SHIFTED_BLUE), cs(&expected))]);
        for code in [
            source.replace("u16 blue;", "volatile u16 blue;"),
            source.replace("emit(red, green, blue);", "emit(red, green, &blue);"),
            source.replace("green = (u16)", "blue = (u16)"),
            source.replace("red = (u16)", "if (word)\nred = (u16)"),
            source.replace("word & 0x7E0", "red & 0x7E0"),
        ] {
            assert!(children(&code).is_empty(), "{code}");
        }
    }

    #[test]
    fn gathers_the_packed_blue_with_its_red_and_green() {
        let setup = "#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))\n";
        let code = concat!(
            "void draw(s32 variant) {\n",
            "u16 word;\nu16 red;\nu16 green;\n",
            "if (variant) {\nu16 blue;\n",
            "word = M2C_FIELD(input, u16 *, 6);\n",
            "M2C_FIELD(cache, u16 *, 0) = tex0;\n",
            "red = ((u32) (word & 0xF800) >> 8);\n",
            "green = (u16) ((u32) (word & 0x7E0) >> 3);\n",
            "M2C_FIELD(cache, u16 *, 2) = tex1;\n",
            "if (variant > 1) {\ngoto draw_packet;\n}\n",
            "draw_packet:\n",
            "consume(red, green);\n",
            "blue = (u32) (word & 0x1F) << 11;\n",
            "out->ba = (s16) (alpha + blue);\n",
            "}\n}\n",
        );
        let children = |text: &str, wanted: &str| {
            variants(&cs(&format!("{setup}{text}")), &cs("draw"), &cs(TYPES))
                .into_iter().filter(|(family, _)| *family == cs(wanted))
                .map(|(_, child)| spell(&child)).collect::<Vec<_>>()
        };
        let blue = "blue = (u32) (word & 0x1F) << 11;\n";
        let expected = code.replace(blue, "").replace(
            "M2C_FIELD(cache, u16 *, 2)", &format!("{blue}M2C_FIELD(cache, u16 *, 2)"),
        );
        assert_eq!(children(code, OVERLAY_BLUE), [format!("{setup}{expected}")]);
        let overlay_form = |text: &str| {
            text.replace("red = ((u32)", "red = (s16) ((u32)")
                .replace("(alpha + blue)", "(((u32) (alpha & 0xFF)) + blue)")
        };
        assert_eq!(children(&overlay_form(code), OVERLAY_BLUE), [format!("{setup}{}", overlay_form(&expected))]);
        let side_effect = overlay_form(code).replace("alpha & 0xFF", "read_alpha() & 0xFF");
        assert!(children(&side_effect, OVERLAY_BLUE).is_empty());
        let unscaled = code.replace(blue, "blue = (u32)blue << 8;\n").replace(
            "M2C_FIELD(cache, u16 *, 2)",
            "blue = (word & 0x1F) * 8;\nM2C_FIELD(cache, u16 *, 2)",
        );
        assert_eq!(children(code, OVERLAY_UNSCALED_BLUE), [format!("{setup}{unscaled}")]);
        for rejected in [
            code.replace("u16 word;", "u16 word;\nif (variant) goto draw_packet;"),
            code.replace("u16 word;", "u16 word;\nif (variant) goto draw_packet;")
                .replace("}\ndraw_packet:", "} draw_packet:"),
            code.replace("consume(red, green);", "consume(red, green, blue);"),
            code.replace("consume(red, green);", "word = other;"),
            code.replace("u16 blue;", "volatile u16 blue;"),
            code.replace("consume(red, green);", "consume(red, green, &word);"),
            code.replace(blue, &format!("if (variant)\n{blue}")),
        ] {
            assert!(children(&rejected, OVERLAY_BLUE).is_empty(), "{rejected}");
            assert!(children(&rejected, OVERLAY_UNSCALED_BLUE).is_empty(), "{rejected}");
        }
    }

    #[test]
    fn packs_the_bounded_signed_blue_halfword_at_the_write() {
        let source = concat!(
            "void draw(void) {\nu16 word;\nu16 red;\nu16 green;\nu16 blue;\n",
            "word = input;\nred = ((u32) (word & 0xF800) >> 8);\n",
            "green = (u16) ((u32) (word & 0x7E0) >> 3);\n",
            "blue = (u32) (word & 0x1F) << 11;\n",
            "out->rg = (s16) (red + green);\n",
            "out->ba = (s16) (((u32) (alpha & 0xFF)) + blue);\n}\n",
        );
        let select = |input: &str| variants(&cs(input), &cs("draw"), &cs(TYPES))
            .into_iter().filter(|(tag, _)| tag == &cs(OVERLAY_PACK_AT_STORE)).collect::<Vec<_>>();
        let expected = source.replace("u16 blue;", "s16 blue;")
            .replace("blue = (u32) (word & 0x1F) << 11;", "blue = (word & 0x1F) * 8;")
            .replace("out->ba = (s16) (((u32) (alpha & 0xFF)) + blue);", concat!(
                "{\ns32 highThirdBlue = (s32) ((u32) blue << 0x10);\n",
                "highThirdBlue >>= 8;\nout->ba = (s16) (((u32) (alpha & 0xFF)) + highThirdBlue);\n}"
            ));
        assert_eq!(select(source), [(cs(OVERLAY_PACK_AT_STORE), cs(&expected))]);
        for invalid in [
            source.replace("u16 blue;", "volatile u16 blue;"),
            source.replace("out->rg", "escape(&blue);\nout->rg"),
            source.replace("word & 0x1F", "word & 0xFF"),
            source.replace("alpha & 0xFF", "f() & 0xFF"),
            source.replace("out->rg", "use(blue);\nout->rg"),
        ] {
            assert!(select(&invalid).is_empty(), "{invalid}");
        }
    }

    #[test]
    fn gathers_the_same_component_group_across_matching_blocks() {
        let branch = &SEED[SEED.find("if (variant)").unwrap()..SEED.len() - 1];
        let source = SEED.strip_suffix('}').unwrap().to_string() + branch + "}";
        let output: Vec<_> = variants(&cs(&source), &cs("draw"), &cs(TYPES))
            .into_iter()
            .filter(|(family, _)| *family != cs(BLUE_SHIFT))
            .collect();
        assert_eq!(output.len(), 4);
        let second = spell(&output[1].1);
        assert_eq!(
            second
                .matches("e = (u16) ((u32) (right & 0x7E0) >> 3);\nf =")
                .count(),
            2
        );
        assert_eq!(
            second
                .matches("b = (u16) ((u32) (left & 0x7E0) >> 3);\nd =")
                .count(),
            2
        );
    }

    #[test]
    fn also_tests_blue_between_red_and_green_when_other_decodes_are_already_adjacent() {
        let after = "c = (left & 0x1F) * 8;\n";
        let green = "b = (u16) ((u32) (left & 0x7E0) >> 3);\n";
        let source = SEED
            .replace(after, "")
            .replace(green, &format!("{green}{after}"));
        let output = variants(&cs(&source), &cs("draw"), &cs(TYPES));
        assert!(output
            .iter()
            .any(|(_, candidate)| spell(candidate).contains(&format!("{after}{green}"))));
    }

    #[test]
    fn can_delay_an_early_red_past_the_first_texture_write() {
        let header = format!("{TYPES}\n#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))");
        let src = SEED
            .replace("u16 a;", "u16 a;\nu16 third;\nu16 earlyRed;\nu16 thirdGreen;")
            .replace("M2C_FIELD(cache, u16 *, 0) = tex0;", concat!(
                "earlyRed = ((u32) (third & 0xF800) >> 8);\n",
                "tailIndex = ((Face *)face)->indices[1];\n",
                "palette = tailIndex >> 0xC;\n",
                "tailColor = M2C_FIELD(table + tailIndex, u16 *, 6);\n",
                "M2C_FIELD(cache, u16 *, 0) = tex0;",
            ))
            .replace("c = (left & 0x1F) * 8;\nf = (right & 0x1F) * 8;",
                     "f = (right & 0x1F) * 8;\nthirdGreen = ((u32) (third & 0x7E0) >> 3);\nc = (left & 0x1F) * 8;");
        let output = variants(&cs(&src), &cs("draw"), &cs(&header));
        let red = output
            .iter()
            .find(|(family, _)| *family == cs(RED_FAMILY))
            .unwrap();
        assert!(spell(&red.1).contains("e = (u16) ((u32) (right & 0x7E0) >> 3);\nearlyRed ="));
        let intervening_use = src.replace("palette = tailIndex", "palette = earlyRed + tailIndex");
        assert!(variants(&cs(&intervening_use), &cs("draw"), &cs(&header))
            .iter()
            .all(|(family, _)| *family != cs(RED_FAMILY)));
    }

    #[test]
    fn can_advance_the_green_of_an_already_staged_neighbor() {
        let source = SEED
            .replace(
                "u16 a;",
                "u16 a;\nu16 third;\nu16 thirdRed;\nu16 thirdGreen;",
            )
            .replace(
                "c = (left & 0x1F) * 8;\nf = (right & 0x1F) * 8;",
                concat!(
                    "thirdRed = ((u32) (third & 0xF800) >> 8);\n",
                    "f = (right & 0x1F) * 8;\n",
                    "thirdGreen = ((u32) (third & 0x7E0) >> 3);\n",
                    "c = (left & 0x1F) * 8;",
                ),
            );
        let output = variants(&cs(&source), &cs("draw"), &cs(TYPES));
        let green = output
            .iter()
            .find(|(family, _)| *family == cs(GREEN_FAMILY))
            .unwrap();
        assert!(spell(&green.1).contains("thirdGreen = ((u32) (third & 0x7E0) >> 3);\nd ="));
        let unsafe_source = source.replace(
            "f = (right & 0x1F) * 8;",
            "consume(thirdGreen);\nf = (right & 0x1F) * 8;",
        );
        assert!(!variants(&cs(&unsafe_source), &cs("draw"), &cs(TYPES))
            .iter()
            .any(|(family, _)| *family == cs(GREEN_FAMILY)));
    }

    #[test]
    fn restores_the_later_blue_placement_when_blue_already_precedes_green() {
        let blue = "c = (left & 0x1F) * 8;\n";
        let green = "b = (u16) ((u32) (left & 0x7E0) >> 3);\n";
        let seed = SEED
            .replace(blue, "")
            .replace(green, &format!("{blue}{green}"));
        let output = variants(&cs(&seed), &cs("draw"), &cs(TYPES));
        assert!(output
            .iter()
            .any(|(_, source)| spell(source).contains(&format!("{green}{blue}"))));
    }

    #[test]
    fn advances_the_native_blue_after_its_red_load() {
        let header = format!("{TYPES}\n#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))");
        let source = concat!(
            "void draw(void) {\n",
            "u16 packed;\nu16 red;\nu16 blue;\n",
            "packed = M2C_FIELD((((texture[-1] & 0xFFF) * 8) + base), u16 *, 6);\n",
            "red = (u16) ((u32) (packed & 0xF800) >> 8);\n",
            "nibble = texture[-2];\n",
            "texword = texture[0];\n",
            "newValue = ((texword >> 8) * 0x10);\n",
            "green = (u16) ((u32) (packed & 0x7E0) >> 3);\n",
            "next = M2C_FIELD((((nibble & 0xFFF) * 8) + base), u16 *, 6);\n",
            "blue = (packed & 0x1F) * 8;\n",
            "draw_out(red, blue);\n}",
        );
        let output = variants(&cs(source), &cs("draw"), &cs(&header));
        let (_, native) = output
            .iter()
            .find(|(family, _)| *family == cs(NATIVE_BLUE))
            .unwrap();
        assert!(spell(native).contains("red = (u16) ((u32) (packed & 0xF800) >> 8);\nblue ="));
        for altered in [
            source.replace("nibble = texture", "use(blue);\nnibble = texture"),
            source.replace("nibble = texture[-2];", "packed = changed;"),
            source.replace("draw_out(red, blue)", "draw_out(red, &blue)"),
        ] {
            assert!(!variants(&cs(&altered), &cs("draw"), &cs(&header))
                .iter()
                .any(|(family, _)| *family == cs(NATIVE_BLUE)));
        }
    }

    #[test]
    fn shifts_only_the_decode_that_has_sibling_red_and_green() {
        let source = concat!(
            "void shade(void) {\nu16 input;\nu16 r;\nu16 g;\nu16 b;\n",
            "r = (u16) ((u32) (input & 0xF800) >> 8);\n",
            "g = (u16) ((u32) (input & 0x7E0) >> 3);\n",
            "b = (input & 0x1F) * 8;\nconsume(r, g, b);\n}\n",
        );
        let header = cs(concat!(
            "typedef short s16;\ntypedef unsigned short u16;\n",
            "typedef int s32;\ntypedef unsigned int u32;\n",
        ));
        let children = |candidate: &str| variants(&cs(candidate), &cs("shade"), &header)
            .into_iter().filter(|(family, _)| *family == cs(BLUE_SHIFT)).collect::<Vec<_>>();
        assert_eq!(children(source), vec![(
            cs(BLUE_SHIFT),
            cs(&source.replace("(input & 0x1F) * 8", "((u32)input << 3) & 0xF8U")),
        )]);
        assert!(children(&source.replace("input & 0x7E0", "unrelated & 0x7E0")).is_empty());
    }

    #[test]
    fn masks_native_blue_before_scaling_when_the_sibling_channels_match() {
        let code = concat!(
            "void draw(u16 packed) {\nu16 word;\nu16 red;\nu16 green;\ns16 blue;\n",
            "word = packed;\n",
            "red = (u16) ((u32) (word & 0xF800) >> 8);\n",
            "green = (u16) ((u32) (word & 0x7E0) >> 3);\n",
            "blue = ((u32)word << 3) & 0xF8U;\n",
            "consume(red, green, blue);\n}\n"
        );
        let children = |source: &str, header: &str| {
            variants(&cs(source), &cs("draw"), &cs(header))
                .into_iter()
                .filter(|(family, _)| *family == cs(BLUE_MASK))
                .collect::<Vec<_>>()
        };
        let expected = code.replace("((u32)word << 3) & 0xF8U", "(word & 0x1F) * 8");
        assert_eq!(children(code, TYPES), [(cs(BLUE_MASK), cs(&expected))]);
        for invalid in [
            code.replace("word & 0x7E0", "packed & 0x7E0"),
            code.replace("s16 blue;", "volatile s16 blue;"),
            code.replace("consume(red, green, blue)", "consume(red, green, &blue)"),
            code.replace(" & 0xF8U;", " & 0xF0U;"),
        ] {
            assert!(children(&invalid, TYPES).is_empty(), "{invalid}");
        }
        assert!(children(code, &format!("{TYPES}\n#define blue output\n")).is_empty());
    }

    #[test]
    fn masks_shifted_native_green_from_the_same_packed_word() {
        let header = format!("{TYPES}\n#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))");
        let source = concat!(
            "void draw(void) {\nu16 packed;\nu16 red;\nu16 green;\nu16 blue;\n",
            "packed = M2C_FIELD((((texture[-1] & 0xFFF) * 8) + base), u16 *, 6);\n",
            "red = (u16) ((u32) (packed & 0xF800) >> 8);\n",
            "green = (u16) ((((u32) packed >> 3) & 0xFC));\n",
            "blue = (packed & 0x1F) * 8;\nconsume(red, green, blue);\n}\n"
        );
        let children = |code: &str| {
            variants(&cs(code), &cs("draw"), &cs(&header))
                .into_iter()
                .filter(|(family, _)| *family == cs(NATIVE_GREEN_MASK))
                .collect::<Vec<_>>()
        };
        let expected = source.replace(
            "((((u32) packed >> 3) & 0xFC))",
            "((u32) (packed & 0x7E0) >> 3)",
        );
        assert_eq!(children(source), [(cs(NATIVE_GREEN_MASK), cs(&expected))]);
        assert!(children(&source.replace("0xFC", "0xF8")).is_empty());
        assert!(children(&source.replace("blue = (packed", "blue = (other")).is_empty());
        assert!(children(&source.replace("u16 green;", "volatile u16 green;")).is_empty());
    }

    #[test]
    fn shifts_the_first_native_green_before_applying_the_scaled_mask() {
        let header = format!("{TYPES}\n#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))");
        let source = concat!(
            "void draw(void) {\nu16 packed;\nu16 red;\nu16 green;\n",
            "packed = M2C_FIELD((((texture[-1] & 0xFFF) * 8) + base), u16 *, 6);\n",
            "red = (u16) ((u32) (packed & 0xF800) >> 8);\n",
            "green = (u16) ((u32) (packed & 0x7E0) >> 3);\ndraw_out(red, green);\n}"
        );
        let choices = variants(&cs(source), &cs("draw"), &cs(&header));
        let (_, updated) = choices
            .iter()
            .find(|(family, _)| *family == cs(NATIVE_GREEN_SHIFT))
            .unwrap();
        assert!(spell(updated).contains("green = (u16) ((((u32) packed >> 3) & 0xFC));"));
        let (declarations, statements) = source.split_once("packed = M2C_FIELD").unwrap();
        let arm = format!("packed = M2C_FIELD{}", statements.trim_end_matches('}'));
        let paired = format!("{declarations}{{\n{arm}}}\n{{\n{arm}}}\n}}");
        let paired_choices = variants(&cs(&paired), &cs("draw"), &cs(&header));
        let edits: Vec<_> = paired_choices
            .iter()
            .filter(|(family, _)| *family == cs(NATIVE_GREEN_SHIFT))
            .map(|(_, child)| spell(child).matches("& 0xFC").count())
            .collect();
        assert_eq!(edits, vec![2, 1, 1]);
        let changed = source.replace("green = (u16)", "packed = other;\ngreen = (u16)");
        assert!(!variants(&cs(&changed), &cs("draw"), &cs(&header))
            .iter()
            .any(|(family, _)| *family == cs(NATIVE_GREEN_SHIFT)));
    }

    #[test]
    fn delays_the_native_blue_past_the_independent_neighbor() {
        let header = format!("{TYPES}\n#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))");
        let source = concat!(
            "void draw(void) {\n",
            "u16 packed;\nu16 red;\nu16 blue;\nu16 index;\nu16 texword;\n",
            "s16 scaled;\nu16 palette;\nu16 green;\nu16 neighbor;\n",
            "packed = M2C_FIELD((((texture[-1] & 0xFFF) * 8) + base), u16 *, 6);\n",
            "red = (u16) ((u32) (packed & 0xF800) >> 8);\n",
            "blue = (packed & 0x1F) * 8;\n",
            "index = texture[-2];\ntexword = texture[0];\n",
            "scaled = ((texword >> 8) * 0x10);\npalette = index >> 0xC;\n",
            "green = (u16) ((((u32) packed >> 3) & 0xFC));\n",
            "neighbor = M2C_FIELD((((index & 0xFFF) * 8) + base), u16 *, 6);\n",
            "draw_out(red, blue, green, neighbor);\n}"
        );
        let delayed = |text: &str| {
            variants(&cs(text), &cs("draw"), &cs(&header))
                .into_iter()
                .filter(|(family, _)| *family == cs(NATIVE_BLUE_DELAY))
                .map(|(_, next)| spell(&next))
                .collect::<Vec<_>>()
        };
        let blue = "blue = (packed & 0x1F) * 8;\n";
        let expected = source.replace(blue, "").replace("draw_out(", &format!("{blue}draw_out("));
        assert_eq!(delayed(source), vec![expected]);
        let short = source.replace("scaled = ((texword >> 8) * 0x10);\n", "");
        assert_eq!(delayed(&short).len(), 1);
        for changed in [
            source.replace("index = texture[-2];", "consume(blue);\nindex = texture[-2];"),
            source.replace("u16 palette;", "volatile u16 palette;"),
            source.replace("packed >> 3", "blue >> 3"),
            source.replace("draw_out(red, blue", "draw_out(red, &blue"),
            source.replace("index = texture[-2];", "blue = texture[-2];"),
        ] {
            assert!(delayed(&changed).is_empty(), "{changed}");
        }
    }

    #[test]
    fn delays_blue_past_the_following_words_red_and_green() {
        let header = format!("{TYPES}\n#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))");
        let source = concat!(
            "void draw(void) {\nu16 packed;\nu16 neighbor;\nu16 blue;\nu16 red;\nu16 green;\n",
            "packed = M2C_FIELD(colors, u16 *, 6);\n",
            "neighbor = M2C_FIELD(other, u16 *, 6);\n",
            "blue = (packed & 0x1F) * 8;\n",
            "red = ((u32) (neighbor & 0xF800) >> 8);\n",
            "green = (u16) ((u32) (neighbor & 0x7E0) >> 3);\n",
            "draw_out(red, blue, green);\n}"
        );
        let delayed = |text: &str| {
            variants(&cs(text), &cs("draw"), &cs(&header))
                .into_iter()
                .filter(|(family, _)| *family == cs(NATIVE_BLUE_DELAY))
                .map(|(_, next)| spell(&next))
                .collect::<Vec<_>>()
        };
        let blue = "blue = (packed & 0x1F) * 8;\n";
        let expected = source.replace(blue, "").replace("draw_out(", &format!("{blue}draw_out("));
        assert_eq!(delayed(source), vec![expected]);
        for changed in [
            source.replace("u16 green;", "volatile u16 green;"),
            source.replace("red = ((u32)", "packed = ((u32)"),
            source.replace("green = (u16)", "blue = (u16)"),
            source.replace("draw_out(red, blue", "draw_out(red, &blue"),
        ] {
            assert!(delayed(&changed).is_empty(), "{changed}");
        }
    }

    #[test]
    fn advances_shifted_blue_unless_the_neighboring_address_reads_it() {
        let header = format!("{TYPES}\n#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))");
        let source = concat!(
            "void draw(void) {\nu16 packed;\nu16 neighbor;\nu16 blue;\nu16 red;\nu16 green;\n",
            "packed = M2C_FIELD(colors, u16 *, 6);\n",
            "red = (u16) ((u32) (packed & 0xF800) >> 8);\n",
            "green = (u16) ((u32) (packed & 0x7E0) >> 3);\n",
            "neighbor = M2C_FIELD(other, u16 *, 6);\n",
            "blue = ((u32)packed << 3) & 0xF8U;\n",
            "draw_out(red, blue, green, neighbor);\n}"
        );
        let advanced = |text: &str| {
            variants(&cs(text), &cs("draw"), &cs(&header))
                .into_iter()
                .filter(|(family, _)| *family == cs(NATIVE_BLUE))
                .map(|(_, next)| spell(&next))
                .collect::<Vec<_>>()
        };
        let blue = "blue = ((u32)packed << 3) & 0xF8U;\n";
        let expected = source.replace(blue, "").replace("green = ", &format!("{blue}green = "));
        assert_eq!(advanced(source), vec![expected]);
        for changed in [
            source.replace("M2C_FIELD(other,", "M2C_FIELD(other + blue,"),
            source.replace("neighbor = M2C_FIELD", "packed = M2C_FIELD"),
            source.replace("draw_out(red, blue", "draw_out(red, &blue"),
            source.replace("u16 blue;", "volatile u16 blue;"),
        ] {
            assert!(advanced(&changed).is_empty(), "{changed}");
        }
    }

    #[test]
    fn advances_masked_blue_before_the_next_words_load_and_decodes() {
        let header = format!("{TYPES}\n#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))");
        let source = concat!(
            "void draw(void) {\nu16 packed;\nu16 peer;\nu16 blue;\nu16 red;\nu16 green;\n",
            "u16 peerRed;\nu16 peerGreen;\n",
            "packed = M2C_FIELD(colors, u16 *, 6);\n",
            "green = (u16) ((u32) (packed & 0x7E0) >> 3);\n",
            "red = (u16) ((u32) (packed & 0xF800) >> 8);\n",
            "peer = M2C_FIELD(other, u16 *, 6);\n",
            "peerRed = ((u32) (peer & 0xF800) >> 8);\n",
            "peerGreen = (u16) ((u32) (peer & 0x7E0) >> 3);\n",
            "blue = (packed & 0x1F) * 8;\n",
            "draw_out(red, blue, green, peerRed, peerGreen);\n}"
        );
        let advanced = |text: &str| {
            variants(&cs(text), &cs("draw"), &cs(&header))
                .into_iter()
                .filter(|(family, _)| *family == cs(NATIVE_BLUE))
                .map(|(_, next)| spell(&next))
                .collect::<Vec<_>>()
        };
        let blue = "blue = (packed & 0x1F) * 8;\n";
        let expected = source.replace(blue, "").replace("peer = ", &format!("{blue}peer = "));
        assert_eq!(advanced(source), vec![expected]);
        for changed in [
            source.replace("M2C_FIELD(other,", "M2C_FIELD(other + blue,"),
            source.replace("M2C_FIELD(other,", "M2C_FIELD(other + (packed = value),"),
            source.replace("peerGreen = (u16)", "blue = (u16)"),
            source.replace("u16 peerRed;", "volatile u16 peerRed;"),
            source.replace("draw_out(red, blue", "draw_out(red, &blue"),
        ] {
            assert!(advanced(&changed).is_empty(), "{changed}");
        }
    }

    #[test]
    fn stops_at_unknown_stores_calls_or_exposed_values() {
        for changed in [
            SEED.replace("c = (left", "call();\nc = (left"),
            SEED.replace("c = (left", "left = changed;\nc = (left"),
            SEED.replace("c = (left", "entry:\nc = (left"),
            SEED.replace("u16 f;", "volatile u16 f;"),
            SEED.replace("emit(a, b, c, d, e, f)", "emit(a, b, c, d, e, &f)"),
        ] {
            assert!(
                variants(&cs(&changed), &cs("draw"), &cs(TYPES))
                    .iter()
                    .all(|(family, _)| *family == cs(BLUE_SHIFT)),
                "{changed}"
            );
        }
        for macro_text in ["#define f alias", "#define escape() \\\n &f"] {
            assert!(variants(
                &cs(SEED),
                &cs("draw"),
                &cs(&format!("{TYPES}\n{macro_text}"))
            )
            .iter().all(|(family, _)| *family == cs(BLUE_SHIFT)));
        }
    }
}
