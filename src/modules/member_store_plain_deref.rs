//! member_store_plain_deref: a structure member store that the target keeps ahead of a later read of a plain global,
//! written through its address (`*&p->owner = v;`), so the store is no longer a structure reference.
//!
//! KMC GCC 2.7.2 (`-G0 -mips3 -mgp32 -mfp32 -O2 -g`, a 331-instruction N64 menu transition, 60 -> 0): a task record
//! filled `b->owner = arg0; b->count = n; b->index = i; b->sel = gMenuSelected;` came out with the `lw` of
//! `gMenuSelected` scheduled above the `sw` of `owner`, where the target stores `owner` first. sched.c's
//! `true_dependence` treats a MEM_IN_STRUCT_P reference through a varying address and a scalar reference at a fixed
//! address as never conflicting, so the member store and the global load are free to swap; every order of the four
//! statements kept the load first (24 orders, best 60). The same store spelled through its address, `*&b->owner`
//! (or `*(void **)b`), is an INDIRECT_REF of a non-aggregate and not MEM_IN_STRUCT_P: it conflicts with the load and
//! stays ahead of it (0). The reverse rewrite, a cast store that should move after the global read, is
//! `member_store_global_load`.
//!
//! Offered for each run of adjacent member stores through one base pointer (`P->F = V;`, `P->F.G = V;`) in which a
//! later store's value, or the statement right after the run, reads a global declared `extern` in the source or
//! header: one child per store ahead of that read (up to LIMIT) and one with all of them.
//!
//! Each child also comes spelt `*(__typeof__(p->f) *)(void *)&p->f = v;`. The C front end folds `*&p->f`, and
//! `*(T *)&p->f` with the member's own type, back into the member reference, so for a scalar member of a plain
//! struct those children compile to the same in-struct store. A 1071-instruction text-strip renderer (SN GCC 2.7.2
//! `-G0 -mips3 -O2`) wanted vertex members stored ahead of the cursor's write-back (`gVtxCursor++`): `*&v->y` and
//! `*(s16 *)&v->y` changed nothing (1287), the cast through `void *` kept the order (1287 -> 1187, and 1097 with a
//! second store).
use super::integer_repair_support::{view, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m};
use super::{cs, RustRepairMeta};
use std::collections::BTreeSet;

type Text = Vec<char>;
const FAMILY: &str = "member_store_plain_deref";
const LIMIT: usize = 8;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 1000,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

/// Scalar globals: `extern T name;` (no arrays, no functions) in the header or the source.
fn globals(source: &[char], header: &[char]) -> BTreeSet<Text> {
    let mut names = BTreeSet::new();
    let pattern = re_m(&format!(r"^\s*extern\s+([^;()\[\]{{}}=]+?)\b({IDENT})\s*;"));
    for text in [header, source] {
        for m in pattern.find_all(text) {
            names.insert(group(text, &m, 2).to_vec());
        }
    }
    names
}

/// True when `text` reads one of `names` as a plain identifier (not a member, not a call, not its address).
fn reads(text: &[char], names: &BTreeSet<Text>) -> bool {
    re(&format!(r"(?<![\w.>&])({IDENT})\b(?!\s*\()")).find_all(text).iter().any(|m| names.contains(group(text, m, 1)))
}

/// The text of the statement starting at or after `i` (up to its `;`, `{` or `}`).
fn next_statement(clean: &[char], i: usize, hi: usize) -> Text {
    let mut j = i;
    while j < hi && clean[j].is_whitespace() {
        j += 1;
    }
    let mut end = j;
    while end < hi && !";{}".contains(clean[end]) {
        end += 1;
    }
    clean[j..end].to_vec()
}

struct Store {
    start: usize,
    end: usize,
    target: usize,
    base: Text,
    value: Text,
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    if clean.len() != source.len() {
        return vec![];
    }
    let (lo, hi) = (part.opening + 1, part.end.saturating_sub(1));
    let names = globals(source, header);
    if names.is_empty() {
        return vec![];
    }
    let store = re_m(&format!(
        r"^[ \t]*(({IDENT})\s*->\s*{IDENT}(?:\s*\.\s*{IDENT})*)\s*=(?!=)([^;{{}}\n]*);[ \t]*\n"
    ));
    let stores: Vec<Store> = finditer(&store, clean, lo, hi)
        .iter()
        .map(|m| Store {
            start: m[0].unwrap(),
            end: m[1].unwrap(),
            target: m[2].unwrap(),
            base: group(clean, m, 2).to_vec(),
            value: group(clean, m, 3).to_vec(),
        })
        .collect();
    // Runs of adjacent stores through one base.
    let mut runs: Vec<Vec<&Store>> = vec![];
    for s in &stores {
        match runs.last_mut() {
            Some(run) if run.last().unwrap().end == s.start && run[0].base == s.base => run.push(s),
            _ => runs.push(vec![s]),
        }
    }
    let mut picks: Vec<Vec<usize>> = vec![];
    for run in &runs {
        if run.len() < 2 && !reads(&next_statement(clean, run[0].end, hi), &names) {
            continue;
        }
        // The last position whose read of a global the earlier stores must stay ahead of.
        let after = reads(&next_statement(clean, run.last().unwrap().end, hi), &names);
        let last_read = if after { Some(run.len()) } else { run.iter().rposition(|s| reads(&s.value, &names)) };
        let Some(limit) = last_read else { continue };
        let ahead: Vec<usize> =
            run[..limit].iter().filter(|s| !reads(&s.value, &names)).map(|s| s.target).collect();
        for &t in &ahead {
            if picks.len() >= LIMIT {
                break;
            }
            picks.push(vec![t]);
        }
        if ahead.len() > 1 {
            picks.push(ahead);
        }
    }
    let mut out = vec![];
    for pick in picks {
        for typed in [false, true] {
            let mut text = source.to_vec();
            for &t in pick.iter().rev() {
                let Some(s) = stores.iter().find(|s| s.target == t) else { continue };
                // the member reference: from its start to the `=`
                let eq = (t..s.end).find(|&k| clean[k] == '=').unwrap_or(t);
                let member: String = clean[t..eq].iter().collect::<String>().trim_end().to_string();
                if typed {
                    text.splice(t..t + member.chars().count(), cs(&format!("*(__typeof__({member}) *)(void *)&{member}")));
                } else {
                    text.splice(t..t, cs("*&"));
                }
            }
            if text != source && !out.iter().any(|(_, o): &(Text, Text)| *o == text) {
                out.push((cs(FAMILY), text));
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "member_store_plain_deref.variants" => {
            let v = variants(&text(a[0]), &text(a[1]), &text(a[2]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(src: &str, header: &str) -> Vec<String> {
        variants(&cs(src), &cs("f"), &cs(header)).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    const SRC: &str = "extern s32 gSel;\ntypedef struct { void *owner; s32 sel; s32 count; s32 index; } B;\nvoid f(B *b, void *o, s32 n, s32 i) {\n    b->owner = o;\n    b->count = n;\n    b->index = i;\n    b->sel = gSel;\n}\n";

    #[test]
    fn writes_stores_ahead_of_a_global_read_through_their_address() {
        let out = all(SRC, "");
        assert_eq!(out.len(), 8);
        assert!(out[0].contains("    *&b->owner = o;\n    b->count = n;\n"));
        assert!(out[1].contains("    *(__typeof__(b->owner) *)(void *)&b->owner = o;\n    b->count = n;\n"));
        assert!(out[2].contains("    b->owner = o;\n    *&b->count = n;\n"));
        assert!(out[6].contains("    *&b->owner = o;\n    *&b->count = n;\n    *&b->index = i;\n    b->sel = gSel;\n"));
        assert!(out[7].contains("    *(__typeof__(b->owner) *)(void *)&b->owner = o;\n    *(__typeof__(b->count) *)(void *)&b->count = n;\n"));
    }

    #[test]
    fn reads_globals_declared_in_the_header() {
        let src = "void f(B *b, void *o) {\n    b->owner = o;\n    x = gSel;\n}\n";
        assert_eq!(
            all(src, "extern s32 gSel;\n"),
            vec![
                "void f(B *b, void *o) {\n    *&b->owner = o;\n    x = gSel;\n}\n".to_string(),
                "void f(B *b, void *o) {\n    *(__typeof__(b->owner) *)(void *)&b->owner = o;\n    x = gSel;\n}\n".to_string()
            ]
        );
    }

    #[test]
    fn leaves_runs_with_no_global_read() {
        assert!(all("extern s32 gSel;\nvoid f(B *b, void *o, s32 n) {\n    b->owner = o;\n    b->count = n;\n}\n", "").is_empty());
        assert!(all("void f(B *b, void *o) {\n    b->owner = o;\n    b->sel = gSel;\n}\n", "").is_empty());
    }
}
