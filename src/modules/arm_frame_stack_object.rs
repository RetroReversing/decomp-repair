//! Rust-only repair: a stack object m2c declared too small on ARM/Thumb, sized from the frame the target reserves.
//!
//! m2c names a local whose address it passes on after its offset and gives it one word (`M2C_UNK sp0;`). When it is
//! really a buffer, the frame comes out too small: the draft's `sub sp, #4` against the target's `add sp, #-0x15C`.
//! On ARM and Thumb the target's own prologue says how big the frame is (`sub sp, #N`, `add sp, #-N`, or, for a large
//! frame, `ldr rX, =0xFFFFFnnn; add sp, rX`), so an object runs up to the next `spNN` local, or to the end of the
//! frame. A call that takes the buffer along with a constant length inside that room names the size too (a buffer of
//! 0x15A bytes still reserves 0x15C). The other stack-extent families read MIPS frames only.
//!
//! A 22-instruction Thumb function of a GBA game (agbcc's old compiler, `-mthumb-interwork -O2`) that copies a table
//! into a stack buffer and the buffer into RAM: `M2C_UNK sp0;` -> `u8 sp0[0x15C];` took the draft from 2 to exact.
//! Of that game's 20 other open functions it writes children for, 12 scored better (a `s16 sp0;` as `s16 sp0[2];`
//! 925 -> 365 and 920 -> 510); none of those was taken to a match.
//!
//! The object's address uses are written as the array's name; where it is also read or written as a value, the array
//! keeps the declared type and those uses become `spN[0]`. One child sizes every undersized object at once (each at its
//! call length, else its room), then one per object and size.
use std::collections::HashSet;

use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, group, re, re_m, Edit};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "arm_frame_stack_object",
    families: &["arm_frame_stack_object"],
    needs: &["source", "name", "asm"],
    order: 93,
    lanes: &["draft", "beam", "local"],
    archs: &["arm", "thumb"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "arm_frame_stack_object";
const LARGEST: i64 = 0x4000;
const LIMIT: usize = 24;
type Text = Vec<char>;

fn s(t: &[char]) -> String {
    t.iter().collect()
}

fn number(text: &str) -> Option<i64> {
    let t = text.trim().trim_end_matches(['u', 'U', 'l', 'L']);
    let (negative, t) = match t.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, t),
    };
    let value = match t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        Some(hex) => i64::from_str_radix(hex, 16).ok()?,
        None => t.parse::<i64>().ok()?,
    };
    Some(if negative { -value } else { value })
}

/// The bytes of locals the target's prologue reserves below its saved registers (`None`: it reserves none).
pub fn frame_size(asm: &[char]) -> Option<i64> {
    let text = s(asm);
    let lines: Vec<&str> = text.lines().collect();
    let mut total = 0i64;
    let mut loaded: Vec<(String, i64)> = vec![];
    for line in &lines {
        let code = line.split('@').next().unwrap_or("").replace(',', " ").to_ascii_lowercase();
        let words: Vec<&str> = code.split_whitespace().collect();
        let Some(&op) = words.first() else { continue };
        // the prologue ends at the first call or branch
        if op.starts_with('b') && !op.starts_with("bic") {
            break;
        }
        if op.starts_with("ldr") && words.len() >= 3 {
            // `ldr r4, _08008054 @ =0xFFFFFDFC`, `ldr r4, =0xFFFFFDFC`, or a literal the file spells under the label
            let value = line
                .split('=')
                .nth(1)
                .and_then(|v| v.split_whitespace().next())
                .and_then(number)
                .or_else(|| {
                    let label = line.split_whitespace().nth(2)?;
                    let at = lines.iter().find_map(|l| l.trim().strip_prefix(label)?.strip_prefix(':'))?;
                    number(at.trim().strip_prefix(".4byte")?.split_whitespace().next()?)
                });
            if let Some(v) = value {
                loaded.push((words[1].to_string(), v));
            }
            continue;
        }
        if (op != "sub" && op != "add") || words.get(1) != Some(&"sp") {
            continue;
        }
        let mut rest = &words[2..];
        if rest.first() == Some(&"sp") {
            rest = &rest[1..];
        }
        let Some(&last) = rest.first() else { continue };
        let value = match last.strip_prefix('#') {
            Some(imm) => number(imm),
            None => loaded.iter().rev().find(|(r, _)| r == last).map(|(_, v)| *v),
        };
        let Some(mut v) = value else { continue };
        if v > i64::from(i32::MAX) {
            v -= 1 << 32;
        }
        let grows = if op == "sub" { v } else { -v };
        if grows > 0 {
            total += grows;
        }
    }
    (total > 0 && total <= LARGEST).then_some(total)
}

fn width(kind: &str) -> Option<i64> {
    if kind.ends_with('*') {
        return Some(4);
    }
    match kind {
        "s8" | "u8" | "char" | "M2C_UNK8" => Some(1),
        "s16" | "u16" | "short" | "M2C_UNK16" => Some(2),
        "s32" | "u32" | "int" | "f32" | "float" | "M2C_UNK" | "M2C_UNK32" => Some(4),
        "s64" | "u64" | "f64" | "double" => Some(8),
        _ => None,
    }
}

/// One undersized (or wrongly sized) stack object: where its declaration is and what a new size rewrites.
struct Object {
    name: String,
    kind: String,
    element: i64,
    /// `type name` or `type name[n]` in the declaration.
    declaration: (usize, usize),
    /// `&name` spans (rewritten to `name`).
    addressed: Vec<(usize, usize)>,
    /// Uses of a former scalar as a value (rewritten to `name[0]`).
    values: Vec<(usize, usize)>,
    sizes: Vec<i64>,
}

impl Object {
    fn edits(&self, size: i64) -> Vec<Edit> {
        let typed = if self.values.is_empty() && !self.kind.ends_with('*') && self.element != 1 {
            ("u8".to_string(), size)
        } else {
            (self.kind.clone(), size / self.element)
        };
        let count = if typed.1 > 9 { format!("0x{:X}", typed.1) } else { typed.1.to_string() };
        let space = if typed.0.ends_with('*') { "" } else { " " };
        let mut out: Vec<Edit> =
            vec![(self.declaration.0, self.declaration.1, cs(&format!("{}{space}{}[{count}]", typed.0, self.name)))];
        out.extend(self.addressed.iter().map(|&(a, b)| (a, b, cs(&self.name))));
        out.extend(self.values.iter().map(|&(a, b)| (a, b, cs(&format!("{}[0]", self.name)))));
        out
    }
}

/// The constant arguments of the calls that take `name` (or `&name`) as an argument.
fn call_lengths(body: &str, name: &str) -> Vec<i64> {
    let pattern = re(r"\b([A-Za-z_]\w*)\s*\(((?:[^()]|\((?:[^()]|\([^()]*\))*\))*)\)\s*;");
    let chars = cs(body);
    let own = re(&format!(r"^\s*(?:\([^()]*\*\s*\)\s*)?(?&)?\s*{name}\s*$"));
    let mut out = vec![];
    for m in finditer(&pattern, &chars, 0, chars.len()) {
        let arguments = s(group(&chars, &m, 2));
        let mut parts = vec![String::new()];
        let mut depth = 0i32;
        for c in arguments.chars() {
            match c {
                '(' => depth += 1,
                ')' => depth -= 1,
                ',' if depth == 0 => {
                    parts.push(String::new());
                    continue;
                }
                _ => {}
            }
            parts.last_mut().unwrap().push(c);
        }
        if parts.iter().any(|p| own.search(&cs(p), 0).is_some()) {
            out.extend(parts.iter().filter_map(|p| number(p)));
        }
    }
    out
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let Some(frame) = frame_size(asm) else { return vec![] };
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let (opening, end) = (part.opening, part.end);
    let declaration = re_m(r"^[ \t]*([A-Za-z_]\w*(?:[ \t]*\*+)?)([ \t]*)(sp([0-9A-F]+))([ \t]*\[[ \t]*(0x[0-9A-Fa-f]+|[0-9]+)[ \t]*\])?[ \t]*;");
    let hits = finditer(&declaration, clean, opening, end);
    let offsets: Vec<i64> = hits.iter().filter_map(|m| i64::from_str_radix(&s(group(clean, m, 4)), 16).ok()).collect();
    let body = s(&clean[opening..end]);
    let mut objects: Vec<Object> = vec![];
    for m in &hits {
        let kind = s(group(clean, m, 1)).trim().to_string();
        let local = s(group(clean, m, 3));
        let Ok(offset) = i64::from_str_radix(&s(group(clean, m, 4)), 16) else { continue };
        let Some(element) = width(&kind) else { continue };
        let array = m[10].is_some();
        let old = if array {
            let Some(n) = number(&s(group(clean, m, 6))) else { continue };
            n * element
        } else {
            element
        };
        let bound = offsets.iter().copied().filter(|&o| o > offset).min().unwrap_or(frame).min(frame);
        let room = bound - offset;
        if room <= 0 {
            continue;
        }
        let declared_end = m[0].unwrap() + s(group(clean, m, 0)).chars().count();
        let uses = finditer(&re(&format!(r"\b{local}\b")), clean, declared_end, end);
        let (mut addressed, mut values, mut usable) = (vec![], vec![], true);
        for u in &uses {
            let (a, b) = (u[0].unwrap(), u[1].unwrap());
            let mut k = a;
            while k > opening && clean[k - 1].is_whitespace() {
                k -= 1;
            }
            // `&name` is an address-of unless the `&` follows an operand (a bitwise and)
            let unary = k > opening && clean[k - 1] == '&' && {
                let mut j = k - 1;
                while j > opening && clean[j - 1].is_whitespace() {
                    j -= 1;
                }
                let before = clean[j - 1];
                let cast = before == ')' && {
                    let mut i = j - 1;
                    while i > opening && clean[i - 1].is_whitespace() {
                        i -= 1;
                    }
                    clean[i - 1] == '*'
                };
                cast || !(before.is_alphanumeric() || before == '_' || before == ')' || before == ']' || before == '&')
            };
            let mut after = b;
            while after < end && clean[after].is_whitespace() {
                after += 1;
            }
            let member = matches!(clean.get(after), Some('.' | '[' | '(')) || s(&clean[after..(after + 2).min(end)]) == "->";
            if array {
                if unary && !member {
                    addressed.push((k - 1, b));
                }
            } else if member {
                usable = false;
            } else if unary {
                addressed.push((k - 1, b));
            } else {
                values.push((a, b));
            }
        }
        // a scalar is a buffer only when its address goes somewhere; an array only when it is handed on
        if !usable || uses.is_empty() || (!array && addressed.is_empty()) {
            continue;
        }
        let mut sizes: Vec<i64> = vec![];
        for length in call_lengths(&body, &local) {
            if length > element && length <= room && length > room - 8 && length % element == 0 {
                sizes.push(length);
            }
        }
        if room % element == 0 && (array || room > element) {
            sizes.push(room);
        }
        let mut seen = HashSet::new();
        sizes.retain(|&n| n != old && seen.insert(n));
        if sizes.is_empty() {
            continue;
        }
        let start = m[2].unwrap();
        let mut stop = if array { m[11].unwrap() } else { m[7].unwrap() };
        while stop > start && clean[stop - 1].is_whitespace() {
            stop -= 1;
        }
        objects.push(Object { name: local, kind, element, declaration: (start, stop), addressed, values, sizes });
    }
    let mut out: Vec<(Text, Text)> = vec![];
    let mut seen: HashSet<Text> = HashSet::new();
    let mut offer = |edits: Vec<Edit>| {
        let child = edit(source, &edits);
        if child != source && seen.insert(child.clone()) && out.len() < LIMIT {
            out.push((cs(FAMILY), child));
        }
    };
    if objects.len() > 1 {
        offer(objects.iter().flat_map(|o| o.edits(o.sizes[0])).collect());
    }
    for object in &objects {
        for &size in &object.sizes {
            offer(object.edits(size));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "arm_frame_stack_object.variants" => {
            let asm = if a.len() > 2 { text(a[2]) } else { vec![] };
            let v = variants(&text(a[0]), &text(a[1]), &asm);
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const THUMB: &str = "f:\n\tpush {r4, lr}\n\tadd sp, #-0x15C\n\tldr r1, _08001EFC @ =0x080221C4\n\tmov r0, sp\n\tbl copy\n\tadd sp, #0x15C\n\tpop {r4}\n";

    #[test]
    fn reads_the_prologues_frame() {
        assert_eq!(frame_size(&cs(THUMB)), Some(0x15C));
        assert_eq!(frame_size(&cs("f:\n sub sp, sp, #32\n bl g\n sub sp, #4\n")), Some(32));
        assert_eq!(frame_size(&cs("f:\n push {lr}\n ldr r4, _1 @ =0xFFFFFDFC\n add sp, r4\n bl g\n")), Some(0x204));
        assert_eq!(frame_size(&cs("f:\n ldr r4, L1\n add sp, r4\n bx lr\nL1: .4byte 0xFFFFFF00\n")), Some(0x100));
        assert_eq!(frame_size(&cs("f:\n addiu $sp, $sp, -0x20\n jr $ra\n")), None);
    }

    #[test]
    fn sizes_a_word_local_that_is_really_a_buffer() {
        let src = "void f(void) {\n    M2C_UNK sp0;\n\n    copy(&sp0, (M2C_UNK *)0x080221C4, 0x15C);\n    copy((M2C_UNK *)0x03003C90, &sp0, 0x15C);\n}\n";
        let res = variants(&cs(src), &cs("f"), &cs(THUMB));
        assert_eq!(res.len(), 1, "{res:?}");
        assert_eq!(
            s(&res[0].1),
            "void f(void) {\n    u8 sp0[0x15C];\n\n    copy(sp0, (M2C_UNK *)0x080221C4, 0x15C);\n    copy((M2C_UNK *)0x03003C90, sp0, 0x15C);\n}\n"
        );
    }

    #[test]
    fn offers_the_call_length_the_room_and_a_combined_child() {
        let asm = "f:\n sub sp, #0x20\n bl g\n";
        let src = "void f(void) {\n    s32 sp0;\n    char sp10[4];\n    g(&sp0, 0xA);\n    h(sp10);\n    x = sp0;\n}\n";
        let res: Vec<String> = variants(&cs(src), &cs("f"), &cs(asm)).iter().map(|(_, t)| s(t)).collect();
        assert!(res[0].contains("s32 sp0[4];") && res[0].contains("char sp10[0x10];"), "{res:?}");
        assert!(res[0].contains("g(sp0, 0xA)") && res[0].contains("x = sp0[0];"), "{res:?}");
        assert!(res.len() == 3, "{res:?}");
        // a buffer already the frame's size, and a function with no frame, get nothing
        let sized = "void f(void) {\n    u8 sp0[0x20];\n    g(sp0);\n}\n";
        assert!(variants(&cs(sized), &cs("f"), &cs(asm)).is_empty());
        assert!(variants(&cs(src), &cs("f"), &cs("f:\n bx lr\n")).is_empty());
    }
}
