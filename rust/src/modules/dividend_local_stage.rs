//! dividend_local_stage.py: a power-of-two signed division's dividend staged in a local of its own (`variants`).
//! Complete for every argument; a flow nested beyond `local_flow::MAX_DEPTH` (or a literal past 128 bits) is handed back (`ni`).
use super::arm_block_support::{brace_pairs, statements};
use super::integer_repair_support::{edit, view};
use super::local_flow::analyze_checked;
use super::pattern_repairs::{close_paren, re, Edit};
use super::wave21a_util::*;
use super::wave3_m_util::{find_ch, fullmatch, int0, rfind_ch, strip};
use super::cs;
use crate::pyre::MULTILINE;

const FAMILY: &str = "dividend_local_stage";
const LIMIT: usize = 16;
const IDENT: &str = r"[A-Za-z_]\w*";

fn decl_parts() -> Text {
    cs(&format!(r"^[ \t]*((?:signed\s+)?{IDENT})[ \t]+({IDENT})[ \t]*;"))
}
fn array_parts() -> Text {
    cs(&format!(r"(?:(?:signed|unsigned|struct)\s+)?{IDENT}[\s*]+{IDENT}\s*\[[^\]]*\]\s*;"))
}

fn pure(text: &[char]) -> bool {
    re(r"\+\+|--|,|(?<![=!<>])=(?!=)").search(text, 0).is_none() && re(&format!(r"\b{IDENT}\s*\(")).search(text, 0).is_none()
}

fn power_of_two(text: &[char]) -> Result<bool, Bail> {
    let mut t = text;
    while let Some(c) = t.last() {
        if "uUlL".contains(*c) {
            t = &t[..t.len() - 1];
        } else {
            break;
        }
    }
    match int0(t) {
        Err(()) => Ok(false),
        Ok(None) => Err(Bail),
        Ok(Some(v)) => Ok(v >= 2 && v & (v - 1) == 0),
    }
}

type Site = (usize, usize, usize, usize, Text);

fn sites(part: &super::integer_repair_support::View) -> Result<Vec<Site>, Bail> {
    let clean = &part.clean;
    let pairs = match brace_pairs(clean, part.opening as isize, part.end as isize).ok_or(Bail)? {
        Some(p) if !p.is_empty() => p,
        _ => return Ok(vec![]),
    };
    let mut pairs = pairs;
    pairs.sort();
    let lv = format!(r"\s*(?P<lv>{IDENT}(?:\s*(?:->|\.)\s*{IDENT})*)\s*=(?!=)(?P<rhs>[^;{{}}]*);\s*");
    let lv = cs(&lv);
    let div = re(r"\)\s*/\s*((?:0[xX][0-9A-Fa-f]+|\d+)[uUlL]*)\b");
    let mut out = vec![];
    for (block_open, block_close) in pairs {
        for (start, end) in statements(clean, block_open as isize + 1, block_close as isize).ok_or(Bail)? {
            let Some(hit) = fullmatch(&[&lv], 0, &clean[start..end]) else { continue };
            let rhs_at = start + hit[4].unwrap();
            let rhs_end = start + hit[5].unwrap();
            for d in div.find_all(&clean[rhs_at..rhs_end]) {
                let lit = &clean[rhs_at + d[2].unwrap()..rhs_at + d[3].unwrap()];
                if !power_of_two(lit)? {
                    continue;
                }
                let close_at = rhs_at + d[0].unwrap();
                let (mut depth, mut open_at) = (0i64, None);
                let mut at = close_at as isize;
                while at >= rhs_at as isize {
                    let c = clean[at as usize];
                    if c == ')' {
                        depth += 1;
                    } else if c == '(' {
                        depth -= 1;
                        if depth == 0 {
                            open_at = Some(at as usize);
                            break;
                        }
                    }
                    at -= 1;
                }
                let Some(open_at) = open_at else { continue };
                if close_paren(clean, open_at) != Some(close_at + 1) {
                    continue;
                }
                let lead = super::pattern_repairs::rstrip(&clean[rhs_at..open_at]);
                if re(r"(?:\w|\))$").search(lead, 0).is_some() {
                    continue;
                }
                let inner = strip(&clean[open_at + 1..close_at]);
                let mut outside = clean[rhs_at..open_at].to_vec();
                outside.extend_from_slice(&clean[close_at + 1..end]);
                if inner.is_empty() || !pure(&outside) || re(r"[-+*&|^<>]").search(inner, 0).is_none() {
                    continue;
                }
                out.push((start, end, open_at, close_at + 1, inner.to_vec()));
            }
        }
    }
    Ok(out)
}

fn lead_blank(t: &[char]) -> Text {
    t.iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect()
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Result<Vec<(&'static str, Text)>, Bail> {
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    if strip(part.body()).is_empty() {
        return Ok(vec![]);
    }
    let found = sites(&part)?;
    if found.is_empty() {
        return Ok(vec![]);
    }
    let clean = &part.clean;
    let (dp, ap) = (decl_parts(), array_parts());
    let word = ["s32", "int", "signed int", "long", "signed", "s16", "short"];
    let stmts = statements(clean, part.opening as isize + 1, part.end as isize - 1).ok_or(Bail)?;
    let mut top: Vec<Text> = vec![];
    for &(s, e) in &stmts {
        let text = strip(&clean[s..e]);
        match fullmatch(&[&dp], MULTILINE, text) {
            None => {
                if fullmatch(&[&ap], 0, text).is_some() {
                    continue;
                }
                break;
            }
            Some(h) => {
                let ty = collapse(&text[h[2].unwrap()..h[3].unwrap()]);
                if word.iter().any(|w| cs(w) == ty) {
                    top.push(text[h[4].unwrap()..h[5].unwrap()].to_vec());
                }
            }
        }
    }
    let flow = analyze_checked(source, name, None, false)?;
    let mut fresh = cs("stg");
    while word_re(&fresh).search(clean, 0).is_some() {
        fresh.push('_');
    }
    let mut last: Option<usize> = None;
    for &(s, e) in &stmts {
        let text = strip(&clean[s..e]);
        if fullmatch(&[&dp], MULTILINE, text).is_none() && fullmatch(&[&ap], 0, text).is_none() {
            break;
        }
        last = Some(e);
    }
    let nl = |from: usize| find_ch(clean, '\n', from, clean.len()).map_or(0, |p| p + 1);
    let decl_at = match last {
        Some(l) => nl(l),
        None => nl(part.opening),
    };
    let indent = {
        let b = lead_blank(&source[nl(part.opening)..]);
        if b.is_empty() { cs("    ") } else { b }
    };
    let mut out: Vec<(&'static str, Text)> = vec![];
    for (start, end, open_at, close_at, _inner) in found {
        let line = rfind_ch(source, '\n', 0, start).map_or(0, |p| p + 1);
        let own = if strip(&source[line..start]).is_empty() { lead_blank(&source[line..start]) } else { indent.clone() };
        let statement = &clean[start..end];
        let mut choices: Vec<(Text, bool)> = vec![(fresh.clone(), true)];
        let node = flow.as_ref().and_then(|f| f.at(start).map(|n| (f, n)));
        if let Some((f, node)) = node {
            if node.start == start {
                let mut following = std::collections::BTreeSet::new();
                for &n in &node.successors {
                    following.extend(f.nodes[n].live.iter().cloned());
                }
                for local in &top {
                    if word_re(local).search(statement, 0).is_some() {
                        continue;
                    }
                    if node.live.contains(local) || following.contains(local) {
                        continue;
                    }
                    choices.push((local.clone(), false));
                }
            }
        }
        for (local, new) in choices {
            let mut head = local.clone();
            head.extend(cs(" = "));
            head.extend_from_slice(strip(&source[open_at + 1..close_at - 1]));
            head.extend(cs(";\n"));
            head.extend_from_slice(&own);
            let mut edits: Vec<Edit> = vec![(start, start, head), (open_at, close_at, local.clone())];
            if new {
                let mut d = indent.clone();
                d.extend(cs("s32 "));
                d.extend_from_slice(&local);
                d.extend(cs(";\n"));
                edits.push((decl_at, decl_at, d));
            }
            let result = edit(source, &edits);
            if result != source && !out.iter().any(|(_, t)| *t == result) {
                out.push((FAMILY, result));
            }
            if out.len() >= LIMIT {
                return Ok(out);
            }
        }
    }
    Ok(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::text;
    match name {
        "dividend_local_stage.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Ok(r) => encode(&r),
            Err(_) => "ni".to_string(),
        }),
        _ => Some("ni".to_string()),
    }
}
