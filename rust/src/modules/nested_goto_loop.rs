//! nested_goto_loop.py: m2c's outermost backward `goto` loop, whose `goto`s sit deep inside the body, written as a real
//! loop. Complete; `None` (`ni`) where Python raises (`str.index` or `clean[nxt]` past the end).
use super::csource::sub;
use super::integer_repair_support::{edit, view, View};
use super::pattern_repairs::{finditer, re, re_m, slice, Edit};
use super::wave3_m_util::find_ch;
use super::{cs, escape};
use crate::scan::py_isspace;

type Text = Vec<char>;
type Fail = ();

const FAMILY: &str = "nested_goto_loop";
const LIMIT: usize = 4;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// `_enclosing(clean, begin, at)`: openings of the braces still open at `at`, counted from `begin`.
pub fn enclosing(clean: &[char], begin: usize, at: usize) -> Vec<usize> {
    let mut stack = vec![];
    for pos in begin..at.min(clean.len()) {
        if clean[pos] == '{' {
            stack.push(pos);
        } else if clean[pos] == '}' {
            stack.pop();
        }
    }
    stack
}

/// `_head(clean, opening)`: the keyword (or name) that owns the `{` at `opening`.
pub fn head(clean: &[char], opening: usize) -> Text {
    let mut pos = opening as isize - 1;
    while pos >= 0 && py_isspace(clean[pos as usize]) {
        pos -= 1;
    }
    if pos >= 0 && clean[pos as usize] == ')' {
        let mut depth = 0i64;
        while pos >= 0 {
            depth += match clean[pos as usize] {
                ')' => 1,
                '(' => -1,
                _ => 0,
            };
            if depth == 0 {
                break;
            }
            pos -= 1;
        }
        pos -= 1;
        while pos >= 0 && py_isspace(clean[pos as usize]) {
            pos -= 1;
        }
    }
    let n = clean.len() as isize;
    let a = (pos - 16).max(0);
    let mut b = pos + 1;
    if b < 0 {
        b += n;
    }
    let b = b.clamp(0, n);
    let a = a.min(n);
    let part: &[char] = if a >= b { &[] } else { &clean[a as usize..b as usize] };
    match re(r"([A-Za-z_]\w*)$").search(part, 0) {
        Some(m) => part[m[2].unwrap()..m[3].unwrap()].to_vec(),
        None => vec![],
    }
}

/// `_python_matching(clean, opening, limit)`: just past the `}` that closes the `{` at `opening`.
fn matching(clean: &[char], opening: usize, limit: usize) -> Option<usize> {
    let mut depth = 0i64;
    for pos in opening..limit.min(clean.len()) {
        if clean[pos] == '{' {
            depth += 1;
        } else if clean[pos] == '}' {
            depth -= 1;
            if depth == 0 {
                return Some(pos + 1);
            }
        }
    }
    None
}

fn index_of(clean: &[char], ch: char, from: usize) -> Result<usize, Fail> {
    find_ch(clean, ch, from, clean.len()).ok_or(())
}

fn is_loop(w: &[char]) -> bool {
    re(r"\b(?:for|while|do|switch)\b").search(w, 0).is_some()
}

fn rewrite(source: &[char], label: &[char], part: &View) -> Result<Option<Text>, Fail> {
    let clean = &part.clean;
    let region = slice(clean, part.opening, part.end);
    let lab = st(&escape(label));
    let Some(hit) = re_m(&format!(r"^[ \t]*{lab}[ \t]*:(?!:)[ \t]*\n")).search(region, 0) else { return Ok(None) };
    let (start, stop) = (part.opening + hit[0].unwrap(), part.opening + hit[1].unwrap());
    if re(&format!(r"\b{lab}\s*:(?!:)")).find_all(region).len() != 1 {
        return Ok(None);
    }
    let gotos: Vec<(usize, usize)> = re(&format!(r"\bgoto\s+{lab}\s*;"))
        .find_all(region)
        .iter()
        .map(|m| (part.opening + m[0].unwrap(), part.opening + m[1].unwrap()))
        .collect();
    if gotos.is_empty() || gotos.iter().any(|&(g, _)| g < stop) {
        return Ok(None);
    }
    let block = enclosing(clean, part.opening, start);
    if block.is_empty() {
        return Ok(None);
    }
    let base = *block.last().unwrap();
    for &(g, _) in &gotos {
        let chain = enclosing(clean, part.opening, g);
        if chain.len() < block.len() || chain[..block.len()] != block[..] {
            return Ok(None);
        }
        if chain[block.len()..].iter().any(|&o| is_loop(&head(clean, o))) {
            return Ok(None);
        }
    }
    let last = gotos.last().unwrap().0;
    let chain = enclosing(clean, part.opening, last);
    let mut level = block.len();
    let mut unwrap: Vec<Edit> = vec![];
    let decl = re(r"\s*(?:(?:unsigned|signed|const|struct|union|register)\s+)*[A-Za-z_]\w*[\s*]+[A-Za-z_]\w*\s*[;=\[]");
    while chain.len() > level && head(clean, chain[level]).is_empty() && decl.match_at(clean, chain[level] + 1).is_none() {
        let Some(closing) = matching(clean, chain[level], part.end) else { return Ok(None) };
        unwrap.push((chain[level], chain[level] + 1, vec![]));
        unwrap.push((closing - 1, closing, vec![]));
        level += 1;
    }
    let end;
    if chain.len() <= level {
        end = index_of(clean, ';', last)? + 1;
    } else {
        let Some(mut e) = matching(clean, chain[level], part.end) else { return Ok(None) };
        let following = re(r"\s*else\b\s*");
        while let Some(f) = following.match_at(&clean[e.min(clean.len())..], 0) {
            let nxt = e + f[1].unwrap();
            if nxt >= clean.len() {
                return Err(());
            }
            let inner = if clean[nxt] == '{' {
                matching(clean, nxt, part.end)
            } else if clean[nxt..].starts_with(&['i', 'f']) {
                let paren = index_of(clean, '{', nxt)?;
                matching(clean, paren, part.end)
            } else {
                Some(index_of(clean, ';', nxt)? + 1)
            };
            let Some(inner) = inner else { return Ok(None) };
            e = inner;
        }
        end = e;
    }
    if base >= start {
        return Ok(None);
    }
    let body = slice(clean, stop, end);
    for jump in re(r"\b(?:break|continue)\s*;").find_all(body) {
        let chain = enclosing(clean, part.opening, stop + jump[0].unwrap());
        let from = block.len().min(chain.len());
        if !chain[from..].iter().any(|&o| is_loop(&head(clean, o))) {
            return Ok(None);
        }
    }
    let seg = slice(source, start, stop);
    let n = seg.iter().take_while(|&&c| c == ' ' || c == '\t').count();
    let indent = st(&seg[..n]);
    let mut edits: Vec<Edit> = vec![(start, stop, cs(&format!("{indent}for (;;)\n{indent}{{\n")))];
    for &(g, e) in &gotos {
        edits.push((g, e, cs("continue;")));
    }
    edits.push((end, end, cs(&format!("\n{indent}break;\n{indent}}}"))));
    edits.extend(unwrap);
    Ok(Some(edit(source, &edits)))
}

/// `variants(source, name)`; `None` where Python raises.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    if slice(&part.clean, part.opening, part.end).contains(&'#') {
        return Some(vec![]);
    }
    let mut out: Vec<Text> = vec![];
    let label = re_m(r"^[ \t]*([A-Za-z_]\w*)[ \t]*:(?!:)[ \t]*\n");
    for hit in finditer(&label, &part.clean, part.opening + 1, part.end) {
        let l = &part.clean[hit[2].unwrap()..hit[3].unwrap()];
        if l == cs("default").as_slice() {
            continue;
        }
        if let Some(text) = rewrite(source, l, &part).ok()? {
            if !text.is_empty() && text != source && !out.contains(&text) {
                out.push(text);
            }
        }
        if out.len() == LIMIT {
            break;
        }
    }
    let _ = sub;
    Some(out.into_iter().map(|t| (FAMILY.to_string(), t)).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "nested_goto_loop.variants" => {
            let r = variants(&text(a[0]), &text(a[1]))?;
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        "nested_goto_loop._head" => {
            let (c, o) = (text(a[0]), int(a[1]));
            if o < 0 || o as usize > c.len() { return Some("ni".into()); }
            Some(s(&head(&c, o as usize)))
        }
        "nested_goto_loop._enclosing" => {
            let (c, x, y) = (text(a[0]), int(a[1]), int(a[2]));
            if x < 0 || y < 0 || y as usize > c.len() { return Some("ni".into()); }
            Some(list(&enclosing(&c, x as usize, y as usize), |v| v.to_string()))
        }
        _ => None,
    }
}
