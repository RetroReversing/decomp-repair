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
//!
//! An object already declared as an array keeps its element type and gets the count its room holds (`s32 sp4[16]` with
//! 16 bytes of room: `s32 sp4[4]`): uses like `(&sp4[0])[i]` stay as they are, so bytes in their place would be another
//! program that happens to score better. GCC gives the first declared local the highest address, so the child that sizes
//! the objects is also offered with their declarations in that order (offset 0 last).
//!
//! `arm_stack_store_into_object`: the word m2c passes as a last argument because the target stores it at `[sp]` before
//! the call (`f(p, sp, 0)`), when that is no argument: the call's own register for it is never set, and only a fifth
//! argument goes on the stack. The object at sp+0 is what the call takes, so the store goes into it
//! (`*(s32 *)sp = 0; f(p, sp);`) and the prototype loses the parameter.
use std::collections::HashSet;

use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, group, re, re_m, Edit};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "arm_frame_stack_object",
    families: &["arm_frame_stack_object", "arm_stack_store_into_object"],
    needs: &["source", "name", "asm"],
    order: 93,
    lanes: &["draft", "beam", "local"],
    archs: &["arm", "thumb"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "arm_frame_stack_object";
const STORE_FAMILY: &str = "arm_stack_store_into_object";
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
    /// Declared as an array: its element type is known, and its uses rely on it.
    array: bool,
    /// `type name` or `type name[n]` in the declaration.
    declaration: (usize, usize),
    /// `&name` spans (rewritten to `name`).
    addressed: Vec<(usize, usize)>,
    /// Uses of a former scalar as a value (rewritten to `name[0]`).
    values: Vec<(usize, usize)>,
    sizes: Vec<i64>,
}

impl Object {
    /// The declaration with a new size, without its semicolon.
    fn declared(&self, size: i64) -> String {
        let typed = if !self.array && self.values.is_empty() && !self.kind.ends_with('*') && self.element != 1 {
            ("u8".to_string(), size)
        } else {
            (self.kind.clone(), size / self.element)
        };
        let count = if typed.1 > 9 { format!("0x{:X}", typed.1) } else { typed.1.to_string() };
        let space = if typed.0.ends_with('*') { "" } else { " " };
        format!("{}{space}{}[{count}]", typed.0, self.name)
    }

    fn edits(&self, size: i64) -> Vec<Edit> {
        let mut out = vec![(self.declaration.0, self.declaration.1, cs(&self.declared(size)))];
        out.extend(self.uses());
        out
    }

    fn uses(&self) -> Vec<Edit> {
        let mut out: Vec<Edit> = vec![];
        out.extend(self.addressed.iter().map(|&(a, b)| (a, b, cs(&self.name))));
        out.extend(self.values.iter().map(|&(a, b)| (a, b, cs(&format!("{}[0]", self.name)))));
        out
    }
}

/// A call's or a prototype's list cut at its own commas.
fn arguments(list: &str) -> Vec<String> {
    let mut parts = vec![String::new()];
    let mut depth = 0i32;
    for c in list.chars() {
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
    parts
}

/// The constant arguments of the calls that take `name` (or `&name`) as an argument.
fn call_lengths(body: &str, name: &str) -> Vec<i64> {
    let pattern = re(r"\b([A-Za-z_]\w*)\s*\(((?:[^()]|\((?:[^()]|\([^()]*\))*\))*)\)\s*;");
    let chars = cs(body);
    let own = re(&format!(r"^\s*(?:\([^()]*\*\s*\)\s*)?(?&)?\s*{name}\s*$"));
    let mut out = vec![];
    for m in finditer(&pattern, &chars, 0, chars.len()) {
        let parts = arguments(&s(group(&chars, &m, 2)));
        if parts.iter().any(|p| own.search(&cs(p), 0).is_some()) {
            out.extend(parts.iter().filter_map(|p| number(p)));
        }
    }
    out
}

/// For each `bl callee`, whether the straight code above it stores a word at `[sp]` and never sets the register of
/// argument `last` (0 to 3). Before the first call that register may still hold one of the function's own `parameters`.
fn stack_words(asm: &str, callee: &str, last: usize, parameters: usize) -> Vec<bool> {
    let mut out = vec![];
    let (mut stored, mut set) = (false, last < parameters);
    let register = format!("r{last}");
    let mut begun = false;
    for line in asm.lines() {
        let code = line.split('@').next().unwrap_or("").replace(',', " , ").to_ascii_lowercase();
        let words: Vec<&str> = code.split_whitespace().filter(|w| *w != ",").collect();
        let Some(&op) = words.first() else { continue };
        if op.starts_with('.') || op.contains("func_start") {
            continue;
        }
        if op.ends_with(':') {
            if !begun {
                continue; // the function's own label
            }
            // a branch may arrive here with the register set
            (stored, set) = (false, true);
            continue;
        }
        begun = true;
        if op == "bl" {
            if words.get(1) == Some(&callee.to_ascii_lowercase().as_str()) {
                out.push(stored && !set);
            }
            // the call destroys r0 to r3: what they held before it is no argument of the next one
            (stored, set) = (false, false);
            continue;
        }
        if op.starts_with('b') && !op.starts_with("bic") {
            continue;
        }
        if op == "str" {
            let address = words[2..].concat();
            stored |= address == "[sp]"
                || address.strip_prefix("[sp#").and_then(|v| number(v.strip_suffix(']')?)) == Some(0);
        } else if op.starts_with("ldm") || op == "pop" {
            set = true;
        } else if !op.starts_with("str") && !op.starts_with("cmp") && !op.starts_with("cmn") && !op.starts_with("tst") {
            set |= words.get(1) == Some(&register.as_str());
        }
    }
    out
}

/// The last argument of a call that takes the object at sp+0, stored into that object instead (see the module's text).
fn stores(source: &[char], clean: &[char], (opening, end): (usize, usize), asm: &str, bottom: &[(String, bool)]) -> Vec<Text> {
    let mut out: Vec<Text> = vec![];
    let mut done: HashSet<String> = HashSet::new();
    let call = re(r"\b([A-Za-z_]\w*)[ \t]*\(((?:[^();{}]|\((?:[^();{}]|\([^();{}]*\))*\))*)\)");
    let calls = finditer(&call, clean, opening, end);
    let own = finditer(&re(r"\(([^{}]*)\)\s*$"), clean, clean[..opening].iter().rposition(|&c| matches!(c, ';' | '}')).map_or(0, |i| i + 1), opening);
    let parameters = own.first().map_or(4, |m| arguments(&s(group(clean, m, 1))).iter().filter(|p| !matches!(p.trim(), "" | "void")).count());
    let plain = re(r"^(?:\([A-Za-z_][\w \t]*\**\)[ \t]*)?-?\w+$");
    for m in &calls {
        let callee = s(group(clean, m, 1));
        if !done.insert(callee.clone()) {
            continue;
        }
        let same: Vec<_> = calls.iter().filter(|c| s(group(clean, c, 1)) == callee).collect();
        let count = arguments(&s(group(clean, m, 2))).len();
        if !(2..=4).contains(&count) {
            continue;
        }
        let words = stack_words(asm, &callee, count - 1, parameters);
        if words.len() != same.len() || !words.iter().all(|w| *w) {
            continue;
        }
        let mut edits: Vec<Edit> = vec![];
        for c in &same {
            let list = s(group(clean, c, 2));
            let parts = arguments(&list);
            let value = parts[parts.len() - 1].trim().to_string();
            let object = parts[..parts.len() - 1].iter().find_map(|p| {
                bottom.iter().find(|(n, _)| re(&format!(r"^\s*(?:\([^()]*\*\s*\)\s*)?&?\s*{n}\s*$")).search(&cs(p), 0).is_some())
            });
            let (Some((object, array)), true) = (object, parts.len() == count && plain.search(&cs(&value), 0).is_some()) else {
                break;
            };
            // the statement the call is in must be a plain one: the store goes on a line of its own above it
            let mut start = c[0].unwrap();
            while start > opening && !matches!(clean[start - 1], ';' | '{' | '}' | ':') {
                start -= 1;
            }
            while clean[start].is_whitespace() {
                start += 1;
            }
            let head = s(&clean[start..c[0].unwrap()]);
            let guarded = re(r"\b(?:else|do|while|for|case)\b|&&|\|\||\?|\bif\b.*\)\s*$").search(&cs(&head), 0).is_some();
            if guarded {
                break;
            }
            let line = (opening..start).rev().find(|&i| clean[i] == '\n').map_or(start, |i| i + 1);
            let lead = s(&clean[line..start]);
            if !lead.trim().is_empty() {
                break;
            }
            let address = if *array { object.clone() } else { format!("&{object}") };
            edits.push((start, start, cs(&format!("*(s32 *) {address} = {value};\n{lead}"))));
            let cut = c[4].unwrap() + list.chars().count() - parts[parts.len() - 1].chars().count() - 1;
            edits.push((cut, c[5].unwrap(), vec![]));
        }
        if edits.len() != same.len() * 2 {
            continue;
        }
        let prototype = re(&format!(r"\b{callee}[ \t]*\(((?:[^();{{}}]|\([^();{{}}]*\))*)\)[ \t]*;"));
        for p in finditer(&prototype, clean, 0, opening) {
            let list = s(group(clean, &p, 1));
            let parts = arguments(&list);
            if parts.len() == count {
                let to = p[3].unwrap();
                edits.push((to - parts[count - 1].chars().count() - 1, to, vec![]));
            }
        }
        edits.sort_by_key(|e| e.0);
        out.push(edit(source, &edits));
    }
    out
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let Some(frame) = frame_size(asm) else { return vec![] };
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let (opening, end) = (part.opening, part.end);
    let declaration = re_m(r"^[ \t]*([A-Za-z_]\w*(?:[ \t]*\*+)?)([ \t]*)(sp([0-9A-F]*))([ \t]*\[[ \t]*(0x[0-9A-Fa-f]+|[0-9]+)[ \t]*\])?[ \t]*;");
    let hits = finditer(&declaration, clean, opening, end);
    // `sp` itself is the object at sp+0
    let offset_of = |m: &Vec<Option<usize>>| i64::from_str_radix(&format!("0{}", s(group(clean, m, 4))), 16).ok();
    let offsets: Vec<i64> = hits.iter().filter_map(offset_of).collect();
    let body = s(&clean[opening..end]);
    let mut objects: Vec<Object> = vec![];
    for m in &hits {
        let kind = s(group(clean, m, 1)).trim().to_string();
        let local = s(group(clean, m, 3));
        let Some(offset) = offset_of(m) else { continue };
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
        objects.push(Object { name: local, kind, element, array, declaration: (start, stop), addressed, values, sizes });
    }
    let mut out: Vec<(Text, Text)> = vec![];
    let mut seen: HashSet<Text> = HashSet::new();
    let mut offer = |family: &str, child: Text| {
        if child != source && seen.insert(child.clone()) && out.len() < LIMIT {
            out.push((cs(family), child));
        }
    };
    if objects.len() > 1 {
        offer(FAMILY, edit(source, &objects.iter().flat_map(|o| o.edits(o.sizes[0])).collect::<Vec<Edit>>()));
    }
    // the same with the frame's declarations written from its top down
    let mut order: Vec<usize> = (0..hits.len()).collect();
    order.sort_by_key(|&i| std::cmp::Reverse(offset_of(&hits[i])));
    if !objects.is_empty() && hits.iter().all(|m| offset_of(m).is_some()) && order.iter().enumerate().any(|(i, &j)| i != j) {
        let line = |i: usize| (hits[i][2].unwrap(), hits[i][0].unwrap() + s(group(clean, &hits[i], 0)).chars().count() - 1);
        let mut edits: Vec<Edit> = objects.iter().flat_map(Object::uses).collect();
        for (i, &j) in order.iter().enumerate() {
            let (a, b) = line(j);
            let text = match objects.iter().find(|o| o.declaration.0 == a) {
                Some(o) => cs(&o.declared(o.sizes[0])),
                None => source[a..b].to_vec(),
            };
            let (a, b) = line(i);
            edits.push((a, b, text));
        }
        offer(FAMILY, edit(source, &edits));
    }
    for object in &objects {
        for &size in &object.sizes {
            offer(FAMILY, edit(source, &object.edits(size)));
        }
    }
    let bottom: Vec<(String, bool)> =
        hits.iter().filter(|m| offset_of(m) == Some(0)).map(|m| (s(group(clean, m, 3)), m[10].is_some())).collect();
    if !bottom.is_empty() {
        for child in stores(source, clean, (opening, end), &s(asm), &bottom) {
            offer(STORE_FAMILY, child);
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

    fn children(src: &str, asm: &str) -> Vec<String> {
        variants(&cs(src), &cs("f"), &cs(asm)).iter().map(|(_, t)| s(t)).collect()
    }

    #[test]
    fn an_array_keeps_its_element_type() {
        let asm = "f:\n push {lr}\n sub sp, #0x14\n bl fill\n";
        let src = "s32 f(void) {\n    s32 sp4[16];\n    s32 sp0;\n    s32 i;\n    fill(&sp4[0], &sp0);\n    return (&sp4[0])[i] + sp0;\n}\n";
        let res = children(src, asm);
        assert_eq!(res, vec![src.replace("sp4[16]", "sp4[4]")]);
    }

    #[test]
    fn orders_the_declarations_from_the_top_of_the_frame() {
        let asm = "f:\n push {lr}\n sub sp, #0x28\n bl fill\n";
        let src = "void f(void) {\n    s32 sp0;\n    u8 sp20[8];\n\n    fill(&sp0, sp20);\n}\n";
        let res = children(src, asm);
        assert_eq!(res.len(), 2, "{res:?}");
        assert!(res.iter().any(|t| t.contains("    u8 sp20[8];\n    u8 sp0[0x20];\n\n    fill(sp0, sp20);")), "{res:?}");
        assert!(res.iter().any(|t| t.contains("    u8 sp0[0x20];\n    u8 sp20[8];\n")), "{res:?}");
    }

    const STORED: &str = "void begin(s32 *, void *, s32);\n\nvoid f(s32 *p) {\n    u8 sp[256];\n    s32 sp20;\n\n    begin(p, sp, 0);\n    finish(sp, &sp20);\n}\n";

    #[test]
    fn a_word_stored_at_the_bottom_of_the_frame_goes_into_its_object() {
        let asm = "f:\n push {r4, lr}\n sub sp, #0x28\n adds r4, r0, #0\n bl start\n movs r6, #0\n str r6, [sp, #0x000]\n adds r0, r4, #0\n mov r1, sp\n bl begin\n add r1, sp, #0x20\n mov r0, sp\n bl finish\n";
        let res = children(STORED, asm);
        let want = STORED.replace("void *, s32)", "void *)").replace("begin(p, sp, 0)", "*(s32 *) sp = 0;\n    begin(p, sp)");
        assert!(res.contains(&want), "{res:?}");
        assert!(res.iter().any(|t| t.contains("    u8 sp20[8];\n    u8 sp[0x20];\n")), "{res:?}");
        // the same as the function's first call: a register its own parameters don't reach
        let first = asm.replace("f:\n", "\tthumb_func_start f\nf: @ 0x08000000\n").replace(" bl start\n", "");
        assert!(children(STORED, &first).contains(&want));
        let three = STORED.replace("f(s32 *p)", "f(s32 *p, s32 b, s32 c)");
        assert!(children(&three, &first).iter().all(|t| t.contains("begin(p, sp, 0)")));
        // the third argument's register is set: a real argument
        let real = children(STORED, &asm.replace("mov r1, sp\n bl begin", "mov r1, sp\n movs r2, #0\n bl begin"));
        assert!(!real.is_empty() && real.iter().all(|t| t.contains("begin(p, sp, 0)")), "{real:?}");
        // nothing is stored at sp+0
        let kept = children(STORED, &asm.replace(" str r6, [sp, #0x000]\n", ""));
        assert!(!kept.is_empty() && kept.iter().all(|t| t.contains("begin(p, sp, 0)")), "{kept:?}");
    }

    #[test]
    fn offers_the_call_length_the_room_and_a_combined_child() {
        let asm = "f:\n sub sp, #0x20\n bl g\n";
        let src = "void f(void) {\n    s32 sp0;\n    char sp10[4];\n    g(&sp0, 0xA);\n    h(sp10);\n    x = sp0;\n}\n";
        let res: Vec<String> = variants(&cs(src), &cs("f"), &cs(asm)).iter().map(|(_, t)| s(t)).collect();
        assert!(res[0].contains("s32 sp0[4];") && res[0].contains("char sp10[0x10];"), "{res:?}");
        assert!(res[0].contains("g(sp0, 0xA)") && res[0].contains("x = sp0[0];"), "{res:?}");
        // combined, combined with the declarations from the top down, and one for each object
        assert!(res.len() == 4, "{res:?}");
        // a buffer already the frame's size, and a function with no frame, get nothing
        let sized = "void f(void) {\n    u8 sp0[0x20];\n    g(sp0);\n}\n";
        assert!(variants(&cs(sized), &cs("f"), &cs(asm)).is_empty());
        assert!(variants(&cs(src), &cs("f"), &cs("f:\n bx lr\n")).is_empty());
    }
}
