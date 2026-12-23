//! Rust-only repair: a dead first statement `L = (s32)(p + K);` that gives an address passed to several calls its
//! value number at the top of the function, written into an integer local `L` the function already has (one whose
//! first mention is a plain assignment and whose address is never taken), together with the fold of each block-local
//! copy `T v; v = e; w = v;` into `w = e;` (every later `v` read as `w`), which pays for the slot the frame would
//! otherwise grow by.
//!
//! IDO 7.1 -O2's uopt numbers values in the order they first appear in the C and hands out the spill slots of
//! call-crossing temporaries in that order. An address first written late (`arg0 + 0x9C`, in the second of two calls)
//! spills below the ones the first call made; the dead assignment is eliminated but its number stays. A fresh local
//! does not work: uopt drops a local nothing else names, number and all. Case: an N64 flight game's model loader
//! (IDO 7.1 -O2 -mips2): spill slots 0x38 for the target's 0x44; each edit alone 2 -> 7, both together 2 -> 0.
//!
//! Rule capability considered: the new `declare` key can put a line at the head of the body, but the line has to name
//! a local chosen by a property of the whole body (its first mention a write, never `&L`), which no pattern can carry
//! from the declarations across the braces to its first use; and the copy fold renames every later use of `v`. Both
//! edits only help together, which a rule's sites can only require of matches of one shape.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{group, re, re_m, span, Edit};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "early_dead_address_assignment",
    families: &["early_dead_address_assignment"],
    needs: &["source", "name"],
    order: 96,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "early_dead_address_assignment";
const MAX_CHILDREN: usize = 12;

fn s(t: &[char]) -> String {
    t.iter().collect()
}

/// The block-local copies `{ T v; v = e; w = v; ...` folded to `w = e;` with every later `v` (to the block's end) read
/// as `w`, when `w` is not written again in the block and `v`'s address is never taken. Offsets are in `body`.
fn copy_folds(body: &[char]) -> Vec<Edit> {
    let shape = re(&format!(
        r"\{{[ \t]*\r?\n([ \t]*)(?:signed |unsigned )?(?:s8|u8|s16|u16|s32|u32|int|long|short|char|void \*|[A-Za-z_]\w* \*)[ \t]*({IDENT})[ \t]*;[ \t]*\r?\n[ \t]*({IDENT})[ \t]*=(?!=)([^;]*);[ \t]*\r?\n[ \t]*({IDENT})[ \t]*=[ \t]*({IDENT})[ \t]*;[ \t]*\r?\n"
    ));
    let mut out: Vec<Edit> = vec![];
    for m in shape.find_all(body) {
        let (v, v2, w, v3) = (s(group(body, &m, 2)), s(group(body, &m, 3)), s(group(body, &m, 5)), s(group(body, &m, 6)));
        if v != v2 || v != v3 || w == v {
            continue;
        }
        let (start, end) = span(&m, 0);
        // the block's end
        let mut depth = 1i64;
        let mut close = None;
        for (i, &ch) in body.iter().enumerate().skip(start + 1) {
            match ch {
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        close = Some(i);
                        break;
                    }
                }
                _ => {}
            }
        }
        let Some(close) = close else { continue };
        let rest = &body[end..close];
        let mention = re(&format!(r"(?<![\w.>])({v})\b"));
        let later: Vec<(usize, usize)> = mention.find_all(rest).iter().map(|h| span(h, 1)).collect();
        if later.iter().any(|&(a, _)| rest[..a].iter().rev().find(|c| !c.is_whitespace()) == Some(&'&')) {
            continue;
        }
        // `v` is not named after the block, `w` not written in what is left of it
        if mention.search(&body[close..], 0).is_some()
            || re(&format!(r"(?<![\w.>&]){w}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)|(?:\+\+|--)\s*{w}\b|\b{w}\s*(?:\+\+|--)|(?&)\s*{w}\b"))
                .search(rest, 0)
                .is_some()
        {
            continue;
        }
        let indent = s(group(body, &m, 1));
        let value = s(group(body, &m, 4));
        let head = body[start..span(&m, 1).0].to_vec();
        let mut text = head;
        text.extend(cs(&format!("{indent}{w} ={value};\n")));
        out.push((start, end, text));
        out.extend(later.iter().map(|&(a, b)| (end + a, end + b, cs(&w))));
    }
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let (from, to) = (part.opening + 1, part.end.saturating_sub(1));
    let body = &clean[from..to];
    // The leading declarations, and the first line after them.
    let line = re_m(r"^[^\n]*\n");
    let decl_line = re(r"^[ \t]*(?:(?:signed|unsigned|register|volatile)\s+)*[A-Za-z_]\w*[\s*]+[A-Za-z_]\w*\s*(?:\[[^\]\n]*\]\s*)*(?:=[^;\n]*)?(?:,[\s*]*[A-Za-z_]\w*\s*(?:\[[^\]\n]*\]\s*)*(?:=[^;\n]*)?)*;[ \t]*\n");
    let keyword = re(r"^\s*(?:return|goto|if|while|for|do|switch|else)\b");
    let mut head = 0usize;
    let mut decls_end = 0usize;
    for l in line.find_all(body) {
        let (a, b) = span(&l, 0);
        let text = &body[a..b];
        if text.iter().all(|c| c.is_whitespace()) {
            continue;
        }
        if keyword.search(text, 0).is_none() && decl_line.search(text, 0).is_some() {
            decls_end = b;
            continue;
        }
        head = a;
        break;
    }
    if head == 0 || decls_end == 0 {
        return vec![];
    }
    let stmts = &body[head..];
    // Integer locals declared alone at the head (`s32 tmp;`), never address-taken, whose first mention in the
    // statements is a whole-statement assignment.
    let lone = re_m(&format!(r"^[ \t]*(?:signed |unsigned )?(?:s32|u32|int|long|s16|u16|short)[ \t]+({IDENT})[ \t]*;[ \t]*$"));
    let mut locals: Vec<String> = vec![];
    for d in lone.find_all(&body[..decls_end]) {
        let l = s(group(&body[..decls_end], &d, 1));
        let mention = re(&format!(r"(?<![\w.>]){l}\b"));
        let Some(first) = mention.search(stmts, 0) else { continue };
        let (a, b) = span(&first, 0);
        let line_start = stmts[..a].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
        if stmts[line_start..a].iter().any(|c| !c.is_whitespace()) || re(r"^\s*=(?!=)").search(&stmts[b..], 0).is_none() {
            continue;
        }
        if re(&format!(r"(?&)\s*{l}\b")).search(stmts, 0).is_some() {
            continue;
        }
        locals.push(l);
    }
    if locals.is_empty() {
        return vec![];
    }
    // Addresses `p + K` passed whole to at least two calls, by where they are first named (later first).
    let arg = re(&format!(r"(?<=[(,])\s*({IDENT})\s*\+\s*(0[xX][0-9A-Fa-f]+|\d+)\s*(?=[,)])"));
    let call_stmt = re_m(r"^[^\n;]*\b[A-Za-z_]\w*\s*\([^;]*;");
    let mut seen: Vec<(String, usize, usize)> = vec![];
    for c in call_stmt.find_all(stmts) {
        let (a, b) = span(&c, 0);
        let mut here: Vec<String> = vec![];
        for h in arg.find_all(&stmts[a..b]) {
            let text = format!("{} + {}", s(group(&stmts[a..b], &h, 1)), s(group(&stmts[a..b], &h, 2)));
            if here.contains(&text) {
                continue;
            }
            here.push(text.clone());
            match seen.iter_mut().find(|e| e.0 == text) {
                Some(e) => e.2 += 1,
                None => seen.push((text, a, 1)),
            }
        }
    }
    let mut addresses: Vec<(String, usize)> = seen.into_iter().filter(|e| e.2 >= 2).map(|e| (e.0, e.1)).collect();
    addresses.sort_by_key(|e| std::cmp::Reverse(e.1));
    let folds = copy_folds(body);
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    for (address, _) in &addresses {
        for l in &locals {
            let indent: String = stmts.iter().take_while(|&&c| c == ' ' || c == '\t').collect();
            let line = cs(&format!("{indent}{l} = (s32)({address});\n"));
            let mut sets: Vec<Vec<Edit>> = vec![];
            if !folds.is_empty() {
                sets.push(folds.clone());
            }
            sets.push(vec![]);
            for set in sets {
                let mut edits: Vec<Edit> = set.iter().map(|(a, b, t)| (from + a, from + b, t.clone())).collect();
                edits.push((from + head, from + head, line.clone()));
                edits.sort_by_key(|e| (e.0, e.1));
                out.push((cs(FAMILY), edit(source, &edits)));
                if out.len() >= MAX_CHILDREN {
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
        "early_dead_address_assignment.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| s(&t)).collect()
    }

    const SRC: &str = "void f(u8 *a) {\n    s32 x;\n    s32 y;\n    s32 tmp;\n\n    g(a, a + 0x10, 1);\n    tmp = k;\n    if (tmp != 0) {\n        s32 c;\n        c = h(2);\n        x = c;\n        g(a, a + 0x9C, c);\n        g(a, a + 0x9C, &y, x);\n    }\n}\n";

    #[test]
    fn a_late_address_is_named_first_in_a_local_written_before_it_is_read() {
        let got = run(SRC);
        assert!(got.iter().any(|c| c
            == "void f(u8 *a) {\n    s32 x;\n    s32 y;\n    s32 tmp;\n\n    tmp = (s32)(a + 0x9C);\n    g(a, a + 0x10, 1);\n    tmp = k;\n    if (tmp != 0) {\n        x = h(2);\n        g(a, a + 0x9C, x);\n        g(a, a + 0x9C, &y, x);\n    }\n}\n"), "{got:?}");
        // the dead assignment alone too; `x` (first named by an assignment) may serve, `y` (its address taken) not
        assert!(got.iter().any(|c| c.contains("tmp = (s32)(a + 0x9C);\n") && c.contains("s32 c;")));
        assert!(!got.iter().any(|c| c.contains("y = (s32)")));
        // `a + 0x10` is passed to only one call
        assert!(!got.iter().any(|c| c.contains("0x10);\n")));
    }

    #[test]
    fn no_child_without_a_reusable_local_or_a_repeated_address() {
        assert!(run(&SRC.replace("    tmp = k;\n    if (tmp != 0)", "    if (k != 0)").replace("        x = c;\n", "")
            .replace("&y, x", "&y, &x"))
            .is_empty());
        assert!(run(&SRC.replace("g(a, a + 0x9C, &y, x)", "g(a, a + 0x98, &y, x)")).is_empty());
    }
}
