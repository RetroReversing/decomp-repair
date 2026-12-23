//! Rust-only repair: a pointer walked from a literal address beside a loop's counter, written as the array the game
//! declared there, indexed by the counter.
//!
//! ```text
//! p = (void **)0x03004BC0;                 extern void *D_03004BC0[];
//! i = 0;                                   i = 0;
//! do { x = *p; ...                   ->    do { x = D_03004BC0[i]; ...
//!     p += 1; i++;                             i++;
//! } while (i < n);                         } while (i < n);
//! ```
//!
//! GCC makes the walking pointer from the index itself, and sets it up where it hoists the loop's other invariants. The
//! draft's own pointer is set where the C sets it, which moves the pool loads and the registers. Both halves are
//! needed: on a 60-instruction GBA function (old_agbcc -mthumb-interwork -O2) the walk over the symbol stayed at 225,
//! the subscript of the literal gave 795, and the declared array 0. `global_cursor_array_index` does this for a cursor
//! that starts at a declared scalar.
//!
//! Why no JSON rule: the pointer must equal `&array[i]` at every read, which takes the counts of both locals' writes
//! and the loops around them. Here: the pointer is set once, to the literal, and stepped once; the counter's only other
//! writes before the loop's end set it to 0, one of them on every path to the loop; the two steps stand side by side in
//! the loop's own block; the pointer is only read (`*p`, `p->m`) in the loop above its step; and no loop that can run twice holds the
//! loop, nor a `goto` the function.
use super::integer_repair_support::{dominates, edit, view, IDENT};
use super::pattern_repairs::{close, finditer, group, re, Edit};
use super::{cs, escape, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "literal_cursor_array_index",
    families: &["literal_cursor_array_index"],
    needs: &["source", "name"],
    order: 62,
    lanes: &["draft", "beam", "local"],
    archs: &["arm", "thumb"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "literal_cursor_array_index";
type Text = Vec<char>;

fn s(t: &[char]) -> String {
    t.iter().collect()
}

/// Every write of `name`, and its address taken.
fn writes(body: &[char], name: &str) -> Vec<usize> {
    let n = s(&escape(&cs(name)));
    let pattern = re(&format!(
        r"(?<![\w.>*]){n}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)|(?:\+\+|--)\s*{n}\b|(?<![\w.>]){n}\s*(?:\+\+|--)|(?<!&)&\s*{n}\b"
    ));
    finditer(&pattern, body, 0, body.len()).iter().map(|m| m[0].unwrap()).collect()
}

/// The one step of `name` by one, as a statement: its span with the `;`.
fn step(body: &[char], name: &str) -> Option<(usize, usize)> {
    let n = s(&escape(&cs(name)));
    let pattern = re(&format!(r"(?<=[;{{}}])\s*(?:{n}\s*\+=\s*(?:1|0x1)\s*|{n}\s*\+\+\s*|\+\+\s*{n}\s*|{n}\s*=\s*{n}\s*\+\s*1\s*);"));
    match &finditer(&pattern, body, 0, body.len())[..] {
        [one] => {
            let from = one[0].unwrap();
            Some((from + body[from..].iter().take_while(|c| c.is_whitespace()).count(), one[1].unwrap()))
        }
        _ => None,
    }
}

/// The blocks around `at`, innermost first: the index of each `{`, its end, and whether it is a loop that can run twice.
fn around(body: &[char], at: usize) -> Vec<(usize, usize, bool)> {
    let mut open = vec![];
    for (i, &c) in body[..at].iter().enumerate() {
        match c {
            '{' => open.push(i),
            '}' => {
                open.pop();
            }
            _ => {}
        }
    }
    let once = re(r"\s*while\s*\(\s*0\s*\)\s*;");
    open.into_iter()
        .rev()
        .filter_map(|brace| {
            let end = close(body, brace, '{', '}')?;
            let head = &body[..brace];
            let looping = if re(r"\bdo\s*\Z").search(head, 0).is_some() {
                once.match_at(body, end).is_none()
            } else {
                // `for (..) {` and `while (..) {`, from the statement's own start
                let mut from = brace;
                let mut depth = 0;
                while from > 0 && !(depth == 0 && matches!(body[from - 1], ';' | '{' | '}')) {
                    from -= 1;
                    depth += (body[from] == ')') as i32 - (body[from] == '(') as i32;
                }
                re(r"\b(?:for|while)\s*\(").search(&body[from..brace], 0).is_some()
            };
            Some((brace, end, looping))
        })
        .collect()
}

/// A statement's span with the braces around it alone.
fn widened(body: &[char], mut from: usize, mut to: usize) -> (usize, usize) {
    let before = |i: usize| body[..i].iter().rposition(|c| !c.is_whitespace());
    while let (Some(open), Some(shut)) = (before(from), body[to..].iter().position(|c| !c.is_whitespace()).map(|i| to + i)) {
        let own = before(open).is_none_or(|i| matches!(body[i], ';' | '{' | '}'));
        if body[open] != '{' || body[shut] != '}' || !own {
            break;
        }
        (from, to) = (open, shut + 1);
    }
    (from, to)
}

/// The edits that index the array by a counter, and the `extern` they need.
fn plan(clean: &[char], base: usize, body: &[char], set: &[Option<usize>]) -> Option<(Vec<Edit>, String)> {
    let cursor = s(group(body, set, 1));
    let address = i64::from_str_radix(&s(group(body, set, 3)), 16).ok()?;
    if !matches!(address >> 24, 2 | 3 | 8 | 9) {
        return None;
    }
    let c = s(&escape(&cs(&cursor)));
    let mention = finditer(&re(&format!(r"(?<![\w.])(?<!->){c}\b")), body, 0, body.len());
    let declared = finditer(&re(&format!(r"(?<=[;{{}}])(\s*)((?:(?:struct|unsigned|signed|const|volatile)\s+)*[A-Za-z_]\w*\s*\**)\s*\*\s*{c}\s*;")), body, 0, body.len());
    let [declaration] = &declared[..] else { return None };
    let kind = s(group(body, declaration, 2)).split_whitespace().collect::<Vec<_>>().join(" ");
    if kind == "void" || kind == "return" || writes(body, &cursor).len() != 2 {
        return None;
    }
    let (set_from, set_to) = (set[2].unwrap(), set[1].unwrap());
    let (from, to) = step(body, &cursor)?;
    let blocks = around(body, from);
    let at = blocks.iter().position(|b| b.2)?;
    let (top, end, _) = blocks[at];
    // braces with nothing else in them may stand around the step
    let bare = |i: usize| body[..i].iter().rev().find(|c| !c.is_whitespace()).is_some_and(|&c| matches!(c, ';' | '{' | '}'));
    if blocks[..at].iter().any(|b| !bare(b.0)) || blocks[at + 1..].iter().any(|b| b.2) || set_to > top {
        return None;
    }
    let whole = widened(body, set_from, set_to);
    if !dominates(clean, base + whole.0, base + whole.1, base + top) {
        return None;
    }
    // the counter: the statement on either side of the step, past braces
    let blank = |c: &char| c.is_whitespace() || matches!(c, '{' | '}');
    let after = to + body[to..end].iter().take_while(|c| blank(c)).count();
    let before = body[..from].iter().rposition(|c| !blank(c))? + 1;
    let counter = [re(&format!(r"(?:({IDENT})\s*(?:\+\+|\+=\s*1\s*);|\+\+\s*({IDENT})\s*;)")).match_at(body, after), re(&format!(r"(?:({IDENT})\s*(?:\+\+|\+=\s*1\s*);|\+\+\s*({IDENT})\s*;)\Z")).search(&body[top..before], 0)]
        .into_iter()
        .zip([0, top])
        .find_map(|(m, shift)| {
            let m = m?;
            let k = if m[2].is_some() { 1 } else { 2 };
            Some(s(&body[shift + m[2 * k].unwrap()..shift + m[2 * k + 1].unwrap()]))
        })?;
    if counter == cursor {
        return None;
    }
    let (count_from, count_to) = step(body, &counter)?;
    let same = |i: usize| around(body, i).iter().find(|b| b.2).map(|b| b.0) == Some(top) && around(body, i).iter().take_while(|b| !b.2).all(|b| bare(b.0));
    if !same(count_from) {
        return None;
    }
    let zero = re(&format!(r"(?<=[;{{}}])\s*({})\s*=\s*0[uU]?\s*;", s(&escape(&cs(&counter)))));
    let zeros = finditer(&zero, body, 0, top);
    if zeros.len() + 1 != writes(&body[..end], &counter).len() {
        return None;
    }
    let zero = |z: &Vec<Option<usize>>| widened(body, z[2].unwrap(), z[1].unwrap());
    if !zeros.iter().map(zero).any(|z| dominates(clean, base + z.0, base + z.1, base + top)) {
        return None;
    }
    // every other mention reads the pointer in the loop, above both steps
    let first = from.min(count_from).min(count_to);
    let mut edits: Vec<Edit> = vec![(set_from, set_to, vec![]), (from, to, vec![]), (declaration[3].unwrap(), declaration[1].unwrap(), vec![])];
    let symbol = format!("D_{address:08X}");
    let mut reads = 0;
    for hit in &mention {
        let (a, b) = (hit[0].unwrap(), hit[1].unwrap());
        if edits.iter().any(|e| e.0 <= a && b <= e.1) {
            continue;
        }
        if a < top || a > first {
            return None;
        }
        let star = body[..a].iter().rposition(|c| !c.is_whitespace()).filter(|&i| body[i] == '*');
        let arrow = re(r"\s*->\s*").match_at(body, b);
        let postfix = re(r"\s*(?:\[|\+\+|--|\.)").match_at(body, b).is_some();
        match (star, arrow) {
            (_, Some(m)) => edits.push((a, m[1].unwrap(), cs(&format!("{symbol}[{counter}].")))),
            // `x * p` can't be: `p` is a pointer. `*p[..]` reads another element.
            (Some(star), None) if !postfix => edits.push((star, b, cs(&format!("{symbol}[{counter}]")))),
            _ => return None,
        }
        reads += 1;
    }
    if reads == 0 || re(&format!(r"\b{symbol}\b")).search(clean, 0).is_some() {
        return None;
    }
    let gap = if kind.ends_with('*') { "" } else { " " };
    let edits = edits.into_iter().map(|(a, b, t)| (base + a, base + b, t)).collect();
    Some((edits, format!("extern {kind}{gap}{symbol}[];\n")))
}

/// `variants(source, name)`: every such cursor together, then, with several, each alone.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let body = part.body();
    if re(r"\b(?:goto|asm|__asm__)\b").search(body, 0).is_some() {
        return vec![];
    }
    let Some((start, _)) = super::csource::find(source, name) else { return vec![] };
    let line = part.clean[..start].iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1);
    let set = re(&format!(r"(?<=[;{{}}])\s*({IDENT})\s*=\s*(\([^()]*\*\s*\)\s*)0[xX]([0-9A-Fa-f]{{7,8}})[uU]?\s*;"));
    let plans: Vec<(Vec<Edit>, String)> = finditer(&set, body, 0, body.len()).iter().filter_map(|m| plan(&part.clean, part.opening + 1, body, m)).collect();
    let write = |chosen: &[(Vec<Edit>, String)]| {
        let mut edits: Vec<Edit> = chosen.iter().flat_map(|p| p.0.clone()).collect();
        let mut externs: Vec<&str> = chosen.iter().map(|p| p.1.as_str()).collect();
        externs.dedup();
        edits.push((line, line, cs(&externs.concat())));
        (cs(FAMILY), edit(source, &edits))
    };
    let mut out = vec![];
    if !plans.is_empty() {
        out.push(write(&plans));
    }
    if plans.len() > 1 {
        out.extend(plans.chunks(1).take(6).map(write));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "literal_cursor_array_index.variants" => {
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
        variants(&cs(src), &cs("f")).iter().map(|(_, t)| s(t)).collect()
    }

    const SRC: &str = "void f(s32 n) {\n    s32 i;\n    void **p;\n    void *x;\n    do {\n        { p = (void **)0x03004BC0; }\n        i = 0;\n        if (i < n) {\n            do {\n                x = *p;\n                if (x != 0) {\n                    g(*p, i);\n                }\n                { p += 1; }\n                i++;\n            } while (i < n);\n        }\n    } while (0);\n}\n";

    #[test]
    fn the_walk_becomes_the_declared_array() {
        let out = run(SRC);
        assert_eq!(out.len(), 1);
        let want = SRC
            .replace("void f", "extern void *D_03004BC0[];\nvoid f")
            .replace("    void **p;\n", "    \n")
            .replace("p = (void **)0x03004BC0;", "")
            .replace("p += 1;", "")
            .replace("*p", "D_03004BC0[i]");
        assert_eq!(out[0], want);
    }

    #[test]
    fn a_record_table_is_read_by_member() {
        let src = SRC.replace("void **", "Rec *").replace("x = *p;", "x = p->m4;").replace("g(*p, i)", "g(x, i)");
        assert!(run(&src)[0].contains("extern Rec D_03004BC0[];\n") && run(&src)[0].contains("x = D_03004BC0[i].m4;"));
    }

    #[test]
    fn a_cursor_that_is_not_the_counters_element_is_left() {
        for (from, to) in [
            ("p += 1;", "p += 2;"),
            ("i = 0;", "i = 1;"),
            ("        i = 0;\n", "        if (n) { i = 0; }\n"),
            ("i++;", "i += 2;"),
            ("{ p += 1; }", "if (x) { p += 1; }"),
            ("i++;\n", "i++;\n                g(*p, 0);\n"),
            ("x = *p;", "x = p;"),
            ("x = *p;", "x = p[1];"),
            ("x = *p;", "x = *p; i = 0;"),
            ("} while (0);", "} while (g());"),
            ("} while (0);\n", "} while (0);\n    g(*p, 0);\n"),
            ("0x03004BC0", "0x80004BC0"),
        ] {
            let src = SRC.replace(from, to);
            assert_ne!(src, SRC, "{from}");
            assert!(run(&src).is_empty(), "{to}");
        }
    }

    #[test]
    fn two_cursors_go_together_and_alone() {
        let src = SRC.replace("    void *x;\n", "    void *x;\n    s16 *q;\n").replace("        i = 0;\n", "        q = (s16 *)0x02000010;\n        i = 0;\n").replace("x = *p;", "x = *p;\n                h(*q);").replace("                i++;\n", "                i++;\n                q++;\n");
        // the pointers' steps stand on either side of the counter's
        assert_eq!(run(&src).len(), 3, "{:?}", run(&src));
        assert!(run(&src)[0].contains("extern void *D_03004BC0[];\nextern s16 D_02000010[];\n"));
    }
}
