//! boolean_guard_operands.py: short-circuit spelling for two proven boolean locals in a guard.
//! `variants` is complete; it answers `None` (keep the Python) where Python raises (`_groups` popping an empty stack, a
//! sibling's `None`).
use super::csource::blank;
use super::frame_padding_repairs::declaration_ends;
use super::integer_repair_support::{edit, locals_for, refs, view, Decl, View, IDENT};
use super::pattern_repairs::{close_paren, finditer, re, re_m, Edit};
use super::pointer_pair_repairs::qualified_types;
use super::wave3_m_util::{fullmatch, grp, rstrip};
use super::{cs, escape};
use std::collections::{BTreeMap, BTreeSet};

type Text = Vec<char>;
type Row = (Text, Text, Text);

const FAMILY: &str = "boolean_guard_operands";
const NONZERO: &str = r"sltu (\$\w+), \$zero, (\$\w+)";

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn starts(t: &[char], p: &str) -> bool {
    t.starts_with(&cs(p))
}

fn ends(t: &[char], p: &str) -> bool {
    t.ends_with(&cs(p))
}

/// `str.split(sep)`.
fn split_sep(t: &[char], sep: &str) -> Vec<Text> {
    let sep = cs(sep);
    let (mut out, mut last, mut i) = (vec![], 0, 0);
    while i + sep.len() <= t.len() {
        if t[i..i + sep.len()] == sep[..] {
            out.push(t[last..i].to_vec());
            i += sep.len();
            last = i;
        } else {
            i += 1;
        }
    }
    out.push(t[last..].to_vec());
    out
}

fn nonzero(t: &[char]) -> Option<(Text, Text)> {
    let p = cs(NONZERO);
    let m = fullmatch(&[&p], 0, t)?;
    Some((grp(t, &m, 1)?.to_vec(), grp(t, &m, 2)?.to_vec()))
}

fn witness(rows: &[Row]) -> bool {
    for index in 0..rows.len().saturating_sub(1) {
        let (_, target, candidate) = &rows[index];
        let Some((c1, c2)) = nonzero(target) else { continue };
        if !starts(candidate, &format!("beqz {}, ", st(&c2))) {
            continue;
        }
        let (_, left, right) = &rows[index + 1];
        if starts(left, "and ") && split_sep(left, ", ")[1..].contains(&c1) && starts(right, "andi ") && ends(right, ", 1") {
            return true;
        }
    }
    false
}

fn sink_witness(rows: &[Row]) -> bool {
    for index in 0..rows.len().saturating_sub(2) {
        let (_, target, candidate) = &rows[index];
        let Some((c1, _)) = nonzero(target) else { continue };
        if candidate != &cs("nop") {
            continue;
        }
        if !rows[index.saturating_sub(8)..index].iter().any(|r| &r.1 == target) {
            continue;
        }
        if let Some((s1, _)) = nonzero(&rows[index + 1].1) {
            let third = &rows[index + 2].1;
            if starts(third, "and ") && split_sep(third, ", ")[1..] == [c1.clone(), s1] {
                return true;
            }
        }
    }
    false
}

/// `_groups(part, opening, position)`: `None` where Python's `stack.pop()` raises.
fn groups(part: &View, opening: usize, position: usize) -> Option<Vec<usize>> {
    let mut stack = vec![];
    for (k, &c) in part.clean[opening..position].iter().enumerate() {
        if c == '(' {
            stack.push(opening + k);
        } else if c == ')' {
            stack.pop()?;
        }
    }
    Some(stack)
}

fn unique_names(part: &View, names: &[&[char]]) -> bool {
    names.iter().all(|var| {
        re(&format!(r"\b{IDENT}(?:\s+\**\s*|\s*\*+\s*){}\s*(?=[;=,\[])", st(&escape(var)))).find_all(part.body()).len() == 1
    })
}

fn macro_names(m: &[char]) -> Vec<Text> {
    re(IDENT).find_all(m).iter().map(|c| m[c[0].unwrap()..c[1].unwrap()].to_vec()).collect()
}

fn sink(
    source: &[char],
    part: &View,
    scalars: &BTreeMap<Text, Decl>,
    pointers: &BTreeSet<Text>,
    macros: &[Text],
) -> Option<Vec<(Text, Text)>> {
    let tail_test = re(&format!(
        r"&&\s*\(\s*({IDENT})\s*&&\s*(?:\(\s*({IDENT})\s*!=\s*NULL\s*\)|({IDENT})\s*!=\s*NULL)\s*\)"
    ));
    let mut guards: Vec<(usize, usize)> = vec![];
    for hit in re(r"\bif\s*\(").find_all(part.body()) {
        let opening = part.opening + hit[1].unwrap();
        if let Some(end) = close_paren(&part.clean, opening) {
            if end != 0 {
                guards.push((opening, end));
            }
        }
    }
    let clean = &part.clean;
    for tail in finditer(&tail_test, clean, part.opening + 1, part.end) {
        let flag = grp(clean, &tail, 1).unwrap().to_vec();
        let other = match grp(clean, &tail, 2) {
            Some(b) if !b.is_empty() => b.to_vec(),
            _ => grp(clean, &tail, 3).unwrap().to_vec(),
        };
        let Some(flag_decl) = scalars.get(&flag) else { continue };
        if !pointers.contains(&other) {
            continue;
        }
        let uses = refs(part, flag_decl);
        if uses.len() != 3 || uses[2].0 != tail[2].unwrap() {
            continue;
        }
        let assign = re(&format!(r"{}\s*=\s*({IDENT})\s*!=\s*NULL\s*,\s*", st(&flag)));
        let mut sites = vec![];
        for r in &uses[..2] {
            let rest = &clean[r.0..];
            match assign.match_at(rest, 0) {
                Some(m) => sites.push((grp(rest, &m, 1).unwrap().to_vec(), m[1].unwrap())),
                None => break,
            }
        }
        if sites.len() != 2 || sites[0].0 != sites[1].0 {
            continue;
        }
        let pointer = sites[0].0.clone();
        let names: BTreeSet<Text> = [flag.clone(), pointer.clone(), other.clone()].into_iter().collect();
        if !pointers.contains(&pointer) || names.len() != 3 || macros.iter().any(|m| macro_names(m).iter().any(|x| names.contains(x))) {
            continue;
        }
        let nl: Vec<&[char]> = names.iter().map(|n| n.as_slice()).collect();
        let p = st(&pointer);
        if !unique_names(part, &nl) || re(&format!(r"(?:\+\+|--|(?<!&)\&(?!&))\s*\(*\s*{p}\b")).search(part.body(), 0).is_some() {
            continue;
        }
        let writes = re(&format!(r"(?<![.>\w]){p}\s*(?:=(?!=)|(?:<<|>>|[+\-*/%&|^])=|\+\+|--)")).find_all(part.body());
        if writes.len() != 1 {
            continue;
        }
        let Some(&(enclosing, _)) = guards.iter().find(|&&(s, e)| s < uses[0].0 && uses[0].0 < tail[1].unwrap() && tail[1].unwrap() < e) else {
            continue;
        };
        if part.opening + 1 + writes[0][1].unwrap() >= enclosing {
            continue;
        }
        let g0 = groups(part, enclosing, uses[0].0)?;
        let g1 = groups(part, enclosing, uses[1].0)?;
        if g0.len() < 2 || g1.len() < 2 || g0.last() == g1.last() {
            continue;
        }
        if !([&g0, &g1]).iter().all(|stack| {
            let t = rstrip(&clean[enclosing..*stack.last().unwrap()]);
            ends(t, "(") || ends(t, "&&") || ends(t, "||")
        }) {
            continue;
        }
        let mut edits: Vec<Edit> = uses.iter().zip(&sites).map(|(r, s)| (r.0, r.0 + s.1, vec![])).collect();
        if edits.iter().any(|&(a, b, _)| source[a..b] != clean[a..b]) {
            continue;
        }
        let mut rep = pointer.clone();
        rep.extend(cs(" != NULL"));
        edits.push((tail[2].unwrap(), tail[3].unwrap(), rep));
        return Some(vec![(cs(FAMILY), edit(source, &edits))]);
    }
    Some(vec![])
}

/// `variants(source, name, rows, header='')`; `rows` are `(marker, target, candidate)` triples.
pub fn variants(source: &[char], name: &[char], rows: &[Row], header: &[char]) -> Option<Vec<(Text, Text)>> {
    let (splice, sink_on) = (witness(rows), sink_witness(rows));
    if !splice && !sink_on {
        return Some(vec![]);
    }
    let Some(part) = view(source, name) else { return Some(vec![]) };
    if re(r"\b(?:asm|__asm|__asm__)\b").search(part.body(), 0).is_some() {
        return Some(vec![]);
    }
    let mut context = blank(header);
    context.push('\n');
    context.extend_from_slice(&part.clean);
    let qualified = qualified_types(&context);
    let mut scalars: BTreeMap<Text, Decl> = BTreeMap::new();
    for d in locals_for(&part) {
        if !qualified.contains(d.type_(&part)) {
            scalars.insert(d.name(&part).to_vec(), d);
        }
    }
    let mut pointers: BTreeSet<Text> = BTreeSet::new();
    let mut begin = part.opening + 1;
    let decl = cs(&format!(r"\s*void\s*\*\s*({IDENT})\s*;"));
    for end in declaration_ends(&part) {
        let seg = &part.clean[begin.min(end)..end];
        if begin <= end {
            if let Some(m) = fullmatch(&[&decl], 0, seg) {
                pointers.insert(grp(seg, &m, 1).unwrap().to_vec());
            }
        }
        begin = end;
    }
    let mut flat: Text = vec![];
    let mut i = 0;
    while i < context.len() {
        if context[i] == '\\' && context.get(i + 1) == Some(&'\n') {
            flat.push(' ');
            i += 2;
        } else {
            flat.push(context[i]);
            i += 1;
        }
    }
    let macros: Vec<Text> = re_m(r"^[ \t]*#\s*(?:define|undef)\s+([^\n]+)")
        .find_all(&flat)
        .iter()
        .map(|m| flat[m[2].unwrap()..m[3].unwrap()].to_vec())
        .collect();
    let null_ok = cs(r"NULL\s+(?:0|\(0\)|\(\s*\(\s*void\s*\*\s*\)\s*0\s*\))\s*");
    if macros.iter().any(|m| re(r"NULL\b").match_at(m, 0).is_some() && fullmatch(&[&null_ok], 0, m).is_none()) {
        return Some(vec![]);
    }
    let mut out = if sink_on { sink(source, &part, &scalars, &pointers, &macros)? } else { vec![] };
    if !splice {
        return Some(out);
    }
    let guard = re(&format!(r"&&\s*\(\s*({IDENT})\s*(&)(?!&)\s*\(\s*({IDENT})\s*!=\s*NULL\s*\)\s*\)"));
    let clean = &part.clean;
    for hit in finditer(&guard, clean, part.opening + 1, part.end) {
        let flag = grp(clean, &hit, 1).unwrap().to_vec();
        let ptr = grp(clean, &hit, 3).unwrap().to_vec();
        let Some(flag_decl) = scalars.get(&flag) else { continue };
        if !pointers.contains(&ptr) {
            continue;
        }
        if !unique_names(&part, &[&flag, &ptr]) || macros.iter().any(|m| macro_names(m).iter().any(|x| x == &flag || x == &ptr)) {
            continue;
        }
        let others: Vec<(usize, usize)> = refs(&part, flag_decl).into_iter().filter(|r| r.0 != hit[2].unwrap()).collect();
        let tail_re = re(&format!(r"\s*=\s*({IDENT})\s*(?:!=|==)\s*NULL\s*[,;)]"));
        if others.is_empty() || others.iter().any(|r| tail_re.match_at(&clean[r.1..], 0).is_none()) {
            continue;
        }
        let pre = re(r"(?:\+\+|--|(?<!&)\&(?!&))\s*\(*\s*$");
        if others.iter().any(|r| pre.search(&clean[..r.0], 0).is_some()) {
            continue;
        }
        let (s2, e2) = (hit[4].unwrap(), hit[5].unwrap());
        if source[s2..e2] == grp(clean, &hit, 2).unwrap()[..] {
            out.push((cs(FAMILY), edit(source, &[(s2, e2, cs("&&"))])));
        }
    }
    out.truncate(4);
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "boolean_guard_operands.variants" => {
            let rows: Vec<Row> = items(a[2])
                .iter()
                .map(|r| {
                    let p = items(r);
                    (text(p[0]), text(p[1]), text(p[2]))
                })
                .collect();
            let header = a.get(3).map_or(vec![], |h| text(h));
            variants(&text(a[0]), &text(a[1]), &rows, &header).map(|v| list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
