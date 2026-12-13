//! vector_output_capture.py: capture a three-float output before the target's following memory write.
//! Public (Python names): [`variants`]`(source, name, asm)` and [`ordered_snapshot_variants`]`(source, name, rows)` (`rows` are
//! `(label, target op, candidate op)`), [`FAMILY`], [`ORDER_FAMILY`]. `Err(Bail)` (answered `ni`): a literal beyond `i128`.
use super::cs;
use super::goto_structure_repairs::{paths, Arena, St};
use super::integer_repair_support::{edit, view, View, IDENT};
use super::mips_returns::instructions;
use super::pattern_repairs::{close, group, py_int, re, re_m};
use super::wave21a_util::{encode, esc, st, Bail, Text};
use super::wave24a_util::fullmatch;

pub const FAMILY: &str = "vector_output_capture";
pub const ORDER_FAMILY: &str = "vector_output_load_order";
const NUMBER: &str = r"(?:0[xX][0-9a-fA-F]+|0|[1-9]\d*)";
const TYPE: &str = r"(?:f32|float)";

/// `int(text, 0)` for the digits `NUMBER` matches.
fn int0(t: &[char]) -> Result<i128, Bail> {
    let hex = t.len() >= 2 && t[0] == '0' && (t[1] == 'x' || t[1] == 'X');
    py_int(t, if hex { 16 } else { 10 }).ok_or(Bail)
}

fn call_re() -> String {
    format!(r"({IDENT})\s*\(\s*({IDENT}(?:\.{IDENT})?)\s*,")
}

fn control(row: &[char]) -> bool {
    re(r"(?:b\w*|j\w*|break|syscall)\b").match_at(row, 0).is_some()
}

fn store(row: &[char]) -> bool {
    fullmatch(r"(?:swc1|sw|sb|sh)\s+[^,]+,\s*[^()]*\((?!\$sp\))\$\w+\)", row).is_some()
}

fn target_site(rows: &[Text], call: usize) -> Result<bool, Bail> {
    let Some(slot) = rows.get(call + 1).and_then(|r| fullmatch(&format!(r"addiu\s+\$a0,\s*\$sp,\s*({NUMBER})"), r).map(|m| (r, m))) else {
        return Ok(false);
    };
    let base = int0(group(slot.0, &slot.1, 1))?;
    let slice: Vec<&Text> = rows[(call + 2).min(rows.len())..(call + 5).min(rows.len())].iter().collect();
    let load = format!(r"lwc1\s+(\$f\w+),\s*({NUMBER})\(\$sp\)");
    let first: Vec<Option<(&Text, Vec<Option<usize>>)>> = slice.iter().map(|r| fullmatch(&load, r).map(|m| (*r, m))).collect();
    if first.len() != 3 || first.iter().any(|f| f.is_none()) {
        return Ok(false);
    }
    let first: Vec<_> = first.into_iter().map(|f| f.unwrap()).collect();
    let regs: Vec<&[char]> = first.iter().map(|(r, m)| group(r, m, 1)).collect();
    if regs[0] == regs[1] || regs[0] == regs[2] || regs[1] == regs[2] {
        return Ok(false);
    }
    let offsets: Vec<i128> = first.iter().map(|(r, m)| int0(group(r, m, 2))).collect::<Result<_, _>>()?;
    if offsets != [base, base + 4, base + 8] {
        return Ok(false);
    }
    for row in &rows[(call + 5).min(rows.len())..(call + 13).min(rows.len())] {
        if control(row) {
            break;
        }
        if store(row) {
            return Ok(true);
        }
    }
    Ok(false)
}

pub(crate) fn local_array(body: &[char], name: &[char]) -> bool {
    match name.iter().position(|&c| c == '.') {
        None => re_m(&format!(r"^\s*{TYPE}\s+{}\s*\[\s*3\s*\]\s*;", esc(name))).search(body, 0).is_some(),
        Some(p) => {
            let (obj, field) = (&name[..p], &name[p + 1..]);
            let structs = re(&format!(r"\bstruct\s*\{{([^{{}}]+)\}}\s*{}\s*;", esc(obj))).find_all(body);
            structs.len() == 1
                && re(&format!(r"\b{TYPE}\s+{}\s*\[\s*3\s*\]\s*;", esc(field))).search(group(body, &structs[0], 1), 0).is_some()
        }
    }
}

pub(crate) fn buffer_uses_are_reads_or_calls(part: &View, callee: &[char], buffer: &[char]) -> bool {
    let body = part.body();
    let obj: &[char] = match buffer.iter().position(|&c| c == '.') {
        Some(p) => &buffer[..p],
        None => buffer,
    };
    if re(&format!(r"(?&)\s*\(*\s*{}\b(?!\s*\.)", esc(obj))).search(body, 0).is_some() {
        return false;
    }
    let (call_before, type_before) = (re(&format!(r"\b{}\s*\(\s*$", esc(callee))), re(&format!(r"\b{TYPE}\s+$")));
    let (element, three, bad_after, amp) = (
        re(r"\s*\[\s*[012]\s*\]"),
        re(r"\s*\[\s*3\s*\]\s*;"),
        re(r"\s*(?:[+*/-]?=(?!=)|\+\+|--)"),
        re(r"(?:&|\+\+|--)\s*\(*\s*$"),
    );
    for u in re(&format!(r"\b{}\b", esc(buffer))).find_all(body) {
        let (before, after) = (&body[..u[0].unwrap()], &body[u[1].unwrap()..]);
        if call_before.search(before, 0).is_some() && super::pattern_repairs::lstrip(after).first() == Some(&',') {
            continue;
        }
        let el = element.match_at(after, 0);
        if type_before.search(before, 0).is_some() && three.match_at(after, 0).is_some() {
            continue;
        }
        let Some(el) = el else { return false };
        if bad_after.match_at(&after[el[1].unwrap()..], 0).is_some() {
            return false;
        }
        if amp.search(before, 0).is_some() {
            return false;
        }
    }
    true
}

fn capture(part: &View, source: &[char], stmt: &St, buf: &[char], following: &[usize], arena: &Arena) -> Vec<(usize, usize, Text)> {
    let clean = &part.clean;
    let component = re(&format!(r"\b{}\s*\[\s*([012])\s*\]", esc(buf)));
    let mentions = re(&format!(r"\b{}\b", esc(buf)));
    let simple_assign = format!(r"{IDENT}\s*(?:=|\+=|-=)\s*[^;{{}}]+;");
    let call_text = re(r"\b\w+\s*\(");
    let mut found: Vec<(usize, (usize, usize))> = vec![];
    let mut saw_store = false;
    for &ns in following.iter().take(10) {
        let ns = &arena.sts[ns];
        let text = &clean[ns.start..ns.end];
        if ns.kind != "simple" || call_text.search(text, 0).is_some() {
            break;
        }
        let hits = mentions.find_all(text);
        if hits.is_empty() {
            saw_store |= found.is_empty() && text.first() == Some(&'*') && text.contains(&'=');
            continue;
        }
        let m = component.search(text, 0);
        let Some(m) = m else { break };
        if hits.len() != 1 || fullmatch(&simple_assign, text).is_none() {
            break;
        }
        let index = (group(text, &m, 1)[0] as u8 - b'0') as usize;
        if found.iter().any(|f| f.0 == index) {
            break;
        }
        found.push((index, (ns.start + m[0].unwrap(), ns.start + m[1].unwrap())));
        if found.len() == 3 {
            break;
        }
    }
    let mut keys: Vec<usize> = found.iter().map(|f| f.0).collect();
    keys.sort();
    if !saw_store || keys != [0, 1, 2] {
        return vec![];
    }
    let mut names: Vec<String> = (0..3).map(|i| format!("repair_vector_{i}")).collect();
    for n in names.iter_mut() {
        while re(&format!(r"\b{n}\b")).search(clean, 0).is_some() {
            n.push('_');
        }
    }
    let declarations: String = format!("\n{}", names.iter().map(|n| format!("    f32 {n};\n")).collect::<String>());
    let offset = stmt.start;
    let line_start = source[..offset].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
    let indentation: String = source[line_start..offset].iter().take_while(|&&c| c == ' ' || c == '\t').collect();
    let b = st(buf);
    let captures: String = names.iter().enumerate().map(|(i, n)| format!("\n{indentation}{n} = {b}[{i}];")).collect();
    let opening = part.opening + 1;
    let mut edits = vec![(opening, opening, cs(&declarations)), (stmt.end, stmt.end, cs(&captures))];
    for (index, span) in &found {
        edits.push((span.0, span.1, cs(&names[*index])));
    }
    edits
}

/// A `cs` helper for the pattern `_CALL.match(part.clean, stmt.start, stmt.end)`: `(name, buf)`.
fn call_of(clean: &[char], s: &St) -> Option<(Text, Text)> {
    if s.kind != "simple" {
        return None;
    }
    let m = re(&call_re()).match_at(&clean[..s.end.min(clean.len())], s.start)?;
    Some((group(clean, &m, 1).to_vec(), group(clean, &m, 2).to_vec()))
}

/// `variants(source, name, asm)`.
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Result<Vec<(&'static str, Text)>, Bail> {
    let has = |n: &str| asm.windows(n.len()).any(|w| w.iter().copied().eq(n.chars()));
    let part = if has("lwc1") && has("jal") { view(source, name) } else { None };
    let Some(part) = part else { return Ok(vec![]) };
    let Some(end) = close(&part.clean, part.opening, '{', '}').filter(|&e| e != 0) else { return Ok(vec![]) };
    let mut arena = Arena::empty();
    let Ok(root) = arena.parse(&part.clean, part.opening + 1, end - 1) else { return Ok(vec![]) };
    let mut all = vec![];
    paths(&arena, root, &[], &mut all);
    let mut calls: Vec<(Text, Vec<(usize, Vec<super::goto_structure_repairs::TI>, Text)>)> = vec![];
    for (s, trail) in all {
        if let Some((callee, buf)) = call_of(&part.clean, &arena.sts[s]) {
            match calls.iter_mut().find(|c| c.0 == callee) {
                Some(c) => c.1.push((s, trail, buf)),
                None => calls.push((callee, vec![(s, trail, buf)])),
            }
        }
    }
    let rows = instructions(asm);
    let mut choices = vec![];
    for (callee, sites) in &calls {
        let want = cs(&format!("jal {}", st(callee)));
        let targets: Vec<usize> = (0..rows.len().saturating_sub(1)).filter(|&i| rows[i] == want).collect();
        if targets.len() != sites.len() {
            continue;
        }
        for (&target, (s, trail, buf)) in targets.iter().zip(sites) {
            if !target_site(&rows, target)? || !local_array(part.body(), buf) || !buffer_uses_are_reads_or_calls(&part, callee, buf) {
                continue;
            }
            let t = trail.last().unwrap();
            let siblings = &arena.lists[t.list];
            let changes = capture(&part, source, &arena.sts[*s], buf, &siblings[(t.idx + 1).min(siblings.len())..], &arena);
            if !changes.is_empty() {
                choices.push((FAMILY, edit(source, &changes)));
            }
        }
    }
    choices.truncate(3);
    Ok(choices)
}

fn word(row: &[char]) -> Option<Vec<Option<usize>>> {
    fullmatch(&format!(r"lw\s+(\$\w+),\s*({NUMBER})\(\$(?!sp\b)\w+\)"), row)
}

fn starts(op: &[char], p: &str) -> bool {
    op.starts_with(&cs(p))
}

fn ordered_site(target: &[Text], candidate: &[Text], old_call: usize, new_call: usize) -> Result<Option<i128>, Bail> {
    if new_call + 5 >= target.len() || !target_site(target, new_call)? {
        return Ok(None);
    }
    let pointer_row = &target[new_call + 5];
    let Some(pointer) = word(pointer_row) else { return Ok(None) };
    let mut expected: Vec<&Text> = vec![&target[new_call + 1], pointer_row];
    expected.extend(&target[new_call + 2..new_call + 5]);
    let have: Vec<&Text> = candidate[(old_call + 1).min(candidate.len())..(old_call + 6).min(candidate.len())].iter().collect();
    if have != expected {
        return Ok(None);
    }
    let later = &candidate[(old_call + 6).min(candidate.len())..(old_call + 10).min(candidate.len())];
    let reg = group(pointer_row, &pointer, 1);
    let mut suffix = cs("(");
    suffix.extend_from_slice(reg);
    suffix.push(')');
    for op in &target[(new_call + 6).min(target.len())..(new_call + 10).min(target.len())] {
        if control(op) {
            break;
        }
        if later.contains(op) && store(op) && op.ends_with(&suffix) {
            return Ok(Some(int0(group(pointer_row, &pointer, 2))?));
        }
    }
    Ok(None)
}

fn call_indexes(code: &[Text]) -> Vec<(Text, Vec<usize>)> {
    let mut calls: Vec<(Text, Vec<usize>)> = vec![];
    for (index, op) in code.iter().enumerate() {
        if starts(op, "jal ") {
            let callee = op[4..].to_vec();
            match calls.iter_mut().find(|c| c.0 == callee) {
                Some(c) => c.1.push(index),
                None => calls.push((callee, vec![index])),
            }
        }
    }
    calls
}

fn ordered_load_edits(part: &View, buffer: &[char], following: &[usize], offset: i128, arena: &Arena) -> Result<Vec<(usize, usize, Text)>, Bail> {
    let clean = &part.clean;
    let component = format!(r"({IDENT})\s*=\s*({}\s*\[\s*([012])\s*\])\s*;", esc(buffer));
    if following.len() < 4 || following[..4].iter().any(|&s| arena.sts[s].kind != "simple") {
        return Ok(vec![]);
    }
    let span = |s: usize| (arena.sts[s].start, arena.sts[s].end);
    let reads: Vec<Option<Vec<Option<usize>>>> = following[..3].iter().map(|&s| fullmatch(&component, &clean[span(s).0..span(s).1])).collect();
    let (p0, p1) = span(following[3]);
    let ptext = &clean[p0..p1];
    let pointer = fullmatch(
        &format!(
            r"({IDENT})\s*=\s*\*\(\s*\(\s*void\s*(\*\s*\*)\s*\)\s*\(\s*\(\s*\(\s*char\s*\*\s*\)\s*{IDENT}\s*\)\s*\+\s*({NUMBER})\s*\)\s*\)\s*;"
        ),
        ptext,
    );
    if reads.iter().any(|r| r.is_none()) {
        return Ok(vec![]);
    }
    let texts: Vec<&[char]> = following[..3].iter().map(|&s| &clean[span(s).0..span(s).1]).collect();
    let reads: Vec<Vec<Option<usize>>> = reads.into_iter().map(|r| r.unwrap()).collect();
    let indexes: Vec<char> = reads.iter().zip(&texts).map(|(m, t)| group(t, m, 3)[0]).collect();
    let Some(pointer) = pointer else { return Ok(vec![]) };
    if indexes != ['0', '1', '2'] {
        return Ok(vec![]);
    }
    let mut locals: Vec<&[char]> = vec![group(ptext, &pointer, 1)];
    locals.extend(reads.iter().zip(&texts).map(|(m, t)| group(t, m, 1)));
    let mut uniq = locals.clone();
    uniq.sort();
    uniq.dedup();
    if uniq.len() != 4 || int0(group(ptext, &pointer, 3))? != offset {
        return Ok(vec![]);
    }
    let mut changes = vec![(p0 + pointer[4].unwrap(), p0 + pointer[5].unwrap(), cs("* volatile *"))];
    for ((m, t), &s) in reads.iter().zip(&texts).zip(&following[..3]) {
        let base = span(s).0;
        changes.push((
            base + m[4].unwrap(),
            base + m[5].unwrap(),
            cs(&format!("((volatile float *) {})[{}]", st(buffer), st(group(t, m, 3)))),
        ));
    }
    Ok(changes)
}

/// `ordered_snapshot_variants(source, name, rows)`: `rows` are `(label, target op, candidate op)`.
pub fn ordered_snapshot_variants(source: &[char], name: &[char], rows: &[(Text, Text, Text)]) -> Result<Vec<(&'static str, Text)>, Bail> {
    let target: Vec<Text> = rows.iter().filter(|r| !r.1.is_empty()).map(|r| r.1.clone()).collect();
    let candidate: Vec<Text> = rows.iter().filter(|r| !r.2.is_empty()).map(|r| r.2.clone()).collect();
    let old_calls = call_indexes(&candidate);
    let mut targets: Vec<(Text, Vec<Option<i128>>)> = vec![];
    for (callee, indexes) in call_indexes(&target) {
        let empty = vec![];
        let previous = old_calls.iter().find(|c| c.0 == callee).map_or(&empty, |c| &c.1);
        if previous.len() != indexes.len() {
            continue;
        }
        let offsets: Vec<Option<i128>> = previous.iter().zip(&indexes).map(|(&o, &n)| ordered_site(&target, &candidate, o, n)).collect::<Result<_, _>>()?;
        if offsets.iter().any(|o| o.is_some()) {
            targets.push((callee, offsets));
        }
    }
    if targets.is_empty() {
        return Ok(vec![]);
    }
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    let Some(end) = close(&part.clean, part.opening, '{', '}').filter(|&e| e != 0) else { return Ok(vec![]) };
    let mut arena = Arena::empty();
    let Ok(root) = arena.parse(&part.clean, part.opening + 1, end - 1) else { return Ok(vec![]) };
    let mut all = vec![];
    paths(&arena, root, &[], &mut all);
    let mut sites: Vec<(Text, Vec<(Vec<super::goto_structure_repairs::TI>, Text)>)> = vec![];
    for (s, trail) in all {
        if let Some((callee, buf)) = call_of(&part.clean, &arena.sts[s]) {
            if targets.iter().any(|t| t.0 == callee) {
                match sites.iter_mut().find(|c| c.0 == callee) {
                    Some(c) => c.1.push((trail, buf)),
                    None => sites.push((callee, vec![(trail, buf)])),
                }
            }
        }
    }
    let mut result = vec![];
    for (callee, calls) in &sites {
        let offsets = &targets.iter().find(|t| t.0 == *callee).unwrap().1;
        if calls.len() != offsets.len() {
            continue;
        }
        for ((trail, buffer), offset) in calls.iter().zip(offsets) {
            let Some(offset) = offset else { continue };
            if !local_array(part.body(), buffer) || !buffer_uses_are_reads_or_calls(&part, callee, buffer) {
                continue;
            }
            let t = trail.last().unwrap();
            let siblings = &arena.lists[t.list];
            let changes = ordered_load_edits(&part, buffer, &siblings[(t.idx + 1).min(siblings.len())..], *offset, &arena)?;
            if !changes.is_empty() {
                result.push((ORDER_FAMILY, edit(source, &changes)));
            }
        }
    }
    result.truncate(2);
    Ok(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{items, text};
    match name {
        "vector_output_capture.variants" => {
            if a.len() != 3 || a.iter().any(|x| *x == "none") {
                return Some("ni".into());
            }
            Some(match variants(&text(a[0]), &text(a[1]), &text(a[2])) {
                Ok(r) => encode(&r),
                Err(_) => "ni".into(),
            })
        }
        "vector_output_capture.ordered_snapshot_variants" => {
            if a.len() != 3 || a.iter().any(|x| *x == "none") {
                return Some("ni".into());
            }
            let rows: Vec<(Text, Text, Text)> = items(a[2])
                .iter()
                .map(|r| {
                    let p = items(r);
                    (text(p[0]), text(p[1]), text(p[2]))
                })
                .collect();
            Some(match ordered_snapshot_variants(&text(a[0]), &text(a[1]), &rows) {
                Ok(r) => encode(&r),
                Err(_) => "ni".into(),
            })
        }
        _ => None,
    }
}
