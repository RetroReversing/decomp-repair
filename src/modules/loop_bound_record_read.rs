//! loop_bound_record_read.py: a scalar global read as a loop's bound, as a one-member record (or `G[0]`).
use super::integer_repair_support::view;
use super::wave3_m_util::{finditer, grp, span};
use super::{cs, escape, rx};
use crate::pyre::{Regex, MULTILINE};

const FAMILY: &str = "loop_bound_record_read";
const IDENT: &str = r"[A-Za-z_]\w*";
const TYPE: &str = r"(?:s32|u32|s16|u16|s8|u8|int|unsigned\s+int|unsigned|short|unsigned\s+short|long)";

type Text = Vec<char>;

fn re(p: &str, f: u32) -> Regex { rx(&[&cs(p)], f) }
fn st(t: &[char]) -> String { t.iter().collect() }

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let mut out: Vec<Text> = vec![];
    let mut seen: Vec<Text> = vec![];
    let loop_re = re(&format!(r"\bfor\s*\([^;]*;\s*{IDENT}\s*(?:<|<=|!=)\s*({IDENT})\s*;"), 0);
    let fence_re = re(r"(?:\s*do\s*\{\s*\}\s*while\s*\(\s*0\s*\)\s*;)+\s*$", 0);
    let indent_re = re(r"([ \t]*)$", 0);
    let limit = &clean[..part.end.min(clean.len())];
    for lp in loop_re.find_all(limit) {
        let (lstart, _) = span(&lp, 0);
        if lstart < part.opening { continue; }
        let glob = grp(limit, &lp, 1).unwrap().to_vec();
        if seen.contains(&glob) { continue; }
        seen.push(glob.clone());
        let g = st(&escape(&glob));
        let decl_re = re(&format!(r"^[ \t]*extern\s+({TYPE})\s+{g}\s*;[^\n]*\n"), MULTILINE);
        let pre = &clean[..part.opening];
        let Some(decl) = decl_re.search(pre, 0) else { continue };
        let body = &clean[part.opening..part.end];
        let bad = re(&format!(r"(?<![\w.>]){g}\s*(?:=(?!=)|\+\+|--|[-+*/%&|^]=|\[)|(?&)\s*{g}\b|(?:\+\+|--)\s*{g}\b"), 0);
        if bad.search(body, 0).is_some() { continue; }
        let uses: Vec<usize> = re(&format!(r"(?<![\w.>]){g}\b"), 0).find_all(body).iter().map(|m| m[0].unwrap()).collect();
        let fence = fence_re.search(&clean[part.opening..lstart], 0);
        let t = grp(pre, &decl, 1).unwrap().to_vec();
        for record in [true, false] {
            let (head, read): (Text, Text) = if record {
                (cs(&format!("typedef struct {{ {} n; }} {}_record;\nextern {}_record {};\n", st(&t), st(&glob), st(&glob), st(&glob))), cs(&format!("{}.n", st(&glob))))
            } else {
                (cs(&format!("extern {} {}[];\n", st(&t), st(&glob))), cs(&format!("{}[0]", st(&glob))))
            };
            let drops: &[bool] = if fence.is_some() { &[true, false] } else { &[false] };
            for &drop in drops {
                let mut cuts: Vec<(usize, usize, Option<Text>)> = uses.iter().map(|&u| (part.opening + u, part.opening + u + glob.len(), Some(read.clone()))).collect();
                if drop {
                    let f = fence.as_ref().unwrap();
                    let im = indent_re.search(&source[..lstart], 0).unwrap();
                    let indent = grp(&source[..lstart], &im, 1).unwrap();
                    let mut r = vec!['\n'];
                    r.extend_from_slice(indent);
                    cuts.push((part.opening + f[0].unwrap(), part.opening + f[1].unwrap(), Some(r)));
                }
                cuts.push((decl[0].unwrap(), decl[1].unwrap(), None));
                cuts.sort();
                let (mut text, mut last): (Text, usize) = (vec![], 0);
                for (start, stop, new) in cuts {
                    text.extend_from_slice(&source[last.min(source.len())..start.min(source.len()).max(last.min(source.len()))]);
                    match new { None => text.extend_from_slice(&head), Some(n) => text.extend_from_slice(&n) }
                    last = stop;
                }
                text.extend_from_slice(&source[last.min(source.len())..]);
                out.push(text);
            }
        }
    }
    let mut uniq: Vec<Text> = vec![];
    for c in out { if !uniq.contains(&c) { uniq.push(c); } }
    let _ = finditer;
    uniq.into_iter().filter(|c| c != source).map(|c| (cs(FAMILY), c)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "loop_bound_record_read.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
