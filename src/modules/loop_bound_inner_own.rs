//! Rust-only repair: a loop's bound local written again inside the loop (for an inner loop's count) gets a local of its
//! own for that write and the reads after it.
//!
//! ```text
//! L: if (i < n) {                         L: if (i < n) {
//!        n = rec->count;          ->             n_inner = rec->count;
//!        for (j = 0; j < n; j++) ...             for (j = 0; j < n_inner; j++) ...
//!        i++; goto L;                            i++; goto L;
//!    }                                       }
//! ```
//!
//! m2c names a value for the stack slot or register it lived in, so two source variables that shared a slot at
//! different times come out as one local. Here the outer loop's bound and the inner loop's count are one name: the
//! inner write clobbers the bound, the outer test reads the clobbered value on the next pass, and the allocator sees one
//! long web instead of two short ones. The target keeps them apart (the bound at one stack slot, the count at the next),
//! and writing it so is also what the game did (the outer loop runs its own number of passes). In a 2,900-instruction
//! N64 particle renderer (SN GCC 2.8.1) giving the inner count its own local was one of the hand steps of its match
//! (and fixed a real bug: the outer loop ended after the first record's inner count).
//!
//! Read: a loop whose test compares a declared integer local `n` (a `for`/`while` header, an `if` after a label that
//! the body jumps back to, or the first `if` of a `for (;;)`), with a plain `n = expr;` among the statements of its body
//! (not nested deeper) where `expr` does not read `n`, `n` is not stepped in the body, and `n` is read after the write.
//! The write and every read after it in the body go to the new local; its declaration copies `n`'s type. Each such
//! write is offered alone, and all together.
use super::integer_repair_support::{edit, view, IDENT, INTEGER};
use super::pattern_repairs::{close, close_paren, finditer, group, re, re_m, span};
use super::{cs, escape, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "loop_bound_inner_own",
    families: &["loop_bound_inner_own"],
    needs: &["source", "name"],
    order: 61,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "loop_bound_inner_own";
const MAX_SITES: usize = 8;

type Text = Vec<char>;
type Edit = (usize, usize, Text);

fn s(t: &[char]) -> String {
    t.iter().collect()
}

fn word(name: &str) -> crate::pyre::Regex {
    re(&format!(r"(?<![\w.>]){}(?!\w)", s(&escape(&cs(name)))))
}

/// One write to split: the edits that give it (and the reads after it) the new local.
struct Site {
    bound: String,
    edits: Vec<Edit>,
}

/// The `{ ... }` block (opening index, index past the closing brace) of a loop whose test is `cond` at `cond_at`.
fn body_after(clean: &[char], from: usize) -> Option<(usize, usize)> {
    let mut i = from;
    while i < clean.len() && clean[i].is_whitespace() {
        i += 1;
    }
    if clean.get(i) != Some(&'{') {
        return None;
    }
    Some((i, close(clean, i, '{', '}')?))
}

/// Every loop of the function as (test text, body block).
fn loops(clean: &[char], lo: usize, hi: usize) -> Vec<(Text, (usize, usize))> {
    let mut out: Vec<(Text, (usize, usize))> = vec![];
    for m in finditer(&re(r"\b(?:for|while)\s*\("), clean, lo, hi) {
        let open = m[1].unwrap() - 1;
        let Some(after) = close_paren(clean, open) else { continue };
        let Some(block) = body_after(clean, after) else { continue };
        let inside = &clean[open + 1..after - 1];
        // `for (init; test; step)`: the test is the middle part
        let parts: Vec<&[char]> = inside.split(|c| *c == ';').collect();
        let cond = if parts.len() == 3 { parts[1] } else { inside };
        out.push((cond.to_vec(), block));
    }
    for m in finditer(&re(r"\bif\s*\("), clean, lo, hi) {
        let open = m[1].unwrap() - 1;
        let Some(after) = close_paren(clean, open) else { continue };
        let Some(block) = body_after(clean, after) else { continue };
        // a loop only when a label before it is jumped back to, or it opens a `for (;;)`
        let before = &clean[lo..m[0].unwrap()];
        let trimmed: Text = {
            let mut end = before.len();
            while end > 0 && before[end - 1].is_whitespace() {
                end -= 1;
            }
            before[..end].to_vec()
        };
        let back = if trimmed.last() == Some(&':') {
            let mut b = trimmed.len() - 1;
            while b > 0 && (trimmed[b - 1].is_alphanumeric() || trimmed[b - 1] == '_') {
                b -= 1;
            }
            let label = s(&trimmed[b..trimmed.len() - 1]);
            !label.is_empty() && word(&label).search(&clean[block.0..block.1], 0).is_some()
        } else {
            let t = s(&trimmed);
            t.ends_with('{') && re(r"for\s*\(\s*;\s*;\s*\)\s*\{$").search(&cs(&t), 0).is_some()
        };
        if back {
            out.push((clean[open + 1..after - 1].to_vec(), block));
        }
    }
    out
}

/// The locals the loop test compares: `x < n`, `n <= x`, ... (the right operand of one comparison, or the left of another).
fn compared(cond: &[char]) -> Vec<String> {
    let mut found: Vec<String> = vec![];
    let right = re(&format!(r"(?:<=|>=|<|>)\s*({IDENT})\b"));
    let left = re(&format!(r"\b({IDENT})\s*(?:<=|>=|<|>)"));
    for r in [right, left] {
        for m in finditer(&r, cond, 0, cond.len()) {
            let name = s(group(cond, &m, 1));
            if !found.contains(&name) {
                found.push(name);
            }
        }
    }
    found
}

/// The type of local `n` read from its declaration (`s32 a, n = 0;`, `u16 n;`), `None` for a pointer, array or no declaration.
fn type_of(clean: &[char], lo: usize, hi: usize, n: &str) -> Option<String> {
    let e = s(&escape(&cs(n)));
    let decl = re(&format!(r"(?<![\w])({INTEGER})\s+((?:[^;(){{}}*\[\]]*,\s*)?){e}\s*(?:;|=[^;]*;|,)"));
    let m = finditer(&decl, clean, lo, hi).into_iter().next()?;
    Some(s(group(clean, &m, 1)))
}

fn sites(part: &super::integer_repair_support::View) -> Vec<Site> {
    let clean = &part.clean;
    let (lo, hi) = (part.opening + 1, part.end);
    let mut out: Vec<Site> = vec![];
    for (cond, (bo, be)) in loops(clean, lo, hi) {
        for n in compared(&cond) {
            let Some(ty) = type_of(clean, lo, hi, &n) else { continue };
            let e = s(&escape(&cs(&n)));
            let assign = re_m(&format!(r"^[ \t]*({e})[ \t]*=[ \t]*([^=;][^;]*);"));
            let step = re(&format!(r"(?<![\w.>]){e}\s*(?:\+\+|--|[-+*/|&^]=)|(?:\+\+|--)\s*{e}\b|(?&)\s*{e}\b"));
            if step.search(&clean[bo..be], 0).is_some() {
                continue;
            }
            let reads = word(&n);
            for m in finditer(&assign, clean, bo + 1, be - 1) {
                let (a, b) = (m[0].unwrap(), m[1].unwrap());
                // a statement of the body itself, not of something nested in it
                let depth = clean[bo + 1..a].iter().fold(0i64, |d, c| d + (*c == '{') as i64 - (*c == '}') as i64);
                if depth != 0 {
                    continue;
                }
                let rhs = group(clean, &m, 2);
                if reads.search(rhs, 0).is_some() {
                    continue;
                }
                let later: Vec<_> = finditer(&reads, clean, b, be - 1);
                if later.is_empty() {
                    continue;
                }
                let fresh = {
                    let mut k = 0;
                    loop {
                        let cand = if k == 0 { format!("{n}_inner") } else { format!("{n}_inner{}", k + 1) };
                        if word(&cand).search(clean, 0).is_none() && !out.iter().any(|o: &Site| o.edits.iter().any(|e| s(&e.2).contains(&cand))) {
                            break cand;
                        }
                        k += 1;
                    }
                };
                let target = span(&m, 1);
                let mut edits: Vec<Edit> = vec![(target.0, target.1, cs(&fresh))];
                for r in &later {
                    edits.push((r[0].unwrap(), r[1].unwrap(), cs(&fresh)));
                }
                // the declaration right after the bound's own (the frame lays locals out in declaration order), else at the head
                let own = re_m(&format!(r"^([ \t]*){INTEGER}[ \t]+{e}[ \t]*;")).search(&clean[lo..hi], 0);
                match own {
                    Some(d) => {
                        let at = lo + d[1].unwrap();
                        let indent = s(&clean[lo + d[2].unwrap()..lo + d[3].unwrap()]);
                        edits.push((at, at, cs(&format!("\n{indent}{ty} {fresh};"))));
                    }
                    None => edits.push((part.opening + 1, part.opening + 1, cs(&format!("\n    {ty} {fresh};")))),
                }
                out.push(Site { bound: n.clone(), edits });
            }
        }
    }
    out
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let found = sites(&part);
    let mut out: Vec<(Text, Text)> = vec![];
    for site in found.iter().take(MAX_SITES) {
        let _ = &site.bound;
        out.push((cs(FAMILY), edit(source, &site.edits)));
    }
    if found.len() > 1 {
        // one declaration each, one new name each: the sites do not overlap (their reads sit in distinct bodies)
        let all: Vec<Edit> = found.iter().take(MAX_SITES).flat_map(|f| f.edits.iter().cloned()).collect();
        let text = edit(source, &all);
        if !out.iter().any(|(_, t)| *t == text) {
            out.push((cs(FAMILY), text));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "loop_bound_inner_own.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "void f(s32 *rec, s32 k) {\n    u16 n;\n    u32 i;\n    s32 j;\n    i = 0;\n    n = 3;\nloop_1:\n    if (i < n) {\n        n = rec[i];\n        for (j = 0; j < n; j++) {\n            g(j);\n        }\n        i += 1;\n        goto loop_1;\n    }\n}\n";

    #[test]
    fn gives_the_inner_count_its_own_local() {
        let res = variants(&cs(SRC), &cs("f"));
        assert_eq!(res.len(), 1, "{res:?}");
        let t = s(&res[0].1);
        assert!(t.contains("u16 n;\n    u16 n_inner;\n    u32 i;"), "{t}");
        assert!(t.contains("n_inner = rec[i];"), "{t}");
        assert!(t.contains("j < n_inner"), "{t}");
        assert!(t.contains("if (i < n) {"), "{t}");
        assert!(t.contains("n = 3;"), "{t}");
    }

    #[test]
    fn reads_a_for_header_and_a_for_forever() {
        let src = SRC.replace("loop_1:\n    if (i < n) {", "for (;;) {\n    if (i < n) {").replace("        goto loop_1;\n    }\n}", "        continue;\n    }\n    break;\n    }\n}");
        let res = variants(&cs(&src), &cs("f"));
        assert_eq!(res.len(), 1, "{res:?}");
        let w = SRC.replace("loop_1:\n    if (i < n) {", "while (i < n) {").replace("        goto loop_1;\n", "");
        assert_eq!(variants(&cs(&w), &cs("f")).len(), 1);
    }

    #[test]
    fn leaves_a_counter_a_nested_write_and_an_unread_write() {
        let counter = SRC.replace("i += 1;", "n += 1;");
        assert!(variants(&cs(&counter), &cs("f")).is_empty());
        let nested = SRC.replace("        n = rec[i];\n", "        if (k) {\n            n = rec[i];\n        }\n");
        assert!(variants(&cs(&nested), &cs("f")).is_empty());
        let unread = SRC.replace("j < n;", "j < k;");
        assert!(variants(&cs(&unread), &cs("f")).is_empty());
        let selfread = SRC.replace("n = rec[i];", "n = n + 1;");
        assert!(variants(&cs(&selfread), &cs("f")).is_empty());
    }
}
