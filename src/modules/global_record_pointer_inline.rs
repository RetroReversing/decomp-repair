//! Rust-only repair: a pointer local that only names a global record, written as the global at every use.
//!
//! ```text
//! struct R *b;                  ->
//! b = &G;                       ->
//! if (b->x == 1) f((void *) b); ->   if (G.x == 1) f((void *) &G);
//! ```
//!
//! IDO -O2 keeps such a local in a saved register (`$s0`, a bigger frame) where the target holds the address in a
//! caller-saved one and builds it again after each call (an N64 cartridge-handle setter, 14 uses: 3200 -> 0). The
//! local is set once, before every use, never has its address taken and is never stepped. Where its record type is not
//! written as the global's, the uses go through `((T *) &G)`.
use super::escape;
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, re, re_m, slice, Edit};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "global_record_pointer_inline";
const LIMIT: usize = 4;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 1000,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;

fn text(s: &[char]) -> String {
    s.iter().collect()
}

fn squeeze(s: &str) -> String {
    s.split_whitespace().collect()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    // `register T *b;`, `T *b;` with T a name or a record written in place
    let declaration = re_m(r"^[ \t]*(?:register\s+)?((?:struct\s*(?:[A-Za-z_]\w*\s*)?\{[^{}]*\}|(?:struct\s+)?[A-Za-z_]\w*))\s*\*\s*([A-Za-z_]\w*)\s*;[ \t]*\n");
    let mut out = vec![];
    for d in finditer(&declaration, clean, part.opening + 1, part.end) {
        let kind = text(&source[d[2].unwrap()..d[3].unwrap()]);
        let local = text(&clean[d[4].unwrap()..d[5].unwrap()]);
        let l: String = escape(&cs(&local)).iter().collect();
        let set = re_m(&format!(r"^[ \t]*{l}\s*=\s*(?:\(\s*[^()=;]*\)\s*)?&\s*([A-Za-z_]\w*)\s*;[ \t]*\n"));
        let sets = finditer(&set, clean, part.opening + 1, part.end);
        let Some(first) = sets.first() else { continue };
        let written = re(&format!(
            r"(?<![\w.>]){l}\s*(?:(?:[-+*/%&|^]|<<|>>)?=(?!=)|\+\+|--)|(?:\+\+|--)\s*{l}\b|(?<!&)&\s*{l}\b|(?<![\w.>]){l}\s*\["
        ));
        if sets.len() != 1 || finditer(&written, clean, part.opening + 1, part.end).len() != 1 {
            continue;
        }
        let global = text(&clean[first[2].unwrap()..first[3].unwrap()]);
        let uses = finditer(&re(&format!(r"(?<![\w.])(?<!->){l}\b(\s*->)?")), clean, d[1].unwrap(), part.end);
        // every use after the assignment, at the function's own depth or below it
        let after = first[1].unwrap();
        let depth = slice(clean, part.opening, first[0].unwrap()).iter().fold(0i32, |n, &c| n + (c == '{') as i32 - (c == '}') as i32);
        if depth != 1 || uses.iter().any(|u| u[0].unwrap() >= d[1].unwrap() && u[0].unwrap() < first[0].unwrap()) {
            continue;
        }
        // the global's declared type, as written: the same text needs no cast
        let g: String = escape(&cs(&global)).iter().collect();
        let declared = finditer(
            &re(&format!(r"\bextern\s+((?:struct\s*(?:[A-Za-z_]\w*\s*)?\{{[^{{}}]*\}}|(?:struct\s+)?[A-Za-z_]\w*))\s+{g}\s*;")),
            clean,
            0,
            part.opening,
        )
        .first()
        .map(|m| text(&source[m[2].unwrap()..m[3].unwrap()]));
        let same = declared.is_some_and(|t| squeeze(&t) == squeeze(&kind));
        if !same && kind.contains('{') {
            continue;
        }
        let mut edits: Vec<Edit> = vec![(d[0].unwrap(), d[1].unwrap(), vec![]), (first[0].unwrap(), first[1].unwrap(), vec![])];
        for u in uses.iter().filter(|u| u[0].unwrap() >= after) {
            let replacement = match (u[2].is_some(), same) {
                (true, true) => format!("{global}."),
                (false, true) => format!("&{global}"),
                (true, false) => format!("(({kind} *) &{global})->"),
                (false, false) => format!("(({kind} *) &{global})"),
            };
            edits.push((u[0].unwrap(), u[1].unwrap(), cs(&replacement)));
        }
        edits.sort_by_key(|e| e.0);
        out.push((cs(FAMILY), edit(source, &edits)));
        if out.len() == LIMIT {
            break;
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "global_record_pointer_inline.variants" => {
            let v = variants(&super::fmt::text(a[0]), &super::fmt::text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "extern struct { s32 x; } G;\nvoid f(void) {\n  register struct { s32 x; } *b;\n  b = &G;\n  if (b->x == 1) {\n    g((void *) b);\n  }\n  b->x = 2;\n}\n";

    fn children(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f")).iter().map(|(_, t)| text(t)).collect()
    }

    #[test]
    fn writes_the_global_at_every_use() {
        assert_eq!(children(SOURCE), ["extern struct { s32 x; } G;\nvoid f(void) {\n  if (G.x == 1) {\n    g((void *) &G);\n  }\n  G.x = 2;\n}\n"]);
    }

    #[test]
    fn casts_the_address_when_the_global_is_declared_otherwise() {
        let out = children(&SOURCE.replace("extern struct { s32 x; } G;", "extern s32 G;").replace("register struct { s32 x; } *b;", "Rec *b;"));
        assert!(out[0].contains("((Rec *) &G)->x = 2;") && out[0].contains("g((void *) ((Rec *) &G));"), "{out:?}");
    }

    #[test]
    fn leaves_a_pointer_that_moves_or_is_set_twice() {
        for other in ["  b++;\n}\n", "  b = &H;\n}\n", "  g(&b);\n}\n"] {
            assert!(children(&SOURCE.replace("  b->x = 2;\n}\n", other)).is_empty(), "{other}");
        }
    }
}
