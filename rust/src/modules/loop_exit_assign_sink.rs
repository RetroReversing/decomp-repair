//! loop_exit_assign_sink.py: sink a loop-head copy ahead of its exit test to after the loop.
//! Texts are `&[char]` (Python code points), every index a code-point offset.
//! Returns `None` (`"ni"`) when wire args are missing/null (`source` or `name` is `None`), or on defensive slice bounds errors.
use super::c_scan::close;
use super::csource::{find_char, rfind_char, strip};
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, group, lstrip, re, re_m, slice};
use super::wave10_p_util::{gn, gno, gspan};
use super::{cs, escape};
use crate::pyre::Regex;
use std::collections::BTreeSet;
use std::sync::OnceLock;

type Text = Vec<char>;
const FAMILY: &str = "loop_exit_assign_sink";
const LIMIT: usize = 6;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn loop_rx() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\b(?:for\s*\(\s*;\s*;\s*\)|while\s*\(\s*1\s*\))\s*\{"))
}

fn head_rx() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\s*(?P<name>[A-Za-z_]\w*)\s*=(?!=)\s*(?P<value>[^;=]+);\s*if\s*\("))
}

fn value_rx() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| {
        re(r"(?:\(\s*[A-Za-z_][\w\s]*\**\s*\)\s*)*[A-Za-z_]\w*(?:\s*[+-]\s*(?:0x[0-9A-Fa-f]+|\d+))?\s*\Z")
    })
}

fn exit_rx() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| {
        re(r"\s*(?P<open>\{\s*)?(?:goto\s+(?P<label>[A-Za-z_]\w*)|(?P<brk>break))\s*;(?(open)\s*\})")
    })
}

fn effect_rx() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\+\+|--|(?<![=!<>])=(?!=)|[A-Za-z_]\w*\s*\((?!\s*\*)"))
}

fn local(body: &[char], name: &[char]) -> bool {
    let esc = st(&escape(name));
    let declared = re_m(&format!(
        r"(?:^|[;{{])\s*(?!return\b|goto\b)[A-Za-z_]\w*(?:\s+[A-Za-z_]\w*)*[\s*]+{esc}\s*[;,\[=]"
    ))
    .search(body, 0)
    .is_some();
    declared
        && re(&format!(r"(?<![&\w])&\s*{esc}\b"))
            .search(body, 0)
            .is_none()
}

fn other_exit(rest: &[char]) -> bool {
    if re(r"\breturn\b").search(rest, 0).is_some() {
        return true;
    }
    let labels: BTreeSet<Text> = re_m(r"(?:^|[;{}])\s*([A-Za-z_]\w*)\s*:(?!:)")
        .find_all(rest)
        .into_iter()
        .map(|m| group(rest, &m, 1).to_vec())
        .collect();
    if re(r"\bgoto\s+([A-Za-z_]\w*)")
        .find_all(rest)
        .into_iter()
        .any(|m| !labels.contains(group(rest, &m, 1)))
    {
        return true;
    }
    let mut rest_buf = rest.to_vec();
    let matches = re(r"\b(?:for|while|switch)\s*\(|\bdo\s*\{").find_all(&rest_buf);
    for found in matches {
        let brace = find_char(&rest_buf, '{', found[1].unwrap() - 1);
        let end = if brace >= 0 {
            close(&rest_buf, brace, &['{'], &['}']).unwrap_or(-1)
        } else {
            -1
        };
        if end >= 0 {
            for ch in &mut rest_buf[brace as usize..=end as usize] {
                *ch = ' ';
            }
        }
    }
    re(r"\bbreak\b").search(&rest_buf, 0).is_some()
}

fn indent(source: &[char], at: usize) -> Text {
    let line_start = (rfind_char(source, '\n', at) + 1) as usize;
    let line = &source[line_start..at];
    if strip(line).is_empty() {
        line.to_vec()
    } else {
        line[..line.len() - lstrip(line).len()].to_vec()
    }
}

pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some(part) = view(source, name) else {
        return Some(vec![]);
    };
    let clean = &part.clean;
    let end = close(clean, part.opening as isize, &['{'], &['}']).unwrap_or(-1);
    if end < 0 {
        return Some(vec![]);
    }
    let end = end as usize;
    let body = &clean[part.opening..end];
    let mut out: Vec<(Text, Text)> = vec![];
    for loop_m in finditer(loop_rx(), clean, part.opening, end) {
        let opening = loop_m[1].unwrap() - 1;
        let closing = close(clean, opening as isize, &['{'], &['}']).unwrap_or(-1);
        let Some(head) = (if opening + 1 <= clean.len() {
            head_rx().match_at(clean, opening + 1)
        } else {
            None
        }) else {
            continue;
        };
        let val = gn(clean, &head, head_rx(), "value");
        if closing < 0 || value_rx().match_at(&val, 0).is_none() {
            continue;
        }
        let closing = closing as usize;
        let target = gn(clean, &head, head_rx(), "name");
        let paren = head[1].unwrap() - 1;
        let paren_end = close(clean, paren as isize, &['('], &[')']).unwrap_or(-1);
        let leave = if paren_end >= 0 && (paren_end as usize + 1) <= clean.len() {
            exit_rx().match_at(clean, paren_end as usize + 1)
        } else {
            None
        };
        let Some(leave) = leave else { continue };
        let paren_end = paren_end as usize;
        if effect_rx()
            .search(&clean[paren + 1..paren_end], 0)
            .is_some()
        {
            continue;
        }
        let rest = slice(clean, leave[1].unwrap(), closing);
        let esc_target = st(&escape(&target));
        let word = re(&format!(r"(?<![\w.>]){esc_target}\b"));
        if word.search(&clean[paren..paren_end], 0).is_some()
            || word.search(rest, 0).is_some()
            || word.search(&val, 0).is_some()
            || !local(body, &target)
            || other_exit(rest)
        {
            continue;
        }
        let mut after = closing + 1;
        if let Some(lbl) = gno(clean, &leave, exit_rx(), "label") {
            let esc_lbl = st(&escape(&lbl));
            let label_re = re(&format!(r"\s*{esc_lbl}\s*:"));
            let Some(lm) = (if after <= clean.len() {
                label_re.match_at(clean, after)
            } else {
                None
            }) else {
                continue;
            };
            if re(&format!(r"\bgoto\s+{esc_lbl}\b")).find_all(body).len() != 1 {
                continue;
            }
            after = lm[1].unwrap();
        }
        let name_start = gspan(&head, head_rx(), "name").unwrap().0;
        let val_start = gspan(&head, head_rx(), "value").unwrap().0;
        let semi = find_char(source, ';', val_start);
        if semi < 0 {
            return None;
        }
        let statement = &source[name_start..semi as usize + 1];
        let line_start = (rfind_char(source, '\n', name_start) + 1) as usize;
        let stop = name_start + statement.len();
        let removal = if strip(&source[line_start..name_start]).is_empty()
            && slice(source, stop, stop + 1) == ['\n']
        {
            (line_start, stop + 1, vec![])
        } else {
            (name_start, stop, vec![])
        };
        let mut ins = vec!['\n'];
        ins.extend_from_slice(&indent(source, loop_m[0].unwrap()));
        ins.extend_from_slice(statement);
        out.push((cs(FAMILY), edit(source, &[removal, (after, after, ins)])));
        if out.len() >= LIMIT {
            break;
        }
    }
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "loop_exit_assign_sink.variants" => {
            if a.len() < 2 || a[0] == "none" || a[1] == "none" {
                return Some("ni".into());
            }
            Some(match variants(&text(a[0]), &text(a[1])) {
                None => "ni".into(),
                Some(v) => list(&v, |(f, t)| tuple(&[s(f), s(t)])),
            })
        }
        _ => None,
    }
}
