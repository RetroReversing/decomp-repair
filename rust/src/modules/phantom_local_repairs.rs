//! phantom_local_repairs.py: an unused 64-bit local at the start of a block (GCC 2.7.2 register-swap near misses).
//! `variants(source, name, near, limit)`; `near` is `None` or a 1-based line, `limit` defaults to 48.
use super::csource::{blank, find, strip};
use super::pattern_repairs::{close, rstrip};
use super::wave3_m_util::{finditer, fullmatch, grp, span};
use super::{cs, rx};
use crate::pyre::Regex;

type Text = Vec<char>;
const FAMILY: &str = "phantom_wide_local";
const NAME: &str = "phantom_wide";
const LIMIT: isize = 48;
const INTEGER: &str = r"(?:(?:unsigned|signed|const|volatile|register)\s+)*(?:u8|s8|u16|s16|u32|s32|int|short|char|long|unsigned|signed)\b";
const LEADING: &str = r"[ \t]*(?!(?:return|goto|break|continue|else|case|default|sizeof|do|if|for|while|switch)\b)(?:(?:unsigned|signed|const|volatile|register|static|struct|union|enum)\s+)*[A-Za-z_]\w*[ \t]+\**[ \t]*[A-Za-z_]\w*(?:\[[^\]\n]*\])*[ \t]*(?:[=,][^;\n]*)?;[ \t]*";

fn re(p: &str, flags: u32) -> Regex {
    rx(&[&cs(p)], flags)
}
fn sl(t: &[char], a: usize, b: usize) -> &[char] {
    let (a, b) = (a.min(t.len()), b.min(t.len()));
    if a >= b { &t[0..0] } else { &t[a..b] }
}
fn find_nl(t: &[char], from: usize) -> Option<usize> {
    (from..t.len()).find(|&i| t[i] == '\n')
}

/// `_after_declarations(clean, pos, end)`.
fn after_declarations(clean: &[char], pos: usize, end: usize) -> usize {
    let first = find_nl(clean, pos).unwrap_or(end);
    if !strip(sl(clean, pos, first)).is_empty() {
        return pos;
    }
    let leading = cs(LEADING);
    let mut at = pos;
    while at < end {
        let line_end = match find_nl(clean, at + 1) { Some(e) if e <= end => e, _ => end };
        let line = sl(clean, at, line_end);
        let k = line.iter().take_while(|&&c| c == '\n').count();
        let line = &line[k..];
        if strip(line).is_empty() || fullmatch(&[&leading], 0, line).is_some() {
            at = line_end;
        } else {
            break;
        }
        if at >= end {
            break;
        }
    }
    at
}

/// `_integer_names`.
fn integer_names(clean: &[char], opening: usize, name_start: usize) -> Vec<Text> {
    let head = sl(clean, name_start, opening);
    let mut names: Vec<Text> = vec![];
    let open = head.iter().position(|&c| c == '(');
    let shut = head.iter().rposition(|&c| c == ')');
    let params: &[char] = match (open, shut) {
        (Some(o), Some(s)) => sl(head, o + 1, s),
        _ => &[],
    };
    let m_re = re(&format!(r"\s*({INTEGER})\s+([A-Za-z_]\w*)\s*$"), 0);
    for part in params.split(|&c| c == ',') {
        if let Some(m) = m_re.match_at(part, 0) {
            names.push(grp(part, &m, 2).unwrap().to_vec());
        }
    }
    let end = close(clean, opening, '{', '}').unwrap_or(clean.len());
    let decl = re(r"(?m)^[ \t]*((?:(?:unsigned|signed|const|volatile|register)\s+)*[A-Za-z_]\w*)[ \t]+([A-Za-z_]\w*)[ \t]*(?:=[^;\n]*)?;[ \t]*$", 0);
    let integer = cs(INTEGER);
    for m in finditer(&decl, clean, opening + 1, end) {
        let ty = strip(grp(clean, &m, 1).unwrap());
        let nm = grp(clean, &m, 2).unwrap();
        if fullmatch(&[&integer], 0, ty).is_some() && !names.iter().any(|n| n == nm) {
            names.push(nm.to_vec());
        }
    }
    names
}

/// `_sites`: `(insert position, indent)` in source order.
fn sites(clean: &[char], opening: usize, end: usize) -> Vec<(usize, Text)> {
    let mut out: Vec<(usize, Text)> = vec![(after_declarations(clean, opening + 1, end), cs("    "))];
    let label = re(r"(?m)^[ \t]*(?:case\b[^:;{}\n]*|default)[ \t]*:(?!:)", 0);
    let stacked = re(r"\s*(?:case\b|default\b)", 0);
    for m in finditer(&label, clean, opening + 1, end) {
        let (a, b) = span(&m, 0);
        if stacked.match_at(sl(clean, b, end), 0).is_some() {
            continue;
        }
        let ind = clean[a..b].iter().take_while(|&&c| c == ' ' || c == '\t').count();
        let mut indent: Text = clean[a..a + ind].to_vec();
        indent.extend(cs("    "));
        out.push((b, indent));
    }
    let else_do = re(r"\b(?:else|do)$", 0);
    let switch = re(r"\bswitch\s*$", 0);
    let region = sl(clean, opening + 1, end);
    for (i, &c) in region.iter().enumerate() {
        if c != '{' {
            continue;
        }
        let at = opening + 1 + i;
        let before = rstrip(&clean[..at]);
        let ends_paren = before.last() == Some(&')');
        if !(ends_paren || else_do.search(before, 0).is_some()) {
            continue;
        }
        if ends_paren {
            let (mut depth, mut k) = (0i32, before.len() as isize - 1);
            while k >= 0 {
                if before[k as usize] == ')' { depth += 1; }
                if before[k as usize] == '(' { depth -= 1; }
                if depth == 0 { break; }
                k -= 1;
            }
            // `before[:k]`: a loop that ran out leaves k == -1, which Python reads as "all but the last"
            let upto = if k < 0 { before.len() - 1 } else { k as usize };
            if switch.search(&before[..upto], 0).is_some() {
                continue;
            }
        }
        let line_start = clean[..at].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
        let ind = clean[line_start..at].iter().take_while(|&&c| c == ' ' || c == '\t').count();
        let mut indent: Text = clean[line_start..line_start + ind].to_vec();
        indent.extend(cs("    "));
        out.push((after_declarations(clean, at + 1, end), indent));
    }
    out.sort();
    out.dedup();
    out
}

/// `variants(source, name, near=None, limit=LIMIT)`.
pub fn variants(source: &[char], name: &[char], near: Option<isize>, limit: isize) -> Vec<(String, Text)> {
    let Some(sp) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(rel) = (sp.0..sp.1.min(clean.len())).find(|&i| clean[i] == '{') else { return vec![] };
    let opening = rel;
    let Some(end) = close(&clean, opening, '{', '}') else { return vec![] };
    if end == 0 {
        return vec![];
    }
    let used = re(&format!(r"\b{NAME}\d*\b"), 0).find_all(sl(&clean, opening, end)).len();
    if used >= 2 {
        return vec![];
    }
    let local = if used > 0 { format!("{NAME}{}", used + 1) } else { NAME.to_string() };
    let names = integer_names(&clean, opening, sp.0);
    let start: Text = names.first().cloned().unwrap_or_else(|| cs("0"));
    let mut sites = sites(&clean, opening, end);
    if let Some(n) = near {
        let line = |pos: usize| source[..pos.min(source.len())].iter().filter(|&&c| c == '\n').count() as isize + 1;
        sites.sort_by_key(|s| ((line(s.0) - n).abs(), s.0));
    }
    let mut result = vec![];
    for (pos, indent) in sites {
        for kind in ["long long", "unsigned long long"] {
            if result.len() as isize >= limit {
                return result;
            }
            let mut block = cs(&format!("{{ {kind} {local} = "));
            block.extend(&start);
            block.extend(cs("; }"));
            let line_end = find_nl(source, pos).unwrap_or(source.len());
            let mut text: Text = source[..pos].to_vec();
            if !strip(sl(source, pos, line_end)).is_empty() {
                text.push(' ');
                text.extend(&block);
            } else {
                text.push('\n');
                text.extend(&indent);
                text.extend(&block);
            }
            text.extend(&source[pos..]);
            if text != source {
                result.push((FAMILY.to_string(), text));
            }
        }
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "phantom_local_repairs.variants" => {
            let near = if a.len() > 2 && a[2] != "none" { Some(int(a[2])) } else { None };
            let limit = if a.len() > 3 { int(a[3]) } else { LIMIT };
            let v = variants(&text(a[0]), &text(a[1]), near, limit);
            Some(list(&v, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])))
        }
        _ => None,
    }
}
