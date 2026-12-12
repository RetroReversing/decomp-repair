//! Rust-only repair: give a debugger breakpoint the code the target's `break N` carries.
//!
//! The fixed `__builtin_mips_debug_break()` intrinsic assembles `break 9`, and `M2C_BREAK(N)` is what m2c writes for any
//! other code. A target that holds `break 1` (a libultra-style trap, an assertion with its own code) therefore never
//! matches however the C around it is arranged: one word differs. This reads the codes of the target's `break`
//! instructions in order and spells each breakpoint in the function's body as `__builtin_mips_debug_break_<N>();`
//! (`__builtin_mips_debug_break()` for 9). The app's fixed header defines the macros for codes 0 to 31 (`MAX_CODE`), so
//! no assembly or opcode ever appears in submitted source and a caller cannot choose an instruction; a target whose
//! code is larger gets no variant.
//!
//! The compiler's own divide checks (`break 6`, `break 7`) are set aside when counting, so a function that divides
//! and also traps still pairs each written breakpoint with its own code.
//!
//! A `break` with both fields (`break 1, 7`, word 0x000101CD: an SN-built N64 game's hang loop after a failed file
//! read) is `__builtin_mips_debug_break_1_7();`: the app spells those for SN's ASN64, which writes them, with the
//! second field 1 to 7 (`MAX_LOW`). Reading only the first field gave `break 1` (0x0001000D), one word wrong for good.
use super::csource::{blank, find};
use super::{cs, rx, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "mips_break_code",
    families: &["mips_break_code"],
    needs: &["source", "name", "arch", "asm"],
    order: 12,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "mips_break_code";
/// The largest code the app's fixed header spells (`__builtin_mips_debug_break_<N>`).
pub const MAX_CODE: u32 = 31;
/// The largest second field the app spells (`__builtin_mips_debug_break_<N>_<LOW>`).
pub const MAX_LOW: u32 = 7;

fn parse_code(t: &[char]) -> Option<u32> {
    let s: String = t.iter().filter(|c| **c != 'u' && **c != 'U').collect();
    match s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        Some(h) => u32::from_str_radix(h, 16).ok(),
        None => s.parse().ok(),
    }
}

/// The codes of the `break` instructions in a function's assembly, in order: (first field, second field), the second
/// 0 when the instruction has one.
pub fn asm_codes(asm: &[char]) -> Vec<(u32, u32)> {
    let re = rx(&[&cs(r"\bbreak\s+(0[xX][0-9a-fA-F]+|\d+)\b(?:[ \t]*,[ \t]*(0[xX][0-9a-fA-F]+|\d+)\b)?")], 0);
    re.find_all(asm)
        .iter()
        .filter_map(|m| {
            let code = parse_code(&asm[m[2]?..m[3]?])?;
            let low = match (m[4], m[5]) {
                (Some(s), Some(e)) => parse_code(&asm[s..e])?,
                _ => 0,
            };
            Some((code, low))
        })
        .collect()
}

fn spelling((code, low): (u32, u32)) -> Vec<char> {
    if low != 0 {
        cs(&format!("__builtin_mips_debug_break_{code}_{low}();"))
    } else if code == 9 {
        cs("__builtin_mips_debug_break();")
    } else {
        cs(&format!("__builtin_mips_debug_break_{code}();"))
    }
}

pub fn variants(source: &[char], name: &[char], arch: &[char], asm: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    if arch != &cs("mips")[..] {
        return vec![];
    }
    let all = asm_codes(asm);
    if all.is_empty() {
        return vec![];
    }
    let Some((a, b)) = find(source, name) else { return vec![] };
    let clean = blank(source);
    if rx(&[&cs(r"^\s*#\s*define\s+M2C_BREAK\b")], crate::pyre::MULTILINE).search(&clean, 0).is_some() {
        return vec![];
    }
    let re = rx(&[&cs(r"(?:__builtin_mips_debug_break(?:_\d+){0,2}\s*\(\s*\)|M2C_BREAK\s*\(\s*(?:0[xX][0-9a-fA-F]+|\d+)[uU]?\s*\))\s*;")], 0);
    let hits: Vec<(usize, usize)> = re.find_all(&clean[a..b]).iter().map(|h| (a + h[0].unwrap(), a + h[1].unwrap())).collect();
    if hits.is_empty() {
        return vec![];
    }
    // pair each written breakpoint with a code: all of them, or what is left once the compiler's divide checks go
    let pick = |codes: &[(u32, u32)]| -> Option<Vec<(u32, u32)>> {
        if codes.len() == hits.len() {
            Some(codes.to_vec())
        } else if !codes.is_empty() && codes.iter().all(|c| *c == codes[0]) {
            Some(vec![codes[0]; hits.len()])
        } else {
            None
        }
    };
    let own: Vec<(u32, u32)> = all.iter().copied().filter(|c| *c != (6, 0) && *c != (7, 0)).collect();
    let Some(codes) = pick(&all).or_else(|| pick(&own)) else { return vec![] };
    if codes.iter().any(|(c, low)| *c > MAX_CODE || *low > MAX_LOW) { return vec![]; }
    let mut out = source.to_vec();
    for (i, (s, e)) in hits.iter().enumerate().rev() {
        let mut n = out[..*s].to_vec();
        n.extend(spelling(codes[i]));
        n.extend_from_slice(&out[*e..]);
        out = n;
    }
    if out == source { vec![] } else { vec![(cs(FAMILY), out)] }
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "mips_break_code.variants" => {
            let v = variants(&text(a[0]), &text(a[1]), &text(a[2]), &text(a[3]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str, asm: &str) -> Vec<String> {
        variants(&cs(src), &cs("f"), &cs("mips"), &cs(asm)).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn nine_becomes_other_code() {
        let r = run("void f(void) {\n    __builtin_mips_debug_break();\n}\n", "jal x\nbreak 1\nnop\n");
        assert_eq!(r.len(), 1);
        assert!(r[0].contains("__builtin_mips_debug_break_1();"));
    }

    #[test]
    fn m2c_break_with_hex_code() {
        let r = run("void f(void) {\n    M2C_BREAK(0x1);\n}\n", "break 0x1\n");
        assert!(r[0].contains("__builtin_mips_debug_break_1();"));
    }

    #[test]
    fn divide_check_is_set_aside() {
        let r = run("void f(int a) {\n    __builtin_mips_debug_break();\n}\n", "break 7\nbreak 1\n");
        assert!(r[0].contains("_break_1();"));
    }

    #[test]
    fn a_code_the_header_does_not_spell_gets_no_variant() {
        assert!(run("void f(void) {\n    __builtin_mips_debug_break();\n}\n", "break 0x3ff\n").is_empty());
    }

    #[test]
    fn both_fields_become_the_pair_macro() {
        // an SN-built hang loop: `for (;;) { break 1, 7 }` twice, after a failed read and a bad unpack size
        let src = "int f(int a) {\n    if (a) { for (;;) { __builtin_mips_debug_break_1(); } }\n    for (;;) { M2C_BREAK(1); }\n}\n";
        let r = run(src, "L1:\nbreak      1, 7\nj L1\nnop\nL2:\nbreak 0x1, 0x7\nj L2\n");
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].matches("__builtin_mips_debug_break_1_7();").count(), 2);
        assert!(!r[0].contains("M2C_BREAK"));
        // already spelled: nothing more to do
        let done = "int f(void) {\n    for (;;) { __builtin_mips_debug_break_1_7(); }\n}\n";
        assert!(run(done, "break 1, 7\n").is_empty());
        // a second field the header does not spell
        assert!(run(src, "break 1, 9\nbreak 1, 9\n").is_empty());
    }

    #[test]
    fn a_divide_check_is_not_a_pair() {
        let r = run("void f(int a) {\n    __builtin_mips_debug_break();\n}\n", "break 7\nbreak 1, 7\n");
        assert!(r[0].contains("__builtin_mips_debug_break_1_7();"));
    }

    #[test]
    fn nothing_when_code_is_already_right_or_absent() {
        assert!(run("void f(void) {\n    __builtin_mips_debug_break();\n}\n", "break 9\n").is_empty());
        assert!(run("void f(void) {\n    g();\n}\n", "break 1\n").is_empty());
    }
}
