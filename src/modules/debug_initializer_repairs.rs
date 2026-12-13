//! debug_initializer_repairs.py: debug-line grouping and repeated float-literal staging, without reordering existing effects.
//! Public: [`variants`]`(source, name, flags, header)`. Complete; a flow nested beyond `local_flow::MAX_DEPTH` is handed
//! back (`ni`).
use super::call_lifetime_repairs::block_path;
use super::integer_repair_support::{edit, locals_for, view, IDENT};
use super::local_flow::analyze_checked;
use super::pattern_repairs::{finditer, group, re, re_m, slice};
use super::pointer_pair_repairs::{declarations, qualified_types};
use super::wave21a_util::{dedup, encode, esc, joined, Bail};
use super::wave24a_util::fullmatch;
use super::{cs, wave21a_util::Text};
use std::collections::{BTreeMap, BTreeSet};

pub const FAMILIES: [&str; 2] = ["debug_initialization_group", "debug_constant_initialization"];
const LIMIT: usize = 16;
const FLOAT: &str = r"(?<![\w.])(?:[0-9]+\.[0-9]*(?:[eE][+-]?[0-9]+)?|[0-9]+[eE][+-]?[0-9]+)[fF]\b";

fn idents(t: &[char]) -> BTreeSet<Text> {
    re(IDENT).find_all(t).iter().map(|m| t[m[0].unwrap()..m[1].unwrap()].to_vec()).collect()
}

pub fn variants(source: &[char], name: &[char], flags: &[Text], header: &[char]) -> Result<Vec<(&'static str, Text)>, Bail> {
    let debug: Vec<&Text> = flags.iter().filter(|f| **f == cs("-g") || fullmatch(r"-g[0-3]", f).is_some()).collect();
    if debug.is_empty() || *debug[debug.len() - 1] == cs("-g0") {
        return Ok(vec![]);
    }
    let mut both = source.to_vec();
    both.push('\n');
    both.extend_from_slice(header);
    if re(r"__LINE__").search(&both, 0).is_some() || re_m(r"\\\n|^\s*#\s*line\b").search(source, 0).is_some() {
        return Ok(vec![]);
    }
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    let Some(flow) = analyze_checked(source, name, None, false)? else { return Ok(vec![]) };
    let macros: BTreeSet<Text> = finditer(&re_m(r"^\s*#\s*define\s+(\w+)"), &both, 0, both.len()).iter().map(|m| group(&both, m, 1).to_vec()).collect();
    let mut assignments: Vec<(usize, usize)> = vec![];
    for n in &flow.nodes {
        if fullmatch(&format!(r"\s*{IDENT}\s*=(?!=)[^;{{}}]+;\s*"), slice(&part.clean, n.start, n.end)).is_some() {
            assignments.push((n.start, n.end));
        }
    }
    assignments.sort_by_key(|x| x.0);
    let mut groups: Vec<Vec<(usize, usize)>> = vec![];
    for (i, node) in assignments.iter().enumerate() {
        let mut group_: Vec<(usize, usize)> = vec![*node];
        for other in assignments.iter().skip(i + 1).take(3) {
            let last = group_[group_.len() - 1];
            if !slice(&part.clean, last.1, other.0).iter().all(|&c| crate::scan::py_isspace(c))
                || block_path(&part, node.0) != block_path(&part, other.0)
            {
                break;
            }
            group_.push(*other);
        }
        if group_.len() >= 2 {
            groups.push(group_);
        }
    }
    let mut declared: Vec<(Text, Text, usize)> = declarations(&part, false).iter().map(|d| (d.name(&part).to_vec(), d.type_(&part).to_vec(), d.end)).collect();
    for d in locals_for(&part) {
        if block_path(&part, d.start) == vec![part.opening] {
            declared.push((d.name(&part).to_vec(), d.type_(&part).to_vec(), d.end));
        }
    }
    let inner = slice(&part.clean, part.opening + 1, part.end.saturating_sub(1));
    let float_decls = finditer(&re(&format!(r"\b(float|double|f32|f64)\s+({IDENT})\s*;")), inner, 0, inner.len());
    let qualified = qualified_types(&joined(header, source));
    let mut private: BTreeMap<Text, usize> = BTreeMap::new();
    for (n, t, end) in &declared {
        if idents(t).intersection(&qualified).next().is_none() {
            private.insert(n.clone(), *end);
        }
    }
    for decl in &float_decls {
        let v = group(inner, decl, 2).to_vec();
        let ty = group(inner, decl, 1).to_vec();
        let same = float_decls.iter().filter(|d| group(inner, d, 2) == v.as_slice()).count();
        if !qualified.contains(&ty) && same == 1 && block_path(&part, part.opening + 1 + decl[0].unwrap()) == vec![part.opening] {
            private.insert(v, part.opening + 1 + decl[1].unwrap());
        }
    }
    let body = part.body();
    private.retain(|v, _| re(&format!(r"(?&)\s*\(*\s*{}\b", esc(v))).search(body, 0).is_none());
    let float = re(FLOAT);
    let mut literals: Vec<Text> = vec![];
    for m in float.find_all(body) {
        let t = body[m[0].unwrap()..m[1].unwrap()].to_vec();
        if !literals.contains(&t) {
            literals.push(t);
        }
    }
    let literals: Vec<Text> = literals
        .into_iter()
        .filter(|lit| float.find_all(body).iter().filter(|m| body[m[0].unwrap()..m[1].unwrap()] == lit[..]).count() >= 2)
        .take(3)
        .collect();
    let mut result: Vec<(&'static str, Text)> = vec![];
    let ws_nl = re(r"\s*\n\s*");
    let join_lines = |t: &[char]| -> Text { super::csource::sub(&ws_nl, t, &cs(" ")) };
    let allowed_types: BTreeSet<Text> = ["char", "float", "double", "f32", "f64", "u8", "u16", "u32", "s8", "s16", "s32"].iter().map(|x| cs(x)).collect();
    for grp in groups.iter().take(4) {
        let (start, end) = (grp[0].0, grp[grp.len() - 1].1);
        let original = slice(source, start, end).to_vec();
        let clean = slice(&part.clean, start, end);
        let has = |needle: &str| super::pattern_repairs::contains(&original, needle);
        if has("//") || has("/*") || idents(clean).intersection(&macros).next().is_some() || re(&format!(r"\b{IDENT}\s*\(")).search(clean, 0).is_some() {
            continue;
        }
        let joined_text = join_lines(&original);
        let mut orders: Vec<Text> = vec![joined_text];
        let assign_re = format!(r"\s*({IDENT})\s*=(?!=)([^;]+);\s*");
        let texts: Vec<Text> = grp.iter().map(|n| slice(&part.clean, n.0, n.1).to_vec()).collect();
        let ags: Vec<Vec<Option<usize>>> = texts.iter().map(|t| fullmatch(&assign_re, t).ok_or(Bail)).collect::<Result<_, _>>()?;
        let names: Vec<Text> = ags.iter().zip(&texts).map(|(m, t)| group(t, m, 1).to_vec()).collect();
        let rhs: Vec<Text> = ags.iter().zip(&texts).map(|(m, t)| group(t, m, 2).to_vec()).collect();
        let tail_names: BTreeSet<Text> = names[1..].iter().cloned().collect();
        let mut allowed: BTreeSet<Text> = private.keys().cloned().collect();
        allowed.extend(allowed_types.iter().cloned());
        let tails_pure = rhs[1..].iter().all(|m| {
            fullmatch(&format!(r"\s*(?&)\s*{IDENT}\s*"), m).is_some()
                || (idents(m).is_subset(&allowed) && re(r"->|\[|(?<!\w)\*\s*\(").search(m, 0).is_none())
        });
        let distinct: BTreeSet<&Text> = names.iter().collect();
        if distinct.len() == names.len()
            && names.iter().all(|v| private.get(v).is_some_and(|&p| p <= start))
            && tails_pure
            && idents(&rhs[0]).intersection(&tail_names).next().is_none()
            && !rhs[1..].iter().any(|m| idents(m).contains(&names[0]))
            && re(r"\bvolatile\b").search(source, 0).is_none()
        {
            let mut rotated: Text = vec![];
            let mut ordered: Vec<(usize, usize)> = grp[1..].to_vec();
            ordered.push(grp[0]);
            for (k, n) in ordered.iter().enumerate() {
                if k > 0 {
                    rotated.push(' ');
                }
                rotated.extend(join_lines(slice(source, n.0, n.1)));
            }
            orders.push(rotated);
        }
        for order in &orders {
            if *order != original {
                result.push((FAMILIES[0], edit(source, &[(start, end, order.clone())])));
            }
        }
        if block_path(&part, start) != vec![part.opening] {
            continue;
        }
        let fresh = "__repair_float_constant";
        if re(&format!(r"\b{fresh}\b")).search(&both, 0).is_some() {
            continue;
        }
        for literal in &literals {
            let uses: Vec<(usize, usize)> = finditer(&float, &part.clean, part.opening + 1, part.end)
                .iter()
                .map(|m| (m[0].unwrap(), m[1].unwrap()))
                .filter(|&(a, b)| part.clean[a..b] == literal[..])
                .collect();
            if uses.iter().any(|&(a, _)| a < end) {
                continue;
            }
            let mut edits = vec![(part.opening + 1, part.opening + 1, cs(&format!(" float {fresh}; ")))];
            edits.extend(uses.iter().map(|&(a, b)| (a, b, cs(fresh))));
            for order in &orders {
                let mut all = edits.clone();
                let mut t = cs(&format!("{fresh} = "));
                t.extend_from_slice(literal);
                t.extend(cs("; "));
                t.extend_from_slice(order);
                all.push((start, end, t));
                result.push((FAMILIES[1], edit(source, &all)));
            }
        }
    }
    let mut out = dedup(result);
    out.truncate(LIMIT);
    Ok(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{items, text};
    match name {
        "debug_initializer_repairs.variants" => {
            if a.len() < 2 || a.len() > 4 || a[0] == "none" || a[1] == "none" {
                return Some("ni".into());
            }
            let flags: Vec<Text> = if a.len() >= 3 {
                if !a[2].starts_with('[') {
                    return Some("ni".into());
                }
                let mut v = vec![];
                for i in items(a[2]) {
                    if i == "none" || i.starts_with('[') {
                        return Some("ni".into());
                    }
                    v.push(text(i));
                }
                v
            } else {
                vec![]
            };
            if a.len() == 4 && a[3] == "none" {
                return Some("ni".into());
            }
            let header = if a.len() == 4 { text(a[3]) } else { vec![] };
            Some(match variants(&text(a[0]), &text(a[1]), &flags, &header) {
                Ok(r) => encode(&r),
                Err(_) => "ni".into(),
            })
        }
        _ => None,
    }
}
