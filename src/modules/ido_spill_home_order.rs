//! ido_spill_home_order: the locals declared so that each spilled one gets the home the target's code gives it, read
//! from the judge's stack rows.
//!
//! ```text
//! rows: addiu $sp, $sp, -0x38 | -0x48           u8 *base;
//!       sw $t5, 0x24($sp)     | 0x44($sp)       u8 *p;        <- 0x30, the second word
//!       sw $a1, 0x30($sp)     | 0x24($sp)       s32 rows;
//! s32 cols; s32 rows; s32 y; ...; u8 *p;   ->   s32 y;
//!                                               s32 cols;     <- 0x24, the fifth word
//! ```
//!
//! Why (N64 IDO 5.3 `-O2`, a buffer's constructor, `-mips3`, 11 -> 0, and a matrix builder of 13 `f32` locals, `-mips2`,
//! 12 -> 0; only stack rows were left on both): every declared scalar takes a home from the top of the frame down, in
//! declaration order, also when it lives in a register and its home is never touched, and the frame ends at the lowest
//! home the code uses. So the candidate's own rows say which local each home is (its place in the declarations), and
//! the target's offset says which place it belongs at; the locals that are never spilled fill the places between, and
//! which of them fills which makes no difference. A partial order leaves the score where it was, so the whole order is
//! one child. The rewrites that read `spXX` names (`ido_sp_frame_gaps`, `ido_sp_declaration_order`) can't do this: the
//! locals have no such names, or an earlier edit made them stale.
//!
//! Also read: a function pointer (one word) and a `static` (no word, it stays first); the scalars of inner blocks,
//! which are hoisted when a row is about their home (`slot = get(n)` in an `if`); an unread word or two after the last
//! local when only a home the compiler made is off; and, when the draft declares more words than the target's homes
//! leave room for, a child that writes the locals no home needs in their places (`t = p->x; .. t` -> `p->x`) and merges
//! a call's result into the local computed from it, so the rest fit.
use std::collections::{BTreeMap, HashSet};

use super::csource::find;
use super::declaration_front::declaration_block_of;
use super::ido_sp_frame_gaps::{filled_to, frame_line, frameless, is_ident, parse_local, place, plain_declarations, typedefs, Local, Pads, Types};
use super::pattern_repairs::{finditer, group, re};
use super::wave6m_util::decode_rows;
use super::{cs, RustRepairMeta};

type Text = Vec<char>;
type Row = (Text, Text, Text);
const FAMILY: &str = "ido_spill_home_order";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "rows", "header", "flags"],
    order: 162,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn number(text: &[char]) -> Option<usize> {
    let s: String = text.iter().collect();
    match s.strip_prefix("0x") {
        Some(hex) => usize::from_str_radix(hex, 16).ok(),
        None => s.parse().ok(),
    }
}

/// The frame sizes and the aligned stack offsets of the rows: `(target frame, candidate frame, [(target, candidate)])`.
fn measure(rows: &[Row]) -> Option<(usize, usize, Vec<(usize, usize)>)> {
    let frame = re(r"^\s*addiu \$sp, \$sp, -(0x[0-9a-fA-F]+|\d+)\s*$");
    let access = re(r"^\s*([a-z][a-z0-9]*) \$\w+, (0x[0-9a-fA-F]+|\d+)\(\$sp\)\s*$");
    let address = re(r"^\s*(addiu) \$\w+, \$sp, (0x[0-9a-fA-F]+|\d+)\s*$");
    let (mut frames, mut homes) = (None, vec![]);
    for (_, target, candidate) in rows {
        if let (Some(t), Some(c)) = (frame.search(target, 0), frame.search(candidate, 0)) {
            frames.get_or_insert((number(group(target, &t, 1))?, number(group(candidate, &c, 1))?));
        }
        for shape in [&access, &address] {
            if let (Some(t), Some(c)) = (shape.search(target, 0), shape.search(candidate, 0)) {
                if group(target, &t, 1) == group(candidate, &c, 1) {
                    homes.push((number(group(target, &t, 2))?, number(group(candidate, &c, 2))?));
                }
            }
        }
    }
    let (target, candidate) = frames?;
    Some((target, candidate, homes))
}

/// `f32 a, *b;` as one line per declarator.
fn single(line: &str) -> Vec<String> {
    let trimmed = line.trim();
    let Some(body) = trimmed.strip_suffix(';').filter(|b| b.contains(',') && !b.contains(['(', '{', '='])) else {
        return vec![line.to_string()];
    };
    let indent = &line[..line.len() - line.trim_start().len()];
    let mut parts = body.split(',').map(str::trim);
    let first = parts.next().unwrap_or("");
    let name = first.find('[').map_or(first, |at| &first[..at]);
    let base = name.trim_end_matches(is_ident).trim_end_matches(|c: char| c == '*' || c.is_whitespace());
    std::iter::once(first.to_string())
        .chain(parts.map(|part| format!("{base} {part}")))
        .map(|declaration| format!("{indent}{declaration};\n"))
        .collect()
}

/// A GCC profile's flags: IDO's driver has none of these.
fn gcc(flags: &[Text]) -> bool {
    flags.iter().map(|f| f.iter().collect::<String>()).any(|f| ["-mgp", "-mfp", "-mcpu=", "-mtune=", "-march=", "-mabi=", "-mgas", "-f", "-B"].iter().any(|p| f.starts_with(p)))
}

pub fn variants(source: &[char], name: &[char], rows: &[Row], header: &[char], flags: &[Text]) -> Vec<(Text, Text)> {
    // GCC lays its frame out another way: what a home says about the declarations is IDO's alone
    if gcc(flags) {
        return vec![];
    }
    let plain = plain_declarations(source, name);
    let source = plain.as_deref().unwrap_or(source);
    let mut out: Vec<Text> = vec![];
    for (hoisted, lean) in [(false, false), (true, false), (false, true), (true, true)] {
        for child in children(source, name, rows, header, hoisted, lean).into_iter().flatten() {
            if child != source && !out.contains(&child) {
                out.push(child);
            }
        }
    }
    out.into_iter().map(|text| (cs(FAMILY), text)).collect()
}

/// `TYPE name = value;` among the leading declarations, as the declaration and the assignment it stands for.
fn initialized(line: &str) -> Option<(String, String)> {
    let shape = re(r"^([ \t]*(?:(?:volatile|register|unsigned|struct)\s+)*[A-Za-z_]\w*(?:\s+|\s*\*+\s*)+)([A-Za-z_]\w*)\s*=([^=][^;{}]*);\s*$");
    let text = cs(line);
    let m = shape.search(&text, 0)?;
    let part = |k: usize| group(&text, &m, k).iter().collect::<String>();
    let (head, name) = (part(1), part(2));
    Some((format!("{head}{name};\n"), format!("    {name} ={};\n", part(3).trim_end())))
}

/// The scalars declared in inner blocks of `code` (the statements after the leading declarations), and `code` with
/// each declaration gone, its initializer left as an assignment. A name the function has twice stays.
fn block_locals(code: &str, taken_above: &[Local], types: &Types) -> (Vec<Local>, String) {
    let declaration = re(r"^(?:const\s+|volatile\s+|register\s+|unsigned\s+|struct\s+)*[A-Za-z_]\w*[\s*]+([A-Za-z_]\w*)\s*(=[^=][\s\S]*)?;$");
    let (mut found, mut out, mut from): (Vec<Local>, String, usize) = (vec![], String::with_capacity(code.len()), 0);
    let (mut start, mut depth, mut parens) = (0usize, 0i32, 0i32);
    for (at, c) in code.char_indices() {
        match c {
            '(' => parens += 1,
            ')' => parens -= 1,
            _ => {}
        }
        if parens > 0 || !matches!(c, ';' | '{' | '}') {
            continue;
        }
        let end = at + 1;
        let lead = start + (code[start..end].len() - code[start..end].trim_start().len());
        start = end;
        if c != ';' {
            depth += if c == '{' { 1 } else { -1 };
            continue;
        }
        if depth < 1 || lead >= end {
            continue;
        }
        let text = cs(&code[lead..end]);
        let Some(m) = declaration.search(&text, 0) else { continue };
        let named = group(&text, &m, 1);
        let named: String = named.iter().collect();
        let head: String = text[..m[2].unwrap()].iter().collect();
        if ["return ", "goto ", "else ", "case ", "const ", "static "].iter().any(|w| head.starts_with(w)) {
            continue;
        }
        let Some(mut local) = parse_local(&format!("{};", format!("{head}{named}").trim()), types) else { continue };
        let uses = |code: &str| code.split(|c: char| !is_ident(c)).filter(|w| *w == named).count();
        if local.elem.is_none() || uses(&code[..lead]) > 0 || taken_above.iter().chain(&found).any(|l| l.name == named) {
            continue;
        }
        out.push_str(&code[from..lead]);
        from = end;
        if let Some(value) = m[4] {
            let value: String = text[value..m[5].unwrap()].iter().collect();
            out.push_str(&format!("{named} {};", value.trim_end()));
        }
        local.indent = "    ".into();
        local.line = format!("    {head}{named};\n");
        found.push(local);
    }
    out.push_str(&code[from..]);
    (found, out)
}

/// `code` with the local `name` gone and its one value written where it is read, when that value is a field read or an
/// address (`p->m`, `*(T *) (p + 4)`, `(T *) (p + 0x2C)`) of names not assigned again, and the local is never a
/// pointer read through: IDO keeps it in a register without the local's word. Arithmetic stays in its local.
fn written_in_place(code: &str, name: &str) -> Option<String> {
    let chars = cs(code);
    let one = re(&format!(r"(?m)^[ \t]*{name}[ \t]*=([^;=][^;]*);[ \t]*\n"));
    let found = finditer(&one, &chars, 0, chars.len());
    let writes = re(&format!(r"\b{name}\b\s*(?:[-+*/%&|^]|<<|>>)?=(?:[^=]|$)|(?:\+\+|--)\s*\b{name}\b|\b{name}\b\s*(?:\+\+|--)|(?:^|[^&])&\s*{name}\b"));
    if found.len() != 1 || finditer(&writes, &chars, 0, chars.len()).len() != 1 {
        return None;
    }
    let m = &found[0];
    let value: String = group(&chars, m, 1).iter().collect::<String>().trim().to_string();
    let held = cs(&value);
    let cast = r"(?:\(\s*[A-Za-z_]\w*[\s*]*\)\s*)*";
    let base = r"[A-Za-z_]\w*(?:(?:->|\.)\w+)*(?:\s*\+\s*(?:0[xX][0-9A-Fa-f]+|\d+))?";
    let simple = re(&format!(r"^\*?\s*{cast}(?:{base}|\(\s*{base}\s*\))$"));
    simple.search(&held, 0)?;
    if re(&format!(r"\b{name}\b\s*(?:->|\[|\.)")).search(&chars, 0).is_some() {
        return None;
    }
    let before: String = chars[..m[0].unwrap()].iter().collect();
    let after: String = chars[m[1].unwrap()..].iter().collect();
    let word = re(&format!(r"\b{name}\b"));
    if word.search(&cs(&before), 0).is_some() || word.search(&cs(&after), 0).is_none() {
        return None;
    }
    let ident = re(r"\b[A-Za-z_]\w*\b");
    for read in finditer(&ident, &held, 0, held.len()) {
        let read: String = held[read[0].unwrap()..read[1].unwrap()].iter().collect();
        if re(&format!(r"(?m)^\s*{read}\s*(?:[-+*/]|<<|>>)?=[^=]")).search(&cs(&after), 0).is_some() {
            return None;
        }
    }
    let all = &chars;
    let from = m[1].unwrap();
    if finditer(&word, all, from, all.len()).iter().any(|u| super::local_inline_repairs::stored_before(all, from, u[0].unwrap(), all.len(), &held)) {
        return None;
    }
    let plain = re(r"^\w+(?:(?:->|\.)\w+)*$");
    let value = if plain.search(&held, 0).is_some() { value } else { format!("({value})") };
    let mut text = cs(&after);
    for use_ in finditer(&word, &cs(&after), 0, text.len()).into_iter().rev() {
        text.splice(use_[0].unwrap()..use_[1].unwrap(), value.chars());
    }
    Some(before + &text.into_iter().collect::<String>())
}

/// `r = f(..); .. y = r * K;` -> `y = f(..); .. y = y * K;` when `r` is read that once and `y` is first written there:
/// the result and what is computed from it are one local.
fn result_merged(code: &str, name: &str, others: &[Local]) -> Option<String> {
    let chars = cs(code);
    let word = re(&format!(r"\b{name}\b"));
    let uses = finditer(&word, &chars, 0, chars.len());
    let set = re(&format!(r"(?m)^[ \t]*({name})[ \t]*=[ \t]*[A-Za-z_]\w*[ \t]*\([^;]*\);"));
    let set = set.search(&chars, 0)?;
    if uses.len() != 2 || uses[0][0] != set[2] {
        return None;
    }
    let read = uses[1][0]?;
    let line = chars[..read].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
    let target = others.iter().find(|l| {
        let assigns = re(&format!(r"^[ \t]*{}[ \t]*=[^=]", l.name));
        assigns.search(&chars[line..read].to_vec(), 0).is_some()
            && re(&format!(r"\b{}\b", l.name)).search(&chars[..line].to_vec(), 0).is_none()
    })?;
    let mut text = chars.clone();
    text.splice(read..uses[1][1]?, target.name.chars());
    text.splice(uses[0][0]?..uses[0][1]?, target.name.chars());
    Some(text.into_iter().collect())
}

/// The children for one reading of the declarations: the leading ones, `hoist`ed with the inner blocks' scalars or
/// not; `lean` with the locals no home needs written in place of their names.
fn children(source: &[char], name: &[char], rows: &[Row], header: &[char], hoist: bool, lean: bool) -> Option<Vec<Text>> {
    let (target_top, top, homes) = measure(rows)?;
    let (start, end) = find(source, name)?;
    let body: String = source[start..end].iter().collect();
    let (lines, from, to) = declaration_block_of(&body, |line| frame_line(line) || initialized(line).is_some())?;
    let types = typedefs(&header.iter().chain(&source[..start]).collect::<String>());
    let mut locals: Vec<Local> = vec![];
    let mut statics = String::new();
    let mut sets = String::new();
    for line in lines[from..to].iter().filter(|l| !l.trim().is_empty()) {
        if frameless(line) {
            statics.push_str(line);
            continue;
        }
        let split = initialized(line);
        let line = split.as_ref().map_or(line.as_str(), |(declared, set)| {
            sets.push_str(set);
            declared
        });
        for line in single(line) {
            let mut local = parse_local(&line, &types)?;
            local.offset = None;
            locals.push(local);
        }
    }
    let mut code = sets + &lines[to..].concat();
    if hoist {
        let (inner, rest) = block_locals(&code, &locals, &types);
        if inner.is_empty() {
            return None;
        }
        locals.extend(inner);
        code = rest;
    }
    // Where the candidate's own locals are, and which of them its rows touch.
    let mut spilled: BTreeMap<usize, usize> = BTreeMap::new();
    let mut spans = vec![];
    let mut cursor = top;
    for local in &locals {
        let size = local.size()?;
        cursor = place(cursor, size, local.align()?)?;
        spans.push((cursor, cursor + size));
    }
    // A home no local is at that the target has elsewhere: one the compiler made, below the declared ones.
    let mut unnamed = false;
    for (want, have) in homes {
        let Some(k) = spans.iter().position(|&(low, high)| (low..high).contains(&have)) else {
            unnamed |= want != have && want < cursor + 0x100;
            continue;
        };
        let home = want.checked_sub(have - spans[k].0)?;
        if *spilled.entry(k).or_insert(home) != home {
            return None;
        }
    }
    let prefix: String = source[..start].iter().collect::<String>() + &lines[..from].concat() + &statics;
    let suffix: String = source[end..].iter().collect();
    let text: String = source.iter().collect();
    let taken: HashSet<String> = text.split(|c: char| !is_ident(c)).map(String::from).collect();
    let pads = Pads { taken: &taken };
    let done = |block: &str, code: &str| cs(&format!("{prefix}{block}{code}{suffix}"));
    // Already the places the target's homes are; the same offset under a frame of another size is another place.
    if target_top == top && spilled.iter().all(|(&k, &home)| spans[k].0 == home) {
        // Every declared home fits, and one of the compiler's own is a word or two off: unread words below the last.
        if hoist || lean || !unnamed {
            return None;
        }
        let declared: String = locals.iter().map(|l| l.line.as_str()).collect();
        let name = if taken.contains("pad_end") { "pad_end_" } else { "pad_end" };
        return Some(["", "[2]"].iter().map(|words| done(&format!("{declared}    s32 {name}{words};\n"), &code)).collect());
    }
    if spilled.is_empty() {
        return None;
    }
    let (mut named, mut fillers) = (vec![], vec![]);
    for (k, mut local) in locals.into_iter().enumerate() {
        local.offset = spilled.get(&k).copied();
        if local.offset.is_some() { &mut named } else { &mut fillers }.push(local);
    }
    named.sort_by(|a, b| b.offset.cmp(&a.offset));
    let mut above = target_top;
    for local in &named {
        if place(above, local.size()?, local.align()?)? < local.offset? {
            return None;
        }
        above = local.offset?;
    }
    if lean {
        let (mut kept, mut dropped): (Vec<Local>, usize) = (vec![], 0);
        for filler in fillers {
            let inlined = (filler.count.is_none() && !filler.aggregate).then(|| written_in_place(&code, &filler.name)).flatten();
            match result_merged(&code, &filler.name, &named).or(inlined) {
                Some(next) => {
                    code = next;
                    dropped += 1;
                }
                None => kept.push(filler),
            }
        }
        if dropped == 0 {
            return None;
        }
        fillers = kept;
    }
    let mut out: Vec<Text> = vec![];
    // the homes the compiler made lie under the declared ones: with a hole a 64-bit local's alignment leaves both filled
    // and open, one of the two puts them where the target has them
    for dense in [false, true] {
        let child = done(&filled_to(&named, &fillers, Some(target_top), &pads, dense)?.0, &code);
        if !out.contains(&child) {
            out.push(child);
        }
    }
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    if name != "ido_spill_home_order.variants" {
        return None;
    }
    if a.len() < 3 {
        return Some("ni".into());
    }
    let v = variants(&text(a[0]), &text(a[1]), &decode_rows(a[2]), &text(a.get(3).copied().unwrap_or("")), &a.get(4).map_or(vec![], |f| items(f).iter().map(|x| text(x)).collect::<Vec<_>>()));
    Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(t: &str, c: &str) -> Row {
        (cs("s"), cs(t), cs(c))
    }

    fn one(src: &str, rows: &[Row]) -> Option<String> {
        let out = variants(&cs(src), &cs("f"), rows, &[], &[]);
        assert!(out.len() < 2, "{}", out.len());
        out.first().map(|(_, t)| t.iter().collect())
    }

    const SOURCE: &str = "void f(s32 a) {\n    s32 cols;\n    s32 rows, y;\n    u8 *base;\n    u8 *p;\n\n    g(cols, rows, y, base, p);\n}\n";

    #[test]
    fn declares_each_spilled_local_at_the_target_home() {
        // Ours (frame 0x48): cols 0x44, rows 0x40, y 0x3C, base 0x38, p 0x34.
        let rows = [
            row("addiu $sp, $sp, -0x38", "addiu $sp, $sp, -0x48"),
            row("sw $ra, 0x1c($sp)", "sw $ra, 0x1c($sp)"),
            row("sw $a1, 0x3c($sp)", "sw $a1, 0x4c($sp)"),
            row("sw $t5, 0x28($sp)", "sw $t5, 0x44($sp)"),
            row("sw $a1, 0x30($sp)", "sw $a1, 0x34($sp)"),
            row("lw $v1, 0x30($sp)", "lw $v1, 0x34($sp)"),
        ];
        let text = one(SOURCE, &rows).unwrap();
        assert!(text.contains("{\n    s32 rows;\n    u8 *p;\n    s32 y;\n    s32 cols;\n    u8 *base;\n"), "{text}");
        // One local at two homes, or two at one: the rows are not about the declarations.
        let mut twice = rows.to_vec();
        twice.push(row("lw $v1, 0x2c($sp)", "lw $v1, 0x34($sp)"));
        assert!(one(SOURCE, &twice).is_none());
        let mut shared = rows.to_vec();
        shared[3] = row("sw $t5, 0x30($sp)", "sw $t5, 0x44($sp)");
        assert!(one(SOURCE, &shared).is_none());
    }

    #[test]
    fn a_word_goes_into_the_hole_over_an_aligned_local_too() {
        // Ours (frame 0x38): t 0x30, a 0x2C, b 0x28, k 0x26; the target has k at 0x36 and t at 0x28, so a word over t is free.
        let src = "void f(void) {\n    u64 t;\n    s32 a;\n    s32 b;\n    u16 k;\n    u8 c;\n\n    g(&t, a, b, &k, c);\n}\n";
        let rows = [
            row("addiu $sp, $sp, -0x38", "addiu $sp, $sp, -0x38"),
            row("addiu $a0, $sp, 0x28", "addiu $a0, $sp, 0x30"),
            row("addiu $a3, $sp, 0x36", "addiu $a3, $sp, 0x26"),
        ];
        let all: Vec<String> = variants(&cs(src), &cs("f"), &rows, &[], &[]).iter().map(|(_, t)| t.iter().collect()).collect();
        assert!(all[0].contains("{\n    u16 k;\n    u8 c;\n    u64 t;\n    s32 a;\n    s32 b;\n"), "{all:#?}");
        assert!(all[1].contains("{\n    u16 k;\n    u8 c;\n    s32 a;\n    u64 t;\n    s32 b;\n"), "{all:#?}");
    }

    #[test]
    fn pads_a_place_no_local_is_left_for() {
        let src = "void f(void) {\n    f32 x;\n    g(&x);\n}\n";
        let rows = [row("addiu $sp, $sp, -0x28", "addiu $sp, $sp, -0x20"), row("addiu $a0, $sp, 0x1c", "addiu $a0, $sp, 0x1c")];
        assert!(one(src, &rows).unwrap().contains("    s32 pad20[2];\n    f32 x;\n"));
    }

    #[test]
    fn a_function_pointer_and_a_static_do_not_stop_the_order() {
        // Ours (frame 0x28): a 0x24, f 0x20, b 0x1C; the target has `b` at 0x24.
        let src = "void g(void) {\n    static s32 warned;\n    s32 a;\n    void (*f)(s32);\n    s32 b;\n\n    h(a, f, b);\n}\n";
        let rows = [row("addiu $sp, $sp, -0x28", "addiu $sp, $sp, -0x28"), row("sw $t5, 0x24($sp)", "sw $t5, 0x1c($sp)")];
        let text = variants(&cs(src), &cs("g"), &rows, &[], &[])[0].1.iter().collect::<String>();
        assert!(text.contains("    static s32 warned;\n    s32 b;\n    s32 a;\n    void (*f)(s32);\n"), "{text}");
    }

    #[test]
    fn reads_declarations_that_have_comments() {
        // Ours (frame 0x28): a 0x24, b 0x20; the target has `b` at 0x24. m2c's comment used to end the declarations.
        let src = "void g(void) {\n    s32 a;                 /* compiler-managed */\n    s32 b; // second\n\n    h(a, b);\n}\n";
        let rows = [row("addiu $sp, $sp, -0x28", "addiu $sp, $sp, -0x28"), row("sw $t5, 0x24($sp)", "sw $t5, 0x20($sp)")];
        let all: Vec<String> = variants(&cs(src), &cs("g"), &rows, &[], &[]).iter().map(|(_, t)| t.iter().collect()).collect();
        assert!(all.iter().any(|t| t.contains("{\n    s32 b;\n    s32 a;\n")), "{all:#?}");
    }

    #[test]
    fn hoists_a_spilled_local_of_an_inner_block() {
        let src = "void f(s32 n) {\n    s32 a;\n\n    if (n) {\n        s32 slot = get(n);\n        use(slot, a);\n    }\n}\n";
        // Ours: a 0x24, slot 0x20; the target has `slot` at the top.
        let rows = [row("addiu $sp, $sp, -0x28", "addiu $sp, $sp, -0x28"), row("sw $v0, 0x24($sp)", "sw $v0, 0x20($sp)")];
        let all: Vec<String> = variants(&cs(src), &cs("f"), &rows, &[], &[]).iter().map(|(_, t)| t.iter().collect()).collect();
        assert!(all.iter().any(|t| t.contains("    s32 slot;\n    s32 a;\n") && t.contains("slot = get(n);")), "{all:#?}");
    }

    #[test]
    fn an_unread_word_after_the_last_local_for_a_home_the_compiler_made() {
        let src = "void f(void) {\n    s32 a;\n\n    a = 1;\n    g(a);\n}\n";
        let rows = [row("addiu $sp, $sp, -0x28", "addiu $sp, $sp, -0x28"), row("sw $s0, 0x20($sp)", "sw $s0, 0x1c($sp)")];
        let all: Vec<String> = variants(&cs(src), &cs("f"), &rows, &[], &[]).iter().map(|(_, t)| t.iter().collect()).collect();
        assert!(all.iter().any(|t| t.contains("    s32 a;\n    s32 pad_end;\n")), "{all:#?}");
    }

    #[test]
    fn writes_register_only_locals_in_place_until_the_words_fit() {
        let src = "void f(u8 *p) {\n    s32 keep;\n    f32 *m;\n    f32 r;\n    f32 y;\n\n    m = (f32 *) (p + 0x2C);\n    keep = g(m);\n    r = sine(keep);\n    y = r * 2.0f;\n    h(m, y, keep);\n}\n";
        // Frame words for `keep` and `y` only: keep 0x1C, y 0x18.
        let rows = [
            row("addiu $sp, $sp, -0x20", "addiu $sp, $sp, -0x30"),
            row("sw $v0, 0x1c($sp)", "sw $v0, 0x2c($sp)"),
            row("swc1 $f0, 0x18($sp)", "swc1 $f0, 0x20($sp)"),
        ];
        let all: Vec<String> = variants(&cs(src), &cs("f"), &rows, &[], &[]).iter().map(|(_, t)| t.iter().collect()).collect();
        assert!(
            all.iter().any(|t| t.contains("y = sine(keep);\n    y = y * 2.0f;") && t.contains("g(((f32 *) (p + 0x2C)));")),
            "{all:#?}"
        );
    }

    #[test]
    fn a_value_read_through_a_pointer_stays_in_its_local_past_a_store() {
        let code = |store: &str| format!("    cur = *p;\n    if (T[cur + 1] == -1) {{ return 0; }}\n    {store}\n    val = T[cur + 1];\n");
        assert!(written_in_place(&code("*p = cur + 1;"), "cur").is_none());
        assert!(written_in_place(&code("*o = 1;"), "cur").unwrap().contains("val = T[(*p) + 1];"));
    }

    #[test]
    fn a_gcc_profile_gets_no_child() {
        let rows = [row("addiu $sp, $sp, -0x48", "addiu $sp, $sp, -0x48"), row("sw $t5, 0x40($sp)", "sw $t5, 0x44($sp)")];
        let made = |flags: &str| variants(&cs(SOURCE), &cs("f"), &rows, &[], &flags.split_whitespace().map(cs).collect::<Vec<_>>()).len();
        assert!(made("-O2 -mips2 -G 0 -non_shared") > 0 && made("-G0 -mips3 -mgp32 -mfp32 -O2") == 0);
    }

    #[test]
    fn reads_an_initialized_declaration_and_m2c_unknown_types() {
        let src = "void f(u8 *a) {\n    M2C_UNK x;\n    s32 *p = (s32 *) a;\n    s32 y;\n\n    g(x, p, y);\n}\n";
        let rows = [row("addiu $sp, $sp, -0x28", "addiu $sp, $sp, -0x28"), row("sw $t5, 0x24($sp)", "sw $t5, 0x1c($sp)")];
        let text = variants(&cs(src), &cs("f"), &rows, &[], &[])[0].1.iter().collect::<String>();
        assert!(text.contains("    s32 y;\n    M2C_UNK x;\n    s32 *p;\n    p = (s32 *) a;\n"), "{text}");
    }

    #[test]
    fn leaves_homes_that_fit_and_unknown_types() {
        let fits = [row("addiu $sp, $sp, -0x48", "addiu $sp, $sp, -0x48"), row("sw $t5, 0x44($sp)", "sw $t5, 0x44($sp)")];
        assert!(one(SOURCE, &fits).is_none());
        let moved = [fits[0].clone(), row("sw $t5, 0x40($sp)", "sw $t5, 0x44($sp)")];
        assert!(one(SOURCE, &moved).is_some());
        assert!(one(&SOURCE.replace("u8 *base", "Unknown base"), &moved).is_none());
        assert!(one(SOURCE, &moved[1..]).is_none());
    }
}
