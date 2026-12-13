//! prepared_call_repairs.py: bounded assigned-return scopes and typed argument captures (`variants`). Complete for
//! every argument; a flow nested beyond `local_flow::MAX_DEPTH` is handed back (`ni`).
use super::branch_call_support::{call, prototype, FORBIDDEN};
use super::integer_abi::scalar;
use super::integer_repair_support::{edit, view, IDENT};
use super::local_flow::analyze_checked;
use super::pattern_repairs::{close_paren, re, re_m, slice, slice_from};
use super::wave21a_util::*;
use super::wave3_m_util::fullmatch;
use super::cs;
use std::collections::BTreeSet;

const LIMIT: usize = 12;

/// `variants(source, name, header='', arch=None)`.
pub fn variants(source: &[char], name: &[char], header: &[char], arch: Option<&[char]>) -> Result<Vec<(&'static str, Text)>, Bail> {
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    let context = joined(header, source);
    if re(&format!(r"{FORBIDDEN}|\b(?:__LINE__|__COUNTER__|restrict)\b")).search(source, 0).is_some() {
        return Ok(vec![]);
    }
    let body = part.body();
    let clean = &part.clean;
    let ident = re(IDENT);
    let body_idents: BTreeSet<Text> = ident.find_all(body).iter().map(|m| body[m[0].unwrap()..m[1].unwrap()].to_vec()).collect();
    let vol_name = re(&format!(r"\b({IDENT})\s*(?:\[[^\]]*\])?\s*(?=;|,|=)"));
    let mut volatile_names: BTreeSet<Text> = BTreeSet::new();
    for d in re(r"\bvolatile\b[^;{}]*;").find_all(header) {
        let dt = &header[d[0].unwrap()..d[1].unwrap()];
        for m in vol_name.find_all(dt) {
            volatile_names.insert(dt[m[2].unwrap()..m[3].unwrap()].to_vec());
        }
    }
    if !volatile_names.is_disjoint(&body_idents) {
        return Ok(vec![]);
    }
    let macros: BTreeSet<Text> = re_m(&format!(r"^\s*#\s*define\s+({IDENT})"))
        .find_all(&context)
        .iter()
        .map(|m| context[m[2].unwrap()..m[3].unwrap()].to_vec())
        .collect();
    if !macros.is_disjoint(&body_idents) {
        return Ok(vec![]);
    }
    let Some(flow) = analyze_checked(source, name, None, false)? else { return Ok(vec![]) };
    let mut result: Vec<(&'static str, Text)> = vec![];

    let typed_call = |result: &mut Vec<(&'static str, Text)>,
                          destination: &[char],
                          callee: &[char],
                          argument: &[char],
                          rs: usize,
                          rend: usize,
                          suffix: &[char],
                          result_type: Option<&[char]>|
     -> Result<(), Bail> {
        let ctx = &context[..(header.len() + 1 + part.opening).min(context.len())];
        let Some((returns, types)) = prototype(ctx, callee, arch) else { return Ok(()) };
        if types.len() != 1 {
            return Ok(());
        }
        if let Some(rt) = result_type {
            if !rt.is_empty() && returns != rt {
                return Ok(());
            }
        }
        if re(&format!(r"[,;{{}}=?]|\+\+|--|\b{IDENT}\s*\(")).search(argument, 0).is_some() {
            return Ok(());
        }
        let ty = &types[0];
        let pointer = fullmatch(&[&cs(&format!(r"{IDENT}(?:\s+{IDENT})*\s*\*"))], 0, ty).is_some();
        if !(pointer || scalar(ty, &context, arch, &[]).is_some()) {
            return Ok(());
        }
        let capture = "__repair_call_argument";
        if re(&format!(r"\b{capture}\b")).search(&context, 0).is_some() {
            return Ok(());
        }
        let mut replacement: Text = cs(&format!("{capture} = "));
        replacement.extend_from_slice(argument);
        replacement.extend(cs(";\n    do {\n      "));
        replacement.extend_from_slice(destination);
        replacement.extend(cs(" = "));
        replacement.extend_from_slice(callee);
        replacement.extend(cs(&format!("({capture});\n    }} while (0);")));
        replacement.extend_from_slice(suffix);
        let mut decl: Text = cs("\n  ");
        decl.extend_from_slice(ty);
        decl.extend(cs(&format!(" {capture};")));
        let text = edit(source, &[(part.opening + 1, part.opening + 1, decl), (rs, rend, replacement)]);
        result.push((if suffix.is_empty() { "prepared_call_scope" } else { "prepared_return_scope" }, text));
        Ok(())
    };

    for node in &flow.nodes {
        let Some((Some(destination), callee, args)) = call(&part, node) else { continue };
        if args.len() != 1 {
            continue;
        }
        let d = esc(&destination);
        let declarations = re(&format!(r"\b({IDENT})\s+{d}\s*;")).find_all(body);
        if declarations.len() != 1 || re(&format!(r"(?&)\s*\(*\s*{d}\b")).search(body, 0).is_some() {
            continue;
        }
        let dt = &body[declarations[0][2].unwrap()..declarations[0][3].unwrap()];
        if scalar(dt, &context, arch, &[]).is_none() {
            continue;
        }
        if re(&format!(r"\b(?:extern|static)\s+[^;{{}}]*\b{d}\s*;")).search(body, 0).is_some() {
            continue;
        }
        let prefix = &clean[..node.start];
        if re(r"\bdo\s*\{\s*$").search(prefix, 0).is_some() {
            continue;
        }
        let mut wrapped: Text = cs("do { ");
        wrapped.extend_from_slice(&source[node.start..node.end]);
        wrapped.extend(cs(" } while (0);"));
        result.push(("assigned_call_scope", edit(source, &[(node.start, node.end, wrapped)])));
        typed_call(&mut result, &destination, &callee, &args[0], node.start, node.end, &[], None)?;
    }

    let pattern = re(&format!(r"\{{\s*({IDENT})\s+({IDENT})\s*=\s*({IDENT})\s*\("));
    let tail_head = format!(r"\s*;\s*({IDENT})\s*=\s*(&?\s*{IDENT})\s*;\s*({IDENT})\s*=\s*");
    for hit in pattern.find_all(body) {
        let g = |k: usize| body[hit[2 * k].unwrap()..hit[2 * k + 1].unwrap()].to_vec();
        let (h1, h2, h3) = (g(1), g(2), g(3));
        if scalar(&h1, &context, arch, &[]).is_none() {
            continue;
        }
        let start = part.opening + 1 + hit[0].unwrap();
        let opening = part.opening + hit[1].unwrap();
        let Some(stop) = close_paren(clean, opening) else { continue };
        let tail_re = re(&format!(r"{tail_head}{}\s*;\s*\}}", esc(&h2)));
        let Some(tail) = tail_re.match_at(slice_from(clean, stop), 0) else { continue };
        let tt = slice_from(clean, stop);
        let tg = |k: usize| tt[tail[2 * k].unwrap()..tail[2 * k + 1].unwrap()].to_vec();
        let (pointer, address, destination) = (tg(1), tg(2), tg(3));
        let stripped: Text = {
            let mut a: &[char] = &address;
            while let Some(&c) = a.first() {
                if c == '&' || c == ' ' { a = &a[1..]; } else { break; }
            }
            while let Some(&c) = a.last() {
                if c == '&' || c == ' ' { a = &a[..a.len() - 1]; } else { break; }
            }
            a.to_vec()
        };
        let distinct: BTreeSet<&Text> = [&pointer, &stripped, &destination, &h2].into_iter().collect();
        if distinct.len() != 4 {
            continue;
        }
        let (p, h2e, de) = (esc(&pointer), esc(&h2), esc(&destination));
        if re(&format!(r"\b{IDENT}(?:\s+{IDENT})*\s*\*\s*{p}\s*;")).search(body, 0).is_none() {
            continue;
        }
        if re(&format!(r"\b{}\s+{de}\s*;", esc(&h1))).find_all(body).len() != 1 {
            continue;
        }
        if re(&format!(r"(?&)\s*\(*\s*(?:{de}|{h2e})\b")).search(body, 0).is_some() {
            continue;
        }
        if re(&format!(r"\b(?:extern|static)\s+[^;{{}}]*\b{de}\s*;")).search(body, 0).is_some() {
            continue;
        }
        let block_end = stop + tail[1].unwrap();
        let w = re(&format!(r"\b{h2e}\b"));
        if w.find_all(slice(clean, start, block_end)).len() != 2 {
            continue;
        }
        let mut outside: Text = clean[..start.min(clean.len())].to_vec();
        outside.extend_from_slice(slice_from(clean, block_end));
        if w.search(&outside, 0).is_some() {
            continue;
        }
        let argument = slice(source, opening + 1, stop.saturating_sub(1)).to_vec();
        let mut suffix: Text = cs("\n    ");
        suffix.extend_from_slice(&pointer);
        suffix.extend(cs(" = "));
        suffix.extend_from_slice(&address);
        suffix.push(';');
        typed_call(&mut result, &destination, &h3, &argument, start, block_end, &suffix, Some(&h1))?;
    }
    let mut r = dedup(result);
    r.truncate(LIMIT);
    Ok(r)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::text;
    match name {
        "prepared_call_repairs.variants" => {
            let arch = arch_of(a[3]);
            Some(match variants(&text(a[0]), &text(a[1]), &text(a[2]), arch.as_deref()) {
                Ok(r) => encode(&r),
                Err(_) => "ni".to_string(),
            })
        }
        _ => Some("ni".to_string()),
    }
}
