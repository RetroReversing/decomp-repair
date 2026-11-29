//! call_count_repairs.py: inline a real decrement/call/returned-count phase with its existing ANSI call contract
//! (`variants`). Complete for every argument; a flow nested beyond `local_flow::MAX_DEPTH` is handed back (`ni`).
use super::branch_call_support::{call, facts, local_expression, prototype};
use super::call_lifetime_repairs::block_path;
use super::csource::find;
use super::integer_abi::scalar;
use super::integer_repair_support::{edit, IDENT};
use super::local_flow::Node;
use super::pattern_repairs::{re, Edit};
use super::wave21a_util::*;
use super::wave3_m_util::{fullmatch, strip};
use super::cs;

const LIMIT: usize = 4;
const FAMILY: &str = "inline_call_count";
const MARKER: &str = "__repair_call_count";

/// `variants(source, name, header='', arch=None)`.
pub fn variants(source: &[char], name: &[char], header: &[char], arch: Option<&[char]>) -> Result<Vec<(&'static str, Text)>, Bail> {
    let Some(f) = facts(source, name, header, arch)? else { return Ok(vec![]) };
    let context = joined(header, source);
    let mut sh = header.to_vec();
    sh.extend_from_slice(source);
    if st(&sh).contains(MARKER) || re(r"\bp[0-7]\b").search(&context, 0).is_some() {
        return Ok(vec![]);
    }
    let (part, flow, scalars) = (&f.part, &f.flow, &f.scalars);
    let clean = &part.clean;
    let type_of = |n: &[char]| scalars.iter().find(|(k, _)| k == n).map(|(_, v)| v.clone());
    let mut groups: Vec<(Text, Vec<Vec<Edit>>)> = vec![];
    let mut nodes: Vec<&Node> = flow.nodes.iter().collect();
    nodes.sort_by_key(|n| n.start);
    let ptr_re = cs(&format!(r"{IDENT}\s*\*"));
    let fixed_re = cs(r"(?:0[xX][0-9a-fA-F]+|\d+)");
    let stmt_re = cs(&format!(r"({IDENT})\s*(?:=|\+=|-=)\s*(.+)"));
    for node in &nodes {
        let Some((assigned, callee, args)) = call(part, node) else { continue };
        if assigned.is_some() {
            continue;
        }
        let Some(proto) = prototype(&context, &callee, arch) else { continue };
        if proto.0 != cs("void") || proto.1.len() != args.len() {
            continue;
        }
        if proto.1.iter().any(|t| scalar(t, &context, arch, &[]).is_none() && fullmatch(&[&ptr_re], 0, t).is_none()) {
            continue;
        }
        if !args.iter().all(|a| local_expression(a, part, scalars, &context, arch, false)) {
            continue;
        }
        for (index, count) in args.iter().enumerate() {
            let Some(ctype) = type_of(count) else { continue };
            if scalar(&ctype, &context, arch, &[]) != Some((32, true)) {
                continue;
            }
            let cw = word_re(count);
            if args.iter().filter(|a| cw.search(a, 0).is_some()).count() != 1 {
                continue;
            }
            let node_path = block_path(part, node.start);
            let preceding: Vec<&&Node> = nodes.iter().filter(|n| n.end <= node.start && block_path(part, n.start) == node_path).collect();
            let from = preceding.len().saturating_sub(5);
            for previous in preceding[from..].iter().rev() {
                let text = &clean[previous.start..previous.end];
                if !boundary(clean, previous.start) {
                    continue;
                }
                let c = esc(count);
                let decrement = fullmatch(&[&cs(&format!(r"\s*(?:{c}\s*--|--\s*{c}|{c}\s*-=\s*1)\s*;"))], 0, text);
                let assignment = fullmatch(&[&cs(&format!(r"\s*{c}\s*=\s*({IDENT})\s*-\s*1\s*;"))], 0, text);
                if decrement.is_none() && assignment.is_none() {
                    continue;
                }
                let original: Text = match &assignment {
                    Some(m) => text[m[2].unwrap()..m[3].unwrap()].to_vec(),
                    None => count.clone(),
                };
                let Some(otype) = type_of(&original) else { continue };
                if scalar(&otype, &context, arch, &[]) != Some((32, true)) {
                    continue;
                }
                let between = &clean[previous.end.min(node.start)..node.start];
                let pair = re(&format!(r"\b(?:{c}|{})\b", esc(&original)));
                if pair.search(between, 0).is_some() {
                    continue;
                }
                if !strip(between).is_empty() {
                    let statements: Vec<&[char]> = between.split(|&ch| ch == ';').map(strip).filter(|s| !s.is_empty()).collect();
                    if statements.iter().any(|s| fullmatch(&[&stmt_re], 0, s).is_none()) {
                        continue;
                    }
                    if statements.iter().any(|s| {
                        let eq = s.iter().position(|&ch| ch == '=').unwrap();
                        !local_expression(&s[eq + 1..], part, scalars, &context, arch, true)
                    }) {
                        continue;
                    }
                    if statements.iter().any(|s| {
                        let eq = s.iter().position(|&ch| ch == '=').unwrap();
                        let mut lhs = strip(&s[..eq]);
                        while matches!(lhs.last(), Some('+' | '-')) {
                            lhs = &lhs[..lhs.len() - 1];
                        }
                        let lhs = strip(lhs);
                        type_of(lhs).is_none()
                    }) {
                        continue;
                    }
                }
                let mut types: Vec<Text> = proto.1.clone();
                types[index] = ctype.clone();
                let fixed: Vec<bool> = args.iter().map(|a| fullmatch(&[&fixed_re], 0, a).is_some()).collect();
                let parameters: Vec<Text> = types
                    .iter()
                    .enumerate()
                    .filter(|(i, _)| !fixed[*i])
                    .map(|(i, t)| {
                        let mut p = t.clone();
                        p.extend(cs(&format!(" p{i}")));
                        p
                    })
                    .collect();
                let actual: Vec<Text> = args.iter().enumerate().filter(|(i, _)| !fixed[*i]).map(|(i, a)| if i == index { original.clone() } else { a.clone() }).collect();
                let inner: Vec<Text> = args.iter().enumerate().map(|(i, a)| if fixed[i] { a.clone() } else { cs(&format!("p{i}")) }).collect();
                let mut helper: Text = cs("static __inline__ ");
                helper.extend_from_slice(&ctype);
                helper.extend(cs(&format!(" {MARKER}(")));
                helper.extend(parameters.join(&cs(", ")[..]));
                helper.extend(cs(&format!(") {{ p{index}--; ")));
                helper.extend_from_slice(&callee);
                helper.push('(');
                helper.extend(inner.join(&cs(", ")[..]));
                helper.extend(cs(&format!("); return p{index}; }}\n")));
                let mut replacement: Text = count.clone();
                replacement.extend(cs(&format!(" = {MARKER}(")));
                replacement.extend(actual.join(&cs(", ")[..]));
                replacement.extend(cs(");"));
                let group = vec![(previous.start, previous.end, vec![]), (node.start, node.end, replacement)];
                match groups.iter_mut().find(|(k, _)| *k == helper) {
                    Some(g) => g.1.push(group),
                    None => groups.push((helper, vec![group])),
                }
                break;
            }
        }
    }
    let mut result: Vec<(&'static str, Text)> = vec![];
    let start = find(source, name).ok_or(Bail)?.0;
    for (helper, changes) in &groups {
        let mut edits: Vec<Edit> = vec![(start, start, helper.clone())];
        edits.extend(changes.iter().flatten().cloned());
        result.push((FAMILY, edit(source, &edits)));
        if result.len() >= LIMIT {
            break;
        }
    }
    Ok(dedup(result))
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::text;
    match name {
        "call_count_repairs.variants" => {
            let arch = arch_of(a[3]);
            Some(match variants(&text(a[0]), &text(a[1]), &text(a[2]), arch.as_deref()) {
                Ok(r) => encode(&r),
                Err(_) => "ni".to_string(),
            })
        }
        _ => Some("ni".to_string()),
    }
}
