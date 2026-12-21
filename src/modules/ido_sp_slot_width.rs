//! Rust-only repair: `spXX` locals that overlap each other's frame homes, narrowed to the width their homes leave,
//! and declared highest offset first.
//!
//! ```text
//! void f(void) {                                void f(void) {
//!     s32 sp22[16];                                 s32 sp24;
//!     s32 sp24;                                     s16 sp22;
//!     s32 sp20;                          ->         s16 sp20;
//!
//!     g(sp22, &sp24, &sp20);                        g(&sp22, &sp24, &sp20);
//! }                                             }
//! ```
//!
//! Why (N64 IDO 7.1 `-O1 -mips2 -G 0`, a 26-instruction function that only calls four controller-pak routines with
//! the addresses of its locals): m2c names a local by the target's offset, but a local only ever passed by address
//! has no load or store to give it a type, so each one is declared as a word. `sp20`, `sp22` and `sp24` cannot all be
//! words: 0x22 is not word aligned and only two bytes lie between them. The names alone give the types back, `s16`,
//! `s16`, `s32`. The m2c draft scored 12; a search then sized the frame with `s32 sp22[16]` and stopped at 6, where
//! none of the library's 468 children helped. Each half alone stays at 12 (sorted declarations with word types, or the
//! right types in the draft's order), so the two are one child: 6 -> 0 and 12 -> 0.
//!
//! IDO lays declared locals out top-down in declaration order (`ido_sp_frame_gaps`, whose layout this reuses). That
//! family fills holes and leaves a local that is too wide for its home alone; `ido_sp_declaration_order` sorts but
//! keeps the types; `sp_offset_scalar_to_array` only grows. This one offers nothing unless some local is too wide for
//! its home, and only when, after narrowing, every home comes out at the offset its name says. A local is narrowed
//! only when every use is its address passed straight to a call: a read or a store of the value has a width in the
//! target, which m2c already used.
use super::csource::find;
use super::declaration_front::declaration_block;
use super::ido_sp_frame_gaps::{is_ident, parse_local, place, typedefs, Local};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "ido_sp_slot_width";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 159,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

/// Every place `name` stands as a whole word in `code`.
fn uses(code: &[char], name: &str) -> Vec<usize> {
    let key: Vec<char> = name.chars().collect();
    (0..code.len())
        .filter(|&i| {
            code[i..].starts_with(&key)
                && (i == 0 || !is_ident(code[i - 1]))
                && code.get(i + key.len()).map_or(true, |&c| !is_ident(c))
        })
        .collect()
}

/// Whether the expression that starts at `start` and ends before `end` is a whole argument of a call.
fn is_argument(code: &[char], start: usize, end: usize) -> bool {
    let after = code[end..].iter().find(|c| !c.is_whitespace());
    if !matches!(after, Some(',') | Some(')')) {
        return false;
    }
    // Back to the parenthesis that opens the list: what stands before it must be a callee's name.
    let mut depth = 0i32;
    let mut i = start;
    if !matches!(code[..start].iter().rev().find(|c| !c.is_whitespace()), Some(',') | Some('(')) {
        return false;
    }
    while i > 0 {
        i -= 1;
        match code[i] {
            ')' | ']' => depth += 1,
            '[' => depth -= 1,
            '(' if depth > 0 => depth -= 1,
            '(' => {
                let word: String = code[..i]
                    .iter()
                    .rev()
                    .skip_while(|c| c.is_whitespace())
                    .take_while(|&&c| is_ident(c))
                    .collect::<Vec<_>>()
                    .into_iter()
                    .rev()
                    .collect();
                return !word.is_empty()
                    && !matches!(word.as_str(), "if" | "while" | "for" | "switch" | "return" | "sizeof");
            }
            ';' | '{' | '}' => return false,
            _ => {}
        }
    }
    false
}

/// Whether every use of the local hands its address, whole, to a call (`&x` for a scalar, `x` for an array).
fn only_passed_by_address(code: &[char], local: &Local) -> bool {
    let found = uses(code, &local.name);
    !found.is_empty()
        && found.iter().all(|&at| {
            let end = at + local.name.chars().count();
            if local.count.is_some() {
                return is_argument(code, at, end);
            }
            let Some(amp) = code[..at].iter().rposition(|c| !c.is_whitespace()) else { return false };
            code[amp] == '&' && is_argument(code, amp, end)
        })
}

/// The local as wide as its home allows: `room` bytes up to the home above, at an offset aligned to `offset`.
fn narrowed(local: &Local, room: usize, offset: usize) -> Option<Local> {
    let width = [2usize, 1].into_iter().find(|w| *w <= room && offset % w == 0)?;
    // Only a word is narrowed: it is what m2c writes for a type it does not know.
    if local.elem? != 4 || local.aggregate || local.ty.contains('*') || local.ty.contains("volatile") {
        return None;
    }
    let ty = match (width, local.ty.starts_with('u')) {
        (2, false) => "s16",
        (2, true) => "u16",
        (_, false) => "s8",
        (_, true) => "u8",
    };
    Some(Local {
        line: format!("{}{ty} {};\n", local.indent, local.name),
        ty: ty.to_string(),
        count: None,
        elem: Some(width),
        elem_align: width,
        ..local.clone()
    })
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some((start, end)) = find(source, name) else { return vec![] };
    let body: String = source[start..end].iter().collect();
    let Some((lines, decl_start, decl_end)) = declaration_block(&body) else { return vec![] };
    if decl_end <= decl_start + 1 {
        return vec![];
    }
    let types = typedefs(&header.iter().chain(source[..start].iter()).collect::<String>());
    let mut locals = Vec::new();
    for line in &lines[decl_start..decl_end] {
        let Some(local) = parse_local(line, &types) else { return vec![] };
        locals.push(local);
    }
    let (mut sp, rest): (Vec<Local>, Vec<Local>) = locals.into_iter().partition(|l| l.offset.is_some());
    sp.sort_by(|a, b| b.offset.cmp(&a.offset));
    if sp.len() < 2 || sp.windows(2).any(|w| w[0].offset == w[1].offset) {
        return vec![];
    }
    let tail: String = lines[decl_end..].concat();
    let code: Vec<char> = tail.chars().collect();

    // The home of the topmost local ends somewhere the names don't say: only its alignment can prove it too wide.
    let mut cursor: Option<usize> = None;
    let mut arrays = Vec::new();
    let mut changed = false;
    for local in &mut sp {
        let offset = local.offset.unwrap();
        let (Some(size), Some(align)) = (local.size(), local.align()) else { return vec![] };
        let room = cursor.map_or(size, |c| c - offset);
        if size > room || offset % align != 0 {
            if !only_passed_by_address(&code, local) {
                return vec![];
            }
            let Some(new) = narrowed(local, room, offset) else { return vec![] };
            if local.count.is_some() {
                arrays.push(local.name.clone());
            }
            *local = new;
            changed = true;
        }
        if let Some(above) = cursor {
            // A hole left over is a missing local, `ido_sp_frame_gaps`' work once the widths are right.
            if place(above, local.size().unwrap(), local.align().unwrap()) != Some(offset) {
                return vec![];
            }
        }
        cursor = Some(offset);
    }
    if !changed {
        return vec![];
    }

    // An array became a scalar: its name alone was its address.
    let mut at: Vec<usize> = arrays.iter().flat_map(|a| uses(&code, a)).collect();
    at.sort_unstable();
    let mut new_code = String::with_capacity(tail.len() + at.len());
    for (i, c) in code.iter().enumerate() {
        if at.binary_search(&i).is_ok() {
            new_code.push('&');
        }
        new_code.push(*c);
    }
    let block: String = sp.iter().chain(&rest).map(|l| l.line.as_str()).collect();
    let prefix: String = source[..start].iter().collect();
    let suffix: String = source[end..].iter().collect();
    let head: String = lines[..decl_start].concat();
    vec![(cs(FAMILY), cs(&format!("{prefix}{head}{block}{new_code}{suffix}")))]
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "ido_sp_slot_width.variants" => {
            let v = variants(&text(a[0]), &text(a[1]), &text(a.get(2).copied().unwrap_or("")));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn children(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f"), &[])
            .into_iter()
            .map(|(f, t)| {
                assert_eq!(f.iter().collect::<String>(), FAMILY);
                t.iter().collect()
            })
            .collect()
    }

    const WANT: &str = "\
void f(void) {
    s32 sp24;
    s16 sp22;
    s16 sp20;

    g(&sp22, &sp24, &sp20);
    do { h(&sp22, sp24, &sp24); } while (0);
}
";

    #[test]
    fn a_search_grown_array_and_a_word_take_the_two_bytes_their_homes_leave() {
        let src = "\
typedef s32 M2C_UNK;
void f(void) {
    s32 sp22[16];
    s32 sp24;
    M2C_UNK sp20;

    g(sp22, &sp24, &sp20);
    do { h(sp22, sp24, &sp24); } while (0);
}
";
        assert_eq!(children(src), [format!("typedef s32 M2C_UNK;\n{WANT}")]);
    }

    #[test]
    fn the_draft_with_word_scalars_reaches_the_same_child() {
        let src = "\
typedef s32 M2C_UNK;
void f(void) {
    M2C_UNK sp22;
    s32 sp24;
    M2C_UNK sp20;

    g(&sp22, &sp24, &sp20);
    do { h(&sp22, sp24, &sp24); } while (0);
}
";
        assert_eq!(children(src), [format!("typedef s32 M2C_UNK;\n{WANT}")]);
    }

    #[test]
    fn bytes_and_unsigned_words() {
        let src = "\
void f(void) {
    s32 sp20;
    u32 sp22;
    s32 sp21;
    s32 sp24;
    g(&sp20, &sp21, &sp22, &sp24);
}
";
        let res = children(src);
        assert_eq!(res.len(), 1);
        assert!(res[0].contains("    s32 sp24;\n    u16 sp22;\n    s8 sp21;\n    s8 sp20;\n    g("), "{}", res[0]);
    }

    #[test]
    fn a_local_whose_value_is_read_or_stored_keeps_its_type() {
        for line in ["sp22 = 1;", "x = sp22;", "x = *(&sp22);", "if (k && sp22) { g(0); }", "x = g(1) + (k, &sp22)[0];"] {
            let src = format!("void f(void) {{\n    s32 sp22;\n    s32 sp24;\n    g(&sp22, &sp24);\n    {line}\n}}\n");
            assert!(children(&src).is_empty(), "{line}");
        }
    }

    #[test]
    fn homes_that_fit_or_leave_a_hole_are_other_families_work() {
        // Every width fits: only the order is wrong.
        assert!(children("void f(void) {\n    s16 sp22;\n    s32 sp24;\n    g(&sp22, &sp24);\n}\n").is_empty());
        // sp1A narrows to two bytes, but nothing says what fills 0x1C..0x24.
        assert!(children("void f(void) {\n    s32 sp1A;\n    s32 sp24;\n    g(&sp1A, &sp24);\n}\n").is_empty());
        // A pointer is never narrowed.
        assert!(children("void f(void) {\n    s32 *sp22;\n    s32 sp24;\n    g(&sp22, &sp24);\n}\n").is_empty());
    }
}
