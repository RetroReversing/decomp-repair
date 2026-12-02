//! switch_selector_phase_reuse.py: a case-local word temporary reused for the earlier switch selector.
//! Complete; `variants` answers `Err(Ni)` where the liveness analysis is nested beyond what the Rust follows (Python
//! would hit its recursion limit differently).
use super::case_temporary_repairs::{depth_at, eligible, groups, switches};
use super::csource::{blank, find, strip};
use super::integer_repair_support::{edit, IDENT};
use super::pattern_repairs::{close, finditer, group, re, re_m, slice};
use super::{cs, escape, local_flow, pointer_pair_repairs};

type Text = Vec<char>;
pub struct Ni;

const FAMILY: &str = "switch_selector_phase_reuse";

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

/// `variants(source, name, header='')`: `[(FAMILY, source)]`.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Result<Vec<(String, Text)>, Ni> {
    let Some(span) = find(source, name) else { return Ok(vec![]) };
    let clean = blank(source);
    let Some(opening) = (span.0..span.1.min(clean.len())).find(|&i| clean[i] == '{') else { return Ok(vec![]) };
    let end = match close(&clean, opening, '{', '}') {
        Some(e) if e != 0 => e,
        _ => return Ok(vec![]),
    };
    if re(r"\b(?:volatile|goto|asm|__asm__)\b").search(slice(&clean, opening, end), 0).is_some() {
        return Ok(vec![]);
    }
    let mut context = source.to_vec();
    context.push('\n');
    context.extend_from_slice(header);
    if re_m(r"^\s*#\s*(?:define|undef)\s+s32\b|\btypedef\b[^;]*\bvolatile\b[^;]*\bs32\s*;").search(&context, 0).is_some() {
        return Ok(vec![]);
    }
    let declaration = re_m(r"^(?P<indent>[ \t]*)(?P<type>(?!(?:return|goto|else|case|default|break|continue)\b)[A-Za-z_][\w \t]*?[ \t*]+)(?P<name>[A-Za-z_]\w*)[ \t]*;[ \t]*\n");
    let mut declarations: Vec<(usize, usize, Text)> = vec![];
    for d in finditer(&declaration, &clean, opening + 1, end) {
        let (ds, de) = (d[0].unwrap(), d[1].unwrap());
        if strip(group(&clean, &d, 2)) == &cs("s32")[..] && depth_at(&clean, opening + 1, ds) == 0 {
            declarations.push((ds, de, group(&clean, &d, 3).to_vec()));
        }
    }
    let switches = switches(&clean, opening, end);
    if pointer_pair_repairs::context(source, name, header, false).is_none() {
        return Ok(vec![]);
    }
    let flow = match local_flow::analyze_checked(source, name, None, false) {
        Ok(Some(f)) => f,
        Ok(None) => return Ok(vec![]),
        Err(_) => return Err(Ni),
    };
    let pattern = re_m(&format!(
        r"^[ \t]*(?P<old>{IDENT})\s*=\s*{IDENT}\s*&\s*(?:0[xX][fF]0|240)\s*;\s*switch\s*\(\s*(?P=old)\s*\)\s*\{{"
    ));
    let mut result = vec![];
    for m in finditer(&pattern, &clean, opening + 1, end) {
        let (ms, me) = (m[0].unwrap(), m[1].unwrap());
        let old = group(&clean, &m, 1).to_vec();
        let (old_start, _) = (m[2].unwrap(), m[3].unwrap());
        let Some(body) = switches.iter().find(|s| s.0 == me - 1).copied() else { continue };
        // clean.rfind(old, ms, me)
        let selector_at = {
            let mut found = None;
            let mut i = me.saturating_sub(old.len());
            while i >= ms && i + old.len() <= me {
                if clean[i..i + old.len()] == old[..] {
                    found = Some(i);
                    break;
                }
                if i == 0 {
                    break;
                }
                i -= 1;
            }
            found
        };
        let nodes: Vec<usize> = match selector_at {
            Some(at) => (0..flow.nodes.len()).filter(|&i| flow.nodes[i].start == at && flow.nodes[i].end == at + old.len()).collect(),
            None => vec![],
        };
        if nodes.len() != 1
            || !flow.names.contains(&old)
            || flow.nodes[nodes[0]].successors.iter().any(|&i| flow.nodes[i].live.contains(&old))
        {
            continue;
        }
        let nested: Vec<(usize, usize)> = switches.iter().filter(|s| body.0 < s.0 && s.1 < body.1).copied().collect();
        let Some(grps) = groups(&clean, body, &nested) else { continue };
        if grps.is_empty() {
            continue;
        }
        let spans: Vec<(usize, usize)> = grps.iter().map(|g| (g.start, g.end)).collect();
        for (ds, de, var) in &declarations {
            if !flow.names.contains(var) || *var == old || *ds > ms {
                continue;
            }
            if declarations.iter().filter(|d| d.2 == *var).count() != 1 {
                continue;
            }
            let macros = re_m(&format!(r"^\s*#\s*(?:define|undef)\s+(?:{}|{})\b", esc(var), esc(&old)));
            if macros.search(&context, 0).is_some() {
                continue;
            }
            let outside = [(opening, *ds), (*de, body.0), (body.1, end)];
            if eligible(&clean, var, &spans, &outside).is_none() {
                continue;
            }
            let end_old = old_start + old.len();
            let selector = re(&format!(r"\bswitch\s*\(\s*({})\s*\)", esc(&old)));
            let Some(sel) = selector.search(slice(&clean, end_old, me), 0) else { continue };
            let a = end_old + sel[2].unwrap();
            result.push((FAMILY.to_string(), edit(source, &[(old_start, end_old, var.clone()), (a, a + old.len(), var.clone())])));
        }
    }
    Ok(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "switch_selector_phase_reuse.variants" => {
            let header = if a.len() > 2 { text(a[2]) } else { vec![] };
            match variants(&text(a[0]), &text(a[1]), &header) {
                Ok(r) => Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
                Err(Ni) => Some("ni".to_string()),
            }
        }
        _ => None,
    }
}
