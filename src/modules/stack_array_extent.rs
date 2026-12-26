//! stack_array_extent.py: a stack array handed to a call, grown to the room the target's frame gives it.
//! `variants` answers `None` (keep the Python) when the assembly holds a stack offset or the source an array count that
//! Python's `int(text, 0)` rejects (leading-zero decimal), or a number beyond 30 digits / non-ASCII.
use super::csource::{blank, find};
use super::pattern_repairs::{close, finditer, re, re_m};
use super::stack_extent_repairs::{int0, size_of, stack_marks};

const FAMILY: &str = "stack_array_extent";
type S = Vec<char>;

/// `variants(source, name, asm)`.
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Option<Vec<(S, S)>> {
    let Some(span) = find(source, name) else { return Some(vec![]) };
    if asm.is_empty() {
        return Some(vec![]);
    }
    let clean = blank(source);
    let hi = span.1.min(clean.len());
    let opening = clean[span.0.min(hi)..hi].iter().position(|&c| c == '{').map(|p| p + span.0);
    let end = opening.and_then(|o| close(&clean, o, '{', '}'));
    let (Some(opening), Some(end)) = (opening, end) else { return Some(vec![]) };
    let marks = stack_marks(asm)?;
    let array = re_m(
        r"^([ \t]*)([A-Za-z_]\w*)\s+(sp([0-9A-Fa-f]+))\s*\[\s*(0x[0-9A-Fa-f]+|\d+)\s*\]\s*;",
    );
    let mut result: Vec<(S, S)> = vec![];
    let mut padded: Vec<(S, S)> = vec![];
    for hit in finditer(&array, &clean, opening, end) {
        let g = |k: usize| &clean[hit[2 * k].unwrap()..hit[2 * k + 1].unwrap()];
        let (var, off_text, count_text) = (g(3), g(4), g(5));
        if off_text.len() > 30 {
            return None;
        }
        let offset = i128::from_str_radix(&off_text.iter().collect::<String>(), 16).ok()?;
        let count = int0(count_text).ok()?;
        let Some(size) = size_of(&g(2).iter().collect::<String>()) else { continue };
        if count < 1 {
            continue;
        }
        let rest = &clean[hit[1].unwrap()..end];
        let v: String = var.iter().collect();
        if re(&format!(r"[(,]\s*{v}\s*[,)]")).search(rest, 0).is_none() {
            continue;
        }
        let Some(&later) = marks.iter().find(|&&m| m >= offset + count * size) else { continue };
        let room = later - offset;
        // Filler m2c declared after the buffer that is as long as the gap under it (`spNN - 0x10`, above the outgoing
        // arguments) goes above it, with the buffer the frame's room or two words short of it (-g keeps 8 bytes).
        if room <= 0x400 {
            if let Some(children) = pad_above(source, &clean, hit[0].unwrap(), end, offset, (hit[10].unwrap(), hit[11].unwrap()), room / size, 8 / size) {
                padded.extend(children);
            }
        }
        if room > 0x400 || room / size <= count {
            continue;
        }
        let (c0, c1) = (hit[10].unwrap(), hit[11].unwrap());
        for wanted in (count + 1)..=(room / size) {
            let mut text = source[..c0].to_vec();
            text.extend(wanted.to_string().chars());
            text.extend_from_slice(&source[c1..]);
            result.push((FAMILY.chars().collect(), text));
            if result.len() >= 4 {
                return Some(result);
            }
        }
        let short = room / size - 8 / size;
        if short > count + 4 {
            let mut text = source[..c0].to_vec();
            text.extend(short.to_string().chars());
            text.extend_from_slice(&source[c1..]);
            result.push((FAMILY.chars().collect(), text));
        }
    }
    // a word the compiler spilled keeps the upper half of 8 bytes on a big-endian target: the array ends below them
    if let Some(child) = address_scalars(source, &clean, opening, end, &marks, true) {
        result.insert(0, (FAMILY.chars().collect(), child));
    }
    if let Some(child) = address_scalars(source, &clean, opening, end, &marks, false) {
        // The buffer it just sized may still have m2c's filler after it: offer the filler moved above it too.
        for more in variants(&child, name, asm).unwrap_or_default() {
            if more.1 != child && !padded.contains(&more) {
                padded.push(more);
            }
        }
        result.insert(0, (FAMILY.chars().collect(), child));
    }
    for child in padded {
        if !result.contains(&child) {
            result.push(child);
        }
    }
    Some(result)
}

/// The buffer declared at `at` (its count at `extent`) with the later `pad[K]` of exactly `offset - 0x10` bytes moved
/// above it, sized `short` words under `words` and at `words`.
#[allow(clippy::too_many_arguments)]
fn pad_above(source: &[char], clean: &[char], at: usize, end: usize, offset: i128, extent: (usize, usize), words: i128, short: i128) -> Option<Vec<(S, S)>> {
    let pad = re_m(r"^[ \t]*(?:s32|u32|int)\s+pad\w*\s*\[\s*(0x[0-9A-Fa-f]+|\d+)\s*\]\s*;[ \t]*\n");
    let hit = finditer(&pad, clean, extent.1, end)
        .into_iter()
        .find(|h| int0(&clean[h[2].unwrap()..h[3].unwrap()]).ok().map_or(false, |n| 4 * n == offset - 0x10))?;
    let (from, to) = (hit[0]?, hit[1]?);
    let line = clean[..at].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
    let mut children = vec![];
    for wanted in [words - short, words] {
        if wanted < 1 {
            continue;
        }
        let mut text = source[..line].to_vec();
        text.extend_from_slice(&source[from..to]);
        text.extend_from_slice(&source[line..extent.0]);
        text.extend(wanted.to_string().chars());
        text.extend_from_slice(&source[extent.1..from]);
        text.extend_from_slice(&source[to..]);
        children.push((FAMILY.chars().collect(), text));
    }
    Some(children)
}

/// A text buffer m2c declared as one scalar (`u8 sp18;`, then only `&sp18` handed to calls) is an array that runs to
/// the next stack home: a crash screen's two 0x100-byte sprintf buffers, without which the frame is 0x200 short. All
/// such scalars in one child, since the frame agrees only with every one of them sized.
fn address_scalars(source: &[char], clean: &[char], opening: usize, end: usize, marks: &[i128], spilled: bool) -> Option<S> {
    let scalar = re_m(r"^[ \t]*([A-Za-z_]\w*)\s+(sp([0-9A-Fa-f]{1,4}))\s*;");
    let homes: Vec<i128> = finditer(&re_m(r"^[ \t]*[A-Za-z_][\w \t*]*?\bsp([0-9A-Fa-f]{1,4})\b\s*[;\[=]"), clean, opening, end)
        .iter()
        .filter_map(|h| i128::from_str_radix(&clean[h[2]?..h[3]?].iter().collect::<String>(), 16).ok())
        .collect();
    let mut edits: Vec<(usize, usize, S)> = vec![];
    let mut halves = false;
    for hit in finditer(&scalar, clean, opening, end) {
        let g = |k: usize| &clean[hit[2 * k].unwrap()..hit[2 * k + 1].unwrap()];
        let (kind, var, off_text) = (g(1), g(2), g(3));
        let Some(size) = size_of(&kind.iter().collect::<String>()) else { continue };
        let offset = i128::from_str_radix(&off_text.iter().collect::<String>(), 16).ok()?;
        let Some(later) = marks.iter().chain(homes.iter()).copied().filter(|&m| m > offset).min() else { continue };
        let half = spilled && later % 8 == 4 && offset % 8 == 0 && !homes.contains(&later);
        let room = later - offset - if half { 4 } else { 0 };
        // Under 16 bytes an address-taken scalar is an ordinary out-parameter and its padding.
        if !(16..=0x400).contains(&room) || room % size != 0 {
            continue;
        }
        let v: String = var.iter().collect();
        let mentions = finditer(&re(&format!(r"\b{v}\b")), clean, hit[1].unwrap(), end);
        // Every use takes the address (cast or not): the `&` follows `(`, `,`, `=` or a cast's `)`.
        let before = |to: usize| clean[..to].iter().rposition(|c| !c.is_whitespace());
        let amps: Vec<usize> = mentions
            .iter()
            .filter_map(|m| {
                let at = before(m[0].unwrap()).filter(|&at| clean[at] == '&')?;
                before(at).filter(|&p| "(,=)".contains(clean[p]))?;
                Some(at)
            })
            .collect();
        if amps.is_empty() || amps.len() != mentions.len() {
            continue;
        }
        halves |= half;
        let after = hit[5].unwrap();
        edits.push((after, after, format!("[0x{:X}]", room / size).chars().collect()));
        for (&at, m) in amps.iter().zip(&mentions) {
            edits.push((at, m[0].unwrap(), vec![]));
        }
    }
    if edits.is_empty() || spilled && !halves {
        return None;
    }
    edits.sort();
    let (mut out, mut position): (S, usize) = (vec![], 0);
    for (start, stop, text) in edits {
        out.extend_from_slice(&source[position..start]);
        out.extend(text);
        position = stop;
    }
    out.extend_from_slice(&source[position..]);
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str, asm: &str) -> Vec<String> {
        let c = |t: &str| t.chars().collect::<Vec<_>>();
        variants(&c(src), &c("f"), &c(asm)).unwrap().into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    const ASM: &str = "addiu $a0, $sp, 0x18\naddiu $a0, $sp, 0x118\naddiu $a1, $sp, 0x218\n";

    #[test]
    fn address_only_scalars_become_arrays_up_to_the_next_home() {
        let src = "void f(void)\n{\n    u8 sp18;\n    u8 sp118;\n    u32 sp218;\n\n    g(&sp18);\n    p = (s8 *) &sp118;\n    h(1, &sp218);\n}\n";
        let want = "void f(void)\n{\n    u8 sp18[0x100];\n    u8 sp118[0x100];\n    u32 sp218;\n\n    g(sp18);\n    p = (s8 *) sp118;\n    h(1, &sp218);\n}\n";
        assert_eq!(run(src, ASM), vec![want.to_string()]);
    }

    /// `sw $t0, 0x24($sp)` is a spill: its 8 bytes start at 0x20.
    #[test]
    fn an_array_ends_below_a_spilled_words_slot() {
        let src = "void f(void)\n{\n    u8 sp10;\n\n    g(&sp10);\n}\n";
        let want = |n: &str| format!("void f(void)\n{{\n    u8 sp10[{n}];\n\n    g(sp10);\n}}\n");
        assert_eq!(run(src, "addiu $a0, $sp, 0x10\nsw $t0, 0x24($sp)\n"), vec![want("0x14"), want("0x10")]);
        assert_eq!(run(src, "addiu $a0, $sp, 0x10\nsw $s0, 0x20($sp)\n"), vec![want("0x10")]);
    }

    #[test]
    fn filler_after_the_buffer_moves_above_it() {
        let src = "void f(void)\n{\n    s32 sp38[30];\n    void *p;\n    s32 pad[10];\n\n    g(sp38);\n}\n";
        let want = "void f(void)\n{\n    s32 pad[10];\n    s32 sp38[28];\n    void *p;\n\n    g(sp38);\n}\n";
        assert!(run(src, "addiu $a0, $sp, 0x38\nsw $s0, 0xB0($sp)\n").contains(&want.to_string()));
    }

    #[test]
    fn a_scalar_that_is_read_stays_a_scalar() {
        let src = "void f(void)\n{\n    u8 sp18;\n\n    g(&sp18);\n    h(sp18);\n}\n";
        assert!(run(src, ASM).is_empty());
    }
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "stack_array_extent.variants" => Some(match variants(&text(a[0]), &text(a[1]), &text(a[2])) {
            None => "ni".into(),
            Some(v) => list(&v, |(f, t)| tuple(&[s(f), s(t)])),
        }),
        _ => None,
    }
}
