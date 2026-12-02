//! retry_goto_scope_repairs.py: a retry `goto` that leaves its loop, pinned in a one-shot `do { } while (0)`, with
//! m2c's skip-join written as an `if`. Complete (the typed kernels give the Python loops' answers).
use super::cs;
use super::escape;
use super::integer_repair_support::{edit, view, View, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, rstrip, slice, slice_from, Edit};
use super::wave3_m_util::{lstrip, strip};
use crate::scan::py_isspace;

type Text = Vec<char>;

const FAMILY: &str = "retry_goto_scope";
const LIMIT: usize = 8;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn esc(t: &[char]) -> String {
    st(&escape(t))
}

/// `_python_close(clean, start, '(', ')')`: just past the bracket closing the one at `start` (`start + 1` when
/// `start` is no bracket), `None` when it never closes.
fn pclose(clean: &[char], start: usize) -> Option<usize> {
    let mut depth = 0i64;
    for pos in start..clean.len() {
        depth += (clean[pos] == '(') as i64 - (clean[pos] == ')') as i64;
        if depth == 0 {
            return Some(pos + 1);
        }
    }
    None
}

/// `_unwrap(text)`.
fn unwrap(text: &[char]) -> Text {
    let mut text = strip(text).to_vec();
    while text.first() == Some(&'(') && pclose(&text, 0) == Some(text.len()) {
        text = strip(&text[1..text.len() - 1]).to_vec();
    }
    text
}

/// `_python_top_level_equal(text)`.
fn top_level_equal(text: &[char]) -> Option<usize> {
    let mut depth = 0i64;
    for pos in 0..text.len().saturating_sub(1) {
        depth += (text[pos] == '(' || text[pos] == '[') as i64 - (text[pos] == ')' || text[pos] == ']') as i64;
        if depth == 0 && text[pos] == '=' && text[pos + 1] == '=' {
            // `text[pos-1:pos] not in '!<>='`: at pos 0 the slice is empty, which is `in` every string
            let before_ok = pos >= 1 && !"!<>=".contains(text[pos - 1]);
            let after_ok = text.get(pos + 2) != Some(&'=');
            if before_ok && after_ok {
                return Some(pos);
            }
        }
    }
    None
}

/// `_positive(condition)`: `X` for m2c's `!(!(X))`, else the condition as written.
fn positive(condition: &[char]) -> Text {
    let mut text = strip(condition).to_vec();
    for _ in 0..2 {
        if text.first() != Some(&'!') {
            return strip(condition).to_vec();
        }
        let rest = lstrip(&text[1..]).to_vec();
        if rest.first() != Some(&'(') || pclose(&rest, 0) != Some(rest.len()) {
            return strip(condition).to_vec();
        }
        text = strip(&rest[1..rest.len() - 1]).to_vec();
    }
    text
}

struct Join {
    at: usize,
    end: usize,
    label: Text,
    retry: Text,
    current: Text,
    var: Text,
    temp: Text,
    pad: Text,
    step: Text,
    shared: Option<Text>,
}

fn label_defined(label: &[char], text: &[char]) -> bool {
    re_m(&format!(r"(?:^|[;{{}}])\s*{}\s*:", esc(label))).search(text, 0).is_some()
}

fn skip_joins(part: &View) -> Vec<Join> {
    let (clean, source) = (&part.clean, &part.source);
    let mut found = vec![];
    let region = slice(clean, part.opening, part.end);
    let ident_full = re(&format!(r"{IDENT}\Z"));
    for guard in re(r"\bif\s*\(").find_all(region) {
        let at = part.opening + guard[0].unwrap();
        let paren = part.opening + guard[1].unwrap() - 1;
        let Some(paren_end) = pclose(clean, paren).filter(|p| *p != 0) else { continue };
        let condition = unwrap(slice(clean, paren + 1, paren_end - 1));
        let Some(split) = top_level_equal(&condition) else { continue };
        let var = strip(&condition[..split]).to_vec();
        let current = strip(&condition[split + 2..]).to_vec();
        if ident_full.match_at(&var, 0).is_none() {
            continue;
        }
        let body_re = re(&format!(
            r"\s*\{{\s*({IDENT})\s*=\s*{}\s*([-+]\s*(?:0[xX][0-9A-Fa-f]+|\d+))\s*;\s*goto\s+({IDENT})\s*;\s*\}}\s*",
            esc(&var)
        ));
        let Some(body) = body_re.match_at(clean, paren_end) else { continue };
        let temp = group(clean, &body, 1).to_vec();
        let s = group(clean, &body, 2).to_vec();
        let label = group(clean, &body, 3).to_vec();
        let spaced = {
            let mut t = st(&s);
            t = t.replacen('+', "+ ", 1);
            t = t.replacen('-', "- ", 1);
            t
        };
        let step: Text = {
            let c = collapse(&cs(&spaced));
            strip(&c).to_vec()
        };
        let again_re = re(&format!(
            r"{}\s*=\s*{}\s*{}\s*{}\s*;\s*if\s*\(",
            esc(&temp),
            esc(&var),
            esc(&s[..1]),
            esc(strip(&s[1..]))
        ));
        let Some(again) = again_re.match_at(clean, body[1].unwrap()) else { continue };
        let retry_open = again[1].unwrap() - 1;
        let retry_close = pclose(clean, retry_open).filter(|p| *p != 0);
        let tail = retry_close.and_then(|rc| {
            re(&format!(r"\s*goto\s+({IDENT})\s*;\s*{}\s*:\s*{}\s*=\s*{}\s*;", esc(&label), esc(&var), esc(&temp))).match_at(clean, rc)
        });
        let uses = if tail.is_some() { re(&format!(r"\b{}\b", esc(&label))).find_all(region).len() } else { 0 };
        if uses < 2 {
            continue;
        }
        let tail = tail.unwrap();
        let retry_close = retry_close.unwrap();
        let shared = uses > 2;
        if !label_defined(group(clean, &tail, 1), slice(clean, part.opening, at)) {
            continue;
        }
        let line_start = source[..at].iter().rposition(|c| *c == '\n').map_or(0, |p| p + 1);
        let pad: Text = source[line_start..at].iter().take_while(|c| **c == ' ' || **c == '\t').copied().collect();
        let retry = positive(slice(source, retry_open + 1, retry_close - 1));
        found.push(Join {
            at,
            end: tail[1].unwrap(),
            label: group(clean, &tail, 1).to_vec(),
            retry,
            current,
            var,
            temp,
            pad,
            step,
            shared: if shared { Some(label) } else { None },
        });
    }
    found
}

fn collapse(t: &[char]) -> Text {
    let mut out: Text = vec![];
    let mut in_space = false;
    for c in t {
        if py_isspace(*c) {
            if !in_space {
                out.push(' ');
            }
            in_space = true;
        } else {
            out.push(*c);
            in_space = false;
        }
    }
    out
}

fn restructured(part: &View) -> Vec<(Text, Text)> {
    let mut out = vec![];
    for j in skip_joins(part) {
        let (var, temp, pad, label) = (st(&j.var), st(&j.temp), st(&j.pad), st(&j.label));
        let shared = match &j.shared {
            Some(s) => format!("{}:\n{pad}", st(s)),
            None => String::new(),
        };
        let wrapped_goto = format!("{{ do {{ goto {label}; }} while (0); }}");
        let text = format!(
            "if ({var} != {})\n{pad}{{\n{pad}  if ({}) {wrapped_goto}\n{pad}}}\n{pad}{temp} = {var} {};\n{pad}{shared}{var} = {temp};",
            st(&j.current),
            st(&j.retry),
            st(&j.step)
        );
        let plain = text.replace(&wrapped_goto, &format!("goto {label};"));
        let e: Edit = (j.at, j.end, cs(&text));
        let p: Edit = (j.at, j.end, cs(&plain));
        out.push((edit(&part.source, &[e]), edit(&part.source, &[p])));
    }
    out
}

fn wraps(source: &[char], name: &[char]) -> Vec<Text> {
    let Some(part) = view(source, name) else { return vec![] };
    let mut out = vec![];
    let region = slice(&part.clean, part.opening, part.end);
    for jump in re(&format!(r"\bgoto\s+({IDENT})\s*;")).find_all(region) {
        let at = part.opening + jump[0].unwrap();
        let l = group(region, &jump, 1).to_vec();
        if !label_defined(&l, slice(&part.clean, part.opening, at)) {
            continue;
        }
        let before = rstrip(&part.clean[..at]);
        if re(r"\bdo\s*\{$").search(before, 0).is_some() {
            continue;
        }
        let unbraced = before.last() == Some(&')') || re(r"\belse$").search(before, 0).is_some();
        let wrapped = format!("do {{ goto {}; }} while (0);", st(&l));
        let repl = if unbraced { format!("{{ {wrapped} }}") } else { wrapped };
        out.push(edit(source, &[(at, part.opening + jump[1].unwrap(), cs(&repl))]));
    }
    let _ = (finditer, slice_from);
    out
}

/// `variants(source, name, arch='mips', asm='', header='')`.
pub fn variants(source: &[char], name: &[char], arch: &[char]) -> Vec<(String, Text)> {
    if arch != cs("mips").as_slice() {
        return vec![];
    }
    let Some(part) = view(source, name) else { return vec![] };
    let mut out: Vec<Text> = vec![];
    for (w, p) in restructured(&part) {
        out.push(w);
        out.push(p);
    }
    out.extend(wraps(source, name));
    let mut unique: Vec<(String, Text)> = vec![];
    for text in out {
        if text != source && !unique.iter().any(|(_, t)| *t == text) {
            unique.push((FAMILY.to_string(), text));
        }
    }
    unique.truncate(LIMIT);
    unique
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "retry_goto_scope_repairs.variants" => {
            let arch = if a.len() > 2 { text(a[2]) } else { cs("mips") };
            let r = variants(&text(a[0]), &text(a[1]), &arch);
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
