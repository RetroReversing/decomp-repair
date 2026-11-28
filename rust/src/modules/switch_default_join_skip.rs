//! switch_default_join_skip.py: a command loop's `default:` moved last and made to skip the result copy.
//! `None` (keep the Python): a `switch (` with no `{` after it (Python then walks the body from index -1), and the
//! Python's AttributeError cases (`_tail_into_arm` with no newline in the switch).
use super::{cs, escape, rx};
use crate::modules::csource;
use crate::pyre::{Regex, DOTALL};
use crate::scan::py_isspace;

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;

fn re(p: &str, f: u32) -> Regex { rx(&[&cs(p)], f) }
fn join(parts: &[&[char]]) -> Text { parts.iter().flat_map(|p| p.iter().copied()).collect() }
fn sl(t: &[char], a: usize, b: usize) -> &[char] { csource::sl(t, a, b) }
fn g<'a>(t: &'a [char], c: &Caps, n: usize) -> &'a [char] { csource::grp(t, c, n).unwrap() }
fn gs(t: &[char], c: &Caps, n: usize) -> String { g(t, c, n).iter().collect() }
fn esc(s: &str) -> String { escape(&cs(s)).iter().collect() }
fn rstrip(t: &[char]) -> &[char] {
    let mut b = t.len();
    while b > 0 && py_isspace(t[b - 1]) { b -= 1; }
    &t[..b]
}
fn find_sub(t: &[char], p: &str, start: usize) -> Option<usize> {
    let p = cs(p);
    (start..t.len()).find(|&i| t[i..].starts_with(&p))
}

/// `_python_close`: the closing brace of the one at `at`, -1 when none.
fn close(text: &[char], at: usize) -> isize {
    let mut depth = 0i64;
    for i in at..text.len() {
        if text[i] == '{' { depth += 1 } else if text[i] == '}' {
            depth -= 1;
            if depth == 0 { return i as isize; }
        }
    }
    -1
}

fn fresh(text: &[char], base: &str) -> String {
    let mut name = base.to_string();
    let mut k = 2;
    while re(&format!(r"\b{name}\b"), 0).search(text, 0).is_some() {
        name = format!("{base}_{k}");
        k += 1;
    }
    name
}

/// The matches of `_switch(body)` in order: `Some((start, brace, end))` when yielded, `None` when skipped (end <= 0),
/// `Err` where Python would read from index -1 (a lazy generator: only reached switches matter).
fn switches(body: &[char]) -> Vec<Result<Option<(usize, usize, usize)>, ()>> {
    let mut out = vec![];
    for m in re(r"\bswitch \(", 0).find_all(body) {
        let Some(brace) = (m[1].unwrap()..body.len()).find(|&i| body[i] == '{') else { out.push(Err(())); continue };
        let end = close(body, brace);
        out.push(Ok(if end > 0 { Some((m[0].unwrap(), brace, end as usize)) } else { None }));
    }
    out
}

fn test_rx() -> Regex { re(r"(\n[ \t]*)if \((?:\((\w+)\)|(\w+)) & 0xFF\)|(\n[ \t]*)if \((\w+)\)", 0) }

#[allow(clippy::too_many_arguments)]
fn join_skip(body: &[char], brace: usize, end: usize, result: &[char], test_at: usize, test_end: usize, cond: (usize, usize), narrow: bool) -> Option<Text> {
    let res = esc(&result.iter().collect::<String>());
    let inner = sl(body, brace, end);
    let d = re(&format!(r"\n[ \t]*default:[ \t]*\n(\s*){res} = (\w+);\s*\n\s*break;"), 0).search(inner, 0)?;
    let value = g(inner, &d, 2);
    if re(r"(?:0x[0-9A-Fa-f]+|\d+)\Z", 0).match_at(value, 0).is_none() { return None; }
    let (ds, de) = (d[0].unwrap(), d[1].unwrap());
    let before = rstrip(&inner[..ds]);
    let ends = |p: &str| before.ends_with(&cs(p));
    let shared = !(ends("break;") || ends("{") || ends("}"));
    let done = fresh(body, "done");
    let test_label = fresh(body, "command_test");
    let mut new_inner: Text;
    if shared {
        let tail = &inner[ds..];
        let dp = find_sub(tail, "default:", 0);
        let replaced = match dp { Some(p) => join(&[&tail[..p], &tail[p + 8..]]), None => tail.to_vec() };
        new_inner = join(&[&inner[..ds], &replaced]);
        if let Some(m) = re(&format!(r"\n[ \t]*\n(\s*{res} = )"), 0).search(&new_inner, 0) {
            let keep = g(&new_inner, &m, 1).to_vec();
            new_inner = join(&[&new_inner[..m[0].unwrap()], &cs("\n"), &keep, &new_inner[m[1].unwrap()..]]);
        }
    } else {
        new_inner = join(&[&inner[..ds], &inner[de..]]);
    }
    let pad = match re(r"\n([ \t]*)case ", 0).search(inner, 0) { Some(m) => gs(inner, &m, 1), None => "    ".to_string() };
    let value_s: String = value.iter().collect();
    let result_s: String = result.iter().collect();
    let tail_ws = rstrip(&new_inner).to_vec();
    new_inner = join(&[&tail_ws, &cs(&format!("\n\n{pad}default:\n{pad}  {done} = {value_s};\n{pad}  goto {test_label};\n"))]);
    let tail = sl(body, end, test_at);
    let lead = re(r"\n[ \t]*", 0).match_at(sl(body, test_at, body.len()), 0).map(|m| sl(body, test_at, body.len())[..m[1].unwrap()].to_vec())?;
    let (a, b) = cond;
    let cond_text = join(&[sl(body, test_at, a), &cs(&done), sl(body, b, test_end)]);
    let leads: String = lead.iter().collect();
    let mid = join(&[&cs(&format!("{leads}{done} = {result_s};{leads}{test_label}:")), &cond_text]);
    let out = join(&[&body[..brace], &new_inner, tail, &mid, sl(body, test_end, body.len())]);
    let decl = re(&format!(r"\n([ \t]*)((?:unsigned |signed )?\w+) {res};"), 0).search(&out, 0)?;
    let kind = if narrow { "u8".to_string() } else { gs(&out, &decl, 2) };
    let g1 = gs(&out, &decl, 1);
    Some(join(&[&out[..decl[0].unwrap()], &cs(&format!("\n{g1}{kind} {result_s};\n{g1}s32 {done};")), &out[decl[1].unwrap()..]]))
}

fn tail_into_arm(body: &[char], brace: usize, end: usize, test_at: usize) -> Option<Option<Text>> {
    let after = sl(body, end + 1, test_at);
    let Some(m) = re(r"(\s*)goto (\w+);\s*\n\s*(\w+):\s*\n(.*?)\n(\s*)(\w+):\s*", DOTALL).match_at(after, 0) else { return Some(None) };
    if g(after, &m, 2) != g(after, &m, 6) { return Some(None); }
    let (label, stmts) = (g(after, &m, 3).to_vec(), g(after, &m, 4).to_vec());
    if re(r"\bgoto\b|\bbreak\b|\bcase\b|\{", 0).search(&stmts, 0).is_some() { return Some(None); }
    let inner0 = sl(body, brace, end);
    let ls: String = label.iter().collect();
    let tramp = re(&format!(r"\{{(\s*)((?:(?:case [^:]+|\w+):\s*)+)goto {};\s*\}}", esc(&ls)), 0).search(inner0, 0);
    let mut names: Vec<Text> = vec![label.clone()];
    let mut cases: Vec<Text> = vec![];
    if let Some(t) = &tramp {
        let grp2 = g(inner0, t, 2);
        for lm in re(r"(case [^:]+|\w+):", 0).find_all(grp2) {
            let x = g(grp2, &lm, 1);
            if x.starts_with(&cs("case ")) { cases.push(join(&[x, &cs(":")])); } else if !names.iter().any(|n| n == x) { names.push(x.to_vec()); }
        }
    }
    let hosts: Vec<Caps> = re(r"\{\s*goto (\w+);\s*\}", 0).find_all(inner0).into_iter()
        .filter(|h| names.iter().any(|n| n == g(inner0, h, 1)))
        .filter(|h| !tramp.as_ref().is_some_and(|t| t[0].unwrap() <= h[0].unwrap() && h[0].unwrap() < t[1].unwrap()))
        .collect();
    let Some(host) = hosts.last() else { return Some(None) };
    let padm = re(r"\n([ \t]*)[^\s]", 0).search(&inner0[host[1].unwrap()..], 0).map(|m| (host[1].unwrap(), m))
        .map(|(o, m)| gs(&inner0[o..], &m, 1));
    let padm = match padm { Some(p) => p, None => match re(r"\n([ \t]*)", 0).search(inner0, 0) { Some(m) => gs(inner0, &m, 1), None => return None } };
    let pad = format!("{padm}  ");
    let lines: Vec<String> = stmts.split(|&c| c == '\n').map(|x| csource::strip(x).iter().collect::<String>()).filter(|x| !x.is_empty()).collect();
    let mut block = String::from("{\n");
    for c in &cases { block.push_str(&format!("{pad}{}\n", c.iter().collect::<String>())); }
    block.push_str(&format!("{pad}{ls}:\n"));
    for x in &lines { block.push_str(&format!("{pad}{x}\n")); }
    let pad2: String = pad.chars().take(pad.chars().count() - 2).collect();
    block.push_str(&pad2);
    block.push('}');
    let mut edits: Vec<(usize, usize, Text)> = vec![(host[0].unwrap(), host[1].unwrap(), cs(&block))];
    if let Some(t) = &tramp {
        edits.push((t[0].unwrap(), t[1].unwrap(), cs(&format!("{{\n{pad}goto {ls};\n{pad2}}}"))));
    }
    edits.sort_by(|a, b| b.cmp(a));
    let mut inner = inner0.to_vec();
    for (a, b, t) in edits { inner = join(&[&inner[..a], &t, &inner[b..]]); }
    for n in names.iter().filter(|n| **n != label) {
        let ns: String = n.iter().collect();
        inner = csource::sub(&re(&format!(r"\bgoto {};", esc(&ns)), 0), &inner, &cs(&format!("goto {ls};")));
    }
    let ws1 = g(after, &m, 1);
    let ws1 = { let mut b = ws1.len(); while b > 0 && (ws1[b - 1] == ' ' || ws1[b - 1] == '\t') { b -= 1; } &ws1[..b] };
    let rest = join(&[sl(body, end, end + 1), ws1, sl(body, end + 1 + m[1].unwrap(), body.len())]);
    Some(Some(join(&[&body[..brace], &inner, &rest])))
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some((s, e)) = csource::find(source, name) else { return Some(vec![]) };
    let body = &source[s..e];
    let fam = ["switch_default_join_skip", "switch_default_join_skip_narrow", "switch_tail_into_arm", "switch_tail_into_arm_join_skip"];
    let mut out: Vec<(Text, Text)> = vec![];
    let rt = test_rx();
    for item in switches(body) {
        let Some((_start, brace, end)) = item.ok()? else { continue };
        let Some(t) = rt.search(body, end) else { continue };
        if t[0].unwrap() - end > 1200 { continue; }
        let (result, vs): (Text, usize) = if t[2].is_some() {
            if t[4].is_some() { (g(body, &t, 2).to_vec(), t[4].unwrap()) } else { (g(body, &t, 3).to_vec(), t[6].unwrap()) }
        } else {
            (g(body, &t, 5).to_vec(), t[10].unwrap())
        };
        let cond_span = (vs, vs + result.len());
        let test_at = t[0].unwrap();
        let close_p = find_sub(body, ")", vs + result.len());
        let mut test_end = close_p.map_or(0, |c| c + 1);
        if t[2].is_some() { test_end = find_sub(body, "0xFF)", vs).map_or(4, |p| p + 5); }
        for (f, narrow) in [(0, false), (1, true)] {
            if let Some(r) = join_skip(body, brace, end, &result, test_at, test_end, cond_span, narrow) {
                out.push((cs(fam[f]), join(&[&source[..s], &r, &source[e..]])));
            }
        }
        if let Some(moved) = tail_into_arm(body, brace, end, test_at)? {
            out.push((cs(fam[2]), join(&[&source[..s], &moved, &source[e..]])));
            for item2 in switches(&moved) {
                let Some((_st, br, en)) = item2.ok()? else { continue };
                let Some(t2) = rt.search(&moved, en) else { continue };
                let (gi, vs2) = if t2[2].is_some() { if t2[4].is_some() { (2, t2[4].unwrap()) } else { (3, t2[6].unwrap()) } } else { (5, t2[10].unwrap()) };
                let _ = gi;
                let te2 = if t2[2].is_some() { find_sub(&moved, "0xFF)", vs2).map_or(4, |p| p + 5) } else { find_sub(&moved, ")", vs2).map_or(0, |p| p + 1) };
                if let Some(r) = join_skip(&moved, br, en, &result, t2[0].unwrap(), te2, (vs2, vs2 + result.len()), true) {
                    out.push((cs(fam[3]), join(&[&source[..s], &r, &source[e..]])));
                }
                break;
            }
        }
        break;
    }
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "switch_default_join_skip.variants" => {
            let Some(r) = variants(&text(a[0]), &text(a[1])) else { return Some("ni".into()) };
            Some(list(&r, |(f, t)| tuple(&[super::fmt::s(f), super::fmt::s(t)])))
        }
        _ => None,
    }
}
