//! Rust-only repair: change the width of one unsigned conversion of a float (`(u32) f` to `(u8) f` or `(u16) f`, and back).
//!
//! GCC MIPS expands every float-to-unsigned conversion through the same `fixuns_trunc` sequence (the compare with
//! 2^31, the `trunc.w.s` arms and the `lui 0x8000; or`). A narrow target type adds a zero-extension to that RTL; when
//! the value is masked right afterwards (`((u8) g << 3) & 0x7C0`, `(u16) x & 0x3FF`) combine folds the extension into
//! the mask, so the final instructions are the same. Hypothesis (gcc-2.7.2 flow.c, local-alloc.c and global.c read,
//! one function measured): the extension insn still exists when flow.c counts each pseudo's references and live
//! length, so a narrow cast lengthens the live ranges that span it and reorders global.c's priority list
//! (`floor_log2 (refs) * refs / live_length`) without changing a single instruction.
//!
//! The case: a gradient fill whose `gDPSetFillColor` packs three float channels with `GPACK_RGBA5551` (KMC gcc 2.7.2
//! -O1, 1173 instructions): the green and blue channel locals had `$f6`/`$f4` where the target has `$f4`/`$f6`.
//! Declaration order, statement order, loop-weight fences and every spelling of the blend left it; `(u8)` on the second
//! half's green conversion alone was exact for those 32 rows (240 -> 80).
//!
//! Each child changes ONE cast occurrence, in the function or in a `#define` body (a macro the function expands): a
//! cast whose operand names a float local or parameter, a float literal, or (inside a macro) one of the macro's
//! parameters.
use super::csource::blank;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "unsigned_conversion_width",
    families: &["unsigned_conversion_width"],
    needs: &["source", "name"],
    order: 80,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "unsigned_conversion_width";
const WIDTHS: [&str; 3] = ["u32", "u16", "u8"];

fn is_ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn words(text: &[char]) -> Vec<String> {
    let mut out = vec![];
    let mut i = 0;
    while i < text.len() {
        if is_ident_char(text[i]) && (i == 0 || !is_ident_char(text[i - 1])) {
            let mut j = i;
            while j < text.len() && is_ident_char(text[j]) {
                j += 1;
            }
            out.push(text[i..j].iter().collect());
            i = j;
        } else {
            i += 1;
        }
    }
    out
}

/// Names declared `f32`, `float`, `f64` or `double` anywhere in the text (locals and parameters).
fn float_names(clean: &[char]) -> Vec<String> {
    let mut names = vec![];
    let text: String = clean.iter().collect();
    for kw in ["f32", "float", "f64", "double"] {
        let mut from = 0;
        while let Some(rel) = text[from..].find(kw) {
            let at = from + rel;
            from = at + kw.len();
            let before_ok = at == 0 || !text[..at].chars().last().map_or(false, is_ident_char);
            let after_ok = !text[at + kw.len()..].chars().next().map_or(false, is_ident_char);
            if !before_ok || !after_ok {
                continue;
            }
            // The declarator list up to `;`, `)` or `{` (a parameter ends at `,` or `)`).
            let rest = &text[at + kw.len()..];
            let stop = rest.find(|c| c == ';' || c == ')' || c == '{' || c == '(').unwrap_or(rest.len());
            // In a parameter list (after `(` or `,`) the type covers one declarator only.
            let in_params = matches!(text[..at].trim_end().chars().last(), Some('(') | Some(','));
            for item in rest[..stop].split(',') {
                let item = item.split('=').next().unwrap_or("").trim().trim_start_matches('*').trim();
                let ident: String = item.chars().take_while(|&c| is_ident_char(c)).collect();
                if !ident.is_empty() && !ident.chars().next().unwrap().is_ascii_digit() {
                    names.push(ident);
                }
                if in_params {
                    break;
                }
            }
        }
    }
    names
}

/// `#define NAME(params) body` lines: (body start, body end, params).
fn macro_bodies(clean: &[char]) -> Vec<(usize, usize, Vec<String>)> {
    let mut out = vec![];
    let mut line_start = 0;
    for i in 0..=clean.len() {
        if i == clean.len() || clean[i] == '\n' {
            let line: String = clean[line_start..i].iter().collect();
            let trimmed = line.trim_start();
            if let Some(rest) = trimmed.strip_prefix('#') {
                let rest = rest.trim_start();
                if let Some(rest) = rest.strip_prefix("define") {
                    let rest_t = rest.trim_start();
                    let name: String = rest_t.chars().take_while(|&c| is_ident_char(c)).collect();
                    let after = &rest_t[name.len()..];
                    if !name.is_empty() && after.starts_with('(') {
                        if let Some(close) = after.find(')') {
                            let params: Vec<String> =
                                after[1..close].split(',').map(|p| p.trim().to_string()).filter(|p| !p.is_empty()).collect();
                            // Offsets in chars: the body starts after the `)` of the parameter list.
                            let prefix_chars = line.chars().count() - after.chars().count() + after[..close + 1].chars().count();
                            out.push((line_start + prefix_chars, i, params));
                        }
                    }
                }
            }
            line_start = i + 1;
        }
    }
    out
}

/// The operand after a cast that ends at `at`: a parenthesised expression or an identifier (with `->`/`.` members).
fn operand(clean: &[char], mut at: usize) -> Option<(usize, usize)> {
    while at < clean.len() && (clean[at] == ' ' || clean[at] == '\t') {
        at += 1;
    }
    if at >= clean.len() {
        return None;
    }
    if clean[at] == '(' {
        let mut depth = 0i64;
        for j in at..clean.len() {
            match clean[j] {
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    if depth == 0 {
                        return Some((at, j + 1));
                    }
                }
                '\n' if depth > 0 && j > 0 && clean[j - 1] != '\\' => return None,
                _ => {}
            }
        }
        return None;
    }
    if is_ident_char(clean[at]) {
        let mut j = at;
        while j < clean.len() && is_ident_char(clean[j]) {
            j += 1;
        }
        return Some((at, j));
    }
    None
}

fn floatish(op: &[char], floats: &[String], params: Option<&[String]>) -> bool {
    let ws = words(op);
    if ws.iter().any(|w| floats.contains(w)) {
        return true;
    }
    // A float literal: digits, a point and digits, an optional `f`.
    let text: String = op.iter().collect();
    let b = text.as_bytes();
    for i in 1..b.len().saturating_sub(1) {
        if b[i] == b'.' && b[i - 1].is_ascii_digit() && b[i + 1].is_ascii_digit() {
            return true;
        }
    }
    match params {
        Some(ps) => {
            let inner = text.trim().trim_start_matches('(').trim_end_matches(')').trim().to_string();
            ps.contains(&inner)
        }
        None => false,
    }
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let clean = blank(source);
    let name_s: String = name.iter().collect();
    let text: String = clean.iter().collect();
    if !words(&clean).iter().any(|w| *w == name_s) || !text.contains('{') {
        return vec![];
    }
    let floats = float_names(&clean);
    let macros = macro_bodies(&clean);
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    let mut seen = std::collections::HashSet::new();
    let mut i = 0;
    while i < clean.len() {
        if clean[i] != '(' {
            i += 1;
            continue;
        }
        // `( WIDTH )` with optional spaces.
        let mut j = i + 1;
        while j < clean.len() && clean[j] == ' ' {
            j += 1;
        }
        let word_start = j;
        while j < clean.len() && is_ident_char(clean[j]) {
            j += 1;
        }
        let word: String = clean[word_start..j].iter().collect();
        let mut k = j;
        while k < clean.len() && clean[k] == ' ' {
            k += 1;
        }
        if !WIDTHS.contains(&word.as_str()) || k >= clean.len() || clean[k] != ')' {
            i += 1;
            continue;
        }
        let Some((os, oe)) = operand(&clean, k + 1) else {
            i += 1;
            continue;
        };
        let params = macros.iter().find(|(s, e, _)| *s <= i && i < *e).map(|(_, _, p)| p.as_slice());
        if floatish(&clean[os..oe], &floats, params) {
            for other in WIDTHS {
                if other == word {
                    continue;
                }
                let mut cand: Vec<char> = source[..word_start].to_vec();
                cand.extend(other.chars());
                cand.extend_from_slice(&source[j..]);
                if cand != source && seen.insert(cand.clone()) {
                    out.push((cs(FAMILY), cand));
                }
            }
        }
        i = k + 1;
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "unsigned_conversion_width.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn st(v: &[char]) -> String {
        v.iter().collect()
    }

    const GRADIENT: &str = "#define RGB5551(r, g, b, a) ((((r) << 8) & 0xF800) | (((g) << 3) & 0x7C0) | (((b) >> 2) & 0x3E) | ((a) & 1))\n\
#define COLOR(r, g, b) SET((*gfx)++, 0xF7000000, (RGB5551((u32) (r), (u32) (g), (u32) (b), 1) << 16) | RGB5551((u32) (r), (u32) (g), (u32) (b), 1))\n\
void func_80138CC0(Cmd **gfx)\n{\n    f32 r, g, b;\n    s32 i;\n    for (i = 0; i < 4; i++) {\n        COLOR(r, g, b);\n    }\n}\n";

    #[test]
    fn narrows_the_second_half_green_conversion_alone() {
        // The measured fix: only the second RGB5551's green conversion becomes `(u8)`.
        let res = variants(&cs(GRADIENT), &cs("func_80138CC0"));
        let want = GRADIENT.replace(
            "| RGB5551((u32) (r), (u32) (g), (u32) (b), 1))",
            "| RGB5551((u32) (r), (u8) (g), (u32) (b), 1))",
        );
        assert!(res.iter().any(|(f, t)| st(f) == FAMILY && st(t) == want));
        // Six casts, two other widths each.
        assert_eq!(res.len(), 12);
    }

    #[test]
    fn widens_a_narrow_float_conversion_in_the_body() {
        let src = "void f(u32 *out, f32 x)\n{\n    *out = ((u16) (x * 2.0f) & 0x3FF) << 14;\n}\n";
        let res = variants(&cs(src), &cs("f"));
        assert!(res.iter().any(|(_, t)| st(t).contains("((u32) (x * 2.0f) & 0x3FF)")));
        assert!(res.iter().any(|(_, t)| st(t).contains("((u8) (x * 2.0f) & 0x3FF)")));
    }

    #[test]
    fn leaves_integer_casts_alone() {
        let src = "void f(u32 *out, s32 n)\n{\n    *out = (u32) (n + 1) & 0xFF;\n}\n";
        assert!(variants(&cs(src), &cs("f")).is_empty());
    }
}
