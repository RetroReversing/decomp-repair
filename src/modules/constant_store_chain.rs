//! constant_store_chain.py: a run of stores of one constant, written as the chained assignment it was.
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{group, re, span};

type Text = Vec<char>;

const FAMILY: &str = "constant_store_chain";
const LIMIT: usize = 16;

/// `(lhs start, statement end, value)`.
type Entry = (usize, usize, Text);

fn runs(clean: &[char], opening: usize, end: usize) -> Vec<Vec<Entry>> {
    let value = r"-?(?:0[xX][0-9a-fA-F]+|\d+(?:\.\d+f?)?)[uUlL]*";
    let store = re(&format!(
        r"(?<=[;{{}}])(\s*)([*(\w][^;{{}}=!<>?]*?(?:->[^;{{}}=!<>?]*?)*)(?<![-+*/%&|^])\s*=\s*({value})\s*;"
    ));
    let declaration = re(r"^(?:(?:const|static|volatile|unsigned|signed|struct)\s+)*[A-Za-z_]\w*(?:\s*\*)*\s+\**[A-Za-z_]");
    let mut out = vec![];
    let mut run: Vec<Entry> = vec![];
    for at in opening..end.min(clean.len()) {
        if !matches!(clean[at], ';' | '{' | '}') {
            continue;
        }
        let Some(hit) = store.match_at(clean, at + 1) else { continue };
        let lhs = super::csource::strip(group(clean, &hit, 2));
        let starts = ["else", "return", "case", "do "].iter().any(|p| lhs.starts_with(&p.chars().collect::<Vec<_>>()[..]));
        let opens = lhs.iter().filter(|&&c| c == '(').count();
        let closes = lhs.iter().filter(|&&c| c == ')').count();
        if declaration.match_at(lhs, 0).is_some() || starts || opens != closes {
            continue;
        }
        let entry = (span(&hit, 2).0, hit[1].unwrap(), group(clean, &hit, 3).to_vec());
        if !run.is_empty() && run.last().unwrap().1 == at + 1 && run.last().unwrap().2 == entry.2 {
            run.push(entry);
        } else {
            if run.len() > 1 {
                out.push(std::mem::take(&mut run));
            }
            run = vec![entry];
        }
    }
    if run.len() > 1 {
        out.push(run);
    }
    out
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let mut out = vec![];
    for run in runs(&part.clean, part.opening, part.end) {
        let run = &run[..run.len().min(8)];
        for first in 0..run.len() - 1 {
            let picked = &run[first..];
            let mut names: Vec<Text> = vec![];
            for (a, b, _) in picked {
                let seg = &part.clean[*a..*b];
                let cut = seg.iter().rposition(|&c| c == '=').unwrap_or(0);
                let t = super::csource::strip(&seg[..cut]).to_vec();
                names.push(source[*a..*a + t.len()].to_vec());
            }
            let mut chain: Text = vec![];
            for (i, n) in names.iter().rev().enumerate() {
                if i > 0 {
                    chain.extend(" = ".chars());
                }
                chain.extend_from_slice(n);
            }
            chain.extend(" = ".chars());
            chain.extend_from_slice(&picked[0].2);
            chain.push(';');
            out.push((FAMILY.to_string(), edit(source, &[(picked[0].0, picked.last().unwrap().1, chain)])));
            if out.len() >= LIMIT {
                return out;
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "constant_store_chain.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])))
        }
        _ => None,
    }
}
