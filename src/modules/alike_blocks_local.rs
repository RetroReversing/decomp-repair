//! One local for the same value of several look-alike blocks, those in which the target keeps it in one register, and a test that
//! never holds at the end of each of them.
//!
//! ```text
//! { T *h = a; T *o; u32 b; b = *k; .. o = h + b; if (o) .. }     u32 b_;
//! { T *h = c; T *o; u32 b; b = *k; .. o = h + b; if (o) .. }  -> { T *h = a; T *o; b_ = *k; .. if (o) .. if ((u16)(u32) b_ & 0x10000) o = 0; }
//! ```
//!
//! Such a row of blocks is what a helper called over and over leaves once it is written out (`static_helper_opened`). In a block of
//! its own a value belongs to local-alloc and has the first free register in all of them; a target where some blocks use another
//! one had a variable of the function there. Taken one block at a time nothing improves until the last, so the blocks are chosen
//! together: an instruction with one register open that the target has exactly once a block says which blocks go together. The
//! test keeps the local alive to the block's end (a halfword has no bit 16, so it leaves no code), which is what makes it clash
//! with the others.
//!
//! No JSON rule: the blocks to change come from the target's registers, and each local's mentions from its scope.
use super::integer_repair_support::edit;
use super::pattern_repairs::{re, Edit};
use super::scoped_locals::{read, Locals};
use super::{cs, escape, RustRepairMeta};
use crate::scan::py_isspace;
use std::collections::BTreeMap;

type Text = Vec<char>;

const FAMILY: &str = "alike_blocks_local";
const LIMIT: usize = 60;
/// Fewer look-alike blocks than this are left to `shared_value_local`.
const FEWEST: usize = 3;
/// For a search that asks for all of them.
const MOST: usize = 2000;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "alike_blocks_local",
    families: &["alike_blocks_local"],
    needs: &["source", "name", "asm"],
    order: 192,
    lanes: &["beam", "local"],
    archs: &["arm"],
    directives: false,
    sdk: false,
};

/// The sets of blocks the target treats alike: `adds r0, r0, *` found once a block has r1 in some and r4 in others.
fn alike(asm: &[char], blocks: usize) -> Vec<Vec<usize>> {
    let text: String = asm.iter().collect();
    let register = re(r"\br(?:1[0-2]|\d)\b");
    let mut shapes: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for line in text.lines() {
        let line = cs(line.split('@').next().unwrap_or("").trim());
        if line.is_empty() || line.contains(&':') || line[0] == '.' || line.contains(&'{') {
            continue;
        }
        for m in register.find_all(&line) {
            let (s, e) = (m[0].unwrap(), m[1].unwrap());
            let shape: String = line[..s].iter().chain(&['*']).chain(&line[e..]).collect();
            shapes.entry(shape).or_default().push(line[s..e].iter().collect());
        }
    }
    let mut out: Vec<(usize, Vec<usize>)> = vec![];
    for found in shapes.values().filter(|f| f.len() == blocks) {
        let mut names: Vec<&String> = found.iter().collect();
        names.sort();
        names.dedup();
        for name in names {
            let set: Vec<usize> = (0..blocks).filter(|&k| found[k] == *name).collect();
            if set.len() < 2 {
                continue;
            }
            match out.iter_mut().find(|o| o.1 == set) {
                Some(o) => o.0 += 1,
                None => out.push((1, set)),
            }
        }
    }
    // what most instructions say first, all the blocks together last
    out.sort_by_key(|o| (o.1.len() == blocks, std::cmp::Reverse(o.0)));
    out.into_iter().map(|o| o.1).collect()
}

/// `base_12` and `base` are one name of two blocks.
fn stem(name: &[char]) -> String {
    let name: String = name.iter().collect();
    match name.rsplit_once('_') {
        Some((a, b)) if !a.is_empty() && !b.is_empty() && b.chars().all(|c| c.is_ascii_digit()) => a.into(),
        _ => name,
    }
}

/// A block of the function: its braces and the locals declared in it or in the blocks inside, in order.
struct Block {
    span: (usize, usize),
    vars: Vec<usize>,
}

/// The longest run of blocks of the function's body that declare the same locals.
fn row(l: &Locals) -> Vec<Block> {
    let clean = &l.part.clean;
    let mut open: Vec<usize> = vec![];
    let mut blocks = vec![];
    for at in l.part.opening + 1..l.part.end - 1 {
        match clean[at] {
            '{' => open.push(at),
            '}' => {
                let Some(from) = open.pop() else { break }; // the function's own
                let before = (0..from).rev().find(|&k| !py_isspace(clean[k])).map_or('{', |k| clean[k]);
                if open.is_empty() && matches!(before, ';' | '{' | '}') {
                    let vars = (0..l.vars.len()).filter(|&v| !l.vars[v].param && from <= l.vars[v].scope.0 && l.vars[v].scope.1 <= at + 1).collect();
                    blocks.push(Block { span: (from, at + 1), vars });
                }
            }
            _ => {}
        }
    }
    let shape = |b: &Block| b.vars.iter().map(|&v| format!("{}{} {}", l.vars[v].base, "*".repeat(l.vars[v].stars), stem(&l.vars[v].name))).collect::<Vec<_>>().join(";");
    let mut rows: BTreeMap<String, Vec<Block>> = BTreeMap::new();
    for b in blocks.into_iter().filter(|b| !b.vars.is_empty()) {
        rows.entry(shape(&b)).or_default().push(b);
    }
    rows.into_values().max_by_key(|r| r.len()).unwrap_or_default()
}

/// The blocks with their initialisers as statements after the declarations, in the same order: only a statement can be weighed by a
/// fence, moved or set in another variable.
fn undeclared(source: &[char], l: &Locals, blocks: &[Block]) -> Text {
    let clean = &l.part.clean;
    let mut edits: Vec<Edit> = vec![];
    for b in blocks {
        let mut scopes: Vec<(usize, usize)> = b.vars.iter().map(|&v| l.vars[v].scope).collect();
        scopes.sort();
        scopes.dedup();
        for scope in scopes {
            let mut mine: Vec<&super::scoped_locals::Var> = b.vars.iter().map(|&v| &l.vars[v]).filter(|v| v.scope == scope).collect();
            mine.sort_by_key(|v| v.statement.0);
            let list = |v: &super::scoped_locals::Var| v.init.is_some_and(|i| (i.0..i.1).find(|&k| !py_isspace(clean[k])).is_some_and(|k| clean[k] == '{'));
            if mine.iter().all(|v| v.init.is_none()) || mine.iter().any(|v| v.siblings > 1 || list(v) || v.bytes().is_none()) {
                continue;
            }
            let last = mine.last().unwrap().statement.1;
            let mut sets = String::new();
            // `p = &o;` after the loads: a fence around a load above it leaves `o` in a register, one below puts it on the stack
            let value = |v: &super::scoped_locals::Var| v.init.map(|i| clean[i.0..i.1].iter().collect::<String>()).unwrap_or_default();
            let address = |v: &super::scoped_locals::Var| {
                let word: String = escape(&v.name).iter().collect();
                let local = value(v).trim().strip_prefix('&').is_some_and(|o| l.vars.iter().any(|x| x.name == cs(o.trim())));
                local && !mine.iter().any(|o| re(&format!(r"\b{word}\b")).search(&cs(&value(o)), 0).is_some())
            };
            let (above, below): (Vec<&super::scoped_locals::Var>, Vec<&super::scoped_locals::Var>) = mine.iter().copied().partition(|v| !address(v));
            for v in above.iter().chain(&below) {
                if let Some((from, to)) = v.init {
                    let end = v.statement.1 - 1;
                    let sign = (v.at.1..from).find(|&k| clean[k] == '=').unwrap_or(from - 1);
                    edits.push((sign, end, vec![]));
                    sets += &format!(" {} = {};", v.name.iter().collect::<String>(), clean[from..to].iter().collect::<String>().trim());
                }
            }
            edits.push((last, last, cs(&sets)));
        }
    }
    edit(source, &edits)
}

/// The edits that put `v` of one block into the function's `name`; `None` when it has an initialiser still, or its address is taken.
fn moved(l: &Locals, v: usize, name: &str) -> Option<Vec<Edit>> {
    let clean = &l.part.clean;
    let me = &l.vars[v];
    if me.pinned || me.siblings > 1 {
        return None;
    }
    let mut edits: Vec<Edit> = l.of(v).map(|(s, e)| (s, e, cs(name))).collect();
    if me.init.is_some() {
        return None;
    }
    edits.push((me.statement.0, me.statement.1, vec![]));
    Some(edits)
}

/// `T *k = &G;` of every block as one local, set where the first of them did.
fn one_address(source: &[char], l: &Locals, blocks: &[Block], v: usize, name: &str) -> Option<Text> {
    let clean = &l.part.clean;
    // the one statement that sets it, and the address it takes
    let given = |b: &Block| -> Option<((usize, usize), String)> {
        let me = &l.vars[b.vars[v]];
        let mut sets = l.steps.iter().filter(|s| s.writes.contains(&b.vars[v]));
        let (one, more) = (sets.next()?, sets.next());
        let text: String = clean[one.span.0..one.span.1].iter().filter(|c| !py_isspace(**c)).collect();
        let m = re(r"[A-Za-z_]\w*=((?:\([\w\s]+\*+\))?&[A-Za-z_]\w*);\Z").match_at(&cs(&text), 0)?;
        (!me.pinned && me.siblings == 1 && me.init.is_none() && more.is_none()).then(|| (one.span, cs(&text)[m[2].unwrap()..m[3].unwrap()].iter().collect()))
    };
    let first = given(&blocks[0])?.1;
    let global = first.rsplit('&').next()?.to_string();
    if !blocks.iter().all(|b| given(b).is_some_and(|g| g.1 == first)) || l.vars.iter().any(|o| o.name == cs(&global)) {
        return None;
    }
    let kind = &l.vars[blocks[0].vars[v]];
    let mut edits: Vec<Edit> = vec![(l.part.opening + 1, l.part.opening + 1, cs(&format!(" {}{name};", kind.spelled()))), ];
    // where the first block took it when that always runs, so its loads keep their order; else above the block
    let here = given(&blocks[0])?.0;
    let depth = clean[blocks[0].span.0..here.0].iter().fold(0i32, |d, c| d + (*c == '{') as i32 - (*c == '}') as i32);
    let before = (0..here.0).rev().find(|&k| !py_isspace(clean[k])).map_or('{', |k| clean[k]);
    let always = depth == 1 && matches!(before, ';' | '{' | '}');
    if !always {
        edits.push((blocks[0].span.0, blocks[0].span.0, cs(&format!("{name} = {first}; "))));
    }
    for (n, b) in blocks.iter().enumerate() {
        let me = &l.vars[b.vars[v]];
        let set = given(b)?.0;
        edits.push((me.statement.0, me.statement.1, vec![]));
        edits.push((set.0, set.1, if n == 0 && always { cs(&format!("{name} = {first};")) } else { vec![] }));
        edits.extend(l.of(b.vars[v]).filter(|m| m.0 < set.0 || set.1 <= m.0).map(|(s, e)| (s, e, cs(name))));
    }
    Some(edit(source, &edits))
}

/// The places between the statements of a block and of the plain blocks in it, after their declarations.
fn seams(l: &Locals, block: &Block) -> Vec<usize> {
    let clean = &l.part.clean;
    let follows = re(r"\s*(?:else|while)\b");
    let mut out = vec![];
    // whether statements stand on their own at each depth
    let mut plain = vec![true];
    let (mut round, mut before) = (0i32, '{');
    for k in block.span.0 + 1..block.span.1 - 1 {
        match clean[k] {
            '(' => round += 1,
            ')' => round -= 1,
            '{' => plain.push(*plain.last().unwrap() && matches!(before, ';' | '{' | '}')),
            '}' => {
                plain.pop();
            }
            _ => {}
        }
        if round == 0 && matches!(clean[k], ';' | '}') && *plain.last().unwrap_or(&false) && follows.match_at(clean, k + 1).is_none() {
            let at = k + 1;
            let scope = l.vars.iter().filter(|v| v.scope.0 < at && at < v.scope.1).map(|v| v.scope.0).max().unwrap_or(0);
            if !l.vars.iter().any(|v| v.scope.0 == scope && (v.statement.0 >= at || v.statement.1 == at)) {
                out.push(at);
            }
        }
        if !py_isspace(clean[k]) {
            before = clean[k];
        }
    }
    out
}

pub fn moves(source: &[char], name: &[char], asm: &[char]) -> Vec<Text> {
    let Some(l) = read(source, name) else { return vec![] };
    let blocks = row(&l);
    if blocks.len() < FEWEST {
        return vec![];
    }
    let source = &undeclared(source, &l, &blocks);
    let Some(l) = read(source, name) else { return vec![] };
    let blocks = row(&l);
    if blocks.len() < FEWEST {
        return vec![];
    }
    let clean = &l.part.clean;
    let fresh = (0..).map(|n| if n == 0 { "alike_".to_string() } else { format!("alike{n}_") }).find(|n| re(&format!(r"\b{n}\b")).search(clean, 0).is_none()).unwrap();
    let bit = 16 + re(r"&\s*0[xX][0-9a-fA-F]+0000\b").find_all(source).len() % 12;
    let seams: Vec<Vec<usize>> = blocks.iter().map(|b| seams(&l, b)).collect();
    let mut out: Vec<(usize, Text)> = vec![];
    // one address every block takes: a local of the function set once above them, which can then be weighed
    for v in 0..blocks[0].vars.len() {
        if let Some(text) = one_address(source, &l, &blocks, v, &fresh) {
            out.push((0, text));
        }
    }
    for (nth, set) in alike(asm, blocks.len()).iter().enumerate() {
        for v in 0..blocks[0].vars.len() {
            let kind = &l.vars[blocks[0].vars[v]];
            let declared: Edit = (l.part.opening + 1, l.part.opening + 1, cs(&format!(" {}{}{fresh};", kind.spelled(), if kind.stars > 0 { "" } else { " " })));
            let Some(shared) = set.iter().map(|&b| moved(&l, blocks[b].vars[v], &fresh)).collect::<Option<Vec<_>>>() else { continue };
            let shared: Vec<Edit> = std::iter::once(declared).chain(shared.into_iter().flatten()).collect();
            out.push((nth, edit(source, &shared)));
            let count = seams[set[0]].len();
            if kind.bytes() != Some(4) || set.iter().any(|&b| seams[b].len() != count) {
                continue;
            }
            for p in 0..count {
                for y in (0..blocks[0].vars.len()).filter(|&y| y != v) {
                    let fits = set.iter().all(|&b| {
                        let (at, value, other) = (seams[b][p], &l.vars[blocks[b].vars[v]], &l.vars[blocks[b].vars[y]]);
                        let set_before = value.init.is_none() && l.of(blocks[b].vars[v]).next().is_some_and(|m| m.0 < at);
                        set_before && other.bytes() == Some(4) && other.scope.0 < at && at < other.scope.1 && other.statement.1 <= at
                    });
                    if !fits {
                        continue;
                    }
                    let tested = |without: Option<usize>| -> Text {
                        let mut edits = shared.clone();
                        for &b in set.iter().filter(|b| Some(**b) != without) {
                            let other: String = l.vars[blocks[b].vars[y]].name.iter().collect();
                            edits.push((seams[b][p], seams[b][p], cs(&format!(" if ((u16)(u32) {fresh} & 0x{:X}) {other} = 0;", 1u32 << bit))));
                        }
                        edit(source, &edits)
                    };
                    // the later in the block, the longer the value lives
                    out.push((nth + 1 + count - p, tested(None)));
                    // one block may need the register the test takes: all but it
                    if p + 1 == count && set.len() > 2 {
                        out.extend(set.iter().map(|&b| (nth + 20, tested(Some(b)))));
                    }
                }
            }
        }
    }
    out.sort_by_key(|o| o.0);
    out.truncate(MOST);
    out.into_iter().map(|o| o.1).collect()
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    moves(source, name, asm).into_iter().take(LIMIT).map(|t| (cs(FAMILY), t)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "alike_blocks_local.variants" => Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2])), |(f, t)| tuple(&[s(f), s(t)]))),
        "alike_blocks_local.moves" => Some(list(&moves(&text(a[0]), &text(a[1]), &text(a[2])), |t| s(t))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ASM: &str = "f:\n\tldr r0, [r0]\n\tadds r0, r0, r1\n\tldr r0, [r0]\n\tadds r0, r0, r4\n\tldr r0, [r0]\n\tadds r0, r0, r4 @ again\n\tbx lr\n";

    fn all(source: &str) -> Vec<String> {
        moves(&cs(source), &cs("f"), &cs(ASM)).into_iter().map(|t| t.into_iter().collect()).collect()
    }

    #[test]
    fn the_blocks_with_one_register_share_a_local() {
        assert_eq!(alike(&cs(ASM), 3), vec![vec![1, 2], vec![0, 1, 2]]);
        let out = all("void f(void) {\n    { T *o; u32 b = K; o = g(b); if (o) o->x = 1; }\n    { T *o_2; u32 b_2 = K; o_2 = g(b_2); if (o_2) o_2->x = 1; }\n    { T *o_3; u32 b_3 = K; o_3 = g(b_3); if (o_3) o_3->x = 1; }\n}\n");
        let plain = "{ T *o; u32 b ; b = K; o = g(b); if (o) o->x = 1; }\n    { T *o_2;  alike_ = K; o_2 = g(alike_); if (o_2) o_2->x = 1; }\n    { T *o_3;  alike_ = K;";
        assert!(out[0].contains("void f(void) { T *alike_;") || out[0].contains("{ u32 alike_;"), "{}", out[0]);
        assert!(out.iter().any(|t| t.contains(plain)), "{out:#?}");
        let tested = "o_2->x = 1; if ((u16)(u32) alike_ & 0x10000) o_2 = 0; }";
        assert!(out.iter().any(|t| t.contains(tested) && t.contains("o_3->x = 1; if ((u16)(u32) alike_ & 0x10000) o_3 = 0; }")), "{out:#?}");
    }

    #[test]
    fn an_address_every_block_takes_is_set_once() {
        let one = |n: &str| format!("{{ T *o; u32 *k = &G; u32 b = *k; o = g({n}, b); if (o) o->x = 1; }}\n    ");
        let out = all(&format!("void f(u32 n) {{\n    h();\n    {}{}{}\n}}\n", one("1"), one("2"), one("3")));
        let block = "{ T *o;  u32 b ; alike_ = &G; b = *alike_; o = g(1, b);";
        assert!(out[0].contains("{ u32 *alike_;") && out[0].contains(block) && out[0].matches("&G").count() == 1, "{}", out[0]);
    }

    #[test]
    fn the_address_of_a_local_is_taken_after_the_loads() {
        let one = "{ T *o; T **p = &o; u32 b = K; *p = g(b); if (o) o->x = 1; }\n    ";
        let out = all(&format!("void f(void) {{\n    {}\n}}\n", one.repeat(3)));
        assert!(out[0].contains("{ T *o; T **p ; u32 b ; b = K; p = &o; *p = g(b);"), "{}", out[0]);
    }

    #[test]
    fn blocks_that_differ_or_are_few_stay() {
        assert!(all("void f(void) {\n    { u32 a; a = g(); h(a); }\n    { u32 a; a = g(); h(a); }\n}\n").is_empty());
        assert!(all("void f(void) {\n    { u32 a; a = g(); h(a); }\n    { u8 a; a = g(); h(a); }\n    { u32 c; c = g(); h(c); }\n}\n").is_empty());
    }

    #[test]
    fn a_local_whose_address_is_taken_stays() {
        let one = "{ u32 a; g(&a); h(a); }\n    ";
        assert!(all(&format!("void f(void) {{\n    {}\n}}\n", one.repeat(3))).is_empty());
    }
}
