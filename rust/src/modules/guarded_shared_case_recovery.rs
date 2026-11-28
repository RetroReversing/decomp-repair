//! guarded_shared_case_recovery.py: an omitted switch case recovered from the target's dispatch. `None` (`ni`): a number
//! Python's `int(x, 0)` rejects (a decimal with leading zeros) or one beyond 128 bits.
use super::csource::{splitlines, strip};
use super::default_alias_label_reset::int0;
use super::integer_repair_support::view;
use super::pattern_repairs::{close, re, re_m, slice, span};
use super::switch_empty_case::switches;
use super::wave3_m_util::{finditer, fullmatch, grp, sub};
use super::cs;
use std::collections::{BTreeSet, HashMap};

type Text = Vec<char>;

const FAMILY: &str = "guarded_shared_case_recovery";

fn starts(t: &[char], p: &str) -> bool { t.starts_with(&cs(p)) }

/// `evidence(asm)`: sorted `(guarded case, shared case)` pairs.
pub fn evidence(asm: &[char]) -> Option<Vec<(i128, i128)>> {
    let comment = re(r"/\*.*?\*/");
    let ws = re(r"\s+");
    let mut insns: Vec<Text> = vec![];
    let mut labels: HashMap<Text, usize> = HashMap::new();
    for raw in splitlines(asm) {
        let line = strip(&sub(&comment, &[], raw, 0)).to_vec();
        if let Some(m) = fullmatch(&[&cs(r"(\.\w+):")], 0, &line) {
            labels.insert(grp(&line, &m, 1).unwrap().to_vec(), insns.len());
        } else if !line.is_empty() && !(starts(&line, "glabel ") || starts(&line, "endlabel ") || starts(&line, "nonmatching ")) {
            insns.push(sub(&ws, &[' '], &line, 0));
        }
    }
    let mut dispatch: Vec<(Text, i128, Text)> = vec![];
    for w in insns.windows(2) {
        let (first, second) = (&w[0], &w[1]);
        let load = fullmatch(&[&cs(r"(?:addiu|ori)\s+\$(\w+),\s*\$zero,\s*(0x[\da-fA-F]+|\d+)")], 0, first);
        let branch = fullmatch(&[&cs(r"beq\s+\$(\w+),\s*\$(\w+),\s*(\.\w+)")], 0, second);
        let (Some(load), Some(branch)) = (load, branch) else { continue };
        let (l1, b1, b2, b3) = (grp(first, &load, 1).unwrap(), grp(second, &branch, 1).unwrap(), grp(second, &branch, 2).unwrap(), grp(second, &branch, 3).unwrap());
        if b1 != b2 && (l1 == b1 || l1 == b2) && labels.contains_key(b3) {
            let selector = if b1 == l1 { b2 } else { b1 };
            dispatch.push((selector.to_vec(), int0(grp(first, &load, 2).unwrap())?, b3.to_vec()));
        }
    }
    if insns.len() > 8192 || dispatch.len() > 64 { return Some(vec![]); }
    let mut out: BTreeSet<(i128, i128)> = BTreeSet::new();
    for (selector, guarded, entry) in &dispatch {
        let start = labels[entry];
        for line in &insns[start.min(insns.len())..(start + 5).min(insns.len())] {
            let Some(guard) = fullmatch(&[&cs(r"beqz\s+\$\w+,\s*(\.\w+)")], 0, line) else { continue };
            let g = grp(line, &guard, 1).unwrap();
            let Some(&guard_at) = labels.get(g) else { continue };
            for (other, shared, shared_label) in &dispatch {
                let shared_at = labels[shared_label];
                let d = shared_at as i64 - guard_at as i64;
                if selector != other || guarded == shared || !(d == 0 || d == 1) { continue; }
                let calls = &insns[shared_at.min(insns.len())..(shared_at + 5).min(insns.len())];
                if !calls.iter().any(|c| re(r"jal\s+").match_at(c, 0).is_some()) { continue; }
                out.insert((*guarded, *shared));
            }
        }
    }
    Some(out.into_iter().collect())
}

/// `variants(source, name, asm)`.
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Option<Vec<(Text, Text)>> {
    let proofs = evidence(asm)?;
    if proofs.is_empty() { return Some(vec![]); }
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let clean = &part.clean;
    let case_re = re(r"(?<![\w])case\s+(-?(?:0[xX][0-9A-Fa-f]+|\d+))\s*:");
    let other_re = re(r"(?<![\w])case\b");
    let head_re = re(r"\s*if\s*\(\s*[A-Za-z_]\w*\s*!=\s*0\s*\)");
    let brace_re = re(r"\s*\{");
    let else_re = re(r"\s*else\s*\{");
    let brk_re = re(r"\s*break\s*;\s*");
    let bad_re = re_m(r"\b(?:goto|case|default)\b|^\s*[A-Za-z_]\w*\s*:");
    let mut out: Vec<(Text, Text)> = vec![];
    for (brace, end, body) in switches(clean, part.opening, part.end) {
        let _ = end;
        let cases = finditer(&case_re, &body, 0, body.len());
        if cases.len() != finditer(&other_re, &body, 0, body.len()).len() { continue; }
        let mut values: BTreeSet<i128> = BTreeSet::new();
        for h in &cases { values.insert(int0(grp(&body, h, 1).unwrap())?); }
        for case in &cases {
            let guarded = int0(grp(&body, case, 1).unwrap())?;
            let cs_ = span(case, 0).0;
            let next_case = cases.iter().map(|h| span(h, 0).0).find(|&s| s > cs_).unwrap_or(body.len());
            let start = brace + span(case, 0).1;
            let limit = brace + next_case;
            let Some(head) = head_re.match_at(slice(clean, start, limit), 0) else { continue };
            let hend = head[1].unwrap();
            let Some(opening) = brace_re.match_at(slice(clean, start + hend, limit), 0) else { continue };
            let first = start + hend + opening[1].unwrap() - 1;
            let after_first = match close(clean, first, '{', '}') { Some(a) if a != 0 => a, _ => continue };
            let Some(other) = else_re.match_at(slice(clean, after_first, limit), 0) else { continue };
            let second = after_first + other[1].unwrap() - 1;
            let after_second = match close(clean, second, '{', '}') { Some(a) if a != 0 => a, _ => continue };
            let tail = slice(clean, after_second, limit);
            if brk_re.match_at(tail, 0).map_or(true, |m| m[1] != Some(tail.len())) { continue; }
            if bad_re.search(slice(clean, first, after_second), 0).is_some() { continue; }
            for &(proven, shared) in &proofs {
                if proven != guarded || values.contains(&shared) { continue; }
                let mut text: Text = slice(source, start, first + 1).to_vec();
                text.extend_from_slice(slice(source, first + 1, after_first - 1));
                text.extend(cs("\n            break;\n"));
                text.extend_from_slice(slice(source, after_first - 1, after_first));
                text.extend(cs(&format!("\n    case 0x{shared:x}:\n        ")));
                text.extend_from_slice(slice(source, second, after_second));
                text.extend_from_slice(slice(source, after_second, limit));
                let mut full: Text = slice(source, 0, start).to_vec();
                full.extend_from_slice(&text);
                full.extend_from_slice(super::pattern_repairs::slice_from(source, limit));
                out.push((cs(FAMILY), full));
                if out.len() >= 8 { return Some(out); }
            }
        }
    }
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "guarded_shared_case_recovery.evidence" => Some(evidence(&text(a[0])).map_or("ni".into(), |r| list(&r, |(g, sh)| tuple(&[i(g), i(sh)])))),
        "guarded_shared_case_recovery.variants" => Some(variants(&text(a[0]), &text(a[1]), &text(a[2])).map_or("ni".into(), |r| list(&r, |(f, t)| tuple(&[s(f), s(t)])))),
        _ => None,
    }
}
