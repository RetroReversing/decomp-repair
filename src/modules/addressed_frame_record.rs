//! m2c frame scalars that one call receives by address (`f(&sp5C, ...)` with `sp60`, `sp64`, ... `sp78` set beside it)
//! written as the one record local they were, members at their m2c offsets:
//!
//! ```c
//! char pad[8];                          typedef struct { s32 unk0; s32 unk4; s32 unk8; s32 unkC; s32 unk10;
//! s32 sp74;                                              S *unk14; s32 unk18; s8 unk1C; s32 unk20; } Sp5CRecord;
//! S *sp70;                              ...
//! s32 sp6C;                             Sp5CRecord sp5C;
//! s8 sp78;                              s32 sp58;
//! ...                          ->       ...
//! sp5C = 0;                             sp5C.unk0 = 0;
//! sp78 = 1;                             sp5C.unk1C = 1;
//! f(&sp5C, 0xC, &sp50);                 f(&sp5C.unk0, 0xC, &sp50);
//! ```
//!
//! IDO 5.3 `-O1` gives each scalar local its own frame home in declaration order, a byte one byte, so m2c's scalars
//! cannot put the byte member at `0x78` (it went to `0x6B`) however they are ordered; the record keeps every member
//! at its offset. The record also had a trailing word the function never touches: the target's frame was `0x80`, and
//! the record without it (0x20 bytes) left the frame at `0x78` and every slot 4 low (16 rows). A search's unused
//! `char pad[N]` that sized the frame for the scalars has to go with them: kept, it pushes the record up (2).
//! Measured on a 236-instruction N64 game initialiser (IDO 5.3 `-O1 -mips1 -G 0`): 1 (the byte's slot) -> 0 with
//! the record, its tail word and the pad dropped; the struct for the second block (`&sp50`) was not needed.
//!
//! Children, per address-taken `spXX` scalar local: the members are the declared scalar `spYY` locals from `XX` up to
//! the next address-taken `spZZ` or the next `spZZ` declared as an array or a record (it keeps its own place), at offsets their types align (gaps become `s32`/`s8 [n]` members); at least two.
//! The record is declared where its first member's declaration was; every `spYY` use becomes `spXX.unk<YY-XX>` and
//! `&spXX` becomes `&spXX.unk0` (same type and value). Each record is offered with and without one trailing `s32`
//! word, and, when the function declares an unused `char`/`u8`/`s8` array (a frame pad), with and without it.
//!
//! One more child takes a whole run of such locals as one record (`frame_run`): locals that are only stored to and never
//! passed, beside others passed by address. GCC keeps no store to a scalar nothing reads, so a target that has them all
//! stored them in an object that some call reaches, and the passed neighbours are its vector members:
//!
//! ```c
//! s8 sp18; s8 sp19; s16 sp1A;           typedef struct { s8 unk0; s8 unk1; s16 unk2; f32 unk4[3]; s32 unk10[3];
//! f32 sp1C; s32 sp28;                                     f32 unk1C; } Sp18Record;
//! f32 sp34;                      ->     Sp18Record sp18;
//! sp18 = kind; sp34 = 1.0f;             sp18.unk0 = kind; sp18.unk1C = 1.0f;
//! copy(&sp1C, p);                       copy(sp18.unk4, p);
//! ```
//!
//! A passed member with room to the next one is an array of its type that fills it. Measured on a 90-instruction N64
//! emitter set-up (KMC GCC 2.7.2 `-O2 -g -mfp32`), fifteen locals: 7496 -> 3247.

use super::integer_repair_support::{edit, view};
use super::pattern_repairs::Edit;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "addressed_frame_record",
    families: &["addressed_frame_record"],
    needs: &["source", "name"],
    order: 184,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const LIMIT: usize = 12;

#[derive(Clone, Debug)]
struct Local {
    /// The declaration line's span in the source, newline included.
    start: usize,
    end: usize,
    indent: String,
    base: String,
    stars: usize,
    name: String,
    offset: u64,
    size: u64,
}

#[derive(Clone, Debug)]
struct Pad {
    start: usize,
    end: usize,
}

fn word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn base_size(base: &str) -> Option<u64> {
    match base {
        "u8" | "s8" | "char" | "unsigned char" | "signed char" => Some(1),
        "u16" | "s16" | "short" | "unsigned short" => Some(2),
        "u32" | "s32" | "f32" | "int" | "unsigned int" | "unsigned" | "long" | "unsigned long" => Some(4),
        _ => None,
    }
}

fn is_ident(t: &str) -> bool {
    !t.is_empty() && t.chars().all(word) && !t.chars().next().unwrap().is_ascii_digit()
}

/// `T name;` / `T *name;` (one declarator, no initializer), as (base, stars, name).
fn scalar_decl(line: &str) -> Option<(String, usize, String)> {
    let t = line.trim().strip_suffix(';')?.trim_end();
    if t.contains(['=', ',', '[', '(', '{', '}']) {
        return None;
    }
    let cut = t.rfind(|c: char| c == ' ' || c == '\t' || c == '*')?;
    let name = t[cut + 1..].trim();
    let mut lead = t[..=cut].trim_end().to_string();
    let mut stars = 0;
    while lead.ends_with('*') {
        stars += 1;
        lead.pop();
        lead = lead.trim_end().to_string();
    }
    let base = lead.split_whitespace().collect::<Vec<_>>().join(" ");
    if !is_ident(name) || base.is_empty() || base.starts_with("return") || base.starts_with("goto") {
        return None;
    }
    if !base.split(' ').all(is_ident) {
        return None;
    }
    Some((base, stars, name.to_string()))
}

/// `char name[N];` (also `u8`/`s8`), as the name.
fn pad_decl(line: &str) -> Option<String> {
    let t = line.trim().strip_suffix(';')?.trim_end();
    let (lead, rest) = t.split_once('[')?;
    let rest = rest.strip_suffix(']')?;
    if rest.trim().is_empty() || !rest.trim().chars().all(|c| c.is_ascii_alphanumeric()) {
        return None;
    }
    let mut parts = lead.split_whitespace();
    let ty = parts.next()?;
    let name = parts.next()?;
    if parts.next().is_some() || !matches!(ty, "char" | "u8" | "s8") || !is_ident(name) {
        return None;
    }
    Some(name.to_string())
}

/// Occurrences of `ident` as a whole word in `text[from..to]`, as start positions.
fn occurrences(text: &[char], from: usize, to: usize, ident: &str) -> Vec<usize> {
    let needle: Vec<char> = ident.chars().collect();
    let n = needle.len();
    let mut out = Vec::new();
    if n == 0 || to < from + n {
        return out;
    }
    let mut i = from;
    while i + n <= to {
        if text[i..i + n] == needle[..] && (i == 0 || !word(text[i - 1])) && (i + n >= text.len() || !word(text[i + n])) {
            // Skip a member name (`x.spYY`, `p->spYY`).
            let mut p = i;
            while p > from && text[p - 1] == ' ' {
                p -= 1;
            }
            let member = p > 0 && (text[p - 1] == '.' || (p >= 2 && text[p - 2] == '-' && text[p - 1] == '>'));
            if !member {
                out.push(i);
            }
            i += n;
        } else {
            i += 1;
        }
    }
    out
}

fn address_taken_at(text: &[char], from: usize, at: usize) -> bool {
    let mut p = at;
    while p > from && (text[p - 1] == ' ' || text[p - 1] == '\t') {
        p -= 1;
    }
    if !(p > from && text[p - 1] == '&' && !(p >= from + 2 && text[p - 2] == '&')) {
        return false;
    }
    // `&sp40[i]` and `&sp40->m` are addresses reached through the pointer `sp40`, not the local's own.
    let mut after = at;
    while after < text.len() && word(text[after]) {
        after += 1;
    }
    while after < text.len() && text[after].is_whitespace() {
        after += 1;
    }
    !(text.get(after) == Some(&'[') || (text.get(after) == Some(&'-') && text.get(after + 1) == Some(&'>')))
}

/// The start of the function definition's first line (its return type's line when that stands alone above the name).
fn definition_line(source: &[char], opening: usize, name: &[char]) -> usize {
    let n = name.len();
    let mut at = None;
    let mut i = opening.saturating_sub(n);
    loop {
        if i + n <= opening && source[i..i + n] == *name && (i == 0 || !word(source[i - 1])) {
            let rest = &source[i + n..opening];
            if rest.iter().find(|c| !c.is_whitespace()) == Some(&'(') {
                at = Some(i);
                break;
            }
        }
        if i == 0 {
            break;
        }
        i -= 1;
    }
    let Some(i) = at else { return 0 };
    let mut p = i;
    while p > 0 && source[p - 1] != '\n' {
        p -= 1;
    }
    if p > 0 {
        let mut q = p - 1;
        while q > 0 && source[q - 1] != '\n' {
            q -= 1;
        }
        let prev: String = source[q..p - 1].iter().collect();
        let t = prev.trim();
        if !t.is_empty() && !t.ends_with([';', '}', '/', '{']) && !t.starts_with('#') && !t.contains('(') {
            p = q;
        }
    }
    p
}

fn field(offset: u64) -> String {
    format!("unk{offset:X}")
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let body_from = part.opening + 1;
    let body_to = part.end.saturating_sub(1);
    let clean = &part.clean;

    // The declarations at the top of the body, one per line.
    let mut locals: Vec<Local> = Vec::new();
    let mut pads: Vec<(Pad, String)> = Vec::new();
    let mut i = body_from;
    while i < body_to && clean[i] != '\n' {
        i += 1;
    }
    // m2c names that are declared as something else (`f32 sp28[3];`): they keep their place, so a record ends before them.
    let mut walls: Vec<u64> = Vec::new();
    let mut line_start = i + 1;
    while line_start < body_to {
        let mut e = line_start;
        while e < body_to && clean[e] != '\n' {
            e += 1;
        }
        let line: String = clean[line_start..e].iter().collect();
        let end = (e + 1).min(body_to);
        if line.trim().is_empty() {
            line_start = e + 1;
            continue;
        }
        let indent: String = line.chars().take_while(|c| *c == ' ' || *c == '\t').collect();
        if let Some((base, stars, local)) = scalar_decl(&line) {
            let size = if stars > 0 { Some(4) } else { base_size(&base) };
            let offset = local.strip_prefix("sp").and_then(|h| u64::from_str_radix(h, 16).ok());
            if let (Some(size), Some(offset)) = (size, offset) {
                locals.push(Local { start: line_start, end, indent, base, stars, name: local, offset, size });
            }
        } else if let Some(pad) = pad_decl(&line) {
            pads.push((Pad { start: line_start, end }, pad));
        } else if scalar_decl(&line).is_none() && !line.trim_start().starts_with("register ") {
            // Past the declarations (a statement, or a declaration this family does not read).
            let t = line.trim();
            let looks_decl = t.ends_with(';') && !t.contains(['=', '(']) && t.split_whitespace().count() >= 2;
            if !looks_decl {
                break;
            }
            let declared = t.split('[').next().unwrap_or(t).trim_end_matches(';').trim_end();
            let name = declared.rsplit([' ', '\t', '*']).next().unwrap_or("");
            walls.extend(name.strip_prefix("sp").and_then(|h| u64::from_str_radix(h, 16).ok()));
        }
        line_start = e + 1;
    }
    if locals.len() < 2 {
        return vec![];
    }
    let decl_spans: Vec<(usize, usize)> = locals.iter().map(|l| (l.start, l.end)).collect();
    let in_decl = |p: usize| decl_spans.iter().any(|&(a, b)| p >= a && p < b);

    // Address-taken scalars.
    let mut bases: Vec<u64> = Vec::new();
    for l in &locals {
        let uses = occurrences(clean, body_from, body_to, &l.name);
        if uses.iter().any(|&u| !in_decl(u) && address_taken_at(clean, body_from, u)) {
            bases.push(l.offset);
        }
    }
    bases.sort_unstable();
    bases.dedup();

    // Unused frame pads.
    let unused_pads: Vec<Pad> = pads
        .iter()
        .filter(|(p, n)| occurrences(clean, body_from, body_to, n).iter().all(|&u| u >= p.start && u < p.end))
        .map(|(p, _)| p.clone())
        .collect();

    let mut out: Vec<(Vec<char>, Vec<char>)> = Vec::new();
    for (k, &base) in bases.iter().enumerate() {
        let wall = walls.iter().copied().filter(|&w| w > base).min().unwrap_or(u64::MAX);
        let limit = bases.get(k + 1).copied().unwrap_or(u64::MAX).min(wall);
        let mut members: Vec<&Local> = locals.iter().filter(|l| l.offset >= base && l.offset < limit).collect();
        members.sort_by_key(|l| l.offset);
        if members.len() < 2 || members.windows(2).any(|w| w[0].offset == w[1].offset) {
            continue;
        }
        let head = members[0];
        let record_ty = format!("Sp{:X}Record", base);
        if !occurrences(source, 0, source.len(), &record_ty).is_empty() {
            continue;
        }
        // Lay the members out; decline when C would not put one at its offset.
        let mut fields = String::new();
        let mut at = 0u64;
        let mut ok = true;
        for m in &members {
            let off = m.offset - base;
            if off % m.size != 0 || off < at {
                ok = false;
                break;
            }
            let mut gap = off - at;
            while gap > 0 {
                if at % 4 == 0 && gap >= 4 {
                    fields.push_str(&format!("s32 {}; ", field(at)));
                    at += 4;
                    gap -= 4;
                } else {
                    let n = if at % 4 == 0 { gap } else { (4 - at % 4).min(gap) };
                    fields.push_str(&format!("s8 {}[{}]; ", field(at), n));
                    at += n;
                    gap -= n;
                }
            }
            fields.push_str(&format!("{} {}{}; ", m.base, "*".repeat(m.stars), field(off)));
            at = off + m.size;
        }
        if !ok {
            continue;
        }
        // Rewrite the uses.
        let mut uses: Vec<Edit> = Vec::new();
        for m in &members {
            let off = m.offset - base;
            for u in occurrences(clean, body_from, body_to, &m.name) {
                if in_decl(u) {
                    continue;
                }
                let n = m.name.chars().count();
                if off == 0 && address_taken_at(clean, body_from, u) {
                    uses.push((u, u + n, cs(&format!("{}.{}", head.name, field(0)))));
                } else {
                    if address_taken_at(clean, body_from, u) {
                        ok = false;
                    }
                    uses.push((u, u + n, cs(&format!("{}.{}", head.name, field(off)))));
                }
            }
        }
        if !ok {
            continue;
        }
        let first_decl = members.iter().map(|m| m.start).min().unwrap();
        let typedef_at = definition_line(source, part.opening, name);
        for tail in [false, true] {
            let mut fields = fields.clone();
            if tail {
                let end = at.div_ceil(4) * 4;
                fields.push_str(&format!("s32 {}; ", field(end)));
            }
            let pad_choices: Vec<bool> = if unused_pads.is_empty() { vec![false] } else { vec![false, true] };
            for drop_pads in pad_choices {
                let mut edits = uses.clone();
                edits.push((typedef_at, typedef_at, cs(&format!("typedef struct {{ {fields}}} {record_ty};\n"))));
                for m in &members {
                    let text = if m.start == first_decl {
                        format!("{}{} {};\n", m.indent, record_ty, head.name)
                    } else {
                        String::new()
                    };
                    edits.push((m.start, m.end, cs(&text)));
                }
                if drop_pads {
                    for p in &unused_pads {
                        edits.push((p.start, p.end, vec![]));
                    }
                }
                let candidate = edit(source, &edits);
                if candidate != source {
                    let child = (cs("addressed_frame_record"), candidate);
                    if !out.contains(&child) {
                        out.push(child);
                    }
                    if out.len() >= LIMIT {
                        return out;
                    }
                }
            }
        }
    }
    if out.len() < LIMIT {
        let found = Found { source, clean, body: (body_from, body_to), locals: &locals, walls: &walls, pads: &unused_pads, line: definition_line(source, part.opening, name) };
        out.extend(frame_run(&found).into_iter().map(|c| (cs("addressed_frame_record"), c)).filter(|c| !out.contains(c)).collect::<Vec<_>>());
    }
    out
}

/// What `variants` read of a function's frame.
struct Found<'a> {
    source: &'a [char],
    clean: &'a [char],
    body: (usize, usize),
    locals: &'a [Local],
    walls: &'a [u64],
    pads: &'a [Pad],
    line: usize,
}

/// How the body uses a frame local.
#[derive(Clone, Copy, PartialEq)]
enum Use {
    /// Its address is passed, and nothing else is done with it.
    Passed,
    /// Every mention is a statement `spXX = value;`.
    Stored,
    Other,
}

/// The largest member array a gap is read as: past it the room is another object's.
const ROOM: u64 = 0x40;

/// The run of frame locals from the first only-stored or passed one to the last, as one record (see the header).
fn frame_run(f: &Found) -> Vec<Vec<char>> {
    let (from, to) = f.body;
    let uses = |l: &Local| -> Vec<usize> {
        let declared = |p: usize| f.locals.iter().any(|d| p >= d.start && p < d.end);
        occurrences(f.clean, from, to, &l.name).into_iter().filter(|&u| !declared(u)).collect()
    };
    let how = |l: &Local| -> Use {
        let at = uses(l);
        if at.is_empty() {
            return Use::Other;
        }
        let n = l.name.len();
        if at.iter().all(|&u| address_taken_at(f.clean, from, u) && next(f.clean, u + n) != Some('.')) {
            return Use::Passed;
        }
        let stored = |&u: &usize| {
            let before = f.clean[from..u].iter().rev().find(|c| !c.is_whitespace());
            let eq = (u + n..to).find(|&i| !f.clean[i].is_whitespace());
            matches!(before, None | Some(';' | '{' | '}')) && eq.is_some_and(|i| f.clean[i] == '=' && f.clean.get(i + 1) != Some(&'='))
        };
        if at.iter().all(stored) { Use::Stored } else { Use::Other }
    };
    let mut sorted: Vec<(&Local, Use)> = f.locals.iter().map(|l| (l, how(l))).collect();
    sorted.sort_by_key(|(l, _)| l.offset);
    // Runs of locals that touch: a passed one reaches the next local, another ends where its type does (and its alignment).
    let mut runs: Vec<Vec<(&Local, Use, u64)>> = vec![vec![]];
    for (k, &(l, u)) in sorted.iter().enumerate() {
        if u == Use::Other {
            runs.push(vec![]);
            continue;
        }
        let after = sorted.get(k + 1).map(|(n, _)| n.offset);
        let wall = f.walls.iter().copied().filter(|&w| w > l.offset).min();
        let room = after.into_iter().chain(wall).min().map_or(l.size, |n| n - l.offset);
        let joined = after.is_some() && wall.is_none_or(|w| Some(w) > after);
        let count = if u == Use::Passed && joined && room % l.size == 0 && room <= ROOM { (room / l.size).max(1) } else { 1 };
        let ends = l.offset + count * l.size;
        runs.last_mut().unwrap().push((l, u, count));
        let touches = joined && sorted.get(k + 1).is_some_and(|(n, _)| n.offset >= ends && n.offset == ends.div_ceil(n.size) * n.size);
        if !touches {
            runs.push(vec![]);
        }
    }
    let mut out = vec![];
    for run in runs {
        let passed = run.iter().filter(|m| m.1 == Use::Passed).count();
        // One store in front of a passed local is what tells the record from two objects side by side.
        if passed == 0 || run.len() - passed < 2 || run[0].1 != Use::Stored {
            continue;
        }
        let base = run[0].0.offset;
        // The compiler lays the record out as the frame has it only when its first member is as aligned as any other.
        let (head, ty) = (&run[0].0.name, format!("Sp{base:X}Record"));
        if run.iter().any(|(l, ..)| (l.offset - base) % l.size != 0) || !occurrences(f.source, 0, f.source.len(), &ty).is_empty() {
            continue;
        }
        let mut fields = String::new();
        let mut edits: Vec<Edit> = vec![];
        let first = run.iter().map(|(l, ..)| l.start).min().unwrap();
        for &(l, u, count) in &run {
            let member = field(l.offset - base);
            let extent = if count > 1 { format!("[{count}]") } else { String::new() };
            fields.push_str(&format!("{} {}{member}{extent}; ", l.base, "*".repeat(l.stars)));
            for at in uses(l) {
                // `&sp1C` of a vector member is the member's name; the `&` goes with it.
                let amp = (from..at).rev().find(|&i| f.clean[i] == '&').filter(|_| u == Use::Passed && count > 1);
                edits.push((amp.unwrap_or(at), at + l.name.len(), cs(&format!("{head}.{member}"))));
            }
            let declared = if l.start == first { format!("{}{ty} {head};\n", l.indent) } else { String::new() };
            edits.push((l.start, l.end, cs(&declared)));
        }
        edits.push((f.line, f.line, cs(&format!("typedef struct {{ {fields}}} {ty};\n"))));
        out.push(edit(f.source, &edits));
        if !f.pads.is_empty() {
            edits.extend(f.pads.iter().map(|p| (p.start, p.end, vec![])));
            out.push(edit(f.source, &edits));
        }
    }
    out
}

/// The first character from `at` on that is not blank.
fn next(text: &[char], at: usize) -> Option<char> {
    text[at.min(text.len())..].iter().copied().find(|c| !c.is_whitespace())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "addressed_frame_record.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EMITTER: &str = "\
void copy(f32 *, f32 *);
void set(s32 *, s32);
void f(s8 kind, f32 *p) {
    s8 sp18;
    s8 sp19;
    s16 sp1A;
    f32 sp1C;
    s32 sp28;
    f32 sp34;
    s32 sp38;
    f32 sp48;

    sp19 = 6;
    sp18 = kind;
    sp1A = 9;
    copy(&sp1C, p);
    set(&sp28, 1);
    sp38 = 0xFA;
    sp34 = 1.0f;
    sp48 = 2.0f;
}
";

    /// The children that take the locals from `sp18` on as one record.
    fn whole(source: &str) -> Vec<String> {
        let texts = variants(&cs(source), &cs("f")).into_iter().map(|(_, t)| t.into_iter().collect::<String>());
        texts.filter(|t| t.contains("} Sp18Record;")).collect()
    }

    #[test]
    fn stored_and_passed_locals_side_by_side_are_one_record() {
        let made = whole(EMITTER);
        assert_eq!(made.len(), 1);
        let text = &made[0];
        // `sp48` lies apart: another object's
        assert!(text.contains("typedef struct { s8 unk0; s8 unk1; s16 unk2; f32 unk4[3]; s32 unk10[3]; f32 unk1C; s32 unk20; } Sp18Record;\nvoid f("), "{text}");
        assert!(text.contains("{\n    Sp18Record sp18;\n    f32 sp48;\n"), "{text}");
        assert!(text.contains("sp18.unk1 = 6;\n    sp18.unk0 = kind;") && text.contains("copy(sp18.unk4, p);\n    set(sp18.unk10, 1);\n    sp18.unk20 = 0xFA;"), "{text}");
    }

    #[test]
    fn a_local_that_is_read_ends_the_run() {
        // read again: a scalar with a home of its own, so what is left has no store in front of a passed local
        let read = EMITTER.replace("sp48 = 2.0f;", "sp48 = sp1A + sp18 + sp19;");
        assert!(whole(&read).is_empty());
        // nothing passed: GCC would have dropped these stores
        let alone = EMITTER.replace("copy(&sp1C, p);", "").replace("set(&sp28, 1);", "");
        assert!(whole(&alone).is_empty());
    }

    const INIT: &str = "\
typedef struct S_80126778 { s32 unk0; } S_80126778;
extern S_80126778 D_80126778;
s32 func_80085430(s32 *, s32, s32 *);
void func_80084700(void)
{
  char pad[8];
  s32 sp74;
  S_80126778 *sp70;
  s32 sp6C;
  s8 sp78;
  s32 sp64;
  s32 sp60;
  s32 sp5C;
  s32 sp58;
  s32 sp54;
  s32 sp50;
  s32 temp_t4;
  s32 sp48;
  sp5C = 0;
  sp60 = 0x30;
  sp64 = 0x60;
  sp6C = 0;
  sp78 = 1;
  sp74 = 0;
  sp70 = &D_80126778;
  sp50 = 0x8CA0;
  sp54 = 1;
  sp58 = 0x1400;
  func_80085430(&sp5C, 0xC, &sp50);
  sp48 = 0;
}
";

    #[test]
    fn call_block_becomes_a_record_with_tail_word_and_without_the_pad() {
        // The IDO 5.3 -O1 initialiser: the byte member's slot (1) went to 0 with exactly this child.
        let out = variants(&cs(INIT), &cs("func_80084700"));
        let texts: Vec<String> = out.iter().map(|(_, t)| t.iter().collect()).collect();
        let want = "typedef struct { s32 unk0; s32 unk4; s32 unk8; s32 unkC; s32 unk10; S_80126778 *unk14; \
s32 unk18; s8 unk1C; s32 unk20; } Sp5CRecord;\nvoid func_80084700(void)\n";
        let hit = texts
            .iter()
            .find(|t| t.contains(want) && !t.contains("char pad[8];"))
            .expect("the record with its tail word and no pad");
        assert!(hit.contains("{\n  Sp5CRecord sp5C;\n  s32 sp58;\n  s32 sp54;\n  s32 sp50;\n  s32 temp_t4;\n"));
        assert!(hit.contains("  sp5C.unk0 = 0;\n  sp5C.unk4 = 0x30;\n  sp5C.unk8 = 0x60;\n  sp5C.unk10 = 0;\n"));
        assert!(hit.contains("  sp5C.unk1C = 1;\n  sp5C.unk18 = 0;\n  sp5C.unk14 = &D_80126778;\n"));
        assert!(hit.contains("func_80085430(&sp5C.unk0, 0xC, &sp50);"));
        assert!(!hit.contains("sp78"));
        // The second block (sp50..sp58, bounded by sp5C) is offered too, and with no tail and the pad kept.
        assert!(texts.iter().any(|t| t.contains("Sp50Record sp50;") && t.contains("&sp50.unk0")));
        assert!(texts.iter().any(|t| t.contains("s8 unk1C; } Sp5CRecord;") && t.contains("char pad[8];")));
        assert!(out.len() <= LIMIT);
    }

    #[test]
    fn declines_without_an_address_taken_block() {
        let src = "\
void f(void)
{
  s32 sp20;
  s32 sp24;
  sp20 = 1;
  sp24 = 2;
  g(sp20, sp24);
}
";
        assert!(variants(&cs(src), &cs("f")).is_empty());
    }

    #[test]
    fn an_element_of_a_pointer_local_is_not_its_address() {
        let src = "void f(void)\n{\n  s32 sp40;\n  s32 sp44;\n  g(&sp40[1], &sp40->m);\n  sp44 = 1;\n}\n";
        assert!(variants(&cs(src), &cs("f")).is_empty());
    }

    #[test]
    fn declines_when_a_later_member_is_address_taken_or_misaligned() {
        let taken = "\
void f(void)
{
  s32 sp20;
  s32 sp24;
  g(&sp20);
  h(&sp24);
}
";
        // Each is a base of its own one-member block: nothing to merge.
        assert!(variants(&cs(taken), &cs("f")).is_empty());
        let odd = "\
void f(void)
{
  s32 sp20;
  s32 sp22;
  sp22 = 1;
  g(&sp20);
}
";
        assert!(variants(&cs(odd), &cs("f")).is_empty());
    }

    #[test]
    fn a_declared_array_ends_the_record() {
        let src = "void f(void)\n{\n  s16 sp10;\n  s16 sp12;\n  f32 sp18;\n  f32 sp28[3];\n  f32 sp38;\n  g(&sp10, sp28);\n  sp12 = 1;\n  sp18 = 0.0f;\n  sp38 = 2.0f;\n}\n";
        let out: String = variants(&cs(src), &cs("f"))[0].1.iter().collect();
        assert!(out.contains("f32 sp28[3];") && out.contains("f32 sp38;") && out.contains("sp38 = 2.0f;"), "{out}");
        assert!(out.contains("sp10.unk8 = 0.0f;"), "{out}");
    }
}
