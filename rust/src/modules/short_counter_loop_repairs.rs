//! short_counter_loop_repairs.py: m2c's shifted halfword counter, as the `s16` loop counter it was.
//! Complete for every argument (no `None`/keep-Python domain). `variants(source, name)`.
use super::csource::{blank, find};
use super::pattern_repairs::{close, finditer, re, re_m, slice, Edit};
use super::wave3_m_util::{find_ch, grp, span, strip, sub};
use super::{cs, escape};

type Text = Vec<char>;

const FAMILY: &str = "short_counter_loop";
const I: &str = r"[A-Za-z_]\w*";

fn st(t: &[char]) -> String {
    t.iter().collect()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(span_) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(opening) = find_ch(&clean, '{', span_.0, span_.1) else { return vec![] };
    let Some(end) = close(&clean, opening, '{', '}') else { return vec![] };
    let shape = re_m(&format!(
        r"^(?P<ind>[ \t]*)(?P<shift>{I})\s*=\s*(?P<start>\d+)\s*<<\s*0x10;[ \t]*\n(?P<between>(?:[^\n;{{}}]*;[ \t]*\n)*?)[ \t]*do\s*\{{[ \t]*\n(?P<body>(?:[^\n{{}}]*;[ \t]*\n)*?)[ \t]*(?P<temp>{I})\s*=\s*(?P<count>{I})\s*\+\s*1;[ \t]*\n[ \t]*(?P=count)\s*=\s*(?P=temp);[ \t]*\n[ \t]*(?P=shift)\s*=\s*(?P=count)\s*<<\s*0x10;[ \t]*\n[ \t]*\}}\s*while\s*\(\s*(?P=temp)\s*<\s*(?P<limit>[^)]+)\);[ \t]*\n"
    ));
    let mut result: Vec<(Text, Text)> = vec![];
    for hit in finditer(&shape, &clean, opening, end) {
        let g = |n: usize| grp(&clean, &hit, n).unwrap().to_vec();
        let (ind, shift, start, temp, count, limit) = (g(1), g(2), g(3), g(6), g(7), g(8));
        let (t, c, sh) = (st(&temp), st(&count), st(&shift));
        if re(&format!(r"\b(?:s16|short)\s+{t}\s*;")).search(slice(&clean, opening, end), 0).is_none() {
            continue;
        }
        let (bs, be) = span(&hit, 5);
        let body = source[bs..be].to_vec();
        if re(&format!(r"\b(?:{t}|{c})\b")).search(&body, 0).is_some() {
            continue;
        }
        let body = sub(&re(&format!(r"\(\s*{sh}\s*>>\s*0x10\s*\)|\b{sh}\s*>>\s*0x10")), &temp, &body, 0);
        if re(&format!(r"\b{sh}\b")).search(&body, 0).is_some() {
            continue;
        }
        let (ns, ne) = span(&hit, 4);
        let between = &source[ns..ne];
        let hs = hit[0].unwrap();
        let before = slice(&clean, opening, hs);
        let init = re_m(&format!(r"^[ \t]*{c}\s*=\s*{}\s*;[ \t]*\n", st(&start))).find_all(before);
        let mut lp: Text = between.to_vec();
        lp.extend(cs(&format!(
            "{}for ({t} = {}; {t} < {}; {t}++) {{\n",
            st(&ind),
            st(&start),
            st(strip(&limit))
        )));
        lp.extend_from_slice(&body);
        lp.extend(cs(&format!("{}}}\n", st(&ind))));
        let mut text: Text = source[..hs].to_vec();
        text.extend_from_slice(&lp);
        text.extend_from_slice(&source[hit[1].unwrap()..]);
        if let Some(last) = init.last() {
            let (a, b) = (opening + last[0].unwrap(), opening + last[1].unwrap());
            let mut cut = text[..a].to_vec();
            cut.extend_from_slice(&text[b..]);
            text = cut;
        }
        result.push((cs(FAMILY), text));
    }
    result.truncate(2);
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "short_counter_loop_repairs.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
