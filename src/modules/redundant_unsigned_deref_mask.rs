//! Rust-only repair: drop a redundant `& 0xFF` mask on a `u8` dereference (or `& 0xFFFF`
//! on a `u16` dereference).
//!
//! Under IDO 7.1 `-O2`, a redundant `((*((u8 *) expr)) & 0xFF)` mask on an already-unsigned
//! `u8` load emits no `andi` instruction, but still consumes a temporary register in IDO's
//! round-robin temporary allocator, rotating subsequent temporary registers in the block by
//! one slot (`aero-fighters-assaul` `func_802CA21C`: 85 -> 0, resolving 17 register-only
//! diffs in the tail block).
use super::integer_repair_support::{edit, view};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "redundant_unsigned_deref_mask";
const LIMIT: usize = 8;
type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 165,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn find_matching_paren(chars: &[char], open: usize) -> Option<usize> {
    let mut depth = 0i32;
    for (idx, &ch) in chars.iter().enumerate().skip(open) {
        if ch == '(' {
            depth += 1;
        } else if ch == ')' {
            depth -= 1;
            if depth == 0 {
                return Some(idx);
            }
        }
    }
    None
}

fn skip_ws(chars: &[char], mut i: usize, end: usize) -> usize {
    while i < end && chars[i].is_ascii_whitespace() {
        i += 1;
    }
    i
}

fn parse_mask_lit(s: &str) -> Option<u64> {
    let t = s
        .trim()
        .trim_end_matches(|c| matches!(c, 'u' | 'U' | 'l' | 'L'));
    if let Some(hex) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        u64::from_str_radix(hex, 16).ok()
    } else {
        t.parse::<u64>().ok()
    }
}

/// If `expr` (trimmed) is an unsigned narrow dereference:
/// - `*((u8 *) ...)` / `*(unsigned char *) ...` / `M2C_FIELD(..., u8 *, ...)` -> `Some(0xFF)`
/// - `*((u16 *) ...)` / `*(unsigned short *) ...` / `M2C_FIELD(..., u16 *, ...)` -> `Some(0xFFFF)`
fn unsigned_deref_mask(expr: &str) -> Option<u64> {
    let mut s = expr.trim();
    loop {
        if s.starts_with('(') && s.ends_with(')') {
            let chars: Vec<char> = s.chars().collect();
            if find_matching_paren(&chars, 0) == Some(chars.len() - 1) {
                s = s[1..s.len() - 1].trim();
                continue;
            }
        }
        break;
    }

    // Form 1: `* ( (u8 *) ... )` or `*(u8 *) ...`
    if let Some(after_star) = s.strip_prefix('*') {
        let mut inner = after_star.trim_start();
        while inner.starts_with('(') {
            let chars: Vec<char> = inner.chars().collect();
            let close = find_matching_paren(&chars, 0)?;
            let inside: String = chars[1..close].iter().collect();
            let inside_t = inside.trim();
            if let Some(base) = inside_t.strip_suffix('*') {
                match base.trim() {
                    "u8" | "unsigned char" => return Some(0xFF),
                    "u16" | "unsigned short" => return Some(0xFFFF),
                    _ => return None,
                }
            }
            if close + 1 == chars.len() {
                inner = inner[1..inner.len() - 1].trim();
            } else {
                break;
            }
        }
    }

    // Form 2: `M2C_FIELD(base, u8 *, off)` or `M2C_FIELD(base, u16 *, off)`
    if let Some(rest) = s.strip_prefix("M2C_FIELD") {
        let rest = rest.trim_start();
        if rest.starts_with('(') && rest.ends_with(')') {
            let inner = &rest[1..rest.len() - 1];
            let mut parts = Vec::new();
            let mut p = 0i32;
            let mut last = 0usize;
            for (i, ch) in inner.char_indices() {
                match ch {
                    '(' => p += 1,
                    ')' => p -= 1,
                    ',' if p == 0 => {
                        parts.push(inner[last..i].trim());
                        last = i + 1;
                    }
                    _ => {}
                }
            }
            parts.push(inner[last..].trim());
            if parts.len() == 3 {
                if let Some(base) = parts[1].strip_suffix('*') {
                    match base.trim() {
                        "u8" | "unsigned char" => return Some(0xFF),
                        "u16" | "unsigned short" => return Some(0xFFFF),
                        _ => return None,
                    }
                }
            }
        }
    }

    None
}

/// Find `(start, end, replacement)` for parenthesized `( <u8/u16 deref> & 0xFF/0xFFFF )`.
fn find_redundant_masks(source: &[char], clean: &[char], start: usize, end: usize) -> Vec<(usize, usize, Text)> {
    let mut sites = Vec::new();
    let mut i = start;
    while i < end {
        if clean[i] != '(' {
            i += 1;
            continue;
        }
        let Some(close) = find_matching_paren(clean, i) else {
            i += 1;
            continue;
        };
        if close >= end {
            i += 1;
            continue;
        }

        // Look for a single top-level `&` (not `&&`) inside `( ... )`.
        let mut depth = 0i32;
        let mut amp_pos = None;
        let mut multiple = false;
        let mut j = i + 1;
        while j < close {
            match clean[j] {
                '(' => depth += 1,
                ')' => depth -= 1,
                '&' if depth == 0 => {
                    let prev = j.checked_sub(1).map(|k| clean[k]);
                    let next = clean.get(j + 1).copied();
                    if prev != Some('&') && next != Some('&') && next != Some('=') {
                        if amp_pos.is_some() {
                            multiple = true;
                            break;
                        }
                        amp_pos = Some(j);
                    }
                }
                _ => {}
            }
            j += 1;
        }

        if let Some(amp) = amp_pos {
            if !multiple {
                let lhs_str: String = source[i + 1..amp].iter().collect();
                let rhs_str: String = source[amp + 1..close].iter().collect();
                if let (Some(expected_mask), Some(actual_mask)) =
                    (unsigned_deref_mask(&lhs_str), parse_mask_lit(&rhs_str))
                {
                    if expected_mask == actual_mask {
                        let repl = lhs_str.trim();
                        sites.push((i, close + 1, cs(repl)));
                        i = skip_ws(clean, close + 1, end);
                        continue;
                    }
                }
            }
        }

        i += 1;
    }
    sites
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let sites = find_redundant_masks(source, &part.clean, part.opening + 1, part.end);
    if sites.is_empty() {
        return vec![];
    }

    let mut out: Vec<(Text, Text)> = Vec::new();
    if sites.len() > 1 {
        let all_child = edit(source, &sites);
        if all_child != source {
            out.push((cs(FAMILY), all_child));
        }
    }
    for site in sites.into_iter().take(LIMIT) {
        let child = edit(source, &[site]);
        if child != source && !out.iter().any(|(_, t)| t == &child) {
            out.push((cs(FAMILY), child));
            if out.len() >= LIMIT {
                break;
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "redundant_unsigned_deref_mask.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str, name: &str) -> Vec<String> {
        variants(&cs(src), &cs(name))
            .into_iter()
            .map(|(_, t)| t.iter().collect())
            .collect()
    }

    #[test]
    fn drops_redundant_u8_deref_mask() {
        let src = concat!(
            "extern s32 D_80348B50;\n",
            "void func_802CA21C(void *arg0) {\n",
            "  *((u8 *) (((char *) (*((s8 **) (((char *) arg0) + 0x28)))) + 0)) = ((*((u8 *) (((char *) (&D_80348B50)) + 0x4A))) & 0xFF) - 1;\n",
            "}\n",
        );
        let out = run(src, "func_802CA21C");
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("= (*((u8 *) (((char *) (&D_80348B50)) + 0x4A))) - 1;"));
        assert!(!out[0].contains("& 0xFF"));
    }

    #[test]
    fn drops_redundant_m2c_field_u16_mask() {
        let src = concat!(
            "void f(void *p) {\n",
            "  u16 x = (M2C_FIELD(p, u16 *, 4) & 0xFFFF) + 1;\n",
            "}\n",
        );
        let out = run(src, "f");
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("u16 x = M2C_FIELD(p, u16 *, 4) + 1;"));
    }

    #[test]
    fn declines_signed_deref_or_narrower_mask() {
        let signed = concat!(
            "void f(void *p) {\n",
            "  s32 x = ((*((s8 *) p)) & 0xFF) - 1;\n",
            "}\n",
        );
        assert!(run(signed, "f").is_empty());

        let narrower = concat!(
            "void f(void *p) {\n",
            "  u8 x = ((*((u8 *) p)) & 0x7F);\n",
            "}\n",
        );
        assert!(run(narrower, "f").is_empty());
    }
}
