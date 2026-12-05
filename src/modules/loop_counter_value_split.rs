//! loop_counter_value_split.py: a loop counter that the code after the loop reuses for an unrelated value gets its own
//! local, and that value's statements are weighted (`do{}while(0)`). Complete; the statement splitter is the pure
//! Python loop (the typed kernel gives the same answers).
use super::allocation_weight_combination::sink_edits;
use super::cs;
use super::integer_repair_support::{edit, view, IDENT, INTEGER};
use super::pattern_repairs::{close, close_paren, finditer, lstrip, re, slice, Edit};
use super::wave3_m_util::{find_ch, strip};

type Text = Vec<char>;

const FAMILY: &str = "loop_counter_value_split";
const DEPTH: usize = 2;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// `_python_statements` (+ the leading-space trim of `_statements`).
fn statements(clean: &[char], start: usize, end: usize) -> Vec<(usize, usize)> {
    let (mut out, mut at, mut depth, mut i) = (vec![], start, 0i64, start);
    let after_re = re(r"\s*(?:else\b|while\b)");
    while i < end {
        let c = clean[i];
        if c == '(' || c == '{' || c == '[' {
            depth += 1;
        } else if c == ')' || c == '}' || c == ']' {
            depth -= 1;
            if depth == 0 && c == '}' && after_re.match_at(slice(clean, i + 1, end), 0).is_none() {
                out.push((at, i + 1));
                at = i + 1;
            }
        } else if c == ';' && depth == 0 {
            out.push((at, i + 1));
            at = i + 1;
        }
        i += 1;
    }
    out.into_iter().map(|(s, e)| (s + (clean[s..e].len() - lstrip(&clean[s..e]).len()), e)).collect()
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if re(r"\b(?:asm|__asm__|volatile|goto)\b").search(part.body(), 0).is_some() {
        return vec![];
    }
    let clean = &part.clean;
    let mut found: Vec<Text> = vec![];
    let region = slice(clean, part.opening, part.end);
    let for_re = re(&format!(r"\bfor\s*\(\s*({IDENT})\s*=\s*0\s*;"));
    let brace_re = re(r"\s*\{");
    let decl_re = re(&format!(r"\b({INTEGER})\s+({IDENT}(?:\s*,\s*{IDENT})*)\s*;"));
    let stmt_start = re(r"(?:if|for|while|do|switch)\b|\{");
    for lp in for_re.find_all(region) {
        let variable = region[lp[2].unwrap()..lp[3].unwrap()].to_vec();
        let header = part.opening + lp[0].unwrap();
        let Some(opening) = find_ch(clean, '(', header, clean.len()) else { continue };
        let stop = close_paren(clean, opening).filter(|s| *s != 0);
        let brace = stop.and_then(|s| brace_re.match_at(slice(clean, s, part.end), 0));
        let (Some(stop), Some(brace)) = (stop, brace) else { continue };
        let body_end = close(clean, stop + brace[1].unwrap() - 1, '{', '}').filter(|b| *b != 0);
        // `_declaration(part, variable)`
        let mut decl = None;
        for hit in decl_re.find_all(region) {
            let names = &region[hit[4].unwrap()..hit[5].unwrap()];
            let mut ok = false;
            for n in names.split(|c| *c == ',') {
                if strip(n) == variable.as_slice() {
                    ok = true;
                }
            }
            if ok {
                decl = Some((part.opening + hit[0].unwrap(), part.opening + hit[1].unwrap(), region[hit[2].unwrap()..hit[3].unwrap()].to_vec()));
                break;
            }
        }
        let split = format!("{}_loop", st(&variable));
        let split_chars = cs(&split);
        let split_in_clean = clean.windows(split_chars.len()).any(|w| w == split_chars.as_slice());
        let (Some(body_end), Some(decl)) = (body_end, decl) else { continue };
        if split_in_clean {
            continue;
        }
        let v = st(&variable);
        let after = statements(clean, body_end, part.end - 1);
        let assign = re(&format!(r"{v}\s*=(?!=)[^;]*;\Z"));
        let word = re(&format!(r"\b{v}\b"));
        let mut fresh = None;
        for (k, (s, e)) in after.iter().enumerate() {
            let text = slice(clean, *s, *e);
            if assign.match_at(text, 0).is_some() {
                let eq = text.iter().position(|c| *c == '=').unwrap();
                if word.search(&text[eq + 1..], 0).is_none() {
                    fresh = Some(k);
                    break;
                }
            }
        }
        let Some(fresh) = fresh else { continue };
        if after[..fresh].iter().any(|(s, e)| {
            let t = slice(clean, *s, *e);
            word.search(t, 0).is_some() && !t.starts_with(&['{'])
        }) {
            continue;
        }
        let mut run: Vec<(usize, usize)> = vec![];
        for (s, e) in &after[fresh..] {
            if stmt_start.match_at(slice(clean, *s, *e), 0).is_some() {
                break;
            }
            run.push((*s, *e));
        }
        let Some(last) = run.iter().rposition(|(s, e)| word.search(slice(clean, *s, *e), 0).is_some()) else { continue };
        run.truncate(last + 1);
        let loop_text = slice(clean, header, body_end);
        let rename_re = re(&format!(r"(?<![\w.>]){v}\b"));
        let rename: Vec<Edit> =
            rename_re.find_all(loop_text).iter().map(|m| (header + m[0].unwrap(), header + m[1].unwrap(), split_chars.clone())).collect();
        let (d_start, d_end, kind) = decl;
        let line_start = source[..d_start].iter().rposition(|c| *c == '\n').map_or(0, |p| p + 1);
        let indent: Text = source[line_start..].iter().take_while(|c| **c == ' ' || **c == '\t').copied().collect();
        let mut add = cs("\n");
        add.extend(&indent);
        add.extend(&kind);
        add.push(' ');
        add.extend(&split_chars);
        add.push(';');
        let mut split_edits = rename;
        split_edits.push((d_end, d_end, add));
        let wrap: Vec<Edit> = vec![
            (run[0].0, run[0].0, cs(&"do{".repeat(DEPTH))),
            (run[run.len() - 1].1, run[run.len() - 1].1, cs(&"}while(0);".repeat(DEPTH))),
        ];
        let sink = sink_edits(&part);
        let mut with_wrap = split_edits.clone();
        with_wrap.extend(wrap.clone());
        found.push(edit(source, &split_edits));
        found.push(edit(source, &with_wrap));
        if let Some(first) = sink.first() {
            let mut chain = with_wrap.clone();
            chain.extend(first.clone());
            found.push(edit(source, &chain));
        }
    }
    let mut out: Vec<(String, Text)> = vec![];
    for text in found {
        if text != source && !out.iter().any(|(_, t)| *t == text) {
            out.push((FAMILY.to_string(), text));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "loop_counter_value_split.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
