//! captured_index_repairs.py: bounded lifetime/index/loop hypotheses from comparable repair captures (`variants`).
//! Complete for every argument; a flow nested beyond `local_flow::MAX_DEPTH` is handed back (`ni`).
use super::call_lifetime_repairs::block_path;
use super::integer_repair_support::{edit, locals_for, view, Decl, View, IDENT};
use super::local_flow::{analyze_checked, Flow};
use super::pattern_repairs::{close, re, re_m, rstrip, slice, Edit};
use super::wave21a_util::*;
use super::wave3_m_util::fullmatch;
use super::cs;
use crate::pyre::Regex;

const FAMILIES: [&str; 5] = ["dead_index_scale", "dead_pointer_clear", "store_index_reuse", "constant_count_for", "split_mask_assignment"];
const WIDE: [&str; 5] = ["u32", "unsigned int", "s32", "int", "signed int"];

fn is_wide(t: &[char]) -> bool {
    WIDE.iter().any(|w| cs(w) == t)
}

/// `statement(part, node)`: only standalone braced expression statements.
fn statement(part: &View, start: usize, end: usize) -> bool {
    let clean = &part.clean;
    matches!(rstrip(&clean[..start]).last(), Some(';' | '{' | '}'))
        && rstrip(&clean[start..end]).last() == Some(&';')
        && re(r"\s*(?:return|break|continue)\b").match_at(&clean[start..end], 0).is_none()
}

fn outgoing_dead(flow: &Flow, successors: &std::collections::BTreeSet<usize>, variable: &[char]) -> bool {
    successors.iter().all(|&n| !flow.nodes[n].live.contains(variable))
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Result<Vec<(&'static str, Text)>, Bail> {
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    let clean = &part.clean;
    if re(r"\b(?:asm|__asm__|setjmp|longjmp|sigsetjmp|_setjmp)\b").search(clean, 0).is_some() {
        return Ok(vec![]);
    }
    let mut cm = clean.clone();
    cm.push('\n');
    cm.extend_from_slice(header);
    let macros: Vec<Text> = re_m(&format!(r"^\s*#\s*define\s+({IDENT})\b")).find_all(&cm).iter().map(|m| cm[m[2].unwrap()..m[3].unwrap()].to_vec()).collect();
    if macros.iter().any(|m| word_re(m).search(part.body(), 0).is_some()) || re(r"\b[A-Z][A-Z_0-9]+\s*\(").search(part.body(), 0).is_some() {
        return Ok(vec![]);
    }
    let mut out: Vec<(&'static str, Text)> = vec![];
    let flow = analyze_checked(source, name, None, false)?;
    if let Some(flow) = &flow {
        let wide: Vec<&Decl> = flow.locals.iter().filter(|d| is_wide(d.type_(&part))).collect();
        for node in &flow.nodes {
            if !statement(&part, node.start, node.end) {
                continue;
            }
            let text = &clean[node.start..node.end];
            for hit in re(&format!(r"\[\s*({IDENT})\s*\*\s*(2|4|8|16)\s*\]")).find_all(text) {
                let var = text[hit[2].unwrap()..hit[3].unwrap()].to_vec();
                let scale = text[hit[4].unwrap()..hit[5].unwrap()].to_vec();
                let decl = wide.iter().find(|d| d.name(&part) == var.as_slice() && (d.type_(&part) == cs("u32").as_slice() || d.type_(&part) == cs("unsigned int").as_slice()));
                let Some(decl) = decl else { continue };
                if decl.end > node.start || !outgoing_dead(flow, &node.successors, &var) || word_re(&var).find_all(text).len() != 1 {
                    continue;
                }
                let (a, b) = (node.start + hit[0].unwrap(), node.start + hit[1].unwrap());
                let mut r1: Text = cs("[(");
                r1.extend_from_slice(&var);
                r1.extend(cs(" *= "));
                r1.extend_from_slice(&scale);
                r1.extend(cs(")]"));
                out.push((FAMILIES[0], edit(source, &[(a, b, r1)])));
                let mut r2: Text = cs("[");
                r2.extend_from_slice(&var);
                r2.push(']');
                let mut r3: Text = var.clone();
                r3.extend(cs(" *= "));
                r3.extend_from_slice(&scale);
                r3.extend(cs(";\n"));
                out.push((FAMILIES[0], edit(source, &[(a, b, r2), (node.start, node.start, r3)])));
            }
            // Stage a plain indexed-store index in an already dead 32-bit local.
            if let Some(hit) = fullmatch(&[&cs(&format!(r"\s*({IDENT})\s*\[\s*({IDENT}\s*\[\s*\d+\s*\])\s*\]\s*=(?!=)([^;]+);\s*"))], 0, text) {
                let h2 = text[hit[4].unwrap()..hit[5].unwrap()].to_vec();
                let base_m = re(&format!(r"({IDENT})")).match_at(&h2, 0).unwrap();
                let base = h2[base_m[2].unwrap()..base_m[3].unwrap()].to_vec();
                let types: Vec<Text> = re(&format!(r"\b(int|s32|u32|unsigned\s+int)\s*\*\s*{}\b", esc(&base)))
                    .find_all(clean)
                    .iter()
                    .map(|m| clean[m[2].unwrap()..m[3].unwrap()].to_vec())
                    .collect();
                for decl in &wide {
                    let var = decl.name(&part).to_vec();
                    let scope = block_path(&part, decl.start);
                    if block_path(&part, node.start).starts_with(&scope)
                        && types.len() == 1
                        && decl.type_(&part) == types[0].as_slice()
                        && decl.end <= node.start
                        && flow.dead(&var, node.start)
                        && word_re(&var).search(text, 0).is_none()
                    {
                        let mut ins: Text = var.clone();
                        ins.extend(cs(" = "));
                        ins.extend_from_slice(&h2);
                        ins.extend(cs(";\n"));
                        out.push((FAMILIES[2], edit(source, &[(node.start + hit[4].unwrap(), node.start + hit[5].unwrap(), var.clone()), (node.start, node.start, ins)])));
                    }
                }
            }
            // Preserve the exact operator association and types.
            if let Some(hit) = fullmatch(&[&cs(&format!(r"\s*({IDENT})\s*=\s*({IDENT})\s*&\s*(-?\([^;]+\)|{IDENT})\s*;\s*"))], 0, text) {
                let g = |k: usize| text[hit[2 * k].unwrap()..hit[2 * k + 1].unwrap()].to_vec();
                let (var, first, rest) = (g(1), g(2), g(3));
                let decl = wide.iter().find(|d| d.name(&part) == var.as_slice());
                if let Some(decl) = decl {
                    if wide.iter().any(|d| d.name(&part) == first.as_slice() && d.type_(&part) == decl.type_(&part))
                        && decl.end <= node.start
                        && first != var
                        && word_re(&var).search(&rest, 0).is_none()
                        && fullmatch(&[&cs(r"[\w\s()&|^~+\-0-9]+")], 0, &rest).is_some()
                        && re(&format!(r"{IDENT}\s*\(")).search(&rest, 0).is_none()
                    {
                        let mut r: Text = var.clone();
                        r.extend(cs(" = "));
                        r.extend_from_slice(&first);
                        r.extend(cs(";\n"));
                        r.extend_from_slice(&var);
                        r.extend(cs(" = "));
                        r.extend_from_slice(&var);
                        r.extend(cs(" & "));
                        r.extend_from_slice(&rest);
                        r.push(';');
                        out.push((FAMILIES[4], edit(source, &[(node.start, node.end, r)])));
                    }
                }
            }
        }
    }
    // Scoped pointer handling: an unescaped, unqualified local pointer is cleared after a CFG-proven last use.
    let ptr_re: Regex = re(&format!(r"(?<=[;{{}}])\s*((?:s32|u32|int|char|void)\s*\*)\s*({IDENT})\s*(?:=[^;]+)?;"));
    let region = slice(clean, part.opening, part.end);
    let mut pointers: Vec<Decl> = vec![];
    for decl in ptr_re.find_all(region) {
        let Some(abs) = ptr_re.match_at(clean, part.opening + decl[0].unwrap()) else { continue };
        let var = region[decl[4].unwrap()..decl[5].unwrap()].to_vec();
        let v = esc(&var);
        if re(&format!(r"(?&)\s*(?:\(\s*)*{v}\b")).search(part.body(), 0).is_none()
            && re(&format!(r"\b(?:{IDENT}\s+)+\*?\s*{v}\s*(?=[;=,\[])")).find_all(part.body()).len() == 1
        {
            pointers.push(Decl { start: abs[0].unwrap(), end: abs[1].unwrap(), type_span: (abs[2].unwrap(), abs[3].unwrap()), name_span: (abs[4].unwrap(), abs[5].unwrap()) });
        }
    }
    if !pointers.is_empty() {
        if let Some(pf) = Flow::build(part.clone(), &pointers)? {
            for node in &pf.nodes {
                if !statement(&part, node.start, node.end) {
                    continue;
                }
                let text = &clean[node.start..node.end];
                for decl in &pointers {
                    let var = decl.name(&part).to_vec();
                    if decl.end <= node.start
                        && node.uses.contains(&var)
                        && outgoing_dead(&pf, &node.successors, &var)
                        && re(&format!(r"\b{}\s*=\s*0\b", esc(&var))).search(text, 0).is_none()
                    {
                        let mut r: Text = cs("\n");
                        r.extend_from_slice(&var);
                        r.extend(cs(" = 0;"));
                        out.push((FAMILIES[1], edit(source, &[(node.end, node.end, r)])));
                    }
                }
            }
        }
    }
    // Exact positive constant trip counts only.
    if flow.is_some() {
        let loop_re = re(&format!(r"(?<=[;{{}}])\s*({IDENT})\s*=\s*0\s*;\s*do\s*\{{"));
        let latch_tail = |v: &[char]| re(&format!(r"\s*while\s*\(\s*{}\s*<\s*([1-9][0-9]*)\s*\)\s*;", esc(v)));
        for hit in loop_re.find_all(region) {
            let start = part.opening + hit[0].unwrap();
            let opening = part.opening + hit[1].unwrap() - 1;
            let Some(end) = close(clean, opening, '{', '}') else { continue };
            let var = region[hit[2].unwrap()..hit[3].unwrap()].to_vec();
            let latch = latch_tail(&var).match_at(&clean[end..], 0);
            let body = slice(clean, opening + 1, end.saturating_sub(1));
            let v = esc(&var);
            let step = re(&format!(r"\b{v}\s*\+\+\s*;\s*$")).search(body, 0);
            let decl = locals_for(&part).into_iter().find(|d| d.name(&part) == var.as_slice() && is_wide(d.type_(&part)));
            let (Some(latch), Some(step), Some(_)) = (latch, step, decl) else { continue };
            let digits = &clean[end + latch[2].unwrap()..end + latch[3].unwrap()];
            if digits.len() > 5 || st(digits).parse::<u64>().unwrap() > 32767 {
                continue;
            }
            let inner = &body[..step[0].unwrap()];
            if re(&format!(r"\b(?:break|continue|goto|switch)\b|(?<!:)\b{IDENT}\s*:(?!:)")).search(inner, 0).is_some()
                || re(&format!(r"(?:\+\+|--)\s*{v}\b|\b{v}\s*(?:\+\+|--|[-+*/%&|^]?=)")).search(inner, 0).is_some()
            {
                continue;
            }
            let original_inner = slice(source, opening + 1, opening + 1 + step[0].unwrap());
            let mut r: Text = cs("\nfor (");
            r.extend_from_slice(&var);
            r.extend(cs(" = 0; "));
            r.extend_from_slice(&var);
            r.extend(cs(" < "));
            r.extend_from_slice(digits);
            r.extend(cs("; "));
            r.extend_from_slice(&var);
            r.extend(cs("++) {"));
            r.extend_from_slice(original_inner);
            r.push('}');
            out.push((FAMILIES[3], edit(source, &[(start, end + latch[1].unwrap(), r)])));
        }
    }
    let mut r = dedup(out);
    r.truncate(24);
    Ok(r)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::text;
    match name {
        "captured_index_repairs.variants" => Some(match variants(&text(a[0]), &text(a[1]), &text(a[2])) {
            Ok(r) => encode(&r),
            Err(_) => "ni".to_string(),
        }),
        _ => Some("ni".to_string()),
    }
}
