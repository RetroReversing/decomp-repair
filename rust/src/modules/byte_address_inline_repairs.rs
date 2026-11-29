//! byte_address_inline_repairs.py: private pure byte-address helpers and bounded legacy debug-scheduling bridges.
//! Public Python-named functions: `branch_scopes`, `variants`. Flags other than a list of strings are handed back ("ni").
use super::byte_increment_repairs::{binary, cast, number, unwrap};
use super::cs;
use super::csource::{blank, find};
use super::debug_boundary_repairs::call_pairs;
use super::integer_abi::{scalar, ARCHES};
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close_paren, finditer, group, re, re_m, slice, slice_from};
use super::pointer_pair_repairs::declarations;
use super::wave24a_util::{esc, fullmatch, st};
use std::collections::BTreeSet;

type Text = Vec<char>;

const FAMILIES: [&str; 3] = ["inline_byte_address", "debug_branch_scope", "inline_byte_address_bundle"];
const SITE_LIMIT: usize = 4;
const BRIDGE_LIMIT: usize = 8;

/// `branch_scopes(source, name)`.
pub fn branch_scopes(source: &[char], name: &[char]) -> Vec<Text> {
    let Some(part) = view(source, name) else { return vec![] };
    let body = part.body();
    let clean = &part.clean;
    let mut result = vec![];
    let arm = format!(r"\s*({IDENT}\s*=(?!=)\s*{IDENT}\s*;)");
    let arms_re = re(&format!(r"{arm}\s*else\b{arm}"));
    for head in finditer(&re(r"\bif\s*\("), body, 0, body.len()) {
        let opening = part.opening + 1 + head[1].unwrap() - 1;
        let Some(ending) = close_paren(clean, opening).filter(|&e| e != 0) else { continue };
        let tail = slice_from(clean, ending);
        let Some(arms) = arms_re.match_at(tail, 0) else { continue };
        let (start, stop) = (ending, ending + arms[1].unwrap());
        let original = slice(source, start, stop);
        if original.contains(&'#') || original.windows(2).any(|w| w == ['/', '*'] || w == ['/', '/']) {
            continue;
        }
        let mut text = cs(" {\n ");
        text.extend_from_slice(group(tail, &arms, 1));
        text.extend(cs("\n} else {\n "));
        text.extend_from_slice(group(tail, &arms, 2));
        text.extend(cs("\n}"));
        result.push(edit(source, &[(start, stop, text)]));
        if result.len() == 2 {
            break;
        }
    }
    result
}

/// `variants(source, name, flags=(), header='', arch='mips')`; `arch` `None` is Python's `None`.
pub fn variants(source: &[char], name: &[char], flags: &[Text], header: &[char], arch: Option<&[char]>) -> Vec<(Text, Text)> {
    let part = view(source, name);
    let mut text = header.to_vec();
    text.push('\n');
    text.extend_from_slice(source);
    let Some(part) = part else { return vec![] };
    if !arch.map_or(false, |a| ARCHES.iter().any(|x| a.iter().copied().eq(x.chars()))) {
        return vec![];
    }
    let clean = &part.clean;
    if re(r"\b(?:volatile|const|_Atomic|asm|__asm__|register|__LINE__)\b").search(clean, 0).is_some()
        || re_m(r"\b__LINE__\b|^\s*#\s*(?:line\b|\d)|\\\n").search(&text, 0).is_some()
        || clean.contains(&'#')
        || re(r"\b(?:class|template|namespace|typeof|__typeof__)\b|::").search(&text, 0).is_some()
    {
        return vec![];
    }
    if re(r"\btypedef\b").search(part.body(), 0).is_some() {
        return vec![];
    }
    let ident = re(IDENT);
    let macros: BTreeSet<Text> = finditer(&re_m(&format!(r"^\s*#\s*define\s+({IDENT})")), &text, 0, text.len()).iter().map(|m| group(&text, m, 1).to_vec()).collect();
    let mut seen: BTreeSet<Text> = ident.find_all(clean).iter().map(|m| clean[m[0].unwrap()..m[1].unwrap()].to_vec()).collect();
    for w in ["static", "inline", "signed", "unsigned", "char", "short", "int", "long", "void", "return", "base", "offset", "__repair_byte_address"] {
        seen.insert(cs(w));
    }
    if macros.iter().any(|m| seen.contains(m)) {
        return vec![];
    }
    let helper = "__repair_byte_address";
    if re(&format!(r"\b{helper}\b")).search(&text, 0).is_some() {
        return vec![];
    }
    let definition_start = find(source, name).unwrap().0;
    let mut roots: BTreeSet<Text> = BTreeSet::new();
    for d in declarations(&part, false) {
        let ty: Text = d.type_(&part).iter().copied().filter(|&c| c != ' ').collect();
        if ty == cs("void*") {
            roots.insert(d.name(&part).to_vec());
        }
    }
    let signature = &clean[definition_start..part.opening];
    for param in finditer(&re(&format!(r"\bvoid\s*\*\s*({IDENT})\s*(?=[,)])")), signature, 0, signature.len()) {
        roots.insert(group(signature, &param, 1).to_vec());
    }
    let mut bases: Vec<Text> = vec![];
    let pattern = re(&format!(r"\(\s*({IDENT}(?:\s+{IDENT})*)\s*\*\s*\)"));
    let context = blank(&text);
    let arch_s = arch;
    for hit in finditer(&pattern, clean, part.opening + 1, part.end) {
        let ty = group(clean, &hit, 1);
        if scalar(ty, &context, arch_s, &[]).is_none() {
            continue;
        }
        let hit_end = hit[1].unwrap();
        let Some(tail) = re(r"\s*\(").match_at(slice_from(clean, hit_end), 0) else { continue };
        let opening = hit_end + tail[1].unwrap() - 1;
        let Some(ending) = close_paren(clean, opening).filter(|&e| e != 0) else { continue };
        let Some((left, _, right)) = binary(&unwrap(slice(clean, opening, ending)), &["+"]) else { continue };
        let Some((byte_type, root)) = cast(&left) else { continue };
        let Some(offset) = number(&unwrap(&right)) else { continue };
        if !(0..=32767).contains(&offset) {
            continue;
        }
        if byte_type.last() != Some(&'*') {
            continue;
        }
        let byte = super::csource::strip(&byte_type[..byte_type.len() - 1]).to_vec();
        if !matches!(scalar(&byte, &context, arch_s, &[]), Some((8, true)) | Some((8, false))) {
            continue;
        }
        if !roots.contains(&root) {
            continue;
        }
        let decls = finditer(&re(&format!(r"\b{IDENT}(?:\s+\**\s*|\s*\*+\s*){}\s*(?=[;=,)\[])", esc(&root))), clean, 0, part.end);
        if decls.len() != 1 {
            continue;
        }
        let returned: Text = {
            let mut out: Text = vec![];
            for w in ty.split(|&c| crate::scan::py_isspace(c)).filter(|w| !w.is_empty()) {
                if !out.is_empty() {
                    out.push(' ');
                }
                out.extend_from_slice(w);
            }
            out
        };
        let (r, b) = (st(&returned), st(&byte));
        let definition = cs(&format!("static inline {r} *{helper}(void *base, int offset)\n{{\n  return ({r} *)(({b} *)base + offset);\n}}\n\n"));
        let mut cand = edit(source, &[(hit[0].unwrap(), ending, cs(&format!("{helper}({}, {offset})", st(&root))))]);
        let start = find(source, name).unwrap().0;
        let mut next = cand[..start].to_vec();
        next.extend(definition);
        next.extend_from_slice(&cand[start..]);
        cand = next;
        bases.push(cand);
        if bases.len() == SITE_LIMIT {
            break;
        }
    }
    let mut result: Vec<(Text, Text)> = bases.iter().map(|s| (cs(FAMILIES[0]), s.clone())).collect();
    let flag_re = format!(r"-g(?:[0-3]|gdb[0-3]?)?");
    let debug: Vec<&Text> = flags.iter().filter(|f| fullmatch(&flag_re, f).is_some()).collect();
    match debug.last() {
        None => return result,
        Some(f) if **f == cs("-g0") || **f == cs("-ggdb0") => return result,
        _ => {}
    }
    let mut scoped: Vec<Text> = vec![];
    for cand in &bases {
        let scopes = branch_scopes(cand, name);
        if let Some(first) = scopes.first() {
            scoped.push(first.clone());
            result.push((cs(FAMILIES[1]), first.clone()));
        }
    }
    let sources = if scoped.is_empty() { &bases } else { &scoped };
    let groups: Vec<Vec<Text>> = sources.iter().map(|s| call_pairs(s, name, header)).collect();
    let mut bridges: Vec<Text> = vec![];
    for i in 0..4 {
        for g in &groups {
            if i < g.len() {
                bridges.push(g[i].clone());
            }
        }
    }
    for b in bridges.into_iter().take(BRIDGE_LIMIT) {
        result.push((cs(FAMILIES[2]), b));
    }
    let mut out: Vec<(Text, Text)> = vec![];
    for r in result {
        if !out.contains(&r) {
            out.push(r);
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "byte_address_inline_repairs.variants" => {
            if a.len() != 5 || a[0] == "none" || a[1] == "none" || a[3] == "none" || !a[2].starts_with('[') {
                return Some("ni".into());
            }
            let raw = items(a[2]);
            if raw.iter().any(|i| *i == "none" || i.starts_with('[')) {
                return Some("ni".into());
            }
            let flags: Vec<Text> = raw.iter().map(|i| text(i)).collect();
            let arch = if a[4] == "none" { None } else { Some(text(a[4])) };
            Some(list(&variants(&text(a[0]), &text(a[1]), &flags, &text(a[3]), arch.as_deref()), |(f, t)| tuple(&[s(f), s(t)])))
        }
        "byte_address_inline_repairs.branch_scopes" => {
            if a.len() != 2 || a.iter().any(|x| *x == "none") {
                return Some("ni".into());
            }
            Some(list(&branch_scopes(&text(a[0]), &text(a[1])), |t| s(t)))
        }
        _ => None,
    }
}
