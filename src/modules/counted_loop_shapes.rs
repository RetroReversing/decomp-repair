//! counted_loop_shapes.py: counted loops written the way the original compiler's input was (`for` loops over one shared
//! counter, indexed instead of pointer-walked, strides from the counter, ...). `variants(source, name)` answers
//! `None` (keep the Python) where Python would raise (a split that finds no separator).
//! The Python's `lru_cache` on the loop scan and the typed kernel for the top-level `+` are not reproduced: the plain loop
//! gives the same answers (`top_plus_index` is the same scan).
use super::integer_repair_support::{edit, view, View, IDENT};
use super::pattern_repairs::{close, close_paren, finditer, slice};
use super::wave3_m_util::strip;
use super::{cs, escape, rx};
use crate::pyre::{Regex, DOTALL};
use crate::scan::py_isspace;

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;
type R<T> = Result<T, ()>;
type Edits = Vec<(usize, usize, Text)>;

const FOR: &str = "counted_for_loop";
const FOR_ALL: &str = "counted_for_loop_all";
const FOR_FRAME: &str = "counted_for_loop_frame";
const INDEX: &str = "loop_pointer_to_index";
const STRIDE: &str = "loop_stride_from_counter";
const SHARE: &str = "loop_counter_share";
const ACCUMULATE: &str = "scaled_address_accumulate";
const ADDRESS_SUM: &str = "integer_address_sum";
const SHIFT: &str = "product_shift_in_arm";
const CASTS: &str = "limit_sum_operand_casts";
const CHAIN: &str = "counted_loop_chain";
const NUM: &str = r"(?:0[xX][0-9a-fA-F]+|\d+)";

fn pt(p: &str) -> String {
    p.replace("@I@", IDENT)
}
fn rg(p: &str) -> Regex {
    rx(&[&cs(&pt(p))], 0)
}
fn fm(p: &str, t: &[char]) -> Option<Caps> {
    rx(&[&cs("(?:"), &cs(&pt(p)), &cs(r")\Z")], 0).match_at(t, 0)
}
fn fm_s(p: &str, t: &[char]) -> Option<Caps> {
    rx(&[&cs("(?:"), &cs(&pt(p)), &cs(r")\Z")], DOTALL).match_at(t, 0)
}
fn has(t: &[char], p: &str) -> bool {
    rg(p).search(t, 0).is_some()
}
fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}
fn gr<'a>(t: &'a [char], c: &Caps, k: usize) -> &'a [char] {
    &t[c[2 * k].unwrap()..c[2 * k + 1].unwrap()]
}
fn re_sub(p: &str, repl: &str, t: &[char]) -> Text {
    super::wave3_m_util::sub(&rg(p), &cs(repl), t, 0)
}
fn collapse_ws(t: &[char]) -> Text {
    re_sub(r"\s+", "", t)
}
fn sl(t: &[char], a: usize, b: usize) -> &[char] {
    slice(t, a, b)
}
fn ends_star(t: &[char]) -> bool {
    t.last() == Some(&'*')
}
fn is_digit_text(t: &[char]) -> bool {
    !t.is_empty() && t.iter().all(|c| c.is_ascii_digit())
}
/// `pattern.match(clean, pos, endpos)`.
fn match_in(r: &Regex, clean: &[char], pos: usize, endpos: usize) -> Option<Caps> {
    r.match_at(&clean[..endpos.min(clean.len())], pos)
}
fn search_in(r: &Regex, clean: &[char], pos: usize, endpos: usize) -> Option<Caps> {
    r.search(&clean[..endpos.min(clean.len())], pos)
}

fn core(text: &[char]) -> Text {
    let t = collapse_ws(text);
    let t = super::wave3_m_util::sub(
        &rg(r"\(\s*(?:(?:unsigned|signed)\s+(?:char|short|int|long)|[us](?:8|16|32|64)|int|long|char|short|unsigned)\s*\)"),
        &[],
        &t,
        0,
    );
    t.into_iter().filter(|&c| c != '(' && c != ')').collect()
}

fn decl_type(clean: &[char], name: &[char]) -> Option<Text> {
    let r = rg(&format!(r"(?m)^[ \t]*((?:[A-Za-z_]\w*[ \t]+)*[A-Za-z_]\w*[ \t]*\**)[ \t]*(?<![\w])\**{}[ \t]*;", esc(name)));
    let hit = r.search(clean, 0)?;
    let t = re_sub(r"\s+", " ", gr(clean, &hit, 1));
    Some(strip(&t).to_vec())
}

fn assigned(clean: &[char], name: &[char], start: usize, end: usize) -> bool {
    let n = esc(name);
    has(
        sl(clean, start, end),
        &format!(r"(?<![\w.>]){n}\s*(?:[-+*/|&^]|<<|>>)?=(?!=)|(?<![\w.>])(?:\+\+|--)\s*{n}\b|(?<![\w.>]){n}\s*(?:\+\+|--)"),
    )
}

/// `_step(text)`: the counter a trailing step statement steps, and where the statement starts.
fn step(text: &[char]) -> Option<(Text, usize)> {
    for p in [r"(@I@)\s*\+\+\s*;\s*$", r"\+\+\s*(@I@)\s*;\s*$", r"(@I@)\s*\+=\s*1\s*;\s*$"] {
        if let Some(hit) = rg(&format!(r"(?<![\w.>]){p}")).search(text, 0) {
            return Some((gr(text, &hit, 1).to_vec(), hit[0].unwrap()));
        }
    }
    let hit = rg(r"(?<![\w.>])(@I@)\s*=\s*\1\s*\+\s*1\s*;\s*$").search(text, 0)?;
    Some((gr(text, &hit, 1).to_vec(), hit[0].unwrap()))
}

#[derive(Clone)]
struct Loop {
    guarded: bool,
    start: usize,
    end: usize,
    guard: Text,
    pre: Text,
    pre_span: Option<(usize, usize)>,
    body_start: usize,
    body_end: usize,
    test: Text,
    test_span: (usize, usize),
    counter: Text,
    bound: Text,
}

fn bound_of(test: &[char]) -> Option<(Text, Text)> {
    let r = rx(&[&cs(&pt(r"\s*\(*\s*(?:\(\s*\w+\s*\)\s*)?\(*\s*(@I@)\s*\)*\s*<\s*(.+?)\s*$"))], DOTALL);
    let hit = r.match_at(test, 0)?;
    Some((gr(test, &hit, 1).to_vec(), gr(test, &hit, 2).to_vec()))
}

fn loops(part: &View) -> Vec<Loop> {
    let clean = &part.clean;
    let (opening, end) = (part.opening, part.end);
    let (if_re, for_re, open, do_block, guard_head, while_re, end_re, for_init) = (
        rg(r"\bif\s*\("),
        rg(r"\bfor\s*\("),
        rg(r"\s*\{"),
        rg(r"\bdo\s*\{"),
        rg(r"\s*((?:@I@\s*=\s*[^;{}]+;\s*)*)do\s*\{"),
        rg(r"\s*while\s*\("),
        rg(r"\s*;\s*\}"),
        rg(r"\s*(@I@)\s*=\s*0\s*"),
    );
    let mut found: Vec<Loop> = vec![];
    for guard in finditer(&if_re, clean, opening, end) {
        let at = guard[0].unwrap();
        let Some(cond_end) = close_paren(clean, guard[1].unwrap() - 1) else { continue };
        let Some(brace) = open.match_at(clean, cond_end) else { continue };
        let block_open = brace[1].unwrap() - 1;
        let Some(block_end) = close(clean, block_open, '{', '}') else { continue };
        if search_in(&do_block, clean, block_open + 1, block_end).is_none() {
            continue;
        }
        let Some(head) = match_in(&guard_head, clean, block_open + 1, block_end) else { continue };
        let brace_at = head[1].unwrap() - 1;
        let Some(body_close) = close(clean, brace_at, '{', '}') else { continue };
        let Some(tail) = while_re.match_at(clean, body_close) else { continue };
        let test_open = tail[1].unwrap() - 1;
        let Some(test_end) = close_paren(clean, test_open) else { continue };
        let Some(after) = end_re.match_at(clean, test_end) else { continue };
        if after[1].unwrap() != block_end {
            continue;
        }
        let test = clean[test_open + 1..test_end - 1].to_vec();
        let Some((counter, bound)) = bound_of(&test) else { continue };
        let (h1s, h1e) = (head[2].unwrap(), head[3].unwrap());
        let pre = if h1e > h1s { strip(&clean[block_open + 1..h1s + (h1e - h1s)]).to_vec() } else { vec![] };
        found.push(Loop {
            guarded: true,
            start: at,
            end: block_end,
            guard: clean[guard[1].unwrap()..cond_end - 1].to_vec(),
            pre,
            pre_span: Some((h1s, h1e)),
            body_start: brace_at + 1,
            body_end: body_close - 1,
            test,
            test_span: (test_open + 1, test_end - 1),
            counter,
            bound,
        });
    }
    for lp in finditer(&for_re, clean, opening, end) {
        let at = lp[0].unwrap();
        let Some(head_end) = close_paren(clean, lp[1].unwrap() - 1) else { continue };
        let header: Vec<&[char]> = clean[lp[1].unwrap()..head_end - 1].split(|&c| c == ';').collect();
        let brace = open.match_at(clean, head_end);
        if header.len() != 3 || brace.is_none() {
            continue;
        }
        let brace_at = brace.unwrap()[1].unwrap() - 1;
        let body_close = close(clean, brace_at, '{', '}');
        let bound = bound_of(header[1]);
        let init = fm(r"\s*(@I@)\s*=\s*0\s*", header[0]);
        let _ = &for_init;
        let (Some(body_close), Some((counter, bnd)), Some(init)) = (body_close, bound, init) else { continue };
        if gr(header[0], &init, 1) != &counter[..] {
            continue;
        }
        found.push(Loop {
            guarded: false,
            start: at,
            end: body_close,
            guard: vec![],
            pre: vec![],
            pre_span: None,
            body_start: brace_at + 1,
            body_end: body_close - 1,
            test: strip(header[1]).to_vec(),
            test_span: (0, 0),
            counter,
            bound: bnd,
        });
    }
    found.sort_by_key(|l| l.start);
    found
}

/// `_statements(clean, start, end)`.
fn statements(clean: &[char], start: usize, end: usize) -> Vec<(usize, usize)> {
    let mut spans = vec![];
    let mut pos = start;
    let tail_re = rg(r"\s*(?:else\b|while\b)");
    while pos < end {
        while pos < end && py_isspace(clean[pos]) {
            pos += 1;
        }
        if pos >= end {
            break;
        }
        let mut depth = 0i64;
        let at = pos;
        while pos < end {
            let c = clean[pos];
            if "({[".contains(c) {
                depth += 1;
            } else if ")}]".contains(c) {
                depth -= 1;
                if c == '}' && depth == 0 {
                    pos += 1;
                    if tail_re.match_at(&clean[pos.min(end)..end], 0).is_none() {
                        break;
                    }
                    continue;
                }
            } else if c == ';' && depth == 0 {
                pos += 1;
                break;
            }
            pos += 1;
        }
        spans.push((at, pos));
    }
    spans
}

fn counter_init(part: &View, lp: &Loop) -> Option<(usize, usize, bool)> {
    let clean = &part.clean;
    let r = rg(&format!(r"(?<![\w.>]){}\s*=\s*0\s*;", esc(&lp.counter)));
    let region = sl(clean, part.opening, lp.start);
    let inits = r.find_all(region);
    let hit = inits.last()?;
    let (first, last) = (part.opening + hit[0].unwrap(), part.opening + hit[1].unwrap());
    if assigned(clean, &lp.counter, last, lp.start) {
        return None;
    }
    Some((first, last, strip(sl(clean, last, lp.start)).is_empty()))
}

fn unsigned_counter(part: &View, lp: &Loop) -> bool {
    match decl_type(&part.clean, &lp.counter) {
        Some(k) => !k.is_empty() && rg(r"^(?:unsigned\b.*|u(?:8|16|32|64)|size_t)$").match_at(&k, 0).is_some(),
        None => false,
    }
}

fn strip_parens(g: Text) -> Text {
    let r = rg(r"^\((.*)\)$");
    match r.match_at(&g, 0) {
        Some(m) => gr(&g, &m, 1).to_vec(),
        None => g,
    }
}

fn guard_matches(part: &View, lp: &Loop) -> bool {
    let guard = strip_parens(collapse_ws(&lp.guard));
    let tail = rg(r"(?:!=0|>0)$");
    let operand: Text = if tail.search(&guard, 0).is_some() {
        super::wave3_m_util::sub(&tail, &[], &guard, 0)
    } else {
        match fm(r"0<(.+)", &guard).map(|m| gr(&guard, &m, 1).to_vec()).or_else(|| fm(r"0!=(.+)", &guard).map(|m| gr(&guard, &m, 1).to_vec())) {
            Some(x) => x,
            None => guard.clone(),
        }
    };
    let bound = core(&lp.bound);
    if core(&operand) == bound {
        return true;
    }
    if fm("@I@", &operand).is_some() {
        let r = rg(&format!(r"(?<![\w.>]){}\s*=\s*([^;]+);", esc(&operand)));
        for hit in r.find_all(sl(&part.clean, part.opening, lp.start)) {
            let region = sl(&part.clean, part.opening, lp.start);
            if core(gr(region, &hit, 1)) == bound {
                return true;
            }
        }
    }
    false
}

fn positive_guard(lp: &Loop) -> bool {
    let guard = strip_parens(collapse_ws(&lp.guard));
    let starts = |p: &str| guard.iter().copied().take(p.len()).eq(p.chars()) && guard.len() >= p.len();
    rg(r"(?<![->])>0$").search(&guard, 0).is_some() || (starts("0<") && !(starts("0<<") || starts("0<=")))
}

fn for_edits(part: &View, lp: &Loop) -> Option<Edits> {
    if !lp.guarded || !guard_matches(part, lp) || !(unsigned_counter(part, lp) || positive_guard(lp)) {
        return None;
    }
    let clean = &part.clean;
    let inside = sl(clean, lp.body_start, lp.body_end);
    let (counter, at) = step(inside)?;
    if counter != lp.counter || has(inside, r"\b(?:continue|goto)\b") || !has(&lp.test, &format!(r"(?<![\w.>]){}\b", esc(&counter))) {
        return None;
    }
    let init = counter_init(part, lp)?;
    let source = &part.source;
    let mut body = sl(source, lp.body_start, lp.body_start + at).to_vec();
    while body.last().map_or(false, |&c| py_isspace(c)) {
        body.pop();
    }
    let (ps, pe) = lp.pre_span.unwrap();
    let mut pre = strip(sl(source, ps, pe)).to_vec();
    if !pre.is_empty() {
        pre.push('\n');
    }
    let test = strip(sl(source, lp.test_span.0, lp.test_span.1)).to_vec();
    let c = txt(&counter);
    let text = format!("{}for ({c} = 0; {}; {c} += 1) {{\n{}\n}}", txt(&pre), txt(&test), txt(&body));
    let mut edits: Edits = vec![(lp.start, lp.end, cs(&text))];
    if init.2 {
        edits.push((init.0, init.1, vec![]));
    }
    Some(edits)
}

fn txt(t: &[char]) -> String {
    t.iter().collect()
}

fn single(part: &View) -> Vec<(Loop, Option<Edits>)> {
    loops(part).into_iter().filter(|l| l.guarded).map(|l| { let e = for_edits(part, &l); (l, e) }).collect()
}

fn for_variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let done: Vec<Edits> = single(&part).into_iter().filter_map(|(_, e)| e.filter(|e| !e.is_empty())).collect();
    let mut out: Vec<(String, Text)> = done.iter().take(4).map(|e| (FOR.to_string(), edit(source, e))).collect();
    if done.len() > 1 {
        let all: Edits = done.iter().flatten().cloned().collect();
        out.push((FOR_ALL.to_string(), edit(source, &all)));
    }
    out
}

fn unused_arrays(part: &View) -> Vec<(usize, usize)> {
    let region = sl(&part.clean, part.opening, part.end);
    let mut found = vec![];
    for decl in rg(r"(?m)^[ \t]*(?:[A-Za-z_]\w*[ \t]+)+(@I@)\[\d+\][ \t]*;[ \t]*\n").find_all(region) {
        let name = gr(region, &decl, 1);
        if rg(&format!(r"(?<![\w.>]){}\b", esc(name))).find_all(region).len() == 1 {
            found.push((part.opening + decl[0].unwrap(), part.opening + decl[1].unwrap()));
        }
    }
    found
}

fn frame_variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let done: Vec<Edits> = single(&part).into_iter().filter_map(|(_, e)| e.filter(|e| !e.is_empty())).collect();
    if done.is_empty() {
        return vec![];
    }
    let arrays = unused_arrays(&part);
    if arrays.is_empty() {
        return vec![];
    }
    let mut edits: Edits = done.iter().flatten().cloned().collect();
    edits.push((arrays[0].0, arrays[0].1, vec![]));
    vec![(FOR_FRAME.to_string(), edit(source, &edits))]
}

fn types_equal(clean: &[char], first: &[char], second: &[char]) -> bool {
    match (decl_type(clean, first), decl_type(clean, second)) {
        (Some(a), Some(b)) => !a.is_empty() && a == b && ends_star(&a),
        _ => false,
    }
}

fn uses(text: &[char], name: &[char]) -> Vec<usize> {
    rg(&format!(r"(?<![\w.>]){}\b", esc(name))).find_all(text).iter().map(|m| m[0].unwrap()).collect()
}

fn step_pat(name: &[char], allow_pre: bool) -> String {
    let n = esc(name);
    if allow_pre {
        format!(r"\s*(?:{n}\s*\+=\s*1\s*;|{n}\s*\+\+\s*;|\+\+\s*{n}\s*;)")
    } else {
        format!(r"\s*(?:{n}\s*\+=\s*1\s*;|{n}\s*\+\+\s*;)")
    }
}

fn decl_line(clean: &[char], part: &View, name: &[char], stars: bool) -> Option<(usize, usize)> {
    let region = sl(clean, part.opening, part.end);
    let n = esc(name);
    let stars = if stars { r"[ \t]*\**" } else { "" };
    let r = rg(&format!(r"(?m)^[ \t]*(?:[A-Za-z_]\w*[ \t]+)*[A-Za-z_]\w*{stars}[ \t]*{n}[ \t]*;[ \t]*\n"));
    let hit = r.search(region, 0)?;
    Some((part.opening + hit[0].unwrap(), part.opening + hit[1].unwrap()))
}

fn index_variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let mut out = vec![];
    for lp in loops(&part) {
        if !lp.guarded || lp.pre.is_empty() {
            continue;
        }
        let inside = sl(clean, lp.body_start, lp.body_end);
        let (ps, pe) = lp.pre_span.unwrap();
        let pre_region = sl(clean, ps, pe);
        for init in rg(r"(@I@)\s*=\s*(@I@)\s*;").find_all(pre_region) {
            let (pointer, base) = (gr(pre_region, &init, 1).to_vec(), gr(pre_region, &init, 2).to_vec());
            if !types_equal(clean, &pointer, &base) || assigned(clean, &base, lp.body_start, lp.body_end) {
                continue;
            }
            let spans = statements(clean, lp.body_start, lp.body_end);
            let steps: Vec<(usize, usize)> = spans.iter().copied().filter(|s| fm(&step_pat(&pointer, true), &clean[s.0..s.1]).is_some()).collect();
            let counts: Vec<(usize, usize)> = spans.iter().copied().filter(|s| fm(&step_pat(&lp.counter, true), &clean[s.0..s.1]).is_some()).collect();
            if steps.len() != 1 || counts.len() != 1 || Some(&steps[0]) != spans.last() || uses(inside, &lp.counter).len() != 1 {
                continue;
            }
            let deref = rg(&format!(r"\*\s*{}\b", esc(&pointer)));
            let derefs = deref.find_all(inside);
            if derefs.is_empty() || uses(inside, &pointer).len() != derefs.len() + 1 {
                continue;
            }
            let mut edits: Edits = vec![(ps + init[0].unwrap(), ps + init[1].unwrap(), vec![])];
            for u in &derefs {
                edits.push((lp.body_start + u[0].unwrap(), lp.body_start + u[1].unwrap(), cs(&format!("{}[{}]", txt(&base), txt(&lp.counter)))));
            }
            edits.push((counts[0].0, counts[0].1, vec![]));
            edits.push((steps[0].0, steps[0].1, cs(&format!("{} += 1;", txt(&lp.counter)))));
            if let Some(d) = decl_line(clean, &part, &pointer, true) {
                if uses(sl(clean, part.opening, part.end), &pointer).len() == uses(inside, &pointer).len() + 2 {
                    edits.push((d.0, d.1, vec![]));
                }
            }
            out.push((INDEX.to_string(), edit(source, &edits)));
        }
    }
    out.truncate(3);
    out
}

fn stride_variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let mut out = vec![];
    for lp in loops(&part) {
        let inside = sl(clean, lp.body_start, lp.body_end);
        let pre: &[char] = match lp.pre_span {
            Some((a, b)) => sl(clean, a, b),
            None => &[],
        };
        for init in rg(r"(@I@)\s*=\s*0\s*;").find_all(pre) {
            let stride = gr(pre, &init, 1).to_vec();
            let spans = statements(clean, lp.body_start, lp.body_end);
            let step_re = format!(r"\s*{}\s*\+=\s*({NUM})\s*;", esc(&stride));
            let steps: Vec<((usize, usize), Text)> = spans
                .iter()
                .filter_map(|&s| fm(&step_re, &clean[s.0..s.1]).map(|m| (s, gr(&clean[s.0..s.1], &m, 1).to_vec())))
                .collect();
            let counts: Vec<(usize, usize)> = spans.iter().copied().filter(|s| fm(&step_pat(&lp.counter, false), &clean[s.0..s.1]).is_some()).collect();
            if steps.len() != 1 || counts.len() != 1 {
                continue;
            }
            let tail = steps[0].0 .0.min(counts[0].0);
            let reads: Vec<Caps> = rg(&format!(r"(?<![\w.>]){}\b", esc(&stride))).find_all(inside).into_iter().filter(|m| lp.body_start + m[0].unwrap() < tail).collect();
            if reads.is_empty() || reads.len() + 1 != uses(inside, &stride).len() {
                continue;
            }
            let constant = &steps[0].1;
            let (ps, _) = lp.pre_span.unwrap();
            let mut edits: Edits = vec![(ps + init[0].unwrap(), ps + init[1].unwrap(), vec![]), (steps[0].0 .0, steps[0].0 .1, vec![])];
            for read in &reads {
                let (rs, re_) = (read[0].unwrap(), read[1].unwrap());
                let before = inside[..rs].iter().rposition(|&c| !py_isspace(c)).map(|i| inside[i]);
                let after = inside[re_..].iter().find(|&&c| !py_isspace(c)).copied();
                let wrap = before.map_or(false, |b| "*/%.>".contains(b)) || after.map_or(false, |a| "*/%.[".contains(a));
                let text = format!("{} * {}", txt(&lp.counter), txt(constant));
                edits.push((lp.body_start + rs, lp.body_start + re_, cs(&if wrap { format!("({text})") } else { text })));
            }
            if let Some(d) = decl_line(clean, &part, &stride, true) {
                if uses(sl(clean, part.opening, part.end), &stride).len() == uses(inside, &stride).len() + 2 {
                    edits.push((d.0, d.1, vec![]));
                }
            }
            out.push((STRIDE.to_string(), edit(source, &edits)));
        }
    }
    out.truncate(3);
    out
}

fn share_variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let all = loops(&part);
    if all.len() < 2 {
        return vec![];
    }
    let first = &all[0];
    let function = sl(clean, part.opening, part.end);
    let mut edits: Edits = vec![];
    let mut merged: Vec<Text> = vec![];
    let mut lates: Vec<Text> = vec![];
    for l in &all[1..] {
        if !lates.contains(&l.counter) {
            lates.push(l.counter.clone());
        }
    }
    // the loops already on the shared name: a loop nested in one of them, or around one, needs a counter of its own
    let mut shared: Vec<(usize, usize)> = all.iter().filter(|l| l.counter == first.counter).map(|l| (l.start, l.end)).collect();
    let nests = |a: (usize, usize), b: (usize, usize)| a != b && (a.0 <= b.0 && b.1 <= a.1 || b.0 <= a.0 && a.1 <= b.1);
    for late in lates {
        let group: Vec<&Loop> = all[1..].iter().filter(|l| l.counter == late).collect();
        if group.iter().any(|l| shared.iter().any(|&other| nests((l.start, l.end), other))) {
            continue;
        }
        let (lt, ft) = (decl_type(clean, &late), decl_type(clean, &first.counter));
        if late == first.counter || merged.contains(&late) || lt.as_ref().map_or(true, |t| t.is_empty()) || lt != ft {
            continue;
        }
        let mentions: Vec<usize> = uses(function, &late).into_iter().map(|m| part.opening + m).collect();
        let mut covered = 0usize;
        let mut spans: Vec<(&Loop, Option<(usize, usize, bool)>)> = vec![];
        for l in group {
            let init = if l.guarded { counter_init(&part, l) } else { None };
            covered += uses(sl(clean, l.start, l.end), &late).len() + init.is_some() as usize;
            spans.push((l, init));
        }
        if covered as isize != mentions.len() as isize - 1 || mentions.iter().skip(1).any(|&m| m < first.end) {
            continue;
        }
        merged.push(late.clone());
        shared.extend(spans.iter().map(|(l, _)| (l.start, l.end)));
        for (l, init) in spans {
            let region = sl(clean, l.start, l.end);
            for m in uses_spans(region, &late) {
                edits.push((l.start + m.0, l.start + m.1, first.counter.clone()));
            }
            if let Some(i) = init {
                edits.push((i.0, i.0 + late.len(), first.counter.clone()));
            }
        }
        if let Some(d) = decl_line(clean, &part, &late, false) {
            edits.push((d.0, d.1, vec![]));
        }
    }
    if edits.is_empty() {
        vec![]
    } else {
        vec![(SHARE.to_string(), edit(source, &edits))]
    }
}

fn uses_spans(text: &[char], name: &[char]) -> Vec<(usize, usize)> {
    rg(&format!(r"(?<![\w.>]){}\b", esc(name))).find_all(text).iter().map(|m| (m[0].unwrap(), m[1].unwrap())).collect()
}

fn accumulate_variants(source: &[char], name: &[char]) -> R<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    let clean = &part.clean;
    let mut out = vec![];
    for lp in loops(&part) {
        let spans = statements(clean, lp.body_start, lp.body_end);
        for w in spans.windows(2) {
            let (first, second) = (w[0], w[1]);
            let ftxt = &clean[first.0..first.1];
            let Some(one) = fm(&format!(r"\s*(@I@)\s*=\s*(@I@)\s*\*\s*({NUM})\s*;"), ftxt) else { continue };
            let stxt = &clean[second.0..second.1];
            let Some(two) = fm_s(&format!(r"\s*(@I@)\s*=\s*{}\s*\+\s*(.+);", esc(gr(ftxt, &one, 1))), stxt) else { continue };
            if gr(ftxt, &one, 2) != &lp.counter[..] {
                continue;
            }
            let (scaled, target) = (gr(ftxt, &one, 1).to_vec(), gr(stxt, &two, 1).to_vec());
            if uses(sl(clean, lp.body_start, lp.body_end), &scaled).len() != 2 || scaled == target {
                continue;
            }
            let st = decl_type(clean, &scaled).filter(|t| !t.is_empty()).unwrap_or_else(|| cs("*"));
            let tt = decl_type(clean, &target).filter(|t| !t.is_empty()).unwrap_or_default();
            if ends_star(&st) || !ends_star(&tt) {
                continue;
            }
            let after = rg(&format!(r"(?<![\w.>]){}\b\s*(=?)", esc(&target))).search(sl(clean, lp.end, part.end), 0);
            if let Some(a) = after {
                let region = sl(clean, lp.end, part.end);
                if gr(region, &a, 1) != &cs("=")[..] {
                    continue;
                }
            }
            let stext = &source[second.0..second.1];
            let Some(plus) = stext.iter().position(|&c| c == '+') else { return Err(()) };
            let mut rest = strip(&stext[plus + 1..]).to_vec();
            while rest.last() == Some(&';') {
                rest.pop();
            }
            let rest = strip(&rest).to_vec();
            let mut edits: Edits = vec![(second.0, second.1, cs(&format!("{} += (s32) ({});", txt(&scaled), txt(&rest))))];
            for u in uses_spans(sl(clean, second.1, lp.body_end), &target) {
                edits.push((second.1 + u.0, second.1 + u.1, scaled.clone()));
            }
            out.push((ACCUMULATE.to_string(), edit(source, &edits)));
        }
    }
    out.truncate(3);
    Ok(out)
}

/// `_pointer_sum(text)`: `A + B` at the top level (the operands stripped), or `None`.
fn pointer_sum(text: &[char]) -> Option<(Text, Text)> {
    let mut depth = 0i64;
    for (index, &c) in text.iter().enumerate() {
        depth += (c == '(') as i64;
        depth -= (c == ')') as i64;
        let prev = if index == 0 { *text.last().unwrap() } else { text[index - 1] };
        if depth == 0 && c == '+' && prev != '+' && text.get(index + 1) != Some(&'+') {
            return Some((strip(&text[..index]).to_vec(), strip(&text[index + 1..]).to_vec()));
        }
    }
    None
}

fn address_sum_variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let mut out = vec![];
    for lp in loops(&part) {
        for stmt in statements(clean, lp.body_start, lp.body_end) {
            let t = &clean[stmt.0..stmt.1];
            let Some(hit) = fm_s(r"\s*(@I@)\s*=\s*(.+);", t) else { continue };
            let target = gr(t, &hit, 1);
            if !decl_type(clean, target).map_or(false, |d| ends_star(&d)) {
                continue;
            }
            let Some(sides) = pointer_sum(gr(t, &hit, 2)) else { continue };
            let pat = format!(r"\(*{}\s*\*\s*(?:0[xX][0-9a-fA-F]+|\d+)\)*", esc(&lp.counter));
            let sides_v = [&sides.0, &sides.1];
            let product: Vec<&&Text> = sides_v.iter().filter(|s| fm(&pat, s).is_some()).collect();
            let starts = |s: &[char], p: &str| s.iter().copied().take(p.len()).eq(p.chars()) && s.len() >= p.len();
            let loaded: Vec<&&Text> = sides_v.iter().filter(|s| starts(s, "(*") || starts(s, "*")).collect();
            if product.len() != 1 || loaded.len() != 1 {
                continue;
            }
            let dt = decl_type(clean, target).unwrap();
            let star = dt.iter().rposition(|&c| c == '*').unwrap();
            let kind = format!("{} *", txt(strip(&dt[..star])));
            let (p, l) = (txt(product[0]), txt(loaded[0]));
            let sum_text = if *sides_v[0] == **product[0] { format!("{p} + (s32) {l}") } else { format!("(s32) {l} + {p}") };
            out.push((ADDRESS_SUM.to_string(), edit(source, &[(stmt.0, stmt.1, cs(&format!("{} = ({kind}) ({sum_text});", txt(target))))])));
        }
    }
    out.truncate(3);
    out
}

fn flexible(text: &[char]) -> String {
    let tokens = rg(r"\w+|[^\w\s]").find_all(text);
    tokens.iter().map(|m| esc(&text[m[0].unwrap()..m[1].unwrap()])).collect::<Vec<_>>().join(r"\s*")
}

fn shift_variants(source: &[char], name: &[char]) -> R<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    let clean = &part.clean;
    let mut out = vec![];
    let mut blocks: Vec<Vec<(usize, usize)>> = vec![];
    for lp in loops(&part) {
        blocks.push(statements(clean, lp.body_start, lp.body_end));
    }
    blocks.push(statements(clean, part.opening + 1, part.end - 1));
    for stmts in blocks {
        for w in stmts.windows(2) {
            let (first, second) = (w[0], w[1]);
            let ftxt = &clean[first.0..first.1];
            let Some(one) = fm_s(r"\s*(@I@)\s*=\s*(.+?)\s*>>\s*(\d+)\s*;", ftxt) else { continue };
            if rg(r"\s*if\s*\(").match_at(&clean[second.0..second.1], 0).is_none() {
                continue;
            }
            let (variable, product, amount) = (gr(ftxt, &one, 1).to_vec(), gr(ftxt, &one, 2).to_vec(), gr(ftxt, &one, 3).to_vec());
            let Some(kind) = decl_type(clean, &variable).filter(|k| !k.is_empty()) else { continue };
            if rg(r"^(?:unsigned\b.*|u(?:8|16|32|64)|size_t)$").match_at(&kind, 0).is_none() {
                continue;
            }
            let whole = cs(&format!("{} >> {}", txt(&product), txt(&amount)));
            let fl = flexible(&whole);
            let pattern = rg(&format!(r"\(\s*{fl}\s*\)|{fl}"));
            let arm = &clean[second.0..second.1];
            let Some(brace) = arm.iter().position(|&c| c == '{') else { continue };
            if pattern.find_all(arm).is_empty() || has(arm, &esc(&variable)) && contains_text(arm, &variable) {
                continue;
            }
            let stext = &source[first.0..first.1];
            let Some(eq) = stext.iter().position(|&c| c == '=') else { return Err(()) };
            let after_eq = &stext[eq + 1..];
            let Some(sh) = (0..after_eq.len().saturating_sub(1)).rev().find(|&i| after_eq[i] == '>' && after_eq[i + 1] == '>') else { return Err(()) };
            let lhs = strip(&after_eq[..sh]);
            let mut edits: Edits = vec![(first.0, first.1, cs(&format!("{} = {};", txt(&variable), txt(lhs))))];
            edits.push((second.0 + brace + 1, second.0 + brace + 1, cs(&format!("\n{} >>= {};", txt(&variable), txt(&amount)))));
            let region = &arm[brace + 1..];
            for u in pattern.find_all(region) {
                edits.push((second.0 + brace + 1 + u[0].unwrap(), second.0 + brace + 1 + u[1].unwrap(), variable.clone()));
            }
            out.push((SHIFT.to_string(), edit(source, &edits)));
        }
    }
    out.truncate(3);
    Ok(out)
}

fn contains_text(t: &[char], needle: &[char]) -> bool {
    needle.is_empty() || t.windows(needle.len()).any(|w| w == needle)
}

fn casts_variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let region = sl(&part.clean, part.opening, part.end);
    let r = rg(r"(?<=<)\s*\(\s*\(\s*u32\s*\)\s*\(\s*\(?\s*(@I@)\s*\)?\s*\+\s*(@I@)\s*\)\s*\)");
    let mut edits: Edits = vec![];
    for hit in r.find_all(region) {
        edits.push((
            part.opening + hit[0].unwrap(),
            part.opening + hit[1].unwrap(),
            cs(&format!(" ((u32) {} + (u32) {})", txt(gr(region, &hit, 1)), txt(gr(region, &hit, 2)))),
        ));
    }
    if edits.is_empty() {
        vec![]
    } else {
        edits.truncate(1);
        vec![(CASTS.to_string(), edit(source, &edits))]
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Step {
    Index,
    Stride,
    Share,
    For,
    Frame,
    Accumulate,
    AddressSum,
    Shift,
    Casts,
}
const STEPS: [Step; 9] = [Step::Index, Step::Stride, Step::Share, Step::For, Step::Frame, Step::Accumulate, Step::AddressSum, Step::Shift, Step::Casts];

fn run_step(step: Step, source: &[char], name: &[char]) -> R<Vec<(String, Text)>> {
    Ok(match step {
        Step::Index => index_variants(source, name),
        Step::Stride => stride_variants(source, name),
        Step::Share => share_variants(source, name),
        Step::For => for_variants(source, name),
        Step::Frame => frame_variants(source, name),
        Step::Accumulate => accumulate_variants(source, name)?,
        Step::AddressSum => address_sum_variants(source, name),
        Step::Shift => shift_variants(source, name)?,
        Step::Casts => casts_variants(source, name),
    })
}

fn chain_variants(source: &[char], name: &[char]) -> R<Vec<(String, Text)>> {
    let mut text = source.to_vec();
    for step in STEPS {
        for _ in 0..6 {
            let found: Vec<Text> = if step == Step::For {
                let frame: Vec<Text> = frame_variants(&text, name).into_iter().map(|x| x.1).collect();
                if !frame.is_empty() {
                    frame
                } else {
                    let all: Vec<Text> = for_variants(&text, name).into_iter().filter(|x| x.0 == FOR_ALL).map(|x| x.1).collect();
                    if !all.is_empty() {
                        all
                    } else {
                        for_variants(&text, name).into_iter().map(|x| x.1).collect()
                    }
                }
            } else if step == Step::Frame {
                break;
            } else {
                run_step(step, &text, name)?.into_iter().map(|x| x.1).collect()
            };
            if found.is_empty() || found[0] == text {
                break;
            }
            text = found[0].clone();
        }
    }
    Ok(if text != source { vec![(CHAIN.to_string(), text)] } else { vec![] })
}

/// `variants(source, name)`: `[(family, new_source)]`; `None` keeps the Python.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    run(source, name).ok()
}

fn run(source: &[char], name: &[char]) -> R<Vec<(String, Text)>> {
    let mut out = vec![];
    for step in STEPS {
        out.extend(run_step(step, source, name)?);
    }
    out.extend(chain_variants(source, name)?);
    Ok(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "counted_loop_shapes.variants" => {
            let Some(r) = variants(&text(a[0]), &text(a[1])) else { return Some("ni".into()) };
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod nesting_tests {
    /// Two later loops, one inside the other, both on locals of the first loop's type: only one of the pair may take
    /// the first counter's name, or the inner loop would reset the outer one's.
    #[test]
    fn nested_loops_never_share_one_counter() {
        let src = "void f(void) {\n    s32 i;\n    s32 j;\n    s32 k;\n    for (i = 0; i < 4; i++) {\n        A[i] = 0;\n    }\n    for (j = 0; j < 4; j++) {\n        for (k = 0; k < 8; k++) {\n            B[j][k] = 0;\n        }\n    }\n}\n";
        let shared = super::share_variants(&super::cs(src), &super::cs("f"));
        assert_eq!(shared.len(), 1, "{shared:?}");
        let child: String = shared[0].1.iter().collect();
        assert!(child.contains("B[i][k] = 0;") && child.contains("for (k = 0; k < 8; k++)"), "{child}");
    }
}
