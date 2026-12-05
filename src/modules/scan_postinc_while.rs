//! scan_postinc_while.py: rewrite sentinel scans stepped in the body into `while (*p++ != 0)`.
//! Texts are `&[char]` (Python code points), every index a code-point offset.
//! Returns `None` (`"ni"`) when wire args are missing/null (`source` or `name` is `None`).
use super::csource::{rfind_char, rfind_str, strip, sub};
use super::integer_repair_support::{address_taken, edit, view, View, IDENT};
use super::pattern_repairs::{close, finditer, group, re, rstrip, slice, Edit};
use super::wave10_p_util::{gn, gno, gspan};
use super::{cs, escape};
use crate::pyre::Regex;
use crate::scan::py_isspace;
use std::sync::OnceLock;

type Text = Vec<char>;
const FAMILY: &str = "scan_postinc_while";
const LIMIT: usize = 4;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

const TEST_PAT: &str = r"(?:\*\s*(?P<cast>\(\s*(?:unsigned\s+char|signed\s+char|char|u8|s8|u16|s16)\s*\*\s*\)\s*)?(?P<star>[A-Za-z_]\w*)|(?P<index>[A-Za-z_]\w*)\s*\[\s*0\s*\])(?:\s*!=\s*0)?";

fn guard_rx() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| {
        re(&format!(
            r"\bif\s*\(\s*(?P<test>{TEST_PAT})\s*\)\s*\{{\s*do\s*\{{"
        ))
    })
}

fn while_rx() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(&format!(r"\bwhile\s*\(\s*(?P<test>{TEST_PAT})\s*\)\s*\{{")))
}

fn rstrip_st(t: &[char]) -> &[char] {
    let mut b = t.len();
    while b > 0 && (t[b - 1] == ' ' || t[b - 1] == '\t') {
        b -= 1;
    }
    &t[..b]
}

fn lstrip_st(t: &[char]) -> &[char] {
    let mut a = 0;
    while a < t.len() && (t[a] == ' ' || t[a] == '\t') {
        a += 1;
    }
    &t[a..]
}

fn inside_loop(clean: &[char], opening: usize, at: usize) -> bool {
    let before = rstrip(slice(clean, opening + 1, at));
    if !before.is_empty() && !matches!(before.last(), Some(';' | '{' | '}')) {
        return true;
    }
    let mut braces: Vec<usize> = vec![];
    for (idx, &ch) in before.iter().enumerate() {
        if ch == '{' {
            braces.push(idx);
        } else if ch == '}' {
            braces.pop();
        }
    }
    let loop_tail = re(r"(?:\bdo|\b(?:for|while)\s*\([^{}]*\))$");
    braces
        .into_iter()
        .any(|b| loop_tail.search(rstrip(&before[..b]), 0).is_some())
}

fn squeeze(text: &[char]) -> Text {
    text.iter().copied().filter(|&c| !py_isspace(c)).collect()
}

fn sites(part: &View, name: &[char]) -> Vec<Edit> {
    let clean = &part.clean;
    let sig_start = rfind_str(&clean[..part.opening], name, part.opening).max(0) as usize;
    let signature = &clean[sig_start..part.opening];
    let body = &clean[part.opening..part.end];
    let bottom_re = re(r"\s*while\s*\(\s*([^;{}]+?)\s*\)\s*;\s*\}");
    let else_re = re(r"\s*else\b");
    let continue_re = re(r"\bcontinue\b");
    let blank_line_re = re(r"\n[ \t]*\n");
    let indent4_re = re(r"\n    ");
    let mut out = vec![];

    for (is_guard, pattern) in [(true, guard_rx()), (false, while_rx())] {
        for hit in finditer(pattern, clean, part.opening + 1, part.end) {
            let pointer = gno(clean, &hit, pattern, "star")
                .or_else(|| gno(clean, &hit, pattern, "index"))
                .unwrap();
            let inner = hit[1].unwrap() - 1;
            let Some(after_inner) = close(clean, inner, '{', '}') else {
                continue;
            };
            let inner_end = after_inner - 1;
            let end = if is_guard {
                let Some(bottom) = (if after_inner <= clean.len() {
                    bottom_re.match_at(clean, after_inner)
                } else {
                    None
                }) else {
                    continue;
                };
                if squeeze(group(clean, &bottom, 1)) != squeeze(&gn(clean, &hit, pattern, "test")) {
                    continue;
                }
                bottom[1].unwrap()
            } else {
                after_inner
            };
            if end <= clean.len() && else_re.match_at(clean, end).is_some() {
                continue;
            }
            let esc_p = st(&escape(&pointer));
            let statements = &clean[inner + 1..inner_end];
            let step_re = re(&format!(
                r"(?<![\w.>]){esc_p}\s*(?:\+=\s*1|\+\+|=\s*{esc_p}\s*\+\s*1)\s*;|\+\+\s*{esc_p}\s*;"
            ));
            let steps = step_re.find_all(statements);
            if steps.len() != 1 || continue_re.search(statements, 0).is_some() {
                continue;
            }
            let first = &steps[0];
            let first_s = first[0].unwrap();
            let first_e = first[1].unwrap();
            let ahead = rstrip(&statements[..first_s]);
            if (!ahead.is_empty() && !matches!(ahead.last(), Some(';' | '{' | '}')))
                || ahead.iter().filter(|&&c| c == '{').count()
                    != ahead.iter().filter(|&&c| c == '}').count()
            {
                continue;
            }
            let mut rest = statements[..first_s].to_vec();
            rest.extend_from_slice(&statements[first_e..]);
            let word_p = re(&format!(r"(?<![\w.>]){esc_p}\b"));
            if word_p.search(&rest, 0).is_some()
                || word_p.search(slice(clean, end, part.end), 0).is_some()
            {
                continue;
            }
            let declared = re(&format!(
                r"(?:^|[;{{}}(,])\s*(?!return\b)(?:(?:struct|union|const|unsigned|signed)\s+)*{IDENT}\s*\*+\s*{esc_p}\s*[;,=)]"
            ));
            if (declared.search(signature, 0).is_none() && declared.search(body, 0).is_none())
                || address_taken(body, &pointer)
            {
                continue;
            }
            if inside_loop(clean, part.opening, hit[0].unwrap()) {
                continue;
            }
            let cast = gspan(&hit, pattern, "cast").map_or(&[][..], |(a, b)| &part.source[a..b]);
            let source_body = &part.source[inner + 1..inner_end];
            let mut kept = rstrip_st(&source_body[..first_s]).to_vec();
            kept.extend_from_slice(lstrip_st(&source_body[first_e..]));
            kept = sub(&blank_line_re, &kept, &cs("\n"));
            if is_guard {
                kept = sub(&indent4_re, &kept, &cs("\n"));
            }
            if strip(&kept).is_empty() {
                let line = (rfind_char(&part.source, '\n', hit[0].unwrap()) + 1) as usize;
                let mut k = vec!['\n'];
                k.extend(
                    part.source[line..]
                        .iter()
                        .take_while(|&&c| c == ' ' || c == '\t')
                        .copied(),
                );
                kept = k;
            }
            out.push((
                hit[0].unwrap(),
                end,
                cs(&format!(
                    "while (*{}{}++ != 0) {{{}}}",
                    st(cast),
                    st(&pointer),
                    st(&kept)
                )),
            ));
        }
    }
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    if re(r"\b(?:goto|volatile|asm|__asm__)\b")
        .search(part.body(), 0)
        .is_some()
    {
        return vec![];
    }
    let mut found = sites(&part, name);
    found.sort();
    found.truncate(LIMIT);
    let mut out: Vec<(Text, Text)> = found
        .iter()
        .map(|site| (cs(FAMILY), edit(source, std::slice::from_ref(site))))
        .collect();
    if found.len() > 1 && found.windows(2).all(|w| w[0].1 <= w[1].0) {
        out.push((cs(FAMILY), edit(source, &found)));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "scan_postinc_while.variants" => {
            if a.len() < 2 || a[0] == "none" || a[1] == "none" {
                return Some("ni".into());
            }
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
