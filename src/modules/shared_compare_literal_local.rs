//! Rust-only repair: a literal bound that two `if`s compare with, held in a local set before an earlier call.
//!
//! The target keeps it in a saved register and compares with `slt`; a literal gives `slti`. An N64 menu on SN GCC 2.7.2:
//! 910 -> 0 with the function's other edits.
use super::integer_repair_support::view;
use super::pattern_repairs::{re, re_m};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "shared_compare_literal_local",
    families: &["shared_compare_literal_local"],
    needs: &["source", "name", "asm"],
    order: 189,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "shared_compare_literal_local";

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let end = part.end.min(part.clean.len());
    let body = &part.clean[part.opening..end];
    let listing: String = asm.iter().collect();
    let compare = re(r" (<|>=) (0x[0-9A-Fa-f]+|\d+)\)");
    let found = compare.find_all(body);
    let text = |a: usize, b: usize| body[a..b].iter().collect::<String>();
    let mut bounds: Vec<String> = vec![];
    for m in &found {
        let bound = text(m[4].unwrap(), m[5].unwrap());
        if !bounds.contains(&bound) && found.iter().filter(|o| text(o[4].unwrap(), o[5].unwrap()) == bound).count() > 1 {
            bounds.push(bound);
        }
    }
    let mut out: Vec<(Text, Text)> = vec![];
    for bound in bounds.into_iter().take(3) {
        let value = bound.strip_prefix("0x").map_or_else(|| bound.parse::<i64>().ok(), |h| i64::from_str_radix(h, 16).ok());
        // the listing sets a saved register to it
        let Some(value) = value.filter(|&v| v != 0) else { continue };
        let set = re(&format!(r"(addiu|ori|li)\s+\$s\d, (\$zero, )?(0x{value:X}|0x{value:x}|{value})\b"));
        if set.find_all(&cs(&listing)).is_empty() {
            continue;
        }
        let sites: Vec<_> = found.iter().filter(|o| text(o[4].unwrap(), o[5].unwrap()) == bound).collect();
        let first = sites[0][0].unwrap();
        // statements before the first compare that make a call, nearest first
        let calls = re_m(r"^([ \t]*)(?:[^\n=]*= [^\n]*)?[A-Za-z_]\w*\([^\n]*\);[ \t]*\n").find_all(&body[..first]);
        let Some(declarations) = re_m(r"^[ \t]*\n").search(body, 0) else { continue };
        for call in calls.iter().rev().take(5) {
            let indent = text(call[2].unwrap(), call[3].unwrap());
            // also above the plain statements just before the call
            let mut above = call[0].unwrap();
            for _ in 0..3 {
                let mut child = source.to_vec();
                for site in sites.iter().rev() {
                    child.splice(part.opening + site[4].unwrap()..part.opening + site[5].unwrap(), "bound".chars());
                }
                child.splice(part.opening + above..part.opening + above, format!("{indent}bound = {bound};\n").chars());
                let at = part.opening + declarations[0].unwrap();
                child.splice(at..at, "    s32 bound;\n".chars());
                out.push((cs(FAMILY), child));
                if above < 2 {
                    break;
                }
                let start = body[..above - 1].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
                let line = text(start, above - 1);
                if !line.starts_with(&indent) || line.contains('{') || !line.ends_with(';') {
                    break;
                }
                above = start;
            }
        }
    }
    out.truncate(16);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "shared_compare_literal_local.variants" => Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bound_is_set_before_the_call() {
        let src = "void f(void) {\n    s32 x;\n\n    g();\n    if (x + 5 < 16) {\n    }\n    if (x + 6 < 16) {\n    }\n}\n";
        let out = variants(&cs(src), &cs("f"), &cs("addiu $s1, $zero, 0x10\n"));
        let text: String = out[0].1.iter().collect();
        assert!(text.contains("s32 bound;\n\n    bound = 16;\n    g();") && text.contains("x + 6 < bound)"), "{text}");
    }
}
