//! goto_selector_call_split.py: a call several paths share behind a label, with the argument that differs held in a local,
//! written out on each path. Complete for every argument.
use super::arm_block_support::{arm_chain, brace_pairs, indentation, line_start, statements};
use super::cs;
use super::csource::strip;
use super::integer_repair_support::{view, IDENT, NUMBER};
use super::pattern_repairs::{close, finditer, group, lstrip, re, re_m, slice, slice_from, splice, Edit};
use crate::pyre::Regex;
use crate::scan::py_isspace;
use std::collections::HashMap;

type Text = Vec<char>;

const FAMILY: &str = "goto_selector_call_split";
const STEP: &str = "    ";

/// Why a rewrite stops: `Shape` is the Python `_Shape` (the caller moves on), `Ni` an argument the Python would raise on.
enum E {
    Shape,
    Ni,
}
type R<T> = Result<T, E>;

fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn value_re() -> String {
    format!(r"(?:-?{NUMBER}|{IDENT})")
}
fn ws_only(t: &[char]) -> bool {
    !t.is_empty() && t.iter().all(|&c| py_isspace(c))
}
fn lead_ws(t: &[char]) -> usize {
    t.len() - lstrip(t).len()
}
fn stmts(clean: &[char], lo: usize, hi: usize) -> R<Vec<(usize, usize)>> {
    statements(clean, lo as isize, hi as isize).ok_or(E::Ni)
}
/// `pattern.search(text, pos, endpos)`.
fn search_in(r: &Regex, t: &[char], pos: usize, endpos: usize) -> Option<Vec<Option<usize>>> {
    let t = &t[..endpos.min(t.len())];
    r.search(t, pos)
}

struct Rewrite<'a> {
    source: &'a [char],
    clean: &'a [char],
    pairs: &'a HashMap<usize, usize>,
    var: String,
    jump: Regex,
    jump_full: Regex,
    guard_re: Regex,
    set_re: Regex,
    head: Text,
    tail: Text,
    used: Vec<usize>,
}

impl<'a> Rewrite<'a> {
    fn call(&self, value: &[char]) -> Text {
        let mut t = self.head.clone();
        t.extend_from_slice(value);
        t.extend_from_slice(&self.tail);
        t
    }
    fn jumps(&self, lo: usize, hi: usize) -> bool {
        search_in(&self.jump, self.clean, lo, hi).is_some()
    }
    fn is_jump(&self, span: (usize, usize)) -> bool {
        self.jump_full.match_at(slice(self.clean, span.0, span.1), 0).is_some()
    }

    /// `_Rewrite.block(spans, indent)`.
    fn block(&mut self, spans: &[(usize, usize)], indent: &str) -> R<Vec<String>> {
        let mut out: Vec<String> = vec![];
        for (index, &(start, end)) in spans.iter().enumerate() {
            if !self.jumps(start, end) {
                let found = self.set_re.match_at(slice(self.clean, start, end), 0);
                if let Some(f) = found {
                    let last = spans[spans.len() - 1];
                    if st(group(slice(self.clean, start, end), &f, 1)) == self.var && index + 2 == spans.len() && self.is_jump(last) {
                        self.used.push(start + f[2].unwrap());
                        self.used.push(last.0);
                        let value = slice(self.source, start + f[4].unwrap(), start + f[5].unwrap()).to_vec();
                        out.push(format!("{indent}{}", st(&self.call(&value))));
                        return Ok(out);
                    }
                }
                out.push(format!("{indent}{}", st(strip(slice(self.source, start, end)))));
                continue;
            }
            let (guard, blocks) = self.guard(start, end)?;
            let last = index == spans.len() - 1;
            if blocks.len() == 1 && !last {
                let inner = stmts(self.clean, blocks[0].0 + 1, blocks[0].1)?;
                if inner.len() < 2 || !self.is_jump(inner[inner.len() - 1]) {
                    return Err(E::Shape);
                }
                if inner[..inner.len() - 1].iter().any(|&(a, b)| self.jumps(a, b)) {
                    return Err(E::Shape);
                }
                let rest = &spans[index + 1..];
                out.push(format!("{indent}{} {{", st(&guard)));
                let deeper = format!("{indent}{STEP}");
                out.extend(self.block(&inner, &deeper)?);
                let chained = rest.len() == 1 && self.guard_re.match_at(self.clean, rest[0].0).is_some();
                let other = self.block(rest, if chained { indent } else { &deeper })?;
                if chained && self.jumps(rest[0].0, rest[0].1) {
                    out.push(format!("{indent}}} else {}", st(lstrip(&cs(&other[0])))));
                    out.extend(other[1..].iter().cloned());
                } else if chained {
                    out.push(format!("{indent}}} else {}", st(lstrip(&cs(&other[0])))));
                } else {
                    out.push(format!("{indent}}} else {{"));
                    out.extend(other);
                    out.push(format!("{indent}}}"));
                }
                return Ok(out);
            }
            if !last {
                return Err(E::Shape);
            }
            out.push(format!("{indent}{} {{", st(&guard)));
            let deeper = format!("{indent}{STEP}");
            let first = stmts(self.clean, blocks[0].0 + 1, blocks[0].1)?;
            out.extend(self.block(&first, &deeper)?);
            if blocks.len() == 2 {
                out.push(format!("{indent}}} else {{"));
                let second = stmts(self.clean, blocks[1].0 + 1, blocks[1].1)?;
                out.extend(self.block(&second, &deeper)?);
            }
            out.push(format!("{indent}}}"));
        }
        Ok(out)
    }

    /// `_Rewrite.guard(start, end)`.
    fn guard(&self, start: usize, end: usize) -> R<(Text, Vec<(usize, usize)>)> {
        let clean = self.clean;
        let found = self.guard_re.match_at(clean, start).ok_or(E::Shape)?;
        let paren = close(clean, found[1].unwrap() - 1, '(', ')').ok_or(E::Shape)?;
        let at = paren + lead_ws(slice_from(clean, paren));
        let Some(&at_close) = self.pairs.get(&at) else { return Err(E::Shape) };
        let mut blocks = vec![(at, at_close)];
        let tail = slice(clean, at_close + 1, end);
        if !strip(tail).is_empty() {
            let other = re(r"\s*else\s*(?=\{)").match_at(tail, 0).ok_or(E::Shape)?;
            let opening = at_close + 1 + other[1].unwrap();
            if self.pairs.get(&opening) != Some(&(end - 1)) {
                return Err(E::Shape);
            }
            blocks.push((opening, end - 1));
        }
        Ok((slice(self.source, start, paren).to_vec(), blocks))
    }
}

fn sorted_edit(source: &[char], mut edits: Vec<Edit>) -> Text {
    edits.sort();
    edits.reverse();
    splice(source.to_vec(), &edits)
}

fn children(source: &[char], name: &[char]) -> R<Vec<Text>> {
    let mut out = vec![];
    let Some(part) = view(source, name) else { return Ok(out) };
    if !st(part.body()).contains("goto") {
        return Ok(out);
    }
    let clean = &part.clean;
    let Some(pairs_list) = brace_pairs(clean, part.opening as isize, part.end as isize).ok_or(E::Ni)? else { return Ok(out) };
    if pairs_list.is_empty() {
        return Ok(out);
    }
    let pairs: HashMap<usize, usize> = pairs_list.iter().copied().collect();
    let by_close: HashMap<usize, usize> = pairs_list.iter().map(|&(o, c)| (c, o)).collect();
    let labelled = re(&format!(
        r"(?<![\w.>])({IDENT})\s*=\s*({})\s*;\s*({IDENT})\s*:(?!:)\s*({IDENT})\s*\(",
        value_re()
    ));
    for hit in finditer(&labelled, clean, part.opening, part.end) {
        let var = st(group(clean, &hit, 1));
        let label = st(group(clean, &hit, 3));
        let Some(paren) = close(clean, hit[1].unwrap() - 1, '(', ')') else { continue };
        let Some(stop) = re(r"\s*;\s*(?=\})").match_at(slice_from(clean, paren), 0) else { continue };
        let closing = paren + stop[1].unwrap();
        let Some(chain) = arm_chain(clean, &by_close, closing) else { continue };
        if !(chain[chain.len() - 1].0 < hit[0].unwrap()) {
            continue;
        }
        let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
        if pairs.iter().any(|(&opening, &end)| chain[chain.len() - 1].0 < opening && opening < hs && hs < end) {
            continue;
        }
        let arguments = slice(clean, he, paren - 1);
        let uses = re(&format!(r"(?<![\w.>]){var}\b")).find_all(arguments);
        if uses.len() != 1 || re(&format!(r"(?:\A|,)\s*{var}\s*(?:,|\Z)")).search(arguments, 0).is_none() {
            continue;
        }
        let at = he + uses[0][0].unwrap();
        let head = slice(source, hit[8].unwrap(), at).to_vec();
        let mut tail = slice(source, at + var.chars().count(), paren).to_vec();
        tail.push(';');
        let mut rw = Rewrite {
            source,
            clean,
            pairs: &pairs,
            var: var.clone(),
            jump: re(&format!(r"\bgoto\s+{label}\s*;")),
            jump_full: re(&format!(r"(?:\bgoto\s+{label}\s*;)\Z")),
            guard_re: re(r"if\s*\("),
            set_re: re(&format!(r"({IDENT})\s*=\s*({})\s*;\Z", value_re())),
            head,
            tail,
            used: vec![],
        };
        let mut edits: Vec<Edit> = vec![];
        let mut shape = false;
        for &(opening, end) in &chain[..chain.len() - 1] {
            if !rw.jumps(opening, end) {
                continue;
            }
            let ls = line_start(source, end as isize).ok_or(E::Ni)?;
            let indent: String = if ws_only(slice(source, ls, end)) { st(&indentation(source, end as isize).ok_or(E::Ni)?) } else { String::new() };
            let spans = stmts(clean, opening + 1, end)?;
            match rw.block(&spans, &format!("{indent}{STEP}")) {
                Ok(body) => edits.push((opening + 1, end, cs(&format!("\n{}\n{indent}", body.join("\n"))))),
                Err(E::Shape) => {
                    shape = true;
                    break;
                }
                Err(E::Ni) => return Err(E::Ni),
            }
        }
        if shape {
            continue;
        }
        let jumps: Vec<usize> = finditer(&rw.jump, clean, part.opening, part.end).iter().map(|m| m[0].unwrap()).collect();
        let mut goto_used: Vec<usize> = rw.used.iter().copied().filter(|&a| slice_from(clean, a).starts_with(&cs("goto"))).collect();
        goto_used.sort();
        if jumps.is_empty() || goto_used != jumps {
            continue;
        }
        let semi = slice_from(clean, paren).iter().position(|&c| c == ';').ok_or(E::Ni)?;
        let value = slice(source, hit[4].unwrap(), hit[5].unwrap());
        edits.push((hs, paren + 1 + semi, rw.call(value)));
        let mut known: Vec<usize> = rw.used.clone();
        known.push(hit[2].unwrap());
        known.push(at);
        let others: Vec<usize> = re(&format!(r"(?<![\w.>]){var}\b"))
            .find_all(slice(clean, 0, part.end))
            .iter()
            .map(|m| m[0].unwrap())
            .filter(|&s| s >= part.opening && !known.contains(&s))
            .collect();
        if others.len() != 1 {
            continue;
        }
        let Some(declared) = re_m(&format!(r"^[ \t]*{IDENT}(?:\s+{IDENT})*\s+{var}\s*;[ \t]*\n")).search(clean, part.opening) else { continue };
        if !(declared[0].unwrap() <= others[0] && others[0] < declared[1].unwrap()) {
            continue;
        }
        edits.push((declared[0].unwrap(), declared[1].unwrap(), vec![]));
        out.push(sorted_edit(source, edits));
    }
    Ok(out)
}

fn returns(source: &[char], name: &[char]) -> R<Vec<Text>> {
    let mut out = vec![];
    let Some(part) = view(source, name) else { return Ok(out) };
    if !st(part.body()).contains("goto") {
        return Ok(out);
    }
    let clean = &part.clean;
    if re(&format!(r"\bvoid\s+{}\s*\(", st(name))).search(clean, 0).is_none() {
        return Ok(out);
    }
    let labelled = re(&format!(
        r"(?<![\w.>])({IDENT})\s*=\s*({})\s*;\s*({IDENT})\s*:(?!:)\s*({IDENT})\s*\(",
        value_re()
    ));
    for hit in finditer(&labelled, clean, part.opening, part.end) {
        let var = st(group(clean, &hit, 1));
        let label = st(group(clean, &hit, 3));
        let Some(paren) = close(clean, hit[1].unwrap() - 1, '(', ')') else { continue };
        let Some(stop) = re(r"\s*;").match_at(clean, paren) else { continue };
        let after = slice(clean, stop[1].unwrap(), part.end);
        if after.iter().any(|c| !" \t\n}".contains(*c)) {
            continue;
        }
        let he = hit[1].unwrap();
        let args = slice(clean, he, paren - 1);
        let uses = re(&format!(r"(?<![\w.>]){var}\b")).find_all(args);
        if uses.len() != 1 || re(&format!(r"(?:\A|,)\s*{var}\s*(?:,|\Z)")).search(args, 0).is_none() {
            continue;
        }
        let at = he + uses[0][0].unwrap();
        let head = slice(source, hit[8].unwrap(), at).to_vec();
        let tail = slice(source, at + var.chars().count(), stop[1].unwrap()).to_vec();
        let upto = slice(clean, 0, part.end);
        let jumps = re(&format!(r"\bgoto\s+{label}\s*;")).find_all(upto);
        let paths = re(&format!(
            r"(?<=[;{{}}:])(\s*)(?<![\w.>]){var}\s*=\s*({})\s*;\s*goto\s+{label}\s*;",
            value_re()
        ))
        .find_all(upto);
        if jumps.is_empty() || jumps.len() != paths.len() {
            continue;
        }
        let declared = re_m(&format!(r"^[ \t]*{IDENT}(?:\s+{IDENT})*\s+{var}\s*;[ \t]*\n")).search(clean, part.opening);
        let mentions = re(&format!(r"(?<![\w.>]){var}\b")).find_all(slice(clean, part.opening, part.end));
        let Some(declared) = declared else { continue };
        if mentions.len() != paths.len() + 3 {
            continue;
        }
        let mut first = head.clone();
        first.extend_from_slice(group(clean, &hit, 2));
        first.extend_from_slice(&tail);
        let mut edits: Vec<Edit> = vec![(declared[0].unwrap(), declared[1].unwrap(), vec![]), (hit[0].unwrap(), stop[1].unwrap(), first)];
        for path in &paths {
            let start = path[3].unwrap();
            let ls = line_start(source, start as isize).ok_or(E::Ni)?;
            let ind = slice(source, ls, start);
            let indent = if ws_only(ind) { st(ind) } else { String::new() };
            let mut t = head.clone();
            t.extend_from_slice(group(clean, path, 2));
            t.extend_from_slice(&tail);
            t.extend(cs(&format!("\n{indent}return;")));
            edits.push((start, path[1].unwrap(), t));
        }
        out.push(sorted_edit(source, edits));
    }
    Ok(out)
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let mut all = children(source, name).ok()?;
    all.extend(returns(source, name).ok()?);
    let mut seen: Vec<Text> = vec![];
    for c in all {
        if !seen.contains(&c) {
            seen.push(c);
        }
    }
    Some(seen.into_iter().filter(|c| c != source).map(|c| (FAMILY.to_string(), c)).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "goto_selector_call_split.variants" => {
            let r = variants(&text(a[0]), &text(a[1]))?;
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
