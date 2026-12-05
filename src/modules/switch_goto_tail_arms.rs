//! switch_goto_tail_arms.py: a `switch` whose arms `goto` labels that sit after it, each label's run copied into the
//! arms that jump to it. Complete; `None` (`ni`) where Python raises (`str.index` finding nothing).
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close, re, slice, slice_from, Edit};
use super::wave3_m_util::{find_ch, lstrip, strip};
use super::{cs, escape};
use crate::scan::py_isspace;
use std::collections::BTreeSet;

type Text = Vec<char>;
type Set = BTreeSet<Text>;
type Fail = ();

const FAMILY: &str = "switch_goto_tail_arms";

fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// `_python_close(clean, opening)`: the index of the `}` closing the `{` at `opening`, -1 when it never closes.
fn close_index(clean: &[char], opening: usize) -> isize {
    let mut depth = 0i64;
    for index in opening..clean.len() {
        depth += (clean[index] == '{') as i64 - (clean[index] == '}') as i64;
        if depth == 0 {
            return index as isize;
        }
    }
    -1
}

fn index_of(clean: &[char], ch: char, from: usize) -> Result<usize, Fail> {
    find_ch(clean, ch, from, clean.len()).ok_or(())
}

/// `_statements(clean, start, end)`.
fn statements(clean: &[char], start: usize, end: isize) -> Result<Vec<(usize, usize)>, Fail> {
    let mut out = vec![];
    let mut index = start;
    let else_or_while = re(r"(?:else\b|while\b)");
    let block_re = re(r"(?:if|for|while|switch|do)\b|else\b");
    let do_re = re(r"\s*do\b");
    while (index as isize) < end {
        let end_u = end as usize;
        while index < end_u && py_isspace(clean[index]) {
            index += 1;
        }
        if index >= end_u {
            break;
        }
        let (begin, mut depth) = (index, 0i64);
        while index < end_u {
            let c = clean[index];
            if c == '(' || c == '{' {
                depth += 1;
            } else if c == ')' || c == '}' {
                depth -= 1;
                if depth == 0 && c == '}' {
                    let rest = lstrip(slice(clean, index + 1, end_u));
                    let head = else_or_while.match_at(rest, 0);
                    let before = lstrip(slice(clean, begin, index));
                    let block_head = block_re.match_at(before, 0).is_some() || before.first() == Some(&'{');
                    let head_text: Text = head.as_ref().map(|h| rest[..h[1].unwrap()].to_vec()).unwrap_or_default();
                    if head.is_some() && head_text.starts_with(&cs("else")) && block_head {
                        index += 1;
                        continue;
                    }
                    if do_re.match_at(slice(clean, begin, begin + 8), 0).is_some() && head.is_some() && head_text == cs("while") {
                        index = index_of(clean, ';', index)? + 1;
                        break;
                    }
                    if block_head || strip(slice(clean, begin, index)).is_empty() {
                        index += 1;
                        break;
                    }
                }
            } else if c == ';' && depth == 0 {
                index += 1;
                break;
            }
            index += 1;
        }
        out.push((begin, index));
    }
    Ok(out)
}

fn assigned(text: &[char]) -> Set {
    re(&format!(r"(?<![\w.>])({IDENT})\s*=(?!=)")).find_all(text).iter().map(|m| text[m[2].unwrap()..m[3].unwrap()].to_vec()).collect()
}

fn idents(text: &[char]) -> Set {
    re(IDENT).find_all(text).iter().map(|m| text[m[0].unwrap()..m[1].unwrap()].to_vec()).collect()
}

/// `_inline_arm(text)`.
fn inline_arm(text: &[char]) -> Text {
    let mut text = text.to_vec();
    let assign = re(&format!(r"(?<![\w.>])({IDENT})\s*=(?!=)\s*([^;{{}}]+);"));
    let brk = re(r"\bbreak\s*;");
    let simple = re(&format!(r"(?:{IDENT}|[&\w.]+|{IDENT}\([^()]*\))\Z"));
    let mut changed = true;
    while changed {
        changed = false;
        for hit in assign.find_all(&text) {
            let x = text[hit[2].unwrap()..hit[3].unwrap()].to_vec();
            let expr = strip(&text[hit[4].unwrap()..hit[5].unwrap()]).to_vec();
            let rest = slice_from(&text, hit[1].unwrap()).to_vec();
            let span: Text = match brk.search(&rest, 0) {
                Some(s) => rest[..s[0].unwrap()].to_vec(),
                None => rest.clone(),
            };
            let xs = st(&escape(&x));
            let uses = re(&format!(r"(?<![\w.>]){xs}\b")).find_all(&span);
            if uses.len() != 1
                || re(&format!(r"(?<![\w.>]){xs}\s*=(?!=)")).search(&span, 0).is_some()
                || idents(&expr).intersection(&assigned(&span)).next().is_some()
            {
                continue;
            }
            let use_ = &uses[0];
            let wrapped: Text = if simple.match_at(&expr, 0).is_some() {
                expr.clone()
            } else {
                let mut w = vec!['('];
                w.extend_from_slice(&expr);
                w.push(')');
                w
            };
            let mut out = text[..hit[0].unwrap()].to_vec();
            out.extend_from_slice(lstrip(&span[..use_[0].unwrap()]));
            out.extend_from_slice(&wrapped);
            out.extend_from_slice(&rest[use_[1].unwrap()..]);
            text = out;
            changed = true;
            break;
        }
    }
    text
}

/// `variants(source, name)`; `None` where Python raises.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let clean = &part.clean;
    let mut result: Vec<(String, Text)> = vec![];
    let mut blocks: Vec<(usize, isize)> = vec![(part.opening, part.end as isize - 1)];
    for hit in re(r"\{").find_all(slice(clean, part.opening + 1, part.end)) {
        let opening = part.opening + 1 + hit[0].unwrap();
        blocks.push((opening, close_index(clean, opening)));
    }
    let label_re = re(&format!(r"^\s*({IDENT})\s*:(?!:)"));
    let switch_re = re(r"switch\s*\(");
    let goto_re = re(&format!(r"\bgoto\s+({IDENT})\s*;"));
    for (opening, closing) in blocks {
        let stmts = statements(clean, opening + 1, closing).ok()?;
        for (at, &(s_start, s_end)) in stmts.iter().enumerate() {
            if switch_re.match_at(slice(clean, s_start, s_end), 0).is_none() {
                continue;
            }
            let tail = &stmts[at + 1..];
            let mut labels: Vec<(Text, usize)> = vec![];
            for (k, &(a, b)) in tail.iter().enumerate() {
                let seg = slice(clean, a, b);
                if let Some(h) = label_re.match_at(seg, 0) {
                    let l = seg[h[2].unwrap()..h[3].unwrap()].to_vec();
                    if l != cs("default") && l != cs("case") {
                        match labels.iter_mut().find(|(n, _)| *n == l) {
                            Some(slot) => slot.1 = k,
                            None => labels.push((l, k)),
                        }
                    }
                }
            }
            if labels.is_empty() {
                continue;
            }
            let label_at = |l: &[char]| labels.iter().find(|(n, _)| n == l).map(|(_, k)| *k);
            let body_open = index_of(clean, '{', s_start).ok()?;
            let body = slice(clean, body_open, s_end);
            let gotos: Vec<Text> = goto_re.find_all(body).iter().map(|m| body[m[2].unwrap()..m[3].unwrap()].to_vec()).collect();
            let goto_set: Set = gotos.iter().cloned().collect();
            if gotos.is_empty() || goto_set.iter().any(|g| label_at(g).is_none()) {
                continue;
            }
            let region = if closing >= 0 { slice(clean, tail[0].0, closing as usize) } else { &clean[..0] };
            // `clean[a:-1]` with closing == -1 runs to the last character but one
            let region = if closing < 0 { slice(clean, tail[0].0, clean.len().saturating_sub(1)) } else { region };
            if labels.iter().any(|(l, _)| re(&format!(r"\bgoto\s+{}\b", st(l))).search(region, 0).is_some()) {
                continue;
            }
            let first = goto_set.iter().map(|g| label_at(g).unwrap()).min().unwrap();
            let known = assigned(body);
            let mut runs: Vec<(Text, usize)> = vec![];
            let mut end_at = first;
            for label in &goto_set {
                let mut names = known.clone();
                let lk = label_at(label).unwrap();
                let mut last = lk;
                for k in lk..tail.len() {
                    let (a, b) = tail[k];
                    let text = drop_label(&label_re, slice(clean, a, b));
                    if k > lk && idents(&text).intersection(&names).next().is_none() {
                        break;
                    }
                    names.extend(assigned(&text));
                    last = k;
                }
                runs.push((label.clone(), last));
                end_at = end_at.max(last);
            }
            let mut texts: Vec<(Text, Text)> = vec![];
            for (label, last) in &runs {
                let lk = label_at(label).unwrap();
                let pieces: Vec<Text> = (lk..=*last)
                    .map(|k| {
                        let (a, b) = tail[k];
                        strip(&drop_label(&label_re, slice(clean, a, b))).to_vec()
                    })
                    .collect();
                let mut t = pieces.join(&' ');
                t.extend(cs(" break;"));
                texts.push((label.clone(), t));
            }
            let mut new_body = vec![];
            let mut at_ = 0;
            for m in goto_re.find_all(body) {
                new_body.extend_from_slice(&body[at_..m[0].unwrap()]);
                let l = &body[m[2].unwrap()..m[3].unwrap()];
                new_body.extend_from_slice(&texts.iter().find(|(n, _)| n == l).unwrap().1);
                at_ = m[1].unwrap();
            }
            new_body.extend_from_slice(&body[at_..]);
            if new_body == body {
                continue;
            }
            let (drop_from, drop_to) = (tail[first].0, tail[end_at].1);
            result.push((FAMILY.to_string(), edit(source, &[(body_open, s_end, new_body.clone()), (drop_from, drop_to, vec![])])));
            let arm = re(r"(?:case[^:;{}]*:|default:)([^{}]*?\bbreak\s*;)");
            let mut inlined = vec![];
            let mut last = 0;
            for m in arm.find_all(&new_body) {
                inlined.extend_from_slice(&new_body[last..m[2].unwrap()]);
                inlined.extend(inline_arm(&new_body[m[2].unwrap()..m[3].unwrap()]));
                last = m[1].unwrap();
            }
            inlined.extend_from_slice(&new_body[last..]);
            if inlined != new_body {
                let edits: Vec<Edit> = vec![(body_open, s_end, inlined.clone()), (drop_from, drop_to, vec![])];
                result.push((FAMILY.to_string(), edit(source, &edits)));
                let mask = re(&format!(r"\(\s*({IDENT}\([^()]*\))\s*&\s*0xFF\s*\)"));
                let mut bare = vec![];
                let mut last = 0;
                for m in mask.find_all(&inlined) {
                    bare.extend_from_slice(&inlined[last..m[0].unwrap()]);
                    bare.extend_from_slice(&inlined[m[2].unwrap()..m[3].unwrap()]);
                    last = m[1].unwrap();
                }
                bare.extend_from_slice(&inlined[last..]);
                if bare != inlined {
                    result.push((FAMILY.to_string(), edit(source, &[(body_open, s_end, bare), (drop_from, drop_to, vec![])])));
                }
            }
        }
    }
    Some(result)
}

/// `_LABEL.sub('', text, count=1)`.
fn drop_label(label_re: &crate::pyre::Regex, text: &[char]) -> Text {
    match label_re.search(text, 0) {
        Some(m) if m[0] == Some(0) => text[m[1].unwrap()..].to_vec(),
        _ => text.to_vec(),
    }
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let _ = close;
    match name {
        "switch_goto_tail_arms.variants" => {
            let r = variants(&text(a[0]), &text(a[1]))?;
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        "switch_goto_tail_arms._inline_arm" => Some(s(&inline_arm(&text(a[0])))),
        _ => None,
    }
}
