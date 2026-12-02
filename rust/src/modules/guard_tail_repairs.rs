//! Rust-only repair: two shapes that a 9511-instruction N64 track-editor rule function (KMC GCC 2.7.2
//! `-G0 -mips3 -mgp32 -mfp32 -O1`) needed at dozens of sites at once, where a child that changes one site scores worse
//! than its parent (before -> after scores are that function's).
//!
//! - `update_after_guard_all`: `v |= K;` (or another constant update of a local) followed by the trailing guard of its
//!   block, `if (c) { ... }`, written after the guard, at every such site in one child (and one child per updated
//!   local). With the update first, each arm ends `...; if (c) {fix} goto END;` and jump.c's cross-jumping (the
//!   `find_cross_jump` walk back from each `goto END`) folds the identical guarded fixes of all arms into one copy; with
//!   the update after the guard the guard's join label sits between the fix and the update, the walk stops at that
//!   label, every arm keeps its own fix, and reorg fills the guard branch's delay slot with the update (`bne ..., END;
//!   ori $s0, $s0, 2`). 144 sites in one function: one site alone scored 79000..171865 from 79480; all at once 2120.
//! - `dead_flag_local_reuse`: a later local (`u8 a;`) whose every value lives in the block where it is assigned,
//!   written as an earlier integer local that only ever holds constants and is dead there (a flag tested before the
//!   block, or only on the other side of an `if`/`else`), with the flag's declaration narrowed to the later local's
//!   type. global.c gives the merged pseudo the flag's callee-saved register (`lbu $s5, ...(D_801C7AD8)` where the
//!   separate local took `$a0`), and the narrow type keeps the flag test a plain `sltu` on the byte. Each half alone is
//!   worse (2120 -> 2725 narrowing, 2120 -> 4400 reuse); both pairs together 2120 -> 505.
//! - `reread_scalar_record`: a scalar `extern T g;` read more than once in the function, declared as a one-member
//!   record (`extern struct { T v; } g;`, every use `g.v`). A record's address is built once per extended block
//!   (`lui $t0; addiu $t0, %lo(g)`, then `lhu $v0, 0($t0)` for each read across an intervening store) where a plain
//!   scalar is reloaded with `lui; lhu %lo(g)`, 505 -> 0. One child per global, the closest pair of reads first.
use super::csource::{blank, find};
use super::integer_repair_support::edit;
use super::pattern_repairs::re;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "guard_tail_repairs",
    families: &["update_after_guard_all", "dead_flag_local_reuse", "reread_scalar_record"],
    needs: &["source", "name"],
    order: 1000,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const LIMIT: usize = 12;

type Text = Vec<char>;

fn s(t: &[char]) -> String {
    t.iter().collect()
}

fn is_ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// The index of the bracket closing the one at `open` (`(`, `{` or `[`), before `hi`.
fn close_of(clean: &[char], open: usize, hi: usize) -> Option<usize> {
    let (a, b) = match clean.get(open) {
        Some('(') => ('(', ')'),
        Some('{') => ('{', '}'),
        Some('[') => ('[', ']'),
        _ => return None,
    };
    let mut depth = 0i64;
    for (i, &ch) in clean.iter().enumerate().take(hi).skip(open) {
        if ch == a {
            depth += 1;
        } else if ch == b {
            depth -= 1;
            if depth == 0 {
                return Some(i);
            }
        }
    }
    None
}

fn skip_ws(clean: &[char], mut i: usize, hi: usize) -> usize {
    while i < hi && clean[i].is_whitespace() {
        i += 1;
    }
    i
}

fn word_at(clean: &[char], i: usize, w: &str) -> bool {
    let wc: Vec<char> = w.chars().collect();
    i + wc.len() <= clean.len()
        && clean[i..i + wc.len()] == wc[..]
        && (i == 0 || !is_ident(clean[i - 1]))
        && clean.get(i + wc.len()).map_or(true, |&c| !is_ident(c))
}

/// The function body `(after its '{', its closing '}')`.
fn body(source: &[char], clean: &[char], name: &[char]) -> Option<(usize, usize)> {
    let (fstart, fend) = find(source, name)?;
    let m = re(&format!(r"\b{}\s*\([^{{}};]*\)\s*\{{", s(name))).search(&clean[..fend.min(clean.len())], fstart)?;
    let open = m[1]? - 1;
    let close = close_of(clean, open, clean.len())?;
    Some((open + 1, close))
}

/// Whole-word positions of `name` in `clean[lo..hi]`, not member names (`.x`, `->x`).
fn mentions(clean: &[char], name: &str, lo: usize, hi: usize) -> Vec<usize> {
    let nc: Vec<char> = name.chars().collect();
    let mut out = vec![];
    let mut i = lo;
    while i + nc.len() <= hi {
        if clean[i..i + nc.len()] == nc[..]
            && (i == 0 || (!is_ident(clean[i - 1]) && clean[i - 1] != '.' && !(clean[i - 1] == '>' && i >= 2 && clean[i - 2] == '-')))
            && clean.get(i + nc.len()).map_or(true, |&c| !is_ident(c))
        {
            out.push(i);
            i += nc.len();
        } else {
            i += 1;
        }
    }
    out
}

/// The end (one past) of the statement starting at `i`: an `if` with its `else` chain, a `{}` block, or up to `;`.
fn statement_end(clean: &[char], i: usize, hi: usize) -> Option<usize> {
    let i = skip_ws(clean, i, hi);
    if clean.get(i) == Some(&'{') {
        return Some(close_of(clean, i, hi)? + 1);
    }
    if word_at(clean, i, "if") || word_at(clean, i, "while") || word_at(clean, i, "for") || word_at(clean, i, "switch") {
        let open = skip_ws(clean, i + 2, hi);
        let open = if clean.get(open) == Some(&'(') { open } else { skip_ws(clean, i + if word_at(clean, i, "if") { 2 } else { 5 }, hi) };
        let open = (i..hi).find(|&k| clean[k] == '(')?.max(open.min(hi));
        let cond = close_of(clean, open, hi)?;
        let end = statement_end(clean, cond + 1, hi)?;
        if word_at(clean, i, "if") {
            let j = skip_ws(clean, end, hi);
            if word_at(clean, j, "else") {
                return statement_end(clean, j + 4, hi);
            }
        }
        return Some(end);
    }
    if word_at(clean, i, "do") {
        let end = statement_end(clean, i + 2, hi)?;
        let semi = (end..hi).find(|&k| clean[k] == ';')?;
        return Some(semi + 1);
    }
    let mut depth = 0i64;
    for k in i..hi {
        match clean[k] {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            ';' if depth == 0 => return Some(k + 1),
            _ => {}
        }
    }
    None
}

/// The innermost `{ ... }` around `at` inside `lo..hi`: `(open, close)`.
fn enclosing_block(clean: &[char], at: usize, lo: usize, hi: usize) -> Option<(usize, usize)> {
    let mut depth = 0i64;
    let mut k = at;
    while k > lo {
        k -= 1;
        match clean[k] {
            '}' => depth += 1,
            '{' => {
                if depth == 0 {
                    return Some((k, close_of(clean, k, hi)?));
                }
                depth -= 1;
            }
            _ => {}
        }
    }
    None
}

fn line_start(clean: &[char], i: usize) -> usize {
    let mut k = i;
    while k > 0 && clean[k - 1] != '\n' {
        k -= 1;
    }
    k
}

fn constant(t: &str) -> Option<i64> {
    let t = t.trim().trim_end_matches(['u', 'U', 'l', 'L']);
    if let Some(h) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        i64::from_str_radix(h, 16).ok()
    } else {
        t.parse::<i64>().ok()
    }
}

/// `update_after_guard_all`.
fn update_after_guard(source: &[char], clean: &[char], lo: usize, hi: usize) -> Vec<(Text, Text)> {
    let rx = re(r"(?m)^[ \t]*([A-Za-z_]\w*)[ \t]*(\|=|&=|\^=|\+=|-=|=)[ \t]*(0x[0-9A-Fa-f]+|[0-9]+)[ \t]*;[ \t]*\n");
    let mut sites: Vec<(String, usize, usize, usize)> = vec![]; // (var, line start, line end, insert at)
    let mut at = lo;
    while let Some(m) = rx.search(&clean[..hi], at) {
        let (ms, me) = (m[0].unwrap(), m[1].unwrap());
        at = me;
        let var = s(&clean[m[2].unwrap()..m[3].unwrap()]);
        if ["return", "else", "case", "goto"].contains(&var.as_str()) {
            continue;
        }
        let first = skip_ws(clean, ms, me);
        if clean[..first].iter().rev().find(|c| !c.is_whitespace()).map_or(true, |&c| !(c == ';' || c == '{' || c == '}')) {
            continue;
        }
        let g = skip_ws(clean, me, hi);
        if !word_at(clean, g, "if") {
            continue;
        }
        let Some(open) = (g + 2..hi).find(|&k| !clean[k].is_whitespace()) else { continue };
        if clean[open] != '(' {
            continue;
        }
        let Some(cond) = close_of(clean, open, hi) else { continue };
        let b = skip_ws(clean, cond + 1, hi);
        if clean.get(b) != Some(&'{') {
            continue;
        }
        let Some(bend) = close_of(clean, b, hi) else { continue };
        let mut end = bend + 1;
        let j = skip_ws(clean, end, hi);
        let end_semi = clean.get(j) == Some(&';');
        if end_semi {
            end = j + 1;
        }
        let k = skip_ws(clean, end, hi);
        if clean.get(k) != Some(&'}') || word_at(clean, j, "else") {
            continue;
        }
        if !mentions(clean, &var, g, end).is_empty() {
            continue;
        }
        sites.push((var, line_start(clean, ms), me, end));
    }
    let mut out = vec![];
    let mut groups: Vec<Option<String>> = vec![None];
    for (v, ..) in &sites {
        if !groups.contains(&Some(v.clone())) {
            groups.push(Some(v.clone()));
        }
    }
    if groups.len() == 2 {
        groups.truncate(1);
    }
    for group in groups {
        let mut edits: Vec<(usize, usize, Text)> = vec![];
        for (v, ls, le, ins) in &sites {
            if group.as_ref().map_or(false, |g| g != v) {
                continue;
            }
            let line: Text = source[*ls..*le - 1].to_vec();
            edits.push((*ls, *le, vec![]));
            let mut insertion = vec!['\n'];
            insertion.extend(line);
            edits.push((*ins, *ins, insertion));
        }
        if !edits.is_empty() && out.len() < LIMIT {
            out.push((cs("update_after_guard_all"), edit(source, &edits)));
        }
    }
    out
}

const INT_TYPES: &[&str] = &["s8", "u8", "s16", "u16", "s32", "u32", "char", "short", "int", "long", "unsigned char",
    "signed char", "unsigned short", "unsigned int", "unsigned", "signed", "unsigned long"];

fn type_bits(t: &str) -> (u32, bool) {
    match t {
        "s8" | "signed char" | "char" => (8, true),
        "u8" | "unsigned char" => (8, false),
        "s16" | "short" => (16, true),
        "u16" | "unsigned short" => (16, false),
        "u32" | "unsigned int" | "unsigned" | "unsigned long" => (32, false),
        _ => (32, true),
    }
}

/// Is the mention at `p` of `v` a plain `v = ...` (not `==`)?
fn assigns_at(clean: &[char], p: usize, len: usize) -> bool {
    let j = skip_ws(clean, p + len, clean.len());
    clean.get(j) == Some(&'=') && clean.get(j + 1) != Some(&'=')
}

/// Does a write or address use appear at `p` (`v op= `, `v++`, `++v`, `&v`)?
fn other_write_at(clean: &[char], p: usize, len: usize) -> bool {
    let j = skip_ws(clean, p + len, clean.len());
    let two: String = clean[j..(j + 2).min(clean.len())].iter().collect();
    let before = clean[..p].iter().rev().find(|c| !c.is_whitespace()).copied();
    ["+=", "-=", "|=", "&=", "^=", "*=", "/=", "%=", "<<", ">>", "++", "--"].iter().any(|op| two.starts_with(op) && !(*op == "<<" || *op == ">>") || (two == "<<" || two == ">>") && clean.get(j + 2) == Some(&'='))
        || before == Some('&') && clean[..p].iter().rev().nth(1).map_or(true, |&c| c != '&')
        || before == Some('+') && clean[..p].iter().rev().nth(1) == Some(&'+')
        || before == Some('-') && clean[..p].iter().rev().nth(1) == Some(&'-')
}

/// The statement range `(start, end)` of the `else` part of the `if` statement whose then-block is `(open, close)`.
fn else_part(clean: &[char], close: usize, hi: usize) -> Option<(usize, usize)> {
    let j = skip_ws(clean, close + 1, hi);
    if !word_at(clean, j, "else") {
        return None;
    }
    Some((j, statement_end(clean, j + 4, hi)?))
}

/// Is `m` only reachable on paths that do not pass through `p` (it lies in an `else` of an `if` whose then-part holds `p`)?
fn exclusive(clean: &[char], p: usize, m: usize, lo: usize, hi: usize) -> bool {
    let mut at = p;
    while let Some((open, close)) = enclosing_block(clean, at, lo, hi) {
        if let Some((es, ee)) = else_part(clean, close, hi) {
            if es <= m && m < ee {
                return true;
            }
        }
        if open <= lo {
            break;
        }
        at = open;
    }
    false
}

/// `dead_flag_local_reuse`.
fn dead_flag_reuse(source: &[char], clean: &[char], lo: usize, hi: usize) -> Vec<(Text, Text)> {
    let decl = re(r"(?m)^[ \t]*((?:unsigned[ \t]+|signed[ \t]+)?[A-Za-z_]\w*)[ \t]+([A-Za-z_]\w*)[ \t]*;[ \t]*\n");
    let mut decls: Vec<(String, String, usize, usize)> = vec![]; // (type, name, line start, line end)
    let mut at = lo;
    while let Some(m) = decl.search(&clean[..hi], at) {
        let t = s(&clean[m[2].unwrap()..m[3].unwrap()]);
        if !INT_TYPES.contains(&t.as_str()) {
            break;
        }
        decls.push((t, s(&clean[m[4].unwrap()..m[5].unwrap()]), line_start(clean, m[0].unwrap()), m[1].unwrap()));
        at = m[1].unwrap();
    }
    let code = decls.last().map_or(lo, |d| d.3);
    // flags: every assignment a constant, no other write, no address taken
    let mut flags: Vec<(usize, i64, i64)> = vec![]; // (decl index, min, max constant)
    for (i, (_, n, ..)) in decls.iter().enumerate() {
        let ms = mentions(clean, n, code, hi);
        if ms.is_empty() {
            continue;
        }
        let mut ok = true;
        let (mut lo_c, mut hi_c) = (i64::MAX, i64::MIN);
        for &p in &ms {
            if other_write_at(clean, p, n.len()) {
                ok = false;
                break;
            }
            if assigns_at(clean, p, n.len()) {
                let eq = skip_ws(clean, p + n.len(), hi);
                let semi = (eq..hi).find(|&k| clean[k] == ';').unwrap_or(hi);
                match constant(&s(&clean[eq + 1..semi])) {
                    Some(c) => {
                        lo_c = lo_c.min(c);
                        hi_c = hi_c.max(c);
                    }
                    None => {
                        ok = false;
                        break;
                    }
                }
            }
        }
        if ok && lo_c <= hi_c {
            flags.push((i, lo_c, hi_c));
        }
    }
    // candidates: later locals whose every value lives in the block it is assigned in
    let mut pairs: Vec<(usize, usize)> = vec![]; // (later decl, flag decl)
    for (li, (lt, ln, ..)) in decls.iter().enumerate() {
        let ms = mentions(clean, ln, code, hi);
        if ms.is_empty() || flags.iter().any(|f| f.0 == li) {
            continue;
        }
        let mut ranges: Vec<(usize, usize)> = vec![];
        for &p in &ms {
            if assigns_at(clean, p, ln.len()) {
                if let Some((_, close)) = enclosing_block(clean, p, lo, hi) {
                    ranges.push((p, close));
                }
            }
        }
        if ranges.is_empty() || ms.iter().any(|&p| !ranges.iter().any(|&(a, b)| a <= p && p < b)) {
            continue;
        }
        // the first mention in each range must be the assignment (no read of an older value)
        if ranges.iter().any(|&(a, _)| ms.iter().any(|&p| p < a && ranges.iter().all(|&(c, d)| !(c <= p && p < d)))) {
            continue;
        }
        let (bits, signed) = type_bits(lt);
        for &(fi, fmin, fmax) in &flags {
            let (_, fname, ..) = &decls[fi];
            let fm = mentions(clean, fname, code, hi);
            let (lo_ok, hi_ok) = if signed { (-(1i64 << (bits - 1)), (1i64 << (bits - 1)) - 1) } else { (0, (1i64 << bits) - 1) };
            if fmin < lo_ok || fmax > hi_ok {
                continue;
            }
            let mut ok = true;
            for &(a, b) in &ranges {
                for &q in &fm {
                    if a <= q && q < b {
                        ok = false; // the flag is used while the local is live
                    } else if q >= b && !exclusive(clean, a, q, lo, hi) {
                        // the flag is read again after the block: only when that read is assigned first in its own block
                        if !assigns_at(clean, q, fname.len()) {
                            ok = false;
                        }
                    }
                }
            }
            if ok {
                pairs.push((li, fi));
            }
        }
    }
    let build = |chosen: &[(usize, usize)]| -> Text {
        let mut edits: Vec<(usize, usize, Text)> = vec![];
        for &(li, fi) in chosen {
            let (lt, ln, ls, le) = &decls[li];
            let (ft, _, fs, _) = &decls[fi];
            edits.push((*ls, *le, vec![]));
            if lt != ft {
                let tstart = skip_ws(clean, *fs, hi);
                edits.push((tstart, tstart + ft.chars().count(), cs(lt)));
            }
            for p in mentions(clean, ln, code, hi) {
                edits.push((p, p + ln.len(), cs(&decls[fi].1)));
            }
        }
        edit(source, &edits)
    };
    let mut out = vec![];
    for &pair in &pairs {
        if out.len() < LIMIT {
            out.push((cs("dead_flag_local_reuse"), build(&[pair])));
        }
    }
    // all pairs at once, each local and each flag used once (later locals in declaration order)
    let mut chosen: Vec<(usize, usize)> = vec![];
    for &(li, fi) in &pairs {
        if !chosen.iter().any(|&(a, b)| a == li || b == fi) {
            chosen.push((li, fi));
        }
    }
    if chosen.len() > 1 && out.len() < LIMIT {
        out.push((cs("dead_flag_local_reuse"), build(&chosen)));
    }
    out
}

/// `reread_scalar_record`.
fn scalar_record(source: &[char], clean: &[char], lo: usize, hi: usize) -> Vec<(Text, Text)> {
    let rx = re(r"\bextern[ \t]+((?:unsigned[ \t]+|signed[ \t]+)?[A-Za-z_]\w*)[ \t]+([A-Za-z_]\w*)[ \t]*;");
    let mut found: Vec<(usize, Text)> = vec![];
    let mut at = 0;
    while let Some(m) = rx.search(&clean[..lo], at) {
        at = m[1].unwrap();
        let t = s(&clean[m[2].unwrap()..m[3].unwrap()]);
        let n = s(&clean[m[4].unwrap()..m[5].unwrap()]);
        if !INT_TYPES.contains(&t.as_str()) {
            continue;
        }
        let ms = mentions(clean, &n, lo, hi);
        if ms.len() < 2 || ms.iter().any(|&p| clean[..p].iter().rev().find(|c| !c.is_whitespace()) == Some(&'&')) {
            continue;
        }
        let gap = ms.windows(2).map(|w| w[1] - w[0]).min().unwrap_or(usize::MAX);
        let mut edits: Vec<(usize, usize, Text)> = vec![(m[2].unwrap(), m[3].unwrap(), cs(&format!("struct {{ {t} v; }}")))];
        for p in mentions(clean, &n, lo, clean.len()) {
            edits.push((p + n.len(), p + n.len(), cs(".v")));
        }
        found.push((gap, edit(source, &edits)));
    }
    found.sort_by_key(|f| f.0);
    found.into_iter().take(2 * LIMIT).map(|(_, t)| (cs("reread_scalar_record"), t)).collect()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let clean = blank(source);
    let Some((lo, hi)) = body(source, &clean, name) else { return vec![] };
    let mut out = update_after_guard(source, &clean, lo, hi);
    out.extend(dead_flag_reuse(source, &clean, lo, hi));
    out.extend(scalar_record(source, &clean, lo, hi));
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "guard_tail_repairs.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str, family: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().filter(|(f, _)| s(f) == family).map(|(_, t)| s(&t)).collect()
    }

    fn squash(t: &str) -> String {
        t.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn moves_every_update_after_its_guard() {
        let src = "u8 f(u8 c) {\n    u8 changed;\n    changed = 0;\n    if (c < 5) {\n        if (a != b) {\n            T[a] = 1;\n            changed |= 1;\n            if (mode == 4) { T[a] += 0x2E; };\n        }\n    } else {\n        if (a == 3) {\n            T[b] = 2;\n            changed |= 2;\n            if (mode == 4) {\n                T[b] += 0x2E;\n            }\n        }\n    }\n    return changed;\n}\n";
        let out = run(src, "update_after_guard_all");
        assert_eq!(out.len(), 1, "{out:?}");
        let t = squash(&out[0]);
        assert!(t.contains("T[a] = 1; if (mode == 4) { T[a] += 0x2E; }; changed |= 1; }"), "{t}");
        assert!(t.contains("T[b] = 2; if (mode == 4) { T[b] += 0x2E; } changed |= 2; }"), "{t}");
        assert!(t.contains("changed = 0; if (c < 5)"), "{t}");
    }

    #[test]
    fn keeps_an_update_the_guard_reads() {
        let src = "u8 f(u8 c) {\n    u8 changed;\n    if (c) {\n        changed |= 1;\n        if (changed == 4) { g(); }\n    }\n    return changed;\n}\n";
        assert!(run(src, "update_after_guard_all").is_empty());
    }

    #[test]
    fn keeps_an_update_before_more_statements() {
        let src = "u8 f(u8 c) {\n    u8 changed;\n    if (c) {\n        changed |= 1;\n        if (c == 4) { g(); }\n        h();\n    }\n    return changed;\n}\n";
        assert!(run(src, "update_after_guard_all").is_empty());
    }

    #[test]
    fn reuses_dead_flags_for_block_locals() {
        let src = "u8 f(void) {\n    s32 s4;\n    s32 s5;\n    u8 pA;\n    u8 pB;\n    s4 = 0;\n    s5 = 0;\n    if (x) s5 = 1;\n    if (y) s4 = 1;\n    if (m == 5) {\n        if (s5 || s4) {\n            pA = T[a];\n            pB = T[b];\n            g(pA, pB);\n        }\n    } else if (m == 6) {\n        if (s5) {\n            pA = T[a];\n            g(pA, 0);\n        }\n        if (s4) {\n            pB = T[b];\n            g(pB, 1);\n        }\n    }\n    return 0;\n}\n";
        let out = run(src, "dead_flag_local_reuse");
        let all = out.iter().find(|t| !t.contains("pA") && !t.contains("pB")).expect("a child with both pairs");
        let t = squash(all);
        assert!(t.contains("u8 s4; u8 s5; s4 = 0;"), "{t}");
        assert!(t.contains("if (s5 || s4) { s5 = T[a]; s4 = T[b]; g(s5, s4); }"), "{t}");
        assert!(t.contains("if (s5) { s5 = T[a]; g(s5, 0); } if (s4) { s4 = T[b]; g(s4, 1); }"), "{t}");
    }

    #[test]
    fn keeps_a_flag_read_after_the_block() {
        let src = "u8 f(void) {\n    s32 s5;\n    u8 pA;\n    s5 = 0;\n    if (x) s5 = 1;\n    if (m) {\n        pA = T[a];\n        g(pA);\n    }\n    if (s5) h();\n    return 0;\n}\n";
        assert!(run(src, "dead_flag_local_reuse").is_empty());
    }

    #[test]
    fn wraps_a_reread_scalar_global() {
        let src = "extern u16 g;\nextern u8 T[];\nvoid f(void) {\n    x = T[g];\n    T[1] = 2;\n    y = g;\n}\n";
        let out = run(src, "reread_scalar_record");
        assert_eq!(out.len(), 1, "{out:?}");
        let t = squash(&out[0]);
        assert!(t.contains("extern struct { u16 v; } g;") && t.contains("x = T[g.v];") && t.contains("y = g.v;"), "{t}");
    }

    #[test]
    fn keeps_a_flag_too_wide_for_the_local() {
        let src = "u8 f(void) {\n    s32 s5;\n    u8 pA;\n    s5 = 0;\n    if (x) s5 = 300;\n    if (s5) {\n        pA = T[a];\n        g(pA);\n    }\n    return 0;\n}\n";
        assert!(run(src, "dead_flag_local_reuse").is_empty());
    }
}
