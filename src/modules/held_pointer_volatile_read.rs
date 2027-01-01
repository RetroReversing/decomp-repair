//! Rust-only repair: a discarded volatile read through a pointer local, inserted at an arm's head.
//!
//! The target loads through a saved register holding `&G` and overwrites the value at once; the C holds that address in a
//! local and has no statement for the load. A 98-instruction N64 menu handler (KMC GCC 2.7.2 -O2): 495 -> 395, the rest
//! other rewrites'.
use super::integer_repair_support::view;
use super::pattern_repairs::{re, re_m};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "held_pointer_volatile_read",
    families: &["held_pointer_volatile_read"],
    needs: &["source", "name", "asm"],
    order: 180,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "held_pointer_volatile_read";

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let end = part.end.min(part.clean.len());
    let body = &part.clean[part.opening..end];
    // the listing's instructions, without address comments
    let comment = re(r"/\*.*?\*/");
    let lines: Vec<String> = asm
        .split(|&c| c == '\n')
        .map(|l| super::csource::sub(&comment, &l.to_vec(), &cs(" ")).iter().collect::<String>().split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|l| !l.is_empty() && !l.ends_with(':') && !l.starts_with("glabel"))
        .collect();
    let mut reads: Vec<(String, &str)> = vec![];
    for (i, line) in lines.iter().enumerate() {
        let mut words = line.split([' ', ',']).filter(|w| !w.is_empty());
        let (Some(op), Some(to), Some(from)) = (words.next(), words.next(), words.next()) else { continue };
        let kind = match op {
            "lhu" => "u16",
            "lh" => "s16",
            "lbu" => "u8",
            "lb" => "s8",
            _ => continue,
        };
        let Some(register) = from.strip_prefix("0x0(").or_else(|| from.strip_prefix("0(")).map(|r| r.trim_end_matches(')')) else { continue };
        // dead: the next instruction writes the loaded register without reading it
        let Some(next) = lines.get(i + 1) else { continue };
        let mut after = next.split([' ', ',']).filter(|w| !w.is_empty());
        let _ = after.next();
        if after.next() != Some(to) || after.any(|w| w.contains(to)) {
            continue;
        }
        let held = format!("addiu {register}, {register}, %lo(");
        let Some(symbol) = lines.iter().find_map(|l| l.strip_prefix(&held)).map(|s| s.trim_end_matches(')').to_string()) else { continue };
        // Only a plain name can be the `&symbol` the pattern looks for: `%lo(D_80100000 + (0x10 & 0xFFFF))` left a
        // bracket open and panicked.
        let plain = !symbol.is_empty() && symbol.chars().all(|c| c.is_alphanumeric() || c == '_');
        if plain && !reads.iter().any(|r| r.0 == symbol && r.1 == kind) {
            reads.push((symbol, kind));
        }
    }
    let mut out: Vec<(Text, Text)> = vec![];
    for (symbol, kind) in reads.into_iter().take(3) {
        let held = re(&format!(r"(?<![\w.>])([A-Za-z_]\w*)\s*=\s*(?:\([^()]*\*\s*\)\s*)?&\s*{symbol}\s*;"));
        let Some(m) = held.search(body, 0) else { continue };
        let local: String = body[m[2].unwrap()..m[3].unwrap()].iter().collect();
        for head in re_m(r"^([ \t]*)(?:\}\s*else\s*)?(?:if\b[^\n]*|else)\s*\{[ \t]*\n").find_all(body).iter().take(16) {
            let indent: String = body[head[2].unwrap()..head[3].unwrap()].iter().collect();
            let at = part.opening + head[1].unwrap();
            let mut child = source.to_vec();
            child.splice(at..at, format!("{indent}    (void)*(volatile {kind} *){local};\n").chars());
            out.push((cs(FAMILY), child));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "held_pointer_volatile_read.variants" => Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_read_opens_an_arm() {
        let asm = cs("lui $s0, %hi(D_1)\naddiu $s0, $s0, %lo(D_1)\nlhu $v0, 0x0($s0)\nlui $v0, %hi(G)\n");
        let out = variants(&cs("void f(void) {\n    u16 *p;\n\n    p = &D_1;\n    if (x == 1) {\n        g();\n    }\n}\n"), &cs("f"), &asm);
        assert!(out[0].1.iter().collect::<String>().contains("if (x == 1) {\n        (void)*(volatile u16 *)p;\n"), "{}", out.len());
    }

    #[test]
    fn a_symbol_with_an_offset_is_left_alone() {
        let asm = cs("addiu $s0, $s0, %lo(D_1 + (0x10 & 0xFFFF))\nlhu $v0, 0x0($s0)\nlui $v0, %hi(G)\n");
        assert!(variants(&cs("void f(void) {\n    p = &D_1;\n    if (x) {\n        g();\n    }\n}\n"), &cs("f"), &asm).is_empty());
    }
}
