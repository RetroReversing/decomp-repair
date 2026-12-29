//! disjoint_local_merge_repairs.py: two locals of one type whose lives never overlap, written as one variable. Complete.
use super::csource::code_only;
use super::integer_repair_support::{address_taken, locals_for, view, Decl, View, IDENT};
use super::guarded_loop_for::written_before_read;
use super::integer_lifetime_repairs::goto_loops;
use super::line_scan::{apply, lines, loops};
use super::local_flow::{analyze, Flow};
use super::pattern_repairs::{close_paren, group, re, rstrip, slice, slice_from, span, Edit};
use super::statement_scope_weight::statement_end;
use super::wave3_m_util::finditer;
use super::{cs, escape};
use std::collections::HashMap;

type Text = Vec<char>;

const FAMILY: &str = "disjoint_local_merge";
const SWAP_FAMILY: &str = "disjoint_local_merge_swap";
const LIMIT: usize = 12;
const HOIST_LIMIT: usize = 8;
const LOOP_LIMIT: usize = 8;
const LOOP_TOTAL: usize = 24;
const WIDTH_LIMIT: usize = 6;
const WORD: &[&str] = &["s32", "u32", "int", "unsigned", "unsigned int", "signed int"];
const LONG: &[&str] = &["long", "unsigned long", "long int", "unsigned long int"];
const NARROW: &[&str] = &["char", "signed char", "unsigned char", "s8", "u8", "s16", "u16", "short", "unsigned short"];

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn among(list: &[&str], t: &[char]) -> bool {
    list.iter().any(|k| cs(k) == t)
}

fn long_locals(part: &View) -> Vec<Decl> {
    let mut found = vec![];
    let decl = re(&format!(r"\b((?:unsigned\s+)?long(?:\s+int)?)\s+({IDENT})\s*;"));
    for m in finditer(&decl, &part.clean, part.opening + 1, part.end) {
        let (s, e) = span(&m, 0);
        let prefix = rstrip(slice(&part.clean, part.opening + 1, s));
        if let Some(&last) = prefix.last() {
            if !";{}".contains(last) {
                continue;
            }
        }
        let name = group(&part.clean, &m, 2);
        let mentions = re(&format!(
            r"\b(?:unsigned\s+)?(?:long|char|short|int|float|double|void)\s*\**\s*{}\s*(?=[;=,\[])",
            esc(name)
        ))
        .find_all(part.body())
        .len();
        if mentions == 1 && !address_taken(part.body(), name) {
            found.push(Decl { start: s, end: e, type_span: span(&m, 1), name_span: span(&m, 2) });
        }
    }
    found
}

fn assigned_first(part: &View, name: &[char], start: usize) -> bool {
    let Some(first) = re(&format!(r"(?<![\w.>]){}\b", esc(name))).search(slice(&part.clean, start, part.end), 0) else { return false };
    let at = start + first[0].unwrap();
    let before = rstrip(slice(&part.clean, part.opening + 1, at));
    let ok = before.last().is_none_or(|c| ";{}:".contains(*c));
    ok && re(&format!(r"{}\s*=(?!=)", esc(name))).match_at(slice(&part.clean, at, at + name.len() + 6), 0).is_some()
}

/// `_python_block(clean, at, opening)`: (open, close) offsets of the innermost brace block around `at`.
fn block(clean: &[char], at: usize, opening: usize) -> (usize, usize) {
    let (mut depth, mut index) = (0i64, at);
    while index > opening {
        index -= 1;
        if clean[index] == '}' {
            depth += 1;
        } else if clean[index] == '{' {
            if depth == 0 {
                break;
            }
            depth -= 1;
        }
    }
    let mut level = 0i64;
    for c in index..clean.len() {
        if clean[c] == '{' {
            level += 1;
        }
        if clean[c] == '}' {
            level -= 1;
        }
        if level == 0 {
            return (index, c);
        }
    }
    (index, clean.len())
}

fn tie_operand(part: &View, name: &[char]) -> bool {
    let region = slice(&part.clean, part.opening, part.end);
    let n = esc(name);
    if re(&format!(r"(?<![\w.>]){n}\b")).find_all(region).len() != 3 {
        return false;
    }
    re(&format!(r"(?<![=!<>])=(?!=)\s*(?:{IDENT}\s*[&|^+*]\s*{n}|{n}\s*[&|^+*]\s*{IDENT})\s*;")).search(region, 0).is_some()
}

fn swapped(source: &[char], name: &[char], start: usize, end: usize) -> Vec<Edit> {
    let pattern = re(&format!(r"((?<![=!<>])=(?!=)\s*)({IDENT})(\s*)([&|^+*])(\s*){}(\s*;)", esc(name)));
    let region = slice(source, start, end);
    let mut out = vec![];
    for m in finditer(&pattern, region, 0, region.len()) {
        if group(region, &m, 2) == name {
            continue;
        }
        let mut r: Text = group(region, &m, 1).to_vec();
        r.extend_from_slice(name);
        for k in [3usize, 4, 5] {
            r.extend_from_slice(group(region, &m, k));
        }
        r.extend_from_slice(group(region, &m, 2));
        r.extend_from_slice(group(region, &m, 6));
        out.push((start + m[0].unwrap(), start + m[1].unwrap(), r));
    }
    out
}

#[derive(PartialEq, Eq, Hash, Clone, Copy)]
enum Kind {
    Plain,
    Hoist,
    Loop,
    Width,
}

/// A top-tested loop can read its header again after the last textual use there.
fn top_tested_ranges(part: &View) -> Vec<(usize, usize, usize)> {
    let clean = code_only(&part.clean);
    let start = part.opening + 1;
    let end = part.end - 1;
    re(r"\b(?:for|while)\s*\(").find_all(slice(&clean, start, end))
        .into_iter()
        .map(|matched| {
            let head = start + matched[0].unwrap();
            let paren = start + matched[1].unwrap() - 1;
            let head_end = close_paren(&clean, paren).filter(|&p| p <= end).unwrap_or(end);
            // If the nested statement cannot be read, keep the header's values live to the end.
            let loop_end = statement_end(&clean, head_end, end).ok().flatten()
                .filter(|&p| p <= end).unwrap_or(end);
            (head, head_end, loop_end)
        })
        .collect()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let mut out = text_order(source, name);
    for child in flow_merges(source, name) {
        if !out.iter().any(|(_, t)| *t == child) {
            out.push((FAMILY.to_string(), child));
        }
    }
    for child in scoped_merges(source, name) {
        if !out.iter().any(|(_, t)| *t == child) {
            out.push((FAMILY.to_string(), child));
        }
    }
    for child in cast_pointer_pairs(source, name) {
        if !out.iter().any(|(_, t)| *t == child) {
            out.push((FAMILY.to_string(), child));
        }
    }
    out
}

/// The merges the text's order shows, and the goto functions' pairs: what the repairs that build on a merge start from.
pub fn text_order(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let mut out = merges(source, name);
    out.extend(suffix_pairs_together(source, name).map(|child| (FAMILY.to_string(), child)));
    if let Some(child) = suffix_pointers_together(source, name) {
        if !out.iter().any(|(_, t)| *t == child) {
            out.push((FAMILY.to_string(), child));
        }
    }
    out.extend(goto_pairs(source, name).into_iter().map(|child| (FAMILY.to_string(), child)));
    out
}

const FLOW_CANDIDATES: usize = 24;
const FLOW_SINGLES: usize = 4;
const FLOW_PAIRS: usize = 8;
const FLOW_TRIPLES: usize = 8;
const FLOW_SCRATCH: usize = 12;
const FLOW_PER_LOCAL: usize = 3;
const FLOW_THREE_PAIRS: usize = 15; // every way to pair up six

/// Merges decided by following the values along the paths, not by the text's order, and several of them in one child.
/// A value only the conditions of an `if` ladder read can share the variable its arms set, though the two lives overlap
/// in the text. And a float merge alone often moves nothing, or makes it worse, where two of them (two sqrt lengths into
/// the limit, an error term into the stiffness) or three locals in one (a denominator and both arms' lengths) are what
/// the target's register allocation asks for (KMC GCC 2.7.2: the shared variable is one global pseudo).
fn flow_merges(source: &[char], name: &[char]) -> Vec<Text> {
    let Some(part) = view(source, name) else { return vec![] };
    let declaration = re(r"(?<=[\n;{])[ \t]*((?:register[ \t]+)?(?:s8|u8|s16|u16|s32|u32|int|f32|f64|float|double))[ \t]+([A-Za-z_]\w*)[ \t]*;[ \t]*\n");
    struct Local {
        kind: Text,
        name: Text,
        decl: (usize, usize),
        first: usize,
        last: usize,
        sets: usize,
    }
    let mut locals: Vec<Local> = vec![];
    let mut decls: Vec<Decl> = vec![];
    for m in finditer(&declaration, &part.clean, part.opening + 1, part.end) {
        let (kind, local) = (group(&part.clean, &m, 1).to_vec(), group(&part.clean, &m, 2).to_vec());
        let mention = re(&format!(r"(?<![\w.>]){}\b", esc(&local)));
        let uses: Vec<usize> = finditer(&mention, &part.clean, m[1].unwrap(), part.end).iter().map(|u| u[0].unwrap()).collect();
        let set = re(r"\w+\s*=(?!=)");
        let sets = uses.iter().filter(|&&at| set.match_at(&part.clean, at).is_some()).count();
        let written = uses.first().is_some_and(|&at| set.match_at(&part.clean, at).is_some());
        if written && !address_taken(part.body(), &local) {
            let end = m[5].unwrap() + part.clean[m[5].unwrap()..].iter().position(|&c| c == ';').unwrap() + 1;
            decls.push(Decl { start: m[2].unwrap(), end, type_span: span(&m, 1), name_span: span(&m, 2) });
            locals.push(Local { kind, name: local, decl: span(&m, 0), first: uses[0], last: *uses.last().unwrap(), sets });
        }
    }
    if locals.len() < 2 {
        return vec![];
    }
    let Some(flow) = analyze(source, name, Some(&decls), false) else { return vec![] };
    let count = locals.len();
    let mut free = vec![vec![false; count]; count];
    // (gap between the two lives in the text, the earlier declared, the later declared)
    let mut candidates: Vec<(usize, usize, usize)> = vec![];
    for i in 0..count {
        for j in i + 1..count {
            let (a, b) = (&locals[i], &locals[j]);
            if a.kind == b.kind && !interfere(&flow, &a.name, &b.name) {
                free[i][j] = true;
                free[j][i] = true;
                candidates.push((b.first.saturating_sub(a.last).max(a.first.saturating_sub(b.last)), i, j));
            }
        }
    }
    candidates.sort();
    // Every local of a group is written as its first declared one.
    let child = |groups: &[Vec<usize>]| -> Text {
        let mut edits: Vec<Edit> = vec![];
        for members in groups {
            let keep = *members.iter().min().unwrap();
            for &gone in members.iter().filter(|&&k| k != keep) {
                let local = &locals[gone];
                edits.push((local.decl.0, local.decl.1, vec![]));
                for u in finditer(&re(&format!(r"(?<![\w.>]){}\b", esc(&local.name))), &part.clean, local.decl.1, part.end) {
                    edits.push((u[0].unwrap(), u[1].unwrap(), locals[keep].name.clone()));
                }
            }
        }
        edits.sort_by_key(|e| e.0);
        apply(source, &edits)
    };
    // Alone, only where the lives overlap in the text: the text-order merges above have the others.
    let mut out: Vec<Text> = candidates.iter().filter(|c| c.0 == 0).take(FLOW_SINGLES).map(|&(_, i, j)| child(&[vec![i, j]])).collect();
    // Several at once only for float locals: that is where one merge alone was measured to lead nowhere, and every
    // integer pair would double what the module offers over the functions that have nothing to gain from it.
    let float = |k: usize| matches!(locals[k].kind.iter().collect::<String>().trim_start_matches("register").trim(), "f32" | "f64" | "float" | "double");
    // One float merge pays most between the locals the function sets most often: a scratch variable is what a programmer
    // sets again and again, and the more lives it holds the higher it ranks for a register. Of 431 pairs in a tyre
    // solver the best one (125 -> 85) joins a local set three times to one set four times, far apart in the text.
    let mut scratch: Vec<&(usize, usize, usize)> = candidates.iter().filter(|c| float(c.1)).collect();
    scratch.sort_by_key(|c| (std::cmp::Reverse(locals[c.1].sets + locals[c.2].sets), **c));
    let mut tries = vec![0; count];
    let mut left = FLOW_SCRATCH;
    for &&(_, i, j) in &scratch {
        if left == 0 {
            break;
        }
        if tries[i] >= FLOW_PER_LOCAL || tries[j] >= FLOW_PER_LOCAL {
            continue;
        }
        tries[i] += 1;
        tries[j] += 1;
        left -= 1;
        let merged = child(&[vec![i, j]]);
        if !out.contains(&merged) {
            out.push(merged);
        }
    }
    let top: Vec<(usize, usize, usize)> = candidates.into_iter().filter(|c| float(c.1)).take(FLOW_CANDIDATES).collect();
    // Two locals one function fills (`len = sqrtf(..)` in one arm, `f = sqrtf(..)` in another) are what a programmer
    // wrote one variable for, however far apart: groups with such a pair come first, as the caps cut by rank.
    let call: Vec<Option<Text>> = locals
        .iter()
        .map(|l| {
            let filled = re(&format!(r"(?<![\w.>]){}\s*=\s*([A-Za-z_]\w*)\s*\(", esc(&l.name)));
            finditer(&filled, &part.clean, part.opening + 1, part.end).first().map(|m| group(&part.clean, m, 1).to_vec())
        })
        .collect();
    let unlike = |members: &[usize]| !members.iter().enumerate().any(|(n, &p)| call[p].is_some() && members[n + 1..].iter().any(|&q| call[p] == call[q]));
    let mut pairs: Vec<((bool, usize), Vec<Vec<usize>>)> = vec![];
    let mut triples: Vec<((bool, usize), Vec<usize>)> = vec![];
    for (x, &(_, a, b)) in top.iter().enumerate() {
        for (y, &(_, c, d)) in top.iter().enumerate().skip(x + 1) {
            let shared = [c, d].iter().filter(|&&k| k == a || k == b).count();
            if shared == 0 {
                pairs.push(((unlike(&[a, b]) && unlike(&[c, d]), x + y), vec![vec![a, b], vec![c, d]]));
                continue;
            }
            let mut members = vec![a, b, c, d];
            members.sort();
            members.dedup();
            if members.len() == 3
                && members.iter().all(|&p| members.iter().all(|&q| p == q || free[p][q]))
                && !triples.iter().any(|(_, m)| *m == members)
            {
                triples.push(((unlike(&members), x + y), members));
            }
        }
    }
    // Three merges at once, where that pairs up every float local but at most one: a function written with one local per
    // value whose source had half as many. Each of the three alone, and any two, scored worse than all of them.
    let floats = (0..count).filter(|&k| float(k)).count();
    let mut threes: Vec<(usize, Vec<Vec<usize>>)> = vec![];
    if floats == 6 || floats == 7 {
        for (x, &(_, a, b)) in top.iter().enumerate() {
            for (y, &(_, c, d)) in top.iter().enumerate().skip(x + 1) {
                for (z, &(_, e, f)) in top.iter().enumerate().skip(y + 1) {
                    let mut members = vec![a, b, c, d, e, f];
                    members.sort();
                    members.dedup();
                    if members.len() == 6 {
                        threes.push((x + y + z, vec![vec![a, b], vec![c, d], vec![e, f]]));
                    }
                }
            }
        }
    }
    threes.sort();
    pairs.sort();
    triples.sort();
    out.extend(threes.iter().take(FLOW_THREE_PAIRS).map(|(_, g)| child(g)));
    out.extend(pairs.iter().take(FLOW_PAIRS).map(|(_, g)| child(g)));
    out.extend(triples.iter().take(FLOW_TRIPLES).map(|(_, m)| child(std::slice::from_ref(m))));
    out
}

const SCOPED_CHILDREN: usize = 8;
const SCOPED_PER_TYPE: usize = 4;
const SCOPED_LOCALS: usize = 8; // of one type: beyond it the ways to share them are too many to try

/// A function typed with one local per value, some of them declared in the blocks that use them, written with as few
/// variables as the lives of its values allow: every merge of every type in one child. Each variable shared this way is
/// one global pseudo the register allocator ranks by all its lives, so merging one pair moves the others' registers and
/// can leave the score where it was (SN GCC 2.8.1: 640, one pair 610, the four pairs 60). A merged variable is declared
/// in the innermost block that holds all its lives, and an initialiser becomes an assignment in its place.
fn scoped_merges(source: &[char], name: &[char]) -> Vec<Text> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let declaration = re(&format!(
        r"(?<=[\n;{{])[ \t]*((?:s8|u8|s16|u16|s32|u32|int|f32|f64|float|double|[A-Z]\w*(?=[ \t]*\*))[ \t]*\**)[ \t]*({IDENT})[ \t]*(=(?!=)[^;{{}}]*)?;[ \t]*\n"
    ));
    struct Local {
        kind: Text,
        name: Text,
        decl: Decl,
        line: (usize, usize),
        value: Option<usize>, // where the initialiser's `name = ...` starts
        scope: (usize, usize),
    }
    // from the parameter list on
    let header = clean[..part.opening].iter().rposition(|c| ";}".contains(*c)).map_or(0, |p| p + 1);
    let mut locals: Vec<Local> = vec![];
    for m in finditer(&declaration, clean, part.opening + 1, part.end) {
        let local = group(clean, &m, 2).to_vec();
        let n = esc(&local);
        // a second declaration of the name (a shadow, a list, a parameter) leaves it alone
        let named = re(&format!(r"[;{{}}(,]\s*(?!return\b|else\b|goto\b|case\b)(?:{IDENT}\s+)*{IDENT}(?:\s+|\s*\*+\s*){n}\s*(?=[;=,\[)])"));
        let shadows = named.find_all(slice(clean, header, part.end)).len();
        let lists = re(&format!(r",\s*\**\s*{n}\s*(?=[;=\[])")).search(part.body(), 0).is_some();
        if shadows != 1 || lists || address_taken(part.body(), &local) {
            continue;
        }
        let end = m[5].unwrap() + clean[m[5].unwrap()..].iter().position(|&c| c == ';').unwrap() + 1;
        let end = if m[6].is_some() { m[7].unwrap() + 1 } else { end };
        let scope = block(clean, m[0].unwrap(), part.opening);
        locals.push(Local {
            kind: group(clean, &m, 1).iter().copied().filter(|c| !c.is_whitespace()).collect(),
            name: local,
            decl: Decl { start: m[2].unwrap(), end, type_span: span(&m, 1), name_span: span(&m, 2) },
            line: span(&m, 0),
            value: m[6].map(|_| m[4].unwrap()),
            scope,
        });
    }
    // An initialiser can only become a statement where no declaration follows it.
    let last_declared = |local: &Local| locals.iter().filter(|l| l.scope == local.scope).map(|l| l.decl.start).max() == Some(local.decl.start);
    let movable: Vec<bool> = locals.iter().map(|l| l.value.is_none() || last_declared(l) && !next_is_declaration(clean, l.line.1)).collect();
    let decls: Vec<Decl> = locals.iter().map(|l| l.decl.clone()).collect();
    let nested = |l: &Local| l.scope.0 != part.opening;
    if locals.len() < 4 || !locals.iter().any(nested) {
        return vec![];
    }
    let Some(mut flow) = analyze(source, name, Some(&decls), false) else { return vec![] };
    leave_endless_loops_by_break(&mut flow, &part);
    let mut kinds: Vec<&Text> = vec![];
    for l in &locals {
        if !kinds.contains(&&l.kind) {
            kinds.push(&l.kind);
        }
    }
    // For each type, the ways to hold its locals in the fewest variables.
    let mut choices: Vec<Vec<Vec<usize>>> = vec![vec![]];
    for kind in kinds {
        let members: Vec<usize> = (0..locals.len()).filter(|&k| locals[k].kind == *kind && movable[k]).collect();
        if members.len() < 2 || members.len() > SCOPED_LOCALS {
            continue;
        }
        let mut ways: Vec<Vec<Vec<usize>>> = vec![];
        share(&members, &|a, b| !interfere(&flow, &locals[a].name, &locals[b].name), &mut vec![], &mut ways);
        let fewest = ways.iter().map(Vec::len).min().unwrap_or(0);
        ways.retain(|w| w.len() == fewest && fewest < members.len());
        ways.truncate(SCOPED_PER_TYPE);
        if !ways.is_empty() {
            choices = choices.iter().flat_map(|c| ways.iter().map(move |w| c.iter().cloned().chain(w.iter().cloned()).collect())).collect();
        }
    }
    let mut out = vec![];
    for groups in choices {
        let groups: Vec<Vec<usize>> = groups.into_iter().filter(|g| g.len() > 1).collect();
        // one pair alone is what the merges above offer
        if groups.iter().map(|g| g.len() - 1).sum::<usize>() < 2 || !groups.iter().flatten().any(|&k| nested(&locals[k])) {
            continue;
        }
        let mut edits: Vec<Edit> = vec![];
        for members in &groups {
            let mut scope = locals[members[0]].scope;
            while !members.iter().all(|&k| scope.0 <= locals[k].scope.0 && locals[k].scope.1 <= scope.1) {
                scope = block(clean, scope.0, part.opening);
            }
            // the plain declaration already in that block, or a new one at its top
            let keep = members.iter().copied().find(|&k| locals[k].scope == scope && locals[k].value.is_none());
            let shared = &locals[keep.unwrap_or(members[0])];
            if keep.is_none() {
                let indent: Text = locals.iter().find(|l| l.scope == scope).map(|l| slice(source, l.line.0, l.decl.start).to_vec())
                    .unwrap_or_else(|| cs("    "));
                let mut text = cs("\n");
                text.extend(indent);
                text.extend_from_slice(slice(source, shared.decl.type_span.0, shared.decl.name_span.1));
                text.push(';');
                edits.push((scope.0 + 1, scope.0 + 1, text));
            }
            for &k in members {
                let local = &locals[k];
                match local.value {
                    None if Some(k) != keep => edits.push((local.line.0, local.line.1, vec![])),
                    Some(at) => edits.push((local.decl.start, local.decl.name_span.1.max(at), shared.name.clone())),
                    _ => {}
                }
                if local.name != shared.name {
                    for u in finditer(&re(&format!(r"(?<![\w.>]){}\b", esc(&local.name))), clean, local.decl.name_span.1, local.scope.1) {
                        edits.push((u[0].unwrap(), u[1].unwrap(), shared.name.clone()));
                    }
                }
            }
        }
        edits.sort_by_key(|e| (e.0, e.1));
        out.push(apply(source, &edits));
        if out.len() >= SCOPED_CHILDREN {
            break;
        }
    }
    out
}

/// `while (1)` is left by its `break`s alone: the flow's edge from its test past the loop made a cursor the loop sets and
/// the code after it reads look live before the loop, where another cursor of its type had its whole life.
fn leave_endless_loops_by_break(flow: &mut Flow, part: &View) {
    let loops = top_tested_ranges(part);
    let mut cut = false;
    for k in 0..flow.nodes.len() {
        let (start, end) = (flow.nodes[k].start, flow.nodes[k].end);
        if slice(&part.clean, start, end).iter().filter(|c| !c.is_whitespace() && !"()".contains(**c)).collect::<String>() != "1" {
            continue;
        }
        let Some(&(_, _, after)) = loops.iter().find(|&&(head, head_end, _)| head <= start && end <= head_end) else { continue };
        let out: Vec<usize> = flow.nodes[k].successors.iter().copied().filter(|&n| flow.nodes[n].start >= after).collect();
        for n in out {
            cut |= flow.nodes[k].successors.remove(&n);
        }
    }
    if !cut {
        return;
    }
    for node in &mut flow.nodes {
        node.live.clear();
    }
    let mut changed = true;
    while changed {
        changed = false;
        for k in (0..flow.nodes.len()).rev() {
            let mut live = flow.nodes[k].uses.clone();
            for &n in &flow.nodes[k].successors {
                live.extend(flow.nodes[n].live.difference(&flow.nodes[k].defines).cloned());
            }
            if live != flow.nodes[k].live {
                flow.nodes[k].live = live;
                changed = true;
            }
        }
    }
}

/// Whether the text at `at` opens with another declaration (of any type, so one this module does not read counts too).
fn next_is_declaration(clean: &[char], at: usize) -> bool {
    let rest = slice(clean, at, (at + 200).min(clean.len()));
    re(&format!(r"\s*(?!return\b|goto\b|else\b|case\b)(?:{IDENT}\s+)+\**\s*{IDENT}\s*[;=,\[]")).match_at(rest, 0).is_some()
        || re(&format!(r"\s*{IDENT}\s*\*+\s*{IDENT}\s*[;=,\[]")).match_at(rest, 0).is_some()
}

/// Every way to put `members` into groups whose members may all share one variable, in the members' own order.
fn share(members: &[usize], free: &dyn Fn(usize, usize) -> bool, groups: &mut Vec<Vec<usize>>, out: &mut Vec<Vec<Vec<usize>>>) {
    let Some((&first, rest)) = members.split_first() else {
        out.push(groups.clone());
        return;
    };
    for k in 0..groups.len() {
        if groups[k].iter().all(|&other| free(other, first)) {
            groups[k].push(first);
            share(rest, free, groups, out);
            groups[k].pop();
        }
    }
    groups.push(vec![first]);
    share(rest, free, groups, out);
    groups.pop();
}

/// Two same-typed integer locals of a function made of `goto`s, written as one, in the place of the one declared
/// first: IDO `-O1` gives register locals their registers in declaration order, so which declaration stays matters.
/// The merges above read lives from the text's order, which gotos break (a length and the token it came from, one
/// register in the target), so here the lives are followed over the jumps: a score says nothing about a pair whose
/// lives cross (`if (new < old)` became `if (new < new)`).
fn goto_pairs(source: &[char], name: &[char]) -> Vec<Text> {
    let Some(part) = view(source, name) else { return vec![] };
    if re(r"\bgoto\b").search(part.body(), 0).is_none() {
        return vec![];
    }
    let declaration = re(r"(?<=[\n;{])[ \t]*((?:register[ \t]+)?(?:s8|u8|s16|u16|s32|u32|int))[ \t]+([A-Za-z_]\w*)[ \t]*;[ \t]*\n");
    let mut locals: Vec<(Text, Text, (usize, usize))> = vec![];
    let mut decls: Vec<Decl> = vec![];
    for m in finditer(&declaration, &part.clean, part.opening + 1, part.end) {
        let (kind, local) = (group(&part.clean, &m, 1).to_vec(), group(&part.clean, &m, 2).to_vec());
        let mention = re(&format!(r"(?<![\w.>]){}\b", esc(&local)));
        let uses: Vec<usize> = finditer(&mention, &part.clean, m[1].unwrap(), part.end).iter().map(|u| u[0].unwrap()).collect();
        let written = uses.first().is_some_and(|&at| re(r"\w+\s*=(?!=)").match_at(&part.clean, at).is_some());
        if written && !address_taken(part.body(), &local) {
            locals.push((kind, local, span(&m, 0)));
            // up to its `;`: the flow knows a declaration by the statement that holds it
            let end = m[5].unwrap() + part.clean[m[5].unwrap()..].iter().position(|&c| c == ';').unwrap() + 1;
            decls.push(Decl { start: m[2].unwrap(), end, type_span: span(&m, 1), name_span: span(&m, 2) });
        }
    }
    let Some(flow) = analyze(source, name, Some(&decls), false) else { return vec![] };
    let mut out = vec![];
    for (i, (kind, keep, _)) in locals.iter().enumerate() {
        for (other, gone, at) in &locals[i + 1..] {
            if other != kind || out.len() >= HOIST_LIMIT || interfere(&flow, keep, gone) {
                continue;
            }
            let mut edits: Vec<Edit> = vec![(at.0, at.1, vec![])];
            for u in finditer(&re(&format!(r"(?<![\w.>]){}\b", esc(gone))), &part.clean, at.1, part.end) {
                edits.push((u[0].unwrap(), u[1].unwrap(), keep.clone()));
            }
            out.push(apply(source, &edits));
        }
    }
    out
}

/// Whether one variable could not hold both: some path needs the one while the other is set or needed. A statement that
/// reads the one for the last time as it sets the other (`count = token & 0x1F;`) is fine.
fn interfere(flow: &Flow, left: &Text, right: &Text) -> bool {
    let writes = re(r"\+\+|--|(?<![=!<>])=(?!=)");
    if left == right || !flow.names.contains(left) || !flow.names.contains(right) {
        return true;
    }
    flow.nodes.iter().any(|node| {
        let needed_after = |x: &Text| node.successors.iter().any(|&n| flow.nodes[n].live.contains(x));
        let sets = |x: &Text, y: &Text| {
            node.defines.contains(x)
                && (node.defines.contains(y)
                    || needed_after(y)
                    || node.uses.contains(y) && writes.find_all(slice(&flow.part.clean, node.start, node.end)).len() > 1)
        };
        node.live.contains(left) && node.live.contains(right) || sets(left, right) || sets(right, left)
    })
}

/// Every m2c `X_N` merged into its `X` at once, each merge one `merges` offers on the text the earlier ones made (so
/// with its liveness checks). `None` unless two or more apply: each alone can leave the score where it was, or worse,
/// where the pair is exact (two goto loops' counters and their previous-index locals, KMC GCC 2.7.2).
fn suffix_pairs_together(source: &[char], name: &[char]) -> Option<Text> {
    let locals = |text: &[char]| -> Vec<Text> {
        view(text, name).map(|part| locals_for(&part).iter().map(|d| d.name(&part).to_vec()).collect()).unwrap_or_default()
    };
    let mentions = |text: &[char], name: &[char]| re(&format!(r"(?<![\w.>]){}\b", esc(name))).find_all(text).len();
    let suffixed = re(r"(\w+?)_\d+\Z");
    let (mut text, mut merged) = (source.to_vec(), 0);
    while merged < 8 {
        let before = locals(&text);
        // two names to merge at all: most functions stop here without trying a single merge
        let pairs: Vec<&Text> = before.iter().filter(|n| suffixed.match_at(n, 0).is_some_and(|m| before.iter().any(|b| b.as_slice() == group(n, &m, 1)))).collect();
        if pairs.len() + merged < 2 || pairs.is_empty() {
            break;
        }
        let next = merges(&text, name).into_iter().filter(|(family, _)| family == FAMILY).map(|(_, child)| child).find(|child| {
            let after = locals(child);
            let gone: Vec<&Text> = before.iter().filter(|n| !after.contains(n)).collect();
            gone.len() == 1 && pairs.contains(&gone[0]) && {
                // into its own `X`, which then holds both lives' mentions (all but the dropped declaration)
                let m = suffixed.match_at(gone[0], 0).unwrap();
                let base = group(gone[0], &m, 1);
                mentions(child, base) + 1 == mentions(&text, base) + mentions(&text, gone[0])
            }
        });
        let Some(next) = next else { break };
        text = next;
        merged += 1;
    }
    (merged >= 2).then_some(text)
}

/// [`suffix_pairs_together`] for a function whose pairs are pointers too: two loops one after the other, each with a
/// counter and a cursor of its own in m2c's draft (`var_r0`/`var_r4`, then `var_r0_2`/`var_r4_2`), written with one of
/// each. The cursors' lives are followed along the paths (a goto loop included), as nothing else here merges pointers;
/// the counters are merged as above, their signs may differ. Case: a GBA hex decoder over a stack buffer (gcc-3.0-gba
/// -Os), 710 with neither, 145 and 705 with one of them, 0 with both. A cursor alone is offered only in a function made
/// of `goto`s, where `pointer_local_merge` stands back.
fn suffix_pointers_together(source: &[char], name: &[char]) -> Option<Text> {
    let (mut text, mut merged) = (source.to_vec(), 0);
    while merged < 4 {
        let Some(next) = suffix_pointer_pair(&text, name) else { break };
        text = next;
        merged += 1;
    }
    if merged == 0 {
        return None;
    }
    let suffixed = re(r"(\w+?)_\d+\Z");
    for _ in 0..4 {
        let locals = |text: &[char]| -> Vec<Text> {
            view(text, name).map(|part| locals_for(&part).iter().map(|d| d.name(&part).to_vec()).collect()).unwrap_or_default()
        };
        let before = locals(&text);
        let base = |n: &Text| suffixed.match_at(n, 0).map(|m| group(n, &m, 1).to_vec()).filter(|b| before.contains(b));
        let pairs: Vec<(Text, Text)> = before.iter().filter_map(|n| base(n).map(|b| (n.clone(), b))).collect();
        if pairs.is_empty() {
            break;
        }
        let count = |text: &[char], name: &[char]| re(&format!(r"(?<![\w.>]){}\b", esc(name))).find_all(text).len();
        let next = merges(&text, name).into_iter().filter(|(family, _)| family == FAMILY).map(|(_, child)| child).find(|child| {
            let after = locals(child);
            pairs.iter().any(|(n, b)| {
                !after.contains(n) && after.len() + 1 == before.len() && count(child, b) + 1 == count(&text, b) + count(&text, n)
            })
        });
        let Some(next) = next else { break };
        text = next;
        merged += 1;
    }
    let gotos = view(source, name).is_some_and(|part| re(r"\bgoto\b").search(part.body(), 0).is_some());
    (merged >= 2 || gotos).then_some(text)
}

/// `source` with m2c's unused frame padding (`volatile u64 scratch[3];`, named nowhere else) blanked, offsets kept: the
/// path analysis reads no volatile object, and one nothing names says nothing about any other local.
fn without_unused_scratch(source: &[char], part: &View) -> Text {
    let pad = re(&format!(r"(?<=[\n;{{])[ \t]*volatile[ \t]+{IDENT}[ \t]+({IDENT})[ \t]*\[[ \t]*\w+[ \t]*\][ \t]*;"));
    let mut out = source.to_vec();
    for m in finditer(&pad, &part.clean, part.opening + 1, part.end) {
        let local = group(&part.clean, &m, 1).to_vec();
        if re(&format!(r"(?<![\w.>]){}\b", esc(&local))).find_all(part.body()).len() == 1 {
            for c in &mut out[m[0].unwrap()..m[1].unwrap()] {
                *c = ' ';
            }
        }
    }
    out
}

/// The first `X_N` pointer local written as its `X`, declared with the same type, where the two lives never cross.
fn suffix_pointer_pair(source: &[char], name: &[char]) -> Option<Text> {
    let part = view(source, name)?;
    let declaration = re(&format!(r"(?<=[\n;{{])[ \t]*((?:(?:const|struct|unsigned|signed)[ \t]+)*{IDENT}[ \t]*\*+)[ \t]*({IDENT})[ \t]*;[ \t]*\n"));
    let found = finditer(&declaration, &part.clean, part.opening + 1, part.end);
    let names: Vec<Text> = found.iter().map(|m| group(&part.clean, m, 2).to_vec()).collect();
    let suffixed = re(r"(\w+?)_\d+\Z");
    // most functions stop here, before the flow is worked out
    if !names.iter().any(|n| suffixed.match_at(n, 0).is_some_and(|m| names.iter().any(|b| b.as_slice() == group(n, &m, 1)))) {
        return None;
    }
    struct Local {
        kind: Text,
        name: Text,
        line: (usize, usize),
    }
    let (mut locals, mut decls): (Vec<Local>, Vec<Decl>) = (vec![], vec![]);
    for m in &found {
        let local = group(&part.clean, m, 2).to_vec();
        let at = m[2].unwrap();
        if block(&part.clean, at, part.opening).0 != part.opening || names.iter().filter(|n| **n == local).count() != 1
            || address_taken(part.body(), &local) || !assigned_first(&part, &local, m[1].unwrap())
        {
            continue;
        }
        let end = m[5].unwrap() + part.clean[m[5].unwrap()..].iter().position(|&c| c == ';').unwrap() + 1;
        locals.push(Local {
            kind: group(&part.clean, m, 1).iter().copied().filter(|c| !c.is_whitespace()).collect(),
            name: local,
            line: span(m, 0),
        });
        decls.push(Decl { start: at, end, type_span: span(m, 1), name_span: span(m, 2) });
    }
    let flow = analyze(&without_unused_scratch(source, &part), name, Some(&decls), false)?;
    for gone in &locals {
        let Some(m) = suffixed.match_at(&gone.name, 0) else { continue };
        let Some(keep) = locals.iter().find(|l| l.name.as_slice() == group(&gone.name, &m, 1) && l.kind == gone.kind) else { continue };
        if interfere(&flow, &keep.name, &gone.name) {
            continue;
        }
        let mut edits: Vec<Edit> = vec![(gone.line.0, gone.line.1, vec![])];
        for u in finditer(&re(&format!(r"(?<![\w.>]){}\b", esc(&gone.name))), &part.clean, gone.line.1, part.end) {
            edits.push((u[0].unwrap(), u[1].unwrap(), keep.name.clone()));
        }
        return Some(apply(source, &edits));
    }
    None
}

const CAST_PAIRS: usize = 4;

/// `gone`'s mentions after `from` as the variable `keep`: a value it is given is cast to `kept_type`, and one read from
/// it back to `gone_type`, so every expression keeps its value and type. `None` where `gone` is stepped in place or its
/// address is taken.
fn cast_uses(part: &View, gone: &[char], keep: &[char], gone_type: &[char], kept_type: &[char], from: usize) -> Option<Vec<Edit>> {
    let mention = re(&format!(r"(?<![\w.>]){}\b", esc(gone)));
    let stepped = re(r"\s*(?:\+\+|--|(?:[-+*/%&|^]|<<|>>)=(?!=))");
    let set = re(r"\s*=(?!=)");
    let inside = re(r"\s*(?:->|\[)");
    let mut edits: Vec<Edit> = vec![];
    for m in finditer(&mention, &part.clean, from, part.end) {
        let (start, end) = (m[0].unwrap(), m[1].unwrap());
        let before = rstrip(slice(&part.clean, part.opening + 1, start));
        // `&gone->field` and `&gone[i]` are addresses inside the record, not the variable's own
        let mut outer = before;
        while outer.last() == Some(&'(') {
            outer = rstrip(&outer[..outer.len() - 1]);
        }
        let own_address = outer.ends_with(&['&']) && !outer.ends_with(&['&', '&']) && inside.match_at(&part.clean, end).is_none();
        if own_address || before.ends_with(&['+', '+']) || before.ends_with(&['-', '-']) || stepped.match_at(&part.clean, end).is_some() {
            return None;
        }
        let Some(equals) = set.match_at(&part.clean, end) else {
            let mut cast = cs("((");
            cast.extend_from_slice(gone_type);
            cast.push(')');
            cast.extend_from_slice(keep);
            cast.push(')');
            edits.push((start, end, cast));
            continue;
        };
        // a whole statement that sets it; anything else (`a = gone = x`, a comma) is left alone
        if before.last().is_some_and(|c| !";{}:".contains(*c)) {
            return None;
        }
        let value = equals[1].unwrap();
        let mut depth = 0i64;
        let mut stop = None;
        for at in value..part.end {
            match part.clean[at] {
                '(' | '[' | '{' => depth += 1,
                ')' | ']' | '}' => depth -= 1,
                ',' if depth == 0 => return None,
                ';' if depth == 0 => {
                    stop = Some(at);
                    break;
                }
                _ => {}
            }
        }
        let stop = stop?;
        let skip = part.clean[value..stop].iter().take_while(|c| c.is_whitespace()).count();
        let mut open = cs("(");
        open.extend_from_slice(kept_type);
        open.extend(cs(")("));
        edits.push((start, end, keep.to_vec()));
        edits.push((value + skip, value + skip, open));
        edits.push((stop, stop, vec![')']));
    }
    edits.sort_by_key(|e| (e.0, e.1));
    Some(edits)
}

/// Two locals that point at different structures and whose lives never cross, written as the one declared first, the
/// other's values cast. `text_order` shares only locals of one type, but a source that declares one variable and uses
/// it for two records leaves the same register allocation (KMC GCC 2.7.2: the reused pointer keeps its register).
fn cast_pointer_pairs(source: &[char], name: &[char]) -> Vec<Text> {
    let Some(part) = view(source, name) else { return vec![] };
    let declaration = re(&format!(r"(?<=[\n;{{])[ \t]*((?:struct[ \t]+)?{IDENT}[ \t]*\*)[ \t]*({IDENT})[ \t]*;[ \t]*\n"));
    let found = finditer(&declaration, &part.clean, part.opening + 1, part.end);
    struct Local {
        kind: Text,
        name: Text,
        line: (usize, usize),
        first: usize,
        last: usize,
    }
    let (mut locals, mut decls): (Vec<Local>, Vec<Decl>) = (vec![], vec![]);
    for m in &found {
        let local = group(&part.clean, m, 2).to_vec();
        let at = m[2].unwrap();
        let after = m[1].unwrap();
        // one read through `->`: a pointer to a structure, not a cursor over bytes or words
        let through = re(&format!(r"(?<![\w.>]){}\s*->", esc(&local)));
        if block(&part.clean, at, part.opening).0 != part.opening
            || through.search(slice(&part.clean, after, part.end), 0).is_none()
            || !assigned_first(&part, &local, after)
        {
            continue;
        }
        let uses = finditer(&re(&format!(r"(?<![\w.>]){}\b", esc(&local))), &part.clean, after, part.end);
        let end = m[5].unwrap() + part.clean[m[5].unwrap()..].iter().position(|&c| c == ';').unwrap() + 1;
        locals.push(Local {
            kind: group(&part.clean, m, 1).to_vec(),
            name: local,
            line: span(m, 0),
            first: uses[0][0].unwrap(),
            last: uses[uses.len() - 1][0].unwrap(),
        });
        decls.push(Decl { start: at, end, type_span: span(m, 1), name_span: span(m, 2) });
    }
    let squashed = |t: &Text| -> Text { t.iter().copied().filter(|c| !c.is_whitespace()).collect() };
    // (gap between the two lives in the text, the earlier declared, the later declared)
    let mut pairs: Vec<(usize, usize, usize)> = vec![];
    for i in 0..locals.len() {
        for j in i + 1..locals.len() {
            let (a, b) = (&locals[i], &locals[j]);
            if squashed(&a.kind) != squashed(&b.kind) && (a.last < b.first || b.last < a.first) {
                pairs.push((b.first.saturating_sub(a.last).max(a.first.saturating_sub(b.last)), i, j));
            }
        }
    }
    if pairs.is_empty() {
        return vec![];
    }
    // the path analysis leaves out a local after any `&`, so the addresses inside its record are read without theirs
    let mut read = without_unused_scratch(source, &part);
    for local in &locals {
        let address = re(&format!(r"(?&)(?=[ \t]*\(*[ \t]*{}[ \t]*(?:->|\[))", esc(&local.name)));
        for m in finditer(&address, &part.clean, part.opening + 1, part.end) {
            read[m[0].unwrap()] = ' ';
        }
    }
    let Some(flow) = analyze(&read, name, Some(&decls), false) else { return vec![] };
    pairs.sort();
    let mut out: Vec<Text> = vec![];
    for (_, i, j) in pairs {
        let (keep, gone) = (&locals[i], &locals[j]);
        if out.len() >= CAST_PAIRS || interfere(&flow, &keep.name, &gone.name) {
            continue;
        }
        let tidy = |t: &Text| -> Text { cs(t.iter().collect::<String>().trim()) };
        let Some(mut edits) = cast_uses(&part, &gone.name, &keep.name, &tidy(&gone.kind), &tidy(&keep.kind), gone.line.1) else { continue };
        edits.insert(0, (gone.line.0, gone.line.1, vec![]));
        edits.sort_by_key(|e| (e.0, e.1));
        out.push(apply(source, &edits));
    }
    out
}

fn merges(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let mut decls = locals_for(&part);
    decls.extend(long_locals(&part));
    decls.sort_by_key(|d| d.start);
    if decls.len() < 2 {
        return vec![];
    }
    let body = lines(&part, source);
    let spans: Vec<(usize, usize)> = loops(&body).iter().map(|&(d, _, _, w)| (body[d].start, body[w].end)).collect();
    // `line_scan::loops` reads only m2c's `do` / `{` / `}` / `while` lines; the liveness check below needs every loop
    // (`while (...) {`, `for (...) {`). A loop without braces leaves the answer `None`: only the m2c ones are known then.
    let mut every = spans.clone();
    every.extend(super::disjoint_scalar_merge::loops(&part.clean, part.opening, part.end).unwrap_or_default());
    every.extend(goto_loops(&part.clean, part.opening, part.end));
    let top_tested = top_tested_ranges(&part);
    let mut usage: HashMap<Text, (usize, usize)> = HashMap::new();
    let mut live_through_loop: HashMap<Text, usize> = HashMap::new();
    for d in &decls {
        let n = d.name(&part);
        let hits = re(&format!(r"(?<![\w.>]){}\b", esc(n))).find_all(slice(&part.clean, d.end, part.end));
        if let (Some(f), Some(l)) = (hits.first(), hits.last()) {
            usage.insert(n.to_vec(), (d.end + f[0].unwrap(), d.end + l[0].unwrap()));
            let loop_end = top_tested.iter().filter(|&&(head, head_end, _)| {
                hits.iter().any(|hit| (head..head_end).contains(&(d.end + hit[0].unwrap())))
            }).map(|&(_, _, loop_end)| loop_end).max();
            if let Some(loop_end) = loop_end {
                live_through_loop.insert(n.to_vec(), loop_end);
            }
        }
    }
    struct Ranked<'a> {
        dist: usize,
        a: Text,
        b: Text,
        early: &'a Decl,
        late: &'a Decl,
        width: bool,
    }
    let mut ranked: Vec<Ranked> = vec![];
    for early in &decls {
        for late in &decls {
            let (a, b) = (early.name(&part), late.name(&part));
            let (et, lt) = (early.type_(&part), late.type_(&part));
            let same = et == lt;
            let in_word = among(WORD, et) && among(WORD, lt);
            let mixed = (among(LONG, et) || among(LONG, lt)) && [et, lt].iter().all(|t| among(LONG, t) || among(NARROW, t) || among(WORD, t));
            if a == b || !(same || in_word || mixed) {
                continue;
            }
            let (Some(ua), Some(ub)) = (usage.get(a), usage.get(b)) else { continue };
            if ua.1 >= ub.0 {
                continue;
            }
            if live_through_loop.get(a).is_some_and(|&loop_end| ub.0 < loop_end) {
                continue;
            }
            // Both lives in one loop: the merged variable carries the late value round the back edge into the next pass,
            // so each name has to be written before it is read inside that loop, not only after its declaration. A
            // colour accumulator set before the loop and updated at its top (`acc += d;`) was merged with a block-local
            // later in the body, and every pass after the first started from the block-local's value. A name declared
            // inside the loop is new on every pass: its reads count from its declaration.
            let carried = |s: usize, e: usize| {
                !(assigned_first(&part, a, early.end)
                    && assigned_first(&part, b, late.end)
                    && written_before_read(&part.clean, s.max(early.end), s, e, a)
                    && written_before_read(&part.clean, s.max(late.end), s, e, b))
            };
            if every.iter().any(|&(s, e)| s <= ua.1 && ub.0 <= e && carried(s, e)) {
                continue;
            }
            ranked.push(Ranked { dist: ub.0 - ua.1, a: a.to_vec(), b: b.to_vec(), early, late, width: !same && !in_word });
        }
    }
    ranked.sort_by(|x, y| (x.dist, &x.a, &x.b).cmp(&(y.dist, &y.a, &y.b)));
    let tie: Vec<bool> = ranked.iter().map(|r| tie_operand(&part, &r.a)).collect();
    let mut order: Vec<usize> = (0..ranked.len()).collect();
    order.sort_by_key(|&i| !tie[i]);
    let mut out: Vec<(String, Text)> = vec![];
    let mut taken: HashMap<Kind, usize> = HashMap::new();
    let mut per_loop: HashMap<Text, usize> = HashMap::new();
    for i in order {
        let r = &ranked[i];
        let (a, b, early, late) = (&r.a, &r.b, r.early, r.late);
        let (ua, ub) = (usage[a], usage[b]);
        let (opening, closing) = block(&part.clean, early.start, part.opening);
        let hoist = opening != part.opening && ub.1 > closing;
        let is_loop = !hoist && spans.iter().any(|&(s, e)| s <= ua.0 && ua.1 <= e && e < ub.0);
        let kind = if r.width { Kind::Width } else if is_loop { Kind::Loop } else if hoist { Kind::Hoist } else { Kind::Plain };
        let limit = match kind {
            Kind::Width => WIDTH_LIMIT,
            Kind::Loop => LOOP_TOTAL,
            Kind::Hoist => HOIST_LIMIT,
            Kind::Plain => LIMIT,
        };
        if *taken.get(&kind).unwrap_or(&0) >= limit || (is_loop && *per_loop.get(a).unwrap_or(&0) >= LOOP_LIMIT) {
            continue;
        }
        *taken.entry(kind).or_insert(0) += 1;
        if is_loop {
            *per_loop.entry(a.clone()).or_insert(0) += 1;
        }
        let mut edits: Vec<Edit> = vec![(late.start, late.end, vec![])];
        for m in re(&format!(r"(?<![\w.>]){}\b", esc(b))).find_all(slice(&part.clean, late.end, part.end)) {
            edits.push((late.end + m[0].unwrap(), late.end + m[1].unwrap(), a.clone()));
        }
        if hoist {
            let rest = slice_from(source, part.opening + 1);
            let m = re(r"\n?([ \t]*)").match_at(rest, 0).unwrap();
            let mut indent = group(rest, &m, 1).to_vec();
            if indent.is_empty() {
                indent = cs("    ");
            }
            edits.push((early.start, early.end, vec![]));
            let mut ins = vec!['\n'];
            ins.extend(indent);
            ins.extend_from_slice(early.type_(&part));
            ins.push(' ');
            ins.extend_from_slice(a);
            ins.push(';');
            edits.push((part.opening + 1, part.opening + 1, ins));
            out.push((FAMILY.to_string(), apply(source, &edits)));
            let swap = swapped(source, a, opening, closing);
            if !swap.is_empty() {
                let mut all = edits.clone();
                all.extend(swap);
                out.push((SWAP_FAMILY.to_string(), apply(source, &all)));
            }
            continue;
        }
        out.push((FAMILY.to_string(), apply(source, &edits)));
        if early.type_(&part) != late.type_(&part) {
            let mut all = edits.clone();
            all.push((early.type_span.0, early.type_span.1, late.type_(&part).to_vec()));
            out.push((FAMILY.to_string(), apply(source, &all)));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merges_pointer_pairs_past_unused_scratch_padding() {
        let src = cs("void f(s32 n) {\n    volatile u64 scratch[3];\n    void *p;\n    void *p_2;\n    s32 i;\n\n    i = 0;\nloop_1:\n    p = g(i);\n    h(p);\n    i += 1;\n    if (i < n) {\n        goto loop_1;\n    }\n    p_2 = g(i);\n    h(p_2);\n}\n");
        let child = suffix_pointers_together(&src, &cs("f")).unwrap();
        assert!(!child.iter().collect::<String>().contains("p_2"));
    }

    #[test]
    fn pointers_to_two_records_whose_lives_do_not_cross_share_one_variable() {
        let source = cs("void f(Root *r) {\n    Part *m;\n    Body *obj;\n\n    m = r->part;\n    g(&m->mtx);\n    obj = r->body;\n    if (obj->flags & 4) {\n        obj->flags &= ~4;\n        h(obj, &obj->pos);\n    }\n}\n");
        let children: Vec<String> = variants(&source, &cs("f")).iter().map(|(_, t)| t.iter().collect()).collect();
        assert!(children.iter().any(|t| {
            !t.contains("Body *obj;") && t.contains("m = (Part *)(r->body);") && t.contains("((Body *)m)->flags &= ~4;") && t.contains("h(((Body *)m), &((Body *)m)->pos);")
        }), "{children:#?}");
        // the first read after the second is set, stepped in place, or its address taken: two variables
        for change in ["        h(obj, &m->pos);\n", "        obj++;\n", "        h(&obj, 0);\n"] {
            let other = cs(&source.iter().collect::<String>().replace("        h(obj, &obj->pos);\n", change));
            assert!(cast_pointer_pairs(&other, &cs("f")).is_empty(), "{change}");
        }
    }

    #[test]
    fn rejects_replacing_a_loop_header_counter_with_a_body_value() {
        for loop_ in [
            "for (i = 0; i < n; i++) {\n        x = 7;\n        use(x);\n    }",
            "for (i = 0; i < n; i++) {\n        use(i);\n        x = 7;\n        use(x);\n    }",
            "for (i = 0; i < n; i++)\n        use(x = 7);",
            "for (i = 0; i < n; i++)\n        if (n) {\n            x = 7;\n            use(x);\n        }",
            "i = 0;\n    while (i++ < n) {\n        x = 7;\n        use(x);\n    }",
        ] {
            let source = cs(&format!("void f(s16 n) {{\n    s16 i;\n    s16 x;\n    {loop_}\n}}"));
            assert!(variants(&source, &cs("f")).is_empty());
        }
    }

    #[test]
    fn rejects_merging_into_a_value_the_next_pass_reads() {
        // `acc` is read at the loop's top on every pass after the first: merging the block-local into it is wrong.
        let source = cs("void f(s32 n, s32 d, s32 y) {\n    s32 acc;\n    s32 i;\n    s32 span;\n\n    acc = n << 8;\n    i = 0;\n    while (i < n) {\n        acc += d;\n        out(acc, i);\n        span = y + 16;\n        out(span, 0);\n        i += 16;\n    }\n}\n");
        let children = variants(&source, &cs("f"));
        assert!(children.iter().all(|(_, t)| !t.iter().collect::<String>().contains("acc = y + 16")), "{children:?}");
        // the same locals, with `acc` set afresh before its first read in each pass, may share a register
        let fresh = cs("void f(s32 n, s32 d, s32 y) {\n    s32 acc;\n    s32 i;\n    s32 span;\n\n    acc = n << 8;\n    i = 0;\n    while (i < n) {\n        acc = d;\n        out(acc, i);\n        span = y + 16;\n        out(span, 0);\n        i += 16;\n    }\n}\n");
        let kids = variants(&fresh, &cs("f"));
        assert!(kids.iter().any(|(_, t)| t.iter().collect::<String>().contains("acc = y + 16")), "{kids:?}");
    }

    #[test]
    fn every_suffixed_pair_is_also_merged_in_one_child() {
        let source = cs("void f(void) {\n    s32 a;\n    s32 b;\n    s32 a_2;\n    s32 b_2;\n\n    a = 1;\n    b = 2;\n    use(a, b);\n    a_2 = 3;\n    b_2 = 4;\n    use(a_2, b_2);\n}\n");
        let children = variants(&source, &cs("f"));
        assert!(children.iter().any(|(_, t)| {
            let t: String = t.iter().collect();
            !t.contains("a_2") && !t.contains("b_2") && t.contains("use(a, b);\n    a = 3;")
        }), "{children:?}");
    }

    const TWO_LOOPS: &str = "void f(u8 *out) {\n    u8 buf[8];\n    u32 i;\n    u8 *p;\n    u8 *p_2;\n    s32 i_2;\n\n    p = buf;\n    i = 0;\n    do {\n        *p++ = g(i);\n        i += 1;\n    } while (i <= 7U);\n    p_2 = buf;\n    i_2 = 0;\n    do {\n        out[i_2] = *p_2;\n        i_2 += 1;\n        p_2 += 2;\n    } while ((u32) i_2 <= 3U);\n}\n";

    #[test]
    fn counters_and_cursors_of_two_loops_are_merged_in_one_child() {
        let one = |t: &str| t.contains("p = buf;\n    i = 0;\n    do {\n        out[i] = *p;\n        i += 1;\n        p += 2;") && !t.contains("_2");
        let kids = |src: &str| -> Vec<String> { variants(&cs(src), &cs("f")).iter().map(|(_, t)| t.iter().collect()).collect() };
        let got = kids(TWO_LOOPS);
        assert_eq!(got.iter().filter(|t| one(t)).count(), 1, "{got:#?}");
        // the same with the first loop made of a goto
        let gotos = TWO_LOOPS.replacen("do {", "again: {", 1).replace("} while (i <= 7U);", "}\n    if (i <= 7U) goto again;");
        let got = kids(&gotos);
        assert!(got.iter().any(|t| one(t)), "{got:#?}");
        // the first cursor read after the second is set, or of another type: two variables
        let read = kids(&TWO_LOOPS.replace("3U);\n", "3U);\n    h(p);\n"));
        assert!(read.iter().all(|t| t.contains("p_2 = buf;")), "{read:#?}");
        let other = kids(&TWO_LOOPS.replace("u8 *p_2;", "s8 *p_2;"));
        assert!(other.iter().all(|t| t.contains("p_2 = buf;")), "{other:#?}");
    }

    #[test]
    fn six_values_of_three_variables_are_merged_in_one_child() {
        let source = cs("void f(f32 *e, f32 r) {\n    f32 dist;\n    f32 lsq;\n    f32 dot;\n    f32 t;\n    f32 len;\n    f32 scale;\n\n    dot = e[0] * r;\n    lsq = e[1] * r;\n    t = dot / lsq;\n    e[0] = t * e[1];\n    len = g(e);\n    if (len < r) {\n        scale = r / len;\n    } else {\n        len = r;\n        scale = 1.0f;\n    }\n    e[1] = scale * e[2];\n    dist = len - r;\n    e[2] = dist;\n}\n");
        let children = variants(&source, &cs("f"));
        assert!(children.iter().any(|(_, t)| {
            let t: String = t.iter().collect();
            t.contains("f32 dist;\n    f32 lsq;\n    f32 dot;\n\n") && t.contains("dist = dot / lsq;") && t.contains("lsq = g(e);") && t.contains("dot = r / lsq;") && t.contains("dist = lsq - r;")
        }), "{children:?}");
    }

    #[test]
    fn the_locals_set_most_often_are_merged_however_far_apart() {
        // eight one-use pairs lie nearer to each other in the text than the two scratch variables do
        let near: String = (0..8).map(|k| format!("    n{k} = p[{k}];\n    h(n{k});\n")).collect();
        let decls: String = (0..8).map(|k| format!("    f32 n{k};\n")).collect();
        let source = cs(&format!("void f(f32 *p) {{\n    f32 lim;\n{decls}    f32 err;\n\n    lim = p[0];\n    h(lim);\n    lim = p[1];\n    h(lim);\n    lim = p[2];\n    h(lim);\n{near}    err = p[3];\n    h(err);\n    err = p[4];\n    h(err);\n}}\n"));
        let children = variants(&source, &cs("f"));
        assert!(children.iter().any(|(_, t)| {
            let t: String = t.iter().collect();
            !t.contains("err") && t.contains("lim = p[4];") && (0..8).all(|k| t.contains(&format!("    f32 n{k};")))
        }));
    }

    #[test]
    fn allows_a_value_after_the_loop_to_reuse_its_counter() {
        let source = cs("void f(s16 n) {\n    s16 i;\n    s16 x;\n    for (i = 0; i < n; i++)\n        use(n);\n    x = 7;\n    use(x);\n}");
        let children = variants(&source, &cs("f"));
        assert!(children.iter().any(|(family, source)| {
            family == FAMILY && source.iter().collect::<String>().contains("i = 7;\n    use(i);")
        }));
    }
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "disjoint_local_merge_repairs.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod goto_pair_tests {
    use super::*;

    #[test]
    fn lives_that_cross_round_a_goto_loop_are_not_merged() {
        let src = "void f(u32 *p, u32 n) {\n    u32 fresh;\n    u32 old;\n    u32 left;\n\n    fresh = g(n);\n    left = n;\nloop_4:\n    old = p[0];\n    if (fresh < old) {\n        p[2] = old;\n        p[0] = fresh;\n        p -= 2;\n        left -= 1;\n        if (left != 0) {\n            goto loop_4;\n        }\n    }\n}\n";
        let got = variants(&cs(src), &['f']);
        assert!(got.is_empty(), "{got:?}");
        // set again after the loop, `last` can take the place of any of them
        let more = src.replace("    u32 left;\n", "    u32 left;\n    u32 last;\n").replace("    }\n}\n", "    }\n    last = p[4];\n    h(last);\n}\n");
        let got: Vec<String> = variants(&cs(&more), &['f']).iter().map(|(_, c)| c.iter().collect()).collect();
        assert!(!got.is_empty() && got.iter().all(|c| !c.contains("h(last)") && c.contains("if (fresh < old)")), "{got:#?}");
    }

    #[test]
    fn merges_register_locals_across_gotos_into_the_first_place() {
        let src = "void f(u8 *s, u8 *d) {\n    register u32 cnt;\n    register u8 *ref;\n    register u32 tok;\n\nnext:\n    tok = *s++;\n    cnt = tok & 0x1F;\n    do {\n        *d++ = *s++;\n    } while (--cnt != 0);\n    if (*s) {\n        goto next;\n    }\n}\n";
        let got: Vec<String> = variants(&src.chars().collect::<Vec<_>>(), &['f']).iter().map(|(_, c)| c.iter().collect()).collect();
        assert!(got.iter().any(|c| c.contains("register u32 cnt;\n    register u8 *ref;\n\n") && c.contains("cnt = cnt & 0x1F;")), "{got:#?}");
    }
}

#[cfg(test)]
mod flow_merge_tests {
    use super::*;

    fn kids(src: &str) -> Vec<String> {
        flow_merges(&cs(src), &['f']).iter().map(|c| c.iter().collect()).collect()
    }

    #[test]
    fn a_tested_value_shares_the_variable_the_ladder_sets() {
        let src = "void f(f32 x, s32 g) {\n    s32 temp;\n    s32 pick;\n\n    temp = (s32)(x * 180.0f);\n    if (g != 0) {\n        pick = 4;\n    } else if (temp >= 0x95) {\n        pick = 0;\n    } else {\n        pick = (temp < 0x31) | 2;\n    }\n    use(pick);\n}\n";
        let got = kids(src);
        assert!(got.iter().any(|c| !c.contains("pick") && c.contains("temp = (temp < 0x31) | 2;")), "{got:#?}");
        // read after the ladder too, the tested value needs a variable of its own
        assert!(kids(&src.replace("use(pick);", "use(pick);\n    use(temp);")).is_empty());
    }

    #[test]
    fn two_merges_and_three_locals_in_one_come_as_one_child() {
        let src = "void f(f32 x) {\n    f32 a;\n    f32 b;\n    f32 c;\n    f32 d;\n\n    a = x + 1.0f;\n    out(a);\n    b = x + 2.0f;\n    out(b);\n    c = x + 3.0f;\n    out(c);\n    d = x + 4.0f;\n    out(d);\n}\n";
        let got = kids(src);
        assert!(got.iter().any(|c| c.contains("a = x + 2.0f;") && c.contains("c = x + 4.0f;")), "{got:#?}");
        assert!(got.iter().any(|c| c.contains("a = x + 2.0f;") && c.contains("a = x + 3.0f;") && c.contains("d = x + 4.0f;")), "{got:#?}");
    }

    #[test]
    fn locals_one_call_fills_come_first_among_the_groups_and_integers_merge_one_at_a_time() {
        let src = "void f(f32 x) {\n    f32 a;\n    f32 len;\n    f32 b;\n    f32 g;\n    f32 h;\n    f32 n;\n\n    a = x + 1.0f;\n    out(a);\n    len = sqrtf(x);\n    out(len);\n    b = x + 2.0f;\n    out(b);\n    g = x + 3.0f;\n    out(g);\n    h = x + 4.0f;\n    out(h);\n    n = sqrtf(a);\n    out(n);\n}\n";
        let got = kids(src);
        // the two lengths are the farthest apart, and still make it under the cap
        assert!(got.iter().any(|c| c.contains("len = sqrtf(a);")), "{got:#?}");
        let ints = src.replace("f32 ", "s32 ").replace("void f(s32 x)", "void f(f32 x)");
        assert!(kids(&ints).iter().all(|c| c.matches("    s32 ").count() == 5));
    }

}

#[cfg(test)]
mod scoped_merge_tests {
    use super::*;

    fn kids(src: &str) -> Vec<String> {
        scoped_merges(&cs(src), &['f']).iter().map(|c| c.iter().collect()).collect()
    }

    const SOURCE: &str = "s32 f(u16 *p, s32 n) {\n    u16 *in;\n    s32 g;\n\n    in = p;\n    for (g = 0; g < n; g++) {\n        u16 bits = *in++;\n\n        use(bits);\n    }\n    while (1) {\n        u16 *head;\n        u16 start;\n        s32 j;\n\n        head = p;\n        start = *head++;\n        if (start == 0) {\n            break;\n        }\n        for (j = 0; j < n; j++) {\n            put(head[j], start);\n        }\n        p = head;\n    }\n    return n;\n}\n";

    #[test]
    fn block_locals_of_every_type_share_in_one_child() {
        let got = kids(SOURCE);
        assert!(got.iter().any(|c| {
            c.contains("{\n    u16 bits;\n    u16 *in;\n    s32 g;\n\n    in = p;") && c.contains("        bits = *in++;\n")
                && c.contains("in = p;\n        bits = *in++;\n        if (bits == 0)") && c.contains("for (g = 0; g < n; g++) {\n            put(in[g], bits);")
                && c.contains("p = in;") && !c.contains("head") && !c.contains("start") && !c.contains("j")
        }), "{got:#?}");
    }

    #[test]
    fn a_life_that_crosses_another_keeps_its_own_variable() {
        // the cursor read after the second loop is still needed there: the two may not share
        let got = kids(&SOURCE.replace("return n;", "return *in;"));
        assert!(got.iter().all(|c| c.contains("u16 *head;")), "{got:#?}");
        // the second loop's own cursor read there may: only its breaks lead out of `while (1)`
        let read = SOURCE.replace("u16 *in;\n", "u16 *in;\n    u16 *head;\n").replace("        u16 *head;\n        u16 start;", "        u16 start;").replace("return n;", "return *head;");
        let got = kids(&read);
        assert!(got.iter().any(|c| !c.contains("head") && c.contains("return *in;")), "{got:#?}");
        // an initialiser another declaration follows can't become a statement
        let got = kids(&SOURCE.replace("u16 bits = *in++;\n", "u16 bits = *in++;\n        s32 k = 1;\n"));
        assert!(got.iter().all(|c| c.contains("u16 bits = *in++;") && c.contains("u16 start;")), "{got:#?}");
    }

    #[test]
    fn one_pair_alone_is_left_to_the_other_merges() {
        assert!(kids("void f(s32 n) {\n    s32 a;\n    f32 x;\n    u8 c;\n\n    a = n;\n    x = c = a;\n    use(x, c);\n    {\n        s32 b = n;\n\n        use(b);\n    }\n}\n").is_empty());
    }
}
