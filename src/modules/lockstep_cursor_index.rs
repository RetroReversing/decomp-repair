//! lockstep_cursor_index.py: cursors that step with a counter through tables, written as the counter's index (`*bb`, `k++` -> `T[k]`).
//! The Python's optional typed `_block_end`/`_block_start` kernels answer the same as the pure-Python loops ported here.
//! Complete for every `str` argument; `dispatch` answers `ni` for `None`.
use super::integer_repair_support::{edit, view, IDENT};
use super::invariant_shift_local::{assigned, loops};
use super::pattern_repairs::{finditer, group, lstrip, re, re_m, rstrip, slice, slice_from, span};
use super::csource::strip;
use super::cs;

type Text = Vec<char>;
type Edit = (usize, usize, Text);
const FAMILY: &str = "cursor_counter_index";

fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// `_depths(text)`.
pub fn depths(text: &[char]) -> Vec<i64> {
    let (mut depth, mut out) = (0i64, vec![]);
    for &c in text {
        if matches!(c, '{' | '(' | '[') {
            depth += 1;
        }
        out.push(depth);
        if matches!(c, '}' | ')' | ']') {
            depth -= 1;
        }
    }
    out
}

/// `_statement_start(clean, at, floor)`.
fn statement_start(clean: &[char], at: usize, floor: usize) -> usize {
    let mut pos = at;
    while pos > floor && !matches!(clean[pos - 1], ';' | '{' | '}') {
        pos -= 1;
    }
    pos
}

/// `_steps(clean, begin, end, name)`: `(start, end, amount)`.
pub fn steps(clean: &[char], begin: usize, end: usize, name: &[char]) -> Vec<(usize, usize, Text)> {
    let region = slice(clean, begin, end);
    let d = depths(region);
    let n = st(name);
    let mut found = vec![];
    for hit in re(&format!(r"(?<![\w+])(?:{n}\s*\+\+|\+\+\s*{n})\s*;")).find_all(region) {
        if d[hit[0].unwrap()] == 0 {
            found.push((begin + hit[0].unwrap(), begin + hit[1].unwrap(), cs("1")));
        }
    }
    for hit in re(&format!(r"(?<![\w+])\b{n}\s*\+=\s*(?P<e>[^;{{}}]+?)\s*;")).find_all(region) {
        if d[hit[0].unwrap()] == 0 {
            let amount: Text = group(region, &hit, 1).iter().copied().filter(|&c| !crate::scan::py_isspace(c)).collect();
            found.push((begin + hit[0].unwrap(), begin + hit[1].unwrap(), amount));
        }
    }
    found
}

/// `len(_writes(text, name))`.
pub fn writes(text: &[char], name: &[char]) -> usize {
    let n = st(name);
    re(&format!(
        r"(?<![\w+*])(?:{n}\s*(?:\+\+|--|(?:[-+*/%&|^]|<<|>>)?=(?!=))|(?:\+\+|--)\s*{n}\b)|(?&)\s*{n}\b"
    ))
    .find_all(text)
    .len()
}

struct Init {
    start: usize,
    end: usize,
    base: Text,
    counter: Option<Text>,
}

/// `_zero_start(clean, block, start, body, pointer)`.
fn zero_start(clean: &[char], block: usize, start: usize, body: (usize, usize), pointer: &[char]) -> Option<(Init, Text)> {
    let region = slice(clean, block, start);
    let p = st(pointer);
    let hits = re(&format!(r"(?:\b[\w ]+\*\s*)?\b{p}\s*=\s*(?P<base>{IDENT})\s*;")).find_all(region);
    let hit = hits.last()?;
    let init = Init { start: hit[0].unwrap(), end: hit[1].unwrap(), base: group(region, hit, 1).to_vec(), counter: None };
    let psteps = steps(clean, body.0, body.1, pointer);
    for zero in re(&format!(r"(?<![\w.>])({IDENT})\s*=\s*0\s*;")).find_all(region) {
        let counter = group(region, &zero, 1).to_vec();
        if counter == pointer {
            continue;
        }
        let ksteps = steps(clean, body.0, body.1, &counter);
        if ksteps.len() != 1 || ksteps[0].2 != psteps[0].2 {
            continue;
        }
        if assigned(slice(clean, block + zero[1].unwrap(), start), &counter) {
            continue;
        }
        return Some((init, counter));
    }
    None
}

fn unique(edits: &[Edit]) -> Vec<Edit> {
    let mut kept: Vec<Edit> = vec![];
    for e in edits {
        if !kept.iter().any(|k| k.0 == e.0 && k.1 == e.1) {
            kept.push(e.clone());
        }
    }
    kept
}

fn block_end(clean: &[char], block: usize, ceiling: usize) -> usize {
    let mut depth = 0;
    for pos in block..ceiling {
        if clean[pos] == '{' {
            depth += 1;
        } else if clean[pos] == '}' {
            if depth == 0 {
                return pos + 1;
            }
            depth -= 1;
        }
    }
    ceiling
}

fn block_start(clean: &[char], at: usize, floor: usize) -> Option<usize> {
    let mut depth = 0;
    let mut pos = at as isize - 1;
    while pos >= floor as isize {
        let c = clean[pos as usize];
        if c == '}' {
            depth += 1;
        } else if c == '{' {
            if depth == 0 {
                return Some(pos as usize + 1);
            }
            depth -= 1;
        }
        pos -= 1;
    }
    None
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let region = slice(clean, part.opening, part.end);
    let mut pointers: Vec<Text> = re(&format!(r"\*\s*({IDENT})\s*(?=[;=,])")).find_all(region).iter().map(|m| group(region, m, 1).to_vec()).collect();
    pointers.sort();
    pointers.dedup();
    let mut out: Vec<(String, Text)> = vec![];
    for (start, opening, closing, stop) in loops(clean, part.opening + 1, part.end) {
        let body = (opening + 1, closing);
        let mut candidates: Vec<Vec<Edit>> = vec![];
        'pointer: for pointer in &pointers {
            let p = st(pointer);
            let psteps = steps(clean, body.0, body.1, pointer);
            if psteps.len() != 1 || writes(slice(clean, start, stop), pointer) != 1 {
                continue;
            }
            let Some(block) = block_start(clean, start, part.opening) else { continue };
            let before_loop = slice(clean, block, start);
            let init_re = re(&format!(
                r"(?:\b[\w ]+\*\s*)?\b{p}\s*=\s*(?:(?P<base>{IDENT})\s*\+\s*(?P<k1>{IDENT})|(?&)\s*(?P<base2>{IDENT})\s*\[\s*(?P<k2>{IDENT})\s*\])\s*;"
            ));
            let last = init_re.find_all(before_loop).into_iter().last();
            let (init, counter) = match last {
                Some(h) => {
                    let (b, k) = if h[2].is_some() { (1, 2) } else { (3, 4) };
                    (Init { start: h[0].unwrap(), end: h[1].unwrap(), base: group(before_loop, &h, b).to_vec(), counter: None }, group(before_loop, &h, k).to_vec())
                }
                None => match zero_start(clean, block, start, body, pointer) {
                    Some(r) => r,
                    None => continue,
                },
            };
            let _ = &init.counter;
            let ksteps = steps(clean, body.0, body.1, &counter);
            let after_init = slice(clean, block + init.end, start);
            if ksteps.len() != 1
                || ksteps[0].2 != psteps[0].2
                || assigned(after_init, &counter)
                || re(&format!(r"\b{p}\b")).search(after_init, 0).is_some()
            {
                continue;
            }
            if writes(slice(clean, start, stop), &counter) != 1 {
                continue;
            }
            let after = psteps[0].1.max(ksteps[0].1);
            let before = psteps[0].0.min(ksteps[0].0);
            let mut uses: Vec<(usize, usize)> = vec![];
            let reach = block_end(clean, block, part.end);
            let mut later = false;
            let word = re(&format!(r"\b{p}\b"));
            let assign_re = re(&format!(r"\b{p}\s*=(?!=)"));
            let decl_line = re(&format!(r"[ \t]*(?:\w+\s+)+\*\s*{p}\s*;"));
            for hit in word.find_all(region) {
                let at = part.opening + hit[0].unwrap();
                if at < block {
                    continue;
                }
                if at >= reach {
                    if !later && assign_re.match_at(slice_from(clean, at), 0).is_none() {
                        continue 'pointer;
                    }
                    later = true;
                    continue;
                }
                if (block + init.start <= at && at < block + init.end) || (psteps[0].0 <= at && at < psteps[0].1) {
                    continue;
                }
                let line = clean[..at].iter().rposition(|&c| c == '\n').map_or(0, |q| q + 1);
                if decl_line.match_at(slice_from(clean, line), 0).is_some() && at < start {
                    continue;
                }
                if !(start <= at && at < stop) || word.match_at(slice_from(clean, at), 0).is_none() {
                    continue 'pointer;
                }
                let lead = rstrip(slice(clean, 0, at));
                if lead.last() != Some(&'*') {
                    continue 'pointer;
                }
                let mut starred = rstrip(&lead[..lead.len() - 1]).to_vec();
                let inner = starred.clone();
                starred.push('*');
                if re(r"[\w)\]]\s*\*$").search(&starred, 0).is_some() && re(r"[\w)\]]$").search(&inner, 0).is_some() {
                    continue 'pointer;
                }
                let tail = lstrip(slice_from(clean, at + pointer.len()));
                if tail.starts_with(&cs("++")) || tail.starts_with(&cs("--")) || tail.starts_with(&cs("[")) {
                    continue 'pointer;
                }
                if before < at && at < after {
                    continue 'pointer;
                }
                uses.push((lead.len() - 1, at + pointer.len()));
            }
            if uses.is_empty() {
                continue;
            }
            let mut edits: Vec<Edit> = vec![];
            let mut replacement = init.base.clone();
            replacement.push('[');
            replacement.extend_from_slice(&counter);
            replacement.push(']');
            for &(first, last) in &uses {
                edits.push((first, last, replacement.clone()));
            }
            let initial = statement_start(clean, block + init.start, block);
            let lead_empty = strip(slice(clean, initial, block + init.start)).is_empty();
            edits.push((if lead_empty { initial } else { block + init.start }, block + init.end, vec![]));
            edits.push((statement_start(clean, psteps[0].0, opening), psteps[0].1, vec![]));
            let decl = re_m(&format!(r"^[ \t]*(?:\w+\s+)+\*\s*{p}\s*;[ \t]*\n")).search(region, 0);
            let mentions = word.find_all(region).len();
            if let Some(d) = decl {
                let (ds, de) = (d[0].unwrap(), d[1].unwrap());
                let rest = slice(clean, part.opening + de, part.end);
                let decl_text = slice(clean, part.opening + ds, part.opening + de);
                let without = replace_all(rest, decl_text);
                if mentions == 3 + uses.len() || word.search(&without, 0).is_none() {
                    edits.push((part.opening + ds, part.opening + de, vec![]));
                }
            }
            candidates.push(edits);
        }
        if candidates.is_empty() {
            continue;
        }
        let everything: Vec<Edit> = candidates.iter().flatten().cloned().collect();
        out.push((FAMILY.to_string(), edit(source, &unique(&everything))));
        if candidates.len() > 1 {
            for edits in &candidates {
                out.push((FAMILY.to_string(), edit(source, &unique(edits))));
            }
        }
    }
    for child in offset_variants(source, name) {
        let item = (FAMILY.to_string(), child);
        if !out.contains(&item) {
            out.push(item);
        }
    }
    out
}

/// A cursor stepped beside a partner at any depth of the loop (the two steps in one block): `a = B` beside a counter
/// `n` from 0 reads `a[c]` as `B[c + n]`; `q = p + C` beside `p` reads `*q` as `p[C]` and `q` as `&p[C]`.
fn offset_cursor(clean: &[char], source: &[char], part_opening: usize, part_end: usize, start: usize, body: (usize, usize), stop: usize, cursor: &[char]) -> Option<Vec<Edit>> {
    let c = st(cursor);
    let before = slice(clean, part_opening, start);
    let inits = re(&format!(r"(?<![\w.>*]){c}\s*=\s*({IDENT})(?:\s*\+\s*(0[xX][0-9A-Fa-f]+|\d+))?\s*;")).find_all(before);
    let init = inits.last()?;
    let base = group(before, init, 1).to_vec();
    let offset_text = group(before, init, 2).to_vec();
    let offset: i64 = if offset_text.is_empty() { 0 } else { int_of(&offset_text)? };
    let step_re = |n: &str| re(&format!(r"(?<![\w.>]){n}\s*\+=\s*(0[xX][0-9A-Fa-f]+|\d+)\s*;"));
    let region = slice(clean, body.0, body.1);
    let mine = step_re(&c).find_all(region);
    if mine.len() != 1 || writes(slice(clean, start, stop), cursor) != 1 {
        return None;
    }
    let amount = int_of(group(region, &mine[0], 1))?;
    let (at_step, end_step) = (body.0 + mine[0][0].unwrap(), body.0 + mine[0][1].unwrap());
    // The partner: the base itself for `p + C`, else a counter set to 0 before the loop.
    let partners: Vec<Text> = if offset != 0 {
        vec![base.clone()]
    } else {
        re(&format!(r"(?<![\w.>])({IDENT})\s*=\s*0\s*;")).find_all(before).iter().map(|m| group(before, m, 1).to_vec()).collect()
    };
    let mut chosen = None;
    for partner in partners {
        let n = st(&partner);
        let theirs = step_re(&n).find_all(region);
        if partner == cursor || theirs.len() != 1 || writes(slice(clean, start, stop), &partner) != 1 || int_of(group(region, &theirs[0], 1))? != amount {
            continue;
        }
        let (a, b) = (body.0 + theirs[0][0].unwrap(), body.0 + theirs[0][1].unwrap());
        let between = if a < at_step { slice(clean, b, at_step) } else { slice(clean, end_step, a) };
        if between.iter().any(|&ch| ch == '{' || ch == '}') {
            continue;
        }
        chosen = Some((partner, between.to_vec()));
        break;
    }
    let (partner, between) = chosen?;
    let word = re(&format!(r"(?<![\w.>]){c}\b"));
    if word.search(&between, 0).is_some() {
        return None;
    }
    let p = st(&partner);
    let (init_start, init_end) = (part_opening + init[0].unwrap(), part_opening + init[1].unwrap());
    let decl = re_m(&format!(r"^[ \t]*(?:\w+\s+)+\*\s*{c}\s*;[ \t]*\n")).search(slice(clean, part_opening, part_end), 0);
    let line_of = |at: usize| clean[..at].iter().rposition(|&ch| ch == '\n').map_or(0, |q| q + 1);
    let whole_line = |from: usize, to: usize| -> Edit {
        let line = line_of(from);
        let after = clean[to..].iter().position(|&ch| ch == '\n').map_or(clean.len(), |q| to + q + 1);
        if strip(slice(clean, line, from)).is_empty() && strip(slice(clean, to, after)).is_empty() { (line, after, vec![]) } else { (from, to, vec![]) }
    };
    let mut edits = vec![whole_line(init_start, init_end), whole_line(at_step, end_step)];
    let (ds, de) = decl.map_or((0, 0), |d| (part_opening + d[0].unwrap(), part_opening + d[1].unwrap()));
    if de > ds {
        edits.push((ds, de, vec![]));
    }
    let subscript = |k: i64| -> String {
        if offset != 0 {
            format!("{p}[{}]", offset + k)
        } else if k == 0 {
            format!("{}[{p}]", st(&base))
        } else {
            format!("{}[{k} + {p}]", st(&base))
        }
    };
    let mut uses = 0;
    for hit in word.find_all(slice(clean, part_opening, part_end)) {
        let at = part_opening + hit[0].unwrap();
        let after_name = at + cursor.len();
        if (ds <= at && at < de) || (init_start <= at && at < init_end) || (at_step <= at && at < end_step) {
            continue;
        }
        if !(start <= at && at < stop) {
            return None;
        }
        let tail = slice_from(source, after_name);
        let lead = rstrip(slice(clean, 0, at));
        if let Some(m) = re(r"\s*\[\s*(0[xX][0-9A-Fa-f]+|\d+)\s*\]").match_at(tail, 0) {
            let k = int_of(group(tail, &m, 1))?;
            edits.push((at, after_name + m[1].unwrap(), cs(&subscript(k))));
        } else if re(r"\s*(?:\[|\+\+|--|=(?!=)|->)").match_at(tail, 0).is_some() {
            return None;
        } else if lead.last() == Some(&'*') && !re(r"[\w)\]]$").search(rstrip(&lead[..lead.len() - 1]), 0).is_some() {
            edits.push((lead.len() - 1, after_name, cs(&subscript(0))));
        } else {
            let value = if offset != 0 { format!("&{}", subscript(0)) } else { format!("({} + {p})", st(&base)) };
            edits.push((at, after_name, cs(&value)));
        }
        uses += 1;
    }
    (uses > 0).then_some(edits)
}

fn int_of(t: &[char]) -> Option<i64> {
    let t = st(t);
    t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")).map_or_else(|| t.parse().ok(), |h| i64::from_str_radix(h, 16).ok())
}

/// Every cursor folded in one child, then one per cursor.
fn offset_variants(source: &[char], name: &[char]) -> Vec<Text> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let region = slice(clean, part.opening, part.end);
    let mut pointers: Vec<Text> = re(&format!(r"\*\s*({IDENT})\s*(?=;)")).find_all(region).iter().map(|m| group(region, m, 1).to_vec()).collect();
    pointers.sort();
    pointers.dedup();
    let mut out = vec![];
    for (start, opening, closing, stop) in loops(clean, part.opening + 1, part.end) {
        let found: Vec<Vec<Edit>> = pointers
            .iter()
            .filter_map(|p| offset_cursor(clean, source, part.opening, part.end, start, (opening + 1, closing), stop, p))
            .collect();
        if found.len() > 1 {
            out.push(edit(source, &unique(&found.concat())));
        }
        for edits in &found {
            out.push(edit(source, &unique(edits)));
        }
    }
    out
}

/// `text.replace(needle, '')`.
fn replace_all(text: &[char], needle: &[char]) -> Text {
    if needle.is_empty() {
        return text.to_vec();
    }
    let (mut out, mut i) = (vec![], 0);
    while i < text.len() {
        if text[i..].starts_with(needle) {
            i += needle.len();
        } else {
            out.push(text[i]);
            i += 1;
        }
    }
    out
}

#[allow(dead_code)]
fn _unused() {
    let _ = (finditer, span);
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    use super::wave13a_args::{is_ffi, str_arg};
    match name {
        "lockstep_cursor_index.variants" => {
            let ffi = is_ffi(a);
            if a.len() != 2 {
                return Some("ni".into());
            }
            let (Some(source), Some(fname)) = (str_arg(a[0], ffi), str_arg(a[1], ffi)) else { return Some("ni".into()) };
            let v = variants(&source, &fname);
            Some(list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod offset_tests {
    #[test]
    fn cursors_inside_an_if_become_base_and_counter() {
        let src = "void f(u32 *base, u32 *p, u32 *end) {\n    u32 n;\n    u32 *q;\n    u32 *a1;\n    n = 0;\n    a1 = base;\n    q = p + 1;\n    while (p < end) {\n        if (p[0] == 5) {\n            a1[4] = (u32) q;\n            a1[5] = *q;\n            a1 += 2;\n            n += 2;\n        }\n        p += 2;\n        q += 2;\n    }\n}\n";
        let out = super::variants(&super::cs(src), &super::cs("f"));
        let first: String = out[0].1.iter().collect();
        assert!(first.contains("base[4 + n] = (u32) &p[1];"), "{first}");
        assert!(first.contains("base[5 + n] = p[1];") && !first.contains("a1") && !first.contains('q'));
    }
}
