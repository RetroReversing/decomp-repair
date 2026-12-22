//! Rust-only repair: m2c's `0.0` in a double expression where the target builds another double in a register pair.
//!
//! m2c loses a -mips1 constant whose two moves are split by other instructions and writes `0.0`, a different program.
//! The `lui` halves the target moves into float registers give the candidates: each `0.0` takes each of them, and all
//! take one. A N64 IDO -O1 function: `>= 0.0` for `>= 20.0`, 265 -> 0.
use super::integer_repair_support::view;
use super::pattern_repairs::{re, re_m};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "lost_double_literal",
    families: &["lost_double_literal"],
    needs: &["source", "name", "asm"],
    order: 178,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "lost_double_literal";

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let end = part.end.min(part.clean.len());
    let body = &part.clean[part.opening..end];
    let zeros: Vec<usize> = re(r"(?<![\w.])0\.0(?![\w.])").find_all(body).iter().map(|m| part.opening + m[0].unwrap()).collect();
    if zeros.is_empty() {
        return vec![];
    }
    let text = |m: &[Option<usize>], i: usize| asm[m[2 * i].unwrap()..m[2 * i + 1].unwrap()].iter().collect::<String>();
    let mut values: Vec<String> = vec![];
    // `lui $r, 0xHHHH` whose register reaches an odd float register: the high word of a double
    let luis = re(r"\blui\s+(\$\w+)\s*,\s*(\(0x[0-9A-Fa-f]+ >> 16\)|0x[0-9A-Fa-f]+|\d+)");
    for m in luis.find_all(asm) {
        let register = text(&m, 1);
        let moved = re(&format!(r"\bmtc1\s+\{register}\s*,\s*\$f(?:(\d+)|[a-z]+\d+(f))\b"));
        let rest = &asm[m[1].unwrap()..asm.len().min(m[1].unwrap() + 600)];
        let Some(to) = moved.search(rest, 0) else { continue };
        // the high word goes to the odd register: `$f5`, or `$ft1f` as the listing names it
        let odd = match (to[2], to[3]) {
            (Some(a), Some(b)) => rest[a..b].iter().collect::<String>().parse::<u32>().is_ok_and(|n| n % 2 == 1),
            _ => true,
        };
        if !odd {
            continue;
        }
        let half = text(&m, 2);
        let high = match half.strip_prefix('(') {
            Some(whole) => whole.strip_prefix("0x").and_then(|h| u64::from_str_radix(h.split(' ').next().unwrap_or(""), 16).ok()).map(|w| w >> 16),
            None => half.strip_prefix("0x").map_or_else(|| half.parse::<u64>().ok(), |h| u64::from_str_radix(h, 16).ok()),
        };
        let Some(high) = high else { continue };
        let value = f64::from_bits(high << 48);
        if value.is_finite() && value != 0.0 {
            let mut written = format!("{value:?}");
            if written.contains('e') {
                continue;
            }
            if !written.contains('.') {
                written.push_str(".0");
            }
            if !values.contains(&written) {
                values.push(written);
            }
        }
    }
    let mut out = vec![];
    for value in values.iter().take(4) {
        let put = |places: &[usize]| {
            let mut child = source.to_vec();
            for &at in places.iter().rev() {
                child.splice(at..at + 3, value.chars());
            }
            child
        };
        out.push((cs(FAMILY), put(&zeros)));
        if zeros.len() > 1 {
            out.extend(zeros.iter().take(6).map(|&at| (cs(FAMILY), put(&[at]))));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "lost_double_literal.variants" => Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pair_in_the_target_is_the_literal() {
        let asm = cs("lui $at, 0x4034\nnop\nmtc1 $at, $f5\nmtc1 $zero, $f4\n");
        let out = variants(&cs("void f(f64 x) {\n    if (x >= 0.0) g();\n}\n"), &cs("f"), &asm);
        assert!(out[0].1.iter().collect::<String>().contains("x >= 20.0"));
    }
}
