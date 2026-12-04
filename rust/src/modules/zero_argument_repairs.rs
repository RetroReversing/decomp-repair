//! zero_argument_repairs.py: known empty `void(void)` calls and unchanged incoming-parameter copies.
//! Public (Python names): [`variants`]`(source, name, header, callees) -> Result<Vec<(family, text)>, Bail>`, [`aliases`],
//! [`conditional_at`], [`parameters`], [`stable`], [`shadowed`], [`erase_span`], and the families [`CALL`], [`ALIAS`], [`COMBINED`].
//! `Err(Bail)` (answered `ni`): a flow nested beyond `local_flow::MAX_DEPTH`.
use super::allocator_call_guards::dominators;
use super::call_lifetime_repairs::block_path;
use super::csource::{blank, find, strip, sub};
use super::integer_repair_support::{calls, edit, locals_for, refs, split_args, view, Decl, View, IDENT, NUMBER};
use super::local_flow::analyze_checked;
use super::matched_prototype_repairs::{scalar, type_pattern, SPELLINGS};
use super::pattern_repairs::{finditer, group, re, re_m, rstrip};
use super::wave21a_util::{dedup, encode, esc, st, Bail, Text};
use super::wave24a_util::fullmatch;
use super::cs;
use crate::scan::py_isspace;
use std::collections::BTreeSet;

pub const CALL: &str = "matched_zero_argument_call";
pub const ALIAS: &str = "incoming_parameter_alias";
pub const COMBINED: &str = "zero_argument_parameter_alias";
pub const LIMIT: usize = 12;

fn type_words() -> BTreeSet<Text> {
    let mut out: BTreeSet<Text> = BTreeSet::new();
    for (spelling, _) in SPELLINGS.iter() {
        for w in spelling.split(' ') {
            out.insert(cs(w));
        }
    }
    for w in ["void", "const", "volatile", "register", "static", "extern", "inline"] {
        out.insert(cs(w));
    }
    out
}

/// `conditional_at(text, pos)`: `pos` lies inside an open `#if`.
pub fn conditional_at(text: &[char], pos: usize) -> bool {
    let t = &text[..pos.min(text.len())];
    let mut depth = 0i64;
    for m in finditer(&re_m(r"^\s*#\s*(if|ifdef|ifndef|endif)\b"), t, 0, t.len()) {
        depth += if group(t, &m, 1) == cs("endif").as_slice() { -1 } else { 1 };
    }
    depth != 0
}

/// `parameters(part, name, context)`: parameter name to its canonical scalar spelling; empty when unreadable or duplicated.
pub fn parameters(part: &View, name: &[char], context: &[char]) -> Vec<(Text, &'static str)> {
    let head = &part.clean[..(part.opening + 1).min(part.clean.len())];
    let Some(sig) = re(&format!(r"\b{}\s*\(([^{{}};()]*)\)\s*{{\s*$", esc(name))).search(head, 0) else { return vec![] };
    let params = group(head, &sig, 1);
    let ty = type_pattern();
    let mut result: Vec<(Text, &'static str)> = vec![];
    for (a, b) in split_args(params) {
        if let Some(s) = scalar(&ty, &params[a..b], context, true) {
            let n = s.name.clone().unwrap();
            if result.iter().any(|r| r.0 == n) {
                return vec![];
            }
            result.push((n, s.spelling));
        }
    }
    result
}

fn trailing_member(prefix: &[char]) -> bool {
    let t = rstrip(prefix);
    t.last() == Some(&'.') || (t.len() >= 2 && t[t.len() - 2..] == ['-', '>'])
}

fn trailing_step(prefix: &[char]) -> bool {
    let mut e = prefix.len();
    while e > 0 && (py_isspace(prefix[e - 1]) || prefix[e - 1] == '(') {
        e -= 1;
    }
    e >= 2 && (prefix[e - 2..e] == ['+', '+'] || prefix[e - 2..e] == ['-', '-'])
}

/// `stable(part, variable, assignment=None)`: no escapes, shadow declarations, or scalar updates.
pub fn stable(part: &View, variable: &[char], assignment: Option<(usize, usize)>) -> bool {
    let v = esc(variable);
    if re(&format!(r"(?<!&)&(?!&)\s*(?:\(\s*)*{v}\b")).search(part.body(), 0).is_some() {
        return false;
    }
    let after_re = re(r"\s*\)*\s*(?:(?:<<|>>|[+\-*/%&|^])?=(?!=)|\+\+|--)");
    for hit in finditer(&re(&format!(r"\b{v}\b")), &part.clean, part.opening + 1, part.end) {
        let (s, e) = (hit[0].unwrap(), hit[1].unwrap());
        if trailing_member(&part.clean[..s]) {
            continue;
        }
        if let Some(a) = assignment {
            if a.0 <= s && s < a.1 {
                continue;
            }
        }
        if after_re.match_at(&part.clean[e..], 0).is_some() || trailing_step(&part.clean[..s]) {
            return false;
        }
    }
    true
}

/// `shadowed(part, variable, context, ignore=None)`.
pub fn shadowed(part: &View, variable: &[char], context: &[char], ignore: Option<(usize, usize)>) -> bool {
    let mut body = part.body().to_vec();
    if let Some((a, b)) = ignore {
        let (lo, hi) = (a - part.opening - 1, b - part.opening - 1);
        for c in body.iter_mut().take(hi).skip(lo) {
            *c = ' ';
        }
    }
    let mut aliases: Vec<Text> = re(&format!(r"\btypedef\s+[^;{{}}]+\b({IDENT})\s*;"))
        .find_all(context)
        .iter()
        .map(|m| group(context, m, 1).to_vec())
        .collect();
    aliases.extend(re(&format!(r"}}\s*({IDENT})\s*;")).find_all(context).iter().map(|m| group(context, m, 1).to_vec()));
    let mut types = format!("{}|float|double|void", type_pattern());
    let uniq: BTreeSet<Text> = aliases.into_iter().collect();
    if !uniq.is_empty() {
        types.push('|');
        types.push_str(&uniq.iter().map(|a| esc(a)).collect::<Vec<_>>().join("|"));
    }
    let v = esc(variable);
    if re(&format!(r"}}\s*\**\s*{v}\b")).search(&body, 0).is_some() {
        return true;
    }
    re(&format!(
        r"\b(?:(?:const|volatile|static|register)\s+)*(?:{types}|(?:struct|union)\s+{IDENT})\s+(?:\(*\s*\**\s*)*{v}\s*(?=[;=,\[)])"
    ))
    .search(&body, 0)
    .is_some()
}

/// `erase_span(source, start, end, compact)`.
pub fn erase_span(source: &[char], start: usize, end: usize, compact: bool) -> (usize, usize, Text) {
    if compact {
        let begin = source[..start].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
        if let Some(rel) = source[end.min(source.len())..].iter().position(|&c| c == '\n') {
            let stop = end + rel;
            if strip(&source[begin..start]).is_empty() && strip(&source[end..stop]).is_empty() {
                return (begin, stop + 1, vec![]);
            }
        }
        return (start, end, vec![]);
    }
    (start, end, source[start..end].iter().map(|&c| if c == '\n' { '\n' } else { ' ' }).collect())
}

fn macros_of(text: &[char]) -> BTreeSet<Text> {
    re_m(&format!(r"^\s*#\s*define\s+({IDENT})\b")).find_all(text).iter().map(|m| group(text, m, 1).to_vec()).collect()
}

fn join(a: &[char], b: &[char]) -> Text {
    let mut t = a.to_vec();
    t.push('\n');
    t.extend_from_slice(b);
    t
}

/// `aliases(source, name, header)`: candidates that drop unchanged copies of incoming parameters.
pub fn aliases(source: &[char], name: &[char], header: &[char]) -> Result<Vec<Text>, Bail> {
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    let context = blank(&join(source, header));
    if macros_of(&context).intersection(&type_words()).next().is_some() {
        return Ok(vec![]);
    }
    let formals = parameters(&part, name, &context);
    let declarations: Vec<Decl> = locals_for(&part);
    let Some(flow) = analyze_checked(source, name, Some(&declarations), false)? else { return Ok(vec![]) };
    let dom = dominators(&flow);
    let empty = BTreeSet::new();
    let ty = type_pattern();
    struct Group {
        decl: Decl,
        transition: usize,
        replacement: Vec<(usize, usize, Text)>,
    }
    let mut groups: Vec<Group> = vec![];
    for decl in &declarations {
        let variable = decl.name(&part).to_vec();
        if formals.iter().any(|f| f.0 == variable) || block_path(&part, decl.start) != vec![part.opening] {
            continue;
        }
        let hits = refs(&part, decl);
        if hits.len() < 2 {
            continue;
        }
        let Some(ti) = flow.nodes.iter().position(|n| n.start <= hits[0].0 && hits[0].0 < n.end) else { continue };
        let transition = &flow.nodes[ti];
        let text = &part.clean[transition.start..transition.end];
        let Some(assignment) = fullmatch(&format!(r"\s*{}\s*=\s*({IDENT})\s*;\s*", esc(&variable)), text) else { continue };
        let formal = group(text, &assignment, 1).to_vec();
        let Some(want) = formals.iter().find(|f| f.0 == formal).map(|f| f.1) else { continue };
        let Some(typ) = scalar(&ty, decl.type_(&part), &context, false) else { continue };
        if typ.spelling != want {
            continue;
        }
        if shadowed(&part, &formal, &context, None) || shadowed(&part, &variable, &context, Some((decl.start, decl.end))) {
            continue;
        }
        if !stable(&part, &formal, None) || !stable(&part, &variable, Some((transition.start, transition.end))) {
            continue;
        }
        let definitions: Vec<usize> = flow
            .nodes
            .iter()
            .enumerate()
            .filter(|(_, n)| n.defines.contains(&variable) && !(n.start <= decl.start && decl.start < n.end))
            .map(|(i, _)| i)
            .collect();
        if definitions != [ti] {
            continue;
        }
        if flow.nodes.iter().enumerate().any(|(i, n)| n.uses.contains(&variable) && i != ti && !dom.get(&i).unwrap_or(&empty).contains(&ti)) {
            continue;
        }
        let replacement = hits
            .iter()
            .filter(|h| !(transition.start <= h.0 && h.0 < transition.end))
            .map(|h| (h.0, h.1, formal.clone()))
            .collect();
        groups.push(Group { decl: decl.clone(), transition: ti, replacement });
        if groups.len() == 3 {
            break;
        }
    }
    let mut bundles: Vec<Vec<&Group>> = groups.iter().map(|g| vec![g]).collect();
    if groups.len() > 1 {
        bundles.insert(0, groups.iter().collect());
    }
    let mut result: Vec<Text> = vec![];
    for bundle in &bundles {
        for compact in [true, false] {
            let mut edits: Vec<(usize, usize, Text)> = vec![];
            for g in bundle {
                edits.extend(g.replacement.iter().cloned());
                edits.push(erase_span(source, g.decl.start, g.decl.end, compact));
                let t = &flow.nodes[g.transition];
                edits.push(erase_span(source, t.start, t.end, compact));
            }
            result.push(edit(source, &edits));
        }
    }
    Ok(dedup(result))
}

/// `variants(source, name, header='', callees='')`.
pub fn variants(source: &[char], name: &[char], header: &[char], callees: &[char]) -> Result<Vec<(&'static str, Text)>, Bail> {
    if source.len().max(header.len()).max(callees.len()) > 64000 {
        return Ok(vec![]);
    }
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    if conditional_at(&part.clean, part.opening) {
        return Ok(vec![]);
    }
    if re(r"\b(?:volatile|asm|__asm__|setjmp|_setjmp|sigsetjmp|longjmp|alloca|__builtin_alloca|__builtin_frame_address|__builtin_return_address)\b")
        .search(&part.clean, 0)
        .is_some()
    {
        return Ok(vec![]);
    }
    let context = blank(&join(source, header));
    let selected = blank(callees);
    let mut macros = macros_of(&join(&context, &selected));
    let mut reserved = type_words();
    reserved.insert(name.to_vec());
    if macros.intersection(&reserved).next().is_some()
        || macros.iter().any(|m| re(&format!(r"\b{}\b", esc(m))).search(part.body(), 0).is_some())
    {
        return Ok(vec![]);
    }
    let formals: BTreeSet<Text> =
        parameters(&part, name, &context).into_iter().map(|p| p.0).filter(|p| !shadowed(&part, p, &context, None)).collect();
    let local_declarations = locals_for(&part);
    let ty = type_pattern();
    let mut ordinary: Vec<(Text, Decl)> = vec![];
    for d in &local_declarations {
        if scalar(&ty, d.type_(&part), &context, false).is_some() {
            let n = d.name(&part).to_vec();
            match ordinary.iter_mut().find(|o| o.0 == n) {
                Some(o) => o.1 = d.clone(),
                None => ordinary.push((n, d.clone())),
            }
        }
    }
    let flow = analyze_checked(source, name, Some(&local_declarations), false)?;
    let dom = flow.as_ref().map(dominators).unwrap_or_default();
    let empty = BTreeSet::new();
    let number = format!("{NUMBER}");
    let pure_value = |text: &[char], position: usize| -> bool {
        let text = strip(text);
        if fullmatch(&number, text).is_some() || formals.contains(text) {
            return true;
        }
        let Some(flow) = flow.as_ref() else { return false };
        let Some(decl) = ordinary.iter().find(|o| o.0 == text).map(|o| &o.1) else { return false };
        let Some(index) = flow.nodes.iter().position(|n| n.start <= position && position < n.end) else { return false };
        flow.nodes.iter().enumerate().any(|(i, n)| {
            i != index
                && dom.get(&index).unwrap_or(&empty).contains(&i)
                && n.defines.contains(text)
                && !(n.start <= decl.start && decl.start < n.end)
        })
    };
    let proto_re = re_m(&format!(r"(?:^|(?<=[;}}]))\s*(?:extern\s+)?({ty}|void)\s+({IDENT})\s*\(([^();{{}}]*)\)\s*;"));
    let clean = &part.clean;
    let header_blank = blank(header);
    let mut groups: Vec<Vec<(usize, usize, Text)>> = vec![];
    for proto in finditer(&proto_re, clean, 0, part.opening) {
        let callee = group(clean, &proto, 2).to_vec();
        let (ps, pe) = (proto[0].unwrap(), proto[1].unwrap());
        if group(clean, &proto, 1) != cs("void").as_slice() || macros.contains(&callee) || callee == name || find(source, &callee).is_some() {
            continue;
        }
        let before = &clean[..ps];
        if before.iter().filter(|&&c| c == '{').count() != before.iter().filter(|&&c| c == '}').count() {
            continue;
        }
        let word = re(&format!(r"\b{}\b", esc(&callee)));
        if conditional_at(clean, ps) || word.search(&header_blank, 0).is_some() {
            continue;
        }
        let mut outside = before.to_vec();
        outside.extend_from_slice(&clean[pe..part.opening]);
        outside.extend_from_slice(&clean[part.end.min(clean.len())..]);
        if word.search(&outside, 0).is_some() {
            continue;
        }
        let Some(span) = find(&selected, &callee) else { continue };
        if conditional_at(&selected, span.0) {
            continue;
        }
        let c = esc(&callee);
        let definition = fullmatch(
            &format!(r"(?:static\s+)?(?:inline\s+)?void\s+{c}\s*\(\s*void\s*\)\s*{{\s*(?:return\s*;\s*)?}}"),
            strip(&selected[span.0..span.1]),
        );
        if definition.is_none()
            || re(&format!(r"\b{c}\s*\([^;{{}}]*\)\s*{{")).find_all(&selected).len() != 1
        {
            continue;
        }
        let sites = calls(&part, &callee);
        if sites.is_empty() || sites.len() != word.find_all(part.body()).len() {
            continue;
        }
        let mut changes = vec![(proto[6].unwrap(), proto[7].unwrap(), cs("void"))];
        let mut complete = true;
        for &(begin, end) in &sites {
            let args = split_args(&clean[begin..end]);
            if !(1 <= args.len() && args.len() <= 4) {
                complete = false;
                break;
            }
            if !args.iter().all(|&(a, b)| pure_value(&clean[begin + a..begin + b], begin)) {
                complete = false;
                break;
            }
            changes.push((begin, end, vec![]));
        }
        if complete {
            groups.push(changes);
        }
        if groups.len() == 3 {
            break;
        }
    }
    macros.clear();
    if groups.is_empty() {
        return Ok(vec![]);
    }
    let all: Vec<(usize, usize, Text)> = groups.iter().flatten().cloned().collect();
    let mut sources = vec![edit(source, &all)];
    sources.extend(groups.iter().map(|g| edit(source, g)));
    let call_sources = dedup(sources);
    let mut result: Vec<(&'static str, Text)> = vec![];
    for changed in &call_sources {
        for s in aliases(changed, name, header)? {
            result.push((COMBINED, s));
        }
        result.push((CALL, changed.clone()));
    }
    for s in aliases(source, name, header)? {
        result.push((ALIAS, s));
    }
    let mut out = dedup(result);
    out.truncate(LIMIT);
    let _ = sub;
    let _ = st;
    Ok(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::text;
    match name {
        "zero_argument_repairs.variants" => {
            if a.len() < 2 || a.len() > 4 || a.iter().any(|x| *x == "none") {
                return Some("ni".into());
            }
            let header = if a.len() >= 3 { text(a[2]) } else { vec![] };
            let callees = if a.len() == 4 { text(a[3]) } else { vec![] };
            Some(match variants(&text(a[0]), &text(a[1]), &header, &callees) {
                Ok(r) => encode(&r),
                Err(_) => "ni".into(),
            })
        }
        "zero_argument_repairs.aliases" => {
            if a.len() != 3 || a.iter().any(|x| *x == "none") {
                return Some("ni".into());
            }
            Some(match aliases(&text(a[0]), &text(a[1]), &text(a[2])) {
                Ok(r) => super::fmt::list(&r, |t| super::fmt::s(t)),
                Err(_) => "ni".into(),
            })
        }
        _ => None,
    }
}
