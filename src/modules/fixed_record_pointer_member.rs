//! Rust-only repair: everything reached through a pointer member of a fixed-address record, written through the member.
//!
//! `fixed_address_record_view` writes a work-RAM record (`((struct FixedRec_03003E30 *)0x03003E30)->m18`), but the record
//! that member points at stays in m2c's pieces: a local per read (`t = ...->m18;`), a one-member record type per local
//! (`((Rec_f_t *) t)->m14`) and `M2C_FIELD(...->m18, s16 *, 0x1C) = 0x50;`. The game wrote `G->m18->m14 |= 4;`, one statement
//! an access. old_agbcc loads the member again after a store it may alias, and through the field macro's plain
//! `s16 *` it takes the second halfword store as independent of the pointer, so one reload is missing until every
//! access is a member of one record. The locals alone written through (1090), or the halfwords left in the macro, are worse.
//!
//! The locals are followed through straight-line code only: copies (`t = u;`), the record's address (`t = (void *)0x03003E30;`)
//! and reads of the member. Every read of a followed local must be an access this repair rewrites, or nothing is
//! proposed. The pointed-at record's members and padding are laid out from the accesses' offsets and types, which is what no JSON
//! rule can do.
//!
//! Children: the accesses with a byte update written as a compound assignment and the search's `do { } while (0)` fences
//! opened; the same with the fences kept.
//!
//! A 52-instruction GBA initialiser (old_agbcc -mthumb-interwork -O2): 650 -> 415, then
//! `literal_and_address_locals_before_stores` 0.
use super::csource::find;
use super::fixed_address_record_view::{number, size, unfenced, unwrapped, whole_line};
use super::integer_repair_support::{edit, split_args, view};
use super::pattern_repairs::{close, re, re_m, Edit};
use super::{cs, escape, RustRepairMeta};
use std::collections::BTreeMap;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "fixed_record_pointer_member",
    families: &["fixed_record_pointer_member"],
    needs: &["source", "name"],
    order: 96,
    lanes: &["draft", "beam", "local"],
    archs: &["arm", "thumb"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "fixed_record_pointer_member";
type Text = Vec<char>;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// What a followed local holds: the fixed record's address, or a pointer member of it.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Held {
    Record(i64),
    Member(i64, i64),
}

/// The members (`offset -> type`) of the `mHEX`-named records of the file, by type name.
fn records(clean: &[char]) -> BTreeMap<String, BTreeMap<i64, String>> {
    let member = re(r"(?<=[;{])\s*([A-Za-z_][\w ]*?)\s*(\**)\s*m([0-9A-F]+)\s*;");
    let mut out = BTreeMap::new();
    for (pattern, name, body) in [(r"\btypedef\s+struct\s*(\{[^{}]*\})\s*([A-Za-z_]\w*)\s*;", 2, 1), (r"\bstruct\s+([A-Za-z_]\w*)\s*(\{[^{}]*\})", 1, 2)] {
        for m in re(pattern).find_all(clean) {
            let part = |k: usize| &clean[m[2 * k].unwrap()..m[2 * k + 1].unwrap()];
            let fields = part(body);
            let members = member
                .find_all(fields)
                .iter()
                .filter_map(|f| {
                    let text = |k: usize| st(&fields[f[2 * k].unwrap()..f[2 * k + 1].unwrap()]);
                    let stars = text(2);
                    Some((i64::from_str_radix(&text(3), 16).ok()?, if stars.is_empty() { text(1) } else { format!("{} {stars}", text(1)) }))
                })
                .collect();
            out.insert(st(part(name)), members);
        }
    }
    out
}

/// `e` without outer parentheses and casts.
fn bare(e: &str) -> String {
    let e = unwrapped(e);
    let t = cs(e);
    let cast = re(r"^\(\s*(?:(?:const|volatile|struct|unsigned|signed)\s+)*[A-Za-z_]\w*[\s*]*\)\s*(?=[A-Za-z_(0-9])");
    match cast.search(&t, 0) {
        Some(m) => bare(&st(&t[m[1].unwrap()..])),
        None => e.to_string(),
    }
}

struct Reader {
    types: BTreeMap<String, BTreeMap<i64, String>>,
    held: BTreeMap<String, Held>,
}

impl Reader {
    /// What an expression points at.
    fn value(&self, e: &str) -> Option<Held> {
        let e = bare(e);
        if let Some(h) = self.held.get(&e) {
            return Some(*h);
        }
        if let Some(address) = number(&e).filter(|a| (0x0200_0000..0x0400_0000).contains(a)) {
            return Some(Held::Record(address));
        }
        // `((T *) x)->mK` of the fixed record
        let t = cs(&e);
        let m = re(r"^(\(.*\))\s*->\s*m([0-9A-F]+)$").search(&t, 0)?;
        let base = st(&t[m[2].unwrap()..m[3].unwrap()]);
        let offset = i64::from_str_radix(&st(&t[m[4].unwrap()..m[5].unwrap()]), 16).ok()?;
        match self.value(&base)? {
            Held::Record(address) if self.types.get(&format!("FixedRec_{address:08X}"))?.get(&offset)?.ends_with('*') => Some(Held::Member(address, offset)),
            _ => None,
        }
    }
}

struct Access {
    span: (usize, usize),
    home: (i64, i64),
    offset: i64,
    kind: String,
}

/// The accesses in `clean[from..to]` through the fixed record's pointer members.
fn accesses(reader: &Reader, clean: &[char], from: usize, to: usize) -> Vec<Access> {
    let mut out = vec![];
    for m in re(r"\bM2C_FIELD\s*\(").find_all(&clean[from..to]) {
        let (start, open) = (from + m[0].unwrap(), from + m[1].unwrap() - 1);
        let Some(end) = close(clean, open, '(', ')') else { continue };
        let inner = &clean[open + 1..end - 1];
        let args: Vec<String> = split_args(inner).iter().map(|&(a, b)| st(&inner[a..b]).trim().to_string()).collect();
        let [base, cast, offset] = &args[..] else { continue };
        let (Some(Held::Member(a, k)), Some(kind), Some(offset)) = (reader.value(base), cast.strip_suffix('*'), number(offset)) else { continue };
        out.push(Access { span: (start, end), home: (a, k), offset, kind: kind.trim().to_string() });
    }
    // `((T *) x)->mK`, with the parentheses around it
    for m in re(r"\(\(\s*(?:struct\s+)?([A-Za-z_]\w*)\s*\*\s*\)").find_all(&clean[from..to]) {
        let start = from + m[0].unwrap();
        let Some(end) = close(clean, start, '(', ')') else { continue };
        let Some(hit) = re(r"^\s*->\s*m([0-9A-F]+)\b").search(&clean[end..to], 0) else { continue };
        let kind = st(&clean[from + m[2].unwrap()..from + m[3].unwrap()]);
        let Ok(offset) = i64::from_str_radix(&st(&clean[end + hit[2].unwrap()..end + hit[3].unwrap()]), 16) else { continue };
        let (Some(Held::Member(a, k)), Some(kind)) = (reader.value(&st(&clean[start..end])), reader.types.get(&kind).and_then(|t| t.get(&offset))) else { continue };
        let mut span = (start, end + hit[1].unwrap());
        while span.0 > from && clean[span.0 - 1] == '(' && clean.get(span.1) == Some(&')') && !clean[..span.0 - 1].last().is_some_and(|c| c.is_alphanumeric() || *c == '_') {
            span = (span.0 - 1, span.1 + 1);
        }
        out.push(Access { span, home: (a, k), offset, kind: kind.clone() });
    }
    out.sort_by_key(|a| a.span);
    out
}

fn mentions(t: &[char], name: &str) -> usize {
    re(&format!(r"(?<![\w.>]){}\b", st(&escape(&cs(name))))).find_all(t).len()
}

/// `A = (T) (A | K);` as `A |= K;`, and a value staged in a local of its own just before the store written into it.
fn compounded(source: Text, name: &[char]) -> Text {
    let mut text = source;
    const PLACE: &str = r"\(\(struct FixedRec_[0-9A-F]{8} \*\)0x[0-9A-F]{8}\)->m[0-9A-F]+->m[0-9A-F]+";
    let staged = re_m(&format!(r"^[ \t]*([A-Za-z_]\w*) = ([^;{{}}]+);\s*({PLACE}) = \1;"));
    while let Some(part) = view(&text, name) {
        let body = &part.clean[part.opening..part.end];
        let Some(m) = staged.find_all(body).into_iter().find(|m| mentions(body, &st(&body[m[2].unwrap()..m[3].unwrap()])) == 3) else { break };
        let local = st(&body[m[2].unwrap()..m[3].unwrap()]);
        let line: String = format!("    {} = {};", st(&body[m[6].unwrap()..m[7].unwrap()]), st(&body[m[4].unwrap()..m[5].unwrap()]));
        let mut edits: Vec<Edit> = vec![(part.opening + m[0].unwrap(), part.opening + m[1].unwrap(), cs(&line))];
        let Some(gone) = undeclared(&part.clean, part.opening, part.end, &local) else { break };
        edits.push(gone);
        text = edit(&text, &edits);
    }
    let update = re(&format!(r"({PLACE}) = \((?:u8|s8|u16|s16)\) \((?:\1 ([|&^]) ((?:0x)?[0-9A-Fa-f]+)|((?:0x)?[0-9A-Fa-f]+) ([|&^]) \1)\);"));
    let edits: Vec<Edit> = update
        .find_all(&text)
        .iter()
        .map(|m| {
            let part = |k: usize| m[2 * k].map(|a| st(&text[a..m[2 * k + 1].unwrap()]));
            let (op, value) = (part(2).or_else(|| part(5)).unwrap(), part(3).or_else(|| part(4)).unwrap());
            (m[0].unwrap(), m[1].unwrap(), cs(&format!("{} {op}= {value};", part(1).unwrap())))
        })
        .collect();
    edit(&text, &edits)
}

/// The edit that drops the declaration `T name;` of the function.
fn undeclared(clean: &[char], opening: usize, end: usize, name: &str) -> Option<Edit> {
    let pattern = re(&format!(r"(?<=[;{{}}])\s*((?:(?:unsigned|signed|struct)\s+)?[A-Za-z_]\w*[\s*]+(?<!\w){}\s*;)", st(&escape(&cs(name)))));
    let hit = pattern.search(&clean[opening..end], 0)?;
    let (a, b) = whole_line(clean, opening + hit[2].unwrap(), opening + hit[3].unwrap());
    Some((a, b, vec![]))
}

fn rewrite(source: &[char], name: &[char]) -> Option<Text> {
    let part = view(source, name)?;
    let (start, _) = find(source, name)?;
    let clean = &part.clean;
    let mut reader = Reader { types: records(&clean[..start]), held: BTreeMap::new() };
    let assignment = re(r"^\s*([A-Za-z_]\w*)\s*=(?!=)([\s\S]*)$");
    let (mut followed, mut dropped, mut found): (Vec<String>, Vec<(usize, usize)>, Vec<Access>) = (vec![], vec![], vec![]);
    let mut at = part.opening + 1;
    while at < part.end {
        let Some(stop) = clean[at..part.end].iter().position(|c| matches!(c, ';' | '{' | '}')).map(|n| at + n) else { break };
        let statement = st(&clean[at..stop]);
        if clean[stop] != ';' {
            // a branch or a loop's end: what was held is only known in straight-line code (a `do {` runs once at least)
            found.extend(accesses(&reader, clean, at, stop));
            if statement.trim() != "do" {
                reader.held.clear();
            }
            at = stop + 1;
            continue;
        }
        let set = assignment.search(&cs(&statement), 0).map(|m| {
            let t = cs(&statement);
            (st(&t[m[2].unwrap()..m[3].unwrap()]), st(&t[m[4].unwrap()..m[5].unwrap()]))
        });
        match set.and_then(|(l, r)| Some((reader.value(&r), l, r))) {
            Some((Some(held), local, _)) => {
                reader.held.insert(local.clone(), held);
                followed.push(local);
                let from = at + statement.chars().take_while(|c| c.is_whitespace()).count();
                dropped.push(whole_line(source, from, stop + 1));
            }
            other => {
                found.extend(accesses(&reader, clean, at, stop));
                if let Some((_, local, _)) = other {
                    reader.held.remove(&local);
                }
            }
        }
        at = stop + 1;
    }
    if found.is_empty() || followed.is_empty() && found.len() < 2 {
        return None;
    }
    // One record for each member: its fields, laid out from the accesses.
    let mut layouts: BTreeMap<(i64, i64), BTreeMap<i64, String>> = BTreeMap::new();
    for a in &found {
        let seen = layouts.entry(a.home).or_default().entry(a.offset).or_insert_with(|| a.kind.clone());
        if *seen != a.kind {
            return None;
        }
    }
    let mut edits: Vec<Edit> = vec![];
    for (&(address, member), fields) in &layouts {
        let (mut body, mut end) = (String::new(), 0);
        for (offset, kind) in fields {
            let width = size(kind)?;
            if *offset < end || offset % width != 0 {
                return None;
            }
            if *offset > end {
                body.push_str(&format!(" u8 pad{end:X}[0x{:X}];", offset - end));
            }
            body.push_str(&format!(" {kind}{}m{offset:X};", if kind.ends_with('*') { "" } else { " " }));
            end = offset + width;
        }
        let tag = format!("FixedRec_{address:08X}_m{member:X}");
        if st(source).contains(&tag) {
            return None;
        }
        let record = re(&format!(r"\bstruct\s+FixedRec_{address:08X}\s*\{{[^{{}}]*?(?<=[;{{])\s*([A-Za-z_][\w ]*?\s*\*)\s*m{member:X}\s*;"));
        let hit = record.search(&clean[..start], 0)?;
        edits.push((hit[0].unwrap(), hit[0].unwrap(), cs(&format!("struct {tag} {{{body} }};\n"))));
        edits.push((hit[2].unwrap(), hit[3].unwrap(), cs(&format!("struct {tag} *"))));
    }
    for a in &found {
        let (address, member) = a.home;
        edits.push((a.span.0, a.span.1, cs(&format!("((struct FixedRec_{address:08X} *)0x{address:08X})->m{member:X}->m{:X}", a.offset))));
    }
    edits.extend(dropped.into_iter().map(|(a, b)| (a, b, vec![])));
    let mut sorted = edits.clone();
    sorted.sort();
    if sorted.windows(2).any(|w| w[0].1 > w[1].0) {
        return None;
    }
    let mut text = edit(source, &edits);
    followed.sort();
    followed.dedup();
    for local in &followed {
        let part = view(&text, name)?;
        // a read this repair didn't follow
        if mentions(&part.clean[part.opening..part.end], local) != 1 {
            return None;
        }
        let gone = undeclared(&part.clean, part.opening, part.end, local)?;
        text = edit(&text, &[gone]);
    }
    Some(text)
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    if !st(source).contains("struct FixedRec_") {
        return vec![];
    }
    let Some(kept) = rewrite(source, name) else { return vec![] };
    let kept = compounded(kept, name);
    let opened = unfenced(&kept, name);
    let mut out = vec![(cs(FAMILY), opened.clone())];
    if opened != kept {
        out.push((cs(FAMILY), kept));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "fixed_record_pointer_member.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f")).iter().map(|(_, t)| st(t)).collect()
    }

    const TYPES: &str = "typedef struct {\n    char pad0[0x18];\n    void *m18;\n} Rec_f_t;\ntypedef struct {\n    char pad0[0x14];\n    u8 m14;\n} Rec_f_p;\nstruct FixedRec_03000E30 { u8 pad0[0x18]; M2C_UNK *m18; };\n";
    const BODY: &str = "void f(void *a) {\n    u8 n;\n    s32 t;\n    void *p;\n    void *q;\n\n    do {\n    t = (void *)0x03000E30;\n    t = (((Rec_f_t *) t)->m18);\n    p = t;\n    (((Rec_f_p *) p)->m14) = (u8) ((((Rec_f_p *) p)->m14) | 4);\n    q = (((struct FixedRec_03000E30 *)0x03000E30)->m18);\n    n = (u8) (2 | (((Rec_f_p *) q)->m14));\n    (((Rec_f_p *) q)->m14) = n;\n    M2C_FIELD((((struct FixedRec_03000E30 *)0x03000E30)->m18), s16 *, 0x1C) = 0x50;\n    g(a);\n    } while (0);\n}\n";

    #[test]
    fn writes_every_access_through_the_member() {
        let out = run(&format!("{TYPES}{BODY}"));
        assert_eq!(out.len(), 2);
        let place = "((struct FixedRec_03000E30 *)0x03000E30)->m18->";
        assert!(out[0].contains("struct FixedRec_03000E30_m18 { u8 pad0[0x14]; u8 m14; u8 pad15[0x7]; s16 m1C; };\nstruct FixedRec_03000E30 { u8 pad0[0x18]; struct FixedRec_03000E30_m18 *m18; };\n"), "{}", out[0]);
        assert!(out[1].ends_with(&format!("void f(void *a) {{\n\n    do {{\n    {place}m14 |= 4;\n    {place}m14 |= 2;\n    {place}m1C = 0x50;\n    g(a);\n    }} while (0);\n}}\n")), "{}", out[1]);
        assert!(!out[0].contains("while"), "{}", out[0]);
    }

    #[test]
    fn leaves_what_it_cannot_follow() {
        // the pointer handed on, two types at one offset, a local set on one path only
        assert!(run(&format!("{TYPES}{}", BODY.replace("g(a)", "g(q)"))).is_empty());
        assert!(run(&format!("{TYPES}{}", BODY.replace("s16 *, 0x1C", "s8 *, 0x14"))).is_empty());
        assert!(run(&format!("{TYPES}{}", BODY.replace("    p = t;\n", "    if (a) {\n        p = t;\n    }\n"))).is_empty());
        // no fixed record
        assert!(run("void f(Rec *a) {\n    a->m0->m4 = 1;\n}\n").is_empty());
    }
}
