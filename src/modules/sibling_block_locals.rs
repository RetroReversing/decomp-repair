//! sibling_block_locals.py: locals declared in separate inner blocks, written as one function-level local
//! (`block_local_shared`, `block_local_merge`). Complete.
use super::declaration_scope_sink_repairs::blocks as block_pairs;
use super::integer_repair_support::{address_taken, edit, view, View, IDENT};
use super::pattern_repairs::{finditer, re, re_m, slice};
use super::wave3_m_util::{strip, sub};
use super::{cs, escape};
use crate::pyre::Regex;
use crate::scan::py_isspace;

type Text = Vec<char>;
type Block = (usize, usize);

const SHARED: &str = "block_local_shared";
const MERGE: &str = "block_local_merge";
const LIMIT: usize = 24;
const NOT_TYPES: [&str; 11] = ["return", "goto", "else", "case", "do", "break", "continue", "typedef", "extern", "static", "sizeof"];

fn line_re() -> Regex {
    re_m(&format!(
        r"^([ \t]*)((?:(?:unsigned|signed|struct)[ \t]+)*{IDENT}(?:[ \t]+|[ \t]*\*+[ \t]*))({IDENT}(?:[ \t]*,[ \t]*{IDENT})*|{IDENT}[ \t]*=(?!=)[^;{{}}]*);[ \t]*\n"
    ))
}

/// `_kind`: whitespace collapsed, spaces around `*` removed.
fn kind(text: &[char]) -> Text {
    let words: Vec<&[char]> = text.split(|&c| py_isspace(c)).filter(|w| !w.is_empty()).collect();
    let joined: Text = words.join(&' ');
    let mut out = vec![];
    let mut i = 0;
    while i < joined.len() {
        if py_isspace(joined[i]) || joined[i] == '*' {
            // a run of whitespace and stars holding a star: `\s*\*\s*` collapses to one star per star
            let mut j = i;
            while j < joined.len() && (py_isspace(joined[j]) || joined[j] == '*') {
                j += 1;
            }
            let run = &joined[i..j];
            if run.contains(&'*') {
                // each star absorbs the blanks around it; blanks between a star and a non-star never survive
                out.extend(run.iter().filter(|&&c| c == '*'));
            } else {
                out.extend_from_slice(run);
            }
            i = j;
        } else {
            out.push(joined[i]);
            i += 1;
        }
    }
    out
}

#[derive(Clone)]
struct Dec {
    name: Text,
    ty: Text,
    start: usize,
    end: usize,
    indent: (usize, usize),
    rest: (usize, usize),
    names: Vec<Text>,
    init: bool,
    block: Block,
}

fn words(t: &[char]) -> Vec<Text> {
    re(&format!(r"{IDENT}")).find_all(t).iter().map(|m| t[m[0].unwrap()..m[1].unwrap()].to_vec()).collect()
}

fn declarations(part: &View, line: &Regex) -> (Vec<Dec>, Vec<Block>) {
    let clean = &part.clean;
    let struct_head = re(r"\b(?:struct|union|enum)\b[^{};()=]*$");
    let bl: Vec<Block> = block_pairs(clean, part.opening, part.end)
        .into_iter()
        .filter(|&(a, _)| struct_head.search(slice(clean, a.saturating_sub(120), a), 0).is_none())
        .collect();
    let mut found = vec![];
    for hit in finditer(line, clean, part.opening + 1, part.end) {
        let hs = hit[0].unwrap();
        let ty = &clean[hit[4].unwrap()..hit[5].unwrap()];
        let w = words(ty);
        if w.is_empty() || NOT_TYPES.iter().any(|k| w[0] == cs(k)) {
            continue;
        }
        let Some(block) = bl.iter().filter(|b| b.0 < hs && hs < b.1).max().copied() else { continue };
        let before = slice(clean, block.0 + 1, hs);
        if !strip(&sub(line, &[], before, 0)).is_empty() {
            continue;
        }
        let rest = &clean[hit[6].unwrap()..hit[7].unwrap()];
        let (names, init): (Vec<Text>, bool) = match rest.iter().position(|&c| c == '=') {
            Some(p) => (vec![strip(&rest[..p]).to_vec()], true),
            None => (rest.split(|&c| c == ',').map(|n| strip(n).to_vec()).collect(), false),
        };
        for n in &names {
            found.push(Dec {
                name: n.clone(),
                ty: kind(ty),
                start: hs,
                end: hit[1].unwrap(),
                indent: (hit[2].unwrap(), hit[3].unwrap()),
                rest: (hit[6].unwrap(), hit[7].unwrap()),
                names: names.clone(),
                init,
                block,
            });
        }
    }
    (found, bl)
}

fn disjoint(a: Block, b: Block) -> bool {
    a.1 < b.0 || b.1 < a.0
}

type Rename = Option<((Text, Block), Text)>;

pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    if re_m(r"\b(?:asm|__asm__|setjmp|longjmp|goto)\b|^\s*#").search(part.body(), 0).is_some() {
        return Some(vec![]);
    }
    let clean = &part.clean;
    let line = line_re();
    let (found, bl) = declarations(&part, &line);
    let top_exists = bl.iter().any(|b| b.0 == part.opening);
    let inner: Vec<&Dec> = found.iter().filter(|d| d.block.0 != part.opening).collect();
    if !top_exists || inner.is_empty() {
        return Some(vec![]);
    }
    let mut taken: Vec<Text> = vec![];
    for d in &found {
        if address_taken(part.body(), &d.name) {
            taken.push(d.name.clone());
        }
    }
    let mut by_name: Vec<(Text, Vec<&Dec>)> = vec![];
    for d in &found {
        match by_name.iter_mut().find(|(k, _)| *k == d.name) {
            Some(e) => e.1.push(d),
            None => by_name.push((d.name.clone(), vec![d])),
        }
    }
    let movable = |entry: &[&Dec]| -> bool {
        for d in entry {
            if d.init {
                let rest = slice(clean, d.end, d.block.1);
                if line.match_at(rest, 0).is_some() {
                    return false;
                }
            }
        }
        true
    };
    let one_type = |entry: &[&Dec]| entry.iter().all(|d| d.ty == entry[0].ty);
    let last_top = match found.iter().filter(|d| d.block.0 == part.opening).map(|d| d.end).max() {
        Some(v) => v,
        None => (part.opening..clean.len()).find(|&i| clean[i] == '\n')? + 1,
    };
    let child = |drop: &[&Dec], rename: &Rename| -> Text {
        let mut edits: Vec<(usize, usize, Text)> = vec![];
        let mut lines: Vec<(Text, Text)> = vec![];
        let declared: Vec<&Text> = found.iter().filter(|d| d.block.0 == part.opening).map(|d| &d.name).collect();
        let mut by_line: Vec<(usize, Vec<&Dec>)> = vec![];
        let renamed = |d: &Dec| -> Text {
            match rename {
                Some(((n, b), new)) if *n == d.name && *b == d.block => new.clone(),
                _ => d.name.clone(),
            }
        };
        for d in drop {
            match by_line.iter_mut().find(|(k, _)| *k == d.start) {
                Some(e) => e.1.push(d),
                None => by_line.push((d.start, vec![d])),
            }
            let new = renamed(d);
            if !declared.contains(&&new) {
                let kind = &d.ty;
                let stars = kind.iter().rev().take_while(|&&c| c == '*').count();
                let mut l = cs("    ");
                l.extend_from_slice(&kind[..kind.len() - stars]);
                l.push(' ');
                l.extend(std::iter::repeat_n('*', stars));
                l.extend_from_slice(&new);
                l.extend(cs(";\n"));
                match lines.iter_mut().find(|(k, _)| *k == new) {
                    Some(e) => e.1 = l,
                    None => lines.push((new, l)),
                }
            }
        }
        for (_, gone) in &by_line {
            let d = gone[0];
            if d.init {
                let new = renamed(d);
                let r = &source[d.rest.0..d.rest.1];
                let p = r.iter().position(|&c| c == '=').map_or(r.len(), |p| p + 1);
                let value = strip(&r[p.min(r.len())..]);
                // partition('=')[2] is '' when there is no '='; init implies one
                let mut t = source[d.indent.0..d.indent.1].to_vec();
                t.extend_from_slice(&new);
                t.extend(cs(" = "));
                t.extend_from_slice(value);
                t.extend(cs(";\n"));
                edits.push((d.start, d.end, t));
            } else {
                let rest: Vec<&Text> = d.names.iter().filter(|n| !gone.iter().any(|g| g.name == **n)).collect();
                if !rest.is_empty() {
                    let joined: Text = rest.iter().map(|t| t.as_slice()).collect::<Vec<_>>().join(&[',', ' '][..]);
                    edits.push((d.rest.0, d.rest.1, joined));
                } else {
                    edits.push((d.start, d.end, vec![]));
                }
            }
        }
        if let Some(((old, block), new)) = rename {
            if old != new {
                let w = re(&format!(r"(?<![\w.>]){}\b", escape(old).iter().collect::<String>()));
                for m in w.find_all(slice(clean, block.0, block.1)) {
                    let at = block.0 + m[0].unwrap();
                    if !drop.iter().any(|d| d.start <= at && at < d.end && !d.init)
                        && !drop.iter().any(|d| d.init && d.name == *old && at == d.rest.0)
                    {
                        edits.push((at, at + old.len(), new.clone()));
                    }
                }
            }
        }
        edits.push((last_top, last_top, lines.iter().flat_map(|(_, l)| l.iter().copied()).collect()));
        edit(source, &edits)
    };
    let mut shared: Vec<&[&Dec]> = vec![];
    for (local, entry) in &by_name {
        if taken.contains(local) || entry.len() < 2 || !one_type(entry) || entry.iter().any(|d| d.block.0 == part.opening) {
            continue;
        }
        let all = (0..entry.len()).all(|i| (i + 1..entry.len()).all(|j| disjoint(entry[i].block, entry[j].block)));
        if all && movable(entry) {
            shared.push(entry);
        }
    }
    let mut out: Vec<(String, Text)> = vec![];
    if shared.len() > 1 {
        let all: Vec<&Dec> = shared.iter().flat_map(|e| e.iter().copied()).collect();
        out.push((SHARED.to_string(), child(&all, &None)));
    }
    for entry in &shared {
        out.push((SHARED.to_string(), child(entry, &None)));
    }
    let single: Vec<&Dec> = by_name.iter().filter(|(n, e)| e.len() == 1 && !taken.contains(n)).map(|(_, e)| e[0]).collect();
    let mut pairs: Vec<(isize, usize, &Dec, &Dec)> = vec![];
    for a in &single {
        for b in &single {
            if a.ty != b.ty || a.start >= b.start || b.block.0 == part.opening {
                continue;
            }
            if a.block.0 == part.opening {
                continue;
            }
            if !disjoint(a.block, b.block) || !movable(&[a]) || !movable(&[b]) {
                continue;
            }
            pairs.push((b.block.0 as isize - a.block.1 as isize, a.start, a, b));
        }
    }
    pairs.sort_by_key(|p| (p.0, p.1));
    for (_, _, a, b) in pairs.iter().take(LIMIT) {
        out.push((MERGE.to_string(), child(&[a, b], &Some(((b.name.clone(), b.block), a.name.clone())))));
    }
    let mut dedup: Vec<(String, Text)> = vec![];
    for o in out {
        if !dedup.contains(&o) {
            dedup.push(o);
        }
    }
    dedup.truncate(LIMIT + 6);
    Some(dedup)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "sibling_block_locals.variants" => {
            let r = variants(&text(a[0]), &text(a[1]))?;
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merges_floats_whose_initialisers_run_over_lines() {
        let source = cs("void f(f32 *p) {\n    s32 i;\n    for (i = 0; i < 2; i++) {\n        {\n            f64 dot = p[0] * p[1]\n                + p[2];\n            p[3] = dot;\n        }\n        {\n            f64 side = p[4] * 2.0\n                + p[5];\n            p[6] = side;\n        }\n    }\n}\n");
        let got = variants(&source, &cs("f")).unwrap();
        let text: Vec<String> = got.iter().map(|(_, t)| t.iter().collect()).collect();
        assert!(text.iter().any(|t| t.contains("f64 dot;") && t.contains("p[6] = dot;")), "{text:?}");
    }
}
