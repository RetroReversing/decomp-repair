//! goto_tail_early_exit.py: a guarded block whose first tests jump to the code after it, written as the early exit those
//! tests were. Complete for every argument.
use super::csource::{blank, find, strip};
use super::pattern_repairs::{close, close_paren, finditer, negate, re, re_m, slice, slice_from};
use super::wave3_m_util::{grp, lstrip, rstrip, sub};
use super::{cs, escape};
use crate::scan::py_isspace;

type Text = Vec<char>;

const FAMILY: &str = "goto_tail_early_exit";
pub const DECLARES: &str = r"^\s*(?:(?:const|volatile|static|register|unsigned|signed|struct|union|enum)\s+)*(?!return\b|goto\b|else\b)[A-Za-z_]\w*(?:\s+|\s*\*+\s*)[A-Za-z_]\w*\s*(?:\[[^\]]*\]\s*)?[=;]";
pub const LAST_RETURN: &str = r"(?:^|[;{}])\s*(return\b([^;{}]*);)\s*\Z";

fn st(x: &[char]) -> String {
    x.iter().collect()
}
fn t(s: &str) -> Text {
    cs(s)
}
fn cat(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}
fn count(x: &[char], c: char) -> usize {
    x.iter().filter(|&&d| d == c).count()
}

/// `_exit_text(text)`.
fn exit_text(x: &[char]) -> Text {
    let a = sub(&re(r"\s+"), &[], x, 0);
    sub(&re(r"return;\Z"), &[], &a, 0)
}

/// `pattern.match(clean, pos, endpos)`.
fn match_to(p: &crate::pyre::Regex, clean: &[char], pos: usize, end: usize) -> Option<Vec<Option<usize>>> {
    if pos > end {
        return None;
    }
    p.match_at(&clean[..end.min(clean.len())], pos)
}

/// `_guards(source, clean, start, end, label, tail)`.
fn guards(source: &[char], clean: &[char], start: usize, end: usize, label: &[char], tail: &[char]) -> (Vec<Text>, usize, usize) {
    let (mut tests, mut jumps, mut at) = (vec![], 0usize, start);
    let guard = re(r"\s*if\s*\(");
    let jump_p = re(r"\s*(?:\{\s*goto\s+(\w+)\s*;\s*\}|goto\s+(\w+)\s*;)");
    let brace_p = re(r"\s*\{");
    let else_p = re(r"\s*else\b");
    while let Some(m) = match_to(&guard, clean, at, end) {
        let opening = m[1].unwrap() - 1;
        let Some(closing) = close_paren(clean, opening) else { break };
        let stop;
        if let Some(j) = match_to(&jump_p, clean, closing, end) {
            let name = grp(clean, &j, 1).filter(|x| !x.is_empty()).or_else(|| grp(clean, &j, 2)).unwrap();
            if name != label {
                break;
            }
            stop = j[1].unwrap();
            jumps += 1;
        } else {
            let Some(b) = match_to(&brace_p, clean, closing, end) else { break };
            let Some(s) = close(clean, b[1].unwrap() - 1, '{', '}') else { break };
            stop = s;
            let body = slice(clean, b[1].unwrap(), stop - 1);
            if !rstrip(body).ends_with(&t("return;")) || exit_text(slice(source, b[1].unwrap(), stop - 1)) != exit_text(tail) {
                break;
            }
        }
        if else_p.match_at(clean, stop).is_some() {
            break;
        }
        tests.push(strip(slice(source, opening + 1, closing - 1)).to_vec());
        at = stop;
    }
    (tests, jumps, at)
}

/// `_loose(condition)`.
pub fn loose(condition: &[char]) -> bool {
    let mut flat = condition.to_vec();
    let p = re(r"\([^()]*\)|\[[^\[\]]*\]");
    loop {
        let shorter = sub(&p, &[' '], &flat, 0);
        if shorter == flat {
            break;
        }
        flat = shorter;
    }
    re(r"[?,]|(?<![=!<>])=(?!=)|(?:<<|>>)=").search(&flat, 0).is_some()
}

/// `_lines(text, indent)`.
pub fn lines(text: &[char], indent: &[char]) -> Text {
    let trimmed: &[char] = {
        let a = text.iter().position(|&c| c != '\n').unwrap_or(text.len());
        let b = text.iter().rposition(|&c| c != '\n').map_or(a, |p| p + 1);
        &text[a..b.max(a)]
    };
    let mut rows: Vec<Text> = trimmed.split(|&c| c == '\n').map(|r| rstrip(r).to_vec()).collect();
    while rows.last().map_or(false, |r| strip(r).is_empty()) {
        rows.pop();
    }
    let margin = rows.iter().filter(|r| !strip(r).is_empty()).map(|r| r.len() - lstrip(r).len()).min().unwrap_or(0);
    let mut out = vec![];
    for row in &rows {
        if !strip(row).is_empty() {
            out.extend_from_slice(indent);
            out.extend_from_slice(slice_from(row, margin));
        }
        out.push('\n');
    }
    out
}

fn exit_block(condition: &[char], tail: &[char], indent: &[char]) -> Text {
    let mut inner = indent.to_vec();
    inner.extend(t("    "));
    cat(&[indent, &t("if ("), condition, &t(") {\n"), &lines(tail, &inner), indent, &t("}\n")])
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(span) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let opening = slice(&clean, span.0, span.1).iter().position(|&c| c == '{').map(|p| p + span.0);
    let Some(opening) = opening else { return vec![] };
    let Some(end) = close(&clean, opening, '{', '}') else { return vec![] };
    let body_end = end - 1;
    let void = re(&format!(r"\bvoid\s+{}\s*\(", st(&escape(name)))).search(slice(&clean, 0, opening), 0).is_some();
    let label_p = re(r"\s*([A-Za-z_]\w*)\s*:(?!:)");
    let last_p = re(LAST_RETURN);
    let mut result = vec![];
    for statement in finditer(&re(r"(?<![\w.>])if\s*\("), &clean, opening + 1, body_end) {
        let before = slice(&clean, opening + 1, statement[0].unwrap());
        if count(before, '{') != count(before, '}') || re(r"(?:\A|[;{}:])\s*\Z").search(before, 0).is_none() {
            continue;
        }
        let cond_open = statement[1].unwrap() - 1;
        let Some(cond_close) = close_paren(&clean, cond_open) else { continue };
        let Some(brace) = re(r"\s*\{").match_at(&clean, cond_close) else { continue };
        let Some(block_end) = close(&clean, brace[1].unwrap() - 1, '{', '}') else { continue };
        let Some(labelled) = match_to(&label_p, &clean, block_end, body_end) else { continue };
        let label = grp(&clean, &labelled, 1).unwrap().to_vec();
        let lend = labelled[1].unwrap();
        let (tests, jumps, rest_start) = guards(source, &clean, brace[1].unwrap(), block_end - 1, &label, slice(source, lend, body_end));
        if jumps == 0 || re(&format!(r"\bgoto\s+{}\b", st(&label))).find_all(slice(&clean, opening, end)).len() != jumps {
            continue;
        }
        let (mut rest, rest_clean) = (slice(source, rest_start, block_end - 1).to_vec(), slice(&clean, rest_start, block_end - 1).to_vec());
        let Some(last) = last_p.search(&rest_clean, 0) else { continue };
        let ret_at = last[2].unwrap();
        let head = slice(&rest_clean, 0, ret_at);
        if count(head, '{') != count(head, '}') {
            continue;
        }
        let mut tail = slice(source, lend, body_end).to_vec();
        let tail_clean = slice(&clean, lend, body_end);
        let stripped_empty = tail_clean.iter().all(|c| " \t\n;".contains(*c));
        if stripped_empty || re(r"\b(?:case|default|goto)\b").search(tail_clean, 0).is_some() || re_m(r"^\s*[A-Za-z_]\w*\s*:").search(tail_clean, 0).is_some() {
            continue;
        }
        let ends = last_p.search(tail_clean, 0);
        let balanced = ends.as_ref().map_or(false, |e| {
            let h = slice(tail_clean, 0, e[2].unwrap());
            count(h, '{') == count(h, '}')
        });
        if !balanced {
            if !void {
                continue;
            }
            let mut tl = rstrip(&tail).to_vec();
            tl.extend(t("\nreturn;"));
            let margin = re_m(r"^([ \t]*)\S").search(slice(source, lend, body_end), 0);
            let m = match &margin {
                Some(m) => grp(slice(source, lend, body_end), m, 1).unwrap().to_vec(),
                None => t("    "),
            };
            tl.truncate(tl.len() - 7);
            tl.extend(m);
            tl.extend(t("return;"));
            tail = tl;
        }
        if void && strip(grp(&rest_clean, &last, 2).unwrap()).is_empty() {
            rest = rest[..ret_at.min(rest.len())].to_vec();
        }
        let line = source[..statement[0].unwrap()].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
        let indent = slice(source, line, statement[0].unwrap()).to_vec();
        if !strip(&indent).is_empty() {
            continue;
        }
        let mut moved = if !strip(&rest).is_empty() { lines(&rest, &indent) } else { vec![] };
        let decl = re(DECLARES);
        if rest_clean.split(|&c| c == '\n').any(|row| decl.match_at(row, 0).is_some()) {
            let mut inner = indent.clone();
            inner.extend(t("    "));
            moved = cat(&[&indent, &t("{\n"), &lines(&rest, &inner), &indent, &t("}\n")]);
        }
        let condition = strip(slice(source, cond_open + 1, cond_close - 1)).to_vec();
        let inverse = match negate(&condition) {
            Some(n) if !n.is_empty() => n,
            _ => cat(&[&t("!("), &condition, &t(")")]),
        };
        let mut either = vec![inverse];
        either.extend(tests);
        let mut joined: Text = vec![];
        for (k, part) in either.iter().enumerate() {
            if k > 0 {
                joined.extend(t(" || "));
            }
            if loose(part) {
                joined.push('(');
                joined.extend_from_slice(part);
                joined.push(')');
            } else {
                joined.extend_from_slice(part);
            }
        }
        let closing_at = source[..body_end.min(source.len())].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
        let first = cat(&[&exit_block(&joined, &tail, &indent), &moved]);
        let mut second = vec![];
        for part in &either {
            second.extend(exit_block(part, &tail, &indent));
        }
        second.extend_from_slice(&moved);
        for text in [first, second] {
            result.push((FAMILY.to_string(), cat(&[slice(source, 0, line), &text, slice_from(source, closing_at)])));
        }
        break;
    }
    let _ = py_isspace;
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "goto_tail_early_exit.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, x)| tuple(&[s(&cs(f)), s(x)]))),
        _ => None,
    }
}
