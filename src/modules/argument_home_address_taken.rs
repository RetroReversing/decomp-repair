//! Rust-only repair: a parameter the target keeps in memory, made addressable with `(void)&param;`.
//!
//! In an N64 game built with SN GCC 2.8.1 `-O2`, about forty open functions had a larger frame than their C (0x28
//! against 0x18) because the target stores an incoming argument register to a stack slot (`sw $a0, 0x10($sp)`,
//! `sw $a1, 0x2c($sp)`) before anything else writes that register, and reads the value back from there later. That is
//! what GCC does for a parameter whose address is taken: TREE_ADDRESSABLE is set while parsing, so the parameter lives
//! in its stack home (or a frame slot) for the whole function instead of in a pseudo register. The draft never takes
//! the address, so its parameter stays in a register and the frame and every reload differ.
//!
//! The choice comes from the target: only parameters whose argument register (`$a0`..`$a3`, by position, up to the
//! first floating-point parameter, which would shift the mapping) is stored to `$sp` while it still holds the incoming
//! value are proposed. Each one alone, then all of them together. The statement goes at the end of the body: the flag
//! is a property of the declaration, so its position does not matter, and the end needs no care about C89
//! declaration order. Locals kept in frame slots are `address_taken_local`'s; this module only handles parameters.
use super::integer_repair_support::{edit, view};
use super::{cs, RustRepairMeta};
use std::collections::HashSet;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "argument_home_address_taken",
    families: &["argument_home_address_taken"],
    needs: &["source", "name", "asm"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "argument_home_address_taken";

type Text = Vec<char>;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// The parameter list of the definition whose body opens at `opening`: `(type text, name)` per parameter, in order.
fn parameters(clean: &[char], opening: usize) -> Vec<(String, String)> {
    let Some(close) = clean[..opening].iter().rposition(|&c| c == ')') else { return vec![] };
    let mut depth = 0i32;
    let mut open = None;
    for at in (0..=close).rev() {
        match clean[at] {
            ')' => depth += 1,
            '(' => {
                depth -= 1;
                if depth == 0 {
                    open = Some(at);
                    break;
                }
            }
            _ => {}
        }
    }
    let Some(open) = open else { return vec![] };
    let inner = &clean[open + 1..close];
    let mut parts = vec![];
    let (mut depth, mut start) = (0i32, 0usize);
    for (i, &c) in inner.iter().enumerate() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            ',' if depth == 0 => {
                parts.push(&inner[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    parts.push(&inner[start..]);
    let mut out = vec![];
    for part in parts {
        let text = st(part).trim().to_string();
        if text.is_empty() || text == "void" || text == "..." || text.contains('(') {
            // A function-pointer parameter or varargs: its name is not simply the last word; stop the mapping here.
            if text.is_empty() || text == "void" {
                continue;
            }
            break;
        }
        let without_dims = text.split('[').next().unwrap_or("").trim_end().to_string();
        let name_start = without_dims.rfind(|c: char| !ident_char(c)).map(|p| p + 1).unwrap_or(0);
        let name = without_dims[name_start..].to_string();
        let ty = without_dims[..name_start].trim().to_string();
        if name.is_empty() || ty.is_empty() || name.chars().next().unwrap().is_ascii_digit() {
            break;
        }
        out.push((ty, name));
    }
    out
}

fn is_float(ty: &str) -> bool {
    !ty.contains('*') && ty.split(|c: char| !ident_char(c)).any(|w| matches!(w, "float" | "double" | "f32" | "f64"))
}

/// The argument registers (`0..4`) the target stores to `$sp` while they still hold the incoming value.
pub fn homed_registers(asm: &[char]) -> Vec<usize> {
    let text = st(asm);
    let mut written = [false; 4];
    let mut homed = vec![];
    for raw in text.lines() {
        // Drop an address/bytes prefix and comments; keep "mnemonic operands".
        let line = raw.split('#').next().unwrap_or("").split("//").next().unwrap_or("");
        let line = line.trim();
        let mut words = line.splitn(2, char::is_whitespace);
        let Some(op) = words.next() else { continue };
        let operands: Vec<String> = words.next().unwrap_or("").split(',').map(|o| o.trim().replace(' ', "")).collect();
        let reg = |o: &str| -> Option<usize> {
            let o = o.strip_prefix('$').unwrap_or(o);
            match o {
                "a0" => Some(0),
                "a1" => Some(1),
                "a2" => Some(2),
                "a3" => Some(3),
                _ => None,
            }
        };
        if op == "sw" && operands.len() == 2 {
            if let Some(k) = reg(&operands[0]) {
                let base = &operands[1];
                if (base.ends_with("($sp)") || base.ends_with("(sp)")) && !written[k] && !homed.contains(&k) {
                    homed.push(k);
                }
            }
            continue;
        }
        // Any other instruction whose first operand is an argument register writes it (stores and branches are not
        // destinations, but a branch never names $aK first in practice for these shapes; stores are handled above).
        if matches!(op, "sb" | "sh" | "swl" | "swr" | "sd" | "swc1" | "sdc1") || op.starts_with('b') || op == "jr" {
            continue;
        }
        if let Some(first) = operands.first() {
            if let Some(k) = reg(first) {
                written[k] = true;
            }
        }
    }
    homed.sort();
    homed
}

/// `variants(source, name, asm)`: `(family, text)` pairs, one per homed parameter, then all of them.
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let homed = homed_registers(asm);
    if homed.is_empty() {
        return vec![];
    }
    let Some(part) = view(source, name) else { return vec![] };
    let params = parameters(&part.clean, part.opening);
    let body = st(part.body());
    let mut names = vec![];
    for (k, (ty, pname)) in params.iter().enumerate().take(4) {
        if is_float(ty) {
            break;
        }
        if !homed.contains(&k) || (ty.contains("struct") && !ty.contains('*')) {
            continue;
        }
        // Already addressable: nothing to add.
        let taken = body.match_indices('&').any(|(i, _)| {
            let rest = body[i + 1..].trim_start();
            rest.starts_with(pname.as_str()) && !rest[pname.len()..].starts_with(ident_char)
        });
        let used = body.match_indices(pname.as_str()).any(|(i, _)| {
            let before = body[..i].chars().last().map_or(true, |c| !ident_char(c));
            let after = body[i + pname.len()..].chars().next().map_or(true, |c| !ident_char(c));
            before && after
        });
        if !taken && used {
            names.push(pname.clone());
        }
    }
    let Some(close) = part.clean[..part.end].iter().rposition(|&c| c == '}') else { return vec![] };
    let insert = |list: &[String]| -> Text {
        let mut text = String::new();
        for n in list {
            text.push_str(&format!("    (void)&{n};\n"));
        }
        edit(source, &[(close, close, cs(&text))])
    };
    let mut out = vec![];
    let mut seen: HashSet<Text> = HashSet::new();
    let mut push = |t: Text, out: &mut Vec<(Text, Text)>| {
        if t != source && seen.insert(t.clone()) {
            out.push((cs(FAMILY), t));
        }
    };
    for n in &names {
        push(insert(std::slice::from_ref(n)), &mut out);
    }
    if names.len() > 1 {
        push(insert(&names), &mut out);
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "argument_home_address_taken.variants" => {
            let asm = if a.len() > 2 { text(a[2]) } else { vec![] };
            let v = variants(&text(a[0]), &text(a[1]), &asm);
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        n if n.starts_with("argument_home_address_taken.") => Some("ni".into()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "void f(s32 a, s32 *b, s32 c) {\n    g(a);\n    h(b, c);\n    g(a);\n}\n";

    #[test]
    fn homes_only_stored_incoming_registers() {
        let asm = cs("addiu $sp, $sp, -0x28\nsw $ra, 0x14($sp)\nsw $a0, 0x28($sp)\naddu $a2, $zero, $zero\nsw $a2, 0x18($sp)\njal g\n");
        assert_eq!(homed_registers(&asm), vec![0]);
        let res = variants(&cs(SRC), &cs("f"), &asm);
        assert_eq!(res.len(), 1);
        let t = st(&res[0].1);
        assert!(t.contains("    (void)&a;\n}"), "{t}");
        assert!(!t.contains("&c"));
    }

    #[test]
    fn each_then_all() {
        let asm = cs("sw a0,0x10(sp)\nsw a1, 0x2c($sp)\n");
        let res = variants(&cs(SRC), &cs("f"), &asm);
        assert_eq!(res.len(), 3);
        assert!(st(&res[2].1).contains("(void)&a;\n    (void)&b;\n"));
    }

    #[test]
    fn nothing_without_target_homes_or_when_taken() {
        assert!(variants(&cs(SRC), &cs("f"), &cs("jal g\n")).is_empty());
        let taken = "void f(s32 a) {\n    g(&a);\n}\n";
        assert!(variants(&cs(taken), &cs("f"), &cs("sw $a0, 0x18($sp)\n")).is_empty());
    }

    #[test]
    fn float_parameter_stops_the_mapping() {
        let src = "void f(f32 x, s32 a) {\n    g(a, x);\n}\n";
        assert!(variants(&cs(src), &cs("f"), &cs("sw $a1, 0x1c($sp)\n")).is_empty());
    }

    #[test]
    fn dispatch_answers() {
        let r = dispatch("argument_home_address_taken.variants", &["\"x\"", "\"f\""]);
        assert!(r.is_some());
        assert_eq!(dispatch("other.variants", &[]), None);
    }
}
