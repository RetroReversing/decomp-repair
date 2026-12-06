//! line_scan.py: a line scan of one function body in m2c's layout (one statement per line, each brace on a line of its
//! own). Hub module: the helpers are `pub` for the modules built on it. Texts are `&[char]`, offsets code points.
//! `Line` is the frozen dataclass. `fullmatch` patterns are written as `match ... \Z`.
use super::csource::sub;
use super::frame_padding_repairs::declaration_ends;
use super::integer_repair_support::{edit, view, View};
use super::pattern_repairs::{find_text, group, re, rstrip, slice, slice_from, Edit};
use super::{cs, escape, rx};
use crate::scan::py_isspace;

type Text = Vec<char>;

/// `KEYWORDS`.
pub const KEYWORDS: &[&str] = &["auto", "break", "case", "char", "const", "continue", "default", "do", "double", "else", "enum",
    "extern", "float", "for", "goto", "if", "int", "long", "register", "return", "short", "signed", "sizeof", "static", "struct",
    "switch", "typedef", "union", "unsigned", "void", "volatile", "while"];

/// `Line`: `start`/`end` offsets, `text` blanked, `source` original (both without the newline).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    pub start: usize,
    pub end: usize,
    pub text: Text,
    pub source: Text,
}

impl Line {
    /// `Line.indent`: the leading spaces and tabs of `text`.
    pub fn indent(&self) -> &[char] {
        let n = self.text.iter().take_while(|&&c| c == ' ' || c == '\t').count();
        &self.text[..n]
    }
    /// `Line.stripped`: `text.strip()`.
    pub fn stripped(&self) -> &[char] {
        let t = rstrip(&self.text);
        let a = t.iter().take_while(|&&c| py_isspace(c)).count();
        &t[a..]
    }
}

fn rstrip_nl(t: &[char]) -> &[char] {
    let mut b = t.len();
    while b > 0 && t[b - 1] == '\n' {
        b -= 1;
    }
    &t[..b]
}

fn find_nl(t: &[char], from: usize) -> Option<usize> {
    find_text(t, &['\n'], from)
}

/// `lines(part, source)`: the body's lines, from the line after `{` to the line before the closing `}`.
/// Kept in the source's shared index when `part` is that source's own view (its `clean` is then `blank(source)`): the ~30 repairs
/// built on the line scan read the same function's lines.
pub fn lines(part: &View, source: &[char]) -> Vec<Line> {
    if part.source[..] != *source || part.clean != super::csource::blank(source) {
        return lines_uncached(part, source);
    }
    let key = format!("line_scan.lines\u{0}{}\u{0}{}", part.opening, part.end);
    crate::index::cached(source, &key, || lines_uncached(part, source))
}

fn lines_uncached(part: &View, source: &[char]) -> Vec<Line> {
    let mut result = vec![];
    let mut pos = find_nl(source, part.opening).map_or(0, |p| p + 1);
    let stop = part.end.wrapping_sub(1);
    while 0 < pos && pos < stop {
        let nxt = find_nl(source, pos);
        let end = match nxt {
            Some(n) if n < stop => n + 1,
            _ => stop,
        };
        result.push(Line {
            start: pos,
            end,
            text: rstrip_nl(slice(&part.clean, pos, end)).to_vec(),
            source: rstrip_nl(slice(source, pos, end)).to_vec(),
        });
        pos = end;
    }
    result
}

/// `re.fullmatch(pattern, text)` as a match of `pattern\Z` at 0.
fn fullmatch(pattern: &str, text: &[char]) -> Option<Vec<Option<usize>>> {
    re(&format!(r"(?:{pattern})\Z")).match_at(text, 0)
}

const TRAILING: &str = r"(?P<indent>[ \t]*)(?P<head>(?=[^ \t]).*?(?:\)|\belse|\bdo))[ \t]*\{[ \t]*";
const ELSE: &str = r"(?P<indent>[ \t]*)\}[ \t]*(?P<else>else\b.*)";

/// `relaid(source, name)`: the source with the function's trailing braces on lines of their own, the layout the line
/// scan reads; a source already in that layout comes back unchanged.
pub fn relaid(source: &[char], name: &[char]) -> Text {
    let key: String = "line_scan.relaid\u{0}".chars().chain(name.iter().copied()).collect();
    crate::index::cached(source, &key, || relaid_uncached(source, name))
}

fn relaid_uncached(source: &[char], name: &[char]) -> Text {
    let Some(part) = view(source, name) else { return source.to_vec() };
    let Some(p) = find_nl(source, part.opening) else { return source.to_vec() };
    let mut pos = p + 1;
    let stop = part.end - 1;
    let mut out: Text = source[..pos].to_vec();
    let mut changed = false;
    while pos < stop {
        let end = match find_nl(source, pos) {
            Some(n) if n < stop => n + 1,
            _ => stop,
        };
        let mut text: Text = slice(source, pos, end).to_vec();
        let mut clean: Text = rstrip_nl(slice(&part.clean, pos, end)).to_vec();
        let newline: &[char] = if text.last() == Some(&'\n') { &['\n'] } else { &[] };
        if clean == rstrip_nl(&text) {
            if let Some(m) = fullmatch(ELSE, &clean) {
                let (ind, els) = (group(&clean, &m, 1).to_vec(), group(&clean, &m, 2).to_vec());
                let mut t = ind.clone();
                t.extend(['}', '\n']);
                t.extend(ind);
                t.extend(els);
                t.extend_from_slice(newline);
                text = t;
                let stripped = rstrip_nl(&text);
                let at = stripped.iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1);
                clean = stripped[at..].to_vec();
                changed = true;
            }
            if let Some(m) = fullmatch(TRAILING, &clean) {
                let ind = group(&clean, &m, 1).to_vec();
                let stripped = rstrip_nl(&text);
                let cut = stripped.iter().rposition(|&c| c == '{').unwrap_or(0);
                let mut t = rstrip(&stripped[..cut]).to_vec();
                t.push('\n');
                t.extend(ind);
                t.push('{');
                t.extend_from_slice(newline);
                text = t;
                changed = true;
            }
        }
        out.extend(text);
        pos = end;
    }
    if !changed {
        return source.to_vec();
    }
    out.extend_from_slice(slice_from(source, pos));
    out
}

fn count(t: &[char], ch: char) -> isize {
    t.iter().filter(|&&c| c == ch).count() as isize
}

/// `block_end(body, index)`: index of the line holding the `}` that closes the `{` line at `index`, or `None`.
pub fn block_end(body: &[Line], index: usize) -> Option<usize> {
    let mut depth = 0;
    for i in index..body.len() {
        depth += count(&body[i].text, '{') - count(&body[i].text, '}');
        if depth == 0 {
            return Some(i);
        }
    }
    None
}

/// `block_start(body, index)`: index of the `{` line that the `}` line at `index` closes, or `None`.
/// `index` must be inside `body` (Python raises `IndexError` otherwise).
pub fn block_start(body: &[Line], index: usize) -> Option<usize> {
    let mut depth = 0;
    for i in (0..=index).rev() {
        depth += count(&body[i].text, '}') - count(&body[i].text, '{');
        if depth == 0 {
            return Some(i);
        }
    }
    None
}

/// `block_open(body, index)`: index of the `{` line that opens the statement at `index`, or `None`.
pub fn block_open(body: &[Line], index: usize) -> Option<usize> {
    let nxt = index + 1;
    (nxt < body.len() && body[nxt].stripped() == ['{']).then_some(nxt)
}

/// `loops(body)`: `do { } while (...)` loops as (do line, open line, close line, while line) indexes.
pub fn loops(body: &[Line]) -> Vec<(usize, usize, usize, usize)> {
    let mut found = vec![];
    let w = re(r"while\s*\(");
    for (i, line) in body.iter().enumerate() {
        if line.stripped() != cs("do").as_slice() {
            continue;
        }
        let Some(opening) = block_open(body, i) else { continue };
        let Some(closing) = block_end(body, opening) else { continue };
        if closing + 1 < body.len() && w.match_at(body[closing + 1].stripped(), 0).is_some() {
            found.push((i, opening, closing, closing + 1));
        }
    }
    found
}

/// `words(text)`: identifiers in `text` that are not C keywords.
pub fn words(text: &[char]) -> Vec<Text> {
    re(r"[A-Za-z_]\w*")
        .find_all(text)
        .into_iter()
        .map(|m| text[m[0].unwrap()..m[1].unwrap()].to_vec())
        .filter(|w| !KEYWORDS.iter().any(|k| cs(k) == *w))
        .collect()
}

fn name_regex(name: &[char]) -> crate::pyre::Regex {
    rx(&[&cs(r"(?<![\w.>])"), &escape(name), &cs(r"\b")], 0)
}

/// `mentions(text, name)`.
pub fn mentions(text: &[char], name: &[char]) -> bool {
    name_regex(name).search(text, 0).is_some()
}

/// `reads_first(text, name)`: true when the first mention of `name` in `text` reads it rather than only assigns it.
pub fn reads_first(text: &[char], name: &[char]) -> bool {
    let Some(first) = name_regex(name).search(text, 0) else { return false };
    let rest = slice_from(text, first[1].unwrap());
    let Some(plain) = re(r"\s*=(?!=)").match_at(rest, 0) else { return true };
    let stop = find_text(rest, &[';'], 0).unwrap_or(rest.len());
    mentions(slice(rest, plain[1].unwrap(), stop), name)
}

/// `declaration_end(part)`: the offset just past the leading declarations, or `None`.
pub fn declaration_end(part: &View) -> Option<usize> {
    declaration_ends(part).last().copied()
}

/// `with_local(source, part, declaration)`: an edit that adds `declaration` after the leading declarations, or `None`.
pub fn with_local(source: &[char], part: &View, declaration: &[char]) -> Option<Edit> {
    let end = declaration_end(part)?;
    let at = source[..end.min(source.len())].iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1);
    let rest = &source[at..];
    let n = rest.iter().take_while(|&&c| c == ' ' || c == '\t').count();
    let mut indent: Text = rest[..n].to_vec();
    if indent.is_empty() {
        indent = vec![' ', ' '];
    }
    let mut r = vec!['\n'];
    r.extend(indent);
    r.extend_from_slice(declaration);
    Some((end, end, r))
}

/// `apply(source, edits)`.
pub fn apply(source: &[char], edits: &[Edit]) -> Text {
    edit(source, edits)
}

fn split_ws(t: &[char]) -> Vec<&[char]> {
    t.split(|&c| py_isspace(c)).filter(|p| !p.is_empty()).collect()
}

/// `layout(source, name)`: the function with every statement on a line of its own and every brace on its own line, or
/// `None` (no change, no plain function, or a comment, string or `#` in the body).
pub fn layout(source: &[char], name: &[char]) -> Option<Text> {
    let key: String = "line_scan.layout\u{0}".chars().chain(name.iter().copied()).collect();
    crate::index::cached(source, &key, || layout_uncached(source, name))
}

fn layout_uncached(source: &[char], name: &[char]) -> Option<Text> {
    let part = view(source, name)?;
    let body = slice(source, part.opening + 1, part.end - 1);
    if body != slice(&part.clean, part.opening + 1, part.end - 1) || body.contains(&'#') {
        return None;
    }
    let label = re(r"(?:\s*(?:[A-Za-z_]\w*|case\s+[^:?]+|default)\s*)\Z");
    let (mut pieces, mut current, mut paren): (Vec<Text>, Text, isize) = (vec![], vec![], 0);
    fn flush(pieces: &mut Vec<Text>, current: &mut Text) {
        if !rstrip(current).is_empty() && current.iter().any(|&c| !py_isspace(c)) {
            let mut joined: Text = vec![];
            for (k, w) in split_ws(current).into_iter().enumerate() {
                if k > 0 {
                    joined.push(' ');
                }
                joined.extend_from_slice(w);
            }
            pieces.push(joined);
        }
        current.clear();
    }
    for i in 0..body.len() {
        let ch = body[i];
        if ch == '(' {
            paren += 1;
        } else if ch == ')' {
            paren -= 1;
        }
        if paren == 0 && (ch == '{' || ch == '}') {
            flush(&mut pieces, &mut current);
            pieces.push(vec![ch]);
        } else if paren == 0 && ch == ';' {
            current.push(ch);
            flush(&mut pieces, &mut current);
        } else if paren == 0 && ch == ':' && label.match_at(&current, 0).is_some() && body.get(i + 1) != Some(&':') {
            current.push(ch);
            flush(&mut pieces, &mut current);
        } else {
            current.push(ch);
        }
    }
    flush(&mut pieces, &mut current);
    let mut out: Vec<Text> = vec![];
    let mut depth: isize = 1;
    for piece in pieces {
        if piece == ['}'] {
            depth -= 1;
        }
        let mut l: Text = vec![' '; 2 * depth.max(0) as usize];
        l.extend_from_slice(&piece);
        out.push(l);
        if piece == ['{'] {
            depth += 1;
        }
    }
    let mut text: Text = source[..part.opening + 1].to_vec();
    text.push('\n');
    for (k, l) in out.iter().enumerate() {
        if k > 0 {
            text.push('\n');
        }
        text.extend_from_slice(l);
    }
    text.push('\n');
    text.extend_from_slice(&source[part.end - 1..]);
    if text == source { None } else { Some(text) }
}

/// `packed(source, name)`: true when a line of the function holds two statements, or a brace beside a statement.
pub fn packed(source: &[char], name: &[char]) -> bool {
    let key: String = "line_scan.packed\u{0}".chars().chain(name.iter().copied()).collect();
    crate::index::cached(source, &key, || packed_uncached(source, name))
}

fn packed_uncached(source: &[char], name: &[char]) -> bool {
    let Some(part) = view(source, name) else { return false };
    let paren = re(r"\([^()]*(?:\([^()]*\)[^()]*)*\)");
    for line in lines(&part, source) {
        let s = sub(&paren, line.stripped(), &['(', ')']);
        let braces = s.contains(&'{') || s.contains(&'}');
        if count(&s, ';') > 1 || (braces && !(s == ['{'] || s == ['}'] || s == ['}', ';'])) {
            return true;
        }
    }
    false
}

/// Test arguments: a list of line texts becomes a body of `Line`s (offsets are not part of the answers tested).
fn body_of(a: &str) -> Vec<Line> {
    use super::fmt::{items, text};
    items(a)
        .into_iter()
        .map(|t| {
            let t = text(t);
            Line { start: 0, end: 0, text: t.clone(), source: t }
        })
        .collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let idx = |x: &str| usize::try_from(int(x)).ok();
    let opt_i = |v: Option<usize>| opt(v, i);
    match name {
        "line_scan.lines" => {
            let (src, nm) = (text(a[0]), text(a[1]));
            let Some(part) = view(&src, &nm) else { return Some("ni".into()) };
            Some(list(&lines(&part, &src), |l| tuple(&[l.start.to_string(), l.end.to_string(), s(&l.text), s(&l.source), s(l.indent()), s(l.stripped())])))
        }
        "line_scan.relaid" => Some(s(&relaid(&text(a[0]), &text(a[1])))),
        "line_scan.block_end" => Some(idx(a[1]).map_or("ni".into(), |n| opt_i(block_end(&body_of(a[0]), n)))),
        "line_scan.block_start" => {
            let body = body_of(a[0]);
            Some(match idx(a[1]) {
                Some(n) if n < body.len() => opt_i(block_start(&body, n)),
                _ => "ni".into(),
            })
        }
        "line_scan.block_open" => Some(idx(a[1]).map_or("ni".into(), |n| opt_i(block_open(&body_of(a[0]), n)))),
        "line_scan.loops" => Some(list(&loops(&body_of(a[0])), |&(w, x, y, z)| tuple(&[w.to_string(), x.to_string(), y.to_string(), z.to_string()]))),
        "line_scan.words" => Some(list(&words(&text(a[0])), |w| s(w))),
        "line_scan.mentions" => Some(b(mentions(&text(a[0]), &text(a[1])))),
        "line_scan.reads_first" => Some(b(reads_first(&text(a[0]), &text(a[1])))),
        "line_scan.declaration_end" => {
            let (src, nm) = (text(a[0]), text(a[1]));
            Some(view(&src, &nm).map_or("ni".into(), |p| opt_i(declaration_end(&p))))
        }
        "line_scan.with_local" => {
            let (src, nm) = (text(a[0]), text(a[1]));
            Some(view(&src, &nm).map_or("ni".into(), |p| {
                opt(with_local(&src, &p, &text(a[2])), |(x, y, r)| tuple(&[x.to_string(), y.to_string(), s(&r)]))
            }))
        }
        "line_scan.layout" => Some(opt(layout(&text(a[0]), &text(a[1])), |t| s(&t))),
        "line_scan.packed" => Some(b(packed(&text(a[0]), &text(a[1])))),
        _ => None,
    }
}
