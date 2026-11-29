//! fence_unwrap_slide.py: a one-statement `do { } while (0)` fence opened, and the statement it held slid past its neighbours.
//! `None` (keep the Python): when `statement_slide.variants` itself hands back (its `Err`).
use super::csource::{blank, find};
use super::pattern_repairs::{close, finditer, re, re_m, slice, slice_from};
use super::statement_slide;
use super::cs;

type Text = Vec<char>;
const FAMILY: &str = "fence_unwrap_slide";
const LIMIT: usize = 8;

const FENCE: &str = r"^(?P<indent>[ \t]*)do[ \t]*\{[ \t]*(?P<body>[^{};\n]*;)[ \t]*\}[ \t]*while[ \t]*\([ \t]*0[ \t]*\)[ \t]*;[ \t]*$";
const SIMPLE: &str = r"\s*[A-Za-z_]\w*(?:\s*(?:\[[^\[\]]*\]|->\s*\w+|\.\s*\w+))*\s*(?:[-+*/&|^]|<<|>>)?=\s*[^;(){}]*;\s*$";

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(span) = find(source, name) else { return Some(vec![]) };
    let clean = blank(source);
    let opening = (span.0..span.1.min(clean.len())).find(|&i| clean[i] == '{');
    let end = opening.and_then(|o| close(&clean, o, '{', '}')).filter(|&e| e != 0);
    let (Some(opening), Some(end)) = (opening, end) else { return Some(vec![]) };
    let (fence_re, simple_re) = (re_m(FENCE), re(SIMPLE));
    let mut out: Vec<(String, Text)> = vec![];
    let mut seen: Vec<Text> = vec![];
    for fence in finditer(&fence_re, &clean, opening, end) {
        let (bs, be) = (fence[4].unwrap(), fence[5].unwrap());
        let body = slice(source, bs, be);
        if simple_re.match_at(body, 0).is_none() || body.windows(2).any(|w| w == ['=', '=']) { continue; }
        let fs = fence[0].unwrap();
        let tail = slice_from(source, fs);
        let indent = tail.iter().take_while(|&&c| c == ' ' || c == '\t').count();
        let mut line: Text = tail[..indent].to_vec();
        line.extend_from_slice(super::csource::strip(body));
        let mut opened: Text = slice(source, 0, fs).to_vec();
        opened.extend_from_slice(&line);
        opened.extend_from_slice(slice_from(source, fence[1].unwrap()));
        let index = opened[..fs].iter().filter(|&&c| c == '\n').count();
        for (_, text) in statement_slide::variants(&opened, name, header).ok()? {
            let at_line = text.split(|&c| c == '\n').nth(index).map(|l| l == &line[..]).unwrap_or(false);
            if text == opened || seen.contains(&text) || at_line { continue; }
            seen.push(text.clone());
            out.push((FAMILY.to_string(), text));
            if out.len() >= LIMIT { return Some(out); }
        }
    }
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    use super::wave13a_args::{is_ffi, str_arg};
    match name {
        "fence_unwrap_slide.variants" => {
            let ffi = is_ffi(a);
            if a.len() < 2 || a.len() > 3 { return Some("ni".into()); }
            let (Some(source), Some(fname)) = (str_arg(a[0], ffi), str_arg(a[1], ffi)) else { return Some("ni".into()) };
            let header = match a.get(2) { Some(h) => match str_arg(h, ffi) { Some(h) => h, None => return Some("ni".into()) }, None => vec![] };
            Some(variants(&source, &fname, &header).map_or("ni".into(), |v| list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)]))))
        }
        _ => None,
    }
}
