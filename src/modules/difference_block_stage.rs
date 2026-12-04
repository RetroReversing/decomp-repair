//! difference_block_stage.py: `(X - K) - Y` (and `X - (Y - K)`) with the first difference held in a block-scoped local.
//! Complete; `None` (`ni`) only where the brace scan hands back (it cannot for a located function).
use super::arm_block_support::{brace_pairs, statements, KEYWORDS};
use super::csource::{rfind_char, sub};
use super::integer_repair_support::{edit, view, View, IDENT, INTEGER, NUMBER};
use super::pattern_repairs::{close, close_paren, finditer, re, slice, slice_from, Edit};
use super::rx;
use super::wave3_m_util::{count_sub, rstrip, strip};
use super::cs;
use crate::pyre::DOTALL;
use crate::scan::py_isspace;

type Text = Vec<char>;

const FAMILY: &str = "difference_block_stage";
const SUBTRAHEND: &str = "subtrahend_block_stage";
const LIMIT: usize = 6;
const LOCAL: &str = "span";

fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// `_blanked(text)`: the inside of every bracket pair blanked.
pub fn blanked(text: &[char]) -> Text {
    let (mut out, mut depth) = (vec![], 0i64);
    for &c in text {
        if c == '(' || c == '[' {
            out.push(if depth == 0 { c } else { ' ' });
            depth += 1;
        } else if c == ')' || c == ']' {
            depth -= 1;
            out.push(if depth == 0 { c } else { ' ' });
        } else {
            out.push(if depth == 0 { c } else { ' ' });
        }
    }
    out
}

fn words(t: &[char]) -> String {
    st(t).split(|c: char| py_isspace(c)).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ")
}

fn operand_type(part: &View, operand: &[char]) -> Option<&'static str> {
    let field = re(&format!(r"M2C_FIELD\((?:.|\n)*,\s*({INTEGER}|M2C_UNK32)\s*\*\s*,\s*[-\w]+\s*\)\Z"));
    let deref = re(&format!(r"\*\s*\(\s*({INTEGER})\s*\*\s*\)"));
    let lead = operand.iter().take_while(|&&c| c == '(' || c == ' ' || c == '\t').count();
    let kind = if let Some(h) = field.match_at(operand, 0) {
        words(&operand[h[2].unwrap()..h[3].unwrap()])
    } else if let Some(h) = deref.match_at(&operand[lead..], 0) {
        words(&operand[lead..][h[2].unwrap()..h[3].unwrap()])
    } else if re(&format!(r"(?:{IDENT})\Z")).match_at(operand, 0).is_some() {
        let pat = re(&format!(r"(?<![\w.>])({INTEGER})\s+{}\s*[;,=)]", st(operand)));
        let region = slice(&part.clean, 0, part.end);
        let found = pat.find_all(region);
        let last = found.last()?;
        words(&region[last[2].unwrap()..last[3].unwrap()])
    } else {
        return None;
    };
    Some(if matches!(kind.as_str(), "u32" | "unsigned int" | "unsigned") { "u32" } else { "s32" })
}

struct Group {
    start: usize,
    end: usize,
    operand: Text,
    sign: Text,
    k: Text,
}

fn group(text: &[char], start: usize) -> Option<Group> {
    let end = close_paren(text, start)?;
    if end <= start + 1 {
        return None;
    }
    let inner = strip(slice(text, start + 1, end - 1));
    let full = rx(&[&cs(&format!(r"(?:(.+?)\s*([-+])\s*({NUMBER}))\Z"))], DOTALL);
    let hit = full.match_at(inner, 0)?;
    let operand = strip(&inner[hit[2].unwrap()..hit[3].unwrap()]).to_vec();
    let mut top = blanked(&operand);
    let operand_re = re(r"[A-Za-z_]\w*\Z|M2C_FIELD\s*\(|\(?\s*\*\s*\(\s*\w+(?:\s+\w+)?\s*\*\s*\)");
    if top.starts_with(&['*']) || top.starts_with(&['(', '*']) || operand_re.match_at(&operand, 0).is_some() {
        top = sub(&re(r"^\(?\s*\*"), &top, &[]);
    }
    let binary = re(r"[-+*/%<>=!&|^?,]|\bsizeof\b");
    let stripped = sub(&re(r"M2C_FIELD\s*\("), &operand, &[]);
    if binary.search(&top, 0).is_some() || re(r"\w\s*\(").search(&stripped, 0).is_some() || operand_re.match_at(&operand, 0).is_none() {
        return None;
    }
    Some(Group {
        start,
        end,
        operand,
        sign: inner[hit[4].unwrap()..hit[5].unwrap()].to_vec(),
        k: inner[hit[6].unwrap()..hit[7].unwrap()].to_vec(),
    })
}

fn is_subtrahend(before: &[char]) -> bool {
    let before = rstrip(before);
    if before.last() != Some(&'-') || before.ends_with(&['-', '-']) {
        return false;
    }
    re(r"(?:[\w\]\)])\s*-\Z").search(before, 0).is_some() && re(r"\breturn\s*-\Z").search(before, 0).is_none()
}

struct Site {
    begin: usize,
    end: usize,
    left: usize,
    right: usize,
    operand: Text,
    sign: Text,
    constant: Text,
    kind: &'static str,
}

fn sorted_pairs(part: &View) -> Option<Vec<(usize, usize)>> {
    let mut pairs = brace_pairs(&part.clean, part.opening as isize, part.end as isize)?.unwrap_or_default();
    pairs.sort();
    Some(pairs)
}

fn sites(part: &View, subtrahend: bool) -> Option<Vec<Site>> {
    let clean = &part.clean;
    let mut found = vec![];
    let mut kws: Vec<&str> = KEYWORDS.iter().copied().filter(|k| *k != "return").collect();
    kws.sort();
    let keyword = re(&format!(r"(?:{})\b", kws.join("|")));
    let label = re(&format!(r"{IDENT}\s*:(?!:)"));
    let follows = re(r"\s*[-+](?![-+=])");
    let tail_ok = re(r"\s*[;)]");
    for (opening, closing) in sorted_pairs(part)? {
        for (begin, end) in statements(clean, opening as isize + 1, closing as isize)? {
            let text = &clean[begin..end];
            if text.last() != Some(&';') || keyword.match_at(text, 0).is_some() {
                continue;
            }
            if label.match_at(text, 0).is_some() {
                continue;
            }
            let ats: Vec<usize> = text.iter().enumerate().filter(|(_, &c)| c == '(').map(|(i, _)| i).collect();
            for at in ats {
                let Some(g) = group(text, at) else { continue };
                if g.end >= text.len() {
                    continue;
                }
                if subtrahend {
                    if !is_subtrahend(&text[..at]) || tail_ok.match_at(&text[g.end..], 0).is_none() {
                        continue;
                    }
                } else if follows.match_at(text, g.end).is_none() {
                    continue;
                }
                if count_sub(text, &clean[begin + g.start..begin + g.end]) != 1 {
                    continue;
                }
                if let Some(kind) = operand_type(part, &g.operand) {
                    found.push(Site { begin, end, left: begin + g.start, right: begin + g.end, operand: g.operand, sign: g.sign, constant: g.k, kind });
                    break;
                }
            }
        }
    }
    Some(found)
}

fn local_name(clean: &[char]) -> String {
    let (mut name, mut number) = (LOCAL.to_string(), 1);
    while re(&format!(r"\b{name}\b")).search(clean, 0).is_some() {
        number += 1;
        name = format!("{LOCAL}{number}");
    }
    name
}

fn fences_before(part: &View, begin: usize) -> Option<Vec<Edit>> {
    let clean = &part.clean;
    let pairs = sorted_pairs(part)?;
    let around = pairs.iter().filter(|&&(o, c)| o < begin && begin < c).map(|&(o, _)| o).max().unwrap_or(part.opening);
    let mut found: Vec<Edit> = vec![];
    let region = slice(clean, around, begin);
    for hit in re(r"\bdo\b(?=\s*\{)").find_all(region) {
        let at = around + hit[0].unwrap();
        let opening = (at..clean.len()).find(|&i| clean[i] == '{')?;
        if !pairs.iter().any(|&(o, _)| o == opening) {
            continue;
        }
        let inside = pairs.iter().filter(|&&(o, c)| o < at && at < c).map(|&(o, _)| o).max().unwrap_or(part.opening);
        let end = close(clean, opening, '{', '}');
        let tail = end.and_then(|e| re(r"\s*while\s*\(\s*0\s*\)\s*;").match_at(slice_from(clean, e), 0));
        let broke = end.map_or(false, |e| re(r"\b(?:break|continue)\b").search(slice(clean, opening, e), 0).is_some());
        let (Some(end), Some(tail)) = (end, tail) else { continue };
        if inside != around || broke {
            continue;
        }
        found.push((at, opening, vec![]));
        found.push((end, end + tail[1].unwrap(), vec![]));
    }
    Some(found)
}

fn staged(source: &[char], local: &str, site: &Site) -> Vec<Edit> {
    let ls = (rfind_char(source, '\n', site.begin) + 1) as usize;
    let seg = slice(source, ls, site.begin);
    let indent = st(&seg[..seg.iter().take_while(|&&c| c == ' ' || c == '\t').count()]);
    let body = format!("{}{}{}", st(slice(source, site.begin, site.left)), local, st(slice(source, site.right, site.end)));
    vec![(
        site.begin,
        site.end,
        cs(&format!("{{\n{indent}    {} {local} = {} {} {};\n{indent}    {body}\n{indent}}}", site.kind, st(&site.operand), st(&site.sign), st(&site.constant))),
    )]
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let local = local_name(&part.clean);
    let mut children: Vec<(String, Text)> = vec![];
    for (family, subtrahend) in [(FAMILY, false), (SUBTRAHEND, true)] {
        let found = sites(&part, subtrahend)?;
        if found.is_empty() {
            continue;
        }
        let mut choices: Vec<Vec<&Site>> = vec![found.iter().collect()];
        if found.len() > 1 {
            choices.extend(found.iter().map(|s| vec![s]));
        }
        let mut made: Vec<(String, Text)> = choices
            .iter()
            .map(|c| (family.to_string(), edit(source, &c.iter().flat_map(|s| staged(source, &local, s)).collect::<Vec<_>>())))
            .collect();
        if subtrahend {
            for site in &found {
                let opened = fences_before(&part, site.begin)?;
                if !opened.is_empty() {
                    let mut edits = staged(source, &local, site);
                    edits.extend(opened);
                    made.insert(1.min(made.len()), (family.to_string(), edit(source, &edits)));
                }
            }
        }
        made.truncate(LIMIT);
        children.extend(made);
    }
    Some(children)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let _ = (finditer as fn(&crate::pyre::Regex, &[char], usize, usize) -> Vec<Vec<Option<usize>>>, SUBTRAHEND);
    match name {
        "difference_block_stage.variants" => {
            let r = variants(&text(a[0]), &text(a[1]))?;
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        "difference_block_stage._blanked" => Some(s(&blanked(&text(a[0])))),
        "difference_block_stage._is_subtrahend" => Some(b(is_subtrahend(&text(a[0])))),
        _ => None,
    }
}
