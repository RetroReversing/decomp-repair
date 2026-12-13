//! stored_value_call_reread.py: a pointer stored into a field and passed to the next call, read back from the field for the
//! call, with the local's next step written before the call.
use super::integer_repair_support::{view, IDENT};
use super::pattern_repairs::{re, re_m, slice, slice_from, span, group};
use super::wave3_m_util::{finditer, fullmatch, grp, strip};
use super::{cs, escape};

const FAMILY: &str = "stored_value_call_reread";
const LIMIT: usize = 4;

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

/// `_words(text, name)`: whether `name` occurs as a word not behind `.`, `>` or a word character.
fn words(text: &[char], name: &[char]) -> bool {
    re(&format!(r"(?<![\w.>]){}(?!\w)", esc(name))).search(text, 0).is_some()
}

/// `_statements(clean, start, high)`: `(start, end, depth)` of each line-statement after `start` in the same block.
fn statements(clean: &[char], start: usize, high: usize) -> Vec<(usize, usize, i64)> {
    let (mut out, mut depth, mut i) = (vec![], 0i64, start);
    while i < high {
        let line_end = match clean.get(i..).and_then(|r| r.iter().position(|c| *c == '\n')) {
            Some(p) => i + p,
            None => high,
        };
        let line = slice(clean, i, line_end);
        depth += line.iter().filter(|c| **c == '{').count() as i64 - line.iter().filter(|c| **c == '}').count() as i64;
        if depth < 0 {
            break;
        }
        out.push((i, line_end + 1, depth));
        i = line_end + 1;
    }
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let (clean, low, high) = (&part.clean, part.opening + 1, part.end);
    let store_rx = re_m(&format!(
        r"^(?P<indent>[ \t]*)(?P<lv>[^;={{}}\n]*?(?:->|\[|\*|\.)[^;={{}}\n]*?)[ \t]*=[ \t]*(?P<x>{IDENT})[ \t]*;[ \t]*\n"
    ));
    let (g_indent, g_lv, g_x) = (store_rx.names["indent"], store_rx.names["lv"], store_rx.names["x"]);
    let call_rx = re(&format!(
        r"[ \t]*(?P<fn>{IDENT})[ \t]*\([ \t]*(?P<cast>\([^()]*\)[ \t]*)?(?P<arg>{IDENT})[ \t]*(?P<rest>(?:,[^;\n]*)?\))[ \t]*;[ \t]*\n"
    ));
    let (g_fn, g_arg, g_rest) = (call_rx.names["fn"], call_rx.names["arg"], call_rx.names["rest"]);
    let body = slice(clean, low, high);
    let mut out: Vec<(String, Vec<char>)> = vec![];
    for store in finditer(&store_rx, clean, low, high) {
        let x = group(clean, &store, g_x).to_vec();
        let lv = strip(group(clean, &store, g_lv)).to_vec();
        let (s0, s1) = span(&store, 0);
        let ex = esc(&x);
        if words(&lv, &x) || re(&format!(r"(?&)\s*{ex}\b")).search(body, 0).is_some() {
            continue;
        }
        if re_m(&format!(r"^[ \t]*[A-Za-z_][\w \t]*[ \t*]{ex}[ \t]*;")).search(slice(clean, low, s0), 0).is_none() {
            continue;
        }
        let Some(call) = call_rx.match_at(clean, s1) else { continue };
        let fname: String = group(clean, &call, g_fn).iter().collect();
        if ["if", "for", "while", "switch", "return", "sizeof", "do"].contains(&fname.as_str())
            || group(clean, &call, g_arg) != &x[..]
            || words(group(clean, &call, g_rest), &x)
        {
            continue;
        }
        let (c0, c1) = span(&call, 0);
        let mut update = None;
        for (start, end, depth) in statements(clean, c1, high) {
            let text = slice(clean, start, end);
            if !words(text, &x) {
                continue;
            }
            let a = cs(&format!(r"[ \t]*{ex}[ \t]*[-+]=[ \t]*(?P<k>[^;\n]+);[ \t]*\n"));
            let b = cs(&format!(r"[ \t]*{ex}[ \t]*=[ \t]*{ex}[ \t]*[-+][ \t]*(?P<k>[^;\n]+);[ \t]*\n"));
            let (step, pat) = match fullmatch(&[&a], 0, text) {
                Some(m) => (Some(m), a),
                None => (fullmatch(&[&b], 0, text), b),
            };
            if depth == 0 {
                if let Some(m) = step {
                    let k_idx = crate::pyre::Regex::new(&pat, 0).unwrap().names["k"];
                    if !words(grp(text, &m, k_idx).unwrap(), &x) {
                        update = Some((start, end));
                    }
                }
            }
            break;
        }
        let Some(update) = update else { continue };
        let mut line = slice(source, c0, c1).to_vec();
        let offset = span(&call, g_arg).0 - c0;
        let mut replaced = line[..offset].to_vec();
        replaced.extend_from_slice(&lv);
        replaced.extend_from_slice(slice_from(&line, offset + x.len()));
        line = replaced;
        let mut step_text = group(clean, &store, g_indent).to_vec();
        let moved = slice(source, update.0, update.1);
        let skip = moved.iter().take_while(|c| **c == ' ' || **c == '\t').count();
        step_text.extend_from_slice(&moved[skip..]);
        let mut edited = slice(source, 0, c0).to_vec();
        edited.extend_from_slice(&step_text);
        edited.extend_from_slice(&line);
        edited.extend_from_slice(slice(source, c1, update.0));
        edited.extend_from_slice(slice_from(source, update.1));
        let item = (FAMILY.to_string(), edited);
        if !out.contains(&item) {
            out.push(item);
        }
    }
    out.truncate(LIMIT);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "stored_value_call_reread.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])))
        }
        _ => None,
    }
}
