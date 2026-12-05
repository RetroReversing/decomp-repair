//! temporary_repairs.py: small typed-expression hypotheses (only the exact judge can accept their scheduling effects).
//! `variants(source, name)` answers the candidate sources (at most 6). Named group `store` is group 1.
use super::csource::{blank, find, strip};
use super::{cs, escape, rx};
use crate::pyre::Regex;

/// `IDENT`.
pub const IDENT: &str = r"[A-Za-z_]\w*";
/// `INTEGER`.
pub const INTEGER: &str = r"(?:s32|u32|int|unsigned\s+int)";

fn re(p: &str) -> Regex {
    rx(&[&cs(p)], 0)
}

fn has(r: &Regex, t: &[char]) -> bool {
    r.search(t, 0).is_some()
}

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn g(m: &[Option<usize>], k: usize) -> (usize, usize) {
    (m[2 * k].unwrap(), m[2 * k + 1].unwrap())
}

fn gs(t: &[char], m: &[Option<usize>], k: usize) -> String {
    let (a, b) = g(m, k);
    t[a..b].iter().collect()
}

/// `re.fullmatch(p, t)` captures (the pattern's groups unchanged).
fn fullmatch(p: &str, t: &[char]) -> Option<Vec<Option<usize>>> {
    re(&format!(r"(?:{p})\Z")).match_at(t, 0)
}

/// The module's inner `add(edits)`: edits at the same `(a, b)` concatenate, apply last-first (offsets relative to the
/// function's opening brace), keep a new candidate different from the source and from earlier ones.
fn add(result: &mut Vec<Vec<char>>, source: &[char], opening: usize, edits: Vec<(usize, usize, String)>) {
    let mut merged: std::collections::BTreeMap<(usize, usize), String> = Default::default();
    for (a, b, r) in edits {
        merged.entry((a, b)).or_default().push_str(&r);
    }
    let mut text = source.to_vec();
    for ((a, b), r) in merged.into_iter().rev() {
        let mut next = text[..opening + a].to_vec();
        next.extend(cs(&r));
        next.extend_from_slice(&text[opening + b..]);
        text = next;
    }
    if !result.contains(&text) && text != source {
        result.push(text);
    }
}

fn rfind_before(body: &[char], ch: char, end: usize) -> isize {
    super::csource::rfind_char(body, ch, end)
}

/// `variants(source, name)`: candidate sources (Python returns a list of strings).
pub fn variants(source: &[char], name: &[char]) -> Vec<Vec<char>> {
    let Some(span) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let region = &clean[span.0..span.1];
    let Some(definition) = re(&format!(r"\b{}\s*\([^{{}};]*\)\s*{{", esc(name))).search(region, 0) else { return vec![] };
    let opening = span.0 + definition[1].unwrap() - 1;
    let body = &clean[opening..span.1];
    if body.contains(&'#') {
        return vec![];
    }
    let mut result: Vec<Vec<char>> = vec![];
    let volatile_in_body = {
        let w: Vec<char> = cs("volatile");
        body.windows(w.len()).any(|x| x == &w[..])
    };

    // A casted floating multiply inside a call, immediately after a store.
    let expr = re(&format!(r"\(\s*(f64|double|f32|float)\s*\)\s*{IDENT}\s*\*\s*{IDENT}"));
    let leading_kw = re(r"\s*(?:if|while|for|switch|return|sizeof)\b");
    let call_start = re(&format!(r"\s*{IDENT}\s*\("));
    let prev_store = re(r"([^;{}]+=[^;{}]+;)\s*$");
    let store_bad = re(r"==|!=|<=|>=|[+*/&|^]=-?|\+\+|--");
    let call_in = re(&format!(r"\b{IDENT}\s*\("));
    let first_decl_re = re(&format!(r"\s*{IDENT}\s+{IDENT}\s*;"));
    let repair_value: Vec<char> = cs("__repair_value");
    for m in expr.find_all(body).into_iter().take(2) {
        let (m0, m1) = g(&m, 0);
        let start = rfind_before(body, ';', m0).max(rfind_before(body, '{', m0)) + 1;
        let start = start as usize;
        let statement = &body[start..m0];
        if leading_kw.match_at(statement, 0).is_some() || call_start.match_at(statement, 0).is_none() {
            continue;
        }
        let previous = prev_store.search(&body[..start], 0);
        let in_clean = clean.windows(repair_value.len()).any(|x| x == &repair_value[..]);
        let Some(previous) = previous else { continue };
        if volatile_in_body || in_clean {
            continue;
        }
        // Only a single assignment; comparisons/compound assignments aren't store anchors.
        let (s0, s1) = g(&previous, 1);
        let store = &body[s0..s1];
        if has(&store_bad, store) {
            continue;
        }
        let eq = store.iter().position(|&c| c == '=').unwrap();
        let (store_lhs, store_rhs) = (&store[..eq], &store[eq + 1..]);
        if has(&call_in, store_rhs) {
            continue;
        }
        if fullmatch(&format!(r"\s*{IDENT}\s*"), store_lhs).is_some()
            && has(&re(&format!(r"\b{}\b", esc(strip(store_lhs)))), &body[m0..m1])
        {
            continue;
        }
        let rhs: String = source[opening + m0..opening + m1].iter().collect();
        let fd = first_decl_re.match_at(&body[1..], 0);
        let placements: Vec<usize> = match fd {
            Some(f) => vec![1, 1 + f[1].unwrap()],
            None => vec![1],
        };
        let ty = gs(body, &m, 1);
        for at in placements {
            add(
                &mut result,
                source,
                opening,
                vec![
                    (at, at, format!("\n    {ty} __repair_value;")),
                    (s0, s0, format!("\n        __repair_value = {rhs};")),
                    (m0, m1, "__repair_value".to_string()),
                ],
            );
        }
    }

    // Split a scalar parameter assignment through an existing local of the same type.
    let signature = &clean[span.0 + definition[0].unwrap()..opening];
    let assign = re(&format!(r"\b({IDENT})\s*=\s*([^;{{}}]+\*[^;{{}}]+);"));
    let rhs_bad = re(&format!(r"\b{IDENT}\s*\(|\+\+|--|="));
    for m in assign.find_all(body).into_iter().take(12) {
        let lhs = gs(body, &m, 1);
        let (m0, m1) = g(&m, 0);
        let (r0, r1) = g(&m, 2);
        let rhs = &body[r0..r1];
        let Some(param) = re(&format!(r"\b({INTEGER})\s+{lhs}\s*[,)]")).search(signature, 0) else { continue };
        if has(&rhs_bad, rhs) {
            continue;
        }
        let ptype = gs(signature, &param, 1);
        let decl_re = re(&format!(r"\b{}\s+({IDENT})\s*;", esc(&cs(&ptype))));
        for decl in decl_re.find_all(&body[..m0]).into_iter().take(3) {
            let local = gs(body, &decl, 1);
            let local_re = re(&format!(r"\b{local}\b"));
            if local == lhs || has(&local_re, rhs) {
                continue;
            }
            if let Some(u) = local_re.search(&body[m1..], 0) {
                if re(r"\s*=(?!=)").match_at(&body[m1 + u[1].unwrap()..], 0).is_none() {
                    continue;
                }
            }
            let expr_text: String = source[opening + r0..opening + r1].iter().collect();
            add(&mut result, source, opening, vec![(m0, m1, format!("{local} = {expr_text}; {lhs}={local};"))]);
        }
    }

    // Stage a pointer load through an existing spare void-pointer local.
    let ptr_ty = r"(?:void|char|[su](?:8|16|32))";
    let pointer = re(&format!(r"(?:^|(?<=[;{{}}]))\s*{ptr_ty}\s*\*\s*({IDENT})\s*;"));
    let declarations = pointer.find_all(body);
    let load = re(&format!(r"\b({IDENT})\s*=\s*(\*[^;{{}}]+);"));
    let double_ptr = re(&format!(r"\b{ptr_ty}\s*\*\s*\*"));
    for m in load.find_all(body).into_iter().take(20) {
        let lhs = gs(body, &m, 1);
        let (m0, m1) = g(&m, 0);
        let (r0, r1) = g(&m, 2);
        let rhs = &body[r0..r1];
        let destination: Vec<&Vec<Option<usize>>> =
            declarations.iter().filter(|d| gs(body, d, 1) == lhs && d[1].unwrap() <= m0).collect();
        if destination.len() != 1 {
            continue;
        }
        let declaration = destination[0];
        let (d0, _) = g(declaration, 0);
        let (n0, _) = g(declaration, 1);
        let pointer_type: String = strip(&body[d0..n0]).iter().collect();
        if !has(&double_ptr, rhs) || has(&rhs_bad, rhs) {
            continue;
        }
        for decl in &declarations {
            let local = gs(body, decl, 1);
            let (a0, a1) = g(decl, 0);
            if local == lhs || a1 > m0 || fullmatch(&format!(r"\s*void\s*\*\s*{local}\s*;"), &body[a0..a1]).is_none() {
                continue;
            }
            let local_re = re(&format!(r"\b{local}\b"));
            if local_re.find_all(&body[..m0]).len() != 1 || has(&local_re, rhs) {
                continue;
            }
            let suffix = &body[m1..];
            if let Some(u) = local_re.search(suffix, 0) {
                let Some(ow) = re(r"\s*=(?!=)([^;{}]*);").match_at(&suffix[u[1].unwrap()..], 0) else { continue };
                let after = &suffix[u[1].unwrap()..];
                if has(&local_re, &after[ow[2].unwrap()..ow[3].unwrap()]) {
                    continue;
                }
            }
            let expr_text: String = source[opening + r0..opening + r1].iter().collect();
            add(
                &mut result,
                source,
                opening,
                vec![(m0, m1, format!("{local} = {expr_text}; {lhs}=({pointer_type}){local};"))],
            );
            break;
        }
        if result.len() >= 6 {
            break;
        }
    }
    result.truncate(6);
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "temporary_repairs.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |v| s(v))),
        _ => None,
    }
}
