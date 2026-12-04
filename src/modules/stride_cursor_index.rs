//! stride_cursor_index.py: typed pointers stepped through a table beside a loop counter, written as the table indexed by the counter.
use super::csource::{blank, find, rfind_char, strip};
use super::pattern_repairs::{close, close_paren, finditer, slice, slice_from};
use super::wave3_m_util::find_ch;
use super::{cs, escape, rx};
use crate::pyre::{Regex, MULTILINE};
use crate::scan::py_isspace;

const FAMILY: &str = "stride_cursor_index";
const ID: &str = r"[A-Za-z_]\w*";
const NUM: &str = r"(?:0[xX][0-9A-Fa-f]+|\d+)[uU]?";
const WRITE: &str = r"(?<![\w.>])(?:{0}\s*(?:\+\+|--|(?:[-+*/%&|^]|<<|>>)?=(?!=))|(?:\+\+|--)\s*{0}\b)|(?<![&\w])&\s*{0}\b";

type Text = Vec<char>;
type Span = (usize, usize);
/// (start, stop, counter, name, stride)
type Step = (usize, usize, Option<Text>, Option<Text>, Option<Text>);

fn pat(p: &str, flags: u32) -> Regex { rx(&[&cs(&p.replace("@I", ID).replace("@N", NUM))], flags) }
fn st(x: &[char]) -> String { x.iter().collect() }
fn t(s: &str) -> Text { cs(s) }
fn write(name: &str) -> Regex { pat(&WRITE.replace("{0}", name), 0) }
fn cap<'a>(text: &'a [char], m: &[Option<usize>], n: usize) -> Option<&'a [char]> {
    match (m.get(2 * n).copied().flatten(), m.get(2 * n + 1).copied().flatten()) { (Some(a), Some(b)) => Some(&text[a..b]), _ => None }
}

/// `_step_runs`.
fn step_runs(clean: &[char], begin: usize, end: usize) -> Vec<Vec<Step>> {
    let step = pat(r"(?:(?P<count>@I)\s*\+\+|\+\+\s*(?P<count2>@I)|(?P<count3>@I)\s*\+=\s*1[uU]?|(?P<name>@I)\s*\+=\s*(?P<stride>@N))\s*;", 0);
    let (mut runs, mut current, mut last): (Vec<Vec<Step>>, Vec<Step>, Option<usize>) = (vec![], vec![], None);
    for hit in finditer(&step, clean, begin, end) {
        let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
        let before = clean[..hs].iter().rposition(|&c| !py_isspace(c)).map(|p| clean[p]);
        if !matches!(before, Some(';') | Some('{') | Some('}')) { continue; }
        if let Some(l) = last { if !strip(slice(clean, l, hs)).is_empty() { runs.push(std::mem::take(&mut current)); } }
        let counter = cap(clean, &hit, 1).or(cap(clean, &hit, 2)).or(cap(clean, &hit, 3)).map(|x| x.to_vec());
        current.push((hs, he, counter, cap(clean, &hit, 4).map(|x| x.to_vec()), cap(clean, &hit, 5).map(|x| x.to_vec())));
        last = Some(he);
    }
    if !current.is_empty() { runs.push(current); }
    runs
}

/// `_statement`: the span of a dropped statement, its whole line when nothing else is on it.
fn statement(clean: &[char], a: usize, b: usize) -> Span {
    let line = (rfind_char(clean, '\n', a) + 1) as usize;
    let tail = pat(r"[ \t]*(?:\n|$)", 0).match_at(slice_from(clean, b), 0);
    if strip(slice(clean, line, a)).is_empty() { if let Some(tl) = tail { return (line, b + tl[1].unwrap()); } }
    (a, b)
}

/// `_declared`: (type, span) of a local `T *name;`.
fn declared(clean: &[char], opening: usize, end: usize, name: &str) -> Option<(String, Span)> {
    let region = slice(clean, opening, end);
    let r = pat(&format!(r"^[ \t]*(?P<type>[A-Za-z_][\w \t]*?)[ \t]*\*[ \t]*{name}[ \t]*;[ \t]*\n"), MULTILINE);
    let f = r.search(region, 0)?;
    let typ = st(cap(region, &f, 1).unwrap()).split(|c: char| py_isspace(c)).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ");
    Some((typ, (opening + f[0].unwrap(), opening + f[1].unwrap())))
}

/// `_single_set`.
fn single_set(clean: &[char], opening: usize, end: usize, name: &str) -> Option<(Text, Span)> {
    let region = slice(clean, opening, end);
    let writes = write(name).find_all(region).len();
    let hit = pat(&format!(r"(?<![\w.>]){name}\s*=(?!=)\s*(?P<value>[^;{{}}]+);"), 0).search(region, 0);
    if writes != 1 { return None; }
    let hit = hit?;
    Some((strip(cap(region, &hit, 1).unwrap()).to_vec(), (opening + hit[0].unwrap(), opening + hit[1].unwrap())))
}

type Aliases = Vec<(String, (Span, Span))>;

/// `_start`: (text, alias name or None).
fn start(clean: &[char], opening: usize, end: usize, value: &[char], aliases: &mut Aliases) -> Option<(String, Option<String>)> {
    let m = pat(r"(?:(?P<amp>&\s*)?(?P<name>@I)(?P<plus>\s*\+\s*@N)?)\Z", 0).match_at(value, 0)?;
    let plus = cap(value, &m, 3).map_or(String::new(), st);
    let nm = st(cap(value, &m, 2).unwrap());
    if cap(value, &m, 1).is_some() { return Some((format!("&{nm}{plus}"), None)); }
    let held = single_set(clean, opening, end, &nm);
    let decl = declared(clean, opening, end, &nm);
    let (Some(held), Some(decl)) = (held, decl) else { return None };
    if pat(r"(?:&\s*@I)\Z", 0).match_at(&held.0, 0).is_none() { return None; }
    match aliases.iter_mut().find(|(a, _)| *a == nm) { Some(e) => e.1 = (held.1, decl.1), None => aliases.push((nm.clone(), (held.1, decl.1))) }
    let symbol = st(strip(&held.0[1..]));
    let plain = pat(&format!(r"^extern\s+{}\s+{symbol}\b", st(&escape(&t(&decl.0)))), MULTILINE).search(clean, 0).is_some();
    let address = if plain { format!("&{symbol}") } else { format!("({} *) &{symbol}", decl.0) };
    Some((format!("{address}{plus}"), Some(nm)))
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(sp) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(opening) = find_ch(&clean, '{', sp.0, sp.1) else { return vec![] };
    let Some(end) = close(&clean, opening, '{', '}') else { return vec![] };
    let mut results: Vec<Text> = vec![];
    let looprx = pat(r"\b(?:do|for\s*\(\s*;\s*;\s*\)|while\s*\(\s*1\s*\))\s*\{", 0);
    let whilerx = pat(r"\s*while\s*\(", 0);
    for lp in finditer(&looprx, &clean, opening, end) {
        let body_open = lp[1].unwrap() - 1;
        let Some(body_end) = close(&clean, body_open, '{', '}') else { continue };
        let mut stop = body_end;
        let is_do = clean[lp[0].unwrap()..].starts_with(&['d', 'o']);
        let tail = if is_do { whilerx.match_at(slice(&clean, body_end, end), 0) } else { None };
        if let Some(tl) = tail { stop = close_paren(&clean, body_end + tl[1].unwrap() - 1).unwrap_or(body_end); }
        for run in step_runs(&clean, body_open + 1, body_end - 1) {
            if let Some(text) = rewrite(source, &clean, opening, end, lp[0].unwrap(), body_open, stop, &run) {
                if !text.is_empty() && !results.contains(&text) { results.push(text); }
            }
        }
    }
    results.into_iter().take(4).map(|x| (t(FAMILY), x)).collect()
}

/// `_classified`: `p += 1` of a pointer local is a pointer's step, not a second counter.
fn classified(clean: &[char], opening: usize, end: usize, run: &[Step]) -> Vec<Step> {
    run.iter().map(|(a, b, counter, name, stride)| match counter {
        Some(c) if declared(clean, opening, end, &st(c)).is_some() => (*a, *b, None, Some(c.clone()), Some(t("1"))),
        _ => (*a, *b, counter.clone(), name.clone(), stride.clone()),
    }).collect()
}

fn rewrite(source: &[char], clean: &[char], opening: usize, end: usize, start_at: usize, body_open: usize, stop: usize, run: &[Step]) -> Option<Text> {
    let run = classified(clean, opening, end, run);
    let counters: Vec<&Step> = run.iter().filter(|s| s.2.is_some()).collect();
    if counters.len() != 1 { return None; }
    let counter = st(counters[0].2.as_ref().unwrap());
    let setter = |n: &str| pat(&format!(r"(?<![\w.>]){n}\s*=(?!=)\s*(?P<value>[^;{{}}]+);"), 0);
    let before = slice(clean, opening, start_at);
    let zero = setter(&counter).find_all(before);
    let Some(zl) = zero.last() else { return None };
    let zv = st(strip(cap(before, zl, 1).unwrap()));
    if !["0", "0U", "0u"].contains(&zv.as_str()) || write(&counter).find_all(slice(clean, body_open, stop)).len() != 1 { return None; }
    let first = run[0].0;
    let mut edits: Vec<(usize, usize, Text)> = vec![];
    let mut aliases: Aliases = vec![];
    let mut used: Vec<String> = vec![];
    for (position, finish, _, pointer, stride) in &run {
        let Some(pointer) = pointer else { continue };
        let ptr = st(pointer);
        let decl = declared(clean, opening, end, &ptr);
        let sets = setter(&ptr).find_all(before);
        let Some(decl) = decl else { continue };
        if sets.len() != 1 || write(&ptr).find_all(slice(clean, opening, end)).len() != 2 { continue; }
        let word = pat(&format!(r"(?<![\w.>]){ptr}\b"), 0);
        let init = (opening + sets[0][0].unwrap(), opening + sets[0][1].unwrap());
        let mut outside: Text = slice(clean, opening, decl.1.0).to_vec();
        outside.extend_from_slice(slice(clean, decl.1.1, init.0));
        outside.extend_from_slice(slice(clean, init.1, body_open));
        outside.extend_from_slice(slice(clean, stop, end));
        if word.search(&outside, 0).is_some() || word.search(slice(clean, *finish, stop), 0).is_some() { continue; }
        let value_text = strip(cap(before, &sets[0], 1).unwrap()).to_vec();
        let Some(held) = start(clean, opening, end, &value_text, &mut aliases) else { continue };
        let kind = if decl.0 == "void" { "char".to_string() } else { decl.0.clone() };
        let stride_s = st(stride.as_ref().unwrap());
        let value = t(&format!("(({kind} *) ({}) + {counter} * {})", held.0, stride_s.trim_end_matches(['u', 'U'])));
        let region = slice(clean, body_open, first);
        for u in finditer(&word, region, 0, region.len()) {
            edits.push((body_open + u[0].unwrap(), body_open + u[1].unwrap(), value.clone()));
        }
        let s1 = statement(clean, *position, *finish);
        let s2 = statement(clean, init.0, init.1);
        edits.push((s1.0, s1.1, vec![]));
        edits.push((s2.0, s2.1, vec![]));
        edits.push((decl.1.0, decl.1.1, vec![]));
        if let Some(a) = held.1 { if !used.contains(&a) { used.push(a); } }
    }
    if edits.is_empty() { return None; }
    let gone: Vec<Span> = edits.iter().map(|(a, b, _)| (*a, *b)).collect();
    for alias in &used {
        let (held, decl) = aliases.iter().find(|(a, _)| a == alias).unwrap().1;
        let spans = [statement(clean, held.0, held.1), decl];
        let region = slice(clean, opening, end);
        let uses = finditer(&pat(&format!(r"(?<![\w.>]){alias}\b"), 0), region, 0, region.len());
        let left = uses.iter().any(|u| {
            let p = opening + u[0].unwrap();
            !gone.iter().chain(spans.iter()).any(|&(a, b)| a <= p && p < b)
        });
        if !left { for (a, b) in spans { edits.push((a, b, vec![])); } }
    }
    let mut text = source.to_vec();
    edits.sort();
    for (a, b, value) in edits.iter().rev() {
        let mut out = slice(&text, 0, *a).to_vec();
        out.extend_from_slice(value);
        out.extend_from_slice(slice_from(&text, *b));
        text = out;
    }
    Some(text)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "stride_cursor_index.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, x)| tuple(&[s(f), s(x)]))),
        _ => None,
    }
}
