//! compare_load_weight.py: a global compared with a constant read into a local in a one-shot scope two or three deep, so its
//! load outranks the constant in local-alloc. Complete for every argument.
use super::csource::{blank, find};
use super::pattern_repairs::{close, close_paren, re, re_m, slice, slice_from};
use super::wave3_m_util::{find_ch, grp, rfind_ch, span};
use super::cs;

type Text = Vec<char>;

const FAMILY: &str = "compare_load_weight";
const LIMIT: usize = 6;
const DEPTHS: [usize; 3] = [2, 1, 3];
const IDENT: &str = r"[A-Za-z_]\w*";
const INT: &str = r"-?(?:0[xX][0-9A-Fa-f]+|\d+)[uUlL]*";

/// `_fresh(clean, base='mode')`: a name not yet used in the text.
fn fresh(clean: &[char]) -> String {
    let (mut name, mut n) = ("mode".to_string(), 2);
    while re(&format!(r"\b{name}\b")).search(clean, 0).is_some() {
        name = format!("mode{n}");
        n += 1;
    }
    name
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(sp) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(opening) = find_ch(&clean, '{', sp.0, sp.1) else { return vec![] };
    let Some(end) = close(&clean, opening, '{', '}') else { return vec![] };
    let body: Text = slice(&clean, opening, end).to_vec();
    let header: Text = slice(&clean, sp.0, opening).to_vec();
    let before: Text = slice(&clean, 0, sp.0).to_vec();
    let site = re(&format!(r"(?<=[;{{}}])(\s*)if\s*\(\s*({IDENT})\s*([!=]=)\s*({INT})\s*\)"));
    let mut results: Vec<(Text, Text)> = vec![];
    for m in site.find_all(&body) {
        let glob: Text = grp(&body, &m, 2).unwrap().to_vec();
        let g: String = glob.iter().collect();
        let local_decl = re(&format!(
            r"(?:^|(?<=[;{{}}(,]))\s*(?:(?:const|unsigned|signed|struct|volatile)\s+)*{IDENT}[\s*]+{g}\s*(?:[;=,\[)])"
        ));
        if re(&format!(r"\b{g}\b")).search(&header, 0).is_some() || local_decl.search(&body, 0).is_some() {
            continue;
        }
        let ext = re(&format!(r"\bextern\b[^;]*\b{g}\b")).search(&before, 0).is_some();
        if !ext && re_m(&format!(r"^[^\n(]*\b{g}\s*(?:;|=|\[)")).search(&before, 0).is_none() {
            continue;
        }
        let (ms, me) = span(&m, 0);
        let start = opening + ms + (m[3].unwrap() - m[2].unwrap());
        let first_paren = body[ms..me].iter().position(|&c| c == '(').unwrap();
        let cond_open = opening + ms + first_paren;
        let cond_close = close_paren(&clean, cond_open).unwrap_or(0);
        let line = rfind_ch(source, '\n', 0, start).map_or(0, |p| p + 1);
        let indent: Text = slice_from(source, line).iter().copied().take_while(|&c| c == ' ' || c == '\t').collect();
        let ind: String = indent.iter().collect();
        let local = fresh(&clean);
        let (op, num) = (grp(&body, &m, 3).unwrap(), grp(&body, &m, 4).unwrap());
        let (op, num): (String, String) = (op.iter().collect(), num.iter().collect());
        for depth in DEPTHS {
            let load = format!("{}{local} = {g};{}", "do { ".repeat(depth), " } while (0);".repeat(depth));
            let mut text: Text = source[..start].to_vec();
            text.extend(cs(&format!("{load}\n{ind}if ({local} {op} {num})")));
            text.extend_from_slice(slice_from(source, cond_close));
            let mut t2: Text = slice(&text, 0, opening + 1).to_vec();
            t2.extend(cs(&format!("\n    __typeof__({g}) {local};")));
            t2.extend_from_slice(slice_from(&text, opening + 1));
            results.push((cs(FAMILY), t2));
        }
    }
    results.truncate(LIMIT);
    results
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "compare_load_weight.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
