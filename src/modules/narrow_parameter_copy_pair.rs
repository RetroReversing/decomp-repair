//! Rust-only repair: a word parameter and the word locals plainly copied from it, all declared narrow together, when
//! every read of them only uses the narrow bits.
//!
//! m2c types a parameter `s32` when the target moves it whole, and writes the narrow reads as shift pairs
//! (`t = x << 16; f(t >> 16)`). In GCC 2.7.2 a narrow parameter is two pseudos: the incoming word and the converted
//! `reg:HI`. When a local of the same type is copied from it (`s16 x = start;`), cse writes that copy from the incoming
//! word as well, so the word has two readers, combine folds it into neither, it stays in `$aN`, and both saved
//! registers are copied from `$aN` (read in the `.rtl`, `.combine` dumps). With a word parameter the local is copied
//! from the parameter's saved register instead, and the prologue's moves come in another order.
//!
//! The evidence: a 45-instruction N64 string drawer (SN GCC 2.7.2 `-G0 -mips3 -O2`), `(font, text, s16 start, s16 y)`
//! with `s16 x = start;` reset at each newline. After the loop's step order was right the draft stood at 45: the
//! parameter alone narrow was 600, the local alone 45, the two together exact. Families:
//! * `narrow_parameter_copy_pair`: each word parameter with its copies retyped, signed first, then unsigned. With the
//!   target's assembly at hand, only parameters whose argument register it copies into two saved registers.
//!
//! Same program: every read is a shift that discards the bits above the narrow width, a narrowing cast or a mask; the
//! only other uses are copies inside the group and compound updates (`+= -= *= &= |= ^=`), whose low bits depend on low
//! bits alone.
use super::csource::splitlines;
use super::integer_repair_support::{edit, locals_for, view, View};
use super::narrow_parameter_wide_copy::parameters;
use super::pattern_repairs::{close, group, re, rstrip, slice, slice_from, Edit};
use super::{cs, escape, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "narrow_parameter_copy_pair",
    families: &["narrow_parameter_copy_pair"],
    needs: &["source", "name", "asm"],
    order: 169,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "narrow_parameter_copy_pair";
const LIMIT: usize = 6;

type Text = Vec<char>;

pub(super) fn st(t: &[char]) -> String {
    t.iter().collect()
}

pub(super) fn is_word(kind: &str) -> bool {
    matches!(kind, "s32" | "u32" | "int" | "signed int" | "unsigned int" | "unsigned" | "signed")
}

/// The argument registers (0-3) copied into two or more different saved registers before the function's first call.
/// A branch does not end the search: the second copy often fills the entry guard's delay slot.
pub fn copied_twice(asm: &[char]) -> Vec<usize> {
    let line = re(r"^\s*(?:/\*.*?\*/)?\s*(?:[0-9A-Fa-f]+:\s*)?([a-z][\w.]*)\s+([^\n]*)$");
    let copy = re(r"^\$(s[0-7]|fp|s8)\s*,\s*\$a([0-3])\s*(?:,\s*\$(?:zero|0)\s*)?$");
    let mut seen: Vec<(usize, String)> = vec![];
    for l in splitlines(asm) {
        let Some(m) = line.match_at(l, 0) else { continue };
        let op = st(group(l, &m, 1));
        if op.starts_with("jal") {
            break;
        }
        if !matches!(op.as_str(), "addu" | "move" | "or" | "daddu") {
            continue;
        }
        let args = super::csource::strip(group(l, &m, 2));
        if let Some(c) = copy.match_at(args, 0) {
            let entry = (st(group(args, &c, 2)).parse::<usize>().unwrap_or(9), st(group(args, &c, 1)));
            if !seen.contains(&entry) {
                seen.push(entry);
            }
        }
    }
    (0..4).filter(|n| seen.iter().filter(|(a, _)| a == n).count() > 1).collect()
}

/// Every mention of `name` in the body (declarations included; the caller skips those).
pub(super) fn mentions(part: &View, name: &str) -> Vec<(usize, usize)> {
    let word = re(&format!(r"(?<![\w.>]){}\b", st(&escape(&cs(name)))));
    word.find_all(slice(&part.clean, 0, part.end))
        .into_iter()
        .map(|m| (m[0].unwrap(), m[1].unwrap()))
        .filter(|&(s, _)| s > part.opening)
        .collect()
}

/// Whether a statement starts at `at`: after `;`, a brace, a label, `else`, `do` or a control statement's `)`.
pub(super) fn statement_start(part: &View, at: usize) -> bool {
    let before = rstrip(slice(&part.clean, part.opening, at));
    let Some(&last) = before.last() else { return false };
    ";{})".contains(last) || re(r"\b(?:else|do)$").search(before, 0).is_some()
}

/// The bits a read of the variable at `s..e` uses: 8 or 16, `None` when it may use the whole word.
pub(super) fn read_width(part: &View, s: usize, e: usize) -> Option<u32> {
    let before = rstrip(slice(&part.clean, part.opening, s));
    let after = slice(&part.clean, e, part.end);
    if re(r"^\s*(?:\+\+|--|\[|\(|->|\.)").search(after, 0).is_some() {
        return None;
    }
    // A cast binds tighter than any operator that can follow.
    if let Some(m) = re(r"\(\s*([su]8|[su]16|(?:(?:un)?signed\s+)?(?:short|char))\s*\)$").search(before, 0) {
        let kind = st(group(before, &m, 1));
        return Some(if kind.ends_with('8') || kind.ends_with("char") { 8 } else { 16 });
    }
    // Otherwise the variable must be the operator's whole left operand: `a / x << 16` divides the word.
    let opens = match before.last() {
        Some('(') | Some(',') | Some('{') => true,
        Some('=') => re(r"(?:[=!<>]=)$").search(before, 0).is_none(),
        _ => false,
    };
    if !opens {
        return None;
    }
    // Nothing that binds tighter than the mask or the shift may take the constant first: `x << 16 - n`, `x & 0xFF << 8`.
    let number = r"(0[xX][0-9A-Fa-f]+|\d+)[uU]?\s*(?=[;,)&|^]|>>|\?)";
    if let Some(m) = re(&format!(r"^\s*<<\s*{number}")).match_at(after, 0) {
        let by = int(&st(group(after, &m, 1)))?;
        return if by >= 32 { None } else if by >= 24 { Some(8) } else if by >= 16 { Some(16) } else { None };
    }
    if let Some(m) = re(&format!(r"^\s*&(?!&)\s*{number}")).match_at(after, 0) {
        if re(r"^\s*>>").search(slice_from(after, m[1].unwrap()), 0).is_some() {
            return None;
        }
        let mask = int(&st(group(after, &m, 1)))?;
        return if mask <= 0xFF { Some(8) } else if mask <= 0xFFFF { Some(16) } else { None };
    }
    None
}

fn int(t: &str) -> Option<u64> {
    match t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        Some(h) => u64::from_str_radix(h, 16).ok(),
        None if t.len() > 1 && t.starts_with('0') => u64::from_str_radix(t, 8).ok(),
        None => t.parse().ok(),
    }
}

/// `variants(source, name, asm)`: (family, source) children; an empty `asm` skips the prologue check.
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if re(r"\b(?:asm|__asm__)\b").search(part.body(), 0).is_some() {
        return vec![];
    }
    let twice = if asm.is_empty() { None } else { Some(copied_twice(asm)) };
    if twice.as_ref().is_some_and(|t| t.is_empty()) {
        return vec![];
    }
    let positions = argument_positions(&part);
    // Locals declared `s32 x;` or `s32 x = ...;`: `locals_for` lists the plain ones it is safe to retype.
    let locals: Vec<(String, (usize, usize))> = locals_for(&part)
        .iter()
        .filter(|d| is_word(&words(d.type_(&part))))
        .map(|d| (st(d.name(&part)), d.type_span))
        .collect();
    let mut out: Vec<(String, Text)> = vec![];
    for (start, _, param, kind) in parameters(&part) {
        if !is_word(&kind) {
            continue;
        }
        if let Some(t) = &twice {
            let slot = positions.iter().position(|&(a, b)| a <= start && start < b);
            if !slot.is_some_and(|i| t.contains(&i)) {
                continue;
            }
        }
        let param = st(&param);
        let Some((copies, bits)) = copy_group(&part, &param, &locals) else { continue };
        let type_end = start + rstrip_len(slice(&part.clean, start, part.opening), &param);
        for sign in ["s", "u"] {
            let narrow = cs(&format!("{sign}{bits}"));
            let mut edits: Vec<Edit> = vec![(start, type_end, narrow.clone())];
            edits.extend(copies.iter().map(|&(a, b)| (a, b, narrow.clone())));
            out.push((FAMILY.to_string(), edit(source, &edits)));
        }
    }
    out.truncate(LIMIT);
    out
}

/// Where the type before the parameter's name ends, from the declaration's start.
fn rstrip_len(text: &[char], param: &str) -> usize {
    let at = re(&format!(r"\s+{}\b", st(&escape(&cs(param))))).search(text, 0).and_then(|m| m[0]);
    at.unwrap_or(0)
}

pub(super) fn words(t: &[char]) -> String {
    st(t).split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The spans of the function's parameters, in order: the position is the argument register while every one is a word,
/// so a `float`, `double` or 64-bit parameter ends the list.
fn argument_positions(part: &View) -> Vec<(usize, usize)> {
    let head = slice(&part.clean, 0, part.opening);
    let Some(open) = re(r"\([^()]*\)\s*$").search(head, 0).and_then(|m| m[0]) else { return vec![] };
    let Some(end) = close(&part.clean, open, '(', ')') else { return vec![] };
    let wide = re(r"\b(?:f32|f64|float|double|s64|u64|long\s+long)\b(?![^,]*\*)");
    super::integer_repair_support::split_args(slice(&part.clean, open + 1, end - 1))
        .iter()
        .map(|&(a, b)| (open + 1 + a, open + 1 + b))
        .take_while(|&(a, b)| wide.search(slice(&part.clean, a, b), 0).is_none())
        .collect()
}

/// The type spans of the locals copied from `param` (directly or through one another) and the width every read of the
/// group stays inside; `None` when there is no copy, no narrow read, or a read that may use the whole word.
fn copy_group(part: &View, param: &str, locals: &[(String, (usize, usize))]) -> Option<(Vec<(usize, usize)>, u32)> {
    let mut members: Vec<String> = vec![param.to_string()];
    let mut at = 0;
    while at < members.len() {
        let from = st(&escape(&cs(&members[at])));
        let copy = re(&format!(r"(?<![\w.>])([A-Za-z_]\w*)\s*=\s*{from}\s*;"));
        for m in copy.find_all(part.body()) {
            let to = st(group(part.body(), &m, 1));
            if !members.contains(&to) && locals.iter().any(|(n, _)| *n == to) {
                members.push(to);
            }
        }
        at += 1;
    }
    if members.len() < 2 {
        return None;
    }
    let types: Vec<(usize, usize)> = locals.iter().filter(|(n, _)| members[1..].contains(n)).map(|(_, t)| *t).collect();
    let declared: Vec<usize> = types.iter().map(|&(_, b)| b).collect();
    let assign = re(r"^\s*(?:[-+*&|^]?=)(?!=)");
    let mut bits = 0;
    for member in &members {
        for (s, e) in mentions(part, member) {
            if declared.iter().any(|&t| t <= s && slice(&part.clean, t, s).iter().all(|c| c.is_whitespace())) {
                continue;
            }
            if statement_start(part, s) && assign.match_at(slice(&part.clean, e, part.end), 0).is_some() {
                continue;
            }
            if copies_into(part, s, e, &members) {
                continue;
            }
            bits = bits.max(read_width(part, s, e)?);
        }
    }
    (bits > 0).then_some((types, bits))
}

/// Whether the mention at `s..e` is the whole right side of an assignment statement to a member of the group.
pub(super) fn copies_into(part: &View, s: usize, e: usize, members: &[String]) -> bool {
    if re(r"^\s*;").match_at(slice(&part.clean, e, part.end), 0).is_none() {
        return false;
    }
    let before = slice(&part.clean, part.opening, s);
    let Some(m) = re(r"(?<![\w.>])([A-Za-z_]\w*)\s*=\s*$").search(before, 0) else { return false };
    members.contains(&st(group(before, &m, 1))) && statement_start(part, part.opening + m[0].unwrap())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "narrow_parameter_copy_pair.variants" => {
            let asm = if a.len() > 2 && a[2] != "none" { text(a[2]) } else { vec![] };
            let v = variants(&text(a[0]), &text(a[1]), &asm);
            Some(list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ASM: &str = "glabel f\n  addiu $sp, $sp, -0x30\n  addu $s3, $a0, $zero\n  addu $s2, $a3, $zero\n  addu $s1, $a2, $zero\n  lbu $a3, 0x0($s0)\n  beqz $a3, .L1\n  addu $s4, $a2, $zero\n  jal g\n  nop\n";
    const SRC: &str = "void f(u8 *font, u8 *text, s32 start, s16 y) {\n    s32 t;\n    s32 x;\n    u8 c;\n    x = start;\n    c = *text;\n    if (c != 0) {\n        do {\n            t = x << 0x10;\n            x += g(font, t >> 0x10, y, c);\n            text += 1;\n            if (*text == 0xA) {\n                x = start;\n            }\n            c = *text;\n        } while (c != 0);\n    }\n}\n";

    fn run(source: &str, asm: &str) -> Vec<String> {
        variants(&cs(source), &cs("f"), &cs(asm)).iter().map(|(_, t)| st(t)).collect()
    }

    #[test]
    fn narrows_the_parameter_and_its_copy_together() {
        let out = run(SRC, ASM);
        assert_eq!(out.len(), 2);
        assert_eq!(out[0], SRC.replace("s32 start", "s16 start").replace("s32 x;", "s16 x;"));
        assert_eq!(out[1], SRC.replace("s32 start", "u16 start").replace("s32 x;", "u16 x;"));
        assert_eq!(run(SRC, ""), out);
    }

    #[test]
    fn dispatch_quotes_the_family_name() {
        use super::super::fmt::{s, tuple};
        let hex = |t: &str| s(&cs(t))[2..].to_string(); // an argument is the bare text, an answer's carries `s:`
        let answer = dispatch("narrow_parameter_copy_pair.variants", &[&hex(SRC), &hex("f"), &hex(ASM)]).unwrap();
        let first = tuple(&[s(&cs(FAMILY)), s(&cs(&run(SRC, ASM)[0]))]);
        assert!(answer.contains(&first), "{answer}");
        assert!(dispatch("narrow_parameter_copy_pair.other", &[]).is_none());
    }

    #[test]
    fn follows_a_copy_of_a_copy() {
        let source = SRC.replace("    s32 x;\n", "    s32 x;\n    s32 kept;\n").replace("    x = start;\n    c", "    kept = start;\n    x = kept;\n    c");
        let out = run(&source, ASM);
        assert!(out[0].contains("s16 kept;") && out[0].contains("s16 x;") && out[0].contains("s16 start,"), "{}", out[0]);
    }

    #[test]
    fn casts_and_masks_are_narrow_reads() {
        let byte = SRC.replace("t = x << 0x10;", "t = (u8) x;").replace("t >> 0x10", "t");
        assert!(run(&byte, ASM)[0].contains("s8 start"));
        let mask = SRC.replace("t = x << 0x10;", "t = x & 0xFFFF;").replace("t >> 0x10", "t");
        assert!(run(&mask, ASM)[0].contains("s16 start"));
    }

    #[test]
    fn declines_a_read_of_the_whole_word() {
        for read in ["t = x;", "t = x << 8;", "t = 100 / x << 0x10;", "t = x & 0xFFFF0;", "t = x + 1;", "t = x++ << 0x10;", "t = x << 0x10 - 4;"] {
            assert!(run(&SRC.replace("t = x << 0x10;", read), ASM).is_empty(), "{read}");
        }
        assert!(run(&SRC.replace("x += g", "x >>= g"), ASM).is_empty());
        assert!(run(&SRC.replace("text += 1;", "text += start;"), ASM).is_empty());
        assert!(run(&SRC.replace("text += 1;", "h(&x);"), ASM).is_empty());
    }

    #[test]
    fn needs_a_copy_and_the_targets_two_moves() {
        assert!(run(&SRC.replace("x = start;", "x = 0;"), ASM).is_empty());
        assert!(run(SRC, &ASM.replace("  addu $s4, $a2, $zero\n", "  addu $s4, $s1, $zero\n")).is_empty());
        assert_eq!(copied_twice(&cs(ASM)), vec![2]);
        assert_eq!(copied_twice(&cs("  move $s0, $a1\n  jal g\n  move $s1, $a1\n")), Vec::<usize>::new());
    }

    #[test]
    fn a_double_parameter_hides_the_register_after_it() {
        let source = SRC.replace("u8 *font, u8 *text, s32 start, s16 y", "u8 *font, f64 scale, s32 start, u8 *text");
        assert!(run(&source, ASM).is_empty());
        assert_eq!(run(&source, "").len(), 2);
    }
}
