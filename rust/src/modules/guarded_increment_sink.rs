//! guarded_increment_sink.py: a global counter's increment computed before the guard that tests it, put back inside
//! the guard (`V = G + 1; if (G < N) { G = V; ... }` -> `if (G < N) { G++; ... }`). Complete.
use super::cs;
use super::escape;
use super::integer_repair_support::{edit, view, View, IDENT};
use super::pattern_repairs::{close, finditer, group, re, re_m, slice, slice_from, Edit};
use super::wave3_m_util::{lstrip, strip};
use crate::scan::py_isspace;

type Text = Vec<char>;
type Out = Vec<(String, Text)>;

const FAMILY: &str = "guarded_increment_sink";
const INLINED_FAMILY: &str = "guarded_increment_sink_inlined";
const LIMIT: usize = 6;
const TYPES: [&str; 18] = [
    "s8", "u8", "s16", "u16", "s32", "u32", "s64", "u64", "int", "unsigned", "signed", "char", "short", "long", "void", "f32", "const",
    "volatile",
];

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn esc(t: &[char]) -> String {
    st(&escape(t))
}

/// `_global(read)`.
fn global(read: &[char]) -> Option<Text> {
    let names: Vec<Text> = re(IDENT)
        .find_all(read)
        .iter()
        .map(|m| read[m[0].unwrap()..m[1].unwrap()].to_vec())
        .filter(|n| !TYPES.iter().any(|t| *n == cs(t)))
        .collect();
    if names.len() != 1 {
        return None;
    }
    let mut rest: Text = vec![];
    let mut last = 0;
    for m in re(IDENT).find_all(read) {
        rest.extend(&read[last..m[0].unwrap()]);
        last = m[1].unwrap();
    }
    rest.extend(&read[last..]);
    let chars = [' ', '\t', '\n', '(', ')', '*', '&'];
    let (mut a, mut b) = (0, rest.len());
    while a < b && chars.contains(&rest[a]) {
        a += 1;
    }
    while b > a && chars.contains(&rest[b - 1]) {
        b -= 1;
    }
    if a < b {
        return None;
    }
    Some(names[0].clone())
}

fn words(text: &[char], word: &[char]) -> Vec<Vec<Option<usize>>> {
    re(&format!(r"(?<![\w.>]){}\b", esc(word))).find_all(text)
}

/// `_top_statements(clean, start, end)`.
fn top_statements(clean: &[char], start: usize, end: usize) -> Option<Vec<(usize, usize)>> {
    let (mut out, mut i, mut begin) = (vec![], start, start);
    while i < end {
        let ch = clean[i];
        if ch == '{' {
            let j = close(clean, i, '{', '}').filter(|j| *j != 0)?;
            i = j;
            out.push((begin, i));
            begin = i;
            continue;
        }
        if ch == ';' {
            out.push((begin, i + 1));
            begin = i + 1;
        }
        i += 1;
    }
    Some(
        out.into_iter()
            .filter(|(a, b)| !strip(slice(clean, *a, *b)).is_empty())
            .map(|(a, b)| {
                let t = slice(clean, a, b);
                (a + t.len() - lstrip(t).len(), b)
            })
            .collect(),
    )
}

fn only_resets(after: &[char], g: &[char], v: &[char]) -> bool {
    let writes = re(&format!(r"(?<![\w.>]){}\s*(?:[-+*/|&^]?=(?!=)|\+\+|--)", esc(g))).find_all(after);
    let reset = re(&format!(r"{}\s*=\s*0\s*;", esc(g)));
    if !writes.iter().all(|w| reset.match_at(slice_from(after, w[0].unwrap()), 0).is_some()) {
        return false;
    }
    writes.is_empty() || words(slice_from(after, writes[0][1].unwrap()), v).is_empty()
}

#[derive(Clone)]
struct Site {
    g: Text,
    v: Text,
    sum: (usize, usize),
    open: usize,
    close: usize,
    store: (usize, usize),
    statements: Vec<(usize, usize)>,
}

fn sites(part: &View, defined: &[Text]) -> Vec<Site> {
    let clean = &part.clean;
    let mut found: Vec<Site> = vec![];
    let body = slice(clean, part.opening, part.end);
    let sum_re = re(&format!(r"({IDENT})\s*=\s*([^;{{}}=+]+?)\s*\+\s*1\s*;\s*(?=if\s*\()"));
    for hit in finditer(&sum_re, clean, part.opening, part.end) {
        let v = group(clean, &hit, 1).to_vec();
        let Some(g) = global(group(clean, &hit, 2)) else { continue };
        if g == v || defined.contains(&g) {
            continue;
        }
        let Some(cond_open) = (hit[1].unwrap()..clean.len()).find(|i| clean[*i] == '(') else { continue };
        let Some(cond_close) = close(clean, cond_open, '(', ')').filter(|c| *c != 0) else { continue };
        if words(slice(clean, cond_open, cond_close), &g).is_empty() {
            continue;
        }
        let Some(brace) = re(r"\s*\{").match_at(slice_from(clean, cond_close), 0) else { continue };
        let b_open = cond_close + brace[1].unwrap() - 1;
        let Some(b_close) = close(clean, b_open, '{', '}').filter(|c| *c != 0) else { continue };
        let Some(statements) = top_statements(clean, b_open + 1, b_close - 1) else { continue };
        if statements.is_empty() {
            continue;
        }
        let store_re = re(&format!(r"{}\s*=\s*{}\s*;\Z", esc(&g), esc(&v)));
        let Some(store) = statements.iter().find(|s| store_re.match_at(slice(clean, s.0, s.1), 0).is_some()).copied() else { continue };
        let before = slice(clean, b_open + 1, store.0);
        let after = slice(clean, store.1, b_close);
        if !words(before, &g).is_empty() || !words(before, &v).is_empty() || !only_resets(after, &g, &v) {
            continue;
        }
        found.push(Site { g, v, sum: (hit[0].unwrap(), hit[1].unwrap()), open: b_open, close: b_close, store, statements });
    }
    let mut kept = vec![];
    for site in &found {
        let spans: Vec<(usize, usize)> = found.iter().filter(|s| s.v == site.v).map(|s| (s.sum.0, s.close)).collect();
        let loose = words(clean, &site.v)
            .iter()
            .filter(|u| {
                let s = u[0].unwrap();
                part.opening < s && s < part.end && !spans.iter().any(|(a, b)| *a <= s && s < *b)
            })
            .count();
        let declared = re_m(&format!(r"^[ \t]*(?:{IDENT}[\s*]+)+{}\s*;", esc(&site.v))).find_all(body).len();
        if loose == declared {
            kept.push(site.clone());
        }
    }
    kept
}

/// `_line(source, start, end)`.
fn line(source: &[char], start: usize, end: usize) -> (usize, usize) {
    let head = source[..start.min(source.len())].iter().rposition(|c| *c == '\n').map_or(0, |p| p + 1);
    let tail = (end.min(source.len())..source.len()).find(|i| source[*i] == '\n');
    if let Some(tail) = tail {
        if strip(slice(source, head, start)).is_empty() && strip(slice(source, end, tail)).is_empty() {
            return (head, tail + 1);
        }
    }
    (start, end)
}

fn rstrip_len(t: &[char]) -> usize {
    let mut n = t.len();
    while n > 0 && py_isspace(t[n - 1]) {
        n -= 1;
    }
    n
}

fn rewrite(source: &[char], clean: &[char], site: &Site, helpers: &[Text], inline: bool) -> Vec<Edit> {
    let (g, v) = (&site.g, &site.v);
    let sum_len = rstrip_len(slice(source, site.sum.0, site.sum.1));
    let l = line(source, site.sum.0, site.sum.0 + sum_len);
    let mut edits: Vec<Edit> = vec![(l.0, l.1, vec![])];
    let (store_start, store_end) = site.store;
    let arm: Vec<(usize, usize)> = site.statements.iter().filter(|s| s.0 >= store_end).copied().collect();
    let mut folded: Vec<(Text, Text)> = vec![];
    if inline {
        let copy_re = re(&format!(r"({IDENT})\s*=\s*({IDENT})\s*;\Z"));
        for (a, b) in &site.statements {
            if *a >= store_start {
                break;
            }
            let t = slice(clean, *a, *b);
            let Some(copy) = copy_re.match_at(t, 0) else { continue };
            let (x, y) = (group(t, &copy, 1).to_vec(), group(t, &copy, 2).to_vec());
            if x == *g || x == *v {
                continue;
            }
            let uses: usize = arm.iter().map(|s| words(slice(clean, s.0, s.1), &x).len()).sum();
            let whole = words(slice(clean, site.open, site.close), &x).len();
            if uses == 1 && whole == 2 {
                match folded.iter().position(|(k, _)| *k == x) {
                    Some(i) => folded[i].1 = y,
                    None => folded.push((x, y)),
                }
                let l = line(source, *a, *b);
                edits.push((l.0, l.1, vec![]));
            }
        }
    }
    let before = slice(source, 0, site.store.0);
    let indent = re(r"[ \t]*$").search(before, 0).map(|m| before[m[0].unwrap()..m[1].unwrap()].to_vec()).unwrap();
    let l = line(source, store_start, store_end);
    edits.push((l.0, l.1, vec![]));
    let mut ins = cs("\n");
    ins.extend(&indent);
    ins.extend(g);
    ins.extend(cs("++;"));
    edits.push((site.open + 1, site.open + 1, ins));
    let mut names: Vec<(Text, Text)> = vec![(v.clone(), g.clone())];
    for (k, val) in folded {
        match names.iter().position(|(n, _)| *n == k) {
            Some(i) => names[i].1 = val,
            None => names.push((k, val)),
        }
    }
    let alt: Vec<String> = names.iter().map(|(n, _)| esc(n)).collect();
    let name_re = re(&format!(r"(?<![\w.>])({})\b", alt.join("|")));
    let helper_re = if inline && !helpers.is_empty() {
        let h: Vec<String> = helpers.iter().map(|n| esc(n)).collect();
        Some(re(&format!(r"(?<![\w.>])(?:{})\s*\(\s*({IDENT})\s*\)", h.join("|"))))
    } else {
        None
    };
    for (a, b) in arm {
        let orig = &source[a..b];
        let mut text = sub_with(&name_re, orig, |m| {
            let k = &orig[m[2].unwrap()..m[3].unwrap()];
            names.iter().find(|(n, _)| n == k).unwrap().1.clone()
        });
        if let Some(h) = &helper_re {
            text = sub_with(h, &text.clone(), |m| text[m[2].unwrap()..m[3].unwrap()].to_vec());
        }
        if text != orig {
            edits.push((a, b, text));
        }
    }
    edits
}

fn sub_with(rx: &crate::pyre::Regex, t: &[char], f: impl Fn(&[Option<usize>]) -> Text) -> Text {
    let mut out = vec![];
    let mut last = 0;
    for m in rx.find_all(t) {
        out.extend(&t[last..m[0].unwrap()]);
        out.extend(f(&m));
        last = m[1].unwrap();
    }
    out.extend(&t[last..]);
    out
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Out {
    let Some(part) = view(source, name) else { return vec![] };
    if re_m(r"\b(?:asm|__asm__|setjmp|longjmp)\b|^\s*#").search(part.body(), 0).is_some() {
        return vec![];
    }
    let clean = &part.clean;
    let body = part.body();
    let mut defined: Vec<Text> = vec![];
    let def_re = re_m(&format!(r"^[ \t]*(?:{IDENT}[\s*]+)+({IDENT})\s*(?:\[[^\]]*\])?\s*[;=]"));
    for m in def_re.find_all(body) {
        defined.push(group(body, &m, 1).to_vec());
    }
    let start = clean[..part.opening.min(clean.len())].iter().rposition(|c| *c == '(').unwrap_or(clean.len().saturating_sub(1));
    let head = slice(clean, start, part.opening);
    for m in re(&format!(r"({IDENT})\s*[,)]")).find_all(head) {
        defined.push(group(head, &m, 1).to_vec());
    }
    let found = sites(&part, &defined);
    if found.is_empty() {
        return vec![];
    }
    let helper_re = re(&format!(
        r"(?:static\s+)?inline\s+(?:static\s+)?[\w\s*]+?\b({IDENT})\s*\(\s*[\w\s*]+?\b({IDENT})\s*\)\s*\{{\s*return\s*(?:\(\s*[\w\s]+\)\s*)?\2\s*;\s*\}}"
    ));
    let before = slice(clean, 0, part.opening);
    let helpers: Vec<Text> = helper_re.find_all(before).iter().map(|m| group(before, m, 1).to_vec()).collect();
    let mut result: Out = vec![];
    for (inline, family) in [(false, FAMILY), (true, INLINED_FAMILY)] {
        let mut groups: Vec<Vec<Site>> = found.iter().map(|s| vec![s.clone()]).collect();
        if found.len() > 1 {
            groups.push(found.clone());
        }
        for grp in groups.iter().rev() {
            let edits: Vec<Edit> = grp.iter().flat_map(|s| rewrite(source, clean, s, &helpers, inline)).collect();
            let text = edit(source, &edits);
            if text != source && result.iter().all(|(_, seen)| text != *seen) {
                result.push((family.to_string(), text));
            }
        }
    }
    let inlined: Vec<_> = result.iter().filter(|r| r.0 == INLINED_FAMILY).cloned().collect();
    let plain: Vec<_> = result.iter().filter(|r| r.0 == FAMILY).cloned().collect();
    let mut out: Out = inlined.into_iter().take(LIMIT / 2).collect();
    out.extend(plain);
    out.truncate(LIMIT);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "guarded_increment_sink.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
