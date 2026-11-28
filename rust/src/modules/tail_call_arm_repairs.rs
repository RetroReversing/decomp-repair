//! tail_call_arm_repairs.py: a call m2c merged after an `if`/`else` chain, made in each arm again.
use super::csource::{blank, find};
use super::pattern_repairs::{close, finditer, group, lstrip, re, re_m, rstrip, slice, span, splice};

type Text = Vec<char>;
const FAMILY: &str = "call_into_arms";
const IDENT: &str = r"[A-Za-z_]\w*";

/// `variants(source, name)`: at most two children.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(sp) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(opening) = clean[sp.0.min(clean.len())..sp.1.min(clean.len())].iter().position(|&c| c == '{').map(|i| i + sp.0) else {
        return vec![];
    };
    let Some(end) = close(&clean, opening, '{', '}') else { return vec![] };
    let body = &clean[opening..end];
    let mut result: Vec<(String, Text)> = vec![];
    let calls = re(&format!(r"\}}[ \t]*\n([ \t]*)({IDENT}\s*\(([^;{{}}]*)\))\s*;[ \t]*\n"));
    let call_re = &calls;
    let simple = re(&format!(r"(?<![\w.>&])({IDENT})(?!\s*\()"));
    for call in finditer(call_re, body, 0, body.len()) {
        // groups: 1 indent, 2 call, 3 args
        let (call_start, call_end) = span(&call, 0);
        let (args_s, args_e) = span(&call, 3);
        let args = group(body, &call, 3);
        let mut vars: Vec<Text> = vec![];
        for m in simple.find_all(args) {
            let v = group(args, &m, 1).to_vec();
            if !vars.contains(&v) {
                vars.push(v);
            }
        }
        for var in vars {
            let v: String = var.iter().collect();
            let mentions = finditer(&re(&format!(r"(?<![\w.>]){v}\b")), body, 0, body.len());
            let stores = finditer(
                &re_m(&format!(r"^([ \t]*){v}\s*=(?!=)\s*([^;{{}}]+);[ \t]*\n")),
                slice(body, 0, call_start),
                0,
                call_start,
            );
            let declared = re_m(&format!(r"^[ \t]*[\w ]+?[\s*]+{v}\s*;[ \t]*\n")).search(body, 0);
            let Some(declared) = declared else { continue };
            if stores.len() < 2 {
                continue;
            }
            let (d0, d1) = span(&declared, 0);
            let used: Vec<&Vec<Option<usize>>> = mentions
                .iter()
                .filter(|m| {
                    let s = m[0].unwrap();
                    !stores.iter().any(|st| st[0].unwrap() <= s && s < st[1].unwrap()) && !(d0 <= s && s < d1)
                })
                .collect();
            if used.len() != 1 {
                continue;
            }
            let u0 = used[0][0].unwrap();
            if !(args_s <= u0 && u0 < args_e) {
                continue;
            }
            let brace = re(r"\s*\}");
            if !stores.iter().all(|st| brace.match_at(&body[st[1].unwrap()..], 0).is_some()) {
                continue;
            }
            let mut text = source.to_vec();
            let mut ordered: Vec<&Vec<Option<usize>>> = stores.iter().collect();
            ordered.sort_by_key(|st| std::cmp::Reverse(st[0].unwrap()));
            let (c_s, c_e) = span(&call, 2);
            for st in ordered {
                let arg_text = &source[opening + c_s..opening + c_e];
                let rel = u0 - c_s;
                let (v_s, v_e) = span(st, 2);
                let mut made: Text = arg_text[..rel.min(arg_text.len())].to_vec();
                made.extend_from_slice(lstrip(rstrip(&source[opening + v_s..opening + v_e])));
                made.extend_from_slice(&arg_text[(rel + var.len()).min(arg_text.len())..]);
                let mut rep = group(body, st, 1).to_vec();
                rep.extend(made);
                rep.extend(";\n".chars());
                text = splice(text, &[(opening + st[0].unwrap(), opening + st[1].unwrap(), rep)]);
            }
            let shift = text.len() as isize - source.len() as isize;
            let (i_s, _) = span(&call, 1);
            let line_start = (opening + i_s) as isize + shift;
            let line_end = (opening + call_end) as isize + shift;
            let cut = |t: Text, a: isize, b: isize| {
                // `t[:a] + t[b:]` with Python's negative-index slices
                let n = t.len() as isize;
                let fix = |x: isize| if x < 0 { (x + n).max(0) } else { x.min(n) } as usize;
                let (a, b) = (fix(a), fix(b));
                let mut o = t[..a].to_vec();
                o.extend_from_slice(&t[b..]);
                o
            };
            text = cut(text, line_start, line_end);
            text = cut(text, (opening + d0) as isize, (opening + d1) as isize);
            if text != source && !result.iter().any(|(_, t)| *t == text) {
                result.push((FAMILY.to_string(), text));
            }
        }
    }
    result.truncate(2);
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "tail_call_arm_repairs.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)]))),
        _ => None,
    }
}
