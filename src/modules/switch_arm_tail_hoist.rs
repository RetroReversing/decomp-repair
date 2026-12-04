//! switch_arm_tail_hoist.py: hoist a step shared by every arm of a guarded `switch` and its `else` block after the `if`.
//! Exports both `shared_exit` and `variants`.
use super::csource::{splitlines, strip};
use super::integer_repair_support::view;
use super::pattern_repairs::{close, finditer, group, re, rstrip, Edit};
use super::switch_empty_case::switches;
use super::{cs, escape};
use crate::pyre::Regex;
use std::collections::BTreeSet;
use std::sync::OnceLock;

type Text = Vec<char>;
const FAMILY: &str = "switch_arm_tail_hoist";

fn re_else() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\s*\}(?P<else>\s*else\s*\{)"))
}

fn re_labelled() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\s*(?:(?P<label>[A-Za-z_]\w*)\s*:(?!:))?(?P<run>[^{}:]*;)\s*$"))
}

fn re_branch() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"^\s*(?:/\*.*?\*/\s*)?b\w*\s+(?:[^,\n]+,\s*)*(\.L\w+)\s*$"))
}

fn re_check() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\bsltiu\b"))
}

pub fn shared_exit(asm: &[char]) -> bool {
    let lines = splitlines(asm);
    let mut seen: BTreeSet<Text> = BTreeSet::new();
    for (number, line) in lines.iter().enumerate() {
        if re_check().search(line, 0).is_some() {
            for later in lines.iter().skip(number + 1).take(2) {
                if let Some(branch) = re_branch().match_at(later, 0) {
                    if seen.contains(group(later, &branch, 1)) {
                        return true;
                    }
                }
            }
        }
        if let Some(branch) = re_branch().match_at(line, 0) {
            seen.insert(group(line, &branch, 1).to_vec());
        }
    }
    false
}

fn tokens_pattern(run: &[char]) -> String {
    let tok_re = re(r"\w+|[^\w\s]");
    let parts: Vec<String> = tok_re
        .find_all(run)
        .into_iter()
        .map(|m| escape(&run[m[0].unwrap()..m[1].unwrap()]).iter().collect())
        .collect();
    parts.join(r"\s*")
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Option<Vec<(Text, Text)>> {
    if !shared_exit(asm) {
        return Some(vec![]);
    }
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let clean = &part.clean;
    let mut out: Vec<(Text, Text)> = vec![];
    let bad_body_re = re(r"(?<![\w])(?:default|for|while|do|continue)\b");
    let bad_run_re = re(r"(?<![\w])(?:return|goto|break)\b");
    let break_re = re(r"(?<![\w])break\s*;");
    let end_jump_re = re(r"(?:\bbreak|\bgoto\s+\w+|\breturn\b[^;{}]*)\s*;\s*$");
    let indent_re = re(r"[ \t]*$");

    for (brace, end, body) in switches(clean, part.opening, part.end) {
        let other = if end + 1 <= clean.len() {
            re_else().match_at(clean, end + 1)
        } else {
            None
        };
        let Some(other) = other else { continue };
        if bad_body_re.search(&body, 0).is_some() {
            continue;
        }
        let opening = other[3].unwrap() - 1;
        let Some(closing_raw) = close(clean, opening, '{', '}') else { continue };
        if closing_raw == 0 {
            continue;
        }
        let closing = closing_raw - 1;
        if opening + 1 > closing {
            continue;
        }
        let tail_slice = &clean[opening + 1..closing];
        let Some(tail) = re_labelled().match_at(tail_slice, 0) else { continue };
        let label = tail[2].map(|a| &tail_slice[a..tail[3].unwrap()]);
        let run_start = tail[4].unwrap();
        let run_end = tail[5].unwrap();
        let run = strip(&tail_slice[run_start..run_end]);
        let written = strip(&source[opening + 1 + run_start..opening + 1 + run_end]);
        if run.is_empty() || bad_run_re.search(run, 0).is_some() {
            continue;
        }
        let jumps: Vec<(usize, usize)> = if let Some(lbl) = label {
            let lbl_esc: String = escape(lbl).iter().collect();
            let jump_hits = re(&format!(r"(?<![\w])goto\s+{lbl_esc}\s*;")).find_all(&body);
            let all_hits = re(&format!(r"(?<![\w])goto\s+{lbl_esc}\b")).find_all(clean);
            if all_hits.len() != jump_hits.len() {
                continue;
            }
            jump_hits.into_iter().map(|m| (m[0].unwrap(), m[1].unwrap())).collect()
        } else {
            vec![]
        };
        let tok_pat = tokens_pattern(run);
        let copy_re = Regex::new(&cs(&format!(r"(?<![\w]){tok_pat}\s*$")), 0).ok()?;
        let mut edits: Vec<Edit> = vec![];
        let mut copies = 0usize;
        let mut ok = true;
        for stop in finditer(&break_re, &body, 0, body.len()) {
            let before = &body[..stop[0].unwrap()];
            if let Some(copy) = copy_re.search(before, 0) {
                let prefix = rstrip(&before[..copy[0].unwrap()]);
                if prefix.last().is_some_and(|&c| ";:}{".contains(c)) {
                    edits.push((brace + copy[0].unwrap(), brace + stop[0].unwrap(), vec![]));
                    copies += 1;
                    continue;
                }
            }
            if !rstrip(before).ends_with(&[':']) {
                ok = false;
                break;
            }
        }
        for (js, je) in jumps {
            if copy_re.search(&body[..js], 0).is_some() {
                ok = false;
                break;
            }
            edits.push((brace + js, brace + je, cs("break;")));
        }
        if !ok || copies == 0 || end_jump_re.search(&body, 0).is_none() {
            continue;
        }
        let other_grp = &clean[other[0].unwrap()..other[1].unwrap()];
        let close_if = end + 1 + other_grp.iter().position(|&c| c == '}').unwrap();
        let indent_m = indent_re.search(&source[..close_if], 0).unwrap();
        let indent = &source[indent_m[0].unwrap()..indent_m[1].unwrap()];
        let mut ins = vec!['\n'];
        ins.extend_from_slice(indent);
        ins.extend_from_slice(written);
        edits.push((close_if + 1, closing + 1, ins));
        edits.sort_by(|a, b| b.cmp(a));
        let mut text = source.to_vec();
        for (start, stop, new) in edits {
            let mut next = text[..start].to_vec();
            next.extend_from_slice(&new);
            next.extend_from_slice(&text[stop..]);
            text = next;
        }
        out.push((cs(FAMILY), text));
    }
    out.truncate(4);
    Some(out)
}

fn is_ffi(a: &[&str]) -> bool {
    a.iter().any(|s| s.starts_with("u:") || s.contains("[u:") || s.contains(",u:"))
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "switch_arm_tail_hoist.shared_exit" => {
            let ffi = is_ffi(a);
            if a.is_empty() {
                return Some("ni".into());
            }
            if a[0] == "none" || (ffi && a[0] == "0") {
                return Some(b(false));
            }
            if ffi && !a[0].starts_with("u:") {
                return Some("ni".into());
            }
            Some(b(shared_exit(&text(a[0]))))
        }
        "switch_arm_tail_hoist.variants" => {
            let ffi = is_ffi(a);
            if a.len() < 3 {
                return Some("ni".into());
            }
            let asm = if a[2] == "none" || (ffi && a[2] == "0") {
                vec![]
            } else if ffi && !a[2].starts_with("u:") {
                return Some("ni".into());
            } else {
                text(a[2])
            };
            if !shared_exit(&asm) {
                return Some("[]".into());
            }
            if a[0] == "none" || a[1] == "none" || (ffi && (!a[0].starts_with("u:") || !a[1].starts_with("u:"))) {
                return Some("ni".into());
            }
            Some(
                variants(&text(a[0]), &text(a[1]), &asm)
                    .map_or("ni".into(), |v| list(&v, |(f, t)| tuple(&[s(f), s(t)]))),
            )
        }
        _ => None,
    }
}
