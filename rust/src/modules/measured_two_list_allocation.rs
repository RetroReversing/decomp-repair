//! measured_two_list_allocation.py: a guarded two-list allocation recovered from measured assembly rows.
//! `variants` answers `None` ("keep the Python") where Python raises or compares numbers this port cannot hold
//! (`int(text, 0)` of a leading-zero decimal or of more than 128 bits).
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{contains, group, re, re_m, span};
use super::wave3_m_util::{int0, sub};
use super::{cs, escape};
use crate::pyre::Regex;
use crate::scan::py_isspace;

type Text = Vec<char>;

const NUM: &str = r"(?:0x[0-9a-fA-F]+|[0-9]+)";

fn named<'a>(r: &Regex, t: &'a [char], m: &[Option<usize>], n: &str) -> &'a [char] {
    group(t, m, r.names[n])
}

fn collapse(text: &[char]) -> Text {
    let mut out = vec![];
    for w in text.split(|&c| py_isspace(c)).filter(|w| !w.is_empty()) {
        if !out.is_empty() {
            out.push(' ');
        }
        out.extend_from_slice(w);
    }
    out
}

fn joined(rows: &[(Option<Text>, Option<Text>)], right: bool) -> Text {
    let mut out: Vec<Text> = vec![];
    for (l, r) in rows {
        let side = if right { r } else { l };
        if let Some(t) = side {
            if !t.is_empty() {
                out.push(collapse(t));
            }
        }
    }
    out.join(&'\n')
}

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn defined(all: &[char], x: &[char]) -> bool {
    re_m(&format!(r"^\s*#\s*define\s+{}\b", esc(x))).search(all, 0).is_some()
}

fn text_of(t: &[char]) -> String {
    t.iter().collect()
}

/// `variants(source, name, header, rows)`: `rows` are the `(_, left, right)` rows' `left` and `right` sides.
pub fn variants(
    source: &[char],
    name: &[char],
    header: &[char],
    rows: &[(Option<Text>, Option<Text>)],
) -> Option<Vec<(String, Text)>> {
    let none = Some(vec![]);
    let target = joined(rows, false);
    let candidate = joined(rows, true);
    let target_re = re(&format!(
        r"lw \$s0, (?P<first>{NUM})\(\$v0\)\nmove \$a2, \$a0\nbnez \$s0, [^\n]+\nmove \$s1, \$zero\nlw \$s0, (?P<second>{NUM})\(\$v0\)\nbeqz \$s0, [^\n]+\nnop\nmove \$a0, \$s0\njal (?P<unlink>{IDENT})\nsw \$s0, \(\$a2\)\nlui \$a1, %hi\((?P<global>{IDENT})\)\nlw \$a1, %lo\((?P=global)\)\(\$a1\)\nmove \$a0, \$s0\njal (?P<link>{IDENT})\naddiu \$a1, \$a1, (?P<linkoff>{NUM})\nj [^\n]+\nmove \$v0, \$s1"
    ));
    let cand_re = re(&format!(
        r"lw \$s0, (?P<first>{NUM})\(\$v0\)\nmove \$s1, \$a0\nbnez \$s0, [^\n]+\nmove \$a2, \$zero\nlw \$s0, (?P<second>{NUM})\(\$v0\)\nbeqz \$s0, [^\n]+\nnop\nmove \$a0, \$s0\njal (?P<unlink>{IDENT})\nmove \$a1, \$s1\nsw \$s0, \(\$s1\)"
    ));
    let (Some(t), Some(c)) = (target_re.search(&target, 0), cand_re.search(&candidate, 0)) else { return none };
    for k in ["first", "second", "unlink"] {
        if named(&target_re, &target, &t, k) != named(&cand_re, &candidate, &c, k) {
            return none;
        }
    }
    let Some(mut part) = view(source, name) else { return none };
    if re(r"\b(?:volatile|asm|__asm__)\b").search(&part.clean, 0).is_some() {
        return none;
    }
    let Some(end) = super::pattern_repairs::close(&part.clean, part.opening, '{', '}') else { return none };
    part.end = end;
    let unlink = named(&target_re, &target, &t, "unlink").to_vec();
    let u = esc(&unlink);
    let unlink_word = re(&format!(r"\b{u}\b"));
    if unlink_word.search(header, 0).is_some() || unlink_word.find_all(&part.clean).len() != 2 {
        return none;
    }
    let before = &part.clean[..part.opening];
    let Some(proto) = re(&format!(r"\bM2C_UNK\s+{u}\s*\(\s*void\s*\*\s*,\s*void\s*\*\*\s*\)\s*;")).search(before, 0) else {
        return none;
    };
    let sig_re = re(&format!(
        r"\bs32\s+{}\s*\(\s*void\s*\*\*\s*(?P<out>{IDENT})\s*,\s*s16\s+(?P<priority>{IDENT})\s*\)",
        esc(name)
    ));
    let Some(sig) = sig_re.search(before, 0) else { return none };
    let (out_name, priority) = (named(&sig_re, before, &sig, "out").to_vec(), named(&sig_re, before, &sig, "priority").to_vec());
    let global = named(&target_re, &target, &t, "global").to_vec();
    let link = named(&target_re, &target, &t, "link").to_vec();
    let (g, l, o, un) = (esc(&global), esc(&link), esc(&out_name), u.clone());
    let pattern = re(&format!(
        r"(?P<cursor>{IDENT})\s*=\s*M2C_FIELD\(\s*{g}\s*,\s*void\s*\*\*\s*,\s*(?P<first>{NUM})\s*\)\s*;\s*(?P<success>{IDENT})\s*=\s*0\s*;\s*if\s*\(\s*\(\s*(?P=cursor)\s*!=\s*NULL\s*\)\s*\|\|\s*\(\s*(?P=cursor)\s*=\s*M2C_FIELD\(\s*{g}\s*,\s*void\s*\*\*\s*,\s*(?P<second>{NUM})\s*\)\s*,\s*\(\s*(?P=cursor)\s*!=\s*NULL\s*\)\s*\)\s*\)\s*\{{\s*{un}\(\s*(?P=cursor)\s*,\s*{o}\s*\)\s*;\s*\*\s*{o}\s*=\s*(?P=cursor)\s*;\s*{l}\(\s*(?P=cursor)\s*,\s*{g}\s*\+\s*(?P<linkoff>{NUM})\s*\)\s*;\s*return\s+0\s*;\s*\}}\s*(?P<slow>{IDENT})\s*=\s*M2C_FIELD\(\s*{g}\s*,\s*void\s*\*\*\s*,\s*{NUM}\s*\)\s*;\s*(?P<result>{IDENT})\s*=\s*0\s*;\s*if\s*\(\s*(?P=slow)\s*!=\s*NULL\s*\)\s*\{{"
    ));
    let body = part.body().to_vec();
    let hits = pattern.find_all(&body);
    if hits.len() != 1 {
        return none;
    }
    let m = &hits[0];
    for k in ["first", "second", "linkoff"] {
        let a = int0(named(&pattern, &body, m, k)).ok()??;
        let b = int0(named(&target_re, &target, &t, k)).ok()??;
        if a != b {
            return none;
        }
    }
    let cursor = named(&pattern, &body, m, "cursor").to_vec();
    let slow = named(&pattern, &body, m, "slow").to_vec();
    let success = named(&pattern, &body, m, "success").to_vec();
    let result = named(&pattern, &body, m, "result").to_vec();
    let linkoff = named(&pattern, &body, m, "linkoff").to_vec();
    let mut distinct = vec![cursor.clone(), slow.clone(), success.clone(), result.clone(), out_name.clone(), priority.clone()];
    distinct.sort();
    distinct.dedup();
    if distinct.len() != 6 {
        return none;
    }
    for (typ, var) in [(r"void\s*\*", &cursor), (r"void\s*\*", &slow), ("s32", &success), ("s32", &result)] {
        if re(&format!(r"\b{typ}\s*{}\s*;", esc(var))).search(&body, 0).is_none() {
            return none;
        }
    }
    let Some(slow_decl) = re(&format!(r"\bvoid\s*\*\s*{}\s*;", esc(&slow))).search(&body, 0) else { return none };
    let count = |w: &[char]| re(&format!(r"\b{}\b", esc(w))).find_all(&body).len();
    if count(&result) != 4 || count(&success) != 4 {
        return none;
    }
    let (m_start, m_end) = span(m, 0);
    let rest = &body[m_end..];
    let (r_, s_, sl) = (esc(&result), esc(&success), esc(&slow));
    if re(&format!(r"\b{r_}\s*=\s*{s_}\s*;\s*\}}\s*while\s*\(\s*{sl}\s*!=\s*NULL\s*\)\s*;\s*\}}\s*return\s+{r_}\s*;"))
        .search(rest, 0)
        .is_none()
        || re(&format!(r"\b{s_}\s*=\s*1\s*;")).search(rest, 0).is_none()
    {
        return none;
    }
    if count(&cursor) != 8 {
        return none;
    }
    let (sd0, sd1) = span(&slow_decl, 0);
    if re(&format!(r"\b{sl}\b")).find_all(&body).iter().any(|h| {
        let s = h[0].unwrap();
        s < m_end && !(sd0 <= s && s < sd1) && s < m_start
    }) {
        return none;
    }
    let tail = re(&format!(r"\breturn\s+{r_}\s*;\s*$")).search(&body, 0);
    match tail {
        Some(tl) if tl[0].unwrap() > m_end => {}
        _ => return none,
    }
    let mut all = source.to_vec();
    all.push('\n');
    all.extend_from_slice(header);
    for x in [&cursor, &slow, &success, &result, &out_name, &unlink, &link] {
        if defined(&all, x) {
            return none;
        }
    }
    let original = &source[part.opening + 1..part.end - 1];
    if contains(original, "/*") || contains(original, "//") || contains(original, "#") {
        return none;
    }
    let start = part.opening + 1;
    let replacement: Text = original.to_vec();
    let (cur, outs, lk, gl, lo) = (text_of(&cursor), text_of(&out_name), text_of(&link), text_of(&global), text_of(&linkoff));
    let unl = text_of(&unlink);
    let fast: Text = format!("{unl}({cur}, {outs});\n        *{outs} = {cur};\n        {lk}({cur}, {gl} + {lo});\n        return 0;\n    }}")
        .chars()
        .collect();
    let new_fast: Text = format!("*{outs} = {cur};\n        {unl}({cur});\n        {lk}({cur}, {gl} + {lo});\n    }} else {{")
        .chars()
        .collect();
    let Some(at) = super::pattern_repairs::find_text(&replacement, &fast, 0) else { return none };
    let mut replacement: Text = replacement[..at].to_vec();
    replacement.extend_from_slice(&new_fast);
    replacement.extend_from_slice(&original[at + fast.len()..]);
    let replacement = sub(&re(&format!(r"\bvoid\s*\*\s*{sl}\s*;")), &[], &replacement, 1);
    let replacement = sub(&re(&format!(r"\b{sl}\b")), &cursor, &replacement, 0);
    let tail_re = re(&format!(r"\breturn\s+{r_}\s*;\s*$"));
    let replacement = sub(&tail_re, &cs(&format!("}}\n    return {};\n", text_of(&success))), &replacement, 0);
    Some(vec![(
        "measured_two_list_allocation".to_string(),
        edit(
            source,
            &[
                (proto[0].unwrap(), proto[1].unwrap(), cs(&format!("M2C_UNK {unl}(void *);"))),
                (start, part.end - 1, replacement),
            ],
        ),
    )])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_two_list_allocation.variants" => {
            let side = |x: &str| if x == "none" { None } else { Some(text(x)) };
            let rows: Vec<(Option<Text>, Option<Text>)> = items(a[3])
                .iter()
                .map(|r| {
                    let p = items(r);
                    (side(p[1]), side(p[2]))
                })
                .collect();
            match variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows) {
                None => Some("ni".into()),
                Some(v) => Some(list(&v, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)]))),
            }
        }
        _ => None,
    }
}
