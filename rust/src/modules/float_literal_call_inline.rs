//! float_literal_call_inline.py: a float literal held in a dead local solely for the next call, written into the call.
//! Complete (`Flow` nesting beyond `local_flow::MAX_DEPTH` is handed back as `ni`).
use super::csource::find;
use super::integer_repair_support::{edit, view, Decl, IDENT};
use super::local_flow::{Flow, TooDeep};
use super::pattern_repairs::{finditer, re, re_m, slice};
use super::wave3_m_util::sub;
use super::{cs, escape};

type Text = Vec<char>;

const FAMILY: &str = "float_literal_call_inline";

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

/// `variants(source, name, header='')`; `Err(TooDeep)`: the Python may answer or raise, keep it.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Result<Vec<(Text, Text)>, TooDeep> {
    let (Some(part), Some(span)) = (view(source, name), find(source, name)) else { return Ok(vec![]) };
    let mut macros = source.to_vec();
    macros.push('\n');
    macros.extend_from_slice(header);
    let clean = part.clean.clone();
    let fun = slice(&clean, span.0, part.end);
    if re(r"\b(?:volatile|asm|__asm__)\b").search(fun, 0).is_some() {
        return Ok(vec![]);
    }
    if re(r"\btypedef\b[^;]*\bvolatile\b[^;]*\bf32\s*;").search(&macros, 0).is_some()
        || re_m(r"^\s*#\s*(?:define|undef)\s+f32\b").search(&macros, 0).is_some()
    {
        return Ok(vec![]);
    }
    let decl_re = re_m(&format!(r"^[ \t]*f32\s+({IDENT})\s*;[ \t]*\n"));
    let decls: Vec<Decl> = finditer(&decl_re, &clean, part.opening + 1, part.end)
        .iter()
        .map(|m| Decl { start: m[0].unwrap(), end: m[1].unwrap(), type_span: (0, 0), name_span: (m[2].unwrap(), m[3].unwrap()) })
        .collect();
    let Some(flow) = Flow::build(part.clone(), &decls)? else { return Ok(vec![]) };
    let pair = re_m(&format!(
        r"^([ \t]*)({IDENT})\s*=\s*([-+]?\d+\.\d*[fF])\s*;[ \t]*\n[ \t]*({IDENT}\s*\([^;\n]*\)\s*;)"
    ));
    let mut out = vec![];
    for hit in finditer(&pair, &clean, part.opening + 1, part.end) {
        let g = |k: usize| (hit[2 * k].unwrap(), hit[2 * k + 1].unwrap());
        let local = &clean[g(2).0..g(2).1];
        let e = esc(local);
        if !flow.names.contains(local) {
            continue;
        }
        if decls.iter().filter(|d| d.name(&part) == local).count() != 1 {
            continue;
        }
        if re(&format!(r"\b[A-Za-z_]\w*(?:\s+[A-Za-z_]\w*)?\s+\**\s*{e}\s*(?=[;=,\[])")).find_all(fun).len() != 1
            || re(&format!(r"(?:\.|->)\s*{e}\b")).search(fun, 0).is_some()
            || re(&format!(r"\b{e}\b")).find_all(&clean[g(4).0..g(4).1]).len() != 1
            || re_m(&format!(r"^\s*#\s*(?:define|undef)\s+[^\n]*\b{e}\b")).search(&macros, 0).is_some()
            || re(r"/[*/]|#").search(slice(source, g(0).0, g(0).1), 0).is_some()
        {
            continue;
        }
        let Some(node) = flow.at(g(4).0) else { continue };
        if node.successors.iter().any(|&i| flow.nodes[i].live.contains(local)) {
            continue;
        }
        let call = &source[g(4).0..g(4).1];
        let call = sub(&re(&format!(r"\b{e}\b")), &source[g(3).0..g(3).1], call, 0);
        let mut repl = source[g(1).0..g(1).1].to_vec();
        repl.extend(call);
        out.push((cs(FAMILY), edit(source, &[(g(0).0, g(0).1, repl)])));
    }
    out.truncate(8);
    Ok(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "float_literal_call_inline.variants" => Some(match variants(&text(a[0]), &text(a[1]), &text(a[2])) {
            Ok(r) => list(&r, |(f, t)| tuple(&[s(f), s(t)])),
            Err(_) => "ni".into(),
        }),
        _ => None,
    }
}
