//! dead_scratch_reuse.py: a scratch local written into a dead local of the same type. `None` (keep the Python) only
//! where a c_scan walker would raise in Python; the module is otherwise complete.
use std::rc::Rc;
use super::c_scan::{close, enclosing_block, header_before};
use super::guarded_loop_for::names_within;
use super::guarded_loop_for::written_before_read;
use super::integer_repair_support::{decl_regex, edit, view, IDENT, INTEGER};
use super::pattern_repairs::{finditer, group, re, rstrip, slice, slice_from, span, Edit};
use super::{cs, escape};

type Text = Vec<char>;

const FAMILY: &str = "dead_scratch_reuse";
const LIMIT: usize = 12;
const PER_LOCAL: usize = 3;

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

/// `_occurrences(clean, name, low, high)`: absolute spans of `name` in `clean[low:high]` that are no member access.
fn occurrences(clean: &[char], name: &[char], low: usize, high: usize) -> Vec<(usize, usize)> {
    // `\b{name}\b` with no `.` or `->` before it, looked up: searched for, the range was scanned for every pair of locals
    names_within(clean, low, high, name).into_iter().map(|(s, e)| (low + s, low + e)).collect()
}

fn ws_norm(t: &[char]) -> String {
    let mut out = String::new();
    let mut in_ws = false;
    for &c in t {
        if crate::scan::py_isspace(c) {
            if !in_ws {
                out.push(' ');
            }
            in_ws = true;
        } else {
            out.push(c);
            in_ws = false;
        }
    }
    out
}

/// Whether a loop's header or condition keeps Y from holding X's stretch: a loop around the stretch that tests or steps
/// Y reads it again after the stretch wrote it, and a stretch that reaches into a header (X is a loop's counter) lives
/// through that loop's whole body, past the last place X is written in the text.
/// The loops of `clean[low:high]`: where each starts, where its body begins, its header and its end. `None`: Python raises there.
type Loop = Option<(usize, usize, (usize, usize), usize, bool)>;

/// Read once for a text: `loop_keeps` asks about every pair of locals.
fn loops(clean: &[char], low: usize, high: usize) -> Rc<Vec<Loop>> {
    crate::index::cached(clean, &format!("dead_scratch_reuse.loops.{low}.{high}"), || Rc::new(read_loops(clean, low, high)))
}

fn read_loops(clean: &[char], low: usize, high: usize) -> Vec<Loop> {
    let body_end = |at: usize| -> Option<usize> {
        let at = at + clean.get(at..high)?.iter().take_while(|c| crate::scan::py_isspace(**c)).count();
        if clean.get(at) != Some(&'{') {
            return Some(high); // an unbraced body: to the function's end, on the safe side
        }
        let stop = close(clean, at as isize, &['{'], &['}'])?;
        Some(if stop < 0 { high } else { stop as usize + 1 })
    };
    let read = |start: usize, after: usize| -> Loop {
        let is_do = slice(clean, start, after).starts_with(&['d']);
        let (header, end) = if is_do {
            let stop = body_end(after)?;
            match re(r"\s*while\s*\(").match_at(slice_from(clean, stop), 0) {
                Some(m) => {
                    let open = stop + m[1].unwrap() - 1;
                    let shut = close(clean, open as isize, &['('], &[')'])?;
                    let shut = if shut < 0 { high } else { shut as usize + 1 };
                    ((open, shut), shut)
                }
                None => ((start, high), high),
            }
        } else {
            let open = after + clean.get(after..high)?.iter().take_while(|c| crate::scan::py_isspace(**c)).count();
            let shut = close(clean, open as isize, &['('], &[')'])?;
            let shut = if shut < 0 { high } else { shut as usize + 1 };
            // the `while` that ends a `do` has no body of its own: its `do` answers for it
            let trailing = re(r"\s*;").match_at(slice_from(clean, shut), 0).is_some();
            ((open, shut), if trailing { shut } else { body_end(shut)? })
        };
        Some((start, after, header, end, is_do))
    };
    re(r"\b(?:for|while|do)\b")
        .find_all(slice(clean, low, high))
        .into_iter()
        .map(|word| read(low + word[0].unwrap(), low + word[1].unwrap()))
        .collect()
}

fn loop_keeps(clean: &[char], low: usize, high: usize, y: &[char], first: usize, last: usize) -> Option<bool> {
    for &found in loops(clean, low, high).iter() {
        let (start, _, header, end, is_do) = found?;
        let around = start <= first && last <= end;
        // but a `do` whose condition tests what a statement of its own body set this time round carries nothing over
        let this_round = is_do && start < first && first < header.0 && {
            let block = enclosing_block(clean, first as isize, low as isize)?;
            block >= 0 && clean.get(start + 2..block as usize)?.iter().all(|c| crate::scan::py_isspace(*c))
        };
        let reaches = header.0 < last && first < header.1 && !this_round;
        if (around && !occurrences(clean, y, header.0, header.1).is_empty()) || (reaches && !occurrences(clean, y, start, end).is_empty()) {
            return Some(true);
        }
    }
    Some(false)
}

/// `_valid`: X's stretch `[first, last)` can hold Y.
pub fn valid(clean: &[char], low: usize, high: usize, y: &[char], first: usize, last: usize) -> Option<bool> {
    if !occurrences(clean, y, first, last).is_empty() {
        return Some(false);
    }
    if !written_before_read(clean, last, low, high, y) || loop_keeps(clean, low, high, y, first, last)? {
        return Some(false);
    }
    let loop_header = re(r"^(?:for|while|do)\b");
    let mut block = enclosing_block(clean, first as isize, low as isize)?;
    while block >= 0 {
        if loop_header.match_at(&header_before(clean, block)?, 0).is_some() {
            let stop = close(clean, block, &['{'], &['}'])?;
            if stop < 0 || !written_before_read(clean, block as usize + 1, block as usize + 1, stop as usize, y) {
                return Some(false);
            }
        }
        block = enclosing_block(clean, block, low as isize)?;
    }
    Some(true)
}

type Found = (Text, Text, Vec<(usize, usize)>, (usize, usize));

fn children(clean: &[char], opening: usize, end: usize) -> Option<(Vec<Found>, Vec<(Text, (usize, usize))>)> {
    let low = opening + 1;
    // _plan
    let mut locals_: Vec<(Text, String, (usize, usize))> = vec![];
    for decl in finditer(&decl_regex(), clean, low, end) {
        if enclosing_block(clean, decl[0].unwrap() as isize, low as isize)? >= 0 {
            continue;
        }
        locals_.push((group(clean, &decl, 2).to_vec(), ws_norm(group(clean, &decl, 1)), (decl[0].unwrap(), decl[1].unwrap())));
    }
    // dict(name -> kind) and dict(name -> span): first insertion order, last value wins
    let mut declared: Vec<(Text, String)> = vec![];
    let mut spans: Vec<(Text, (usize, usize))> = vec![];
    for (n, k, sp) in &locals_ {
        match declared.iter_mut().find(|(d, _)| d == n) {
            Some(e) => e.1 = k.clone(),
            None => declared.push((n.clone(), k.clone())),
        }
        match spans.iter_mut().find(|(d, _)| d == n) {
            Some(e) => e.1 = *sp,
            None => spans.push((n.clone(), *sp)),
        }
    }
    let mut found: Vec<Found> = vec![];
    for (x, kind, declaration) in &locals_ {
        let body = occurrences(clean, x, declaration.1, end);
        if body.len() < 2 || re(&format!(r"(?&)\s*{}\b", esc(x))).search(slice(clean, low, end), 0).is_some() {
            continue;
        }
        let (first, last) = (body[0].0, body[body.len() - 1].1);
        if re(&format!(r"{}\s*=(?!=)", esc(x))).match_at(slice_from(clean, first), 0).is_none() {
            continue;
        }
        let owner = enclosing_block(clean, first as isize, low as isize)?;
        let owner_close = if owner >= 0 { close(clean, owner, &['{'], &['}'])? } else { end as isize };
        if owner_close < last as isize {
            continue;
        }
        let mut candidates: Vec<(usize, Text)> = vec![];
        for (y, other) in &declared {
            if y == x || other != kind || !valid(clean, low, end, y, first, last)? {
                continue;
            }
            let before: Vec<usize> = occurrences(clean, y, low, first).iter().map(|&(_, s)| s).collect();
            candidates.push((before.iter().max().map_or(clean.len(), |m| first - m), y.clone()));
        }
        candidates.sort();
        for (_, y) in candidates.into_iter().take(PER_LOCAL) {
            found.push((x.clone(), y, body.clone(), (first, last)));
        }
    }
    Some((found, spans))
}

/// m2c's name for a local read off its stack home: `sp3C`.
fn home_name(name: &[char]) -> bool {
    name.len() > 2 && name.starts_with(&['s', 'p']) && name[2..].iter().all(char::is_ascii_hexdigit)
}

/// `_drop(source, span)`.
fn drop_decl(source: &[char], sp: (usize, usize)) -> Option<Edit> {
    let (start, stop) = sp;
    let first = source[..start].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
    let last = source[stop..].iter().position(|&c| c == '\n').map(|p| p + stop)?;
    if rstrip(slice(source, first, start)).is_empty() && rstrip(slice(source, stop, last)).is_empty() && super::pattern_repairs::lstrip(slice(source, first, start)).is_empty() && super::pattern_repairs::lstrip(slice(source, stop, last)).is_empty() {
        return Some((first, last + 1, vec![]));
    }
    None
}

/// `variants(source, name, header='')`: `None` to keep the Python.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let (mut found, spans) = children(&part.clean, part.opening, part.end)?;
    found.sort_by_key(|item| item.3 .1 - item.3 .0);
    found.truncate(LIMIT);
    let edits = |items: &[&Found]| -> Text {
        let mut changes: Vec<Edit> = vec![];
        for (_, y, body, _) in items {
            for &(a, b) in body {
                changes.push((a, b, y.clone()));
            }
        }
        for (x, _, _, _) in items {
            let sp = spans.iter().find(|(n, _)| n == x).unwrap().1;
            if let Some(d) = drop_decl(source, sp) {
                changes.push(d);
            }
        }
        edit(source, &changes)
    };
    // The same merge with the other name left: m2c names a local for its stack home (`sp3C`), and IDO -O1 gives homes
    // downwards in declaration order, so where only the one merged away is so named, keeping it instead is offered first.
    let mut result: Vec<(String, Text)> = found
        .iter()
        .filter(|(x, y, _, _)| home_name(x) && !home_name(y))
        .filter_map(|(x, y, _, _)| {
            let declaration = spans.iter().find(|(n, _)| n == y)?.1;
            let mut changes: Vec<Edit> = occurrences(&part.clean, y, declaration.1, part.end).into_iter().map(|(a, b)| (a, b, x.clone())).collect();
            changes.push(drop_decl(source, declaration)?);
            changes.sort_by_key(|c| c.0);
            Some((FAMILY.to_string(), edit(source, &changes)))
        })
        .collect();
    result.extend(found.iter().map(|it| (FAMILY.to_string(), edits(&[it]))));
    let mut ys: Vec<&Text> = vec![];
    for it in &found {
        if !ys.contains(&&it.1) {
            ys.push(&it.1);
        }
    }
    for y in ys {
        let (mut group_, mut taken): (Vec<&Found>, Vec<(usize, usize)>) = (vec![], vec![]);
        for it in &found {
            if &it.1 != y
                || taken.iter().any(|&(a, b)| !(it.3 .1 <= a || b <= it.3 .0))
                || group_.iter().any(|o| o.0 == it.0)
            {
                continue;
            }
            group_.push(it);
            taken.push(it.3);
        }
        if group_.len() > 1 {
            result.push((FAMILY.to_string(), edits(&group_)));
        }
    }
    result.extend(constant_children(source, &part.clean, part.opening, part.end)?.into_iter().map(|t| (FAMILY.to_string(), t)));
    Some(result)
}

/// A local given a constant where it is declared (`s32 ten = 10;`), merged into a dead local of its type. `children`
/// never offers it: its stretch starts at the declaration, which every other local's overlaps. Here the stretch starts
/// at its first use instead: the child writes the constant into the other local on the line before that use
/// (`sp3C = 10; draw((sp3C - n % sp3C) * 8)`), renames the uses and drops the declaration, the constant's own stack
/// slot with it. Where the other local is m2c's block-scoped stack home whose block holds the whole stretch
/// (`{ s32 sp3C; sp3C = ...`), a second child also moves its declaration to the head of the function, first, as one
/// child: an IDO 5.3 -O2 N64 results screen (307 instructions) needed both with the double globals written as
/// literals (`double_literal_global`), its frame 0x50 -> 0x40 (8 -> 0); each step alone scored worse (10).
fn constant_children(source: &[char], clean: &[char], opening: usize, end: usize) -> Option<Vec<Text>> {
    let low = opening + 1;
    let initialised = re(&format!(r"\b({INTEGER})\s+({IDENT})\s*=\s*(-?(?:0[xX][0-9a-fA-F]+|[0-9]+)[uUlL]*)\s*;"));
    // Every local declared plainly (name, kind, its declaration's type text, span, the block it is in or -1).
    let mut plain: Vec<(Text, String, Text, (usize, usize), isize)> = vec![];
    for decl in finditer(&decl_regex(), clean, low, end) {
        let block = enclosing_block(clean, decl[0].unwrap() as isize, low as isize)?;
        let ty = group(clean, &decl, 1).to_vec();
        plain.push((group(clean, &decl, 2).to_vec(), ws_norm(&ty), ty, (decl[0].unwrap(), decl[1].unwrap()), block));
    }
    let declared_once = |n: &Text| plain.iter().filter(|p| &p.0 == n).count() == 1;
    let statement_end = re(r"[;{}]\s*$");
    let line_lead = re(r"^[ \t]*");
    let not_a_statement = re(r"^(?:\}|else\b|case\b|default\b)");
    let mut out: Vec<Text> = vec![];
    for init in finditer(&initialised, clean, low, end) {
        let (x, value) = (group(clean, &init, 2).to_vec(), group(clean, &init, 3).to_vec());
        let declaration = (init[0].unwrap(), init[1].unwrap());
        if enclosing_block(clean, declaration.0 as isize, low as isize)? >= 0
            || plain.iter().any(|p| p.0 == x)
            || re(&format!(r"(?&)\s*{}\b", esc(&x))).search(slice(clean, low, end), 0).is_some()
        {
            continue;
        }
        let kind = ws_norm(group(clean, &init, 1));
        let body = occurrences(clean, &x, declaration.1, end);
        let Some(&(first, _)) = body.first() else { continue };
        let last = body[body.len() - 1].1;
        // The constant goes on a line of its own before the statement of the first use.
        let line = clean[..first].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
        let indent = line_lead.match_at(slice_from(clean, line), 0).map_or(0, |m| m[1].unwrap());
        if line <= low
            || not_a_statement.match_at(slice(clean, line + indent, first), 0).is_some()
            || statement_end.search(rstrip(slice(clean, low, line)), 0).is_none()
        {
            continue;
        }
        let Some(dropped) = drop_decl(source, declaration) else { continue };
        for (y, other, ty, span_, block) in &plain {
            if y == &x || other != &kind || !declared_once(y) || !valid(clean, low, end, y, first, last)? {
                continue;
            }
            if *block >= 0 {
                let stop = close(clean, *block, &['{'], &['}'])?;
                if (*block as usize) > first || stop < last as isize || span_.1 > first {
                    continue;
                }
            }
            let mut changes: Vec<Edit> = body.iter().map(|&(a, b)| (a, b, y.clone())).collect();
            changes.push(dropped.clone());
            let mut assign = slice(source, line, line + indent).to_vec();
            assign.extend(y.iter().chain(cs(" = ").iter()).chain(value.iter()).chain(cs(";\n").iter()));
            changes.push((line, line, assign));
            out.push(edit(source, &changes));
            if *block < 0 {
                continue;
            }
            // The same with the block's declaration moved to the head of the function, first.
            let head = clean[opening..].iter().position(|&c| c == '\n').map(|p| opening + p + 1)?;
            let head_indent = line_lead.match_at(slice_from(clean, head), 0).map_or(0, |m| m[1].unwrap());
            let mut hoisted = slice(source, head, head + head_indent).to_vec();
            hoisted.extend(ty.iter().chain(cs(" ").iter()).chain(y.iter()).chain(cs(";\n").iter()));
            changes.push((head, head, hoisted));
            match drop_decl(source, *span_) {
                Some(d) => changes.push(d),
                None => {
                    let spaces = source[span_.1..].iter().take_while(|&&c| c == ' ' || c == '\t').count();
                    changes.push((span_.0, span_.1 + spaces, vec![]));
                }
            }
            out.push(edit(source, &changes));
        }
    }
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "dead_scratch_reuse.variants" => {
            Some(variants(&text(a[0]), &text(a[1])).map_or("ni".into(), |r| list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)]))))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leaves_a_loop_counter_alone() {
        let of = |src: &str| variants(&cs(src), &cs("f")).unwrap();
        // a local of the body can't be written into the counter the header tests and steps, nor the counter into it
        for body in ["t = a[i] - 1;", "t = a[n] - 1;"] {
            let head = "void f(s32 *a, s32 n) {\n    s32 i;\n    s32 t;\n";
            assert!(of(&format!("{head}    for (i = 0; i < n; i++) {{\n        {body}\n        g(t, t);\n    }}\n}}\n")).is_empty(), "for: {body}");
            assert!(of(&format!("{head}    i = 0;\n    while (i < n) {{\n        {body}\n        g(t, t);\n        i++;\n    }}\n}}\n")).is_empty(), "while: {body}");
            assert!(of(&format!("{head}    i = 0;\n    do {{\n        {body}\n        g(t, t);\n        n--;\n    }} while (i < n);\n}}\n")).is_empty(), "do: {body}");
        }
    }

    #[test]
    fn keeps_the_home_named_local_too() {
        let src = "void f(void) {\n    s32 sp3C;\n    s32 i;\n\n    for (i = 0; i < 4; i++) {\n        use(i);\n    }\n    sp3C = count();\n    use(sp3C);\n    for (i = 0; i < 4; i++) {\n        use(i);\n    }\n}\n";
        let out = variants(&cs(src), &cs("f")).unwrap();
        let first: String = out[0].1.iter().collect();
        assert!(!first.contains("s32 i;") && first.contains("s32 sp3C;") && first.contains("for (sp3C = 0; sp3C < 4; sp3C++)"), "{first}");
    }

    #[test]
    fn sinks_a_constant_local_into_the_block_home() {
        let src = "void f(void) {\n    char buf[0xC];\n    s32 ten = 10;\n\n    fill(buf);\n    { s32 sp3C; sp3C = 8 - (len(buf) % 8);\n    draw(sp3C * 8);\n    fill(buf);\n    draw((ten - (len(buf) % ten)) * 8);\n    }\n}\n";
        let out: Vec<String> = variants(&cs(src), &cs("f")).unwrap().into_iter().map(|(_, t)| t.iter().collect()).collect();
        let kept = "void f(void) {\n    char buf[0xC];\n\n    fill(buf);\n    { s32 sp3C; sp3C = 8 - (len(buf) % 8);\n    draw(sp3C * 8);\n    fill(buf);\n    sp3C = 10;\n    draw((sp3C - (len(buf) % sp3C)) * 8);\n    }\n}\n";
        let hoisted = "void f(void) {\n    s32 sp3C;\n    char buf[0xC];\n\n    fill(buf);\n    { sp3C = 8 - (len(buf) % 8);\n    draw(sp3C * 8);\n    fill(buf);\n    sp3C = 10;\n    draw((sp3C - (len(buf) % sp3C)) * 8);\n    }\n}\n";
        assert!(out.iter().any(|t| t == kept), "{out:#?}");
        assert!(out.iter().any(|t| t == hoisted), "{out:#?}");
    }

    #[test]
    fn leaves_a_constant_local_whose_partner_is_live() {
        // `sp3C` is read after the constant's last use, so it cannot hold the constant.
        let src = "void f(void) {\n    s32 ten = 10;\n    s32 sp3C;\n\n    sp3C = get();\n    draw(ten);\n    draw(sp3C);\n}\n";
        let out: Vec<String> = variants(&cs(src), &cs("f")).unwrap().into_iter().map(|(_, t)| t.iter().collect()).collect();
        assert!(out.iter().all(|t| t.contains("s32 ten = 10;")), "{out:#?}");
    }
}
