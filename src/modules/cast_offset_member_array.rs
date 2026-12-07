//! Rust-only repair: a table read through a byte offset off a global, `((T *)((u8 *)G + K))[i]`, written as the
//! member array of a global record: `extern struct { u8 pad[K]; T v[1]; } G;` and `G.v[i]`.
//!
//! KMC GCC 2.7.2 (-O2 -g, an N64 game's overlay task that follows an object with an effect, 1787 -> 565): the cast
//! form is an address computed from `&G + K`, which the loop optimizer hoisted out of the task's loop into a saved
//! register (`lui; addiu $s4` before the loop, an extra callee-saved register and a 0x18-byte larger frame). The
//! target indexes the table inside the loop every time, `lui $at, %hi(G+K); addu $at, $at, idx; lwc1 %lo(G+K)($at)`:
//! the address of a member of a global is a constant the compiler folds into each access, so nothing is hoisted.
//!
//! Every use of `G` in the source must be this form with one element type and one offset, apart from its single
//! `extern` declaration in the source (which the record replaces), so no other access changes meaning.
use super::integer_repair_support::view;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "cast_offset_member_array",
    families: &["cast_offset_member_array"],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "cast_offset_member_array";
const BYTE_TYPES: [&str; 5] = ["u8", "s8", "char", "unsigned char", "signed char"];

fn is_ident_char(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_'
}

fn is_ident(s: &str) -> bool {
    !s.is_empty() && !s.as_bytes()[0].is_ascii_digit() && s.bytes().all(is_ident_char)
}

/// The index of the bracket closing the `(` or `[` at `open`.
fn close(t: &[u8], open: usize) -> Option<usize> {
    let mut depth = 0i64;
    for (i, &c) in t.iter().enumerate().skip(open) {
        match c {
            b'(' | b'[' => depth += 1,
            b')' | b']' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
    }
    None
}

/// The index of the `(` that the `)` at `end` closes.
fn open_of(t: &[u8], end: usize) -> Option<usize> {
    let mut depth = 0i64;
    for i in (0..=end).rev() {
        match t[i] {
            b')' | b']' => depth += 1,
            b'(' | b'[' => {
                depth -= 1;
                if depth == 0 {
                    return (t[i] == b'(').then_some(i);
                }
            }
            _ => {}
        }
    }
    None
}

/// Without surrounding whitespace and the brackets around the whole of it.
fn strip(s: &str) -> &str {
    let mut s = s.trim();
    while s.starts_with('(') && close(s.as_bytes(), 0) == Some(s.len() - 1) {
        s = s[1..s.len() - 1].trim();
    }
    s
}

/// Split at a top-level `+`.
fn split_plus(s: &str) -> Vec<&str> {
    let (mut out, mut depth, mut start) = (vec![], 0i64, 0);
    for (i, c) in s.bytes().enumerate() {
        match c {
            b'(' | b'[' => depth += 1,
            b')' | b']' => depth -= 1,
            b'+' if depth == 0 => {
                out.push(s[start..i].trim());
                start = i + 1;
            }
            _ => {}
        }
    }
    out.push(s[start..].trim());
    out
}

fn number(s: &str) -> Option<i64> {
    let s = s.trim().trim_end_matches(['u', 'U', 'l', 'L']);
    if let Some(h) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        i64::from_str_radix(h, 16).ok()
    } else if !s.is_empty() && s.bytes().all(|c| c.is_ascii_digit()) && (s == "0" || !s.starts_with('0')) {
        s.parse().ok()
    } else {
        None
    }
}

/// `(T *) rest` -> (T, rest), for a one-level pointer cast to a plain type name at the start.
fn cast(s: &str) -> Option<(String, &str)> {
    let s = s.trim();
    if !s.starts_with('(') {
        return None;
    }
    let end = close(s.as_bytes(), 0)?;
    let kind = s[1..end].trim().strip_suffix('*')?.trim();
    let words: Vec<&str> = kind.split_whitespace().collect();
    if words.is_empty() || !words.iter().all(|w| is_ident(w)) {
        return None;
    }
    Some((words.join(" "), &s[end + 1..]))
}

struct Use {
    start: usize,
    end: usize,
    global: String,
    kind: String,
    offset: i64,
    index: String,
}

/// `((T *)((u8 *)G + K))[IDX]` whose subscript opens at `bracket`.
fn table_use(t: &str, bracket: usize) -> Option<Use> {
    let b = t.as_bytes();
    let mut j = bracket;
    while j > 0 && b[j - 1].is_ascii_whitespace() {
        j -= 1;
    }
    if j == 0 || b[j - 1] != b')' {
        return None;
    }
    let open = open_of(b, j - 1)?;
    let (kind, rest) = cast(strip(&t[open + 1..j - 1]))?;
    if BYTE_TYPES.contains(&kind.as_str()) {
        return None;
    }
    let terms = split_plus(strip(rest));
    let [head, k] = terms.as_slice() else { return None };
    let offset = number(strip(k))?;
    if offset <= 0 {
        return None;
    }
    let (byte, base) = cast(strip(head))?;
    let global = strip(base);
    if !BYTE_TYPES.contains(&byte.as_str()) || !is_ident(global) {
        return None;
    }
    let end = close(b, bracket)?;
    let index = t[bracket + 1..end].trim();
    if index.is_empty() {
        return None;
    }
    Some(Use { start: open, end: end + 1, global: global.to_string(), kind, offset, index: index.to_string() })
}

/// Every occurrence of the identifier `word` in `t`.
fn words(t: &str, word: &str) -> Vec<usize> {
    let b = t.as_bytes();
    let mut out = vec![];
    let mut at = 0;
    while let Some(p) = t[at..].find(word) {
        let i = at + p;
        let before = i == 0 || !is_ident_char(b[i - 1]);
        let after = i + word.len() >= b.len() || !is_ident_char(b[i + word.len()]);
        if before && after {
            out.push(i);
        }
        at = i + word.len();
    }
    out
}

/// The line `extern TYPE G;` / `extern TYPE G[...];` declaring `global`, as (start, end) of the line's text.
fn declaration(t: &str, global: &str, at: usize) -> Option<(usize, usize)> {
    let start = t[..at].rfind('\n').map_or(0, |p| p + 1);
    let end = t[at..].find('\n').map_or(t.len(), |p| at + p);
    let line = t[start..end].trim();
    let rest = line.strip_prefix("extern ")?.strip_suffix(';')?.trim();
    let rest = match rest.find('[') {
        Some(p) if rest.ends_with(']') => rest[..p].trim_end(),
        Some(_) => return None,
        None => rest,
    };
    let kind = rest.strip_suffix(global)?.trim();
    if kind.is_empty() || kind.contains([',', '(', '=', '{']) {
        return None;
    }
    Some((start, end))
}

fn rewrite(t: &str, uses: &[&Use]) -> Option<String> {
    let global = &uses[0].global;
    let (kind, offset) = (&uses[0].kind, uses[0].offset);
    if uses.iter().any(|u| u.kind != *kind || u.offset != offset) {
        return None;
    }
    let mut decl = None;
    for at in words(t, global) {
        if uses.iter().any(|u| u.start <= at && at < u.end) {
            continue;
        }
        let d = declaration(t, global, at)?;
        if decl.is_some_and(|x| x != d) {
            return None;
        }
        decl = Some(d);
    }
    let (ds, de) = decl?;
    let mut edits: Vec<(usize, usize, String)> = uses.iter().map(|u| (u.start, u.end, format!("{global}.v[{}]", u.index))).collect();
    edits.push((ds, de, format!("extern struct {{ u8 pad[0x{offset:X}]; {kind} v[1]; }} {global};")));
    edits.sort_by_key(|e| std::cmp::Reverse(e.0));
    let mut out = t.to_string();
    for (s, e, r) in edits {
        out.replace_range(s..e, &r);
    }
    Some(out)
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    if !source.iter().all(|c| c.is_ascii()) || view(source, name).is_none() {
        return vec![];
    }
    let t: String = source.iter().collect();
    let mut uses: Vec<Use> = vec![];
    for (i, _) in t.match_indices('[') {
        if let Some(u) = table_use(&t, i) {
            // A use nested inside another one's index is left for a later pass.
            if !uses.iter().any(|v| v.start < u.end && u.start < v.end) {
                uses.push(u);
            }
        }
    }
    let mut globals: Vec<&str> = vec![];
    for u in &uses {
        if !globals.contains(&u.global.as_str()) {
            globals.push(&u.global);
        }
    }
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    for global in globals {
        let mine: Vec<&Use> = uses.iter().filter(|u| u.global == global).collect();
        if let Some(child) = rewrite(&t, &mine) {
            let child = cs(&child);
            if child != source && !out.iter().any(|(_, c)| *c == child) {
                out.push((cs(FAMILY), child));
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "cast_offset_member_array.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SEED: &str = "typedef struct Vec3x { f32 x, y, z; } Vec3x;
typedef struct Obj { s32 a; void *model; s32 pad[0x18]; f32 x, y, z; } Obj;
s32 step(Obj *);
extern Vec3x func_80123014[];
void f(Obj *o, s32 *idx, void *fx) {
    while (!step(o)) {
        if (fx) {
            *(f32 *)((u8 *)fx + 0xA4) = o->x + ((Vec3x *)((u8 *)func_80123014 + 0x6C))[*idx].x;
            *(f32 *)((u8 *)fx + 0xA8) = o->y + ((Vec3x *)((u8 *)func_80123014 + 0x6C))[*idx].y;
        }
    }
}
";

    fn children(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn cast_offset_table_becomes_member_array() {
        let out = children(SEED);
        assert_eq!(out.len(), 1, "{out:?}");
        let c = &out[0];
        assert!(c.contains("extern struct { u8 pad[0x6C]; Vec3x v[1]; } func_80123014;\n"), "{c}");
        assert!(c.contains("= o->x + func_80123014.v[*idx].x;"), "{c}");
        assert!(c.contains("= o->y + func_80123014.v[*idx].y;"), "{c}");
        assert!(!c.contains("(u8 *)func_80123014"), "{c}");
    }

    #[test]
    fn other_uses_offsets_or_no_declaration_give_up() {
        let bare = SEED.replace("    while", "    g = func_80123014;\n    while");
        assert!(children(&bare).is_empty());
        let two = SEED.replace("func_80123014 + 0x6C))[*idx].y", "func_80123014 + 0x70))[*idx].y");
        assert!(children(&two).is_empty());
        let undeclared = SEED.replace("extern Vec3x func_80123014[];\n", "");
        assert!(children(&undeclared).is_empty());
        let byte = "extern u8 G[];\nvoid f(s32 i) {\n    x = ((u8 *)((u8 *)G + 4))[i];\n}\n";
        assert!(children(byte).is_empty());
    }
}
