//! Rust-only repair: a call argument m2c wrote as `(s32) (FLOAT EXPR) & 0xFF`, with the conversion held in an `s32`
//! local on the line before the call and the mask left in the argument.
//!
//! IDO converts into the register the call's argument comes from when the conversion is in the argument
//! (`mfc1 $a3; andi $a3, $a3, 0xff`); a local set first puts the converted word in `$v0` (`mfc1 $v0; andi $a3, $v0, 0xff`).
//! Case: an N64 menu-drawing function (IDO 7.1 -O2) passing an alpha of `field * 255.0f`, 10 -> 0.
use super::integer_repair_support::view;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "masked_conversion_argument_local",
    families: &["masked_conversion_argument_local"],
    needs: &["source", "name"],
    order: 99,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "masked_conversion_argument_local";

/// The index of the `)` closing the `(` at `open`.
fn close_of(t: &[char], open: usize) -> Option<usize> {
    let mut depth = 0i32;
    for (i, &c) in t.iter().enumerate().skip(open) {
        match c {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
    }
    None
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let cast: Vec<char> = "(s32) (".chars().collect();
    let body_end = part.end.min(source.len());
    let clean = &part.clean;
    let mut out = vec![];
    let mut used = 0;
    let mut i = part.opening;
    while i + cast.len() < body_end {
        if clean[i..i + cast.len()] != cast[..] {
            i += 1;
            continue;
        }
        let open = i + cast.len() - 1;
        let Some(close) = close_of(clean, open) else { break };
        let inner: String = source[open + 1..close].iter().collect();
        // a float expression: a float literal or an f32 read in it
        let float = inner.contains(".0f") || inner.contains("f32") || inner.contains("f64");
        let rest: String = clean[close + 1..body_end.min(close + 12)].iter().collect();
        let mask = ["& 0xFF", "& 0xFFFF", "& 0xff", "& 0xffff"].into_iter().find(|m| rest.trim_start().starts_with(m));
        // the argument ends right after the mask, and the statement is a call on its own line
        let line_start = clean[..i].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
        let line_end = (close..body_end).find(|&k| clean[k] == '\n').unwrap_or(body_end);
        let line: String = clean[line_start..line_end].iter().collect();
        let indent: String = line.chars().take_while(|c| c.is_whitespace()).collect();
        let statement_is_call = line.trim_end().ends_with(");") && !line.contains('=') && !line.trim_start().starts_with("return");
        if let (true, Some(mask), true) = (float, mask, statement_is_call && line_start > part.opening) {
            let local = if used == 0 { "conv".to_string() } else { format!("conv{used}") };
            let all: String = source.iter().collect();
            if !all.contains(&local) {
                // `(s32) (X) & 0xFF` becomes `conv & 0xFF`, with `conv = X;` before the call and `s32 conv;` declared
                let mut text: Vec<char> = source[..part.opening + 1].to_vec();
                text.extend(format!("\n    s32 {local};").chars());
                text.extend_from_slice(&source[part.opening + 1..line_start]);
                text.extend(format!("{indent}{local} = {};\n", inner.trim()).chars());
                text.extend_from_slice(&source[line_start..i]);
                text.extend(local.chars());
                text.extend_from_slice(&source[close + 1..]);
                let _ = mask;
                out.push((cs(FAMILY), text));
                used += 1;
            }
        }
        i = close + 1;
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "masked_conversion_argument_local.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_call_on_the_line_of_the_opening_brace_is_left_alone() {
        // that line starts before the body does, so there is no line in it to put `conv = ...;` on
        let src: Vec<char> = "void f(f32 x) { g((s32) (x * 2.0f) & 0xFF);\n}\n".chars().collect();
        assert!(variants(&src, &['f']).is_empty());
    }

    #[test]
    fn the_conversion_goes_to_a_local_and_the_mask_stays() {
        let src = cs("void f(f32 *p) {\n    s32 k;\n\n    g(0, 0xFF, (s32) (p[1] * 255.0f) & 0xFF);\n}\n");
        let r: Vec<String> = variants(&src, &cs("f")).into_iter().map(|(_, t)| t.into_iter().collect()).collect();
        assert_eq!(r, vec!["void f(f32 *p) {\n    s32 conv;\n    s32 k;\n\n    conv = p[1] * 255.0f;\n    g(0, 0xFF, conv & 0xFF);\n}\n".to_string()]);
    }

    #[test]
    fn an_integer_cast_or_an_unmasked_one_is_left_alone() {
        assert!(variants(&cs("void f(s32 *p) {\n    g((s32) (p[1] + 1) & 0xFF);\n}\n"), &cs("f")).is_empty());
        assert!(variants(&cs("void f(f32 *p) {\n    g((s32) (p[1] * 2.0f));\n}\n"), &cs("f")).is_empty());
    }
}
