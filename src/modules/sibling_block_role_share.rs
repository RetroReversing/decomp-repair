//! Rust-only repair: two sibling blocks whose own locals take the same values (`s16 ta; .. ta = rec[i].a;` in one
//! loop, `s16 a; .. a = rec[i].a;` in a later one), written as one set of function-level locals that both blocks use,
//! every such pair at once.
//!
//! ```text
//! for (..) { if (k2 < k) {            s16 ta; s16 tb; PVtx *tp;
//!     s16 ta; PVtx *tp; s16 tb;       for (..) { if (k2 < k) {
//!     ta = rec[i].a; ..                   ta = rec[i].a; ..
//! } }                          ->     } }
//! for (..) {                          for (..) {
//!     s16 a; PVtx *p; s16 b;              ta = rec[i].a;
//!     a = rec[i].a; ..                    tp = rec[i].vtx; ..
//! ```
//!
//! On a 643-instruction particle renderer (SN GCC 2.7.2 `-G0 -mips3 -O2`, N64) the record sort's swap temporaries and
//! the draw loop's per-record locals were separate block locals; as the same three function-level locals the
//! allocator's choices in both loops come out as the target has them: 2040 -> 1975 (two pairs only: 1990), and on the
//! same function after a longer chain 1565 -> 1480 (all three) and 1455 (the pointer pair left out). One pair
//! at a time (`sibling_block_locals`' `block_local_merge`) scored 2040 and 2045, no better, so a greedy chain never
//! reached the shared set: this family proposes every pair together, and each set with one pair left out.
//! Hypothesis: a local shared by two loops is one global pseudo with two live ranges, so global-alloc colours both
//! loops' values together and their priority (two sets, longer range) changes which hard register each one gets.
//!
//! The rewrite is the same program: each local is declared at the head of its block without an initializer, and its
//! first use in its block is an assignment at the block's own level (`x = E;` after `;`, `{` or `}`), so neither
//! block reads a value the other left behind. The two blocks never overlap, nothing takes either local's address, and
//! the shared name appears nowhere else in the function.

use super::cs;
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{re, Edit};
use super::RustRepairMeta;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "sibling_block_role_share",
    families: &["sibling_block_role_share"],
    needs: &["source", "name"],
    order: 97,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "sibling_block_role_share";
const LIMIT: usize = 8;
const NOT_TYPES: [&str; 12] = ["return", "goto", "else", "case", "do", "break", "continue", "typedef", "extern", "static", "sizeof", "register"];

type Text = Vec<char>;

fn s(t: &[char]) -> String {
    t.iter().collect()
}

fn ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// Where `word` stands as a whole identifier in `text[lo..hi]`, not as a member (`.word`, `->word`).
fn uses(text: &[char], lo: usize, hi: usize, word: &[char]) -> Vec<usize> {
    let mut out = vec![];
    let n = word.len();
    let mut i = lo;
    while i + n <= hi {
        if &text[i..i + n] == word
            && (i == 0 || !ident_char(text[i - 1]))
            && (i + n >= text.len() || !ident_char(text[i + n]))
        {
            let mut j = i;
            while j > 0 && text[j - 1].is_whitespace() {
                j -= 1;
            }
            let member = j > 0 && (text[j - 1] == '.' || (text[j - 1] == '>' && j > 1 && text[j - 2] == '-'));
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

#[derive(Clone)]
struct Local {
    name: Text,
    ty: Text,
    /// The declaration line, from its start to after its newline.
    line: (usize, usize),
    block: (usize, usize),
    /// The right-hand side of the block's first assignment to it.
    value: Text,
}

/// Every `{ .. }` in `clean[lo..hi]`, as (opening, closing).
fn blocks(clean: &[char], lo: usize, hi: usize) -> Vec<(usize, usize)> {
    let mut stack = vec![];
    let mut out = vec![];
    for i in lo..hi {
        match clean[i] {
            '{' => stack.push(i),
            '}' => {
                if let Some(o) = stack.pop() {
                    out.push((o, i));
                }
            }
            _ => {}
        }
    }
    out.sort();
    out
}

/// The plain declarations (`T name;`, `T *name;`, one name, no initializer) at the head of the block opening at
/// `open`, with the end of the last one (or of the opening line).
fn head(clean: &[char], open: usize, close: usize) -> (Vec<(Text, Text, (usize, usize))>, usize) {
    let decl = re(r"\s*((?:(?:unsigned|signed|const|volatile|struct|union)\s+)*[A-Za-z_]\w*)\s*(\**)\s*([A-Za-z_]\w*(?:\s*,\s*\**\s*[A-Za-z_]\w*)*)\s*;[ \t]*\Z");
    let mut out = vec![];
    let mut at = match clean[open..close].iter().position(|&c| c == '\n') {
        Some(p) => open + p + 1,
        None => return (out, open + 1),
    };
    let mut after = at;
    while at < close {
        let end = match clean[at..close].iter().position(|&c| c == '\n') {
            Some(p) => at + p,
            None => break,
        };
        let line = &clean[at..end];
        if line.iter().all(|c| c.is_whitespace()) {
            at = end + 1;
            continue;
        }
        let Some(m) = decl.match_at(line, 0) else { break };
        let base = line[m[2].unwrap()..m[3].unwrap()].to_vec();
        if NOT_TYPES.contains(&s(&base).as_str()) || base.iter().collect::<String>().split_whitespace().any(|w| NOT_TYPES.contains(&w)) {
            break;
        }
        let mut ty = base;
        let stars = &line[m[4].unwrap()..m[5].unwrap()];
        if !stars.is_empty() {
            ty.push(' ');
            ty.extend_from_slice(stars);
        }
        // `T a, b;` counts toward the head's end; only its names are kept, as declarations no pair can take
        let names: String = line[m[6].unwrap()..m[7].unwrap()].iter().collect();
        for n in names.split(',') {
            let n = n.trim().trim_start_matches('*').trim();
            let lone = !names.contains(',');
            out.push((cs(n), if lone { ty.clone() } else { vec![] }, (at, end + 1)));
        }
        at = end + 1;
        after = at;
    }
    (out, after)
}

/// The block's first use of `name` after its head, when it is an assignment at the block's own level: its value.
fn first_value(clean: &[char], from: usize, close: usize, name: &[char]) -> Option<Text> {
    let first = *uses(clean, from, close, name).first()?;
    // at the block's own level, or as the first statement of a `do { .. } while (0)` fence there
    let mut open: Vec<usize> = vec![];
    for i in from..first {
        match clean[i] {
            '{' => open.push(i),
            '}' => {
                open.pop()?;
            }
            _ => {}
        }
    }
    match open.as_slice() {
        [] => {}
        [brace] => {
            let mut b = *brace;
            while b > from && clean[b - 1].is_whitespace() {
                b -= 1;
            }
            let fence = b >= from + 2 && clean[b - 2..b] == ['d', 'o'] && (b - 2 == from || !ident_char(clean[b - 3]));
            if !fence || clean[brace + 1..first].iter().any(|c| !c.is_whitespace()) {
                return None;
            }
        }
        _ => return None,
    }
    let mut j = first;
    while j > from && clean[j - 1].is_whitespace() {
        j -= 1;
    }
    if j > from && ![';', '{', '}'].contains(&clean[j - 1]) {
        return None;
    }
    let mut k = first + name.len();
    while k < close && clean[k].is_whitespace() {
        k += 1;
    }
    if k + 1 >= close || clean[k] != '=' || clean[k + 1] == '=' {
        return None;
    }
    let end = k + clean[k..close].iter().position(|&c| c == ';')?;
    let value: String = clean[k + 1..end].iter().collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ");
    if value.is_empty() || value.contains('{') || value.contains('}') {
        return None;
    }
    Some(cs(&value))
}

fn taken(clean: &[char], lo: usize, hi: usize, name: &[char]) -> bool {
    uses(clean, lo, hi, name).into_iter().any(|at| {
        let mut j = at;
        while j > lo && clean[j - 1].is_whitespace() {
            j -= 1;
        }
        j > lo && clean[j - 1] == '&' && !(j > lo + 1 && clean[j - 2] == '&')
    })
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = part.clean.clone();
    let Some(closing) = clean[..part.end.min(clean.len())].iter().rposition(|&c| c == '}') else { return vec![] };
    let (lo, hi) = (part.opening + 1, closing);
    let (top, top_end) = head(&clean, part.opening, closing);
    let mut locals: Vec<Local> = vec![];
    for (open, close) in blocks(&clean, lo, hi) {
        let (decls, after) = head(&clean, open, close);
        for (n, ty, line) in decls {
            if ty.is_empty() || taken(&clean, lo, hi, &n) {
                continue;
            }
            let Some(value) = first_value(&clean, after, close, &n) else { continue };
            locals.push(Local { name: n, ty, line, block: (open, close), value });
        }
    }
    let disjoint = |a: (usize, usize), b: (usize, usize)| a.1 < b.0 || b.1 < a.0;
    let mut out: Vec<Text> = vec![];
    let mut pairs_of: Vec<((usize, usize), (usize, usize))> = vec![];
    for a in &locals {
        for b in &locals {
            if a.block.1 < b.block.0 && !pairs_of.contains(&(a.block, b.block)) {
                pairs_of.push((a.block, b.block));
            }
        }
    }
    for (ba, bb) in pairs_of {
        let mut pairs: Vec<(&Local, &Local)> = vec![];
        for a in locals.iter().filter(|l| l.block == ba) {
            let Some(b) = locals
                .iter()
                .filter(|l| l.block == bb && l.ty == a.ty && l.value == a.value)
                .find(|l| !pairs.iter().any(|(_, q)| q.name == l.name))
            else {
                continue;
            };
            if pairs.iter().any(|(p, _)| p.name == a.name) {
                continue;
            }
            // the shared name is the first block's: nowhere else in the function but these two blocks
            let elsewhere = uses(&clean, lo, hi, &a.name)
                .into_iter()
                .any(|at| !(ba.0 <= at && at <= ba.1) && !(bb.0 <= at && at <= bb.1 && b.name == a.name));
            if elsewhere || top.iter().any(|(n, _, _)| *n == a.name) {
                continue;
            }
            if locals.iter().any(|l| l.name == a.name && l.block != ba && l.block != bb && !disjoint(l.block, ba)) {
                continue;
            }
            pairs.push((a, b));
        }
        if pairs.len() < 2 {
            continue;
        }
        let mut sets: Vec<Vec<usize>> = vec![(0..pairs.len()).collect()];
        if pairs.len() > 2 {
            for skip in 0..pairs.len() {
                sets.push((0..pairs.len()).filter(|&i| i != skip).collect());
            }
        }
        for set in sets {
            let mut edits: Vec<Edit> = vec![];
            let mut decls: Text = vec![];
            for &i in &set {
                let (a, b) = pairs[i];
                edits.push((a.line.0, a.line.1, vec![]));
                edits.push((b.line.0, b.line.1, vec![]));
                decls.extend(cs("    "));
                decls.extend_from_slice(&a.ty);
                if !a.ty.ends_with(&['*']) {
                    decls.push(' ');
                }
                decls.extend_from_slice(&a.name);
                decls.extend(cs(";\n"));
                if b.name != a.name {
                    for at in uses(&clean, b.line.1, bb.1, &b.name) {
                        edits.push((at, at + b.name.len(), a.name.clone()));
                    }
                }
            }
            edits.push((top_end, top_end, decls));
            out.push(edit(source, &edits));
        }
    }
    let mut seen: Vec<Text> = vec![];
    out.into_iter()
        .filter(|t| t.as_slice() != source && !seen.contains(t) && {
            seen.push(t.clone());
            true
        })
        .take(LIMIT)
        .map(|t| (cs(FAMILY), t))
        .collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "sibling_block_role_share.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kids(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| s(&t)).collect()
    }

    const SRC: &str = "void f(void) {\n    s32 i;\n    s32 k;\n\n    for (i = 0; i < n; i++) {\n        if (k < 0) {\n            s16 ta;\n            Vtx *tp;\n            s16 tb;\n            ta = rec[i].a;\n            tp = rec[i].vtx;\n            tb = rec[i].b;\n            rec[0].a = ta;\n            rec[0].vtx = tp;\n            rec[0].b = tb;\n        }\n    }\n    for (i = 0; i < n; i++) {\n        s16 a;\n        Vtx *p;\n        s16 b;\n        a = rec[i].a;\n        p = rec[i].vtx;\n        b = rec[i].b;\n        load(a, b);\n        draw(p->x);\n    }\n}\n";

    #[test]
    fn shares_every_pair_that_takes_the_same_value() {
        let k = kids(SRC);
        let want = "void f(void) {\n    s32 i;\n    s32 k;\n    s16 ta;\n    Vtx *tp;\n    s16 tb;\n\n    for (i = 0; i < n; i++) {\n        if (k < 0) {\n            ta = rec[i].a;\n            tp = rec[i].vtx;\n            tb = rec[i].b;\n            rec[0].a = ta;\n            rec[0].vtx = tp;\n            rec[0].b = tb;\n        }\n    }\n    for (i = 0; i < n; i++) {\n        ta = rec[i].a;\n        tp = rec[i].vtx;\n        tb = rec[i].b;\n        load(ta, tb);\n        draw(tp->x);\n    }\n}\n";
        assert_eq!(k[0], want, "{k:#?}");
        // and each set with one pair left out
        assert_eq!(k.len(), 4, "{k:#?}");
        assert!(k[1].contains("        s16 a;\n") && !k[1].contains("        Vtx *p;\n"), "{k:#?}");
    }

    #[test]
    fn declines_a_read_before_the_block_sets_it() {
        let src = SRC.replace("        a = rec[i].a;\n        p = rec[i].vtx;\n", "        if (n) a = rec[i].a;\n        p = rec[i].vtx;\n");
        let k = kids(&src);
        // only two pairs are left (vtx, b): one child
        assert_eq!(k.len(), 1, "{k:#?}");
        assert!(k[0].contains("        s16 a;\n"), "{k:#?}");
    }

    #[test]
    fn declares_after_a_head_with_several_names_on_a_line() {
        let k = kids(&SRC.replace("    s32 i;\n    s32 k;\n", "    s32 i, k;\n"));
        assert!(k[0].starts_with("void f(void) {\n    s32 i, k;\n    s16 ta;\n    Vtx *tp;\n    s16 tb;\n\n"), "{k:#?}");
    }

    #[test]
    fn reads_the_first_assignment_inside_a_do_while_fence() {
        let src = SRC.replace("        b = rec[i].b;\n", "        do { b = rec[i].b; } while (0);\n");
        let k = kids(&src);
        assert!(k[0].contains("        do { tb = rec[i].b; } while (0);\n        load(ta, tb);\n"), "{k:#?}");
        // a fence after other statements is not the block's first use
        let src = SRC.replace("        b = rec[i].b;\n", "        do { load(0, 0); b = rec[i].b; } while (0);\n");
        assert!(kids(&src)[0].contains("        s16 b;\n"), "{:#?}", kids(&src));
    }

    #[test]
    fn declines_a_shared_name_used_elsewhere_and_a_taken_address() {
        let src = SRC.replace("    s32 k;\n\n", "    s32 k;\n\n    tb = 0;\n").replace("        draw(p->x);\n", "        draw(&p);\n");
        assert!(kids(&src).is_empty(), "{:#?}", kids(&src));
    }

    #[test]
    fn needs_two_pairs_and_the_same_values() {
        let src = SRC.replace("        p = rec[i].vtx;\n        b = rec[i].b;\n", "        p = rec[i + 1].vtx;\n        b = rec[i].a;\n");
        // b's value is rec[i].a like ta, but `a` already pairs with ta, so only one pair is left
        assert!(kids(&src).is_empty(), "{:#?}", kids(&src));
    }
}
