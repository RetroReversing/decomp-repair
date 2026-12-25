//! Rust-only repair: sink all single-block top-level array and scalar declarations into their
//! respective innermost enclosing non-loop blocks as one combined child (an array read only inside a loop: the
//! nearest non-loop block around that loop).
//!
//! ```text
//! void f(u8 *arg0) {
//!     f32 sp104[16];
//!     f32 var_fv1;
//!     f32 spBC[16];
//!     if (a) { ... sp104 ... var_fv1 ... }
//!     if (b) { ... spBC ... }
//! }
//!   ->
//! void f(u8 *arg0) {
//!     if (a) {
//!       f32 sp104[16];
//!       f32 var_fv1;
//!       ...
//!     }
//!     if (b) {
//!       f32 spBC[16];
//!       ...
//!     }
//! }
//! ```
//!
//! Why (`ido-7.1-ncc -O2 -mips2 -G 0 -non_shared -Xcpluscomm -Wab,-r4300_mul -woff 649,838,712`,
//! `func_802918A8` in Aero Fighters Assault):
//! `declaration_scope_sink_repairs` sinks only one top-level array or scalar at a time. When an
//! IDO 7.1 NCC C++ function has multiple `if`-scoped 4x4 stack matrices and block-local scalars
//! hoisted to the top of the function by m2c, sinking one declaration at a time leaves the
//! remaining top-level arrays at wrong offsets and an 8-byte larger stack frame; sinking all
//! single-block declarations together restores the exact stack layout in one step.
//!
//! A scalar or record whose address is only passed to calls is sunk too, under `declaration_scope_sink_all_addressed`
//! (the same function's sibling `updateStageSequence`: two matrices and three floats whose `&` kept them at the top,
//! 11 -> 0), and `..._addressed_slots` orders each block's `spXX` names by offset with unnamed words in the holes
//! between them (`checkCarrierTrap`, 41 -> 0). NCC gives homes scope by scope, so which block declares a local
//! decides its slot. `..._addressed_counters` keeps at the function's level the words a call assigns to a `temp_`
//! (NCC places them above its own call temps) and declares the loop counters with the arrays of the block around
//! their loops, ahead of that block's other words (`updateStageAnnouncer`, 11 -> 0).
use std::collections::BTreeMap;

use super::declaration_scope_sink_repairs::{blocks, innermost};
use super::integer_repair_support::{edit, view, View, IDENT};
use super::pattern_repairs::{blank_tail, finditer, re, re_m, slice};
use super::{cs, escape, RustRepairMeta};
use crate::pyre::Regex;
use crate::scan::py_isspace;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "declaration_scope_sink_all",
    families: &[
        "declaration_scope_sink_all",
        "array_declaration_scope_sink_all",
        "declaration_scope_sink_all_addressed",
        "declaration_scope_sink_all_addressed_slots",
        "declaration_scope_sink_all_addressed_counters",
    ],
    needs: &["source", "name"],
    order: 190,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;
type Edit = (usize, usize, Text);

const FAMILY_ALL: &str = "declaration_scope_sink_all";
const FAMILY_ARRAYS: &str = "array_declaration_scope_sink_all";
/// The same, locals whose address is passed on sunk too (and, `_slots`, in the order their `spXX` names give).
const FAMILY_ADDRESSED: &str = "declaration_scope_sink_all_addressed";
const FAMILY_SLOTS: &str = "declaration_scope_sink_all_addressed_slots";
/// The same, with what NCC lays out first left at the top and the loop counters beside their block's arrays.
const FAMILY_COUNTERS: &str = "declaration_scope_sink_all_addressed_counters";
const HEAD_ARGS: &str = r"\((?:[^(){}]|\((?:[^(){}]|\([^(){}]*\))*\))*\)";
const KEYWORDS: [&str; 6] = ["return", "case", "else", "goto", "sizeof", "do"];

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn count(clean: &[char], c: char, a: usize, b: usize) -> usize {
    slice(clean, a, b).iter().filter(|&&x| x == c).count()
}

fn rstrip_ws(t: &[char]) -> &[char] {
    let mut b = t.len();
    while b > 0 && py_isspace(t[b - 1]) {
        b -= 1;
    }
    &t[..b]
}

fn strip(t: &[char]) -> &[char] {
    super::wave3_m_util::strip(t)
}

fn head_before(clean: &[char], holder: usize) -> Text {
    let s = rstrip_ws(slice(clean, holder.saturating_sub(120), holder));
    s[s.len().saturating_sub(120)..].to_vec()
}

fn has_banned(part: &View) -> bool {
    re_m(r"\b(?:asm|__asm__|setjmp|longjmp)\b|^\s*#")
        .search(part.body(), 0)
        .is_some()
}

fn references_of(clean: &[char], local: &[char], body_start: usize, body_end: usize) -> Vec<usize> {
    let r = re(&format!(r"(?<![\w.>]){}\b", st(&escape(local))));
    r.find_all(slice(clean, body_start, body_end))
        .iter()
        .map(|m| body_start + m[0].unwrap())
        .collect()
}

fn redeclared_count(clean: &[char], local: &[char], body_start: usize, body_end: usize) -> usize {
    let r = re(&format!(
        r"\b({IDENT})[\s*]+{}\s*[;,\[=](?!=)",
        st(&escape(local))
    ));
    let region = slice(clean, body_start, body_end);
    r.find_all(region)
        .iter()
        .filter(|h| !KEYWORDS.contains(&st(&region[h[2].unwrap()..h[3].unwrap()]).as_str()))
        .count()
}

fn indent_trailing(t: &[char]) -> Text {
    let m = blank_tail(t);
    t[m[0].unwrap()..m[1].unwrap()].to_vec()
}

/// Whether every `&local` in the body is a call's argument (casts aside), so the address is gone when the block ends:
/// `p = &x;` and `return &x;` keep it, and such a local stays where it is.
fn address_only_passed(clean: &[char], esc: &str, body_start: usize, body_end: usize) -> bool {
    let body = slice(clean, body_start, body_end);
    re(&format!(r"(?&)\s*{esc}\b")).find_all(body).iter().all(|m| {
        let mut before = rstrip_ws(&body[..m[0].unwrap()]);
        while before.last() == Some(&')') {
            let Some(open) = before.iter().rposition(|&c| c == '(') else {
                return false;
            };
            let cast = &before[open + 1..before.len() - 1];
            if !cast.iter().all(|&c| c.is_alphanumeric() || "_ *".contains(c)) {
                return false;
            }
            before = rstrip_ws(&before[..open]);
        }
        matches!(before.last(), Some('(') | Some(','))
    })
}

struct SinkItem {
    addressed: bool,
    name: Text,
    /// A scalar of one word, whose home is four bytes, so it can fill the gap between two named slots.
    word: bool,
    is_array: bool,
    remove_start: usize,
    remove_end: usize,
    insert_at: usize,
    decl_line: Text,
}

fn expand_full_line_span(source: &[char], start: usize, end: usize) -> (usize, usize) {
    let line_start = source[..start]
        .iter()
        .rposition(|&c| c == '\n')
        .map_or(0, |p| p + 1);
    let prefix_ws = source[line_start..start].iter().all(|&c| c == ' ' || c == '\t');
    let mut rem_end = end;
    while rem_end < source.len() && (source[rem_end] == ' ' || source[rem_end] == '\t') {
        rem_end += 1;
    }
    if prefix_ws && rem_end < source.len() && source[rem_end] == '\n' {
        (line_start, rem_end + 1)
    } else {
        (start, end)
    }
}

fn block_indent(source: &[char], holder_open: usize) -> Text {
    let line_start = source[..holder_open]
        .iter()
        .rposition(|&c| c == '\n')
        .map_or(0, |p| p + 1);
    let mut i = line_start;
    while i < holder_open && (source[i] == ' ' || source[i] == '\t') {
        i += 1;
    }
    let mut ind = source[line_start..i].to_vec();
    ind.extend_from_slice(&cs("    "));
    ind
}

fn apply_sinks(source: &[char], items: &[&SinkItem]) -> Text {
    let mut edits: Vec<Edit> = Vec::new();
    let mut inserts: BTreeMap<usize, Text> = BTreeMap::new();
    for item in items {
        edits.push((item.remove_start, item.remove_end, vec![]));
        let entry = inserts.entry(item.insert_at).or_default();
        entry.extend_from_slice(&item.decl_line);
    }
    for (pos, text) in inserts {
        edits.push((pos, pos, text));
    }
    edit(source, &edits)
}

fn collect_sinks(source: &[char], name: &[char], with_addressed: bool) -> Vec<SinkItem> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    if has_banned(&part) {
        return vec![];
    }
    let bl = blocks(&part.clean, part.opening, part.end);
    let Some(top) = bl.iter().find(|b| b.0 == part.opening) else {
        return vec![];
    };
    let (body_start, body_end) = (part.opening + 1, top.1);
    let clean = &part.clean;
    let tops: Vec<(usize, usize)> = bl.iter().copied().filter(|b| b.0 > part.opening).collect();
    if tops.is_empty() {
        return vec![];
    }

    let array_re = re(&format!(
        r"((?:(?:unsigned|signed|const|register|volatile)\s+)*{IDENT}(?:\s+{IDENT})?[\s*]*?)\b({IDENT})\s*((?:\[[^\]\n]*\])+)\s*;"
    ));
    let scalar_re = re(&format!(
        r"((?:(?:unsigned|signed|const|register)\s+)*{IDENT}(?:\s+{IDENT})?[\s*]*?)\b({IDENT})\s*;"
    ));
    let ctl = re(r"\b(?:return|goto|break|continue|case|default|else|typedef|extern|static)\b");
    let array_loop_head = re(&format!(r"\b(?:for|while)\s*{HEAD_ARGS}\s*$|\bdo\s*$"));
    let scalar_loop_head = re(&format!(r"\b(?:for|while|switch)\s*{HEAD_ARGS}\s*$|\bdo\s*$"));

    let mut items: Vec<SinkItem> = Vec::new();
    let mut seen_spans: Vec<(usize, usize)> = Vec::new();

    let scan = |pattern: &Regex,
                is_array: bool,
                loop_head: &Regex,
                items: &mut Vec<SinkItem>,
                seen_spans: &mut Vec<(usize, usize)>| {
        for m in finditer(pattern, clean, body_start, body_end) {
            let (start, end) = (m[0].unwrap(), m[1].unwrap());
            if seen_spans.iter().any(|&(a, b)| start < b && a < end) {
                continue;
            }
            let depth = count(clean, '{', body_start, start) as isize
                - count(clean, '}', body_start, start) as isize;
            if depth != 0 {
                continue;
            }
            let ty = &clean[m[2].unwrap()..m[3].unwrap()];
            if ctl.search(ty, 0).is_some() {
                continue;
            }
            let last: Text = ty
                .split(|&c| py_isspace(c))
                .filter(|w| !w.is_empty())
                .last()
                .map_or(vec![], |w| w.to_vec());
            if KEYWORDS.contains(&st(&last).as_str()) {
                continue;
            }
            let local = &clean[m[4].unwrap()..m[5].unwrap()];
            let refs: Vec<usize> = references_of(clean, local, body_start, body_end)
                .into_iter()
                .filter(|&o| !(start <= o && o < end))
                .collect();
            if refs.is_empty() || redeclared_count(clean, local, body_start, body_end) != 1 {
                continue;
            }
            let mut addressed = false;
            if !is_array {
                let esc = st(&escape(local));
                if re(&format!(r"(?&)\s*{esc}\b"))
                    .search(slice(clean, body_start, body_end), 0)
                    .is_some()
                {
                    if !with_addressed || !address_only_passed(clean, &esc, body_start, body_end) {
                        continue;
                    }
                    addressed = true;
                }
            }
            let Some(mut holder) = innermost(&tops, &refs) else {
                continue;
            };
            if loop_head.search(&head_before(clean, holder.0), 0).is_some() {
                // An array read only in a loop's body goes to the nearest block around the loop that is no loop's body,
                // so its storage still spans every iteration, as at the top of the function (an N64 actor update, IDO
                // 5.3 -O2: two matrices read only in `for` bodies kept every frame slot 4 bytes off, 6 -> 1). A scalar,
                // or a loop at the function's own level, stays where it is.
                if !is_array {
                    continue;
                }
                let mut lifted = None;
                let mut at = holder;
                while let Some(outer) = tops.iter().copied().filter(|b| b.0 < at.0 && at.1 < b.1).max_by_key(|b| b.0) {
                    if loop_head.search(&head_before(clean, outer.0), 0).is_none() {
                        lifted = Some(outer);
                        break;
                    }
                    at = outer;
                }
                let Some(outer) = lifted else {
                    continue;
                };
                holder = outer;
            }
            let (rem_start, rem_end) = expand_full_line_span(source, start, end);
            let ind = if is_array {
                let before = &source[..start];
                let ls = before.iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
                let base = indent_trailing(&before[ls..]);
                if base.is_empty() {
                    block_indent(source, holder.0)
                } else {
                    [&base[..], &cs("    ")].concat()
                }
            } else {
                block_indent(source, holder.0)
            };
            let decl_line = [&cs("\n")[..], &ind, strip(&source[start..end])].concat();
            seen_spans.push((rem_start, rem_end));
            let word_type = st(strip(ty));
            items.push(SinkItem {
                addressed,
                name: local.to_vec(),
                word: !is_array && (word_type.ends_with('*') || matches!(word_type.as_str(), "s32" | "u32" | "f32" | "int")),
                is_array,
                remove_start: rem_start,
                remove_end: rem_end,
                insert_at: holder.0 + 1,
                decl_line,
            });
        }
    };

    scan(&array_re, true, &array_loop_head, &mut items, &mut seen_spans);
    scan(&scalar_re, false, &scalar_loop_head, &mut items, &mut seen_spans);
    items.sort_by_key(|it| it.remove_start);
    items
}

/// The offset `sp1C4` names.
fn slot(name: &[char]) -> Option<usize> {
    let text = st(name);
    usize::from_str_radix(text.strip_prefix("sp")?, 16).ok()
}

/// The locals of each block in the order their slot names give, highest first (the order they are declared in), an
/// unnamed word put in each hole between two named words; the rest keep their order, after them. None when no block
/// has two named slots, or the order is the one they have.
fn slot_order<'a>(items: &[&'a SinkItem]) -> Option<Vec<&'a SinkItem>> {
    let mut blocks: BTreeMap<usize, Vec<&SinkItem>> = BTreeMap::new();
    for item in items {
        blocks.entry(item.insert_at).or_default().push(item);
    }
    let mut out = vec![];
    for group in blocks.into_values() {
        let mut named: Vec<&SinkItem> = group.iter().copied().filter(|i| slot(&i.name).is_some()).collect();
        if named.len() < 2 {
            out.extend(group);
            continue;
        }
        named.sort_by_key(|i| std::cmp::Reverse(slot(&i.name)));
        let mut rest: Vec<&SinkItem> = group.iter().copied().filter(|i| slot(&i.name).is_none()).collect();
        for (k, item) in named.iter().enumerate() {
            out.push(*item);
            let Some(next) = named.get(k + 1) else { continue };
            let hole = slot(&item.name)?.saturating_sub(slot(&next.name)?) / 4;
            let mut free = if item.word { hole.saturating_sub(1) } else { 0 };
            while free > 0 {
                let Some(at) = rest.iter().position(|i| i.word) else { break };
                out.push(rest.remove(at));
                free -= 1;
            }
        }
        out.extend(rest);
    }
    let same = out.iter().map(|i| i.remove_start).collect::<Vec<_>>() == items.iter().map(|i| i.remove_start).collect::<Vec<_>>();
    (!same).then_some(out)
}

/// Whether the body assigns `name` a call's result (`name = f(..)`, casts aside).
fn assigned_from_call(source: &[char], name: &[char]) -> bool {
    let esc = st(&escape(name));
    re(&format!(r"(?<![\w.>]){esc}\s*=\s*(?:\([\w\s*]+\)\s*)*{IDENT}\s*\(")).search(source, 0).is_some()
}

/// Whether `name` is stepped by one, as a loop counter is.
fn stepped(source: &[char], name: &[char]) -> bool {
    let esc = st(&escape(name));
    re(&format!(r"(?<![\w.>]){esc}\s*(?:\+=\s*1\b|\+\+)|\+\+\s*{esc}\b")).search(source, 0).is_some()
}

/// The offset just past the `}` that closes the block opened before `at`.
fn block_end(clean: &[char], at: usize) -> usize {
    let mut depth = 1usize;
    for (k, &c) in clean.iter().enumerate().skip(at) {
        match c {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return k + 1;
                }
            }
            _ => {}
        }
    }
    clean.len()
}

/// `items` as NCC orders them: a `temp_` word a call assigns stays at the function's level, and a counter moves to the
/// nearest block with a sunk array around it, after that block's arrays. None when that changes nothing.
fn counter_order(source: &[char], name: &[char], mut items: Vec<SinkItem>) -> Option<Vec<SinkItem>> {
    let clean = view(source, name)?.clean;
    let arrays: Vec<(usize, usize)> = items.iter().filter(|i| i.is_array).map(|i| (i.insert_at, block_end(&clean, i.insert_at))).collect();
    let before = items.len();
    items.retain(|i| i.is_array || i.addressed || !(i.name.starts_with(&cs("temp_")) && assigned_from_call(&clean, &i.name)));
    let mut changed = items.len() != before;
    let mut counters = vec![];
    for (k, item) in items.iter_mut().enumerate() {
        if item.is_array || item.addressed || !item.word || !stepped(&clean, &item.name) {
            continue;
        }
        let Some(&(open, _)) = arrays.iter().filter(|a| a.0 <= item.insert_at && item.insert_at < a.1).max_by_key(|a| a.0) else {
            continue;
        };
        if open != item.insert_at {
            let decl = strip(&item.decl_line).to_vec();
            item.decl_line = [&cs("\n")[..], &block_indent(source, open - 1), &decl].concat();
            item.insert_at = open;
            changed = true;
        }
        counters.push(k);
    }
    if !changed {
        return None;
    }
    // stable: arrays, then counters, then the rest, each as declared
    let mut ranked: Vec<(u8, SinkItem)> = items
        .into_iter()
        .enumerate()
        .map(|(k, i)| (if i.is_array { 0 } else if counters.contains(&k) { 1 } else { 2 }, i))
        .collect();
    ranked.sort_by_key(|r| r.0);
    Some(ranked.into_iter().map(|r| r.1).collect())
}

/// The children that also sink locals whose address is passed on: all such locals and arrays, the scalars alone (a
/// matrix declared over the function's constants must stay at the top), or the one-word scalars alone, each as declared
/// and by slot names.
fn addressed_variants(source: &[char], name: &[char], out: &mut Vec<(Text, Text)>) {
    let items = collect_sinks(source, name, true);
    if !items.iter().any(|i| i.addressed) {
        return;
    }
    let all: Vec<&SinkItem> = items.iter().collect();
    let scalars: Vec<&SinkItem> = items.iter().filter(|i| !i.is_array).collect();
    // words alone: a byte or halfword declared at the top (a flag's local) has its home there in the target
    let words: Vec<&SinkItem> = items.iter().filter(|i| i.word).collect();
    for chosen in [all, scalars, words] {
        let ordered = slot_order(&chosen);
        for (family, list) in [(FAMILY_ADDRESSED, Some(chosen)), (FAMILY_SLOTS, ordered)] {
            let Some(list) = list else { continue };
            let child = apply_sinks(source, &list);
            if !list.is_empty() && child != source && !out.iter().any(|(_, c)| *c == child) {
                out.push((cs(family), child));
            }
        }
    }
    if let Some(list) = counter_order(source, name, collect_sinks(source, name, true)) {
        let child = apply_sinks(source, &list.iter().collect::<Vec<_>>());
        if child != source && !out.iter().any(|(_, c)| *c == child) {
            out.push((cs(FAMILY_COUNTERS), child));
        }
    }
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let items = collect_sinks(source, name, false);
    if items.len() < 2 {
        let mut out = vec![];
        addressed_variants(source, name, &mut out);
        return out;
    }

    let mut out: Vec<(Text, Text)> = Vec::new();
    let all_refs: Vec<&SinkItem> = items.iter().collect();
    let cand_all = apply_sinks(source, &all_refs);
    if cand_all != source {
        out.push((cs(FAMILY_ALL), cand_all));
    }

    let array_refs: Vec<&SinkItem> = items.iter().filter(|it| it.is_array).collect();
    if array_refs.len() >= 2 && array_refs.len() < items.len() {
        let cand_arrays = apply_sinks(source, &array_refs);
        if cand_arrays != source && !out.iter().any(|(_, c)| *c == cand_arrays) {
            out.push((cs(FAMILY_ARRAYS), cand_arrays));
        }
    }
    addressed_variants(source, name, &mut out);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "declaration_scope_sink_all.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str, func: &str) -> Vec<(String, String)> {
        variants(&cs(src), &cs(func))
            .into_iter()
            .map(|(f, t)| (f.into_iter().collect(), t.into_iter().collect()))
            .collect()
    }

    #[test]
    fn sinks_multiple_if_scoped_matrices_and_scalar_together() {
        let src = "\
void func_802918A8(u8 *arg0) {
    f32 sp144;
    f32 sp104[16];
    f32 var_fv1;
    f32 spBC[16];
    f32 sp7C[16];
    f32 sp38[16];

    sp144 = get_dt();
    if (arg0[0] == 0) {
        init_mtx(sp104);
        var_fv1 = sp144;
        use_val(var_fv1);
    }
    if (arg0[1] != 0) {
        init_mtx(spBC);
    }
    if (arg0[2] == 2) {
        if (arg0[3] != 0) {
            init_mtx(sp7C);
        }
        if (arg0[4] != 0) {
            init_mtx(sp38);
        }
    }
}
";
        let got = run(src, "func_802918A8");
        assert_eq!(got.len(), 2);
        assert_eq!(got[0].0, FAMILY_ALL);
        assert_eq!(got[1].0, FAMILY_ARRAYS);

        // Combined all: sp104 and var_fv1 sink into first if, spBC into second, sp7C/sp38 into inner ifs; sp144 stays at top.
        let all = &got[0].1;
        assert!(all.contains("    f32 sp144;\n"));
        assert!(all.contains("if (arg0[0] == 0) {\n        f32 sp104[16];\n        f32 var_fv1;\n"));
        assert!(all.contains("if (arg0[1] != 0) {\n        f32 spBC[16];\n"));
        assert!(all.contains("if (arg0[3] != 0) {\n        f32 sp7C[16];\n"));
        assert!(all.contains("if (arg0[4] != 0) {\n        f32 sp38[16];\n"));

        // Arrays-only keeps var_fv1 at top level.
        let arrays = &got[1].1;
        assert!(arrays.contains("    f32 var_fv1;\n"));
        assert!(arrays.contains("if (arg0[0] == 0) {\n        f32 sp104[16];\n        init_mtx(sp104);"));
    }

    #[test]
    fn skips_single_sinkable_local() {
        let src = "\
void f(s32 x) {
    f32 m[16];
    if (x) {
        init_mtx(m);
    }
}
";
        assert!(run(src, "f").is_empty());
    }

    #[test]
    fn lifts_an_array_read_in_a_loop_to_the_block_around_the_loop() {
        let src = "\
void f(u8 *arg0) {
    s32 i;
    s32 sp168[16];
    s32 sp128[16];
    s32 sp5C[16];
    if (arg0[0] == 2) {
        load(sp168);
        for (i = 0; i != 3; i++) {
            use_arr(sp128);
            use_arr(sp168);
        }
    }
    if (arg0[0] == 3) {
        load(sp5C);
    }
}
";
        let got = run(src, "f");
        let all = &got[0].1;
        assert!(all.contains("        s32 sp168[16];\n        s32 sp128[16];\n        load(sp168);"), "{all}");
        assert!(all.contains("for (i = 0; i != 3; i++) {\n            use_arr(sp128);"), "{all}");
        assert!(all.contains("    if (arg0[0] == 3) {\n        s32 sp5C[16];"), "{all}");
    }

    #[test]
    fn skips_loop_blocks_and_address_taken_scalars() {
        let src = "\
void f(s32 n) {
    s32 i;
    f32 a[4];
    s32 x;
    f32 b[4];
    for (i = 0; i < n; i++) {
        use_arr(a);
    }
    if (n > 0) {
        p = &x;
        use_arr(b);
    }
}
";
        // Only `b` is sinkable (a is in a for loop, x's address is kept), so < 2 items -> empty.
        assert!(run(src, "f").is_empty());
    }

    #[test]
    fn sinks_locals_whose_address_is_only_passed_on() {
        let src = "\
void f(u8 *arg0, s32 n) {
    s32 band;
    FMtx m;
    f32 x;
    s32 i;
    for (i = 0; i < n; i++) {
        if (arg0[i]) {
            fill(&band, (FMtx *) &m);
            use_val(band, m.a, x);
        }
    }
}
";
        let got = run(src, "f");
        assert_eq!(got[0].0, FAMILY_ADDRESSED);
        assert!(got[0].1.contains("if (arg0[i]) {\n            s32 band;\n            FMtx m;\n            f32 x;\n"), "{}", got[0].1);
    }

    #[test]
    fn counters_join_their_arrays_and_call_results_stay_at_the_top() {
        let src = "\
void f(u8 *arg0) {
    s32 temp_s0;
    s32 sp160;
    f32 sp114[16];
    s32 sp104;
    s32 var_s1;
    if (arg0[0]) {
        temp_s0 = pick(&sp160);
        use_val(temp_s0, temp_s0);
    }
    if (arg0[1]) {
        init(sp114);
        if (arg0[2]) {
            sp104 = count(sp114);
            for (var_s1 = 0; var_s1 < sp104; var_s1++) {
                use_val(var_s1);
            }
        }
    }
}
";
        let got = run(src, "f");
        let child = &got.iter().find(|g| g.0 == FAMILY_COUNTERS).expect("child").1;
        assert!(child.starts_with("void f(u8 *arg0) {\n    s32 temp_s0;\n"), "{child}");
        assert!(child.contains("    if (arg0[1]) {\n        f32 sp114[16];\n        s32 var_s1;\n"), "{child}");
        assert!(child.contains("        if (arg0[2]) {\n            s32 sp104;\n"), "{child}");
    }

    #[test]
    fn a_child_leaves_byte_locals_at_the_top() {
        let src = "\
void f(u8 *arg0) {
    u8 flag;
    f32 x;
    f32 y;
    if (arg0) {
        flag = 1;
        get(&x, &y, flag);
    }
}
";
        let got = run(src, "f");
        assert!(got.iter().any(|(_, c)| c.contains("    u8 flag;\n    if (arg0) {\n        f32 x;\n        f32 y;\n")), "{got:?}");
    }

    #[test]
    fn orders_a_block_by_slot_names_with_unnamed_words_in_the_holes() {
        let src = "\
void f(u8 *arg0) {
    f32 sp54;
    f32 sp64;
    f32 sp68;
    f32 temp_fv0;
    f32 temp_fv1;
    f32 temp_fv2;
    f32 temp_fa0;
    if (arg0) {
        temp_fv0 = sp68 + sp64;
        temp_fv1 = temp_fv0 + sp54;
        temp_fv2 = temp_fv1 + temp_fa0;
        get(&sp68, &sp64, &sp54, temp_fv2);
    }
}
";
        let got = run(src, "f");
        let slots = &got.iter().find(|(f, _)| f == FAMILY_SLOTS).expect("a slot-ordered child").1;
        assert!(
            slots.contains("        f32 sp68;\n        f32 sp64;\n        f32 temp_fv0;\n        f32 temp_fv1;\n        f32 temp_fv2;\n        f32 sp54;\n        f32 temp_fa0;\n"),
            "{slots}"
        );
    }
}
