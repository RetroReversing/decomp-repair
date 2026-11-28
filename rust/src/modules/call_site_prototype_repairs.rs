//! call_site_prototype_repairs.py: prototypes from the call sites for callees m2c declared with `()`.
//! `variants(source, name)`. The Python keeps `f32_names`, `f32_funcs` and `pointer_names` in module globals set per call;
//! here they are a `Ctx` passed to `kind`. Python set iteration order never reaches an answer (only membership and an
//! alternation searched for existence), so plain vectors are used.
use super::csource::{blank, find};
use super::pattern_repairs::{close, finditer, group, re, re_m, slice};
use super::wave3_m_util::{fullmatch, strip};
use super::{cs, escape};

type Text = Vec<char>;
const IDENT: &str = r"[A-Za-z_]\w*";
const FAMILY: &str = "call_site_prototype";

struct Ctx {
    f32_names: Vec<Text>,
    f32_funcs: Vec<Text>,
    pointer_names: Vec<Text>,
}

fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn full(p: &str, t: &[char]) -> Option<Vec<Option<usize>>> {
    fullmatch(&[&cs(p)], 0, t)
}

/// `split_args(text)`: top-level comma split, each part stripped, a blank last part dropped.
pub fn split_args(text: &[char]) -> Vec<Text> {
    let (mut out, mut depth, mut cur): (Vec<Text>, i32, Text) = (vec![], 0, vec![]);
    for &ch in text {
        depth += (ch == '(' || ch == '[') as i32 - (ch == ')' || ch == ']') as i32;
        if ch == ',' && depth == 0 {
            out.push(strip(&cur).to_vec());
            cur = vec![];
        } else {
            cur.push(ch);
        }
    }
    if !strip(&cur).is_empty() {
        out.push(strip(&cur).to_vec());
    }
    out
}

/// `kind(arg)`: `ptr`, `f32` or `None`.
fn kind(ctx: &Ctx, arg: &[char]) -> Option<&'static str> {
    let a = strip(arg);
    if a.first() == Some(&'&') || ctx.pointer_names.iter().any(|p| p == a) || st(a) == "NULL" {
        return Some("ptr");
    }
    if full(r"-?\d+\.\d*f?|-?\d*\.\d+f?|-?\d+(\.\d+)?e-?\d+f?", a).is_some() || full(r"\(f32\)\s*.+", a).is_some() {
        return Some("f32");
    }
    if full(&format!(r"-?\s*({IDENT})(\s*\[[^]]*\])*"), a).is_some() {
        let m = re(&format!(r"-?\s*({IDENT})")).match_at(a, 0).unwrap();
        if ctx.f32_names.iter().any(|n| n == group(a, &m, 1)) {
            return Some("f32");
        }
    }
    if let Some(m) = full(&format!(r"-?\s*({IDENT})\s*\(.*\)"), a) {
        if ctx.f32_funcs.iter().any(|n| n == group(a, &m, 1)) {
            return Some("f32");
        }
    }
    if re(r"M2C_FIELD\([^;]*,\s*f32\s*\*").search(a, 0).is_some()
        && st(a).starts_with("M2C_FIELD")
        && full(r"-?\s*M2C_FIELD\(.*,\s*f32\s*\*\s*,\s*[^,]+\)", a).is_some()
    {
        return Some("f32");
    }
    let alt = if ctx.f32_names.is_empty() {
        "__none__".to_string()
    } else {
        ctx.f32_names.iter().map(|n| st(&escape(n))).collect::<Vec<_>>().join("|")
    };
    if re(r"\b\d+\.\d*f\b").search(a, 0).is_some() || re(&format!(r"(?<![\w.])({alt})(?![\w.])")).search(a, 0).is_some() {
        if re(r"[&|^~%]|<<|>>").search(a, 0).is_none() {
            return Some("f32");
        }
    }
    None
}

/// The first capture group of every match of `pattern` (flags `m`) in `t`.
fn findall1(p: &str, t: &[char]) -> Vec<Text> {
    finditer(&re_m(p), t, 0, t.len()).iter().map(|m| group(t, m, 1).to_vec()).collect()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some((s0, s1)) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let hi = s1.min(clean.len());
    let opening = (s0..hi).find(|&i| clean[i] == '{');
    let end = opening.and_then(|o| close(&clean, o, '{', '}'));
    let (Some(opening), Some(end)) = (opening, end) else { return vec![] };
    let body = slice(source, opening, end);
    let head = &source[s0..opening.max(s0)];
    let mut pointer_names = findall1(&format!(r"^\s*[\w ]+?\*\s*({IDENT})\s*;"), body);
    pointer_names.extend(findall1(&format!(r"^\s*[\w ]+?\s+({IDENT})\s*\[[^]]*\]\s*;"), body));
    pointer_names.extend(findall1(&format!(r"\*\s*({IDENT})\s*[,)]"), head));
    let mut f32_names = findall1(&format!(r"^\s*f32\s+({IDENT})\s*(?:\[[^]]*\])*\s*;"), body);
    f32_names.extend(findall1(&format!(r"^\s*f32\s+({IDENT})\s*="), body));
    f32_names.extend(findall1(&format!(r"\bf32\s+({IDENT})\s*[,)]"), head));
    let outside = &source[..s0];
    let decl = re_m(&format!(r"^([\w ]+?[\s*]+)({IDENT})\s*\(\s*\)\s*;(.*)$"));
    let decls = finditer(&decl, outside, 0, outside.len());
    let f32_funcs: Vec<Text> = decls
        .iter()
        .filter(|m| full(r"\s*f32\s*", group(outside, m, 1)).is_some())
        .map(|m| group(outside, m, 2).to_vec())
        .collect();
    let ctx = Ctx { f32_names, f32_funcs, pointer_names };
    let mut text = source.to_vec();
    for m in decls.iter().rev() {
        let callee = group(outside, m, 2);
        let mut sigs: Vec<Vec<Option<&'static str>>> = vec![];
        let call = re(&format!(r"\b{}\s*\(", st(&escape(callee))));
        for c in finditer(&call, body, 0, body.len()) {
            let start = c[1].unwrap();
            let (mut depth, mut i) = (1i32, start);
            while i < body.len() && depth != 0 {
                depth += (body[i] == '(') as i32 - (body[i] == ')') as i32;
                i += 1;
            }
            let args = if i >= 1 { slice(body, start, i - 1) } else { &[][..] };
            sigs.push(split_args(args).iter().map(|a| kind(&ctx, a)).collect());
        }
        let lens: Vec<usize> = sigs.iter().map(|s| s.len()).collect();
        if sigs.is_empty()
            || !sigs.iter().any(|s| s.contains(&Some("f32")))
            || lens.iter().any(|&l| l != lens[0])
        {
            continue;
        }
        let mut params: Vec<&str> = vec![];
        let mut bad = false;
        for k in 0..sigs[0].len() {
            let ks: Vec<Option<&str>> = sigs.iter().map(|s| s[k]).collect();
            let has_f32 = ks.contains(&Some("f32"));
            let has_ptr = ks.contains(&Some("ptr"));
            let only = |v: &str| ks.iter().all(|&x| x == Some(v));
            if only("f32") {
                params.push("f32");
            } else if only("ptr") {
                params.push("void *");
            } else if !has_f32 && !has_ptr {
                params.push("s32");
            } else {
                bad = true;
                break;
            }
        }
        if bad {
            continue;
        }
        let ret = {
            let r = group(outside, m, 1);
            let n = r.iter().rposition(|&c| !crate::scan::py_isspace(c)).map_or(0, |p| p + 1);
            &r[..n]
        };
        let mut proto: Text = ret.to_vec();
        if ret.last() != Some(&'*') {
            proto.push(' ');
        }
        proto.extend_from_slice(callee);
        proto.push('(');
        proto.extend(params.join(", ").chars());
        proto.extend(");".chars());
        proto.extend_from_slice(group(outside, m, 3));
        let (ms, me) = (m[0].unwrap(), m[1].unwrap());
        let mut t = text[..ms].to_vec();
        t.extend(proto);
        t.extend_from_slice(&text[me..]);
        text = t;
    }
    if text != source {
        vec![(FAMILY.to_string(), text)]
    } else {
        vec![]
    }
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "call_site_prototype_repairs.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| {
            tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])
        })),
        _ => None,
    }
}
