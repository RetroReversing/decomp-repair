//! Rust-only repair: an array member read by a variable index, `p->uv[i]`, written through the decayed first element,
//! `(&p->uv[0])[i]`, so the compiler adds the scaled index to the member's address the other way round.
//!
//! An ARRAY_REF of a structure member (`p->uv[i]`) builds the member's address first and adds the scaled index to it:
//! `addu $v0, $base, $index` (the base register first). Indexing a pointer (`(&p->uv[0])[i]`, also `((T *)(p + 1))[i]`
//! when the member starts right after a header) is pointer arithmetic, `*(ptr + i)`, and the index term comes first:
//! `addu $v0, $index, $base`. The reverse rewrite is `base_offset_member_index`.
//!
//! SN64 GCC 2.7.2 (`-G0 -mips3 -O2`, a 643-instruction N64 particle renderer, 5 -> 0): the only row left was
//! `addu $v0, $v0, $a2` (frame * 2 + texture) where `tex->uv[frame].u` gave `addu $v0, $a2, $v0`; four reads of
//! `tex->uv[frame]` (CSE shares one address) had to change together.
//!
//! Every read of one `base->member[...]` pair is rewritten together (one child per pair), and all pairs at once when
//! there are several. A constant index is left alone (the address folds either way); the member must be declared as an
//! array (`T member[N];`) in the source and nowhere as a pointer, so `p->m[i]` on a pointer member is never touched.
//!
//! The base may be a call of an accessor, `CurList()->items[i]`: each read keeps its one call. Under agbcc
//! (`-mthumb-interwork -O2`, a 140-instruction GBA function whose accessors are `static inline`) the call's record was
//! added to the index in the other order and eight registers followed: 40 -> 0.
use std::collections::BTreeMap;

use super::integer_repair_support::view;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "member_array_decay_index",
    families: &["member_array_decay_index"],
    needs: &["source", "name"],
    order: 97,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "member_array_decay_index";
const LIMIT: usize = 8;

fn word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn text(s: &[char]) -> String {
    s.iter().collect()
}

/// The index of the `]` closing the `[` at `open` (brackets and parentheses nest).
fn closing(s: &[char], open: usize) -> Option<usize> {
    let mut depth = 0i64;
    for (i, &c) in s.iter().enumerate().skip(open) {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => {
                depth -= 1;
                if depth == 0 {
                    return if c == ']' { Some(i) } else { None };
                }
            }
            _ => {}
        }
    }
    None
}

/// The index of the `(` opening the `)` at `close`.
fn opening(s: &[char], from: usize, close: usize) -> Option<usize> {
    let mut depth = 0i64;
    for i in (from..=close).rev() {
        match s[i] {
            ')' | ']' => depth += 1,
            '(' | '[' => {
                depth -= 1;
                if depth == 0 {
                    return (s[i] == '(').then_some(i);
                }
            }
            _ => {}
        }
    }
    None
}

fn skip_space(s: &[char], mut i: usize) -> usize {
    while i < s.len() && s[i].is_whitespace() {
        i += 1;
    }
    i
}

/// An identifier starting at `i`: its end.
fn ident_end(s: &[char], i: usize) -> Option<usize> {
    if i >= s.len() || !(s[i].is_alphabetic() || s[i] == '_') {
        return None;
    }
    let mut j = i;
    while j < s.len() && word(s[j]) {
        j += 1;
    }
    Some(j)
}

fn literal(index: &str) -> bool {
    let t = index.trim().trim_end_matches(['u', 'U', 'l', 'L']);
    !t.is_empty() && (t.chars().all(|c| c.is_ascii_digit()) || ((t.starts_with("0x") || t.starts_with("0X")) && t.len() > 2 && t[2..].chars().all(|c| c.is_ascii_hexdigit())))
}

/// Whether `member` is declared as an array member (`T member[N];`) in `clean` and never as a pointer (`*member`).
pub(super) fn array_member(clean: &[char], member: &str) -> bool {
    let m: Vec<char> = member.chars().collect();
    let mut array = false;
    let mut i = 0;
    while i + m.len() <= clean.len() {
        if clean[i..i + m.len()] == m[..] && (i == 0 || !word(clean[i - 1])) && clean.get(i + m.len()).map_or(true, |&c| !word(c)) {
            let mut b = i;
            while b > 0 && clean[b - 1].is_whitespace() {
                b -= 1;
            }
            let before = if b > 0 { clean[b - 1] } else { ' ' };
            let after = skip_space(clean, i + m.len());
            if before == '*' && clean.get(after) == Some(&';') {
                return false;
            }
            // `void *items[4]` is an array too, of pointers
            if (word(before) || matches!(before, ',' | '*')) && clean.get(after) == Some(&'[') {
                if let Some(end) = closing(clean, after) {
                    let next = skip_space(clean, end + 1);
                    if matches!(clean.get(next), Some(&';') | Some(&',') | Some(&'[')) {
                        array = true;
                    }
                }
            }
            i += m.len();
        } else {
            i += 1;
        }
    }
    array
}

struct Site {
    start: usize,
    open: usize,
    end: usize,
    base: String,
    member: String,
}

/// `base->member[index]` reads in `clean[from..to]` with a plain identifier as the base and a variable index.
fn sites(clean: &[char], from: usize, to: usize) -> Vec<Site> {
    let mut out: Vec<Site> = vec![];
    let mut i = from;
    while i + 1 < to {
        if clean[i] == '-' && clean[i + 1] == '>' {
            // The base: an identifier, or a call of one, ending right before `->` and not itself a member.
            let mut b = i;
            while b > from && clean[b - 1].is_whitespace() {
                b -= 1;
            }
            let mut s = if b > from && clean[b - 1] == ')' { opening(clean, from, b - 1).unwrap_or(b) } else { b };
            let named = s;
            while s > from && word(clean[s - 1]) {
                s -= 1;
            }
            let mut p = s;
            while p > from && clean[p - 1].is_whitespace() {
                p -= 1;
            }
            let prev = if p > from { clean[p - 1] } else { ' ' };
            let plain_base = s < named && !clean[s].is_ascii_digit() && prev != '.' && prev != '>' && prev != ')' && prev != ']';
            let m0 = skip_space(clean, i + 2);
            if let (true, Some(m1)) = (plain_base, ident_end(clean, m0)) {
                let open = skip_space(clean, m1);
                if open < to && clean[open] == '[' {
                    if let Some(end) = closing(clean, open) {
                        let index = text(&clean[open + 1..end]);
                        let overlaps = out.last().map_or(false, |last| s <= last.end);
                        if end < to && !literal(&index) && !index.trim().is_empty() && !overlaps {
                            out.push(Site { start: s, open, end, base: text(&clean[s..b]), member: text(&clean[m0..m1]) });
                            i = end + 1;
                            continue;
                        }
                    }
                }
            }
        }
        i += 1;
    }
    out
}

fn apply(source: &[char], chosen: &[&Site]) -> String {
    let mut out = String::new();
    let mut at = 0;
    for site in chosen {
        out.push_str(&text(&source[at..site.start]));
        out.push_str(&format!("(&{}->{}[0])[{}]", site.base, site.member, text(&source[site.open + 1..site.end])));
        at = site.end + 1;
    }
    out.push_str(&text(&source[at..]));
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let found: Vec<Site> = sites(&part.clean, part.opening, part.end)
        .into_iter()
        .filter(|s| array_member(&part.clean, &s.member))
        .collect();
    let mut groups: BTreeMap<(String, String), Vec<&Site>> = BTreeMap::new();
    for site in &found {
        groups.entry((site.base.clone(), site.member.clone())).or_default().push(site);
    }
    let mut choices: Vec<Vec<&Site>> = vec![];
    if groups.len() > 1 {
        choices.push(found.iter().collect());
    }
    choices.extend(groups.values().cloned());
    choices
        .into_iter()
        .take(LIMIT)
        .map(|mut chosen| {
            chosen.sort_by_key(|s| s.start);
            (cs(FAMILY), cs(&apply(source, &chosen)))
        })
        .collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "member_array_decay_index.variants" => {
            let v = variants(&super::fmt::text(a[0]), &super::fmt::text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEAD: &str = "typedef struct { u8 u, v; } UV;\ntypedef struct { u8 pad[2]; u8 w, h; s16 id, clut; UV uv[1]; } Tex;\n";

    fn children(body: &str) -> Vec<String> {
        let source = format!("{HEAD}{body}");
        variants(&cs(&source), &cs("f")).iter().map(|(_, t)| text(t)[HEAD.len()..].to_string()).collect()
    }

    #[test]
    fn every_read_of_one_member_index_together() {
        let out = children(
            "s32 f(Tex *tex, u8 frame) {\n    s32 a = tex->uv[frame].u;\n    s32 b = tex->uv[frame].v + tex->h;\n    return a + b + tex->uv[0].u;\n}\n",
        );
        assert_eq!(
            out,
            vec!["s32 f(Tex *tex, u8 frame) {\n    s32 a = (&tex->uv[0])[frame].u;\n    s32 b = (&tex->uv[0])[frame].v + tex->h;\n    return a + b + tex->uv[0].u;\n}\n"]
        );
    }

    #[test]
    fn one_child_per_pair_and_all_together() {
        let out = children("s32 f(Tex *a, Tex *b, s32 i) {\n    return a->uv[i].u + b->uv[i + 1].v;\n}\n");
        assert_eq!(out.len(), 3);
        assert!(out[0].contains("(&a->uv[0])[i].u + (&b->uv[0])[i + 1].v"));
        assert!(out[1].contains("(&a->uv[0])[i].u + b->uv[i + 1].v"));
        assert!(out[2].contains("a->uv[i].u + (&b->uv[0])[i + 1].v"));
    }

    #[test]
    fn an_accessors_record_is_a_base_too() {
        let out = children("s32 f(s32 i) {\n    return Cur(i, 1)->uv[i].u;\n}\n");
        assert_eq!(out, vec!["s32 f(s32 i) {\n    return (&Cur(i, 1)->uv[0])[i].u;\n}\n"]);
    }

    #[test]
    fn an_array_of_pointers_is_an_array() {
        let source = "struct List { void *items[1]; };\nvoid *f(s32 i) {\n    return Cur()->items[i];\n}\n";
        let out = variants(&cs(source), &cs("f"));
        assert_eq!(out.len(), 1);
        assert!(text(&out[0].1).contains("return (&Cur()->items[0])[i];"));
    }

    #[test]
    fn leaves_pointer_members_constants_and_chains_alone() {
        // A pointer member is already pointer arithmetic.
        let source = "typedef struct { u8 *uv; } P;\ns32 f(P *p, s32 i) {\n    return p->uv[i];\n}\n";
        assert!(variants(&cs(source), &cs("f")).is_empty());
        // A constant index folds either way.
        assert!(children("s32 f(Tex *tex) {\n    return tex->uv[3].u;\n}\n").is_empty());
        // The base is itself a member: not a plain pointer local.
        let source = format!("{HEAD}typedef struct {{ Tex t; }} W;\ns32 f(W *w, s32 i) {{\n    return w->t.uv[i].u + w->g()->uv[i].u + (w + 1)->uv[i].u;\n}}\n");
        assert!(variants(&cs(&source), &cs("f")).is_empty());
    }
}
