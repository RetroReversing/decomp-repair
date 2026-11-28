//! wide_pair_value.py: a 64-bit value m2c read as two words: a `(0, 0)` argument pair, and a returned pair stored one
//! word each. Complete for every argument (`asm` `none` reads as empty).
use super::call_site_prototype_repairs::split_args;
use super::csource::splitlines;
use super::integer_repair_support::{edit, view, View, IDENT};
use super::pattern_repairs::{close_paren, finditer, group, re, re_m, span, Edit};
use super::wave3_m_util::{fullmatch, rstrip, strip, lstrip};
use super::{cs, escape};

type Text = Vec<char>;
const ARGUMENT: &str = "wide_zero_argument";
const RESULT: &str = "wide_return_store";
const KEYWORDS: [&str; 8] = ["if", "while", "for", "switch", "return", "sizeof", "do", "else"];

fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn full(p: &str, t: &[char]) -> Option<Vec<Option<usize>>> {
    fullmatch(&[&cs(p)], 0, t)
}

/// `_stored(asm)`: `[(callee, symbol of $v0, symbol of $v1)]`.
fn stored(asm: &[char]) -> Vec<(Text, Text, Text)> {
    let comment = re(r"/\*.*?\*/");
    let rows: Vec<Text> = splitlines(asm)
        .into_iter()
        .map(|line| {
            let l = super::csource::sub(&comment, line, &[]);
            let l = match l.iter().position(|&c| c == '#') { Some(p) => l[..p].to_vec(), None => l };
            let words: Vec<String> = split_ws(&l);
            cs(&words.join(" "))
        })
        .filter(|r| !r.is_empty() && r.last() != Some(&':'))
        .collect();
    let mut out = vec![];
    let jal = format!(r"jal ({IDENT})");
    let sw = format!(r"sw \$(v0|v1), %lo\(({IDENT})\)\(\$\w+\)");
    let jump = re(r"(?:j|jal|jr|b\w*)\b");
    for i in 0..rows.len() {
        let Some(call) = full(&jal, &rows[i]) else { continue };
        let mut found: Vec<(Text, Text)> = vec![];
        for after in rows.iter().take((i + 8).min(rows.len())).skip(i + 2) {
            if jump.match_at(after, 0).is_some() {
                break;
            }
            if let Some(h) = full(&sw, after) {
                let (k, v) = (group(after, &h, 1).to_vec(), group(after, &h, 2).to_vec());
                if !found.iter().any(|f| f.0 == k) {
                    found.push((k, v));
                }
            }
        }
        if found.len() == 2 {
            let get = |k: &str| found.iter().find(|f| f.0 == cs(k)).unwrap().1.clone();
            out.push((group(&rows[i], &call, 1).to_vec(), get("v0"), get("v1")));
        }
    }
    out
}

fn split_ws(t: &[char]) -> Vec<String> {
    let mut out = vec![];
    let mut cur = String::new();
    for &c in t {
        if crate::scan::py_isspace(c) {
            if !cur.is_empty() { out.push(std::mem::take(&mut cur)); }
        } else {
            cur.push(c);
        }
    }
    if !cur.is_empty() { out.push(cur); }
    out
}

fn declare(part: &View, header: &[char], callee: &[char], kind: &str) -> Vec<Edit> {
    let c = st(&escape(callee));
    let declaration = re_m(&format!(r"^[^\n=(){{}}#]*\b[\w*]+[ \t*]+{c}\s*\([^;{{}}]*\)\s*[;{{]"));
    if declaration.search(&part.clean[..part.opening], 0).is_some() || declaration.search(header, 0).is_some() {
        return vec![];
    }
    let clean = &part.clean;
    let mut start: isize = super::csource::rfind_char(clean, '\n', part.opening);
    while start > 0 {
        let last = rstrip(&clean[..start as usize]).last().copied();
        if matches!(last, Some(';') | Some('}') | None) {
            break;
        }
        start = super::csource::rfind_char(clean, '\n', start as usize);
    }
    let start = (start + 1).max(0) as usize;
    vec![(start, start, cs(&format!("extern {kind} {}();\n", st(callee))))]
}

fn arguments(part: &View, header: &[char]) -> Vec<(String, Text)> {
    let mut out = vec![];
    let clean = &part.clean;
    let region = &clean[part.opening..part.end];
    let call = re(&format!(r"(?<![\w.>])({IDENT})\s*\("));
    let literal = format!(r"(?:0[xX][0-9a-fA-F]+|\d+)[uUlL]*");
    let zero = r"(?:0[xX]0+|0)[uUlL]*";
    let wide = r"\s*(?:unsigned\s+long\s+long|u64|uint64_t)(?:\s+[A-Za-z_]\w*)?\s*";
    for hit in finditer(&call, region, 0, region.len()) {
        let callee = group(region, &hit, 1);
        if KEYWORDS.contains(&st(callee).as_str()) {
            continue;
        }
        let at = part.opening + hit[0].unwrap();
        if !matches!(rstrip(&clean[..at]).last(), Some(';') | Some('{') | Some('}') | Some(':') | Some(')')) {
            continue;
        }
        let paren = part.opening + hit[1].unwrap() - 1;
        let Some(after) = close_paren(clean, paren) else { continue };
        if !lstrip(&clean[after..]).starts_with(&[';']) {
            continue;
        }
        let args = split_args(&part.source[paren + 1..after - 1]);
        let mut ctx = clean[..part.opening].to_vec();
        ctx.push('\n');
        ctx.extend_from_slice(header);
        let decl = re(&format!(r"\b{}\s*\(([^;{{}}]*)\)\s*[;{{]", st(&escape(callee))));
        let decls = decl.find_all(&ctx);
        if decls.len() != 1 {
            continue;
        }
        let dtext = group(&ctx, &decls[0], 1).to_vec();
        let params = split_args(&dtext);
        if dtext.windows(3).any(|w| w == ['.', '.', '.']) || params.len() + 1 != args.len() {
            continue;
        }
        let mut i = 0;
        while i + 1 < args.len() {
            if i < params.len() && full(wide, &params[i]).is_some() && full(zero, &args[i]).is_some() && full(&literal, &args[i + 1]).is_some() {
                let low: Text = {
                    let a = &args[i + 1];
                    let mut e = a.len();
                    while e > 0 && "uUlL".contains(a[e - 1]) { e -= 1; }
                    a[..e].to_vec()
                };
                let mut parts: Vec<Text> = args[..i].to_vec();
                let mut w = low;
                w.extend(cs("ULL"));
                parts.push(w);
                parts.extend_from_slice(&args[i + 2..]);
                let mut t = callee.to_vec();
                t.push('(');
                for (k, p) in parts.iter().enumerate() {
                    if k > 0 { t.extend(cs(", ")); }
                    t.extend_from_slice(p);
                }
                t.push(')');
                out.push((ARGUMENT.to_string(), edit(&part.source, &[(at, after, t)])));
            }
            i += 2;
        }
    }
    out
}

fn results(part: &View, header: &[char], asm: &[char]) -> Vec<(String, Text)> {
    let mut out = vec![];
    let clean = &part.clean;
    let mut seen: Vec<(Text, Text)> = vec![];
    for (_, a, b) in stored(asm) {
        if !seen.contains(&(a.clone(), b.clone())) {
            seen.push((a, b));
        }
    }
    let word = |s: &str| format!(r"(?:\(\*\([^()]*\*\)\s*&\s*{s}\)|\*\([^()]*\*\)\s*&\s*{s}|{s})");
    for (first, second) in seen {
        let (f, g) = (st(&first), st(&second));
        let pattern = re(&format!(
            r"(?P<t>{IDENT})\s*=\s*(?:\([^()]*\)\s*)?(?P<f>{IDENT})\s*\(\s*\)\s*;\s*{}\s*=\s*(?:\([^()]*\)\s*)?(?P=t)\s*;\s*{}\s*=\s*(?:\([^()]*\)\s*)?(?P=t)\s*;",
            word(&f), word(&g)
        ));
        for hit in finditer(&pattern, clean, part.opening, part.end) {
            let t = group(clean, &hit, 1);
            let tail = &clean[hit[1].unwrap()..part.end];
            if !re(&format!(r"\b{}\b", st(&escape(t)))).find_all(tail).is_empty() {
                continue;
            }
            let callee = group(clean, &hit, 2);
            let text = cs(&format!("*(unsigned long long *) &{f} = ((unsigned long long (*)()) {})();", st(callee)));
            let mut edits = declare(part, header, callee, "unsigned long long");
            edits.push((hit[0].unwrap(), hit[1].unwrap(), text));
            out.push((RESULT.to_string(), edit(&part.source, &edits)));
        }
    }
    let _ = (span, strip);
    out
}

/// `variants(source, name, header='', asm='')`.
pub fn variants(source: &[char], name: &[char], header: &[char], asm: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let mut v = arguments(&part, header);
    if !asm.is_empty() {
        v.extend(results(&part, header, asm));
    }
    v
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "wide_pair_value.variants" => {
            let asm = if a[3] == "none" { vec![] } else { text(a[3]) };
            Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2]), &asm), |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])))
        }
        _ => None,
    }
}
