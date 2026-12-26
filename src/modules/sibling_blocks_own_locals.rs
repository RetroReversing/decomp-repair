//! Rust-only repair: a local that several blocks each set afresh, declared in every one of them, and m2c's jump into
//! another arm's tail written out as such a copy.
//!
//! ```text
//! if (a) {                                         if (a) {
//!     v = -v;                                          f32 t;
//!     goto tail;                                       v = -v;
//! }                                                    t = f(v);
//! v = G;                                               p[0] = t * t;
//! if (b) {                                         } else {
//! tail:                                                v = G;
//!     t = f(v);                            ->          if (b) {
//!     p[0] = t * t;                                        f32 t;
//! } else {                                                 t = f(v);
//!     p[0] = zero;                                         p[0] = t * t;
//! }                                                    } else {
//!                                                          p[0] = 0.0f;
//!                                                      }
//!                                                  }
//! ```
//!
//! jump2 merges the equal ends of two arms, and m2c shows one copy with a `goto` into it. `goto_paths_written_out` puts
//! the copy back, but both copies then share m2c's temporaries, so each is one pseudo with two lives: the allocator ranks
//! the sum, the copies get other registers and jump2 no longer merges them whole. With temporaries of their own the copies
//! are allocated alike. (KMC GCC 2.7.2: an angles-to-quaternion routine at 10 was 285 with shared temporaries, 10 with
//! own ones and 0 with its zero local a literal too, which cse shares once no jump splits the arm.) The same scoping
//! without a jump is offered for one local at a time and for all: SN GCC 2.8.1 ranked a display-list pointer that three
//! sibling `if`s set over the pointer that lives across them (115 -> 0).
//!
//! Exact C: a local moves only when every mention lies in two or more blocks that share nothing, each of which starts
//! with a plain assignment of it at the block's own level, so no value enters or leaves a block; its address is never
//! taken and no label or `case` lies in the block.
use super::arm_flow_kit::{line_indent, matching, skip_ws};
use super::integer_repair_support::{address_taken, edit, member_or_goto_before, view, View, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, rstrip, span, Edit};
use super::{cs, escape, goto_paths_written_out, RustRepairMeta};

type Text = Vec<char>;

const ALL: &str = "sibling_blocks_own_locals";
const ONE: &str = "sibling_blocks_own_locals_one";
const PATHS: &str = "goto_paths_own_locals";
const LIMIT: usize = 6;
const LITERAL: &str = r"\(?-?(?:0[xX][0-9a-fA-F]+[uUlL]*|\d+\.\d*[fF]?|\d+[uUlL]*)\)?";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: ALL,
    families: &[ALL, ONE, PATHS],
    needs: &["source", "name"],
    order: 97,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

struct Block {
    open: usize,
    close: usize,
    children: Vec<usize>,
    /// a `switch` body or a block that holds a label: it can be entered past its first statement
    entered: bool,
}

struct Local {
    line: (usize, usize),
    declaration: Text,
    scopes: Vec<usize>,
}

fn word(name: &[char]) -> crate::pyre::Regex {
    re(&format!(r"\b{}\b", escape(name).iter().collect::<String>()))
}

/// The function's brace blocks; the first is its body.
fn blocks(part: &View) -> Option<Vec<Block>> {
    let clean = &part.clean;
    let mut found: Vec<Block> = vec![];
    let mut stack: Vec<usize> = vec![];
    for at in part.opening..part.end {
        match clean[at] {
            '{' => {
                let head = rstrip(&clean[part.opening..at]);
                let mut entered = false;
                if head.last() == Some(&')') {
                    // the parenthesis this one closes, and the word before it
                    let (mut depth, mut i) = (0i32, head.len());
                    while i > 0 {
                        i -= 1;
                        depth += (head[i] == ')') as i32 - (head[i] == '(') as i32;
                        if depth == 0 {
                            break;
                        }
                    }
                    entered = re(r"\bswitch\s*\Z").search(&head[..i], 0).is_some();
                }
                found.push(Block { open: at, close: matching(clean, at)?, children: vec![], entered });
                let id = found.len() - 1;
                if let Some(&parent) = stack.last() {
                    found[parent].children.push(id);
                }
                stack.push(id);
            }
            '}' => {
                stack.pop()?;
            }
            _ => {}
        }
    }
    for label in finditer(&re(&format!(r"[;{{}}:]\s*(?!default\b)({IDENT})\s*:(?!:)")), clean, part.opening, part.end) {
        let at = label[1].unwrap();
        for block in found.iter_mut().filter(|b| b.open < at && at < b.close) {
            block.entered = true;
        }
    }
    Some(found)
}

fn innermost(blocks: &[Block], at: usize) -> usize {
    let mut here = 0;
    while let Some(&child) = blocks[here].children.iter().find(|&&c| blocks[c].open < at && at < blocks[c].close) {
        here = child;
    }
    here
}

/// Whether `block` begins its use of the local with a plain assignment at its own level.
fn sets_first(part: &View, blocks: &[Block], block: usize, mentions: &[(usize, usize)]) -> bool {
    let clean = &part.clean;
    let b = &blocks[block];
    let Some(&(start, end)) = mentions.iter().find(|m| b.open < m.0 && m.0 < b.close) else { return false };
    if b.entered || innermost(blocks, start) != block || !rstrip(&clean[..start]).last().is_some_and(|c| ";{}".contains(*c)) {
        return false;
    }
    let equal = skip_ws(clean, end);
    if clean.get(equal) != Some(&'=') || clean.get(equal + 1) == Some(&'=') {
        return false;
    }
    let Some(stop) = clean[equal..b.close].iter().position(|&c| c == ';').map(|n| equal + n) else { return false };
    !mentions.iter().any(|m| m.0 > start && m.0 < stop) && !clean[equal..stop].contains(&'{')
}

/// The blocks under `block` that can each declare the local for themselves; `None` when one of them can't.
fn scopes(part: &View, blocks: &[Block], block: usize, mentions: &[(usize, usize)], out: &mut Vec<usize>) -> Option<()> {
    let inside: Vec<&(usize, usize)> = mentions.iter().filter(|m| blocks[block].open < m.0 && m.0 < blocks[block].close).collect();
    if inside.is_empty() {
        return Some(());
    }
    if inside.iter().any(|m| innermost(blocks, m.0) == block) {
        if !sets_first(part, blocks, block, mentions) {
            return None;
        }
        out.push(block);
        return Some(());
    }
    for &child in &blocks[block].children {
        scopes(part, blocks, child, mentions, out)?;
    }
    Some(())
}

fn locals(part: &View, blocks: &[Block]) -> Vec<Local> {
    let clean = &part.clean;
    let declaration = re_m(&format!(
        r"^[ \t]*((?!(?:return|goto|else|static|extern|volatile|register|typedef)\b)(?:(?:const|struct|union|unsigned|signed)\s+)*{IDENT}(?:\s+|\s*\*+\s*)({IDENT})\s*;)[ \t]*\n"
    ));
    let mut found = vec![];
    for m in finditer(&declaration, clean, part.opening + 1, part.end) {
        let (start, end) = span(&m, 0);
        if innermost(blocks, span(&m, 2).0) != 0 {
            continue;
        }
        let name = group(clean, &m, 2);
        if address_taken(part.body(), name) {
            continue;
        }
        let own = span(&m, 2).0;
        let mentions: Vec<(usize, usize)> = finditer(&word(name), clean, part.opening + 1, part.end)
            .iter()
            .map(|w| span(w, 0))
            .filter(|w| w.0 != own && !member_or_goto_before(clean, w.0))
            .collect();
        // a second declaration of the name shadows it
        if finditer(&re(&format!(r"\b{IDENT}(?:\s+|\s*\*+\s*){}\s*[;,\[]", escape(name).iter().collect::<String>())), clean, part.opening + 1, part.end)
            .iter()
            .filter(|w| !matches!(group(clean, w, 0).iter().collect::<String>().split_whitespace().next(), Some("return")))
            .any(|w| !(start <= span(w, 0).0 && span(w, 0).0 < end) && !group(clean, w, 0).contains(&'*'))
        {
            continue;
        }
        let mut own_scopes = vec![];
        if scopes(part, blocks, 0, &mentions, &mut own_scopes).is_some() && own_scopes.len() > 1 {
            found.push(Local { line: (start, end), declaration: group(&part.source, &m, 1).to_vec(), scopes: own_scopes });
        }
    }
    found
}

fn declared_inside(part: &View, blocks: &[Block], chosen: &[&Local]) -> Text {
    let mut edits: Vec<Edit> = chosen.iter().map(|l| (l.line.0, l.line.1, vec![])).collect();
    let mut opened: Vec<usize> = chosen.iter().flat_map(|l| l.scopes.iter().copied()).collect();
    opened.sort_unstable();
    opened.dedup();
    for block in opened {
        let at = blocks[block].open + 1;
        let first = skip_ws(&part.clean, at);
        let same_line = !part.clean[at..first].contains(&'\n');
        let indent: Text = line_indent(&part.source, first).into_iter().collect();
        let mut text: Text = vec![];
        for local in chosen.iter().filter(|l| l.scopes.contains(&block)) {
            text.push(if same_line { ' ' } else { '\n' });
            if !same_line {
                text.extend(indent.iter());
            }
            text.extend(local.declaration.iter());
        }
        edits.push((at, at, text));
    }
    edit(&part.source, &edits)
}

/// Every local declared in the blocks that set it, all together; `None` when no local can be.
fn all_inside(source: &[char], name: &[char]) -> Option<Text> {
    let part = view(source, name)?;
    let blocks = blocks(&part)?;
    let found = locals(&part, &blocks);
    (!found.is_empty()).then(|| declared_inside(&part, &blocks, &found.iter().collect::<Vec<_>>()))
}

/// Locals that only ever hold their initializer, a literal, written as that literal; `None` when there is none.
fn literals_in_place(source: &[char], name: &[char]) -> Option<Text> {
    let part = view(source, name)?;
    let clean = &part.clean;
    let held = re_m(&format!(r"^[ \t]*(?:[fsu](?:8|16|32|64)|float|double|int)[ \t]+({IDENT})[ \t]*=[ \t]*({LITERAL})[ \t]*;[ \t]*\n"));
    let mut edits: Vec<Edit> = vec![];
    for m in finditer(&held, clean, part.opening + 1, part.end) {
        let (local, value) = (group(clean, &m, 1), group(clean, &m, 2));
        let text = escape(local).iter().collect::<String>();
        let written = re(&format!(r"\b{text}\s*(?:=(?!=)|[-+*/%&|^]=|<<=|>>=|\+\+|--)|(?:\+\+|--)\s*{text}\b"));
        let (start, end) = span(&m, 0);
        if address_taken(part.body(), local) || finditer(&written, clean, end, part.end).len() + finditer(&written, clean, part.opening, start).len() > 0 {
            continue;
        }
        edits.push((start, end, vec![]));
        for w in finditer(&word(local), clean, end, part.end) {
            let (a, b) = span(&w, 0);
            if !member_or_goto_before(clean, a) {
                edits.push((a, b, value.to_vec()));
            }
        }
    }
    (!edits.is_empty()).then(|| edit(source, &edits))
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let mut out: Vec<(Text, Text)> = vec![];
    let mut add = |family: &str, text: Text| {
        if text != source && !out.iter().any(|(_, t)| *t == text) {
            out.push((cs(family), text));
        }
    };
    let Some(part) = view(source, name) else { return vec![] };
    if re(r"\bgoto\b").search(part.body(), 0).is_some() {
        for (_, paths) in goto_paths_written_out::variants(source, name).unwrap_or_default() {
            if let Some(scoped) = all_inside(&paths, name) {
                if let Some(literal) = literals_in_place(&scoped, name) {
                    add(PATHS, literal);
                }
                add(PATHS, scoped);
            }
        }
    }
    if let Some(blocks) = blocks(&part) {
        let found = locals(&part, &blocks);
        if !found.is_empty() {
            let every: Vec<&Local> = found.iter().collect();
            add(ALL, declared_inside(&part, &blocks, &every));
            for local in found.iter().take(LIMIT) {
                add(ONE, declared_inside(&part, &blocks, &[local]));
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "sibling_blocks_own_locals.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn children(source: &str) -> Vec<(String, String)> {
        variants(&cs(source), &cs("f")).into_iter().map(|(f, t)| (f.into_iter().collect(), t.into_iter().collect())).collect()
    }

    #[test]
    fn declares_the_local_in_every_block_that_sets_it() {
        let source = "void f(R *r) {\n    s32 n;\n    G *d;\n    n = 0;\n    if (r->a) {\n        d = get(r->a);\n        if (d == 0) {\n            return;\n        }\n        n = use(d, n);\n    }\n    if (r->b) {\n        d = get(r->b);\n        use(d, n);\n    }\n}\n";
        assert_eq!(
            children(source),
            vec![(ALL.to_string(), "void f(R *r) {\n    s32 n;\n    n = 0;\n    if (r->a) {\n        G *d;\n        d = get(r->a);\n        if (d == 0) {\n            return;\n        }\n        n = use(d, n);\n    }\n    if (r->b) {\n        G *d;\n        d = get(r->b);\n        use(d, n);\n    }\n}\n".to_string())]
        );
    }

    #[test]
    fn copies_a_jumped_to_tail_with_its_own_temporaries_and_the_literal() {
        let source = "void f(f32 *p, s32 a, s32 b) {\n    f32 zero = 0.0f;\n    f32 t;\n    f32 v;\n    v = G;\n    if (a) {\n        v = -v;\n        goto tail;\n    }\n    v = H;\n    if (b) {\ntail:\n        t = g(v);\n        p[0] = t * t;\n    } else {\n        p[0] = zero;\n    }\n    h(p);\n}\n";
        let found = children(source);
        assert_eq!(found[0].0, PATHS);
        assert_eq!(
            found[0].1,
            "void f(f32 *p, s32 a, s32 b) {\n    f32 v;\n    v = G;\n    if (a) {\n        f32 t;\n        v = -v;\n        t = g(v);\n        p[0] = t * t;\n    } else {\n        v = H;\n        if (b) {\n            f32 t;\n            t = g(v);\n            p[0] = t * t;\n        } else {\n            p[0] = 0.0f;\n        }\n    }\n    h(p);\n}\n"
        );
        assert!(found[1].1.contains("p[0] = zero;"));
    }

    #[test]
    fn leaves_a_value_that_crosses_blocks_a_switch_and_an_address() {
        // read after the blocks; read before it is set; set under an unbraced `if`; `case` jumps past the set
        for body in [
            "if (a) {\n        d = 1;\n        g(d);\n    }\n    if (b) {\n        d = 2;\n    }\n    g(d);",
            "if (a) {\n        d = 1;\n        g(d);\n    }\n    if (b) {\n        g(d);\n    }",
            "if (a) {\n        d = 1;\n        g(d);\n    }\n    if (b) {\n        if (c) d = 2;\n        g(d);\n    }",
            "if (a) {\n        d = 1;\n        g(d);\n    }\n    switch (b) {\n    case 1:\n        d = 2;\n    case 2:\n        g(d);\n    }",
            "if (a) {\n        d = 1;\n        g(d);\n    }\n    if (b) {\n        d = 2;\n        h(&d);\n    }",
            "if (a) {\n        d = 1;\n        g(d);\n    }",
        ] {
            assert!(children(&format!("void f(s32 a, s32 b, s32 c) {{\n    s32 d;\n    {body}\n}}\n")).is_empty(), "{body}");
        }
    }
}
