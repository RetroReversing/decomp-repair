//! Rust-only repair: four ways a straight-line block (no nested braces) stages its operands, and all of them at once.
//!
//! A 970-instruction scoring routine (SN64 GCC 2.8.1, `-O2`) computed a velocity in both arms of an `if` as
//! `v = (s32)(angle(dir) * (p->m34 * 0x199 + 0x266 + ((u32)(r & 0xFFFF) >> 8))) >> 9` for cosine and sine. m2c and the
//! saved best had spelled it with a temporary for the shifted term, one local for both sums, and the second call inside
//! the product. The game's spelling (found by hand, 1585 -> 0 with the function's other steps) gives each sum its own
//! local, writes the shifted term at each use, and stages each call in the arm's call-result local. Each of these moves
//! which pseudo dies where, so local-alloc ties the sum to the sum (`$v1`) instead of to the term (`$s0`):
//!
//! - `pure_temp_inline`: a local set once from a pure expression (locals, constants, casts and operators; no call,
//!   `->`, `[]` or deref) and read later in the block, written as that expression at each read.
//! - `block_local_second_value`: a local declared in the block and assigned twice: the second value gets a local of its
//!   own (`v2`), declared after it.
//! - `call_operand_into_local`: a call that is the left operand of `*`, staged in a local of the block that held an
//!   earlier call's result and is not read again.
//! - `sum_prefix_stage`: in a sum of three or more terms whose first term reads memory (`->`) and second is an integer
//!   constant, the first two staged in a new `s32` local declared in the block.
//! - `leaf_block_staging`: all four in one block, in that order (the steps only pay off together: in the routine's
//!   second arm each alone scored worse).
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "leaf_block_staging",
    families: &["pure_temp_inline", "block_local_second_value", "call_operand_into_local", "sum_prefix_stage", "leaf_block_staging"],
    needs: &["source", "name"],
    order: 60,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;

fn s(t: &[char]) -> String {
    t.iter().collect()
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn close_of(clean: &[char], open: usize) -> Option<usize> {
    let (o, c) = match clean.get(open)? {
        '{' => ('{', '}'),
        '(' => ('(', ')'),
        _ => return None,
    };
    let mut depth = 0i64;
    for (i, &ch) in clean.iter().enumerate().skip(open) {
        if ch == o {
            depth += 1;
        } else if ch == c {
            depth -= 1;
            if depth == 0 {
                return Some(i);
            }
        }
    }
    None
}

const TYPES: &[&str] = &[
    "s8", "u8", "s16", "u16", "s32", "u32", "s64", "u64", "f32", "f64", "int", "char", "short", "long", "float", "double",
    "unsigned", "signed", "void", "struct", "const", "volatile",
];

#[derive(Clone, Debug)]
struct Stmt {
    start: usize,
    end: usize, // just past ';'
    text: String,
}

struct Block {
    open: usize,
    close: usize,
    stmts: Vec<Stmt>,
}

/// The leaf blocks (no nested braces) of the function body, with their top-level statements.
fn leaf_blocks(clean: &[char], opening: usize, end: usize) -> Vec<Block> {
    let mut out = vec![];
    for o in opening + 1..end {
        if clean[o] != '{' {
            continue;
        }
        let Some(c) = close_of(clean, o) else { continue };
        // a label or a `case` lets control in half way, with the locals set elsewhere
        if clean[o + 1..c].contains(&'{') || re(r"(?:^|(?<=[;{}]))\s*(?:case\b[^:;]*|default\s*|[A-Za-z_]\w*\s*):(?!:)").search(&clean[o..c], 0).is_some() {
            continue;
        }
        let mut stmts = vec![];
        let mut depth = 0i64;
        let mut st = o + 1;
        for i in o + 1..c {
            match clean[i] {
                '(' => depth += 1,
                ')' => depth -= 1,
                ';' if depth == 0 => {
                    let mut a = st;
                    while a < i && clean[a].is_whitespace() {
                        a += 1;
                    }
                    stmts.push(Stmt { start: a, end: i + 1, text: s(&clean[a..i]).trim().to_string() });
                    st = i + 1;
                }
                _ => {}
            }
        }
        out.push(Block { open: o, close: c, stmts });
    }
    out
}

fn decl_of(text: &str) -> Option<(String, String)> {
    // `T [*]name` or `T [*]name = init`: (type, name)
    let lhs = text.split('=').next().unwrap_or("").trim();
    let words: Vec<&str> = lhs.split(|c: char| c.is_whitespace() || c == '*').filter(|w| !w.is_empty()).collect();
    if words.len() < 2 {
        return None;
    }
    let first = words[0];
    if !(TYPES.contains(&first) || first.chars().next().map_or(false, |c| c.is_ascii_uppercase())) {
        return None;
    }
    let name = words[words.len() - 1].to_string();
    if !name.chars().all(is_word) {
        return None;
    }
    let ty = lhs[..lhs.rfind(&name)?].trim().to_string();
    Some((ty, name))
}

fn mention_re(v: &str) -> crate::pyre::Regex {
    re(&format!(r"(?<![\w.>]){v}\b"))
}

fn assign_of(text: &str) -> Option<(String, String)> {
    let cap = re(r"^([A-Za-z_]\w*)\s*=(?!=)\s*([\s\S]*)$");
    let chars: Vec<char> = text.chars().collect();
    let m = cap.search(&chars, 0)?;
    Some((s(&chars[m[2]?..m[3]?]), s(&chars[m[4]?..m[5]?]).trim().to_string()))
}

fn mentions(text: &str, v: &str) -> usize {
    let chars: Vec<char> = text.chars().collect();
    let r = mention_re(v);
    let mut n = 0;
    let mut i = 0;
    while let Some(m) = r.search(&chars, i) {
        n += 1;
        i = m[1].unwrap();
    }
    n
}

fn replace_mentions(text: &str, v: &str, with: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let r = mention_re(v);
    let mut out = String::new();
    let mut i = 0;
    while let Some(m) = r.search(&chars, i) {
        let (a, b) = (m[0].unwrap(), m[1].unwrap());
        out.push_str(&s(&chars[i..a]));
        out.push_str(with);
        i = b;
    }
    out.push_str(&s(&chars[i..]));
    out
}

fn pure(expr: &str) -> bool {
    !expr.contains("->") && !expr.contains('[') && !re(r"[A-Za-z_]\w*\s*\(").search(&expr.chars().collect::<Vec<_>>(), 0).map_or(false, |m| {
        // a cast like `(u32)` is `(` after an identifier only when it's a call; `(u32)(x)` has `)` before `(`
        let chars: Vec<char> = expr.chars().collect();
        let name = s(&chars[m[0].unwrap()..m[1].unwrap() - 1]).trim().to_string();
        !TYPES.contains(&name.as_str())
    }) && !re(r"(?:^|[(=,!~+\-*/&|^<>?:])\s*\*").search(&expr.chars().collect::<Vec<_>>(), 0).is_some()
}

fn line_start(text: &[char], at: usize) -> usize {
    text[..at].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1)
}

fn indent(text: &[char], at: usize) -> String {
    text[line_start(text, at)..].iter().take_while(|c| **c == ' ' || **c == '\t').collect()
}

/// The statement's own line (with its newline) when it is alone on it, else the statement itself.
fn stmt_span(source: &[char], st: &Stmt) -> (usize, usize) {
    let ls = line_start(source, st.start);
    let mut le = st.end;
    while le < source.len() && source[le] != '\n' {
        le += 1;
    }
    if source[ls..st.start].iter().all(|c| *c == ' ' || *c == '\t') && source[st.end..le].iter().all(|c| c.is_whitespace()) {
        (ls, (le + 1).min(source.len()))
    } else {
        (st.start, st.end)
    }
}

type Edits = Vec<(usize, usize, Text)>;

/// Whether `v` is read anywhere in the function outside block `b` (other than as the first, assigning mention of
/// another leaf block, or a declaration).
fn local_to_block(clean: &[char], opening: usize, end: usize, b: &Block, v: &str, blocks: &[Block]) -> bool {
    let r = mention_re(v);
    let body = &clean[opening..end];
    let mut i = 0;
    while let Some(m) = r.search(body, i) {
        let at = opening + m[0].unwrap();
        i = m[1].unwrap();
        if at > b.open && at < b.close {
            continue;
        }
        // a declaration line is fine
        let ls = line_start(clean, at);
        let line: String = s(&clean[ls..clean[at..].iter().position(|c| *c == '\n').map_or(end, |p| at + p)]);
        if decl_of(line.trim().trim_end_matches(';')).map_or(false, |(_, n)| n == v) {
            continue;
        }
        // inside another leaf block whose first mention of v assigns it
        let Some(other) = blocks.iter().find(|x| at > x.open && at < x.close) else { return false };
        let first = other.stmts.iter().find(|st| mentions(&st.text, v) > 0);
        if !first.map_or(false, |st| assign_of(&st.text).map_or(false, |(l, r)| l == v && mentions(&r, v) == 0)) {
            return false;
        }
    }
    true
}

fn pure_temp_inline(source: &[char], clean: &[char], opening: usize, end: usize, b: &Block, blocks: &[Block]) -> Vec<Edits> {
    let mut out = vec![];
    for (k, st) in b.stmts.iter().enumerate() {
        let Some((v, e)) = assign_of(&st.text) else { continue };
        if decl_of(&st.text).is_some() || !pure(&e) || mentions(&e, &v) > 0 {
            continue;
        }
        let later = &b.stmts[k + 1..];
        let reads: usize = later.iter().map(|x| mentions(&x.text, &v)).sum();
        if reads == 0 || later.iter().any(|x| assign_of(&x.text).map_or(false, |(l, _)| l == v)) {
            continue;
        }
        // nothing the expression reads is written before the last read
        let last = later.iter().rposition(|x| mentions(&x.text, &v) > 0).unwrap();
        let idents: Vec<String> = re(r"[A-Za-z_]\w*").find_all(&e.chars().collect::<Vec<_>>()).iter().map(|m| s(&e.chars().collect::<Vec<_>>()[m[0].unwrap()..m[1].unwrap()])).collect();
        if later[..last].iter().any(|x| assign_of(&x.text).map_or(false, |(l, _)| idents.contains(&l))) {
            continue;
        }
        if !local_to_block(clean, opening, end, b, &v, blocks) {
            continue;
        }
        let with = format!("({e})");
        let mut edits: Edits = vec![];
        let (a, z) = stmt_span(source, st);
        edits.push((a, z, vec![]));
        for x in later {
            if mentions(&x.text, &v) > 0 {
                let src = s(&source[x.start..x.end]);
                edits.push((x.start, x.end, cs(&replace_mentions(&src, &v, &with))));
            }
        }
        out.push(edits);
    }
    out
}

fn block_local_second_value(source: &[char], b: &Block) -> Vec<Edits> {
    let mut out = vec![];
    for (d, st) in b.stmts.iter().enumerate() {
        let Some((ty, v)) = decl_of(&st.text) else { continue };
        if st.text.contains('=') {
            continue;
        }
        let assigns: Vec<usize> = b.stmts.iter().enumerate().skip(d + 1).filter(|(_, x)| assign_of(&x.text).map_or(false, |(l, r)| l == v && mentions(&r, &v) == 0)).map(|(i, _)| i).collect();
        if assigns.len() < 2 {
            continue;
        }
        let second = assigns[1];
        let v2 = format!("{v}2");
        if b.stmts.iter().any(|x| mentions(&x.text, &v2) > 0) {
            continue;
        }
        let mut edits: Edits = vec![];
        let ind = indent(source, st.start);
        let (_, z) = stmt_span(source, st);
        edits.push((z, z, cs(&format!("{ind}{ty} {v2};\n"))));
        for x in &b.stmts[second..] {
            if mentions(&x.text, &v) > 0 {
                let src = s(&source[x.start..x.end]);
                edits.push((x.start, x.end, cs(&replace_mentions(&src, &v, &v2))));
            }
        }
        out.push(edits);
    }
    out
}

fn call_operand_into_local(source: &[char], b: &Block) -> Vec<Edits> {
    let mut out = vec![];
    let call_re = re(r"([A-Za-z_]\w*)\s*\(");
    for (k, st) in b.stmts.iter().enumerate() {
        if decl_of(&st.text).is_some() {
            continue;
        }
        let chars: Vec<char> = source[st.start..st.end].to_vec();
        let mut i = 0;
        while let Some(m) = call_re.search(&chars, i) {
            i = m[1].unwrap();
            let name = s(&chars[m[2].unwrap()..m[3].unwrap()]);
            if TYPES.contains(&name.as_str()) || name == "sizeof" {
                continue;
            }
            let open = m[1].unwrap() - 1;
            let Some(close) = close_of(&chars, open) else { continue };
            let mut j = close + 1;
            while j < chars.len() && chars[j].is_whitespace() {
                j += 1;
            }
            if chars.get(j) != Some(&'*') {
                continue;
            }
            // a local of the block that took an earlier call's result and is not read from here on
            let call_text = s(&chars[m[0].unwrap()..close + 1]);
            for x in &b.stmts[..k] {
                let holder = if let Some((_, n)) = decl_of(&x.text) {
                    x.text.contains('=').then_some(n)
                } else {
                    assign_of(&x.text).map(|(l, _)| l)
                };
                let Some(h) = holder else { continue };
                let rhs = x.text.splitn(2, '=').nth(1).unwrap_or("").trim().to_string();
                if !re(r"^[A-Za-z_]\w*\s*\(").search(&rhs.chars().collect::<Vec<_>>(), 0).is_some() {
                    continue;
                }
                if b.stmts[k..].iter().any(|y| mentions(&y.text, &h) > 0) {
                    continue;
                }
                let ind = indent(source, st.start);
                let at = line_start(source, st.start);
                let a = st.start + m[0].unwrap();
                let z = st.start + close + 1;
                out.push(vec![(at, at, cs(&format!("{ind}{h} = {call_text};\n"))), (a, z, cs(&h))]);
                break;
            }
        }
    }
    out
}

fn sum_prefix_stage(source: &[char], b: &Block) -> Vec<Edits> {
    let mut out = vec![];
    let decls_end = b.stmts.iter().take_while(|x| decl_of(&x.text).is_some()).last().map(|x| stmt_span(source, x).1);
    let Some(decl_at) = decls_end else { return out };
    for st in &b.stmts {
        if decl_of(&st.text).is_some() {
            continue;
        }
        let chars: Vec<char> = source[st.start..st.end].to_vec();
        for o in 0..chars.len() {
            if chars[o] != '(' {
                continue;
            }
            let Some(c) = close_of(&chars, o) else { continue };
            // top-level '+' splits
            let mut depth = 0i64;
            let mut cuts = vec![];
            for i in o + 1..c {
                match chars[i] {
                    '(' => depth += 1,
                    ')' => depth -= 1,
                    '+' if depth == 0 => cuts.push(i),
                    _ => {}
                }
            }
            if cuts.len() < 2 {
                continue;
            }
            let first = s(&chars[o + 1..cuts[0]]);
            let second = s(&chars[cuts[0] + 1..cuts[1]]);
            if !first.contains("->") || !re(r"^\s*(?:0x[0-9A-Fa-f]+|[0-9]+)\s*$").search(&second.chars().collect::<Vec<_>>(), 0).is_some() {
                continue;
            }
            let name = (1..)
                .map(|n| if n == 1 { "staged_sum".to_string() } else { format!("staged_sum{n}") })
                .find(|name| !b.stmts.iter().any(|x| mentions(&x.text, name) > 0))
                .unwrap();
            let ind = indent(source, st.start);
            let prefix = format!("{} + {}", first.trim(), second.trim());
            let at = line_start(source, st.start);
            out.push(vec![
                (decl_at, decl_at, cs(&format!("{ind}s32 {name};\n"))),
                (at, at, cs(&format!("{ind}{name} = {prefix};\n"))),
                (st.start + o + 1, st.start + cuts[1], cs(&format!("{name} "))),
            ]);
            break;
        }
    }
    out
}

/// Apply one family's first child repeatedly (re-reading the block each time), up to `limit` times.
fn exhaust(source: &Text, name: &[char], block_open: usize, which: &str, limit: usize) -> Text {
    let mut cur = source.clone();
    for _ in 0..limit {
        let Some(part) = view(&cur, name) else { break };
        let blocks = leaf_blocks(&part.clean, part.opening, part.end);
        // the block that starts at the same line as before (its opening brace moves only by edits above it: none here)
        let Some(b) = blocks.iter().find(|x| x.open == block_open) else { break };
        let children = match which {
            "pure_temp_inline" => pure_temp_inline(&cur, &part.clean, part.opening, part.end, b, &blocks),
            "call_operand_into_local" => call_operand_into_local(&cur, b),
            "sum_prefix_stage" => sum_prefix_stage(&cur, b),
            _ => block_local_second_value(&cur, b),
        };
        let Some(first) = children.into_iter().next() else { break };
        let mut e = first;
        e.sort_by_key(|x| x.0);
        cur = edit(&cur, &e);
    }
    cur
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let blocks = leaf_blocks(clean, part.opening, part.end);
    let mut out: Vec<(Text, Text)> = vec![];
    let mut seen = std::collections::HashSet::new();
    let mut push = |fam: &str, t: Text, out: &mut Vec<(Text, Text)>| {
        if t != source && seen.insert(t.clone()) {
            out.push((cs(fam), t));
        }
    };
    for b in &blocks {
        let mut kinds = 0;
        for (fam, children) in [
            ("pure_temp_inline", pure_temp_inline(source, clean, part.opening, part.end, b, &blocks)),
            ("block_local_second_value", block_local_second_value(source, b)),
            ("call_operand_into_local", call_operand_into_local(source, b)),
            ("sum_prefix_stage", sum_prefix_stage(source, b)),
        ] {
            if !children.is_empty() {
                kinds += 1;
            }
            for mut e in children {
                e.sort_by_key(|x| x.0);
                push(fam, edit(source, &e), &mut out);
            }
        }
        if kinds >= 2 {
            let mut cur = source.to_vec();
            for fam in ["pure_temp_inline", "call_operand_into_local", "sum_prefix_stage", "block_local_second_value"] {
                cur = exhaust(&cur, name, b.open, fam, 4);
            }
            push("leaf_block_staging", cur, &mut out);
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "leaf_block_staging.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fam(res: &[(Text, Text)], f: &str) -> Vec<String> {
        res.iter().filter(|(x, _)| s(x) == f).map(|(_, t)| s(t)).collect()
    }

    #[test]
    fn inlines_a_pure_temporary() {
        let src = "void f(P *p, s32 r) {\n    u32 t;\n    if (r) {\n        s16 c;\n        t = (u32)(r & 0xFFFF) >> 8;\n        c = g(1);\n        p->a = c * (p->b + t);\n        p->c = c * (p->d + t);\n    }\n}\n";
        let res = variants(&cs(src), &cs("f"));
        let t = &fam(&res, "pure_temp_inline")[0];
        assert!(t.contains("p->a = c * (p->b + ((u32)(r & 0xFFFF) >> 8));"), "{t}");
        assert!(!t.contains("t = (u32)"), "{t}");
    }

    #[test]
    fn gives_the_second_value_its_own_local() {
        let src = "void f(P *p) {\n    if (p) {\n        s32 scale;\n        scale = p->b * 3;\n        p->a = scale + 1;\n        scale = p->b * 5;\n        p->c = scale + 2;\n    }\n}\n";
        let res = variants(&cs(src), &cs("f"));
        let t = &fam(&res, "block_local_second_value")[0];
        assert!(t.contains("s32 scale;\n        s32 scale2;\n"), "{t}");
        assert!(t.contains("scale2 = p->b * 5;\n        p->c = scale2 + 2;"), "{t}");
    }

    #[test]
    fn stages_the_second_call_and_the_sums_together() {
        let src = "void f(P *p, s32 r, s32 d) {\n    if (d) {\n        g(0);\n    } else {\n        s16 c = cosf16(d);\n        p->a = (s32)(c * (p->b * 0x199 + 0x266 + r)) >> 8;\n        p->e = (s32)(sinf16(d) * (p->b * 0x199 + 0x266 + r)) >> 8;\n    }\n}\n";
        let res = variants(&cs(src), &cs("f"));
        let all = &fam(&res, "leaf_block_staging")[0];
        assert!(all.contains("c = sinf16(d);\n        staged_sum2 = p->b * 0x199 + 0x266;\n        p->e = (s32)(c * (staged_sum2 + r)) >> 8;"), "{all}");
        assert!(all.contains("staged_sum = p->b * 0x199 + 0x266;\n        p->a = (s32)(c * (staged_sum + r)) >> 8;"), "{all}");
    }
}
