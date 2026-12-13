//! switch_index_wide_copy.py: a narrow loop counter that a `switch` dispatches on gets an `s32` copy at the top of the loop
//! body. Complete except where a loop body's brace never closes in the blanked text (Python then slices with `-1`): `ni`.
use super::csource::blank;
use super::integer_repair_support::{view, View, IDENT};
use super::pattern_repairs::{re, re_m, slice, slice_from};
use super::wave3_m_util::{finditer, grp};
use super::{cs, escape};

type Text = Vec<char>;

const FAMILY: &str = "switch_index_wide_copy";
const NARROW: &str = r"(?:s16|u16|s8|u8|short|unsigned\s+short|signed\s+short|char|signed\s+char|unsigned\s+char)";
const WRAP: &str = r"((?:do\s*\{\s*)+)([^{};]*;)((?:\s*\}\s*while\s*\(\s*0\s*\)\s*;)+)";

fn st(x: &[char]) -> String {
    x.iter().collect()
}
fn e(x: &[char]) -> String {
    st(&escape(x))
}
fn cat(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

/// `_python_match(clean, at)`: the index of the bracket closing the one at `at`.
fn py_match(clean: &[char], at: usize) -> Option<usize> {
    let open = clean[at];
    let pair = if open == '(' { ')' } else { '}' };
    let mut depth = 0i64;
    for i in at..clean.len() {
        if clean[i] == open {
            depth += 1;
        } else if clean[i] == pair {
            depth -= 1;
            if depth == 0 {
                return Some(i);
            }
        }
    }
    None
}

/// `_fresh(clean, base)`.
fn fresh(clean: &[char], base: &str) -> Option<String> {
    for name in [format!("{base}{base}"), format!("{base}_index"), format!("{base}_wide"), format!("{base}_copy")] {
        if re(&format!(r"\b{}\b", name)).search(clean, 0).is_none() {
            return Some(name);
        }
    }
    None
}

/// `_loops(part)`: `(counter, body opening, body end)`; `Err(())` where Python would slice with `-1`.
fn loops(part: &View) -> Result<Vec<(Text, usize, usize)>, ()> {
    let clean = &part.clean;
    let mut out = vec![];
    let upto = &clean[..part.end.min(clean.len())];
    for hit in finditer(&re(&format!(r"\bfor\s*\(\s*({IDENT})\s*=")), clean, 0, part.end) {
        let start = hit[0].unwrap();
        if start < part.opening {
            continue;
        }
        let var = grp(clean, &hit, 1).unwrap().to_vec();
        let ev = e(&var);
        let decl = re_m(&format!(r"(?:[;{{}}(,]|^)\s*{NARROW}\s+(?:[\w\s,*]*,\s*)?{ev}\s*[;,=]"));
        if decl.search(slice(clean, part.opening, start), 0).is_none() {
            continue;
        }
        let head = start + clean[start..].iter().position(|&c| c == '(').unwrap();
        let Some(close) = py_match(clean, head) else { continue };
        let rest = slice_from(clean, close + 1);
        let lead = rest.iter().take_while(|&&c| crate::scan::py_isspace(c)).count();
        if rest.get(lead) != Some(&'{') {
            continue;
        }
        let opening = close + 1 + lead;
        let Some(end) = py_match(clean, opening) else { return Err(()) };
        let body = slice(clean, opening, end);
        if re(&format!(r"\bswitch\s*\(\s*{ev}\s*\)")).search(body, 0).is_none() {
            continue;
        }
        let assigned = format!(
            r"(?<![\w.>]){ev}\s*(?:=(?!=)|\+\+|--|[-+*/%&|^]=|<<=|>>=)|(?:\+\+|--)\s*{ev}\b|(?&)\s*{ev}\b"
        );
        if re(&assigned).search(body, 0).is_some() {
            continue;
        }
        out.push((var, opening, end));
    }
    let _ = upto;
    Ok(out)
}

/// `_rename(text, clean, old, new)`.
fn rename(text: &[char], clean: &[char], old: &[char], new: &[char]) -> Text {
    let mut out = vec![];
    let mut last = 0;
    for hit in finditer(&re(&format!(r"(?<![\w.>]){}\b", e(old))), clean, 0, clean.len()) {
        out.extend_from_slice(slice(text, last, hit[0].unwrap()));
        out.extend_from_slice(new);
        last = hit[1].unwrap();
    }
    out.extend_from_slice(slice_from(text, last));
    out
}

struct Head {
    copy: Text,
    head: Text,
    chead: Text,
}

fn assemble(source: &[char], p: &Parts, h: &Head) -> Text {
    let mut text = cat(&[slice(source, 0, p.decl_end), &cs(&format!("{}s32 {};\n", st(&p.lead), p.new)), slice(source, p.decl_end, p.opening + 1)]);
    let renamed = cat(&[&rename(&h.head, &h.chead, &p.var, &cs(&p.new)), &rename(&p.after, &p.cafter, &p.var, &cs(&p.new))]);
    text.extend(cs(&format!("\n{}", st(&p.pad))));
    text.extend_from_slice(&h.copy);
    text.extend(renamed);
    text.extend_from_slice(slice_from(source, p.end));
    text
}

struct Parts {
    var: Text,
    new: String,
    lead: Text,
    pad: Text,
    decl_end: usize,
    opening: usize,
    end: usize,
    after: Text,
    cafter: Text,
}

/// `_children(source, part, var, opening, end)`.
fn children(source: &[char], part: &View, var: &[char], opening: usize, end: usize) -> Vec<Text> {
    let clean = &part.clean;
    let vs = st(var);
    let Some(new) = fresh(clean, &vs) else { return vec![] };
    let ev = e(var);
    let Some(decl) = re_m(&format!(r"^([ \t]*){NARROW}\s+{ev}\s*;[^\n]*\n")).search(slice(clean, part.opening, opening), 0) else { return vec![] };
    let decl_end = part.opening + decl[1].unwrap();
    let lead = grp(slice(clean, part.opening, opening), &decl, 1).unwrap().to_vec();
    let sw = re(&format!(r"\bswitch\s*\(\s*{ev}\s*\)")).search(slice(clean, opening, end), 0).unwrap()[0].unwrap() + opening;
    let body = slice(source, opening + 1, end).to_vec();
    let cbody = slice(clean, opening + 1, end).to_vec();
    let pad: Text = match body.iter().position(|&c| c == '\n') {
        Some(nl) => {
            let s = &body[nl..];
            let s = if s.first() == Some(&'\n') { &s[1..] } else { s };
            s.iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect()
        }
        None => vec![],
    };
    let split = sw - opening - 1;
    let (before, after) = (slice(&body, 0, split).to_vec(), slice_from(&body, split).to_vec());
    let (cbefore, cafter) = (slice(&cbody, 0, split).to_vec(), slice_from(&cbody, split).to_vec());
    let p = Parts { var: var.to_vec(), new: new.clone(), lead, pad, decl_end, opening, end, after, cafter };
    let plain = cs(&format!("{new} = {vs};"));
    let wrapped = cs(&format!("do {{ {new} = {vs}; }} while (0);"));
    let mut heads = vec![
        Head { copy: plain, head: before.clone(), chead: cbefore.clone() },
        Head { copy: wrapped.clone(), head: before.clone(), chead: cbefore.clone() },
    ];
    let spans: Vec<(usize, usize, usize, usize)> = finditer(&re(WRAP), &cbefore, 0, cbefore.len())
        .iter()
        .map(|m| (m[0].unwrap(), m[1].unwrap(), m[4].unwrap(), m[5].unwrap()))
        .collect();
    if !spans.is_empty() {
        let (mut head, mut chead, mut last) = (vec![], vec![], 0);
        for (start, stop, inner, inner_end) in spans {
            head.extend_from_slice(slice(&before, last, start));
            head.extend_from_slice(slice(&before, inner, inner_end));
            chead.extend_from_slice(slice(&cbefore, last, start));
            chead.extend_from_slice(slice(&cbefore, inner, inner_end));
            last = stop;
        }
        head.extend_from_slice(slice_from(&before, last));
        chead.extend_from_slice(slice_from(&cbefore, last));
        heads.push(Head { copy: wrapped, head, chead });
    }
    let mut out: Vec<Text> = heads.iter().map(|h| assemble(source, &p, h)).collect();
    let stmt_re = re_m(r"^([ \t]*)([^;{}\n]*\b[A-Za-z_]\w*\s*\([^;{}]*\)[^;{}]*;)");
    let lead_re = re(r"\s*(?:if|while|for|switch|return|do)\b");
    let do_re = re(r"\bdo\s*\{\s*$");
    for h in &heads {
        for stmt in finditer(&stmt_re, &h.chead, 0, h.chead.len()) {
            let (at, stop) = (stmt[4].unwrap(), stmt[5].unwrap());
            let text = &h.chead[at..stop];
            if lead_re.match_at(text, 0).is_some() || !text.contains(&'(') {
                continue;
            }
            if do_re.search(slice(&h.chead, 0, at), 0).is_some() {
                continue;
            }
            let wrap = |t: &[char]| cat(&[slice(t, 0, at), &cs("do { "), slice(t, at, stop), &cs(" } while (0);"), slice_from(t, stop)]);
            let changed = wrap(&h.head);
            let cchanged = wrap(&h.chead);
            out.push(assemble(source, &p, &Head { copy: h.copy.clone(), head: changed, chead: cchanged }));
        }
    }
    out
}

/// `variants(source, name)`; `None` where Python would slice with a `-1` end.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let mut out: Vec<Text> = vec![];
    for (var, opening, end) in loops(&part).ok()? {
        out.extend(children(source, &part, &var, opening, end));
    }
    let mut seen: Vec<Text> = vec![];
    for c in out {
        if !seen.contains(&c) {
            seen.push(c);
        }
    }
    Some(seen.into_iter().filter(|c| c != source).map(|c| (FAMILY.to_string(), c)).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let _ = blank;
    match name {
        "switch_index_wide_copy.variants" => variants(&text(a[0]), &text(a[1])).map(|v| list(&v, |(f, x)| tuple(&[s(&cs(f)), s(x)]))),
        _ => None,
    }
}
