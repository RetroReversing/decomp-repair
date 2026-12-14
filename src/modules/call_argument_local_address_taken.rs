//! Rust-only repair: a local passed to a call whose argument register the target also stores to the frame, made
//! addressable with `(void)&local;`.
//!
//! A KMC GCC 2.7.2 `-O2` N64 function (a bowling game's save-record reader, 104 instructions, 172 -> 0) had a frame
//! 8 bytes larger than its C and one extra `sw $a1, 0x10($sp)` in the delay slot of a call whose second argument was a
//! pointer local (`temp = arg0 + 0x14; f(&D, temp, 0x18);`). That is GCC's code for a local whose address is taken
//! somewhere: TREE_ADDRESSABLE gives it a frame slot, the assignment stores into it, and cse reuses the stored register
//! for the call's argument instead of loading the slot back, so the only trace is the store. The slot is never read,
//! so no draft spelling of the call produces it, and `address_taken_local` only offers scalars with several mentions.
//!
//! The choice comes from the target: only argument registers (`$a0`..`$a3`) that the target stores to `$sp` after the
//! function has written them (an incoming value homed before any write is `argument_home_address_taken`'s) are
//! considered, and only locals the C passes in that position of some call. Each one alone, then all of them together.
//! The statement goes at the end of the body: the flag belongs to the declaration, so its position does not matter.
use super::integer_repair_support::{edit, view};
use super::local_weight_ladder::declaration;
use super::pattern_repairs::group;
use super::{cs, RustRepairMeta};
use std::collections::HashSet;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "call_argument_local_address_taken",
    families: &["call_argument_local_address_taken"],
    needs: &["source", "name", "asm"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "call_argument_local_address_taken";
const KEYWORDS: &[&str] = &["if", "while", "for", "switch", "return", "sizeof", "do"];

type Text = Vec<char>;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn arg_reg(o: &str) -> Option<usize> {
    match o.strip_prefix('$').unwrap_or(o) {
        "a0" => Some(0),
        "a1" => Some(1),
        "a2" => Some(2),
        "a3" => Some(3),
        _ => None,
    }
}

/// The argument registers (`0..4`) the target stores to `$sp` after the function wrote them itself.
pub fn stored_written_registers(asm: &[char]) -> Vec<usize> {
    let text = st(asm);
    let mut written = [false; 4];
    let mut stored = vec![];
    for raw in text.lines() {
        let line = raw.split('#').next().unwrap_or("").split("//").next().unwrap_or("").trim();
        let mut words = line.splitn(2, char::is_whitespace);
        let Some(op) = words.next() else { continue };
        let operands: Vec<String> = words.next().unwrap_or("").split(',').map(|o| o.trim().replace(' ', "")).collect();
        if op == "sw" && operands.len() == 2 {
            if let Some(k) = arg_reg(&operands[0]) {
                let base = &operands[1];
                if (base.ends_with("($sp)") || base.ends_with("(sp)")) && written[k] && !stored.contains(&k) {
                    stored.push(k);
                }
            }
            continue;
        }
        if matches!(op, "sb" | "sh" | "swl" | "swr" | "sd" | "swc1" | "sdc1") || op.starts_with('b') || op == "jr" {
            continue;
        }
        if let Some(k) = operands.first().and_then(|o| arg_reg(o)) {
            written[k] = true;
        }
    }
    stored.sort();
    stored
}

/// Top-level arguments of every call in `body`: `(position, argument text)`.
fn call_arguments(body: &[char]) -> Vec<(usize, String)> {
    let mut out = vec![];
    for (i, &c) in body.iter().enumerate() {
        if c != '(' {
            continue;
        }
        let mut j = i;
        while j > 0 && body[j - 1] == ' ' {
            j -= 1;
        }
        let end = j;
        while j > 0 && ident_char(body[j - 1]) {
            j -= 1;
        }
        if j == end || body[j].is_ascii_digit() || KEYWORDS.contains(&st(&body[j..end]).as_str()) {
            continue;
        }
        let (mut depth, mut start, mut k) = (0i32, i + 1, 0usize);
        for p in i + 1..body.len() {
            match body[p] {
                '(' | '[' | '{' => depth += 1,
                ')' | ']' | '}' if depth > 0 => depth -= 1,
                ')' => {
                    out.push((k, st(&body[start..p]).trim().to_string()));
                    break;
                }
                ',' if depth == 0 => {
                    out.push((k, st(&body[start..p]).trim().to_string()));
                    k += 1;
                    start = p + 1;
                }
                _ => {}
            }
        }
    }
    out
}

/// The non-array locals declared in the body, by name.
fn locals(body: &[char]) -> Vec<String> {
    let mut out = vec![];
    for line in body.split(|&c| c == '\n') {
        let trimmed: Text = line.iter().copied().skip_while(|c| c.is_whitespace()).collect();
        if let Some(m) = declaration(&trimmed) {
            if trimmed.contains(&'[') || trimmed.contains(&'(') {
                continue;
            }
            let name = st(group(&trimmed, &m, 4));
            if !name.is_empty() && !out.contains(&name) {
                out.push(name);
            }
        }
    }
    out
}

/// `variants(source, name, asm)`: `(family, text)` pairs, one per local, then all of them.
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let stored = stored_written_registers(asm);
    if stored.is_empty() {
        return vec![];
    }
    let Some(part) = view(source, name) else { return vec![] };
    let body_chars = part.body().to_vec();
    let body = st(&body_chars);
    let declared = locals(&body_chars);
    let mut names: Vec<String> = vec![];
    for (k, arg) in call_arguments(&body_chars) {
        if !stored.contains(&k) || !declared.contains(&arg) || names.contains(&arg) {
            continue;
        }
        let taken = body.match_indices('&').any(|(i, _)| {
            let rest = body[i + 1..].trim_start();
            rest.starts_with(arg.as_str()) && !rest[arg.len()..].starts_with(ident_char)
        });
        if !taken {
            names.push(arg);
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
        "call_argument_local_address_taken.variants" => {
            let asm = if a.len() > 2 { text(a[2]) } else { vec![] };
            let v = variants(&text(a[0]), &text(a[1]), &asm);
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        n if n.starts_with("call_argument_local_address_taken.") => Some("ni".into()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "void f(void *arg0) {\n    void *temp_a1;\n    s32 n;\n\n    g(&D, arg0 + 8, 2);\n    temp_a1 = arg0 + 0x14;\n    g(&D, temp_a1, 0x18);\n    n = h();\n    k(n);\n}\n";
    const ASM: &str = "addiu $sp, $sp, -0x30\nmove $s1, $a0\naddiu $a1, $s1, 0x8\njal g\naddiu $a2, $zero, 0x2\naddu $a0, $s0, $zero\naddiu $a1, $s1, 0x14\naddiu $a2, $zero, 0x18\njal g\nsw $a1, 0x10($sp)\n";

    #[test]
    fn written_then_stored_registers_only() {
        assert_eq!(stored_written_registers(&cs(ASM)), vec![1]);
        // An incoming value homed before any write is a parameter's home, not this family's.
        assert!(stored_written_registers(&cs("sw $a0, 0x18($sp)\naddiu $a0, $a0, 1\n")).is_empty());
    }

    #[test]
    fn takes_the_address_of_the_local_passed_in_that_register() {
        let res = variants(&cs(SRC), &cs("f"), &cs(ASM));
        assert_eq!(res.len(), 1);
        let t = st(&res[0].1);
        assert!(t.contains("    k(n);\n    (void)&temp_a1;\n}"), "{t}");
        assert!(!t.contains("&n;"));
    }

    #[test]
    fn nothing_without_the_store_or_when_already_taken() {
        assert!(variants(&cs(SRC), &cs("f"), &cs("jal g\nnop\n")).is_empty());
        let taken = SRC.replace("k(n);", "k(&temp_a1);");
        assert!(variants(&cs(&taken), &cs("f"), &cs(ASM)).is_empty());
    }

    #[test]
    fn dispatch_answers() {
        assert!(dispatch("call_argument_local_address_taken.variants", &["\"x\"", "\"f\""]).is_some());
        assert_eq!(dispatch("other.variants", &[]), None);
    }
}
