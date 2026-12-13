//! repeated_select_store.py: a test repeated to pick a value that is stored once, written as the one `if`/`else` store it came from.
//! `variants` answers `None` (ni) where Python could raise: a temporary named by something other than an identifier reaches
//! a regular expression built from its text, an offset would go negative.
use super::csource::{blank, find, sub};
use super::goto_structure_repairs::Arena;
use super::pattern_repairs::{close, group, lstrip, negate, re, re_m, rstrip, slice};
use super::wave3_m_util::fullmatch;
use super::{cs, escape};
use crate::pyre::DOTALL;

type Text = Vec<char>;
type R<T> = Result<T, ()>;
const FAMILY: &str = "repeated_select_store";
const FENCED_FAMILY: &str = "repeated_select_store_fenced";
const IDENT: &str = r"[A-Za-z_]\w*";
const MAX_CHILDREN: usize = 8;
const CAST: &str = r"\(\s*(?:const\s+)?(?:unsigned\s+|signed\s+)?(?:[su](?:8|16|32|64)|f32|f64|char|short|int|long|float|void|M2C_UNK\w*|struct\s+\w+|[A-Z]\w*)\s*\**\s*\)";
const ACCESSOR: &str = r"\b(?:M2C_FIELD|FIELD|sizeof)\s*(?=\()";

fn strip_(t: &[char]) -> &[char] { lstrip(rstrip(t)) }
fn s(t: &[char]) -> String { t.iter().collect() }
fn full(pat: &str, flags: u32, t: &[char]) -> Option<Vec<Option<usize>>> { fullmatch(&[&cs(pat)], flags, t) }
fn ws(c: char) -> bool { crate::scan::py_isspace(c) }

fn squash(t: &[char]) -> Text { t.iter().copied().filter(|&c| !ws(c)).collect() }

fn pure(expr: &[char]) -> bool {
    let b = blank(expr);
    let c = sub(&re(CAST), &b, &cs(" "));
    let plain = sub(&re(ACCESSOR), &c, &[]);
    if re(r"\+\+|--|(?<![=!<>])=(?!=)|<<=|>>=|\bvolatile\b|\{").search(&plain, 0).is_some() { return false; }
    re(r"[A-Za-z_\]]\w*\s*\(|[\])]\s*\(").search(&plain, 0).is_none()
}

/// `_mentions(text, name)`; `Err` when `name` is no identifier (Python builds a pattern from its raw text).
fn mentions(text: &[char], name: &[char]) -> R<usize> {
    if full(IDENT, 0, name).is_none() { return Err(()); }
    Ok(re(&format!(r"(?<![\w.])(?<!->){}\b", s(name))).find_all(text).len())
}

struct Reader<'a> { source: &'a [char], clean: Text, a: Arena }

type Asg = (Text, Text);

impl<'a> Reader<'a> {
    fn assignment(&self, id: usize) -> Option<Asg> {
        let st = &self.a.sts[id];
        if st.kind != "simple" { return None; }
        let seg = slice(&self.clean, st.start, st.end);
        let hit = full(&format!(r"\s*([^;={{}}]+?)\s*(?<![-+*/%&|^<>!=])=(?!=)\s*([^;{{}}]+?)\s*;"), DOTALL, seg)?;
        Some((self.source[st.start + hit[2].unwrap()..st.start + hit[3].unwrap()].to_vec(), self.source[st.start + hit[4].unwrap()..st.start + hit[5].unwrap()].to_vec()))
    }
    fn condition(&self, id: usize) -> Text {
        let c = self.a.sts[id].cond.unwrap();
        strip_(slice(self.source, c.0, c.1)).to_vec()
    }
    fn stmts(&self, part: &super::goto_structure_repairs::Part) -> &Vec<usize> { &self.a.lists[part.list] }
    fn unfenced(&self, id: usize) -> (usize, bool) {
        let st = &self.a.sts[id];
        if st.kind == "do" && squash(&self.condition(id)) == cs("0") {
            let body = self.stmts(st.body.as_ref().unwrap());
            if body.len() == 1 { return (body[0], true); }
        }
        (id, false)
    }
    /// `select(stmts, var, condition)`: (index, A or None, B).
    fn select(&self, stmts: &[usize], var: &[char], condition: &[char]) -> Option<(usize, Option<Text>, Text)> {
        let last = *stmts.last()?;
        let l = &self.a.sts[last];
        if l.kind != "if" || squash(&self.condition(last)) != squash(condition) { return None; }
        let then = self.stmts(l.then.as_ref().unwrap());
        let chosen = if then.len() == 1 { self.assignment(then[0]) } else { None };
        let chosen = chosen.filter(|c| c.0 == var)?;
        if let Some(other) = &l.other {
            let o = self.stmts(other);
            let spare = if o.len() == 1 { self.assignment(o[0]) } else { None };
            let spare = spare.filter(|c| c.0 == var)?;
            return Some((stmts.len() - 1, Some(spare.1), chosen.1));
        }
        let before = if stmts.len() > 1 { self.assignment(stmts[stmts.len() - 2]) } else { None };
        if let Some(b) = before { if b.0 == var { return Some((stmts.len() - 2, Some(b.1), chosen.1)); } }
        Some((stmts.len() - 1, None, chosen.1))
    }
    fn escapes(&self, stmts: &[usize]) -> bool {
        self.a.walked(stmts).iter().any(|&(id, lp)| { let k = self.a.sts[id].kind; k == "goto" || k == "label" || k == "case" || (k == "jump" && !lp) })
    }
}

fn indent_of(source: &[char], at: usize) -> Text {
    let line = source[..at.min(source.len())].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
    source[line..].iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect()
}
fn line_start(source: &[char], at: usize) -> usize {
    let line = source[..at.min(source.len())].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
    if strip_(slice(source, line, at)).is_empty() { line } else { at }
}
fn line_end(source: &[char], at: usize) -> usize {
    let mut i = at;
    while i < source.len() && (source[i] == ' ' || source[i] == '\t') { i += 1; }
    if i < source.len() && source[i] == '\n' { i + 1 } else { at }
}

fn stores(indent: &str, condition: &[char], target: &[char], chosen: &[char], spare: &[char]) -> String {
    format!("{indent}if ({}) {{\n{indent}    {} = {};\n{indent}}} else {{\n{indent}    {} = {};\n{indent}}}\n", s(condition), s(target), s(chosen), s(target), s(spare))
}

fn dedent(text: &[char], indent: &str) -> String {
    let mut t = text;
    while t.first() == Some(&'\n') { t = &t[1..]; }
    while t.last() == Some(&'\n') { t = &t[..t.len() - 1]; }
    let mut rows: Vec<&[char]> = t.split(|&c| c == '\n').collect();
    while rows.last().map_or(false, |r| strip_(r).is_empty()) { rows.pop(); }
    if rows.is_empty() { return String::new(); }
    let lead = |r: &[char]| r.len() - lstrip(r).len();
    let base = rows.iter().filter(|r| !strip_(r).is_empty()).map(|r| lead(r)).min().unwrap();
    let mut out = String::new();
    for r in rows {
        if !strip_(r).is_empty() { out.push_str(indent); out.push_str(&s(rstrip(&r[base.min(r.len())..]))); }
        out.push('\n');
    }
    out
}

fn dedent_block(block: &[char], indent: &str) -> String {
    let (head, rest): (&[char], &[char]) = match block.iter().position(|&c| c == '\n') { Some(p) => (&block[..p], &block[p + 1..]), None => (block, &[]) };
    let rows: Vec<&[char]> = rest.split(|&c| c == '\n').collect();
    let lead = |r: &[char]| r.len() - lstrip(r).len();
    let closing = lead(rows[rows.len() - 1]);
    let mut out = vec![s(head)];
    for r in rows {
        if strip_(r).is_empty() { continue; }
        out.push(format!("{indent}{}", s(rstrip(&r[closing.min(lead(r)).min(r.len())..]))));
    }
    format!("{}\n", out.join("\n"))
}

/// `_apply(source, edits)`; `Err` where a negative offset would reach Python's slicing from the end.
fn apply(source: &[char], edits: &[(isize, isize, Text)]) -> R<Text> {
    let mut sorted: Vec<(isize, isize, Text)> = edits.to_vec();
    sorted.sort();
    sorted.reverse();
    let mut text = source.to_vec();
    for (start, end, new) in sorted {
        if start < 0 || end < 0 { return Err(()); }
        let (st, en) = (start as usize, end as usize);
        let mut o = text[..st.min(text.len())].to_vec();
        o.extend_from_slice(&new);
        o.extend_from_slice(&text[en.min(text.len())..]);
        text = o;
    }
    Ok(text)
}

fn local_span(clean: &[char], opening: usize, var: &[char]) -> Option<(usize, usize)> {
    let r = re_m(&format!(r"^[ \t]*(?:unsigned\s+|signed\s+)?[A-Za-z_]\w*[ \t]+\**{}[ \t]*;[ \t]*\n", s(var)));
    let region = &clean[opening..];
    let hit = r.search(region, 0)?;
    let text = &region[hit[0].unwrap()..hit[1].unwrap()];
    if re(r"\s*return\b").match_at(text, 0).is_some() { return None; }
    Some((opening + hit[0].unwrap(), opening + hit[1].unwrap()))
}

fn checked(rd: &Reader, var: &[char], condition: &[char], target: &[char], values: &[&[char]], uses: usize, opening: usize, end: usize) -> R<Option<(usize, usize)>> {
    if full(IDENT, 0, var).is_none() { return Ok(None); }
    let Some(declared) = local_span(&rd.clean, opening, var) else { return Ok(None) };
    let whole = slice(&rd.clean, opening, end);
    if mentions(whole, var)? != uses + 1 || re(&format!(r"(?&)\s*{}\b(?!\s*(?:\.|->|\[))", s(var))).search(whole, 0).is_some() { return Ok(None); }
    if mentions(&blank(condition), var)? != 0 || mentions(&blank(target), var)? != 0 { return Ok(None); }
    let mut all = vec![condition, target];
    all.extend_from_slice(values);
    for t in all {
        if !pure(t) || mentions(&blank(t), var)? != 0 { return Ok(None); }
    }
    Ok(Some(declared))
}

fn same_default(again: &Option<Text>, spare: &[char]) -> bool {
    match again {
        None => full(r"\s*-?\s*(?:0[xX][0-9A-Fa-f]+|\d+(?:\.\d+)?)[uUlLfF]*\s*", 0, spare).is_some(),
        Some(a) => squash(a) == squash(spare),
    }
}

fn cat(parts: &[&str]) -> Text { cs(&parts.concat()) }

fn structured(rd: &Reader, block: &[usize], opening: usize, end: usize, out: &mut Vec<(String, Text)>) -> R<()> {
    let source = rd.source;
    let a = &rd.a;
    for w in block.windows(3) {
        let (first, guard_id, last_id) = (w[0], w[1], w[2]);
        let Some(default) = rd.assignment(first) else { continue };
        let (var, spare) = default;
        let (test_id, fenced) = rd.unfenced(guard_id);
        let (store_id, _) = rd.unfenced(last_id);
        let stored = rd.assignment(store_id);
        let test = &a.sts[test_id];
        let Some(stored) = stored else { continue };
        if test.kind != "if" || test.other.is_some() || stored.1 != var { continue; }
        let then = test.then.as_ref().unwrap();
        if !then.block { continue; }
        let condition = rd.condition(test_id);
        let stmts = a.lists[then.list].clone();
        let Some((at, again, chosen)) = rd.select(&stmts, &var, &condition) else { continue };
        if !same_default(&again, &spare) { continue; }
        if rd.escapes(&stmts) { continue; }
        let target = stored.0.clone();
        let mut selected = 0;
        for &x in &stmts[at..] { selected += mentions(slice(&rd.clean, a.sts[x].start, a.sts[x].end), &var)?; }
        let Some(declared) = checked(rd, &var, &condition, &target, &[&spare, &chosen], 2 + selected, opening, end)? else { continue };
        let guard = &a.sts[guard_id];
        let indent = s(&indent_of(source, guard.start));
        let cut = (line_start(source, a.sts[stmts[at]].start) as isize - test.start as isize, line_start(source, then.close - 1) as isize - test.start as isize, Vec::<char>::new());
        let inner = apply(slice(source, test.start, test.end), &[cut])?;
        let gone = (line_start(source, a.sts[first].start) as isize, line_end(source, a.sts[first].end) as isize, vec![]);
        let declaration = (declared.0 as isize, declared.1 as isize, vec![]);
        let tail = stores(&indent, &condition, &target, &chosen, &spare);
        let mut shapes: Vec<(&str, String)> = vec![(FAMILY, format!("{indent}{}", dedent_block(&inner, &indent)))];
        if fenced {
            let more = format!("{indent}    ");
            let blk = dedent_block(&inner, &more);
            shapes.push((FENCED_FAMILY, format!("{indent}do {{\n{indent}    {}\n{indent}}} while (0);\n", blk.trim_end_matches('\n'))));
        }
        for (family, head) in shapes {
            let body = (line_start(source, guard.start) as isize, line_end(source, a.sts[last_id].end) as isize, cs(&format!("{head}{tail}")));
            out.push((family.to_string(), apply(source, &[declaration.clone(), gone.clone(), body])?));
        }
    }
    Ok(())
}

fn labelled(rd: &Reader, body: &[usize], opening: usize, end: usize, out: &mut Vec<(String, Text)>) -> R<()> {
    let source = rd.source;
    let a = &rd.a;
    if body.len() < 2 { return Ok(()); }
    let (first, outer_id) = (body[body.len() - 2], body[body.len() - 1]);
    let Some(default) = rd.assignment(first) else { return Ok(()) };
    let outer = &a.sts[outer_id];
    if outer.kind != "if" || outer.other.is_none() { return Ok(()); }
    let (var, spare) = default;
    let (then, other) = (outer.then.as_ref().unwrap(), outer.other.as_ref().unwrap());
    let then_stmts = a.lists[then.list].clone();
    let other_stmts = a.lists[other.list].clone();
    if !then.block || !other.block || then_stmts.is_empty() || other_stmts.len() < 2 { return Ok(()); }
    let (before, nested_id) = (&then_stmts[..then_stmts.len() - 1], *then_stmts.last().unwrap());
    if rd.escapes(before) { return Ok(()); }
    let nested = &a.sts[nested_id];
    if nested.kind != "if" || nested.other.is_some() || !nested.then.as_ref().unwrap().block { return Ok(()); }
    let stmts = a.lists[nested.then.as_ref().unwrap().list].clone();
    let (label, store) = (&a.sts[other_stmts[0]], other_stmts[1]);
    let Some(&jump_id) = stmts.last() else { return Ok(()) };
    if a.sts[jump_id].kind != "goto" || label.kind != "label" { return Ok(()); }
    let name = label.name.clone().unwrap();
    if a.sts[jump_id].target.as_ref() != Some(&name) || re(&format!(r"\bgoto\s+{}\b", s(&name))).find_all(slice(&rd.clean, opening, end)).len() != 1 { return Ok(()); }
    let condition = rd.condition(outer_id);
    let guard = rd.condition(*&nested_id);
    let inner = &stmts[..stmts.len() - 1];
    let select = rd.select(inner, &var, &condition);
    let stored = rd.assignment(store);
    let (Some((at, again, chosen)), Some(stored)) = (select, stored) else { return Ok(()) };
    if stored.1 != var { return Ok(()); }
    if !same_default(&again, &spare) || rd.escapes(inner) { return Ok(()); }
    let target = stored.0.clone();
    let mut selected = 0;
    for &x in &inner[at..] { selected += mentions(slice(&rd.clean, a.sts[x].start, a.sts[x].end), &var)?; }
    let Some(declared) = checked(rd, &var, &condition, &target, &[&spare, &chosen], 2 + selected, opening, end)? else { return Ok(()) };
    let indent = s(&indent_of(source, outer.start));
    let skip: Text = match negate(&guard) { Some(t) if !t.is_empty() => t, _ => cat(&["!(", &s(&guard), ")"]) };
    let deeper = format!("{indent}    ");
    let prefix = if !before.is_empty() { dedent(slice(source, line_start(source, a.sts[before[0]].start), line_start(source, nested.start)), &deeper) } else { String::new() };
    let kept = if at > 0 { dedent(slice(source, line_start(source, a.sts[stmts[0]].start), line_start(source, a.sts[stmts[at]].start)), &deeper) } else { String::new() };
    let rest = &other_stmts[2..];
    let mut after = String::new();
    if !rest.is_empty() {
        let decl = re(r"\s*(?:struct\s+)?[A-Za-z_]\w*\s+\**[A-Za-z_]\w*\s*[;=\[]");
        if rest.iter().any(|&x| a.sts[x].kind == "simple" && decl.match_at(slice(&rd.clean, a.sts[x].start, a.sts[x].end), 0).is_some()) { return Ok(()); }
        after = dedent(slice(source, line_start(source, a.sts[rest[0]].start), line_start(source, other.close - 1)), &indent);
    }
    let text = format!("{indent}if ({}) {{\n{prefix}{indent}    if ({}) {{\n{indent}        return;\n{indent}    }}\n{kept}{indent}}}\n{}{after}", s(&condition), s(&skip), stores(&indent, &condition, &target, &chosen, &spare));
    let edits = [
        (declared.0 as isize, declared.1 as isize, vec![]),
        (line_start(source, a.sts[first].start) as isize, line_end(source, a.sts[first].end) as isize, vec![]),
        (line_start(source, outer.start) as isize, line_end(source, outer.end) as isize, cs(&text)),
    ];
    out.push((FAMILY.to_string(), apply(source, &edits)?));
    Ok(())
}

/// `variants(source, name)`; `None` when Python could raise (see the module comment).
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    run(source, name).ok()
}

fn run(source: &[char], name: &[char]) -> R<Vec<(String, Text)>> {
    let Some(span_) = find(source, name) else { return Ok(vec![]) };
    let clean = blank(source);
    let Some(opening) = (span_.0..span_.1.min(clean.len())).find(|&i| clean[i] == '{') else { return Ok(vec![]) };
    let Some(end) = close(&clean, opening, '{', '}').filter(|&e| e != 0) else { return Ok(vec![]) };
    let mut arena = Arena { sts: vec![], lists: vec![] };
    let Ok(root) = arena.parse(&clean, opening + 1, end - 1) else { return Ok(vec![]) };
    let rd = Reader { source, clean: clean.clone(), a: arena };
    let body = rd.a.lists[root].clone();
    let mut order = vec![];
    rd.a.blocks(root, &mut order);
    let mut out = vec![];
    for lid in order {
        let block = rd.a.lists[lid].clone();
        structured(&rd, &block, opening, end, &mut out)?;
    }
    if re(&format!(r"\bvoid\s+{}\s*\(", s(&escape(name)))).search(slice(&clean, 0, opening), 0).is_some() {
        labelled(&rd, &body, opening, end, &mut out)?;
    }
    out.truncate(MAX_CHILDREN);
    Ok(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "repeated_select_store.variants" => {
            Some(variants(&text(a[0]), &text(a[1])).map_or("ni".to_string(), |v| list(&v, |(f, t)| tuple(&[super::fmt::s(&cs(f)), super::fmt::s(t)]))))
        }
        _ => None,
    }
}
