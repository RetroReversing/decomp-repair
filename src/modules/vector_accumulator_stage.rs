//! vector_accumulator_stage.py: consume a stack vector's component in its saved accumulator after the call.
//! Complete for every argument (no keep-Python domain); `asm` of `None` is read as empty.
use super::goto_structure_repairs::{paths, Arena, TI};
use super::integer_repair_support::{edit, view, View, IDENT};
use super::mips_returns::instructions;
use super::pattern_repairs::{close, contains, finditer, re, re_m, slice};
use super::vector_component_order::number;
use super::vector_output_capture::{buffer_uses_are_reads_or_calls, local_array};
use super::wave3_m_util::grp;
use super::{cs, escape};

type Text = Vec<char>;

const FAMILY: &str = "vector_accumulator_stage";
const NUMBER: &str = r"(?:0[xX][0-9a-fA-F]+|0|[1-9]\d*)";
const FPR: &str = r"\$f(?:[asvt]?\d+)";
const SAVED: &str = r"\$(?:fp|s[0-7])";
const FLOAT: &str = r"(?:f32|float)";

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn esc(t: &[char]) -> String {
    st(&escape(t))
}

fn full(p: &str) -> crate::pyre::Regex {
    re(&format!(r"(?:{p})\Z"))
}

fn add_to(v: &mut Vec<Text>, t: &[char]) {
    if !v.iter().any(|x| x == t) {
        v.push(t.to_vec());
    }
}

fn target_add(rows: &[Text], callee: &[char], occurrence: usize, count: usize, component: i128, saved: &[char]) -> bool {
    let jal: Text = cs(&format!("jal {}", st(callee)));
    let calls: Vec<usize> = rows.iter().take(rows.len().saturating_sub(1)).enumerate().filter(|(_, r)| **r == jal).map(|(i, _)| i).collect();
    if calls.len() != count {
        return false;
    }
    let call = calls[occurrence];
    let Some(slot) = full(&format!(r"addiu\s+\$a0,\s*\$sp,\s*({NUMBER})")).match_at(&rows[call + 1], 0) else { return false };
    let Some(base) = number(grp(&rows[call + 1], &slot, 1).unwrap()) else { return false };
    let offset = base + 4 * component;
    let control = re(r"(?:b\w*|j\w*|break|syscall)\b");
    let keep = full(&format!(r"mfc1\s+({SAVED}),\s*({FPR})"));
    let read = full(&format!(r"lwc1\s+({FPR}),\s*({NUMBER})\(\$sp\)"));
    let transfer_re = full(&format!(r"mtc1\s+({SAVED}),\s*(\$f\w+)"));
    let add_re = full(r"add\.s\s+(\$f\w+),\s*\1,\s*(\$f\w+)");
    let written_re = re(r"(?:lw[cd]1|l[wd]c1|\w+\.[sdw])\s+(\$f\w+),");
    let (mut loaded, mut carriers, mut summed): (Vec<Text>, Vec<Text>, Vec<Text>) = (vec![], vec![], vec![]);
    let (lo, hi) = ((call + 2).min(rows.len()), (call + 24).min(rows.len()));
    for row in &rows[lo..hi] {
        if control.match_at(row, 0).is_some() {
            break;
        }
        if let Some(store) = keep.match_at(row, 0) {
            if grp(row, &store, 1).unwrap() == saved && summed.iter().any(|s| s == grp(row, &store, 2).unwrap()) {
                return true;
            }
        }
        let load = read.match_at(row, 0);
        let transfer = transfer_re.match_at(row, 0);
        let add = add_re.match_at(row, 0);
        let matches_sum = add
            .as_ref()
            .is_some_and(|a| carriers.iter().any(|c| c == grp(row, a, 1).unwrap()) && loaded.iter().any(|c| c == grp(row, a, 2).unwrap()));
        let written = written_re.match_at(row, 0);
        let target: Option<Text> = if let Some(t) = &transfer {
            grp(row, t, 2).map(|x| x.to_vec())
        } else {
            written.as_ref().and_then(|w| grp(row, w, 1)).map(|x| x.to_vec())
        };
        if let Some(t) = target {
            loaded.retain(|x| *x != t);
            carriers.retain(|x| *x != t);
            summed.retain(|x| *x != t);
        }
        if let Some(l) = &load {
            if number(grp(row, l, 2).unwrap()) == Some(offset) {
                add_to(&mut loaded, grp(row, l, 1).unwrap());
            }
        }
        if let Some(t) = &transfer {
            if grp(row, t, 1).unwrap() == saved {
                add_to(&mut carriers, grp(row, t, 2).unwrap());
            }
        }
        if matches_sum {
            add_to(&mut summed, grp(row, add.as_ref().unwrap(), 1).unwrap());
        }
    }
    false
}

/// `_zero_carrier(part, destination, before, trail, paths)`.
fn zero_carrier(part: &View, arena: &Arena, destination: &[char], before: usize, trail: &[TI], all: &[(usize, Vec<TI>)]) -> Option<Text> {
    let clean = &part.clean;
    let prior = slice(clean, part.opening, before);
    let init = re(&format!(r"\b{}\s*=\s*({IDENT})\.({IDENT})\s*;", st(destination))).search(prior, 0)?;
    let (obj, member) = (grp(prior, &init, 1).unwrap().to_vec(), grp(prior, &init, 2).unwrap().to_vec());
    let o = esc(&obj);
    let body = part.body();
    let binding = re(&format!(r"\bunion\s*\{{([^{{}}]+)\}}\s*{o}\s*;")).search(body, 0)?;
    if re(&format!(r"(?&)\s*\(*\s*{o}\b")).search(body, 0).is_some() {
        return None;
    }
    let bbody = grp(body, &binding, 1).unwrap();
    let word = re(&format!(r"\bu32\s+({IDENT})\s*;")).search(bbody, 0)?;
    if re(&format!(r"\b{FLOAT}\s+{}\s*;", esc(&member))).search(bbody, 0).is_none() {
        return None;
    }
    let identifier = format!(r"\b{o}\s*\.\s*{}\b", esc(grp(bbody, &word, 1).unwrap()));
    let matches = re(&identifier).find_all(body);
    let zero = format!(r"\s*=\s*(?:0|\(u32\)\s*({IDENT})\s*&\s*~\(u32\)\s*\1)\s*;");
    let zero_re = re(&zero);
    if matches.is_empty() || !matches.iter().all(|m| zero_re.match_at(&body[m[1].unwrap()..], 0).is_some()) {
        return None;
    }
    let origin_re = re(&format!("{identifier}{zero}"));
    let origin = origin_re.search(slice(prior, 0, init[0].unwrap()), 0)?;
    let word_at = part.opening + origin[0].unwrap();
    let init_at = part.opening + init[0].unwrap();
    let mut found = false;
    for ti in trail {
        let siblings = &arena.lists[ti.list];
        let before_idx = &siblings[..ti.idx.min(siblings.len())];
        let starts: Vec<usize> = before_idx.iter().map(|&s| arena.sts[s].start).collect();
        if !starts.contains(&word_at) || !starts.contains(&init_at) {
            continue;
        }
        let here = &arena.sts[siblings[ti.idx]];
        if before_idx.iter().any(|&s| {
            let t = &arena.sts[s];
            word_at < t.start && t.start < here.start && (t.kind == "label" || t.kind == "case")
        }) {
            continue;
        }
        let labels: Vec<&Text> = all
            .iter()
            .filter_map(|(s, _)| {
                let t = &arena.sts[*s];
                if here.start <= t.start && t.start < here.end && t.kind == "label" { t.name.as_ref() } else { None }
            })
            .collect();
        if all.iter().any(|(s, _)| {
            let t = &arena.sts[*s];
            t.kind == "goto" && t.start < word_at && t.target.as_ref().is_some_and(|x| labels.contains(&x))
        }) {
            continue;
        }
        found = true;
        break;
    }
    if !found {
        return None;
    }
    let (o2, m2) = (esc(&obj), esc(&member));
    if re(&format!(r"\b{o2}\s*\.\s*{m2}\s*(?:=(?!=)|[+*/-]=|\+\+|--)")).search(body, 0).is_some() {
        return None;
    }
    let mut r = obj;
    r.push('.');
    r.extend(member);
    Some(r)
}

#[allow(clippy::too_many_arguments)]
fn capture(source: &[char], statement: (usize, usize), final_: &(Text, Text, Text, Text, Text), old: (usize, usize), call: (usize, usize), seed: &[char]) -> Option<Text> {
    let line = (0..call.0).rev().find(|&i| source[i] == '\n').map_or(0, |i| i + 1);
    let indent: Text = source[line..call.0].to_vec();
    if !indent.iter().all(|&c| crate::scan::py_isspace(c)) && !indent.is_empty() {
        return None;
    }
    let (dest, value, buf, index, remaining) = (&final_.0, &final_.1, &final_.2, &final_.3, &final_.4);
    let mut additions = cs("\n");
    for (k, tail) in [(0, value), (1, &{ let mut t = buf.clone(); t.push('['); t.extend_from_slice(index); t.push(']'); t })] {
        let _ = k;
        additions.extend_from_slice(&indent);
        additions.extend_from_slice(dest);
        additions.extend(cs(" += "));
        additions.extend_from_slice(tail);
        additions.push(';');
        if k == 0 {
            additions.push('\n');
        }
    }
    let mut head = dest.clone();
    head.extend(cs(" = "));
    head.extend_from_slice(seed);
    head.extend(cs(" - "));
    head.extend_from_slice(value);
    head.push(';');
    let mut tail = dest.clone();
    tail.extend(cs(" += "));
    tail.extend_from_slice(remaining);
    tail.push(';');
    Some(edit(source, &[(old.0, old.1, head), (call.1, call.1, additions), (statement.0, statement.1, tail)]))
}

/// `variants(source, name, asm)`.
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(String, Text)> {
    let part = if !asm.is_empty() && contains(asm, "add.s") && contains(asm, "lwc1") { view(source, name) } else { None };
    let Some(part) = part else { return vec![] };
    let clean = &part.clean;
    let Some(end) = close(clean, part.opening, '{', '}') else { return vec![] };
    let mut arena = Arena::empty();
    let Ok(root) = arena.parse(clean, part.opening + 1, end - 1) else { return vec![] };
    let mut all = vec![];
    paths(&arena, root, &[], &mut all);
    let rows = instructions(asm);
    let final_re = full(&format!(
        r"(var_(?:fp|s[0-7]))\s*=\s*\(\(\s*(temp_(?:fp|s[0-7])(?:_\d+)?)\s*\+\s*({IDENT})\s*\)\s*\+\s*({IDENT}(?:\.{IDENT})?)\s*\[\s*([012])\s*\]\s*\)\s*\+\s*([^;]+);"
    ));
    let mut choices: Vec<(String, Text)> = vec![];
    for (sid, trail) in &all {
        let stmt = &arena.sts[*sid];
        if stmt.kind != "simple" {
            continue;
        }
        let text = slice(clean, stmt.start, stmt.end);
        let Some(f) = final_re.match_at(text, 0) else { continue };
        let g = |n: usize| grp(text, &f, n).unwrap().to_vec();
        let (dest, temp, value, buf, component, remaining) = (g(1), g(2), g(3), g(4), g(5), g(6));
        let ti = trail.last().unwrap();
        let siblings = &arena.lists[ti.list];
        let index = ti.idx;
        if !local_array(part.body(), &buf) || re(&format!(r"\b(?:{}|{})\b", esc(&dest), esc(&temp))).search(&remaining, 0).is_some() {
            continue;
        }
        if re(&format!(r"\bextern\s+{FLOAT}\s+{}\s*;", esc(&value))).search(slice(clean, 0, part.opening), 0).is_none() {
            continue;
        }
        if [&dest, &temp].iter().any(|v| {
            re_m(&format!(r"^\s*{FLOAT}\s+{}\s*;", esc(v))).search(part.body(), 0).is_none()
                || re(&format!(r"(?&)\s*\(*\s*{}\b", esc(v))).search(part.body(), 0).is_some()
        }) {
            continue;
        }
        let seed_re = full(&format!(r"{}\s*=\s*0\.0[fF]\s*-\s*{}\s*;", esc(&temp), esc(&value)));
        let prior_sibs = &siblings[..index.min(siblings.len())];
        let old = prior_sibs.iter().rev().find(|&&s| {
            let t = &arena.sts[s];
            t.kind == "simple" && seed_re.match_at(slice(clean, t.start, t.end), 0).is_some()
        });
        let Some(&old) = old else { continue };
        if re(&format!(r"\b{}\b", esc(&temp))).find_all(part.body()).len() != 3 {
            continue;
        }
        let (old_start, old_end) = (arena.sts[old].start, arena.sts[old].end);
        let between = if old_end <= stmt.start { slice(clean, old_end, stmt.start) } else { &[][..] };
        if re(&format!(r"\b{}\b|\b(?:goto|return|continue|break)\b", esc(&dest))).search(between, 0).is_some() {
            continue;
        }
        if siblings.iter().any(|&s| {
            let t = &arena.sts[s];
            old_start < t.start && t.start < stmt.start && (t.kind == "label" || t.kind == "case")
        }) {
            continue;
        }
        let call_re = re(&format!(r"({IDENT})\s*\(\s*{}\s*,", esc(&buf)));
        let mut calls: Vec<(usize, Text)> = vec![];
        for (s, _) in &all {
            let t = &arena.sts[*s];
            if t.kind != "simple" {
                continue;
            }
            if let Some(m) = call_re.match_at(slice(clean, 0, t.end), t.start) {
                calls.push((*s, grp(clean, &m, 1).unwrap().to_vec()));
            }
        }
        let eligible: Vec<&(usize, Text)> = calls
            .iter()
            .filter(|(s, _)| {
                let t = &arena.sts[*s];
                old_end <= t.start && t.start < stmt.start && prior_sibs.contains(s)
            })
            .collect();
        if eligible.len() != 1 {
            continue;
        }
        let (call, callee) = eligible[0];
        let sites: Vec<usize> = calls.iter().filter(|(_, l)| l == callee).map(|(s, _)| *s).collect();
        if !buffer_uses_are_reads_or_calls(&part, callee, &buf) {
            continue;
        }
        let mut saved = cs("$");
        saved.extend_from_slice(&dest[4..]);
        let pos = sites.iter().position(|s| s == call).unwrap();
        let Some(comp) = number(&component) else { continue };
        if !target_add(&rows, callee, pos, sites.len(), comp, &saved) {
            continue;
        }
        let values: Vec<Option<Text>> = vec![zero_carrier(&part, &arena, &dest, old_start, trail, &all), Some(cs("0.0f"))];
        let fin = (dest.clone(), value.clone(), buf.clone(), component.clone(), remaining.clone());
        for v in values.into_iter().flatten() {
            if v.is_empty() {
                continue;
            }
            let cs_ = (arena.sts[*call].start, arena.sts[*call].end);
            if let Some(child) = capture(source, (stmt.start, stmt.end), &fin, (old_start, old_end), cs_, &v) {
                choices.push((FAMILY.to_string(), child));
            }
        }
    }
    choices.truncate(4);
    let _ = finditer;
    choices
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "vector_accumulator_stage.variants" => {
            let asm = if a[2] == "none" { vec![] } else { text(a[2]) };
            let r = variants(&text(a[0]), &text(a[1]), &asm);
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
