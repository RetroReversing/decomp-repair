//! goto_arm_label_copy.py: the run behind a label at the head of an `if` arm, copied in place of each `goto` to it.
//! Public Python-named function: `variants(source, name)`; `Err(Ni)` where Python raises (answered `ni`).
use super::join_tail_arm_split_repairs::{blocks, body, cut, gotos, label, Goto, Item, Ni, R};
use super::pattern_repairs::{lstrip, re, rstrip, slice, slice_from, Edit};
use super::{cs, escape};
use crate::scan::py_isspace;
use std::cmp::Reverse;

type Text = Vec<char>;

pub const FAMILY: &str = "goto_arm_label_copy";
pub const LIMIT: usize = 6;
pub const RUN_LIMIT: usize = 40;

const IDENT: &str = r"[A-Za-z_]\w*";

/// A site: the label, its statement, the run behind it and the outside jumps.
pub type Site = (Text, Item, Vec<Item>, Vec<Goto>);

fn rfind_nl(t: &[char], end: usize) -> isize {
    t[..end.min(t.len())].iter().rposition(|&c| c == '\n').map_or(-1, |i| i as isize)
}

fn strip(t: &[char]) -> &[char] {
    lstrip(rstrip(t))
}

fn leading_blank(t: &[char]) -> Text {
    t.iter().copied().take_while(|&c| c == ' ' || c == '\t').collect()
}

/// `_breakable(clean, pos)`: the `{` of the innermost switch or loop body around `pos`, or `None`.
pub fn breakable(clean: &[char], pos: usize) -> Option<usize> {
    let mut depth = 0usize;
    let mut i = pos as isize - 1;
    let end_re = re(r"\b(?:switch|while|for)\s*$");
    while i >= 0 {
        let c = clean[i as usize];
        if c == '}' {
            depth += 1;
        } else if c == '{' {
            if depth == 0 {
                let head = rstrip(&clean[..i as usize]);
                if head.ends_with(&cs("do")) {
                    return Some(i as usize);
                }
                if head.last() == Some(&')') {
                    let (mut level, mut j) = (0i64, head.len() as isize - 1);
                    while j >= 0 {
                        if head[j as usize] == ')' {
                            level += 1;
                        } else if head[j as usize] == '(' {
                            level -= 1;
                            if level == 0 {
                                break;
                            }
                        }
                        j -= 1;
                    }
                    if j > 0 && end_re.search(&head[..j as usize], 0).is_some() {
                        return Some(i as usize);
                    }
                }
            } else {
                depth -= 1;
            }
        }
        i -= 1;
    }
    None
}

/// `_sites(source, name)`: `(label, label's statement, run, jumps)` for each label at the head of a block whose run ends in a jump.
pub fn sites(source: &[char], name: &[char]) -> R<Vec<Site>> {
    let Some((part, end)) = body(source, name) else { return Ok(vec![]) };
    let clean = &part.clean;
    let Some(all) = blocks(clean, part.opening + 1, end - 1)? else { return Ok(vec![]) };
    let bad_run = re(&format!(r"\b(?:case|default|while|for|do|switch)\b|(?:^|[;{{}}])\s*{IDENT}\s*:(?!:)"));
    let decl = re(&format!(r"(?:const\s+|volatile\s+|unsigned\s+|signed\s+|struct\s+)*{IDENT}\s+\**\s*{IDENT}\s*(?:=|;|\[)"));
    let jump_end = re(r"(?:(?:break|continue|return\b[^;]*|goto\s+\w+)\s*;)\Z");
    let loop_word = re(r"\b(?:break|continue)\b");
    let mut out = vec![];
    for (_, _, items) in all.iter().skip(1) {
        if items.len() < 2 {
            continue;
        }
        let Some(found) = label(clean, items[0].0, items[0].1) else { continue };
        if found.is_empty() {
            continue;
        }
        let run: Vec<Item> = items[1..].to_vec();
        let text = slice(clean, run[0].0, run[run.len() - 1].1);
        let last = run[run.len() - 1];
        if run.len() > RUN_LIMIT
            || bad_run.search(text, 0).is_some()
            || run.iter().any(|&(a, b)| decl.match_at(slice(clean, a, b), 0).is_some())
            || jump_end.match_at(slice(clean, last.0, last.1), 0).is_none()
        {
            continue;
        }
        let mut jumps: Vec<Goto> = gotos(clean, &part, &found).into_iter().filter(|m| !(run[0].0 <= m.start && m.start < last.1)).collect();
        if jumps.is_empty() {
            continue;
        }
        if loop_word.search(text, 0).is_some() {
            let owner = breakable(clean, items[0].0);
            jumps.retain(|m| breakable(clean, m.start) == owner);
            if jumps.is_empty() {
                continue;
            }
        }
        out.push((found, items[0], run, jumps));
    }
    Ok(out)
}

/// `_copy(source, name, label, item, run, jumps, all_jumps)`.
pub fn copy(source: &[char], name: &[char], item: Item, run: &[Item], jumps: &[Goto], all_jumps: bool) -> R<Text> {
    let Some((part, _)) = body(source, name) else { return Err(Ni) };
    let clean = &part.clean;
    let run_text = slice(source, run[0].0, run[run.len() - 1].1);
    let first_line = (rfind_nl(source, run[0].0) + 1) as usize;
    let was = leading_blank(slice_from(source, first_line));
    let mut edits: Vec<Edit> = vec![];
    for jump in jumps {
        let (at, stop) = (jump.start, jump.end);
        let indent = leading_blank(slice_from(source, (rfind_nl(source, at) + 1) as usize));
        let rows: Vec<&[char]> = strip(run_text).split(|&c| c == '\n').collect();
        let mut parts: Vec<Text> = vec![rows[0].to_vec()];
        for row in &rows[1..] {
            if row.starts_with(&was) && !strip(row).is_empty() {
                let mut r = indent.clone();
                r.extend(cs("  "));
                r.extend_from_slice(&row[was.len()..]);
                parts.push(r);
            } else {
                parts.push(row.to_vec());
            }
        }
        let joined: Text = parts.join(&'\n');
        let prefix = rstrip(&clean[..at]);
        let braced = prefix.last() == Some(&')') || prefix.ends_with(&cs("else"));
        let replacement: Text = if braced {
            let mut r = cs("{\n");
            r.extend_from_slice(&indent);
            r.extend(cs("  "));
            r.extend(joined);
            r.push('\n');
            r.extend_from_slice(&indent);
            r.push('}');
            r
        } else {
            joined
        };
        edits.push((at, stop, replacement));
    }
    if all_jumps {
        edits.push(cut(source, item.0, item.1));
    }
    edits.sort_by_key(|e| Reverse(e.0));
    let mut text = source.to_vec();
    for (start, stop, replacement) in edits {
        let mut out = slice(&text, 0, start).to_vec();
        out.extend(replacement);
        out.extend_from_slice(slice_from(&text, stop));
        text = out;
    }
    Ok(text)
}

/// `variants(source, name)`: the copy for every `goto` of a label at once, then for each `goto` alone when there are several.
pub fn variants(source: &[char], name: &[char]) -> R<Vec<(&'static str, Text)>> {
    let mut out: Vec<(&'static str, Text)> = vec![];
    for (lab, item, run, jumps) in sites(source, name)? {
        let Some((part, _)) = body(source, name) else { return Err(Ni) };
        let every = gotos(&part.clean, &part, &lab).len();
        let text = copy(source, name, item, &run, &jumps, jumps.len() == every)?;
        if text != source {
            out.push((FAMILY, text));
        }
        if jumps.len() > 1 {
            for jump in &jumps {
                let text = copy(source, name, item, &run, std::slice::from_ref(jump), false)?;
                if text != source && !out.iter().any(|(_, t)| *t == text) {
                    out.push((FAMILY, text));
                }
            }
        }
    }
    out.truncate(LIMIT);
    Ok(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    if a.len() != 2 || a.iter().any(|x| *x == "none") {
        return Some("ni".into());
    }
    match name {
        "goto_arm_label_copy.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Ok(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
            Err(_) => "ni".into(),
        }),
        _ => Some("ni".into()),
    }
}
