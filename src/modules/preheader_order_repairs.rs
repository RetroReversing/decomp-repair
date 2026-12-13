//! preheader_order_repairs.py: bounded permutations of independent, pure local setup before a loop or label.
//! Complete for every argument (`language`/`int_bits` are the keyword-only arguments, `None` allowed).
use super::csource::blank;
use super::integer_repair_support::{edit, view, IDENT, NUMBER};
use super::pattern_repairs::{close, finditer, re, re_m, slice};
use super::wave3_m_util::{grp, strip};
use super::{cs, escape};

type Text = Vec<char>;

const FAMILY: &str = "pure_preheader_order";
const LIMIT: usize = 6;
const INTEGER: &str = r"(?:unsigned(?:\s+(?:int|long|short|char))?|signed(?:\s+(?:int|long|short|char))?|int|long|short|char|[su](?:8|16|32|64))";

fn st(t: &[char]) -> String { t.iter().collect() }
fn count(t: &[char], c: char) -> usize { t.iter().filter(|&&x| x == c).count() }
fn rstrip(t: &[char]) -> &[char] { super::pattern_repairs::rstrip(t) }

fn uniq(v: Vec<Text>) -> Vec<Text> {
    let mut out: Vec<Text> = vec![];
    for x in v { if !out.contains(&x) { out.push(x); } }
    out
}

/// `variants(source, name, header='', *, language=None, int_bits=None)`. Complete.
pub fn variants(source: &[char], name: &[char], header: &[char], language: Option<&[char]>, int_bits: Option<i128>) -> Vec<(Text, Text)> {
    if language != Some(&cs("c")[..]) || int_bits != Some(32) {
        return vec![];
    }
    if source.len().max(header.len()) > 128000 {
        return vec![];
    }
    let Some(mut part) = view(source, name) else { return vec![] };
    let end = close(&part.clean, part.opening, '{', '}');
    let mut both = source.to_vec();
    both.push('\n');
    both.extend_from_slice(header);
    let context = blank(&both);
    let Some(end) = end.filter(|&e| e != 0) else { return vec![] };
    part.end = end;
    if re(r"\\(?:\r\n?|\n)|\?\?|%:").search(&both, 0).is_some()
        || re(r"\b(?:class|template|namespace|operator|asm|__asm|__asm__|setjmp|longjmp|_Pragma|__LINE__|__COUNTER__|__FILE__)\b").search(&context, 0).is_some()
        || re_m(r"^\s*#\s*(\w+)").find_all(&context).iter().any(|m| st(grp(&context, m, 1).unwrap()) != "define")
    {
        return vec![];
    }
    let body = part.body().to_vec();
    if re(r"\b(?:struct|union|enum|typedef|typeof|__typeof__|__auto_type|__attribute__|__declspec|_Generic|_Atomic)\b").search(&body, 0).is_some() {
        return vec![];
    }
    let macros: Vec<Text> = uniq(re_m(&format!(r"^\s*#\s*define\s+({IDENT})\b")).find_all(&context).iter().map(|m| grp(&context, m, 1).unwrap().to_vec()).collect());
    let mut banned: Vec<Text> = ["void", "static", "extern", "typedef", "int", "unsigned", "signed", "long", "short", "char"].iter().map(|x| cs(x)).collect();
    banned.push(name.to_vec());
    if macros.iter().any(|m| banned.contains(m)) {
        return vec![];
    }
    let callbacks: Vec<Text> = uniq(re(&format!(r"\btypedef\s+void\s*\(\s*\*\s*({IDENT})\s*\)\s*\([^();{{}}]*\)\s*;")).find_all(&context).iter().map(|m| grp(&context, m, 1).unwrap().to_vec()).collect());
    let aliases: Vec<Text> = uniq(re(r"\btypedef\s+(?:(?:unsigned|signed)\s+)?(?:int|long|short|char)(?:\s+(?:int|long))?\s+([su](?:8|16|32|64))\s*;").find_all(&context).iter().map(|m| grp(&context, m, 1).unwrap().to_vec()).collect());
    let mut types0 = callbacks.clone();
    types0.extend(re(&format!(r"\b{INTEGER}\b")).find_all(&context).iter().map(|m| grp(&context, m, 0).unwrap().to_vec()));
    let su = re(r"[su]\d+\Z");
    let types: Vec<Text> = uniq(types0).into_iter().filter(|t| su.match_at(t, 0).is_none() || aliases.contains(t)).collect();
    let mut declarations: Vec<(Text, Vec<(Text, bool)>)> = vec![];
    let mut alt = String::from(INTEGER);
    for t in &callbacks { alt.push('|'); alt.push_str(&st(&escape(t))); }
    let pattern = re(&format!(r"\b({alt})\s+({IDENT})\s*(?=[;,=)])"));
    let sig_re = re(&format!(r"\b{}\s*\([^{{}};]*\)\s*$", st(&escape(name))));
    let signature: Option<Text> = sig_re.search(slice(&part.clean, 0, part.opening), 0).map(|m| slice(&part.clean, 0, part.opening)[m[0].unwrap()..m[1].unwrap()].to_vec());
    let mut local_context: Text = signature.clone().unwrap_or_default();
    local_context.push('\n');
    local_context.extend_from_slice(&body);
    let ident = re(IDENT);
    let local_words: Vec<Text> = ident.find_all(&local_context).iter().map(|m| grp(&local_context, m, 0).unwrap().to_vec()).collect();
    if local_words.iter().any(|w| macros.contains(w)) {
        return vec![];
    }
    let sig_len = signature.as_ref().map_or(0, |s| s.len());
    for hit in pattern.find_all(&local_context) {
        let variable = grp(&local_context, &hit, 2).unwrap().to_vec();
        let hs = hit[0].unwrap();
        let own_scope;
        if signature.is_some() && hs < sig_len {
            let prefix = &local_context[..hs];
            own_scope = count(prefix, '(') as isize - count(prefix, ')') as isize == 1 && matches!(rstrip(prefix).last(), Some('(') | Some(','));
        } else {
            let cut = hs as isize - sig_len as isize - 1;
            if cut < 0 {
                return vec![]; // unreachable: a hit starts at a word character, after the separator
            }
            let prefix = slice(&body, 0, cut as usize);
            own_scope = count(prefix, '{') == count(prefix, '}') && count(prefix, '(') == count(prefix, ')')
                && matches!(rstrip(prefix).last(), None | Some(';') | Some('{') | Some('}'));
        }
        let kind = grp(&local_context, &hit, 1).unwrap().to_vec();
        match declarations.iter_mut().find(|(v, _)| *v == variable) {
            Some((_, d)) => d.push((kind, own_scope)),
            None => declarations.push((variable, vec![(kind, own_scope)])),
        }
    }
    let mut eligible: Vec<(Text, Text)> = vec![];
    for (variable, definitions) in &declarations {
        if !(definitions.len() == 1 && definitions[0].1 && types.contains(&definitions[0].0) && !macros.contains(&definitions[0].0) && !macros.contains(variable)) {
            continue;
        }
        let v = st(&escape(variable));
        let n = re(&format!(r"\b(?:{INTEGER}|{IDENT})\s+\**\s*{v}\s*(?=[;,=)\[])")).find_all(&local_context).len();
        if n != 1 {
            continue;
        }
        if re(&format!(r"(?&)\s*\b{v}\b|\b(?:volatile|_Atomic|static|extern|register)\b[^;{{}}]*\b{v}\b")).search(&local_context, 0).is_some() {
            continue;
        }
        eligible.push((variable.clone(), definitions[0].0.clone()));
    }
    let functions: Vec<Text> = uniq(re_m(&format!(r"(?:^|[;{{}}])\s*(?:extern\s+)?void\s+({IDENT})\s*\([^();{{}}]*\)\s*[;{{]")).find_all(&context).iter().map(|m| grp(&context, m, 1).unwrap().to_vec()).collect());
    let statement = re(&format!(r"(?<=[;{{}}])\s*({IDENT})\s*=\s*([^;{{}}]+);"));
    let statements = finditer(&statement, &part.clean, part.opening + 1, part.end.saturating_sub(1));
    let clean = &part.clean;
    let tail_re = re(&format!(r"\s*(?:{IDENT}\s*:(?!:)|(?:for|while)\s*\(|do\s*{{)"));
    let number_re = re(&format!(r"(?<![\w.]){NUMBER}(?![\w.])"));
    let mut result: Vec<(Text, Text)> = vec![];
    let dedupe = |r: Vec<(Text, Text)>| -> Vec<(Text, Text)> {
        let mut out: Vec<(Text, Text)> = vec![];
        for x in r { if !out.contains(&x) { out.push(x); } }
        out
    };
    for (end_index, last) in statements.iter().enumerate() {
        let tail = slice(clean, last[1].unwrap(), part.end.saturating_sub(1));
        if tail_re.match_at(tail, 0).is_none() {
            continue;
        }
        let mut group = vec![last];
        for previous in statements[end_index.saturating_sub(2)..end_index].iter().rev() {
            if !strip(slice(clean, previous[1].unwrap(), group[0][0].unwrap())).is_empty() {
                break;
            }
            group.insert(0, previous);
        }
        if group.len() < 2 {
            continue;
        }
        let prefix = slice(clean, part.opening + 1, group[0][0].unwrap());
        if count(prefix, '(') != count(prefix, ')') {
            continue;
        }
        let mut destinations: Vec<Text> = vec![];
        for h in &group {
            let d = grp(clean, h, 1).unwrap().to_vec();
            if !destinations.contains(&d) { destinations.push(d); }
        }
        if destinations.len() != group.len() || !destinations.iter().all(|d| eligible.iter().any(|(v, _)| v == d)) {
            continue;
        }
        let mut valid = true;
        for hit in &group {
            let expr = grp(clean, hit, 2).unwrap();
            let mut spaced = vec![];
            let mut last_end = 0;
            for m in number_re.find_all(expr) {
                spaced.extend_from_slice(&expr[last_end..m[0].unwrap()]);
                spaced.push(' ');
                last_end = m[1].unwrap();
            }
            spaced.extend_from_slice(&expr[last_end..]);
            let words: Vec<Text> = uniq(ident.find_all(&spaced).iter().map(|m| grp(&spaced, m, 0).unwrap().to_vec()).collect());
            let (s2, e2) = (hit[4].unwrap(), hit[5].unwrap());
            let raw = slice(source, s2, e2);
            if strip(expr).is_empty()
                || raw.iter().any(|&c| c == '"' || c == '\'')
                || words.iter().any(|w| macros.contains(w) || destinations.contains(w))
                || !words.iter().all(|w| eligible.iter().any(|(v, _)| v == w) || functions.contains(w) || types.contains(w))
                || re(r"[^\w\s()+\-|^~<>]").search(expr, 0).is_some()
                || re(r"\+\+|--|->|(?<!<)<(?!<)|(?<!>)>(?!>)").search(expr, 0).is_some()
                || re(&format!(r"\b{IDENT}\s*\(")).search(expr, 0).is_some()
                || words.iter().any(|w| eligible.iter().any(|(v, k)| v == w && callbacks.contains(k)) && !destinations.contains(w))
                || count(expr, '(') != count(expr, ')')
            {
                valid = false;
                break;
            }
        }
        if !valid {
            continue;
        }
        let texts: Vec<Text> = group.iter().map(|h| strip(slice(source, h[0].unwrap(), h[1].unwrap())).to_vec()).collect();
        let n = texts.len();
        let mut order: Vec<usize> = (0..n).collect();
        let original: Vec<usize> = order.clone();
        // itertools.permutations: lexicographic order of index tuples
        let mut perms: Vec<Vec<usize>> = vec![];
        loop {
            perms.push(order.clone());
            let mut i = n - 1;
            while i > 0 && order[i - 1] >= order[i] { i -= 1; }
            if i == 0 { break; }
            let mut j = n - 1;
            while order[j] <= order[i - 1] { j -= 1; }
            order.swap(i - 1, j);
            order[i..].reverse();
        }
        for order in perms {
            if order != original {
                let mut replacement = vec!['\n'];
                for (k, &i) in order.iter().enumerate() {
                    if k > 0 { replacement.push('\n'); }
                    replacement.extend_from_slice(&texts[i]);
                }
                let (a, b) = (group[0][0].unwrap(), group[n - 1][1].unwrap());
                result.push((cs(FAMILY), edit(source, &[(a, b, replacement)])));
            }
            if result.len() >= LIMIT {
                return dedupe(result);
            }
        }
    }
    dedupe(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "preheader_order_repairs.variants" => {
            let language = if a[3] == "none" { None } else { Some(text(a[3])) };
            let bits = if a[4] == "none" { None } else { Some(int(a[4]) as i128) };
            Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2]), language.as_deref(), bits), |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
