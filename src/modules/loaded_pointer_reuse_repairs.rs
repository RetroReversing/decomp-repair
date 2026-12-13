//! loaded_pointer_reuse_repairs.py: a pointer loaded again through the same field, read through the local that holds the
//! first load. `variants(source, name, header)` answers every case; `None` (`ni`) where Python raises: `int(x, 0)` of a
//! decimal offset with a leading zero, a number beyond 64 bits, or a backslash in a base (`re.sub` reads its replacement).
use super::integer_repair_support::{edit, view, IDENT};
use super::loop_address_hoist_repairs::loops_of;
use super::pattern_repairs::{finditer, group, re, re_m, slice, slice_from, span, Edit};
use super::wave3_m_util::{fullmatch, grp, int0, sub};
use super::{cs, escape};

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;

const FAMILY: &str = "loaded_pointer_reuse";
const LIMIT: usize = 8;
const NUM: &str = r"(?:0[xX][0-9a-fA-F]+|\d+)";

fn load() -> String {
    format!(r"\*\s*\(\(\s*void\s*\*\*\s*\)\s*\(\s*\(\(\s*char\s*\*\s*\)\s*([^()]+?)\s*\)\s*\+\s*({NUM})\s*\)\s*\)")
}

fn iv(t: &[char]) -> Option<i128> {
    match int0(t) { Ok(Some(v)) if v <= i128::MAX as u128 => Some(v as i128), _ => None }
}

fn esc(t: &[char]) -> String { escape(t).iter().collect() }

/// `_python_block(clean, at)`: the `{` of the innermost block around `at`, or -1.
fn block(clean: &[char], at: isize) -> isize {
    let mut depth = 0;
    let mut pos = at - 1;
    while pos >= 0 {
        match clean[pos as usize] {
            '}' => depth += 1,
            '{' => { if depth == 0 { return pos; } depth -= 1; }
            _ => {}
        }
        pos -= 1;
    }
    -1
}

type Site = (usize, usize, usize, usize, Text);

/// `_safe(clean, p, sites, opening, end)`.
fn safe(clean: &[char], p: &[char], sites: &[Site], opening: usize, end: usize) -> bool {
    let loops: Vec<(usize, usize)> = loops_of(clean, opening, end).into_iter().filter(|s| sites.iter().any(|x| s.0 <= x.0 && x.0 < s.1)).collect();
    let pe = esc(p);
    let region = slice(clean, opening, end);
    let write = re(&format!(r"(?<![\w.>]){pe}\s*=(?!=)"));
    let eq = re(r"\s*=(?!=)");
    let decl = format!(r"[ \t]*(?:[A-Za-z_]\w*[ \t]+)*[A-Za-z_]\w*[ \t]*\**[ \t]*{pe}[ \t]*;[ \t]*");
    for m in finditer(&re(&format!(r"(?<![\w.>]){pe}\b")), region, 0, region.len()) {
        let (ms, me) = span(&m, 0);
        let at = opening + ms;
        if eq.match_at(slice(clean, opening + me, end), 0).is_some() { continue }
        let line = clean[..at].iter().rposition(|&c| c == '\n').map_or(0, |q| q + 1);
        let stop = match clean[at..].iter().position(|&c| c == '\n') { Some(q) => at + q, None => clean.len().saturating_sub(1) };
        if fullmatch(&[&cs(&decl)], 0, slice(clean, line, stop)).is_some() { continue }
        for s in &loops {
            if s.0 <= at && at < s.1 && write.search(slice(clean, s.0, at), 0).is_none() { return false }
        }
        let mut head = block(clean, at as isize);
        loop {
            if head < opening as isize { return false }
            if write.search(slice(clean, head as usize, at), 0).is_some() { break }
            head = block(clean, head);
        }
    }
    true
}

/// `_build(source, clean, assign, chosen)`; `None`: the base holds a backslash (`re.sub` would read it).
fn build(source: &[char], clean: &[char], assign: &Caps, chosen: &[&Site]) -> Option<Text> {
    let p = group(clean, assign, 2);
    let mut edits: Vec<Edit> = vec![];
    for &&(line_start, text_start, hs, he, ref base) in chosen.iter() {
        let indent = slice(clean, line_start, text_start);
        let tail = slice(source, span(assign, 2).1, span(assign, 0).1);
        let eq = tail.iter().position(|&c| c == '=')?;
        let loaded = super::csource::strip(&tail[eq + 1..]).to_vec();
        let base = super::csource::strip(base);
        if base.contains(&'\\') { return None }
        let loaded = sub(&re(r"(?<=\(\(char \*\) )[^()]+?(?=\) \+)"), base, &loaded, 1);
        let mut text: Text = indent.to_vec();
        text.extend_from_slice(p);
        text.extend(cs(" = "));
        text.extend_from_slice(&loaded);
        text.push('\n');
        edits.push((line_start, line_start, text));
        edits.push((text_start + hs, text_start + he, p.to_vec()));
    }
    Some(edit(source, &edits))
}

pub fn variants(source: &[char], name: &[char], _header: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let clean = &part.clean;
    let assign_re = re_m(&format!(r"^([ \t]*)({IDENT})\s*=\s*{}\s*;[ \t]*$", load()));
    let embedded = re(&format!(r"\(\s*{}\s*\)", load()));
    let line_re = re_m(r"^([ \t]*)([^\n{};]*;)[ \t]*$");
    let head_re = re(r"\s*(?:if|else|while|for|do|switch|return|goto)\b");
    let ident = re(IDENT);
    let mut out: Vec<Text> = vec![];
    for assign in finditer(&assign_re, clean, part.opening, part.end) {
        let p = group(clean, &assign, 2);
        let off = iv(group(clean, &assign, 4))?;
        let pe = esc(p);
        if re(&format!(r"(?&)\s*{pe}\b")).search(slice(clean, part.opening, part.end), 0).is_some() { continue }
        let mut sites: Vec<Site> = vec![];
        let ae = span(&assign, 0).1;
        let rest = slice(clean, ae, part.end);
        for line in finditer(&line_re, rest, 0, rest.len()) {
            let text = group(rest, &line, 2);
            if head_re.match_at(text, 0).is_some() { continue }
            let mut hits: Vec<Caps> = vec![];
            for m in finditer(&embedded, text, 0, text.len()) {
                if iv(group(text, &m, 2))? == off { hits.push(m); }
            }
            if hits.len() != 1 { continue }
            let base = group(text, &hits[0], 1);
            if super::csource::strip(base) == p || ident.find_all(base).iter().any(|m| group(base, m, 0) == p) { continue }
            if re(&format!(r"\b{pe}\b")).search(text, 0).is_some() { continue }
            let (hs, he) = span(&hits[0], 0);
            sites.push((ae + span(&line, 0).0, ae + span(&line, 2).0, hs, he, base.to_vec()));
        }
        if sites.is_empty() || !safe(clean, p, &sites, part.opening, part.end) { continue }
        for one in &sites { out.push(build(source, clean, &assign, &[one])?); }
        if sites.len() > 1 {
            let all: Vec<&Site> = sites.iter().collect();
            out.push(build(source, clean, &assign, &all)?);
        }
    }
    let mut result: Vec<Text> = vec![];
    for t in out {
        if t != source && !result.contains(&t) { result.push(t); }
    }
    Some(result.into_iter().take(LIMIT).map(|c| (cs(FAMILY), c)).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "loaded_pointer_reuse_repairs.variants" => {
            let header = a.get(2).map_or(vec![], |x| text(x));
            Some(match variants(&text(a[0]), &text(a[1]), &header) {
                Some(v) => list(&v, |(f, t)| tuple(&[s(f), s(t)])),
                None => "ni".into(),
            })
        }
        _ => None,
    }
}
