//! branch_pointer_repairs.py: selective branch pointer lifetimes and bounded declaration bridges. Complete. Every public
//! function answers `ni` where Python raises, and where `local_flow` nests deeper than it follows (`TooDeep`).
use super::allocation_repairs;
use super::branch_layout_repairs::{controls, terminal_case};
use super::call_lifetime_repairs::block_path;
use super::integer_repair_support::{edit, locals_for, refs, split_args, view, Decl, IDENT};
use super::local_flow;
use super::pattern_repairs::{close, close_paren, group, re, re_m, rstrip, slice, span};
use super::pointer_pair_repairs::{context, initialized, Macros};
use super::wave3_m_util::{fullmatch, strip};
use super::{cs, escape};
use crate::scan::py_isspace;
use std::collections::{BTreeMap, BTreeSet};

type Text = Vec<char>;
type R<T> = Result<T, ()>;

const F_LIFETIMES: &str = "branch_pointer_lifetimes";
const F_DECLARATIONS: &str = "branch_pointer_declarations";
const LIMIT: usize = 66;

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn blank_only(t: &[char]) -> bool {
    t.iter().all(|&c| py_isspace(c))
}

fn flow_of(source: &[char], name: &[char], declarations: Option<&[Decl]>) -> R<Option<local_flow::Flow>> {
    local_flow::analyze_checked(source, name, declarations, false).map_err(|_| ())
}

/// `expand_statements(source, name, header='')`: inline bounded statement macros whose arguments are free of side
/// effects. `Ok(None)`: Python answers None; `Err`: Python raises.
pub fn expand_statements(source: &[char], name: &[char], header: &[char]) -> R<Option<Text>> {
    let mut definitions: Vec<(Text, (Vec<Text>, Text))> = vec![];
    let mut joined = header.to_vec();
    joined.push('\n');
    joined.extend_from_slice(source);
    // re.sub(r'\\\n', ' ', ...)
    let mut text: Text = vec![];
    let mut i = 0;
    while i < joined.len() {
        if joined[i] == '\\' && joined.get(i + 1) == Some(&'\n') {
            text.push(' ');
            i += 2;
        } else {
            text.push(joined[i]);
            i += 1;
        }
    }
    let define = re_m(&format!(r"^\s*#\s*define\s+({IDENT})\(([^)]*)\)[ \t]+([^\n]+)"));
    for m in define.find_all(&text) {
        let params: Vec<Text> = group(&text, &m, 2).split(|&c| c == ',').map(|x| strip(x).to_vec()).collect();
        let ident_full = cs(IDENT);
        if !params.iter().all(|x| fullmatch(&[&ident_full], 0, x).is_some()) {
            continue;
        }
        let mut uniq: Vec<&Text> = vec![];
        for p in &params {
            if !uniq.contains(&p) { uniq.push(p); }
        }
        if uniq.len() != params.len() { continue; }
        let body = strip(group(&text, &m, 3)).to_vec();
        if body.last() != Some(&';') || body.iter().any(|&c| c == '"' || c == '\'') || contains(&body, "/*") || contains(&body, "//")
            || re(r"[#{}]|\b(?:if|for|while|do|goto|return|break|continue|volatile)\b").search(&body, 0).is_some()
        {
            continue;
        }
        let key = group(&text, &m, 1).to_vec();
        if let Some(e) = definitions.iter_mut().find(|e| e.0 == key) { e.1 = (params, body) } else { definitions.push((key, (params, body))) }
    }
    let mut source = source.to_vec();
    let call = re(&format!(r"\b({IDENT})\s*\("));
    let ident = re(IDENT);
    for _ in 0..64 {
        let Some(part) = view(&source, name) else { return Ok(None) };
        let mut changed = false;
        for hit in call.find_all(part.body()) {
            let callee = group(part.body(), &hit, 1).to_vec();
            let Some(def) = definitions.iter().find(|e| e.0 == callee) else { continue };
            let start = part.opening + 1 + hit[0].unwrap();
            let opening = part.opening + hit[1].unwrap();
            let prefix = rstrip(&part.clean[part.opening + 1..start]);
            if let Some(&l) = prefix.last() {
                if !";{}".contains(l) { continue; }
            }
            let end = close_paren(&part.clean, opening).filter(|&e| e != 0);
            let Some(end) = end else { return Ok(None) };
            let inner = &part.clean[opening + 1..end - 1];
            let args: Vec<Text> = split_args(inner).iter().map(|&(a, b)| strip(&inner[a..b]).to_vec()).collect();
            let (params, body) = &def.1;
            let bad = re(&format!(r"[=;{{}}#]|\+\+|--|\b{IDENT}\s*\("));
            if args.len() != params.len() || args.iter().any(|a| bad.search(a, 0).is_some()) { return Ok(None); }
            let mut replacement: Text = vec![];
            let mut last = 0;
            for m in ident.find_all(body) {
                let (s, e) = span(&m, 0);
                replacement.extend_from_slice(&body[last..s]);
                let word = &body[s..e];
                // dict(zip(params, args)): a repeated parameter keeps its last argument (params are unique here)
                match params.iter().position(|p| p == word) {
                    Some(k) => replacement.extend_from_slice(&args[k]),
                    None => replacement.extend_from_slice(word),
                }
                last = e;
            }
            replacement.extend_from_slice(&body[last..]);
            source = edit(&source, &[(start, end, replacement)]);
            changed = true;
            break;
        }
        if !changed { return Ok(Some(source)); }
    }
    Ok(None)
}

fn contains(t: &[char], needle: &str) -> bool {
    let n = cs(needle);
    t.windows(n.len()).any(|w| w == &n[..])
}

/// `distribute(source, name)`: a void terminal suffix after a top-level switch, copied into each straight-line leaf.
pub fn distribute(source: &[char], name: &[char]) -> R<Option<Text>> {
    let Some(mut part) = view(source, name) else { return Ok(None) };
    let sig = re(&format!(r"\bvoid\s+{}\s*\([^;{{}}]*\)\s*$", esc(name)));
    if sig.search(&part.clean[..part.opening], 0).is_none() { return Ok(None); }
    part.end = rstrip(&part.clean[..part.end]).len();
    if re(r"\b(?:goto|for|while|do|asm|__asm__|volatile)\b").search(part.body(), 0).is_some() { return Ok(None); }
    let mut switches: Vec<(usize, usize, usize)> = vec![];
    for hit in re(r"\bswitch\s*\(").find_all(part.body()) {
        let start = part.opening + 1 + hit[0].unwrap();
        if block_path(&part, start) != vec![part.opening] { continue; }
        let end = close_paren(&part.clean, part.opening + hit[1].unwrap()).filter(|&e| e != 0);
        let arm = match end { Some(e) => re(r"\s*\{").match_at(&part.clean[e..], 0), None => None };
        let (Some(end), Some(arm)) = (end, arm) else { continue };
        let opening = end + arm[1].unwrap() - 1;
        if let Some(ending) = close(&part.clean, opening, '{', '}').filter(|&e| e != 0) {
            switches.push((start, opening, ending));
        }
    }
    if switches.len() != 1 { return Ok(None); }
    let (_, opening, ending) = switches[0];
    let clean = &part.clean;
    let interior = &clean[opening + 1..ending - 1];
    let declaration = re(&format!(
        r"(?:^|[;{{}}])\s*(?:(?:const|volatile|unsigned|signed|struct)\s+)*{IDENT}(?:\s+|\s*\*+\s*){IDENT}\s*(?:[;=,\[])"
    ));
    if declaration.search(interior, 0).is_some() || re(r"\b(?:typedef|struct|union)\b").search(interior, 0).is_some() { return Ok(None); }
    let suffix = &clean[ending..part.end - 1];
    if blank_only(suffix) || re(r"[{}]|\b(?:return|if|switch|case|break|continue)\b").search(suffix, 0).is_some() { return Ok(None); }
    let semis = suffix.iter().filter(|&&c| c == ';').count();
    if !(1..=6).contains(&semis) { return Ok(None); }
    let mut labels: Vec<(usize, usize, bool)> = vec![];
    for m in re(r"\b(?:case\s+[^:;{}]+|default)\s*:").find_all(interior) {
        if block_path(&part, opening + 1 + m[0].unwrap()) == vec![part.opening, opening] {
            let is_default = interior[m[0].unwrap()..].starts_with(&cs("default"));
            labels.push((m[0].unwrap(), m[1].unwrap(), is_default));
        }
    }
    if labels.is_empty() || !labels.iter().any(|l| l.2) { return Ok(None); }
    for (i, label) in labels.iter().enumerate() {
        let a = opening + 1 + label.1;
        let b = if i + 1 < labels.len() { opening + 1 + labels[i + 1].0 } else { ending - 1 };
        if !terminal_case(&clean[a..b]) { return Ok(None); }
    }
    let scopes = controls(&part);
    let mut leaves: Vec<usize> = vec![];
    for (&right, (left, kind)) in scopes.iter() {
        let left = *left;
        if (kind != "if" && kind != "else") || !(opening < left && left < right && right < ending) { continue; }
        let body = &clean[left + 1..right];
        if re(r"[{}]|\b(?:return|break|continue|case|default)\b").search(body, 0).is_some() { continue; }
        if blank_only(body) || rstrip(body).last() != Some(&';') { continue; }
        leaves.push(right);
    }
    let Some(flow) = flow_of(source, name, None)? else { return Ok(None) };
    let fc = &flow.part.clean;
    let entry = flow
        .nodes
        .iter()
        .enumerate()
        .filter(|(_, n)| n.start >= ending && !blank_only(&fc[n.start..n.end]))
        .min_by_key(|(_, n)| n.start)
        .map(|(i, _)| i);
    let Some(entry) = entry else { return Ok(None) };
    let mut parents: Vec<Vec<usize>> = vec![vec![]; flow.nodes.len()];
    for (i, node) in flow.nodes.iter().enumerate() {
        for &j in &node.successors { parents[j].push(i); }
    }
    let predecessors = parents[entry].clone();
    if predecessors.is_empty() { return Ok(None); }
    let mut covered: Vec<usize> = vec![];
    for index in predecessors {
        let node = &flow.nodes[index];
        if strip(&fc[node.start..node.end]) != cs("break;").as_slice() { return Ok(None); }
        for &prior in &parents[index] {
            let n = &flow.nodes[prior];
            let closing = leaves.iter().copied().find(|&r| n.end <= r && blank_only(&fc[n.end..r]));
            let Some(closing) = closing else { return Ok(None) };
            if !covered.contains(&closing) { covered.push(closing); }
        }
    }
    if !(2..=12).contains(&covered.len()) { return Ok(None); }
    covered.sort();
    let tail = &source[ending..part.end - 1];
    let mut edits: Vec<(usize, usize, Text)> = vec![(ending, part.end - 1, vec![])];
    edits.extend(covered.iter().map(|&p| (p, p, tail.to_vec())));
    Ok(Some(edit(source, &edits)))
}

fn has_unsafe_macro(body: &[char], macros: &Macros) -> bool {
    let bodies: BTreeMap<&[char], &[char]> = macros.iter()
        .map(|(name, _, body)| (name.as_slice(), body.as_slice()))
        .collect();
    let hazard = re(r"\b(?:goto|case|default)\b|(?<!&)&(?!&)");
    let identifier = re(IDENT);
    let mut todo = vec![body];
    let mut seen = BTreeSet::new();
    while let Some(text) = todo.pop() {
        for m in identifier.find_all(text) {
            let name = group(text, &m, 0);
            if let Some(&expansion) = bodies.get(name) {
                if seen.insert(name) {
                    if hazard.search(expansion, 0).is_some() {
                        return true;
                    }
                    todo.push(expansion);
                }
            }
        }
    }
    false
}

/// `localize(source, name, header='')`.
pub fn localize(source: &[char], name: &[char], header: &[char]) -> R<Vec<Text>> {
    let Some((part, ds, macros)) = context(source, name, header, false) else { return Ok(vec![]) };
    if re(r"\bgoto\b|#").search(part.body(), 0).is_some() || has_unsafe_macro(part.body(), &macros) {
        return Ok(vec![]);
    }
    let scopes = controls(&part);
    let mut options: Vec<(Decl, Vec<(usize, usize)>)> = vec![];
    'decls: for decl in &ds {
        let variable = decl.name(&part).to_vec();
        let hits = refs(&part, decl);
        let spelling = esc(&variable);
        let word = re(&format!(r"\b{spelling}\b"));
        if word.find_all(part.body()).len() != hits.len() + 1 {
            continue;
        }
        let flow = flow_of(source, name, Some(std::slice::from_ref(decl)))?;
        let Some(flow) = flow else { continue };
        if hits.is_empty() || !initialized(&flow, &variable) { continue; }
        let mut groups: Vec<((usize, usize), usize)> = vec![];
        for &(hs, _) in &hits {
            let mut best: Option<(usize, usize)> = None;
            for (&b, (a, kind)) in scopes.iter() {
                if (kind == "if" || kind == "else") && *a < hs && hs < b && best.is_none_or(|x| *a > x.0) {
                    best = Some((*a, b));
                }
            }
            let Some(key) = best else { continue 'decls };
            if let Some(g) = groups.iter_mut().find(|g| g.0 == key) { g.1 += 1 } else { groups.push((key, 1)) }
        }
        if !(2..=12).contains(&groups.len()) { continue; }
        let mut spans: Vec<(usize, usize)> = groups.iter().map(|g| g.0).collect();
        spans.sort();
        if spans.windows(2).any(|w| w[0].1 >= w[1].0) { continue; }
        // Every new local starts indeterminate. An earlier sibling's definition
        // cannot initialize it, and case dispatch can skip the first statement.
        let definition = re(&format!(r"{spelling}\s*=(?!=)([^;{{}}]+);"));
        let straight_line = re(r"(?:[^;{}]+;)*\s*\Z");
        let control = re(r"\b(?:if|else|while|for|do|switch|case|default)\b");
        let case_label = re(r"\b(?:case|default)\b");
        if !spans.iter().all(|&(start, end)| {
            let first = hits.iter().find(|&&(pos, _)| start < pos && pos < end).unwrap().0;
            let prefix = &part.clean[start + 1..first];
            let tail = &part.clean[first..end];
            case_label.search(&part.clean[start + 1..end], 0).is_none()
                && control.search(prefix, 0).is_none()
                && straight_line.match_at(prefix, 0).is_some()
                && definition.match_at(tail, 0).is_some_and(|m| {
                    word.search(group(tail, &m, 1), 0).is_none()
                })
        }) {
            continue;
        }
        options.push((decl.clone(), spans));
    }
    let top: Vec<&(Decl, Vec<(usize, usize)>)> = options.iter().take(3).collect();
    let mut selections: Vec<Vec<&(Decl, Vec<(usize, usize)>)>> = top.iter().map(|x| vec![*x]).collect();
    for i in 0..top.len() {
        for j in i + 1..top.len() { selections.push(vec![top[i], top[j]]); }
    }
    if options.len() > 2 && options.len() <= 3 { selections.push(options.iter().collect()); }
    let mut result: Vec<Text> = vec![];
    for chosen in selections {
        let mut edits: Vec<(usize, usize, Text)> = vec![];
        for (decl, spans) in chosen {
            edits.push((decl.start, decl.end, vec![]));
            for &(a, _) in spans {
                let mut t = vec!['\n'];
                t.extend_from_slice(&source[decl.start..decl.end]);
                t.push('\n');
                edits.push((a + 1, a + 1, t));
            }
        }
        let t = edit(source, &edits);
        if !result.contains(&t) { result.push(t); }
    }
    Ok(result)
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> R<Vec<(String, Text)>> {
    let Some(expanded) = expand_statements(source, name, header)? else { return Ok(vec![]) };
    let mut parents = vec![expanded.clone()];
    if let Some(d) = distribute(&expanded, name)? {
        if !d.is_empty() { parents.push(d); }
    }
    let mut singles: Vec<(String, Text)> = vec![];
    for parent in &parents {
        for s in localize(parent, name, header)? { singles.push((F_LIFETIMES.to_string(), s)); }
    }
    let mut out = singles.clone();
    let mut pools: Vec<Vec<(String, Text)>> = vec![];
    for (_, parent) in singles.iter().take(3) {
        let part = view(parent, name).ok_or(())?;
        let ds: Vec<Decl> = locals_for(&part).into_iter().filter(|d| block_path(&part, d.start) == vec![part.opening]).collect();
        let mut pool: Vec<(String, Text)> = vec![];
        let first: Vec<&Decl> = ds.iter().take(10).collect();
        for i in 0..first.len() {
            for j in i + 1..first.len() {
                let (a, b) = (first[i], first[j]);
                if a.type_(&part) != b.type_(&part) { continue; }
                let mut cursor = a.end;
                let mut valid = true;
                for d in ds.iter().filter(|d| a.end <= d.start && d.start < b.start) {
                    if !blank_only(slice(&part.clean, cursor, d.start)) { valid = false; break; }
                    cursor = d.end;
                }
                if !valid || !blank_only(slice(&part.clean, cursor, b.start)) { continue; }
                pool.push((F_DECLARATIONS.to_string(), edit(parent, &[
                    (a.start, a.end, parent[b.start..b.end].to_vec()),
                    (b.start, b.end, parent[a.start..a.end].to_vec()),
                ])));
            }
        }
        for s in allocation_repairs::declaration_orders(parent, name, header).into_iter().take(2) {
            pool.push((F_DECLARATIONS.to_string(), s));
        }
        pool.truncate(21);
        pools.push(pool);
    }
    let rows = pools.iter().map(|p| p.len()).max().unwrap_or(0);
    for r in 0..rows {
        for p in &pools {
            if let Some(item) = p.get(r) { out.push(item.clone()); }
        }
    }
    let mut uniq: Vec<(String, Text)> = vec![];
    for c in out {
        if !uniq.contains(&c) { uniq.push(c); }
    }
    uniq.truncate(LIMIT);
    Ok(uniq)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "branch_pointer_repairs.variants" => Some(match variants(&text(a[0]), &text(a[1]), &text(a[2])) {
            Ok(r) => list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
            Err(()) => "ni".into(),
        }),
        "branch_pointer_repairs.expand_statements" => Some(match expand_statements(&text(a[0]), &text(a[1]), &text(a[2])) {
            Ok(r) => opt(r, |t| s(&t)),
            Err(()) => "ni".into(),
        }),
        "branch_pointer_repairs.distribute" => Some(match distribute(&text(a[0]), &text(a[1])) {
            Ok(r) => opt(r, |t| s(&t)),
            Err(()) => "ni".into(),
        }),
        "branch_pointer_repairs.localize" => Some(match localize(&text(a[0]), &text(a[1]), &text(a[2])) {
            Ok(r) => list(&r, |t| s(t)),
            Err(()) => "ni".into(),
        }),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_a_pointer_shared_across_a_goto_join() {
        let source = cs("void f(int flag, int *left, int *right) {
    int *p;
    if (flag) {
        p = left;
join:
        use(*p);
    } else {
        p = right;
        goto join;
    }
}");
        assert!(localize(&source, &cs("f"), &[]).unwrap().is_empty());
    }

    #[test]
    fn keeps_a_pointer_live_across_consecutive_branches() {
        let source = cs("void f(int flag, int *left, int *right) {
    int *p;
    if (flag) {
        p = left;
    } else {
        p = right;
    }
    if (*left) {
        use(*p);
    }
}");
        assert!(localize(&source, &cs("f"), &[]).unwrap().is_empty());
    }

    #[test]
    fn keeps_pointer_storage_when_a_nested_macro_exposes_its_address() {
        let source = cs("#define ADDRESS(x) save(&(x))
#define ESCAPE(x) ADDRESS(x)
void f(int flag, int *left, int *right) {
    int *p;
    if (flag) {
        p = left;
        ESCAPE(p);
    } else {
        p = right;
        ESCAPE(p);
    }
}");
        assert!(localize(&source, &cs("f"), &[]).unwrap().is_empty());
    }

    #[test]
    fn splits_pointer_branches_with_independent_definitions() {
        let source = cs("void f(int flag, int *left, int *right) {
    int *p;
    if (flag) {
        flag = 0;
        p = left;
        use(*p);
    } else {
        p = right;
        use(*p);
    }
}");
        let children = localize(&source, &cs("f"), &[]).unwrap();
        assert_eq!(children.len(), 1);
        let child: String = children[0].iter().collect();
        assert_eq!(child.matches("int *p;").count(), 2);
        assert!(child.contains("if (flag) {\nint *p;"));
        assert!(child.contains("else {\nint *p;"));
    }
}
