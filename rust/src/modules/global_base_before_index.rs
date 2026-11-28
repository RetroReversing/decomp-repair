//! global_base_before_index.py: a global base pointer read into a local ahead of the index statement that is added to it.
//! Complete for every argument (`header` defaults to empty; the Python also accepts `None`, read as empty).
use super::csource::{blank, find};
use super::pattern_repairs::{finditer, group, re, slice, slice_from};
use super::{cs, escape};

type Text = Vec<char>;
const FAMILY: &str = "global_base_before_index";
const LIMIT: usize = 6;
const IDENT: &str = r"[A-Za-z_]\w*";

fn rfind(t: &[char], ch: char, end: usize) -> isize {
    t[..end.min(t.len())].iter().rposition(|&c| c == ch).map_or(-1, |p| p as isize)
}

fn collapse(t: &[char]) -> Text {
    let t: Text = re(r"\s+").find_all(t).iter().rev().fold(t.to_vec(), |mut acc, m| {
        acc.splice(m[0].unwrap()..m[1].unwrap(), [' ']);
        acc
    });
    super::wave3_m_util::strip(&t).to_vec()
}

fn pointers(text: &[char]) -> Vec<(Text, Text)> {
    let ext = re(&format!(r"(?:^|[;}}\n])\s*extern\s+(?P<type>(?:const\s+)?[A-Za-z_][\w\s]*?\s*\*+)\s*(?P<name>{IDENT})\s*;"));
    let mut found: Vec<(Text, Text)> = vec![];
    for hit in finditer(&ext, text, 0, text.len()) {
        let ty = group(text, &hit, 1);
        let n = group(text, &hit, 2);
        if !ty.windows(8).any(|w| w == cs("volatile").as_slice()) && !found.iter().any(|(k, _)| k == n) {
            found.push((n.to_vec(), collapse(ty)));
        }
    }
    found
}

fn sub_expand(pat: &str, body: &[char], repl: impl Fn(&[char], &[Option<usize>]) -> Text) -> Text {
    super::csource::sub_with(&re(pat), body, |t, m| repl(t, m))
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let clean = blank(source);
    let Some((start, end)) = find(source, name) else { return vec![] };
    let Some(opening) = clean[start..end.min(clean.len())].iter().position(|&c| c == '{').map(|p| p + start) else { return vec![] };
    let mut ctx = blank(header);
    ctx.push('\n');
    ctx.extend_from_slice(&clean[..start]);
    let ptrs = pointers(&ctx);
    if ptrs.is_empty() {
        return vec![];
    }
    let call = re(&format!(r"(?<![\w)\]>.])(?!(?:if|while|for|switch|return|sizeof)\b)({IDENT})\s*\("));
    let index_re = re(&format!(r"(?<![\w.>*])(?P<i>{IDENT})\s*=(?!=)\s*(?P<rhs>[^;{{}}]*(?:\*|<<)[^;{{}}]*);"));
    let region = slice(&clean, opening, end);
    let mut result: Vec<Text> = vec![];
    for index in finditer(&index_re, region, 0, region.len()) {
        let at = opening + index[0].unwrap();
        let var = group(region, &index, 1).to_vec();
        let rhs = group(region, &index, 2).to_vec();
        let tail_start = opening + index[1].unwrap();
        let mut run_end = end;
        let mut position = tail_start;
        while position < end {
            let Some(stop) = clean[position.min(clean.len())..].iter().position(|&c| c == ';').map(|p| p + position) else { break };
            if call.search(&clean[..stop], position).is_some() {
                run_end = stop + 1;
                break;
            }
            position = stop + 1;
        }
        let run = slice(&clean, tail_start, run_end);
        let v: String = escape(&var).iter().collect();
        for (glob, typ) in &ptrs {
            let g: String = escape(glob).iter().collect();
            if re(&format!(r"\b{g}\b")).search(&rhs, 0).is_some() || glob == &cs("NULL") {
                continue;
            }
            if re(&format!(r"(?<![\w.>*&]){g}\s*=(?!=)")).search(run, 0).is_some() || re(&format!(r"\b{g}\s*(?:\+\+|--)")).search(run, 0).is_some() {
                continue;
            }
            let uses = re(&format!(r"(?<![\w.>]){g}\b\s*\+\s*\b{v}\b|(?<![\w.>])\b{v}\b\s*\+\s*{g}\b")).find_all(run);
            if uses.len() < 2 {
                continue;
            }
            let mut base = glob.clone();
            base.extend(cs("_base"));
            let b: String = escape(&base).iter().collect();
            if re(&format!(r"\b{b}\b")).search(&clean, 0).is_some() {
                continue;
            }
            let body = slice(source, tail_start, run_end);
            let body = sub_expand(&format!(r"(?<![\w.>]){g}\b(?=\s*\+\s*\b{v}\b)"), body, |_, _| base.clone());
            let body = sub_expand(&format!(r"(\b{v}\b\s*\+\s*){g}\b"), &body, |t, m| {
                let mut o = group(t, m, 1).to_vec();
                o.extend_from_slice(&base);
                o
            });
            let at_c = at.min(source.len());
            let line_start = (rfind(source, ';', at_c).max(rfind(source, '{', at_c)).max(rfind(source, '}', at_c)) + 1) as usize;
            let ws = re(r"\s*").match_at(slice_from(source, line_start), 0).map_or(0, |m| m[1].unwrap());
            let first = line_start + ws;
            let mut head = slice(source, 0, first).to_vec();
            head.extend(glob_assign(&base, glob));
            head.extend_from_slice(slice(source, first, tail_start));
            let declare = opening + 1;
            let mut text = slice(&head, 0, declare).to_vec();
            text.push(' ');
            text.extend_from_slice(typ);
            text.push(' ');
            text.extend_from_slice(&base);
            text.push(';');
            text.extend_from_slice(slice_from(&head, declare));
            text.extend_from_slice(&body);
            text.extend_from_slice(slice_from(source, run_end));
            if text != source && !result.contains(&text) {
                result.push(text);
            }
        }
    }
    result.into_iter().take(LIMIT).map(|t| (cs(FAMILY), t)).collect()
}

fn glob_assign(base: &[char], glob: &[char]) -> Text {
    let mut o = base.to_vec();
    o.extend(cs(" = "));
    o.extend_from_slice(glob);
    o.extend(cs("; "));
    o
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    match name {
        "global_base_before_index.variants" => {
            let header = a.get(2).map_or(vec![], |h| if *h == "none" { vec![] } else { text(h) });
            Some(list(&variants(&text(a[0]), &text(a[1]), &header), |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
