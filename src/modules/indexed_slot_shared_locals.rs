//! indexed_slot_shared_locals: a table's slot kept in one pointer local for two unrelated blocks, and the slot's offset in
//! one integer local.
//!
//! ```text
//! T *tab[3];                                     T *tab[3]; T **__slot; u32 __offset;
//! for (...) {                                    for (...) {
//!     ...; tab[i] = h;                               ...; __offset = i << 2; __slot = (T **)((u8 *)tab + __offset); *__slot = h;
//!     tab[i]->x = i;                     ->          (*__slot)->x = i;
//! }                                              }
//! if (k) {                                       if (k) {
//!     if (--tab[sel]->n == 0)                        __slot = &tab[(u8)(__offset = sel)]; if (--(*__slot)->n == 0)
//!         tab[sel]->n = 9;                               (*__slot)->n = 9;
//! }                                              }
//! ```
//!
//! Why (GCC): a value set and used in one block belongs to local-alloc, which hands out registers before global.c sees
//! the rest. In the block after a call and a null-checked handle, the shifted index and the slot's address took r0 first
//! and drove the handle out of it. Set again in another block, each is a pseudo of the whole function (two deaths) and
//! the handle keeps r0. Neither block alone does anything, nor does this without the handle's own spelling
//! (thumb_handle_resolve_forms, which offers the two together): a 216-instruction GBA name entry screen, old_agbcc
//! -mthumb-interwork -O2, 615 -> 0 with both.
//!
//! No JSON rule can carry this: it pairs two places in different blocks and rewrites every use of each up to the point
//! where its index changes.
use super::csource::{blank, find};
use super::statement_spans::{block_around, declaration, statement_end, statement_start, uses, word};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "indexed_slot_shared_locals";
const MAX_CHILDREN: usize = 8;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 639,
    lanes: &["beam", "local"],
    archs: &["arm"],
    directives: false,
    sdk: false,
};

/// Reads of one slot, `tab[index]`, in one run of statements where the index does not change.
struct Run {
    /// Where the slot's address is set, and the end of the statements that use it.
    from: usize,
    to: usize,
    /// The `tab[index]` texts.
    reads: Vec<(usize, usize)>,
    index: String,
    /// `tab[index] = value;`: the target's span. The run then starts there.
    store: Option<(usize, usize)>,
}

/// `tab[index]` at `at`, with a plain name as index: `(end, index)`.
fn slot_at<'a>(clean: &'a str, at: usize, table: &str) -> Option<(usize, &'a str)> {
    let rest = &clean[at + table.len()..];
    let inner = rest.trim_start().strip_prefix('[')?;
    let index = inner[..inner.find(']')?].trim();
    let named = index.bytes().all(word) && index.bytes().next().is_some_and(|c| !c.is_ascii_digit());
    named.then(|| (at + table.len() + rest.find(']').unwrap_or(0) + 1, index))
}

/// Past the block that closes at `close`, when it is a plain one or a one-shot loop's: what runs next.
fn after_block(clean: &str, open: usize, close: usize) -> Option<usize> {
    let b = clean.as_bytes();
    let tail = &clean[close + 1..];
    let once = tail.trim_start().strip_prefix("while").and_then(|t| t.trim_start().strip_prefix("(0)")?.trim_start().strip_prefix(';'));
    let opened = block_around(b, open, close)?.0 - 1;
    let plain = b[..opened].iter().rposition(|c| !c.is_ascii_whitespace()).is_some_and(|p| b";{}".contains(&b[p]));
    Some(clean.len() - once.or(plain.then_some(tail))?.len())
}

fn sets(b: &[u8], name: &str, from: usize, to: usize) -> bool {
    uses(b, name, from, to).iter().any(|&u| {
        let after: Vec<u8> = b[u + name.len()..].iter().copied().filter(|c| !c.is_ascii_whitespace()).take(3).collect();
        let before = b[..u].iter().rposition(|c| !c.is_ascii_whitespace()).unwrap_or(0);
        let assigned = after.first() == Some(&b'=') && after.get(1) != Some(&b'=') || after.get(1) == Some(&b'=') && b"+-*/%&|^".contains(&after[0]) || after.get(2) == Some(&b'=') && (after.starts_with(b"<<") || after.starts_with(b">>"));
        assigned || after.starts_with(b"++") || after.starts_with(b"--") || b[..=before].ends_with(b"++") || b[..=before].ends_with(b"--") || b[before] == b'&' && b[before - 1] != b'&'
    })
}

fn runs(clean: &str, open: usize, end: usize, table: &str) -> Vec<Run> {
    let b = clean.as_bytes();
    let mut out: Vec<Run> = vec![];
    for at in uses(b, table, open, end) {
        let Some((stop, index)) = slot_at(clean, at, table) else { continue };
        if out.iter().any(|r| at < r.to && r.index == index) {
            continue;
        }
        let Some((_, close)) = block_around(b, open, at) else { continue };
        let from = statement_start(b, at);
        let after = clean[stop..].trim_start();
        let store = (from == at && after.starts_with('=') && !after.starts_with("==")).then_some((at, stop));
        // the statements of the block from here on, while the index keeps its value
        let (mut to, mut next) = (from, from);
        // a store in a one-shot loop or a plain block is followed by what follows that
        let (mut close, mut fences) = (close, 0);
        loop {
            let Some(e) = statement_end(b, next).filter(|&e| e <= close) else {
                let out = store.filter(|_| clean[next..close].trim().is_empty() && fences < 8).and_then(|_| after_block(clean, open, close));
                let Some(out) = out else { break };
                fences += 1;
                next = out;
                let Some(around) = block_around(b, open, next) else { break };
                close = around.1;
                continue;
            };
            if sets(b, index, next, e) {
                break;
            }
            next = e;
            to = e;
        }
        let reads: Vec<(usize, usize)> = uses(b, table, from, to).into_iter().filter_map(|u| slot_at(clean, u, table).filter(|s| s.1 == index).map(|s| (u, s.0))).filter(|&(u, _)| store.is_none_or(|s| s.0 != u)).collect();
        if reads.len() + store.is_some() as usize >= 2 {
            out.push(Run { from, to, reads, index: index.to_string(), store });
        }
    }
    out
}

/// The declared type of the local or parameter `name`, when it is a plain word.
fn kind_of(clean: &str, start: usize, end: usize, name: &str) -> Option<String> {
    let b = clean.as_bytes();
    uses(b, name, start + 1, end).into_iter().find_map(|u| {
        let from = b[..u].iter().rposition(|c| b";{},(".contains(c)).map_or(0, |i| i + 1);
        let kind = clean[from..u].trim();
        let plain = !kind.is_empty() && kind.bytes().all(|c| word(c) || c == b' ') && !["return", "case", "else", "goto", "do"].contains(&kind);
        plain.then(|| kind.to_string())
    })
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some((start, end)) = find(source, name) else { return vec![] };
    if !source.iter().all(char::is_ascii) {
        return vec![];
    }
    let text: String = source.iter().collect();
    let clean: String = blank(source).iter().collect();
    let b = clean.as_bytes();
    let Some(open) = (start..end).find(|&i| b[i] == b'{') else { return vec![] };
    if clean[open..end].contains('#') || clean.contains("__slot") || clean.contains("__offset") {
        return vec![];
    }
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    // the function's own tables of pointers
    let mut at = open + 1;
    while let Some(stop) = b[at..end].iter().position(|&c| c == b';').map(|p| at + p + 1) {
        let line = &clean[at..stop];
        let first = at;
        at = stop;
        let Some(bracket) = line.find('[') else {
            if declaration(line).is_none() {
                break;
            }
            continue;
        };
        if line.contains('=') || line.contains(',') || line.matches('[').count() != 1 {
            continue;
        }
        let Some((kind, table)) = declaration(&format!("{};", &clean[first..first + bracket])).map(|(k, t)| (k.to_string(), t.to_string())) else { break };
        if !kind.ends_with('*') {
            continue;
        }
        let found = runs(&clean, stop, end, &table);
        for store in found.iter().filter(|r| r.store.is_some()) {
            for other in found.iter().filter(|r| r.from >= store.to || r.to <= store.from) {
                let index_kind = |i: &str| kind_of(&clean, start, end, i);
                let (Some(_), Some(cast)) = (index_kind(&store.index), index_kind(&other.index)) else { continue };
                let (a, z) = store.store.unwrap();
                let mut edits: Vec<(usize, usize, String)> = vec![(open + 1, open + 1, format!("\n    {kind}*__slot; u32 __offset;"))];
                edits.push((a, z, format!("__offset = {} << 2; __slot = ({kind}*)((u8 *){table} + __offset); *__slot", store.index)));
                let cast = if ["s32", "u32", "int"].contains(&cast.as_str()) { String::new() } else { format!("({cast})") };
                let set = match other.store {
                    Some((a, z)) => (a, z, format!("__slot = &{table}[{cast}(__offset = {})]; *__slot", other.index)),
                    None => (other.from, other.from, format!("__slot = &{table}[{cast}(__offset = {})]; ", other.index)),
                };
                edits.push(set);
                edits.extend(store.reads.iter().chain(&other.reads).map(|&(a, z)| (a, z, "(*__slot)".to_string())));
                edits.sort_by_key(|e| (e.0, e.1));
                let (mut child, mut seen) = (String::with_capacity(text.len() + 200), 0);
                for (a, z, new) in edits {
                    child.push_str(&text[seen..a]);
                    child.push_str(&new);
                    seen = z;
                }
                child.push_str(&text[seen..]);
                out.push((cs(FAMILY), cs(&child)));
                if out.len() == MAX_CHILDREN {
                    return out;
                }
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "indexed_slot_shared_locals.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn children(c: &str) -> Vec<String> {
        variants(&cs(c), &cs("f")).into_iter().map(|(_, b)| b.iter().collect()).collect()
    }

    const BEFORE: &str = "void f(void) {\n    Obj *tab[3];\n    u8 i;\n    u8 sel;\n\n    for (i = 0; i < 3; i++) {\n        u16 *h = make(4);\n        { do { tab[i] = (Obj *)h; } while (0); }\n        tab[i]->x = i;\n        tab[i]->y = 2;\n    }\n    sel = 0;\n    if (key()) {\n        if (--tab[sel]->n == 0)\n            tab[sel]->n = 9;\n        sel++;\n        tab[sel]->n = 1;\n    }\n}\n";

    #[test]
    fn two_blocks_share_the_slot() {
        let got = children(BEFORE);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0], "void f(void) {\n    Obj **__slot; u32 __offset;\n    Obj *tab[3];\n    u8 i;\n    u8 sel;\n\n    for (i = 0; i < 3; i++) {\n        u16 *h = make(4);\n        { do { __offset = i << 2; __slot = (Obj **)((u8 *)tab + __offset); *__slot = (Obj *)h; } while (0); }\n        (*__slot)->x = i;\n        (*__slot)->y = 2;\n    }\n    sel = 0;\n    if (key()) {\n        __slot = &tab[(u8)(__offset = sel)]; if (--(*__slot)->n == 0)\n            (*__slot)->n = 9;\n        sel++;\n        tab[sel]->n = 1;\n    }\n}\n");
    }

    #[test]
    fn one_block_or_a_table_of_values_refuses() {
        assert!(children(&BEFORE.replace("tab[sel]", "tab[0]")).is_empty());
        assert!(children(&BEFORE.replace("Obj *tab[3];", "Obj tab[3];")).is_empty());
    }
}
