//! pointer_walk_index_repairs.py: m2c's pointer walk over a global array, written back as the indexed `for` loop.
//! Public Python-named functions: `without_unused_padding`, `frame_variants`, `variants`. None of them can raise in Python.
use super::cs;
use super::csource::{blank, find, sub};
use super::integer_repair_support::IDENT;
use super::pattern_repairs::{close, re, re_m};
use super::wave3_m_util::{rstrip, strip};
use crate::pyre::Regex;

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;
const FAMILY: &str = "pointer_walk_index";
const UNSIGNED: &str = r"(?:u32|unsigned(?:[ \t]+int)?)";
const NUMBER: &str = r"\(?\s*(?:\(\s*(?:u32|s32|unsigned(?:\s+int)?|int)\s*\)\s*)?(0[xX][0-9a-fA-F]+|\d+)[uUlL]*\s*\)?";

fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn esc(t: &[char]) -> String {
    super::escape(t).iter().collect()
}
/// A pattern with `$ID`, `$UNS` and the named parts `$C`, `$K`, `$L` (already escaped) filled.
fn pat(s: &str, parts: &[(&str, &str)]) -> Regex {
    let mut p = s.replace("$ID", IDENT).replace("$UNS", UNSIGNED);
    for (k, v) in parts {
        p = p.replace(k, v);
    }
    re(&p)
}
fn pat_m(s: &str, parts: &[(&str, &str)]) -> Regex {
    let mut p = s.replace("$ID", IDENT).replace("$UNS", UNSIGNED);
    for (k, v) in parts {
        p = p.replace(k, v);
    }
    re_m(&p)
}
fn full(s: &str) -> Regex {
    re(&format!("(?:{})\\Z", s.replace("$ID", IDENT).replace("$UNS", UNSIGNED)))
}
fn g(t: &[char], m: &Caps, k: usize) -> Option<Text> {
    match (m[2 * k], m[2 * k + 1]) {
        (Some(a), Some(b)) => Some(t[a..b].to_vec()),
        _ => None,
    }
}
fn gt(t: &[char], m: &Caps, k: usize) -> Text {
    g(t, m, k).unwrap_or_default()
}
fn nonempty(t: Option<Text>) -> Option<Text> {
    t.filter(|x| !x.is_empty())
}
fn join(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}
fn indent_of(t: &[char]) -> Text {
    t.iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect()
}
fn line_from(source: &[char], at: usize) -> &[char] {
    let n = source[..at.min(source.len())].iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1);
    &source[n..]
}

/// `_step(var)`.
fn step(var: &[char]) -> String {
    let v = esc(var);
    format!(r"(?:{v}\s*\+=\s*1|{v}\s*\+\+|\+\+\s*{v}|{v}\s*=\s*{v}\s*\+\s*1)\s*;")
}

/// `_norm(t)`.
fn norm(t: &[char]) -> Text {
    let a = sub(&re(r"\b(?:extern|static|const|volatile)\b"), t, &cs(" "));
    let b = sub(&re(r"\s+"), &a, &cs(" "));
    let mut out: Text = vec![];
    let mut i = 0;
    while i < b.len() {
        if b[i] == ' ' && i + 1 < b.len() && b[i + 1] == '*' {
            out.push('*');
            i += 2;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    strip(&out).to_vec()
}

struct Decl {
    group: Text,
    end: usize,
}

/// `_decl(source, ident, tail)`: the first declaration `type ident<tail>;`.
fn decl(source: &[char], ident: &[char], tail: &str) -> Option<Decl> {
    let r = pat_m(r"^[ \t]*([A-Za-z_][\w \t\*]*?)\b$K\s*$T\s*;", &[("$K", &esc(ident)), ("$T", tail)]);
    let m = r.search(source, 0)?;
    Some(Decl { group: gt(source, &m, 1), end: m[1].unwrap() })
}

/// `_element(...)`: (array element type, cursor pointee type, scalar declaration to widen).
fn element(source: &[char], array: &[char], cursor: &[char], address: bool) -> Option<(Text, Text, Option<Decl>)> {
    let cur = decl(source, cursor, "");
    let cur = cur.and_then(|c| {
        let star = re(r"(.*)\*\s*$").match_at(&c.group, 0)?;
        Some(gt(&c.group, &star, 1))
    });
    let mut arr = decl(source, array, r"\[[^\]]*\]");
    let mut widen = None;
    if arr.is_none() && address {
        let a = decl(source, array, "");
        let word = pat(r"\b$K\b", &[("$K", &esc(array))]);
        if a.is_some() && word.find_all(&blank(source)).len() == 2 {
            widen = a;
            arr = decl(source, array, "");
        }
    }
    let (arr, cur) = (arr?, cur?);
    Some((norm(&arr.group), norm(&cur), widen))
}

/// `_guarded_start(clean, span, before, end, counter, bound)`.
fn guarded_start(clean: &[char], span: (usize, usize), before: &[char], end: usize, counter: &[char], bound: &[char]) -> Option<(usize, usize)> {
    let r = full(r"(?:\(\s*$UNS\s*\)\s*)?($ID)");
    let found = r.match_at(bound, 0)?;
    let limit = gt(bound, &found, 1);
    let limit_decl = decl(&clean[..span.0], &limit, "");
    let counter_decl = decl(&clean[span.0..span.1], counter, "");
    let (ld, cd) = (limit_decl?, counter_decl?);
    if full(r"extern\s+$UNS").match_at(strip(&ld.group), 0).is_none() || full(r"$UNS").match_at(strip(&cd.group), 0).is_none() {
        return None;
    }
    let guard = pat(
        r"\b$C\s*=\s*0\s*;\s*if\s*\(\s*$L\s*!=\s*0[Uu]?\s*\)\s*\{\s*$",
        &[("$C", &st(counter)), ("$L", &st(&limit))],
    )
    .search(before, 0);
    let closing = re(r"\s*\}(?!\s*else\b)").match_at(&clean[end.min(span.1)..span.1], 0);
    match (guard, closing) {
        (Some(gd), Some(c)) => Some((gd[0].unwrap(), end + c[1].unwrap())),
        _ => None,
    }
}

/// `without_unused_padding(source, name)`: drop the generated frame local only when its declaration is its sole use.
pub fn without_unused_padding(source: &[char], name: &[char]) -> Option<Text> {
    let span = find(source, name)?;
    let body = blank(source)[span.0..span.1].to_vec();
    let padding = re_m(r"^[ \t]*u8[ \t]+__repair_frame\s*\[\s*[0-9]+\s*\]\s*;[ \t]*\n?").search(&body, 0)?;
    if re(r"\b__repair_frame\b").find_all(&body).len() == 1 {
        return Some(join(&[&source[..span.0 + padding[0].unwrap()], &source[span.0 + padding[1].unwrap()..]]));
    }
    None
}

fn indexed_variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(span) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let mut result = vec![];
    let region = &clean[span.0..span.1];
    let init_tail = r"\s*=\s*(?:&\s*($ID)(?:\s*\[\s*0\s*\])?|($ID))\s*;";
    for dm in re(r"\bdo\s*\{").find_all(region) {
        let opening = span.0 + dm[1].unwrap() - 1;
        let Some(end) = close(&clean, opening, '{', '}') else { continue };
        let tail_re = re(&format!(r"\s*while\s*\(\s*({IDENT})\s*<\s*([^;]+?)\s*\)\s*;"));
        let Some(tail) = tail_re.match_at(&clean[end..span.1], 0) else { continue };
        let tail_text = &clean[end..span.1];
        let counter = gt(tail_text, &tail, 1);
        let bound = strip(&gt(tail_text, &tail, 2)).to_vec();
        let constant = full(NUMBER).match_at(&bound, 0);
        let mut loop_end = end + tail[1].unwrap();
        let before = &clean[span.0..dm[0].unwrap() + span.0];
        let cs_ = st(&counter);
        let first = pat(&format!(r"\b$C\s*=\s*0\s*;\s*($ID){init_tail}\s*$"), &[("$C", &esc(&counter))]);
        let mut init = first.search(before, 0);
        if init.is_none() {
            init = pat(&format!(r"\b($ID){init_tail}\s*$C\s*=\s*0\s*;\s*$"), &[("$C", &esc(&counter))]).search(before, 0);
        }
        let mut start: Option<usize> = init.as_ref().map(|i| i[0].unwrap());
        if constant.is_none() {
            init = pat(&format!(r"\b($ID){init_tail}\s*$"), &[]).search(before, 0);
            let guarded = init.as_ref().and_then(|i| guarded_start(&clean, span, &before[..i[0].unwrap()], loop_end, &counter, &bound));
            let Some((s, e)) = guarded else { continue };
            start = Some(s);
            loop_end = e;
        } else if init.is_none() || !re(r"[1-9a-fA-F]").search(&gt(&bound, constant.as_ref().unwrap(), 1), 0).is_some() {
            continue;
        }
        let init = init.unwrap();
        let cursor = gt(before, &init, 1);
        let address = nonempty(g(before, &init, 2));
        let array = address.clone().or_else(|| g(before, &init, 3)).unwrap_or_default();
        if cursor == counter {
            continue;
        }
        let Some((t0, t1, widen)) = element(source, &array, &cursor, address.is_some()) else { continue };
        if t0 != t1 {
            continue;
        }
        let body = &clean[opening + 1..end - 1];
        let steps_re = pat(
            &format!(r"\s*(?:{}\s*{}|{}\s*{})\s*$", step(&counter), step(&cursor), step(&cursor), step(&counter)),
            &[],
        );
        let Some(steps) = steps_re.search(body, 0) else { continue };
        let inner = &body[..steps[0].unwrap()];
        let kw = re(r"\b(?:continue|break|goto)\b").search(inner, 0).is_some()
            || pat(r"\b$C\s*(?:(?:[-+*/%|&^]|<<|>>)?=(?!=)|\+\+|--)", &[("$C", &cs_)]).search(inner, 0).is_some()
            || pat(r"(?:&|\+\+|--)\s*\b$C\b", &[("$C", &cs_)]).search(&clean[span.0..end], 0).is_some();
        if kw {
            continue;
        }
        let cur_s = esc(&cursor);
        let uses = pat(r"\b$K\b", &[("$K", &cur_s)]).find_all(inner);
        let derefs = pat(
            r"(?<![\w)\]])\*\s*$K\b(?!\s*(?:\[|\+\+|--|[-+*/|&^]?=(?!=)))",
            &[("$K", &cur_s)],
        )
        .find_all(inner);
        if uses.is_empty() || uses.len() != derefs.len() || pat(r"(?:&|\+\+|--)\s*\*\s*$K\b", &[("$K", &st(&cursor))]).search(inner, 0).is_some() {
            continue;
        }
        if pat(r"\b$K\b", &[("$K", &cur_s)]).search(&clean[end..span.1], 0).is_some() {
            continue;
        }
        let mut body_src = source[opening + 1..opening + 1 + steps[0].unwrap()].to_vec();
        for d in derefs.iter().rev() {
            body_src = join(&[&body_src[..d[0].unwrap()], &cs(&format!("{}[{}]", st(&array), cs_)), &body_src[d[1].unwrap()..]]);
        }
        let start = start.unwrap() + span.0;
        let indent = indent_of(line_from(source, start));
        if constant.is_none() {
            let loop_indent = indent_of(line_from(source, span.0 + dm[0].unwrap()));
            if loop_indent.starts_with(&indent) && loop_indent != indent {
                let r = re_m(&format!("^{}", esc(&loop_indent[indent.len()..])));
                body_src = sub(&r, &body_src, &[]);
            }
        }
        let loop_text = join(&[
            &cs(&format!("for ({c} = 0; {c} < {b}; {c}++) {{", c = cs_, b = st(&bound))),
            rstrip(&body_src),
            &cs("\n"),
            &indent,
            &cs("}"),
        ]);
        let mut text = join(&[&source[..start], &loop_text, &source[loop_end..]]);
        if let Some(w) = widen {
            if w.end > start {
                continue;
            }
            let at = w.end - 1;
            text = join(&[&text[..at], &cs("[]"), &text[at..]]);
        }
        result.push((FAMILY.to_string(), text));
    }
    result.truncate(4);
    result
}

fn scalar_size(kind: &[char]) -> Option<usize> {
    Some(match st(kind).as_str() {
        "s8" | "u8" | "char" => 1,
        "s16" | "u16" | "short" => 2,
        "s32" | "u32" | "int" | "f32" | "float" => 4,
        _ => return None,
    })
}

fn byte_cursor_variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(span) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let mut result = vec![];
    let region = &clean[span.0..span.1];
    let run_re = re(&format!(r"(?:[ \t]*{IDENT}\s*=\s*(?:0|(?&)\s*{IDENT})\s*;[ \t]*\n?)+[ \t]*$"));
    let init_re = re(&format!(r"({IDENT})\s*=\s*(0|(?&)\s*({IDENT}))\s*;"));
    'dos: for dm in re(r"\bdo\s*\{").find_all(region) {
        let opening = span.0 + dm[1].unwrap() - 1;
        let Some(end) = close(&clean, opening, '{', '}') else { continue };
        let tail_text = &clean[end..span.1];
        let tail_re = re(&format!(r"\s*while\s*\(\s*({IDENT})\s*==\s*0[uU]?\s*\)\s*;"));
        let Some(tail) = tail_re.match_at(tail_text, 0) else { continue };
        let counter = gt(tail_text, &tail, 1);
        let cstr = st(&counter);
        let loop_end = end + tail[1].unwrap();
        let before = &clean[span.0..span.0 + dm[0].unwrap()];
        let Some(run) = run_re.search(before, 0) else { continue };
        let run_text = &before[run[0].unwrap()..run[1].unwrap()];
        let inits: Vec<(Text, Text, Text)> =
            init_re.find_all(run_text).iter().map(|m| (gt(run_text, m, 1), gt(run_text, m, 2), gt(run_text, m, 3))).collect();
        let mut cursors: Vec<(Text, Text)> = vec![];
        for (c, value, gl) in &inits {
            if *value != cs("0") {
                match cursors.iter_mut().find(|(k, _)| k == c) {
                    Some(slot) => slot.1 = gl.clone(),
                    None => cursors.push((c.clone(), gl.clone())),
                }
            }
        }
        let zeros: Vec<&Text> = inits.iter().filter(|(_, v, _)| *v == cs("0")).map(|(c, _, _)| c).collect();
        if zeros != [&counter] || cursors.is_empty() || cursors.len() != inits.len() - 1 || cursors.iter().any(|(c, _)| *c == counter) {
            continue;
        }
        let mut types: Vec<(Text, Text)> = vec![];
        for (cursor, glob) in &cursors {
            let kind = decl(source, glob, "").map(|d| norm(&d.group)).unwrap_or_default();
            let word = pat(r"\b$K\b", &[("$K", &esc(glob))]);
            if scalar_size(&kind).is_none() || word.find_all(region).len() != 1 {
                continue 'dos;
            }
            types.push((cursor.clone(), kind));
        }
        let kind_of = |c: &Text| types.iter().find(|(k, _)| k == c).unwrap().1.clone();
        let body = &clean[opening + 1..end - 1];
        let alts: Vec<String> = cursors
            .iter()
            .map(|(c, _)| format!(r"{}\s*\+=\s*{}", esc(c), scalar_size(&kind_of(c)).unwrap()))
            .collect();
        let steps_re = re(&format!(r"(?:\s*(?:{}|{}\s*\+=\s*1)\s*;)+\s*$", alts.join("|"), esc(&counter)));
        let Some(steps) = steps_re.search(body, 0) else { continue };
        let steps_text = &body[steps[0].unwrap()..steps[1].unwrap()];
        let mut got: Vec<Text> = re(&format!(r"({IDENT})\s*\+=")).find_all(steps_text).iter().map(|m| gt(steps_text, m, 1)).collect();
        let mut want: Vec<Text> = vec![counter.clone()];
        want.extend(cursors.iter().map(|(c, _)| c.clone()));
        got.sort();
        want.sort();
        if got != want {
            continue;
        }
        let inner = &body[..steps[0].unwrap()];
        let after = &clean[loop_end..span.1];
        let word_c = pat(r"\b$K\b", &[("$K", &esc(&counter))]);
        if re(r"\b(?:continue|break|goto)\b").search(inner, 0).is_some()
            || word_c.search(&join(&[inner, after]), 0).is_some()
            || cursors.iter().any(|(c, _)| pat(r"\b$K\b", &[("$K", &esc(c))]).search(after, 0).is_some())
        {
            continue;
        }
        let mut body_src = source[opening + 1..opening + 1 + steps[0].unwrap()].to_vec();
        for (cursor, glob) in &cursors {
            let kind = kind_of(cursor);
            let read = pat(
                r"\*\s*\(\s*$T\s*\*\s*\)\s*$K\b(?!\s*[\[+\-])",
                &[("$T", &esc(&kind)), ("$K", &esc(cursor))],
            );
            let ours = pat(r"\b$K\b", &[("$K", &esc(cursor))]).find_all(inner).len();
            if read.find_all(inner).len() != ours {
                continue 'dos;
            }
            let repl = cs(&format!("(({} *)&{})[{}]", st(&kind), st(glob), cstr));
            body_src = sub(&read, &body_src, &repl);
        }
        let mut start = span.0 + run[0].unwrap();
        if source[start] == ' ' || source[start] == '\t' {
            start += indent_of(&source[start..]).len();
        }
        let indent = indent_of(line_from(source, span.0 + dm[0].unwrap()));
        let loop_text = join(&[&cs(&format!("for ({c} = 0; {c} < 1U; {c}++) {{", c = cstr)), rstrip(&body_src), &cs("\n"), &indent, &cs("}")]);
        result.push((FAMILY.to_string(), join(&[&source[..start], &loop_text, &source[loop_end..]])));
    }
    result.truncate(2);
    result
}

/// `frame_variants(source, name)`: the indexed loop with the frame cleanup first (the text is `None` where Python's
/// `without_unused_padding` answers `None` for the rewritten text).
pub fn frame_variants(source: &[char], name: &[char]) -> Vec<(String, Option<Text>)> {
    if without_unused_padding(source, name).is_none() {
        return vec![];
    }
    let indexed = indexed_variants(source, name);
    let mut out: Vec<(String, Option<Text>)> = indexed.iter().map(|(f, t)| (f.clone(), without_unused_padding(t, name))).collect();
    out.extend(indexed.into_iter().map(|(f, t)| (f, Some(t))));
    out
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Option<Text>)> {
    let mut out = frame_variants(source, name);
    if out.is_empty() {
        out = indexed_variants(source, name).into_iter().map(|(f, t)| (f, Some(t))).collect();
    }
    out.extend(byte_cursor_variants(source, name).into_iter().map(|(f, t)| (f, Some(t))));
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let pairs = |v: Vec<(String, Option<Text>)>| list(&v, |(f, t)| tuple(&[s(&cs(f)), opt(t.as_ref(), |x| s(x))]));
    match name {
        "pointer_walk_index_repairs.variants" => Some(pairs(variants(&text(a[0]), &text(a[1])))),
        "pointer_walk_index_repairs.frame_variants" => Some(pairs(frame_variants(&text(a[0]), &text(a[1])))),
        "pointer_walk_index_repairs.without_unused_padding" => {
            Some(opt(without_unused_padding(&text(a[0]), &text(a[1])).as_ref(), |x| s(x)))
        }
        _ => None,
    }
}

