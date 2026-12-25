//! Rust-only repair: a parameter the draft indexes as words, whose blocks are copied by loops, typed as the record it is.
//!
//! A routine that saves or restores a state record member by member reaches a draft as a word pointer:
//!
//! ```c
//! void restore(s32 *arg0) {
//!     s32 *src;
//!     s32 *dst;
//!
//!     gMode = arg0[0];
//!     src = arg0 + 1;
//!     dst = gCamera;
//!     do { ...four words copied...; src += 4; dst += 4; } while (src != arg0 + 0x29);
//!     gParams[0] = arg0[0x29];
//!     gParams[1] = arg0[0x2A];
//!     gTail = arg0[0x2B];
//! }
//! ```
//!
//! The source assigned records: `gCamera = save->camera;`. GCC 2.7.2 expands a large record assignment into the loop
//! the draft shows, and it treats a member read through the parameter (`MEM_IN_STRUCT_P`) as unable to alias a scalar
//! global, so its scheduler lifts the loads above the stores; `arg0[K]` reads stay where they are. Only a record
//! parameter gives the target's order (a state restore in an N64 racing game, KMC GCC 2.7.2 -O2 -g: 4335 -> 955, and
//! 0 with the pair child below).
//!
//! The child declares a record for the parameter (a word member at each index the function reads, a block member for
//! each copy, padding between), and writes each copy as one assignment through a cast, `*(WordBlock40 *) gCamera =
//! arg0->unk4;`, which compiles as the retyped global does and needs no declaration changed. What counts as a copy:
//! a `do`/`while` over two word cursors that ends at `param + B` (or at the other side's `base + N`), a braced
//! `*(struct T *) a = *(struct T *) &param[K];`, and a run of statements `g[0] = param[K]; g[1] = param[K + 1];`.
//! A second child keeps the runs as they are. The `_pair` children also copy two neighbouring word statements,
//! `gA = param[K]; gB = param[K + 1];`, as one two-word block at `&gA`, one pair a child: only the judge can tell
//! which two scalars the source held in one record, so names that say they are not neighbours (`D_XXXXXXXX` four
//! bytes apart is the only spelling that says anything) are left out and the rest are offered, at most 16.
//!
//! No rule can say this: the record's declaration is generated from the set of indices the function reads and the
//! extents of its loops (padding from their differences), and every use of the parameter must be one of the known
//! forms or the retyping is refused, which is a walk of the whole body rather than a fixed number of sites.
use super::csource::{blank, find};
use super::{cs, RustRepairMeta};
use std::collections::BTreeMap;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "word_parameter_record_copies",
    families: &[FAMILY, PAIR],
    needs: &["source", "name"],
    order: 192,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "word_parameter_record_copies";
const PAIR: &str = "word_parameter_record_copies_pair";
const MAX_PAIRS: usize = 16;
/// The largest block, in words: a loop bound beyond it is no record of a game.
const MAX_WORDS: i64 = 0x4000;
const WORD_TYPES: [&str; 5] = ["s32", "u32", "int", "f32", "float"];
const TYPE_WORDS: [&str; 22] = [
    "s32", "u32", "int", "f32", "float", "s16", "u16", "s8", "u8", "f64", "double", "char", "short", "long", "unsigned",
    "signed", "void", "struct", "const", "volatile", "register", "static",
];

type Text = Vec<char>;

#[derive(Clone, Debug, PartialEq)]
struct Tok {
    text: String,
    start: usize,
    end: usize,
}

fn ident_start(c: char) -> bool {
    c.is_ascii_alphabetic() || c == '_'
}

fn is_ident(t: &str) -> bool {
    t.chars().next().is_some_and(ident_start)
}

/// The tokens of `clean[from..to]`: identifiers, numbers, the two-character operators that matter here, single
/// characters. Positions are indices into the whole text.
fn tokens(clean: &[char], from: usize, to: usize) -> Vec<Tok> {
    let mut out = vec![];
    let mut i = from;
    while i < to {
        let c = clean[i];
        if c.is_whitespace() {
            i += 1;
            continue;
        }
        let start = i;
        if ident_start(c) || c.is_ascii_digit() {
            while i < to && (clean[i].is_ascii_alphanumeric() || clean[i] == '_') {
                i += 1;
            }
        } else {
            let pair: String = clean[i..(i + 2).min(to)].iter().collect();
            i += if ["+=", "-=", "!=", "==", "->", "<=", ">=", "++", "--", "&&", "||", "<<", ">>"].contains(&pair.as_str()) {
                2
            } else {
                1
            };
        }
        out.push(Tok { text: clean[start..i].iter().collect(), start, end: i });
    }
    out
}

fn number(t: &str) -> Option<i64> {
    let t = t.trim_end_matches(['u', 'U', 'l', 'L']);
    match t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        Some(hex) => i64::from_str_radix(hex, 16).ok(),
        None => t.parse().ok(),
    }
}

fn texts(t: &[Tok]) -> Vec<&str> {
    t.iter().map(|x| x.text.as_str()).collect()
}

/// `t` without a leading `(type *)` cast and without parentheses around all of it.
fn bare(mut t: &[Tok]) -> &[Tok] {
    loop {
        let x = texts(t);
        if x.len() >= 4 && x[0] == "(" && TYPE_WORDS.contains(&x[1]) {
            if let Some(close) = x.iter().position(|&s| s == ")") {
                if x[1..close].iter().all(|s| TYPE_WORDS.contains(s) || *s == "*") && close + 1 < x.len() {
                    t = &t[close + 1..];
                    continue;
                }
            }
        }
        if x.len() >= 3 && x[0] == "(" && matching(t, 0) == Some(t.len() - 1) {
            t = &t[1..t.len() - 1];
            continue;
        }
        return t;
    }
}

/// The index of the bracket that closes the one at `at`.
fn matching(t: &[Tok], at: usize) -> Option<usize> {
    let (open, close) = match t[at].text.as_str() {
        "(" => ("(", ")"),
        "{" => ("{", "}"),
        "[" => ("[", "]"),
        _ => return None,
    };
    let mut depth = 0;
    for (i, tok) in t.iter().enumerate().skip(at) {
        if tok.text == open {
            depth += 1;
        } else if tok.text == close {
            depth -= 1;
            if depth == 0 {
                return Some(i);
            }
        }
    }
    None
}

/// The word index an address of the parameter names: `p`, `p + K`, `&p[K]`, cast or parenthesised.
fn index_of(t: &[Tok], p: &str) -> Option<i64> {
    let x = texts(bare(t));
    match x.as_slice() {
        [a] if *a == p => Some(0),
        [a, "+", k] if *a == p => number(k),
        ["&", a, "[", k, "]"] if *a == p => number(k),
        _ => None,
    }
}

fn mentions(t: &[Tok], name: &str) -> bool {
    t.iter().any(|x| x.text == name)
}

/// How many words a `struct` body of word members holds (`s32 a, b, c;`, `s32 w[4];`); `None` for anything else.
fn struct_words(t: &[Tok]) -> Option<i64> {
    let (mut words, mut i) = (0, 0);
    while i < t.len() {
        if !WORD_TYPES.contains(&t[i].text.as_str()) {
            return None;
        }
        i += 1;
        loop {
            if i >= t.len() || !is_ident(&t[i].text) {
                return None;
            }
            i += 1;
            if i < t.len() && t[i].text == "[" {
                words += number(&t.get(i + 1)?.text)?;
                if t.get(i + 2)?.text != "]" {
                    return None;
                }
                i += 3;
            } else {
                words += 1;
            }
            match t.get(i)?.text.as_str() {
                "," => i += 1,
                ";" => {
                    i += 1;
                    break;
                }
                _ => return None,
            }
        }
    }
    (words > 0).then_some(words)
}

#[derive(Clone, Debug, PartialEq)]
struct Member {
    words: i64,
    /// A scalar's type; a block's is its `WordBlockN`.
    ty: String,
    block: bool,
}

struct Plan {
    members: BTreeMap<i64, Member>,
    /// (first token, last token, replacement), in tokens of the body.
    edits: Vec<(usize, usize, String)>,
    cursors: Vec<String>,
    blocks: usize,
}

impl Plan {
    fn member(&mut self, at: i64, words: i64, ty: &str, block: bool) -> Option<()> {
        if at < 0 || words <= 0 || words > MAX_WORDS {
            return None;
        }
        let new = Member { words, ty: ty.to_string(), block };
        if self.members.get(&at) == Some(&new) && !block {
            return Some(());
        }
        if self.members.iter().any(|(&k, m)| k < at + words && at < k + m.words) {
            return None;
        }
        self.members.insert(at, new);
        self.blocks += block as usize;
        Some(())
    }

    fn taken(&self, i: usize) -> bool {
        self.edits.iter().any(|&(a, b, _)| a <= i && i <= b)
    }
}

fn member_name(at: i64) -> String {
    format!("unk{:X}", at * 4)
}

fn block_copy(p: &str, at: i64, words: i64, other: &[Tok], p_is_source: bool) -> String {
    let other_text = match texts(other).as_slice() {
        [one] => one.to_string(),
        ["&", one] => format!("&{one}"),
        all => format!("({})", all.join(" ")),
    };
    let (member, block) = (member_name(at), format!("*(WordBlock{words} *) {other_text}"));
    if p_is_source {
        format!("{block} = {p}->{member};")
    } else {
        format!("{p}->{member} = {block};")
    }
}

/// The names the body declares at its top level, each with its declaration's tokens up to the name.
fn locals(t: &[Tok]) -> BTreeMap<String, Vec<String>> {
    let mut out = BTreeMap::new();
    let (mut i, mut depth, mut first) = (0, 0, true);
    while i < t.len() {
        let x = t[i].text.as_str();
        if depth == 0 && first && TYPE_WORDS.contains(&x) {
            let end = (i..t.len()).find(|&k| t[k].text == ";").unwrap_or(t.len());
            for k in i + 1..end {
                let next = t.get(k + 1).map_or(";", |n| n.text.as_str());
                if is_ident(&t[k].text) && !TYPE_WORDS.contains(&t[k].text.as_str()) && [";", ",", "[", "="].contains(&next) {
                    out.insert(t[k].text.clone(), texts(&t[i..k]).iter().map(|s| s.to_string()).collect());
                }
            }
            i = end;
            continue;
        }
        depth += (x == "{") as i32 - (x == "}") as i32;
        first = [";", "{", "}"].contains(&x);
        i += 1;
    }
    out
}

/// The statement that ends just before token `end` (a `;`): its first token, or `None` when it isn't a plain one.
fn statement_before(t: &[Tok], end: usize) -> Option<usize> {
    let mut i = end;
    while i > 0 && ![";", "{", "}"].contains(&t[i - 1].text.as_str()) {
        i -= 1;
    }
    (i < end).then_some(i)
}

/// The copy loops: two word cursors set just before a `do`, stepped alike in it, the loop ending at a fixed bound.
fn loops(t: &[Tok], p: &str, declared: &BTreeMap<String, Vec<String>>, plan: &mut Plan) -> Option<()> {
    let word_pointer = |name: &str| {
        declared.get(name).is_some_and(|d| d.len() == 2 && WORD_TYPES.contains(&d[0].as_str()) && d[1] == "*")
    };
    let mut i = 0;
    while i + 1 < t.len() {
        if t[i].text != "do" || t[i + 1].text != "{" || plan.taken(i) {
            i += 1;
            continue;
        }
        let close = matching(t, i + 1)?;
        let body = &t[i + 2..close];
        i += 1;
        // (the two steps, alike)
        let mut steps: Vec<(String, i64)> = vec![];
        for k in 0..body.len().saturating_sub(3) {
            if body[k + 1].text == "+=" && body[k + 3].text == ";" && is_ident(&body[k].text) {
                if let Some(n) = number(&body[k + 2].text) {
                    steps.push((body[k].text.clone(), n));
                }
            }
        }
        if steps.len() != 2 || steps[0].1 != steps[1].1 || steps[0].1 <= 0 || steps[0].0 == steps[1].0 {
            continue;
        }
        let (a, b, step) = (steps[0].0.clone(), steps[1].0.clone(), steps[0].1);
        if !word_pointer(&a) || !word_pointer(&b) {
            continue;
        }
        // (`while (cursor != bound);`)
        let w = close + 1;
        if t.get(w).map(|x| x.text.as_str()) != Some("while") || t.get(w + 1).map(|x| x.text.as_str()) != Some("(") {
            continue;
        }
        let cond_end = matching(t, w + 1)?;
        if t.get(cond_end + 1).map(|x| x.text.as_str()) != Some(";") || t.get(w + 3).map(|x| x.text.as_str()) != Some("!=") {
            continue;
        }
        let (bound_cursor, bound) = (t[w + 2].text.clone(), &t[w + 4..cond_end]);
        // (the two settings, right before the `do`)
        if i < 2 || t[i - 2].text != ";" {
            continue;
        }
        let Some(second) = statement_before(t, i - 2) else { continue };
        if second == 0 || t[second - 1].text != ";" {
            continue;
        }
        let Some(first) = statement_before(t, second - 1) else { continue };
        let set = |from: usize, to: usize| -> Option<(String, &[Tok])> {
            (to > from + 2 && t[from + 1].text == "=" && is_ident(&t[from].text)).then(|| (t[from].text.clone(), &t[from + 2..to]))
        };
        let (Some((c1, e1)), Some((c2, e2))) = (set(first, second - 1), set(second, i - 2)) else { continue };
        if !((c1 == a && c2 == b) || (c1 == b && c2 == a)) {
            continue;
        }
        let (p_cursor, from, other_cursor, other) = match (index_of(e1, p), index_of(e2, p)) {
            (Some(k), None) if !mentions(e2, p) => (c1, k, c2, e2),
            (None, Some(k)) if !mentions(e1, p) => (c2, k, c1, e1),
            _ => continue,
        };
        let words = if bound_cursor == p_cursor {
            index_of(bound, p).map(|to| to - from)
        } else if bound_cursor == other_cursor {
            let (base, tail) = (bare(other), bare(bound));
            (tail.len() == base.len() + 2 && texts(&tail[..base.len()]) == texts(base) && tail[base.len()].text == "+")
                .then(|| number(&tail[base.len() + 1].text))
                .flatten()
        } else {
            None
        };
        let Some(words) = words.filter(|&n| n > 0 && n % step == 0) else { continue };
        // (which cursor the loop writes through, and nothing in it but the copy)
        let mut defined: Vec<&str> = vec![];
        for k in 0..body.len().saturating_sub(2) {
            if body[k].text == "struct" && body[k + 2].text == "{" {
                let end = matching(body, k + 2)?;
                defined.extend(texts(&body[k + 1..end]));
            }
        }
        let known = |x: &str| {
            !is_ident(x) || TYPE_WORDS.contains(&x) || x == "M2C_FIELD" || declared.contains_key(x) || defined.contains(&x)
        };
        if !body.iter().all(|x| known(&x.text)) || mentions(body, p) {
            continue;
        }
        let mut written: Vec<&str> = vec![];
        for part in body.split(|x| [";", "{", "}"].contains(&x.text.as_str())) {
            if let Some(eq) = part.iter().position(|x| x.text == "=") {
                for c in [&p_cursor, &other_cursor] {
                    if mentions(&part[..eq], c) && !written.contains(&c.as_str()) {
                        written.push(c);
                    }
                }
            }
        }
        if written.len() != 1 {
            continue;
        }
        let p_is_source = written[0] == other_cursor;
        plan.member(from, words, &format!("WordBlock{words}"), true)?;
        plan.edits.push((first, cond_end + 1, block_copy(p, from, words, bare(other), p_is_source)));
        plan.cursors.extend([p_cursor, other_cursor]);
    }
    Some(())
}

/// `{ struct T { s32 a, b, c; }; *(struct T *) x = *(struct T *) &p[K]; }`, either way round.
fn braced_copies(t: &[Tok], p: &str, plan: &mut Plan) -> Option<()> {
    for i in 0..t.len().saturating_sub(4) {
        let x = texts(&t[i..i + 4]);
        if x[0] != "{" || x[1] != "struct" || x[3] != "{" || plan.taken(i) {
            continue;
        }
        let (Some(end), Some(members_end)) = (matching(t, i), matching(t, i + 3)) else { continue };
        let tag = x[2];
        let cast = ["*", "(", "struct", tag, "*", ")"];
        let rest = &t[members_end + 1..end];
        let Some(eq) = rest.iter().position(|y| y.text == "=") else { continue };
        if rest.len() < eq + 9 || rest[0].text != ";" || rest[rest.len() - 1].text != ";" {
            continue;
        }
        if texts(&rest[1..7]) != cast || texts(&rest[eq + 1..eq + 7]) != cast {
            continue;
        }
        let (left, right) = (&rest[7..eq], &rest[eq + 7..rest.len() - 1]);
        if mentions(right, ";") || mentions(left, ";") {
            continue;
        }
        let Some(words) = struct_words(&t[i + 4..members_end]) else { continue };
        let (at, other, p_is_source) = match (index_of(left, p), index_of(right, p)) {
            (None, Some(k)) if !mentions(left, p) => (k, left, true),
            (Some(k), None) if !mentions(right, p) => (k, right, false),
            _ => continue,
        };
        plan.member(at, words, &format!("WordBlock{words}"), true)?;
        plan.edits.push((i, end, block_copy(p, at, words, bare(other), p_is_source)));
    }
    Some(())
}

/// A whole statement `g = p[K];`, `g[n] = p[K];` or its mirror: (the other side's name, its subscript, K, p read).
fn word_statement(t: &[Tok], from: usize, p: &str) -> Option<(usize, String, Option<i64>, i64, bool)> {
    let end = (from..t.len()).find(|&k| t[k].text == ";")?;
    let x = texts(&t[from..end]);
    let eq = x.iter().position(|&s| s == "=")?;
    let side = |s: &[&str]| -> Option<(String, Option<i64>)> {
        match s {
            [g] if is_ident(g) => Some((g.to_string(), None)),
            [g, "[", n, "]"] if is_ident(g) => Some((g.to_string(), Some(number(n)?))),
            _ => None,
        }
    };
    let (left, right) = (side(&x[..eq])?, side(&x[eq + 1..])?);
    match (left.0 == p, right.0 == p) {
        (false, true) => Some((end, left.0, left.1, right.1?, true)),
        (true, false) => Some((end, right.0, right.1, left.1?, false)),
        _ => None,
    }
}

/// The first tokens of the statements of the body, at any depth.
fn statement_starts(t: &[Tok]) -> Vec<usize> {
    (0..t.len()).filter(|&i| i == 0 || [";", "{", "}"].contains(&t[i - 1].text.as_str())).collect()
}

/// Runs `g[0] = p[K]; g[1] = p[K + 1]; ..` as one block.
fn runs(t: &[Tok], p: &str, plan: &mut Plan) -> Option<()> {
    let starts = statement_starts(t);
    let mut s = 0;
    while s < starts.len() {
        let from = starts[s];
        s += 1;
        let Some((mut end, g, Some(0), at, read)) = word_statement(t, from, p) else { continue };
        if plan.taken(from) {
            continue;
        }
        let mut n = 1;
        while let Some((next_end, g2, Some(k), at2, read2)) = word_statement(t, end + 1, p) {
            if g2 != g || k != n || at2 != at + n || read2 != read {
                break;
            }
            (end, n) = (next_end, n + 1);
        }
        if n < 2 {
            continue;
        }
        plan.member(at, n, &format!("WordBlock{n}"), true)?;
        let name = [Tok { text: g, start: 0, end: 0 }];
        plan.edits.push((from, end, block_copy(p, at, n, &name, read)));
        while s < starts.len() && starts[s] <= end {
            s += 1;
        }
    }
    Some(())
}

fn address(name: &str) -> Option<i64> {
    name.strip_prefix("D_").filter(|d| d.len() == 8).and_then(|d| i64::from_str_radix(d, 16).ok())
}

/// Two statements in a row moving neighbouring words to or from two plain names: the first tokens of each such pair.
fn pairs(t: &[Tok], p: &str, declared: &BTreeMap<String, Vec<String>>, taken: &Plan) -> Vec<usize> {
    let mut out = vec![];
    for from in statement_starts(t) {
        let Some((end, a, None, at, read)) = word_statement(t, from, p) else { continue };
        let Some((end2, b, None, at2, read2)) = word_statement(t, end + 1, p) else { continue };
        if at2 != at + 1 || read2 != read || a == b || declared.contains_key(&a) || declared.contains_key(&b) {
            continue;
        }
        if let (Some(x), Some(y)) = (address(&a), address(&b)) {
            if y - x != 4 {
                continue;
            }
        }
        if !taken.taken(from) && !taken.taken(end2) {
            out.push(from);
        }
    }
    out
}

/// Every other use of the parameter: a word read or written, a float read through its address, a cast of all of it.
fn scalars(t: &[Tok], p: &str, word: &str, plan: &mut Plan) -> Option<()> {
    for i in 0..t.len() {
        if t[i].text != p || plan.taken(i) {
            continue;
        }
        let before = |k: usize| if i >= k { t[i - k].text.as_str() } else { "" };
        let after = |k: usize| t.get(i + k).map_or("", |x| x.text.as_str());
        if after(1) == "[" && after(3) == "]" {
            let at = number(after(2))?;
            if before(1) == "&" {
                // (`*(f32 *) &p[K]`)
                let float = ["f32", "float"].contains(&before(4));
                if !(float && before(2) == ")" && before(3) == "*" && before(5) == "(" && before(6) == "*") {
                    return None;
                }
                plan.member(at, 1, "f32", false)?;
                plan.edits.push((i - 6, i + 3, format!("{p}->{}", member_name(at))));
            } else {
                plan.member(at, 1, word, false)?;
                plan.edits.push((i, i + 3, format!("{p}->{}", member_name(at))));
            }
        } else if before(1) == ")" && after(1) == ";" && before(2) == "*" {
            // (`x = (f32 *) p;`: still a pointer to the record's first word)
        } else if before(1) == "*" && ["=", "(", ",", ";", "{", "}", "return", ""].contains(&before(2)) && [";", ")", ","].contains(&after(1)) {
            plan.member(0, 1, word, false)?;
            plan.edits.push((i - 1, i, format!("{p}->{}", member_name(0))));
        } else {
            return None;
        }
    }
    Some(())
}

fn declarations(members: &BTreeMap<i64, Member>, record: &str, source: &str) -> Option<String> {
    let mut out = String::new();
    let mut sizes: Vec<i64> = members.values().filter(|m| m.block).map(|m| m.words).collect();
    sizes.sort();
    sizes.dedup();
    for n in sizes {
        let line = format!("typedef struct {{ s32 w[{n}]; }} WordBlock{n};\n");
        if source.contains(&line) {
            continue;
        }
        if has_word(source, &format!("WordBlock{n}")) {
            return None;
        }
        out.push_str(&line);
    }
    out.push_str("typedef struct {\n");
    let mut at = 0;
    for (&k, m) in members {
        if k > at {
            out.push_str(&format!("    s32 pad{:X}[{}];\n", at * 4, k - at));
        }
        out.push_str(&format!("    {} {};\n", m.ty, member_name(k)));
        at = k + m.words;
    }
    out.push_str(&format!("}} {record};\n\n"));
    Some(out)
}

fn has_word(text: &str, word: &str) -> bool {
    text.match_indices(word).any(|(i, _)| {
        let before = text[..i].chars().next_back();
        let after = text[i + word.len()..].chars().next();
        !before.is_some_and(|c| c.is_ascii_alphanumeric() || c == '_') && !after.is_some_and(|c| c.is_ascii_alphanumeric() || c == '_')
    })
}

/// Lines that only declare or set a cursor nothing reads any more, dropped.
fn drop_dead_cursors(text: Text, name: &[char], cursors: &[String]) -> Text {
    let Some((start, end)) = find(&text, name) else { return text };
    let clean: String = blank(&text)[start..end].iter().collect();
    let raw: String = text[start..end].iter().collect();
    let mut dead: Vec<&String> = vec![];
    for c in cursors {
        let only_set = clean.lines().filter(|l| has_word(l, c)).all(|l| {
            let l = l.trim();
            let declares = l.strip_suffix(';').is_some_and(|d| {
                let d: Vec<&str> = d.split_whitespace().collect();
                d.len() >= 2 && WORD_TYPES.contains(&d[0]) && d[1..].concat() == format!("*{c}")
            });
            let sets = l.strip_prefix(c.as_str()).is_some_and(|r| {
                let r = r.trim_start();
                r.starts_with('=') && !r.starts_with("==") && r.ends_with(';') && !r.contains('(') && r.matches(';').count() == 1
            });
            declares || sets
        });
        if only_set {
            dead.push(c);
        }
    }
    if dead.is_empty() {
        return text;
    }
    let kept: String = raw
        .split_inclusive('\n')
        .zip(clean.split_inclusive('\n'))
        .filter(|(_, c)| !dead.iter().any(|d| has_word(c, d)))
        .map(|(r, _)| r)
        .collect();
    let mut out = text[..start].to_vec();
    out.extend(kept.chars());
    out.extend_from_slice(&text[end..]);
    out
}

struct Function<'a> {
    source: &'a [char],
    name: &'a [char],
    start: usize,
    body: Vec<Tok>,
    declared: BTreeMap<String, Vec<String>>,
}

/// One child for parameter `p` (a `word *` at token `star - 1` of the signature), or `None`.
fn build(f: &Function, signature: &[Tok], star: usize, with_runs: bool, pair: Option<usize>) -> Option<Text> {
    let (word, p) = (signature[star - 1].text.as_str(), signature[star + 1].text.as_str());
    let record = format!("WordRec_{p}");
    let whole: String = f.source.iter().collect();
    if has_word(&whole, &record) {
        return None;
    }
    let t = &f.body;
    let mut plan = Plan { members: BTreeMap::new(), edits: vec![], cursors: vec![], blocks: 0 };
    if let Some(from) = pair {
        let (end, a, _, at, read) = word_statement(t, from, p)?;
        let (end2, ..) = word_statement(t, end + 1, p)?;
        plan.member(at, 2, "WordBlock2", true)?;
        let name = [Tok { text: "&".into(), start: 0, end: 0 }, Tok { text: a, start: 0, end: 0 }];
        plan.edits.push((from, end2, block_copy(p, at, 2, &name, read)));
    }
    loops(t, p, &f.declared, &mut plan)?;
    braced_copies(t, p, &mut plan)?;
    if with_runs {
        runs(t, p, &mut plan)?;
    }
    if plan.blocks == pair.is_some() as usize {
        return None;
    }
    scalars(t, p, word, &mut plan)?;
    // (the parameter is never set, stepped or shadowed)
    if f.declared.contains_key(p) {
        return None;
    }
    let mut edits: Vec<(usize, usize, String)> =
        plan.edits.iter().map(|(a, b, text)| (t[*a].start, t[*b].end, text.clone())).collect();
    edits.push((signature[star - 1].start, signature[star - 1].end, record.clone()));
    edits.sort_by_key(|e| e.0);
    if edits.windows(2).any(|w| w[0].1 > w[1].0) {
        return None;
    }
    let line = f.source[..f.start].iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1);
    let mut out: Text = f.source[..line].to_vec();
    out.extend(declarations(&plan.members, &record, &whole)?.chars());
    let mut at = line;
    for (a, b, text) in edits {
        out.extend_from_slice(&f.source[at..a]);
        out.extend(text.chars());
        at = b;
    }
    out.extend_from_slice(&f.source[at..]);
    Some(drop_dead_cursors(out, f.name, &plan.cursors))
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some((start, end)) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(opening) = clean[start..end].iter().position(|&c| c == '{').map(|i| i + start) else { return vec![] };
    let Some(closing) = clean[start..end].iter().rposition(|&c| c == '}').map(|i| i + start) else { return vec![] };
    if closing <= opening || !clean[start..end].iter().all(|c| c.is_ascii()) {
        return vec![];
    }
    // (a prototype of the function above it would no longer agree)
    let above: String = clean[..start].iter().collect();
    let own: String = name.iter().collect();
    if has_word(&above, &own) {
        return vec![];
    }
    let signature = tokens(&clean, start, opening);
    let body = tokens(&clean, opening + 1, closing);
    let declared = locals(&body);
    let f = Function { source, name, start, body, declared };
    let mut out = vec![];
    for star in 1..signature.len().saturating_sub(2) {
        let x = texts(&signature[star - 1..star + 3]);
        let (before, after) = (if star >= 2 { signature[star - 2].text.as_str() } else { "" }, x[3]);
        if x[1] != "*" || !["s32", "u32", "int"].contains(&x[0]) || !is_ident(x[2]) || !["(", ","].contains(&before) || ![",", ")"].contains(&after) {
            continue;
        }
        let Some(all) = build(&f, &signature, star, true, None) else { continue };
        let p = x[2];
        let with_runs = {
            let mut plan = Plan { members: BTreeMap::new(), edits: vec![], cursors: vec![], blocks: 0 };
            runs(&f.body, p, &mut plan).is_some() && plan.blocks > 0
        };
        out.push((cs(FAMILY), all));
        if with_runs {
            if let Some(kept) = build(&f, &signature, star, false, None) {
                out.push((cs(FAMILY), kept));
            }
        }
        // (the pairs the blocks of the first child leave alone)
        let mut plan = Plan { members: BTreeMap::new(), edits: vec![], cursors: vec![], blocks: 0 };
        let _ = loops(&f.body, p, &f.declared, &mut plan);
        let _ = braced_copies(&f.body, p, &mut plan);
        let _ = runs(&f.body, p, &mut plan);
        for from in pairs(&f.body, p, &f.declared, &plan).into_iter().take(MAX_PAIRS) {
            if let Some(child) = build(&f, &signature, star, true, Some(from)) {
                out.push((cs(PAIR), child));
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "word_parameter_record_copies.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RESTORE: &str = "\
extern s32 gMode;
extern s32 gCamera[];
extern s32 gOffset[];
extern s32 gParams[];
extern s32 D_80011000;
extern s32 D_80011004;
extern s32 D_80011010;
extern f32 gScale;
extern s32 gTail;

void restore(s32 *arg0) {
    s32 *src;
    s32 *dst;

    dst = gCamera;
    gMode = arg0[0];
    src = arg0 + 1;
    dst = gCamera;
    do {
        { struct block { s32 a,b,c,d; }; *(struct block *)dst = *(struct block *)src; }
        src += 4;
        dst += 4;
    } while (src != arg0 + 0x29);
    { struct block3 { s32 a,b,c; }; *(struct block3 *)gOffset = *(struct block3 *)&arg0[0x29]; }
    gParams[0] = arg0[0x2C];
    gParams[1] = arg0[0x2D];
    D_80011000 = arg0[0x2E];
    D_80011004 = arg0[0x2F];
    D_80011010 = arg0[0x30];
    gScale = *(f32 *)&arg0[0x32];
    gTail = arg0[0x33];
}
";

    fn run(source: &str, name: &str) -> Vec<(String, String)> {
        variants(&cs(source), &cs(name)).into_iter().map(|(f, t)| (f.iter().collect(), t.iter().collect())).collect()
    }

    #[test]
    fn types_the_parameter_and_writes_the_copies_as_assignments() {
        let out = run(RESTORE, "restore");
        let (family, text) = &out[0];
        assert_eq!(family, FAMILY);
        assert!(text.contains("typedef struct { s32 w[40]; } WordBlock40;\n"), "{text}");
        assert!(text.contains(
            "typedef struct {\n    s32 unk0;\n    WordBlock40 unk4;\n    WordBlock3 unkA4;\n    WordBlock2 unkB0;\n    s32 unkB8;\n    \
             s32 unkBC;\n    s32 unkC0;\n    s32 padC4[1];\n    f32 unkC8;\n    s32 unkCC;\n} WordRec_arg0;\n\nvoid restore(WordRec_arg0 *arg0) {"
        ), "{text}");
        assert!(text.contains("    gMode = arg0->unk0;\n    *(WordBlock40 *) gCamera = arg0->unk4;\n    *(WordBlock3 *) gOffset = arg0->unkA4;\n"), "{text}");
        assert!(text.contains("    *(WordBlock2 *) gParams = arg0->unkB0;\n    D_80011000 = arg0->unkB8;\n"), "{text}");
        assert!(text.contains("    gScale = arg0->unkC8;\n    gTail = arg0->unkCC;\n"), "{text}");
        // (the cursors went with the loop)
        assert!(!text.contains("src") && !text.contains("dst"), "{text}");
        // (a second child keeps the run of element stores)
        assert!(out[1].1.contains("    gParams[0] = arg0->unkB0;\n    gParams[1] = arg0->unkB4;\n"), "{}", out[1].1);
    }

    #[test]
    fn offers_neighbouring_word_statements_as_one_block() {
        let out = run(RESTORE, "restore");
        let pairs: Vec<&String> = out.iter().filter(|(f, _)| f == PAIR).map(|(_, t)| t).collect();
        // (D_80011000 and D_80011004 are neighbours; D_80011004 and D_80011010 say they are not)
        assert_eq!(pairs.len(), 1, "{pairs:?}");
        assert!(pairs[0].contains("    *(WordBlock2 *) &D_80011000 = arg0->unkB8;\n    D_80011010 = arg0->unkC0;\n"), "{}", pairs[0]);
        assert!(!pairs[0].contains("D_80011004 ="), "{}", pairs[0]);
    }

    #[test]
    fn writes_a_save_the_other_way_round() {
        let source = "\
void save(s32 *arg0) {
    s32 *src;
    s32 *dst;

    arg0[0] = gMode;
    dst = arg0 + 2;
    src = gCamera;
    do {
        dst[0] = src[0];
        dst[1] = src[1];
        src += 2;
        dst += 2;
    } while (src != gCamera + 8);
}
";
        let out = run(source, "save");
        assert_eq!(out.len(), 1, "{out:?}");
        assert!(out[0].1.contains("    s32 unk0;\n    s32 pad4[1];\n    WordBlock8 unk8;\n} WordRec_arg0;"), "{}", out[0].1);
        assert!(out[0].1.contains("    arg0->unk0 = gMode;\n    arg0->unk8 = *(WordBlock8 *) gCamera;\n}"), "{}", out[0].1);
    }

    #[test]
    fn declines_without_a_copy_or_with_another_use() {
        // (word reads alone are another repair's)
        assert!(run("void f(s32 *arg0) {\n    gMode = arg0[0];\n    gTail = arg0[1];\n}\n", "f").is_empty());
        // (the parameter handed on)
        let handed = RESTORE.replace("    gTail = arg0[0x33];\n", "    gTail = arg0[0x33];\n    g(arg0);\n");
        assert!(run(&handed, "restore").is_empty());
        // (a variable subscript)
        let indexed = RESTORE.replace("gTail = arg0[0x33];", "gTail = arg0[gMode];");
        assert!(run(&indexed, "restore").is_empty());
        // (a word read inside a block)
        let inside = RESTORE.replace("gTail = arg0[0x33];", "gTail = arg0[3];");
        assert!(run(&inside, "restore").is_empty());
        // (a loop that does more than copy)
        let busy = RESTORE.replace("        src += 4;\n", "        src += 4;\n        gTail = 1;\n");
        assert!(run(&busy, "restore").is_empty());
        // (a prototype above would disagree)
        assert!(run(&format!("void restore(s32 *);\n{RESTORE}"), "restore").is_empty());
    }
}
