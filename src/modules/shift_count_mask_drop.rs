//! A variable shift count masked to its low five bits, `x << (n & 31)`, written without the mask: `x << n`.
//!
//! MIPS `sllv`/`srlv`/`srav` read only the low five bits of the count register, so the mask computes nothing the
//! instruction does not already do, and the original C (`(2 << (6 - h) * 2) - 1` in a 785-instruction SN GCC 2.7.2
//! update routine of an N64 game) had none. A mask written for C's sake (a count of 32 or more is undefined in C)
//! costs an `andi rX, rY, 0x1f` into a fresh register, and that register then feeds the `sllv`: the one extra row and
//! the one register row of a 105 that was exact without it. Nothing in the library removed it: the shift families
//! retype, stage or split shifts, and the mask families narrow values, so the permuter never proposed the plain
//! count. MIPS only: other processors' shifts (PowerPC's `slw` reads six bits) do not ignore the masked bits.
use super::integer_repair_support::{edit, view};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;
const FAMILY: &str = "shift_count_mask_drop";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 169,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

/// The index just past the parenthesis that closes the one opening at `open`, in blanked text.
fn closing(clean: &[char], open: usize, end: usize) -> Option<usize> {
    let mut depth = 0usize;
    for (i, &c) in clean.iter().enumerate().take(end).skip(open) {
        match c {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i + 1);
                }
            }
            ';' | '{' | '}' => return None,
            _ => {}
        }
    }
    None
}

/// `31`, `0x1f`, `0x1F`, with an optional `u`/`U` suffix.
fn is_five_bit_mask(literal: &str) -> bool {
    let body = literal.trim_end_matches(['u', 'U']);
    body == "31" || body.eq_ignore_ascii_case("0x1f") || body.eq_ignore_ascii_case("0x01f")
}

/// The count's text without its mask, when `inner` (the text between the count's parentheses) is `E & 31` at its top
/// level and nothing there binds looser than `&` (`a | b & 31` masks only `b`).
fn unmasked(inner: &[char]) -> Option<Text> {
    let mut depth = 0i32;
    let mut amp = None;
    let n = inner.len();
    let mut i = 0;
    while i < n {
        let c = inner[i];
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            _ if depth > 0 => {}
            '|' | '^' | '?' | ',' | '=' => return None,
            '&' => {
                if i + 1 < n && inner[i + 1] == '&' {
                    return None;
                }
                // A unary `&` (an address) has an operator or nothing before it; a binary one has an operand.
                let before = inner[..i].iter().rev().find(|c| !c.is_whitespace());
                if matches!(before, Some(b) if b.is_alphanumeric() || *b == '_' || *b == ')' || *b == ']') {
                    if amp.is_some() {
                        return None;
                    }
                    amp = Some(i);
                }
            }
            _ => {}
        }
        i += 1;
    }
    let amp = amp?;
    let literal: String = inner[amp + 1..].iter().collect::<String>().trim().to_string();
    if !is_five_bit_mask(&literal) {
        return None;
    }
    let left: String = inner[..amp].iter().collect::<String>().trim().to_string();
    if left.is_empty() {
        return None;
    }
    // A plain name, a number or a cast of a name needs no parentheses of its own after `<<`.
    let simple = {
        let mut rest = left.as_str();
        if let Some(stripped) = rest.strip_prefix('(') {
            match stripped.find(')') {
                Some(close)
                    if stripped[..close].chars().all(|c| c.is_alphanumeric() || c == '_' || c == ' ' || c == '*') =>
                {
                    rest = stripped[close + 1..].trim_start();
                }
                _ => rest = "(",
            }
        }
        !rest.is_empty() && rest.chars().all(|c| c.is_alphanumeric() || c == '_')
    };
    Some(if simple { cs(&left) } else { cs(&format!("({left})")) })
}

/// Each masked shift count in the function, unmasked one at a time, then all together when there are several.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let mut sites: Vec<(usize, usize, Text)> = vec![];
    let mut i = part.opening;
    while i + 1 < part.end {
        let pair = (clean[i], clean[i + 1]);
        if !(pair == ('<', '<') || pair == ('>', '>')) || (i > 0 && clean[i - 1] == pair.0) {
            i += 1;
            continue;
        }
        let mut j = i + 2;
        if j < part.end && clean[j] == '=' {
            j += 1;
        }
        while j < part.end && clean[j].is_whitespace() {
            j += 1;
        }
        if j < part.end && clean[j] == '(' {
            if let Some(close) = closing(clean, j, part.end) {
                if let Some(count) = unmasked(&clean[j + 1..close - 1]) {
                    // Rebuild from the source's own text: `clean` has blanked any comment inside the parentheses.
                    let original: String = source[j + 1..close - 1].iter().collect();
                    if !original.contains("/*") && !original.contains("//") {
                        sites.push((j, close, count));
                    }
                }
            }
        }
        i += 2;
    }
    let mut out = vec![];
    for site in &sites {
        let result = edit(source, std::slice::from_ref(site));
        if result != source {
            out.push((cs(FAMILY), result));
        }
    }
    if sites.len() > 1 {
        let result = edit(source, &sites);
        if result != source {
            out.push((cs(FAMILY), result));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    match name {
        "shift_count_mask_drop.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn drops_the_mask_of_a_cast_count() {
        // The shape of the 105 -> 0 step: the mask's `andi` was the only extra instruction.
        let out = run("int f(int h) {\n    int i = (6 - h) * 2;\n    i = (int)((2U << ((unsigned)i & 31U)) - 1U);\n    return i;\n}\n");
        assert_eq!(out, vec!["int f(int h) {\n    int i = (6 - h) * 2;\n    i = (int)((2U << (unsigned)i) - 1U);\n    return i;\n}\n"]);
    }

    #[test]
    fn keeps_parentheses_around_a_compound_count_and_offers_all_together() {
        let out = run("int f(int a, int n) {\n    a >>= (n + 1 & 0x1f);\n    return a << (n & 31);\n}\n");
        assert_eq!(out.len(), 3);
        assert_eq!(out[0], "int f(int a, int n) {\n    a >>= (n + 1);\n    return a << (n & 31);\n}\n");
        assert_eq!(out[1], "int f(int a, int n) {\n    a >>= (n + 1 & 0x1f);\n    return a << n;\n}\n");
        assert_eq!(out[2], "int f(int a, int n) {\n    a >>= (n + 1);\n    return a << n;\n}\n");
    }

    #[test]
    fn leaves_other_masks_and_looser_operators_alone() {
        // A mask that is not the count's low five bits, one binding only part of the count, and a mask of the value.
        assert!(run("int f(int a, int n) { return a << (n & 15); }\n").is_empty());
        assert!(run("int f(int a, int n, int m) { return a << (m | n & 31); }\n").is_empty());
        assert!(run("int f(int a, int n) { return (a & 31) << n; }\n").is_empty());
        assert!(run("int f(int a, int n) { return a < (n & 31); }\n").is_empty());
    }

    #[test]
    fn declares_itself_for_mips() {
        assert_eq!(REPAIR_META.families, &[FAMILY]);
        assert_eq!(REPAIR_META.archs, &["mips"]);
    }
}
