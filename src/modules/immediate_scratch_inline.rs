//! immediate_scratch_inline.py: a scratch local that only carries a value to the next statement, written at that statement.
//! Reuses the locals/statements helpers of `repeated_block_scratch_reuse` (the Python imports them from there).
use super::pattern_repairs::{re, splice, Edit};
use super::repeated_block_scratch_reuse::{declared, function, mentions, statements};
use super::{cs, escape};

const FAMILY: &str = "immediate_scratch_inline";
const IDENT: &str = r"[A-Za-z_]\w*";

type Text = Vec<char>;

fn named(t: &[char]) -> Vec<Text> {
    re(&format!(r"(?<![\w.>]){IDENT}")).find_all(t).iter().map(|m| t[m[0].unwrap()..m[1].unwrap()].to_vec()).collect()
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some((clean, opening, end, _start)) = function(source, name) else { return vec![] };
    let decls = declared(&clean, opening, end);
    if decls.is_empty() || re(r"\b(?:for|while|do|goto|switch|if|else)\b").search(&clean[opening..end.min(clean.len())], 0).is_some() { return vec![]; }
    let stmts = statements(&clean, decls.last().unwrap().2 .1, end - 1);
    let text: Vec<Text> = stmts.iter().map(|&(a, b)| clean[a..b.min(clean.len())].to_vec()).collect();
    let mut edits: Vec<Edit> = vec![];
    for (_, names, _) in &decls {
        for local in names {
            let esc: String = escape(local).iter().collect();
            let assign = re(&format!(r"\s*{esc}\s*=(?!=)"));
            let sets: Vec<usize> = (0..text.len()).filter(|&i| assign.match_at(&text[i], 0).is_some()).collect();
            if sets.len() < 2 { continue; }
            let take = re(&format!(r"\s*{esc}\s*=\s*([^;]*);"));
            let mut inlined: Vec<(usize, Text)> = vec![];
            for &i in &sets {
                let m = take.match_at(&text[i], 0).expect("a statement ends in `;`");
                let value = super::csource::strip(&text[i][m[2].unwrap()..m[3].unwrap()]).to_vec();
                if i + 1 >= text.len() || re(&format!(r"{IDENT}\s*\(|=|\+\+|--")).search(&value, 0).is_some()
                    || named(&value).contains(local) { continue; }
                let later: Vec<usize> = (i + 1..text.len()).filter(|&j| !mentions(&text[j], local, 0, text[j].len()).is_empty()).collect();
                let nxt = &text[i + 1];
                let lhs = re(&format!(r"\s*({IDENT})\s*=(?!=)")).match_at(nxt, 0);
                if later.first() != Some(&(i + 1)) || mentions(nxt, local, 0, nxt.len()).len() != 1 { continue; }
                if later.len() > 1 && !sets.contains(&later[1]) { continue; }
                if let Some(l) = lhs {
                    if named(&value).contains(&nxt[l[2].unwrap()..l[3].unwrap()].to_vec()) { continue; }
                }
                inlined.push((i, value));
            }
            for (i, value) in inlined {
                let (a, b) = stmts[i];
                edits.push((a, b, vec![]));
                let (ra, rb) = stmts[i + 1];
                let wrapped = if re(r"^[\w.]+\Z").search(&value, 0).is_some() {
                    value.clone()
                } else {
                    let mut w = vec!['('];
                    w.extend_from_slice(&value);
                    w.push(')');
                    w
                };
                for at in mentions(&clean, local, ra, rb) { edits.push((at, at + local.len(), wrapped.clone())); }
            }
        }
    }
    if edits.is_empty() { return vec![]; }
    edits.sort();
    edits.reverse();
    vec![(FAMILY.to_string(), splice(source.to_vec(), &edits))]
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "immediate_scratch_inline.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
        _ => None,
    }
}
