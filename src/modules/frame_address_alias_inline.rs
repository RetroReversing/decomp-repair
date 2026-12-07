//! Rust-only repair: frame-struct pointer members that a search set once to the address of another frame local
//! (`sp3C = &sp1B;` with `#define sp3C slots.b_ptr`) written as `&sp1B` at every use, the members dropped.
//!
//! The target reloads `&sp1B` from a stack slot (`addiu $t1,$sp,0x1b; sw $t1,0x3c($sp)` before a loop, then
//! `lw $a0,0x3c($sp)` at each call), which looks like a stored pointer local, so a search gave it a struct member at
//! that offset. In the original those slots are reload's spills: loop.c moved the invariant addresses out of the inner
//! and outer loops and reload spilled them. Written as members they are memory, so loop.c moves nothing for them, and
//! its budget (`threshold` drops by 3 for every register moved, loop.c `move_movables`) is spent on other invariants
//! instead: in an SN64 GCC 2.7.2 `-O1` parser of 1,005 instructions the outer loop moved a local's address
//! (`&id`) that the target keeps in `$s5` in the inner preheader, and spilled it at a slot of its own.
//!
//! The inline alone scored worse there (910 -> 1392): with the budget spent the way the target spends it, a pointer
//! local set to a global's address at the top of the guard (`u16 *pos = &D_800B2D14;`) must also sink into the one
//! block that uses it, where the target sets it (`lui $s7; addiu $s7` after the guard). Inline and sink together:
//! 910 -> 142. So each inline is offered alone and combined with every `address_local_scope_sink` child.
//! Hypotheses from loop.c's source and that one function's `-dL` dump ("moved to" versus "not desirable"), not a
//! controlled study.

use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "frame_address_alias_inline",
    families: &["frame_address_alias_inline"],
    needs: &["source", "name"],
    order: 167,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "frame_address_alias_inline";

fn is_ident(s: &str) -> bool {
    let mut chars = s.chars();
    matches!(chars.next(), Some(c) if c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn word_char(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_'
}

/// Byte offsets of `word` in `text` as a whole word.
fn word_positions(text: &str, word: &str) -> Vec<usize> {
    let bytes = text.as_bytes();
    let mut out = vec![];
    let mut from = 0;
    while let Some(i) = text[from..].find(word) {
        let at = from + i;
        let end = at + word.len();
        let before = at == 0 || !word_char(bytes[at - 1]);
        let after = end >= bytes.len() || !word_char(bytes[end]);
        if before && after {
            out.push(at);
        }
        from = at + word.len().max(1);
    }
    out
}

/// `NAME = &EXPR;` alone on a line: (alias, target).
fn alias_line(line: &str) -> Option<(String, String)> {
    let t = line.trim();
    let body = t.strip_suffix(';')?;
    let (lhs, rhs) = body.split_once('=')?;
    let lhs = lhs.trim();
    let rhs = rhs.trim();
    if rhs.starts_with('=') || lhs.ends_with(['!', '<', '>', '+', '-', '*', '/', '&', '|', '^']) {
        return None;
    }
    let target = rhs.strip_prefix('&')?.trim();
    if !is_ident(lhs) || !target.split('.').all(is_ident) {
        return None;
    }
    Some((lhs.to_string(), target.to_string()))
}

/// `#define ALIAS base.member` -> member.
fn define_member(lines: &[&str], alias: &str) -> Option<(usize, String)> {
    lines.iter().enumerate().find_map(|(i, l)| {
        let mut parts = l.split_whitespace();
        if parts.next()? != "#define" || parts.next()? != alias {
            return None;
        }
        let value = parts.next()?;
        if parts.next().is_some() {
            return None;
        }
        let (_, member) = value.rsplit_once('.')?;
        is_ident(member).then(|| (i, member.to_string()))
    })
}

/// A struct member declaration line `T *member;` (or `T member;`) declaring exactly `member`.
fn declares(line: &str, member: &str) -> bool {
    let t = line.trim();
    let Some(body) = t.strip_suffix(';') else { return false };
    if body.contains(['(', '=', ',', '#']) {
        return false;
    }
    let Some(prefix) = body.strip_suffix(member) else { return false };
    !prefix.trim().is_empty() && prefix.ends_with([' ', '\t', '*'])
}

/// A padding member (`u32 pad38;`, `u8 pad2c[10];`, `u32 reserved[7];`).
fn padding(line: &str) -> bool {
    let t = line.trim();
    let Some(body) = t.strip_suffix(';') else { return false };
    let mut words = body.split_whitespace();
    let (Some(_ty), Some(decl), None) = (words.next(), words.next(), words.next()) else { return false };
    let name = decl.split('[').next().unwrap_or("");
    is_ident(name) && (name.starts_with("pad") || name.starts_with("reserved") || name.starts_with("unk"))
}

/// The source with every frame-address alias inlined; `trailing` also drops a padding member that follows the
/// removed members. None when nothing qualifies.
fn inline(src: &str, trailing: bool) -> Option<String> {
    let lines: Vec<&str> = src.split_inclusive('\n').collect();
    let mut drop = vec![false; lines.len()];
    let mut renames: Vec<(String, String)> = vec![];
    for (i, line) in lines.iter().enumerate() {
        let Some((alias, target)) = alias_line(line) else { continue };
        if renames.iter().any(|(a, _)| *a == alias) {
            continue;
        }
        let Some((define, member)) = define_member(&lines, &alias) else { continue };
        let target_root = target.split('.').next().unwrap_or("");
        // The address must be of a frame local: the target is itself a #define alias or a dotted member.
        if !lines.iter().any(|l| l.split_whitespace().take(3).collect::<Vec<_>>() .get(..2) == Some(&["#define", target_root][..]) && l.contains("slots.") || l.split_whitespace().nth(1) == Some(target_root) && l.trim_start().starts_with("#define") && l.contains('.')) && !target.contains('.') {
            continue;
        }
        let uses = word_positions(src, &alias);
        // Set exactly once, never address-taken, used besides the define and the set.
        let mut sets = 0;
        let mut ok = true;
        for &at in &uses {
            let rest = src[at + alias.len()..].trim_start();
            if rest.starts_with('=') && !rest.starts_with("==") {
                sets += 1;
            }
            if ["++", "--", "+=", "-=", "|=", "&="].iter().any(|op| rest.starts_with(op)) {
                ok = false;
            }
            if src[..at].trim_end().ends_with('&') && !src[..at].trim_end().ends_with("&&") {
                ok = false;
            }
        }
        if !ok || sets != 1 || uses.len() < 3 {
            continue;
        }
        // The member must be declared on a line of its own and used nowhere else.
        let Some(decl) = lines.iter().position(|l| declares(l, &member)) else { continue };
        if word_positions(src, &member).len() != 2 {
            continue;
        }
        drop[i] = true;
        drop[define] = true;
        drop[decl] = true;
        if decl > 0 && padding(lines[decl - 1]) {
            drop[decl - 1] = true;
        }
        renames.push((alias, target));
    }
    if renames.is_empty() {
        return None;
    }
    if trailing {
        let last = (0..lines.len()).filter(|&i| drop[i] && lines[i].trim_end().ends_with(';') && !lines[i].contains('=')).max()?;
        let next = last + 1;
        if next >= lines.len() || !padding(lines[next]) {
            return None;
        }
        let name = lines[next].trim().trim_end_matches(';').split_whitespace().nth(1)?.split('[').next()?.to_string();
        if word_positions(src, &name).len() != 1 {
            return None;
        }
        drop[next] = true;
    }
    let mut out = String::new();
    for (i, line) in lines.iter().enumerate() {
        if !drop[i] {
            out.push_str(line);
        }
    }
    for (alias, target) in &renames {
        let mut next = String::new();
        let mut last = 0;
        for at in word_positions(&out, alias) {
            next.push_str(&out[last..at]);
            next.push('&');
            next.push_str(target);
            last = at + alias.len();
        }
        next.push_str(&out[last..]);
        out = next;
    }
    Some(out)
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let src: String = source.iter().collect();
    if !src.contains("#define") || !src.contains("= &") {
        return vec![];
    }
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    let mut seen: Vec<Vec<char>> = vec![source.to_vec()];
    let mut push = |text: Vec<char>, out: &mut Vec<(Vec<char>, Vec<char>)>| {
        if !seen.contains(&text) {
            seen.push(text.clone());
            out.push((cs(FAMILY), text));
        }
    };
    for trailing in [false, true] {
        let Some(next) = inline(&src, trailing) else { continue };
        let next = cs(&next);
        push(next.clone(), &mut out);
        // Only together with the sink does the inline pay off (see the module's docstring).
        for (_, sunk) in super::address_local_scope_sink::variants(&next, name).unwrap_or_default() {
            push(sunk, &mut out);
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "frame_address_alias_inline.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "void f(u8 *arg0) {
    struct {
        u8 bytes[2];
        u16 room;
        u32 pad38;
        u8 *b_ptr;
        u32 reserved[7];
#define sp3C slots.b_ptr
    } slots;
#define sp1B slots.bytes[1]
    s32 i;
    u16 *pos = &D_800B2D14;

    sp3C = &sp1B;
    i = 0;
    do {
        if (D_800BD914 != 0) {
            *pos -= 1;
            copyStreamBytes(sp3C, arg0, 1);
            sp1B = readLittleEndianBytes(sp3C, 1);
        }
        i++;
    } while (i < 4);
}
";

    #[test]
    fn inlines_frame_address_alias() {
        let res = variants(&cs(SRC), &cs("f"));
        assert!(!res.is_empty());
        let first: String = res[0].1.iter().collect();
        assert!(first.contains("copyStreamBytes(&sp1B, arg0, 1);"));
        assert!(first.contains("readLittleEndianBytes(&sp1B, 1);"));
        assert!(!first.contains("sp3C"));
        assert!(!first.contains("b_ptr"));
        assert!(!first.contains("pad38"));
        assert!(first.contains("reserved[7]"));
        let all: Vec<String> = res.iter().map(|(_, t)| t.iter().collect()).collect();
        assert!(all.iter().any(|t| !t.contains("reserved") && !t.contains("sp3C")));
    }

    #[test]
    fn combines_with_the_pointer_sink() {
        let res = variants(&cs(SRC), &cs("f"));
        let all: Vec<String> = res.iter().map(|(_, t)| t.iter().collect()).collect();
        // The pointer local set at the top moves into the one block that uses it, in the same child as the inline.
        assert!(all.iter().any(|t| !t.contains("sp3C") && t.contains("if (D_800BD914 != 0) {\n            u16 *pos = &D_800B2D14;")),
                "{all:#?}");
    }

    #[test]
    fn leaves_reassigned_pointers() {
        let src = SRC.replace("            sp1B = readLittleEndianBytes(sp3C, 1);\n", "            sp3C = &sp1B + 1;\n            sp1B = readLittleEndianBytes(sp3C, 1);\n");
        assert!(variants(&cs(&src), &cs("f")).is_empty());
    }
}
