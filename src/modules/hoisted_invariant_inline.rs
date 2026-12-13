//! hoisted_invariant_inline.py: a loop invariant m2c named after the register the compiler hoisted it into, written where
//! it is used. Complete for every argument.
use super::cs;
use super::csource::strip;
use super::display_cursor_record_repairs::statements;
use super::escape;
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{find_text, finditer, group, re, slice, Edit};

type Text = Vec<char>;

const FAMILY: &str = "hoisted_invariant_inline";
const LIMIT: usize = 6;
const IDENT: &str = r"[A-Za-z_]\w*";
const TYPES: [&str; 12] = ["s8", "u8", "s16", "u16", "s32", "u32", "int", "unsigned", "long", "short", "char", "signed"];

fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn esc(t: &[char]) -> String {
    st(&escape(t))
}

/// `len(_assigned(body, name))`.
fn assigned(body: &[char], name: &[char]) -> usize {
    let n = esc(name);
    re(&format!(
        r"(?<![\w.>]){n}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)|(?<![\w.>])(?:\+\+|--)\s*{n}\b|(?<![\w.>]){n}\s*(?:\+\+|--)"
    ))
    .find_all(body)
    .len()
}

/// `_python_loops(clean, start, end)`.
pub fn loops(clean: &[char], start: usize, end: usize) -> Vec<(usize, usize)> {
    let mut out = vec![];
    let tail = re(r"\s*\([^;{}]*\)\s*;");
    for hit in finditer(&re(r"\b(?:do|while|for)\b"), clean, start, end) {
        let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
        let word = st(&clean[hs..he]);
        if word == "while" && tail.match_at(slice(clean, he, he + 200), 0).is_some() {
            continue;
        }
        let Some(brace) = (he..end.min(clean.len())).find(|&i| clean[i] == '{') else { continue };
        if slice(clean, he, brace).contains(&';') && word != "for" {
            continue;
        }
        let (mut depth, mut i) = (0i64, brace);
        while i < end {
            depth += (clean[i] == '{') as i64;
            depth -= (clean[i] == '}') as i64;
            if depth == 0 {
                break;
            }
            i += 1;
        }
        out.push((brace, i));
    }
    out
}

struct Found {
    a: usize,
    b: usize,
    local: Text,
    value: Text,
    reads: Vec<usize>,
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let (start, end) = (part.opening + 1, part.end - 1);
    let Some(sig) = re(&format!(r"\b{}\s*\(([^)]*)\)", esc(name))).search(&clean[..(part.opening + 1).min(clean.len())], 0) else { return vec![] };
    if re(r"\b(?:volatile|asm|goto)\b").search(slice(clean, part.opening, part.end), 0).is_some() {
        return vec![];
    }
    let params_text = group(clean, &sig, 1).to_vec();
    let mut parameters: Vec<Text> = vec![];
    for m in re(&format!(r"({IDENT})\s*(?:,|\Z)")).find_all(&params_text) {
        let p = group(&params_text, &m, 1).to_vec();
        if !TYPES.contains(&st(&p).as_str()) && !parameters.contains(&p) {
            parameters.push(p);
        }
    }
    let body = slice(clean, start, end);
    let spans = statements(clean, start, end);
    let lps = loops(clean, start, end);
    let plain = re(&format!(r"({IDENT})\s*=(?!=)\s*([^;]+);\Z"));
    let decl = re(&format!(r"(?:{IDENT}\s+)+\**\s*({IDENT})\s*;\Z"));
    let weird = re(r"[.]\d|\d[.]|\d[fF]\b|->|\[|\*\s*\w|\(\s*(?:f32|f64|float|double)");
    let call = re(&format!(r"\b(?!(?:{})\b){IDENT}\s*\(", TYPES.join("|")));
    let mut found: Vec<Found> = vec![];
    for &(a, b) in &spans {
        let text = &clean[a..b];
        let Some(m) = plain.match_at(text, 0) else { continue };
        if decl.match_at(text, 0).is_some() {
            continue;
        }
        let local = group(text, &m, 1).to_vec();
        let value = strip(group(text, &m, 2)).to_vec();
        if parameters.contains(&local) || assigned(body, &local) != 1 || re(&format!(r"(?&)\s*{}\b", esc(&local))).search(body, 0).is_some() {
            continue;
        }
        let names: Vec<Text> = re(IDENT).find_all(&value).iter().map(|f| group(&value, f, 0).to_vec()).filter(|n| !TYPES.contains(&st(n).as_str())).collect();
        if !names.iter().all(|n| parameters.contains(n)) || names.iter().any(|p| assigned(body, p) != 0) || weird.search(&value, 0).is_some() {
            continue;
        }
        if call.search(&value, 0).is_some() || value.len() > 60 {
            continue;
        }
        let region = slice(clean, b, end);
        let reads: Vec<usize> = re(&format!(r"(?<![\w.>]){}\b", esc(&local)))
            .find_all(region)
            .iter()
            .filter(|r| clean.get(b + r[1].unwrap()) != Some(&'('))
            .map(|r| b + r[0].unwrap())
            .collect();
        let inside = reads.iter().any(|&r| lps.iter().any(|&(lo, hi)| lo < r && r < hi && lo > b));
        if reads.is_empty() || !inside || lps.iter().any(|&(lo, hi)| lo < a && a < hi) {
            continue;
        }
        found.push(Found { a, b, local, value, reads });
    }
    if found.is_empty() {
        return vec![];
    }
    let mut choices: Vec<Vec<&Found>> = vec![];
    if found.len() > 1 {
        choices.push(found.iter().collect());
    }
    for f in &found {
        choices.push(vec![f]);
    }
    let atom = re(&format!(r"(?:{IDENT}|\d+|0[xX][0-9a-fA-F]+)\Z"));
    let decl_full = re(&format!(r"(?:{IDENT}\s+)+\**\s*({IDENT})\s*;\Z"));
    let mut out: Vec<(String, Text)> = vec![];
    for chosen in choices {
        let mut edits: Vec<Edit> = vec![];
        for f in chosen {
            let is_atom = atom.match_at(&f.value, 0).is_some();
            for &r in &f.reads {
                let rep: Text = if is_atom {
                    f.value.clone()
                } else {
                    let mut t = vec!['('];
                    t.extend_from_slice(&f.value);
                    t.push(')');
                    t
                };
                edits.push((r, r + f.local.len(), rep));
            }
            let line = source[..f.a.min(source.len())].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
            let stop = find_text(source, &cs("\n"), f.b);
            let stop_plus = stop.map_or(0, |s| s + 1);
            let tail_end = stop.unwrap_or(source.len());
            let whole = strip(slice(source, line, f.a)).is_empty() && strip(slice(source, f.b, tail_end)).is_empty();
            edits.push(if whole { (line, stop_plus, vec![]) } else { (f.a, f.b, vec![]) });
            for &(d0, d1) in &spans {
                let text = slice(clean, d0, d1);
                if let Some(dm) = decl_full.match_at(text, 0) {
                    if group(text, &dm, 1) == f.local.as_slice() {
                        let line = source[..d0.min(source.len())].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
                        let stop = find_text(source, &cs("\n"), d1).map_or(0, |s| s + 1);
                        edits.push((line, stop, vec![]));
                    }
                }
            }
        }
        let text = edit(source, &edits);
        if text != source && !out.iter().any(|(_, t)| *t == text) {
            out.push((FAMILY.to_string(), text));
        }
        if out.len() >= LIMIT {
            break;
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "hoisted_invariant_inline.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
