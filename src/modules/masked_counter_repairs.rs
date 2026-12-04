//! masked_counter_repairs.py: byte counters and byte parameters m2c wrote as masked words (`masked_counter_loop`,
//! `byte_parameter_sign`). Complete for every argument except where Python raises (`int('010', 0)` on a limit or start
//! written with a leading zero, or a constant beyond 128 bits): those answer `None` (keep the Python).
use super::csource::{blank, find, find_char, sl, strip, sub};
use super::integer_repair_support::IDENT;
use super::pattern_repairs::{close, re};
use super::wave3_m_util::{fullmatch, grp, int0, rfind_ch, span};
use super::{cs, escape};
use crate::pyre::DOTALL;

type Text = Vec<char>;
type Edit = (usize, usize, Text);

const MASK: &str = r"(?:0[xX][fF]{2}(?:[fF]{2})?|255|65535)";

fn narrow_of(mask: &[char]) -> &'static str {
    let m: String = mask.iter().collect::<String>().to_lowercase();
    if m == "0xff" || m == "255" { "u8" } else { "u16" }
}

struct Body { span: (usize, usize), clean: Text, opening: usize, end: usize }

fn body_of(source: &[char], name: &[char]) -> Option<Body> {
    let sp = find(source, name)?;
    let clean = blank(source);
    let opening = find_char(&clean, '{', sp.0);
    // `clean.find('{', span[0], span[1])`: the brace must lie before span[1]
    if opening < 0 || opening as usize >= sp.1 { return None; }
    let opening = opening as usize;
    let end = close(&clean, opening, '{', '}')?;
    Some(Body { span: sp, clean, opening, end })
}

fn unwrap(text: &[char]) -> Text {
    let mut t = strip(text).to_vec();
    while t.first() == Some(&'(') && close(&t, 0, '(', ')') == Some(t.len()) {
        t = strip(sl(&t, 1, t.len() - 1)).to_vec();
    }
    let t = sub(&re(r"^\((?:u8|u16|s32|u32|unsigned char|unsigned short)\)\s*"), &t, &[]);
    strip(&t).to_vec()
}

fn apply(source: &[char], edits: &[Edit]) -> Text {
    let mut e = edits.to_vec();
    e.sort();
    e.reverse();
    let mut s = source.to_vec();
    for (a, b, t) in e {
        let a = a.min(s.len());
        let tail: Text = if b >= s.len() { vec![] } else { s[b..].to_vec() };
        s.truncate(a);
        s.extend(t);
        s.extend(tail);
    }
    s
}

fn word_re(pre: &str, name: &[char], post: &str) -> crate::pyre::Regex {
    re(&format!("{pre}{}{post}", escape(name).iter().collect::<String>()))
}

/// `byte_parameters(source, name)`.
pub fn byte_parameters(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(Body { span: sp, clean, opening, end }) = body_of(source, name) else { return vec![] };
    let signature = match rfind_ch(&clean, '(', sp.0, opening) { Some(s) => s, None => return vec![] };
    let mut result = vec![];
    let head = re(&format!(r"\b(s8|s16|signed char|short)\s+({IDENT})\s*(?=[,)])"));
    let region = sl(&clean, signature, opening).to_vec();
    for hit in head.find_all(&region) {
        let kind: String = grp(&region, &hit, 1).unwrap().iter().collect();
        let param: String = grp(&region, &hit, 2).unwrap().iter().collect();
        let narrow = if kind == "s8" || kind == "signed char" { "u8" } else { "u16" };
        let mask = if narrow == "u8" { r"0[xX][fF]{2}|255" } else { r"0[xX][fF]{4}|65535" };
        let width = if narrow == "u8" { r"[su]8|(?:un)?signed char|char" } else { r"[su]16|(?:unsigned )?short" };
        let body = sl(&clean, opening, end).to_vec();
        let uses = re(&format!(r"(?<![\w.>]){param}\b")).find_all(&body).len();
        let masked = re(&format!(
            r"(?<![\w\])])\(\s*{param}\s*&\s*(?:{mask})\s*\)|(?:(?<=[=(,])|(?<=return))\s*{param}\s*&\s*(?:{mask})\s*(?=[;),])"
        )).find_all(&body);
        let stored = re(&format!(
            r"(?:M2C_FIELD\([^;]*?,\s*(?:{width})\s*\*\s*,[^;]*?\)|\*\s*\(\s*(?:{width})\s*\*\s*\)[^;=]*?)\s*=\s*{param}\s*;"
        )).find_all(&body);
        if uses == 0 || uses != masked.len() + stored.len() || masked.is_empty() { continue; }
        let mut edits: Vec<Edit> = vec![(signature + span(&hit, 1).0, signature + span(&hit, 1).1, cs(narrow))];
        for m in &masked {
            let (a, b) = span(m, 0);
            let mut r = if body[a].is_whitespace() { cs(" ") } else { vec![] };
            r.extend(cs(&param));
            edits.push((opening + a, opening + b, r));
        }
        result.push(("byte_parameter_sign".to_string(), apply(source, &edits)));
    }
    result
}

fn dedent(body: &[char]) -> Text {
    let mut t = body.to_vec();
    while t.last().is_some_and(|&c| crate::scan::py_isspace(c)) { t.pop(); }
    let mut out = vec![];
    for (k, line) in t.split(|&c| c == '\n').enumerate() {
        if k > 0 { out.push('\n'); }
        if line.starts_with(&cs("    ")) { out.extend_from_slice(&line[4..]); } else { out.extend_from_slice(line); }
    }
    out
}

fn rstrip(t: &[char]) -> Text {
    let mut t = t.to_vec();
    while t.last().is_some_and(|&c| crate::scan::py_isspace(c)) { t.pop(); }
    t
}

fn j(parts: &[&[char]]) -> Text { parts.iter().flat_map(|p| p.iter().copied()).collect() }

/// `counter_loops(source, name)`.
pub fn counter_loops(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(Body { clean, opening, end, .. }) = body_of(source, name) else { return vec![] };
    let mut result = vec![];
    let region = sl(&clean, opening, end).to_vec();
    let tail_re = crate::modules::rx(&[&cs(r"\s*while\s*\((.*?)\)\s*;")], DOTALL);
    for d in re(r"\bdo\s*\{").find_all(&region) {
        let (dstart, dend) = span(&d, 0);
        let start = opening + dend - 1;
        let Some(stop) = close(&clean, start, '{', '}') else { continue };
        let after = sl(&clean, stop, end);
        let Some(tail) = tail_re.match_at(after, 0) else { continue };
        let tail1 = grp(after, &tail, 1).unwrap();
        let (t1s, _) = span(&tail, 1);
        let Some(cond) = fullmatch(&[&cs(&format!(r"\s*(?:\(\s*u32\s*\)\s*)?\(\s*({IDENT})\s*&\s*({MASK})\s*\)\s*<\s*(.+?)\s*"))], DOTALL, tail1) else { continue };
        let var = grp(tail1, &cond, 1).unwrap().to_vec();
        let narrow = narrow_of(grp(tail1, &cond, 2).unwrap());
        let limit = grp(tail1, &cond, 3).unwrap().to_vec();
        let v: String = var.iter().collect();
        let inner = sl(&clean, start + 1, stop - 1);
        let step_re = re(&format!(r"\n[ \t]*{v}\s*(?:\+=\s*1|\+\+)\s*;(?:\s*\n[ \t]*({IDENT})\s*=\s*{v}\s*&\s*{MASK}\s*;)?\s*$"));
        let Some(step) = step_re.search(inner, 0) else { continue };
        let copy: Option<Text> = grp(inner, &step, 1).map(|x| x.to_vec());
        let c: String = copy.as_ref().map(|x| x.iter().collect()).unwrap_or_default();
        // m2c's guard around the loop
        let guard_open = match rfind_ch(&clean, '{', opening, opening + dstart) { Some(g) => g, None => continue };
        let nl = clean[..guard_open.min(clean.len())].iter().rposition(|&x| x == '\n');
        let gtext = match nl { Some(n) => sl(&clean, n, guard_open), None => &clean[0..0] }.to_vec();
        let guard = crate::modules::rx(&[&cs(r"\bif\s*\((.*)\)\s*$")], DOTALL).search(&gtext, 0);
        let between = sl(&clean, guard_open + 1, opening + dstart).to_vec();
        let guard_close = close(&clean, guard_open, '{', '}');
        let (Some(guard), Some(guard_close)) = (guard, guard_close) else { continue };
        if !strip(sl(&clean, stop + span(&tail, 0).1, guard_close.saturating_sub(1))).is_empty() { continue; }
        if !strip(&between).is_empty() {
            let ok = copy.is_some() && fullmatch(&[&cs(&format!(r"\s*{c}\s*=\s*0(?:\s*&\s*{MASK})?\s*;\s*"))], 0, &between).is_some();
            if !ok { continue; }
        }
        let g1 = grp(&gtext, &guard, 1).unwrap().to_vec();
        let Some(entry) = fullmatch(&[&cs(r"\s*(.+?)\s*<\s*(.+?)\s*")], DOTALL, &g1) else { continue };
        if unwrap(grp(&g1, &entry, 2).unwrap()) != unwrap(&limit) { continue; }
        let Some(if_start) = rfind_str_in(&clean, "if", guard_open) else { continue };
        let init_re = re(&format!(r"\n([ \t]*){v}\s*=\s*0\s*;\s*$"));
        let head = sl(&clean, 0, if_start).to_vec();
        let Some(init) = init_re.search(&head, 0) else { continue };
        let init_start = span(&init, 0).0;
        let before = sl(&clean, opening + 1, init_start).to_vec();
        let left = strip(grp(&g1, &entry, 1).unwrap()).to_vec();
        if left != cs("0") {
            let zero = word_re(r"\bif\s*\(\s*", &left, r"\s*!=\s*0\s*\)\s*\{").search(&before, 0);
            let Some(zero) = zero else { continue };
            let zend = span(&zero, 0).1;
            let Some(block_end) = close(&clean, opening + 1 + zend - 1, '{', '}') else { continue };
            if !strip(sl(&clean, block_end, init_start)).is_empty() { continue; }
            let ret = sl(&clean, opening + 1 + zend, block_end - 1);
            if re(r"\breturn\s*;\s*$").search(ret, 0).is_none() { continue; }
            let mid = sl(&clean, opening + 1 + zend, init_start);
            if word_re(r"(?<![\w.>])", &left, r"\s*=(?!=)").search(mid, 0).is_some() { continue; }
        }
        let outside = j(&[sl(&clean, opening + 1, init_start), sl(&clean, guard_close, end)]);
        let mut names = vec![v.clone()];
        if copy.is_some() { names.push(c.clone()); }
        let strip_decl = |n: &str| sub(&re(&format!(r"\b{IDENT}\s+\**{n}\s*;")), &outside, &[]);
        if names.iter().any(|n| re(&format!(r"(?<![\w.>]){n}\b(?!\s+{IDENT})")).search(&strip_decl(n), 0).is_some()) { continue; }
        let mut body = sl(source, start + 1, start + 1 + span(&step, 0).0).to_vec();
        if copy.is_some() { body = sub(&re(&format!(r"(?<![\w.>]){c}\b")), &body, &var); }
        body = sub(&re(&format!(r"\(\s*{v}\s*&\s*{MASK}\s*\)")), &body, &var);
        let indent = grp(&head, &init, 1).unwrap().to_vec();
        let limit_text = sl(source, stop + t1s + span(&cond, 3).0, stop + t1s + span(&cond, 3).1);
        let loop_ = j(&[&indent, &cs(&format!("for ({v} = 0; {v} < ")), limit_text, &cs(&format!("; {v}++) {{")), &dedent(&body), &cs("\n"), &indent, &cs("}")]);
        let mut edits: Vec<Edit> = vec![(init_start + 1, guard_close, loop_)];
        let decl_pre = sl(&clean, opening, init_start).to_vec();
        let decl_re = crate::modules::rx(&[&cs(&format!(r"^([ \t]*)(?:s32|u32|int|unsigned int|s16|u16)\s+({v})\s*;"))], crate::pyre::MULTILINE);
        let Some(decl) = decl_re.search(&decl_pre, 0) else { continue };
        edits.push((opening + span(&decl, 0).0, opening + span(&decl, 0).1, j(&[grp(&decl_pre, &decl, 1).unwrap(), &cs(&format!("{narrow} {v};"))])));
        if copy.is_some() {
            let cre = crate::modules::rx(&[&cs(&format!(r"^[ \t]*(?:s32|u32|int|unsigned int|s16|u16|u8)\s+{c}\s*;[ \t]*\n"))], crate::pyre::MULTILINE);
            if let Some(cd) = cre.search(&decl_pre, 0) { edits.push((opening + span(&cd, 0).0, opening + span(&cd, 0).1, vec![])); }
        }
        result.push(("masked_counter_loop".to_string(), apply(source, &edits)));
    }
    result
}

/// `clean.rfind(word, 0, end)` for a string of more than one character.
fn rfind_str_in(t: &[char], w: &str, end: usize) -> Option<usize> {
    let w = cs(w);
    let end = end.min(t.len());
    if end < w.len() { return None; }
    (0..=end - w.len()).rev().find(|&i| t[i..i + w.len()] == w[..])
}

/// `unguarded_loops(source, name)`; `None` where Python raises (a constant written with a leading zero or beyond 128 bits).
pub fn unguarded_loops(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(Body { clean, opening, end, .. }) = body_of(source, name) else { return Some(vec![]) };
    let mut result = vec![];
    let region = sl(&clean, opening, end).to_vec();
    let tail_re = crate::modules::rx(&[&cs(r"\s*while\s*\((.*?)\)\s*;")], DOTALL);
    let num = r"(?:0[xX][0-9a-fA-F]+|\d+)";
    for d in re(r"\bdo\s*\{").find_all(&region) {
        let (dstart, dend) = span(&d, 0);
        let start = opening + dend - 1;
        let Some(stop) = close(&clean, start, '{', '}') else { continue };
        let after = sl(&clean, stop, end);
        let Some(tail) = tail_re.match_at(after, 0) else { continue };
        let tail1 = grp(after, &tail, 1).unwrap();
        let (t1s, _) = span(&tail, 1);
        let Some(cond) = fullmatch(&[&cs(&format!(r"\s*(?:\(\s*u32\s*\)\s*)?\(\s*({IDENT})\s*&\s*({MASK})\s*\)\s*<\s*(0[xX][0-9a-fA-F]+|\d+)[uU]?\s*"))], DOTALL, tail1) else { continue };
        let var = grp(tail1, &cond, 1).unwrap().to_vec();
        let narrow = narrow_of(grp(tail1, &cond, 2).unwrap());
        let limit = int0(grp(tail1, &cond, 3).unwrap()).ok()??;
        let v: String = var.iter().collect();
        let inner = sl(&clean, start + 1, stop - 1);
        let step_re = re(&format!(r"\n[ \t]*{v}\s*(?:\+=\s*1|\+\+)\s*;(?:\s*\n[ \t]*({IDENT})\s*=\s*{v}\s*&\s*{MASK}\s*;)?\s*$"));
        let Some(step) = step_re.search(inner, 0) else { continue };
        let copy: Option<Text> = grp(inner, &step, 1).map(|x| x.to_vec());
        let c: String = copy.as_ref().map(|x| x.iter().collect()).unwrap_or_default();
        let setup_re = re(&format!(r"\n([ \t]*){v}\s*=\s*({num})\s*;[ \t]*\n{}[ \t]*$", if copy.is_some() {
            format!(r"[ \t]*{c}\s*=\s*(?:{num})(?:\s*&\s*{MASK})?\s*;[ \t]*\n")
        } else { String::new() }));
        let head = sl(&clean, 0, opening + dstart).to_vec();
        let Some(setup) = setup_re.search(&head, 0) else { continue };
        let k = int0(grp(&head, &setup, 2).unwrap()).ok()??;
        if k >= limit { continue; }
        let setup_start = span(&setup, 0).0;
        let outside = j(&[sl(&clean, opening + 1, setup_start), sl(&clean, stop + span(&tail, 0).1, end)]);
        let mut names = vec![v.clone()];
        if copy.is_some() { names.push(c.clone()); }
        let strip_decl = |n: &str| sub(&re(&format!(r"\b{IDENT}\s+\**{n}\s*;")), &outside, &[]);
        if names.iter().any(|n| re(&format!(r"(?<![\w.>]){n}\b(?!\s+{IDENT})")).search(&strip_decl(n), 0).is_some()) { continue; }
        let mut body = sl(source, start + 1, start + 1 + span(&step, 0).0).to_vec();
        if copy.is_some() { body = sub(&re(&format!(r"(?<![\w.>]){c}\b")), &body, &var); }
        body = sub(&re(&format!(r"\(\s*{v}\s*&\s*{MASK}\s*\)")), &body, &var);
        let indent = grp(&head, &setup, 1).unwrap().to_vec();
        let limit_text = sl(source, stop + t1s + span(&cond, 3).0, stop + t1s + span(&cond, 3).1);
        let loop_ = j(&[&indent, &cs(&format!("for ({v} = ")), grp(&head, &setup, 2).unwrap(), &cs(&format!("; {v} < ")), limit_text,
            &cs(&format!("; {v}++) {{")), &rstrip(&body), &cs("\n"), &indent, &cs("}")]);
        let mut edits: Vec<Edit> = vec![(setup_start + 1, stop + span(&tail, 0).1, loop_)];
        let decl_pre = sl(&clean, opening, setup_start).to_vec();
        let decl_re = crate::modules::rx(&[&cs(&format!(r"^([ \t]*)(?:s32|u32|int|unsigned int|s16|u16)\s+({v})\s*;"))], crate::pyre::MULTILINE);
        let Some(decl) = decl_re.search(&decl_pre, 0) else { continue };
        edits.push((opening + span(&decl, 0).0, opening + span(&decl, 0).1, j(&[grp(&decl_pre, &decl, 1).unwrap(), &cs(&format!("{narrow} {v};"))])));
        if copy.is_some() {
            let cre = crate::modules::rx(&[&cs(&format!(r"^[ \t]*(?:s32|u32|int|unsigned int|s16|u16|u8)\s+{c}\s*;[ \t]*\n"))], crate::pyre::MULTILINE);
            if let Some(cd) = cre.search(&decl_pre, 0) { edits.push((opening + span(&cd, 0).0, opening + span(&cd, 0).1, vec![])); }
        }
        result.push(("masked_counter_loop".to_string(), apply(source, &edits)));
    }
    Some(result)
}

/// `variants(source, name)`; `None` where `unguarded_loops` raises in Python.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let params = byte_parameters(source, name);
    let mut loops = counter_loops(source, name);
    loops.extend(unguarded_loops(source, name)?);
    let mut both: Vec<(String, Text)> = vec![];
    for (_, first) in &params {
        let mut x = counter_loops(first, name);
        x.extend(unguarded_loops(first, name)?);
        both.extend(x.into_iter().map(|(_, o)| ("masked_counter_loop".to_string(), o)));
    }
    let mut all = both;
    all.extend(loops);
    all.extend(params);
    all.truncate(4);
    Some(all)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let out = |v: Option<Vec<(String, Text)>>| match v {
        Some(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
        None => "ni".into(),
    };
    Some(match name {
        "masked_counter_repairs.variants" => out(variants(&text(a[0]), &text(a[1]))),
        "masked_counter_repairs.byte_parameters" => out(Some(byte_parameters(&text(a[0]), &text(a[1])))),
        "masked_counter_repairs.counter_loops" => out(Some(counter_loops(&text(a[0]), &text(a[1])))),
        "masked_counter_repairs.unguarded_loops" => out(unguarded_loops(&text(a[0]), &text(a[1]))),
        _ => return None,
    })
}
