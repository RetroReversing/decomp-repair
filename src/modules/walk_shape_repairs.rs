//! walk_shape_repairs.py: source shapes of a list walk that logs what it did (a chunk cache), found by matching one by hand.
//! Public Python-named functions: `element_pointer_inline`, `condition_capture`, `value_reuse_before_branch`,
//! `arm_scoped_scratch`, `reassociation_temp`, `arm_handle_copy`, `store_run_move`, `chain`, `variants`. The kernel
//! `_scan.enclosing_open` (same answers as its Python loop) is the Python loop here. Sets Python iterates in hash order
//! (the pointers of one rewrite) are visited in order of appearance; their effects do not interact.
use super::csource::{sub, sub_with, unbraced_body};
use super::integer_repair_support::{edit, view, View, IDENT};
use super::local_inline_repairs::volatile_read;
use super::pattern_repairs::{close, close_paren, finditer, group, re, re_m, rstrip, slice, slice_from};
use super::wave24a_util::{esc, fullmatch, st};
use crate::pyre::{Regex, DOTALL};
use crate::scan::py_isspace;
use std::collections::BTreeSet;

type Text = Vec<char>;
type E = (usize, usize, Text);
type Out = Vec<(&'static str, Text)>;

const F_POINTER: &str = "element_pointer_inline";
const F_CAPTURE: &str = "condition_capture";
const F_REUSE: &str = "value_reuse_before_branch";
const F_SCOPED: &str = "arm_scoped_scratch";
const F_REASSOC: &str = "reassociation_temp";
const F_MOVE: &str = "store_run_move";
const F_HANDLE: &str = "arm_handle_copy";
const F_CHAIN: &str = "walk_shape_chain";
const LIMIT: usize = 200;
const WINDOW: usize = 5;
const SCALAR: &str = r"(?:unsigned\s+(?:char|short|int)|signed\s+(?:char|short|int)|[su](?:8|16|32)|char|short|int)";

fn ch(s: &str) -> Text {
    s.chars().collect()
}
fn field() -> String {
    format!(r"{IDENT}(?:\s*(?:->|\.)\s*{IDENT})+")
}

fn lstrip_ws(t: &[char]) -> &[char] {
    let mut a = 0;
    while a < t.len() && py_isspace(t[a]) {
        a += 1;
    }
    &t[a..]
}
fn strip_ws(t: &[char]) -> &[char] {
    rstrip(lstrip_ws(t))
}
fn ft(t: &[char], from: usize) -> &[char] {
    slice_from(t, from)
}

fn usable(source: &[char], name: &[char]) -> Option<View> {
    let part = view(source, name)?;
    if re_m(r"\b(?:asm|__asm__|goto|setjmp|longjmp|switch)\b|^\s*#").search(part.body(), 0).is_some() {
        return None;
    }
    Some(part)
}

fn block_end(clean: &[char], opening: usize) -> Option<usize> {
    close(clean, opening, '{', '}')
}

/// `_enclosing_block(clean, position, part)`: `(opening, end)`; `end` is `None` when the block never closes.
fn enclosing_block(clean: &[char], position: usize, part: &View) -> (usize, Option<usize>) {
    let mut depth = 0i64;
    let mut pos = position as isize - 1;
    while pos > part.opening as isize {
        let c = clean[pos as usize];
        if c == '}' {
            depth += 1;
        } else if c == '{' {
            if depth == 0 {
                return (pos as usize, block_end(clean, pos as usize));
            }
            depth -= 1;
        }
        pos -= 1;
    }
    (part.opening, Some(part.end))
}

/// `clean[a:end]` where `end` may be `None` (to the end of the text).
fn upto(t: &[char], a: usize, end: Option<usize>) -> &[char] {
    slice(t, a, end.unwrap_or(t.len()))
}

/// `_locals(part)`: name -> type text, in insertion order.
fn locals_of(part: &View) -> Vec<(String, String)> {
    let mut found: Vec<(String, String)> = vec![];
    let pat = re_m(&format!(
        r"(?:(?<=[;{{}}])|^)\s*((?:const\s+)?(?:{SCALAR}|{IDENT})(?:\s*\*)*)\s+(\*?\s*{IDENT}(?:\s*,\s*\*?\s*{IDENT})*)\s*;"
    ));
    let region = slice(&part.clean, part.opening + 1, part.end);
    let skipw = re(r"(?:return|else|goto|break|continue|case|do)\b");
    for hit in finditer(&pat, region, 0, usize::MAX) {
        let g1 = group(region, &hit, 1);
        if skipw.match_at(g1, 0).is_some() {
            continue;
        }
        let g1s = st(strip_ws(g1));
        for item in group(region, &hit, 2).split(|&c| c == ',') {
            let item = strip_ws(item);
            let star = item.first() == Some(&'*');
            let mut a = 0;
            while a < item.len() && item[a] == '*' {
                a += 1;
            }
            let nm = st(strip_ws(&item[a..]));
            let ty = format!("{}{}", g1s, if star && !g1s.ends_with('*') { " *" } else { "" });
            if let Some(x) = found.iter_mut().find(|x| x.0 == nm) {
                x.1 = ty;
            } else {
                found.push((nm, ty));
            }
        }
    }
    found
}

fn type_of<'a>(types: &'a [(String, String)], n: &str) -> Option<&'a String> {
    types.iter().find(|x| x.0 == n).map(|x| &x.1)
}

fn declarations_end(part: &View, position: Option<usize>) -> usize {
    let clean = &part.clean;
    let mut position = position.unwrap_or(part.opening + 1);
    let pattern = re(&format!(
        r"\s*(?:const\s+)?(?:struct\s+|union\s+)?(?:{SCALAR}|{IDENT})(?:[\s*]+)(?:\*?\s*{IDENT}(?:\[[^\];]*\])*\s*,?\s*)+;"
    ));
    let kw = re(r"\s*(?:return|else|goto|break|continue|case|do)\b");
    loop {
        let m = pattern.match_at(clean, position);
        match m {
            Some(m) if kw.match_at(slice(clean, position, position + 12), 0).is_none() => position = m[1].unwrap(),
            _ => return position,
        }
    }
}

fn decl(type_text: &str, name: &str) -> String {
    if type_text.ends_with('*') { format!("{type_text}{name};") } else { format!("{type_text} {name};") }
}

fn free_name(body: &[char], stem: &str) -> Option<String> {
    for suffix in ["", "2", "3", "4", "5", "6"] {
        if re(&format!(r"\b{stem}{suffix}\b")).search(body, 0).is_none() {
            return Some(format!("{stem}{suffix}"));
        }
    }
    None
}

fn writes(text: &[char], name: &[char]) -> bool {
    let n = esc(name);
    re(&format!(
        r"(?<![\w.>]){n}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)|(?:\+\+|--)\s*{n}\b|(?<![\w.>]){n}\s*(?:\+\+|--)|(?&)\s*{n}\b"
    ))
    .search(text, 0)
    .is_some()
}

fn mentions(text: &[char], name: &[char]) -> Option<Vec<Option<usize>>> {
    re(&format!(r"(?<![\w.>])(?<!->){}\b", esc(name))).search(text, 0)
}

fn indent_of(source: &[char], position: usize) -> Text {
    let line = source[..position].iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1);
    let t = &source[line..position];
    let n = t.iter().take_while(|&&c| c == ' ' || c == '\t').count();
    t[..n].to_vec()
}

fn idents_of(t: &[char]) -> Vec<Text> {
    re(IDENT).find_all(t).iter().map(|m| t[m[0].unwrap()..m[1].unwrap()].to_vec()).collect()
}

fn mentioned_outside(clean: &[char], part: &View, name: &[char], spans: &[(usize, usize)]) -> bool {
    let region = slice(clean, part.opening + 1, part.end);
    let pat = re(&format!(r"(?<![\w.>])(?<!->){}\b", esc(name)));
    for m in finditer(&pat, region, 0, usize::MAX) {
        let position = part.opening + 1 + m[0].unwrap();
        if spans.iter().any(|&(a, b)| a <= position && position < b) {
            continue;
        }
        let before = rstrip(&clean[..position]);
        let after = lstrip_ws(ft(clean, position + name.len()));
        if after.first() == Some(&';')
            && re(r"[\w*]\s*\*?\s*$").search(before, 0).is_some()
            && re(r"(?:^|[;{}])\s*[A-Za-z_][\w\s*]*$").search(before, 0).is_some()
        {
            continue;
        }
        return true;
    }
    false
}

struct Site {
    start: usize,
    end: usize,
    pointer: Text,
    array: Text,
    index: Text,
    uses: Vec<Vec<Option<usize>>>, // matches within `tail` (relative to `end`)
    tail: Text,
}

fn element_pointer_inline(source: &[char], name: &[char]) -> Out {
    let Some(part) = usable(source, name) else { return vec![] };
    let clean = &part.clean;
    let assign = re_m(&format!(r"(?:(?<=[;{{}}])|^)(\s*)({IDENT})\s*=\s*&\s*({IDENT})\s*\[([^\[\];]+)\]\s*;"));
    let mut sites: Vec<Site> = vec![];
    for hit in finditer(&assign, clean, part.opening + 1, part.end) {
        let pointer = group(clean, &hit, 2).to_vec();
        let array = group(clean, &hit, 3).to_vec();
        let index = strip_ws(group(clean, &hit, 4)).to_vec();
        let (_, be) = enclosing_block(clean, hit[0].unwrap(), &part);
        let tail = upto(clean, hit[1].unwrap(), be).to_vec();
        let pe = esc(&pointer);
        let uses = re(&format!(r"(?<![\w.>]){pe}\s*->\s*({IDENT})")).find_all(&tail);
        if uses.len() < 2 {
            continue;
        }
        let last = uses.last().unwrap()[1].unwrap();
        let span = &tail[..last];
        if re(&format!(r"(?<![\w.>]){pe}\b")).find_all(span).len() != uses.len() {
            continue;
        }
        let stripped = sub(&re(r"\[[^\[\]]*\]"), span, &[]);
        if re(r"\w\s*\(").search(&stripped, 0).is_some() && re(&format!(r"{IDENT}\s*\(")).search(span, 0).is_some() {
            continue;
        }
        let mut names: Vec<Text> = idents_of(&index);
        if !names.contains(&array) {
            names.push(array.clone());
        }
        if names.iter().any(|n| writes(span, n)) {
            continue;
        }
        sites.push(Site { start: hit[0].unwrap(), end: hit[1].unwrap(), pointer, array, index, uses, tail });
    }
    let spans: Vec<(usize, usize)> = sites.iter().map(|s| (s.start, s.end + s.uses.last().unwrap()[1].unwrap())).collect();
    sites.retain(|s| !mentioned_outside(clean, &part, &s.pointer, &spans));
    if sites.is_empty() {
        return vec![];
    }
    let rewrite = |chosen: &[&Site]| -> Text {
        let mut edits: Vec<E> = vec![];
        for s in chosen {
            edits.push((s.start, s.end, vec![]));
            for u in &s.uses {
                let start = s.end + u[0].unwrap();
                let mut t = s.array.clone();
                t.push('[');
                t.extend_from_slice(&s.index);
                t.extend(ch("]."));
                t.extend_from_slice(group(&s.tail, u, 1));
                edits.push((start, s.end + u[1].unwrap(), t));
            }
        }
        let mut text = edit(source, &edits);
        let mut ptrs: Vec<&Text> = vec![];
        for s in chosen {
            if !ptrs.contains(&&s.pointer) {
                ptrs.push(&s.pointer);
            }
        }
        for pointer in ptrs {
            let Some(fresh) = view(&text, name) else { continue };
            let pe = esc(pointer);
            let region = slice(&text, fresh.opening, fresh.end).to_vec();
            let Some(d) = re_m(&format!(r"^[ \t]*[A-Za-z_][\w\s*]*?\*?\s*\b{pe}\s*;[ \t]*\n")).search(&region, 0) else { continue };
            let rest_full = slice(&fresh.clean, fresh.opening, fresh.end);
            let mut rest = rest_full[..d[0].unwrap().min(rest_full.len())].to_vec();
            rest.extend_from_slice(ft(rest_full, d[1].unwrap()));
            if mentions(&rest, pointer).is_none() {
                let mut t = text[..fresh.opening + d[0].unwrap()].to_vec();
                t.extend_from_slice(ft(&text, fresh.opening + d[1].unwrap()));
                text = t;
            }
        }
        text
    };
    let all: Vec<&Site> = sites.iter().collect();
    let mut result: Out = vec![(F_POINTER, rewrite(&all))];
    if sites.len() > 1 {
        for s in sites.iter().take(2) {
            result.push((F_POINTER, rewrite(&[s])));
        }
    }
    result
}

fn condition_capture(source: &[char], name: &[char]) -> Out {
    let Some(part) = usable(source, name) else { return vec![] };
    let clean = &part.clean;
    let mut result: Out = vec![];
    let region = slice(clean, part.opening + 1, part.end);
    let brace_re = re(r"\s*\{\s*");
    let copy_re = re(&format!(r"({IDENT})\s*=\s*({})\s*;\s*", field()));
    for hit in finditer(&re(r"\bif\s*\("), region, 0, usize::MAX) {
        let paren = part.opening + 1 + hit[1].unwrap() - 1;
        let Some(end) = close_paren(clean, paren).filter(|&e| e != 0) else { continue };
        let condition = slice(clean, paren + 1, end - 1);
        let Some(brace) = brace_re.match_at(ft(clean, end), 0) else { continue };
        let after_brace = ft(clean, end + brace[1].unwrap());
        let Some(copy) = copy_re.match_at(after_brace, 0) else { continue };
        let local = group(after_brace, &copy, 1).to_vec();
        let value: Text = group(after_brace, &copy, 2).iter().copied().filter(|&c| !py_isspace(c)).collect();
        if re(r"\|\||\?|[^=!<>]=(?!=)|\+\+|--").search(condition, 0).is_some() || re(&format!(r"\b{IDENT}\s*\(")).search(condition, 0).is_some() {
            continue;
        }
        if mentions(condition, &local).is_some() {
            continue;
        }
        // `re.split(r'(->|\.)', value)` without the empty pieces
        let mut pieces: Vec<Text> = vec![];
        let mut cur: Text = vec![];
        let mut i = 0;
        while i < value.len() {
            if value[i] == '-' && value.get(i + 1) == Some(&'>') {
                pieces.push(std::mem::take(&mut cur));
                pieces.push(ch("->"));
                i += 2;
            } else if value[i] == '.' {
                pieces.push(std::mem::take(&mut cur));
                pieces.push(ch("."));
                i += 1;
            } else {
                cur.push(value[i]);
                i += 1;
            }
        }
        pieces.push(cur);
        let pat: String = pieces.iter().filter(|p| !p.is_empty()).map(|p| esc(p)).collect::<Vec<_>>().join(r"\s*");
        let pattern = re(&pat);
        let tail_re = re(r"\s*(?:->|\.|\w)");
        let spots: Vec<Vec<Option<usize>>> = pattern
            .find_all(condition)
            .into_iter()
            .filter(|m| tail_re.match_at(ft(condition, m[1].unwrap()), 0).is_none())
            .collect();
        if spots.is_empty() {
            continue;
        }
        let mut edits: Vec<E> = vec![];
        for (number, spot) in spots.iter().enumerate() {
            let rep = if number == 0 { ch(&format!("({} = {})", st(&local), st(&value))) } else { local.clone() };
            edits.push((paren + 1 + spot[0].unwrap(), paren + 1 + spot[1].unwrap(), rep));
        }
        let copy_start = end + brace[1].unwrap();
        edits.push((copy_start, copy_start + copy[1].unwrap(), vec![]));
        result.push((F_CAPTURE, edit(source, &edits)));
    }
    result
}

struct Stmt {
    start: usize,
    end: usize,
    target: Text,
    a: usize,
    b: usize,
}

fn statement(clean: &[char], position: usize) -> Option<Stmt> {
    let tail = ft(clean, position);
    let m = re(&format!(r"\s*(\{{\s*)?({IDENT})\s*=\s*([^;{{}}]+);(\s*\}})?")).match_at(tail, 0)?;
    let g1 = m[2].is_some() && m[3] != m[2];
    let g4 = m[8].is_some() && m[9] != m[8];
    if g1 != g4 {
        return None;
    }
    Some(Stmt { start: position, end: position + m[1].unwrap(), target: group(tail, &m, 2).to_vec(), a: position + m[6].unwrap(), b: position + m[7].unwrap() })
}

fn value_reuse_before_branch(source: &[char], name: &[char]) -> Out {
    let Some(part) = usable(source, name) else { return vec![] };
    let clean = &part.clean;
    let mut result: Out = vec![];
    let region = slice(clean, part.opening + 1, part.end);
    for hit in finditer(&re_m(r"(?:(?<=[;{}])|^)\s*(if)\s*\("), region, 0, usize::MAX) {
        let start = part.opening + 1 + hit[2].unwrap();
        let paren = part.opening + 1 + hit[1].unwrap() - 1;
        let Some(end) = close_paren(clean, paren).filter(|&e| e != 0) else { continue };
        let Some(then) = statement(clean, end) else { continue };
        let Some(otherwise) = re(r"\s*else\b").match_at(ft(clean, then.end), 0) else { continue };
        let Some(other) = statement(clean, then.end + otherwise[1].unwrap()) else { continue };
        if other.target != then.target {
            continue;
        }
        let variable = then.target.clone();
        let condition = slice(clean, paren + 1, end - 1);
        if mentions(condition, &variable).is_some() || re(r"\|\||&&|\?|\+\+|--|[^=!<>]=(?!=)").search(condition, 0).is_some() {
            continue;
        }
        let mut found: Option<Regex> = None;
        let sum_re = re(&format!(r"(?<![\w.>])({IDENT})\s*([-+])\s*({IDENT})\b(?!\s*(?:->|\.|\())"));
        for s in finditer(&sum_re, condition, 0, usize::MAX) {
            let (g1, g2, g3) = (group(condition, &s, 1), group(condition, &s, 2), group(condition, &s, 3));
            if g1 == variable.as_slice() || g3 == variable.as_slice() {
                continue;
            }
            let shape = re(&format!(r"(?<![\w.>]){}\s*{}\s*{}\b", esc(g1), esc(g2), esc(g3)));
            if shape.search(slice(clean, other.a, other.b), 0).is_some() {
                found = Some(shape);
                break;
            }
        }
        let Some(shape) = found else { continue };
        // the matched sum text of the first hit
        let mut edits: Vec<E> = vec![];
        for m in shape.find_all(condition) {
            edits.push((paren + 1 + m[0].unwrap(), paren + 1 + m[1].unwrap(), variable.clone()));
        }
        for (a, b) in [(then.a, then.b), (other.a, other.b)] {
            for m in shape.find_all(slice(clean, a, b)) {
                edits.push((a + m[0].unwrap(), a + m[1].unwrap(), variable.clone()));
            }
        }
        // `sum_[0]` is the text of the sum that decided `shape`: recompute it the same way
        let mut expr_text: Text = vec![];
        for s in finditer(&sum_re, condition, 0, usize::MAX) {
            let (g1, g2, g3) = (group(condition, &s, 1), group(condition, &s, 2), group(condition, &s, 3));
            if g1 == variable.as_slice() || g3 == variable.as_slice() {
                continue;
            }
            let sh = re(&format!(r"(?<![\w.>]){}\s*{}\s*{}\b", esc(g1), esc(g2), esc(g3)));
            if sh.search(slice(clean, other.a, other.b), 0).is_some() {
                expr_text = condition[s[0].unwrap()..s[1].unwrap()].to_vec();
                break;
            }
        }
        let expression = strip_ws(&sub(&re(r"\s+"), &expr_text, &[' '])).to_vec();
        let mut ins = variable.clone();
        ins.extend(ch(" = "));
        ins.extend(expression);
        ins.extend(ch(";\n"));
        ins.extend(indent_of(source, start));
        edits.push((start, start, ins));
        result.push((F_REUSE, edit(source, &edits)));
    }
    result
}

fn is_scalar_type(t: &str) -> bool {
    fullmatch(SCALAR, &ch(t)).is_some()
}

fn arm_scoped_scratch(source: &[char], name: &[char]) -> Out {
    let Some(part) = usable(source, name) else { return vec![] };
    let clean = &part.clean;
    let types = locals_of(&part);
    let mut top: Vec<String> = types.iter().map(|x| x.0.clone()).collect();
    top.sort();
    top.dedup();
    let mut by_variable: Vec<(String, Vec<(usize, String)>)> = vec![];
    let region = slice(clean, part.opening + 1, part.end);
    let arm_re = re(r"(?:\bif\s*\([^{};]*\)|\belse(?:\s+if\s*\([^{};]*\))?)\s*\{");
    let chained_re = re(r"\belse\s*(?:if\s*\([^{};]*\))?\s*\{$");
    let decl_re = re(&format!(r"\s*(?:{SCALAR}|\w+\s*\*)\s+\w"));
    let more_re = re(r"\s*else\b(?:\s+if\s*\([^{};]*\))?\s*\{");
    for arm in finditer(&arm_re, region, 0, usize::MAX) {
        let opening = part.opening + 1 + arm[1].unwrap() - 1;
        let Some(end) = block_end(clean, opening).filter(|&e| e != 0) else { continue };
        let inner = slice(clean, opening + 1, end - 1);
        let before = slice(clean, part.opening + 1, opening);
        let mut b2 = rstrip(before).to_vec();
        b2.extend(ch(" {"));
        let chained = chained_re.search(&b2, 0).is_some() || re(r"\s*else\b").match_at(ft(clean, end), 0).is_some();
        if !chained {
            continue;
        }
        if decl_re.match_at(inner, 0).is_some() {
            continue;
        }
        let mut chain_end = end;
        loop {
            let Some(more) = more_re.match_at(ft(clean, chain_end), 0) else { break };
            chain_end = block_end(clean, chain_end + more[1].unwrap() - 1).filter(|&e| e != 0).unwrap_or(chain_end);
            if chain_end == end {
                break;
            }
        }
        for variable in &top {
            let ty = type_of(&types, variable).unwrap();
            if !is_scalar_type(ty) {
                continue;
            }
            let vc = ch(variable);
            let ve = esc(&vc);
            let Some(first) = mentions(inner, &vc) else { continue };
            let rest = &inner[first[0].unwrap()..];
            if re(&format!(r"{ve}\s*=(?!=)")).match_at(rest, 0).is_none() {
                continue;
            }
            let Some(assignment) = re(&format!(r"{ve}\s*=\s*([^;]*);")).match_at(rest, 0) else { continue };
            if mentions(group(rest, &assignment, 1), &vc).is_some() {
                continue;
            }
            if mentions(slice(clean, part.opening + 1, opening), &vc).is_none() && mentions(slice(clean, chain_end, part.end), &vc).is_none() {
                continue;
            }
            let after = slice(clean, chain_end, part.end);
            let mut read = false;
            let eq = re(r"\s*=(?!=)");
            for m in finditer(&re(&format!(r"(?<![\w.>])(?<!->){ve}\b")), after, 0, usize::MAX) {
                if eq.match_at(ft(after, m[1].unwrap()), 0).is_none() {
                    read = true;
                    break;
                }
            }
            if read {
                continue;
            }
            let lead = inner.len() - lstrip_ws(inner).len();
            let ind = st(&indent_of(source, opening + 1 + lead));
            let d = format!("\n{}{}", ind, decl(ty, variable));
            if let Some(x) = by_variable.iter_mut().find(|x| &x.0 == variable) {
                x.1.push((opening + 1, d));
            } else {
                by_variable.push((variable.clone(), vec![(opening + 1, d)]));
            }
        }
    }
    let mut result: Out = vec![];
    for (_, edits) in &by_variable {
        for (position, d) in edits {
            let mut t = source[..(*position).min(source.len())].to_vec();
            t.extend(ch(d));
            t.extend_from_slice(ft(source, *position));
            result.push((F_SCOPED, t));
        }
        if edits.len() > 1 {
            let es: Vec<E> = edits.iter().map(|(p, d)| (*p, *p, ch(d))).collect();
            result.push((F_SCOPED, edit(source, &es)));
        }
    }
    result
}

fn reassociation_temp(source: &[char], name: &[char]) -> Out {
    let Some(part) = usable(source, name) else { return vec![] };
    let clean = &part.clean;
    let types = locals_of(&part);
    let mut result: Out = vec![];
    let region = slice(clean, part.opening + 1, part.end);
    let patterns: [(String, bool); 2] = [
        (format!(r"(?:(?<=[;{{}}])|^)([ \t]*)({IDENT})\s*=\s*({IDENT})\s*-\s*(0[xX][0-9a-fA-F]+|\d+)\s*\+\s*({IDENT})\s*;"), true),
        (format!(r"(?:(?<=[;{{}}])|^)([ \t]*)({IDENT})\s*-=\s*({IDENT})\s*-\s*(0[xX][0-9a-fA-F]+|\d+)\s*;"), false),
    ];
    for (pattern, first_form) in &patterns {
        for hit in finditer(&re_m(pattern), region, 0, usize::MAX) {
            let start = part.opening + 1 + hit[0].unwrap();
            let target = st(group(region, &hit, 2));
            let Some(ty) = type_of(&types, &target) else { continue };
            if !is_scalar_type(ty) {
                continue;
            }
            let (opening, _end) = enclosing_block(clean, start, &part);
            let whole = &region[hit[0].unwrap()..hit[1].unwrap()];
            let stem = if whole.contains(&'+') { "n" } else { "m" };
            let Some(fresh) = free_name(region, stem) else { continue };
            let (m1, m2, m3, m4) = (st(group(region, &hit, 1)), st(group(region, &hit, 2)), st(group(region, &hit, 3)), st(group(region, &hit, 4)));
            let declare = format!("{ty} {{n}};");
            let replace = if *first_form {
                let m5 = st(group(region, &hit, 5));
                format!("{{n}} = {m3} - {m4};\n{m1}{m2} = {{n}} + {m5};")
            } else {
                format!("{{n}} = {m3} - {m4};\n{m1}{m2} -= {{n}};")
            };
            let declare = declare.replace("{n}", &fresh);
            let replace = replace.replace("{n}", &fresh);
            let statement_start = start + (whole.len() - lstrip_ws(whole).len());
            let mut text = source[..statement_start].to_vec();
            text.extend(ch(replace.trim_start_matches(|c: char| c.is_whitespace())));
            text.extend_from_slice(ft(source, part.opening + 1 + hit[1].unwrap()));
            let ind = st(&indent_of(source, statement_start));
            let mut out = text[..(opening + 1).min(text.len())].to_vec();
            out.extend(ch(&format!("\n{ind}{declare}")));
            out.extend_from_slice(ft(&text, opening + 1));
            result.push((F_REASSOC, out));
        }
    }
    result
}

fn simple_statements(clean: &[char], start: usize, end: usize) -> Vec<(usize, usize)> {
    let mut spans = vec![];
    let mut position = start;
    let re1 = re(r"\s*([^;{}]+;)");
    let kw = re(r"\s*(?:if|else|for|while|do|return|break|continue|switch)\b");
    while position < end {
        let t = slice(clean, position, end);
        let Some(m) = re1.match_at(t, 0) else { break };
        if kw.match_at(group(t, &m, 1), 0).is_some() {
            break;
        }
        spans.push((position + m[2].unwrap(), position + m[3].unwrap()));
        position += m[1].unwrap();
    }
    spans
}

fn arm_handle_copy(source: &[char], name: &[char]) -> Out {
    let Some(part) = usable(source, name) else { return vec![] };
    let clean = &part.clean;
    let types = locals_of(&part);
    let mut result: Out = vec![];
    let region = slice(clean, part.opening + 1, part.end);
    let pat = re_m(&format!(r"(?:(?<=[;{{}}])|^)([ \t]*)({IDENT})\s*=\s*({}|{IDENT})\s*;\s*if\s*\(", field()));
    for hit in finditer(&pat, region, 0, usize::MAX) {
        let variable = group(region, &hit, 2).to_vec();
        let value = group(region, &hit, 3).to_vec();
        let vs = st(&variable);
        let Some(ty) = type_of(&types, &vs) else { continue };
        if !ty.ends_with('*') {
            continue;
        }
        let start = part.opening + 1 + hit[0].unwrap();
        let paren = part.opening + 1 + hit[1].unwrap() - 1;
        let Some(end) = close_paren(clean, paren).filter(|&e| e != 0) else { continue };
        let pv = slice(clean, paren, end);
        if mentions(pv, &value).is_none() || mentions(pv, &variable).is_some() {
            continue;
        }
        let Some(a_open) = re(r"\s*\{").match_at(ft(clean, end), 0) else { continue };
        let a_start = end + a_open[1].unwrap() - 1;
        let Some(a_end) = block_end(clean, a_start).filter(|&e| e != 0) else { continue };
        let Some(b_open) = re(r"\s*else\s*\{").match_at(ft(clean, a_end), 0) else { continue };
        let b_start = a_end + b_open[1].unwrap() - 1;
        let Some(b_end) = block_end(clean, b_start).filter(|&e| e != 0) else { continue };
        let b_body = declarations_end(&part, Some(b_start + 1));
        let ve = esc(&variable);
        if re(&format!(r"\s*({ve})\s*=\s*([^;{{}}]+);")).match_at(slice(clean, b_body, b_end), 0).is_none() {
            continue;
        }
        let Some(temp) = free_name(region, "t") else { continue };
        let a_text = slice(source, a_start + 1, a_end - 1).to_vec();
        let pattern = re(&format!(r"(?<![\w.>])(?<!->){ve}\b"));
        let tc = ch(&temp);
        let rename = |t: &[char]| -> Text { sub(&pattern, t, &tc) };
        let lead = a_text.len() - lstrip_ws(&a_text).len();
        let mut indent = indent_of(source, a_start + 1 + lead);
        if indent.is_empty() {
            indent = ch("  ");
        }
        let tail_indent = indent_of(source, a_end - 1);
        let ind = st(&indent);
        let mut new_a = ch(&format!("\n{ind}{temp} = {};", st(&value)));
        new_a.extend(rstrip(&rename(&a_text)).iter());
        new_a.extend(ch(&format!("\n{ind}{vs} = {temp};\n")));
        new_a.extend(tail_indent);
        let spans = simple_statements(clean, b_body, b_end - 1);
        if spans.len() < 2 {
            continue;
        }
        for count in 1..spans.len().min(6) {
            if spans[..count].iter().any(|&(a, b)| slice(clean, a, b).iter().any(|&c| c == '{' || c == '}')) {
                break;
            }
            let mut head = slice(source, b_start + 1, b_body).to_vec();
            head.extend(rename(slice(source, b_body, spans[0].1)));
            let middle = if count > 1 { rename(slice(source, spans[0].1, spans[count - 1].1)) } else { vec![] };
            let mut new_b = head;
            new_b.extend(middle);
            new_b.extend(ch(&format!("\n{ind}{vs} = {temp};")));
            new_b.extend_from_slice(slice(source, spans[count - 1].1, b_end - 1));
            let whole = &region[hit[0].unwrap()..hit[1].unwrap()];
            let rindex = (0..whole.len().saturating_sub(1)).rev().find(|&i| whole[i] == 'i' && whole[i + 1] == 'f').unwrap_or(0);
            let mut prefix = source[..start].to_vec();
            prefix.extend_from_slice(group(region, &hit, 1));
            prefix.extend_from_slice(slice(source, start + rindex, a_start + 1));
            let mut text = prefix;
            text.extend(new_a.iter());
            text.extend_from_slice(slice(source, a_end - 1, b_start + 1));
            text.extend(new_b);
            text.extend_from_slice(ft(source, b_end - 1));
            let decl_at = declarations_end(&part, None);
            let mut out = text[..decl_at.min(text.len())].to_vec();
            out.extend(ch(&format!("\n  {}", decl(ty, &temp))));
            out.extend_from_slice(ft(&text, decl_at));
            result.push((F_HANDLE, out));
        }
    }
    result
}

type Effects = (String, BTreeSet<String>, Text);

fn effects(text: &[char]) -> Option<Effects> {
    if let Some(m) = fullmatch(r"\s*(\w+)\s*(\+\+|--)\s*;\s*", text) {
        let g = st(group(text, &m, 1));
        return Some((g.clone(), [g.clone()].into_iter().collect(), ch(&g)));
    }
    let m = super::rx(&[&ch(r"(?:\s*([^=;]+?)\s*((?:[-+*/%&|^]|<<|>>)?=)\s*([^;]*?)\s*;\s*)\Z")], DOTALL).match_at(text, 0)?;
    let has = |p: &str| super::pattern_repairs::contains(text, p);
    if has("++") || has("--") || re(&format!(r"{IDENT}\s*\(")).search(text, 0).is_some() || group(text, &m, 3).first() == Some(&'=') {
        return None;
    }
    let left = group(text, &m, 1).to_vec();
    // `(((Rec *) p)->m)` and `*(s32 *) D` store through `p` and `D`, not through the cast's type name
    let base = re(&format!(r"\s*(?:\*\s*|\(\s*(?:(?:const|volatile|struct|unsigned|signed)\s+)*[A-Za-z_]\w*\s*\*+\s*\)\s*|\(\s*)*({IDENT})")).match_at(&left, 0)?;
    let b = st(group(&left, &base, 1));
    let subs: Vec<Text> = re(r"\[([^\]]*)\]").find_all(&left).iter().map(|x| group(&left, x, 1).to_vec()).collect();
    let mut joined: Text = vec![];
    for (i, s) in subs.iter().enumerate() {
        if i > 0 {
            joined.push(' ');
        }
        joined.extend_from_slice(s);
    }
    let mut reads: BTreeSet<String> = idents_of(group(text, &m, 3)).iter().map(|x| st(x)).collect();
    reads.extend(idents_of(&joined).iter().map(|x| st(x)));
    if st(group(text, &m, 2)) != "=" {
        reads.insert(b.clone());
    }
    Some((b, reads, left))
}

fn distinct(a: &[char], b: &[char]) -> bool {
    let pat = re(r"\[\s*(0[xX][0-9a-fA-F]+|\d+)\s*\]|->\s*(\w+)|\.\s*(\w+)");
    let conv = |t: &[char]| -> Vec<(String, String, String)> {
        pat.find_all(t)
            .iter()
            .map(|m| {
                let g = |k: usize| if m[2 * k].is_some() { st(group(t, m, k)) } else { String::new() };
                (g(1), g(2), g(3))
            })
            .collect()
    };
    let (x, y) = (conv(a), conv(b));
    !x.is_empty() && !y.is_empty() && x != y
}

fn independent(a: &Effects, b: &Effects) -> bool {
    if b.1.contains(&a.0) || a.1.contains(&b.0) {
        return false;
    }
    if a.0 == b.0 {
        return distinct(&a.2, &b.2);
    }
    true
}

/// Whether a statement touches hardware, so that nothing may move past it: a store that starts a DMA reads memory the
/// stores before it filled. By a volatile operand, a register's address, or a local that holds one.
fn hardware(clean: &[char], text: &[char]) -> bool {
    const REGISTER: &str = r"0[xX](?:0?4000[0-3][0-9a-fA-F]{2}|1[fF]80[0-9a-fA-F]{4}|[aA]4[0-9a-fA-F]{6}|1[0-2]00[0-9a-fA-F]{4}|[cC][cCdD]00[0-9a-fA-F]{4})[uUlL]*\b";
    volatile_read(clean, text)
        || re(REGISTER).search(text, 0).is_some()
        || idents_of(text).iter().any(|x| re(&format!(r"\b{}\s*=[^;=]*{REGISTER}", st(x))).search(clean, 0).is_some())
}

fn runs_of(clean: &[char], start: usize, end: usize) -> Vec<Vec<(usize, usize, Effects)>> {
    let mut runs: Vec<Vec<(usize, usize, Effects)>> = vec![];
    let mut run: Vec<(usize, usize, Effects)> = vec![];
    let mut cursor = start;
    let ws = re(r"\s*");
    let ctl = re(r"(if|for|while|switch)\s*\(");
    let els = re(r"(else|do)\b");
    let stmt = re(r"[^;{}]*;");
    let jump = re(r"(?:return|break|continue|goto|case|default)\b");
    while cursor < end {
        let m = ws.match_at(clean, cursor).unwrap();
        cursor = m[1].unwrap();
        if cursor >= end {
            break;
        }
        let c = clean[cursor];
        if c == '{' || c == '}' {
            runs.push(std::mem::take(&mut run));
            cursor += 1;
            continue;
        }
        let t = slice(clean, cursor, end);
        if let Some(w) = ctl.match_at(t, 0) {
            runs.push(std::mem::take(&mut run));
            cursor = close_paren(clean, cursor + w[1].unwrap() - 1).filter(|&e| e != 0).unwrap_or(end);
            continue;
        }
        if let Some(w) = els.match_at(t, 0) {
            runs.push(std::mem::take(&mut run));
            cursor += w[1].unwrap();
            continue;
        }
        let Some(s) = stmt.match_at(clean, cursor) else { break };
        if s[1].unwrap() > end {
            break;
        }
        let text = slice(clean, cursor, s[1].unwrap());
        let eff = if jump.match_at(ft(clean, cursor), 0).is_some() || hardware(clean, text) { None } else { effects(text) };
        match eff {
            // a statement that is the whole body of an `if`, an `else` or a loop belongs to no run: its place is taken
            Some(e) if !unbraced_body(clean, cursor) => run.push((cursor, s[1].unwrap(), e)),
            _ => runs.push(std::mem::take(&mut run)),
        }
        cursor = s[1].unwrap();
    }
    runs.push(run);
    runs.into_iter().filter(|r| r.len() >= 2).collect()
}

fn emit(source: &[char], run: &[(usize, usize, Effects)], result: &mut Out, seen: &mut BTreeSet<Text>) {
    let texts: Vec<&[char]> = run.iter().map(|r| &source[r.0..r.1]).collect();
    let (first, last) = (run[0].0, run[run.len() - 1].1);
    let gaps: Vec<&[char]> = (0..run.len() - 1).map(|i| &source[run[i].1..run[i + 1].0]).collect();
    let mut moves: Vec<(usize, usize)> = vec![];
    for i in 0..run.len() {
        for j in 0..run.len() {
            if i != j {
                moves.push((i, j));
            }
        }
    }
    moves.sort_by_key(|&(i, j)| ((i as isize - j as isize).abs(), (i, j)));
    let mut made = 0;
    for (i, j) in moves {
        let mut order: Vec<usize> = (0..run.len()).collect();
        order.remove(i);
        order.insert(j, i);
        let (low, high) = if i < j { (i, j) } else { (j, i) };
        if !(low..=high).filter(|&k| k != i).all(|k| independent(&run[i].2, &run[k].2)) {
            continue;
        }
        let mut body = texts[order[0]].to_vec();
        for k in 1..order.len() {
            body.extend_from_slice(gaps[k - 1]);
            body.extend_from_slice(texts[order[k]]);
        }
        let mut text = source[..first].to_vec();
        text.extend(body);
        text.extend_from_slice(&source[last..]);
        if !seen.contains(&text) {
            seen.insert(text.clone());
            result.push((F_MOVE, text));
            made += 1;
            if made == 12 {
                break;
            }
        }
    }
}

fn store_run_move(source: &[char], name: &[char]) -> Out {
    let Some(part) = usable(source, name) else { return vec![] };
    let mut result: Out = vec![];
    let mut seen: BTreeSet<Text> = BTreeSet::new();
    for run in runs_of(&part.clean, part.opening + 1, part.end - 1) {
        for first in 0..run.len() - 1 {
            let hi = (first + WINDOW).min(run.len());
            emit(source, &run[first..hi], &mut result, &mut seen);
        }
    }
    result.truncate(LIMIT);
    result
}

type Family = fn(&[char], &[char]) -> Out;

fn chain(source: &[char], name: &[char]) -> Out {
    let mut text = source.to_vec();
    let families: [(Family, u8); 6] = [
        (element_pointer_inline, 0),
        (condition_capture, 0),
        (value_reuse_before_branch, 0),
        (arm_scoped_scratch, 1),
        (reassociation_temp, 0),
        (arm_handle_copy, 2),
    ];
    for (family, kind) in families {
        for _ in 0..6 {
            let offered = family(&text, name);
            if offered.is_empty() {
                break;
            }
            let offered: Out = offered.into_iter().filter(|x| x.1 != text).collect();
            if offered.is_empty() {
                break;
            }
            let pick = match kind {
                1 => offered.len() - 1,
                2 if offered.len() > 3 => 3,
                _ => 0,
            };
            text = offered[pick].1.clone();
        }
    }
    if text != source { vec![(F_CHAIN, text)] } else { vec![] }
}

/// `variants(source, name, header='')`
pub fn variants(source: &[char], name: &[char]) -> Out {
    let mut out: Out = vec![];
    let families: [Family; 7] = [
        element_pointer_inline,
        condition_capture,
        value_reuse_before_branch,
        arm_scoped_scratch,
        reassociation_temp,
        arm_handle_copy,
        store_run_move,
    ];
    for f in families {
        out.extend(f(source, name));
    }
    let mut all = chain(source, name);
    all.extend(out);
    all
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let f: Option<Family> = match name {
        "walk_shape_repairs.element_pointer_inline" => Some(element_pointer_inline),
        "walk_shape_repairs.condition_capture" => Some(condition_capture),
        "walk_shape_repairs.value_reuse_before_branch" => Some(value_reuse_before_branch),
        "walk_shape_repairs.arm_scoped_scratch" => Some(arm_scoped_scratch),
        "walk_shape_repairs.reassociation_temp" => Some(reassociation_temp),
        "walk_shape_repairs.arm_handle_copy" => Some(arm_handle_copy),
        "walk_shape_repairs.store_run_move" => Some(store_run_move),
        "walk_shape_repairs.chain" => Some(chain),
        "walk_shape_repairs.variants" => Some(|s, n| variants(s, n)),
        _ => None,
    };
    let f = f?;
    let ok = !a.is_empty() && a.len() <= 3 && a.len() >= 2 && a.iter().all(|x| *x != "none");
    if !ok {
        return Some("ni".into());
    }
    let v = f(&text(a[0]), &text(a[1]));
    Some(list(&v, |(fam, t)| tuple(&[s(&fam.chars().collect::<Vec<_>>()), s(t)])))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_store_moves_past_a_hardware_register() {
        let moves = |dma: &str, start: &str| {
            let source = format!("void f(Obj *p, s32 *o) {{\n    {dma}\n    p->size = 4;\n    {start}\n    p->done = 1;\n}}\n");
            store_run_move(&ch(&source), &ch("f")).len()
        };
        assert!(moves("s32 *q;", "o[2] = 5;") > 0);
        for (dma, start) in [
            ("vu32 *dma = o;", "dma[2] = 5;"),
            ("s32 *q;", "*(vu32 *)0x040000DC = 5;"),
            ("s32 *q;", "*(u32 *)0x40000DC = 5;"),
            ("char *q = (char *)0x040000B0;", "q[8] = 5;"),
            ("s32 *q;", "REG_DMA3CNT = 5;"),
        ] {
            assert_eq!(moves(dma, start), 0, "{dma} {start}");
        }
    }

    #[test]
    fn an_unbraced_body_and_the_statement_after_it_keep_their_places() {
        let moves = |head: &str, tail: &str| {
            let source = format!("void f(s32 *o, s32 c) {{\n    {head}\n        o[1] = 4;{tail}\n    o[2] = 5;\n}}\n");
            store_run_move(&ch(&source), &ch("f")).len()
        };
        assert!(moves("g();", "") > 0);
        for head in ["if (c)", "if (c)\n        g();\n    else", "for (; c < 3; c++)", "while (g())"] {
            assert_eq!(moves(head, ""), 0, "{head}");
            // the statements after it still move among themselves
            assert!(moves(head, "\n    o[3] = 6;") > 0, "{head}");
        }
    }

    #[test]
    fn a_store_through_a_cast_has_the_pointer_as_its_base() {
        let base = |text: &str| effects(&ch(text)).map(|e| e.0);
        assert_eq!(base("(((Rec *) arg0)->m38) = &g;"), Some("arg0".into()));
        assert_eq!(base("*(s32 *) p = 0;"), Some("p".into()));
        assert_eq!(base("*(s32 *) ((u8 *) q + 4) = 0;"), Some("q".into()));
        let store = |text: &str| effects(&ch(text)).unwrap();
        assert!(independent(&store("(((Rec *) a)->m38) = 1;"), &store("(((Rec *) a)->m3C) = 2;")));
        assert!(!independent(&store("(((Rec *) a)->m38) = 1;"), &store("(((Rec *) a)->m38) = 2;")));
    }
}
