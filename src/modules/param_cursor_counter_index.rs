//! Rust-only repair: pointer cursors copied from parameters and stepped beside a counter, written as the parameters
//! indexed by that counter, with the counter's step moved down to the loop's exit test.
//!
//! A byte-compare loop in an N64 game (IDO 7.1 `-O2 -mips2`, 22 instructions) read two buffers through m2c's copies
//! `p = arg0; q = arg1;` stepped with `p++; q++;` beside `i++`. However those copies were ordered, fenced or typed,
//! IDO either coalesced `q` into `$a1` or coloured it before the byte temporaries, so the loop's registers stayed
//! wrong (30, then 15). The target's copies `move $v1,$a0; move $a3,$a1` are IDO's own strength-reduced induction
//! pointers: the source indexed the parameters, `if (arg0[i] != arg1[i]) { if (arg0[i] < arg1[i]) return -1;
//! return 1; } if (++i >= n) break;`, and it matched (0). Two things mattered together: the index form, and the
//! counter's step placed after the reads (at the exit test); the byte temporaries had to go too (with `c = arg0[i]`
//! the loads kept their own registers, 140). The variants offer the index form alone and with the temporaries
//! inlined.
//!
//! The rewrite is faithful only when each cursor steps exactly once per pass, as the counter does, and every read
//! of a cursor comes before its step and before the exit test: checked below.

use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "param_cursor_counter_index",
    families: &["param_cursor_counter_index"],
    needs: &["source", "name"],
    order: 166,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "param_cursor_counter_index";

const TYPE_WORDS: &[&str] = &[
    "u8", "s8", "u16", "s16", "u32", "s32", "u64", "s64", "f32", "f64", "char", "short", "int", "long", "unsigned",
    "signed", "const", "volatile", "register", "void", "float", "double",
];

fn is_ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// Every whole-word occurrence of `word` in `t[from..to]`.
fn occurrences(t: &[char], word: &str, from: usize, to: usize) -> Vec<usize> {
    let w: Vec<char> = word.chars().collect();
    let mut out = vec![];
    let mut i = from;
    while i + w.len() <= to {
        if t[i..i + w.len()] == w[..]
            && (i == 0 || !is_ident(t[i - 1]))
            && (i + w.len() >= t.len() || !is_ident(t[i + w.len()]))
        {
            out.push(i);
            i += w.len();
        } else {
            i += 1;
        }
    }
    out
}

fn skip_ws(t: &[char], mut i: usize) -> usize {
    while i < t.len() && t[i].is_whitespace() {
        i += 1;
    }
    i
}

fn skip_ws_back(t: &[char], mut i: usize) -> usize {
    while i > 0 && t[i - 1].is_whitespace() {
        i -= 1;
    }
    i
}

fn starts(t: &[char], at: usize, s: &str) -> bool {
    let s: Vec<char> = s.chars().collect();
    at + s.len() <= t.len() && t[at..at + s.len()] == s[..]
}

/// Start of the statement holding `at`: just after the previous `;`, `{` or `}`, whitespace skipped.
fn statement_start(t: &[char], at: usize, floor: usize) -> usize {
    let mut p = at;
    while p > floor && !matches!(t[p - 1], ';' | '{' | '}') {
        p -= 1;
    }
    skip_ws(t, p)
}

fn depth_at(t: &[char], from: usize, at: usize) -> i64 {
    let mut d = 0;
    for &c in &t[from..at] {
        match c {
            '{' => d += 1,
            '}' => d -= 1,
            _ => {}
        }
    }
    d
}

/// A step statement of `name` at `at` (`name++;`, `++name;`, `name += 1;`): its `(start, end)` with the `;`.
fn step_statement(t: &[char], name: &str, at: usize) -> Option<(usize, usize)> {
    let n = name.chars().count();
    let after = skip_ws(t, at + n);
    let end = if starts(t, after, "++") {
        skip_ws(t, after + 2)
    } else if starts(t, after, "+=") {
        let one = skip_ws(t, after + 2);
        if !starts(t, one, "1") || (one + 1 < t.len() && is_ident(t[one + 1])) {
            return None;
        }
        skip_ws(t, one + 1)
    } else {
        // `++name;`
        let before = skip_ws_back(t, at);
        if before >= 2 && t[before - 2] == '+' && t[before - 1] == '+' {
            let start = before - 2;
            if after < t.len() && t[after] == ';' && statement_start(t, start, 0) == start {
                return Some((start, after + 1));
            }
        }
        return None;
    };
    if end < t.len() && t[end] == ';' && statement_start(t, at, 0) == at {
        Some((at, end + 1))
    } else {
        None
    }
}

/// `name = <value>;` as a whole statement at `at`: the value's span and the statement's end.
fn assignment(t: &[char], name: &str, at: usize) -> Option<(usize, usize, usize)> {
    if statement_start(t, at, 0) != at {
        return None;
    }
    let eq = skip_ws(t, at + name.chars().count());
    if !(eq < t.len() && t[eq] == '=' && (eq + 1 >= t.len() || t[eq + 1] != '=')) {
        return None;
    }
    let mut end = eq + 1;
    while end < t.len() && t[end] != ';' {
        if matches!(t[end], '{' | '}') {
            return None;
        }
        end += 1;
    }
    if end >= t.len() {
        return None;
    }
    Some((skip_ws(t, eq + 1), end, end + 1))
}

/// Is the occurrence at `at` part of a declaration statement (`u8 *p, *q;`) with no initialiser for it?
fn in_declaration(t: &[char], at: usize) -> Option<(usize, usize)> {
    let start = statement_start(t, at, 0);
    let mut end = at;
    while end < t.len() && t[end] != ';' {
        end += 1;
    }
    if end >= t.len() {
        return None;
    }
    let mut w = start;
    while w < t.len() && is_ident(t[w]) {
        w += 1;
    }
    let first: String = t[start..w].iter().collect();
    if !TYPE_WORDS.contains(&first.as_str()) || t[start..end].contains(&'=') || t[start..end].contains(&'(') {
        return None;
    }
    Some((start, end + 1))
}

/// The declaration statement `t[start..end]` without the declarators named in `drop`; empty when none is left.
fn without_declarators(t: &[char], start: usize, end: usize, drop: &[String]) -> String {
    let text: String = t[start..end - 1].iter().collect();
    let pieces: Vec<&str> = text.split(',').collect();
    let first = pieces[0].trim_end();
    // The base type is the first piece up to its declarator (stars and name).
    let name_start = first.rfind(|c: char| !is_ident(c)).map(|i| i + 1).unwrap_or(0);
    let mut base_end = name_start;
    let fb: Vec<char> = first.chars().collect();
    while base_end > 0 && (fb[base_end - 1] == '*' || fb[base_end - 1].is_whitespace()) {
        base_end -= 1;
    }
    let base: String = fb[..base_end].iter().collect();
    let mut decls: Vec<String> = vec![fb[base_end..].iter().collect::<String>().trim().to_string()];
    for p in &pieces[1..] {
        decls.push(p.trim().to_string());
    }
    let kept: Vec<String> = decls
        .into_iter()
        .filter(|d| {
            let name: String = d.chars().filter(|c| is_ident(*c)).collect();
            !drop.contains(&name)
        })
        .collect();
    if kept.is_empty() {
        String::new()
    } else {
        format!("{} {};", base.trim_end(), kept.join(", "))
    }
}

fn params(t: &[char], start: usize, open: usize) -> Vec<String> {
    let head: String = t[start..open].iter().collect();
    let (Some(a), Some(b)) = (head.find('('), head.rfind(')')) else { return vec![] };
    head[a + 1..b]
        .split(',')
        .filter_map(|p| {
            let p = p.trim();
            let i = p.rfind(|c: char| !is_ident(c)).map(|i| i + 1).unwrap_or(0);
            let n = &p[i..];
            (!n.is_empty() && n != "void").then(|| n.to_string())
        })
        .collect()
}

struct Cursor {
    name: String,
    param: String,
    init: (usize, usize),
    step: (usize, usize),
    reads: Vec<usize>,
    decls: Vec<(usize, usize)>,
    has_store: bool,
}

/// The cursors of `body`: locals set once from a parameter, read only as `*p` and stepped once at `depth`.
fn cursors(t: &[char], open: usize, close: usize, pars: &[String]) -> Vec<Cursor> {
    let mut names: Vec<String> = vec![];
    let mut i = open;
    while i < close {
        if is_ident(t[i]) && (i == 0 || !is_ident(t[i - 1])) {
            let mut e = i;
            while e < close && is_ident(t[e]) {
                e += 1;
            }
            let w: String = t[i..e].iter().collect();
            if !names.contains(&w) && !pars.contains(&w) && !w.chars().next().unwrap().is_ascii_digit() {
                names.push(w);
            }
            i = e;
        } else {
            i += 1;
        }
    }
    let mut out = vec![];
    'name: for name in names {
        let n = name.chars().count();
        let (mut init, mut step, mut reads, mut decls, mut has_store) = (None, None, vec![], vec![], false);
        for at in occurrences(t, &name, open, close) {
            if let Some((vs, ve, end)) = assignment(t, &name, at) {
                let v: String = t[vs..ve].iter().collect();
                let v = v.trim().to_string();
                if init.is_some() || !pars.contains(&v) {
                    continue 'name;
                }
                init = Some(((at, end), v));
            } else if let Some(s) = step_statement(t, &name, at) {
                if step.is_some() {
                    continue 'name;
                }
                step = Some(s);
            } else if let Some(d) = in_declaration(t, at) {
                decls.push(d);
            } else {
                let before = skip_ws_back(t, at);
                let after = skip_ws(t, at + n);
                let star = before > 0 && t[before - 1] == '*';
                let prev = if star { skip_ws_back(t, before - 1) } else { 0 };
                let deref = star && (prev == 0 || !(is_ident(t[prev - 1]) || matches!(t[prev - 1], ')' | ']')));
                let store = after < t.len() && t[after] == '=' && (after + 1 >= t.len() || t[after + 1] != '=');
                let changed = starts(t, after, "++") || starts(t, after, "--") || starts(t, after, "[");
                if !deref || changed {
                    continue 'name;
                }
                if store {
                    has_store = true;
                }
                reads.push(before - 1);
            }
        }
        let (Some((init, param)), Some(step)) = (init, step) else { continue };
        if reads.is_empty() || reads.iter().any(|&r| r < init.1 || r > step.0) {
            continue;
        }
        out.push(Cursor { name, param, init, step, reads, decls, has_store });
    }
    out
}

fn apply(t: &[char], edits: &mut Vec<(usize, usize, String)>) -> Option<Vec<char>> {
    edits.sort_by_key(|e| (e.0, e.1));
    for w in edits.windows(2) {
        if w[1].0 < w[0].1 {
            return None;
        }
    }
    let mut out: Vec<char> = t.to_vec();
    for (s, e, r) in edits.iter().rev() {
        out.splice(*s..*e, r.chars());
    }
    Some(out)
}

/// Remove a statement `[s, e)` with the whitespace before it.
fn drop_statement(t: &[char], s: usize, e: usize) -> (usize, usize, String) {
    (skip_ws_back(t, s), e, String::new())
}

/// Flip `s8 *param` <-> `u8 *param` in the function header `t[start..open]`.
fn flip_param_byte_sign(t: &[char], start: usize, open: usize, param: &str) -> Option<(usize, usize, String)> {
    let lp = (start..open).find(|&i| t[i] == '(')?;
    let rp = (lp..open).rfind(|&i| t[i] == ')')?;
    for at in occurrences(t, param, lp + 1, rp) {
        let mut p = skip_ws_back(t, at);
        if p == 0 || t[p - 1] != '*' {
            continue;
        }
        p = skip_ws_back(t, p - 1);
        let type_end = p;
        while p > lp + 1 && is_ident(t[p - 1]) {
            p -= 1;
        }
        let ty: String = t[p..type_end].iter().collect();
        let flipped = match ty.as_str() {
            "s8" => "u8",
            "u8" => "s8",
            _ => continue,
        };
        return Some((p, type_end, flipped.to_string()));
    }
    None
}

fn rewrite(t: &[char], name: &[char], inline: bool, flip_sign: bool) -> Option<Vec<char>> {
    let (start, end) = super::csource::find(t, name)?;
    let open = (start..end).find(|&i| t[i] == '{')?;
    let close = end;
    let pars = params(t, start, open);
    let curs = cursors(t, open, close, &pars);
    if curs.is_empty() {
        return None;
    }
    // The counter: set to 0 once, stepped once at the cursors' depth, read next by the exit test.
    let depth = depth_at(t, open, curs[0].step.0);
    if curs.iter().any(|c| depth_at(t, open, c.step.0) != depth) {
        return None;
    }
    let mut chosen = None;
    let mut seen: Vec<String> = vec![];
    for at in open..close {
        if !(is_ident(t[at]) && (at == 0 || !is_ident(t[at - 1]))) {
            continue;
        }
        let mut e = at;
        while e < close && is_ident(t[e]) {
            e += 1;
        }
        let w: String = t[at..e].iter().collect();
        if seen.contains(&w) || curs.iter().any(|c| c.name == w) {
            continue;
        }
        seen.push(w.clone());
        let occ = occurrences(t, &w, open, close);
        let steps: Vec<(usize, usize)> = occ.iter().filter_map(|&o| step_statement(t, &w, o)).collect();
        let zero = occ.iter().any(|&o| {
            assignment(t, &w, o).map_or(false, |(vs, ve, _)| t[vs..ve].iter().collect::<String>().trim() == "0")
        });
        if steps.len() != 1 || !zero || depth_at(t, open, steps[0].0) != depth {
            continue;
        }
        let step = steps[0];
        let Some(&test) = occ.iter().find(|&&o| o >= step.1) else { continue };
        if occ.iter().filter(|&&o| o >= step.1).count() != 1 {
            continue;
        }
        let ts = statement_start(t, test, open);
        let lead: String = t[ts..test].iter().collect();
        let lead = lead.trim_start();
        if !(lead.starts_with("if") || lead.starts_with("while") || lead.starts_with("} while")) {
            continue;
        }
        chosen = Some((w, step, test, ts));
        break;
    }
    let (counter, step, test, ts) = chosen?;
    // Every cursor read and step comes before the exit test.
    if curs.iter().any(|c| c.step.1 > test || c.reads.iter().any(|&r| r > test)) {
        return None;
    }
    let mut edits: Vec<(usize, usize, String)> = vec![];
    if flip_sign {
        let mut flipped = false;
        for c in &curs {
            if c.has_store {
                if let Some(ed) = flip_param_byte_sign(t, start, open, &c.param) {
                    edits.push(ed);
                    flipped = true;
                }
            }
        }
        if !flipped {
            return None;
        }
    }
    let step_text: String = t[step.0..step.1].iter().collect();
    edits.push(drop_statement(t, step.0, step.1));
    let mut insert_at = ts;
    let lead: String = t[ts..test].iter().collect();
    if lead.starts_with("while") {
        let b = skip_ws_back(t, ts);
        if b > 0 && t[b - 1] == '}' {
            insert_at = b - 1;
        }
    }
    edits.push((insert_at, insert_at, format!("{step_text} ")));
    let mut dropped: Vec<String> = vec![];
    let mut decls: Vec<(usize, usize)> = vec![];
    for c in &curs {
        edits.push(drop_statement(t, c.init.0, c.init.1));
        edits.push(drop_statement(t, c.step.0, c.step.1));
        for &r in &c.reads {
            edits.push((r, r + 1 + skip_ws(t, r + 1) - (r + 1) + c.name.chars().count(), format!("{}[{counter}]", c.param)));
        }
        dropped.push(c.name.clone());
        decls.extend(c.decls.iter().copied());
    }
    if inline {
        // Temporaries `v = *p;` read only before the exit test with no call or store between.
        let mut any = false;
        let mut tseen: Vec<String> = vec![];
        for c in &curs {
            for &r in &c.reads {
                let s = statement_start(t, r, open);
                let mut e = s;
                while e < close && is_ident(t[e]) {
                    e += 1;
                }
                let v: String = t[s..e].iter().collect();
                if v.is_empty() || tseen.contains(&v) {
                    continue;
                }
                let Some((vs, ve, stmt_end)) = assignment(t, &v, s) else { continue };
                if skip_ws(t, vs) != r || skip_ws_back(t, ve) != r + 1 + (skip_ws(t, r + 1) - (r + 1)) + c.name.chars().count() {
                    continue;
                }
                let occ = occurrences(t, &v, open, close);
                let mut uses = vec![];
                let mut ok = true;
                for o in occ {
                    if o == s {
                        continue;
                    }
                    if in_declaration(t, o).is_some() {
                        decls.push(in_declaration(t, o).unwrap());
                        continue;
                    }
                    let after = skip_ws(t, o + v.chars().count());
                    let assigned = after < t.len() && t[after] == '=' && (after + 1 >= t.len() || t[after + 1] != '=');
                    if o < stmt_end || o > test || assigned || starts(t, after, "++") || starts(t, after, "--") {
                        ok = false;
                        break;
                    }
                    uses.push(o);
                }
                let last = uses.iter().copied().max().unwrap_or(stmt_end);
                let between: String = t[stmt_end..last].iter().collect();
                let call_or_store = between.contains('(') && {
                    let b: Vec<char> = between.chars().collect();
                    (0..b.len()).any(|k| {
                        b[k] == '(' && {
                            let mut q = k;
                            while q > 0 && b[q - 1] == ' ' {
                                q -= 1;
                            }
                            let mut w = q;
                            while w > 0 && is_ident(b[w - 1]) {
                                w -= 1;
                            }
                            let word: String = b[w..q].iter().collect();
                            !word.is_empty() && !["if", "while", "return", "switch", "for"].contains(&word.as_str())
                        }
                    })
                } || {
                    // A store through memory (`*x =`, `a[k] =`, `s.f =`) may change what the temporary read.
                    let b: Vec<char> = between.chars().collect();
                    (0..b.len()).any(|k| {
                        b[k] == '=' && k > 0 && !matches!(b[k - 1], '=' | '!' | '<' | '>') && b.get(k + 1) != Some(&'=') && {
                            let mut s = k;
                            while s > 0 && !matches!(b[s - 1], ';' | '{' | '}') {
                                s -= 1;
                            }
                            b[s..k].iter().any(|c| matches!(c, '*' | '[' | '.' | '>'))
                        }
                    })
                };
                if !ok || uses.is_empty() || call_or_store {
                    continue;
                }
                tseen.push(v.clone());
                let gone = drop_statement(t, s, stmt_end);
                edits.retain(|e| !(e.0 >= gone.0 && e.1 <= gone.1));
                edits.push(gone);
                for o in uses {
                    edits.push((o, o + v.chars().count(), format!("{}[{counter}]", c.param)));
                }
                dropped.push(v);
                any = true;
            }
        }
        if !any {
            return None;
        }
    }
    decls.sort();
    decls.dedup();
    for (s, e) in decls {
        let kept = without_declarators(t, s, e, &dropped);
        if kept.is_empty() {
            edits.push(drop_statement(t, s, e));
        } else {
            edits.push((s, e, kept));
        }
    }
    apply(t, &mut edits)
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let mut out = vec![];
    for (inline, flip_sign) in [(true, false), (false, false), (false, true), (true, true)] {
        if let Some(v) = rewrite(source, name, inline, flip_sign) {
            if v != source && !out.iter().any(|(_, o): &(Vec<char>, Vec<char>)| *o == v) {
                out.push((cs(FAMILY), v));
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "param_cursor_counter_index.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const COMPARE: &str = "s32 f(u8 *arg0, u8 *arg1, u32 arg2)\n{\n    u32 i; u8 *p; u8 *q; u8 c, d;\n    if (arg2 != 0) {\n        i = 0; p = arg0; q = arg1;\n        for (;;) { c = *p; d = *q; i++; p++; if (d != c) { if (c < d) return -1; return 1; } q++; if (i >= arg2) break; }\n    }\n    return 0;\n}\n";

    fn texts(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    fn squash(s: &str) -> String {
        s.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn indexes_parameters_and_inlines_the_byte_temporaries() {
        let v = texts(COMPARE);
        assert_eq!(v.len(), 2, "{v:?}");
        let inlined = squash(&v[0]);
        assert!(inlined.contains("if (arg1[i] != arg0[i]) { if (arg0[i] < arg1[i]) return -1; return 1; } i++; if (i >= arg2) break;"), "{inlined}");
        assert!(inlined.contains("u32 i; if"), "{inlined}");
        assert!(!inlined.contains("p++") && !inlined.contains("p = arg0"), "{inlined}");
        let plain = squash(&v[1]);
        assert!(plain.contains("c = arg0[i]; d = arg1[i]; if (d != c)"), "{plain}");
        assert!(plain.contains("u32 i; u8 c, d;"), "{plain}");
    }

    #[test]
    fn keeps_a_cursor_read_after_its_step() {
        let src = COMPARE.replace("if (d != c) { if (c < d)", "if (d != c) { if (*p < d)");
        let v = texts(&src);
        assert!(!v.is_empty() && v.iter().all(|t| t.contains("*p <") && t.contains("p = arg0;")), "{v:?}");
    }

    #[test]
    fn keeps_a_cursor_not_set_from_a_parameter() {
        let src = COMPARE.replace("p = arg0;", "p = arg0 + 1;");
        let v = texts(&src);
        assert!(v.iter().all(|t| t.contains("p = arg0 + 1;")), "{v:?}");
    }

    #[test]
    fn moves_the_step_before_a_do_while_test() {
        let src = "s32 f(u8 *a, u8 *b, u32 n)\n{\n    u32 i; u8 *p; u8 *q;\n    i = 0; p = a; q = b;\n    do { i++; if (*p != *q) return 1; p++; q++; } while (i < n);\n    return 0;\n}\n";
        let v = texts(src);
        assert_eq!(v.len(), 1, "{v:?}");
        assert!(squash(&v[0]).contains("do { if (a[i] != b[i]) return 1; i++; } while (i < n);"), "{}", v[0]);
    }

    #[test]
    fn indexes_store_cursor_and_flips_byte_param_sign() {
        let src = "void f(s8 *arg0, u8 arg1, u32 arg2)\n{\n    u32 i;\n    s8 *p;\n    u8 temp;\n\n    temp = arg1;\n    i = 0;\n    p = arg0;\n    if (arg2 != 0) {\n        do {\n            i++;\n            *p = temp;\n            p++;\n        } while (i < arg2);\n    }\n}\n";
        let v = texts(src);
        assert_eq!(v.len(), 2, "{v:?}");
        let plain = squash(&v[0]);
        assert!(plain.contains("void f(s8 *arg0, u8 arg1, u32 arg2)"), "{plain}");
        assert!(plain.contains("do { arg0[i] = temp; i++; } while (i < arg2);"), "{plain}");
        assert!(!plain.contains("p++") && !plain.contains("p = arg0"), "{plain}");
        let flipped = squash(&v[1]);
        assert!(flipped.contains("void f(u8 *arg0, u8 arg1, u32 arg2)"), "{flipped}");
        assert!(flipped.contains("do { arg0[i] = temp; i++; } while (i < arg2);"), "{flipped}");
    }
}
