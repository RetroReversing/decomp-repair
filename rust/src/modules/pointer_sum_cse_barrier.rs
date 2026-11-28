//! pointer_sum_cse_barrier.py: a pointer local built from a sum, and a later sum of the same two values that must stay a separate add.
use super::csource::{blank, find, sl};
use super::wave3_m_util::{finditer, grp, rfind_ch};
use super::{cs, escape, rx};
use crate::pyre::Regex;

const FAMILY: &str = "pointer_sum_cse_barrier";
const LIMIT: usize = 6;
const IDENT: &str = r"[A-Za-z_]\w*";
const NUMBER: &str = r"(?:0[xX][0-9A-Fa-f]+|\d+)";
const CAST: &str = r"\(\s*(?:unsigned\s+|signed\s+)?[A-Za-z_][\w\s]*?\s*\**\s*\)";
type Text = Vec<char>;

fn compile(p: String) -> Regex { rx(&[&cs(&p)], 0) }

/// `_uses(a, b)`: the later-sum shapes (regex, rewrite needed, c1 group, c2 group, k group).
fn uses(a: &str, b: &str) -> Vec<(Regex, bool, usize, usize, usize)> {
    let ca = format!(r"(?P<c1>{CAST}\s*)?");
    let cb = format!(r"(?P<c2>{CAST}\s*)?");
    vec![
        (compile(format!(r"(?<![\w.>]){ca}\b{a}\b\s*\+\s*{cb}\(\s*\b{b}\b\s*\+\s*(?P<k>{NUMBER})\s*\)")), true, 1, 2, 3),
        (compile(format!(r"{cb}\(\s*\b{b}\b\s*\+\s*(?P<k>{NUMBER})\s*\)\s*\+\s*{ca}\b{a}\b")), true, 3, 1, 2),
        (compile(format!(r"(?<![\w.>]){ca}\b{a}\b\s*\+\s*(?:{CAST}\s*)?\b{b}\b\s*\+\s*(?P<k>{NUMBER})\b")), false, 1, 0, 2),
        (compile(format!(r"(?<![\w.>]){ca}\b{b}\b\s*\+\s*(?:{CAST}\s*)?\b{a}\b\s*\+\s*(?P<k>{NUMBER})\b")), false, 1, 0, 2),
    ]
}

/// `pattern.search(text, pos, endpos)`.
fn search_in(re: &Regex, t: &[char], pos: usize, endpos: usize) -> bool {
    let t = &t[..endpos.min(t.len())];
    pos <= t.len() && re.search_from(t, pos, false).is_some()
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let clean = blank(source);
    let Some((start, end)) = find(source, name) else { return vec![] };
    let Some(opening) = (start..end.min(clean.len())).find(|&i| clean[i] == '{') else { return vec![] };
    let def_cast = compile(format!(r"(?<![\w.>])(?P<p>{IDENT})\s*=(?!=)\s*(?:{CAST}\s*)?\(\s*(?P<a>{IDENT})\s*\+\s*(?P<b>{IDENT})\s*\)\s*;"));
    let def_plain = compile(format!(r"(?<![\w.>])(?P<p>{IDENT})\s*=(?!=)\s*(?:{CAST}\s*)?(?P<a>{IDENT})\s*\+\s*(?P<b>{IDENT})\s*;"));
    let else_re = rx(&[&cs(r"\s*(?:else|for|while|do|switch|case|default)\b")], 0);
    let mut result: Vec<Text> = vec![];
    let mut seen: Vec<(Text, Text, Text)> = vec![];
    for pattern in [&def_cast, &def_plain] {
        for definition in finditer(pattern, &clean, opening, end) {
            let (p, a, b) = (grp(&clean, &definition, 1).unwrap(), grp(&clean, &definition, 2).unwrap(), grp(&clean, &definition, 3).unwrap());
            let def_end = definition[1].unwrap();
            let key = (p.to_vec(), a.to_vec(), b.to_vec());
            if p == a || p == b || seen.contains(&key) { continue; }
            seen.push(key);
            let mention = rx(&[&cs(r"(?<![\w.>])"), &escape(p), &cs(r"\b")], 0);
            let ea: String = escape(a).iter().collect();
            let eb: String = escape(b).iter().collect();
            for (shape, rewrite, g1, g2, gk) in uses(&ea, &eb) {
                for use_ in finditer(&shape, &clean, def_end, end) {
                    let (us, ue) = (use_[0].unwrap(), use_[1].unwrap());
                    let r = |ch: char| rfind_ch(&clean, ch, 0, us).map_or(-1, |x| x as isize);
                    let head = (r(';').max(r('{')).max(r('}')) + 1) as usize;
                    let Some(stop) = (ue..clean.len()).find(|&i| clean[i] == ';') else { continue };
                    if head + 1 <= def_end { continue; }
                    if else_re.match_at(sl(&clean, head, us), 0).is_some() { continue; }
                    if search_in(&mention, &clean, head, stop) || search_in(&mention, &clean, head, end) { continue; }
                    if !search_in(&mention, &clean, def_end, head) { continue; }
                    let ws = source[head.min(source.len())..].iter().take_while(|&&c| crate::scan::py_isspace(c)).count();
                    let first = head + ws;
                    let mut new: Text = source[us..ue].to_vec();
                    if rewrite {
                        let cast_src = grp(&clean, &use_, g1).filter(|x| !x.is_empty()).or_else(|| if g2 > 0 { grp(&clean, &use_, g2).filter(|x| !x.is_empty()) } else { None }).unwrap_or(&[]);
                        let mut cast: Text = super::wave3_m_util::strip(cast_src).to_vec();
                        if cast.first() == Some(&'(') { cast.retain(|&c| c != ' '); }
                        let k = grp(&clean, &use_, gk).unwrap();
                        new = super::wave3_m_util::join(&[&cast, b, &cs(" + "), &cast, a, &cs(" + "), k]);
                    }
                    let mut t: Text = sl(source, 0, first).to_vec();
                    t.extend_from_slice(p);
                    t.extend(cs(" = 0; "));
                    t.extend_from_slice(sl(source, first, us));
                    t.extend_from_slice(&new);
                    t.extend_from_slice(sl(source, ue, source.len()));
                    if t != source && !result.contains(&t) { result.push(t); }
                }
            }
        }
    }
    result.into_iter().take(LIMIT).map(|t| (cs(FAMILY), t)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "pointer_sum_cse_barrier.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
