//! constant_flag_hoist.py: a constant flag set by a redundant if/else chain, moved to the top of its block.
use super::integer_repair_support::{edit, view, IDENT, NUMBER};
use super::wave3_m_util::{finditer, grp, rfind_ch, rstrip, strip};
use super::{cs, escape, rx};

const FAMILY: &str = "constant_flag_hoist";
type Text = Vec<char>;

/// `_block_start(clean, at, opening)`: the index just after the `{` of the block that holds `at` directly, or `None`.
pub fn block_start(clean: &[char], at: usize, opening: usize) -> Option<usize> {
    let mut depth = 0;
    let mut i = at;
    while i > opening + 1 {
        i -= 1;
        match clean[i] {
            '}' => depth += 1,
            '{' => { if depth == 0 { return Some(i + 1); } depth -= 1; }
            _ => {}
        }
    }
    None
}

/// `_first_statement_with_if(clean, start, stop)`.
pub fn first_statement_with_if(clean: &[char], start: usize, stop: usize) -> Option<usize> {
    let if_re = rx(&[&cs(r"if\s*\(")], 0);
    let mut depth = 0i64;
    for i in start..stop.min(clean.len()) {
        let c = clean[i];
        if c == '{' { depth += 1; } else if c == '}' { depth -= 1; } else if depth == 0 {
            let window = &clean[i..(i + 8).min(clean.len())];
            let prev = if i >= 1 { clean[i - 1] } else { ' ' };
            let word = prev.is_alphanumeric() || prev == '_' || prev == '.' || prev == '>';
            if if_re.match_at(window, 0).is_some() && !word && !is_word_char(prev) { return Some(i); }
        }
    }
    None
}

fn is_word_char(c: char) -> bool { crate::scan::py_isalnum(c) || c == '_' }

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if rx(&[&cs(r"\b(?:asm|__asm__|setjmp|longjmp)\b|^\s*#")], crate::pyre::MULTILINE).search(part.body(), 0).is_some() { return vec![]; }
    let clean = &part.clean;
    let chain = rx(&[&cs(&format!(
        r"if\s*\(\s*(?P<c>{IDENT})\s*\)\s*{{?\s*(?P<v>{IDENT})\s*=\s*(?P<k>{NUMBER})\s*;\s*}}?\s*else\s+if\s*\(\s*!\s*(?P=c)\s*\)\s*{{?\s*(?P=v)\s*=\s*(?P=k)\s*;\s*}}?\s*else\s*{{?\s*(?P=v)\s*=\s*{NUMBER}\s*;\s*}}?"))], 0);
    let mut out = vec![];
    for found in finditer(&chain, clean, part.opening, part.end) {
        let (fs, fe) = (found[0].unwrap(), found[1].unwrap());
        let flag = grp(clean, &found, 2).unwrap();
        let Some(start) = block_start(clean, fs, part.opening) else { continue };
        let Some(target) = first_statement_with_if(clean, start, fs) else { continue };
        if target >= fs { continue; }
        let between = &clean[target..fs];
        if rx(&[&cs(r"(?<![\w.>])"), &escape(flag), &cs(r"\b")], 0).search(between, 0).is_some() { continue; }
        let line = rfind_ch(source, '\n', 0, target).map_or(0, |x| x + 1);
        let indent_len = source[line..].iter().take_while(|&&c| c == ' ' || c == '\t').count();
        let indent = &source[line..line + indent_len];
        let chain_text = strip(&source[fs..fe]);
        let stop = fs + rstrip(&source[fs..fe]).len();
        let first = rfind_ch(source, '\n', 0, fs).map_or(0, |x| x + 1);
        let begin = if strip(&source[first..fs]).is_empty() { first } else { fs };
        let rest = &source[stop.min(source.len())..];
        let n = rest.iter().take_while(|&&c| c == ' ' || c == '\t').count();
        let tail = if rest.get(n) == Some(&'\n') { Some(n + 1) } else { None };
        let extra = match tail { Some(t) if begin == first => t, _ => 0 };
        let mut ins: Text = indent.to_vec();
        ins.extend_from_slice(chain_text);
        ins.push('\n');
        let text = edit(source, &[(begin, stop + extra, vec![]), (line, line, ins)]);
        if text != source { out.push((cs(FAMILY), text)); }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "constant_flag_hoist.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
