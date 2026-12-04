//! zero_result_dead_guard.py: a looked-up pointer tested for NULL, with the count returned through a variable zeroed
//! before the test.
//!
//! `variants(source, name)` mirrors the Python module over `&[char]` code-point slices. Total on valid string inputs;
//! returns `None` (`"ni"`) only when wire arguments are missing or `"none"`.
use super::c_scan::close;
use super::csource::{find_char, rfind_char, strip};
use super::integer_repair_support::{edit, view, View};
use super::pattern_repairs::{contains, finditer, re, re_m, slice, slice_from, Edit};
use super::wave10_p_util::{gn, gno, gspan};
use super::{cs, escape};
use crate::pyre::Regex;
use std::sync::OnceLock;

type Text = Vec<char>;

const PLAIN: &str = "zero_result_guard";
const GUARD: &str = "zero_result_dead_guard";
const CHAIN: &str = "zero_result_index_chain";
const RESULT: &str = "__repair_result";
const LIMIT: usize = 8;
const NULL_PAT: &str = r"(?:NULL|0)";
const NARROW_PAT: &str = r"(?:u8|s8|u16|s16|u32|s32|int|unsigned int|unsigned short|unsigned char|short|char)";

fn early_rx() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| {
        re(&format!(
            r"\bif\s*\(\s*(?:!\s*(?P<bang>[A-Za-z_]\w*)|(?P<name>[A-Za-z_]\w*)\s*==\s*{NULL_PAT})\s*\)\s*(?P<open>\{{\s*)?return\s+0\s*;(?(open)\s*\}})"
        ))
    })
}

fn wrapped_rx() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| {
        re(&format!(
            r"\bif\s*\(\s*(?P<name>[A-Za-z_]\w*)(?:\s*!=\s*{NULL_PAT})?\s*\)\s*\{{"
        ))
    })
}

fn last_rx() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"(?<![\w.>])return\s+(?P<value>[A-Za-z_]\w*)\s*;\s*\Z"))
}

fn return_kw_rx() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\breturn\b"))
}

fn return0_full_rx() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\s*return\s+0\s*;\s*\Z"))
}

fn scratch_assign_rx() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"(?<![\w.>])(?P<name>[A-Za-z_]\w*)\s*=\s*0\s*;"))
}

fn scratch_bad_rx() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\b(?:if|for|while|do|switch|goto)\b|[A-Za-z_]\w*\s*:"))
}

fn semi_ws_rx() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\s*;\s*"))
}

fn null_rx() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\bNULL\b"))
}

fn ptr_param_rx() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\*\s*([A-Za-z_]\w*)\s*[,)]"))
}

fn declared(body: &[char], name: &[char]) -> Option<Text> {
    let esc_n: String = escape(name).into_iter().collect();
    let pat = re_m(&format!(
        r"^[ \t]*(?P<type>(?!return\b|goto\b)[A-Za-z_]\w*)(?P<stars>[\s*]+){esc_n}\s*;"
    ));
    let found = pat.search(body, 0)?;
    let stars = gn(body, &found, &pat, "stars")
        .iter()
        .filter(|&&c| c == '*')
        .count();
    let mut out = gn(body, &found, &pat, "type");
    if stars > 0 {
        out.push(' ');
        for _ in 0..stars {
            out.push('*');
        }
    }
    Some(out)
}

fn scratch_locals(clean: &[char], lo: usize, hi: usize, taken: &[&[char]]) -> Vec<Text> {
    let region = slice(clean, lo, hi);
    let s_re = scratch_assign_rx();
    let bad_re = scratch_bad_rx();
    let mut names: Vec<Text> = vec![];
    for found in s_re.find_all(region) {
        let f_start = found[0].unwrap();
        let name = gn(region, &found, s_re, "name");
        let before = &region[..f_start];
        if taken.iter().any(|&t| t == name.as_slice()) || names.contains(&name) {
            continue;
        }
        let esc_n: String = escape(&name).into_iter().collect();
        if re(&format!(r"(?<![\w.>]){esc_n}\b"))
            .search(before, 0)
            .is_some()
        {
            continue;
        }
        if bad_re.search(before, 0).is_some() {
            continue;
        }
        names.push(name);
    }
    names
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ShapeKind {
    Early,
    Wrapped,
}

struct Shape {
    kind: ShapeKind,
    test_start: usize,
    test_end: usize,
    pointer: Text,
    lo: usize,
    stop: usize,
    value: Text,
}

fn shape_of(clean: &[char], opening: usize, end: usize) -> Option<Shape> {
    let e_re = early_rx();
    let l_re = last_rx();
    let ret_re = return_kw_rx();
    for found in finditer(e_re, clean, opening, end) {
        let f_end = found[1].unwrap();
        let tail_slice = slice(clean, f_end, end);
        let Some(last) = l_re.search(tail_slice, 0) else {
            continue;
        };
        let stop = f_end + last[0].unwrap();
        if ret_re.search(slice(clean, f_end, stop), 0).is_some() {
            continue;
        }
        let pointer = gno(clean, &found, e_re, "bang")
            .or_else(|| gno(clean, &found, e_re, "name"))
            .unwrap();
        let value = gn(tail_slice, &last, l_re, "value");
        return Some(Shape {
            kind: ShapeKind::Early,
            test_start: found[0].unwrap(),
            test_end: f_end,
            pointer,
            lo: f_end,
            stop,
            value,
        });
    }

    let w_re = wrapped_rx();
    let ret0_re = return0_full_rx();
    for found in finditer(w_re, clean, opening, end) {
        let f_end = found[1].unwrap();
        let brace = f_end - 1;
        let closing = close(clean, brace as isize, &['{'], &['}']).unwrap_or(-1);
        if closing < 0 {
            continue;
        }
        let closing = closing as usize;
        if ret0_re.match_at(slice(clean, closing + 1, end), 0).is_none() {
            continue;
        }
        let inner_slice = slice(clean, brace + 1, closing);
        let Some(last) = l_re.search(inner_slice, 0) else {
            continue;
        };
        let stop = brace + 1 + last[0].unwrap();
        if ret_re.search(slice(clean, brace + 1, stop), 0).is_some() {
            continue;
        }
        let pointer = gn(clean, &found, w_re, "name");
        let value = gn(inner_slice, &last, l_re, "value");
        return Some(Shape {
            kind: ShapeKind::Wrapped,
            test_start: found[0].unwrap(),
            test_end: f_end,
            pointer,
            lo: brace + 1,
            stop,
            value,
        });
    }
    None
}

fn pad_at(source: &[char], pos: usize) -> Text {
    let line_start = (rfind_char(source, '\n', pos) + 1) as usize;
    let prefix = slice(source, line_start, pos);
    if strip(prefix).is_empty() {
        prefix.to_vec()
    } else {
        cs("    ")
    }
}

fn build(
    source: &[char],
    part: &View,
    end: usize,
    shape: &Shape,
    guard: Option<(&[char], &[char])>,
    load: Option<&((usize, usize), Text)>,
) -> Text {
    let pad = pad_at(source, shape.test_start);
    let mut opener = vec![];
    if let Some((scratch, other)) = guard {
        opener.extend(cs("if ("));
        opener.extend_from_slice(&shape.pointer);
        opener.extend(cs(" == NULL) { "));
        opener.extend_from_slice(scratch);
        opener.extend(cs(" = 1; }\n"));
        opener.extend_from_slice(&pad);
        opener.extend(cs(RESULT));
        opener.extend(cs(" = 0;\n"));
        opener.extend_from_slice(&pad);
        opener.extend(cs("if ("));
        opener.extend_from_slice(&shape.pointer);
        opener.extend(cs(" != NULL) {\n"));
        opener.extend_from_slice(&pad);
        opener.extend(cs("    if ("));
        opener.extend_from_slice(other);
        opener.extend(cs(" != NULL) { "));
        opener.extend_from_slice(scratch);
        opener.extend(cs(" = 1; }"));
    } else {
        opener.extend(cs(RESULT));
        opener.extend(cs(" = 0;\n"));
        opener.extend_from_slice(&pad);
        opener.extend(cs("if ("));
        opener.extend_from_slice(&shape.pointer);
        opener.extend(cs(" != NULL) {"));
    }

    let mut edits: Vec<Edit> = vec![];
    if let Some(((ls, le), ltext)) = load {
        edits.push((*ls, *le, ltext.clone()));
    }
    edits.push((shape.test_start, shape.test_end, opener));
    let mut tail = cs(RESULT);
    tail.extend(cs(" = "));
    tail.extend_from_slice(&shape.value);
    tail.extend(cs(";\n"));
    tail.extend_from_slice(&pad);
    tail.extend(cs("}\n"));
    tail.extend_from_slice(&pad);
    tail.extend(cs("return "));
    tail.extend(cs(RESULT));
    tail.extend(cs(";\n"));
    let _ = shape.kind;
    edits.push((shape.stop, end, tail));

    let brace = part.opening + 1;
    edits.push((brace, brace, cs(&format!("\n    u32 {RESULT};"))));
    edit(source, &edits)
}

fn index_load(
    source: &[char],
    part: &View,
    shape: &Shape,
    opening: usize,
) -> Option<((usize, usize), Text)> {
    let clean = &part.clean;
    let esc_n: String = escape(&shape.pointer).into_iter().collect();
    let pat = re(&format!(
        r"(?<![\w.>]){esc_n}\s*=(?!=)\s*(?P<table>[A-Za-z_]\w*)\s*\["
    ));
    let prefix = slice(clean, 0, shape.test_start);
    let matches = pat.find_all(prefix);
    let found = matches.last()?;
    let f_start = found[0].unwrap();
    if f_start < opening {
        return None;
    }
    let bracket = found[1].unwrap() - 1;
    let bracket_end = close(clean, bracket as isize, &['['], &[']']).unwrap_or(-1);
    if bracket_end < 0 {
        return None;
    }
    let bracket_end = bracket_end as usize;
    let semi = semi_ws_rx().match_at(slice_from(clean, bracket_end + 1), 0)?;
    if bracket_end + 1 + semi[1].unwrap() != shape.test_start {
        return None;
    }
    let kind_of = declared(slice_from(clean, opening), &shape.pointer)?;
    if kind_of.last() != Some(&'*') {
        return None;
    }
    let index = strip(slice(source, bracket + 1, bracket_end));
    let pad = pad_at(source, f_start);
    let table = gn(prefix, found, &pat, "table");

    let mut text = cs(RESULT);
    text.extend(cs(" = "));
    text.extend_from_slice(index);
    text.extend(cs(";\n"));
    text.extend_from_slice(&pad);
    text.extend(cs(RESULT));
    text.extend(cs(" = "));
    text.extend(cs(RESULT));
    text.extend(cs(" * 4 + (u32) "));
    text.extend_from_slice(&table);
    text.extend(cs(";\n"));
    text.extend_from_slice(&pad);
    text.extend_from_slice(&shape.pointer);
    text.extend(cs(" = *("));
    text.extend_from_slice(&kind_of);
    text.extend(cs(" *) "));
    text.extend(cs(RESULT));
    text.push(';');

    let semi_pos = find_char(clean, ';', bracket_end) as usize;
    Some(((f_start, semi_pos + 1), text))
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if contains(source, RESULT) {
        return vec![];
    }
    let clean = &part.clean;
    let opening = part.opening;
    let end_i = close(clean, opening as isize, &['{'], &['}']).unwrap_or(-1);
    if end_i < 0 {
        return vec![];
    }
    let end = end_i as usize;
    let esc_name: String = escape(name).into_iter().collect();
    let head_rx = re(&format!(
        r"(?<![\w.>])(?P<type>{NARROW_PAT})\s+{esc_name}\s*\("
    ));
    let Some(head) = head_rx.search(slice(clean, 0, opening), 0) else {
        return vec![];
    };
    let Some(shape) = shape_of(clean, opening, end) else {
        return vec![];
    };
    let kind_of = declared(slice(clean, opening, end), &shape.pointer);
    if !kind_of.as_ref().map_or(false, |k| k.last() == Some(&'*'))
        || null_rx().search(source, 0).is_none()
    {
        return vec![];
    }

    let parameters = slice(clean, head[1].unwrap(), opening);
    let body_range = slice(clean, shape.lo, shape.stop);
    let mut tested: Option<Text> = None;
    for pm in ptr_param_rx().find_all(parameters) {
        let p = &parameters[pm[2].unwrap()..pm[3].unwrap()];
        let esc_p: String = escape(p).into_iter().collect();
        if re(&format!(r"\bif\s*\(\s*{esc_p}\s*!=\s*{NULL_PAT}\s*\)"))
            .search(body_range, 0)
            .is_some()
        {
            tested = Some(p.to_vec());
            break;
        }
    }
    let other = tested.unwrap_or_else(|| shape.pointer.clone());
    let (type_start, type_end) = gspan(&head, &head_rx, "type").unwrap();
    let widened = |child: Text| -> Text {
        let mut r = child[..type_start].to_vec();
        r.extend(cs("u32"));
        r.extend_from_slice(&child[type_end..]);
        r
    };

    let mut out = vec![(
        PLAIN.to_string(),
        widened(build(source, &part, end, &shape, None, None)),
    )];
    let load = index_load(source, &part, &shape, opening);
    let mut scratch = scratch_locals(
        clean,
        shape.lo,
        shape.stop,
        &[&shape.pointer, &other, &shape.value],
    );
    let with_val = scratch_locals(clean, shape.lo, shape.stop, &[&shape.pointer, &other]);
    if with_val.contains(&shape.value) {
        scratch.push(shape.value.clone());
    }
    for local in scratch.iter().take(3) {
        if let Some(ref ld) = load {
            out.push((
                CHAIN.to_string(),
                widened(build(
                    source,
                    &part,
                    end,
                    &shape,
                    Some((local, &other)),
                    Some(ld),
                )),
            ));
        }
        out.push((
            GUARD.to_string(),
            widened(build(
                source,
                &part,
                end,
                &shape,
                Some((local, &other)),
                None,
            )),
        ));
    }
    out.truncate(LIMIT);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "zero_result_dead_guard.variants" => {
            if a.len() < 2 || a[0] == "none" || a[1] == "none" {
                return Some("ni".to_string());
            }
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
