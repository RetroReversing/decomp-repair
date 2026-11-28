//! loop_global_base.py: a loop that reads a record pointer through the local stored to a global, reading the global
//! instead (`T *base = G;` at the top of the loop). Complete for every argument.
use super::csource::{blank, find, sub_with};
use super::pattern_repairs::{close, finditer, group, re, re_m, slice, slice_from};
use super::{cs, escape, rx};
use crate::pyre::DOTALL;

type Text = Vec<char>;
const FAMILY: &str = "loop_global_base";
const IDENT: &str = r"[A-Za-z_]\w*";
const KEYWORDS: [&str; 8] = ["return", "else", "goto", "break", "continue", "case", "default", "do"];
const LOOP_LIMIT: usize = 4;

fn string(t: &[char]) -> String {
    t.iter().collect()
}

fn esc(t: &[char]) -> String {
    string(&escape(t))
}

/// `_helpers(clean)`: `{return type: helper name}`.
fn helpers(clean: &[char]) -> Vec<(Text, Text)> {
    let pat = format!(
        r"(?:inline\s+static|static\s+inline|static)\s+({IDENT}(?:\s+{IDENT})*)\s*\*\s*({IDENT})\s*\(\s*u8\s*\*\s*({IDENT})\s*\)\s*\{{\s*return\s*\(\s*\1\s*\*\s*\)\s*\3\s*;\s*\}}"
    );
    let mut found: Vec<(Text, Text)> = vec![];
    for m in re(&pat).find_all(clean) {
        let (k, v) = (group(clean, &m, 1).to_vec(), group(clean, &m, 2).to_vec());
        if !found.iter().any(|(a, _)| *a == k) {
            found.push((k, v));
        }
    }
    found
}

fn inline_names(clean: &[char]) -> Vec<Text> {
    re(&format!(r"(?:inline|static)[\w \t*]*?[ \t*]({IDENT})\s*\([^;{{)]*\)\s*\{{"))
        .find_all(clean)
        .iter()
        .map(|m| group(clean, m, 1).to_vec())
        .collect()
}

/// `_pairs(body)`: `(P, G, T, end of the store)`.
fn pairs(body: &[char]) -> Vec<(Text, Text, Text, usize)> {
    let mut out: Vec<(Text, Text, Text, usize)> = vec![];
    let copy_re = re(&format!(r"(?<![\w.>])({IDENT})\s*=(?!=)\s*({IDENT})\s*;"));
    for copy in finditer(&copy_re, body, 0, body.len()) {
        let (g, p) = (group(body, &copy, 1).to_vec(), group(body, &copy, 2).to_vec());
        let decl = re_m(&format!(r"^[ \t]*({IDENT}(?:[ \t]+{IDENT})*)[ \t]*\*[ \t]*{}[ \t]*;", string(&p))).search(body, 0);
        let kw = |t: &[char]| KEYWORDS.contains(&string(t).as_str());
        let Some(decl) = decl else { continue };
        if kw(&g) || kw(&p) || re_m(&format!(r"^[ \t]*[\w ]+[ \t*]{}[ \t]*;", string(&g))).search(body, 0).is_some() || out.iter().any(|q| q.0 == p && q.1 == g) {
            continue;
        }
        out.push((p, g, group(body, &decl, 1).to_vec(), copy[1].unwrap()));
    }
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(span) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(opening) = clean[span.0..span.1.min(clean.len())].iter().position(|&c| c == '{').map(|p| p + span.0) else { return vec![] };
    let Some(end) = close(&clean, opening, '{', '}').filter(|&e| e != 0) else { return vec![] };
    let body = slice(&clean, opening, end);
    let helpers = helpers(&clean);
    let pure = inline_names(&clean);
    let call_re = re(&format!(r"(?<![\w.>])(?!(?:if|while|for|switch|return|sizeof)\b){IDENT}\s*\("));
    let loop_re = re(r"(?<![\w.>])(for|while)\s*\(");
    let mut result: Vec<(Text, Text)> = vec![];
    for (p, g, kind, stored) in pairs(body) {
        let (ps, gs) = (string(&p), string(&g));
        let word = format!(r"(?<![\w.>]){ps}\b");
        let wrote = re(&format!(
            r"(?<![\w.>])(?:{ps}|{gs})\s*(?:[-+*/|&^]|<<|>>)?=(?!=)|(?:\+\+|--)\s*{ps}\b|\b{ps}\s*(?:\+\+|--)"
        ));
        let word_re = re(&word);
        let scan = slice(&clean, opening + stored, end);
        for lp in loop_re.find_all(scan) {
            let head = opening + stored + lp[0].unwrap();
            let Some(stop) = close(&clean, head + (lp[1].unwrap() - lp[0].unwrap()) - 1, '(', ')').filter(|&s| s != 0) else { continue };
            let Some(brace) = re(r"\s*\{").match_at(slice(&clean, stop, end), 0) else { continue };
            let a = stop + brace[1].unwrap();
            let Some(b) = close(&clean, a - 1, '{', '}').filter(|&b| b != 0) else { continue };
            let inner = slice(&clean, a, b - 1);
            let calls = call_re.find_all(inner).iter().any(|c| {
                let t = &inner[c[0].unwrap()..c[1].unwrap()];
                let mut e = t.len();
                while e > 0 && "( \t\n".contains(t[e - 1]) {
                    e -= 1;
                }
                !pure.contains(&super::wave3_m_util::strip(&t[..e]).to_vec())
            });
            if calls || wrote.search(inner, 0).is_some() || word_re.search(inner, 0).is_none() {
                continue;
            }
            let mut local = "base".to_string();
            while re(&format!(r"\b{local}\b")).search(slice(&clean, opening, end), 0).is_some() {
                local.push('_');
            }
            let pad: Text = match re(r"\n([ \t]*)").match_at(slice_from(source, a), 0) {
                Some(m) => group(slice_from(source, a), &m, 1).to_vec(),
                None => vec![],
            };
            let src_inner = slice(source, a, b - 1);
            let local_t = cs(&local);
            let text = super::csource::sub(&word_re, src_inner, &local_t);
            let kind_s = string(&kind);
            let decl_line = |t: &[char]| -> Text {
                let mut o = slice(source, 0, a).to_vec();
                o.push('\n');
                o.extend_from_slice(&pad);
                o.extend(cs(&format!("{kind_s} *{local} = {gs};")));
                o.extend_from_slice(t);
                o.extend_from_slice(slice_from(source, b - 1));
                o
            };
            let mut offers = vec![decl_line(&text)];
            if let Some((_, helper)) = helpers.iter().find(|(k, _)| *k == kind) {
                let cast = rx(&[&cs(&format!(r"({IDENT})(\s*=\s*)\(\s*{}\s*\*\s*\)\s*\((.*?)\);", esc(&kind)))], DOTALL);
                let (a1, a2) = (cs(&format!("(u8 *) {local}")), cs(&format!("(u8 *){local}")));
                let changed = sub_with(&cast, &text, |t, m| {
                    let arg = group(t, m, 3);
                    let has = |n: &[char]| arg.windows(n.len()).any(|w| w == n);
                    if has(&a1) || has(&a2) {
                        let mut o = group(t, m, 1).to_vec();
                        o.extend_from_slice(group(t, m, 2));
                        o.extend_from_slice(helper);
                        o.push('(');
                        o.extend_from_slice(arg);
                        o.extend(cs(");"));
                        o
                    } else {
                        t[m[0].unwrap()..m[1].unwrap()].to_vec()
                    }
                });
                if changed != text {
                    offers.push(decl_line(&changed));
                }
            }
            for offer in offers {
                if !result.iter().any(|(_, t)| *t == offer) {
                    result.push((cs(FAMILY), offer));
                }
            }
            if result.len() >= LOOP_LIMIT * 2 {
                return result;
            }
        }
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    match name {
        "loop_global_base.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
