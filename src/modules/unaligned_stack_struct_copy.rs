//! unaligned_stack_struct_copy.py: m2c's unaligned word copies into separate stack words, written as the struct assignment
//! they were. `None` (keep the Python): an offset literal `int(s, 0)` raises on (a decimal with a leading zero), or one
//! beyond 128 bits.
use super::csource::{blank, find};
use super::pattern_repairs::{close, finditer, re, re_m, slice, slice_from, splice, Edit};
use super::wave3_m_util::{grp, int0, span};
use super::{cs, escape};

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;

const FAMILY: &str = "unaligned_stack_struct_copy";
const ID: &str = r"[A-Za-z_]\w*";
const NUM: &str = r"(?:0[xX][0-9A-Fa-f]+|\d+)";
const WORD: &str = r"(?:s32|u32|int|M2C_UNK|M2C_UNK32)";
/// The first destination's declared types: m2c types the record's first word by its address's use, so a record passed
/// as `&sp318` to a `u8 *` parameter is declared `u8 sp318;` while the words after it stay `M2C_UNK`.
const HEAD: &str = r"(?:s32|u32|int|M2C_UNK|M2C_UNK32|u8|s8|char|u16|s16)";

fn e(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn num(t: &[char]) -> Option<u128> {
    int0(t).ok().flatten()
}

fn hex(t: &[char]) -> Option<u128> {
    let s: String = t.iter().collect();
    u128::from_str_radix(&s, 16).ok()
}

/// `_runs(body_start, end, clean)`; `None` when an `int()` raises or overflows.
fn runs(body_start: usize, end: usize, clean: &[char]) -> Option<Vec<Vec<Caps>>> {
    let copy = re_m(&format!(
        r"^(?P<indent>[ \t]*)(?P<dest>sp[0-9A-F]+)\s*=\s*(?:\(\s*{WORD}\s*\)\s*)?M2C_UNALIGNED32\(\s*M2C_FIELD\(\s*(?P<base>&?\s*{ID})\s*,\s*{WORD}\s*\*\s*,\s*(?P<off>{NUM})\s*\)\s*\)\s*;[ \t]*\n"
    ));
    let copies = finditer(&copy, clean, body_start, end);
    let mut out = vec![];
    let mut k = 0;
    while k < copies.len() {
        let mut run = vec![copies[k].clone()];
        for later in &copies[k + 1..] {
            let n = run.len() as u128;
            let last = run.last().unwrap();
            if later[0].unwrap() != last[1].unwrap() || grp(clean, later, 3) != grp(clean, &run[0], 3) {
                break;
            }
            let (lo, fo) = (num(grp(clean, later, 4)?)?, num(grp(clean, &run[0], 4)?)?);
            if lo != fo.checked_add(4 * n)? {
                break;
            }
            let (ld, fd) = (hex(&grp(clean, later, 2)?[2..])?, hex(&grp(clean, &run[0], 2)?[2..])?);
            if ld != fd.checked_add(4 * n)? {
                break;
            }
            run.push(later.clone());
        }
        let len = run.len();
        if len >= 2 {
            out.push(run);
        }
        k += len;
    }
    Some(out)
}

/// `_declarations(clean, opening, end, run, same)`: the declaration of each destination, `None` when a record would break a use.
fn declarations(clean: &[char], opening: usize, end: usize, run: &[Caps], same: &[Vec<Caps>]) -> Option<Vec<Caps>> {
    let mut found = vec![];
    for (position, c) in run.iter().enumerate() {
        let dest = e(grp(clean, c, 2).unwrap());
        let kind = if position == 0 { HEAD } else { WORD };
        let decl = re_m(&format!(r"^[ \t]*{kind}[ \t]+{dest}\s*;[ \t]*\n"));
        let declared: Vec<Caps> = decl.find_all(slice(clean, 0, end)).into_iter().filter(|m| m[0].unwrap() > opening).collect();
        if declared.len() != 1 {
            return None;
        }
        let (ds, de) = span(&declared[0], 0);
        for u in re(&format!(r"\b{dest}\b")).find_all(slice(clean, opening, end)) {
            let at = opening + u[0].unwrap();
            let in_copy = std::iter::once(run).chain(same.iter().map(|r| r.as_slice())).any(|other| {
                let (os, oe) = span(&other[position], 0);
                os <= at && at < oe
            });
            if (ds <= at && at < de) || in_copy {
                continue;
            }
            if position != 0 || re(r"(?<!&)&\s*$").search(slice(clean, opening, at), 0).is_none() {
                return None;
            }
        }
        found.push(declared[0].clone());
    }
    Some(found)
}

/// `variants(source, name)`. `None`: a literal the Python's `int()` raises on (or beyond 128 bits).
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(sp) = find(source, name) else { return Some(vec![]) };
    let clean = blank(source);
    let opening = (sp.0..sp.1.min(clean.len())).find(|&i| clean[i] == '{');
    let end = opening.and_then(|o| close(&clean, o, '{', '}'));
    let (Some(opening), Some(end)) = (opening, end) else { return Some(vec![]) };
    let mut edits: Vec<Edit> = vec![];
    let mut sizes: Vec<usize> = vec![];
    let mut groups: Vec<(Text, Vec<Vec<Caps>>)> = vec![];
    for run in runs(opening, end, &clean)? {
        let dest = grp(&clean, &run[0], 2).unwrap().to_vec();
        match groups.iter_mut().find(|(d, _)| *d == dest) {
            Some((_, rs)) => rs.push(run),
            None => groups.push((dest, vec![run])),
        }
    }
    let mut claimed: Vec<Text> = vec![];
    for (dest_t, group_runs) in groups {
        let words: Vec<Text> = group_runs[0].iter().map(|c| grp(&clean, c, 2).unwrap().to_vec()).collect();
        if group_runs[1..].iter().any(|r| r.iter().map(|c| grp(&clean, c, 2).unwrap().to_vec()).collect::<Vec<_>>() != words)
            || words.iter().any(|w| claimed.contains(w))
        {
            continue;
        }
        let Some(declared) = declarations(&clean, opening, end, &group_runs[0], &group_runs[1..]) else { continue };
        for w in &words {
            if !claimed.contains(w) {
                claimed.push(w.clone());
            }
        }
        let size = 4 * words.len();
        if !sizes.contains(&size) {
            sizes.push(size);
        }
        let record = format!("__repair_bytes{size}");
        let dest: String = dest_t.iter().collect();
        for run in &group_runs {
            let first = &run[0];
            let base = grp(&clean, first, 3).unwrap();
            let offset = num(grp(&clean, first, 4).unwrap())?;
            let base_s: String = base.iter().collect();
            let pointer = if offset != 0 { format!("((char *) {base_s} + 0x{offset:X})") } else { base_s };
            let indent: String = grp(&clean, first, 1).unwrap().iter().collect();
            let line = format!("{indent}{dest} = *({record} *) {pointer};\n");
            edits.push((first[0].unwrap(), run.last().unwrap()[1].unwrap(), cs(&line)));
        }
        let (hs, he) = span(&declared[0], 0);
        let head = slice(source, hs, he);
        let lead: String = head.iter().take_while(|&&c| c == ' ' || c == '\t').collect();
        edits.push((hs, he, cs(&format!("{lead}{record} {dest};\n"))));
        for m in &declared[1..] {
            edits.push((m[0].unwrap(), m[1].unwrap(), vec![]));
        }
    }
    if edits.is_empty() {
        return Some(vec![]);
    }
    edits.sort();
    edits.reverse();
    let text = splice(source.to_vec(), &edits);
    sizes.sort();
    let mut typedefs: Text = vec![];
    for n in sizes {
        let marker = cs(&format!("__repair_bytes{n};"));
        if super::wave3_m_util::find_sub(source, &marker, 0).is_none() {
            typedefs.extend(cs(&format!("typedef struct {{ char data[{n}]; }} __repair_bytes{n};\n")));
        }
    }
    let at = (0..sp.0.min(source.len())).rev().find(|&i| source[i] == '\n').map_or(0, |p| p + 1);
    let mut out = slice(&text, 0, at).to_vec();
    out.extend(typedefs);
    out.extend_from_slice(slice_from(&text, at));
    Some(vec![(FAMILY.to_string(), out)])
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A save-slot loader: m2c declared the name record's first word `u8` (its address goes to a `u8 *` parameter).
    #[test]
    fn byte_typed_head_word_is_a_record() {
        let src = "s32 f(void) {\n    u8 sp318;\n    M2C_UNK sp31C;\n    M2C_UNK sp320;\n    M2C_UNK sp324;\n\n    sp318 = M2C_UNALIGNED32(M2C_FIELD(&D_800017C0, M2C_UNK *, 0));\n    sp31C = M2C_UNALIGNED32(M2C_FIELD(&D_800017C0, M2C_UNK *, 4));\n    sp320 = M2C_UNALIGNED32(M2C_FIELD(&D_800017C0, M2C_UNK *, 8));\n    sp324 = M2C_UNALIGNED32(M2C_FIELD(&D_800017C0, M2C_UNK *, 0xC));\n    return g(&sp318);\n}\n";
        let out = variants(&cs(src), &cs("f")).unwrap();
        assert_eq!(out.len(), 1);
        let text: String = out[0].1.iter().collect();
        assert!(text.contains("typedef struct { char data[16]; } __repair_bytes16;"), "{text}");
        assert!(text.contains("    __repair_bytes16 sp318;\n"), "{text}");
        assert!(text.contains("sp318 = *(__repair_bytes16 *) &D_800017C0;"), "{text}");
        assert!(!text.contains("sp31C"), "{text}");
    }

    /// A byte-typed word after the first is not part of a record: nothing changes.
    #[test]
    fn byte_typed_later_word_declines() {
        let src = "s32 f(void) {\n    M2C_UNK sp318;\n    u8 sp31C;\n\n    sp318 = M2C_UNALIGNED32(M2C_FIELD(&D, M2C_UNK *, 0));\n    sp31C = M2C_UNALIGNED32(M2C_FIELD(&D, M2C_UNK *, 4));\n    return g(&sp318);\n}\n";
        assert!(variants(&cs(src), &cs("f")).unwrap().is_empty());
    }
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "unaligned_stack_struct_copy.variants" => match variants(&text(a[0]), &text(a[1])) {
            None => Some("ni".into()),
            Some(r) => Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
        },
        _ => None,
    }
}
